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

// ---- Platform key derivation (Linux peanuts/keyring, macOS Keychain) and AES-128-CBC values. ----

use std::{ffi::OsString, path::PathBuf};

use aes::Aes128;
use cbc::cipher::{block_padding::NoPadding, BlockEncryptMut, KeyIvInit};

use super::{
    chrome::{CbcPlatform, ChromeKeyMaterial},
    crypto::{chromium_aes128_key, LINUX_ITERATIONS, LINUX_V10_PASSWORD, MACOS_ITERATIONS},
    import_chrome_cookies_with, ChromiumBrowser, KeyringPassword, SecretTool,
};

/// Keyring stand-in that fails if asked. Used to prove a store needs no keyring lookup when it
/// has no `v11` value.
struct NoKeyring;

impl KeyringPassword for NoKeyring {
    fn safe_storage_password(&self, _browser: ChromiumBrowser) -> anyhow::Result<Vec<u8>> {
        anyhow::bail!("keyring must not be consulted for this store")
    }
}

/// Encrypt a Chromium CBC value: `prefix` + AES-128-CBC(PKCS#7, IV = spaces) of
/// SHA-256(host) (schema >= 24) followed by `plaintext`.
fn encrypt_cbc(prefix: &[u8; 3], key: &[u8; 16], host: &str, plaintext: &str) -> Vec<u8> {
    let mut data = Sha256::digest(host.as_bytes()).to_vec();
    data.extend_from_slice(plaintext.as_bytes());
    let pad = 16 - data.len() % 16;
    data.extend(std::iter::repeat(pad as u8).take(pad));
    let length = data.len();
    // The IV is spelled out here, not taken from the crate, so the fixture pins Chromium's value.
    let iv = [b' '; 16];
    let encryptor = cbc::Encryptor::<Aes128>::new(key.into(), (&iv).into());
    let ciphertext = encryptor
        .encrypt_padded_mut::<NoPadding>(&mut data, length)
        .expect("encrypt")
        .to_vec();
    let mut out = prefix.to_vec();
    out.extend_from_slice(&ciphertext);
    out
}

fn chrome_store_with_rows(dir: &Path, version: &str, rows: &[(&str, &str, Vec<u8>)]) {
    let connection = chrome_profile(dir, version).expect("profile");
    for (host, name, encrypted) in rows {
        connection
            .execute(
                "INSERT INTO cookies VALUES (?1, ?2, '', ?3, '/', 0, 0, 0, -1)",
                params![host, name, encrypted],
            )
            .expect("insert");
    }
}

/// Write a `secret-tool` shell script into `dir` that runs `body` and make it executable.
fn fake_secret_tool(dir: &Path, body: &str) -> OsString {
    use std::os::unix::fs::PermissionsExt;
    let path: PathBuf = dir.join("secret-tool");
    fs::write(&path, format!("#!/bin/sh\n{body}\n")).expect("write fake secret-tool");
    fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).expect("chmod");
    dir.as_os_str().to_owned()
}

#[test]
fn linux_v10_fixture_decrypts_end_to_end_with_peanuts_and_no_keyring() -> anyhow::Result<()> {
    let dir = ScratchDir::new("test-linux-v10")?;
    let key = chromium_aes128_key(LINUX_V10_PASSWORD, LINUX_ITERATIONS);
    let rows = [
        (
            ".example.com",
            "session",
            encrypt_cbc(b"v10", &key, ".example.com", "abc123"),
        ),
        (
            "a.test",
            "theme",
            encrypt_cbc(b"v10", &key, "a.test", "dark"),
        ),
    ];
    chrome_store_with_rows(&dir.0, "24", &rows);
    let cookies = import_chrome_cookies_with(
        &dir.0,
        Some(ChromeKeyMaterial::Cbc {
            store: &NoKeyring,
            browser: ChromiumBrowser::Chrome,
            platform: CbcPlatform::Linux,
        }),
    )?;
    assert_eq!(cookies.len(), 2);
    assert_eq!(cookies[0].name, "session");
    assert_eq!(cookies[0].value, "abc123");
    assert_eq!(cookies[0].domain, ".example.com");
    assert_eq!(cookies[1].value, "dark");
    Ok(())
}

#[test]
fn linux_v11_fixture_decrypts_with_the_keyring_password_from_secret_tool() -> anyhow::Result<()> {
    let dir = ScratchDir::new("test-linux-v11")?;
    let bin = ScratchDir::new("test-linux-v11-bin")?;
    // Answers only `lookup application chrome`; the trailing newline is what secret-tool prints.
    let path = fake_secret_tool(
        &bin.0,
        r#"[ "$1" = lookup ] && [ "$2" = application ] && [ "$3" = chrome ] || exit 3
printf 'fixture-keyring-pw\n'"#,
    );
    let key = chromium_aes128_key(b"fixture-keyring-pw", LINUX_ITERATIONS);
    let rows = [(
        ".example.com",
        "token",
        encrypt_cbc(b"v11", &key, ".example.com", "keyring-value"),
    )];
    chrome_store_with_rows(&dir.0, "24", &rows);
    let store = SecretTool::with_search_path(path);
    let cookies = import_chrome_cookies_with(
        &dir.0,
        Some(ChromeKeyMaterial::Cbc {
            store: &store,
            browser: ChromiumBrowser::Chrome,
            platform: CbcPlatform::Linux,
        }),
    )?;
    assert_eq!(cookies.len(), 1);
    assert_eq!(cookies[0].value, "keyring-value");
    Ok(())
}

#[test]
fn secret_tool_without_the_entry_is_a_clear_error() -> anyhow::Result<()> {
    let dir = ScratchDir::new("test-linux-noentry")?;
    let bin = ScratchDir::new("test-linux-noentry-bin")?;
    let path = fake_secret_tool(&bin.0, "exit 1");
    let key = chromium_aes128_key(b"x", LINUX_ITERATIONS);
    chrome_store_with_rows(
        &dir.0,
        "24",
        &[("a.test", "v", encrypt_cbc(b"v11", &key, "a.test", "x"))],
    );
    let store = SecretTool::with_search_path(path);
    let error = format!(
        "{:#}",
        import_chrome_cookies_with(
            &dir.0,
            Some(ChromeKeyMaterial::Cbc {
                store: &store,
                browser: ChromiumBrowser::Chrome,
                platform: CbcPlatform::Linux,
            }),
        )
        .unwrap_err()
    );
    assert!(error.contains("Chrome Safe Storage"), "{error}");
    assert!(
        error.contains("`a.test`") || error.contains("cookie `v`"),
        "{error}"
    );
    Ok(())
}

#[test]
fn missing_secret_tool_binary_is_reported_by_name() -> anyhow::Result<()> {
    let bin = ScratchDir::new("test-linux-nobinary")?;
    let store = SecretTool::with_search_path(bin.0.as_os_str().to_owned());
    let error = format!(
        "{:#}",
        store
            .safe_storage_password(ChromiumBrowser::Chromium)
            .unwrap_err()
    );
    assert!(error.contains("secret-tool"), "{error}");
    assert!(error.contains("Chromium Safe Storage"), "{error}");
    Ok(())
}

#[test]
fn macos_v10_key_derivation_uses_1003_rounds_and_decrypts_a_fixture() -> anyhow::Result<()> {
    // Independent PBKDF2-HMAC-SHA1 reference: hashlib.pbkdf2_hmac("sha1", pw, "saltysalt", 1003, 16).
    let key = chromium_aes128_key(b"fixture-mac-pw", MACOS_ITERATIONS);
    assert_eq!(
        key.to_vec(),
        (0..32)
            .step_by(2)
            .map(|i| u8::from_str_radix(&"db23bd7873828a635c50beda89ff1882"[i..i + 2], 16).unwrap())
            .collect::<Vec<u8>>()
    );
    struct FixtureKeychain;
    impl KeyringPassword for FixtureKeychain {
        fn safe_storage_password(&self, browser: ChromiumBrowser) -> anyhow::Result<Vec<u8>> {
            assert_eq!(browser, ChromiumBrowser::Chromium);
            Ok(b"fixture-mac-pw".to_vec())
        }
    }
    let dir = ScratchDir::new("test-macos-v10")?;
    chrome_store_with_rows(
        &dir.0,
        "24",
        &[(
            "m.test",
            "mac",
            encrypt_cbc(b"v10", &key, "m.test", "keychain-value"),
        )],
    );
    let cookies = import_chrome_cookies_with(
        &dir.0,
        Some(ChromeKeyMaterial::Cbc {
            store: &FixtureKeychain,
            browser: ChromiumBrowser::Chromium,
            platform: CbcPlatform::MacOs,
        }),
    )?;
    assert_eq!(cookies[0].value, "keychain-value");
    Ok(())
}

/// NIST / McGrew AES-256-GCM test case 14: zero key, zero nonce, 16 zero bytes of plaintext.
#[test]
fn v20_gcm_layout_decrypts_with_a_caller_supplied_key_test_vector() -> anyhow::Result<()> {
    let ciphertext = hex_bytes("cea7403d4d606b6e074ec5d3baf39d18");
    let tag = hex_bytes("d0d1c8a799996bf0265b98b5d48ab919");
    let mut value = b"v20".to_vec();
    value.extend_from_slice(&[0_u8; 12]);
    value.extend_from_slice(&ciphertext);
    value.extend_from_slice(&tag);
    let plaintext = chrome::decrypt_cookie_value(&value, Some(&[0_u8; 32][..]), "a.test", 0)?;
    assert_eq!(plaintext, "\0".repeat(16));
    // A flipped tag bit must fail authentication, not decrypt.
    let mut forged = value.clone();
    *forged.last_mut().unwrap() ^= 1;
    assert!(chrome::decrypt_cookie_value(&forged, Some(&[0_u8; 32][..]), "a.test", 0).is_err());
    Ok(())
}

#[test]
fn v20_without_a_gcm_key_is_refused_on_the_platform_path() -> anyhow::Result<()> {
    let dir = ScratchDir::new("test-v20-platform")?;
    chrome_store_with_rows(
        &dir.0,
        "24",
        &[("a.test", "app", b"v20 0123456789abcdefghijklmnop".to_vec())],
    );
    let error = format!(
        "{:#}",
        import_chrome_cookies_with(
            &dir.0,
            Some(ChromeKeyMaterial::Cbc {
                store: &NoKeyring,
                browser: ChromiumBrowser::Chrome,
                platform: CbcPlatform::Linux,
            }),
        )
        .unwrap_err()
    );
    assert!(error.contains("v20 app-bound"), "{error}");
    Ok(())
}

fn hex_bytes(text: &str) -> Vec<u8> {
    (0..text.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&text[i..i + 2], 16).expect("hex"))
        .collect()
}
