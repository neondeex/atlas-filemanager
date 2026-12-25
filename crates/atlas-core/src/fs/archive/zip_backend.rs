//! ZIP archive provider.

use std::collections::HashMap;
use std::io::{Cursor, Read};
use std::path::{Component, Path, PathBuf};

use super::common::{build_synthetic_ancestors, ensure_parent_dir, path_to_dir_key};
use super::{make_entry, ArchiveProvider};
use atlas_model::file_entry::FileEntry;

/// Pre-indexed, read-only view of a `.zip` file.
///
/// The central directory is parsed once at construction; subsequent `list()`
/// calls are O(entries in directory) with no disk I/O.
pub struct ZipProvider {
    path: PathBuf,
    /// `inner_dir` (with trailing '/') → direct children entries
    index: HashMap<String, Vec<FileEntry>>,
    /// Listed inner path of each file → the name the zip crate knows it by, which
    /// can differ. A path as the key keeps `a/b` and `a\b` apart outside Windows.
    stored_names: HashMap<PathBuf, String>,
}

/// Name of a zip entry. Archives without the UTF-8 flag do not say how their
/// names are encoded: macOS and many scripts write UTF-8, Windows tools the
/// system's OEM code page. `fallback` is the name read as code page 437.
fn decode_name(raw: &[u8], fallback: &str) -> String {
    if let Ok(name) = std::str::from_utf8(raw) {
        return name.to_owned();
    }
    #[cfg(windows)]
    if let Some(name) = decode_code_page(raw, windows::Win32::Globalization::CP_OEMCP) {
        return name;
    }
    fallback.to_owned()
}

/// Decode `raw` with a Windows code page; `None` if it is not valid text in it.
#[cfg(windows)]
#[allow(unsafe_code)]
fn decode_code_page(raw: &[u8], code_page: u32) -> Option<String> {
    use windows::Win32::Globalization::{MultiByteToWideChar, MB_ERR_INVALID_CHARS};
    // UTF-16 never needs more units than the encoded name has bytes.
    let mut wide = vec![0u16; raw.len()];
    // SAFETY: both buffers are valid slices for the duration of the call.
    let len = unsafe { MultiByteToWideChar(code_page, MB_ERR_INVALID_CHARS, raw, Some(&mut wide)) };
    let len = usize::try_from(len).ok().filter(|&len| len > 0)?;
    String::from_utf16(&wide[..len]).ok()
}

/// `name` as a path, or `None` if it would leave the archive (`../`, absolute).
fn enclosed_path(name: &str) -> Option<PathBuf> {
    if name.contains('\0') {
        return None;
    }
    let path = PathBuf::from(name);
    let mut depth = 0usize;
    for component in path.components() {
        match component {
            Component::Prefix(_) | Component::RootDir => return None,
            Component::ParentDir => depth = depth.checked_sub(1)?,
            Component::Normal(_) => depth += 1,
            Component::CurDir => {}
        }
    }
    Some(path)
}

impl ZipProvider {
    pub fn new(path: &Path) -> anyhow::Result<Self> {
        let file = std::fs::File::open(path)?;
        let mut zip = zip::ZipArchive::new(file)?;
        let mut index: HashMap<String, Vec<FileEntry>> = HashMap::new();
        let mut stored_names = HashMap::new();

        // Seed the root so `list("")` works even for empty archives.
        index.entry(String::new()).or_default();

        for i in 0..zip.len() {
            let entry = zip.by_index(i)?;
            let raw_name = decode_name(entry.name_raw(), entry.name());
            let Some(mut inner) = enclosed_path(&raw_name) else {
                continue;
            };
            let s = inner.to_string_lossy();
            if s.ends_with('/') || s.ends_with('\\') {
                let mut s = s.into_owned();
                s.pop();
                if s.is_empty() {
                    continue;
                }
                inner = PathBuf::from(s);
            }
            // Skip __MACOSX cruft and other meta entries.
            if raw_name.starts_with("__MACOSX/") || raw_name.ends_with(".DS_Store") {
                continue;
            }
            let is_dir = entry.is_dir();
            let size = if is_dir { None } else { Some(entry.size()) };
            let name = inner
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default();
            if name.is_empty() {
                continue;
            }

            if !is_dir {
                stored_names.insert(inner.clone(), entry.name().to_owned());
            }
            let parent_key = inner.parent().map(path_to_dir_key).unwrap_or_default();
            build_synthetic_ancestors(path, &inner, &mut index);

            let file_entry = make_entry(path, inner.clone(), name, is_dir, size);
            index.entry(parent_key).or_default().push(file_entry);
        }

        Ok(Self {
            path: path.to_path_buf(),
            index,
            stored_names,
        })
    }

    fn stored_name(&self, inner_path: &Path) -> anyhow::Result<&str> {
        self.stored_names
            .get(inner_path)
            .map(String::as_str)
            .ok_or_else(|| anyhow::anyhow!("entry not found: {}", inner_path.display()))
    }
}

impl ArchiveProvider for ZipProvider {
    fn list(&self, inner_dir: &Path) -> anyhow::Result<Vec<FileEntry>> {
        let key = path_to_dir_key(inner_dir);
        Ok(self.index.get(&key).cloned().unwrap_or_default())
    }

    fn read_bytes(&self, inner_path: &Path) -> anyhow::Result<Box<dyn Read + Send>> {
        let name = self.stored_name(inner_path)?;
        let file = std::fs::File::open(&self.path)?;
        let mut zip = zip::ZipArchive::new(file)?;
        let mut entry = zip.by_name(name)?;
        let mut buf = Vec::with_capacity(entry.size() as usize);
        entry.read_to_end(&mut buf)?;
        Ok(Box::new(Cursor::new(buf)))
    }

    fn extract_to(&self, inner_path: &Path, dest: &Path) -> anyhow::Result<()> {
        let name = self.stored_name(inner_path)?;
        let file = std::fs::File::open(&self.path)?;
        let mut zip = zip::ZipArchive::new(file)?;
        let mut entry = zip.by_name(name)?;
        ensure_parent_dir(dest)?;
        let mut out = std::fs::File::create(dest)?;
        std::io::copy(&mut entry, &mut out)?;
        Ok(())
    }

    fn archive_path(&self) -> &Path {
        &self.path
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write as _;

    fn make_test_zip(entries: &[(&str, Option<&str>)]) -> tempfile::NamedTempFile {
        let tmp = tempfile::NamedTempFile::new().unwrap();
        let file = std::fs::File::create(tmp.path()).unwrap();
        let mut zip = zip::ZipWriter::new(file);
        let opts = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Stored);
        for (name, content) in entries {
            if let Some(data) = content {
                zip.start_file(*name, opts).unwrap();
                zip.write_all(data.as_bytes()).unwrap();
            } else {
                zip.add_directory(*name, opts).unwrap();
            }
        }
        zip.finish().unwrap();
        tmp
    }

    #[test]
    fn subdir_implicit_listed() {
        // Zip created with only files (no explicit dir entries).
        let tmp = make_test_zip(&[
            ("top.txt", Some("hello")),
            ("sub/a.txt", Some("aaa")),
            ("sub/b.txt", Some("bbb")),
            ("sub/deep/c.txt", Some("ccc")),
        ]);
        let prov = ZipProvider::new(tmp.path()).unwrap();

        // Root should show top.txt + sub/
        let root = prov.list(Path::new("")).unwrap();
        let names: Vec<_> = root.iter().map(|e| e.name.as_str()).collect();
        assert!(
            names.contains(&"top.txt"),
            "root missing top.txt: {names:?}"
        );
        assert!(names.contains(&"sub"), "root missing sub/: {names:?}");

        // sub/ should show a.txt, b.txt, deep/
        let sub = prov.list(Path::new("sub")).unwrap();
        let sub_names: Vec<_> = sub.iter().map(|e| e.name.as_str()).collect();
        assert!(
            sub_names.contains(&"a.txt"),
            "sub missing a.txt: {sub_names:?}"
        );
        assert!(
            sub_names.contains(&"b.txt"),
            "sub missing b.txt: {sub_names:?}"
        );
        assert!(
            sub_names.contains(&"deep"),
            "sub missing deep/: {sub_names:?}"
        );

        // sub/deep/ should show c.txt
        let deep = prov.list(Path::new("sub/deep")).unwrap();
        let deep_names: Vec<_> = deep.iter().map(|e| e.name.as_str()).collect();
        assert!(
            deep_names.contains(&"c.txt"),
            "deep missing c.txt: {deep_names:?}"
        );
    }

    #[test]
    fn subdir_explicit_listed() {
        // Zip with explicit directory entries.
        let tmp = make_test_zip(&[
            ("sub/", None),
            ("sub/deep/", None),
            ("sub/a.txt", Some("aaa")),
            ("sub/deep/c.txt", Some("ccc")),
        ]);
        let prov = ZipProvider::new(tmp.path()).unwrap();

        let root = prov.list(Path::new("")).unwrap();
        let root_names: Vec<_> = root.iter().map(|e| e.name.as_str()).collect();
        assert!(
            root_names.contains(&"sub"),
            "root missing sub: {root_names:?}"
        );

        let sub = prov.list(Path::new("sub")).unwrap();
        let sub_names: Vec<_> = sub.iter().map(|e| e.name.as_str()).collect();
        assert!(
            sub_names.contains(&"a.txt"),
            "sub missing a.txt: {sub_names:?}"
        );
        assert!(
            sub_names.contains(&"deep"),
            "sub missing deep: {sub_names:?}"
        );

        let deep = prov.list(Path::new("sub/deep")).unwrap();
        let deep_names: Vec<_> = deep.iter().map(|e| e.name.as_str()).collect();
        assert!(
            deep_names.contains(&"c.txt"),
            "deep missing c.txt: {deep_names:?}"
        );
    }

    /// Zip whose entry names are stored as raw bytes without the UTF-8 flag, the
    /// way older Windows tools and macOS write them.
    fn make_raw_named_zip(entries: &[(&[u8], &str)]) -> tempfile::NamedTempFile {
        let placeholders: Vec<String> = entries
            .iter()
            .enumerate()
            .map(|(i, (raw, _))| format!("{}{i}", "~".repeat(raw.len() - 1)))
            .collect();
        let tmp = make_test_zip(
            &placeholders
                .iter()
                .zip(entries)
                .map(|(name, (_, data))| (name.as_str(), Some(*data)))
                .collect::<Vec<_>>(),
        );
        let mut bytes = std::fs::read(tmp.path()).unwrap();
        for (placeholder, (raw, _)) in placeholders.iter().zip(entries) {
            for at in 0..=bytes.len() - raw.len() {
                if &bytes[at..at + raw.len()] == placeholder.as_bytes() {
                    bytes[at..at + raw.len()].copy_from_slice(raw);
                }
            }
        }
        std::fs::write(tmp.path(), bytes).unwrap();
        tmp
    }

    fn read_string(prov: &ZipProvider, inner: &Path) -> String {
        let mut text = String::new();
        prov.read_bytes(inner)
            .unwrap()
            .read_to_string(&mut text)
            .unwrap();
        text
    }

    #[test]
    fn utf8_names_without_the_utf8_flag_are_listed_and_read() {
        let tmp = make_raw_named_zip(&[("문서/보고서.txt".as_bytes(), "hello")]);
        let prov = ZipProvider::new(tmp.path()).unwrap();
        assert_eq!(prov.list(Path::new("")).unwrap()[0].name, "문서");
        let files = prov.list(Path::new("문서")).unwrap();
        assert_eq!(files[0].name, "보고서.txt");
        assert_eq!(read_string(&prov, &files[0].path()), "hello");
    }

    #[test]
    fn undecodable_names_stay_readable() {
        let tmp = make_raw_named_zip(&[(&[0xb9, 0xae, 0xff, b'.', b't'], "hello")]);
        let prov = ZipProvider::new(tmp.path()).unwrap();
        let files = prov.list(Path::new("")).unwrap();
        assert_eq!(read_string(&prov, &files[0].path()), "hello");
    }

    #[cfg(unix)]
    #[test]
    fn names_that_differ_only_in_the_kind_of_slash_keep_their_own_content() {
        let tmp = make_raw_named_zip(&[(b"a/b.txt", "slash"), (b"a\\b.txt", "backslash")]);
        let prov = ZipProvider::new(tmp.path()).unwrap();
        assert_eq!(read_string(&prov, Path::new("a/b.txt")), "slash");
        assert_eq!(read_string(&prov, Path::new("a\\b.txt")), "backslash");
    }

    #[test]
    fn a_replaced_archive_still_returns_the_requested_file() {
        let (a, b) = (("a.txt", Some("first")), ("b.txt", Some("second")));
        let tmp = make_test_zip(&[a, b]);
        let prov = ZipProvider::new(tmp.path()).unwrap();
        std::fs::copy(make_test_zip(&[b, a]).path(), tmp.path()).unwrap();
        assert_eq!(read_string(&prov, Path::new("a.txt")), "first");
    }

    #[cfg(windows)]
    #[test]
    fn legacy_names_decode_with_the_given_code_page() {
        let raw = [0xb9, 0xae, 0xbc, 0xad, b'.', b't', b'x', b't'];
        assert_eq!(decode_code_page(&raw, 949).as_deref(), Some("문서.txt"));
        assert_eq!(decode_code_page(&[0xb9], 949), None);
    }
}
