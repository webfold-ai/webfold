// Adapted from lexmount/moli (MIT OR Apache-2.0). Original copyright Moli contributors.
//! Chrome `Cookies` (`cookies` table) reader.
//!
//! Plaintext values are read directly. Encrypted values come in three layouts:
//! - `v10`/`v11` AES-128-CBC (Linux and macOS): key from PBKDF2-HMAC-SHA1 over the peanuts
//!   password (Linux `v10`), the Secret Service or Keychain Safe Storage password, see
//!   [`ChromeKeyMaterial::Cbc`].
//! - `v10`/`v11`/`v20` AES-256-GCM: only with a caller-supplied raw 32-byte key, see
//!   [`ChromeKeyMaterial::Aes256Gcm`]. The `v20` app-bound key itself is not acquired here.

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
    let schema_version = connection
        .query_row("SELECT value FROM meta WHERE key = 'version'", [], |row| {
            row.get::<_, String>(0)
        })
        .ok()
        .and_then(|value| value.parse::<i64>().ok())
        .unwrap_or(0);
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
        let value = if row.encrypted_value.is_empty() {
            row.value.clone()
        } else {
            decryptor
                .decrypt(&row.encrypted_value, &row.host)
                .with_context(|| {
                    format!(
                        "failed to decrypt Chrome cookie `{}` for `{}`",
                        row.name, row.host
                    )
                })?
        };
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

/// Decrypts a store's encrypted values. The `v10` and `v11` CBC keys are derived once, on the
/// first value that needs them, so a store with no encrypted values never touches the keyring.
struct CookieDecryptor<'a> {
    material: Option<ChromeKeyMaterial<'a>>,
    schema_version: i64,
    cbc_v10: Option<[u8; 16]>,
    cbc_v11: Option<[u8; 16]>,
}

impl<'a> CookieDecryptor<'a> {
    fn new(material: Option<ChromeKeyMaterial<'a>>, schema_version: i64) -> Self {
        Self {
            material,
            schema_version,
            cbc_v10: None,
            cbc_v11: None,
        }
    }

    fn decrypt(&mut self, encrypted: &[u8], host: &str) -> Result<String> {
        let (prefix, body) = split_prefix(encrypted)?;
        let plaintext = match self.material {
            None => bail!(
                "Chrome cookie is encrypted and no key was supplied. Pass the raw 32-byte \
                 AES-256 key, or use the platform lookup (Linux `secret-tool` / macOS Keychain)."
            ),
            Some(ChromeKeyMaterial::Aes256Gcm(key)) => gcm_open(prefix, body, key)?,
            Some(ChromeKeyMaterial::Cbc {
                store,
                browser,
                platform,
            }) => {
                if prefix == *b"v20" {
                    bail!(
                        "v20 app-bound encryption needs a caller-supplied AES-256-GCM key; \
                         the app-bound key is not acquired by this crate"
                    );
                }
                let is_v11 = prefix == *b"v11";
                let slot = if is_v11 {
                    &mut self.cbc_v11
                } else {
                    &mut self.cbc_v10
                };
                if slot.is_none() {
                    *slot = Some(derive_cbc_key(store, browser, platform, is_v11)?);
                }
                let key = slot.expect("key was just derived");
                chromium_cbc_decrypt(&key, body)?
            }
        };
        let plaintext = strip_host_digest(&plaintext, host, self.schema_version)?;
        String::from_utf8(plaintext.to_vec()).context("decrypted cookie value is not UTF-8")
    }
}

/// Split the 3-byte version prefix. Only `v10`, `v11` and `v20` are known layouts.
fn split_prefix(encrypted: &[u8]) -> Result<([u8; 3], &[u8])> {
    let prefix: [u8; 3] = encrypted
        .get(..3)
        .and_then(|bytes| bytes.try_into().ok())
        .ok_or_else(|| anyhow!("encrypted cookie value is shorter than its version prefix"))?;
    match &prefix {
        b"v10" | b"v11" | b"v20" => Ok((prefix, &encrypted[3..])),
        _ => bail!("unsupported encrypted cookie prefix"),
    }
}

/// The CBC key for `v10` (or `v11` when `v11`) on `platform`.
fn derive_cbc_key(
    store: &dyn KeyringPassword,
    browser: ChromiumBrowser,
    platform: CbcPlatform,
    is_v11: bool,
) -> Result<[u8; 16]> {
    match (platform, is_v11) {
        (CbcPlatform::Linux, false) => {
            Ok(chromium_aes128_key(LINUX_V10_PASSWORD, LINUX_ITERATIONS))
        }
        (CbcPlatform::Linux, true) => {
            let password = store.safe_storage_password(browser)?;
            Ok(chromium_aes128_key(&password, LINUX_ITERATIONS))
        }
        (CbcPlatform::MacOs, false) => {
            let password = store.safe_storage_password(browser)?;
            Ok(chromium_aes128_key(&password, MACOS_ITERATIONS))
        }
        (CbcPlatform::MacOs, true) => {
            bail!("a macOS Chrome cookie store has no v11 values; only v10 is defined there")
        }
    }
}

/// Decrypt one `v10`/`v11` value with a caller-supplied raw AES-256-GCM key, then (schema >= 24)
/// strip the 32-byte SHA-256 of the host that Chrome prepends to the plaintext.
pub(super) fn decrypt_cookie_value(
    encrypted: &[u8],
    key: Option<&[u8]>,
    host: &str,
    schema_version: i64,
) -> Result<String> {
    let (prefix, body) = split_prefix(encrypted)?;
    let key = key.ok_or_else(|| {
        anyhow!(
            "Chrome cookie is encrypted and no key was supplied. Pass the raw 32-byte AES-256 \
             key, or use the platform lookup (Linux `secret-tool` / macOS Keychain)."
        )
    })?;
    let plaintext = gcm_open(prefix, body, key)?;
    let plaintext = strip_host_digest(&plaintext, host, schema_version)?;
    String::from_utf8(plaintext.to_vec()).context("decrypted cookie value is not UTF-8")
}

/// AES-256-GCM open of a GCM-layout body: a 12-byte nonce, then ciphertext and a 16-byte tag.
fn gcm_open(prefix: [u8; 3], body: &[u8], key: &[u8]) -> Result<Vec<u8>> {
    let prefix = String::from_utf8_lossy(&prefix).into_owned();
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
        .map_err(|_| anyhow!("{prefix} value: AES-GCM authentication failed"))?;
    Ok(plaintext.to_vec())
}

/// Chrome schema >= 24 prefixes each plaintext with SHA-256(host_key). Verify and strip it.
fn strip_host_digest<'p>(plaintext: &'p [u8], host: &str, schema_version: i64) -> Result<&'p [u8]> {
    if schema_version < 24 {
        return Ok(plaintext);
    }
    let digest = Sha256::digest(host.as_bytes());
    plaintext
        .strip_prefix(digest.as_slice())
        .ok_or_else(|| anyhow!("decrypted cookie host digest does not match"))
}
