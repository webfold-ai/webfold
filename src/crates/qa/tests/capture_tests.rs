//! Capture backends: in-process webfold rendering and the CDP client (against a scripted mock
//! endpoint and against webfold's own CDP server).

use base64::Engine as _;
use futures_util::{SinkExt, StreamExt};
use image::Rgba;
use serde_json::{json, Value};
use std::sync::{Arc, Mutex};
use tokio::net::TcpListener;
use tokio_tungstenite::tungstenite::Message;
use webfold_qa::capture::cdp::CdpBackend;
use webfold_qa::capture::inprocess::WebfoldBackend;
use webfold_qa::capture::serve::StaticServer;
use webfold_qa::capture::{CaptureBackend, CaptureError, CaptureRequest, Viewport};

fn vp(w: u32, h: u32) -> Viewport {
    Viewport {
        name: "t".into(),
        width: w,
        height: h,
    }
}

fn write_page(dir: &std::path::Path, name: &str, body: &str) -> String {
    let p = dir.join(name);
    std::fs::write(&p, body).unwrap();
    url::Url::from_file_path(&p).unwrap().to_string()
}

const RED_BOX: &str = r#"<html lang="en"><head><title>t</title></head><body style="margin:0">
<div style="background:#ff0000;width:100px;height:50px"></div></body></html>"#;

#[tokio::test]
async fn webfold_backend_renders_a_local_file_to_the_requested_viewport() {
    let dir = tempfile::tempdir().unwrap();
    let url = write_page(dir.path(), "a.html", RED_BOX);
    let out = WebfoldBackend::new()
        .capture(&CaptureRequest::new(url, vp(320, 200)))
        .await
        .unwrap();
    assert_eq!(out.image.dimensions(), (320, 200));
    assert_eq!(out.backend, "webfold");
    assert!(out.html.as_deref().unwrap().contains("#ff0000"));
    // The page paints at least one pure-red pixel and leaves white elsewhere.
    let reds = out
        .image
        .pixels()
        .filter(|p| **p == Rgba([255, 0, 0, 255]))
        .count();
    let whites = out
        .image
        .pixels()
        .filter(|p| **p == Rgba([255, 255, 255, 255]))
        .count();
    assert!(reds > 0, "expected the red box to be painted");
    assert!(whites > 0);
    // Honest warnings: locale is not emulated by this backend.
    assert!(
        out.warnings.iter().any(|w| w.contains("locale")),
        "{:?}",
        out.warnings
    );
}

#[tokio::test]
async fn webfold_backend_output_is_deterministic() {
    let dir = tempfile::tempdir().unwrap();
    let url = write_page(dir.path(), "a.html", RED_BOX);
    let b = WebfoldBackend::new();
    let a1 = b
        .capture(&CaptureRequest::new(url.clone(), vp(200, 100)))
        .await
        .unwrap();
    let a2 = b
        .capture(&CaptureRequest::new(url, vp(200, 100)))
        .await
        .unwrap();
    assert_eq!(a1.image.as_raw(), a2.image.as_raw());
}

#[tokio::test]
async fn webfold_full_page_grows_with_content_and_is_capped() {
    let dir = tempfile::tempdir().unwrap();
    let many: String = (0..80)
        .map(|i| format!("<div style=\"background:#00ff00;height:40px\">row {i}</div>"))
        .collect();
    let url = write_page(
        dir.path(),
        "long.html",
        &format!("<html><body style=\"margin:0\">{many}</body></html>"),
    );
    let b = WebfoldBackend::new();

    let viewport_only = b
        .capture(&CaptureRequest::new(url.clone(), vp(300, 200)))
        .await
        .unwrap();
    assert_eq!(viewport_only.image.dimensions(), (300, 200));

    let mut req = CaptureRequest::new(url.clone(), vp(300, 200));
    req.full_page = true;
    let full = b.capture(&req).await.unwrap();
    // 80 rows of 40 CSS px: the capture is exactly the content height.
    assert_eq!(full.image.dimensions(), (300, 3200));
    // The last row is really painted (not a blank extension of the canvas).
    assert_eq!(full.image.get_pixel(290, 3190), &Rgba([0, 255, 0, 255]));

    // Full page at DPR 2 doubles both sides.
    let mut hi = req.clone();
    hi.scale = 2.0;
    assert_eq!(
        b.capture(&hi).await.unwrap().image.dimensions(),
        (600, 6400)
    );

    req.max_full_page_height = 500;
    let capped = b.capture(&req).await.unwrap();
    assert_eq!(capped.image.dimensions(), (300, 500));

    // A page shorter than the viewport still yields at least the viewport.
    let short = write_page(
        dir.path(),
        "short.html",
        "<html><body style=\"margin:0\"><p>hi</p></body></html>",
    );
    let mut s_req = CaptureRequest::new(short, vp(300, 200));
    s_req.full_page = true;
    assert_eq!(
        b.capture(&s_req).await.unwrap().image.dimensions(),
        (300, 200)
    );
}

/// 100x50 CSS-px red box on a white page, with the dark scheme turned black.
const THEMED: &str = r#"<html lang="en"><head><title>t</title><style>
body{margin:0;background:#ffffff}
.box{background:#ff0000;width:100px;height:50px}
@media (prefers-color-scheme: dark){ body{background:#000000} }
@media (min-width: 400px){ .box{background:#0000ff} }
</style></head><body><div class="box"></div></body></html>"#;

fn count(img: &image::RgbaImage, c: Rgba<u8>) -> usize {
    img.pixels().filter(|p| **p == c).count()
}

#[tokio::test]
async fn webfold_honours_device_pixel_ratio() {
    let dir = tempfile::tempdir().unwrap();
    let url = write_page(dir.path(), "a.html", RED_BOX);
    let b = WebfoldBackend::new();
    let one = b
        .capture(&CaptureRequest::new(url.clone(), vp(100, 80)))
        .await
        .unwrap();
    let mut req = CaptureRequest::new(url, vp(100, 80));
    req.scale = 2.0;
    let two = b.capture(&req).await.unwrap();
    assert_eq!(one.image.dimensions(), (100, 80));
    assert_eq!(two.image.dimensions(), (200, 160), "viewport * DPR");
    let red = Rgba([255, 0, 0, 255]);
    // The 100x50 CSS box is 4x the device pixels at DPR 2.
    assert_eq!(count(&one.image, red), 100 * 50);
    assert_eq!(count(&two.image, red), 200 * 100);
    assert!(
        !two.warnings.iter().any(|w| w.contains("scale")),
        "DPR is honoured, so no scale warning: {:?}",
        two.warnings
    );
}

#[tokio::test]
async fn webfold_emulates_prefers_color_scheme_and_viewport_width_media() {
    let dir = tempfile::tempdir().unwrap();
    let url = write_page(dir.path(), "t.html", THEMED);
    let b = WebfoldBackend::new();
    let white = Rgba([255, 255, 255, 255]);
    let black = Rgba([0, 0, 0, 255]);

    let light = b
        .capture(&CaptureRequest::new(url.clone(), vp(300, 100)))
        .await
        .unwrap();
    assert_eq!(light.image.get_pixel(250, 90), &white);
    assert_eq!(light.image.get_pixel(10, 10), &Rgba([255, 0, 0, 255]));

    let mut req = CaptureRequest::new(url.clone(), vp(300, 100));
    req.theme = "dark".into();
    let dark = b.capture(&req).await.unwrap();
    assert_eq!(dark.image.get_pixel(250, 90), &black, "dark scheme applied");
    assert!(
        !dark.warnings.iter().any(|w| w.contains("theme")),
        "{:?}",
        dark.warnings
    );

    // `min-width: 400px` is evaluated against the emulated viewport, not a fixed default.
    let wide = b
        .capture(&CaptureRequest::new(url, vp(500, 100)))
        .await
        .unwrap();
    assert_eq!(wide.image.get_pixel(10, 10), &Rgba([0, 0, 255, 255]));
}

#[tokio::test]
async fn webfold_theme_attribute_and_unknown_themes_are_reported() {
    let dir = tempfile::tempdir().unwrap();
    let url = write_page(dir.path(), "a.html", RED_BOX);

    // A theme name that is neither light nor dark cannot be emulated: reported, not faked.
    let mut req = CaptureRequest::new(url.clone(), vp(100, 100));
    req.theme = "sepia".into();
    let out = WebfoldBackend::new().capture(&req).await.unwrap();
    assert!(
        out.warnings
            .iter()
            .any(|w| w.contains("theme 'sepia' is not light/dark")),
        "{:?}",
        out.warnings
    );

    // With theme_attribute the attribute lands on <html>.
    req.theme = "dark".into();
    let backend = WebfoldBackend {
        theme_attribute: Some("data-theme".into()),
        ..WebfoldBackend::default()
    };
    let out = backend.capture(&req).await.unwrap();
    assert!(out.html.as_deref().unwrap().contains("data-theme=\"dark\""));
    assert!(!out.warnings.iter().any(|w| w.contains("theme")));
}

#[tokio::test]
async fn webfold_paints_gradients_and_rounded_corners() {
    let dir = tempfile::tempdir().unwrap();
    let url = write_page(
        dir.path(),
        "g.html",
        r#"<html><body style="margin:0;background:#fff">
<div style="width:100px;height:40px;background:linear-gradient(to right,#000000,#ffffff)"></div>
<div style="width:100px;height:40px;background:#ff0000;border-radius:20px"></div>
</body></html>"#,
    );
    let out = WebfoldBackend::new()
        .capture(&CaptureRequest::new(url, vp(120, 100)))
        .await
        .unwrap();
    // Gradient: a left-to-right ramp, so the middle row is monotonically brighter.
    let row: Vec<u8> = (0..100).map(|x| out.image.get_pixel(x, 20)[0]).collect();
    assert!(row[0] < 10 && row[99] > 245, "{row:?}");
    assert!(row.windows(2).all(|w| w[0] <= w[1]), "{row:?}");
    // Radius: the top-left corner of the second box (y = 40) stays page-white while its centre
    // is red.
    assert_eq!(out.image.get_pixel(1, 41), &Rgba([255, 255, 255, 255]));
    assert_eq!(out.image.get_pixel(50, 60), &Rgba([255, 0, 0, 255]));
    assert!(
        out.warnings.iter().all(|w| w.starts_with("locale")),
        "supported paint features must not warn: {:?}",
        out.warnings
    );
}

#[tokio::test]
async fn webfold_warns_about_what_it_still_cannot_do() {
    let dir = tempfile::tempdir().unwrap();
    let url = write_page(
        dir.path(),
        "w.html",
        r#"<html><head><link rel="stylesheet" href="site.css"><script>document.title='x'</script></head>
<body><img src="logo.png" width="10" height="10"></body></html>"#,
    );
    let out = WebfoldBackend::new()
        .capture(&CaptureRequest::new(url, vp(100, 100)))
        .await
        .unwrap();
    let has = |needle: &str| out.warnings.iter().any(|w| w.contains(needle));
    assert!(has("JavaScript is not executed"), "{:?}", out.warnings);
    assert!(has("external stylesheets"), "{:?}", out.warnings);
    assert!(has("image(s) not rendered"), "{:?}", out.warnings);
    assert!(has("locale"), "{:?}", out.warnings);
}

/// The a11y audit must judge the same emulated medium as the screenshot. `out.html` is what
/// `visual run` hands to `audit_rendered`.
#[tokio::test]
async fn webfold_audit_html_reflects_the_emulated_medium() {
    use webfold_qa::agent::rendered::audit_rendered;
    let dir = tempfile::tempdir().unwrap();
    // Dark scheme: white text on a white page. Narrow viewport: a 10x10 button.
    let url = write_page(
        dir.path(),
        "a.html",
        r#"<html lang="en"><head><title>t</title><style>
body{margin:0;background:#ffffff;color:#000000}
button{width:80px;height:40px}
@media (prefers-color-scheme: dark){ p{color:#ffffff;background:#ffffff} }
@media (max-width: 400px){ button{width:10px;height:10px} }
</style></head><body><p>Hello there</p><button id="go">Go</button></body></html>"#,
    );
    let b = WebfoldBackend::new();
    let rules = |html: &str, w: i64| -> Vec<String> {
        let mut r: Vec<String> = audit_rendered(html, w, 600, None)
            .violations
            .into_iter()
            .map(|v| v.rule)
            .collect();
        r.sort();
        r.dedup();
        r
    };

    let light_wide = b
        .capture(&CaptureRequest::new(url.clone(), vp(800, 600)))
        .await
        .unwrap();
    let r = rules(light_wide.html.as_deref().unwrap(), 800);
    assert!(!r.contains(&"WCAG-1.4.3".to_string()), "{r:?}");
    assert!(!r.contains(&"WCAG-2.5.8".to_string()), "{r:?}");

    let mut dark_req = CaptureRequest::new(url.clone(), vp(800, 600));
    dark_req.theme = "dark".into();
    let dark = b.capture(&dark_req).await.unwrap();
    let r = rules(dark.html.as_deref().unwrap(), 800);
    assert!(
        r.contains(&"WCAG-1.4.3".to_string()),
        "dark contrast: {r:?}"
    );
    assert!(!r.contains(&"WCAG-2.5.8".to_string()), "{r:?}");

    let narrow = b
        .capture(&CaptureRequest::new(url, vp(300, 600)))
        .await
        .unwrap();
    let r = rules(narrow.html.as_deref().unwrap(), 300);
    assert!(
        r.contains(&"WCAG-2.5.8".to_string()),
        "narrow target: {r:?}"
    );
    assert!(!r.contains(&"WCAG-1.4.3".to_string()), "{r:?}");
}

#[tokio::test]
async fn webfold_media_flattening_ignores_braces_in_strings_and_comments() {
    let dir = tempfile::tempdir().unwrap();
    // The dark block contains `}` inside a string, a data: URL and a comment. If the scanner
    // ends the block at the first `}`, the final `.box` rule escapes the block and the box
    // is green in the light scheme too.
    let url = write_page(
        dir.path(),
        "b.html",
        r#"<html><head><style>
body{margin:0;background:#ffffff}
.box{width:50px;height:50px;background:#ff0000}
@media (prefers-color-scheme: dark){
  .x::before{content:"}"}
  .y{background:url("data:image/svg+xml;utf8,<svg>}</svg>")}
  /* } still a comment */
  .box{background:#00ff00}
}
</style></head><body><div class="box"></div></body></html>"#,
    );
    let b = WebfoldBackend::new();
    let light = b
        .capture(&CaptureRequest::new(url.clone(), vp(100, 100)))
        .await
        .unwrap();
    assert_eq!(light.image.get_pixel(5, 5), &Rgba([255, 0, 0, 255]));
    let mut req = CaptureRequest::new(url, vp(100, 100));
    req.theme = "dark".into();
    let dark = b.capture(&req).await.unwrap();
    assert_eq!(dark.image.get_pixel(5, 5), &Rgba([0, 255, 0, 255]));
}

fn png_data_url(w: u32, h: u32, c: Rgba<u8>) -> String {
    format!("data:image/png;base64,{}", png_b64(w, h, c))
}

#[tokio::test]
async fn webfold_full_page_covers_intrinsically_sized_data_images() {
    let dir = tempfile::tempdir().unwrap();
    // No width/height attributes: the height comes from the decoded image alone.
    let url = write_page(
        dir.path(),
        "img.html",
        &format!(
            r#"<html><body style="margin:0;background:#ffffff"><img src="{}"></body></html>"#,
            png_data_url(40, 900, Rgba([0, 0, 255, 255]))
        ),
    );
    let mut req = CaptureRequest::new(url, vp(100, 200));
    req.full_page = true;
    let out = WebfoldBackend::new().capture(&req).await.unwrap();
    assert!(out.image.height() >= 900, "{:?}", out.image.dimensions());
    assert_eq!(out.image.get_pixel(5, 895), &Rgba([0, 0, 255, 255]));
}

#[tokio::test]
async fn webfold_unknown_theme_does_not_resolve_to_the_light_scheme() {
    let dir = tempfile::tempdir().unwrap();
    let url = write_page(
        dir.path(),
        "sepia.html",
        r#"<html><head><style>
body{margin:0}
html[data-theme=sepia] body{background:#c8a064}
@media (prefers-color-scheme: light){ html[data-theme] body{background:#ffffff} }
@media (prefers-color-scheme: dark){ html[data-theme] body{background:#000000} }
</style></head><body><p>x</p></body></html>"#,
    );
    let backend = WebfoldBackend {
        theme_attribute: Some("data-theme".into()),
        ..WebfoldBackend::default()
    };
    let mut req = CaptureRequest::new(url, vp(100, 100));
    req.theme = "sepia".into();
    let out = backend.capture(&req).await.unwrap();
    assert_eq!(
        out.image.get_pixel(90, 90),
        &Rgba([0xc8, 0xa0, 0x64, 255]),
        "the sepia rule must not be overridden by a flattened light-scheme rule"
    );
    assert!(
        out.warnings
            .iter()
            .any(|w| w.contains("theme 'sepia' is not light/dark")),
        "{:?}",
        out.warnings
    );
}

#[tokio::test]
async fn webfold_backend_rejects_bad_requests_with_typed_errors() {
    let b = WebfoldBackend::new();
    assert!(matches!(
        b.capture(&CaptureRequest::new(
            "file:///definitely/not/here.html",
            vp(10, 10)
        ))
        .await,
        Err(CaptureError::Io(_))
    ));
    assert!(matches!(
        b.capture(&CaptureRequest::new("ftp://x/y", vp(10, 10)))
            .await,
        Err(CaptureError::Unsupported(_))
    ));
    assert!(matches!(
        b.capture(&CaptureRequest::new("file:///x.html", vp(0, 10)))
            .await,
        Err(CaptureError::InvalidRequest(_))
    ));
    let mut bad_scale = CaptureRequest::new("file:///x.html", vp(10, 10));
    bad_scale.scale = f64::NAN;
    assert!(matches!(
        b.capture(&bad_scale).await,
        Err(CaptureError::InvalidRequest(_))
    ));
    assert!(matches!(
        b.capture(&CaptureRequest::new("", vp(10, 10))).await,
        Err(CaptureError::InvalidRequest(_))
    ));
}

#[tokio::test]
async fn webfold_backend_fetches_http_when_loopback_is_allowed_and_reports_status() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("index.html"), RED_BOX).unwrap();
    let srv = StaticServer::start(dir.path(), "127.0.0.1:0".parse().unwrap())
        .await
        .unwrap();
    let backend = WebfoldBackend {
        allow_loopback: true,
        ..WebfoldBackend::default()
    };

    let ok = backend
        .capture(&CaptureRequest::new(
            format!("{}/index.html", srv.base_url("127.0.0.1")),
            vp(120, 80),
        ))
        .await
        .unwrap();
    assert_eq!(ok.network.len(), 1);
    assert_eq!(ok.network[0].status, Some(200));
    assert!(ok.image.pixels().any(|p| *p == Rgba([255, 0, 0, 255])));

    let missing = backend
        .capture(&CaptureRequest::new(
            format!("{}/nope.html", srv.base_url("127.0.0.1")),
            vp(120, 80),
        ))
        .await;
    match missing {
        Err(CaptureError::Fetch(m)) => assert!(m.contains("404"), "{m}"),
        other => panic!("expected Fetch error, got {other:?}"),
    }
}

// ---------------------------------------------------------------------------------------------
// CDP client against a scripted endpoint
// ---------------------------------------------------------------------------------------------

type Log = Arc<Mutex<Vec<(String, Value, Option<String>)>>>;

fn png_b64(w: u32, h: u32, c: Rgba<u8>) -> String {
    let img = image::RgbaImage::from_pixel(w, h, c);
    let mut buf = std::io::Cursor::new(Vec::new());
    img.write_to(&mut buf, image::ImageFormat::Png).unwrap();
    base64::engine::general_purpose::STANDARD.encode(buf.into_inner())
}

/// Starts a one-connection mock CDP browser endpoint. `honour_viewport` makes screenshots
/// match the device-metrics override; otherwise they stay 640x480 (like a server that ignores it).
async fn mock_cdp(honour_viewport: bool, fail_navigation: bool) -> (String, Log) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let log: Log = Arc::new(Mutex::new(Vec::new()));
    let log2 = log.clone();
    tokio::spawn(async move {
        let (stream, _) = listener.accept().await.unwrap();
        let mut ws = tokio_tungstenite::accept_async(stream).await.unwrap();
        let (mut vw, mut vh) = (640u32, 480u32);
        while let Some(Ok(msg)) = ws.next().await {
            let Message::Text(t) = msg else { continue };
            let req: Value = serde_json::from_str(&t).unwrap();
            let id = req["id"].clone();
            let method = req["method"].as_str().unwrap().to_string();
            let params = req["params"].clone();
            let session = req["sessionId"].as_str().map(str::to_string);
            log2.lock()
                .unwrap()
                .push((method.clone(), params.clone(), session.clone()));
            let sid = |v: Value| -> Value {
                let mut v = v;
                if let Some(s) = &session {
                    v["sessionId"] = json!(s);
                }
                v
            };
            let result = match method.as_str() {
                "Target.createTarget" => json!({"targetId": "T1"}),
                "Target.attachToTarget" => json!({"sessionId": "S1"}),
                "Emulation.setDeviceMetricsOverride" => {
                    if honour_viewport {
                        vw = (params["width"].as_f64().unwrap()
                            * params["deviceScaleFactor"].as_f64().unwrap())
                            as u32;
                        vh = (params["height"].as_f64().unwrap()
                            * params["deviceScaleFactor"].as_f64().unwrap())
                            as u32;
                    }
                    json!({})
                }
                "Page.navigate" => {
                    if fail_navigation {
                        json!({"frameId": "F", "errorText": "net::ERR_NAME_NOT_RESOLVED"})
                    } else {
                        ws.send(Message::text(sid(json!({"method":"Runtime.consoleAPICalled","params":{"type":"error","args":[{"value":"mock console error"}]}})).to_string())).await.unwrap();
                        ws.send(Message::text(sid(json!({"method":"Network.requestWillBeSent","params":{"requestId":"r1","request":{"url":params["url"],"method":"GET"}}})).to_string())).await.unwrap();
                        ws.send(Message::text(sid(json!({"method":"Network.responseReceived","params":{"requestId":"r1","response":{"status":200,"mimeType":"text/html"}}})).to_string())).await.unwrap();
                        ws.send(Message::text(
                            sid(json!({"method":"Page.loadEventFired","params":{"timestamp":1.0}}))
                                .to_string(),
                        ))
                        .await
                        .unwrap();
                        json!({"frameId": "F"})
                    }
                }
                "Page.getLayoutMetrics" => json!({"cssContentSize": {"width": vw, "height": 2000}}),
                "Page.captureScreenshot" => {
                    let (w, h) = match params.get("clip") {
                        Some(c) => (
                            c["width"].as_f64().unwrap() as u32,
                            c["height"].as_f64().unwrap() as u32,
                        ),
                        None => (vw, vh),
                    };
                    json!({"data": png_b64(w, h, Rgba([10, 20, 30, 255]))})
                }
                "Runtime.evaluate" => {
                    json!({"result": {"type": "string", "value": "<html><body>mock</body></html>"}})
                }
                "Emulation.setLocaleOverride" => {
                    let err = json!({"id": id, "error": {"code": -32601, "message": "locale unsupported"}});
                    ws.send(Message::text(err.to_string())).await.unwrap();
                    continue;
                }
                _ => json!({}),
            };
            ws.send(Message::text(
                json!({"id": id, "result": result}).to_string(),
            ))
            .await
            .unwrap();
        }
    });
    (format!("ws://{addr}/devtools/browser/mock"), log)
}

fn methods(log: &Log) -> Vec<String> {
    log.lock()
        .unwrap()
        .iter()
        .map(|(m, _, _)| m.clone())
        .collect()
}

#[tokio::test]
async fn cdp_backend_drives_the_protocol_and_collects_logs() {
    let (endpoint, log) = mock_cdp(true, false).await;
    let mut req = CaptureRequest::new("http://example.test/page", vp(375, 667));
    req.theme = "dark".into();
    req.scale = 2.0;
    let out = CdpBackend::new(endpoint).capture(&req).await.unwrap();

    // Screenshot honours viewport * scale because the mock does.
    assert_eq!(out.image.dimensions(), (750, 1334));
    assert_eq!(out.html.as_deref(), Some("<html><body>mock</body></html>"));
    assert_eq!(out.console[0].level, "error");
    assert_eq!(out.console[0].text, "mock console error");
    assert_eq!(out.network[0].status, Some(200));
    assert_eq!(out.network[0].url, "http://example.test/page");
    assert_eq!(out.backend, "cdp");
    // The unsupported locale override is a warning, not a failure.
    assert!(
        out.warnings
            .iter()
            .any(|w| w.contains("Emulation.setLocaleOverride")),
        "{:?}",
        out.warnings
    );
    // No "viewport ignored" warning when the endpoint honoured it.
    assert!(
        !out.warnings.iter().any(|w| w.contains("ignored")),
        "{:?}",
        out.warnings
    );

    let m = methods(&log);
    let pos = |name: &str| {
        m.iter()
            .position(|x| x == name)
            .unwrap_or_else(|| panic!("{name} missing from {m:?}"))
    };
    assert!(pos("Target.createTarget") < pos("Target.attachToTarget"));
    assert!(pos("Target.attachToTarget") < pos("Emulation.setDeviceMetricsOverride"));
    assert!(pos("Emulation.setDeviceMetricsOverride") < pos("Page.navigate"));
    assert!(pos("Page.navigate") < pos("Page.captureScreenshot"));
    assert!(m.contains(&"Target.closeTarget".to_string()));

    let entries = log.lock().unwrap().clone();
    let get = |name: &str| entries.iter().find(|(m, _, _)| m == name).cloned().unwrap();
    let (_, metrics, sess) = get("Emulation.setDeviceMetricsOverride");
    assert_eq!(metrics["width"], 375);
    assert_eq!(metrics["height"], 667);
    assert_eq!(metrics["deviceScaleFactor"], 2.0);
    assert_eq!(metrics["mobile"], false);
    assert_eq!(
        sess.as_deref(),
        Some("S1"),
        "page commands carry the flattened session id"
    );
    let (_, media, _) = get("Emulation.setEmulatedMedia");
    assert_eq!(
        media["features"][0],
        json!({"name": "prefers-color-scheme", "value": "dark"})
    );
    let (_, nav, _) = get("Page.navigate");
    assert_eq!(nav["url"], "http://example.test/page");
    let (_, shot, _) = get("Page.captureScreenshot");
    assert_eq!(shot["format"], "png");
    assert!(shot.get("clip").is_none(), "viewport capture has no clip");
}

#[tokio::test]
async fn cdp_full_page_requests_the_content_height_and_respects_the_cap() {
    let (endpoint, log) = mock_cdp(true, false).await;
    let mut req = CaptureRequest::new("http://example.test/", vp(400, 300));
    req.full_page = true;
    req.max_full_page_height = 1200;
    let out = CdpBackend::new(endpoint).capture(&req).await.unwrap();
    // The mock reports a 2000px document; the cap is 1200.
    assert_eq!(out.image.dimensions(), (400, 1200));
    let shot = log
        .lock()
        .unwrap()
        .iter()
        .find(|(m, _, _)| m == "Page.captureScreenshot")
        .cloned()
        .unwrap()
        .1;
    assert_eq!(shot["captureBeyondViewport"], true);
    assert_eq!(shot["clip"]["height"], 1200.0);
}

#[tokio::test]
async fn cdp_warns_when_the_endpoint_ignores_the_viewport() {
    let (endpoint, _log) = mock_cdp(false, false).await;
    let out = CdpBackend::new(endpoint)
        .capture(&CaptureRequest::new("http://example.test/", vp(1280, 720)))
        .await
        .unwrap();
    assert_eq!(out.image.dimensions(), (640, 480));
    assert!(
        out.warnings
            .iter()
            .any(|w| w.contains("640x480") && w.contains("1280x720")),
        "{:?}",
        out.warnings
    );
}

#[tokio::test]
async fn cdp_navigation_error_is_a_typed_error_and_target_is_cleaned_up() {
    let (endpoint, log) = mock_cdp(true, true).await;
    let err = CdpBackend::new(endpoint)
        .capture(&CaptureRequest::new("http://nope.invalid/", vp(100, 100)))
        .await
        .unwrap_err();
    match err {
        CaptureError::Cdp(m) => assert!(m.contains("ERR_NAME_NOT_RESOLVED"), "{m}"),
        other => panic!("expected Cdp error, got {other:?}"),
    }
    assert!(methods(&log).contains(&"Target.closeTarget".to_string()));
}

#[tokio::test]
async fn cdp_connection_problems_are_typed_errors() {
    // Not a ws:// URL.
    assert!(matches!(
        CdpBackend::new("http://127.0.0.1:1")
            .capture(&CaptureRequest::new("http://x/", vp(10, 10)))
            .await,
        Err(CaptureError::InvalidRequest(_))
    ));
    // Nothing listening.
    let l = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = l.local_addr().unwrap().port();
    drop(l);
    assert!(matches!(
        CdpBackend::new(format!("ws://127.0.0.1:{port}"))
            .capture(&CaptureRequest::new("http://x/", vp(10, 10)))
            .await,
        Err(CaptureError::Cdp(_))
    ));
}

#[tokio::test]
async fn cdp_times_out_instead_of_hanging_on_a_silent_endpoint() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        let (stream, _) = listener.accept().await.unwrap();
        let mut ws = tokio_tungstenite::accept_async(stream).await.unwrap();
        while ws.next().await.is_some() {} // never answers
    });
    let mut req = CaptureRequest::new("http://x/", vp(10, 10));
    req.timeout_ms = 300;
    let err = CdpBackend::new(format!("ws://{addr}/devtools/browser/x"))
        .capture(&req)
        .await
        .unwrap_err();
    assert!(matches!(err, CaptureError::Timeout(300)), "{err:?}");
}

// ---------------------------------------------------------------------------------------------
// CDP client against webfold's own CDP server (a real endpoint, not a mock)
// ---------------------------------------------------------------------------------------------

#[tokio::test]
async fn cdp_backend_captures_through_a_real_webfold_cdp_server() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("index.html"), RED_BOX).unwrap();
    std::fs::write(dir.path().join("themed.html"), THEMED).unwrap();
    let site = StaticServer::start(dir.path(), "127.0.0.1:0".parse().unwrap())
        .await
        .unwrap();

    // Let webfold's fetcher reach loopback, then start its CDP server on a free port.
    webfold::fetch::hop_guard::set_destination_policy(
        webfold::fetch::hop_guard::DestinationPolicy { loopback: true },
    );
    let port = {
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        l.local_addr().unwrap().port()
    };
    let addr = format!("127.0.0.1:{port}");
    let server_addr = addr.clone();
    tokio::spawn(async move {
        let _ = webfold::cdp::serve(webfold::engine::Engine::new(), &server_addr).await;
    });
    // Wait for the listener.
    for _ in 0..50 {
        if tokio::net::TcpStream::connect(&addr).await.is_ok() {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    }

    let req = CaptureRequest::new(
        format!("{}/index.html", site.base_url("127.0.0.1")),
        vp(800, 600),
    );
    let out = CdpBackend::new(format!("ws://{addr}"))
        .capture(&req)
        .await
        .unwrap();

    // At the pinned webfold revision the CDP server honours Emulation.setDeviceMetricsOverride
    // (it used to render a fixed 1920x1080): the client must get the requested viewport and
    // must not warn that the override was ignored.
    assert_eq!(out.image.dimensions(), (800, 600));
    assert!(
        !out.warnings.iter().any(|w| w.contains("ignored")),
        "{:?}",
        out.warnings
    );
    assert!(
        out.image.pixels().any(|p| *p == Rgba([255, 0, 0, 255])),
        "red box rendered by webfold"
    );
    // Page HTML: webfold's CDP server answers neither Runtime.evaluate("document...outerHTML")
    // nor DOM.getOuterHTML with markup today. Either it starts to (then it must be the real
    // page) or the backend must say that the audit input is missing.
    match out.html.as_deref() {
        Some(h) => assert!(h.contains("ff0000"), "{h}"),
        None => assert!(
            out.warnings
                .iter()
                .any(|w| w.contains("page HTML unavailable")),
            "{:?}",
            out.warnings
        ),
    }

    // Device pixel ratio and the emulated colour scheme both reach webfold's renderer through
    // the protocol (Emulation.setDeviceMetricsOverride / Emulation.setEmulatedMedia).
    let mut req = CaptureRequest::new(
        format!("{}/themed.html", site.base_url("127.0.0.1")),
        vp(300, 100),
    );
    req.scale = 2.0;
    req.theme = "dark".into();
    let hi = CdpBackend::new(format!("ws://{addr}"))
        .capture(&req)
        .await
        .unwrap();
    assert_eq!(hi.image.dimensions(), (600, 200), "viewport * DPR");
    assert_eq!(hi.image.get_pixel(500, 180), &Rgba([0, 0, 0, 255]), "dark");
}
