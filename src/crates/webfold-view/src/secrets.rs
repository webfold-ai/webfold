//! Time-based one-time codes from secrets sealed in kleis.
//!
//! The store location and master seed are operator configuration, read from the environment and never from a
//! request argument: `WEBFOLD_KLEIS_DIR`, `WEBFOLD_KLEIS_SEED_FILE` (or `WEBFOLD_KLEIS_SEED`), and optionally
//! `WEBFOLD_KLEIS_TENANT` (default `default`). TOTP seeds live under `totp/<name>`; [`totp_code`] returns the current
//! code and never the seed, so it is safe to expose as a tool.

use crate::totp::Secret;
use std::path::PathBuf;

const PREFIX: &str = "totp/";

fn now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

fn open() -> Result<(kleis::CredentialStore, String), String> {
    let dir = std::env::var_os("WEBFOLD_KLEIS_DIR")
        .map(PathBuf::from)
        .ok_or("WEBFOLD_KLEIS_DIR is not set")?;
    let seed = match std::env::var_os("WEBFOLD_KLEIS_SEED_FILE") {
        Some(f) => std::fs::read(&f).map_err(|e| format!("seed file: {e}"))?,
        None => std::env::var("WEBFOLD_KLEIS_SEED")
            .map_err(|_| "set WEBFOLD_KLEIS_SEED_FILE or WEBFOLD_KLEIS_SEED")?
            .into_bytes(),
    };
    if seed.is_empty() {
        return Err("kleis seed is empty".into());
    }
    let mut store = kleis::CredentialStore::open(&dir).map_err(|e| format!("kleis open: {e}"))?;
    store.unseal(&seed);
    let tenant = std::env::var("WEBFOLD_KLEIS_TENANT").unwrap_or_else(|_| "default".into());
    Ok((store, tenant))
}

fn secret_path(name: &str) -> Result<String, String> {
    secret_path_with(PREFIX, name)
}

fn secret_path_with(prefix: &str, name: &str) -> Result<String, String> {
    let ok = !name.is_empty()
        && name.len() <= 128
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'@'));
    if ok {
        Ok(format!("{prefix}{name}"))
    } else {
        Err("name must be 1-128 chars of [A-Za-z0-9-_.@]".into())
    }
}

/// Seal a base32 secret or `otpauth://totp/...` URI under `totp/<name>`. The value is validated first.
pub fn totp_put(name: &str, value: &str) -> Result<(), String> {
    let path = secret_path(name)?;
    Secret::parse(value.trim()).map_err(|e| format!("not a TOTP secret: {e:?}"))?;
    let (mut store, tenant) = open()?;
    match store.put_secret(&tenant, &path, value.trim().as_bytes(), None, now()) {
        Ok(true) => Ok(()),
        Ok(false) => Err("store is sealed".into()),
        Err(e) => Err(format!("kleis write: {e}")),
    }
}

/// The current code for `totp/<name>` and the seconds until it changes.
pub fn totp_code(name: &str) -> Result<(String, u64), String> {
    totp_code_at(name, now())
}

pub fn totp_code_at(name: &str, unix_secs: u64) -> Result<(String, u64), String> {
    let path = secret_path(name)?;
    let (store, tenant) = open()?;
    let raw = store
        .get_secret(&tenant, &path, unix_secs)
        .ok_or_else(|| format!("no secret at {path} (or wrong seed)"))?;
    let text = String::from_utf8(raw).map_err(|_| "stored secret is not text".to_string())?;
    let s = Secret::parse(&text).map_err(|e| format!("stored secret invalid: {e:?}"))?;
    Ok((s.code(unix_secs), s.seconds_remaining(unix_secs)))
}

const LOGIN_PREFIX: &str = "login/";

/// Seal a sign-in credential under `login/<name>`. `json` is
/// `{"url", "username", "password", "totp"?, "origins"?}`; it is validated before it is stored.
pub fn login_put(name: &str, json: &str) -> Result<(), String> {
    let path = secret_path_with(LOGIN_PREFIX, name)?;
    parse_login(json)?;
    let (mut store, tenant) = open()?;
    match store.put_secret(&tenant, &path, json.trim().as_bytes(), None, now()) {
        Ok(true) => Ok(()),
        Ok(false) => Err("store is sealed".into()),
        Err(e) => Err(format!("kleis write: {e}")),
    }
}

/// The credential sealed under `login/<name>`. Never log or return the result.
#[cfg(feature = "native")]
pub fn login_get(name: &str) -> Result<crate::cdp::LoginCredential, String> {
    let path = secret_path_with(LOGIN_PREFIX, name)?;
    let (store, tenant) = open()?;
    let raw = store
        .get_secret(&tenant, &path, now())
        .ok_or_else(|| format!("no credential at {path} (or wrong seed)"))?;
    parse_login(&String::from_utf8(raw).map_err(|_| "stored credential is not text".to_string())?)
}

#[cfg(feature = "native")]
fn parse_login(json: &str) -> Result<crate::cdp::LoginCredential, String> {
    let v: serde_json::Value =
        serde_json::from_str(json).map_err(|e| format!("credential json: {e}"))?;
    let field = |k: &str| v[k].as_str().filter(|s| !s.is_empty()).map(str::to_string);
    let url = field("url").ok_or("credential needs a url")?;
    if !(url.starts_with("https://") || url.starts_with("http://")) {
        return Err("credential url must be http(s)".into());
    }
    let totp = field("totp");
    if let Some(t) = &totp {
        Secret::parse(t).map_err(|e| format!("not a TOTP secret: {e:?}"))?;
    }
    Ok(crate::cdp::LoginCredential {
        url,
        username: field("username").ok_or("credential needs a username")?,
        password: field("password").ok_or("credential needs a password")?,
        totp,
        check_url: field("check_url"),
        origins: v["origins"]
            .as_array()
            .map(|a| {
                a.iter()
                    .filter_map(|o| o.as_str().map(str::to_string))
                    .collect()
            })
            .unwrap_or_default(),
    })
}
