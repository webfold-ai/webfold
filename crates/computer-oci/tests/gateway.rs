#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
//! The gateway's end-to-end scenario, with the container backend behind it: create a Computer,
//! run a real X11 client in it, watch with a `view` token, take over with a `control` token, prove
//! the agent is refused during the takeover and works again after handback, verify the audit chain,
//! and check that deleting the Computer removes the container, its cgroup and its files.
//!
//! The gateway code is the gateway's own; only the backend differs from `computer-gateway`'s
//! tests, which run the same scenario over `LocalXvfbBackend`.

#[path = "gw/mod.rs"]
mod gw;
mod support;

use computer_display::{InputSink, Rect};
use computer_takeover::{verify_chain, Event, Op, Outcome, Refusal};
use gw::*;
use serde_json::json;
use std::time::{Duration, Instant};

const COLOR_A: u32 = 0x0033_6699;
const COLOR_B: u32 = 0x0099_3366;

#[tokio::test]
async fn watch_take_over_hand_back_audit_and_delete_over_containers() {
    if !support::can_run("gateway e2e") {
        return;
    }
    let f = Fixture::start().await;
    let host_x_before: Vec<_> = std::fs::read_dir("/tmp/.X11-unix")
        .map(|d| d.flatten().map(|e| e.file_name()).collect())
        .unwrap_or_default();
    let id = f.create_probe().await;
    let computer = f.computer(&id);
    let status = computer.status();
    assert_eq!(status.hardening.tier, "container");
    let pids = status.pids.clone();
    assert!(pids.len() >= 3, "init, display and workload: {pids:?}");
    // The status over HTTP names the tier, honestly.
    let r = http(
        f.addr,
        "GET",
        &format!("/v1/computers/{id}"),
        &[("x-ptyktos-tenant", TENANT)],
        None,
    )
    .await;
    assert_eq!(r.json()["isolation"]["tier"], "container", "{}", r.json());
    assert_eq!(r.json()["isolation"]["shared_kernel"], true);

    let agent = computer.agent_handle().unwrap();
    let agent_epoch = agent.epoch();
    let view = f.mint(&id, "view", 600).await;
    let ctl = f.mint(&id, "control", 600).await;
    let ops = f.mint(&id, "operator", 600).await;

    // 1. a view token sees the workload's pixels, which were drawn inside the container
    let (mut viewer, _vclose) = rfb_client(ws_ok(&f, &id, &view).await).await;
    assert_eq!((viewer.width, viewer.height), (640, 480));
    viewer.set_encodings(&[16, 0, -223]).await.unwrap();
    until_pixels(&mut viewer, "the workload window in colour A", |c| {
        c.pixel(10, 10) == Some(bgr(COLOR_A)) && c.pixel(60, 60) == Some(bgr(0x00ff_0000))
    })
    .await;

    // 2. view-only input is dropped
    viewer.key(true, 0x61).await.unwrap();
    viewer.key(false, 0x61).await.unwrap();
    tokio::time::sleep(Duration::from_millis(500)).await;
    assert_eq!(
        f.events_log(&id),
        "",
        "a view token must not reach the workload"
    );

    // 3. control without a takeover is refused too
    let (mut human, _hclose) = rfb_client(ws_ok(&f, &id, &ctl).await).await;
    human.key(true, 0x61).await.unwrap();
    human.key(false, 0x61).await.unwrap();
    tokio::time::sleep(Duration::from_millis(400)).await;
    assert_eq!(f.events_log(&id), "");

    // 4. takeover: input arrives at the workload, inside the container
    let r = f
        .post_bearer(&id, "takeover", &ctl, json!({ "reason": "demo" }))
        .await;
    assert_eq!(r.status, 200, "{}", String::from_utf8_lossy(&r.body));
    let grant = r.json();
    assert_eq!(grant["state"], "human_control");
    assert!(grant["epoch"].as_u64().unwrap() > agent_epoch);
    assert_eq!(
        f.post_bearer(&id, "takeover", &view, json!({}))
            .await
            .status,
        401
    );
    assert_eq!(
        f.post_bearer(&id, "takeover", &ops, json!({})).await.status,
        401
    );
    human.pointer(0, 20, 20).await.unwrap();
    human.pointer(1, 20, 20).await.unwrap();
    human.pointer(0, 20, 20).await.unwrap();
    human.key(true, 0x61).await.unwrap();
    human.key(false, 0x61).await.unwrap();
    wait_for("the workload to log the human's input", || {
        let log = f.events_log(&id);
        log.contains("button down 1 20 20")
            && log.contains("key down 38 0x61")
            && log.contains("key up 38 0x61")
    })
    .await;
    until_pixels(
        &mut viewer,
        "the workload repainted after the human's key",
        |c| c.pixel(10, 10) == Some(bgr(COLOR_B)),
    )
    .await;

    // 5. the agent is refused while the human holds control
    let injected = std::sync::atomic::AtomicBool::new(false);
    assert_eq!(
        agent.guarded(|| injected.store(true, std::sync::atomic::Ordering::SeqCst)),
        Err(Refusal::HumanHolds)
    );
    assert_eq!(
        agent.guarded_with(agent_epoch, || ()),
        Err(Refusal::HumanHolds)
    );
    assert!(!injected.load(std::sync::atomic::Ordering::SeqCst));

    // 6. handback; the agent must re-sync, then its real keystroke reaches the workload
    assert_eq!(
        f.post_bearer(&id, "handback", &ctl, json!({})).await.status,
        200
    );
    let before = f.events_log(&id);
    human.key(true, 0x63).await.unwrap();
    human.key(false, 0x63).await.unwrap();
    tokio::time::sleep(Duration::from_millis(400)).await;
    assert_eq!(
        f.events_log(&id),
        before,
        "input after handback must not arrive"
    );
    assert_eq!(agent.guarded(|| ()), Err(Refusal::PendingResync));
    assert_eq!(
        f.post_bearer(&id, "handback", &ctl, json!({})).await.status,
        409
    );
    let new_epoch = agent.resume().unwrap();
    assert!(new_epoch > agent_epoch);
    let addr = computer.x11_addr().unwrap();
    let mut agent_input = computer_display::x11::X11Input::connect(&addr).unwrap();
    agent
        .guarded(|| {
            agent_input.key(true, 0x62).unwrap();
            agent_input.key(false, 0x62).unwrap();
        })
        .unwrap();
    wait_for("the agent's key to reach the workload", || {
        f.events_log(&id).contains("key down 56 0x62")
    })
    .await;
    assert!(matches!(
        agent.guarded_with(agent_epoch, || ()),
        Err(Refusal::StaleEpoch { .. })
    ));

    // 7. the audit trail verifies and has every transition
    let r = http(
        f.addr,
        "GET",
        &format!("/v1/computers/{id}/audit"),
        &[
            ("x-ptyktos-tenant", TENANT),
            ("authorization", &format!("Bearer {ops}")),
        ],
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
        vec![
            Op::Create,
            Op::RequestTakeover,
            Op::Release,
            Op::AgentResume
        ]
    );
    for t in [&view, &ctl] {
        let r = http(
            f.addr,
            "GET",
            &format!("/v1/computers/{id}/audit"),
            &[
                ("x-ptyktos-tenant", TENANT),
                ("authorization", &format!("Bearer {t}")),
            ],
            None,
        )
        .await;
        assert_eq!(r.status, 401);
    }

    // Accounting reaches the manager while it runs.
    let u = computer
        .usage()
        .expect("the container backend measures its cgroup");
    assert!(u.memory_bytes.unwrap() > 0 && u.pids.unwrap() >= 3, "{u:?}");

    // 8. delete: the container, its cgroup, its files and its processes are gone
    let leaf =
        computer_oci::CgroupView::new(f.backend.host_caps(), &format!("/tascloud-computers/{id}"));
    assert!(
        !leaf.leftovers().is_empty(),
        "the container had a cgroup leaf"
    );
    let dir = f.session_dir(&id);
    let r = http(
        f.addr,
        "DELETE",
        &format!("/v1/computers/{id}"),
        &[("x-ptyktos-tenant", TENANT)],
        None,
    )
    .await;
    assert_eq!(r.status, 200);
    wait_for("every process to exit", || pids.iter().all(|p| gone(*p))).await;
    assert!(!dir.exists(), "session directory must be removed");
    assert!(leaf.leftovers().is_empty(), "{:?}", leaf.leftovers());
    assert!(!f.backend.runtime().list().unwrap().contains(&id));
    assert!(computer_oci::mounts_under(&f.base.path().canonicalize().unwrap()).is_empty());
    let host_x_after: Vec<_> = std::fs::read_dir("/tmp/.X11-unix")
        .map(|d| d.flatten().map(|e| e.file_name()).collect())
        .unwrap_or_default();
    assert_eq!(
        host_x_before.len(),
        host_x_after.len(),
        "the host's X socket directory was never touched"
    );
    let end = Instant::now() + Duration::from_secs(5);
    loop {
        if viewer.read_update().await.is_err() || Instant::now() > end {
            break;
        }
        let _ = viewer.request(true, Rect::full(640, 480)).await;
    }
    let r = http(
        f.addr,
        "GET",
        &format!("/v1/computers/{id}"),
        &[("x-ptyktos-tenant", TENANT)],
        None,
    )
    .await;
    assert_eq!(r.status, 404);
    assert!(
        agent.guarded(|| ()).is_err(),
        "a closed Computer authorises nobody"
    );
}

#[tokio::test]
async fn a_second_tenant_cannot_see_or_reach_a_container_computer() {
    if !support::can_run("gateway tenant isolation") {
        return;
    }
    let f = Fixture::start().await;
    let id = f.create_probe().await;
    let r = http(
        f.addr,
        "GET",
        &format!("/v1/computers/{id}"),
        &[("x-ptyktos-tenant", "other")],
        None,
    )
    .await;
    assert_eq!(r.status, 404);
    let r = http(
        f.addr,
        "DELETE",
        &format!("/v1/computers/{id}"),
        &[("x-ptyktos-tenant", "other")],
        None,
    )
    .await;
    assert_eq!(r.status, 404);
    assert!(f.computer(&id).status().closed.is_none());
}
