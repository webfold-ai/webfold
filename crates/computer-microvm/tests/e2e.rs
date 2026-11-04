#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
//! The micro-VM backend end to end against the fake VMM: the real guest agent, a real Xvfb, a real
//! X client, the real RFB server and the real session/arbiter code. No guest kernel is involved;
//! see `tests/real_vmm.rs` for the gated test that boots one.

mod support;

use computer_display::client::RfbClient;
use computer_display::{serve, FrameSource, Rect, RfbConfig};
use computer_session::Scope;
use std::time::Duration;
use support::*;

fn wait_ready(r: &Rig) {
    let ready = r.guest_dir().join("home/ready");
    wait_for("the probe window", || ready.exists());
}

fn pixel(f: &mut Box<dyn FrameSource>, x: u16, y: u16) -> [u8; 3] {
    let d = f.grab(Rect { x, y, w: 1, h: 1 }).unwrap();
    [d[0], d[1], d[2]]
}

fn events(r: &Rig) -> String {
    std::fs::read_to_string(r.guest_dir().join("home/events.log")).unwrap_or_default()
}

#[test]
fn a_computer_boots_and_serves_pixels_from_inside_the_guest() {
    let r = Rig::new();
    let c = r.mgr.create(&tenant(), &spec(), Some(&probe())).unwrap();
    wait_ready(&r);
    let st = c.status();
    assert_eq!(st.size, (640, 480));
    assert_eq!(st.hardening.tier, "microvm-unjailed");
    assert!(
        !st.hardening.shared_kernel && st.hardening.network_isolated && st.hardening.pid_isolated
    );
    assert_eq!(st.workloads.len(), 1);
    assert!(st.workloads[0].running);
    let mut f = c.frame_source().unwrap();
    assert_eq!(f.size().unwrap(), (640, 480));
    assert_eq!(
        pixel(&mut f, 10, 10),
        [0x99, 0x66, 0x33],
        "the probe's window colour, B G R"
    );
    assert_eq!(pixel(&mut f, 400, 300), [0, 0, 0], "the bare root window");
    // A whole-screen grab is split into bands and reassembled.
    assert_eq!(f.grab(Rect::full(640, 480)).unwrap().len(), 640 * 480 * 4);
    c.close("test");
}

#[test]
fn takeover_input_reaches_the_x_client_in_the_guest_and_handback_silences_it() {
    let r = Rig::new();
    let c = r.mgr.create(&tenant(), &spec(), Some(&probe())).unwrap();
    wait_ready(&r);
    let tok = c
        .mint_token(Scope::Control, Duration::from_secs(60))
        .unwrap();
    let v = c.authenticate(&tok.token, &[Scope::Control]).unwrap();
    c.takeover(&v, "test").unwrap();
    assert_eq!(format!("{:?}", c.status().state), "HumanControl");
    c.human_input(&v, |s| s.key(true, 0x61)).unwrap();
    c.human_input(&v, |s| s.key(false, 0x61)).unwrap();
    c.human_input(&v, |s| s.pointer(1, 20, 30)).unwrap();
    wait_for("the key in the guest", || {
        events(&r).contains("key down") && events(&r).contains("0x61")
    });
    wait_for("the click in the guest", || {
        events(&r).contains("button down 1 20 30")
    });
    // The probe repainted on the key: the host sees the guest's new pixels.
    let mut f = c.frame_source().unwrap();
    wait_for("the repaint", || {
        pixel(&mut f, 10, 10) == [0x66, 0x33, 0x99]
    });
    c.handback(&v).unwrap();
    // The button the human still held is released in the guest by the handback (no stuck input).
    wait_for("the release of the held button in the guest", || {
        events(&r).contains("button up 1 20 30")
    });
    let before = events(&r);
    assert!(c.human_input(&v, |s| s.key(true, 0x62)).is_err());
    std::thread::sleep(Duration::from_millis(200));
    assert_eq!(
        events(&r),
        before,
        "nothing reaches the guest after the handback"
    );
    c.close("test");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_rfb_server_streams_the_guest_desktop_and_forwards_a_key() {
    let r = std::sync::Arc::new(Rig::new());
    let r2 = r.clone();
    let (c, frames, sink) = tokio::task::spawn_blocking(move || {
        let c = r2.mgr.create(&tenant(), &spec(), Some(&probe())).unwrap();
        wait_ready(&r2);
        let frames = c.frame_source().unwrap();
        let sink = takeover_sink(&c);
        (c, frames, sink)
    })
    .await
    .unwrap();
    let (server_end, client_end) = tokio::io::duplex(256 * 1024);
    let server = tokio::spawn(serve(
        server_end,
        frames,
        sink,
        RfbConfig {
            max_fps: 100,
            ..RfbConfig::default()
        },
    ));
    let mut client = RfbClient::connect(client_end, "RFB 003.008\n")
        .await
        .unwrap();
    assert_eq!((client.width, client.height), (640, 480));
    client.set_encodings(&[16, 0, -223]).await.unwrap();
    client.request_full().await.unwrap();
    let rects = tokio::time::timeout(Duration::from_secs(20), client.read_update())
        .await
        .unwrap()
        .unwrap();
    assert!(!rects.is_empty());
    assert_eq!(
        client.pixel(10, 10),
        Some([0x99, 0x66, 0x33]),
        "ZRLE-decoded guest pixels"
    );
    client.key(true, 0x7a).await.unwrap();
    client.key(false, 0x7a).await.unwrap();
    let r3 = r.clone();
    tokio::task::spawn_blocking(move || {
        wait_for("the key from the RFB client in the guest", || {
            events(&r3).contains("0x7a")
        });
    })
    .await
    .unwrap();
    // The repaint the key caused comes back to the viewer as an incremental update.
    client.request(true, Rect::full(640, 480)).await.unwrap();
    let _ = tokio::time::timeout(Duration::from_secs(20), client.read_update())
        .await
        .unwrap()
        .unwrap();
    assert_eq!(client.pixel(10, 10), Some([0x66, 0x33, 0x99]));
    drop(client);
    let _ = tokio::time::timeout(Duration::from_secs(5), server).await;
    tokio::task::spawn_blocking(move || c.close("test"))
        .await
        .unwrap();
}

/// An RFB input sink that injects through a human takeover, like the gateway's gated sink.
fn takeover_sink(c: &computer_session::Computer) -> Box<dyn computer_display::InputSink> {
    // The Computer exposes no raw sink on purpose; a human grant builds one that forwards.
    struct Forward(computer_session::Computer, computer_session::Verified);
    impl computer_display::InputSink for Forward {
        fn key(&mut self, down: bool, keysym: u32) -> Result<(), computer_display::SinkError> {
            self.0
                .human_input(&self.1, |s| s.key(down, keysym))
                .map_err(|_| computer_display::SinkError::Refused)
        }
        fn pointer(&mut self, b: u8, x: u16, y: u16) -> Result<(), computer_display::SinkError> {
            self.0
                .human_input(&self.1, |s| s.pointer(b, x, y))
                .map_err(|_| computer_display::SinkError::Refused)
        }
        fn release_all(&mut self) {}
    }
    let tok = c
        .mint_token(Scope::Control, Duration::from_secs(120))
        .unwrap();
    let v = c.authenticate(&tok.token, &[Scope::Control]).unwrap();
    c.takeover(&v, "rfb").unwrap();
    Box::new(Forward(c.clone(), v))
}
