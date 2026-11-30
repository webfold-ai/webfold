//! The single-writer lock: an exclusive `flock` on `<file>.lock`, held for the life of the sink.
//!
//! `flock` belongs to the open file description, so a second handle in the *same* process is
//! refused too, and the kernel releases the lock when the process dies (no stale-lock cleanup to get
//! wrong). Advisory locks are unreliable on some network filesystems: keep the audit directory on a
//! local disk. A process that does not go through this crate can ignore the lock.

use crate::error::AuditError;
use crate::fsutil::{private_open, sync_dir};
use rustix::fs::{flock, FlockOperation};
use rustix::io::Errno;
use std::fs::File;
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};

/// An acquired lock. Dropping it releases the lock.
#[derive(Debug)]
pub struct FileLock {
    file: File,
    path: PathBuf,
}

impl FileLock {
    /// Takes the exclusive lock on `lock_path`, creating the file (durably) if needed.
    pub fn acquire(lock_path: &Path) -> Result<FileLock, AuditError> {
        let existed = lock_path.exists();
        let mut file = private_open(false)
            .read(true)
            .open(lock_path)
            .map_err(|e| AuditError::io(lock_path, e))?;
        if !existed {
            file.sync_all().map_err(|e| AuditError::io(lock_path, e))?;
            if let Some(parent) = lock_path.parent() {
                sync_dir(parent).map_err(|e| AuditError::io(parent, e))?;
            }
        }
        match flock(&file, FlockOperation::NonBlockingLockExclusive) {
            Ok(()) => {}
            Err(Errno::WOULDBLOCK) => {
                let mut holder = String::new();
                let _ = file.read_to_string(&mut holder);
                let holder = holder.trim();
                return Err(AuditError::Locked {
                    path: lock_path.to_path_buf(),
                    holder: (!holder.is_empty()).then(|| holder.chars().take(64).collect()),
                });
            }
            Err(e) => return Err(AuditError::io(lock_path, e.into())),
        }
        // Diagnostics only (the lock, not the content, is the authority). Best effort.
        let _ = file
            .set_len(0)
            .and_then(|()| file.seek(SeekFrom::Start(0)).map(|_| ()))
            .and_then(|()| file.write_all(format!("pid {}\n", std::process::id()).as_bytes()));
        Ok(FileLock {
            file,
            path: lock_path.to_path_buf(),
        })
    }

    /// The lock file's path.
    pub fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for FileLock {
    fn drop(&mut self) {
        let _ = flock(&self.file, FlockOperation::Unlock);
    }
}
