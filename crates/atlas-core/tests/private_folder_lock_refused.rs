//! A private folder when the OS refuses to lock the page of its key. The only test
//! in this file: it uses up what this process may lock.

use atlas_core::vault::{self, Control};
use memsafe::type_state::MemSafe;
use std::{
    io::{self, Write},
    sync::{Arc, Mutex},
};

#[derive(Clone, Default)]
struct Log(Arc<Mutex<Vec<u8>>>);

impl Write for Log {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.0.lock().unwrap().write(bytes)
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl Log {
    fn take(&self) -> String {
        String::from_utf8(std::mem::take(&mut *self.0.lock().unwrap())).unwrap()
    }
}

#[test]
fn private_folder_opens_with_a_warning_when_its_key_cannot_be_locked() {
    const REFUSED: &str = "Private folder key could not be locked in memory";
    let log = Log::default();
    let writer = log.clone();
    tracing_subscriber::fmt()
        .with_ansi(false)
        .with_writer(move || writer.clone())
        .init();

    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path().join("Private records");
    std::fs::create_dir(&folder).unwrap();
    std::fs::write(folder.join("personal.txt"), b"confidential content").unwrap();
    let profile = uuid::Uuid::new_v4().to_string();
    let password = "a long test passphrase";
    let session = vault::protect(
        &folder,
        password,
        vec![profile.clone()],
        &profile,
        &Control::default(),
    )
    .unwrap();
    let root = session.root().to_path_buf();
    drop(session);
    // Some accounts may not lock any memory; there is nothing to use up then.
    let can_lock = !log.take().contains(REFUSED);

    // Windows allows about 50 pages by default, Linux usually 8 MiB.
    let mut pages = Vec::new();
    if can_lock {
        while let Ok(page) = MemSafe::new([0u8; 4096]) {
            pages.push(page);
            if pages.len() == 20_000 {
                eprintln!("skipped: this account may lock as much memory as it likes");
                return;
            }
        }
    }

    let session = vault::unlock(&root, password, &profile).unwrap();
    let line = log.take();
    assert_eq!(line.matches(REFUSED).count(), 1, "{line}");
    let id = session.children(None)[0].id.clone();
    assert_eq!(&*session.read(&id, 1024).unwrap(), b"confidential content");
    drop(session);

    if can_lock {
        drop(pages);
        vault::unlock(&root, password, &profile).unwrap();
        assert!(!log.take().contains(REFUSED));
    }
}
