use atlas_model::app_state::{BgResult, FsChange};
use atlas_model::file_entry::{FileEntry, FileEntryData};
use std::path::{Path, PathBuf};

pub struct WatcherHandle {
    #[cfg(windows)]
    _native: atlas_win_space::directory::DirectoryWatcher,
    #[cfg(not(windows))]
    _watcher: notify::RecommendedWatcher,
    pub watched_path: PathBuf,
}

#[derive(Debug)]
enum Change {
    Upsert(PathBuf),
    Remove(PathBuf),
    Rename(PathBuf, PathBuf),
    Rescan,
}

impl Change {
    fn involves(&self, path: &Path) -> bool {
        match self {
            Self::Upsert(changed) | Self::Remove(changed) => changed == path,
            Self::Rename(from, to) => from == path || to == path,
            Self::Rescan => true,
        }
    }
}

fn coalesce_rename_chains(events: Vec<Change>) -> Vec<Change> {
    let last_rename: std::collections::HashMap<_, _> = events
        .iter()
        .enumerate()
        .filter_map(|(index, event)| match event {
            Change::Rename(from, _) => Some((from.clone(), index)),
            _ => None,
        })
        .collect();
    let mut result: Vec<Change> = Vec::new();
    for (index, event) in events.into_iter().enumerate() {
        match event {
            // An earlier write can no longer be statted at its old name; the
            // rename carries final metadata and retains the original identity.
            // A later one is a new file that took the name.
            Change::Upsert(path) if last_rename.get(&path).is_some_and(|last| *last > index) => {}
            Change::Rename(from, to) => {
                let earlier =
                    result
                        .iter()
                        .enumerate()
                        .rev()
                        .find_map(|(at, previous)| match previous {
                            Change::Rename(first, middle) if *middle == from => {
                                Some((at, first.clone()))
                            }
                            _ => None,
                        });
                // One rename can stand for both only where no change in between is
                // about the name it would skip past.
                match earlier {
                    Some((at, first)) if !involved(&result[at + 1..], &to) => {
                        result[at] = Change::Rename(first, to);
                    }
                    Some((at, first)) if !involved(&result[at + 1..], &first) => {
                        result.remove(at);
                        result.push(Change::Rename(first, to));
                    }
                    _ => result.push(Change::Rename(from, to)),
                }
            }
            other => result.push(other),
        }
    }
    result
}

fn involved(changes: &[Change], path: &Path) -> bool {
    changes.iter().any(|change| change.involves(path))
}

/// Turn the raw events of one batch into list changes with their final metadata.
async fn read_changes(events: Vec<Change>) -> Vec<FsChange> {
    let mut changes = Vec::new();
    let mut events = coalesce_rename_chains(events).into_iter();
    while let Some(event) = events.next() {
        let path = match &event {
            Change::Upsert(path) | Change::Remove(path) => Some(path),
            Change::Rename(_, to) => Some(to),
            Change::Rescan => None,
        };
        if path.is_some_and(|path| {
            super::scan_policy::is_scan_excluded(path)
                && crate::vault::live::mount_root(path).is_none()
        }) {
            continue;
        }
        match event {
            Change::Remove(path) => changes.push(FsChange::Remove(path)),
            Change::Upsert(path) => match super::list::entry_for_path(&path).await {
                Some(entry) => changes.push(FsChange::Upsert(entry)),
                None if !path.exists() => changes.push(FsChange::Remove(path)),
                None => {}
            },
            Change::Rename(from, to) => match renamed_entry(&to, events.as_slice()).await {
                Some(entry) => changes.push(FsChange::Rename { from, entry }),
                None => changes.push(FsChange::Remove(from)),
            },
            Change::Rescan => unreachable!(),
        }
    }
    changes
}

/// The entry for a file that was renamed to `to`. If `later` changes moved it on,
/// nothing is left at `to`, so the details come from where it ended up. That keeps
/// the file identifiable from its first name to its last.
async fn renamed_entry(to: &Path, later: &[Change]) -> Option<FileEntry> {
    if let Some(entry) = super::list::entry_for_path(to).await {
        return Some(entry);
    }
    let last = later.iter().fold(to, |path, change| match change {
        Change::Rename(from, to) if from == path => to,
        _ => path,
    });
    if last == to {
        return None;
    }
    let entry = super::list::entry_for_path(last).await?;
    Some(FileEntry::from(FileEntryData {
        name: to.file_name()?.to_string_lossy().into(),
        path: to.to_path_buf(),
        kind: entry.kind(),
        size: entry.size(),
        modified: entry.modified,
        _is_hidden: entry.is_hidden(),
        _is_symlink: entry.is_symlink(),
        archive_root: None,
        recycle_info: None,
    }))
}

pub fn watch_path(path: &Path, tx: flume::Sender<BgResult>) -> anyhow::Result<WatcherHandle> {
    watch_path_with_mode(path, tx, false)
}

pub fn watch_path_recursive(
    path: &Path,
    tx: flume::Sender<BgResult>,
) -> anyhow::Result<WatcherHandle> {
    watch_path_with_mode(path, tx, true)
}

fn watch_path_with_mode(
    path: &Path,
    tx: flume::Sender<BgResult>,
    recursive: bool,
) -> anyhow::Result<WatcherHandle> {
    anyhow::ensure!(
        !super::scan_policy::is_scan_excluded(path)
            || crate::vault::live::mount_root(path).is_some(),
        "Background watching is disabled for this system directory"
    );
    anyhow::ensure!(
        !super::preview::is_cloud_placeholder(path),
        "Background watching is disabled for an offline cloud directory"
    );
    let directory = path.to_path_buf();
    let watched_path = directory.clone();
    let (events_tx, events_rx) = std::sync::mpsc::channel::<Vec<Change>>();
    #[cfg(windows)]
    let failure_tx = tx.clone();
    #[cfg(windows)]
    let failure_path = directory.clone();
    #[cfg(windows)]
    let native = atlas_win_space::directory::DirectoryWatcher::watch_with_subtree(
        path,
        recursive,
        move |events| {
            use atlas_win_space::directory::Change as Native;
            let events = events
                .into_iter()
                .filter_map(|event| match event {
                    Native::Upsert(path) => Some(Change::Upsert(path)),
                    Native::Remove(path) => Some(Change::Remove(path)),
                    Native::Rename { from, to } => Some(Change::Rename(from, to)),
                    Native::Rescan => Some(Change::Rescan),
                    Native::Disabled => {
                        let _ = failure_tx.send(BgResult::WatcherDisabled(failure_path.clone()));
                        None
                    }
                })
                .collect();
            let _ = events_tx.send(events);
        },
    )?;
    #[cfg(not(windows))]
    let watcher = {
        use notify::{
            event::{EventKind, ModifyKind, RenameMode},
            RecursiveMode, Watcher,
        };
        let mut watcher =
            notify::recommended_watcher(move |result: notify::Result<notify::Event>| {
                let events = match result {
                    Ok(event) if event.need_rescan() => vec![Change::Rescan],
                    Ok(event) => match event.kind {
                        EventKind::Remove(_) => {
                            event.paths.into_iter().map(Change::Remove).collect()
                        }
                        EventKind::Modify(ModifyKind::Name(RenameMode::Both))
                            if event.paths.len() == 2 =>
                        {
                            vec![Change::Rename(
                                event.paths[0].clone(),
                                event.paths[1].clone(),
                            )]
                        }
                        EventKind::Access(_) => return,
                        _ => event.paths.into_iter().map(Change::Upsert).collect(),
                    },
                    Err(_) => vec![Change::Rescan],
                };
                let _ = events_tx.send(events);
            })?;
        watcher.watch(
            path,
            if recursive {
                RecursiveMode::Recursive
            } else {
                RecursiveMode::NonRecursive
            },
        )?;
        watcher
    };
    std::thread::Builder::new()
        .name("atlas-watch-metadata".into())
        .spawn(move || {
            let runtime = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build();
            let Ok(runtime) = runtime else {
                let _ = tx.send(BgResult::FsEvent(directory));
                return;
            };
            while let Ok(mut events) = events_rx.recv() {
                // Coalesce write bursts while preserving rename/removal order.
                while let Ok(more) = events_rx.recv_timeout(std::time::Duration::from_millis(30)) {
                    events.extend(more);
                    if events.len() >= 2048 {
                        break;
                    }
                }
                if events.iter().any(|event| matches!(event, Change::Rescan)) {
                    if tx.send(BgResult::FsEvent(directory.clone())).is_err() {
                        break;
                    }
                    continue;
                }
                // A panic resolving one batch must not end the watcher thread;
                // fall back to a full rescan, which needs no per-event state.
                let changes = crate::util::guard::contain("fs-watcher", || {
                    runtime.block_on(read_changes(events))
                });
                let Ok(changes) = changes else {
                    if tx.send(BgResult::FsEvent(directory.clone())).is_err() {
                        break;
                    }
                    continue;
                };
                if !changes.is_empty()
                    && tx
                        .send(BgResult::FsChanges {
                            directory: directory.clone(),
                            changes,
                        })
                        .is_err()
                {
                    break;
                }
            }
        })?;
    Ok(WatcherHandle {
        #[cfg(windows)]
        _native: native,
        #[cfg(not(windows))]
        _watcher: watcher,
        watched_path,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn burst_renames_keep_original_identity_and_final_metadata_path() {
        let a = PathBuf::from("a");
        let b = PathBuf::from("b");
        let c = PathBuf::from("c");
        let events = coalesce_rename_chains(vec![
            Change::Upsert(a.clone()),
            Change::Rename(a.clone(), b.clone()),
            Change::Upsert(b.clone()),
            Change::Rename(b, c.clone()),
        ]);
        assert_eq!(events.len(), 1);
        assert!(matches!(&events[0],Change::Rename(from,to) if from==&a && to==&c));
    }

    /// The names left after applying `changes` in order to a folder with `names`.
    fn names_after(names: &[&str], changes: &[Change]) -> Vec<PathBuf> {
        let mut names: std::collections::BTreeSet<_> = names.iter().map(PathBuf::from).collect();
        for change in changes {
            match change {
                Change::Upsert(path) => drop(names.insert(path.clone())),
                Change::Remove(path) => drop(names.remove(path)),
                Change::Rename(from, to) => {
                    names.remove(from);
                    names.insert(to.clone());
                }
                Change::Rescan => unreachable!(),
            }
        }
        names.into_iter().collect()
    }

    #[test]
    fn a_name_used_again_in_the_same_batch_is_kept() {
        let rename = |from: &str, to: &str| Change::Rename(from.into(), to.into());
        let write = |path: &str| Change::Upsert(path.into());
        let remove = |path: &str| Change::Remove(path.into());
        // An editor keeps the old file as a backup and writes a new one.
        let saved = coalesce_rename_chains(vec![rename("a", "a~"), write("a"), remove("a~")]);
        assert_eq!(names_after(&["a"], &saved), [Path::new("a")]);
        // Two files swap their names.
        let swapped =
            coalesce_rename_chains(vec![rename("a", "t"), rename("b", "a"), rename("t", "b")]);
        assert_eq!(names_after(&["a", "b"], &swapped).len(), 2, "{swapped:?}");
        // The target is removed between the two halves of a move.
        let replaced =
            coalesce_rename_chains(vec![rename("a", "t"), remove("b"), rename("t", "b")]);
        assert_eq!(names_after(&["a", "b"], &replaced), [Path::new("b")]);
        assert_eq!(
            replaced.len(),
            2,
            "still one rename from a to b: {replaced:?}"
        );
    }

    #[tokio::test]
    async fn a_file_is_followed_through_a_name_it_had_only_in_between() {
        let root = tempfile::tempdir().unwrap();
        let path = |name: &str| root.path().join(name);
        let rename = |from: &str, to: &str| Change::Rename(path(from), path(to));
        std::fs::write(path("a"), b"new").unwrap();
        std::fs::write(path("b"), b"original").unwrap();
        // Both batches moved the original from a to b by way of t.
        let swapped = vec![rename("a", "t"), rename("b", "a"), rename("t", "b")];
        let replaced = vec![
            rename("a", "t"),
            Change::Upsert(path("a")),
            Change::Upsert(path("b")),
            rename("t", "b"),
        ];
        for events in [swapped, replaced] {
            let mut original = path("a");
            for change in &read_changes(events).await {
                match change {
                    FsChange::Rename { from, entry } if *from == original => {
                        original = entry.path();
                    }
                    _ => {}
                }
            }
            assert_eq!(original, path("b"));
        }
    }

    #[test]
    fn a_file_saved_with_a_backup_stays_listed() {
        let root = tempfile::tempdir().unwrap();
        let file = root.path().join("notes.txt");
        std::fs::write(&file, b"old").unwrap();
        let (tx, rx) = flume::unbounded();
        let _watcher = watch_path(root.path(), tx).unwrap();
        std::fs::rename(&file, root.path().join("notes.txt~")).unwrap();
        std::fs::write(&file, b"new text").unwrap();
        wait_for(
            &rx,
            |change| matches!(change, FsChange::Upsert(entry) if entry.path() == file && entry.size() == Some(8)),
        );
    }

    fn wait_for(rx: &flume::Receiver<BgResult>, predicate: impl Fn(&FsChange) -> bool) {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        while std::time::Instant::now() < deadline {
            match rx.recv_timeout(std::time::Duration::from_millis(100)) {
                Ok(BgResult::FsChanges { changes, .. }) if changes.iter().any(&predicate) => return,
                Ok(BgResult::FsEvent(path)) => panic!("Unexpected recovery rescan: {path:?}"),
                _ => {}
            }
        }
        panic!("Expected surgical watcher delta was not received");
    }
    #[test]
    fn create_modify_rename_remove_emit_ready_metadata_without_rescanning() {
        let root = tempfile::tempdir().unwrap();
        let (tx, rx) = flume::unbounded();
        let watcher = watch_path(root.path(), tx).unwrap();
        let a = root.path().join("a.txt");
        let b = root.path().join("b.txt");
        std::fs::write(&a, b"first").unwrap();
        wait_for(
            &rx,
            |change| matches!(change,FsChange::Upsert(entry) if entry.path()==a && entry.size()==Some(5)),
        );
        std::fs::write(&a, b"modified data").unwrap();
        wait_for(
            &rx,
            |change| matches!(change,FsChange::Upsert(entry) if entry.path()==a && entry.size()==Some(13)),
        );
        std::fs::rename(&a, &b).unwrap();
        wait_for(
            &rx,
            |change| matches!(change,FsChange::Rename { from,entry } if from==&a && entry.path()==b),
        );
        std::fs::remove_file(&b).unwrap();
        wait_for(
            &rx,
            |change| matches!(change,FsChange::Remove(path) if path==&b),
        );
        drop(watcher);
    }
}
