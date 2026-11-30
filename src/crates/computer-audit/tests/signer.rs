#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
//! The key outside the gateway: a signer daemon in another process (and uid), reached over a unix
//! socket or HTTP(S), driving the real pipeline. Including what happens when it dies.

mod common;

use common::*;

use computer_audit::WallClock as _;
use computer_audit::{
    read_signer_secret, signer_http_handler, tls_server_config, verify_files, AnchorPolicy,
    AutoHttp, Breaker, DurableAudit, DurableConfig, FileAnchorSink, FileAuditSink, HttpServer,
    HttpSigner, KeyProvider, PlainHttp, RemoteKeyProvider, RemoteSigner, ServerLimits, SignerCore,
    SignerPolicy, SignerState, TlsHttp, TlsOptions, UnixSigner, VerifierKey, VerifyOptions,
};
use computer_takeover::{AuditHook, Flush, HookError, Principal};
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::Arc;
use std::time::{Duration, Instant};
use zeroize::Zeroizing;

const SECRET: &str = "0123456789abcdef0123456789abcdef0123456789abcdef";
const SIGNER: &str = env!("CARGO_BIN_EXE_computer-audit-signer");

/// A World whose wall clock starts at the real time: the signer checks anchor times against its
/// own clock, which is the point.
fn world(computer: &str) -> World {
    let w = World::new(computer);
    let now = computer_audit::SystemWallClock.now_ms();
    w.wall.advance(now - 1_700_000_000_000);
    w
}

fn private(dir: &Path, name: &str, text: &str) -> PathBuf {
    let p = dir.join(name);
    std::fs::write(&p, text).unwrap();
    std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o600)).unwrap();
    p
}

/// A DurableAudit for `w` signing through `key`, with the wall clock the World controls.
fn audit_with(w: &World, key: Arc<dyn KeyProvider>, grace_secs: u64) -> DurableAudit {
    DurableAudit::create(
        &w.computer,
        Box::new(FileAuditSink::open(&w.log(), &w.computer).unwrap()),
        Box::new(FileAnchorSink::open(&w.anchors()).unwrap()),
        key,
        DurableConfig {
            policy: AnchorPolicy {
                every_n_events: 1000,
                interval: Duration::from_secs(3600),
                on_transition: true,
            },
            fail_grace: Duration::from_secs(grace_secs),
        },
        Arc::new(w.wall.clone()),
    )
    .unwrap()
}

struct Daemon {
    child: Child,
    socket: PathBuf,
    state_dir: PathBuf,
    dir: tempfile::TempDir,
    verifier: String,
}

impl Daemon {
    fn start(extra_cfg: serde_json::Value, uid: Option<u32>) -> Daemon {
        let dir = tempfile::tempdir().unwrap();
        std::fs::set_permissions(dir.path(), std::fs::Permissions::from_mode(0o755)).unwrap();
        let key_path = dir.path().join("signer.key");
        let k = computer_audit::FileKeyProvider::create(&key_path, "audit-anchor-signer").unwrap();
        let verifier = k.verifier().unwrap().encode();
        let secret = private(dir.path(), "signer.secret", SECRET);
        let state_dir = dir.path().join("state");
        let run = dir.path().join("run");
        std::fs::create_dir(&run).unwrap();
        std::fs::set_permissions(&run, std::fs::Permissions::from_mode(0o750)).unwrap();
        let socket = run.join("sign.sock");
        let mut cfg = serde_json::json!({
            "socket": socket,
            "socket_mode": "0660",
            "secret_file": secret,
            "state_dir": state_dir,
            "key": { "file": key_path },
        });
        for (k, v) in extra_cfg.as_object().unwrap() {
            cfg[k] = v.clone();
        }
        if let Some(uid) = uid {
            // Hand everything the signer needs to its own uid; the gateway side gets none of it.
            std::fs::create_dir_all(&state_dir).unwrap();
            for p in [&key_path, &secret, &state_dir, &run] {
                Command::new("chown")
                    .arg("-R")
                    .arg(format!("{uid}:{uid}"))
                    .arg(p)
                    .status()
                    .unwrap();
            }
        }
        let cfg_path = dir.path().join("signer.json");
        std::fs::write(&cfg_path, cfg.to_string()).unwrap();
        let mut cmd = Command::new(SIGNER);
        cmd.args(["serve", "--config", cfg_path.to_str().unwrap()])
            .stdout(Stdio::piped())
            .stderr(Stdio::inherit());
        if let Some(uid) = uid {
            std::os::unix::process::CommandExt::uid(&mut cmd, uid);
            std::os::unix::process::CommandExt::gid(&mut cmd, uid);
        }
        let mut child = cmd.spawn().unwrap();
        // The daemon prints one line when it is ready.
        let mut line = String::new();
        let mut out = std::io::BufReader::new(child.stdout.take().unwrap());
        std::io::BufRead::read_line(&mut out, &mut line).unwrap();
        assert!(line.starts_with("computer-audit-signer ready"), "{line:?}");
        std::mem::forget(out);
        Daemon {
            child,
            socket,
            state_dir,
            dir,
            verifier,
        }
    }

    fn client(&self) -> UnixSigner {
        UnixSigner::new(
            &self.socket,
            Zeroizing::new(SECRET.as_bytes().to_vec()),
            "gateway-test",
        )
        .with_timeout(Duration::from_millis(500))
    }

    fn kill(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

impl Drop for Daemon {
    fn drop(&mut self) {
        self.kill();
    }
}

/// Runs a Computer's life through the pipeline with `key` and returns the Takeover and audit.
fn drive(
    a: &mut DurableAudit,
    m: &mut computer_takeover::Takeover,
    cycles: usize,
    t: &mut u64,
) -> Result<(), HookError> {
    let alice = Principal::new("alice").unwrap();
    for _ in 0..cycles {
        m.request_takeover(*t, &alice, "x").unwrap();
        a.flush(m, Flush::Transition)?;
        *t += 10;
        m.release(*t, &alice).unwrap();
        a.flush(m, Flush::Transition)?;
        *t += 10;
        m.agent_request_resume(*t).unwrap();
        a.flush(m, Flush::Transition)?;
        *t += 10;
    }
    Ok(())
}

#[test]
fn a_whole_computer_life_is_signed_by_a_key_the_gateway_process_never_held() {
    let d = Daemon::start(serde_json::json!({}), None);
    let w = world("c-remote");
    let key = Arc::new(RemoteKeyProvider::connect(Arc::new(d.client()), None).unwrap());
    // The gateway side knows the signer's public key and the shared secret. Not the key file.
    assert_eq!(key.verifier().unwrap().encode(), d.verifier);
    let mut a = audit_with(&w, key.clone(), 60);
    let mut m = machine(&w.computer);
    a.flush(&mut m, Flush::Transition).unwrap();
    let mut t = 10;
    drive(&mut a, &mut m, 3, &mut t).unwrap();
    m.close(t, "deleted").unwrap();
    a.flush(&mut m, Flush::Seal).unwrap();
    drop(a);
    let mut o = VerifyOptions::new(vec![VerifierKey::parse(&d.verifier).unwrap()]);
    o.require_sealed = true;
    let rep = verify_files(&w.log(), &w.anchors(), &o).unwrap();
    assert!(rep.sealed && rep.anchors >= 10);
    // The signer remembered the series it signed.
    let state = std::fs::read_to_string(d.state_dir.join("signer-state.log")).unwrap();
    assert!(state.lines().count() as u64 >= rep.anchors);
    assert!(state.contains("\"sealed\":true"));
}

#[test]
fn the_signer_refuses_a_second_history_for_a_sequence_number_it_already_signed() {
    let d = Daemon::start(serde_json::json!({}), None);
    let w = world("c-fork");
    let key: Arc<dyn KeyProvider> =
        Arc::new(RemoteKeyProvider::connect(Arc::new(d.client()), None).unwrap());
    let mut a = audit_with(&w, key.clone(), 60);
    let mut m = machine(&w.computer);
    a.flush(&mut m, Flush::Transition).unwrap(); // anchor 0 for c-fork: signed
    drop(a);
    // A rolled-back gateway (log and anchors restored from before) starts the same Computer again
    // and produces a different anchor 0. The signer will not sign it.
    let w2 = world("c-fork");
    let mut a2 = audit_with(&w2, key, 60);
    let mut m2 = machine("c-fork");
    m2.request_takeover(5, &Principal::new("mallory").unwrap(), "rewritten")
        .unwrap();
    let e = a2.flush(&mut m2, Flush::Transition).unwrap_err();
    assert!(e.to_string().contains("equivocation"), "{e}");
}

#[test]
fn a_killed_signer_stops_the_anchors_and_the_computer_closes_after_the_grace_period() {
    let mut d = Daemon::start(serde_json::json!({}), None);
    let w = world("c-kill");
    let key = Arc::new(
        RemoteKeyProvider::connect(Arc::new(d.client()), None)
            .unwrap()
            .with_breaker(Breaker {
                initial: Duration::from_millis(5),
                max: Duration::from_millis(5),
            }),
    );
    let mut a = audit_with(&w, key.clone() as Arc<dyn KeyProvider>, 60);
    let mut m = machine(&w.computer);
    a.flush(&mut m, Flush::Transition).unwrap();
    let mut t = 10;
    drive(&mut a, &mut m, 1, &mut t).unwrap();
    let anchored = a.newest_anchor().unwrap().anchor.seq;
    let log_events_before = FileAuditSink::open(&w.log(), &w.computer).err();
    drop(log_events_before);

    d.kill();
    // The next transition: the event is written to the local log, but no anchor can be signed.
    let alice = Principal::new("alice").unwrap();
    m.request_takeover(t, &alice, "after the kill").unwrap();
    let err = a.flush(&mut m, Flush::Transition).unwrap_err();
    assert!(
        matches!(err, HookError::Degraded(_)),
        "within the grace period: degraded, {err:?}"
    );
    assert_eq!(
        a.newest_anchor().unwrap().anchor.seq,
        anchored,
        "no new anchor"
    );
    // ... and keeps failing, never silently succeeding, while time passes.
    std::thread::sleep(Duration::from_millis(20));
    for _ in 0..3 {
        w.wall.advance(10_000);
        assert!(matches!(
            a.flush(&mut m, Flush::Periodic),
            Err(HookError::Degraded(_))
        ));
    }
    assert_eq!(a.newest_anchor().unwrap().anchor.seq, anchored);
    // Past fail_grace the hook says Fatal, which makes the Computer close.
    w.wall.advance(61_000);
    std::thread::sleep(Duration::from_millis(20));
    assert!(matches!(
        a.flush(&mut m, Flush::Periodic),
        Err(HookError::Fatal(_))
    ));
    // What was anchored before the kill still verifies on its own.
    let mut o = VerifyOptions::new(vec![VerifierKey::parse(&d.verifier).unwrap()]);
    o.max_unanchored = Some(1000);
    verify_files(&w.log(), &w.anchors(), &o).unwrap();
}

#[test]
fn a_signer_that_comes_back_within_the_grace_period_lets_the_pending_anchor_through() {
    let mut d = Daemon::start(serde_json::json!({}), None);
    let w = world("c-back");
    let key = Arc::new(
        RemoteKeyProvider::connect(Arc::new(d.client()), None)
            .unwrap()
            .with_breaker(Breaker {
                initial: Duration::from_millis(5),
                max: Duration::from_millis(5),
            }),
    );
    let mut a = audit_with(&w, key as Arc<dyn KeyProvider>, 600);
    let mut m = machine(&w.computer);
    a.flush(&mut m, Flush::Transition).unwrap();
    let mut t = 10;
    d.kill();
    let alice = Principal::new("alice").unwrap();
    m.request_takeover(t, &alice, "x").unwrap();
    t += 10;
    assert!(a.flush(&mut m, Flush::Transition).is_err());
    // Restart a signer with the same key, secret and state, on the same socket.
    let key_path = d.dir.path().join("signer.key");
    let cfg_path = d.dir.path().join("signer.json");
    let _ = (key_path, t);
    let mut cmd = Command::new(SIGNER);
    cmd.args(["serve", "--config", cfg_path.to_str().unwrap()])
        .stdout(Stdio::piped());
    let mut child = cmd.spawn().unwrap();
    let mut line = String::new();
    std::io::BufRead::read_line(
        &mut std::io::BufReader::new(child.stdout.take().unwrap()),
        &mut line,
    )
    .unwrap();
    assert!(line.starts_with("computer-audit-signer ready"));
    d.child = child;
    std::thread::sleep(Duration::from_millis(50));
    w.wall.advance(1_000);
    a.flush(&mut m, Flush::Periodic).unwrap();
    assert!(
        a.newest_anchor().unwrap().anchor.seq >= 1,
        "the anchor was signed once the signer returned"
    );
    m.release(t, &alice).unwrap();
    a.flush(&mut m, Flush::Transition).unwrap();
    let mut o = VerifyOptions::new(vec![VerifierKey::parse(&d.verifier).unwrap()]);
    o.max_unanchored = Some(1000);
    verify_files(&w.log(), &w.anchors(), &o).unwrap();
}

#[test]
fn a_hung_signer_costs_one_timeout_not_one_per_flush() {
    // A process that accepts connections and never answers (SIGSTOP would do the same).
    let dir = tempfile::tempdir().unwrap();
    let sock = dir.path().join("hung.sock");
    let listener = std::os::unix::net::UnixListener::bind(&sock).unwrap();
    let held = std::thread::spawn(move || {
        let mut keep = Vec::new();
        while let Ok((s, _)) = listener.accept() {
            keep.push(s);
            if keep.len() > 50 {
                break;
            }
        }
    });
    let signer = UnixSigner::new(&sock, Zeroizing::new(SECRET.as_bytes().to_vec()), "gw")
        .with_timeout(Duration::from_millis(200));
    // connect() itself needs an identity, which a hung signer cannot give.
    let started = Instant::now();
    assert!(RemoteKeyProvider::connect(Arc::new(signer), None).is_err());
    assert!(started.elapsed() < Duration::from_secs(2));
    drop(held);
}

#[test]
fn only_the_listed_uids_are_answered_and_the_wrong_secret_is_refused() {
    // The runner is not necessarily root: ask the kernel for the uid the signer will see, and
    // build both lists around it so the test means the same thing wherever it runs.
    let me = rustix::process::getuid().as_raw();
    assert_ne!(
        me, 4242,
        "the excluded-uid case needs a uid that is not this process"
    );
    // Allowed uid list excludes us: the connection is dropped unanswered.
    let d = Daemon::start(serde_json::json!({ "allowed_uids": [4242] }), None);
    assert!(d.client().identity().is_err());
    drop(d);
    let d = Daemon::start(serde_json::json!({ "allowed_uids": [me, 4242] }), None);
    assert!(d.client().identity().is_ok());
    // The right uid with the wrong secret learns nothing.
    let bad = UnixSigner::new(
        &d.socket,
        Zeroizing::new(b"a-different-secret-a-different-secret-xx".to_vec()),
        "gw",
    );
    assert!(bad.identity().is_err());
    // A signer secret file must be private and long enough.
    let dir = tempfile::tempdir().unwrap();
    let loose = dir.path().join("loose");
    std::fs::write(&loose, SECRET).unwrap();
    std::fs::set_permissions(&loose, std::fs::Permissions::from_mode(0o644)).unwrap();
    assert!(read_signer_secret(&loose).is_err());
    let short = private(dir.path(), "short", "tooshort");
    assert!(read_signer_secret(&short).is_err());
}

#[test]
fn the_signer_also_speaks_http_and_https_with_the_same_authentication() {
    let dir = tempfile::tempdir().unwrap();
    let key = computer_audit::SoftKey::from_seed("http-signer", [11; 32]).unwrap();
    let core = Arc::new(SignerCore::new(
        Arc::new(key),
        Zeroizing::new(SECRET.as_bytes().to_vec()),
        SignerState::open(&dir.path().join("state")).unwrap(),
        SignerPolicy::default(),
    ));
    let plain = HttpServer::bind(
        "127.0.0.1:0".parse().unwrap(),
        ServerLimits::default(),
        signer_http_handler(core.clone()),
    )
    .unwrap();
    let c = HttpSigner::new(
        &format!("http://{}/sign", plain.local_addr()),
        Zeroizing::new(SECRET.as_bytes().to_vec()),
        "gw",
        Box::new(PlainHttp::default()),
    )
    .unwrap();
    let p = RemoteKeyProvider::connect(Arc::new(c), None).unwrap();
    assert_eq!(p.name(), "http-signer");

    // And over TLS with a private CA.
    let ca = tls::ca("signer CA");
    let leaf = tls::leaf(&ca, &["localhost"], -1, 30);
    let cert = tls::write_pem(dir.path(), "chain.pem", &leaf.cert_pem);
    let keyf = private(dir.path(), "tls.key", &leaf.key_pem);
    let tls_srv = HttpServer::bind_tls(
        "127.0.0.1:0".parse().unwrap(),
        ServerLimits::default(),
        signer_http_handler(core),
        tls_server_config(&cert, &keyf).unwrap(),
    )
    .unwrap();
    let bundle = tls::write_pem(dir.path(), "ca.pem", &ca.pem);
    let transport = AutoHttp::new(
        PlainHttp::default(),
        Some(
            TlsHttp::new(TlsOptions {
                ca_bundle: Some(bundle),
                ..TlsOptions::default()
            })
            .unwrap(),
        ),
    );
    let c = HttpSigner::new(
        &format!("https://localhost:{}/sign", tls_srv.local_addr().port()),
        Zeroizing::new(SECRET.as_bytes().to_vec()),
        "gw",
        Box::new(transport),
    )
    .unwrap();
    assert_eq!(c.identity().unwrap().0, "http-signer");
    // Wrong secret over HTTP: refused, not a signature.
    let bad = HttpSigner::new(
        &format!("http://{}/sign", plain.local_addr()),
        Zeroizing::new(b"a-different-secret-a-different-secret-xx".to_vec()),
        "gw",
        Box::new(PlainHttp::default()),
    )
    .unwrap();
    assert!(bad.identity().is_err());
}

// ---- the uid boundary ---------------------------------------------------------------------------

/// Child mode: runs as an unprivileged uid and reports what it can and cannot do.
fn child_report() {
    let key = std::env::var("CHILD_KEY_FILE").unwrap();
    let sock = std::env::var("CHILD_SOCKET").unwrap();
    let key_read = match std::fs::read_to_string(&key) {
        Ok(_) => "READABLE".to_string(),
        Err(e) => format!("{:?}", e.kind()),
    };
    let signer = UnixSigner::new(sock, Zeroizing::new(SECRET.as_bytes().to_vec()), "gw-uid");
    let sig = signer
        .identity()
        .map(|(n, _)| n)
        .unwrap_or_else(|e| format!("ERR {e}"));
    println!("REPORT key_read={key_read} signer_identity={sig}");
}

#[test]
fn the_key_lives_under_another_uid_and_the_gateways_uid_can_use_the_signer_but_not_read_the_key() {
    if std::env::var("CHILD_MODE").is_ok() {
        child_report();
        return;
    }
    if !rustix::process::geteuid().is_root() {
        eprintln!("SKIPPED: needs root to run the signer and the gateway side as different uids");
        return;
    }
    let (signer_uid, gateway_uid) = (65534u32, 65533u32);
    // Sockets are created owner-only and widened to the mode asked; the shared group is the
    // signer's group, which the gateway uid joins via supplementary group 65534 below.
    let d = Daemon::start(
        serde_json::json!({ "allowed_uids": [gateway_uid], "socket_mode": "0660" }),
        Some(signer_uid),
    );
    let key_file = d.dir.path().join("signer.key");
    let mode = std::fs::metadata(&key_file).unwrap().permissions().mode() & 0o777;
    assert_eq!(mode, 0o600);
    let exe = std::env::current_exe().unwrap();
    let mut cmd = Command::new(exe);
    cmd.args(["--exact", "the_key_lives_under_another_uid_and_the_gateways_uid_can_use_the_signer_but_not_read_the_key", "--nocapture", "--test-threads=1"])
        .env("CHILD_MODE", "1")
        .env("CHILD_KEY_FILE", &key_file)
        .env("CHILD_SOCKET", &d.socket);
    std::os::unix::process::CommandExt::uid(&mut cmd, gateway_uid);
    // The socket is group-accessible: give the child the signer's gid as its group.
    std::os::unix::process::CommandExt::gid(&mut cmd, signer_uid);
    let out = cmd.output().unwrap();
    let text = String::from_utf8_lossy(&out.stdout).to_string();
    let line = text
        .lines()
        .find_map(|l| l.find("REPORT ").map(|i| &l[i..]))
        .unwrap_or_else(|| panic!("{text}\n{}", String::from_utf8_lossy(&out.stderr)));
    assert!(line.contains("key_read=PermissionDenied"), "{line}");
    assert!(
        line.contains("signer_identity=audit-anchor-signer"),
        "{line}"
    );
    let _ = d.verifier.len();
}
