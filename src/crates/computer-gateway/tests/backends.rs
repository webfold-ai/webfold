#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
//! The backend selector and the hardening wiring, through a live gateway: `backend` in the
//! config, the process-tier seccomp/cgroup knobs, `isolation.tier`, `enforcement` in the status,
//! the hardening counters in `/metrics`, and `hardening_unavailable` when a required control
//! cannot be had. The micro-VM tier runs against the strict fake VMM from `computer-microvm`.

mod support;

use computer_gateway::config::WorkloadPreset;
use computer_gateway::GatewayConfig;
use serde_json::{json, Value};
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use support::*;

fn cfg_from(json: Value) -> Result<GatewayConfig, String> {
    GatewayConfig::from_json(&json.to_string())
}

#[test]
fn the_config_selects_a_backend_and_refuses_what_is_incomplete_or_unknown() {
    // The default is the process tier, and the sections are optional for it.
    let c = cfg_from(json!({})).unwrap();
    assert_eq!(c.backend, computer_gateway::backends::BackendKind::Process);
    cfg_from(json!({ "backend": "process", "hardening": { "seccomp": "required", "seccomp_profile": "strict", "cgroup": "off", "cgroup_memory_mb": 512, "cgroup_pids": 100, "cgroup_cpu_percent": 150 } })).unwrap();
    let policy = c.hardening.cgroup_policy();
    assert_eq!(
        policy.limits.memory_max_bytes,
        Some(4 << 30),
        "the documented default"
    );
    let c = cfg_from(json!({ "hardening": { "cgroup_memory_mb": 0, "cgroup_pids": 0 } })).unwrap();
    let p = c.hardening.cgroup_policy();
    assert_eq!(
        (p.limits.memory_max_bytes, p.limits.pids_max),
        (None, None),
        "0 means no limit"
    );

    let container = json!({
        "base_dir": "/var/lib/cg/containers",
        "rootfs": { "bundle": { "path": "/var/lib/cg/rootfs", "digest": "sha256:abc" } }
    });
    let microvm = json!({
        "base_dir": "/var/lib/cg/vms", "vmm": "firecracker", "vmm_binary": "/usr/bin/firecracker",
        "kernel": "/k/vmlinux", "rootfs": "/k/rootfs.ext4"
    });
    cfg_from(json!({ "backend": "container", "container": container })).unwrap();
    cfg_from(json!({ "backend": "microvm", "microvm": microvm })).unwrap();
    for bad in [
        json!({ "backend": "container" }),
        json!({ "backend": "microvm" }),
        json!({ "backend": "vm" }),
        json!({ "backend": "container", "container": { "base_dir": "relative", "rootfs": container["rootfs"] } }),
        json!({ "backend": "container", "container": { "base_dir": "/x", "rootfs": container["rootfs"], "runtime_kind": "docker" } }),
        json!({ "backend": "container", "container": { "base_dir": "/x", "rootfs": container["rootfs"], "scratch": "disk" } }),
        json!({ "backend": "container", "container": { "base_dir": "/x", "rootfs": container["rootfs"], "surprise": 1 } }),
        json!({ "backend": "microvm", "microvm": { "base_dir": "/x", "vmm": "qemu", "vmm_binary": "/b", "kernel": "/k", "rootfs": "/r" } }),
        json!({ "backend": "microvm", "microvm": { "base_dir": "/x", "vmm": "firecracker", "vmm_binary": "/b", "kernel": "/k", "rootfs": "/r", "required_caps": ["telepathy"] } }),
        json!({ "hardening": { "seccomp": "maybe" } }),
        json!({ "hardening": { "seccomp_profile": "loose" } }),
        json!({ "hardening": { "cgroup": "yes" } }),
        json!({ "hardening": { "cgroup_root": "relative" } }),
        json!({ "hardening": { "surprise": 1 } }),
    ] {
        assert!(cfg_from(bad.clone()).is_err(), "{bad}");
    }
}

#[tokio::test]
async fn the_process_tier_reports_its_tier_its_enforcement_and_its_counters() {
    let f = Fixture::start_with(|c| {
        c.hardening.seccomp = "best_effort".into();
        c.hardening.cgroup = "best_effort".into();
    })
    .await;
    let (status, v) = f.create(json!({ "width": 640, "height": 480 })).await;
    assert_eq!(status, 201, "{v}");
    assert_eq!(v["isolation"]["tier"], "process");
    assert_eq!(v["isolation"]["shared_kernel"], true);
    assert_eq!(v["isolation"]["network_isolated"], false);
    let e = &v["enforcement"];
    for control in ["landlock", "seccomp", "cgroup"] {
        assert!(e[control]["state"].is_string(), "{control}: {e}");
    }
    assert!(
        e["not_enforced"].is_array() && e["degraded"].is_boolean() && e["kernel"].is_object(),
        "{e}"
    );
    // The same facts over a later GET.
    let id = v["id"].as_str().unwrap();
    let r = http(
        f.addr,
        "GET",
        &format!("/v1/computers/{id}"),
        &[("x-ptyktos-tenant", TENANT)],
        None,
    )
    .await;
    assert_eq!(r.json()["enforcement"]["seccomp"], e["seccomp"]);
    // /metrics carries the hardening counters next to the gateway's.
    let m = http(f.addr, "GET", "/metrics", &[], None).await;
    let text = String::from_utf8_lossy(&m.body).to_string();
    assert!(
        text.contains("computer_gateway_computers_created_total 1"),
        "{text}"
    );
    assert!(
        text.contains("computer_hardening"),
        "hardening metrics are rendered: {text}"
    );
}

#[tokio::test]
async fn a_required_control_the_host_cannot_enforce_is_a_503_hardening_unavailable_and_starts_nothing(
) {
    use computer_session::{FixedProbe, SeccompSupport};
    // A kernel that cannot install seccomp filters, scripted into the process tier's probe.
    let no_seccomp: Arc<dyn computer_session::KernelProbe> = Arc::new(FixedProbe {
        seccomp: Some(SeccompSupport::Unavailable("scripted: EPERM".into())),
        ..FixedProbe::default()
    });
    let p = no_seccomp.clone();
    let f = Fixture::start_built(
        |c| c.hardening.seccomp = "required".into(),
        None,
        move |c| computer_gateway::backends::build_with_probe(c, Some(p)).unwrap(),
    )
    .await;
    let (status, v) = f.create(json!({ "width": 640, "height": 480 })).await;
    assert_eq!(status, 503, "{v}");
    assert_eq!(v["error"], "hardening_unavailable");
    let gaps = v["gaps"].as_array().unwrap();
    assert!(
        gaps.iter()
            .any(|g| g["control"] == "seccomp" && g["code"].is_string()),
        "{v}"
    );
    assert_eq!(f.mgr.live(), 0, "nothing was started");
    let m = http(f.addr, "GET", "/metrics", &[], None).await;
    assert!(String::from_utf8_lossy(&m.body).contains("computer_hardening_refused_total"));
    // The same host with `best_effort` starts, and the status says what is missing.
    let p = no_seccomp;
    let g = Fixture::start_built(
        |c| c.hardening.seccomp = "best_effort".into(),
        None,
        move |c| computer_gateway::backends::build_with_probe(c, Some(p)).unwrap(),
    )
    .await;
    let (status, v) = g.create(json!({ "width": 640, "height": 480 })).await;
    assert_eq!(status, 201, "{v}");
    assert_eq!(v["enforcement"]["seccomp"]["state"], "unavailable", "{v}");
    assert_eq!(v["enforcement"]["degraded"], true);
    assert!(v["enforcement"]["not_enforced"]
        .as_array()
        .unwrap()
        .iter()
        .any(|g| g["control"] == "seccomp"));
}

// ---- micro-VM against the fake VMM ---------------------------------------------------------------

fn built_bin(name: &str, package: &str, features: &[&str]) -> PathBuf {
    let exe = std::env::current_exe().unwrap();
    let dir = exe.parent().unwrap().parent().unwrap();
    let p = dir.join(name);
    // Always ask cargo, never trust that an existing binary matches the source: a stale one makes the
    // test pass or fail on code that is no longer in the tree, silently. Cargo is a no-op when fresh.
    let mut cmd = std::process::Command::new(env!("CARGO"));
    cmd.args(["build", "-p", package, "--bin", name]);
    for f in features {
        cmd.args(["--features", f]);
    }
    assert!(cmd.status().unwrap().success(), "cannot build {name}");
    p
}

fn write_wrapper(dir: &Path, agent: &Path, fake: &Path) -> PathBuf {
    let fault = dir.join("fault");
    std::fs::create_dir_all(&fault).unwrap();
    let p = dir.join("fake-firecracker.sh");
    // The VMM is spawned with a cleared environment, so this script is how a value reaches it — the
    // same way FAKE_VMM_AGENT and FAKE_VMM_FAULT_DIR do. The guest's display needs an Xvfb that may
    // live outside /usr/bin (nix, a container, a pinned toolchain); WEBFOLD_XVFB names it, and the
    // fake guest forwards it to the agent. Exported only when set, so the default stays the default.
    let xvfb = match std::env::var("WEBFOLD_XVFB") {
        Ok(p) if !p.is_empty() => format!("export WEBFOLD_XVFB='{p}'\n"),
        _ => String::new(),
    };
    std::fs::write(
        &p,
        format!(
            "#!/bin/sh\nexport FAKE_VMM_AGENT='{}'\nexport FAKE_VMM_FAULT_DIR='{}'\n{}exec '{}' firecracker \"$@\"\n",
            agent.display(),
            fault.display(),
            xvfb,
            fake.display()
        ),
    )
    .unwrap();
    std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o755)).unwrap();
    p
}

#[tokio::test]
async fn the_microvm_tier_runs_the_gateway_scenario_against_the_fake_vmm_and_says_so() {
    let agent = built_bin("computer-guest-agent", "computer-microvm", &[]);
    let fake = built_bin("fake-vmm", "computer-microvm", &["test-support"]);
    // guest-probe declares required-features = ["test-support"] in computer-microvm’s manifest.
    let guest_probe = built_bin("guest-probe", "computer-microvm", &["test-support"]);
    let dir = tempfile::Builder::new()
        .prefix("tcmv")
        .tempdir_in("/tmp")
        .unwrap();
    for f in ["vmlinux", "rootfs.ext4"] {
        let p = dir.path().join(f);
        std::fs::write(&p, b"not a real image").unwrap();
        std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o644)).unwrap();
    }
    let wrapper = write_wrapper(dir.path(), &agent, &fake);
    let (w, d, gp) = (
        wrapper.clone(),
        dir.path().to_path_buf(),
        guest_probe.clone(),
    );
    let f = Fixture::start_with(move |c| {
        c.backend = computer_gateway::backends::BackendKind::Microvm;
        c.microvm = Some(
            serde_json::from_value(json!({
                "base_dir": d.join("vms"),
                "vmm": "firecracker",
                "vmm_binary": w,
                "kernel": d.join("vmlinux"),
                "rootfs": d.join("rootfs.ext4"),
                "jail": "unjailed",
                "required_caps": ["display", "input", "exec", "shutdown", "no_network"],
                "heartbeat_ms": 100
            }))
            .unwrap(),
        );
        c.workloads.insert(
            "probe".into(),
            WorkloadPreset {
                program: gp.clone(),
                args: vec![],
                env: Default::default(),
            },
        );
    })
    .await;
    let (status, v) = f
        .create(json!({ "width": 640, "height": 480, "workload": "probe" }))
        .await;
    assert_eq!(status, 201, "{v}");
    let id = v["id"].as_str().unwrap().to_string();
    // The status names the tier honestly: an unjailed VMM is development only, and it says so.
    assert_eq!(v["isolation"]["tier"], "microvm-unjailed", "{v}");
    assert_eq!(v["isolation"]["shared_kernel"], false);
    assert_eq!(v["isolation"]["network_isolated"], true);
    assert!(v["enforcement"].is_object());

    let view = f.mint(&id, "view", 600).await;
    let ctl = f.mint(&id, "control", 600).await;
    let (mut viewer, _c) = rfb_client(ws_ok(&f, &id, &view).await).await;
    assert_eq!((viewer.width, viewer.height), (640, 480));
    viewer.set_encodings(&[16, 0, -223]).await.unwrap();
    until_pixels(&mut viewer, "the guest workload's window", |c| {
        c.pixel(10, 10) == Some(bgr(0x0033_6699))
    })
    .await;
    let r = f
        .post_bearer(&id, "takeover", &ctl, json!({ "reason": "demo" }))
        .await;
    assert_eq!(r.status, 200, "{}", String::from_utf8_lossy(&r.body));
    let (mut human, _h) = rfb_client(ws_ok(&f, &id, &ctl).await).await;
    human.key(true, 0x61).await.unwrap();
    human.key(false, 0x61).await.unwrap();
    until_pixels(
        &mut viewer,
        "the guest repainted after the human's key",
        |c| c.pixel(10, 10) == Some(bgr(0x0099_3366)),
    )
    .await;
    assert_eq!(
        f.post_bearer(&id, "handback", &ctl, json!({})).await.status,
        200
    );
    let r = http(
        f.addr,
        "DELETE",
        &format!("/v1/computers/{id}"),
        &[("x-ptyktos-tenant", TENANT)],
        None,
    )
    .await;
    assert_eq!(r.status, 200);
    let r = http(
        f.addr,
        "GET",
        &format!("/v1/computers/{id}"),
        &[("x-ptyktos-tenant", TENANT)],
        None,
    )
    .await;
    assert_eq!(r.status, 404);
    assert_eq!(f.mgr.live(), 0);
}

// Stage 2 through the live gateway: the `stage2` config section, placement admission on
// `POST /v1/computers` with named refusals, and the 410 answer for a quarantined Computer. A mock
// backend stands in for the desktop (the rows are about the lifecycle, not about Xvfb).
mod stage2_lifecycle {

    use super::support::*;
    use computer_display::x11::DisplayAddr;
    use computer_display::{Damage, FrameSource, InputSink, Rect, SinkError, SourceError};
    use computer_gateway::config::Stage2Section;
    use computer_session::*;
    use serde_json::{json, Value};
    use std::sync::{Arc, Mutex};

    struct Blank;
    impl FrameSource for Blank {
        fn size(&mut self) -> Result<(u16, u16), SourceError> {
            Ok((64, 48))
        }
        fn grab(&mut self, r: Rect) -> Result<Vec<u8>, SourceError> {
            Ok(vec![0; r.area() * 4])
        }
        fn damage(&mut self) -> Result<Damage, SourceError> {
            Ok(Damage::Unknown)
        }
    }
    struct Sink;
    impl InputSink for Sink {
        fn key(&mut self, _: bool, _: u32) -> Result<(), SinkError> {
            Ok(())
        }
        fn pointer(&mut self, _: u8, _: u16, _: u16) -> Result<(), SinkError> {
            Ok(())
        }
        fn release_all(&mut self) {}
    }

    struct Inst;
    impl Instance for Inst {
        fn size(&self) -> (u16, u16) {
            (64, 48)
        }
        fn frame_source(&self) -> Result<Box<dyn FrameSource>, BackendError> {
            Ok(Box::new(Blank))
        }
        fn input_sink(&self) -> Result<Box<dyn InputSink>, BackendError> {
            Ok(Box::new(Sink))
        }
        fn x11_addr(&self) -> Option<DisplayAddr> {
            None
        }
        fn exec(&mut self, _: &WorkloadSpec) -> Result<WorkloadId, BackendError> {
            Ok(WorkloadId(1))
        }
        fn workloads(&mut self) -> Vec<WorkloadStatus> {
            vec![]
        }
        fn is_alive(&mut self) -> bool {
            true
        }
        fn hardening(&self) -> HardeningReport {
            HardeningReport {
                tier: "mock",
                shared_kernel: true,
                network_isolated: false,
                pid_isolated: false,
                no_new_privs: true,
                process_group: true,
                env_scrubbed: true,
                fds_closed: true,
                rlimits: vec![],
                landlock: LandlockStatus::Off,
            }
        }
        fn process_ids(&self) -> Vec<u32> {
            vec![]
        }
        fn terminator(&self) -> Terminator {
            Arc::new(|| {})
        }
        fn destroy(&mut self) {}
    }

    struct Backend(Arc<Mutex<usize>>);
    impl ComputerBackend for Backend {
        fn name(&self) -> &'static str {
            "mock"
        }
        fn create(
            &self,
            _: &ComputerId,
            _: &ComputerSpec,
        ) -> Result<Box<dyn Instance>, BackendError> {
            *self.0.lock().unwrap() += 1;
            Ok(Box::new(Inst))
        }
    }

    async fn gateway(journal: std::path::PathBuf) -> (Fixture, Arc<Mutex<usize>>) {
        let created = Arc::new(Mutex::new(0usize));
        let c = created.clone();
        let f = Fixture::start_built(
            move |cfg| {
                cfg.stage2 = Some(Stage2Section {
                    journal_dir: journal,
                    segments: Some(vec!["eu".into()]),
                    image_classes: Some(vec!["desktop".into()]),
                    require_dialkey: true,
                    dialkey_fingerprints: Some(vec![fingerprint("k1")]),
                    admission: false, // the host's real memory is not the subject of these rows
                    crashwatch: false,
                    subid_user: None,
                    max_closed_records: None,
                });
            },
            None,
            move |_| Arc::new(Backend(c)),
        )
        .await;
        (f, created)
    }

    async fn post(f: &Fixture, body: Value, key: Option<&str>) -> (u16, Value) {
        let mut h = vec![("x-ptyktos-tenant", TENANT)];
        if let Some(k) = key {
            h.push(("x-dial-key", k));
        }
        let r = http(
            f.addr,
            "POST",
            "/v1/computers",
            &h,
            Some(body.to_string().as_bytes()),
        )
        .await;
        (r.status, r.json())
    }

    #[tokio::test]
    async fn an_admitted_create_is_served_and_each_refusal_is_named_over_http() {
        let d = tempfile::tempdir().unwrap();
        let (f, created) = gateway(d.path().join("journal")).await;
        let ok = json!({"segment": "eu", "image_class": "desktop"});

        let (s, v) = post(&f, ok.clone(), Some("k1")).await;
        assert_eq!(s, 201, "{v}");
        let id = v["id"].as_str().unwrap().to_string();
        let got = http(
            f.addr,
            "GET",
            &format!("/v1/computers/{id}"),
            &[("x-ptyktos-tenant", TENANT)],
            None,
        )
        .await;
        assert_eq!(got.status, 200);
        assert_eq!(*created.lock().unwrap(), 1);

        let refusal = |s: u16, v: &Value, reason: &str| {
            assert_eq!(v["error"], "refused", "{v}");
            assert_eq!(v["reason"], reason, "{v}");
            assert_eq!(s, if reason.contains("dialkey") { 403 } else { 422 });
        };
        let (s, v) = post(
            &f,
            json!({"segment": "us", "image_class": "desktop"}),
            Some("k1"),
        )
        .await;
        refusal(s, &v, "segment");
        let (s, v) = post(
            &f,
            json!({"segment": "eu", "image_class": "mobile"}),
            Some("k1"),
        )
        .await;
        refusal(s, &v, "image_class");
        let (s, v) = post(&f, ok.clone(), None).await;
        refusal(s, &v, "missing_dialkey");
        let (s, v) = post(&f, ok, Some("wrong")).await;
        refusal(s, &v, "dialkey_rejected");
        assert_eq!(
            *created.lock().unwrap(),
            1,
            "no refused request reached the backend"
        );
        // The journal has exactly the one admitted session.
        assert_eq!(f.mgr.live(), 1);
    }

    #[tokio::test]
    async fn a_session_whose_placement_stopped_matching_answers_410_quarantined_not_404() {
        let d = tempfile::tempdir().unwrap();
        let (f, created) = gateway(d.path().join("journal")).await;
        let (s, v) = post(
            &f,
            json!({"segment": "eu", "image_class": "desktop"}),
            Some("k1"),
        )
        .await;
        assert_eq!(s, 201, "{v}");
        let id = v["id"].as_str().unwrap().to_string();
        // The operator withdraws the segment.
        f.mgr
            .set_policy(
                AdmitPolicy::default()
                    .segments(&["us"])
                    .image_classes(&["desktop"]),
            )
            .unwrap();
        let get = || async {
            http(
                f.addr,
                "GET",
                &format!("/v1/computers/{id}"),
                &[("x-ptyktos-tenant", TENANT)],
                None,
            )
            .await
        };
        let r = get().await;
        assert_eq!(r.status, 410, "{}", String::from_utf8_lossy(&r.body));
        assert_eq!(r.json()["error"], "quarantined");
        assert_eq!(r.json()["reason"], "placement:segment_mismatch");
        assert_eq!(get().await.status, 410, "and it stays quarantined");
        assert_eq!(*created.lock().unwrap(), 1, "nothing was recreated");
    }

    #[tokio::test]
    async fn the_live_gateway_holds_the_journal_so_the_release_valve_refuses_by_name() {
        let d = tempfile::tempdir().unwrap();
        let journal = d.path().join("journal");
        let (_f, _created) = gateway(journal.clone()).await;
        let e = computer_session::release_record(
            &journal,
            &format!("cmp_{:032x}", 1),
            "checked: gone",
            false,
        )
        .unwrap_err();
        assert_eq!(e.kind(), std::io::ErrorKind::WouldBlock, "{e}");
        assert!(e.to_string().contains("held by a running gateway"), "{e}");
        // Listing is read-only and is not blocked.
        assert!(computer_session::list_unsettled(&journal).is_ok());
    }

    #[test]
    fn the_config_section_is_strict_and_validated() {
        let ok = computer_gateway::GatewayConfig::from_json(
            r#"{"stage2": {"journal_dir": "/var/lib/webfold/journal", "segments": ["eu"]}}"#,
        )
        .unwrap();
        let s = ok.stage2.unwrap();
        assert!(s.admission && s.crashwatch, "both default on");
        // The door/re-check trap: keys listed but not required admits a keyless create and then
        // quarantines it. Refused when the configuration is read, and again when the manager is built.
        let trap = r#"{"stage2": {"journal_dir": "/x", "dialkey_fingerprints": ["0000000000000000000000000000000000000000000000000000000000000000"]}}"#;
        let e = computer_gateway::GatewayConfig::from_json(trap).unwrap_err();
        assert!(e.contains("require_dialkey"), "{e}");
        assert!(computer_gateway::GatewayConfig::from_json(
            r#"{"stage2": {"journal_dir": "/x", "nonsense": 1}}"#
        )
        .is_err());
        assert!(
            computer_gateway::GatewayConfig::from_json(r#"{"stage2": {"journal_dir": ""}}"#)
                .is_err()
        );
        // A fingerprint that is not a sha256 is refused when the manager is built.
        let bad = Stage2Section {
            journal_dir: "/x".into(),
            segments: None,
            image_classes: None,
            require_dialkey: false,
            dialkey_fingerprints: Some(vec!["nope".into()]),
            admission: false,
            crashwatch: false,
            subid_user: None,
            max_closed_records: None,
        };
        assert!(computer_gateway::backends::stage2::stage2_config(&bad).is_err());
        let trap = Stage2Section {
            dialkey_fingerprints: Some(vec!["0".repeat(64)]),
            require_dialkey: false,
            ..bad.clone()
        };
        let e = computer_gateway::backends::stage2::stage2_config(&trap)
            .err()
            .unwrap();
        assert!(e.contains("require_dialkey"), "{e}");
    }

    fn fingerprint(k: &str) -> String {
        computer_session::placement::fingerprint(k)
    }
}
