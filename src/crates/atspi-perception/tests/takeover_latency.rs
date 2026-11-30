#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
//! A hostile application cannot delay a human takeover by more than the gate's per-action budget.
//!
//! The application's click handler never returns (`--hang-on-click`), so the accessibility action
//! on its button is never answered. The action holds the Computer's lock while it is in flight (the
//! lock is what makes "no agent action takes effect after a takeover is acknowledged" hold), so the
//! takeover can only be acknowledged when the action is abandoned. That happens at the budget.
//! This test measures that the takeover is acknowledged within the budget plus a small slack, and
//! that the abandoned action is reported as possibly applied, and that nothing is sent after the
//! takeover is acknowledged.

mod common;
use atspi_perception::actuate::{Actuation, Performed};
use atspi_perception::gate::GateFuture;
use atspi_perception::{ActErrorCode, ActGate, ActionKind, Perception};
use common::*;
use computer_session::a11y::{A11yGate, DEFAULT_LOCK_BUDGET};
use computer_session::{Computer, Scope};
use std::time::{Duration, Instant};

/// Scheduling slack allowed on top of the budget (thread wake-ups, the D-Bus round trip that
/// notices the abandoned call).
const SLACK: Duration = Duration::from_millis(300);

fn control(c: &Computer) -> computer_session::Verified {
    let t = c
        .mint_token(Scope::Control, Duration::from_secs(600))
        .unwrap();
    c.authenticate(&t.token, &[Scope::Control]).unwrap()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 3)]
async fn a_hung_application_delays_a_takeover_by_at_most_the_budget() {
    require_stack!();
    let stack = Stack::new();
    let c = stack.computer("acme");
    let _app = stack.start_app_with(&c, "hostile", 0, &["--hang-on-click"]);
    // (The handler of the first click blocks the application's main loop from then on.)
    let p = Perception::connect_address(&c.a11y_address().unwrap(), Duration::from_secs(5))
        .await
        .unwrap();
    // Wait for the button to be on the bus.
    let end = Instant::now() + Duration::from_secs(30);
    let button = loop {
        if let Some(b) = p
            .find_by_name("Press Me", Some("button"))
            .await
            .unwrap()
            .into_iter()
            .next()
        {
            break b;
        }
        assert!(Instant::now() < end, "the button never appeared");
        tokio::time::sleep(Duration::from_millis(100)).await;
    };
    let node = button.r#ref.clone();
    let _ = tokio::time::Instant::now();

    let gate = A11yGate::new(c.agent_handle().unwrap());
    assert_eq!(
        DEFAULT_LOCK_BUDGET,
        Duration::from_millis(500),
        "the shipped budget"
    );

    // The first click is accepted (the toolkit answers the action and runs the handler afterwards)
    // and its handler never returns: the application's main loop is now blocked, so nothing it
    // would answer is answered again.
    let first: GateFuture<'_> = Box::pin(async {
        match atspi_perception::actuate::perform(&p, &node, ActionKind::Perform, None, false)
            .await?
        {
            Actuation::Done(performed) => Ok::<Performed, _>(performed),
            other => panic!("the click should be a plain action, got {other:?}"),
        }
    });
    gate.permit_and_run(first)
        .await
        .expect("the first click is accepted");
    tokio::time::sleep(Duration::from_millis(200)).await;

    // The human takes over while the next action is in flight. The takeover runs on its own thread
    // (it blocks on the Computer's lock, which the in-flight action holds).
    let ctl = control(&c);
    let c = std::sync::Arc::new(c);
    let taker = {
        let c = c.clone();
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(200));
            let asked = Instant::now();
            c.takeover(&ctl, "hostile app test").unwrap();
            asked.elapsed()
        })
    };
    let start = Instant::now();
    let action: GateFuture<'_> = Box::pin(async {
        match atspi_perception::actuate::perform(&p, &node, ActionKind::Perform, None, false)
            .await?
        {
            Actuation::Done(performed) => Ok::<Performed, _>(performed),
            other => panic!("the click should be a plain action, got {other:?}"),
        }
    });
    let result = gate.permit_and_run(action).await;
    let takeover_took = taker.join().unwrap();
    let total = start.elapsed();
    // The action was abandoned at the budget and reported as possibly applied.
    let err = result.expect_err("a hung click must not report success");
    assert_eq!(err.code, ActErrorCode::ActuationFailed, "{err}");
    assert!(
        err.message.contains("did not answer") && err.message.contains("may have taken effect"),
        "the abandoned action must say it may have taken effect: {err}"
    );
    eprintln!("takeover acknowledged after {takeover_took:?} (budget {DEFAULT_LOCK_BUDGET:?}); action returned after {total:?}");
    assert!(
        takeover_took <= DEFAULT_LOCK_BUDGET + SLACK,
        "a hung application delayed the takeover by {takeover_took:?}, more than the budget {DEFAULT_LOCK_BUDGET:?} plus {SLACK:?}"
    );

    // After the takeover is acknowledged no agent action is issued: the gate refuses at once, and
    // the action is not performed.
    let refused_at = Instant::now();
    let again: GateFuture<'_> =
        Box::pin(async { panic!("the action must not run under a takeover") });
    let err = gate
        .permit_and_run(again)
        .await
        .expect_err("refused under takeover");
    assert_eq!(err.code, ActErrorCode::SafetyGate, "{err}");
    assert!(err.message.contains("human_holds"), "{err}");
    assert!(refused_at.elapsed() < Duration::from_millis(100));
    c.close("test");
}
