//! Small filesystem helpers shared by the visual, capture and evidence modules.

use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

static TMP_COUNTER: AtomicU64 = AtomicU64::new(0);

/// Writes `bytes` to `path` atomically: the data goes to a sibling temp file which is fsynced
/// and then renamed over the destination, so a reader (or a crash) never observes a partial
/// file. Parent directories are created. The temp file is removed if the write fails.
pub fn write_atomic(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let parent = match path.parent() {
        Some(p) if !p.as_os_str().is_empty() => p.to_path_buf(),
        _ => PathBuf::from("."),
    };
    std::fs::create_dir_all(&parent)?;
    let file_name = path
        .file_name()
        .ok_or_else(|| {
            std::io::Error::new(std::io::ErrorKind::InvalidInput, "path has no file name")
        })?
        .to_string_lossy()
        .into_owned();
    let n = TMP_COUNTER.fetch_add(1, Ordering::Relaxed);
    let tmp = parent.join(format!(".{file_name}.tmp.{}.{n}", std::process::id()));
    let result = (|| {
        let mut f = std::fs::File::create(&tmp)?;
        f.write_all(bytes)?;
        f.sync_all()?;
        std::fs::rename(&tmp, path)
    })();
    if result.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    result
}

/** Manifest paths are slash-separated, relative, and canonical; backslashes never mean paths. */
pub(crate) fn validate_relative_path(path: &str) -> std::io::Result<()> {
    if path.is_empty()
        || path.contains('\\')
        || path.chars().any(char::is_control)
        || path
            .split('/')
            .any(|p| p.is_empty() || p == "." || p == ".." || p.contains(':'))
    {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            "non-canonical evidence path",
        ));
    }
    Ok(())
}

/// On Unix, open each relative path component without following symlinks. A non-regular
/// final entry (including a FIFO) is rejected; the descriptor itself is checked before reading.
#[cfg(unix)]
pub(crate) fn open_regular_inside(dir: &Path, relative: &str) -> std::io::Result<std::fs::File> {
    use rustix::fs::{open, openat, Mode, OFlags};
    validate_relative_path(relative)?;
    let directory_flags = OFlags::RDONLY | OFlags::DIRECTORY | OFlags::NOFOLLOW | OFlags::CLOEXEC;
    let mut parent = open(dir, directory_flags, Mode::empty())?;
    let mut parts = relative.split('/').peekable();
    while let Some(part) = parts.next() {
        if parts.peek().is_some() {
            parent = openat(&parent, part, directory_flags, Mode::empty())?;
        } else {
            let f = openat(
                &parent,
                part,
                OFlags::RDONLY | OFlags::NOFOLLOW | OFlags::NONBLOCK | OFlags::CLOEXEC,
                Mode::empty(),
            )?;
            let file = std::fs::File::from(f);
            if !file.metadata()?.is_file() {
                return Err(std::io::Error::new(
                    std::io::ErrorKind::InvalidData,
                    "not a regular evidence file",
                ));
            }
            return Ok(file);
        }
    }
    unreachable!("validated non-empty path")
}

/// Portable fallback validates each component, including the root. Linux/Unix uses openat
/// above to prevent component substitution between path checks and opening.
#[cfg(not(unix))]
pub(crate) fn open_regular_inside(dir: &Path, relative: &str) -> std::io::Result<std::fs::File> {
    validate_relative_path(relative)?;
    let mut path = dir.to_path_buf();
    let root = std::fs::symlink_metadata(&path)?;
    if root.file_type().is_symlink() || !root.is_dir() {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            "not an evidence directory",
        ));
    }
    let mut parts = relative.split('/').peekable();
    while let Some(part) = parts.next() {
        path.push(part);
        let meta = std::fs::symlink_metadata(&path)?;
        let expected = if parts.peek().is_some() {
            meta.is_dir()
        } else {
            meta.is_file()
        };
        if !expected || meta.file_type().is_symlink() {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                "unsafe evidence path",
            ));
        }
    }
    let file = std::fs::File::open(path)?;
    if !file.metadata()?.is_file() {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            "not a regular evidence file",
        ));
    }
    Ok(file)
}

pub(crate) fn read_bounded_inside(
    dir: &Path,
    relative: &str,
    limit: u64,
) -> std::io::Result<Vec<u8>> {
    use std::io::Read;
    let file = open_regular_inside(dir, relative)?;
    if file.metadata()?.len() > limit {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            "evidence file exceeds limit",
        ));
    }
    let mut bytes = Vec::new();
    file.take(limit + 1).read_to_end(&mut bytes)?;
    if bytes.len() as u64 > limit {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            "evidence file exceeds limit",
        ));
    }
    Ok(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn writes_and_replaces_without_leaving_temp_files() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("a/b/file.bin");
        write_atomic(&p, b"one").unwrap();
        write_atomic(&p, b"two").unwrap();
        assert_eq!(std::fs::read(&p).unwrap(), b"two");
        let names: Vec<_> = std::fs::read_dir(p.parent().unwrap())
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        assert_eq!(names, vec!["file.bin".to_string()]);
    }

    #[test]
    fn failure_cleans_up_and_reports_error() {
        let dir = tempfile::tempdir().unwrap();
        // Destination is an existing non-empty directory: rename must fail.
        let dest = dir.path().join("d");
        std::fs::create_dir_all(dest.join("child")).unwrap();
        assert!(write_atomic(&dest, b"x").is_err());
        let leftovers: Vec<_> = std::fs::read_dir(dir.path())
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .filter(|n| n.contains(".tmp."))
            .collect();
        assert!(leftovers.is_empty(), "temp file leaked: {leftovers:?}");
    }
}
