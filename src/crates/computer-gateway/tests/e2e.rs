#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
//! End to end, against a real Xvfb: create a Computer through the gateway, run a real X11 client
//! as the workload, watch it with a `view` token, take it over with a `control` token, prove the
//! agent is refused during the takeover and works again after handback, verify the audit chain,
//! and check that closing leaves nothing behind.

mod support;

use computer_display::{InputSink, Rect};
use computer_takeover::{verify_chain, Event, Op, Outcome, Refusal};
use serde_json::json;
use std::time::{Duration, Instant};
use support::*;

const COLOR_A: u32 = 0x0033_6699;
const COLOR_B: u32 = 0x0099_3366;

#[tokio::test]
async fn watch_take_over_hand_back_audit_and_close() {
    let f = Fixture::start().await;
    let id = f.create_probe().await;
    let computer = f.computer(&id);
    let pids = computer.status().pids;
    assert_eq!(pids.len(), 2);
    let socket_glob_before: Vec<_> = std::fs::read_dir("/tmp/.X11-unix")
        .unwrap()
        .map(|e| e.unwrap().path())
        .collect();
    assert!(!socket_glob_before.is_empty());

    // The agent's handle is taken while it still holds control.
    let agent = computer.agent_handle().unwrap();
    let agent_epoch = agent.epoch();

    let view = f.mint(&id, "view", 600).await;
    let ctl = f.mint(&id, "control", 600).await;
    let ops = f.mint(&id, "operator", 600).await;

    // ---- 1. a view token sees the workload's pixels ------------------------------------------
    let (mut viewer, _vclose) = rfb_client(ws_ok(&f, &id, &view).await).await;
    assert_eq!((viewer.width, viewer.height), (640, 480));
    viewer.set_encodings(&[16, 0, -223]).await.unwrap();
    until_pixels(&mut viewer, "the workload window in colour A", |c| {
        c.pixel(10, 10) == Some(bgr(COLOR_A)) && c.pixel(60, 60) == Some(bgr(0x00ff_0000))
    })
    .await;
    // Outside the 300x200 window the root background shows.
    assert_ne!(viewer.pixel(400, 400), Some(bgr(COLOR_A)));

    // ---- 2. view-only input is dropped and logged ---------------------------------------------
    viewer.key(true, 0x61).await.unwrap();
    viewer.key(false, 0x61).await.unwrap();
    viewer.pointer(1, 20, 20).await.unwrap();
    viewer.pointer(0, 20, 20).await.unwrap();
    tokio::time::sleep(Duration::from_millis(500)).await;
    assert_eq!(
        f.events_log(&id),
        "",
        "a view token must not reach the workload"
    );
    assert_eq!(viewer.pixel(10, 10), Some(bgr(COLOR_A)));

    // ---- 3. a control token before the takeover is refused too --------------------------------
    let (mut human, _hclose) = rfb_client(ws_ok(&f, &id, &ctl).await).await;
    human.key(true, 0x61).await.unwrap();
    human.key(false, 0x61).await.unwrap();
    tokio::time::sleep(Duration::from_millis(400)).await;
    assert_eq!(
        f.events_log(&id),
        "",
        "control without a takeover must not inject"
    );

    // ---- 4. takeover: input now arrives at the workload ---------------------------------------
    let r = f
        .post_bearer(&id, "takeover", &ctl, json!({ "reason": "demo" }))
        .await;
    assert_eq!(r.status, 200, "{}", String::from_utf8_lossy(&r.body));
    let grant = r.json();
    assert_eq!(grant["state"], "human_control");
    assert!(grant["epoch"].as_u64().unwrap() > agent_epoch);
    // A view token and an operator token cannot take over.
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
    // The viewer sees the workload react (it repaints on a key press).
    until_pixels(
        &mut viewer,
        "the workload repainted after the human's key",
        |c| c.pixel(10, 10) == Some(bgr(COLOR_B)),
    )
    .await;

    // ---- 5. the agent is refused while the human holds control --------------------------------
    let injected = std::sync::atomic::AtomicBool::new(false);
    let r = agent.guarded(|| injected.store(true, std::sync::atomic::Ordering::SeqCst));
    assert_eq!(r, Err(Refusal::HumanHolds));
    let r = agent.guarded_with(agent_epoch, || {
        injected.store(true, std::sync::atomic::Ordering::SeqCst)
    });
    assert_eq!(
        r,
        Err(Refusal::HumanHolds),
        "even with the epoch it was granted"
    );
    let r = agent.guarded_with(grant["epoch"].as_u64().unwrap(), || {
        injected.store(true, std::sync::atomic::Ordering::SeqCst)
    });
    assert_eq!(r, Err(Refusal::HumanHolds), "even with the human's epoch");
    assert!(!injected.load(std::sync::atomic::Ordering::SeqCst));

    // ---- 6. handback; the agent must re-sync, then succeeds -----------------------------------
    let r = f.post_bearer(&id, "handback", &ctl, json!({})).await;
    assert_eq!(r.status, 200);
    assert_eq!(r.json()["state"], "handback");
    // The human's stream is now powerless.
    let before = f.events_log(&id);
    human.key(true, 0x63).await.unwrap();
    human.key(false, 0x63).await.unwrap();
    tokio::time::sleep(Duration::from_millis(400)).await;
    assert_eq!(
        f.events_log(&id),
        before,
        "input after handback must not arrive"
    );
    // The agent: refused until it resumes ...
    assert_eq!(agent.guarded(|| ()), Err(Refusal::PendingResync));
    // ... a second handback is refused (not the holder any more) ...
    assert_eq!(
        f.post_bearer(&id, "handback", &ctl, json!({})).await.status,
        409
    );
    // ... and after resume the agent's real keystroke reaches the workload.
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
    // The pre-takeover epoch stays dead.
    assert!(matches!(
        agent.guarded_with(agent_epoch, || ()),
        Err(Refusal::StaleEpoch { .. })
    ));

    // ---- 7. the audit trail verifies and has every transition ---------------------------------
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
    // Each token minted above is an audit event too (a note, not a transition).
    assert_eq!(
        events.iter().filter(|e| e.op == Op::TokenMinted).count(),
        3,
        "view, control and operator tokens"
    );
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
    let denied = |code: &str, actor_prefix: &str| {
        events.iter().any(|e| {
            e.op == Op::InputRefused
                && e.outcome == Outcome::Denied(code.into())
                && e.actor.starts_with(actor_prefix)
        })
    };
    assert!(
        denied("view_only", "viewer:"),
        "dropped view input must be audited"
    );
    assert!(
        denied("human_holds", "agent"),
        "the refused agent action must be audited"
    );
    assert!(
        denied("agent_holds", "human:"),
        "control-before-takeover must be audited"
    );
    assert!(
        denied("not_holder", "human:"),
        "input after handback must be audited"
    );
    // Viewers and agents are told nothing about the audit: a non-operator token cannot read it.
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

    // ---- 8. close: everything is gone ---------------------------------------------------------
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
    assert!(
        !f.session_dir(&id).exists(),
        "session directory must be removed"
    );
    let sockets_after: Vec<_> = std::fs::read_dir("/tmp/.X11-unix")
        .map(|d| d.map(|e| e.unwrap().path()).collect())
        .unwrap_or_default();
    let mine: Vec<_> = socket_glob_before
        .iter()
        .filter(|p| !sockets_after.contains(p))
        .collect();
    assert!(!mine.is_empty(), "the Computer's X socket must be removed");
    // Streams end and the Computer is gone for new requests.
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
async fn revoking_or_expiring_a_token_drops_an_open_stream_within_about_a_second() {
    let f = Fixture::start().await;
    let id = f.create_probe().await;
    let computer = f.computer(&id);

    // Revocation.
    let t = f.mint(&id, "view", 600).await;
    let (mut c, close) = rfb_client(ws_ok(&f, &id, &t).await).await;
    c.set_encodings(&[0]).await.unwrap();
    c.request_full().await.unwrap();
    c.read_update().await.unwrap();
    let token_id = t.split('.').nth(1).unwrap().to_string();
    let t0 = Instant::now();
    assert!(computer.revoke_token(&token_id));
    wait_for_closed(&mut c, &close).await;
    let took = t0.elapsed();
    assert!(
        took < Duration::from_millis(2200),
        "revocation took {took:?}"
    );
    assert_eq!(
        close.lock().unwrap().as_ref().map(|c| c.0),
        Some(1008),
        "closed with a policy-violation code"
    );
    eprintln!("MEASURE revoke->close: {took:?}");
    // The revoked token cannot reconnect.
    assert!(ws_connect(f.addr, &id, &t, Some(TENANT), Some(ORIGIN))
        .await
        .is_err());

    // Expiry.
    let t = f.mint(&id, "view", 2).await;
    let minted = Instant::now();
    let (mut c, close) = rfb_client(ws_ok(&f, &id, &t).await).await;
    c.set_encodings(&[0]).await.unwrap();
    wait_for_closed(&mut c, &close).await;
    let lived = minted.elapsed();
    assert!(
        lived >= Duration::from_millis(1800),
        "closed too early: {lived:?}"
    );
    assert!(lived < Duration::from_millis(3400), "expiry took {lived:?}");
    eprintln!(
        "MEASURE expiry overshoot: {:?}",
        lived.saturating_sub(Duration::from_secs(2))
    );

    // Closing the Computer also ends streams.
    let t = f.mint(&id, "view", 600).await;
    let (mut c, close) = rfb_client(ws_ok(&f, &id, &t).await).await;
    c.set_encodings(&[0]).await.unwrap();
    computer.close("test");
    wait_for_closed(&mut c, &close).await;
}

async fn wait_for_closed(
    c: &mut computer_display::client::RfbClient<tokio::io::DuplexStream>,
    close: &CloseInfo,
) {
    let end = Instant::now() + Duration::from_secs(8);
    loop {
        let _ = c.request(true, Rect::full(c.width, c.height)).await;
        if let Ok(Err(_)) = tokio::time::timeout(Duration::from_millis(250), c.read_update()).await
        {
            break;
        }
        if close.lock().unwrap().is_some() && c.request(true, Rect::full(1, 1)).await.is_err() {
            break;
        }
        assert!(Instant::now() < end, "the stream stayed open");
    }
    // Give the pump a moment to record the close frame.
    tokio::time::sleep(Duration::from_millis(50)).await;
}

#[tokio::test]
async fn a_revoked_holder_token_hands_control_back_even_with_the_stream_open() {
    let f = Fixture::start().await;
    let id = f.create_probe().await;
    let computer = f.computer(&id);
    let ctl = f.mint(&id, "control", 600).await;
    assert_eq!(
        f.post_bearer(&id, "takeover", &ctl, json!({})).await.status,
        200
    );
    let token_id = ctl.split('.').nth(1).unwrap().to_string();
    computer.revoke_token(&token_id);
    assert_eq!(computer.status().state, computer_takeover::State::Handback);
    let agent = computer.agent_handle().unwrap();
    assert_eq!(agent.guarded(|| ()), Ok(()));
}

#[tokio::test]
async fn measure_throughput_and_input_latency() {
    let f = Fixture::start().await;
    let id = f.create_probe().await;
    let view = f.mint(&id, "view", 600).await;
    let ctl = f.mint(&id, "control", 600).await;
    assert_eq!(
        f.post_bearer(&id, "takeover", &ctl, json!({})).await.status,
        200
    );
    let (mut viewer, _vc) = rfb_client(ws_ok(&f, &id, &view).await).await;
    let (mut human, _hc) = rfb_client(ws_ok(&f, &id, &ctl).await).await;
    viewer.set_encodings(&[16, 0]).await.unwrap();
    until_pixels(&mut viewer, "first frame", |c| {
        c.pixel(10, 10) == Some(bgr(COLOR_A))
    })
    .await;

    // Input latency: key press at the human's socket until the viewer's pixels change.
    let mut samples = Vec::new();
    let mut want_b = true;
    for i in 0..20u32 {
        let t0 = Instant::now();
        human.key(true, 0x61 + (i % 5)).await.unwrap();
        human.key(false, 0x61 + (i % 5)).await.unwrap();
        let target = if want_b { COLOR_B } else { COLOR_A };
        viewer.request(true, Rect::full(640, 480)).await.unwrap();
        loop {
            let r = tokio::time::timeout(Duration::from_secs(3), viewer.read_update())
                .await
                .expect("no update after input")
                .unwrap();
            let _ = r;
            if viewer.pixel(10, 10) == Some(bgr(target)) {
                break;
            }
            viewer.request(true, Rect::full(640, 480)).await.unwrap();
        }
        samples.push(t0.elapsed());
        want_b = !want_b;
    }
    samples.sort();
    let median = samples[samples.len() / 2];
    eprintln!(
        "MEASURE input->pixels latency over loopback WS on Xvfb: median {median:?}, max {:?}, n={}",
        samples[samples.len() - 1],
        samples.len()
    );
    assert!(
        median < Duration::from_millis(400),
        "median latency {median:?}"
    );

    // Throughput: full-screen non-incremental updates, back to back, per encoding.
    for (name, encs) in [("raw", vec![0i32]), ("zrle", vec![16, 0])] {
        viewer.set_encodings(&encs).await.unwrap();
        let t0 = Instant::now();
        let mut n = 0u32;
        while t0.elapsed() < Duration::from_secs(2) {
            viewer.request(false, Rect::full(640, 480)).await.unwrap();
            viewer.read_update().await.unwrap();
            n += 1;
        }
        let fps = f64::from(n) / t0.elapsed().as_secs_f64();
        eprintln!("MEASURE full-frame 640x480 {name}: {fps:.1} frames/s");
        // A sanity floor only: this client decodes every pixel in an unoptimised build, so on a
        // loaded machine the client is the limit (tests/latency.rs measures the server alone).
        assert!(fps > 1.0, "{name}: only {fps:.1} fps");
    }
}
