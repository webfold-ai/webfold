#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
//! A mobile Computer end to end over the simulated phone: the same arbitration, fencing and audit
//! as the desktop, with fingers.

mod common;

use common::*;
use computer_android::fake::{rotation, DeviceEvent, FakeConfig, Readback};
use computer_mobile::action::{Actor, NoPacer, Outcome as ActOutcome, Pacer};
use computer_mobile::{
    ApkDigest, DeviceError, DeviceKind, DeviceOp, DeviceReceipt, PackageName, Role, SafeUrl,
    Selector, TreeError,
};
use computer_session::{ComputerError, DeviceOpError, InputError, Scope, TouchError, WorkloadSpec};
use computer_takeover::input::{InputOutcome, Phase, Pointer, TouchFrame, TouchSink};
use computer_takeover::{verify_chain, Op, Outcome, Refusal, State};
use std::sync::atomic::Ordering;

fn down(x: f32, y: f32) -> TouchFrame {
    TouchFrame::new(1, vec![Pointer::new(0, x, y, Phase::Down)])
}
fn mv(x: f32, y: f32) -> TouchFrame {
    TouchFrame::new(2, vec![Pointer::new(0, x, y, Phase::Move)])
}
fn up(x: f32, y: f32) -> TouchFrame {
    TouchFrame::new(3, vec![Pointer::new(0, x, y, Phase::Up)])
}

#[test]
fn a_mobile_computer_reports_what_it_is() {
    let r = rig();
    let s = r.computer.status();
    assert_eq!(s.kind, DeviceKind::Android);
    assert_eq!(s.profile.as_deref(), Some("pixel-6"));
    assert_eq!(s.hardening.tier, "fake-device");
    assert!(s.workloads.is_empty());
    assert_eq!(r.computer.size(), (216, 480));
    assert!(r.computer.x11_addr().is_none());
    // No program can be started, and an unfenced pointer sink does not exist.
    assert!(r
        .computer
        .exec(&WorkloadSpec::new("/bin/sh", &["-c", "id"]))
        .is_err());
}

#[test]
fn a_desktop_spec_is_refused_by_the_android_backend_and_a_mobile_spec_needs_a_known_profile() {
    let r = rig();
    let t = computer_session::TenantId::new("acme").unwrap();
    let mut s = spec();
    s.kind = DeviceKind::Desktop;
    s.profile = None;
    assert!(r.mgr.create(&t, &s, None).is_err());
    let mut s = spec();
    s.profile = Some("pixel-99".into());
    assert!(r.mgr.create(&t, &s, None).is_err());
    let mut s = spec();
    s.profile = None;
    assert!(r.mgr.create(&t, &s, None).is_err());
    let mut s = spec();
    s.kind = DeviceKind::Ios;
    assert!(r.mgr.create(&t, &s, None).is_err());
}

#[test]
fn the_agent_taps_a_button_found_in_the_tree() {
    let r = rig();
    let agent = r.computer.agent_handle().unwrap();
    let tree = r.computer.ui_tree().unwrap();
    let sel = Selector {
        label: Some("Log in".into()),
        role: Some(Role::Button),
        ..Selector::default()
    };
    let node = tree.find(&sel).next().unwrap().clone();
    assert!(node.enabled && node.clickable);
    let mut sink = agent.touch_sink();
    let mut pacer = NoPacer;
    let report = Actor::new(&mut sink, &mut pacer).tap_node(&node).unwrap();
    assert!(report.completed(), "{report:?}");
    assert_eq!(r.device.clicks(), vec!["com.example.app:id/login"]);
    assert!(r.device.signed_in());
    assert!(r.device.violations().is_empty());
    // The tree follows the screen.
    let after = r.computer.ui_tree().unwrap();
    assert!(after
        .find(&Selector {
            label: Some("Signed in".into()),
            ..Selector::default()
        })
        .next()
        .is_some());
    // The framebuffer follows it too: the signed-in page is green, the login page blue.
    assert_eq!(r.device.pixel(2, 2), (0x20, 0x50, 0x30));
}

#[test]
fn a_takeover_in_the_middle_of_a_swipe_cancels_it_on_the_device() {
    let r = rig();
    let agent = r.computer.agent_handle().unwrap();
    let ctl = auth(&r.computer, Scope::Control);
    let mut sink = agent.touch_sink();
    // The human takes over while the agent's swipe is in flight (after the 6th frame).
    struct TakeoverAt {
        n: u32,
        at: u32,
        computer: computer_session::Computer,
        ctl: computer_session::Verified,
    }
    impl Pacer for TakeoverAt {
        fn wait_until(&mut self, _at: u32) {
            self.n += 1;
            if self.n == self.at {
                self.computer.takeover(&self.ctl, "look").unwrap();
            }
        }
    }
    let mut pacer = TakeoverAt {
        n: 0,
        at: 7,
        computer: r.computer.clone(),
        ctl: ctl.clone(),
    };
    let report = Actor::new(&mut sink, &mut pacer)
        .swipe((0.5, 0.8), (0.5, 0.2), 300)
        .unwrap();
    assert_eq!(report.outcome, ActOutcome::Refused, "{report:?}");
    assert_eq!(report.frames_delivered, 6);

    // The device saw the finger go down, move five times, and then CANCEL: never an Up, never a
    // frame from the rest of the swipe, and nothing is left down.
    let t = touches(&r.device);
    assert_eq!(t.first(), Some(&(Phase::Down, 0)));
    assert_eq!(t.last(), Some(&(Phase::Cancel, 0)));
    assert_eq!(t.iter().filter(|(p, _)| *p == Phase::Up).count(), 0);
    assert_eq!(t.len(), 7, "{t:?}");
    assert!(r.device.down_ids().is_empty());
    assert!(r.device.violations().is_empty());
    // The cancel came as soon as the grant ended, not at the agent's next frame.
    assert!(r.computer.status().state == State::HumanControl);
}

#[test]
fn a_takeover_with_no_further_agent_frames_still_releases_the_finger() {
    // The agent goes quiet mid-gesture (a slow model call); the takeover alone must release it.
    let r = rig();
    let agent = r.computer.agent_handle().unwrap();
    let ctl = auth(&r.computer, Scope::Control);
    let mut sink = agent.touch_sink();
    assert_eq!(
        sink.touch(&down(0.5, 0.5)).unwrap(),
        InputOutcome::Delivered
    );
    assert_eq!(r.device.down_ids(), vec![0]);
    r.computer.takeover(&ctl, "").unwrap();
    assert!(
        r.device.down_ids().is_empty(),
        "stuck finger after a takeover"
    );
    assert_eq!(touches(&r.device).last(), Some(&(Phase::Cancel, 0)));
    // The agent's late Move is refused, and nothing reaches the device.
    let n = r.device.events().len();
    assert!(sink.touch(&mv(0.6, 0.6)).is_err());
    assert_eq!(r.device.events().len(), n);
}

#[test]
fn every_way_a_holder_can_lose_control_releases_their_finger() {
    for how in [
        "handback",
        "revoke_token",
        "force_revoke",
        "suspend",
        "close",
        "expiry",
    ] {
        let r = rig();
        let ctl = auth(&r.computer, Scope::Control);
        let ops = auth(&r.computer, Scope::Operator);
        r.computer.takeover(&ctl, "").unwrap();
        assert_eq!(
            r.computer.human_touch(&ctl, &down(0.5, 0.5)).unwrap(),
            InputOutcome::Delivered
        );
        assert_eq!(r.device.down_ids(), vec![0], "{how}");
        match how {
            "handback" => r.computer.handback(&ctl).unwrap(),
            "revoke_token" => {
                r.computer.revoke_token_as(&ops, &ctl.id).unwrap();
            }
            "force_revoke" => r.computer.force_revoke(&ops, "no").unwrap(),
            "suspend" => r.computer.suspend(&ops, "freeze").unwrap(),
            "close" => r.computer.close("bye"),
            "expiry" => {
                // Past the takeover idle timeout: the arbiter hands control back by itself.
                r.clock.advance(6 * 60 * 1000);
                r.computer.tick();
            }
            _ => unreachable!(),
        }
        assert!(r.device.down_ids().is_empty(), "stuck finger after {how}");
        assert_eq!(
            touches(&r.device).last(),
            Some(&(Phase::Cancel, 0)),
            "{how}"
        );
        assert!(
            r.device.violations().is_empty(),
            "{how}: {:?}",
            r.device.violations()
        );
    }
}

#[test]
fn a_view_token_never_injects_touch_or_keys_and_every_drop_is_audited() {
    let r = rig();
    let ctl = auth(&r.computer, Scope::Control);
    let view = auth(&r.computer, Scope::View);
    r.computer.takeover(&ctl, "").unwrap();
    let before = r.device.events().len();
    assert_eq!(
        r.computer.human_touch(&view, &down(0.5, 0.5)),
        Err(TouchError::ViewOnly)
    );
    assert_eq!(
        r.computer.human_input(&view, |s| s.key(true, 0x61)),
        Err(InputError::ViewOnly)
    );
    assert_eq!(
        r.computer.human_input(&view, |s| s.pointer(1, 10, 10)),
        Err(InputError::ViewOnly)
    );
    assert_eq!(
        r.computer
            .human_device_op(&view, &DeviceOp::Rotate(rotation(1))),
        Err(DeviceOpError::ViewOnly)
    );
    assert_eq!(
        r.device.events().len(),
        before,
        "a view token reached the device"
    );
    let a = r.computer.audit();
    assert!(a
        .events
        .iter()
        .any(|e| e.outcome == Outcome::Denied("view_only".into())));
    verify_chain(&a.context, &a.events).unwrap();
}

#[test]
fn the_rfb_pointer_and_keys_of_the_human_drive_the_device_through_the_same_fence() {
    let r = rig();
    let ctl = auth(&r.computer, Scope::Control);
    // Not holding: refused, nothing on the device.
    assert_eq!(
        r.computer.human_input(&ctl, |s| s.pointer(1, 10, 10)),
        Err(InputError::Refused(Refusal::AgentHolds))
    );
    r.computer.takeover(&ctl, "").unwrap();
    // A click on the email field (216x480; the field is at 5%..95% x, 16%..22% y), then type.
    let (x, y) = (100u16, 85u16);
    r.computer
        .human_input(&ctl, |s| s.pointer(0, x, y))
        .unwrap(); // hover: nothing
    assert!(touches(&r.device).is_empty());
    r.computer
        .human_input(&ctl, |s| s.pointer(1, x, y))
        .unwrap(); // down
    r.computer
        .human_input(&ctl, |s| s.pointer(1, x + 1, y))
        .unwrap(); // move
    r.computer
        .human_input(&ctl, |s| s.pointer(0, x + 1, y))
        .unwrap(); // up
    assert_eq!(
        touches(&r.device),
        vec![(Phase::Down, 0), (Phase::Move, 0), (Phase::Up, 0)]
    );
    assert_eq!(r.device.clicks(), vec!["com.example.app:id/email"]);
    for ch in "hi; reboot".chars() {
        r.computer
            .human_input(&ctl, |s| s.key(true, ch as u32))
            .unwrap();
        r.computer
            .human_input(&ctl, |s| s.key(false, ch as u32))
            .unwrap();
    }
    assert_eq!(r.device.typed(), "hi; reboot");
    // Navigation keys: Escape is Back, the XF86 keysyms are home and recents.
    r.computer
        .human_input(&ctl, |s| s.key(true, 0xFF1B))
        .unwrap();
    r.computer
        .human_input(&ctl, |s| s.key(false, 0xFF1B))
        .unwrap();
    let keys: Vec<_> = r
        .device
        .events()
        .into_iter()
        .filter_map(|e| match e {
            DeviceEvent::Key { code, down } => Some((code, down)),
            _ => None,
        })
        .collect();
    assert_eq!(keys, vec![(4, true), (4, false)]);
    // A held nav key is released when control ends.
    r.computer
        .human_input(&ctl, |s| s.key(true, 0x1008_FF18))
        .unwrap();
    assert_eq!(r.device.held_keys(), vec![3]);
    r.computer.handback(&ctl).unwrap();
    assert!(r.device.held_keys().is_empty());
    assert!(r.device.violations().is_empty());
}

#[test]
fn two_fingers_pinch_through_the_gate() {
    let r = rig();
    let ctl = auth(&r.computer, Scope::Control);
    r.computer.takeover(&ctl, "").unwrap();
    let two = |phase| {
        TouchFrame::new(
            1,
            vec![
                Pointer::new(0, 0.4, 0.5, phase),
                Pointer::new(1, 0.6, 0.5, phase),
            ],
        )
    };
    assert_eq!(
        r.computer.human_touch(&ctl, &two(Phase::Down)).unwrap(),
        InputOutcome::Delivered
    );
    assert_eq!(r.device.down_ids(), vec![0, 1]);
    // A takeover by nobody else is possible now; hand back and both fingers lift.
    r.computer.handback(&ctl).unwrap();
    assert!(r.device.down_ids().is_empty());
    let t = touches(&r.device);
    assert_eq!(t.iter().filter(|(p, _)| *p == Phase::Cancel).count(), 2);
}

#[test]
fn rotation_is_gated_audited_and_converts_touch_with_the_new_display() {
    let r = rig();
    let ctl = auth(&r.computer, Scope::Control);
    let agent = r.computer.agent_handle().unwrap();
    // The agent rotates the display; landscape is 480x216.
    let rec = agent.device_op(&DeviceOp::Rotate(rotation(1))).unwrap();
    assert!(matches!(rec, DeviceReceipt::Display(d) if (d.width, d.height) == (480, 216)));
    assert_eq!(r.computer.size(), (480, 216));
    let mut sink = agent.touch_sink();
    let mut p = NoPacer;
    // A tap at the exact middle lands in the middle of the *rotated* display.
    Actor::new(&mut sink, &mut p).tap((0.5, 0.5)).unwrap();
    let last = r.device.events().into_iter().find_map(|e| match e {
        DeviceEvent::Touch {
            phase: Phase::Down,
            x,
            y,
            display,
            ..
        } => Some((x, y, display)),
        _ => None,
    });
    assert_eq!(last, Some((240, 108, (480, 216))));
    assert!(r.device.violations().is_empty());

    // A rotation with a finger down cancels the finger first (coordinates change meaning).
    sink.touch(&down(0.5, 0.5)).unwrap();
    agent.device_op(&DeviceOp::Rotate(rotation(0))).unwrap();
    assert!(r.device.down_ids().is_empty());
    assert_eq!(r.computer.size(), (216, 480));

    // While a human holds, the agent may not rotate; the human may.
    r.computer.takeover(&ctl, "").unwrap();
    assert_eq!(
        agent.device_op(&DeviceOp::Rotate(rotation(2))),
        Err(DeviceOpError::Refused(Refusal::HumanHolds))
    );
    r.computer
        .human_device_op(&ctl, &DeviceOp::Rotate(rotation(3)))
        .unwrap();

    let a = r.computer.audit();
    verify_chain(&a.context, &a.events).unwrap();
    let rotated: Vec<_> = a
        .events
        .iter()
        .filter(|e| e.op == Op::DeviceRotated)
        .collect();
    assert_eq!(rotated.len(), 3);
    assert_eq!(rotated[0].actor, "agent");
    assert_eq!(rotated[0].detail, "rotation=1");
    assert!(rotated[2].actor.starts_with("human:"));
    // The refused rotation left no device event.
    assert!(!a
        .events
        .iter()
        .any(|e| e.op == Op::DeviceRotated && e.detail == "rotation=2"));
}

#[test]
fn install_url_clear_and_network_are_audited_without_secrets() {
    let r = rig();
    let digest = ApkDigest([9; 32]);
    r.driver.add_apk(digest);
    // The driver copied its store at boot: boot another device that knows the APK.
    let r = {
        let r2 = rig();
        r2.driver.add_apk(digest);
        drop(r);
        let t = computer_session::TenantId::new("acme").unwrap();
        let c = r2.mgr.create(&t, &spec(), None).unwrap();
        let device = r2.driver.last().unwrap();
        Rig {
            computer: c,
            device,
            ..r2
        }
    };
    let agent = r.computer.agent_handle().unwrap();
    assert_eq!(
        agent.device_op(&DeviceOp::Install(digest)),
        Ok(DeviceReceipt::Installed)
    );
    assert_eq!(
        agent.device_op(&DeviceOp::Install(ApkDigest([1; 32]))),
        Err(DeviceOpError::Device(DeviceError::UnknownApk))
    );
    let url =
        SafeUrl::parse("https://shop.example.com/cart?session=SECRET-TOKEN&u=alice#x").unwrap();
    agent.device_op(&DeviceOp::OpenUrl(url)).unwrap();
    agent
        .device_op(&DeviceOp::ClearState(
            PackageName::parse("com.example.app").unwrap(),
        ))
        .unwrap();
    assert_eq!(
        agent.device_op(&DeviceOp::SetNetwork { offline: true }),
        Ok(DeviceReceipt::Network(computer_mobile::NetworkState {
            offline: true
        }))
    );
    assert!(r.device.offline());

    // The device received the whole URL; the audit has scheme and host only.
    assert!(r
        .device
        .events()
        .iter()
        .any(|e| matches!(e, DeviceEvent::UrlOpened(u) if u.contains("SECRET-TOKEN"))));
    let a = r.computer.audit();
    let json = serde_json::to_string(&a.events).unwrap();
    assert!(
        !json.contains("SECRET-TOKEN") && !json.contains("alice"),
        "{json}"
    );
    let by = |op| a.events.iter().filter(|e| e.op == op).collect::<Vec<_>>();
    assert_eq!(by(Op::AppInstalled).len(), 1);
    assert_eq!(
        by(Op::AppInstalled)[0].detail,
        format!("digest={}", digest.to_hex())
    );
    assert_eq!(
        by(Op::UrlOpened)[0].detail,
        "scheme=https host=shop.example.com"
    );
    assert_eq!(by(Op::StateCleared)[0].detail, "package=com.example.app");
    assert_eq!(by(Op::NetworkSet)[0].detail, "offline=true confirmed=true");
    verify_chain(&a.context, &a.events).unwrap();
}

#[test]
fn a_network_toggle_the_device_does_not_confirm_is_unavailable_not_success() {
    for readback in [Readback::Wrong, Readback::Unavailable] {
        let r = rig_with(FakeConfig {
            readback,
            ..FakeConfig::default()
        });
        let agent = r.computer.agent_handle().unwrap();
        assert_eq!(
            agent.device_op(&DeviceOp::SetNetwork { offline: true }),
            Err(DeviceOpError::Device(DeviceError::Unconfirmed)),
            "{readback:?}"
        );
        let a = r.computer.audit();
        let e = a.events.iter().find(|e| e.op == Op::NetworkSet).unwrap();
        assert_eq!(e.detail, "offline=true confirmed=false");
    }
}

#[test]
fn a_device_that_is_not_booted_says_so() {
    let r = rig_with(FakeConfig {
        start_booted: false,
        ..FakeConfig::default()
    });
    let agent = r.computer.agent_handle().unwrap();
    let mut sink = agent.touch_sink();
    assert_eq!(
        sink.touch(&down(0.5, 0.5)).unwrap(),
        InputOutcome::NotBooted
    );
    assert!(r.device.down_ids().is_empty());
    assert_eq!(r.computer.ui_tree(), Err(TreeError::NotBooted));
    assert_eq!(
        agent.device_op(&DeviceOp::Rotate(rotation(1))),
        Err(DeviceOpError::Device(DeviceError::NotBooted))
    );
    r.device.set_booted(true);
    assert_eq!(
        sink.touch(&down(0.5, 0.5)).unwrap(),
        InputOutcome::Delivered
    );
}

#[test]
fn a_dead_device_closes_the_computer_and_reports_channel_down() {
    let r = rig();
    let agent = r.computer.agent_handle().unwrap();
    let mut sink = agent.touch_sink();
    r.device.kill();
    assert_eq!(
        sink.touch(&down(0.5, 0.5)).unwrap(),
        InputOutcome::ChannelDown
    );
    assert!(r.computer.tick());
    assert!(r.computer.is_closed());
    assert!(matches!(
        r.computer.ui_tree(),
        Err(TreeError::Unavailable(_))
    ));
    assert!(matches!(
        r.computer.human_touch(&auth_dead(), &down(0.5, 0.5)),
        Err(TouchError::Closed | TouchError::Token(_))
    ));
}

fn auth_dead() -> computer_session::Verified {
    // A value that never verified anywhere: its id is unknown to the closed Computer.
    computer_session::Verified {
        id: "0000000000000000".into(),
        scope: Scope::Control,
        expires_at_ms: 0,
    }
}

#[test]
fn a_stray_move_or_up_from_a_cancelled_gesture_is_dropped_not_injected() {
    let r = rig();
    let ctl = auth(&r.computer, Scope::Control);
    r.computer.takeover(&ctl, "").unwrap();
    // No Down yet: a Move and an Up inject nothing.
    assert_eq!(
        r.computer.human_touch(&ctl, &mv(0.5, 0.5)).unwrap(),
        InputOutcome::NoGesture
    );
    assert_eq!(
        r.computer.human_touch(&ctl, &up(0.5, 0.5)).unwrap(),
        InputOutcome::NoGesture
    );
    assert!(touches(&r.device).is_empty());
    // Malformed frames are rejected before the device.
    assert!(matches!(
        r.computer.human_touch(
            &ctl,
            &TouchFrame::new(1, vec![Pointer::new(0, 2.0, 0.5, Phase::Down)])
        ),
        Err(TouchError::Sink(
            computer_takeover::input::SinkError::Invalid(_)
        ))
    ));
    assert!(touches(&r.device).is_empty());
}

#[test]
fn the_audit_chain_survives_a_whole_session_and_counts_are_right() {
    let r = rig();
    let agent = r.computer.agent_handle().unwrap();
    let ctl = auth(&r.computer, Scope::Control);
    let mut sink = agent.touch_sink();
    let mut p = NoPacer;
    Actor::new(&mut sink, &mut p).tap((0.5, 0.53)).unwrap();
    r.computer.takeover(&ctl, "mid-task").unwrap();
    r.computer.human_touch(&ctl, &down(0.5, 0.5)).unwrap();
    r.computer.handback(&ctl).unwrap();
    agent.resume().unwrap();
    let report = Actor::new(&mut sink, &mut p).tap((0.5, 0.53)).unwrap();
    assert!(report.completed());
    r.computer.close("done");
    let a = r.computer.audit();
    let head = verify_chain(&a.context, &a.events).unwrap();
    assert_eq!(head, a.head);
    assert!(a.events.iter().any(|e| e.op == Op::RequestTakeover));
    assert!(r.computer.metrics().agent_accepted.load(Ordering::Relaxed) >= 4);
    // Closed is final for the agent too.
    assert!(sink.touch(&down(0.5, 0.5)).is_err());
    assert!(matches!(
        r.computer.agent_handle().map(|_| ()),
        Err(ComputerError::Refused(_)) | Ok(())
    ));
}
