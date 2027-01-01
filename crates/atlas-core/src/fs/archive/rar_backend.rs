//! RAR archive provider.
//!
//! This module is compiled only with the `rar` feature. It shells out to the
//! `UnRAR.exe` CLI for listing and extraction. The binary is resolved in order:
//! 1. Bundled next to the Atlas executable.
//! 2. WinRAR default install (`C:\Program Files\WinRAR\UnRAR.exe`).
//! 3. Bare `unrar` on the system PATH.

use std::collections::HashMap;
use std::io::{Cursor, Read};
use std::path::{Path, PathBuf};
use std::process::Command;

use super::common::{build_synthetic_ancestors, path_to_dir_key, write_to_dest};
use super::sanitize::sanitize_inner_path;
use super::{make_entry, ArchiveCaps, ArchiveProvider};
use atlas_model::file_entry::FileEntry;

#[allow(unused_imports)]
use unrar as _;

/// Pre-indexed, read-only view of a `.rar` / `.cbr` file.
pub struct RarProvider {
    path: PathBuf,
    /// `inner_dir` (with trailing '/') -> direct children entries
    index: HashMap<String, Vec<FileEntry>>,
    exact_names: HashMap<String, String>,
    encrypted: bool,
}

impl RarProvider {
    pub fn new(path: &Path) -> anyhow::Result<Self> {
        let archive_arg = safe_archive_arg(path)?;
        let output = run_unrar(&["lt", "-c-", "-p-", "-scf", "--", archive_arg.as_str()])?;
        let listing = String::from_utf8_lossy(&output.stdout);
        let encrypted = password_required(&output.stderr)
            || listing
                .lines()
                .any(|line| line.to_ascii_lowercase().contains("encrypted"));

        if encrypted {
            return Ok(Self {
                path: path.to_path_buf(),
                index: HashMap::new(),
                exact_names: HashMap::new(),
                encrypted,
            });
        }

        // `lb` can report success for a non-RAR file. Technical listings also
        // provide directory types (bare listings omit directory suffixes).
        anyhow::ensure!(
            listing
                .lines()
                .any(|line| line.trim().starts_with("Details: RAR")),
            "Invalid or unreadable RAR archive"
        );

        let (index, exact_names) = index_entries(path, &listing);

        Ok(Self {
            path: path.to_path_buf(),
            index,
            exact_names,
            encrypted,
        })
    }

    fn ensure_unencrypted(&self) -> anyhow::Result<()> {
        if self.encrypted {
            anyhow::bail!("PasswordRequired");
        }
        Ok(())
    }

    fn read_entry(&self, inner_path: &Path) -> anyhow::Result<Vec<u8>> {
        self.ensure_unencrypted()?;
        let name = inner_path.to_string_lossy().replace('\\', "/");
        let Some(exact_name) = self.exact_names.get(&name) else {
            anyhow::bail!("entry not found: {name}");
        };
        validate_unrar_entry_name(exact_name)?;

        let archive_arg = safe_archive_arg(&self.path)?;
        let output = run_unrar(&[
            "p",
            "-inul",
            "-c-",
            "-p-",
            "--",
            archive_arg.as_str(),
            exact_name,
        ])?;
        if password_required(&output.stderr) {
            anyhow::bail!("PasswordRequired");
        }
        Ok(output.stdout)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum TechnicalEntryKind {
    #[default]
    Unknown,
    File,
    Directory,
    Other,
}

#[derive(Default)]
struct TechnicalEntry<'a> {
    name: &'a str,
    kind: TechnicalEntryKind,
    is_dir: bool,
    size: Option<u64>,
}

fn index_entries(
    archive_path: &Path,
    listing: &str,
) -> (HashMap<String, Vec<FileEntry>>, HashMap<String, String>) {
    let mut index: HashMap<String, Vec<FileEntry>> = HashMap::new();
    let mut exact_names = HashMap::new();
    index.entry(String::new()).or_default();

    for record in technical_entries(listing) {
        if !matches!(
            record.kind,
            TechnicalEntryKind::File | TechnicalEntryKind::Directory
        ) {
            continue;
        }
        let original_name = record.name;
        if validate_unrar_entry_name(original_name).is_err() {
            continue;
        }
        let normalized = original_name.replace('\\', "/");
        let raw_inner = Path::new(normalized.trim_end_matches('/'));
        let Some(inner) = sanitize_inner_path(raw_inner) else {
            continue;
        };
        let is_dir = record.is_dir;
        let name = inner
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        if name.is_empty() {
            continue;
        }

        let inner_key = inner.to_string_lossy().replace('\\', "/");
        exact_names.insert(inner_key, original_name.to_string());

        let parent_key = inner.parent().map(path_to_dir_key).unwrap_or_default();
        build_synthetic_ancestors(archive_path, &inner, &mut index);

        if is_dir {
            index.entry(path_to_dir_key(&inner)).or_default();
        }
        let siblings = index.entry(parent_key).or_default();
        if !siblings.iter().any(|entry| entry.path() == inner) {
            siblings.push(make_entry(archive_path, inner, name, is_dir, record.size));
        }
    }

    (index, exact_names)
}

fn technical_entries(listing: &str) -> Vec<TechnicalEntry<'_>> {
    let mut entries = Vec::new();
    let mut current = TechnicalEntry::default();
    for line in listing.lines().map(str::trim) {
        if let Some(name) = line.strip_prefix("Name: ") {
            if !current.name.is_empty() {
                entries.push(current);
            }
            current = TechnicalEntry {
                name,
                ..Default::default()
            };
        } else if let Some(kind) = line.strip_prefix("Type: ") {
            current.kind = match kind {
                "File" => TechnicalEntryKind::File,
                "Directory" => TechnicalEntryKind::Directory,
                _ => TechnicalEntryKind::Other,
            };
            current.is_dir = current.kind == TechnicalEntryKind::Directory;
        } else if let Some(bytes) = line.strip_prefix("Size: ") {
            current.size = bytes.parse().ok();
        }
    }
    if !current.name.is_empty() {
        entries.push(current);
    }
    entries
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn technical_listing_preserves_unicode_directories_and_sizes() {
        let entries = technical_entries("Details: RAR 5\n Name: carpeta vacía\n Type: Directory\n\n Name: niño\\日本語.txt\n Type: File\n Size: 42\n");
        assert_eq!(entries.len(), 2);
        assert_eq!(entries[0].name, "carpeta vacía");
        assert!(entries[0].is_dir);
        assert_eq!(entries[1].name, "niño\\日本語.txt");
        assert!(!entries[1].is_dir);
        assert_eq!(entries[1].size, Some(42));
    }

    #[test]
    fn rejects_flag_and_listfile_entry_and_archive_names() {
        assert!(validate_unrar_entry_name("-flag").is_err());
        assert!(validate_unrar_entry_name("@listfile.txt").is_err());
        assert!(validate_unrar_entry_name("").is_err());
        assert!(validate_unrar_entry_name("dir/safe.txt").is_ok());

        assert!(safe_archive_arg(Path::new("-evil.rar")).is_err());
        assert!(safe_archive_arg(Path::new("@list.rar")).is_err());
        assert!(safe_archive_arg(Path::new("archive.rar")).is_ok());

        let mut exact_names = HashMap::new();
        exact_names.insert("-flag".to_string(), "-flag".to_string());
        exact_names.insert("@list".to_string(), "@list".to_string());
        let provider = RarProvider {
            path: PathBuf::from("archive.rar"),
            index: HashMap::new(),
            exact_names,
            encrypted: false,
        };
        assert!(provider.read_entry(Path::new("-flag")).is_err());
        assert!(provider.read_entry(Path::new("@list")).is_err());
    }

    #[test]
    fn indexing_skips_symlinks_hardlinks_traversal_and_flag_names() {
        let listing = "\
Details: RAR 5\n\
 Name: safe.txt\n\
 Type: File\n\
 Size: 10\n\
\n\
 Name: link_unix\n\
 Type: Unix symlink\n\
\n\
 Name: link_ntfs\n\
 Type: NTFS symlink\n\
\n\
 Name: link_generic\n\
 Type: Symlink\n\
\n\
 Name: hard_link\n\
 Type: Hardlink\n\
\n\
 Name: ../escape.txt\n\
 Type: File\n\
 Size: 5\n\
\n\
 Name: -inul\n\
 Type: File\n\
 Size: 1\n\
\n\
 Name: @list.txt\n\
 Type: File\n\
 Size: 1\n";

        let (index, exact_names) = index_entries(Path::new("test.rar"), listing);
        let root = index.get("").unwrap();
        let names: Vec<&str> = root.iter().map(|e| e.name.as_str()).collect();
        assert_eq!(names, ["safe.txt"]);
        assert_eq!(exact_names.len(), 1);
        assert!(exact_names.contains_key("safe.txt"));
    }
}

impl ArchiveProvider for RarProvider {
    fn caps(&self) -> ArchiveCaps {
        ArchiveCaps {
            write: false,
            passwords: true,
            preserves_compression_on_rewrite: false,
        }
    }

    fn list(&self, inner_dir: &Path) -> anyhow::Result<Vec<FileEntry>> {
        self.ensure_unencrypted()?;
        let key = path_to_dir_key(inner_dir);
        Ok(self.index.get(&key).cloned().unwrap_or_default())
    }

    fn read_bytes(&self, inner_path: &Path) -> anyhow::Result<Box<dyn Read + Send>> {
        let data = self.read_entry(inner_path)?;
        Ok(Box::new(Cursor::new(data)))
    }

    fn extract_to(&self, inner_path: &Path, dest: &Path) -> anyhow::Result<()> {
        write_to_dest(dest, &self.read_entry(inner_path)?)
    }

    fn archive_path(&self) -> &Path {
        &self.path
    }
}

#[cfg(unix)]
fn resolve_unrar_binary() -> anyhow::Result<PathBuf> {
    // 1. Check if unrar next to atlas executable exists
    if let Some(bundled) = std::env::current_exe()
        .ok()
        .and_then(|exe| exe.parent().map(|dir| dir.join("unrar")))
        .filter(|path| path.is_file())
    {
        return Ok(bundled);
    }

    // 2. Check if which unrar returns a valid binary
    if let Ok(output) = Command::new("which").arg("unrar").output() {
        if output.status.success() {
            let path_str = String::from_utf8_lossy(&output.stdout).trim().to_string();
            if !path_str.is_empty() {
                let path = PathBuf::from(path_str);
                if path.is_file() {
                    return Ok(path);
                }
            }
        }
    }

    // 3. Search in system PATH
    if let Some(path_var) = std::env::var_os("PATH") {
        for dir in std::env::split_paths(&path_var) {
            let candidate = dir.join("unrar");
            if candidate.is_file() {
                return Ok(candidate);
            }
        }
    }

    // 4. Test executing `unrar` directly
    if Command::new("unrar").arg("-?").output().is_ok() {
        return Ok(PathBuf::from("unrar"));
    }

    anyhow::bail!(
        "The system 'unrar' binary is not available. Install 'unrar' on the system (e.g. 'sudo apt install unrar' or 'sudo pacman -S unrar') to open RAR archives."
    )
}

#[cfg(windows)]
const UNRAR_EXE: &[u8] = include_bytes!("../../../vendor/unrar-bin/UnRAR.exe");

#[cfg(windows)]
fn resolve_unrar_binary() -> anyhow::Result<PathBuf> {
    use sha2::{Digest, Sha256};

    // 1. Check if bundled next to atlas.exe
    if let Some(bundled) = std::env::current_exe()
        .ok()
        .and_then(|exe| exe.parent().map(|dir| dir.join("UnRAR.exe")))
        .filter(|path| path.is_file())
    {
        return Ok(bundled);
    }

    // 2. WinRAR default install
    let default_winrar = PathBuf::from(r"C:\Program Files\WinRAR\UnRAR.exe");
    if default_winrar.is_file() {
        return Ok(default_winrar);
    }

    // 3. User private data_dir/bin (SEC-02)
    let bin_dir = crate::util::config::data_dir().join("bin");
    std::fs::create_dir_all(&bin_dir)?;
    let target = bin_dir.join("UnRAR.exe");

    let expected_hash = Sha256::digest(UNRAR_EXE);

    let needs_write = match std::fs::read(&target) {
        Ok(existing) => Sha256::digest(&existing) != expected_hash,
        Err(_) => true,
    };

    if needs_write {
        let tmp = bin_dir.join(format!("unrar-{}.tmp", uuid::Uuid::new_v4().simple()));
        std::fs::write(&tmp, UNRAR_EXE)?;
        if target.exists() {
            let _ = std::fs::remove_file(&target);
        }
        std::fs::rename(&tmp, &target).or_else(|_| std::fs::write(&target, UNRAR_EXE))?;
    }

    Ok(target)
}

#[allow(dead_code)]
fn unrar_exe_path() -> anyhow::Result<PathBuf> {
    resolve_unrar_binary()
}

fn run_unrar(args: &[&str]) -> anyhow::Result<std::process::Output> {
    let unrar = resolve_unrar_binary()?;
    let mut cmd = Command::new(&unrar);
    cmd.args(args);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000);
    }
    let output = cmd.output().map_err(|e| {
        anyhow::anyhow!(
            "Failed to run UnRAR at «{}»: {e}. Install WinRAR or place UnRAR.exe next to atlas.exe.",
            unrar.display()
        )
    })?;
    if output.status.success() || password_required(&output.stderr) {
        Ok(output)
    } else {
        let stderr = String::from_utf8_lossy(&output.stderr);
        anyhow::bail!("unrar failed: {stderr}");
    }
}

fn password_required(stderr: &[u8]) -> bool {
    let stderr = String::from_utf8_lossy(stderr).to_ascii_lowercase();
    stderr.contains("password") || stderr.contains("encrypted")
}

fn safe_archive_arg(path: &Path) -> anyhow::Result<String> {
    let arg = path.to_string_lossy().into_owned();
    if arg.is_empty() || arg.starts_with('-') || arg.starts_with('@') {
        anyhow::bail!("refusing unsafe RAR archive argument: {arg}");
    }
    Ok(arg)
}

fn validate_unrar_entry_name(name: &str) -> anyhow::Result<()> {
    if name.is_empty()
        || name.starts_with('-')
        || name.starts_with('@')
        || name.contains(['\0', '\r', '\n'])
    {
        anyhow::bail!("refusing unsafe RAR entry name: {name}");
    }
    Ok(())
}
