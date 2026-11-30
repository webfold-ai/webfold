#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
//! The `computer-gateway` BINARY, started from a JSON config file, over the process and the
//! container backends: create a Computer, watch it with a `view` token, take over with a
//! `control` token, hand back, read and check the audit trail, delete the Computer and verify the
//! sealed record on disk with only the public key. Everything goes over HTTP and WebSocket; the
//! test shares no memory with the gateway.
//!
//! The container run needs root, `runc`, Xvfb, xkbcomp and ldd; where the host lacks them the test
//! says so and passes, unless `COMPUTER_OCI_REQUIRE=1`.

mod support;

use computer_audit::{
    anchor_path, log_path, verify_files, FileKeyProvider, KeyProvider, VerifyOptions,
};
use computer_takeover::{verify_chain, Event, Op, Outcome};
use serde_json::{json, Value};
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};
use support::*;

const COLOR_A: u32 = 0x0033_6699;
const COLOR_B: u32 = 0x0099_3366;

struct Gateway {
    child: Child,
    addr: SocketAddr,
    dir: tempfile::TempDir,
    log: PathBuf,
}

impl Gateway {
    fn spawn(mut cfg: Value, base: tempfile::TempDir) -> Gateway {
        let port = std::net::TcpListener::bind("127.0.0.1:0")
            .unwrap()
            .local_addr()
            .unwrap()
            .port();
        let addr: SocketAddr = format!("127.0.0.1:{port}").parse().unwrap();
        cfg["listen"] = json!(addr.to_string());
        cfg["allowed_origins"] = json!([ORIGIN]);
        let key = base.path().join("keys/anchor.key");
        std::fs::create_dir_all(key.parent().unwrap()).unwrap();
        // See support/mod.rs: a temp dir follows the umask, and the provider refuses a parent that
        // group or others can reach.
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let dir = key.parent().unwrap();
            std::fs::create_dir_all(dir).unwrap();
            std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700)).unwrap();
        }
        FileKeyProvider::create(&key, computer_audit::DEFAULT_KEY_NAME).unwrap();
        cfg["audit"] = json!({
            "dir": base.path().join("audit"),
            "anchor_dir": base.path().join("anchors"),
            "key_file": key,
        });
        let cfg_path = base.path().join("gateway.json");
        std::fs::write(&cfg_path, cfg.to_string()).unwrap();
        let log = base.path().join("gateway.log");
        let child = Command::new(env!("CARGO_BIN_EXE_computer-gateway"))
            .arg("--config")
            .arg(&cfg_path)
            .env("RUST_LOG", "info")
            .stdout(Stdio::null())
            .stderr(std::fs::File::create(&log).unwrap())
            .spawn()
            .unwrap();
        let g = Gateway {
            child,
            addr,
            dir: base,
            log,
        };
        let end = Instant::now() + Duration::from_secs(60);
        while std::net::TcpStream::connect(addr).is_err() {
            assert!(
                Instant::now() < end,
                "the gateway never listened:\n{}",
                g.log_text()
            );
            std::thread::sleep(Duration::from_millis(50));
        }
        g
    }

    fn log_text(&self) -> String {
        std::fs::read_to_string(&self.log).unwrap_or_default()
    }

    fn verifier(&self) -> computer_audit::VerifierKey {
        FileKeyProvider::load(&self.dir.path().join("keys/anchor.key"), &[])
            .unwrap()
            .verifier()
            .unwrap()
    }

    async fn call(
        &self,
        method: &str,
        path: &str,
        bearer: Option<&str>,
        body: Option<Value>,
    ) -> Resp {
        let auth = bearer.map(|t| format!("Bearer {t}"));
        let mut headers = vec![("x-ptyktos-tenant", TENANT)];
        if let Some(a) = &auth {
            headers.push(("authorization", a.as_str()));
        }
        let bytes = body.map(|b| b.to_string().into_bytes());
        http(self.addr, method, path, &headers, bytes.as_deref()).await
    }

    async fn mint(&self, id: &str, scope: &str) -> String {
        let r = self
            .call(
                "POST",
                &format!("/v1/computers/{id}/tokens"),
                None,
                Some(json!({ "scope": scope, "ttl_secs": 600 })),
            )
            .await;
        assert_eq!(r.status, 201, "{}", String::from_utf8_lossy(&r.body));
        r.json()["token"].as_str().unwrap().to_string()
    }

    async fn ws(&self, id: &str, token: &str) -> Ws {
        ws_connect(self.addr, id, token, Some(TENANT), Some(ORIGIN))
            .await
            .unwrap_or_else(|e| panic!("stream refused: {e}\n{}", self.log_text()))
    }
}

impl Drop for Gateway {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// The whole scenario against a running gateway binary.
async fn scenario(g: &Gateway, expect_tier: &str) {
    let r = g
        .call(
            "POST",
            "/v1/computers",
            None,
            Some(json!({ "width": 640, "height": 480, "workload": "probe" })),
        )
        .await;
    assert_eq!(
        r.status,
        201,
        "{}\n{}",
        String::from_utf8_lossy(&r.body),
        g.log_text()
    );
    let created = r.json();
    let id = created["id"].as_str().unwrap().to_string();
    assert_eq!(created["isolation"]["tier"], expect_tier, "{created}");
    assert_eq!(created["isolation"]["shared_kernel"], true);
    assert!(created["enforcement"].is_object(), "{created}");

    let (view, ctl, ops) = (
        g.mint(&id, "view").await,
        g.mint(&id, "control").await,
        g.mint(&id, "operator").await,
    );
    // Watch: a view token sees the workload's pixels.
    let (mut viewer, _vc) = rfb_client(g.ws(&id, &view).await).await;
    assert_eq!((viewer.width, viewer.height), (640, 480));
    viewer.set_encodings(&[16, 0, -223]).await.unwrap();
    until_pixels(&mut viewer, "the workload window in colour A", |c| {
        c.pixel(10, 10) == Some(bgr(COLOR_A)) && c.pixel(60, 60) == Some(bgr(0x00ff_0000))
    })
    .await;
    // A key from the view token goes nowhere.
    viewer.key(true, 0x61).await.unwrap();
    viewer.key(false, 0x61).await.unwrap();
    tokio::time::sleep(Duration::from_millis(500)).await;
    assert_eq!(
        viewer.pixel(10, 10),
        Some(bgr(COLOR_A)),
        "view-only input is dropped"
    );

    // Take over: the human's key reaches the workload, which repaints.
    let r = g
        .call(
            "POST",
            &format!("/v1/computers/{id}/takeover"),
            Some(&ctl),
            Some(json!({ "reason": "demo" })),
        )
        .await;
    assert_eq!(r.status, 200, "{}", String::from_utf8_lossy(&r.body));
    assert_eq!(r.json()["state"], "human_control");
    let (mut human, _hc) = rfb_client(g.ws(&id, &ctl).await).await;
    human.key(true, 0x61).await.unwrap();
    human.key(false, 0x61).await.unwrap();
    until_pixels(
        &mut viewer,
        "the workload repainted after the human's key",
        |c| c.pixel(10, 10) == Some(bgr(COLOR_B)),
    )
    .await;

    // Hand back; a second handback is refused.
    let r = g
        .call(
            "POST",
            &format!("/v1/computers/{id}/handback"),
            Some(&ctl),
            Some(json!({})),
        )
        .await;
    assert_eq!(r.status, 200);
    let r = g
        .call(
            "POST",
            &format!("/v1/computers/{id}/handback"),
            Some(&ctl),
            Some(json!({})),
        )
        .await;
    assert_eq!(r.status, 409);

    // The status and /metrics speak the same language over every tier.
    let s = g
        .call("GET", &format!("/v1/computers/{id}"), None, None)
        .await
        .json();
    assert_eq!(s["state"], "handback", "{s}");
    assert_eq!(s["isolation"]["tier"], expect_tier);
    let m = http(g.addr, "GET", "/metrics", &[], None).await;
    let text = String::from_utf8_lossy(&m.body).to_string();
    assert!(
        text.contains("computer_gateway_takeovers_total 1") && text.contains("computer_hardening"),
        "{text}"
    );

    // The audit trail over HTTP verifies and has every transition.
    let r = g
        .call(
            "GET",
            &format!("/v1/computers/{id}/audit"),
            Some(&ops),
            None,
        )
        .await;
    assert_eq!(r.status, 200);
    let a = r.json();
    let events: Vec<Event> = serde_json::from_value(a["events"].clone()).unwrap();
    let head = verify_chain(a["context"].as_str().unwrap(), &events).unwrap();
    assert_eq!(serde_json::to_value(head).unwrap(), a["head"]);
    let applied: Vec<Op> = events
        .iter()
        .filter(|e| e.outcome == Outcome::Applied && e.op != Op::TokenMinted)
        .map(|e| e.op)
        .collect();
    assert_eq!(
        applied,
        vec![Op::Create, Op::RequestTakeover, Op::Release],
        "{events:?}"
    );
    assert_eq!(
        g.call(
            "GET",
            &format!("/v1/computers/{id}/audit"),
            Some(&view),
            None
        )
        .await
        .status,
        401
    );

    // Delete; the stream ends and the Computer is gone.
    let r = g
        .call("DELETE", &format!("/v1/computers/{id}"), None, None)
        .await;
    assert_eq!(r.status, 200);
    let end = Instant::now() + Duration::from_secs(10);
    loop {
        if g.call("GET", &format!("/v1/computers/{id}"), None, None)
            .await
            .status
            == 404
        {
            break;
        }
        assert!(Instant::now() < end, "the Computer never went away");
        tokio::time::sleep(Duration::from_millis(50)).await;
    }

    // The sealed record on disk verifies with only the public key.
    let (l, an) = (
        log_path(&g.dir.path().join("audit"), &id),
        anchor_path(&g.dir.path().join("anchors"), &id),
    );
    let mut o = VerifyOptions::new(vec![g.verifier()]);
    o.require_sealed = true;
    let end = Instant::now() + Duration::from_secs(10);
    let rep = loop {
        match verify_files(&l, &an, &o) {
            Ok(r) => break r,
            Err(e) => {
                assert!(
                    Instant::now() < end,
                    "the record never verified as sealed: {e:?}\n{}",
                    g.log_text()
                );
                tokio::time::sleep(Duration::from_millis(100)).await;
            }
        }
    };
    assert!(rep.sealed && rep.anchors >= 4, "{rep:?}");
}

fn config_base(prefix: &str) -> (tempfile::TempDir, Value) {
    let base = tempfile::Builder::new()
        .prefix(prefix)
        .tempdir_in("/tmp")
        .unwrap();
    let cfg = json!({
        "session_dir": base.path().join("sessions"),
        "workloads": { "probe": { "program": env!("CARGO_BIN_EXE_computer-probe") } },
    });
    (base, cfg)
}

#[tokio::test]
async fn the_gateway_binary_runs_the_scenario_over_the_process_backend() {
    let (base, mut cfg) = config_base("tcbp");
    cfg["backend"] = json!("process");
    let g = Gateway::spawn(cfg, base);
    scenario(&g, "process").await;
}

fn container_host_ok() -> Result<(), String> {
    if std::fs::read_to_string("/proc/self/status").map_or(true, |s| {
        !s.lines()
            .any(|l| l.starts_with("Uid:") && l.split_whitespace().nth(2) == Some("0"))
    }) {
        return Err("not root".into());
    }
    for b in [
        "/usr/bin/runc",
        "/usr/bin/Xvfb",
        "/usr/bin/xkbcomp",
        "/bin/sh",
        "/usr/bin/ldd",
    ] {
        if !Path::new(b).exists() {
            return Err(format!("{b} is not installed"));
        }
    }
    Ok(())
}

fn target_debug() -> PathBuf {
    let exe = std::env::current_exe().unwrap();
    exe.parent().unwrap().parent().unwrap().to_path_buf()
}

#[tokio::test]
async fn the_gateway_binary_runs_the_scenario_over_the_container_backend() {
    if let Err(why) = container_host_ok() {
        assert!(
            std::env::var("COMPUTER_OCI_REQUIRE").as_deref() != Ok("1"),
            "container run required but unavailable: {why}"
        );
        eprintln!("SKIPPED: {why}");
        return;
    }
    let init = target_debug().join("computer-init");
    if !init.exists() {
        let st = Command::new(env!("CARGO"))
            .args(["build", "-p", "computer-oci", "--bin", "computer-init"])
            .status()
            .unwrap();
        assert!(st.success(), "cannot build computer-init");
    }
    let (base, mut cfg) = config_base("tcbc");
    cfg["backend"] = json!("container");
    cfg["workloads"] = json!({ "probe": { "program": "/usr/libexec/computer-probe" } });
    let pair = |host: &str, dest: &str| json!({ "host": host, "dest": dest });
    cfg["container"] = json!({
        "base_dir": base.path().join("containers"),
        "rootfs_cache": target_debug().parent().unwrap().join("oci-test-rootfs"),
        "memory_mb": 512,
        "rootfs": { "host_closure": {
            "binaries": [
                pair("/usr/bin/Xvfb", "/usr/bin/Xvfb"),
                pair("/usr/bin/xkbcomp", "/usr/bin/xkbcomp"),
                pair("/bin/sh", "/bin/sh"),
                pair(init.to_str().unwrap(), "/usr/libexec/computer-init"),
                pair(env!("CARGO_BIN_EXE_computer-probe"), "/usr/libexec/computer-probe"),
            ],
            "trees": [ pair("/usr/share/X11/xkb", "/usr/share/X11/xkb") ],
        } },
    });
    let g = Gateway::spawn(cfg, base);
    scenario(&g, "container").await;
    // After the delete nothing of the container is left: no Computer directory, no mount.
    let left: Vec<String> = std::fs::read_dir(g.dir.path().join("containers"))
        .map(|d| {
            d.flatten()
                .map(|e| e.file_name().to_string_lossy().to_string())
                .collect()
        })
        .unwrap_or_default();
    assert!(left.iter().all(|n| !n.starts_with("cmp_")), "{left:?}");
    let base = g.dir.path().join("containers").canonicalize().unwrap();
    assert!(computer_oci::mounts_under(&base).is_empty());
}
