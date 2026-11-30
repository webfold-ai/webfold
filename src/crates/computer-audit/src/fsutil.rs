//! Durability and permission helpers, mirroring `kleis`'s `kvlog` rules: a new file or directory
//! is not durable until its directory entry is `fsync`ed; files are `0600`, directories `0700`.

use crate::error::AuditError;
use std::fs::{DirBuilder, File, OpenOptions};
use std::io;
use std::os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};

/// `fsync` a directory so a freshly created entry in it is durable.
pub(crate) fn sync_dir(dir: &Path) -> io::Result<()> {
    let d = if dir.as_os_str().is_empty() {
        Path::new(".")
    } else {
        dir
    };
    File::open(d)?.sync_all()
}

/// `create_dir_all` that creates every missing directory `0700` and makes each durable.
pub(crate) fn create_dir_all_private(dir: &Path) -> io::Result<()> {
    let mut missing: Vec<PathBuf> = Vec::new();
    let mut cur = dir;
    while !cur.as_os_str().is_empty() && !cur.exists() {
        missing.push(cur.to_path_buf());
        match cur.parent() {
            Some(p) => cur = p,
            None => break,
        }
    }
    if missing.is_empty() {
        return Ok(());
    }
    let mut b = DirBuilder::new();
    b.recursive(true);
    b.mode(0o700);
    b.create(dir)?;
    for d in missing.iter().rev() {
        sync_dir(d)?;
        if let Some(p) = d.parent() {
            sync_dir(p)?;
        }
    }
    Ok(())
}

/// Options for a `0600` file, created if missing.
pub(crate) fn private_open(append: bool) -> OpenOptions {
    let mut o = OpenOptions::new();
    o.create(true).mode(0o600);
    if append {
        o.append(true);
    } else {
        o.write(true);
    }
    o
}

/// Refuses a directory that group or others can write to (they could replace the log under us).
pub(crate) fn require_private_dir(dir: &Path) -> Result<(), AuditError> {
    let md = std::fs::metadata(dir).map_err(|e| AuditError::io(dir, e))?;
    let mode = md.permissions().mode();
    if mode & 0o022 != 0 {
        return Err(AuditError::InsecurePermissions {
            path: dir.to_path_buf(),
            mode,
        });
    }
    Ok(())
}

/// Refuses a secret file that group or others can read or write.
pub(crate) fn require_private_file(path: &Path) -> Result<(), AuditError> {
    let md = std::fs::metadata(path).map_err(|e| AuditError::io(path, e))?;
    let mode = md.permissions().mode();
    if mode & 0o077 != 0 {
        return Err(AuditError::InsecurePermissions {
            path: path.to_path_buf(),
            mode,
        });
    }
    Ok(())
}

/// Resolves a path that may not exist yet: canonicalises its deepest existing ancestor.
pub(crate) fn resolve(path: &Path) -> io::Result<PathBuf> {
    let mut tail = Vec::new();
    let mut cur = if path.is_relative() {
        std::env::current_dir()?.join(path)
    } else {
        path.to_path_buf()
    };
    while !cur.exists() {
        match (
            cur.file_name().map(std::ffi::OsStr::to_os_string),
            cur.parent(),
        ) {
            (Some(n), Some(p)) => {
                tail.push(n);
                cur = p.to_path_buf();
            }
            _ => break,
        }
    }
    let mut base = cur.canonicalize()?;
    for n in tail.into_iter().rev() {
        base.push(n);
    }
    Ok(base)
}

/// Whether two paths are on the same device (a volume-level restore would rewind both).
pub(crate) fn same_device(a: &Path, b: &Path) -> io::Result<bool> {
    let dev = |p: &Path| -> io::Result<u64> {
        let mut cur = resolve(p)?;
        while !cur.exists() {
            if !cur.pop() {
                break;
            }
        }
        Ok(std::fs::metadata(&cur)?.dev())
    };
    Ok(dev(a)? == dev(b)?)
}
