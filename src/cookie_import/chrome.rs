// Adapted from lexmount/moli (MIT OR Apache-2.0). Original copyright Moli contributors.
//! Chrome `Cookies` (`cookies` table) reader.
//!
//! Plaintext values are read directly. Encrypted values (`v10`/`v11` prefix) are decrypted only
//! with a caller-supplied raw AES-256 key. Looking the key up from the platform is not implemented
//! here; see the error strings below.

use std::path::Path;

use anyhow::{anyhow, bail, Context, Result};
use ring::aead::{Aad, LessSafeKey, Nonce, UnboundKey, AES_256_GCM};
use rusqlite::Connection;
use sha2::{Digest, Sha256};

use super::{same_site_name, ImportedCookie, SqliteSnapshot};

/// Microseconds from 1601-01-01 (Chrome's epoch) to the Unix epoch.
const CHROME_EPOCH_OFFSET_MICROS: i64 = 11_644_473_600_000_000;

/// Read the Chrome cookie store under `<profile>` (`Network/Cookies`, else `Cookies`).
///
/// `aes256_key` is the raw 32-byte key that decrypts `v10`/`v11` values. Pass `None` when the
/// store holds no encrypted values. An encrypted value without a usable key is an error.
pub fn import_chrome_cookies(
    profile: &Path,
    aes256_key: Option<&[u8]>,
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
    let mut cookies = Vec::new();
    for row in rows {
        let row = row?;
        let value = if row.encrypted_value.is_empty() {
            row.value.clone()
        } else {
            decrypt_cookie_value(&row.encrypted_value, aes256_key, &row.host, schema_version)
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

/// Decrypt one `v10`/`v11` value: AES-256-GCM with a 12-byte nonce, then (schema >= 24) strip the
/// 32-byte SHA-256 of the host that Chrome prepends to the plaintext.
pub(super) fn decrypt_cookie_value(
    encrypted: &[u8],
    key: Option<&[u8]>,
    host: &str,
    schema_version: i64,
) -> Result<String> {
    let payload = encrypted
        .strip_prefix(b"v10")
        .or_else(|| encrypted.strip_prefix(b"v11"))
        .ok_or_else(|| {
            anyhow!(
                "unsupported encrypted cookie prefix (v20 app-bound encryption is not supported)"
            )
        })?;
    let key = key.ok_or_else(|| {
        anyhow!(
            "Chrome cookie is encrypted and no key was supplied. Platform key lookup is not \
             implemented: Linux `peanuts`/keyring, Windows DPAPI (`Local State`), and macOS \
             Keychain. Pass the raw 32-byte AES-256 key explicitly."
        )
    })?;
    if key.len() != 32 {
        bail!(
            "Chrome cookie key must be 32 bytes for AES-256-GCM; got {} bytes. AES-128-CBC \
             (Linux `peanuts`, macOS Keychain) is not implemented in this port",
            key.len()
        );
    }
    if payload.len() <= 12 + 16 {
        bail!("encrypted cookie value is too short");
    }
    let unbound = UnboundKey::new(&AES_256_GCM, key).map_err(|_| anyhow!("invalid AES-256 key"))?;
    let aead = LessSafeKey::new(unbound);
    let nonce = Nonce::try_assume_unique_for_key(&payload[..12])
        .map_err(|_| anyhow!("invalid cookie nonce"))?;
    let mut buffer = payload[12..].to_vec();
    let plaintext = aead
        .open_in_place(nonce, Aad::empty(), &mut buffer)
        .map_err(|_| anyhow!("AES-GCM authentication failed"))?;
    let plaintext = if schema_version >= 24 {
        let digest = Sha256::digest(host.as_bytes());
        plaintext
            .strip_prefix(digest.as_slice())
            .ok_or_else(|| anyhow!("decrypted cookie host digest does not match"))?
    } else {
        plaintext
    };
    String::from_utf8(plaintext.to_vec()).context("decrypted cookie value is not UTF-8")
}
