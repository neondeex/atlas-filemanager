use atlas_model::app_state::BgResult;
use atlas_model::ops::{OpError, OpErrorKind};
use atlas_model::pane::TabId;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(unix)]
    #[tokio::test]
    async fn renaming_never_replaces_an_existing_file() {
        let root = tempfile::tempdir().unwrap();
        let (from, to) = (root.path().join("from.txt"), root.path().join("to.txt"));
        std::fs::write(&from, "from").unwrap();
        std::fs::write(&to, "to").unwrap();
        let error = rename_file(from.clone(), to.clone()).await.unwrap_err();
        assert_eq!(error.path, from);
        assert_eq!(error.kind, OpErrorKind::AlreadyExists);
        assert_eq!(std::fs::read_to_string(&from).unwrap(), "from");
        assert_eq!(std::fs::read_to_string(&to).unwrap(), "to");

        let free = root.path().join("free.txt");
        assert_eq!(rename_file(from.clone(), free.clone()).await.unwrap(), free);
        assert!(!from.exists());
        assert_eq!(std::fs::read_to_string(&free).unwrap(), "from");
    }

    #[test]
    fn delete_reports_only_successful_paths_and_preserves_cancelled_sources() {
        let stamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let root =
            std::env::temp_dir().join(format!("atlas-delete-drop-{}-{stamp}", std::process::id()));
        std::fs::create_dir(&root).unwrap();
        struct TempTree(PathBuf);
        impl Drop for TempTree {
            fn drop(&mut self) {
                let _ = std::fs::remove_dir_all(&self.0);
            }
        }
        let _cleanup = TempTree(root.clone());
        let removed = root.join("removed.txt");
        let preserved = root.join("preserved.txt");
        std::fs::write(&removed, b"delete").unwrap();
        std::fs::write(&preserved, b"cancel").unwrap();
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let (tx, rx) = flume::unbounded();
        runtime.block_on(delete_files(
            vec![removed.clone(), root.join("missing.txt")],
            false,
            1,
            tx,
            Arc::new(AtomicBool::new(false)),
            vec![],
        ));
        let events = rx.try_iter().collect::<Vec<_>>();
        assert!(events.iter().any(|event| matches!(event, BgResult::PathsDeleted(paths) if paths == &vec![removed.clone()])));
        assert!(events.iter().any(|event| matches!(event, BgResult::OpComplete { result: Err(errors), .. } if errors.len() == 1)));
        assert!(!removed.exists());
        let (tx, rx) = flume::unbounded();
        runtime.block_on(delete_files(
            vec![preserved.clone()],
            false,
            2,
            tx,
            Arc::new(AtomicBool::new(true)),
            vec![],
        ));
        assert!(!rx
            .try_iter()
            .any(|event| matches!(event, BgResult::PathsDeleted(_))));
        assert!(preserved.exists());
    }
}

// Copy/move live in the unified transfer engine (`super::transfer`); this
// module keeps the simpler one-shot operations (delete, rename, create dir).

pub async fn delete_files(
    paths: Vec<PathBuf>,
    to_trash: bool,
    op_id: u64,
    tx: flume::Sender<BgResult>,
    cancel: Arc<AtomicBool>,
    affected_tabs: Vec<TabId>,
) {
    let total = paths.len() as u64;
    let mut errors: Vec<OpError> = Vec::new();
    let mut completed = Vec::new();
    let mut cancelled = false;
    for (i, path) in paths.iter().enumerate() {
        if cancel.load(Ordering::Relaxed) {
            cancelled = true;
            break;
        }
        let _ = tx.send(BgResult::OpProgress {
            id: op_id,
            done: i as u64,
            total,
            bytes_done: 0,
            bytes_total: 0,
            current_file: path.clone(),
        });
        if !path.exists() {
            errors.push(OpError {
                path: path.clone(),
                kind: OpErrorKind::Gone,
            });
            continue;
        }
        if to_trash
            && (crate::fs::paths::wsl_distro_name(path).is_some() || is_gvfs_mount_path(path))
        {
            errors.push(OpError {
                path: path.clone(),
                kind: OpErrorKind::TrashUnsupported,
            });
            continue;
        }
        let result = if to_trash {
            let p = path.clone();
            tokio::task::spawn_blocking(move || {
                trash::delete(&p).map_err(|e| {
                    let msg = e.to_string();
                    if is_trash_unsupported_error(&msg) {
                        OpErrorKind::TrashUnsupported
                    } else {
                        OpErrorKind::Msg(msg)
                    }
                })
            })
            .await
            .unwrap_or_else(|e| Err(OpErrorKind::Msg(e.to_string())))
        } else {
            remove_path(path).await.map_err(|e| {
                e.downcast_ref::<std::io::Error>().map_or_else(
                    || OpErrorKind::Msg(e.to_string()),
                    super::transfer::io_error_kind,
                )
            })
        };
        if let Err(kind) = result {
            errors.push(OpError {
                path: path.clone(),
                kind,
            });
        } else {
            completed.push(path.clone());
        }
    }
    if cancelled {
        errors.push(OpError {
            path: PathBuf::new(),
            kind: OpErrorKind::Cancelled,
        });
    }
    let result = if errors.is_empty() {
        Ok(())
    } else {
        Err(errors)
    };
    if !completed.is_empty() {
        let _ = tx.send(BgResult::PathsDeleted(completed));
    }
    let _ = tx.send(BgResult::OpComplete {
        id: op_id,
        result,
        affected_tabs,
    });
}

/// Rename an entry and return its new path, without replacing an existing entry.
/// Where the file system supports it, that includes one created at the last moment.
#[cfg(unix)]
pub async fn rename_file(from: PathBuf, to: PathBuf) -> Result<PathBuf, OpError> {
    let path = from.clone();
    let renamed = tokio::task::spawn_blocking(move || rename_no_replace(&from, &to).map(|()| to));
    renamed
        .await
        .map_err(std::io::Error::other)
        .and_then(|result| result)
        .map_err(|error| OpError {
            path,
            kind: super::transfer::io_error_kind(&error),
        })
}

#[cfg(unix)]
fn rename_no_replace(from: &Path, to: &Path) -> std::io::Result<()> {
    use rustix::fs::{renameat_with, RenameFlags, CWD};
    use rustix::io::Errno;
    match renameat_with(CWD, from, CWD, to, RenameFlags::NOREPLACE) {
        // Some network and FUSE file systems, such as NFS, don't support the flag.
        // Checking first leaves a tiny gap, but refusing would end renaming there.
        Err(Errno::INVAL | Errno::NOSYS | Errno::OPNOTSUPP) => {
            if to.symlink_metadata().is_ok() {
                return Err(std::io::ErrorKind::AlreadyExists.into());
            }
            #[allow(clippy::disallowed_methods)] // reason: runs on the blocking pool
            std::fs::rename(from, to)
        }
        result => result.map_err(Into::into),
    }
}

pub async fn create_dir(
    path: PathBuf,
    op_id: u64,
    tx: flume::Sender<BgResult>,
    affected_tabs: Vec<TabId>,
) {
    let result = tokio::fs::create_dir(&path).await.map_err(|e| {
        vec![OpError {
            path: path.clone(),
            kind: super::transfer::io_error_kind(&e),
        }]
    });
    let _ = tx.send(BgResult::OpComplete {
        id: op_id,
        result,
        affected_tabs,
    });
}

pub async fn create_file(
    path: PathBuf,
    op_id: u64,
    tx: flume::Sender<BgResult>,
    affected_tabs: Vec<TabId>,
) {
    let result = tokio::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&path)
        .await
        .map(|_| ())
        .map_err(|e| {
            vec![OpError {
                path: path.clone(),
                kind: super::transfer::io_error_kind(&e),
            }]
        });
    let _ = tx.send(BgResult::OpComplete {
        id: op_id,
        result,
        affected_tabs,
    });
}

async fn remove_path(path: &Path) -> anyhow::Result<()> {
    if path.is_dir() {
        tokio::fs::remove_dir_all(path).await?;
    } else {
        tokio::fs::remove_file(path).await?;
    }
    Ok(())
}

/// Returns `true` when `path` lies inside a Linux GVfs FUSE mount (such as an
/// Android MTP device under `/run/user/<uid>/gvfs/...`), where FreeDesktop
/// `.Trash-<uid>` creation is unsupported.
fn is_gvfs_mount_path(path: &Path) -> bool {
    #[cfg(target_os = "linux")]
    {
        if let Some(runtime) = std::env::var_os("XDG_RUNTIME_DIR") {
            if path.starts_with(PathBuf::from(runtime).join("gvfs")) {
                return true;
            }
        }
        let s = path.to_string_lossy();
        s.starts_with("/run/user/") && s.contains("/gvfs/")
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = path;
        false
    }
}

fn is_trash_unsupported_error(msg: &str) -> bool {
    let lower = msg.to_ascii_lowercase();
    lower.contains("operation not supported")
        || lower.contains("os error 95")
        || lower.contains("eopnotsupp")
        || lower.contains("cross-device link")
        || lower.contains(".trash-")
}
