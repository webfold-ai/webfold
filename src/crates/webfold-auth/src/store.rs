//! Token storage, best first:
//!
//! 1. **OS keyring** (macOS Keychain, Windows Credential Manager, Linux Secret Service) when the `keyring` feature is built and
//!    the keyring answers. The tokens never touch the disk.
//! 2. **kleis-sealed** (feature `kleis`, needs `WEBFOLD_KLEIS_DIR` and `WEBFOLD_KLEIS_SEED_FILE`/`WEBFOLD_KLEIS_SEED`, the
//!    same operator configuration as `webfold secret-put`): the tokens are sealed in the kleis credential store.
//! 3. **plain file**, the LABELLED LAST RESORT: a 0600 file in a 0700 directory, replaced atomically. `status` says so.
//!
//! `auth.json` always exists and says which backend holds the tokens; only the file backend keeps them in it. Tokens are never
//! logged or printed. `WEBFOLD_AUTH_STORE=keyring|kleis|file` forces one backend (and fails instead of falling back).

use crate::device::{Error, Tokens};
use std::io::Write;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Backend {
    Keyring,
    Kleis,
    File,
}

impl Backend {
    pub fn label(self) -> &'static str {
        match self {
            Backend::Keyring => "OS keyring",
            Backend::Kleis => "kleis-sealed store",
            Backend::File => {
                "plain 0600 file (last resort: tokens are readable by anything running as you)"
            }
        }
    }
}

#[derive(Debug, Clone, Copy)]
enum Choice {
    Auto,
    Fixed(Backend),
}

#[derive(Debug, Clone)]
pub struct Store {
    dir: PathBuf,
    choice: Choice,
}

fn default_backend() -> Backend {
    Backend::File
}

#[derive(serde::Serialize, serde::Deserialize)]
struct Meta {
    issuer: String,
    client_id: String,
    #[serde(default = "default_backend")]
    backend: Backend,
    /// Only the file backend keeps the tokens here.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    tokens: Option<Tokens>,
}

impl Store {
    /// A store pinned to the plain-file backend (tests, and callers that choose a directory themselves).
    pub fn at(dir: impl Into<PathBuf>) -> Self {
        Store {
            dir: dir.into(),
            choice: Choice::Fixed(Backend::File),
        }
    }

    /// The default location with automatic backend choice (or `WEBFOLD_AUTH_STORE`).
    pub fn default_location() -> Result<Self, Error> {
        let dir = if let Some(d) = std::env::var_os("WEBFOLD_CONFIG_DIR").filter(|d| !d.is_empty())
        {
            PathBuf::from(d)
        } else if let Some(x) = std::env::var_os("XDG_CONFIG_HOME").filter(|d| !d.is_empty()) {
            PathBuf::from(x).join("webfold")
        } else {
            let home =
                std::env::var_os("HOME").ok_or_else(|| Error::Store("HOME is not set".into()))?;
            PathBuf::from(home).join(".config").join("webfold")
        };
        let choice = match std::env::var("WEBFOLD_AUTH_STORE").ok().as_deref() {
            Some("keyring") => Choice::Fixed(Backend::Keyring),
            Some("kleis") => Choice::Fixed(Backend::Kleis),
            Some("file") => Choice::Fixed(Backend::File),
            _ => Choice::Auto,
        };
        Ok(Store { dir, choice })
    }

    pub fn path(&self) -> PathBuf {
        self.dir.join("auth.json")
    }

    fn lock_path(&self) -> PathBuf {
        self.dir.join("auth.lock")
    }

    fn read_meta(&self) -> Result<Option<Meta>, Error> {
        let raw = match std::fs::read(self.path()) {
            Ok(r) => r,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(Error::Store(format!("read: {}", e.kind()))),
        };
        serde_json::from_slice(&raw).map(Some).map_err(|_| {
            Error::Store("auth.json is not valid; run webfold auth login again".into())
        })
    }

    /// Which backend holds the stored tokens, if any.
    pub fn backend(&self) -> Option<Backend> {
        self.read_meta().ok().flatten().map(|m| m.backend)
    }

    /// Stored tokens for this issuer and client, or None (also None when the file is for another issuer).
    pub fn load(&self, issuer: &str, client_id: &str) -> Result<Option<Tokens>, Error> {
        let Some(m) = self.read_meta()? else {
            return Ok(None);
        };
        if m.issuer != issuer || m.client_id != client_id {
            return Ok(None);
        }
        match m.backend {
            Backend::File => Ok(m.tokens),
            Backend::Keyring => keyring_get(issuer, client_id),
            Backend::Kleis => kleis_get(issuer, client_id),
        }
    }

    pub fn save(&self, issuer: &str, client_id: &str, tokens: &Tokens) -> Result<(), Error> {
        let previous = self.read_meta().ok().flatten();
        let json = serde_json::to_string(tokens).map_err(|_| Error::Store("encode".into()))?;
        let order: Vec<Backend> = match self.choice {
            Choice::Fixed(b) => vec![b],
            Choice::Auto => vec![Backend::Keyring, Backend::Kleis, Backend::File],
        };
        let mut last = Error::Store("no token storage available".into());
        for b in order {
            let res = match b {
                Backend::Keyring => keyring_put(issuer, client_id, &json),
                Backend::Kleis => kleis_put(issuer, client_id, &json),
                Backend::File => Ok(()),
            };
            match res {
                Ok(()) => {
                    let meta = Meta {
                        issuer: issuer.into(),
                        client_id: client_id.into(),
                        backend: b,
                        tokens: (b == Backend::File).then(|| tokens.clone()),
                    };
                    self.write_meta(&meta)?;
                    // Moving to another backend: remove the secret the old one held.
                    if let Some(p) = previous.filter(|p| p.backend != b) {
                        forget(p.backend, &p.issuer, &p.client_id);
                    }
                    return Ok(());
                }
                Err(e) => last = e,
            }
        }
        Err(last)
    }

    fn write_meta(&self, meta: &Meta) -> Result<(), Error> {
        self.ensure_dir()?;
        let body = serde_json::to_vec(meta).map_err(|_| Error::Store("encode".into()))?;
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
        if let Ok(Some(m)) = self.read_meta() {
            forget(m.backend, &m.issuer, &m.client_id);
        }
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

fn account(issuer: &str, client_id: &str) -> String {
    format!("{issuer}|{client_id}")
}

fn forget(b: Backend, issuer: &str, client_id: &str) {
    match b {
        Backend::File => {}
        Backend::Keyring => keyring_delete(issuer, client_id),
        Backend::Kleis => kleis_delete(issuer, client_id),
    }
}

// ---- OS keyring --------------------------------------------------------------------------------------------------------

#[cfg(feature = "keyring")]
fn kr(issuer: &str, client_id: &str) -> Result<keyring::Entry, Error> {
    keyring::Entry::new("webfold-auth", &account(issuer, client_id))
        .map_err(|_| Error::Store("the OS keyring is not available".into()))
}
#[cfg(feature = "keyring")]
fn keyring_put(i: &str, c: &str, json: &str) -> Result<(), Error> {
    kr(i, c)?
        .set_password(json)
        .map_err(|_| Error::Store("the OS keyring refused the write".into()))
}
#[cfg(feature = "keyring")]
fn keyring_get(i: &str, c: &str) -> Result<Option<Tokens>, Error> {
    match kr(i, c)?.get_password() {
        Ok(s) => serde_json::from_str(&s).map(Some).map_err(|_| {
            Error::Store("the keyring entry is damaged; run webfold auth login again".into())
        }),
        Err(keyring::Error::NoEntry) => Ok(None),
        Err(_) => Err(Error::Store("the OS keyring could not be read".into())),
    }
}
#[cfg(feature = "keyring")]
fn keyring_delete(i: &str, c: &str) {
    if let Ok(e) = kr(i, c) {
        let _ = e.delete_credential();
    }
}
#[cfg(not(feature = "keyring"))]
fn keyring_put(_: &str, _: &str, _: &str) -> Result<(), Error> {
    Err(Error::Store("built without OS keyring support".into()))
}
#[cfg(not(feature = "keyring"))]
fn keyring_get(_: &str, _: &str) -> Result<Option<Tokens>, Error> {
    Err(Error::Store("built without OS keyring support".into()))
}
#[cfg(not(feature = "keyring"))]
fn keyring_delete(_: &str, _: &str) {}

// ---- kleis-sealed ------------------------------------------------------------------------------------------------------

#[cfg(feature = "kleis")]
fn kleis_open() -> Result<(kleis::CredentialStore, String, String), Error> {
    let dir = std::env::var_os("WEBFOLD_KLEIS_DIR")
        .map(PathBuf::from)
        .ok_or_else(|| Error::Store("WEBFOLD_KLEIS_DIR is not set".into()))?;
    let seed = match std::env::var_os("WEBFOLD_KLEIS_SEED_FILE") {
        Some(f) => {
            std::fs::read(&f).map_err(|_| Error::Store("cannot read the kleis seed file".into()))?
        }
        None => std::env::var("WEBFOLD_KLEIS_SEED")
            .map_err(|_| Error::Store("set WEBFOLD_KLEIS_SEED_FILE or WEBFOLD_KLEIS_SEED".into()))?
            .into_bytes(),
    };
    if seed.is_empty() {
        return Err(Error::Store("kleis seed is empty".into()));
    }
    let mut store = kleis::CredentialStore::open(&dir)
        .map_err(|_| Error::Store("cannot open the kleis store".into()))?;
    store.unseal(&seed);
    let tenant = std::env::var("WEBFOLD_KLEIS_TENANT").unwrap_or_else(|_| "default".into());
    Ok((store, tenant, String::new()))
}
#[cfg(feature = "kleis")]
fn kleis_path(i: &str, c: &str) -> String {
    use sha2::{Digest, Sha256};
    let h: String = Sha256::digest(account(i, c).as_bytes())
        .iter()
        .take(8)
        .map(|b| format!("{b:02x}"))
        .collect();
    format!("auth/webfold-{h}")
}
#[cfg(feature = "kleis")]
fn now() -> u64 {
    crate::device::now()
}
#[cfg(feature = "kleis")]
fn kleis_put(i: &str, c: &str, json: &str) -> Result<(), Error> {
    let (mut s, tenant, _) = kleis_open()?;
    match s.put_secret(&tenant, &kleis_path(i, c), json.as_bytes(), None, now()) {
        Ok(true) => Ok(()),
        Ok(false) => Err(Error::Store(
            "the kleis store is sealed (wrong seed)".into(),
        )),
        Err(_) => Err(Error::Store("the kleis store refused the write".into())),
    }
}
#[cfg(feature = "kleis")]
fn kleis_get(i: &str, c: &str) -> Result<Option<Tokens>, Error> {
    let (s, tenant, _) = kleis_open()?;
    match s.get_secret(&tenant, &kleis_path(i, c), now()) {
        Some(raw) => serde_json::from_slice(&raw).map(Some).map_err(|_| {
            Error::Store("the sealed entry is damaged; run webfold auth login again".into())
        }),
        None => Ok(None),
    }
}
#[cfg(feature = "kleis")]
fn kleis_delete(i: &str, c: &str) {
    if let Ok((mut s, tenant, _)) = kleis_open() {
        let _ = s.delete_secret(&tenant, &kleis_path(i, c));
    }
}
#[cfg(not(feature = "kleis"))]
fn kleis_put(_: &str, _: &str, _: &str) -> Result<(), Error> {
    Err(Error::Store("built without kleis support".into()))
}
#[cfg(not(feature = "kleis"))]
fn kleis_get(_: &str, _: &str) -> Result<Option<Tokens>, Error> {
    Err(Error::Store("built without kleis support".into()))
}
#[cfg(not(feature = "kleis"))]
fn kleis_delete(_: &str, _: &str) {}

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
