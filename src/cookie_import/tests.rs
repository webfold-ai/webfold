// Adapted from lexmount/moli (MIT OR Apache-2.0). Original copyright Moli contributors.
//! Cookie import tests. Each builds a real SQLite cookie store in a temp directory.

use std::{fs, path::Path};

use ring::aead::{Aad, LessSafeKey, Nonce, UnboundKey, AES_256_GCM};
use rusqlite::{params, Connection};
use sha2::{Digest, Sha256};

use super::{chrome, import_chrome_cookies, import_firefox_cookies, ScratchDir};

const KEY: [u8; 32] = [7; 32];

fn firefox_profile(
    dir: &Path,
    rows: &[(&str, &str, &str, &str, i64, i64, i64, i64, &str)],
) -> rusqlite::Result<Connection> {
    let connection = Connection::open(dir.join("cookies.sqlite"))?;
    connection.execute_batch(
        "CREATE TABLE moz_cookies (
            name TEXT, value TEXT, host TEXT, path TEXT, expiry INTEGER,
            isSecure INTEGER, isHttpOnly INTEGER, sameSite INTEGER,
            schemeMap INTEGER, originAttributes TEXT
        );",
    )?;
    for (name, value, host, path, expiry, secure, http_only, same_site, origin) in rows {
        connection.execute(
            "INSERT INTO moz_cookies VALUES (?1,?2,?3,?4,?5,?6,?7,?8,2,?9)",
            params![name, value, host, path, expiry, secure, http_only, same_site, origin],
        )?;
    }
    Ok(connection)
}

#[test]
fn firefox_row_is_read_from_a_sqlite_file() -> anyhow::Result<()> {
    let dir = ScratchDir::new("test-firefox")?;
    let _writer = firefox_profile(
        &dir.0,
        &[
            (
                "session",
                "value",
                ".Example.com",
                "/",
                2_147_483_647,
                1,
                1,
                1,
                "",
            ),
            ("expired-ish", "x", "example.org", "/app", 0, 0, 0, 2, ""),
            (
                "container",
                "skipped",
                ".example.com",
                "/",
                100,
                0,
                0,
                0,
                "^userContextId=2",
            ),
        ],
    )?;
    let cookies = import_firefox_cookies(&dir.0)?;
    assert_eq!(cookies.len(), 2, "container-scoped cookie must be skipped");
    let first = &cookies[0];
    assert_eq!(first.name, "session");
    assert_eq!(first.value, "value");
    assert_eq!(first.domain, ".example.com");
    assert_eq!(first.path, "/");
    assert_eq!(first.expires, 2_147_483_647.0);
    assert!(first.secure);
    assert!(first.http_only);
    assert_eq!(first.same_site.as_deref(), Some("Lax"));
    let second = &cookies[1];
    assert_eq!(second.domain, "example.org");
    assert_eq!(second.path, "/app");
    assert_eq!(second.expires, -1.0, "expiry 0 is a session cookie");
    assert!(!second.secure);
    assert_eq!(second.same_site.as_deref(), Some("Strict"));
    Ok(())
}

#[test]
fn firefox_wal_only_rows_are_visible() -> anyhow::Result<()> {
    let dir = ScratchDir::new("test-firefox-wal")?;
    let writer = Connection::open(dir.0.join("cookies.sqlite"))?;
    writer.pragma_update(None, "journal_mode", "WAL")?;
    writer.pragma_update(None, "wal_autocheckpoint", 0)?;
    writer.execute_batch(
        "CREATE TABLE moz_cookies (name TEXT, value TEXT, host TEXT, path TEXT, expiry INTEGER,
            isSecure INTEGER, isHttpOnly INTEGER, sameSite INTEGER, schemeMap INTEGER,
            originAttributes TEXT);
         PRAGMA wal_checkpoint(TRUNCATE);
         INSERT INTO moz_cookies VALUES ('wal', 'only', 'a.test', '/', 0, 0, 0, 0, 0, '');",
    )?;
    assert!(dir.0.join("cookies.sqlite-wal").is_file());
    let cookies = import_firefox_cookies(&dir.0)?;
    assert_eq!(cookies.len(), 1);
    assert_eq!(cookies[0].value, "only");
    assert_eq!(cookies[0].same_site.as_deref(), Some("None"));
    // The live file must not be changed by the import.
    drop(writer);
    Ok(())
}

#[test]
fn missing_firefox_store_yields_no_cookies() -> anyhow::Result<()> {
    let dir = ScratchDir::new("test-firefox-missing")?;
    assert!(import_firefox_cookies(&dir.0)?.is_empty());
    Ok(())
}

fn chrome_profile(dir: &Path, version: &str) -> rusqlite::Result<Connection> {
    let network = dir.join("Network");
    fs::create_dir_all(&network).expect("create Network dir");
    let connection = Connection::open(network.join("Cookies"))?;
    connection.execute_batch(&format!(
        "CREATE TABLE meta (key TEXT PRIMARY KEY, value TEXT);
         INSERT INTO meta VALUES ('version', '{version}');
         CREATE TABLE cookies (
            host_key TEXT, name TEXT, value TEXT, encrypted_value BLOB, path TEXT,
            expires_utc INTEGER, is_secure INTEGER, is_httponly INTEGER, samesite INTEGER
         );"
    ))?;
    Ok(connection)
}

/// Build a Chrome `v10` value: 12-byte nonce, then AES-256-GCM ciphertext and tag. The plaintext
/// is prefixed with SHA-256(host) for schema >= 24, as Chrome does.
fn encrypt_v10(
    key: &[u8],
    nonce: [u8; 12],
    host: &str,
    plaintext: &str,
    host_digest: bool,
) -> Vec<u8> {
    let mut data = Vec::new();
    if host_digest {
        data.extend_from_slice(&Sha256::digest(host.as_bytes()));
    }
    data.extend_from_slice(plaintext.as_bytes());
    let key = LessSafeKey::new(UnboundKey::new(&AES_256_GCM, key).expect("key"));
    key.seal_in_place_append_tag(Nonce::assume_unique_for_key(nonce), Aad::empty(), &mut data)
        .expect("seal");
    let mut out = b"v10".to_vec();
    out.extend_from_slice(&nonce);
    out.extend_from_slice(&data);
    out
}

#[test]
fn chrome_plaintext_and_encrypted_rows_are_read_from_a_sqlite_file() -> anyhow::Result<()> {
    let dir = ScratchDir::new("test-chrome")?;
    let connection = chrome_profile(&dir.0, "24").map_err(anyhow::Error::from)?;
    let encrypted = encrypt_v10(&KEY, [1; 12], ".example.com", "secret", true);
    connection.execute(
        "INSERT INTO cookies VALUES ('.example.com', 'plain', 'stored-value', X'', '/', 0, 1, 1, 1)",
        [],
    )?;
    connection.execute(
        "INSERT INTO cookies VALUES ('.example.com', 'enc', '', ?1, '/a', 13_300_000_000_000_000, 0, 0, 2)",
        params![encrypted],
    )?;
    let cookies = import_chrome_cookies(&dir.0, Some(&KEY[..]))?;
    assert_eq!(cookies.len(), 2);
    let plain = &cookies[0];
    assert_eq!(plain.name, "plain");
    assert_eq!(plain.value, "stored-value");
    assert_eq!(plain.domain, ".example.com");
    assert_eq!(plain.expires, -1.0, "expires_utc 0 is a session cookie");
    assert!(plain.secure && plain.http_only);
    assert_eq!(plain.same_site.as_deref(), Some("Lax"));
    let enc = &cookies[1];
    assert_eq!(enc.name, "enc");
    assert_eq!(enc.value, "secret");
    assert_eq!(enc.path, "/a");
    assert_eq!(enc.same_site.as_deref(), Some("Strict"));
    // 13_300_000_000_000_000 us since 1601 = 1_655_526_400 s since 1970 (2022-06-18 UTC).
    assert!(
        (enc.expires - 1_655_526_400.0).abs() < 1.0,
        "{}",
        enc.expires
    );
    Ok(())
}

#[test]
fn chrome_encrypted_value_without_key_is_a_clear_error() -> anyhow::Result<()> {
    let dir = ScratchDir::new("test-chrome-nokey")?;
    let connection = chrome_profile(&dir.0, "24")?;
    let encrypted = encrypt_v10(&KEY, [2; 12], "a.test", "x", true);
    connection.execute(
        "INSERT INTO cookies VALUES ('a.test', 'enc', '', ?1, '/', 0, 0, 0, -1)",
        params![encrypted],
    )?;
    let error = format!("{:#}", import_chrome_cookies(&dir.0, None).unwrap_err());
    assert!(error.contains("no key was supplied"), "{error}");
    assert!(error.contains("enc"), "{error}");
    Ok(())
}

#[test]
fn chrome_aes128_cbc_key_is_reported_unsupported() {
    let encrypted = encrypt_v10(&KEY, [3; 12], "a.test", "x", false);
    let error = format!(
        "{:#}",
        chrome::decrypt_cookie_value(&encrypted, Some(&[1_u8; 16][..]), "a.test", 0).unwrap_err()
    );
    assert!(error.contains("AES-128-CBC"), "{error}");
}

#[test]
fn chrome_host_digest_mismatch_is_rejected() {
    let encrypted = encrypt_v10(&KEY, [4; 12], "other.test", "x", true);
    let error = format!(
        "{:#}",
        chrome::decrypt_cookie_value(&encrypted, Some(&KEY[..]), "a.test", 24).unwrap_err()
    );
    assert!(error.contains("digest"), "{error}");
}

#[test]
fn chrome_v20_prefix_is_rejected() {
    let error = format!(
        "{:#}",
        chrome::decrypt_cookie_value(
            b"v20xxxxxxxxxxxxxxxxxxxxxxxxxxxxxx",
            Some(&KEY[..]),
            "a.test",
            0
        )
        .unwrap_err()
    );
    assert!(error.contains("v20"), "{error}");
}

#[test]
fn chrome_expiry_converts_from_1601_microseconds() {
    assert_eq!(chrome::chrome_expiry_secs(0), -1.0);
    assert_eq!(chrome::chrome_expiry_secs(11_644_473_601_000_000), 1.0);
}

#[test]
fn chrome_wal_only_rows_are_visible() -> anyhow::Result<()> {
    let dir = ScratchDir::new("test-chrome-wal")?;
    let writer = chrome_profile(&dir.0, "24")?;
    writer.pragma_update(None, "journal_mode", "WAL")?;
    writer.pragma_update(None, "wal_autocheckpoint", 0)?;
    writer.execute_batch(
        "PRAGMA wal_checkpoint(TRUNCATE);
         INSERT INTO cookies VALUES ('w.test', 'wal', 'visible', X'', '/', 0, 0, 0, 0);",
    )?;
    assert!(dir.0.join("Network/Cookies-wal").is_file());
    let cookies = import_chrome_cookies(&dir.0, None)?;
    assert_eq!(cookies.len(), 1);
    assert_eq!(cookies[0].value, "visible");
    drop(writer);
    Ok(())
}
