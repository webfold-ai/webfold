//! One append-only, `fsync`ed, locked, line-framed file: the primitive under both the event log and
//! the anchor series. The durability contract mirrors `kleis`'s `kvlog`:
//!
//! * every append is `write` + `sync_data` before it returns `Ok`; a record that returned `Err` is
//!   not part of the file (a partial write is truncated away), or the file is *poisoned* and
//!   refuses all further writes, because after a failed `fsync` the kernel's view is unknowable;
//! * a new file and its directory entry are made durable before first use;
//! * a torn (unterminated) final record is refused by default and removed only by the explicit
//!   repair path, which writes a report first. Damage anywhere else is never repaired.

use crate::error::AuditError;
use crate::fsutil::{create_dir_all_private, private_open, require_private_dir, sync_dir};
use crate::lock::FileLock;
use sha2::{Digest as _, Sha256};
use std::fs::{File, OpenOptions};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};

/// What a repair removed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RepairReport {
    /// The repaired file.
    pub file: PathBuf,
    /// The report written beside it.
    pub report_path: PathBuf,
    /// Where the torn record started (the file now ends here).
    pub offset: u64,
    /// How many bytes were removed.
    pub dropped_bytes: u64,
    /// SHA-256 of what was removed (the content itself is never copied into the report).
    pub dropped_sha256: String,
}

/// Failure injection for the unit tests of this crate.
#[cfg(test)]
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Fault {
    /// Write only this many bytes of the next append, then fail with ENOSPC.
    pub short_write: Option<usize>,
    /// Fail the next `sync_data`.
    pub fsync: bool,
    /// Fail the rollback `set_len` too.
    pub rollback: bool,
}

pub(crate) struct AppendFile {
    path: PathBuf,
    file: File,
    _lock: FileLock,
    len: u64,
    poisoned: bool,
    #[cfg(test)]
    pub(crate) fault: Fault,
}

/// The complete lines of `bytes` and the unterminated tail, if any.
pub(crate) struct Lines<'a> {
    /// `(offset, line without the newline)`.
    pub complete: Vec<(u64, &'a [u8])>,
    /// `(offset, length)` of a final fragment with no newline.
    pub torn: Option<(u64, u64)>,
}

pub(crate) fn split_lines(bytes: &[u8]) -> Lines<'_> {
    let mut complete = Vec::new();
    let mut pos = 0usize;
    while pos < bytes.len() {
        match bytes[pos..].iter().position(|b| *b == b'\n') {
            Some(nl) => {
                complete.push((pos as u64, &bytes[pos..pos + nl]));
                pos += nl + 1;
            }
            None => {
                return Lines {
                    complete,
                    torn: Some((pos as u64, (bytes.len() - pos) as u64)),
                }
            }
        }
    }
    Lines {
        complete,
        torn: None,
    }
}

impl AppendFile {
    /// Locks and opens `path` (creating it, its parent directory and the lock file as needed) and
    /// returns what it already contained. `existed` is false for a file created now.
    pub(crate) fn open(path: &Path) -> Result<(AppendFile, Vec<u8>, bool), AuditError> {
        let parent = path
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .map(Path::to_path_buf)
            .unwrap_or_else(|| PathBuf::from("."));
        create_dir_all_private(&parent).map_err(|e| AuditError::io(&parent, e))?;
        require_private_dir(&parent)?;
        let mut lock_name = path.as_os_str().to_os_string();
        lock_name.push(".lock");
        let lock = FileLock::acquire(Path::new(&lock_name))?;
        let existed = path.exists();
        let mut bytes = Vec::new();
        if existed {
            File::open(path)
                .and_then(|mut f| f.read_to_end(&mut bytes))
                .map_err(|e| AuditError::io(path, e))?;
        }
        let file = private_open(true)
            .open(path)
            .map_err(|e| AuditError::io(path, e))?;
        if !existed {
            file.sync_all().map_err(|e| AuditError::io(path, e))?;
            sync_dir(&parent).map_err(|e| AuditError::io(&parent, e))?;
        }
        Ok((
            AppendFile {
                path: path.to_path_buf(),
                file,
                _lock: lock,
                len: bytes.len() as u64,
                poisoned: false,
                #[cfg(test)]
                fault: Fault::default(),
            },
            bytes,
            existed,
        ))
    }

    pub(crate) fn path(&self) -> &Path {
        &self.path
    }

    pub(crate) fn is_poisoned(&self) -> bool {
        self.poisoned
    }

    /// Removes a torn tail that starts at `offset`: report first (durably), then truncate.
    pub(crate) fn repair_tail(
        &mut self,
        offset: u64,
        dropped: &[u8],
    ) -> Result<RepairReport, AuditError> {
        let mut name = self.path.as_os_str().to_os_string();
        name.push(".repair-report");
        let report_path = PathBuf::from(name);
        let digest = crate::util::hex(&Sha256::digest(dropped));
        let text = format!(
            "computer-audit-repair-report v1\nfile: {}\ntruncated_at_offset: {offset}\ndropped_bytes: {}\n\
             dropped_sha256: {digest}\nreason: torn final record (no terminating newline)\n---\n",
            self.path.display(),
            dropped.len()
        );
        {
            let mut r = private_open(true)
                .open(&report_path)
                .map_err(|e| AuditError::io(&report_path, e))?;
            r.write_all(text.as_bytes())
                .and_then(|()| r.sync_all())
                .map_err(|e| AuditError::io(&report_path, e))?;
        }
        if let Some(parent) = self.path.parent().filter(|p| !p.as_os_str().is_empty()) {
            sync_dir(parent).map_err(|e| AuditError::io(parent, e))?;
        }
        self.file
            .set_len(offset)
            .and_then(|()| self.file.sync_all())
            .map_err(|e| AuditError::io(&self.path, e))?;
        self.len = offset;
        Ok(RepairReport {
            file: self.path.clone(),
            report_path,
            offset,
            dropped_bytes: dropped.len() as u64,
            dropped_sha256: digest,
        })
    }

    /// Appends `buf` (whole records, each ending in `\n`) durably.
    pub(crate) fn append(&mut self, buf: &[u8]) -> Result<(), AuditError> {
        if self.poisoned {
            return Err(AuditError::Poisoned);
        }
        if let Err(e) = self.write(buf) {
            // Take the partial bytes back out so no half-record is left for later appends to bury;
            // if even that fails the file is in an unknown state: poison.
            if self.rollback().is_err() {
                self.poisoned = true;
            }
            return Err(AuditError::io(&self.path, e));
        }
        if let Err(e) = self.sync() {
            // After a failed fsync the page cache may have dropped the dirty pages: whether the
            // bytes are on disk is unknowable. Never continue as if it were fine.
            self.poisoned = true;
            return Err(AuditError::io(&self.path, e));
        }
        self.len += buf.len() as u64;
        Ok(())
    }

    fn write(&mut self, buf: &[u8]) -> io::Result<()> {
        #[cfg(test)]
        if let Some(n) = self.fault.short_write.take() {
            self.file.write_all(&buf[..n.min(buf.len())])?;
            return Err(io::Error::from_raw_os_error(28)); // ENOSPC
        }
        self.file.write_all(buf)
    }

    fn rollback(&mut self) -> io::Result<()> {
        #[cfg(test)]
        if self.fault.rollback {
            return Err(io::Error::other("injected rollback failure"));
        }
        self.file.set_len(self.len)?;
        self.file.sync_data()
    }

    fn sync(&mut self) -> io::Result<()> {
        #[cfg(test)]
        if std::mem::take(&mut self.fault.fsync) {
            return Err(io::Error::other("injected fsync failure"));
        }
        self.file.sync_data()
    }
}

/// Reads a whole file (for read-only verification), tolerating absence as `None`.
pub(crate) fn read_if_exists(path: &Path) -> Result<Option<Vec<u8>>, AuditError> {
    match OpenOptions::new().read(true).open(path) {
        Ok(mut f) => {
            let mut b = Vec::new();
            f.read_to_end(&mut b).map_err(|e| AuditError::io(path, e))?;
            Ok(Some(b))
        }
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(AuditError::io(path, e)),
    }
}
