#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
//! The durable audit through a live gateway: every Computer's record is made durable and anchored
//! as it runs, sealed when it is deleted, recoverable after a crash, and verifiable by the
//! stand-alone tool with only the public key.

#[path = "../../computer-audit/tests/common/server.rs"]
mod server;
mod support;

use computer_audit::{
    anchor_path, log_path, verify_files, AuditSink, FileAuditSink, VerifierKey, VerifyError,
    VerifyOptions,
};
use computer_gateway::audit::GatewayAudit;
use computer_gateway::config::ShipConfig;
use serde_json::{json, Value};
use std::path::Path;
use std::time::Duration;
use support::*;

async fn call(
    f: &Fixture,
    method: &str,
    path: &str,
    token: Option<&str>,
    body: Option<Value>,
) -> Resp {
    let auth = token.map(|t| format!("Bearer {t}"));
    let mut headers = vec![("x-ptyktos-tenant", TENANT)];
    if let Some(a) = &auth {
        headers.push(("authorization", a.as_str()));
    }
    let bytes = body.map(|b| b.to_string().into_bytes());
    http(f.addr, method, path, &headers, bytes.as_deref()).await
}

async fn sleeper(f: &Fixture) -> String {
    let (status, v) = f
        .create(json!({ "workload": "sleeper", "width": 640, "height": 480 }))
        .await;
    assert_eq!(status, 201, "{v}");
    v["id"].as_str().unwrap().to_string()
}

fn trusted(f: &Fixture) -> VerifierKey {
    VerifierKey::parse(&f.audit.as_ref().unwrap().verifier_key()).unwrap()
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

#[tokio::test]
async fn a_computers_whole_life_is_durable_anchored_sealed_and_verifiable_with_the_public_key() {
    let f = Fixture::start_audited(|_| {}).await;
    let id = sleeper(&f).await;
    // The record exists and is already anchored before anything has happened.
    let s = call(&f, "GET", &format!("/v1/computers/{id}"), None, None)
        .await
        .json();
    assert_eq!(s["audit"]["durable"], true);
    assert_eq!(s["audit"]["anchor"]["seq"], 0);
    assert_eq!(s["audit"]["anchor"]["size"], 1);
    assert_eq!(s["audit"]["anchor"]["sealed"], false);
    assert!(log_path(&f.audit_dir(), &id).exists() && anchor_path(&f.anchor_dir(), &id).exists());

    let (control, agent, op) = (
        f.mint(&id, "control", 600).await,
        f.mint(&id, "agent", 600).await,
        f.mint(&id, "operator", 600).await,
    );
    assert_eq!(
        f.post_bearer(&id, "takeover", &control, json!({ "reason": "look" }))
            .await
            .status,
        200
    );
    assert_eq!(
        f.post_bearer(&id, "handback", &control, json!({}))
            .await
            .status,
        200
    );
    let r = call(
        &f,
        "POST",
        &format!("/v1/computers/{id}/agent/resume"),
        Some(&agent),
        None,
    )
    .await;
    assert_eq!(r.status, 200);
    let r = call(
        &f,
        "DELETE",
        &format!(
            "/v1/computers/{id}/tokens/{}",
            control.split('.').nth(1).unwrap()
        ),
        Some(&op),
        None,
    )
    .await;
    assert_eq!(r.status, 200);

    // Each transition was anchored on its own.
    let s = call(&f, "GET", &format!("/v1/computers/{id}"), None, None)
        .await
        .json();
    assert!(s["audit"]["anchor"]["seq"].as_u64().unwrap() >= 4, "{s}");
    assert_eq!(s["audit"]["degraded"], Value::Null);

    // The operator's audit view is the durable log plus anything not flushed yet, and it chains.
    let a = call(
        &f,
        "GET",
        &format!("/v1/computers/{id}/audit"),
        Some(&op),
        None,
    )
    .await
    .json();
    assert_eq!(a["durable"], true);
    let events: Vec<computer_takeover::Event> =
        serde_json::from_value(a["events"].clone()).unwrap();
    computer_takeover::verify_chain(&id, &events).unwrap();

    // Delete: the record is sealed with a Close event and a final anchor.
    assert_eq!(
        call(&f, "DELETE", &format!("/v1/computers/{id}"), None, None)
            .await
            .status,
        200
    );
    let mut o = VerifyOptions::new(vec![trusted(&f)]);
    o.require_sealed = true;
    let report = verify_files(
        &log_path(&f.audit_dir(), &id),
        &anchor_path(&f.anchor_dir(), &id),
        &o,
    )
    .unwrap();
    assert!(report.sealed && report.unanchored_tail == 0);
    let log = FileAuditSink::open(&log_path(&f.audit_dir(), &id), &id)
        .unwrap()
        .read_all()
        .unwrap();
    let last = log.last().unwrap();
    assert_eq!(
        (last.op, last.detail.as_str()),
        (computer_takeover::Op::Close, "deleted")
    );
    assert!(log
        .iter()
        .any(|e| e.op == computer_takeover::Op::TokenRevoked));
    assert!(log
        .iter()
        .any(|e| e.op == computer_takeover::Op::AgentResume));
}

#[tokio::test]
async fn the_verifier_accepts_a_gateway_record_and_catches_a_cut_tail() {
    let f = Fixture::start_audited(|_| {}).await;
    let id = sleeper(&f).await;
    let control = f.mint(&id, "control", 600).await;
    f.post_bearer(&id, "takeover", &control, json!({ "reason": "x" }))
        .await;
    call(&f, "DELETE", &format!("/v1/computers/{id}"), None, None).await;
    let (log, anchors) = (
        log_path(&f.audit_dir(), &id),
        anchor_path(&f.anchor_dir(), &id),
    );
    let key = f.audit.as_ref().unwrap().verifier_key();
    // Library-level, same checks the CLI performs.
    let mut o = VerifyOptions::new(vec![VerifierKey::parse(&key).unwrap()]);
    o.require_sealed = true;
    verify_files(&log, &anchors, &o).unwrap();
    // Cut the Close event off the log: the final anchor still attests it.
    let text = std::fs::read_to_string(&log).unwrap();
    let mut lines: Vec<&str> = text.split_inclusive('\n').collect();
    lines.pop();
    std::fs::write(&log, lines.concat()).unwrap();
    match verify_files(&log, &anchors, &o) {
        Err(computer_audit::FileVerifyError::Failed(VerifyError::LogShorterThanAnchor {
            ..
        })) => {}
        other => panic!("{other:?}"),
    }
}

#[tokio::test]
async fn a_crash_leaves_a_record_that_the_next_start_seals_and_a_cut_record_is_quarantined() {
    let f = Fixture::start_audited(|_| {}).await;
    let (ok_id, cut_id) = (sleeper(&f).await, sleeper(&f).await);
    for id in [&ok_id, &cut_id] {
        let control = f.mint(id, "control", 600).await;
        f.post_bearer(id, "takeover", &control, json!({ "reason": "x" }))
            .await;
    }
    // "Crash": copy the directories while both Computers are still running.
    let snap = tempfile::tempdir().unwrap();
    let (audit2, anchors2) = (snap.path().join("audit"), snap.path().join("anchors"));
    copy_tree(&f.audit_dir(), &audit2);
    copy_tree(&f.anchor_dir(), &anchors2);
    // One of them also loses the tail of its log.
    let cut_log = log_path(&audit2, &cut_id);
    let text = std::fs::read_to_string(&cut_log).unwrap();
    let mut lines: Vec<&str> = text.split_inclusive('\n').collect();
    lines.truncate(lines.len() - 1);
    std::fs::write(&cut_log, lines.concat()).unwrap();

    let mut cfg = f.state.cfg.audit.clone().unwrap();
    cfg.dir = audit2.clone();
    cfg.anchor_dir = anchors2.clone();
    let restarted = GatewayAudit::open(&cfg).unwrap();
    let rec = restarted.recover();
    assert_eq!(rec.sealed, vec![ok_id.clone()], "{rec:?}");
    assert_eq!(rec.suspect.len(), 1);
    assert_eq!(rec.suspect[0].0, cut_id);
    assert!(rec.errors.is_empty(), "{:?}", rec.errors);
    // The sealed one verifies, with recovery's own Close event.
    let mut o = VerifyOptions::new(vec![trusted(&f)]);
    o.require_sealed = true;
    let rep = verify_files(
        &log_path(&audit2, &ok_id),
        &anchor_path(&anchors2, &ok_id),
        &o,
    )
    .unwrap();
    assert!(rep.sealed);
    let log = FileAuditSink::open(&log_path(&audit2, &ok_id), &ok_id)
        .unwrap()
        .read_all()
        .unwrap();
    assert_eq!(
        log.last().unwrap().detail,
        computer_audit::RECOVERY_CLOSE_REASON
    );
    // The cut one was not touched and stays refused.
    assert!(computer_audit::is_quarantined(&cut_log));
    assert_eq!(std::fs::read_to_string(&cut_log).unwrap(), lines.concat());
}

fn spawn_gateway(cfg: &Value, dir: &Path) -> std::process::Child {
    let path = dir.join("gateway.json");
    std::fs::write(&path, cfg.to_string()).unwrap();
    std::process::Command::new(env!("CARGO_BIN_EXE_computer-gateway"))
        .arg("--config")
        .arg(&path)
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .unwrap()
}

#[tokio::test]
async fn the_gateway_binary_refuses_to_start_over_a_tampered_record_unless_told_to_quarantine() {
    let f = Fixture::start_audited(|_| {}).await;
    let id = sleeper(&f).await;
    let control = f.mint(&id, "control", 600).await;
    f.post_bearer(&id, "takeover", &control, json!({ "reason": "x" }))
        .await;
    let snap = tempfile::tempdir().unwrap();
    let (audit2, anchors2) = (snap.path().join("audit"), snap.path().join("anchors"));
    copy_tree(&f.audit_dir(), &audit2);
    copy_tree(&f.anchor_dir(), &anchors2);
    let log = log_path(&audit2, &id);
    let text = std::fs::read_to_string(&log).unwrap();
    let mut lines: Vec<&str> = text.split_inclusive('\n').collect();
    lines.truncate(lines.len() - 1);
    std::fs::write(&log, lines.concat()).unwrap();

    let key = f.base.path().join("keys/anchor.key");
    let port = {
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        l.local_addr().unwrap().port()
    };
    let cfg = |policy: &str| {
        json!({
            "listen": format!("127.0.0.1:{port}"),
            "session_dir": snap.path().join("sessions"),
            "audit": { "dir": audit2, "anchor_dir": anchors2, "key_file": key, "on_tamper": policy }
        })
    };
    // Refuse (the default): exits non-zero and says why.
    let child = spawn_gateway(&cfg("refuse"), snap.path());
    let out = tokio::task::spawn_blocking(move || child.wait_with_output().unwrap())
        .await
        .unwrap();
    assert!(!out.status.success());
    let text =
        String::from_utf8_lossy(&out.stderr).to_string() + &String::from_utf8_lossy(&out.stdout);
    assert!(text.contains("suspected tampered"), "{text}");
    // Quarantine: starts, and keeps serving.
    let _ = std::fs::remove_file(format!("{}.quarantined", log.display()));
    let mut child = spawn_gateway(&cfg("quarantine"), snap.path());
    let mut up = false;
    for _ in 0..100 {
        if tokio::net::TcpStream::connect(("127.0.0.1", port))
            .await
            .is_ok()
        {
            up = true;
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    let r = if up {
        http(
            format!("127.0.0.1:{port}").parse().unwrap(),
            "GET",
            "/healthz",
            &[],
            None,
        )
        .await
        .status
    } else {
        0
    };
    let _ = child.kill();
    let _ = child.wait();
    assert!(
        up && r == 200,
        "the quarantine policy must start the gateway"
    );
}

#[tokio::test]
async fn a_computer_whose_audit_cannot_be_made_durable_is_refused_not_started_unaudited() {
    let f = Fixture::start_audited(|_| {}).await;
    // The anchor store disappears and is replaced by something that is not a directory.
    std::fs::remove_dir_all(f.anchor_dir()).unwrap();
    std::fs::write(f.anchor_dir(), b"not a directory").unwrap();
    let (status, v) = f
        .create(json!({ "workload": "sleeper", "width": 640, "height": 480 }))
        .await;
    assert_eq!((status, v), (503, json!({ "error": "audit_unavailable" })));
    assert_eq!(f.mgr.live(), 0, "nothing was left running");
}

#[tokio::test]
async fn the_replicator_ships_events_and_the_sealing_anchor_to_an_http_receiver() {
    let srv = server::Server::start(|_| server::Resp::Status(200, vec![]));
    let ship = ShipConfig {
        audit_url: Some(srv.url("/audit")),
        anchor_url: Some(srv.url("/anchors")),
        include_tenant: true,
        ..ShipConfig::default()
    };
    let f = Fixture::start_full(
        |_| {},
        Some(AuditOpts {
            ship: Some(ship),
            fail_grace_secs: None,
            tweak: None,
        }),
    )
    .await;
    let id = sleeper(&f).await;
    let control = f.mint(&id, "control", 600).await;
    f.post_bearer(&id, "takeover", &control, json!({ "reason": "x" }))
        .await;
    call(&f, "DELETE", &format!("/v1/computers/{id}"), None, None).await;
    wait_for("the sealing anchor to be delivered", || {
        srv.seen().iter().any(|r| {
            r.path == "/anchors" && String::from_utf8_lossy(&r.body).contains("trigger final")
        })
    })
    .await;
    let seen = srv.seen();
    let batches: Vec<String> = seen
        .iter()
        .filter(|r| r.path == "/audit")
        .map(|r| String::from_utf8_lossy(&r.body).to_string())
        .collect();
    assert!(
        batches.iter().any(|b| b.contains(r#""op":"close""#)),
        "the Close event was shipped"
    );
    assert!(batches.iter().all(|b| b.contains(r#""tenant":"acme""#)));
    assert!(seen
        .iter()
        .filter(|r| r.path == "/audit")
        .all(|r| r.header("authorization").is_none()));
}

#[tokio::test]
async fn minting_a_token_is_audited_with_who_scope_and_ttl_and_never_the_token() {
    let f = Fixture::start_audited(|_| {}).await;
    let id = sleeper(&f).await;
    let minted = http(
        f.addr,
        "POST",
        &format!("/v1/computers/{id}/tokens"),
        &[
            ("x-ptyktos-tenant", TENANT),
            ("x-ptyktos-actor", "alice@example.test"),
        ],
        Some(
            json!({ "scope": "view", "ttl_secs": 123 })
                .to_string()
                .as_bytes(),
        ),
    )
    .await;
    assert_eq!(
        minted.status,
        201,
        "{}",
        String::from_utf8_lossy(&minted.body)
    );
    let body = minted.json();
    let (token, token_id) = (
        body["token"].as_str().unwrap().to_string(),
        body["token_id"].as_str().unwrap().to_string(),
    );
    // A second mint with no actor header (and one that tries to smuggle a line break in).
    let plain = f.mint(&id, "operator", 60).await;
    let evil = http(
        f.addr,
        "POST",
        &format!("/v1/computers/{id}/tokens"),
        &[
            ("x-ptyktos-tenant", TENANT),
            ("x-ptyktos-actor", "bob\"},{\"op\":\"close"),
        ],
        Some(json!({ "scope": "view" }).to_string().as_bytes()),
    )
    .await;
    assert_eq!(evil.status, 201);
    call(&f, "DELETE", &format!("/v1/computers/{id}"), None, None).await;

    let log_file = log_path(&f.audit_dir(), &id);
    let raw = std::fs::read_to_string(&log_file).unwrap();
    let log = FileAuditSink::open(&log_file, &id)
        .unwrap()
        .read_all()
        .unwrap();
    let mints: Vec<_> = log
        .iter()
        .filter(|e| e.op == computer_takeover::Op::TokenMinted)
        .collect();
    assert_eq!(mints.len(), 3);
    assert_eq!(mints[0].actor, "tenant:acme/alice@example.test");
    assert_eq!(
        mints[0].detail,
        format!("token={token_id} scope=view ttl_secs=123")
    );
    assert_eq!(mints[1].actor, "tenant:acme");
    assert!(mints[1].detail.contains("scope=operator ttl_secs=60"));
    assert_eq!(mints[2].actor, "tenant:acme/bob_____op_:_close");
    // Neither the token nor its secret half is anywhere in the durable record or the anchors.
    let secret = token.rsplit('.').next().unwrap();
    let anchors = std::fs::read_to_string(anchor_path(&f.anchor_dir(), &id)).unwrap();
    for hay in [&raw, &anchors] {
        assert!(!hay.contains(secret) && !hay.contains(&token) && !hay.contains(&plain));
    }
    // The record still verifies end to end.
    let mut o = VerifyOptions::new(vec![trusted(&f)]);
    o.require_sealed = true;
    verify_files(&log_file, &anchor_path(&f.anchor_dir(), &id), &o).unwrap();
}
