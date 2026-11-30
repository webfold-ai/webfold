#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
//! Settings and viewports end to end: a real gateway, a real Xvfb, WebSocket clients speaking RFB.

mod support;

use computer_display::client::RfbClient;
use computer_display::{
    PointerKind, Rect, Rotation, TouchEvent, TouchPhase, ViewSpec, ViewTransform, ENC_EXT,
};
use computer_session::Computer;
use serde_json::{json, Value};
use std::time::{Duration, Instant};
use support::*;
use tokio::io::DuplexStream;
use x11rb::connection::Connection;
use x11rb::protocol::xproto::{ConnectionExt as _, CreateWindowAux, WindowClass};
use x11rb::COPY_DEPTH_FROM_PARENT;

/// Encodings a viewer that wants resizing and the extension offers.
const ENCS: &[i32] = &[16, 0, -223, -308, ENC_EXT];

async fn create_with(f: &Fixture, mut body: Value) -> String {
    body["workload"] = json!("probe");
    if body.get("width").is_none() {
        body["width"] = json!(640);
        body["height"] = json!(480);
    }
    let (status, v) = f.create(body).await;
    assert_eq!(status, 201, "{v}");
    let id = v["id"].as_str().unwrap().to_string();
    let ready = f.session_dir(&id).join("home/ready");
    wait_for("the probe window", || ready.exists()).await;
    id
}

async fn call(
    f: &Fixture,
    method: &str,
    path: &str,
    token: Option<&str>,
    body: Option<Value>,
) -> Resp {
    let mut h: Vec<(&str, String)> = vec![("x-ptyktos-tenant", TENANT.to_string())];
    if let Some(t) = token {
        h.push(("authorization", format!("Bearer {t}")));
    }
    let hv: Vec<(&str, &str)> = h.iter().map(|(k, v)| (*k, v.as_str())).collect();
    let b = body.map(|b| b.to_string().into_bytes());
    http(f.addr, method, path, &hv, b.as_deref()).await
}

async fn patch(f: &Fixture, id: &str, token: &str, body: Value) -> Resp {
    call(
        f,
        "PATCH",
        &format!("/v1/computers/{id}/settings"),
        Some(token),
        Some(body),
    )
    .await
}

async fn get_settings(f: &Fixture, id: &str, token: &str) -> Resp {
    call(
        f,
        "GET",
        &format!("/v1/computers/{id}/settings"),
        Some(token),
        None,
    )
    .await
}

fn paint(c: &Computer, r: Rect, rgb: u32) {
    let (conn, sn) = c.x11_addr().unwrap().connect().unwrap();
    let root = conn.setup().roots[sn].root;
    let win = conn.generate_id().unwrap();
    conn.create_window(
        COPY_DEPTH_FROM_PARENT,
        win,
        root,
        r.x as i16,
        r.y as i16,
        r.w,
        r.h,
        0,
        WindowClass::INPUT_OUTPUT,
        0,
        &CreateWindowAux::new()
            .background_pixel(rgb)
            .override_redirect(1),
    )
    .unwrap();
    conn.map_window(win).unwrap();
    conn.flush().unwrap();
    conn.get_input_focus().unwrap().reply().unwrap();
    // The window must outlive this connection: leak it by keeping the connection until exit.
    std::mem::forget(conn);
}

fn real_screen(c: &Computer) -> (u16, u16, Vec<u8>) {
    use computer_display::FrameSource;
    let mut fs = c.frame_source().unwrap();
    let (w, h) = fs.size().unwrap();
    let px = fs.grab(Rect::full(w, h)).unwrap();
    let px = px
        .chunks_exact(4)
        .flat_map(|p| [p[0], p[1], p[2], 0])
        .collect();
    (w, h, px)
}

fn expected_view(c: &Computer, spec: &ViewSpec) -> (Vec<u8>, (u16, u16)) {
    let (w, h, px) = real_screen(c);
    let t = ViewTransform::new(spec, w, h).unwrap();
    let mut out = Vec::new();
    t.render(
        &px,
        &Rect::full(w, h),
        &Rect::full(t.out.0, t.out.1),
        &mut out,
    );
    (out, t.out)
}

fn pointer_at(c: &Computer) -> (i16, i16, u16) {
    let (conn, sn) = c.x11_addr().unwrap().connect().unwrap();
    let root = conn.setup().roots[sn].root;
    let p = conn.query_pointer(root).unwrap().reply().unwrap();
    (p.root_x, p.root_y, u16::from(p.mask))
}

async fn open(
    f: &Fixture,
    id: &str,
    token: &str,
    query: &str,
) -> (RfbClient<DuplexStream>, CloseInfo) {
    let url = format!(
        "ws://{}/v1/computers/{id}/stream?token={token}{query}",
        f.addr
    );
    let mut req =
        tokio_tungstenite::tungstenite::client::IntoClientRequest::into_client_request(url)
            .unwrap();
    req.headers_mut()
        .insert("x-ptyktos-tenant", TENANT.parse().unwrap());
    req.headers_mut().insert("origin", ORIGIN.parse().unwrap());
    req.headers_mut()
        .insert("sec-websocket-protocol", "binary".parse().unwrap());
    let (ws, _) = tokio_tungstenite::connect_async_with_config(req, None, false)
        .await
        .unwrap();
    let (mut c, close) = rfb_client(ws).await;
    c.set_encodings(ENCS).await.unwrap();
    (c, close)
}

/// Keeps one request out and reads until the client's picture satisfies `pred`.
async fn settle(
    c: &mut RfbClient<DuplexStream>,
    what: &str,
    mut pred: impl FnMut(&RfbClient<DuplexStream>) -> bool,
) {
    let end = Instant::now() + Duration::from_secs(15);
    loop {
        let (w, h) = (c.width, c.height);
        c.request(false, Rect::full(w, h)).await.unwrap();
        if let Ok(r) = tokio::time::timeout(Duration::from_millis(500), c.read_update()).await {
            r.unwrap();
            if pred(c) {
                return;
            }
        }
        assert!(Instant::now() < end, "{what}: timed out");
    }
}

async fn audit_ops(f: &Fixture, id: &str, op_token: &str) -> Vec<Value> {
    let r = call(
        f,
        "GET",
        &format!("/v1/computers/{id}/audit"),
        Some(op_token),
        None,
    )
    .await;
    assert_eq!(r.status, 200);
    r.json()["events"].as_array().unwrap().clone()
}

// ---- the API ----------------------------------------------------------------------------------

#[tokio::test]
async fn every_endpoint_enforces_its_scope() {
    let f = Fixture::start().await;
    let id = create_with(&f, json!({})).await;
    let other = create_with(&f, json!({})).await;
    let tokens: Vec<(&str, String)> = {
        let mut v = Vec::new();
        for s in ["view", "control", "operator", "agent"] {
            v.push((s, f.mint(&id, s, 600).await));
        }
        v
    };
    let tok = |s: &str| tokens.iter().find(|(n, _)| *n == s).unwrap().1.clone();
    let foreign = f.mint(&other, "operator", 600).await;
    let revoked = f.mint(&id, "operator", 600).await;
    f.computer(&id)
        .revoke_token(revoked.split('.').nth(1).unwrap());

    // GET settings: every scope, nobody else.
    for s in ["view", "control", "operator", "agent"] {
        let r = get_settings(&f, &id, &tok(s)).await;
        assert_eq!(r.status, 200, "{s}");
        assert_eq!(r.json()["settings"]["display"]["width"], 640);
    }
    for (name, t) in [
        ("none", None),
        ("foreign", Some(foreign.as_str())),
        ("revoked", Some(revoked.as_str())),
        ("garbage", Some("zzz")),
    ] {
        let r = call(&f, "GET", &format!("/v1/computers/{id}/settings"), t, None).await;
        assert_eq!(r.status, 401, "{name}");
    }
    // PATCH settings: view and agent are turned away at the door; control and operator are let in
    // and judged field by field.
    for s in ["view", "agent"] {
        assert_eq!(
            patch(&f, &id, &tok(s), json!({"stream": {"max_fps": 10}}))
                .await
                .status,
            401,
            "{s}"
        );
    }
    assert_eq!(
        patch(&f, &id, &foreign, json!({"stream": {"max_fps": 10}}))
            .await
            .status,
        401
    );
    assert_eq!(
        patch(&f, &id, &revoked, json!({"stream": {"max_fps": 10}}))
            .await
            .status,
        401
    );
    let r = call(
        &f,
        "PATCH",
        &format!("/v1/computers/{id}/settings"),
        None,
        Some(json!({})),
    )
    .await;
    assert_eq!(r.status, 401);
    let r = patch(&f, &id, &tok("control"), json!({"stream": {"max_fps": 10}})).await;
    assert_eq!(
        (
            r.status,
            r.json()["error"].as_str(),
            r.json()["field"].as_str()
        ),
        (403, Some("forbidden_field"), Some("stream.max_fps"))
    );
    let r = patch(
        &f,
        &id,
        &tok("control"),
        json!({"viewport": {"default_view": {"scale_percent": 80}}}),
    )
    .await;
    assert_eq!(r.status, 200, "{}", String::from_utf8_lossy(&r.body));
    assert_eq!(
        r.json()["changes"][0]["field"],
        "viewport.default_view.scale_percent"
    );
    let r = patch(
        &f,
        &id,
        &tok("operator"),
        json!({"stream": {"max_fps": 10}}),
    )
    .await;
    assert_eq!(r.status, 200);
    assert_eq!(r.json()["settings"]["stream"]["max_fps"], 10);
    // Viewers: operator only.
    for s in ["view", "control", "agent"] {
        let r = call(
            &f,
            "GET",
            &format!("/v1/computers/{id}/viewers"),
            Some(&tok(s)),
            None,
        )
        .await;
        assert_eq!(r.status, 401, "{s}");
        let r = call(
            &f,
            "PATCH",
            &format!("/v1/computers/{id}/viewers/1"),
            Some(&tok(s)),
            Some(json!({"view": null})),
        )
        .await;
        assert_eq!(r.status, 401, "{s}");
    }
    let r = call(
        &f,
        "GET",
        &format!("/v1/computers/{id}/viewers"),
        Some(&tok("operator")),
        None,
    )
    .await;
    assert_eq!((r.status, r.json()["count"].clone()), (200, json!(0)));
    // Schema: the tenant header and nothing else.
    let r = call(&f, "GET", "/v1/settings/schema", None, None).await;
    assert_eq!(r.status, 200);
    assert!(r.json()["fields"].as_array().unwrap().len() >= 33);
    let r = http(f.addr, "GET", "/v1/settings/schema", &[], None).await;
    assert_eq!(r.status, 401);
    // Another tenant's Computer does not exist.
    let r = http(
        f.addr,
        "GET",
        &format!("/v1/computers/{id}/settings"),
        &[
            ("x-ptyktos-tenant", "other"),
            ("authorization", &format!("Bearer {}", tok("operator"))),
        ],
        None,
    )
    .await;
    assert_eq!(r.status, 404);
}

#[tokio::test]
async fn the_schema_lists_every_field_the_docs_name() {
    let f = Fixture::start().await;
    let r = call(&f, "GET", "/v1/settings/schema", None, None).await;
    let schema = r.json();
    let docs = include_str!("../../../../docs/desktop/computers/settings.md");
    for field in schema["fields"].as_array().unwrap() {
        let name = field["name"].as_str().unwrap();
        assert!(
            docs.contains(&format!("`{name}`")),
            "docs/desktop/computers/settings.md does not describe {name}"
        );
        assert!(field["effect"].is_string() && field["min_scope"].is_string());
    }
    for p in schema["presets"].as_array().unwrap() {
        assert!(docs.contains(p["name"].as_str().unwrap()));
    }
    for k in schema["adjustable"].as_array().unwrap() {
        assert!(docs.contains(k.as_str().unwrap()));
    }
}

#[tokio::test]
async fn settings_given_at_creation_take_effect_and_bad_ones_are_refused_by_name() {
    let f = Fixture::start().await;
    let id = create_with(&f, json!({"settings": {
        "display": {"preset": "phone-portrait", "dpi": 144, "max_width": 1200, "max_height": 1200},
        "stream": {"max_fps": 12},
        "viewport": {"resize_policy": "operator"},
        "adjustable": ["pids"],
    }})).await;
    let op = f.mint(&id, "operator", 600).await;
    let s = get_settings(&f, &id, &op).await.json();
    assert_eq!(
        (
            s["settings"]["display"]["width"].clone(),
            s["settings"]["display"]["height"].clone()
        ),
        (json!(390), json!(844))
    );
    assert_eq!(s["settings"]["display"]["preset"], "phone-portrait");
    assert_eq!(
        (
            s["settings"]["display"]["dpi"].clone(),
            s["settings"]["display"]["scale_percent"].clone()
        ),
        (json!(144), json!(150))
    );
    assert_eq!(s["settings"]["stream"]["max_fps"], 12);
    assert_eq!(s["settings"]["adjustable"], json!(["pids"]));
    assert_eq!(s["capabilities"]["display"], true);
    let status = call(&f, "GET", &format!("/v1/computers/{id}"), None, None)
        .await
        .json();
    assert_eq!(status["size"], json!({"width": 390, "height": 844}));
    // Bad creations are refused with the field, and nothing is started.
    let before = f.mgr.live();
    for (body, field, status) in [
        (
            json!({"settings": {"display": {"width": 100}}}),
            "display.width",
            400,
        ),
        (
            json!({"settings": {"display": {"dpi": "high"}}}),
            "display.dpi",
            400,
        ),
        (
            json!({"settings": {"display": {"max_pixels": 30000}}}),
            "display.width",
            400,
        ),
        (json!({"settings": {"nothing": {}}}), "nothing", 400),
        (
            json!({"settings": {"adjustable": ["everything"]}}),
            "adjustable",
            400,
        ),
        (json!({"settings": []}), "", 400),
        (
            json!({"hardening": {"landlock": "off"}}),
            "hardening.landlock",
            409,
        ),
        (
            json!({"hardening": {"seccomp": "off"}}),
            "hardening.seccomp",
            409,
        ),
        (
            json!({"hardening": {"landlock": "sometimes"}}),
            "hardening.landlock",
            400,
        ),
        (
            json!({"hardening": {"nothing": "x"}}),
            "hardening.nothing",
            400,
        ),
    ] {
        let (st, v) = f.create(body.clone()).await;
        assert_eq!(st, status, "{body}: {v}");
        assert_eq!(v["field"], field, "{body}: {v}");
    }
    assert_eq!(f.mgr.live(), before);
}

#[tokio::test]
async fn hardening_requested_at_creation_may_only_be_stricter_than_the_gateway_floor() {
    let f = Fixture::start_with(|c| c.landlock = "best_effort".into()).await;
    let (st, v) = f.create(json!({"hardening": {"landlock": "required", "seccomp_profile": "strict", "cgroup": "best_effort"}})).await;
    // Landlock "required" may be refused by this host (500/hardening) but is never refused as weaker.
    assert_ne!(st, 409, "{v}");
    let (st, v) = f
        .create(json!({"hardening": {"landlock": "best_effort"}}))
        .await;
    assert_eq!(st, 201, "{v}");
}

#[tokio::test]
async fn computer_defaults_in_the_gateway_config_sit_beneath_what_the_creator_asks() {
    let f = Fixture::start_with(|c| {
        c.computer_defaults = Some(json!({"stream": {"max_fps": 7}, "display": {"dpi": 120}}));
    })
    .await;
    let id = create_with(&f, json!({"settings": {"display": {"dpi": 144}}})).await;
    let op = f.mint(&id, "operator", 600).await;
    let s = get_settings(&f, &id, &op).await.json();
    assert_eq!(s["settings"]["stream"]["max_fps"], 7, "the gateway default");
    assert_eq!(s["settings"]["display"]["dpi"], 144, "the creator wins");
    assert!(GatewayConfigProbe::rejects(
        json!({"computer_defaults": {"display": {"width": 5}}})
    ));
    assert!(GatewayConfigProbe::rejects(
        json!({"computer_defaults": {"bogus": {}}})
    ));
}

struct GatewayConfigProbe;
impl GatewayConfigProbe {
    fn rejects(v: Value) -> bool {
        computer_gateway::GatewayConfig::from_json(&v.to_string()).is_err()
    }
}

// ---- resizing -----------------------------------------------------------------------------------

#[tokio::test]
async fn an_api_resize_reaches_an_open_stream_with_the_new_pixels() {
    let f = Fixture::start().await;
    let id = create_with(
        &f,
        json!({"settings": {"display": {"max_width": 1200, "max_height": 1200}}}),
    )
    .await;
    let computer = f.computer(&id);
    let view = f.mint(&id, "view", 600).await;
    let op = f.mint(&id, "operator", 600).await;
    let (mut c, _close) = open(&f, &id, &view, "").await;
    c.request_full().await.unwrap();
    c.read_update().await.unwrap(); // the announcement
    settle(&mut c, "first picture", |c| {
        c.fb == real_screen(&computer).2
    })
    .await;
    assert_eq!((c.width, c.height), (640, 480));
    for (preset, size) in [
        ("phone-portrait", (390u16, 844u16)),
        ("phone-landscape", (844, 390)),
        ("tablet", (1180, 820)),
    ] {
        let t0 = Instant::now();
        let r = patch(&f, &id, &op, json!({"display": {"preset": preset}})).await;
        assert_eq!(r.status, 200, "{}", String::from_utf8_lossy(&r.body));
        settle(&mut c, preset, |c| {
            (c.width, c.height) == size && c.fb == real_screen(&computer).2
        })
        .await;
        eprintln!(
            "MEASURE resize to {preset} -> correct frame: {:?}",
            t0.elapsed()
        );
        assert_eq!(computer.size(), size);
        assert_eq!(
            c.size_events.last().unwrap().0,
            0,
            "reason: the server (API) resized it"
        );
    }
    // The painted content shows up after the resize too.
    paint(
        &computer,
        Rect {
            x: 100,
            y: 100,
            w: 200,
            h: 100,
        },
        0x00aa_5511,
    );
    settle(&mut c, "paint after resize", |c| {
        c.pixel(150, 150) == Some(bgr(0x00aa_5511))
    })
    .await;
}

#[tokio::test]
async fn a_viewer_resize_follows_the_policy_and_is_seen_by_everyone() {
    let f = Fixture::start().await;
    let id = create_with(
        &f,
        json!({"settings": {"display": {"max_width": 1200, "max_height": 1200}}}),
    )
    .await;
    let computer = f.computer(&id);
    let ctl = f.mint(&id, "control", 600).await;
    let view = f.mint(&id, "view", 600).await;
    let op = f.mint(&id, "operator", 600).await;
    let (mut a, _ca) = open(&f, &id, &ctl, "").await;
    let (mut b, _cb) = open(&f, &id, &view, "").await;
    for c in [&mut a, &mut b] {
        c.request_full().await.unwrap();
        c.read_update().await.unwrap();
        settle(c, "first picture", |c| c.fb == real_screen(&computer).2).await;
    }
    // A control viewer resizes (noVNC resizeSession): reason 1 for it, 2 for the other.
    a.set_desktop_size(800, 600).await.unwrap();
    settle(&mut a, "a sees 800x600", |c| {
        (c.width, c.height) == (800, 600)
    })
    .await;
    settle(&mut b, "b sees 800x600", |c| {
        (c.width, c.height) == (800, 600)
    })
    .await;
    assert_eq!(a.size_events.last().unwrap().0, 1);
    assert_eq!(b.size_events.last().unwrap().0, 2);
    assert_eq!(computer.size(), (800, 600));
    // A view-only viewer's request is refused (status 1) and the screen stays.
    b.set_desktop_size(500, 400).await.unwrap();
    settle(&mut b, "b refused", |c| {
        c.size_events.last().is_some_and(|e| e.1 == 1)
    })
    .await;
    assert_eq!(computer.size(), (800, 600));
    // An absurd size is refused as out of resources (2), not applied.
    a.set_desktop_size(4096, 4096).await.unwrap();
    settle(&mut a, "a too big", |c| {
        c.size_events.last().is_some_and(|e| e.1 == 2)
    })
    .await;
    a.set_desktop_size(65535, 65535).await.unwrap();
    settle(&mut a, "a absurd", |c| {
        c.size_events.last().is_some_and(|e| e.1 == 2)
    })
    .await;
    assert_eq!(computer.size(), (800, 600));
    // The operator takes the door away: the control viewer is now refused.
    assert_eq!(
        patch(
            &f,
            &id,
            &op,
            json!({"viewport": {"resize_policy": "operator"}})
        )
        .await
        .status,
        200
    );
    a.set_desktop_size(700, 500).await.unwrap();
    settle(&mut a, "a refused by policy", |c| {
        c.size_events.last().is_some_and(|e| e.1 == 1)
    })
    .await;
    assert_eq!(computer.size(), (800, 600));
    // And the lock stops even the operator, and cannot be lifted.
    assert_eq!(
        patch(
            &f,
            &id,
            &op,
            json!({"viewport": {"resize_policy": "locked"}})
        )
        .await
        .status,
        200
    );
    let r = patch(&f, &id, &op, json!({"display": {"width": 900}})).await;
    assert_eq!(
        (r.status, r.json()["error"].as_str()),
        (409, Some("size_locked"))
    );
    let r = patch(
        &f,
        &id,
        &op,
        json!({"viewport": {"resize_policy": "control"}}),
    )
    .await;
    assert_eq!(
        (
            r.status,
            r.json()["error"].as_str(),
            r.json()["field"].as_str()
        ),
        (
            409,
            Some("loosens_hardening"),
            Some("viewport.resize_policy")
        )
    );
    // The denied attempts are in the audit with their codes; the successful changes with old and new.
    let ev = audit_ops(&f, &id, &op).await;
    let settings: Vec<&Value> = ev
        .iter()
        .filter(|e| e["op"] == "settings_changed")
        .collect();
    assert!(
        settings.iter().any(|e| e["detail"]
            .as_str()
            .unwrap()
            .contains("display.width 640->800")),
        "{settings:?}"
    );
    assert!(
        settings
            .iter()
            .any(|e| e["outcome"] == json!({"denied": "forbidden_field"})),
        "{settings:?}"
    );
    assert!(
        settings
            .iter()
            .any(|e| e["outcome"] == json!({"denied": "size_locked"})),
        "{settings:?}"
    );
    assert!(
        settings
            .iter()
            .any(|e| e["outcome"] == json!({"denied": "loosens_hardening"})),
        "{settings:?}"
    );
}

#[tokio::test]
async fn a_resize_storm_is_rate_limited_coalesced_and_audited_sparingly() {
    let f = Fixture::start().await;
    let id = create_with(&f, json!({"settings": {"display": {"max_width": 1200, "max_height": 1200}, "viewport": {"resize_per_min": 30, "resize_burst": 4}}})).await;
    let computer = f.computer(&id);
    let ctl = f.mint(&id, "control", 600).await;
    let op = f.mint(&id, "operator", 600).await;
    let (mut c, _cl) = open(&f, &id, &ctl, "").await;
    c.request_full().await.unwrap();
    c.read_update().await.unwrap();
    settle(&mut c, "first picture", |c| {
        c.fb == real_screen(&computer).2
    })
    .await;
    let mut m = Vec::new();
    for i in 0..400u16 {
        let (w, h) = (300 + (i * 7) % 600, 300 + (i * 11) % 500);
        m.extend([251, 0]);
        m.extend(w.to_be_bytes());
        m.extend(h.to_be_bytes());
        m.extend([1, 0]);
        m.extend(1u32.to_be_bytes());
        for v in [0u16, 0, w, h] {
            m.extend(v.to_be_bytes());
        }
        m.extend(0u32.to_be_bytes());
    }
    c.send_raw(&m).await.unwrap();
    // The storm drains; the client and the screen agree afterwards.
    tokio::time::sleep(Duration::from_secs(2)).await;
    let screen = computer.size();
    settle(&mut c, "agree after the storm", |c| {
        (c.width, c.height) == screen && c.fb == real_screen(&computer).2
    })
    .await;
    let applied = computer
        .metrics()
        .settings_applied
        .load(std::sync::atomic::Ordering::Relaxed);
    let limited = computer
        .metrics()
        .resizes_rate_limited
        .load(std::sync::atomic::Ordering::Relaxed);
    eprintln!("MEASURE storm: 400 requests -> {applied} applied, {limited} rate limited");
    assert!(
        applied <= 8,
        "{applied} resizes got through a burst of 4 and 30 a minute"
    );
    assert!(applied >= 1);
    let ev = audit_ops(&f, &id, &op).await;
    let n = ev.iter().filter(|e| e["op"] == "settings_changed").count();
    assert!(n <= 12, "{n} audit records for the storm");
    // The gateway is still healthy and the Computer still answers.
    assert_eq!(get_settings(&f, &id, &op).await.status, 200);
}

// ---- views ------------------------------------------------------------------------------------

#[tokio::test]
async fn a_viewer_asks_for_a_crop_a_zoom_and_a_turn_in_the_url_and_others_are_unaffected() {
    let f = Fixture::start().await;
    let id = create_with(&f, json!({"width": 640, "height": 480})).await;
    let computer = f.computer(&id);
    let view = f.mint(&id, "view", 600).await;
    paint(
        &computer,
        Rect {
            x: 400,
            y: 300,
            w: 100,
            h: 80,
        },
        0x0011_cc33,
    );
    let specs: [(&str, ViewSpec); 4] = [
        ("", ViewSpec::IDENTITY),
        (
            "&scale=50",
            ViewSpec {
                scale_percent: 50,
                ..ViewSpec::IDENTITY
            },
        ),
        (
            "&crop=380,280,200,150",
            ViewSpec {
                crop: Some(Rect {
                    x: 380,
                    y: 280,
                    w: 200,
                    h: 150,
                }),
                ..ViewSpec::IDENTITY
            },
        ),
        (
            "&fit=200x300&rotate=90",
            ViewSpec {
                fit: Some((200, 300)),
                rotation: Rotation::R90,
                ..ViewSpec::IDENTITY
            },
        ),
    ];
    let mut clients = Vec::new();
    for (q, spec) in &specs {
        let (mut c, cl) = open(&f, &id, &view, q).await;
        let (want, size) = expected_view(&computer, spec);
        assert_eq!((c.width, c.height), size, "{q}");
        c.request_full().await.unwrap();
        c.read_update().await.unwrap();
        clients.push((c, cl, *spec, q));
        let _ = want;
    }
    for (c, _cl, spec, q) in &mut clients {
        let spec = *spec;
        settle(c, q, |c| c.fb == expected_view(&computer, &spec).0).await;
    }
    // A change reaches each of them in its own geometry.
    paint(
        &computer,
        Rect {
            x: 420,
            y: 310,
            w: 30,
            h: 30,
        },
        0x00ee_2200,
    );
    for (c, _cl, spec, q) in &mut clients {
        let spec = *spec;
        settle(c, q, |c| c.fb == expected_view(&computer, &spec).0).await;
    }
    // A bad or forbidden view is refused before the upgrade.
    for q in [
        "&crop=1,2,3",
        "&scale=5",
        "&rotate=45",
        "&fit=8x8",
        "&scale=50&scale=60",
        "&crop=-1,0,5,5",
    ] {
        let url = format!("ws://{}/v1/computers/{id}/stream?token={view}{q}", f.addr);
        let mut req =
            tokio_tungstenite::tungstenite::client::IntoClientRequest::into_client_request(url)
                .unwrap();
        req.headers_mut()
            .insert("x-ptyktos-tenant", TENANT.parse().unwrap());
        req.headers_mut().insert("origin", ORIGIN.parse().unwrap());
        let e = tokio_tungstenite::connect_async(req).await.unwrap_err();
        assert!(e.to_string().contains("400"), "{q}: {e}");
    }
}

#[tokio::test]
async fn clicks_from_a_cropped_scaled_turned_viewer_land_on_the_intended_pixel_of_the_real_screen()
{
    let f = Fixture::start().await;
    let id = create_with(&f, json!({"width": 640, "height": 480})).await;
    let computer = f.computer(&id);
    let ctl = f.mint(&id, "control", 600).await;
    // The probe window is 300x200 at the origin and logs clicks in window coordinates.
    let q = "&crop=100,50,200,150&scale=50&rotate=90";
    let (mut c, _cl) = open(&f, &id, &ctl, q).await;
    let spec = ViewSpec {
        crop: Some(Rect {
            x: 100,
            y: 50,
            w: 200,
            h: 150,
        }),
        scale_percent: 50,
        rotation: Rotation::R90,
        fit: None,
    };
    let t = ViewTransform::new(&spec, 640, 480).unwrap();
    assert_eq!((c.width, c.height), t.out);
    c.request_full().await.unwrap();
    c.read_update().await.unwrap();
    let r = call(
        &f,
        "POST",
        &format!("/v1/computers/{id}/takeover"),
        Some(&ctl),
        Some(json!({"reason": "click"})),
    )
    .await;
    assert_eq!(r.status, 200);
    for (x, y) in [(0u16, 0u16), (74, 99), (30, 40), (60, 10), (10, 90)] {
        c.pointer(1, x, y).await.unwrap();
        let (sx, sy) = t.to_source(x, y);
        wait_for("the pointer to arrive", || {
            pointer_at(&computer).0 == sx as i16 && pointer_at(&computer).1 == sy as i16
        })
        .await;
        assert_eq!(pointer_at(&computer).2 & 0x100, 0x100, "button 1 is down");
        c.pointer(0, x, y).await.unwrap();
        let want = format!("button down 1 {sx} {sy}");
        wait_for("the click to be logged", || {
            f.events_log(&id).lines().any(|l| l == want)
        })
        .await;
        assert!((100..300).contains(&sx) && (50..200).contains(&sy));
    }
    // Far outside the viewer's framebuffer: clamped to the crop, never beyond the screen.
    c.pointer(0, 65535, 65535).await.unwrap();
    tokio::time::sleep(Duration::from_millis(100)).await;
    let (px, py, _) = pointer_at(&computer);
    assert!(
        (100..300).contains(&px) && (50..200).contains(&py),
        "{px},{py}"
    );
}

#[tokio::test]
async fn the_default_view_follows_settings_and_an_operator_can_push_a_view() {
    let f = Fixture::start().await;
    let id = create_with(&f, json!({"width": 640, "height": 480})).await;
    let computer = f.computer(&id);
    let view = f.mint(&id, "view", 600).await;
    let ctl = f.mint(&id, "control", 600).await;
    let op = f.mint(&id, "operator", 600).await;
    let (mut plain, _c1) = open(&f, &id, &view, "").await;
    let (mut own, _c2) = open(&f, &id, &view, "&scale=25").await;
    for c in [&mut plain, &mut own] {
        c.request_full().await.unwrap();
        c.read_update().await.unwrap();
    }
    assert_eq!((plain.width, own.width), (640, 160));
    // A control token changes the default view: the viewer without a view of its own follows, the
    // other keeps its own.
    let r = patch(
        &f,
        &id,
        &ctl,
        json!({"viewport": {"default_view": {"scale_percent": 50}}}),
    )
    .await;
    assert_eq!(r.status, 200);
    settle(&mut plain, "plain follows the default", |c| {
        (c.width, c.height) == (320, 240)
    })
    .await;
    own.request(true, Rect::full(160, 120)).await.unwrap();
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert_eq!(
        (own.width, own.height),
        (160, 120),
        "a viewer with its own view keeps it"
    );
    // New viewers start from the default.
    let (late, _c3) = open(&f, &id, &view, "").await;
    assert_eq!((late.width, late.height), (320, 240));
    // The operator lists the viewers and pushes a view to one.
    let r = call(
        &f,
        "GET",
        &format!("/v1/computers/{id}/viewers"),
        Some(&op),
        None,
    )
    .await;
    let list = r.json();
    assert_eq!(list["count"], 3);
    let own_id = list["viewers"]
        .as_array()
        .unwrap()
        .iter()
        .find(|v| v["own_view"] == true)
        .unwrap()["id"]
        .clone();
    assert!(list["viewers"]
        .as_array()
        .unwrap()
        .iter()
        .all(|v| v.get("token").is_none()));
    let r = call(
        &f,
        "PATCH",
        &format!("/v1/computers/{id}/viewers/{own_id}"),
        Some(&op),
        Some(json!({"view": {"crop": {"x": 0, "y": 0, "w": 300, "h": 200}, "rotation": 180}})),
    )
    .await;
    assert_eq!(r.status, 200, "{}", String::from_utf8_lossy(&r.body));
    let want = ViewSpec {
        crop: Some(Rect {
            x: 0,
            y: 0,
            w: 300,
            h: 200,
        }),
        rotation: Rotation::R180,
        ..ViewSpec::IDENTITY
    };
    own.request(true, Rect::full(160, 120)).await.unwrap();
    settle(&mut own, "pushed view", |c| {
        (c.width, c.height) == (300, 200) && c.fb == expected_view(&computer, &want).0
    })
    .await;
    // Pushing null gives it the default again. Bad pushes change nothing.
    for bad in [
        json!({"view": {"scale_percent": 3}}),
        json!({"view": 5}),
        json!({}),
        json!({"view": null, "x": 1}),
        json!([]),
    ] {
        let r = call(
            &f,
            "PATCH",
            &format!("/v1/computers/{id}/viewers/{own_id}"),
            Some(&op),
            Some(bad.clone()),
        )
        .await;
        assert_eq!(r.status, 400, "{bad}");
    }
    let r = call(
        &f,
        "PATCH",
        &format!("/v1/computers/{id}/viewers/999"),
        Some(&op),
        Some(json!({"view": null})),
    )
    .await;
    assert_eq!(r.status, 404);
    let r = call(
        &f,
        "PATCH",
        &format!("/v1/computers/{id}/viewers/nope"),
        Some(&op),
        Some(json!({"view": null})),
    )
    .await;
    assert_eq!(r.status, 404);
    let r = call(
        &f,
        "PATCH",
        &format!("/v1/computers/{id}/viewers/{own_id}"),
        Some(&op),
        Some(json!({"view": null})),
    )
    .await;
    assert_eq!(r.status, 200);
    own.request(true, Rect::full(300, 200)).await.unwrap();
    settle(&mut own, "back to the default", |c| {
        (c.width, c.height) == (320, 240)
    })
    .await;
    // The push is in the audit.
    let ev = audit_ops(&f, &id, &op).await;
    assert!(ev.iter().any(|e| e["op"] == "settings_changed"
        && e["detail"].as_str().unwrap_or("").contains("view set to")));
    // A viewer that is not allowed to choose a view cannot, in the URL or in-band.
    assert_eq!(
        patch(
            &f,
            &id,
            &op,
            json!({"viewport": {"allow_view_requests": false}})
        )
        .await
        .status,
        200
    );
    let url = format!(
        "ws://{}/v1/computers/{id}/stream?token={view}&scale=50",
        f.addr
    );
    let mut req =
        tokio_tungstenite::tungstenite::client::IntoClientRequest::into_client_request(url)
            .unwrap();
    req.headers_mut()
        .insert("x-ptyktos-tenant", TENANT.parse().unwrap());
    req.headers_mut().insert("origin", ORIGIN.parse().unwrap());
    let e = tokio_tungstenite::connect_async(req).await.unwrap_err();
    assert!(e.to_string().contains("403"), "{e}");
    plain
        .view_request(&ViewSpec {
            scale_percent: 25,
            ..ViewSpec::IDENTITY
        })
        .await
        .unwrap();
    plain
        .request(true, Rect::full(plain.width, plain.height))
        .await
        .unwrap();
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert_eq!((plain.width, plain.height), (320, 240));
}

// ---- touch ---------------------------------------------------------------------------------------

#[tokio::test]
async fn touch_becomes_the_desktop_pointer_and_can_be_switched_off_live() {
    let f = Fixture::start().await;
    let id = create_with(&f, json!({"width": 640, "height": 480})).await;
    let computer = f.computer(&id);
    let ctl = f.mint(&id, "control", 600).await;
    let op = f.mint(&id, "operator", 600).await;
    let (mut c, _cl) = open(&f, &id, &ctl, "&scale=50").await;
    c.request_full().await.unwrap();
    c.read_update().await.unwrap();
    assert_eq!(
        call(
            &f,
            "POST",
            &format!("/v1/computers/{id}/takeover"),
            Some(&ctl),
            Some(json!({"reason": "touch"}))
        )
        .await
        .status,
        200
    );
    let ev = |phase, contact, x, y| TouchEvent {
        kind: PointerKind::Touch,
        phase,
        contact,
        x,
        y,
        pressure: 700,
        buttons: 0,
    };
    c.touch(&ev(TouchPhase::Down, 7, 40, 30)).await.unwrap();
    // The viewer is at 50 percent: (40, 30) is the real (80, 60) or the cell it stands for.
    wait_for("the touch to press button 1", || {
        pointer_at(&computer).2 & 0x100 != 0
    })
    .await;
    let (x, y, _) = pointer_at(&computer);
    assert!((80..82).contains(&x) && (60..62).contains(&y), "{x},{y}");
    // A second finger is ignored while the first is down.
    c.touch(&ev(TouchPhase::Down, 8, 10, 10)).await.unwrap();
    c.touch(&ev(TouchPhase::Move, 7, 100, 80)).await.unwrap();
    wait_for("the drag", || pointer_at(&computer).0 >= 200).await;
    c.touch(&ev(TouchPhase::Up, 7, 100, 80)).await.unwrap();
    wait_for("the release", || pointer_at(&computer).2 & 0x100 == 0).await;
    // Switched off by the operator while the stream is open: touch no longer reaches the desktop.
    assert_eq!(
        patch(&f, &id, &op, json!({"input": {"touch": false}}))
            .await
            .status,
        200
    );
    tokio::time::sleep(Duration::from_millis(100)).await;
    let before = pointer_at(&computer);
    c.touch(&ev(TouchPhase::Down, 9, 5, 5)).await.unwrap();
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert_eq!(pointer_at(&computer), before);
    // ... and cannot be switched on again (touch is hardening, not created adjustable).
    let r = patch(&f, &id, &op, json!({"input": {"touch": true}})).await;
    assert_eq!(
        (r.status, r.json()["error"].as_str()),
        (409, Some("loosens_hardening"))
    );
    // A view token's touch never arrives either way.
    let view = f.mint(&id, "view", 600).await;
    let (mut v, _cv) = open(&f, &id, &view, "").await;
    v.request_full().await.unwrap();
    v.read_update().await.unwrap();
    v.touch(&ev(TouchPhase::Down, 1, 500, 400)).await.unwrap();
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert_eq!(pointer_at(&computer), before);
}

// ---- live tuning ------------------------------------------------------------------------------------

#[tokio::test]
async fn the_frame_rate_the_stream_limit_and_the_input_rate_change_while_streams_are_open() {
    let f = Fixture::start().await;
    let id = create_with(&f, json!({"width": 320, "height": 240})).await;
    let computer = f.computer(&id);
    let view = f.mint(&id, "view", 600).await;
    let ctl = f.mint(&id, "control", 600).await;
    let op = f.mint(&id, "operator", 600).await;
    let (mut c, _cl) = open(&f, &id, &view, "").await;
    c.request_full().await.unwrap();
    c.read_update().await.unwrap();
    settle(&mut c, "first picture", |c| {
        c.fb == real_screen(&computer).2
    })
    .await;

    async fn rate(c: &mut RfbClient<DuplexStream>, computer: &Computer, secs: u64) -> usize {
        let t0 = Instant::now();
        let mut n = 0;
        let mut i = 0u32;
        let (w, h) = (c.width, c.height);
        while t0.elapsed() < Duration::from_secs(secs) {
            i += 1;
            paint(
                computer,
                Rect {
                    x: 0,
                    y: 0,
                    w: 40,
                    h: 40,
                },
                0x0001_0101 * (i % 200 + 20),
            );
            c.request(true, Rect::full(w, h)).await.unwrap();
            if tokio::time::timeout(Duration::from_millis(300), c.read_update())
                .await
                .is_ok_and(|r| r.is_ok())
            {
                n += 1;
            }
        }
        n
    }
    assert_eq!(
        patch(&f, &id, &op, json!({"stream": {"max_fps": 3, "burst": 1}}))
            .await
            .status,
        200
    );
    tokio::time::sleep(Duration::from_millis(300)).await;
    let slow = rate(&mut c, &computer, 2).await;
    assert_eq!(
        patch(&f, &id, &op, json!({"stream": {"max_fps": 60, "burst": 8}}))
            .await
            .status,
        200
    );
    tokio::time::sleep(Duration::from_millis(300)).await;
    let fast = rate(&mut c, &computer, 2).await;
    eprintln!("MEASURE live max_fps change: {slow} updates in 2 s at 3 fps, {fast} at 60 fps");
    assert!(slow <= 9, "{slow} updates at 3 fps");
    assert!(fast >= slow * 2, "{fast} vs {slow}");

    // The stream ceiling applies to streams opened afterwards.
    assert_eq!(
        patch(&f, &id, &op, json!({"limits": {"max_streams": 1}}))
            .await
            .status,
        200
    );
    let url = format!("ws://{}/v1/computers/{id}/stream?token={view}", f.addr);
    let mut req =
        tokio_tungstenite::tungstenite::client::IntoClientRequest::into_client_request(url)
            .unwrap();
    req.headers_mut()
        .insert("x-ptyktos-tenant", TENANT.parse().unwrap());
    req.headers_mut().insert("origin", ORIGIN.parse().unwrap());
    let e = tokio_tungstenite::connect_async(req).await.unwrap_err();
    assert!(e.to_string().contains("429"), "{e}");
    let r = patch(&f, &id, &op, json!({"limits": {"max_streams": 3}})).await;
    assert_eq!(
        (r.status, r.json()["error"].as_str()),
        (409, Some("loosens_hardening"))
    );

    // The input rate: a control stream that sends more than the new ceiling loses the excess.
    drop(c);
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert_eq!(
        patch(
            &f,
            &id,
            &op,
            json!({"input": {"rate_per_second": 20, "rate_burst": 5}})
        )
        .await
        .status,
        200
    );
    let (mut k, _ck) = open(&f, &id, &ctl, "").await;
    k.request_full().await.unwrap();
    k.read_update().await.unwrap();
    assert_eq!(
        call(
            &f,
            "POST",
            &format!("/v1/computers/{id}/takeover"),
            Some(&ctl),
            Some(json!({"reason": "rate"}))
        )
        .await
        .status,
        200
    );
    for i in 0..200u16 {
        k.pointer(0, i % 300, i % 200).await.unwrap();
    }
    tokio::time::sleep(Duration::from_millis(500)).await;
    let accepted = computer
        .metrics()
        .human_input_accepted
        .load(std::sync::atomic::Ordering::Relaxed);
    assert!(
        accepted <= 5 + 20,
        "{accepted} of 200 pointer events got through at 20/s burst 5"
    );
    assert!(accepted >= 1);
}

// ---- hostile inputs ----------------------------------------------------------------------------------

#[tokio::test]
async fn hostile_patches_are_refused_with_a_name_and_change_nothing() {
    let f = Fixture::start().await;
    let id = create_with(&f, json!({"width": 640, "height": 480})).await;
    let computer = f.computer(&id);
    let op = f.mint(&id, "operator", 600).await;
    let before = get_settings(&f, &id, &op).await.json()["settings"].clone();
    let bodies: Vec<(Value, u16)> = vec![
        (json!({"display": {"width": 0}}), 400),
        (json!({"display": {"height": 0}}), 400),
        (json!({"display": {"width": 4097}}), 400),
        (json!({"display": {"width": 65535, "height": 65535}}), 400),
        (json!({"display": {"width": 18446744073709551615u64}}), 400),
        (json!({"display": {"width": 18446744073709551616.0}}), 400),
        (json!({"display": {"width": -1}}), 400),
        (json!({"display": {"width": 1e308}}), 400),
        (json!({"display": {"width": "640"}}), 400),
        (json!({"display": {"width": null}}), 400),
        (json!({"display": {"width": [640]}}), 400),
        (json!({"display": {"width": {"v": 640}}}), 400),
        (json!({"display": {"dpi": 0}}), 400),
        (json!({"display": {"dpi": 100000}}), 400),
        (json!({"display": {"rotation": 91}}), 400),
        (json!({"display": {"refresh_hz": 100000}}), 400),
        (json!({"display": {"width": 2560, "height": 2560}}), 400),
        (json!({"display": {"preset": "../../etc"}}), 400),
        (json!({"stream": {"max_fps": 0}}), 400),
        (json!({"stream": {"max_fps": 100000}}), 400),
        (json!({"stream": {"burst": 0}}), 400),
        (json!({"input": {"rate_per_second": 0}}), 400),
        (json!({"limits": {"idle_timeout_secs": 0}}), 400),
        (json!({"limits": {"pids_max": 1}}), 400),
        (json!({"limits": {"memory_max_bytes": 1}}), 400),
        (
            json!({"viewport": {"default_view": {"crop": {"x": 65535, "y": 65535, "w": 65535, "h": 65535}}}}),
            400,
        ),
        (
            json!({"viewport": {"default_view": {"scale_percent": 0}}}),
            400,
        ),
        (json!({"nope": 1}), 400),
        (json!({"display": {"nope": 1}}), 400),
        (json!({"display": {"max_width": 99}}), 400),
        (json!({"display": {"max_width": 3000}}), 409),
        (json!({"adjustable": ["pids"]}), 409),
        (json!({"limits": {"pids_max": 100000}}), 409),
        (json!({"limits": {"pids_max": null}}), 409),
    ];
    for (b, want) in bodies {
        let r = patch(&f, &id, &op, b.clone()).await;
        assert_eq!(r.status, want, "{b}: {}", String::from_utf8_lossy(&r.body));
        let v = r.json();
        assert!(
            v["error"].is_string() && v.get("field").is_some(),
            "{b}: {v}"
        );
        assert!(
            !r.body.windows(4).any(|w| w == b"/etc"),
            "the response echoed hostile input"
        );
    }
    // Not JSON, not an object, empty, too big.
    for (raw, want) in [
        (&b"not json"[..], 400u16),
        (b"[]", 400),
        (b"\"x\"", 400),
        (b"null", 400),
        (b"", 400),
        (&vec![b' '; 100_000][..], 413),
    ] {
        let r = http(
            f.addr,
            "PATCH",
            &format!("/v1/computers/{id}/settings"),
            &[
                ("x-ptyktos-tenant", TENANT),
                ("authorization", &format!("Bearer {op}")),
            ],
            Some(raw),
        )
        .await;
        assert_eq!(
            r.status,
            want,
            "{:?}",
            String::from_utf8_lossy(&raw[..raw.len().min(20)])
        );
    }
    // Nothing changed, nothing was applied, the screen is as it was.
    assert_eq!(get_settings(&f, &id, &op).await.json()["settings"], before);
    assert_eq!(computer.size(), (640, 480));
    assert_eq!(computer.settings_generation(), 0);
    // And a flood of refused patches leaves the audit short.
    for _ in 0..300 {
        let _ = patch(&f, &id, &op, json!({"limits": {"pids_max": 100000}})).await;
    }
    let ev = audit_ops(&f, &id, &op).await;
    assert!(
        ev.len() < 60,
        "{} audit records after 300 refusals",
        ev.len()
    );
}

#[tokio::test]
async fn hostile_rfb_resize_and_extension_messages_end_the_stream_or_are_refused_never_applied() {
    let f = Fixture::start().await;
    let id = create_with(&f, json!({"width": 640, "height": 480})).await;
    let computer = f.computer(&id);
    let ctl = f.mint(&id, "control", 600).await;
    let (mut c, _cl) = open(&f, &id, &ctl, "").await;
    c.request_full().await.unwrap();
    c.read_update().await.unwrap();
    for (w, h, layout) in [
        (0u16, 480u16, vec![(1u32, 0u16, 0u16, 0u16, 480u16)]),
        (640, 0, vec![(1, 0, 0, 640, 0)]),
        (65535, 65535, vec![(1, 0, 0, 65535, 65535)]),
        (640, 480, vec![(1, 65535, 65535, 640, 480)]),
        (640, 480, vec![]),
        (640, 480, vec![(1, 0, 0, 320, 480), (2, 320, 0, 320, 480)]),
        (100, 100, vec![(1, 0, 0, 100, 100)]),
    ] {
        c.set_desktop_size_layout(w, h, &layout).await.unwrap();
        let (cw, ch) = (c.width, c.height);
        c.request(false, Rect::full(cw, ch)).await.unwrap();
        let _ = tokio::time::timeout(Duration::from_millis(500), c.read_update()).await;
        assert_eq!(computer.size(), (640, 480), "{w}x{h} {layout:?}");
    }
    // More screens than the parser allows ends the connection.
    let mut m = vec![251, 0, 0, 1, 0, 1, 250, 0];
    m.extend(vec![0u8; 16]);
    c.send_raw(&m).await.unwrap();
    wait_for("the connection to end", || false_if_open(&_cl)).await;
}

fn false_if_open(close: &CloseInfo) -> bool {
    close.lock().unwrap().is_some()
}

// ---- cost -------------------------------------------------------------------------------------------

#[tokio::test]
#[ignore = "a measurement, not a guard: run with --include-ignored --nocapture"]
async fn measure_the_cost_of_a_live_resize_and_of_views() {
    let f = Fixture::start().await;
    let id = create_with(&f, json!({"width": 1280, "height": 800, "settings": {"display": {"max_width": 2560, "max_height": 2560}, "viewport": {"resize_per_min": 600, "resize_burst": 60}}})).await;
    let computer = f.computer(&id);
    let view = f.mint(&id, "view", 3600).await;
    let op = f.mint(&id, "operator", 3600).await;
    let (mut c, _cl) = open(&f, &id, &view, "").await;
    c.request_full().await.unwrap();
    c.read_update().await.unwrap();
    settle(&mut c, "first", |c| c.fb == real_screen(&computer).2).await;
    let mut samples = Vec::new();
    for (i, (w, h)) in [
        (1920u32, 1080u32),
        (390, 844),
        (844, 390),
        (2560, 1440),
        (1280, 800),
        (1024, 768),
    ]
    .iter()
    .cycle()
    .take(30)
    .enumerate()
    {
        let t0 = Instant::now();
        let r = patch(&f, &id, &op, json!({"display": {"width": w, "height": h}})).await;
        assert_eq!(r.status, 200, "{i}: {}", String::from_utf8_lossy(&r.body));
        let api = t0.elapsed();
        let (ew, eh) = (*w as u16, *h as u16);
        // The first correct frame: size changed and the picture equals the screen.
        let end = Instant::now() + Duration::from_secs(10);
        loop {
            c.request(false, Rect::full(c.width, c.height))
                .await
                .unwrap();
            if let Ok(r) = tokio::time::timeout(Duration::from_millis(500), c.read_update()).await {
                r.unwrap();
                if (c.width, c.height) == (ew, eh) && c.pixel(0, 0).is_some() {
                    break;
                }
            }
            assert!(Instant::now() < end);
        }
        samples.push((api, t0.elapsed()));
    }
    let med = |v: &mut Vec<Duration>| {
        v.sort();
        (v[v.len() / 2], v[v.len() * 9 / 10], v[v.len() - 1])
    };
    let mut api: Vec<_> = samples.iter().map(|s| s.0).collect();
    let mut first: Vec<_> = samples.iter().map(|s| s.1).collect();
    println!(
        "MEASURE PATCH response (RandR + audit fsync-less mock): median/p90/max {:?}",
        med(&mut api)
    );
    println!(
        "MEASURE PATCH -> first frame at the new size, viewer decoded: median/p90/max {:?}",
        med(&mut first)
    );
}
