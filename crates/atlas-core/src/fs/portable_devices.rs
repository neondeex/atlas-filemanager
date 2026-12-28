//! Read-only access to the USB storage Windows exposes through WPD.
#![allow(unsafe_code)] // WPD is a COM API.

use anyhow::{Context, Result};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, Instant};
use windows::core::{w, HSTRING, PCWSTR, PWSTR};
use windows::Win32::Devices::PortableDevices::*;
use windows::Win32::Foundation::GENERIC_READ;
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CoTaskMemFree, CoUninitialize, IStream, CLSCTX_INPROC_SERVER,
    COINIT_MULTITHREADED, STGM_READ,
};

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Device {
    id: String,
    pub name: String,
}

#[derive(Clone, Debug)]
pub struct Entry {
    id: String,
    pub name: String,
    pub is_folder: bool,
    pub size: Option<u64>,
}

struct Apartment;

impl Apartment {
    fn new() -> Result<Self> {
        // Both S_OK and S_FALSE require a matching CoUninitialize.
        unsafe { CoInitializeEx(None, COINIT_MULTITHREADED).ok()? };
        Ok(Self)
    }
}

impl Drop for Apartment {
    fn drop(&mut self) {
        unsafe { CoUninitialize() };
    }
}

// GetDevices and the WPD object enumerator write COM-allocated strings.
struct ComStrings(Vec<PWSTR>);

impl Drop for ComStrings {
    fn drop(&mut self) {
        for value in &self.0 {
            unsafe { CoTaskMemFree(Some(value.0.cast())) };
        }
    }
}

pub fn enumerate() -> Result<Vec<Device>> {
    let _apartment = Apartment::new()?;
    // The manager snapshots the connected devices when created.
    unsafe {
        let manager: IPortableDeviceManager =
            CoCreateInstance(&PortableDeviceManager, None, CLSCTX_INPROC_SERVER)?;
        let mut count = 0;
        manager.GetDevices(std::ptr::null_mut(), &mut count)?;
        if count == 0 {
            return Ok(Vec::new());
        }
        let mut ids = ComStrings(vec![PWSTR::null(); count as usize]);
        manager.GetDevices(ids.0.as_mut_ptr(), &mut count)?;
        let mut devices = Vec::new();
        for id in ids.0.iter().take(count as usize).filter(|id| !id.is_null()) {
            let id_wide = PCWSTR(id.0);
            let mut length = 0;
            let _ = manager.GetDeviceFriendlyName(id_wide, PWSTR::null(), &mut length);
            let mut name = vec![0; length as usize];
            if length > 0 {
                manager.GetDeviceFriendlyName(id_wide, PWSTR(name.as_mut_ptr()), &mut length)?;
            }
            let name = String::from_utf16_lossy(
                &name[..name.iter().position(|&c| c == 0).unwrap_or(name.len())],
            );
            devices.push(Device {
                id: id_wide.to_string()?,
                name,
            });
        }
        devices.retain(|device| !device.name.trim().is_empty());
        devices.sort_by(|a, b| a.name.cmp(&b.name).then_with(|| a.id.cmp(&b.id)));
        Ok(devices)
    }
}

#[derive(Default)]
struct Discovery {
    devices: Vec<Device>,
    refreshed: Option<Instant>,
    running: bool,
}

/// The sidebar polls this snapshot. WPD enumeration runs off the UI thread.
pub fn cached_devices() -> Vec<Device> {
    static DISCOVERY: Mutex<Discovery> = Mutex::new(Discovery {
        devices: Vec::new(),
        refreshed: None,
        running: false,
    });
    let mut cache = DISCOVERY
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    if !cache.running
        && cache
            .refreshed
            .is_none_or(|last| last.elapsed() >= Duration::from_secs(5))
    {
        cache.running = true;
        std::thread::spawn(|| {
            let result = enumerate();
            let mut cache = DISCOVERY
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            cache.running = false;
            cache.refreshed = Some(Instant::now());
            match result {
                Ok(devices) => cache.devices = devices,
                Err(error) => {
                    tracing::debug!(%error, "could not enumerate Windows portable devices")
                }
            }
        });
    }
    cache.devices.clone()
}

/// Keep the connection and object IDs on one worker thread throughout browsing.
pub struct Session {
    content: IPortableDeviceContent,
    _device: IPortableDevice,
    _apartment: Apartment,
}

impl Session {
    pub fn open(device: &Device) -> Result<Self> {
        let apartment = Apartment::new()?;
        unsafe {
            let client: IPortableDeviceValues =
                CoCreateInstance(&PortableDeviceValues, None, CLSCTX_INPROC_SERVER)?;
            client.SetStringValue(&WPD_CLIENT_NAME, w!("Atlas"))?;
            client.SetUnsignedIntegerValue(&WPD_CLIENT_DESIRED_ACCESS, GENERIC_READ.0)?;
            let connection: IPortableDevice =
                CoCreateInstance(&PortableDeviceFTM, None, CLSCTX_INPROC_SERVER)?;
            connection.Open(&HSTRING::from(&device.id), &client)?;
            Ok(Self {
                content: connection.Content()?,
                _device: connection,
                _apartment: apartment,
            })
        }
    }

    pub fn list(&self, folder: Option<&Entry>) -> Result<Vec<Entry>> {
        let folder_id = folder.map(|entry| HSTRING::from(&entry.id));
        let parent = folder_id
            .as_ref()
            .map_or(WPD_DEVICE_OBJECT_ID, |id| PCWSTR(id.as_ptr()));
        unsafe {
            let enumerator = self.content.EnumObjects(0, parent, None)?;
            let properties = self.content.Properties()?;
            let keys: IPortableDeviceKeyCollection =
                CoCreateInstance(&PortableDeviceKeyCollection, None, CLSCTX_INPROC_SERVER)?;
            for key in [
                WPD_OBJECT_CONTENT_TYPE,
                WPD_FUNCTIONAL_OBJECT_CATEGORY,
                WPD_STORAGE_DESCRIPTION,
                WPD_OBJECT_ORIGINAL_FILE_NAME,
                WPD_OBJECT_NAME,
                WPD_OBJECT_SIZE,
            ] {
                keys.Add(&key)?;
            }

            let mut entries = Vec::new();
            loop {
                let mut ids = ComStrings(vec![PWSTR::null(); 32]);
                let mut fetched = 0;
                enumerator.Next(&mut ids.0, &mut fetched).ok()?;
                if fetched == 0 {
                    break;
                }
                for id in ids
                    .0
                    .iter()
                    .take(fetched as usize)
                    .filter(|id| !id.is_null())
                {
                    let id = PCWSTR(id.0);
                    let values = properties.GetValues(id, &keys)?;
                    let content_type = values.GetGuidValue(&WPD_OBJECT_CONTENT_TYPE).ok();
                    let functional = content_type == Some(WPD_CONTENT_TYPE_FUNCTIONAL_OBJECT);
                    let storage = functional
                        && values.GetGuidValue(&WPD_FUNCTIONAL_OBJECT_CATEGORY).ok()
                            == Some(WPD_FUNCTIONAL_CATEGORY_STORAGE);
                    if functional && !storage {
                        continue;
                    }
                    let is_folder = storage || content_type == Some(WPD_CONTENT_TYPE_FOLDER);
                    let name = storage
                        .then(|| read_string(&values, &WPD_STORAGE_DESCRIPTION))
                        .flatten()
                        .or_else(|| read_string(&values, &WPD_OBJECT_ORIGINAL_FILE_NAME))
                        .or_else(|| read_string(&values, &WPD_OBJECT_NAME))
                        .unwrap_or(id.to_string()?);
                    entries.push(Entry {
                        id: id.to_string()?,
                        name,
                        is_folder,
                        size: values.GetUnsignedLargeIntegerValue(&WPD_OBJECT_SIZE).ok(),
                    });
                }
            }
            entries.sort_by_cached_key(|entry| (!entry.is_folder, entry.name.to_lowercase()));
            Ok(entries)
        }
    }

    /// Stream one file to the chosen directory and publish it only after a full copy.
    pub fn copy_file(&self, entry: &Entry, directory: &Path) -> Result<PathBuf> {
        anyhow::ensure!(!entry.is_folder, "Expected a file on the portable device");
        anyhow::ensure!(
            directory.is_absolute(),
            "Expected an absolute destination directory"
        );
        crate::fs::transfer::validate_filename(&entry.name)
            .map_err(|_| anyhow::anyhow!("The device file name is invalid on Windows"))?;
        let destination = directory.join(&entry.name);
        anyhow::ensure!(
            !destination.try_exists()?,
            "A file with this name already exists"
        );
        let resources = unsafe { self.content.Transfer()? };
        let (stream, optimal_size) = unsafe {
            let mut optimal_size = 0;
            let mut stream = None;
            resources.GetStream(
                &HSTRING::from(&entry.id),
                &WPD_RESOURCE_DEFAULT,
                STGM_READ.0,
                &mut optimal_size,
                &mut stream,
            )?;
            (
                stream.context("The device supplied no file stream")?,
                optimal_size,
            )
        };
        write_stream(&stream, optimal_size, directory, &destination)?;
        Ok(destination)
    }
}

fn write_stream(
    stream: &IStream,
    optimal_size: u32,
    directory: &Path,
    destination: &Path,
) -> Result<()> {
    let mut buffer = vec![0u8; optimal_size.clamp(16 * 1024, 1024 * 1024) as usize];
    let mut output = tempfile::NamedTempFile::new_in(directory)?;
    loop {
        let mut read = 0;
        unsafe {
            stream
                .Read(
                    buffer.as_mut_ptr().cast(),
                    buffer.len() as u32,
                    Some(&mut read),
                )
                .ok()?
        };
        if read == 0 {
            break;
        }
        output.write_all(&buffer[..read as usize])?;
    }
    output.flush()?;
    output
        .persist_noclobber(destination)
        .map_err(|err| err.error)?;
    Ok(())
}

fn read_string(
    values: &IPortableDeviceValues,
    key: &windows::Win32::Foundation::PROPERTYKEY,
) -> Option<String> {
    unsafe {
        let value = values.GetStringValue(key).ok()?;
        if value.is_null() {
            return None;
        }
        let result = value.to_string();
        CoTaskMemFree(Some(value.0.cast()));
        result.ok().filter(|name| !name.trim().is_empty())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::Win32::UI::Shell::SHCreateMemStream;

    #[test]
    fn copies_the_stream_without_overwriting_an_existing_destination() -> Result<()> {
        let _apartment = Apartment::new()?;
        let directory = tempfile::tempdir()?;
        let destination = directory.path().join("photo.jpg");
        // Include a partial final read after multiple full buffers.
        let bytes = vec![0x5a; 50_001];
        let stream = unsafe { SHCreateMemStream(Some(&bytes)) }.context("creating test stream")?;
        write_stream(&stream, 16 * 1024, directory.path(), &destination)?;
        assert_eq!(std::fs::read(&destination)?, bytes);

        let other = unsafe { SHCreateMemStream(Some(&[0x63])) }.context("creating test stream")?;
        assert!(write_stream(&other, 16 * 1024, directory.path(), &destination).is_err());
        assert_eq!(std::fs::read(&destination)?, bytes);
        assert_eq!(std::fs::read_dir(directory.path())?.count(), 1);
        Ok(())
    }
}
