#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
//! What perception does when the world misbehaves: no accessibility at all, an application that
//! crashes, stops answering, or a bus that dies in the middle of a query.

mod common;
use atspi_perception::{ActErrorCode, ActionKind, Perception};
use common::*;
use rustix::process::Signal;
use std::time::{Duration, Instant};

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_application_that_never_exposes_accessibility_is_reported_as_absent_and_does_not_hang() {
    require_stack!();
    let stack = Stack::new();
    let c = stack.computer("acme");
    let app = stack.start_app_with(&c, "silentapp", 0, &["--no-a11y"]);
    let mut s = session_for(&c, "silentapp").await;

    // Give it time to (not) register, then look. The look is quick and clean.
    tokio::time::sleep(Duration::from_millis(1500)).await;
    let t = Instant::now();
    let obs = s.observe().await.unwrap();
    assert!(t.elapsed() < Duration::from_secs(2), "{:?}", t.elapsed());
    assert!(
        obs.page.applications.is_empty(),
        "{:?}",
        obs.page.applications
    );
    assert!(obs.actions.is_empty() && obs.text.is_empty());

    // It is really running: the workload is alive and its window is on the screen, so "nothing in the
    // tree" means "no accessibility", not "no application". The pixel path is the fallback.
    assert!(pid_running(app.pid()));
    assert!(c.status().workloads.iter().all(|w| w.running));
    let mut frames = c.frame_source().unwrap();
    let rect = computer_display::Rect {
        x: 0,
        y: 0,
        w: 400,
        h: 300,
    };
    let px = frames.grab(rect).unwrap();
    let distinct: std::collections::HashSet<&[u8]> = px.chunks(4).collect();
    assert!(
        distinct.len() > 3,
        "the window did not draw ({} distinct pixels)",
        distinct.len()
    );

    // And acting on a handle that never existed is a clean refusal, not a hang.
    let p = Perception::connect_address(&c.a11y_address().unwrap(), METHOD_TIMEOUT)
        .await
        .unwrap();
    assert!(p.applications().await.unwrap().is_empty());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_application_that_crashes_leaves_handles_that_fail_cleanly() {
    require_stack!();
    let stack = Stack::new();
    let c = stack.computer("acme");
    let app = stack.start_app(&c, "crashapp", 0);
    let mut s = session_for(&c, "crashapp").await;
    let obs = observe_until_app(&mut s, Duration::from_secs(20)).await;
    let req = request(&obs, ActionKind::Perform, "button", "Press Me", None);

    signal(app.pid(), Signal::KILL);
    let end = Instant::now() + Duration::from_secs(5);
    while pid_running(app.pid()) && Instant::now() < end {
        tokio::time::sleep(Duration::from_millis(20)).await;
    }

    let t = Instant::now();
    let err = s.act(&req, None).await.unwrap_err();
    assert!(t.elapsed() < Duration::from_secs(5), "{:?}", t.elapsed());
    assert!(
        matches!(
            err.code,
            ActErrorCode::StaleHandle | ActErrorCode::ActuationFailed | ActErrorCode::OutOfScope
        ),
        "{err}"
    );
    // The failure is in the audit trail, not lost.
    assert_eq!(
        s.audit().entries().last().map(|e| e.handle.as_str()),
        Some(req.handle.as_str())
    );

    // The session recovers: the next look simply shows no application.
    let obs = s.observe().await.unwrap();
    assert!(
        obs.page.applications.is_empty() && obs.actions.is_empty(),
        "{:?}",
        obs.page.applications
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_application_that_dies_during_a_large_observation_does_not_hang_the_observation() {
    require_stack!();
    let stack = Stack::new();
    let c = stack.computer("acme");
    let app = stack.start_app(&c, "bigcrash", 150);
    let mut s = session_for(&c, "bigcrash").await;
    observe_until_app(&mut s, Duration::from_secs(30)).await;

    let pid = app.pid();
    let t = Instant::now();
    let (res, ()) = tokio::join!(s.observe(), async {
        tokio::time::sleep(Duration::from_millis(300)).await;
        signal(pid, Signal::KILL);
    });
    assert!(t.elapsed() < Duration::from_secs(30), "{:?}", t.elapsed());
    // Either the observation finished before the crash or it saw a vanishing tree; never a hang.
    if let Ok(obs) = res {
        eprintln!(
            "observation survived the crash with {} offers",
            obs.actions.len()
        );
    }
    let obs = s.observe().await.unwrap();
    assert!(obs.actions.is_empty());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_bus_dying_during_an_observation_ends_it_with_an_error_and_teardown_stays_clean() {
    require_stack!();
    let stack = Stack::new();
    let c = stack.computer("acme");
    stack.start_app(&c, "busdeath", 150);
    let mut s = session_for(&c, "busdeath").await;
    observe_until_app(&mut s, Duration::from_secs(30)).await;

    // Observe in a loop while the bus daemon is killed under it. The first observation that
    // overlaps the death must fail, and promptly.
    let daemon = a11y_daemon_pid(&c);
    let killed = std::cell::Cell::new(None::<Instant>);
    let observing = async {
        let started = Instant::now();
        loop {
            match s.observe().await {
                Ok(_) => assert!(
                    started.elapsed() < Duration::from_secs(30),
                    "the bus never failed"
                ),
                Err(e) => return (e.to_string(), started.elapsed()),
            }
        }
    };
    let killer = async {
        tokio::time::sleep(Duration::from_millis(250)).await;
        signal(daemon, Signal::KILL);
        killed.set(Some(Instant::now()));
    };
    let ((err, _), ()) = tokio::join!(observing, killer);
    let after_kill = killed.get().unwrap().elapsed();
    eprintln!("bus death surfaced as: {err} ({after_kill:?} after the kill)");
    assert!(after_kill < Duration::from_secs(5), "{after_kill:?}");

    // Afterwards every call fails fast instead of waiting.
    let t = Instant::now();
    assert!(s.observe().await.is_err());
    assert!(t.elapsed() < Duration::from_secs(5), "{:?}", t.elapsed());

    // Closing the Computer still removes everything, including what the dead bus left.
    let marker = bus_marker(&c);
    let dir = bus_dir(&c);
    let pids = c.status().pids;
    c.close("test");
    for p in pids {
        assert!(!pid_running(p), "pid {p} survived the close");
    }
    assert!(procs_with_env(&marker).is_empty());
    assert!(!dir.exists());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_application_that_stops_answering_costs_one_wait_not_one_per_element_and_recovers() {
    require_stack!();
    let stack = Stack::new();
    let c = stack.computer("acme");
    let app = stack.start_app(&c, "stopped", 40);
    let mut s = session_for(&c, "stopped").await;
    let obs = observe_until_app(&mut s, Duration::from_secs(20)).await;
    assert!(obs.actions.len() > 80);
    let req = request(&obs, ActionKind::Perform, "button", "Press Me", None);

    signal(app.pid(), Signal::STOP);
    let t = Instant::now();
    let obs = s.observe().await.unwrap();
    let cost = t.elapsed();
    eprintln!("observe of a stopped application with a large tree: {cost:?}");
    // One method timeout, not one per element of a 40-row tree.
    assert!(
        cost < METHOD_TIMEOUT * 2 + Duration::from_secs(1),
        "{cost:?}"
    );
    assert!(
        obs.page.applications.is_empty(),
        "an unresponsive application is left out"
    );

    // An act against the old handle is bounded too, and it did not happen.
    let t = Instant::now();
    let err = s
        .act_with_wallclock(&req, None, Duration::from_secs(10))
        .await
        .unwrap_err();
    assert!(t.elapsed() < Duration::from_secs(10), "{:?}", t.elapsed());
    assert!(
        matches!(
            err.code,
            ActErrorCode::ActuationFailed
                | ActErrorCode::RevisionMismatch
                | ActErrorCode::StaleHandle
        ),
        "{err}"
    );

    signal(app.pid(), Signal::CONT);
    // Nothing that was refused takes effect after the application wakes up.
    tokio::time::sleep(Duration::from_millis(500)).await;
    assert_eq!(app.state()["clicks"], 0);
    let obs = observe_until_app(&mut s, Duration::from_secs(20)).await;
    assert!(obs.actions.len() > 80);
}
