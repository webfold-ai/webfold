//! A persistent browser profile: the session state a login produced, kept across processes.
//!
//! A profile is a directory holding the cookies and the `localStorage` of the default browser context. [`Profile::open`]
//! takes an exclusive lock on it, so two processes cannot write the same profile; the lock is
//! released when the process exits, however it exits. Writes are atomic (temp file, then rename),
//! the file is versioned, and cookies that expired while the profile sat on disk are dropped when
//! it is loaded.
//!
//! With the `secrets` feature and `WEBFOLD_PROFILE_SEED_FILE` (or `WEBFOLD_PROFILE_SEED`) set, the
//! cookies are sealed at rest with kleis's seal (keystream + HMAC); a profile written under a seed is
//! refused without it, and vice versa, rather than silently downgraded. Session tokens are
//! credentials, so an operator who stores profiles for other people should set a seed.
//!
//! Cookies are kept in the CDP `Network.Cookie` shape, `localStorage` as origin → key → value; together they are what
//! Playwright's `storageState` holds (cookies and per-origin localStorage).
//!
//! The lock, the atomic write and the load-time expiry filter follow `moli-browser-profile` and
//! `moli-cookie-cache` (github.com/lexmount/moli, Apache-2.0 OR MIT), reworked here onto webfold's
//! cookie jar and error style. See NOTICE.

use crate::engine::LocalStorageSnapshot;
use serde_json::{json, Value};
use std::fs::{self, File, OpenOptions, TryLockError};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Mutex;

const FILE: &str = "cookies.json";
const LOCK: &str = ".lock";
const WORKERS: &str = "serviceworkers.json";
const VERSION: u64 = 1;

/// An open profile. Holds the profile lock for as long as it lives.
pub struct Profile {
    dir: PathBuf,
    _lock: File,
    seed: Option<Vec<u8>>,
    /// The cookies and storage as last loaded or stored; storing an equal set writes nothing.
    current: Mutex<(Vec<Value>, LocalStorageSnapshot)>,
    /// The service worker registrations of the default context, `(scope, script)`.
    workers: Mutex<Vec<(String, String)>>,
}

impl Profile {
    /// Open (creating it if needed) the profile at `dir` and lock it. The seal seed, if any, comes from the
    /// environment (see the module docs).
    pub fn open(dir: &Path) -> Result<Self, String> {
        Self::open_with_seed(dir, seed_from_env()?)
    }

    pub fn open_with_seed(dir: &Path, seed: Option<Vec<u8>>) -> Result<Self, String> {
        fs::create_dir_all(dir).map_err(|e| format!("profile dir {}: {e}", dir.display()))?;
        restrict(dir, 0o700);
        let lock = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(dir.join(LOCK))
            .map_err(|e| format!("profile lock {}: {e}", dir.join(LOCK).display()))?;
        match lock.try_lock() {
            Ok(()) => {}
            Err(TryLockError::WouldBlock) => {
                return Err(format!(
                    "profile {} is already in use by another process",
                    dir.display()
                ))
            }
            Err(TryLockError::Error(e)) => return Err(format!("profile lock: {e}")),
        }
        let profile = Self {
            dir: dir.to_path_buf(),
            _lock: lock,
            seed,
            current: Mutex::new((Vec::new(), LocalStorageSnapshot::new())),
            workers: Mutex::new(Vec::new()),
        };
        let loaded = profile.read()?;
        let worker_path = dir.join(WORKERS);
        if worker_path
            .try_exists()
            .map_err(|_| "profile worker lookup failed")?
        {
            let text =
                fs::read_to_string(&worker_path).map_err(|_| "profile worker read failed")?;
            let text = if let Some(seed) = &profile.seed {
                if let Some(hex) = text.strip_prefix("webfold-profile v1 sealed\n") {
                    open_sealed(seed, hex.trim(), "profile:workers")?
                } else {
                    // Previous sealed profiles stored registrations in a separate plain file.
                    // Upgrade only after the primary profile was successfully opened.
                    let _: Vec<Value> =
                        serde_json::from_str(&text).map_err(|_| "invalid registrations")?;
                    write_atomically(&worker_path, &seal(seed, &text, "profile:workers")?)?;
                    text
                }
            } else if text.starts_with("webfold-profile ") {
                return Err("worker registrations require the profile seed".into());
            } else {
                text
            };
            if let Ok(Value::Array(items)) = serde_json::from_str::<Value>(&text) {
                let list = items
                    .iter()
                    .filter_map(|i| {
                        Some((
                            i["scope"].as_str()?.to_string(),
                            i["script"].as_str()?.to_string(),
                        ))
                    })
                    .collect();
                *profile
                    .workers
                    .lock()
                    .map_err(|_| "profile state poisoned")? = list;
            }
        }
        *profile
            .current
            .lock()
            .map_err(|_| "profile state poisoned")? = loaded;
        Ok(profile)
    }

    /// The service worker registrations kept for the default context.
    pub fn service_workers(&self) -> Vec<(String, String)> {
        self.workers.lock().map(|w| w.clone()).unwrap_or_default()
    }

    /// Replace the stored registrations. Writes only when they changed.
    pub fn store_service_workers(&self, list: Vec<(String, String)>) -> Result<(), String> {
        let mut current = self.workers.lock().map_err(|_| "profile state poisoned")?;
        if *current == list {
            return Ok(());
        }
        let body = Value::Array(
            list.iter()
                .map(|(scope, script)| json!({"scope": scope, "script": script}))
                .collect(),
        )
        .to_string();
        let bytes = match &self.seed {
            None => body.into_bytes(),
            Some(seed) => seal(seed, &body, "profile:workers")?,
        };
        write_atomically(&self.dir.join(WORKERS), &bytes)?;
        *current = list;
        Ok(())
    }

    /// The stored cookies that have not expired.
    pub fn cookies(&self) -> Vec<Value> {
        self.current.lock().map(|c| c.0.clone()).unwrap_or_default()
    }

    /// The stored `localStorage`, origin → key → value.
    pub fn local_storage(&self) -> LocalStorageSnapshot {
        self.current.lock().map(|c| c.1.clone()).unwrap_or_default()
    }

    /// Replace the stored cookies (the stored `localStorage` stays). Writes only when the set changed. A failed write
    /// leaves the previous file intact.
    pub fn store(&self, cookies: Vec<Value>) -> Result<(), String> {
        let storage = self.local_storage();
        self.store_state(cookies, storage)
    }

    /// Replace the stored `localStorage` (the stored cookies stay).
    pub fn store_local_storage(&self, storage: LocalStorageSnapshot) -> Result<(), String> {
        let cookies = self.cookies();
        self.store_state(cookies, storage)
    }

    /// Replace both. Writes only when something changed.
    pub fn store_state(
        &self,
        cookies: Vec<Value>,
        storage: LocalStorageSnapshot,
    ) -> Result<(), String> {
        let mut current = self.current.lock().map_err(|_| "profile state poisoned")?;
        if current.0 == cookies && current.1 == storage {
            return Ok(());
        }
        let body =
            json!({ "version": VERSION, "cookies": cookies, "local_storage": storage }).to_string();
        let bytes = match &self.seed {
            None => format!("webfold-profile v{VERSION} plain\n{body}").into_bytes(),
            Some(seed) => seal(seed, &body, "profile:cookies")?,
        };
        write_atomically(&self.dir.join(FILE), &bytes)?;
        *current = (cookies, storage);
        Ok(())
    }

    fn read(&self) -> Result<(Vec<Value>, LocalStorageSnapshot), String> {
        let path = self.dir.join(FILE);
        let bytes = match fs::read(&path) {
            Ok(b) if b.is_empty() => return Ok(Default::default()),
            Ok(b) => b,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Default::default()),
            Err(e) => return Err(format!("profile read {}: {e}", path.display())),
        };
        let text = String::from_utf8(bytes).map_err(|_| "profile file is not text".to_string())?;
        let (header, rest) = text.split_once('\n').ok_or("profile file has no header")?;
        let body = match (header.rsplit(' ').next(), &self.seed) {
            (Some("plain"), None) => rest.to_string(),
            (Some("sealed"), Some(seed)) => open_sealed(seed, rest.trim(), "profile:cookies")?,
            (Some("sealed"), None) => {
                return Err("profile is sealed: set WEBFOLD_PROFILE_SEED_FILE".into())
            }
            (Some("plain"), Some(_)) => {
                return Err(
                    "profile was written without a seed; refusing to read it as sealed. \
                            Remove the seed or the profile"
                        .into(),
                )
            }
            _ => return Err("unrecognised profile header".into()),
        };
        let doc: Value = serde_json::from_str(&body).map_err(|e| format!("profile parse: {e}"))?;
        if doc["version"].as_u64() != Some(VERSION) {
            return Err(format!(
                "profile version {} is not supported",
                doc["version"]
            ));
        }
        let now = now_secs();
        let cookies = doc["cookies"]
            .as_array()
            .map(|a| {
                a.iter()
                    .filter(|c| {
                        // `expires` is -1 for a session cookie.
                        c["expires"].as_f64().map_or(true, |e| e < 0.0 || e > now)
                    })
                    .cloned()
                    .collect()
            })
            .unwrap_or_default();
        let storage = serde_json::from_value(doc["local_storage"].clone()).unwrap_or_default();
        Ok((cookies, storage))
    }
}

fn seed_from_env() -> Result<Option<Vec<u8>>, String> {
    let seed = match std::env::var_os("WEBFOLD_PROFILE_SEED_FILE") {
        Some(f) => Some(fs::read(&f).map_err(|e| format!("profile seed file: {e}"))?),
        None => std::env::var("WEBFOLD_PROFILE_SEED")
            .ok()
            .map(String::into_bytes),
    };
    match seed {
        Some(s) if s.is_empty() => Err("profile seed is empty".into()),
        other => Ok(other),
    }
}

#[cfg(feature = "secrets")]
fn seal(seed: &[u8], body: &str, domain: &str) -> Result<Vec<u8>, String> {
    let mut nonce = [0u8; 16];
    File::open("/dev/urandom")
        .and_then(|mut f| std::io::Read::read_exact(&mut f, &mut nonce))
        .map_err(|e| format!("kernel CSPRNG (/dev/urandom): {e}"))?;
    let sealed = kleis::Seal::from_seed(seed).seal(domain, body.as_bytes(), &nonce);
    Ok(format!("webfold-profile v{VERSION} sealed\n{sealed}\n").into_bytes())
}

#[cfg(not(feature = "secrets"))]
fn seal(_: &[u8], _: &str, _: &str) -> Result<Vec<u8>, String> {
    Err("sealed profiles need the `secrets` feature".into())
}

#[cfg(feature = "secrets")]
fn open_sealed(seed: &[u8], hex: &str, domain: &str) -> Result<String, String> {
    let plain = kleis::Seal::from_seed(seed)
        .open(domain, hex)
        .ok_or("profile does not open: wrong seed or tampered file")?;
    String::from_utf8(plain).map_err(|_| "profile is not text".to_string())
}

#[cfg(not(feature = "secrets"))]
fn open_sealed(_: &[u8], _: &str, _: &str) -> Result<String, String> {
    Err("sealed profiles need the `secrets` feature".into())
}

fn now_secs() -> f64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs_f64())
        .unwrap_or(0.0)
}

static TMP: AtomicU64 = AtomicU64::new(0);

fn write_atomically(path: &Path, bytes: &[u8]) -> Result<(), String> {
    let tmp = path.with_file_name(format!(
        ".{}.{}.{}.tmp",
        path.file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("profile"),
        std::process::id(),
        TMP.fetch_add(1, Ordering::Relaxed)
    ));
    let result = (|| -> std::io::Result<()> {
        let mut f = OpenOptions::new().create_new(true).write(true).open(&tmp)?;
        restrict_file(&f);
        f.write_all(bytes)?;
        f.sync_all()?;
        fs::rename(&tmp, path)
    })();
    if let Err(e) = result {
        let _ = fs::remove_file(&tmp);
        return Err(format!("profile write {}: {e}", path.display()));
    }
    Ok(())
}

#[cfg(unix)]
fn restrict(dir: &Path, mode: u32) {
    use std::os::unix::fs::PermissionsExt;
    let _ = fs::set_permissions(dir, fs::Permissions::from_mode(mode));
}
#[cfg(not(unix))]
fn restrict(_: &Path, _: u32) {}

#[cfg(unix)]
fn restrict_file(f: &File) {
    use std::os::unix::fs::PermissionsExt;
    let _ = f.set_permissions(fs::Permissions::from_mode(0o600));
}
#[cfg(not(unix))]
fn restrict_file(_: &File) {}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmp(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("webfold-profile-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        d
    }

    fn cookie(name: &str, expires: f64) -> Value {
        json!({"name": name, "value": "v", "domain": "example.com", "path": "/", "expires": expires})
    }

    #[test]
    fn round_trips_and_drops_expired_on_load() {
        let d = tmp("rt");
        let p = Profile::open_with_seed(&d, None).unwrap();
        let future = now_secs() + 3600.0;
        p.store(vec![
            cookie("session", -1.0),
            cookie("live", future),
            cookie("old", 1.0),
        ])
        .unwrap();
        drop(p);
        let p = Profile::open_with_seed(&d, None).unwrap();
        let names: Vec<_> = p
            .cookies()
            .iter()
            .map(|c| c["name"].as_str().unwrap().to_string())
            .collect();
        assert_eq!(names, ["session", "live"]);
        let _ = fs::remove_dir_all(&d);
    }

    #[test]
    fn local_storage_round_trips_and_cookies_and_storage_do_not_clobber_each_other() {
        let d = tmp("ls");
        let p = Profile::open_with_seed(&d, None).unwrap();
        let mut ls = LocalStorageSnapshot::new();
        ls.entry("https://a.test".into())
            .or_default()
            .insert("token".into(), "T".into());
        p.store_local_storage(ls.clone()).unwrap();
        p.store(vec![cookie("sid", -1.0)]).unwrap();
        drop(p);
        let p = Profile::open_with_seed(&d, None).unwrap();
        assert_eq!(p.local_storage(), ls);
        assert_eq!(p.cookies().len(), 1);
        let _ = fs::remove_dir_all(&d);
    }

    #[test]
    fn a_second_opener_is_refused_until_the_first_drops() {
        let d = tmp("lock");
        let first = Profile::open_with_seed(&d, None).unwrap();
        let err = Profile::open_with_seed(&d, None).err().unwrap();
        assert!(err.contains("already in use"), "{err}");
        drop(first);
        assert!(Profile::open_with_seed(&d, None).is_ok());
        let _ = fs::remove_dir_all(&d);
    }

    #[test]
    fn an_unchanged_set_writes_nothing() {
        let d = tmp("nochange");
        let p = Profile::open_with_seed(&d, None).unwrap();
        p.store(vec![cookie("a", -1.0)]).unwrap();
        let mtime = fs::metadata(d.join(FILE)).unwrap().modified().unwrap();
        std::thread::sleep(std::time::Duration::from_millis(20));
        p.store(vec![cookie("a", -1.0)]).unwrap();
        assert_eq!(
            fs::metadata(d.join(FILE)).unwrap().modified().unwrap(),
            mtime
        );
        let _ = fs::remove_dir_all(&d);
    }

    #[cfg(feature = "secrets")]
    #[test]
    fn sealed_profiles_hide_values_and_refuse_the_wrong_seed_or_none() {
        let d = tmp("sealed");
        let seed = b"profile-seed-0123456789".to_vec();
        let p = Profile::open_with_seed(&d, Some(seed.clone())).unwrap();
        let mut c = cookie("sid", -1.0);
        c["value"] = json!("TOP-SECRET-SESSION-TOKEN");
        p.store(vec![c]).unwrap();
        drop(p);
        let raw = fs::read_to_string(d.join(FILE)).unwrap();
        assert!(!raw.contains("TOP-SECRET") && !raw.contains("example.com"));
        assert!(
            Profile::open_with_seed(&d, Some(seed))
                .unwrap()
                .cookies()
                .len()
                == 1
        );
        assert!(
            Profile::open_with_seed(&d, Some(b"other-seed-0123456789".to_vec()))
                .err()
                .unwrap()
                .contains("wrong seed")
        );
        assert!(Profile::open_with_seed(&d, None)
            .err()
            .unwrap()
            .contains("sealed"));
        let _ = fs::remove_dir_all(&d);
    }

    #[test]
    fn a_plain_profile_is_not_silently_read_under_a_seed() {
        let d = tmp("downgrade");
        Profile::open_with_seed(&d, None)
            .unwrap()
            .store(vec![cookie("a", -1.0)])
            .unwrap();
        let err = Profile::open_with_seed(&d, Some(b"seed-seed-seed-seed".to_vec()))
            .err()
            .unwrap();
        assert!(err.contains("without a seed"), "{err}");
        let _ = fs::remove_dir_all(&d);
    }
}
