#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
//! The `kleis`-backed key provider: against a live `kleis serve` built from the checked-out
//! source, and against the exchanges recorded from it.
//!
//! * `the_provider_loads_a_key_from_a_live_kleis...` starts the real server (the zero-dependency
//!   `kleis` core, built standalone: the workspace's own Cargo.lock needs private git
//!   dependencies that do not resolve offline, the core needs none). Set `KLEIS_BIN` to use a
//!   prebuilt binary, `KLEIS_SRC` for another checkout; if neither can be had the test says why
//!   and is skipped, unless `COMPUTER_AUDIT_REQUIRE_KLEIS=1`, which makes a skip a failure.
//!   With `COMPUTER_AUDIT_RECORD_KLEIS=1` it rewrites `tests/fixtures/kleis-kv.json` from the
//!   live exchanges.
//! * The fixture tests replay that file with no server.

use computer_audit::{
    AuditError, HttpRequest, HttpResponse, HttpTransport, KeyProvider, KleisHttp, KleisKeyProvider,
    KleisLocation, PlainHttp, RecordedTransport, SecretStore, SoftKey, KLEIS_KEY_FIELD,
};
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::Mutex;
use zeroize::Zeroizing;

const FIXTURE: &str = include_str!("fixtures/kleis-kv.json");
const TOKEN: &str = "root-token-for-the-test-0123456789abcdef";
const PATH: &str = "computer-audit/anchor-key";

fn fixture_key() -> SoftKey {
    // A throwaway key whose only job is to appear in the recorded fixture.
    SoftKey::from_seed("fixture-anchor-key", [0x42; 32]).unwrap()
}

fn client(t: Box<dyn HttpTransport>, token: &str) -> KleisHttp {
    KleisHttp::new(
        "http://127.0.0.1:8200",
        Zeroizing::new(token.to_string()),
        t,
    )
    .unwrap()
}

#[test]
fn the_recorded_exchanges_load_the_same_key_the_live_server_returned() {
    // The fixture is the whole session (the provisioning write, then the read); replay the read.
    let all: Vec<serde_json::Value> = serde_json::from_str(FIXTURE).unwrap();
    let reads: Vec<_> = all.into_iter().filter(|e| e["method"] == "GET").collect();
    assert_eq!(reads.len(), 1, "the fixture holds the recorded read");
    let t = RecordedTransport::from_json(&serde_json::to_string(&reads).unwrap()).unwrap();
    let c = client(Box::new(t), TOKEN);
    let k = KleisKeyProvider::load(&c, PATH).unwrap();
    assert_eq!(k.public_key(), fixture_key().public_key());
    assert_eq!(k.name(), "fixture-anchor-key");
    assert_eq!(k.source(), "kleis:computer-audit/anchor-key");
    // It signs like the original.
    let m = b"anchor text";
    assert_eq!(k.sign(m).unwrap(), fixture_key().sign(m).unwrap());
}

fn script(status: u16, response: &str) -> RecordedTransport {
    RecordedTransport::from_json(&format!(
        r#"[{{"method":"GET","path":"/v1/secret/data/{PATH}","require_headers":["X-Vault-Token"],"status":{status},"response":{}}}]"#,
        serde_json::to_string(response).unwrap()
    ))
    .unwrap()
}

#[test]
fn every_way_kleis_can_say_no_is_a_typed_error_and_none_leaks_the_token_or_the_key() {
    let ok_body =
        r#"{"data":{"data":{"private_key":"PRIVATE+KEY+fixture-anchor-key+00000000+AAAA"}}}"#;
    let cases: [(u16, &str, &str); 7] = [
        (401, r#"{"error":"unauthorized"}"#, "refused the token"),
        (403, r#"{"error":"forbidden"}"#, "refused the token"),
        (404, r#"{"error":"not found"}"#, "no secret at that path"),
        (
            503,
            r#"{"error":"Vault is sealed"}"#,
            "sealed or unavailable",
        ),
        (200, "not json at all", "not a KV secret"),
        (200, r#"{"data":{"data":{"other":"x"}}}"#, "no field"),
        (200, ok_body, "malformed signer key"),
    ];
    for (status, body, needle) in cases {
        let c = client(Box::new(script(status, body)), TOKEN);
        let e = KleisKeyProvider::load(&c, PATH).unwrap_err();
        let text = e.to_string();
        assert!(text.contains(needle), "{status}: {text}");
        assert!(
            !text.contains(TOKEN) && !text.contains("PRIVATE+KEY"),
            "{text}"
        );
    }
    // 503 (sealed) is retryable, a refusal is not.
    let sealed = KleisKeyProvider::load(&client(Box::new(script(503, "x")), TOKEN), PATH);
    assert!(matches!(
        sealed,
        Err(AuditError::Http {
            retryable: true,
            ..
        })
    ));
}

#[test]
fn the_client_refuses_what_it_should_not_send_or_trust() {
    for bad in ["", "a b", "tab\there", &"x".repeat(2000)] {
        assert!(KleisHttp::new(
            "http://127.0.0.1:8200",
            Zeroizing::new(bad.to_string()),
            Box::new(PlainHttp::default())
        )
        .is_err());
    }
    let c = client(Box::new(RecordedTransport::new(Vec::new())), TOKEN);
    for bad in ["", "../etc/passwd", "a//b", "a/./b", "a b", "a?x=1", "/abs"] {
        assert!(c.read_field(bad, "f").is_err(), "{bad}");
    }
    // Debug output redacts the token.
    assert!(!format!("{c:?}").contains(TOKEN));
    // A token file must be private and the key location must stay away from the data.
    let dir = tempfile::tempdir().unwrap();
    let tok = dir.path().join("kleis.token");
    std::fs::write(&tok, format!("{TOKEN}\n")).unwrap();
    std::fs::set_permissions(&tok, std::os::unix::fs::PermissionsExt::from_mode(0o644)).unwrap();
    assert!(KleisHttp::token_from_file(&tok).is_err());
    std::fs::set_permissions(&tok, std::os::unix::fs::PermissionsExt::from_mode(0o600)).unwrap();
    assert_eq!(&**KleisHttp::token_from_file(&tok).unwrap(), TOKEN);
    let loc = KleisLocation {
        url: "http://127.0.0.1:8200".into(),
        token_file: tok.clone(),
        path: PATH.into(),
    };
    assert!(loc.check_token_location(&[dir.path()]).is_err());
    assert!(loc
        .check_token_location(&[&dir.path().join("audit")])
        .is_ok());
}

// ---- the live server -----------------------------------------------------------------------------

fn target_dir() -> PathBuf {
    let exe = std::env::current_exe().unwrap();
    exe.parent()
        .unwrap()
        .parent()
        .unwrap()
        .parent()
        .unwrap()
        .to_path_buf()
}

/// The path of a built `kleis` binary, building the zero-dependency core from the checkout if
/// needed. `Err` says why there is none.
fn kleis_bin() -> Result<PathBuf, String> {
    if let Ok(p) = std::env::var("KLEIS_BIN") {
        return Ok(PathBuf::from(p));
    }
    let src =
        PathBuf::from(std::env::var("KLEIS_SRC").unwrap_or_else(|_| "/home/user/kleis".into()));
    if !src.join("src/main.rs").exists() {
        return Err(format!(
            "no kleis checkout at {} (set KLEIS_SRC or KLEIS_BIN)",
            src.display()
        ));
    }
    let out = target_dir().join("release/kleis");
    if out.exists() {
        return Ok(out);
    }
    let work = target_dir().join("kleis-core-src");
    let _ = std::fs::remove_dir_all(&work);
    std::fs::create_dir_all(&work).map_err(|e| e.to_string())?;
    let status = Command::new("cp")
        .arg("-r")
        .arg(src.join("src"))
        .arg(work.join("src"))
        .status()
        .map_err(|e| e.to_string())?;
    if !status.success() {
        return Err("could not copy the kleis sources".into());
    }
    // The kleis workspace needs private git dependencies for its optional parts; the core
    // (`default = []`) needs none, so build it as a standalone package.
    std::fs::write(
        work.join("Cargo.toml"),
        "[package]\nname = \"kleis\"\nversion = \"0.1.0\"\nedition = \"2021\"\n[lib]\npath = \"src/lib.rs\"\n[workspace]\n",
    )
    .map_err(|e| e.to_string())?;
    let st = Command::new(env!("CARGO"))
        .args(["build", "--release", "--bin", "kleis"])
        .current_dir(&work)
        .env("CARGO_TARGET_DIR", target_dir())
        .status()
        .map_err(|e| e.to_string())?;
    if st.success() && out.exists() {
        Ok(out)
    } else {
        Err("building the kleis core failed".into())
    }
}

struct Kleis {
    child: Child,
    port: u16,
    _dir: tempfile::TempDir,
}

impl Drop for Kleis {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn start_kleis(bin: &Path) -> Kleis {
    use std::os::unix::fs::PermissionsExt;
    let dir = tempfile::tempdir().unwrap();
    let write = |name: &str, text: &str| {
        let p = dir.path().join(name);
        std::fs::write(&p, text).unwrap();
        std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o600)).unwrap();
        p
    };
    let digest: String = Sha256::digest(TOKEN.as_bytes())
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    let roots = write("roots", &format!("acme sha256:{digest}\n"));
    let seed = write("seed", "an-unseal-seed-for-the-test-only\n");
    let data = dir.path().join("data");
    std::fs::create_dir(&data).unwrap();
    std::fs::set_permissions(&data, std::fs::Permissions::from_mode(0o700)).unwrap();
    let port = std::net::TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port();
    let child = Command::new(bin)
        .args(["serve", &port.to_string(), data.to_str().unwrap()])
        .env("KLEIS_ROOTS_FILE", &roots)
        .env("KLEIS_UNSEAL_SEED_FILE", &seed)
        .env("KLEIS_NO_ANCHOR", "1")
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let k = Kleis {
        child,
        port,
        _dir: dir,
    };
    let end = std::time::Instant::now() + std::time::Duration::from_secs(10);
    while std::net::TcpStream::connect(("127.0.0.1", port)).is_err() {
        assert!(std::time::Instant::now() < end, "kleis did not start");
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    k
}

/// Records every exchange (for the fixture).
struct Recording {
    inner: PlainHttp,
    log: Mutex<Vec<serde_json::Value>>,
}

impl HttpTransport for &Recording {
    fn send(&self, req: &HttpRequest<'_>) -> Result<HttpResponse, AuditError> {
        let r = self.inner.send(req)?;
        let path = &req.url[req.url.find("/v1/").unwrap()..];
        self.log.lock().unwrap().push(serde_json::json!({
            "method": req.method,
            "path": path,
            "require_headers": ["X-Vault-Token"],
            "status": r.status,
            "response": String::from_utf8_lossy(&r.body),
        }));
        Ok(r)
    }
}

struct Shared(&'static Recording);
impl HttpTransport for Shared {
    fn send(&self, req: &HttpRequest<'_>) -> Result<HttpResponse, AuditError> {
        HttpTransport::send(&self.0, req)
    }
}

#[test]
fn the_provider_loads_a_key_from_a_live_kleis_and_the_key_is_not_on_the_gateways_disk() {
    let bin = match kleis_bin() {
        Ok(b) => b,
        Err(why) => {
            assert!(
                std::env::var("COMPUTER_AUDIT_REQUIRE_KLEIS").as_deref() != Ok("1"),
                "kleis required but unavailable: {why}"
            );
            eprintln!("SKIPPED: {why}");
            return;
        }
    };
    let k = start_kleis(&bin);
    let base = format!("http://127.0.0.1:{}", k.port);
    let recording: &'static Recording = Box::leak(Box::new(Recording {
        inner: PlainHttp::default(),
        log: Mutex::new(Vec::new()),
    }));
    let c = KleisHttp::new(
        &base,
        Zeroizing::new(TOKEN.to_string()),
        Box::new(Shared(recording)),
    )
    .unwrap();

    // Not there yet; a wrong token is refused (401), not confused with "missing".
    assert!(c
        .read_field(PATH, KLEIS_KEY_FIELD)
        .unwrap_err()
        .to_string()
        .contains("no secret"));
    let wrong = KleisHttp::new(
        &base,
        Zeroizing::new("another-root-token-0123456789abcdef-0".to_string()),
        Box::new(PlainHttp::default()),
    )
    .unwrap();
    assert!(wrong
        .read_field(PATH, KLEIS_KEY_FIELD)
        .unwrap_err()
        .to_string()
        .contains("refused the token"));

    // Provision, then load as the gateway would: only the URL, a token file and the path.
    let stored = KleisKeyProvider::store(&c, PATH, fixture_key()).unwrap();
    assert!(matches!(
        KleisKeyProvider::store(&c, PATH, fixture_key()),
        Err(AuditError::AlreadyExists(_))
    ));
    let dir = tempfile::tempdir().unwrap();
    let tok = dir.path().join("token");
    std::fs::write(&tok, format!("{TOKEN}\n")).unwrap();
    std::fs::set_permissions(&tok, std::os::unix::fs::PermissionsExt::from_mode(0o600)).unwrap();
    let loc = KleisLocation {
        url: base.clone(),
        token_file: tok,
        path: PATH.into(),
    };
    let loaded = loc.load(Box::new(PlainHttp::default())).unwrap();
    assert_eq!(loaded.public_key(), stored.public_key());
    assert_eq!(
        loaded.sign(b"m").unwrap(),
        fixture_key().sign(b"m").unwrap()
    );
    // Nothing the provider prints contains the key.
    let printed = format!("{loaded:?}");
    assert!(
        !printed.contains("PRIVATE") && !printed.contains("seed"),
        "{printed}"
    );
    // The sealed store keeps the key opaque on kleis's own disk: the seed text is not in the log.
    let on_disk = std::fs::read_dir(k._dir.path().join("data"))
        .unwrap()
        .flatten()
        .filter(|e| e.path().extension().is_some_and(|x| x == "kvlog"))
        .map(|e| std::fs::read(e.path()).unwrap())
        .collect::<Vec<_>>()
        .concat();
    let needle = fixture_key().encode_private();
    assert!(
        !String::from_utf8_lossy(&on_disk).contains(needle.as_str()),
        "the secret must be sealed at rest in kleis"
    );

    if std::env::var("COMPUTER_AUDIT_RECORD_KLEIS").as_deref() == Ok("1") {
        // Record only the exchanges the fixture tests replay: the write, then the read.
        let all = recording.log.lock().unwrap().clone();
        let interesting: Vec<_> = all
            .into_iter()
            .filter(|e| e["status"].as_u64().is_some_and(|s| s == 200))
            .collect();
        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/kleis-kv.json");
        std::fs::write(
            &path,
            serde_json::to_string_pretty(&interesting).unwrap() + "\n",
        )
        .unwrap();
        eprintln!(
            "recorded {} exchanges to {}",
            interesting.len(),
            path.display()
        );
    }
}

#[test]
fn the_cli_creates_reads_and_rotates_a_key_that_lives_only_in_kleis() {
    let bin = match kleis_bin() {
        Ok(b) => b,
        Err(why) => {
            assert!(
                std::env::var("COMPUTER_AUDIT_REQUIRE_KLEIS").as_deref() != Ok("1"),
                "kleis required but unavailable: {why}"
            );
            eprintln!("SKIPPED: {why}");
            return;
        }
    };
    let k = start_kleis(&bin);
    let dir = tempfile::tempdir().unwrap();
    let tok = dir.path().join("token");
    std::fs::write(&tok, format!("{TOKEN}\n")).unwrap();
    std::fs::set_permissions(&tok, std::os::unix::fs::PermissionsExt::from_mode(0o600)).unwrap();
    let url = format!("http://127.0.0.1:{}", k.port);
    let run = |args: &[&str]| {
        Command::new(env!("CARGO_BIN_EXE_computer-audit"))
            .args(args)
            .output()
            .unwrap()
    };
    let kl = |extra: &[&str]| -> Vec<String> {
        let mut v: Vec<String> = extra.iter().map(|s| (*s).to_string()).collect();
        v.extend(
            [
                "--kleis",
                &url,
                "--kleis-token-file",
                tok.to_str().unwrap(),
                "--kleis-path",
                "ops/anchor",
            ]
            .map(String::from),
        );
        v
    };
    let out = run_vec(&run, &kl(&["keygen", "--name", "kleis-held"]));
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let created = String::from_utf8(out.stdout).unwrap().trim().to_string();
    assert!(created.starts_with("kleis-held+"));
    // A second keygen refuses to overwrite it.
    assert!(!run_vec(&run, &kl(&["keygen"])).status.success());
    // pubkey reads the same key back.
    let out = run_vec(&run, &kl(&["pubkey"]));
    assert_eq!(String::from_utf8(out.stdout).unwrap().trim(), created);
    // rotate signs with the kleis-held key (no key file exists anywhere) and the note verifies
    // under a trust list that pins only that key.
    let new = SoftKey::from_seed("next-key", [8; 32]).unwrap();
    let new_pub = new.verifier().unwrap().encode();
    let trust = dir.path().join("trust.json");
    let out = run_vec(
        &run,
        &kl(&[
            "rotate",
            "--new",
            &new_pub,
            "--effective",
            "5000",
            "--trust",
            trust.to_str().unwrap(),
        ]),
    );
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let set =
        computer_audit::TrustSet::from_json(&std::fs::read_to_string(&trust).unwrap()).unwrap();
    assert!(set.rejected_notes().is_empty());
    assert!(set
        .keys()
        .iter()
        .any(|k| k.key.encode() == new_pub && k.derived_from.is_some()));
    // The kleis flags go together.
    assert_eq!(run(&["keygen", "--kleis", &url]).status.code(), Some(2));
}

fn run_vec(run: &dyn Fn(&[&str]) -> std::process::Output, args: &[String]) -> std::process::Output {
    let refs: Vec<&str> = args.iter().map(String::as_str).collect();
    run(&refs)
}
