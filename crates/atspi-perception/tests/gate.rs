#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
//! AT-SPI actions are input: they obey the takeover arbiter exactly as XTEST does. Everything here
//! runs the real stack: a real arbiter, a real accessibility bus, a real GTK application.

mod common;
use atspi_perception::actuate::Performed;
use atspi_perception::{ActErrorCode, ActGate, ActionKind, GateFuture};
use common::*;
use computer_session::a11y::A11yGate;
use computer_session::{Computer, Scope};
use serde_json::json;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

fn control(c: &Computer) -> computer_session::Verified {
    let t = c
        .mint_token(Scope::Control, Duration::from_secs(600))
        .unwrap();
    c.authenticate(&t.token, &[Scope::Control]).unwrap()
}

fn xtest_bridge(c: &Computer) -> atspi_perception::x11::X11Bridge {
    let (conn, sn) = c.x11_addr().unwrap().connect().unwrap();
    atspi_perception::x11::X11Bridge::from_connection(conn, sn).unwrap()
}

fn performed() -> Performed {
    Performed {
        mechanism: "test".into(),
        accepted: true,
        detail: json!({}),
    }
}

/// A side effect that counts how often it ran.
fn counting(counter: &Arc<AtomicU32>) -> GateFuture<'static> {
    let counter = counter.clone();
    Box::pin(async move {
        counter.fetch_add(1, Ordering::SeqCst);
        Ok(performed())
    })
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_gate_runs_the_action_only_while_the_agent_holds_control() {
    require_stack!();
    let stack = Stack::new();
    let c = stack.computer("acme");
    let agent = c.agent_handle().unwrap();
    let gate = A11yGate::new(agent.clone());
    let ran = Arc::new(AtomicU32::new(0));

    gate.permit_and_run(counting(&ran)).await.unwrap();
    assert_eq!(ran.load(Ordering::SeqCst), 1);
    assert_eq!(c.metrics().agent_accepted.load(Ordering::Relaxed), 1);

    let ctl = control(&c);
    c.takeover(&ctl, "look").unwrap();
    let err = gate.permit_and_run(counting(&ran)).await.unwrap_err();
    assert_eq!(err.code, ActErrorCode::SafetyGate);
    assert!(err.message.contains("human_holds"), "{err}");
    assert!(err.message.contains("nothing was sent"), "{err}");
    assert_eq!(
        ran.load(Ordering::SeqCst),
        1,
        "the refused action must not run"
    );

    c.handback(&ctl).unwrap();
    let err = gate.permit_and_run(counting(&ran)).await.unwrap_err();
    assert!(err.message.contains("pending_resync"), "{err}");
    assert_eq!(ran.load(Ordering::SeqCst), 1);

    agent.resume().unwrap();
    gate.permit_and_run(counting(&ran)).await.unwrap();
    assert_eq!(ran.load(Ordering::SeqCst), 2);
    assert_eq!(c.metrics().agent_refused.load(Ordering::Relaxed), 2);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_operator_suspension_stops_accessibility_actions_too() {
    require_stack!();
    let stack = Stack::new();
    let c = stack.computer("acme");
    let agent = c.agent_handle().unwrap();
    let gate = A11yGate::new(agent.clone());
    let ran = Arc::new(AtomicU32::new(0));
    let op = c
        .mint_token(Scope::Operator, Duration::from_secs(600))
        .unwrap();
    let op = c.authenticate(&op.token, &[Scope::Operator]).unwrap();

    c.suspend(&op, "freeze").unwrap();
    let err = gate.permit_and_run(counting(&ran)).await.unwrap_err();
    assert!(err.message.contains("suspended"), "{err}");
    c.unsuspend(&op, "thaw").unwrap();
    let err = gate.permit_and_run(counting(&ran)).await.unwrap_err();
    assert!(err.message.contains("pending_resync"), "{err}");
    assert_eq!(ran.load(Ordering::SeqCst), 0);
    agent.resume().unwrap();
    gate.permit_and_run(counting(&ran)).await.unwrap();
    assert_eq!(ran.load(Ordering::SeqCst), 1);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_closed_computer_refuses_every_action() {
    require_stack!();
    let stack = Stack::new();
    let c = stack.computer("acme");
    let gate = A11yGate::new(c.agent_handle().unwrap());
    let ran = Arc::new(AtomicU32::new(0));
    c.close("test");
    let err = gate.permit_and_run(counting(&ran)).await.unwrap_err();
    assert!(err.message.contains("closed"), "{err}");
    assert_eq!(ran.load(Ordering::SeqCst), 0);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_takeover_cannot_land_inside_an_action_and_an_unresponsive_application_cannot_hold_it_hostage(
) {
    require_stack!();
    let stack = Stack::new();
    let c = stack.computer("acme");
    let agent = c.agent_handle().unwrap();
    let budget = Duration::from_millis(500);
    let gate = A11yGate::new(agent).with_budget(budget);

    // An action that never completes (an application that has stopped answering). It runs on its
    // own thread so that a gate that fails to bound it makes this test fail, not hang.
    let started = Instant::now();
    let taker = {
        let c = c.clone();
        let ctl = control(&c);
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(150));
            let t = Instant::now();
            c.takeover(&ctl, "now").unwrap();
            t.elapsed()
        })
    };
    let (tx, rx) = std::sync::mpsc::channel();
    let rt = tokio::runtime::Handle::current();
    std::thread::spawn(move || {
        let hung: GateFuture<'static> = Box::pin(std::future::pending());
        let _ = tx.send(rt.block_on(gate.permit_and_run(hung)));
    });
    let err = rx
        .recv_timeout(Duration::from_secs(20))
        .expect("the gate did not bound an action that never completes")
        .unwrap_err();
    let action_took = started.elapsed();
    let takeover_waited = taker.join().unwrap();

    assert_eq!(err.code, ActErrorCode::ActuationFailed);
    assert!(err.message.contains("may have taken effect"), "{err}");
    assert!(
        action_took >= budget && action_took < budget + Duration::from_secs(2),
        "{action_took:?}"
    );
    // The takeover was not granted in the middle of the action: it waited for the action's end.
    assert!(
        takeover_waited >= budget - Duration::from_millis(250),
        "the takeover did not wait for the action ({takeover_waited:?}); the decision and the action are not atomic"
    );
    assert!(
        takeover_waited < budget + Duration::from_secs(2),
        "{takeover_waited:?}"
    );
}

#[tokio::test(flavor = "current_thread")]
async fn without_a_multi_thread_runtime_the_gate_refuses_instead_of_holding_a_lock_across_a_suspension(
) {
    require_stack!();
    let stack = Stack::new();
    let c = stack.computer("acme");
    let gate = A11yGate::new(c.agent_handle().unwrap());
    let ran = Arc::new(AtomicU32::new(0));
    let err = gate.permit_and_run(counting(&ran)).await.unwrap_err();
    assert_eq!(err.code, ActErrorCode::SafetyGate);
    assert!(err.message.contains("multi-thread"), "{err}");
    assert_eq!(ran.load(Ordering::SeqCst), 0);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_whole_takeover_cycle_against_a_real_application() {
    require_stack!();
    let stack = Stack::new();
    let c = stack.computer("acme");
    let app = stack.start_app(&c, "gated", 0);
    let agent = c.agent_handle().unwrap();
    let mut s = session_with(&c, "gated", true)
        .await
        .with_gate(Arc::new(agent.clone()));
    let mut bridge = xtest_bridge(&c).with_gate(Arc::new(agent.clone()));
    let obs = observe_until(&mut s, Duration::from_secs(20), "Volume").await;

    // 1. The agent holds control: an accessibility action works.
    let resp = s
        .act(
            &request(&obs, ActionKind::Perform, "button", "Press Me", None),
            None,
        )
        .await
        .unwrap();
    assert!(app.wait_state(Duration::from_secs(5), |v| v["clicks"] == 1));
    let before_takeover = resp.observation;
    // Put the keyboard focus in the entry for the human to type into.
    let resp = s
        .act(
            &request(
                &before_takeover,
                ActionKind::Focus,
                "text",
                "Name field",
                None,
            ),
            Some(&mut bridge),
        )
        .await
        .unwrap();
    let obs = resp.observation;
    let stale_request = request(&obs, ActionKind::Perform, "button", "Press Me", None);

    // 2. A human takes over.
    let ctl = control(&c);
    c.takeover(&ctl, "let me").unwrap();

    //    Every agent channel is refused and nothing reaches the application: the accessibility
    //    action, and the XTEST key path through the same arbiter.
    let err = s.act(&stale_request, None).await.unwrap_err();
    assert_eq!(err.code, ActErrorCode::SafetyGate, "{err}");
    assert!(err.message.contains("human_holds"), "{err}");
    let err = s
        .act(
            &request(
                &obs,
                ActionKind::Fill,
                "text",
                "Name field",
                Some(json!({"text": "agent"})),
            ),
            None,
        )
        .await;
    // (The first refusal discarded the observation, so this is refused for that reason first.)
    assert!(err.is_err());
    let key = atspi_perception::actuate::HidRequest {
        kind: ActionKind::Key,
        data: Some(json!({"keys": ["z"]})),
        from: None,
        to: None,
    };
    let key_err = atspi_perception::UinputActuator::act(&mut bridge, &key).unwrap_err();
    assert!(key_err.contains("human_holds"), "{key_err}");
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert_eq!(
        app.state()["clicks"],
        1,
        "a refused action changed the application"
    );
    assert_eq!(app.state()["entry"], "");

    //    The agent may still look (reads are never gated), and sees the human's changes.
    let looked = s.observe().await.unwrap();
    assert!(!looked.actions.is_empty());

    //    The human types: it reaches the same application the agent was refused on.
    c.human_input(&ctl, |sink| {
        sink.key(true, 0x71)?; // q
        sink.key(false, 0x71)
    })
    .unwrap();
    assert!(
        app.wait_state(Duration::from_secs(5), |v| v["entry"] == "q"),
        "{:?}",
        app.state()
    );

    // 3. The human hands control back. That alone does not restore the agent.
    c.handback(&ctl).unwrap();
    let obs = s.observe().await.unwrap();
    let refused_request = request(&obs, ActionKind::Perform, "button", "Press Me", None);
    let err = s.act(&refused_request, None).await.unwrap_err();
    assert_eq!(err.code, ActErrorCode::SafetyGate);
    assert!(err.message.contains("pending_resync"), "{err}");
    assert_eq!(app.state()["clicks"], 1);

    // 4. Resuming is not enough either: the observation the agent held was taken before the
    //    human changed the desktop, and acting on it is refused until the agent looks again.
    agent.resume().unwrap();
    let err = s.act(&stale_request, None).await.unwrap_err();
    assert_eq!(err.code, ActErrorCode::RevisionMismatch, "{err}");
    //    The very request that was just refused is still refused: the refusal discarded the
    //    observation it was built on, even though the arbiter would now allow the agent.
    let err = s.act(&refused_request, None).await.unwrap_err();
    assert_eq!(err.code, ActErrorCode::RevisionMismatch, "{err}");
    assert_eq!(app.state()["clicks"], 1);

    // 5. After looking again, the agent acts, and sees what the human typed.
    let obs = s.observe().await.unwrap();
    let field = offer(&obs, ActionKind::Fill, "text", "Name field");
    assert_eq!(field.value.as_deref(), Some("q"));
    s.act(
        &request(&obs, ActionKind::Perform, "button", "Press Me", None),
        None,
    )
    .await
    .unwrap();
    assert!(
        app.wait_state(Duration::from_secs(5), |v| v["clicks"] == 2),
        "{:?}",
        app.state()
    );

    // The audit trail has all of it.
    let entries: Vec<_> = s.audit().entries().collect();
    let refused = entries
        .iter()
        .filter(|e| e.code.as_deref() == Some("safety_gate"))
        .count();
    assert!(refused >= 2, "{entries:#?}");
    assert_eq!(
        entries
            .iter()
            .filter(|e| e.outcome == atspi_perception::Outcome::Performed)
            .count(),
        3, // the first click, the focus, and the click after resuming
        "{entries:#?}"
    );
    let log = c.audit();
    let denied = log
        .events
        .iter()
        .filter(|e| matches!(e.outcome, computer_takeover::Outcome::Denied(_)))
        .count();
    assert!(
        denied >= 3,
        "the arbiter's own log must hold the refusals, got {denied}"
    );
    computer_takeover::verify_chain(&log.context, &log.events).unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn without_a_gate_a_session_ignores_the_takeover_which_is_why_the_embedder_must_attach_one() {
    require_stack!();
    let stack = Stack::new();
    let c = stack.computer("acme");
    let app = stack.start_app(&c, "ungated", 0);
    let mut s = session_for(&c, "ungated").await; // no gate
    let obs = observe_until(&mut s, Duration::from_secs(20), "Volume").await;
    let ctl = control(&c);
    c.takeover(&ctl, "human").unwrap();
    s.act(
        &request(&obs, ActionKind::Perform, "button", "Press Me", None),
        None,
    )
    .await
    .unwrap();
    assert!(app.wait_state(Duration::from_secs(5), |v| v["clicks"] == 1));
}
