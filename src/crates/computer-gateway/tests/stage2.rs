#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
//! Stage 2 through the live gateway: the `stage2` config section, placement admission on
//! `POST /v1/computers` with named refusals, and the quarantine answer on a Computer whose
//! placement stopped matching. A mock backend stands in for the desktop (the rows are about the
//! lifecycle, not about Xvfb).

mod support;

use computer_display::x11::DisplayAddr;
use computer_display::{Damage, FrameSource, InputSink, Rect, SinkError, SourceError};
use computer_gateway::config::Stage2Section;
use computer_session::*;
use serde_json::{json, Value};
use std::sync::{Arc, Mutex};
use support::*;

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
    fn create(&self, _: &ComputerId, _: &ComputerSpec) -> Result<Box<dyn Instance>, BackendError> {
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
    f.mgr.set_policy(
        AdmitPolicy::default()
            .segments(&["us"])
            .image_classes(&["desktop"]),
    );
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

#[test]
fn the_config_section_is_strict_and_validated() {
    let ok = computer_gateway::GatewayConfig::from_json(
        r#"{"stage2": {"journal_dir": "/var/lib/webfold/journal", "segments": ["eu"]}}"#,
    )
    .unwrap();
    let s = ok.stage2.unwrap();
    assert!(s.admission && s.crashwatch, "both default on");
    assert!(computer_gateway::GatewayConfig::from_json(
        r#"{"stage2": {"journal_dir": "/x", "nonsense": 1}}"#
    )
    .is_err());
    assert!(
        computer_gateway::GatewayConfig::from_json(r#"{"stage2": {"journal_dir": ""}}"#).is_err()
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
    assert!(computer_gateway::stage2::stage2_config(&bad).is_err());
}

fn fingerprint(k: &str) -> String {
    computer_session::placement::fingerprint(k)
}
