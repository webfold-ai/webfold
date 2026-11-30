#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
//! The audit key and the shipping channel, through a live gateway: a key held by a signer in
//! another process, a key held in kleis, a trust list that spans a key rotation, and `https://`
//! shipping to the reference receiver with a private CA.

mod support;
#[path = "../../computer-audit/tests/common/tls.rs"]
mod tls_support;

// tls_support refers to its parent's `server` module for the response type.
#[path = "../../computer-audit/tests/common/server.rs"]
mod server;

use computer_audit::{
    anchor_path, log_path, serve_unix, verify_files, FileKeyProvider, HttpServer, KeyProvider,
    KeyWindow, Receiver, ReceiverConfig, RotationNote, ServerLimits, SignerCore, SignerPolicy,
    SignerState, SoftKey, TrustSet, VerifierKey, VerifyOptions, WebhookSecret,
};
use computer_gateway::audit::GatewayAudit;
use computer_gateway::config::{KleisKeyConfig, ShipConfig, SignerKeyConfig, TlsConfig};
use serde_json::{json, Value};
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use support::*;
use zeroize::Zeroizing;

const SECRET: &str = "0123456789abcdef0123456789abcdef0123456789abcdef";

fn private(dir: &Path, name: &str, text: &str) -> PathBuf {
    let p = dir.join(name);
    std::fs::write(&p, text).unwrap();
    std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o600)).unwrap();
    p
}

async fn sleeper(f: &Fixture) -> String {
    let (status, v) = f
        .create(json!({ "workload": "sleeper", "width": 640, "height": 480 }))
        .await;
    assert_eq!(status, 201, "{v}");
    v["id"].as_str().unwrap().to_string()
}

async fn delete(f: &Fixture, id: &str) {
    let r = http(
        f.addr,
        "DELETE",
        &format!("/v1/computers/{id}"),
        &[("x-ptyktos-tenant", TENANT)],
        None,
    )
    .await;
    assert!(r.status < 300, "{}", r.status);
}

fn copy_tree(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for e in std::fs::read_dir(from).unwrap() {
        let e = e.unwrap();
        let dest = to.join(e.file_name());
        if e.file_type().unwrap().is_dir() {
            copy_tree(&e.path(), &dest);
        } else {
            std::fs::copy(e.path(), &dest).unwrap();
        }
    }
}

fn opts(
    tweak: impl Fn(&mut computer_gateway::config::AuditConfig, &Path) + Send + Sync + 'static,
) -> AuditOpts {
    AuditOpts {
        tweak: Some(Arc::new(tweak)),
        ..AuditOpts::default()
    }
}

#[tokio::test]
async fn a_gateway_whose_key_lives_in_a_signer_process_produces_a_verifiable_record() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::set_permissions(dir.path(), std::fs::Permissions::from_mode(0o700)).unwrap();
    let key = SoftKey::from_seed("signer-held", [31; 32]).unwrap();
    let verifier = key.verifier().unwrap();
    let core = Arc::new(SignerCore::new(
        Arc::new(key),
        Zeroizing::new(SECRET.as_bytes().to_vec()),
        SignerState::open(&dir.path().join("signer-state")).unwrap(),
        SignerPolicy::default(),
    ));
    let sock = dir.path().join("sign.sock");
    let _server = serve_unix(core.clone(), &sock, 0o600, &[]).unwrap();
    let secret = private(dir.path(), "secret", SECRET);
    let (s2, pk) = (sock.clone(), verifier.encode());
    let f = Fixture::start_full(
        |_| {},
        Some(opts(move |a, _| {
            a.key_file = None;
            a.key_signer = Some(SignerKeyConfig {
                socket: Some(s2.clone()),
                url: None,
                secret_file: secret.clone(),
                expect_public_key: Some(pk.clone()),
                tls: None,
            });
        })),
    )
    .await;
    let id = sleeper(&f).await;
    let control = f.mint(&id, "control", 600).await;
    f.post_bearer(&id, "takeover", &control, json!({ "reason": "x" }))
        .await;
    delete(&f, &id).await;
    let mut o = VerifyOptions::new(vec![verifier.clone()]);
    o.require_sealed = true;
    let rep = verify_files(
        &log_path(&f.audit_dir(), &id),
        &anchor_path(&f.anchor_dir(), &id),
        &o,
    )
    .unwrap();
    assert!(rep.sealed && rep.anchors >= 3);
    assert_eq!(f.audit.as_ref().unwrap().verifier_key(), verifier.encode());
    assert!(
        core.stats()
            .signed
            .load(std::sync::atomic::Ordering::Relaxed)
            >= rep.anchors
    );
}

#[tokio::test]
async fn a_signer_presenting_the_wrong_key_or_nobody_listening_stops_the_gateway_from_starting() {
    let dir = tempfile::tempdir().unwrap();
    let secret = private(dir.path(), "secret", SECRET);
    let key = SoftKey::from_seed("signer-held", [31; 32]).unwrap();
    let core = Arc::new(SignerCore::new(
        Arc::new(key),
        Zeroizing::new(SECRET.as_bytes().to_vec()),
        SignerState::open(&dir.path().join("st")).unwrap(),
        SignerPolicy::default(),
    ));
    let sock = dir.path().join("s.sock");
    let _server = serve_unix(core, &sock, 0o600, &[]).unwrap();
    let base = |s: Option<PathBuf>, expect: Option<String>| computer_gateway::config::AuditConfig {
        dir: dir.path().join("a"),
        anchor_dir: dir.path().join("b"),
        key_file: None,
        key_kleis: None,
        key_signer: Some(SignerKeyConfig {
            socket: s,
            url: None,
            secret_file: secret.clone(),
            expect_public_key: expect,
            tls: None,
        }),
        trust_list: None,
        anchor_every_events: 64,
        anchor_interval_secs: 30,
        anchor_on_transition: true,
        fail_grace_secs: 60,
        on_tamper: computer_gateway::config::TamperPolicy::Refuse,
        ship: None,
    };
    let other = SoftKey::from_seed("someone-else", [1; 32])
        .unwrap()
        .verifier()
        .unwrap()
        .encode();
    let e = GatewayAudit::open(&base(Some(sock.clone()), Some(other)))
        .err()
        .unwrap();
    assert!(e.contains("not the one that was configured"), "{e}");
    let e = GatewayAudit::open(&base(Some(dir.path().join("nobody.sock")), None))
        .err()
        .unwrap();
    assert!(e.contains("signer"), "{e}");
    assert!(GatewayAudit::open(&base(Some(sock), None)).is_ok());
}

/// A key rotated between two runs: the new run signs with key two, and a trust list that pins
/// only key one and carries the rotation note keeps the old record verifiable and recoverable.
#[tokio::test]
async fn a_rotated_key_with_a_trust_list_recovers_and_verifies_the_older_records() {
    let f = Fixture::start_audited(|_| {}).await;
    let id = sleeper(&f).await;
    let control = f.mint(&id, "control", 600).await;
    f.post_bearer(&id, "takeover", &control, json!({ "reason": "x" }))
        .await;
    // "Crash" while the Computer runs.
    let snap = tempfile::tempdir().unwrap();
    let (audit2, anchors2) = (snap.path().join("audit"), snap.path().join("anchors"));
    copy_tree(&f.audit_dir(), &audit2);
    copy_tree(&f.anchor_dir(), &anchors2);

    let key1_path = f.base.path().join("keys/anchor.key");
    let key1 = FileKeyProvider::load(&key1_path, &[]).unwrap();
    let key2_path = snap.path().join("keys/anchor2.key");
    std::fs::create_dir_all(key2_path.parent().unwrap()).unwrap();
    let key2 = FileKeyProvider::create(&key2_path, "audit-anchor-2").unwrap();
    let (v1, v2) = (key1.verifier().unwrap(), key2.verifier().unwrap());
    let now = computer_audit::SystemWallClock;
    let effective = computer_audit::WallClock::now_ms(&now) + 1;
    let note = RotationNote::sign(0, &v2, effective, 0, &key1).unwrap();

    let mut trust = TrustSet::new();
    trust.pin(v1.clone(), KeyWindow::FOREVER);
    trust.add_rotation(note.clone()).unwrap();
    let trust_path = snap.path().join("trust.json");
    std::fs::write(&trust_path, trust.to_json()).unwrap();
    std::thread::sleep(std::time::Duration::from_millis(5));

    let mut cfg = f.state.cfg.audit.clone().unwrap();
    cfg.dir = audit2.clone();
    cfg.anchor_dir = anchors2.clone();
    cfg.key_file = Some(key2_path.clone());

    // Key two alone does not vouch for the older anchors: the record is suspect, not sealed.
    let alone = GatewayAudit::open(&cfg).unwrap();
    let rec = alone.recover();
    assert!(rec.sealed.is_empty() && rec.suspect.len() == 1, "{rec:?}");
    // A trust list that does not contain the signing key is refused at start.
    let mut only_old = TrustSet::new();
    only_old.pin(v1.clone(), KeyWindow::FOREVER);
    let only_old_path = snap.path().join("only-old.json");
    std::fs::write(&only_old_path, only_old.to_json()).unwrap();
    cfg.trust_list = Some(only_old_path);
    assert!(GatewayAudit::open(&cfg)
        .err()
        .unwrap()
        .contains("not trusted"));

    // Quarantine from the first attempt must not stand in the way of the real run: start over
    // from a fresh copy.
    let (audit3, anchors3) = (snap.path().join("audit3"), snap.path().join("anchors3"));
    copy_tree(&f.audit_dir(), &audit3);
    copy_tree(&f.anchor_dir(), &anchors3);
    cfg.dir = audit3.clone();
    cfg.anchor_dir = anchors3.clone();
    cfg.trust_list = Some(trust_path);
    let restarted = GatewayAudit::open(&cfg).unwrap();
    assert_eq!(restarted.verifier_key(), v2.encode());
    let rec = restarted.recover();
    assert_eq!(rec.sealed, vec![id.clone()], "{rec:?}");
    let mut o = VerifyOptions::with_trust(trust);
    o.require_sealed = true;
    let rep = verify_files(&log_path(&audit3, &id), &anchor_path(&anchors3, &id), &o).unwrap();
    assert!(rep.sealed);
    // Old key only, no rotation: the sealing anchor (key two) is refused.
    let mut old_only = VerifyOptions::new(vec![v1]);
    old_only.require_sealed = true;
    assert!(verify_files(
        &log_path(&audit3, &id),
        &anchor_path(&anchors3, &id),
        &old_only
    )
    .is_err());
    let _ = note;
}

#[tokio::test]
async fn shipping_over_https_with_a_private_ca_reaches_a_receiver_that_verifies_the_sealed_record()
{
    let dir = tempfile::tempdir().unwrap();
    let ca = tls_support::ca("gateway test CA");
    let leaf = tls_support::leaf(&ca, &["localhost"], -1, 30);
    let cert = tls_support::write_pem(dir.path(), "chain.pem", &leaf.cert_pem);
    let key = private(dir.path(), "tls.key", &leaf.key_pem);
    let bundle = tls_support::write_pem(dir.path(), "ca.pem", &ca.pem);
    let bearer = private(dir.path(), "bearer", "rx-bearer-0123456789abcdef");
    let ws = "whsec_dGVzdC1zZWNyZXQtdmFsdWUtMDEyMzQ1Njc4OQ==";
    let wsf = private(dir.path(), "whsec", ws);

    // The receiver trusts whatever key the fixture generates; learn it after the fixture starts,
    // so start the receiver lazily through a shared trust set.
    let rx_root = dir.path().join("rx");
    let trust_cell: Arc<std::sync::Mutex<Option<Arc<Receiver>>>> =
        Arc::new(std::sync::Mutex::new(None));
    let cell = trust_cell.clone();
    let handler: Arc<dyn computer_audit::RequestHandler> = Arc::new(
        move |req: &computer_audit::ServerRequest| match cell.lock().unwrap().as_ref() {
            Some(r) => r.handle(req),
            None => computer_audit::ServerResponse::json(503, &json!({ "error": "starting" })),
        },
    );
    let server = HttpServer::bind_tls(
        "127.0.0.1:0".parse().unwrap(),
        ServerLimits::default(),
        handler,
        computer_audit::tls_server_config(&cert, &key).unwrap(),
    )
    .unwrap();
    let base = format!("https://localhost:{}", server.local_addr().port());
    let state_dir = dir.path().join("ship-state");
    let ship = ShipConfig {
        audit_url: Some(format!("{base}/v1/audit")),
        anchor_url: Some(format!("{base}/v1/anchors")),
        bearer_file: Some(bearer),
        webhook_secret_file: Some(wsf),
        include_tenant: true,
        tls: Some(TlsConfig {
            ca_bundle: Some(bundle),
            ..TlsConfig::default()
        }),
        state_dir: Some(state_dir.clone()),
    };
    let f = Fixture::start_full(
        |_| {},
        Some(AuditOpts {
            ship: Some(ship),
            ..AuditOpts::default()
        }),
    )
    .await;
    let verifier = VerifierKey::parse(&f.audit.as_ref().unwrap().verifier_key()).unwrap();
    let mut rc = ReceiverConfig::new(
        rx_root.clone(),
        TrustSet::forever(std::slice::from_ref(&verifier)),
    );
    rc.bearer = Some(Zeroizing::new("rx-bearer-0123456789abcdef".to_string()));
    rc.webhook_secret = Some(WebhookSecret::parse(ws).unwrap());
    *trust_cell.lock().unwrap() = Some(Arc::new(Receiver::new(rc).unwrap()));

    let id = sleeper(&f).await;
    let control = f.mint(&id, "control", 600).await;
    f.post_bearer(&id, "takeover", &control, json!({ "reason": "x" }))
        .await;
    delete(&f, &id).await;
    let verified = rx_root.join(&id).join("verified.json");
    wait_for("the receiver to verify the sealed record", || {
        std::fs::read_to_string(&verified)
            .ok()
            .and_then(|t| serde_json::from_str::<Value>(&t).ok())
            .is_some_and(|v| v["ok"] == true)
    })
    .await;
    // The receiver's copy verifies on its own with only the public key.
    let mut o = VerifyOptions::new(vec![verifier]);
    o.require_sealed = true;
    verify_files(
        &rx_root.join(&id).join("audit.log"),
        &rx_root.join(&id).join("anchors.log"),
        &o,
    )
    .unwrap();
    assert!(!rx_root.join(&id).join("ALARM").exists());
    // The shipper kept its place.
    wait_for("the shipper state to say done", || {
        computer_audit::ShipState::load(&log_path(&f.audit_dir(), &id).with_file_name("ship.state"))
            .done
            || computer_audit::ShipState::load(&state_dir.join(format!("{id}.ship"))).done
    })
    .await;
}

// ---- kleis ---------------------------------------------------------------------------------------

fn kleis_bin() -> Option<PathBuf> {
    if let Ok(p) = std::env::var("KLEIS_BIN") {
        return Some(PathBuf::from(p));
    }
    let exe = std::env::current_exe().ok()?;
    let p = exe.parent()?.parent()?.parent()?.join("release/kleis");
    p.exists().then_some(p)
}

struct Kleis(std::process::Child, u16);
impl Drop for Kleis {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

const TOKEN: &str = "root-token-for-the-test-0123456789abcdef";

fn start_kleis(bin: &Path, dir: &Path) -> Kleis {
    use sha2::Digest as _;
    let digest: String = sha2::Sha256::digest(TOKEN.as_bytes())
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    let roots = private(dir, "roots", &format!("acme sha256:{digest}\n"));
    let seed = private(dir, "seed", "an-unseal-seed-for-the-test-only\n");
    let data = dir.join("data");
    std::fs::create_dir(&data).unwrap();
    std::fs::set_permissions(&data, std::fs::Permissions::from_mode(0o700)).unwrap();
    let port = std::net::TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port();
    let child = std::process::Command::new(bin)
        .args(["serve", &port.to_string(), data.to_str().unwrap()])
        .env("KLEIS_ROOTS_FILE", roots)
        .env("KLEIS_UNSEAL_SEED_FILE", seed)
        .env("KLEIS_NO_ANCHOR", "1")
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .unwrap();
    let k = Kleis(child, port);
    let end = std::time::Instant::now() + std::time::Duration::from_secs(10);
    while std::net::TcpStream::connect(("127.0.0.1", port)).is_err() {
        assert!(std::time::Instant::now() < end, "kleis did not start");
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    k
}

#[tokio::test]
async fn a_gateway_whose_key_is_unsealed_from_a_live_kleis_signs_a_verifiable_record() {
    let Some(bin) = kleis_bin() else {
        assert!(
            std::env::var("COMPUTER_AUDIT_REQUIRE_KLEIS").as_deref() != Ok("1"),
            "kleis required but not built"
        );
        eprintln!("SKIPPED: no kleis binary (set KLEIS_BIN or build it via the computer-audit kleis test)");
        return;
    };
    let kd = tempfile::tempdir().unwrap();
    let kleis = start_kleis(&bin, kd.path());
    let url = format!("http://127.0.0.1:{}", kleis.1);
    let token = private(kd.path(), "token", &format!("{TOKEN}\n"));
    // Provision the key through the same client the gateway uses.
    let secret_key = SoftKey::from_seed("kleis-held", [77; 32]).unwrap();
    let verifier = secret_key.verifier().unwrap();
    {
        let c = computer_audit::KleisHttp::new(
            &url,
            Zeroizing::new(TOKEN.to_string()),
            Box::new(computer_audit::PlainHttp::default()),
        )
        .unwrap();
        computer_audit::KleisKeyProvider::store(&c, "ops/anchor", secret_key).unwrap();
    }
    let (u2, t2) = (url.clone(), token.clone());
    let f = Fixture::start_full(
        |_| {},
        Some(opts(move |a, _| {
            a.key_file = None;
            a.key_kleis = Some(KleisKeyConfig {
                url: u2.clone(),
                token_file: t2.clone(),
                path: "ops/anchor".into(),
                tls: None,
            });
        })),
    )
    .await;
    let id = sleeper(&f).await;
    delete(&f, &id).await;
    let mut o = VerifyOptions::new(vec![verifier.clone()]);
    o.require_sealed = true;
    verify_files(
        &log_path(&f.audit_dir(), &id),
        &anchor_path(&f.anchor_dir(), &id),
        &o,
    )
    .unwrap();
    assert_eq!(f.audit.as_ref().unwrap().verifier_key(), verifier.encode());
    // A wrong path or a missing key stops the gateway at start rather than running unaudited.
    let mut cfg = f.state.cfg.audit.clone().unwrap();
    cfg.key_kleis.as_mut().unwrap().path = "ops/missing".into();
    let e = GatewayAudit::open(&cfg).err().unwrap();
    assert!(e.contains("no secret at that path"), "{e}");
    let _ = (KeyProvider::name(
        &FileKeyProvider::create(&kd.path().join("unused"), "x").unwrap(),
    ),);
}
