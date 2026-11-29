//! Token storage: one JSON file, 0600, in a 0700 directory, replaced atomically. No token ever reaches a log line or an
//! error message. (An OS keyring or a kleis-sealed store would sit behind this same `Store` interface; neither is wired
//! yet, see docs/auth/device-flow.md.)

use crate::device::{Error, Tokens};
use std::io::Write;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone)]
pub struct Store {
    dir: PathBuf,
}

#[derive(serde::Serialize, serde::Deserialize)]
struct File {
    issuer: String,
    client_id: String,
    tokens: Tokens,
}

impl Store {
    pub fn at(dir: impl Into<PathBuf>) -> Self {
        Store { dir: dir.into() }
    }

    pub fn default_location() -> Result<Self, Error> {
        if let Some(d) = std::env::var_os("WEBFOLD_CONFIG_DIR").filter(|d| !d.is_empty()) {
            return Ok(Store::at(d));
        }
        if let Some(x) = std::env::var_os("XDG_CONFIG_HOME").filter(|d| !d.is_empty()) {
            return Ok(Store::at(PathBuf::from(x).join("webfold")));
        }
        let home =
            std::env::var_os("HOME").ok_or_else(|| Error::Store("HOME is not set".into()))?;
        Ok(Store::at(
            PathBuf::from(home).join(".config").join("webfold"),
        ))
    }

    pub fn path(&self) -> PathBuf {
        self.dir.join("auth.json")
    }

    fn lock_path(&self) -> PathBuf {
        self.dir.join("auth.lock")
    }

    /// Stored tokens for this issuer and client, or None (also None when the file is for another issuer).
    pub fn load(&self, issuer: &str, client_id: &str) -> Result<Option<Tokens>, Error> {
        let raw = match std::fs::read(self.path()) {
            Ok(r) => r,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(Error::Store(format!("read: {}", e.kind()))),
        };
        let f: File = serde_json::from_slice(&raw)
            .map_err(|_| Error::Store("auth.json is not valid; run webfold login again".into()))?;
        Ok((f.issuer == issuer && f.client_id == client_id).then_some(f.tokens))
    }

    pub fn save(&self, issuer: &str, client_id: &str, tokens: &Tokens) -> Result<(), Error> {
        self.ensure_dir()?;
        let body = serde_json::to_vec(&File {
            issuer: issuer.into(),
            client_id: client_id.into(),
            tokens: tokens.clone(),
        })
        .map_err(|_| Error::Store("encode".into()))?;
        let tmp = self
            .dir
            .join(format!("auth.json.{}.tmp", std::process::id()));
        let res = (|| -> std::io::Result<()> {
            let mut f = open_private(&tmp)?;
            f.write_all(&body)?;
            f.sync_all()?;
            std::fs::rename(&tmp, self.path())
        })();
        if res.is_err() {
            let _ = std::fs::remove_file(&tmp);
        }
        res.map_err(|e| Error::Store(format!("write: {}", e.kind())))
    }

    pub fn delete(&self) -> Result<bool, Error> {
        match std::fs::remove_file(self.path()) {
            Ok(()) => Ok(true),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(false),
            Err(e) => Err(Error::Store(format!("delete: {}", e.kind()))),
        }
    }

    fn ensure_dir(&self) -> Result<(), Error> {
        std::fs::create_dir_all(&self.dir)
            .map_err(|e| Error::Store(format!("mkdir: {}", e.kind())))?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&self.dir, std::fs::Permissions::from_mode(0o700))
                .map_err(|e| Error::Store(format!("chmod: {}", e.kind())))?;
        }
        Ok(())
    }

    /// Serialise refreshes across processes: rotating refresh tokens must not be spent twice. A lock older than 30 s is stale.
    pub fn lock(&self) -> Result<Lock, Error> {
        self.ensure_dir()?;
        let p = self.lock_path();
        for _ in 0..100 {
            match std::fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&p)
            {
                Ok(_) => return Ok(Lock(p)),
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
                    let stale = std::fs::metadata(&p)
                        .and_then(|m| m.modified())
                        .ok()
                        .and_then(|t| t.elapsed().ok())
                        .is_some_and(|age| age.as_secs() > 30);
                    if stale {
                        let _ = std::fs::remove_file(&p);
                    } else {
                        std::thread::sleep(std::time::Duration::from_millis(100));
                    }
                }
                Err(e) => return Err(Error::Store(format!("lock: {}", e.kind()))),
            }
        }
        Err(Error::Store(
            "another webfold process holds the sign-in lock".into(),
        ))
    }
}

pub struct Lock(PathBuf);
impl Drop for Lock {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

#[cfg(unix)]
fn open_private(p: &Path) -> std::io::Result<std::fs::File> {
    use std::os::unix::fs::OpenOptionsExt;
    std::fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .mode(0o600)
        .open(p)
}
#[cfg(not(unix))]
fn open_private(p: &Path) -> std::io::Result<std::fs::File> {
    std::fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .open(p)
}
