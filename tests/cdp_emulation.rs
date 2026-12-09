//! Item 6: Emulation. Per-page viewport / device scale factor / media / locale / touch /
//! script execution, and the screenshot and layout metrics that must follow them.

mod common;
use common::*;
use serde_json::json;

fn doc(head: &str, body: &str) -> String {
    format!("<!doctype html><html><head><title>t</title>{head}</head><body>{body}</body></html>")
}

async fn load(head: &str, body: &str) -> (Cdp, Fixture) {
    let fx = fixture(vec![("/p", "text/html", doc(head, body))]);
    let addr = start_server().await;
    let mut c = Cdp::with_page(addr).await;
    c.page("Page.enable", json!({})).await.unwrap();
    c.page("Runtime.enable", json!({})).await.unwrap();
    c.page("Page.navigate", json!({"url": fx.url("/p")}))
        .await
        .unwrap();
    c.clear_events();
    (c, fx)
}

async fn metrics(w: i64, h: i64, dsf: f64) -> serde_json::Value {
    json!({"width": w, "height": h, "deviceScaleFactor": dsf, "mobile": false})
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn device_metrics_set_the_viewport_script_sees_and_layout_follows() {
    let (mut c, _fx) = load(
        "",
        r#"<div id="b" style="height:10px">block</div><div style="height:3000px">tall</div>"#,
    )
    .await;
    // defaults
    assert_eq!(c.eval_value("window.innerWidth").await, 1920);
    assert_eq!(c.eval_value("window.devicePixelRatio").await, 1);
    c.page(
        "Emulation.setDeviceMetricsOverride",
        metrics(1000, 700, 2.0).await,
    )
    .await
    .unwrap();
    assert_eq!(c.eval_value("window.innerWidth").await, 1000);
    assert_eq!(c.eval_value("window.innerHeight").await, 700);
    assert_eq!(c.eval_value("window.devicePixelRatio").await, 2);
    let wide = {
        let n = c.node("#b").await;
        let q = c
            .page("DOM.getContentQuads", json!({"nodeId": n}))
            .await
            .unwrap();
        q["quads"][0][2].as_f64().unwrap() - q["quads"][0][0].as_f64().unwrap()
    };
    c.page(
        "Emulation.setDeviceMetricsOverride",
        metrics(800, 600, 1.0).await,
    )
    .await
    .unwrap();
    let narrow = {
        let n = c.node("#b").await;
        let q = c
            .page("DOM.getContentQuads", json!({"nodeId": n}))
            .await
            .unwrap();
        q["quads"][0][2].as_f64().unwrap() - q["quads"][0][0].as_f64().unwrap()
    };
    assert_eq!(
        wide - narrow,
        200.0,
        "a block element is as wide as the viewport minus margins"
    );
    // layout metrics report the emulated viewport and the true content height
    let m = c.page("Page.getLayoutMetrics", json!({})).await.unwrap();
    assert_eq!(m["layoutViewport"]["clientWidth"], 800);
    assert_eq!(m["layoutViewport"]["clientHeight"], 600);
    assert_eq!(m["visualViewport"]["clientWidth"], 800);
    assert!(m["contentSize"]["height"].as_i64().unwrap() >= 3000, "{m}");
    assert!(m["contentSize"]["width"].as_i64().unwrap() >= 800);
    assert_eq!(m["cssContentSize"], m["contentSize"]);
    // setVisibleSize and clear
    c.page(
        "Emulation.setVisibleSize",
        json!({"width": 640, "height": 480}),
    )
    .await
    .unwrap();
    assert_eq!(c.eval_value("window.innerWidth").await, 640);
    c.page("Emulation.clearDeviceMetricsOverride", json!({}))
        .await
        .unwrap();
    assert_eq!(c.eval_value("window.innerWidth").await, 1920);
    assert_eq!(
        c.page("Page.getLayoutMetrics", json!({})).await.unwrap()["layoutViewport"]["clientHeight"],
        1080
    );
    // invalid values are protocol errors
    for bad in [
        json!({"width": -1, "height": 10, "deviceScaleFactor": 1}),
        json!({"width": 10, "height": 10, "deviceScaleFactor": 11}),
        json!({"width": 10}),
    ] {
        let e = c
            .page("Emulation.setDeviceMetricsOverride", bad)
            .await
            .unwrap_err();
        assert_eq!(e["code"], -32602);
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn screenshots_follow_the_viewport_scale_clip_and_scroll() {
    let (mut c, _fx) = load(
        "<style>body{margin:0} #far{height:60px;background:#c00}</style>",
        r#"<div style="height:3000px;background:#eee">top</div><div id="far">far</div>"#,
    )
    .await;
    let default = c.shot(json!({"format": "png"})).await.unwrap();
    assert_eq!(png_size(&default), (1920, 1080), "the default viewport");
    assert_eq!(
        c.shot(json!({"format": "png"})).await.unwrap(),
        default,
        "same page, same bytes"
    );
    c.page(
        "Emulation.setDeviceMetricsOverride",
        metrics(400, 300, 1.0).await,
    )
    .await
    .unwrap();
    let small = c.shot(json!({})).await.unwrap();
    assert_eq!(png_size(&small), (400, 300));
    // device scale factor 2 doubles the pixel size (CSS size unchanged)
    c.page(
        "Emulation.setDeviceMetricsOverride",
        metrics(400, 300, 2.0).await,
    )
    .await
    .unwrap();
    assert_eq!(png_size(&c.shot(json!({})).await.unwrap()), (800, 600));
    c.page(
        "Emulation.setDeviceMetricsOverride",
        metrics(400, 300, 1.0).await,
    )
    .await
    .unwrap();
    // fullPage: captureBeyondViewport grows to the content
    let full = c
        .shot(json!({"captureBeyondViewport": true}))
        .await
        .unwrap();
    let (fw, fh) = png_size(&full);
    assert_eq!(fw, 400);
    assert!(fh >= 3060, "full page height {fh}");
    // clip with scale
    let clip = c
        .shot(json!({"clip": {"x": 0, "y": 0, "width": 100, "height": 50, "scale": 2}}))
        .await
        .unwrap();
    assert_eq!(png_size(&clip), (200, 100));
    // the visible viewport follows scrolling
    let top = c.shot(json!({})).await.unwrap();
    let n = c.node("#far").await;
    c.page("DOM.scrollIntoViewIfNeeded", json!({"nodeId": n}))
        .await
        .unwrap();
    let scrolled = c.shot(json!({})).await.unwrap();
    assert_eq!(png_size(&scrolled), (400, 300));
    assert_ne!(scrolled, top, "a scrolled viewport shows different pixels");
    // oversized captures are an error, not a clamp
    c.page(
        "Emulation.setDeviceMetricsOverride",
        metrics(20000, 100, 1.0).await,
    )
    .await
    .unwrap();
    let e = c.shot(json!({})).await.unwrap_err();
    assert_eq!(e["code"], -32000, "{e}");
    assert!(
        e["message"]
            .as_str()
            .unwrap()
            .to_lowercase()
            .contains("large")
            || e["message"].as_str().unwrap().contains("16384"),
        "{e}"
    );
    // an empty clip is an invalid-parameter error
    c.page("Emulation.clearDeviceMetricsOverride", json!({}))
        .await
        .unwrap();
    let e = c
        .shot(json!({"clip": {"x": 0, "y": 0, "width": 0, "height": 10, "scale": 1}}))
        .await
        .unwrap_err();
    assert_eq!(e["code"], -32602, "{e}");
    // jpeg is available too
    let jpg = c
        .shot(json!({"format": "jpeg", "quality": 60}))
        .await
        .unwrap();
    assert_eq!(&jpg[..2], &[0xff, 0xd8]);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn default_background_override_changes_the_pixels_and_transparency() {
    let (mut c, _fx) = load("<style>body{margin:0}</style>", "<p>x</p>").await;
    c.page(
        "Emulation.setDeviceMetricsOverride",
        metrics(64, 48, 1.0).await,
    )
    .await
    .unwrap();
    let white = c.shot(json!({})).await.unwrap();
    c.page(
        "Emulation.setDefaultBackgroundColorOverride",
        json!({"color": {"r": 0, "g": 128, "b": 0, "a": 1}}),
    )
    .await
    .unwrap();
    let green = c.shot(json!({})).await.unwrap();
    c.page(
        "Emulation.setDefaultBackgroundColorOverride",
        json!({"color": {"r": 0, "g": 0, "b": 0, "a": 0}}),
    )
    .await
    .unwrap();
    let clear = c.shot(json!({})).await.unwrap();
    assert!(white != green && green != clear && white != clear);
    c.page("Emulation.setDefaultBackgroundColorOverride", json!({}))
        .await
        .unwrap();
    assert_eq!(
        c.shot(json!({})).await.unwrap(),
        white,
        "clearing the override restores the default"
    );
    let e = c
        .page(
            "Emulation.setDefaultBackgroundColorOverride",
            json!({"color": {"r": 300, "g": 0, "b": 0}}),
        )
        .await
        .unwrap_err();
    assert_eq!(e["code"], -32602);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn emulated_media_reaches_script_and_the_stylesheet() {
    let head = "<style>body{margin:0;background:#fff} @media (prefers-color-scheme: dark){ body{background:#000} } @media print { #p{display:none} } #p{height:20px}</style>";
    let (mut c, _fx) = load(head, r#"<div id="p">print me not</div>"#).await;
    c.page(
        "Emulation.setDeviceMetricsOverride",
        metrics(64, 48, 1.0).await,
    )
    .await
    .unwrap();
    let mq = |q: &str| format!("window.matchMedia(\"{q}\").matches");
    assert_eq!(
        c.eval_value(&mq("(prefers-color-scheme: dark)")).await,
        false
    );
    let light_shot = c.shot(json!({})).await.unwrap();
    let n = c.node("#p").await;
    assert!(c
        .page("DOM.getBoxModel", json!({"nodeId": n}))
        .await
        .is_ok());

    c.page("Emulation.setEmulatedMedia", json!({"media": "", "features": [{"name": "prefers-color-scheme", "value": "dark"}, {"name": "prefers-reduced-motion", "value": "reduce"}]})).await.unwrap();
    assert_eq!(
        c.eval_value(&mq("(prefers-color-scheme: dark)")).await,
        true
    );
    assert_eq!(
        c.eval_value(&mq("(prefers-color-scheme: light)")).await,
        false
    );
    assert_eq!(
        c.eval_value(&mq("(prefers-reduced-motion: reduce)")).await,
        true
    );
    assert_ne!(
        c.shot(json!({})).await.unwrap(),
        light_shot,
        "the @media dark rule reached the rendering"
    );

    // width queries follow the emulated viewport
    c.page(
        "Emulation.setDeviceMetricsOverride",
        metrics(800, 600, 1.0).await,
    )
    .await
    .unwrap();
    assert_eq!(c.eval_value(&mq("(min-width: 900px)")).await, false);
    c.page(
        "Emulation.setDeviceMetricsOverride",
        metrics(1000, 600, 1.0).await,
    )
    .await
    .unwrap();
    assert_eq!(c.eval_value(&mq("(min-width: 900px)")).await, true);

    // print medium: the @media print rule hides #p, in layout and script
    c.page("Emulation.setEmulatedMedia", json!({"media": "print"}))
        .await
        .unwrap();
    assert_eq!(c.eval_value(&mq("print")).await, true);
    assert_eq!(c.eval_value(&mq("screen")).await, false);
    let n = c.node("#p").await;
    let e = c
        .page("DOM.getBoxModel", json!({"nodeId": n}))
        .await
        .unwrap_err();
    assert!(e["message"].as_str().unwrap().contains("box model"), "{e}");
    c.page("Emulation.setEmulatedMedia", json!({"media": ""}))
        .await
        .unwrap();
    assert!(c
        .page("DOM.getBoxModel", json!({"nodeId": n}))
        .await
        .is_ok());
    let bad = c
        .page("Emulation.setEmulatedMedia", json!({"media": "tv"}))
        .await
        .unwrap_err();
    assert_eq!(bad["code"], -32602);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn locale_timezone_touch_and_user_agent_overrides_are_validated_and_visible() {
    let (mut c, _fx) = load("", "<p>x</p>").await;
    c.page("Emulation.setLocaleOverride", json!({"locale": "de-DE"}))
        .await
        .unwrap();
    assert_eq!(c.eval_value("navigator.language").await, "de-DE");
    for bad in ["x", "en_US", "e-", "123"] {
        let e = c
            .page("Emulation.setLocaleOverride", json!({"locale": bad}))
            .await
            .unwrap_err();
        assert!(
            e["message"].as_str().unwrap().contains("Invalid locale"),
            "{bad}: {e}"
        );
    }
    assert_eq!(
        c.eval_value("navigator.language").await,
        "de-DE",
        "a refused override changes nothing"
    );
    c.page(
        "Emulation.setTimezoneOverride",
        json!({"timezoneId": "Europe/Berlin"}),
    )
    .await
    .unwrap();
    for bad in ["Not/A Zone", "berlin", "Europe/"] {
        assert!(
            c.page("Emulation.setTimezoneOverride", json!({"timezoneId": bad}))
                .await
                .is_err(),
            "{bad}"
        );
    }
    c.page(
        "Emulation.setTouchEmulationEnabled",
        json!({"enabled": true, "maxTouchPoints": 5}),
    )
    .await
    .unwrap();
    assert_eq!(c.eval_value("navigator.maxTouchPoints").await, 5);
    assert!(c
        .page(
            "Emulation.setTouchEmulationEnabled",
            json!({"enabled": true, "maxTouchPoints": 99})
        )
        .await
        .is_err());
    c.page(
        "Emulation.setUserAgentOverride",
        json!({"userAgent": "EmuUA/1"}),
    )
    .await
    .unwrap();
    assert_eq!(c.eval_value("navigator.userAgent").await, "EmuUA/1");
    let st = c.page("webfold.getEmulation", json!({})).await.unwrap();
    assert_eq!(st["locale"], "de-DE");
    assert_eq!(st["timezoneId"], "Europe/Berlin");
    assert_eq!(st["touch"], true);
    // cleared by an empty value
    c.page("Emulation.setLocaleOverride", json!({"locale": ""}))
        .await
        .unwrap();
    // back to the browser default, as in Chrome
    assert_eq!(c.eval_value("navigator.language").await, "en-US");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn script_execution_can_be_disabled_for_the_page_but_not_for_the_protocol() {
    let (mut c, fx) = load("", r#"<button id="b" onclick="console.log('clicked')">b</button><script>console.log("page-ran")</script>"#).await;
    c.page(
        "Emulation.setScriptExecutionDisabled",
        json!({"value": true}),
    )
    .await
    .unwrap();
    c.clear_events();
    c.page("Page.navigate", json!({"url": fx.url("/p")}))
        .await
        .unwrap();
    assert!(
        c.console_lines().is_empty(),
        "no page script ran: {:?}",
        c.console_lines()
    );
    c.click("#b").await;
    assert!(
        c.console_lines().is_empty(),
        "no handler ran: {:?}",
        c.console_lines()
    );
    // the DOM is intact and DevTools evaluation still works
    assert_eq!(
        c.eval_value("document.getElementById('b').textContent")
            .await,
        "b"
    );
    c.page(
        "Emulation.setScriptExecutionDisabled",
        json!({"value": false}),
    )
    .await
    .unwrap();
    c.clear_events();
    c.page("Page.navigate", json!({"url": fx.url("/p")}))
        .await
        .unwrap();
    assert_eq!(c.console_lines(), ["page-ran"]);
    c.click("#b").await;
    assert_eq!(c.console_lines(), ["page-ran", "clicked"]);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn geolocation_requires_both_an_override_and_the_permission() {
    let (mut c, fx) = load(
        "",
        r#"<script>navigator.geolocation.getCurrentPosition(function(p){ console.log('lat ' + p.coords.latitude) }, function(e){ console.log('err ' + e.code) })</script>"#,
    )
    .await;
    // override but no permission: the error callback with PERMISSION_DENIED
    c.page(
        "Emulation.setGeolocationOverride",
        json!({"latitude": 52.5, "longitude": 13.4, "accuracy": 10}),
    )
    .await
    .unwrap();
    c.clear_events();
    c.page("Page.navigate", json!({"url": fx.url("/p")}))
        .await
        .unwrap();
    assert_eq!(c.console_lines(), ["err 1"]);
    // granted for the origin: the position is served
    c.call(
        "Browser.grantPermissions",
        json!({"permissions": ["geolocation"], "origin": fx.base}),
    )
    .await
    .unwrap();
    c.clear_events();
    c.page("Page.navigate", json!({"url": fx.url("/p")}))
        .await
        .unwrap();
    assert_eq!(c.console_lines(), ["lat 52.5"]);
    // reset: denied again
    c.call("Browser.resetPermissions", json!({})).await.unwrap();
    c.clear_events();
    c.page("Page.navigate", json!({"url": fx.url("/p")}))
        .await
        .unwrap();
    assert_eq!(c.console_lines(), ["err 1"]);
    // permission but no override: position unavailable (2)
    c.call(
        "Browser.grantPermissions",
        json!({"permissions": ["geolocation"], "origin": fx.base}),
    )
    .await
    .unwrap();
    c.page("Emulation.setGeolocationOverride", json!({}))
        .await
        .unwrap();
    c.clear_events();
    c.page("Page.navigate", json!({"url": fx.url("/p")}))
        .await
        .unwrap();
    assert_eq!(c.console_lines(), ["err 2"]);
    let e = c
        .page(
            "Emulation.setGeolocationOverride",
            json!({"latitude": 95.0, "longitude": 0.0}),
        )
        .await
        .unwrap_err();
    assert_eq!(e["code"], -32602);
}

async fn style_height(c: &mut Cdp, id: &str) -> serde_json::Value {
    c.eval_value(&format!(
        "getComputedStyle(document.getElementById('{id}')).height"
    ))
    .await
}

async fn content_height(c: &mut Cdp) -> i64 {
    let m = c
        .page("Page.getLayoutMetrics", json!({}))
        .await
        .expect("layout metrics");
    m["contentSize"]["height"].as_i64().expect("height")
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_link_media_attribute_follows_the_emulated_medium_everywhere() {
    let html = doc(
        r#"<link rel="stylesheet" media="print" href="/print.css">
           <link rel="stylesheet" media="screen" href="/screen.css">"#,
        r#"<div id="pr"></div><div id="sc"></div>"#,
    );
    let fx = fixture_with(vec![
        Route {
            path: "/p",
            status: 200,
            content_type: "text/html",
            headers: vec![],
            body: html,
        },
        Route {
            path: "/print.css",
            status: 200,
            content_type: "text/css",
            headers: vec![],
            body: "#pr{height:123px}".to_string(),
        },
        Route {
            path: "/screen.css",
            status: 200,
            content_type: "text/css",
            headers: vec![],
            body: "#sc{height:18px}".to_string(),
        },
    ]);
    let addr = start_server().await;
    let mut c = Cdp::with_page(addr).await;
    c.page("Page.enable", json!({})).await.unwrap();
    c.page("Runtime.enable", json!({})).await.unwrap();
    c.page(
        "Emulation.setDeviceMetricsOverride",
        metrics(200, 100, 1.0).await,
    )
    .await
    .unwrap();
    c.page("Page.navigate", json!({"url": fx.url("/p")}))
        .await
        .unwrap();

    // Screen (the default): the print sheet is dropped by computed style AND by layout.
    assert_ne!(style_height(&mut c, "pr").await, json!("123px"));
    assert_eq!(style_height(&mut c, "sc").await, json!("18px"));
    assert_eq!(content_height(&mut c).await, 100);

    // Print emulation: the print sheet applies, the screen one does not, in both views.
    c.page("Emulation.setEmulatedMedia", json!({"media": "print"}))
        .await
        .unwrap();
    assert_eq!(style_height(&mut c, "pr").await, json!("123px"));
    assert_ne!(style_height(&mut c, "sc").await, json!("18px"));
    assert_eq!(content_height(&mut c).await, 139);
}
