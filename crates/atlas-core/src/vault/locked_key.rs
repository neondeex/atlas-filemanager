//! The master key of an open private folder, in a memory page of its own that Windows
//! does not write to the pagefile and Linux does not write to swap or core dumps.
//! Short-lived copies made by the cipher are not covered, and neither is hibernation.

use memsafe::type_state::{MemSafe, ReadOnly};
use std::ops::Deref;
use zeroize::Zeroizing;

/// Falls back to ordinary memory, still erased on drop, when the OS refuses the lock.
pub(super) enum LockedKey {
    Locked(MemSafe<[u8; 32], ReadOnly>),
    Ordinary(Zeroizing<[u8; 32]>),
}

impl LockedKey {
    pub(super) fn new(key: Zeroizing<[u8; 32]>) -> Self {
        match lock(&key) {
            Ok(page) => Self::Locked(page),
            Err(error) => {
                tracing::warn!(%error, "Private folder key could not be locked in memory");
                Self::Ordinary(key)
            }
        }
    }
}

/// The key is written only after the page is locked, so a refusal leaves no copy behind.
/// The page then stays read-only: later reads make no system call that could fail or abort.
/// `MemSafe` covers only bytes stored inside the value itself, which an array's all are.
fn lock(key: &[u8; 32]) -> Result<MemSafe<[u8; 32], ReadOnly>, Box<dyn std::error::Error>> {
    let mut page = MemSafe::new([0; 32])?.read_write()?;
    page.copy_from_slice(key);
    Ok(page.read_only()?)
}

impl Deref for LockedKey {
    type Target = [u8; 32];

    fn deref(&self) -> &[u8; 32] {
        match self {
            Self::Locked(page) => page,
            Self::Ordinary(key) => key,
        }
    }
}
