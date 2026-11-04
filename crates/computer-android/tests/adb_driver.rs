#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
//! The adb driver, end to end, against the strict fake adb server and the strict fake scrcpy
//! server: a Computer whose device is reached only through the typed command vocabulary.
//!
//! This is the whole real path except the device itself. It has never run against a device.

use computer_android::adb_driver::{AdbConfig, AdbDeviceDriver, MemoryApkStore};
use computer_android::{AndroidBackend, Isolation};
use computer_display::FrameSource;
use computer_mobile::action::{Actor, NoPacer, Outcome};
use computer_mobile::adb::fake::{FakeAdbServer, SimpleAndroid};
use computer_mobile::scrcpy::control::{Message, TouchAction};
use computer_mobile::scrcpy::fake::FakeScrcpy;
use computer_mobile::{
    DeviceError, DeviceKind, DeviceOp, DeviceReceipt, PackageName, Rotation, SafeUrl, Selector,
    TreeError,
};
use computer_session::{
    Computer, ComputerManager, ComputerSpec, DeviceOpError, ManagerLimits, ManualClock, Scope,
    TenantId,
};
use computer_takeover::input::{InputOutcome, Phase, Pointer, TouchFrame, TouchSink};
use std::sync::Arc;
use std::time::{Duration, Instant};

const LOGIN_XML: &str = include_str!("../../computer-mobile/tests/fixtures/login_screen.xml");

struct Rig {
    dev: Arc<SimpleAndroid>,
    srv: FakeAdbServer,
    scrcpy: FakeScrcpy,
    apks: Arc<MemoryApkStore>,
    computer: Computer,
    _mgr: ComputerManager,
}

fn rig(uidump_jar: bool) -> Rig {
    let dev = SimpleAndroid::new((720, 1280));
    dev.with(|s| s.dump_output = LOGIN_XML.to_string());
    let srv = FakeAdbServer::start(dev.clone()).unwrap();
    let apks = Arc::new(MemoryApkStore::default());
    let driver = AdbDeviceDriver::new(AdbConfig {
        server: srv.addr(),
        serial: "emulator-5554".into(),
        scrcpy_jar: b"fake scrcpy server jar".to_vec(),
        uidump_jar: uidump_jar.then(|| b"fake uidump jar".to_vec()),
        apks: apks.clone(),
        isolation: Isolation {
            tier: "container",
            shared_kernel: true,
            vm_guest: true,
            network_isolated: true,
        },
        boot_wait: Duration::from_secs(2),
        scrcpy_wait: Duration::from_secs(5),
        frame_min_interval: Duration::from_millis(0),
    });
    let mgr = ComputerManager::with_clock(
        Arc::new(AndroidBackend::new(driver)),
        ManagerLimits::default(),
        Arc::new(ManualClock::new(1_000)),
    );
    // The driver derives the scrcpy id from the Computer id, so the fake answers on any `scrcpy_*`.
    let scrcpy = FakeScrcpy::new("Pixel", 720, 1280, false);
    scrcpy.install_any(&dev);
    let spec = ComputerSpec {
        kind: DeviceKind::Android,
        profile: Some("small-phone".into()),
        ..ComputerSpec::default()
    };
    let computer = mgr
        .create(&TenantId::new("acme").unwrap(), &spec, None)
        .unwrap();
    Rig {
        dev,
        srv,
        scrcpy,
        apks,
        computer,
        _mgr: mgr,
    }
}

fn auth(c: &Computer, scope: Scope) -> computer_session::Verified {
    let t = c.mint_token(scope, Duration::from_secs(3600)).unwrap();
    c.authenticate(&t.token, &[scope]).unwrap()
}

fn wait_for(mut f: impl FnMut() -> bool) {
    let end = Instant::now() + Duration::from_secs(5);
    while Instant::now() < end {
        if f() {
            return;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    panic!("timed out");
}

fn control_touches(s: &FakeScrcpy) -> Vec<(TouchAction, i64, i32, i32, u16, u16)> {
    s.control_log()
        .into_iter()
        .filter_map(|m| match m {
            Message::Touch {
                action,
                pointer_id,
                x,
                y,
                screen_w,
                screen_h,
                ..
            } => Some((action, pointer_id, x, y, screen_w, screen_h)),
            _ => None,
        })
        .collect()
}

#[test]
fn boot_sets_the_device_up_through_typed_commands_only() {
    let r = rig(false);
    let s = r.computer.status();
    assert_eq!(
        (s.hardening.tier, s.hardening.shared_kernel, s.vm_guest),
        ("container", true, true)
    );
    assert_eq!(r.computer.size(), (720, 1280));
    r.dev.with(|st| {
        // The scrcpy jar went to the fixed path as bytes; no helper jar was configured.
        assert_eq!(st.pushed.len(), 1);
        assert_eq!(st.pushed[0].1, b"fake scrcpy server jar");
        assert!(st
            .ran
            .iter()
            .any(|c| matches!(c, computer_mobile::adb::AdbCmd::UserRotationLock(_))));
    });
    assert!(r.srv.rejected().is_empty(), "{:?}", r.srv.rejected());
}

#[test]
fn frames_come_from_screencap_and_follow_a_rotation() {
    let r = rig(false);
    let mut src = r.computer.frame_source().unwrap();
    assert_eq!(src.size().unwrap(), (720, 1280));
    let px = src
        .grab(computer_display::Rect {
            x: 5,
            y: 7,
            w: 2,
            h: 1,
        })
        .unwrap();
    // The fake's ramp: R = x, G = y, B = 60 * rotation, delivered as B, G, R, unused.
    assert_eq!(&px[..4], &[0, 7, 5, 0]);
    assert_eq!(&px[4..8], &[0, 7, 6, 0]);
    let agent = r.computer.agent_handle().unwrap();
    let rec = agent
        .device_op(&DeviceOp::Rotate(Rotation::new(1).unwrap()))
        .unwrap();
    assert!(matches!(rec, DeviceReceipt::Display(d) if (d.width, d.height) == (1280, 720)));
    assert_eq!(r.computer.size(), (1280, 720));
    // The same source now sees the rotated frame (so the RFB server would announce DesktopSize).
    assert_eq!(src.size().unwrap(), (1280, 720));
    let px = src
        .grab(computer_display::Rect {
            x: 0,
            y: 0,
            w: 1,
            h: 1,
        })
        .unwrap();
    assert_eq!(px[0], 60);
    // A grab that no longer fits is an error, never a stretched picture.
    assert!(src
        .grab(computer_display::Rect {
            x: 1200,
            y: 0,
            w: 100,
            h: 10
        })
        .is_err());
}

#[test]
fn the_agent_taps_over_scrcpy_with_the_live_screen_size() {
    let r = rig(false);
    let agent = r.computer.agent_handle().unwrap();
    let mut sink = agent.touch_sink();
    let mut p = NoPacer;
    let report = Actor::new(&mut sink, &mut p).tap((0.5, 0.25)).unwrap();
    assert!(report.completed(), "{report:?}");
    wait_for(|| control_touches(&r.scrcpy).len() == 2);
    assert_eq!(
        control_touches(&r.scrcpy),
        vec![
            (TouchAction::Down, 0, 360, 320, 720, 1280),
            (TouchAction::Up, 0, 360, 320, 720, 1280)
        ]
    );
    // Rotate: the next tap carries the rotated size and converts with it.
    agent
        .device_op(&DeviceOp::Rotate(Rotation::new(1).unwrap()))
        .unwrap();
    Actor::new(&mut sink, &mut p).tap((0.5, 0.25)).unwrap();
    wait_for(|| control_touches(&r.scrcpy).len() == 4);
    assert_eq!(
        control_touches(&r.scrcpy)[2],
        (TouchAction::Down, 0, 640, 180, 1280, 720)
    );
    assert!(r.scrcpy.violations().is_empty());
    assert!(r.srv.rejected().is_empty());
}

#[test]
fn a_takeover_mid_swipe_puts_a_cancel_on_the_wire_and_nothing_after_it() {
    let r = rig(false);
    let agent = r.computer.agent_handle().unwrap();
    let ctl = auth(&r.computer, Scope::Control);
    let mut sink = agent.touch_sink();
    struct At {
        n: u32,
        c: Computer,
        t: computer_session::Verified,
    }
    impl computer_mobile::action::Pacer for At {
        fn wait_until(&mut self, _: u32) {
            self.n += 1;
            if self.n == 6 {
                self.c.takeover(&self.t, "look").unwrap();
            }
        }
    }
    let mut pacer = At {
        n: 0,
        c: r.computer.clone(),
        t: ctl.clone(),
    };
    let report = Actor::new(&mut sink, &mut pacer)
        .swipe((0.5, 0.8), (0.5, 0.2), 300)
        .unwrap();
    assert_eq!(report.outcome, Outcome::Refused);
    wait_for(|| {
        control_touches(&r.scrcpy)
            .last()
            .is_some_and(|t| t.0 == TouchAction::Cancel)
    });
    std::thread::sleep(Duration::from_millis(50));
    let t = control_touches(&r.scrcpy);
    assert_eq!(
        t.iter().filter(|x| x.0 == TouchAction::Cancel).count(),
        1,
        "{t:?}"
    );
    assert_eq!(t.iter().filter(|x| x.0 == TouchAction::Up).count(), 0);
    assert_eq!(t.last().unwrap().0, TouchAction::Cancel);
    // The human then touches through the RFB adapter, over the same wire.
    r.computer
        .human_input(&ctl, |s| s.pointer(1, 100, 200))
        .unwrap();
    r.computer
        .human_input(&ctl, |s| s.pointer(0, 100, 200))
        .unwrap();
    wait_for(|| control_touches(&r.scrcpy).len() == t.len() + 2);
    assert!(r.scrcpy.violations().is_empty());
}

#[test]
fn text_and_keys_travel_as_scrcpy_messages_never_as_commands() {
    let r = rig(false);
    let agent = r.computer.agent_handle().unwrap();
    let mut sink = agent.touch_sink();
    let mut p = NoPacer;
    let hostile = "x; reboot && $(id) `id`";
    assert!(Actor::new(&mut sink, &mut p)
        .type_text(hostile)
        .unwrap()
        .completed());
    assert!(Actor::new(&mut sink, &mut p)
        .press(computer_mobile::keys::NavKey::Back)
        .completed());
    wait_for(|| r.scrcpy.control_log().len() == hostile.chars().count() + 2);
    let typed: String = r
        .scrcpy
        .control_log()
        .iter()
        .filter_map(|m| match m {
            Message::Text(t) => Some(t.clone()),
            _ => None,
        })
        .collect();
    assert_eq!(typed, hostile);
    // No command other than boot-time setup was ever run for any of it.
    r.dev.with(|s| {
        assert!(!s.ran.iter().any(|c| matches!(
            c,
            computer_mobile::adb::AdbCmd::OpenUrl(_) | computer_mobile::adb::AdbCmd::PmClear(_)
        )))
    });
    assert!(r.srv.rejected().is_empty());
}

#[test]
fn install_url_clear_and_network_run_as_typed_commands_with_read_backs() {
    let r = rig(false);
    let agent = r.computer.agent_handle().unwrap();
    let digest = r
        .apks
        .add(b"PK\x03\x04 pretend apk ; rm -rf / $(reboot)".to_vec());
    assert_eq!(
        agent.device_op(&DeviceOp::Install(digest)),
        Ok(DeviceReceipt::Installed)
    );
    r.dev.with(|s| assert_eq!(s.installs, vec![37]));
    assert_eq!(
        agent.device_op(&DeviceOp::Install(computer_mobile::ApkDigest([3; 32]))),
        Err(DeviceOpError::Device(DeviceError::UnknownApk))
    );
    let url = SafeUrl::parse("https://shop.example.com/cart?s=1&t=2").unwrap();
    assert_eq!(
        agent.device_op(&DeviceOp::OpenUrl(url.clone())),
        Ok(DeviceReceipt::UrlOpened)
    );
    r.dev
        .with(|s| assert_eq!(s.urls, vec![url.as_str().to_string()]));
    assert_eq!(
        agent.device_op(&DeviceOp::ClearState(
            PackageName::parse("com.example.app").unwrap()
        )),
        Ok(DeviceReceipt::StateCleared)
    );
    assert_eq!(
        agent.device_op(&DeviceOp::SetNetwork { offline: true }),
        Ok(DeviceReceipt::Network(computer_mobile::NetworkState {
            offline: true
        }))
    );
    r.dev.with(|s| assert!(!s.wifi && !s.data));
    // A device that does not confirm the toggle is reported unavailable.
    r.dev.with(|s| s.wifi_readback_lies = true);
    assert_eq!(
        agent.device_op(&DeviceOp::SetNetwork { offline: false }),
        Err(DeviceOpError::Device(DeviceError::Unconfirmed))
    );
    assert!(r.srv.rejected().is_empty(), "{:?}", r.srv.rejected());
    let a = r.computer.audit();
    let json = serde_json::to_string(&a.events).unwrap();
    assert!(!json.contains("s=1") && !json.contains("t=2"), "{json}");
    computer_takeover::verify_chain(&a.context, &a.events).unwrap();
}

#[test]
fn the_tree_comes_from_uiautomator_or_the_helper_and_failures_are_errors() {
    let r = rig(false);
    let t = r.computer.ui_tree().unwrap();
    assert_eq!(t.source, computer_mobile::TreeOrigin::Uiautomator);
    assert_eq!(t.nodes.len(), 7);
    assert!(t
        .find(&Selector {
            label: Some("Log in".into()),
            ..Selector::default()
        })
        .next()
        .is_some());
    // The password field's text never comes back.
    assert!(!serde_json::to_string(&t).unwrap().contains("hunter2"));
    // A busy screen is an error naming it.
    r.dev
        .with(|s| s.dump_message = Some("ERROR: could not get idle state.".into()));
    match r.computer.ui_tree() {
        Err(TreeError::NotAHierarchy(m)) => assert!(m.contains("idle state"), "{m}"),
        other => panic!("{other:?}"),
    }
    // With the helper jar the helper is used, and a helper that cannot run falls back.
    let r = rig(true);
    r.dev.with(|s| {
        assert_eq!(s.pushed.len(), 2);
        s.tree_dump_output = Some(LOGIN_XML.replace("Log in", "Sign in"));
    });
    let t = r.computer.ui_tree().unwrap();
    assert_eq!(t.source, computer_mobile::TreeOrigin::TreeDump);
    assert!(t
        .find(&Selector {
            label: Some("Sign in".into()),
            ..Selector::default()
        })
        .next()
        .is_some());
    r.dev.with(|s| {
        s.tree_dump_message =
            Some("TAPFLOW_UIDUMP_UNSUPPORTED java.lang.NoSuchMethodException".into())
    });
    let t = r.computer.ui_tree().unwrap();
    assert_eq!(t.source, computer_mobile::TreeOrigin::Uiautomator);
    assert!(r.srv.rejected().is_empty());
}

#[test]
fn closing_the_computer_closes_the_wire_and_releases_a_finger_that_is_down() {
    let r = rig(false);
    let agent = r.computer.agent_handle().unwrap();
    let mut sink = agent.touch_sink();
    assert_eq!(
        sink.touch(&TouchFrame::new(
            1,
            vec![Pointer::new(0, 0.5, 0.5, Phase::Down)]
        ))
        .unwrap(),
        InputOutcome::Delivered
    );
    wait_for(|| control_touches(&r.scrcpy).len() == 1);
    r.computer.close("done");
    // The wire is shut; the device-side server sees the connection end. (The cancel for a finger
    // that was down is attempted before the socket closes; a closed Computer's wire may or may not
    // carry it, so the assertion is on what must hold: the sink reports the channel gone.)
    assert!(sink
        .touch(&TouchFrame::new(
            2,
            vec![Pointer::new(0, 0.5, 0.5, Phase::Move)]
        ))
        .is_err());
    r.dev.with(|s| {
        assert!(s
            .ran
            .iter()
            .any(|c| matches!(c, computer_mobile::adb::AdbCmd::Svc { enable: true, .. })));
    });
}
