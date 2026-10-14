// Adapted from lexmount/moli (MIT OR Apache-2.0). Original copyright Moli contributors.
//! Chrome `Cookies` (`cookies` table) reader.
//!
//! Plaintext values are read directly. Encrypted values come in three layouts:
//! - `v10`/`v11` AES-128-CBC (Linux and macOS): key from PBKDF2-HMAC-SHA1 over the peanuts
//!   password (Linux `v10`), the Secret Service or Keychain Safe Storage password, see
//!   [`ChromeKeyMaterial::Cbc`].
//! - `v10`/`v20` AES-256-GCM: only with a caller-supplied raw 32-byte key, see
//!   [`ChromeKeyMaterial::Aes256Gcm`]. No provider writes `v11` under GCM, so `v11` is refused
//!   there. The `v20` app-bound key itself is not acquired here.

use std::path::Path;

use anyhow::{anyhow, bail, Context, Result};
use ring::aead::{Aad, LessSafeKey, Nonce, UnboundKey, AES_256_GCM};
use rusqlite::Connection;
use sha2::{Digest, Sha256};

use super::crypto::{
    chromium_aes128_key, chromium_cbc_decrypt, LINUX_ITERATIONS, LINUX_V10_PASSWORD,
    MACOS_ITERATIONS,
};
use super::keyring::{ChromiumBrowser, KeyringPassword, MacKeychain, SecretTool};
use super::{same_site_name, ImportedCookie, SqliteSnapshot};
use crate::html_extract::algebra::{cookie_digest_strip, cookie_layout, cookie_route};

/// Microseconds from 1601-01-01 (Chrome's epoch) to the Unix epoch.
const CHROME_EPOCH_OFFSET_MICROS: i64 = 11_644_473_600_000_000;

/// Which platform's CBC scheme applies. The schemes differ in password source and iterations.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CbcPlatform {
    /// `v10` uses the built-in `peanuts` password; `v11` uses the keyring Safe Storage password.
    /// PBKDF2 runs one round.
    Linux,
    /// `v10` uses the Keychain Safe Storage password. PBKDF2 runs 1003 rounds.
    MacOs,
}

/// Key material for encrypted Chrome values.
#[derive(Clone, Copy)]
pub enum ChromeKeyMaterial<'a> {
    /// Caller-supplied raw 32-byte AES-256-GCM key, for the GCM layout of `v10`/`v11`/`v20`.
    Aes256Gcm(&'a [u8]),
    /// Platform AES-128-CBC keys, looked up through `store` only when a value needs them.
    Cbc {
        store: &'a dyn KeyringPassword,
        browser: ChromiumBrowser,
        platform: CbcPlatform,
    },
}

/// Read the Chrome cookie store under `<profile>` (`Network/Cookies`, else `Cookies`).
///
/// `aes256_key` is the raw 32-byte key that decrypts GCM-layout values. Pass `None` when the
/// store holds no encrypted values. An encrypted value without a usable key is an error.
pub fn import_chrome_cookies(
    profile: &Path,
    aes256_key: Option<&[u8]>,
) -> Result<Vec<ImportedCookie>> {
    import_chrome_cookies_with(profile, aes256_key.map(ChromeKeyMaterial::Aes256Gcm))
}

/// Read the Chrome cookie store under `<profile>` with the platform's own key lookup. On Linux
/// the Safe Storage password comes from `secret-tool`; on macOS from the login Keychain via
/// `security`. Other platforms return an error: Windows DPAPI and v20 app-bound keys need a
/// Windows runner this crate does not have.
pub fn import_chrome_cookies_for_platform(
    profile: &Path,
    browser: ChromiumBrowser,
) -> Result<Vec<ImportedCookie>> {
    if cfg!(target_os = "linux") {
        let store = SecretTool::new();
        import_chrome_cookies_with(
            profile,
            Some(ChromeKeyMaterial::Cbc {
                store: &store,
                browser,
                platform: CbcPlatform::Linux,
            }),
        )
    } else if cfg!(target_os = "macos") {
        let store = MacKeychain;
        import_chrome_cookies_with(
            profile,
            Some(ChromeKeyMaterial::Cbc {
                store: &store,
                browser,
                platform: CbcPlatform::MacOs,
            }),
        )
    } else {
        bail!(
            "Chrome cookie decryption on this platform needs Windows DPAPI (`Local State`) or a \
             v20 app-bound key, which are blocked: this build has no Windows runner"
        )
    }
}

/// Read the Chrome cookie store under `<profile>` with explicit key material.
pub fn import_chrome_cookies_with(
    profile: &Path,
    material: Option<ChromeKeyMaterial<'_>>,
) -> Result<Vec<ImportedCookie>> {
    let source = [profile.join("Network/Cookies"), profile.join("Cookies")]
        .into_iter()
        .find(|path| path.is_file())
        .ok_or_else(|| {
            anyhow!(
                "Chrome Cookies database was not found under `{}`",
                profile.display()
            )
        })?;
    let snapshot = SqliteSnapshot::open(&source, "Chrome Cookies")?;
    let connection: &Connection = snapshot.connection();
    let schema_version = meta_version(connection);
    let mut statement = connection
        .prepare(
            "SELECT host_key,name,value,encrypted_value,path,expires_utc,is_secure,is_httponly,samesite \
             FROM cookies",
        )
        .context("Chrome Cookies database has an unsupported schema")?;
    let rows = statement.query_map([], |row| {
        Ok(ChromeCookieRow {
            host: row.get(0)?,
            name: row.get(1)?,
            value: row.get(2)?,
            encrypted_value: row.get(3)?,
            path: row.get(4)?,
            expires_utc: row.get(5)?,
            secure: row.get::<_, i64>(6)? != 0,
            http_only: row.get::<_, i64>(7)? != 0,
            same_site: row.get(8)?,
        })
    })?;
    let mut decryptor = CookieDecryptor::new(material, schema_version);
    let mut cookies = Vec::new();
    for row in rows {
        let row = row?;
        let value = decryptor
            .value(&row.value, &row.encrypted_value, &row.host)
            .with_context(|| {
                format!(
                    "failed to decrypt Chrome cookie `{}` for `{}`",
                    row.name, row.host
                )
            })?;
        cookies.push(ImportedCookie {
            domain: row.host.to_ascii_lowercase(),
            name: row.name,
            value,
            path: row.path,
            expires: chrome_expiry_secs(row.expires_utc),
            http_only: row.http_only,
            secure: row.secure,
            same_site: same_site_name(row.same_site),
        });
    }
    Ok(cookies)
}

/// The store's `meta` `version` as a natural number below 2^64. `None` when the table or key is
/// missing, or the value is not a non-negative integer that fits (no known layout).
fn meta_version(connection: &Connection) -> Option<u64> {
    let value: rusqlite::types::Value = connection
        .query_row("SELECT value FROM meta WHERE key = 'version'", [], |row| {
            row.get(0)
        })
        .ok()?;
    let text = match value {
        rusqlite::types::Value::Text(text) => text,
        rusqlite::types::Value::Integer(number) => number.to_string(),
        _ => return None,
    };
    if text.is_empty() || !text.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    text.parse::<u64>().ok()
}

struct ChromeCookieRow {
    host: String,
    name: String,
    value: String,
    encrypted_value: Vec<u8>,
    path: String,
    expires_utc: i64,
    secure: bool,
    http_only: bool,
    same_site: i64,
}

/// Chrome `expires_utc` (microseconds since 1601) to Unix seconds. `0` means a session cookie.
pub(super) fn chrome_expiry_secs(expires_utc: i64) -> f64 {
    if expires_utc == 0 {
        return -1.0;
    }
    (expires_utc - CHROME_EPOCH_OFFSET_MICROS) as f64 / 1_000_000.0
}

/// Route codes of [`cookie_route`]: `0` value column, `1` CBC peanuts, `2` CBC Secret Service,
/// `3` CBC Keychain, `4` AES-256-GCM, `5` reject.
const ROUTE_VALUE: u8 = 0;
const ROUTE_CBC_PEANUTS: u8 = 1;
const ROUTE_CBC_SECRET_SERVICE: u8 = 2;
const ROUTE_CBC_KEYCHAIN: u8 = 3;
const ROUTE_GCM: u8 = 4;

/// Decrypts a store's encrypted values. Each CBC key is derived once, on the first value that
/// needs it, so a store with no encrypted values never touches the keyring.
struct CookieDecryptor<'a> {
    material: Option<ChromeKeyMaterial<'a>>,
    /// The store's `meta` version, `None` when unknown. Encrypted rows need a known version.
    schema_version: Option<u64>,
    /// Derived CBC keys indexed by route code (1 to 3).
    cbc_keys: [Option<[u8; 16]>; 4],
}

impl<'a> CookieDecryptor<'a> {
    fn new(material: Option<ChromeKeyMaterial<'a>>, schema_version: Option<u64>) -> Self {
        Self {
            material,
            schema_version,
            cbc_keys: [None; 4],
        }
    }

    /// The material code of [`cookie_route`]: 0 none, 1 AES-256-GCM, 2 Linux CBC, 3 macOS CBC.
    fn material_code(&self) -> u8 {
        match self.material {
            None => 0,
            Some(ChromeKeyMaterial::Aes256Gcm(_)) => 1,
            Some(ChromeKeyMaterial::Cbc {
                platform: CbcPlatform::Linux,
                ..
            }) => 2,
            Some(ChromeKeyMaterial::Cbc {
                platform: CbcPlatform::MacOs,
                ..
            }) => 3,
        }
    }

    /// The value of one row, from its `value` and `encrypted_value` columns.
    fn value(&mut self, value: &str, encrypted: &[u8], host: &str) -> Result<String> {
        let layout = cookie_layout(
            encrypted.len() as u64,
            octet(encrypted, 0),
            octet(encrypted, 1),
            octet(encrypted, 2),
        );
        let route = cookie_route(value.is_empty(), layout, self.material_code());
        if route == ROUTE_VALUE {
            return Ok(value.to_owned());
        }
        let body = encrypted.get(3..).unwrap_or_default();
        let plaintext = match (route, self.material) {
            (ROUTE_GCM, Some(ChromeKeyMaterial::Aes256Gcm(key))) => {
                gcm_open(layout_label(layout), body, key)?
            }
            (
                ROUTE_CBC_PEANUTS | ROUTE_CBC_SECRET_SERVICE | ROUTE_CBC_KEYCHAIN,
                Some(ChromeKeyMaterial::Cbc { store, browser, .. }),
            ) => {
                let key = self.cbc_key(route, store, browser)?;
                chromium_cbc_decrypt(&key, body)?
            }
            _ => bail!(self.refusal(value, encrypted, layout)),
        };
        self.strip_host_digest(&plaintext, host)
    }

    /// The CBC key of `route`, derived on first use from the platform's password.
    fn cbc_key(
        &mut self,
        route: u8,
        store: &dyn KeyringPassword,
        browser: ChromiumBrowser,
    ) -> Result<[u8; 16]> {
        let slot = usize::from(route);
        if let Some(key) = self.cbc_keys[slot] {
            return Ok(key);
        }
        let key = match route {
            ROUTE_CBC_PEANUTS => chromium_aes128_key(LINUX_V10_PASSWORD, LINUX_ITERATIONS),
            ROUTE_CBC_SECRET_SERVICE => {
                chromium_aes128_key(&store.safe_storage_password(browser)?, LINUX_ITERATIONS)
            }
            _ => chromium_aes128_key(&store.safe_storage_password(browser)?, MACOS_ITERATIONS),
        };
        self.cbc_keys[slot] = Some(key);
        Ok(key)
    }

    /// Remove the host digest (store version 24 and later) through [`cookie_digest_strip`].
    fn strip_host_digest(&self, plaintext: &[u8], host: &str) -> Result<String> {
        let digest = Sha256::digest(host.as_bytes());
        let (stripped, removed) = cookie_digest_strip(
            self.schema_version.is_some(),
            self.schema_version.unwrap_or(0),
            plaintext.len() as u64,
            plaintext.starts_with(digest.as_slice()),
        );
        if !stripped {
            bail!("decrypted cookie host digest does not match, or the store version is unknown");
        }
        let rest = plaintext
            .get(removed as usize..)
            .ok_or_else(|| anyhow!("decrypted cookie is shorter than its host digest"))?;
        String::from_utf8(rest.to_vec()).context("decrypted cookie value is not UTF-8")
    }

    /// Why a row cannot be opened with the key material in hand.
    fn refusal(&self, value: &str, encrypted: &[u8], layout: u8) -> String {
        if self.material.is_none() {
            return "Chrome cookie is encrypted and no key was supplied. Pass the raw 32-byte \
                    AES-256 key, or use the platform lookup (Linux `secret-tool` / macOS Keychain)."
                .to_owned();
        }
        if !value.is_empty() {
            return "Chrome cookie has both a value and an encrypted_value; Chromium does not \
                    load such a row"
                .to_owned();
        }
        match layout {
            2 if self.material_code() == 1 => {
                "v11 values are AES-128-CBC from the keyring; no AES-256-GCM key opens them"
                    .to_owned()
            }
            2 => "a macOS Chrome cookie store has no v11 values; only v10 is defined there"
                .to_owned(),
            3 => "v20 app-bound encryption needs a caller-supplied AES-256-GCM key; the app-bound \
                  key is not acquired by this crate"
                .to_owned(),
            _ if encrypted.len() < 3 => {
                "encrypted cookie value is shorter than its version prefix".to_owned()
            }
            _ => "unsupported encrypted cookie prefix".to_owned(),
        }
    }
}

/// Byte `index` of `bytes`, `0` past the end (the kernel's `b0`, `b1`, `b2`).
fn octet(bytes: &[u8], index: usize) -> u8 {
    bytes.get(index).copied().unwrap_or(0)
}

/// The version label of a [`cookie_layout`] code, for messages.
fn layout_label(layout: u8) -> &'static str {
    match layout {
        1 => "v10",
        2 => "v11",
        3 => "v20",
        _ => "encrypted",
    }
}

/// AES-256-GCM open of a GCM-layout body: a 12-byte nonce, then ciphertext and a 16-byte tag.
fn gcm_open(label: &str, body: &[u8], key: &[u8]) -> Result<Vec<u8>> {
    if key.len() != 32 {
        bail!(
            "Chrome cookie key must be 32 bytes for AES-256-GCM; got {} bytes. A 16-byte \
             AES-128-CBC key is derived from the platform store and cannot be supplied raw",
            key.len()
        );
    }
    if body.len() <= 12 + 16 {
        bail!("encrypted cookie value is too short");
    }
    let unbound = UnboundKey::new(&AES_256_GCM, key).map_err(|_| anyhow!("invalid AES-256 key"))?;
    let aead = LessSafeKey::new(unbound);
    let nonce = Nonce::try_assume_unique_for_key(&body[..12])
        .map_err(|_| anyhow!("invalid cookie nonce"))?;
    let mut buffer = body[12..].to_vec();
    let plaintext = aead
        .open_in_place(nonce, Aad::empty(), &mut buffer)
        .map_err(|_| anyhow!("{label} value: AES-GCM authentication failed"))?;
    Ok(plaintext.to_vec())
}
