#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
//! A mobile Computer through the gateway, over the simulated phone: create by kind and profile,
//! read the screen as a tree, view the pixels, drive it with `touch.v1` under a takeover, hand it
//! back mid-gesture, rotate it, revoke a token, verify the audit chain, delete.
//!
//! Everything below the device is the real stack; the device is `computer-android`'s simulated
//! phone (no emulator, no adb). Not run against a real device.

mod support;

use computer_android::fake::{DeviceEvent, FakeConfig, FakeDriver};
use computer_android::AndroidBackend;
use computer_gateway::mobile::encode_touch;
use computer_gateway::{server, AppState, GatewayConfig};
use computer_session::{ComputerManager, ManagerLimits};
use computer_takeover::{verify_chain, Event, Op};
use futures_util::{SinkExt, StreamExt};
use computer_takeover::input::{Phase, Pointer, TouchFrame};
use serde_json::{json, Value};
use std::sync::Arc;
use std::time::{Duration, Instant};
use support::{bgr, http, rfb_client, until_pixels, Ws, ORIGIN, TENANT};
use tokio::sync::oneshot;
use tokio_tungstenite::tungstenite::client::IntoClientRequest;
use tokio_tungstenite::tungstenite::Message;

struct Gw {
    addr: std::net::SocketAddr,
    driver: FakeDriver,
    _stop: oneshot::Sender<()>,
}

async fn start() -> Gw {
    let cfg = GatewayConfig {
        listen: "127.0.0.1:0".parse().unwrap(),
        allowed_origins: vec![ORIGIN.to_string()],
        rate_upgrades: computer_gateway::config::Bucket {
            per_second: 200.0,
            burst: 400.0,
        },
        rate_requests: computer_gateway::config::Bucket {
            per_second: 500.0,
            burst: 1000.0,
        },
        ..GatewayConfig::default()
    };
    cfg.validate().unwrap();
    // The phone takes the profile's size: no override.
    let driver = FakeDriver::new(FakeConfig {
        width: None,
        height: None,
        ..FakeConfig::default()
    });
    let mgr = Arc::new(ComputerManager::new(
        Arc::new(AndroidBackend::new(driver.clone())),
        ManagerLimits {
            max_total: cfg.max_computers,
            max_per_tenant: cfg.max_computers_per_tenant,
        },
    ));
    let state = AppState::new(cfg.clone(), mgr.clone());
    let listener = server::bind(cfg.listen).await.unwrap();
    let addr = listener.local_addr().unwrap();
    let (stop, rx) = oneshot::channel();
    let st = state.clone();
    tokio::spawn(async move {
        server::serve(st, listener, async {
            let _ = rx.await;
        })
        .await;
    });
    let m = mgr.clone();
    tokio::spawn(async move {
        let mut t = tokio::time::interval(Duration::from_millis(250));
        loop {
            t.tick().await;
            let m = m.clone();
            let _ = tokio::task::spawn_blocking(move || m.tick()).await;
        }
    });
    Gw {
        addr,
        driver,
        _stop: stop,
    }
}

async fn api(
    g: &Gw,
    method: &str,
    path: &str,
    token: Option<&str>,
    body: Option<Value>,
) -> (u16, Value) {
    let auth = token.map(|t| format!("Bearer {t}"));
    let mut headers: Vec<(&str, &str)> = vec![("x-ptyktos-tenant", TENANT)];
    if let Some(a) = auth.as_deref() {
        headers.push(("authorization", a));
    }
    let b = body.map(|v| v.to_string());
    let r = http(
        g.addr,
        method,
        path,
        &headers,
        b.as_deref().map(str::as_bytes),
    )
    .await;
    let v = if r.body.is_empty() {
        Value::Null
    } else {
        r.json()
    };
    (r.status, v)
}

async fn mint(g: &Gw, id: &str, scope: &str) -> (String, String) {
    let (s, v) = api(
        g,
        "POST",
        &format!("/v1/computers/{id}/tokens"),
        None,
        Some(json!({"scope": scope, "ttl_secs": 600})),
    )
    .await;
    assert_eq!(s, 201, "{v}");
    (
        v["token"].as_str().unwrap().to_string(),
        v["token_id"].as_str().unwrap().to_string(),
    )
}

/// A WebSocket with the given sub-protocol, under the tenant and Origin the proxy would send.
async fn ws(g: &Gw, id: &str, token: &str, proto: &str) -> Ws {
    let url = format!("ws://{}/v1/computers/{id}/stream?token={token}", g.addr);
    let mut req = url.into_client_request().unwrap();
    let h = req.headers_mut();
    h.insert("x-ptyktos-tenant", TENANT.parse().unwrap());
    h.insert("origin", ORIGIN.parse().unwrap());
    h.insert("sec-websocket-protocol", proto.parse().unwrap());
    let (w, resp) = tokio_tungstenite::connect_async(req).await.unwrap();
    assert_eq!(
        resp.headers()
            .get("sec-websocket-protocol")
            .map(|v| v.to_str().unwrap()),
        Some(proto)
    );
    w
}

async fn send(w: &mut Ws, f: TouchFrame) {
    w.send(Message::Binary(encode_touch(&f))).await.unwrap();
}

/// The next acknowledgement `(seq, code)`, skipping nothing else; `None` if no ack arrives soon.
async fn next_ack(w: &mut Ws) -> Option<(u32, u8)> {
    let end = Instant::now() + Duration::from_secs(3);
    while Instant::now() < end {
        match tokio::time::timeout(Duration::from_millis(200), w.next()).await {
            Ok(Some(Ok(Message::Binary(b)))) if b.len() == 6 && b[0] == b'R' => {
                return Some((u32::from_be_bytes([b[1], b[2], b[3], b[4]]), b[5]));
            }
            Ok(Some(Ok(Message::Close(_)))) | Ok(None) | Ok(Some(Err(_))) => return None,
            _ => {}
        }
    }
    None
}

fn down(seq: u32, x: f32, y: f32) -> TouchFrame {
    TouchFrame::new(seq, vec![Pointer::new(0, x, y, Phase::Down)])
}
fn mv(seq: u32, x: f32, y: f32) -> TouchFrame {
    TouchFrame::new(seq, vec![Pointer::new(0, x, y, Phase::Move)])
}
fn up(seq: u32, x: f32, y: f32) -> TouchFrame {
    TouchFrame::new(seq, vec![Pointer::new(0, x, y, Phase::Up)])
}

async fn settle() {
    tokio::time::sleep(Duration::from_millis(200)).await;
}

#[tokio::test]
async fn creation_is_by_kind_and_profile_and_nothing_else() {
    let g = start().await;
    let (s, v) = api(
        &g,
        "POST",
        "/v1/computers",
        None,
        Some(json!({"kind": "android", "profile": "small-phone"})),
    )
    .await;
    assert_eq!(s, 201, "{v}");
    assert_eq!(
        (v["kind"].as_str(), v["profile"].as_str()),
        (Some("android"), Some("small-phone"))
    );
    assert_eq!(
        (v["size"]["width"].as_u64(), v["size"]["height"].as_u64()),
        (Some(720), Some(1280))
    );
    assert_eq!(v["isolation"]["tier"], "fake-device");
    assert_eq!(v["vm_guest"], false);
    assert!(v.get("workloads").is_some());
    let id = v["id"].as_str().unwrap().to_string();
    api(&g, "DELETE", &format!("/v1/computers/{id}"), None, None).await;

    for (body, code) in [
        (json!({"kind": "ios", "profile": "pixel-6"}), "invalid_kind"),
        (json!({"kind": "vax"}), "invalid_kind"),
        (json!({"kind": "android"}), "invalid_profile"),
        (
            json!({"kind": "android", "profile": "pixel-99"}),
            "invalid_profile",
        ),
        (
            json!({"kind": "desktop", "profile": "pixel-6"}),
            "invalid_profile",
        ),
        (
            json!({"kind": "android", "profile": "pixel-6", "width": 100}),
            "invalid_spec",
        ),
        (
            json!({"kind": "android", "profile": "pixel-6", "workload": "probe"}),
            "invalid_spec",
        ),
    ] {
        let (s, v) = api(&g, "POST", "/v1/computers", None, Some(body.clone())).await;
        assert_eq!((s, v["error"].as_str()), (400, Some(code)), "{body}");
    }
    // A mobile Computer runs no program, whatever the body asks for.
    let (s, v) = api(
        &g,
        "POST",
        "/v1/computers",
        None,
        Some(json!({"kind": "android", "profile": "pixel-6", "workload": "sleeper"})),
    )
    .await;
    assert_eq!(s, 400, "{v}");
}

#[tokio::test]
async fn an_android_computer_end_to_end() {
    let g = start().await;
    let (s, v) = api(
        &g,
        "POST",
        "/v1/computers",
        None,
        Some(json!({"kind": "android", "profile": "small-phone"})),
    )
    .await;
    assert_eq!(s, 201, "{v}");
    let id = v["id"].as_str().unwrap().to_string();
    let dev = g.driver.last().unwrap();
    let (view, _) = mint(&g, &id, "view").await;
    let (ctl, ctl_id) = mint(&g, &id, "control").await;
    let (ops, _) = mint(&g, &id, "operator").await;

    // ---- the screen as a tree -----------------------------------------------------------------
    let (s, t) = api(
        &g,
        "GET",
        &format!("/v1/computers/{id}/tree"),
        Some(&view),
        None,
    )
    .await;
    assert_eq!(s, 200, "{t}");
    let labels: Vec<&str> = t["nodes"]
        .as_array()
        .unwrap()
        .iter()
        .map(|n| n["label"].as_str().unwrap())
        .collect();
    assert!(
        labels.contains(&"Log in") && labels.contains(&"Welcome back"),
        "{labels:?}"
    );
    assert!(!serde_json::to_string(&t).unwrap().contains("hunter2"));
    let (s, _) = api(&g, "GET", &format!("/v1/computers/{id}/tree"), None, None).await;
    assert_eq!(s, 401);

    // ---- the pixels: a view stream of the phone's screen (binary sub-protocol) -------------------
    let (mut viewer, _close) = rfb_client(ws(&g, &id, &view, "binary").await).await;
    assert_eq!((viewer.width, viewer.height), (720, 1280));
    viewer.set_encodings(&[16, 0, -223]).await.unwrap();
    until_pixels(&mut viewer, "the login page", |c| {
        c.pixel(2, 2) == Some(bgr(0x0020_3050))
    })
    .await;

    // ---- touch.v1: a view token never injects ---------------------------------------------------
    let mut vw = ws(&g, &id, &view, "touch.v1").await;
    send(&mut vw, down(1, 0.5, 0.5)).await;
    assert_eq!(next_ack(&mut vw).await, Some((1, 2)), "view_only");
    settle().await;
    assert!(dev
        .events()
        .iter()
        .all(|e| !matches!(e, DeviceEvent::Touch { .. })));

    // ---- touch.v1: a control token before a takeover is refused -------------------------------
    let mut cw = ws(&g, &id, &ctl, "touch.v1").await;
    send(&mut cw, down(2, 0.5, 0.53)).await;
    assert_eq!(
        next_ack(&mut cw).await,
        Some((2, 1)),
        "refused without a takeover"
    );
    settle().await;
    assert!(dev
        .events()
        .iter()
        .all(|e| !matches!(e, DeviceEvent::Touch { .. })));

    // ---- takeover, then a tap on Log in ---------------------------------------------------------
    let (s, _) = api(
        &g,
        "POST",
        &format!("/v1/computers/{id}/takeover"),
        Some(&ctl),
        Some(json!({"reason": "demo"})),
    )
    .await;
    assert_eq!(s, 200);
    // Log in's centre on the phone: x 0.5, y 0.5 + 0.0625 / 2.
    send(&mut cw, down(3, 0.5, 0.53125)).await;
    send(&mut cw, up(4, 0.5, 0.53125)).await;
    let end = Instant::now() + Duration::from_secs(5);
    while !dev.signed_in() && Instant::now() < end {
        settle().await;
    }
    assert!(
        dev.signed_in(),
        "the tap did not reach the phone: {:?}",
        dev.events()
    );
    assert_eq!(dev.clicks(), vec!["com.example.app:id/login"]);

    // ---- mid-gesture handback: the finger is cancelled on the phone -----------------------------
    send(&mut cw, down(5, 0.5, 0.8)).await;
    send(&mut cw, mv(6, 0.5, 0.7)).await;
    settle().await;
    assert_eq!(dev.down_ids(), vec![0]);
    let (s, _) = api(
        &g,
        "POST",
        &format!("/v1/computers/{id}/handback"),
        Some(&ctl),
        None,
    )
    .await;
    assert_eq!(s, 200);
    settle().await;
    assert!(dev.down_ids().is_empty(), "a finger is stuck on the phone");
    assert!(dev.events().iter().any(|e| matches!(
        e,
        DeviceEvent::Touch {
            phase: Phase::Cancel,
            ..
        }
    )));
    // Frames after the handback are refused, not injected.
    send(&mut cw, mv(7, 0.5, 0.6)).await;
    assert_eq!(next_ack(&mut cw).await, Some((7, 1)));
    assert!(dev.down_ids().is_empty());

    // ---- rotation: gated by the takeover, audited, the stream follows -----------------------------
    let (s, _) = api(
        &g,
        "PATCH",
        &format!("/v1/computers/{id}/display"),
        Some(&ctl),
        Some(json!({"rotation": 1})),
    )
    .await;
    assert_eq!(
        s, 409,
        "a handed-back Computer may not be rotated by the holder without a takeover"
    );
    let (s, _) = api(
        &g,
        "POST",
        &format!("/v1/computers/{id}/takeover"),
        Some(&ctl),
        Some(json!({"reason": "turn"})),
    )
    .await;
    assert_eq!(s, 200);
    let (s, r) = api(
        &g,
        "PATCH",
        &format!("/v1/computers/{id}/display"),
        Some(&ctl),
        Some(json!({"rotation": 4})),
    )
    .await;
    assert_eq!((s, r["error"].as_str()), (400, Some("bad_rotation")));
    let (s, r) = api(
        &g,
        "PATCH",
        &format!("/v1/computers/{id}/display"),
        Some(&ctl),
        Some(json!({"rotation": 1})),
    )
    .await;
    assert_eq!(s, 200, "{r}");
    assert_eq!(
        (r["width"].as_u64(), r["height"].as_u64()),
        (Some(1280), Some(720))
    );
    let (s, st) = api(&g, "GET", &format!("/v1/computers/{id}"), None, None).await;
    assert_eq!(
        (
            s,
            st["size"]["width"].as_u64(),
            st["size"]["height"].as_u64()
        ),
        (200, Some(1280), Some(720))
    );
    // Touch after rotation converts with the rotated display.
    let before = dev.events().len();
    send(&mut cw, down(8, 0.5, 0.5)).await;
    send(&mut cw, up(9, 0.5, 0.5)).await;
    settle().await;
    let last_down = dev.events()[before..].iter().find_map(|e| match e {
        DeviceEvent::Touch {
            phase: Phase::Down,
            x,
            y,
            display,
            ..
        } => Some((*x, *y, *display)),
        _ => None,
    });
    assert_eq!(last_down, Some((640, 360, (1280, 720))));

    // ---- a stream whose token is revoked is closed with 1008 ----------------------------------
    let (s, _) = api(
        &g,
        "DELETE",
        &format!("/v1/computers/{id}/tokens/{ctl_id}"),
        Some(&ops),
        None,
    )
    .await;
    assert_eq!(s, 200);
    let closed = Instant::now() + Duration::from_secs(3);
    let mut code = None;
    while Instant::now() < closed && code.is_none() {
        match tokio::time::timeout(Duration::from_millis(300), cw.next()).await {
            Ok(Some(Ok(Message::Close(Some(c))))) => code = Some(u16::from(c.code)),
            Ok(None) | Ok(Some(Err(_))) => code = Some(0),
            _ => {}
        }
    }
    assert_eq!(code, Some(1008), "the revoked stream was not closed");
    settle().await;
    assert!(dev.down_ids().is_empty());

    // ---- the audit chain verifies and records what happened ---------------------------------------
    let (s, a) = api(
        &g,
        "GET",
        &format!("/v1/computers/{id}/audit"),
        Some(&ops),
        None,
    )
    .await;
    assert_eq!(s, 200);
    let events: Vec<Event> = serde_json::from_value(a["events"].clone()).unwrap();
    verify_chain(&id, &events).unwrap();
    let ops_seen: Vec<Op> = events.iter().map(|e| e.op).collect();
    assert!(ops_seen.contains(&Op::DeviceRotated), "{ops_seen:?}");
    assert!(ops_seen.contains(&Op::InputRefused));
    assert!(events.iter().any(|e| e.op == Op::InputRefused
        && e.outcome == computer_takeover::Outcome::Denied("view_only".into())));

    // ---- delete -----------------------------------------------------------------------------------
    let (s, _) = api(
        &g,
        "DELETE",
        &format!("/v1/computers/{id}"),
        Some(&ops),
        None,
    )
    .await;
    assert_eq!(s, 200);
    let (s, _) = api(&g, "GET", &format!("/v1/computers/{id}"), Some(&ops), None).await;
    assert_eq!(s, 404);
}
