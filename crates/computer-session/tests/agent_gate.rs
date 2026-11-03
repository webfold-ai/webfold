#![cfg(feature = "x11-action-gate")]
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
//! The at-spi2-cua `atspi-perception::x11` face, gated by the takeover arbiter, against a real Xvfb.
//!
//! Run with `cargo test -p computer-session --features x11-action-gate`.

use atspi_perception::actuate::HidRequest;
use atspi_perception::agent::ActionKind;
use atspi_perception::UinputActuator;
use computer_session::*;
use serde_json::json;
use std::sync::Arc;
use std::time::{Duration, Instant};
use atspi_perception::x11::X11Bridge;
use x11rb::connection::Connection;
use x11rb::protocol::xproto::{
    ConnectionExt as _, CreateWindowAux, EventMask, InputFocus, WindowClass,
};
use x11rb::protocol::Event;
use x11rb::COPY_DEPTH_FROM_PARENT;

fn key_request(name: &str) -> HidRequest {
    HidRequest {
        kind: ActionKind::Key,
        data: Some(json!({ "keys": [name] })),
        from: None,
        to: None,
    }
}

/// A window that reports key presses; returns the keycodes seen so far.
struct Listener {
    conn: x11rb::rust_connection::RustConnection,
}

impl Listener {
    fn new(c: &Computer) -> Listener {
        let (conn, sn) = c.x11_addr().unwrap().connect().unwrap();
        let root = conn.setup().roots[sn].root;
        let win = conn.generate_id().unwrap();
        conn.create_window(
            COPY_DEPTH_FROM_PARENT,
            win,
            root,
            0,
            0,
            200,
            200,
            0,
            WindowClass::INPUT_OUTPUT,
            0,
            &CreateWindowAux::new()
                .event_mask(EventMask::KEY_PRESS)
                .override_redirect(1),
        )
        .unwrap();
        conn.map_window(win).unwrap();
        conn.set_input_focus(InputFocus::POINTER_ROOT, win, x11rb::CURRENT_TIME)
            .unwrap();
        conn.flush().unwrap();
        conn.get_input_focus().unwrap().reply().unwrap();
        Listener { conn }
    }

    /// Key presses seen within `wait`.
    fn presses(&self, wait: Duration) -> Vec<u8> {
        let end = Instant::now() + wait;
        let mut out = Vec::new();
        while Instant::now() < end {
            match self.conn.poll_for_event().unwrap() {
                Some(Event::KeyPress(k)) => out.push(k.detail),
                Some(_) => {}
                None => std::thread::sleep(Duration::from_millis(5)),
            }
        }
        out
    }
}

#[test]
fn an_agent_action_is_refused_while_the_human_holds_control_and_works_after_resume() {
    let base = tempfile::tempdir().unwrap();
    let backend = LocalXvfbBackend::new(LocalConfig::new(base.path().join("s"))).unwrap();
    let mgr = ComputerManager::new(Arc::new(backend), ManagerLimits::default());
    let spec = ComputerSpec {
        width: 640,
        height: 480,
        ..ComputerSpec::default()
    };
    let c = mgr
        .create(&TenantId::new("acme").unwrap(), &spec, None)
        .unwrap();
    let listener = Listener::new(&c);

    let agent = c.agent_handle().unwrap();
    let (conn, sn) = c.x11_addr().unwrap().connect().unwrap();
    let mut bridge = X11Bridge::from_connection(conn, sn)
        .unwrap()
        .with_gate(Arc::new(agent.clone()));

    // 1. The agent holds control: the key arrives.
    let how = bridge.act(&key_request("a")).unwrap();
    assert!(how.starts_with("xtest:key-chord"), "{how}");
    assert_eq!(listener.presses(Duration::from_millis(300)), vec![38]);

    // 2. A human takes over: the same agent action is refused and sends nothing.
    let t = c
        .mint_token(Scope::Control, Duration::from_secs(600))
        .unwrap();
    let ctl = c.authenticate(&t.token, &[Scope::Control]).unwrap();
    c.takeover(&ctl, "demo").unwrap();
    let err = bridge.act(&key_request("a")).unwrap_err();
    assert!(err.contains("refused by the takeover arbiter"), "{err}");
    assert!(err.contains("human_holds"), "{err}");
    assert_eq!(
        listener.presses(Duration::from_millis(300)),
        Vec::<u8>::new(),
        "nothing may be sent"
    );

    // 3. The human types through the gateway's path: it arrives.
    c.human_input(&ctl, |s| {
        s.key(true, 0x62)?;
        s.key(false, 0x62)
    })
    .unwrap();
    assert_eq!(listener.presses(Duration::from_millis(300)), vec![56]);

    // 4. Handback alone does not restore the agent: it must re-sync.
    c.handback(&ctl).unwrap();
    let err = bridge.act(&key_request("a")).unwrap_err();
    assert!(err.contains("pending_resync"), "{err}");
    assert_eq!(
        listener.presses(Duration::from_millis(200)),
        Vec::<u8>::new()
    );

    // 5. After resume the agent acts again.
    agent.resume().unwrap();
    bridge.act(&key_request("a")).unwrap();
    assert_eq!(listener.presses(Duration::from_millis(300)), vec![38]);
}

#[test]
fn an_action_issued_with_a_pre_takeover_epoch_is_refused_even_after_handback_and_resume() {
    let base = tempfile::tempdir().unwrap();
    let backend = LocalXvfbBackend::new(LocalConfig::new(base.path().join("s"))).unwrap();
    let mgr = ComputerManager::new(Arc::new(backend), ManagerLimits::default());
    let c = mgr
        .create(
            &TenantId::new("acme").unwrap(),
            &ComputerSpec {
                width: 640,
                height: 480,
                ..ComputerSpec::default()
            },
            None,
        )
        .unwrap();
    let agent = c.agent_handle().unwrap();
    let slow_epoch = agent.epoch();
    let t = c
        .mint_token(Scope::Control, Duration::from_secs(600))
        .unwrap();
    let ctl = c.authenticate(&t.token, &[Scope::Control]).unwrap();
    c.takeover(&ctl, "").unwrap();
    c.handback(&ctl).unwrap();
    agent.resume().unwrap();
    // A slow action that was issued before the takeover finally reaches the arbiter.
    let r = agent.guarded_with(slow_epoch, || "injected");
    assert!(
        matches!(r, Err(computer_takeover::Refusal::StaleEpoch { .. })),
        "{r:?}"
    );
}
