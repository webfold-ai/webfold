#![cfg(feature = "secrets")]
//! kleis-sealed TOTP round trip. Env vars are process-global, so everything runs in one test.

#[test]
fn seal_and_generate() {
    let dir = std::env::temp_dir().join(format!("webfold-secrets-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::env::set_var("WEBFOLD_KLEIS_DIR", &dir);
    std::env::set_var("WEBFOLD_KLEIS_SEED", "test-seed-0123456789");

    // RFC 6238 SHA-1 test key "12345678901234567890", base32.
    let key = "GEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQ";
    webfold::secrets::totp_put("rfc", key).unwrap();
    let (code, left) = webfold::secrets::totp_code_at("rfc", 59).unwrap();
    assert_eq!(code, "287082", "RFC 6238 T=59 (6-digit tail of 94287082)");
    assert_eq!(left, 1);

    // The seed is not on disk in the clear.
    for e in std::fs::read_dir(&dir).unwrap() {
        let bytes = std::fs::read(e.unwrap().path()).unwrap_or_default();
        assert!(!bytes.windows(key.len()).any(|w| w == key.as_bytes()));
    }
    // A wrong seed cannot read it; invalid names and values are refused.
    std::env::set_var("WEBFOLD_KLEIS_SEED", "other-seed-0123456789");
    assert!(webfold::secrets::totp_code_at("rfc", 59).is_err());
    std::env::set_var("WEBFOLD_KLEIS_SEED", "test-seed-0123456789");
    assert!(webfold::secrets::totp_code_at("../x", 59).is_err());
    assert!(webfold::secrets::totp_put("bad", "not base32 !!").is_err());
    let _ = std::fs::remove_dir_all(&dir);
}
