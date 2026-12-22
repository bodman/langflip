//! Single-instance guard: an exclusive lock on a file in the per-user temp directory.

use std::fs::{File, TryLockError};

/// Released by the OS when the process ends, however it ends.
pub struct SingleInstanceGuard {
    _lock: File,
}

impl SingleInstanceGuard {
    /// `Ok(None)` if another instance is running.
    pub fn acquire() -> Result<Option<Self>, String> {
        let path = std::env::temp_dir().join("langflip.lock");
        let file = File::options()
            .create(true)
            .truncate(false)
            .write(true)
            .open(&path)
            .map_err(|e| format!("{}: {e}", path.display()))?;
        match file.try_lock() {
            Ok(()) => Ok(Some(Self { _lock: file })),
            Err(TryLockError::WouldBlock) => Ok(None),
            Err(TryLockError::Error(e)) => Err(format!("{}: {e}", path.display())),
        }
    }
}
