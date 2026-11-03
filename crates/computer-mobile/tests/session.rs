#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
//! A scrcpy session end to end over the typed adb client, the strict fake adb server and the strict
//! fake scrcpy server.

use computer_mobile::adb::fake::{FakeAdbServer, SimpleAndroid};
use computer_mobile::adb::{AdbClient, ClientConfig};
use computer_mobile::{DisplayInfo, Rotation};
use computer_mobile::scrcpy::control::{Message, TouchAction};
use computer_mobile::scrcpy::fake::FakeScrcpy;
use computer_mobile::scrcpy::launch::{Scid, ServerOptions};
use computer_mobile::scrcpy::sink::ScrcpyTouchSink;
use computer_mobile::scrcpy::video::{read_packet, Packet};
use computer_mobile::scrcpy::{control::Message as M, session};
use computer_takeover::input::{InputOutcome, KeyEvent, Phase, Pointer, TouchFrame, TouchSink};
use std::io::Write;
use std::time::{Duration, Instant};

const SERIAL: &str = "emulator-5554";

fn rig(
    video: bool,
) -> (
    std::sync::Arc<SimpleAndroid>,
    FakeAdbServer,
    AdbClient,
    FakeScrcpy,
    ServerOptions,
) {
    let dev = SimpleAndroid::new((1080, 2400));
    let scid = Scid::new(0x0a1b2c3d).unwrap();
    let fake = FakeScrcpy::new("Pixel 6", 1080, 2400, video);
    fake.install(&dev, scid.get());
    let srv = FakeAdbServer::start(dev.clone()).unwrap();
    let client = AdbClient::new(ClientConfig::local(srv.addr()));
    let opts = if video {
        ServerOptions::with_video(scid)
    } else {
        ServerOptions::control_only(scid)
    };
    (dev, srv, client, fake, opts)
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

fn display() -> Option<DisplayInfo> {
    Some(DisplayInfo {
        width: 1080,
        height: 2400,
        rotation: Rotation::default(),
        dpi: 420,
    })
}

#[test]
fn control_only_session_carries_touch_keys_and_text() {
    let (_dev, srv, client, fake, opts) = rig(false);
    let s = session::connect(&client, SERIAL, &opts, Duration::from_secs(5)).unwrap();
    assert_eq!(s.device_name, "Pixel 6");
    assert!(s.video.is_none());
    let mut sink = ScrcpyTouchSink::new(s.control.try_clone().unwrap(), Box::new(display));
    let f = |phase, x, y| TouchFrame::new(1, vec![Pointer::new(0, x, y, phase)]);
    assert_eq!(
        sink.touch(&f(Phase::Down, 0.5, 0.5)).unwrap(),
        InputOutcome::Delivered
    );
    sink.touch(&f(Phase::Move, 0.5, 0.25)).unwrap();
    sink.touch(&f(Phase::Up, 0.5, 0.25)).unwrap();
    sink.key(&KeyEvent::Keycode {
        code: 4,
        down: true,
    })
    .unwrap();
    sink.key(&KeyEvent::Keycode {
        code: 4,
        down: false,
    })
    .unwrap();
    sink.key(&KeyEvent::Text('$')).unwrap();
    wait_for(|| fake.control_log().len() == 6);
    let log = fake.control_log();
    assert!(matches!(
        log[0],
        Message::Touch {
            action: TouchAction::Down,
            x: 540,
            y: 1200,
            screen_w: 1080,
            screen_h: 2400,
            ..
        }
    ));
    assert!(matches!(
        log[1],
        Message::Touch {
            action: TouchAction::Move,
            x: 540,
            y: 600,
            ..
        }
    ));
    assert!(matches!(
        log[2],
        Message::Touch {
            action: TouchAction::Up,
            pressure: 0,
            ..
        }
    ));
    assert_eq!(log[5], Message::Text("$".into()));
    assert!(fake.violations().is_empty());
    assert!(srv.rejected().is_empty(), "{:?}", srv.rejected());
    // The server was started by exactly the pinned command.
    assert!(srv.accepted()[0].starts_with("exec:CLASSPATH=/data/local/tmp/scrcpy-server.jar app_process / com.genymobile.scrcpy.Server 3.3 scid=0a1b2c3d"));
}

#[test]
fn a_cancel_is_sent_as_cancel_when_a_gesture_is_cut() {
    let (_dev, _srv, client, fake, opts) = rig(false);
    let s = session::connect(&client, SERIAL, &opts, Duration::from_secs(5)).unwrap();
    let mut sink = ScrcpyTouchSink::new(s.control.try_clone().unwrap(), Box::new(display));
    sink.touch(&TouchFrame::new(
        1,
        vec![Pointer::new(1, 0.2, 0.3, Phase::Down)],
    ))
    .unwrap();
    sink.release_all();
    wait_for(|| fake.control_log().len() == 2);
    assert!(matches!(
        fake.control_log()[1],
        Message::Touch {
            action: TouchAction::Cancel,
            pointer_id: 1,
            x: 216,
            y: 720,
            ..
        }
    ));
}

#[test]
fn video_session_demuxes_packets_and_answers_a_reset_with_a_key_frame() {
    let (_dev, srv, client, fake, opts) = rig(true);
    let mut s = session::connect(&client, SERIAL, &opts, Duration::from_secs(5)).unwrap();
    let (video, info) = s.video.as_mut().unwrap();
    assert_eq!(
        (info.width, info.height, info.device_name.as_str()),
        (1080, 2400, "Pixel 6")
    );
    let first = read_packet(video).unwrap();
    assert!(first.config && !first.key);
    let second = read_packet(video).unwrap();
    assert!(second.key && !second.config);
    // A delta frame pushed by the device.
    assert!(fake.push_packet(&Packet {
        pts_us: 33_000,
        config: false,
        key: false,
        data: vec![9; 33]
    }));
    let delta = read_packet(video).unwrap();
    assert_eq!(
        (delta.pts_us, delta.key, delta.data.len()),
        (33_000, false, 33)
    );
    // Reset: config + key arrive again.
    s.control
        .write_all(&M::ResetVideo.encode().unwrap())
        .unwrap();
    let (video, _) = s.video.as_mut().unwrap();
    assert!(read_packet(video).unwrap().config);
    assert!(read_packet(video).unwrap().key);
    assert_eq!(fake.resets_answered(), 1);
    assert!(fake.violations().is_empty());
    assert!(srv.rejected().is_empty());
}

#[test]
fn an_unknown_control_message_is_a_violation_not_ignored() {
    let (_dev, _srv, client, fake, opts) = rig(false);
    let mut s = session::connect(&client, SERIAL, &opts, Duration::from_secs(5)).unwrap();
    s.control.write_all(&[99]).unwrap();
    wait_for(|| !fake.violations().is_empty());
}

#[test]
fn no_server_means_not_up() {
    let dev = SimpleAndroid::new((1080, 2400));
    let srv = FakeAdbServer::start(dev).unwrap();
    let client = AdbClient::new(ClientConfig::local(srv.addr()));
    let opts = ServerOptions::control_only(Scid::new(5).unwrap());
    let r = session::connect(&client, SERIAL, &opts, Duration::from_millis(300));
    assert!(
        matches!(r, Err(session::SessionError::NotUp)),
        "{:?}",
        r.err()
    );
}
