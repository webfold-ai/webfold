// Adapted from lexmount/moli (MIT OR Apache-2.0). Original copyright Moli contributors.
//! Import cookies from a local Chrome or Firefox profile.
//!
//! Reads the browser's SQLite cookie store through a copy, so the live database is never opened
//! in place and a running browser is not disturbed. Returns plain cookie records.
//!
//! Scope of this port: cookies only. Chrome encrypted values decrypt in three ways:
//! - AES-128-CBC `v10`/`v11` with the Linux (`peanuts`, Secret Service via `secret-tool`) or macOS
//!   (Keychain via `security`) password, through [`import_chrome_cookies_for_platform`];
//! - AES-256-GCM `v10`/`v11`/`v20` with a caller-supplied raw key, through
//!   [`import_chrome_cookies`].
//!
//! Windows DPAPI over `Local State` and the v20 app-bound key are not acquired; they return errors.
//! Local storage and IndexedDB are not ported.

#![cfg(feature = "native")]

mod chrome;
mod crypto;
mod firefox;
mod keyring;

use std::{
    fs,
    io::ErrorKind,
    path::{Path, PathBuf},
    process,
    sync::atomic::{AtomicU64, Ordering},
};

use anyhow::{Context, Result};
use rusqlite::{Connection, OpenFlags};

pub use chrome::{
    import_chrome_cookies, import_chrome_cookies_for_platform, import_chrome_cookies_with,
    CbcPlatform, ChromeKeyMaterial,
};
pub use firefox::import_firefox_cookies;
pub use keyring::{ChromiumBrowser, KeyringPassword, MacKeychain, SecretTool};

/// One imported cookie. Field names and meanings match `cdp::cookies::Cookie` (the webfold jar's
/// record). That type is `pub(super)` inside `cdp`, so it cannot be named from here; convert
/// field-for-field when feeding a jar.
#[derive(Clone, Debug, PartialEq)]
pub struct ImportedCookie {
    pub name: String,
    pub value: String,
    /// Lower-case host. A leading dot marks a domain cookie (`.example.com`).
    pub domain: String,
    pub path: String,
    /// Seconds since the Unix epoch; `-1.0` for a session cookie.
    pub expires: f64,
    pub http_only: bool,
    pub secure: bool,
    /// `"Strict"`, `"Lax"` or `"None"`; `None` when the browser recorded no value.
    pub same_site: Option<String>,
}

/// Firefox and Chrome both store SameSite as 0 none, 1 lax, 2 strict. Anything else (Chrome's -1
/// "unspecified") maps to `None`.
fn same_site_name(code: i64) -> Option<String> {
    match code {
        0 => Some("None".into()),
        1 => Some("Lax".into()),
        2 => Some("Strict".into()),
        _ => None,
    }
}

/// A temporary directory removed on drop.
struct ScratchDir(PathBuf);

impl ScratchDir {
    fn new(label: &str) -> Result<Self> {
        static COUNTER: AtomicU64 = AtomicU64::new(0);
        let path = std::env::temp_dir().join(format!(
            "webfold-cookie-import-{label}-{}-{}",
            process::id(),
            COUNTER.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&path)
            .with_context(|| format!("failed to create scratch directory `{}`", path.display()))?;
        Ok(Self(path))
    }
}

impl Drop for ScratchDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// A read-only copy of a SQLite database plus its WAL companions. The copy is taken so that WAL
/// content not yet checkpointed is still visible, and the browser's file is never written.
/// This is not an online-backup transaction: the source should be quiet while it is copied.
pub(super) struct SqliteSnapshot {
    // Declared first so the connection closes before the scratch directory is removed.
    connection: Connection,
    _dir: ScratchDir,
}

impl SqliteSnapshot {
    pub(super) fn open(source: &Path, label: &str) -> Result<Self> {
        let dir = ScratchDir::new("snapshot")?;
        let database = dir.0.join("database.sqlite");
        fs::copy(source, &database)
            .with_context(|| format!("failed to snapshot {label} `{}`", source.display()))?;
        for suffix in ["-wal", "-shm"] {
            let companion = companion_path(source, suffix);
            match fs::copy(&companion, dir.0.join(format!("database.sqlite{suffix}"))) {
                Ok(_) => {}
                Err(error) if error.kind() == ErrorKind::NotFound => {}
                Err(error) => {
                    return Err(error).with_context(|| {
                        format!("failed to snapshot {label} `{}`", companion.display())
                    });
                }
            }
        }
        let connection = Connection::open_with_flags(&database, OpenFlags::SQLITE_OPEN_READ_ONLY)
            .with_context(|| format!("failed to open {label} snapshot"))?;
        Ok(Self {
            connection,
            _dir: dir,
        })
    }

    pub(super) fn connection(&self) -> &Connection {
        &self.connection
    }
}

fn companion_path(source: &Path, suffix: &str) -> PathBuf {
    let mut companion = source.as_os_str().to_owned();
    companion.push(suffix);
    companion.into()
}

#[cfg(test)]
mod tests;
