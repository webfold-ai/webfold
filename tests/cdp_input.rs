//! Item 4: Input domain over a real WebSocket. Mouse, wheel, touch and keyboard events reach
//! page JS through the engine and change real state: focus, form values, checked state,
//! selection, scroll position and navigation.

mod common;
use common::*;
use serde_json::json;

fn page(body: &str) -> String {
    format!("<!doctype html><html><head><title>t</title></head><body>{body}</body></html>")
}

async fn load(body: &str) -> (Cdp, Fixture) {
    let fx = fixture(vec![
        ("/p", "text/html", page(body)),
        (
            "/results",
            "text/html",
            page("<p id=\"results\">results page</p>"),
        ),
        (
            "/other",
            "text/html",
            page("<p id=\"other\">other page</p>"),
        ),
        ("/dir/leaf", "text/html", page("<p id=\"leaf\">leaf</p>")),
    ]);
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

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_click_runs_listeners_in_browser_order_and_focuses_the_target() {
    let (mut c, _fx) = load(
        r#"<button id="b" onmousedown="console.log('down')" onmouseup="console.log('up')" onclick="console.log('click')">B</button><input id="i" onfocus="console.log('focus-i')" onclick="console.log('click-i')"><div id="wrap" onclick="console.log('wrap-click')"><span id="inner">in</span></div>"#,
    )
    .await;
    c.click("#b").await;
    assert_eq!(c.console_lines(), ["down", "up", "click"]);
    assert_eq!(c.eval_value("document.activeElement.id").await, "b");
    // clicking an input focuses it and fires focus
    c.clear_events();
    c.click("#i").await;
    assert_eq!(c.console_lines(), ["focus-i", "click-i"]);
    assert_eq!(c.eval_value("document.activeElement.id").await, "i");
    // the click bubbles to an ancestor's handler
    c.clear_events();
    c.click("#inner").await;
    assert_eq!(c.console_lines(), ["wrap-click"]);
    // clicking a non-focusable area blurs the active element
    assert_eq!(
        c.eval_value("document.activeElement.id").await,
        "",
        "focus moved off the input"
    );
    // a miss (press and release on different elements) is not a click
    c.clear_events();
    let (bx, by) = c.center("#b").await;
    let (ix, iy) = c.center("#i").await;
    c.mouse("mousePressed", bx, by, "left", 1).await;
    c.mouse("mouseReleased", ix, iy, "left", 1).await;
    assert!(
        !c.console_lines().iter().any(|l| l.starts_with("click")),
        "press and release on different elements is not a click: {:?}",
        c.console_lines()
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn mouse_moves_drive_hover_events_and_double_and_right_clicks_are_distinct() {
    let (mut c, _fx) = load(
        r#"<div id="a" style="width:100px;height:40px" onmouseover="console.log('over-a')" onmouseout="console.log('out-a')" onmouseenter="console.log('enter-a')" ondblclick="console.log('dbl-a')" oncontextmenu="console.log('ctx-a')">A</div><div id="b" style="width:100px;height:40px" onmouseover="console.log('over-b')">B</div>"#,
    )
    .await;
    let (ax, ay) = c.center("#a").await;
    let (bx, by) = c.center("#b").await;
    c.mouse("mouseMoved", ax, ay, "none", 0).await;
    assert_eq!(c.console_lines(), ["over-a", "enter-a"]);
    c.clear_events();
    c.mouse("mouseMoved", bx, by, "none", 0).await;
    assert_eq!(c.console_lines(), ["out-a", "over-b"]);
    c.clear_events();
    c.mouse("mousePressed", ax, ay, "left", 1).await;
    c.mouse("mouseReleased", ax, ay, "left", 1).await;
    c.mouse("mousePressed", ax, ay, "left", 2).await;
    c.mouse("mouseReleased", ax, ay, "left", 2).await;
    assert!(
        c.console_lines().contains(&"dbl-a".to_string()),
        "{:?}",
        c.console_lines()
    );
    c.clear_events();
    c.mouse("mousePressed", ax, ay, "right", 1).await;
    c.mouse("mouseReleased", ax, ay, "right", 1).await;
    assert!(
        c.console_lines().contains(&"ctx-a".to_string()),
        "{:?}",
        c.console_lines()
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn checkboxes_radios_labels_and_options_change_state_and_fire_events() {
    let (mut c, _fx) = load(
        r#"<input id="cb" type="checkbox" oninput="console.log('cb-input')" onchange="console.log('cb-change')"><input id="off" type="checkbox" disabled>
<form><input id="r1" type="radio" name="g" checked><input id="r2" type="radio" name="g"></form>
<label id="lab" for="cb2">second</label><input id="cb2" type="checkbox">
<select id="sel" onchange="console.log('sel-change')"><option id="oa" value="a">A</option><option id="ob" value="b">B</option></select>
<details id="d"><summary id="sum">s</summary>body</details>"#,
    )
    .await;
    assert_eq!(
        c.eval_value("document.getElementById('cb').checked").await,
        false
    );
    c.click("#cb").await;
    assert_eq!(
        c.eval_value("document.getElementById('cb').checked").await,
        true
    );
    assert_eq!(c.console_lines(), ["cb-input", "cb-change"]);
    c.click("#cb").await;
    assert_eq!(
        c.eval_value("document.getElementById('cb').checked").await,
        false
    );
    // disabled controls ignore clicks
    c.clear_events();
    c.click("#off").await;
    assert_eq!(
        c.eval_value("document.getElementById('off').checked").await,
        false
    );
    // radios are exclusive within their group
    c.click("#r2").await;
    assert_eq!(
        c.eval_value("document.getElementById('r2').checked").await,
        true
    );
    assert_eq!(
        c.eval_value("document.getElementById('r1').checked").await,
        false
    );
    // a label activates its control
    c.click("#lab").await;
    assert_eq!(
        c.eval_value("document.getElementById('cb2').checked").await,
        true
    );
    // ArrowDown on a focused select chooses the next option, changing its value and firing change
    c.clear_events();
    assert_eq!(
        c.eval_value("document.getElementById('sel').value").await,
        "a"
    );
    c.click("#sel").await;
    c.key("ArrowDown", "", 0).await;
    assert_eq!(
        c.eval_value("document.getElementById('sel').value").await,
        "b"
    );
    assert_eq!(c.console_lines(), ["sel-change"]);
    // <summary> toggles <details>
    c.click("#sum").await;
    assert!(c
        .eval_value("document.getElementById('d').getAttribute('open')")
        .await
        .is_string());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn typing_edits_the_focused_value_and_fires_input_then_change_on_blur() {
    let (mut c, _fx) = load(
        r#"<input id="a" oninput="console.log('input:' + event.inputType)" onchange="console.log('change')"><input id="b" maxlength="3"><input id="ro" readonly value="fixed"><input id="n" type="number"><textarea id="t"></textarea>"#,
    )
    .await;
    // nothing focused: typing goes nowhere
    c.type_text("zz").await;
    assert_eq!(c.eval_value("document.getElementById('a').value").await, "");
    c.click("#a").await;
    c.type_text("hey").await;
    assert_eq!(
        c.eval_value("document.getElementById('a').value").await,
        "hey"
    );
    assert_eq!(
        c.console_lines()
            .iter()
            .filter(|l| l.starts_with("input"))
            .count(),
        3
    );
    assert!(
        !c.console_lines().contains(&"change".to_string()),
        "change waits for blur"
    );
    c.key("Backspace", "", 0).await;
    assert_eq!(
        c.eval_value("document.getElementById('a').value").await,
        "he"
    );
    // select-all then type replaces the value
    c.key("a", "", 2).await;
    c.type_text("X").await;
    assert_eq!(
        c.eval_value("document.getElementById('a').value").await,
        "X"
    );
    // Tab away commits the edit with a change event
    c.clear_events();
    c.key("Tab", "", 0).await;
    assert_eq!(c.console_lines(), ["change"]);
    assert_eq!(c.eval_value("document.activeElement.id").await, "b");
    // maxlength, readonly, number filtering, textarea newlines
    c.type_text("abcdef").await;
    assert_eq!(
        c.eval_value("document.getElementById('b').value").await,
        "abc"
    );
    c.click("#ro").await;
    c.type_text("q").await;
    assert_eq!(
        c.eval_value("document.getElementById('ro').value").await,
        "fixed"
    );
    c.click("#n").await;
    c.type_text("1a2").await;
    assert_eq!(
        c.eval_value("document.getElementById('n').value").await,
        "12"
    );
    c.click("#t").await;
    c.type_text("l1").await;
    c.key("Enter", "", 0).await;
    c.type_text("l2").await;
    assert_eq!(
        c.eval_value("document.getElementById('t').value").await,
        "l1\nl2"
    );
    // Input.insertText inserts at once and fires one input event
    c.click("#a").await;
    c.clear_events();
    c.page("Input.insertText", json!({"text": "pasted"}))
        .await
        .unwrap();
    assert_eq!(
        c.eval_value("document.getElementById('a').value").await,
        "Xpasted"
    );
    assert_eq!(c.console_lines(), ["input:insertText"]);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn key_events_reach_listeners_with_the_event_object() {
    let (mut c, _fx) = load(r#"<input id="i" onkeydown="console.log('down:' + event.key)">"#).await;
    c.click("#i").await;
    c.eval("document.addEventListener('keyup', function(e){ document.title = e.key })")
        .await;
    c.clear_events();
    c.key("Shift", "", 8).await;
    assert_eq!(c.console_lines(), ["down:Shift"]);
    assert_eq!(
        c.eval_value("document.title").await,
        "Shift",
        "document-level listener got event.key via bubbling"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn tab_and_shift_tab_walk_the_focus_order_and_wrap() {
    let (mut c, _fx) = load(
        r#"<input id="one"><button id="dis" disabled>d</button><input id="hid" style="display:none"><a id="lnk" href="/other">l</a><div id="neg" tabindex="-1">n</div><input id="two" tabindex="0"><input id="first" tabindex="1">"#,
    )
    .await;
    let mut seen = Vec::new();
    for _ in 0..6 {
        c.key("Tab", "", 0).await;
        seen.push(
            c.eval_value("document.activeElement.id")
                .await
                .as_str()
                .unwrap()
                .to_string(),
        );
    }
    // positive tabindex first, then document order; disabled, hidden and tabindex=-1 are skipped; wraps
    assert_eq!(seen, ["first", "one", "lnk", "two", "first", "one"]);
    let mut back = Vec::new();
    for _ in 0..3 {
        c.key("Tab", "", 8).await;
        back.push(
            c.eval_value("document.activeElement.id")
                .await
                .as_str()
                .unwrap()
                .to_string(),
        );
    }
    assert_eq!(back, ["first", "two", "lnk"]);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn enter_and_space_activate_buttons_and_enter_submits_forms() {
    let (mut c, fx) = load(
        r#"<button id="b" onclick="console.log('b-click')">b</button><form id="f" action="/results" method="get"><input id="q" name="q" value=""><input type="checkbox" name="c" checked><input type="submit" id="go" name="go" value="Go"></form>"#,
    )
    .await;
    c.click("#b").await;
    c.clear_events();
    c.key("Enter", "", 0).await;
    c.key(" ", "", 0).await;
    assert_eq!(c.console_lines(), ["b-click", "b-click"]);
    c.click("#q").await;
    c.type_text("hi there").await;
    c.key("Enter", "", 0).await;
    let tree = c.page("Page.getFrameTree", json!({})).await.unwrap();
    let url = tree["frameTree"]["frame"]["url"].as_str().unwrap();
    assert!(
        url.ends_with("/results?q=hi+there&c=on&go=Go"),
        "implicit submission navigates with the form data: {url}"
    );
    assert!(fx
        .requests
        .lock()
        .unwrap()
        .iter()
        .any(|r| r.contains("GET /results?q=hi+there&c=on&go=Go")));
    assert_eq!(
        c.eval_value("document.getElementById('results').textContent")
            .await,
        "results page"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn post_forms_send_a_urlencoded_body() {
    let (mut c, fx) = load(
        r#"<form action="/results" method="post"><input name="user" value="a b"><select name="k"><option value="1">1</option><option value="2" selected>2</option></select><textarea name="t">line</textarea><button id="s" name="act" value="save">Save</button></form>"#,
    )
    .await;
    c.click("#s").await;
    let reqs = fx.requests.lock().unwrap().clone();
    let post = reqs
        .iter()
        .find(|r| r.starts_with("POST /results"))
        .expect("POST request");
    assert!(post.contains("application/x-www-form-urlencoded"), "{post}");
    assert!(post.contains("user=a+b&k=2&t=line&act=save"), "{post}");
    assert_eq!(
        c.eval_value("document.getElementById('results').textContent")
            .await,
        "results page"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn link_clicks_resolve_relative_hrefs_and_fragments_stay_in_the_document() {
    let (mut c, fx) = load(
        r##"<a id="abs" href="/other">o</a><a id="rel" href="dir/leaf">r</a><a id="frag" href="#sec">f</a>"##,
    )
    .await;
    c.click("#frag").await;
    assert_eq!(
        c.event_names()
            .iter()
            .filter(|n| *n == "Page.navigatedWithinDocument")
            .count(),
        1
    );
    assert!(!c.event_names().contains(&"Page.frameNavigated".to_string()));
    c.click("#rel").await;
    let url = c.page("Page.getFrameTree", json!({})).await.unwrap()["frameTree"]["frame"]["url"]
        .as_str()
        .unwrap()
        .to_string();
    assert_eq!(url, fx.url("/dir/leaf"));
    assert_eq!(
        c.eval_value("document.getElementById('leaf').textContent")
            .await,
        "leaf"
    );
    c.page("Page.navigate", json!({"url": fx.url("/p")}))
        .await
        .unwrap();
    c.click("#abs").await;
    assert_eq!(
        c.eval_value("document.getElementById('other').textContent")
            .await,
        "other page"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_wheel_scrolls_within_the_content_and_fires_events() {
    let (mut c, _fx) = load(r#"<div id="s" style="height:4000px" onwheel="console.log('wheel')">tall</div><p id="end">end</p>"#).await;
    let before = c.center("#end").await;
    c.page(
        "Input.dispatchMouseEvent",
        json!({"type": "mouseWheel", "x": 50, "y": 50, "deltaX": 0, "deltaY": 700}),
    )
    .await
    .unwrap();
    let after = c.center("#end").await;
    assert_eq!(
        (before.1 - after.1) as i64,
        700,
        "content moved up by the wheel delta"
    );
    assert!(c.console_lines().contains(&"wheel".to_string()));
    // cannot scroll past the end of the content
    c.page(
        "Input.dispatchMouseEvent",
        json!({"type": "mouseWheel", "x": 50, "y": 50, "deltaX": 0, "deltaY": 99999}),
    )
    .await
    .unwrap();
    let end = c.center("#end").await;
    assert!(
        end.1 > 0.0 && end.1 <= 1080.0,
        "last element is on screen at max scroll: {end:?}"
    );
    // and not above the top
    c.page(
        "Input.dispatchMouseEvent",
        json!({"type": "mouseWheel", "x": 50, "y": 50, "deltaX": 0, "deltaY": -99999}),
    )
    .await
    .unwrap();
    assert_eq!(c.center("#end").await.1 as i64, before.1 as i64);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_tap_is_touch_events_then_a_click() {
    let (mut c, _fx) = load(r#"<button id="b" ontouchstart="console.log('ts')" ontouchend="console.log('te')" onclick="console.log('click')">b</button>"#).await;
    let (x, y) = c.center("#b").await;
    c.page(
        "Input.dispatchTouchEvent",
        json!({"type": "touchStart", "touchPoints": [{"x": x, "y": y}]}),
    )
    .await
    .unwrap();
    c.page(
        "Input.dispatchTouchEvent",
        json!({"type": "touchEnd", "touchPoints": []}),
    )
    .await
    .unwrap();
    assert_eq!(c.console_lines(), ["ts", "te", "click"]);
    // a drag (start and end far apart) is not a tap
    c.clear_events();
    c.page(
        "Input.dispatchTouchEvent",
        json!({"type": "touchStart", "touchPoints": [{"x": x, "y": y}]}),
    )
    .await
    .unwrap();
    c.page(
        "Input.dispatchTouchEvent",
        json!({"type": "touchEnd", "touchPoints": [{"x": x + 80.0, "y": y}]}),
    )
    .await
    .unwrap();
    assert!(
        !c.console_lines().contains(&"click".to_string()),
        "{:?}",
        c.console_lines()
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn file_inputs_open_a_chooser_only_when_intercepted() {
    let (mut c, _fx) = load(r#"<input id="f" type="file">"#).await;
    c.click("#f").await;
    assert!(c.events_named("Page.fileChooserOpened").is_empty());
    c.page(
        "Page.setInterceptFileChooserDialog",
        json!({"enabled": true}),
    )
    .await
    .unwrap();
    c.click("#f").await;
    let ev: Vec<serde_json::Value> = c
        .events_named("Page.fileChooserOpened")
        .into_iter()
        .cloned()
        .collect();
    assert_eq!(ev.len(), 1);
    assert_eq!(ev[0]["params"]["mode"], "selectSingle");
    let node = c.node("#f").await;
    assert_eq!(ev[0]["params"]["backendNodeId"], node);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn preventing_the_default_of_a_tab_keydown_keeps_focus_where_the_page_put_it() {
    // a dialog that cycles focus between its two buttons itself, as modal dialogs do
    let (mut c, _fx) = load(
        r##"<a id="a1" href="#x">first</a><div id="dlg" role="dialog"><button id="t1">1</button><button id="t2">2</button></div><button id="out">out</button>
<script>document.getElementById('dlg').addEventListener('keydown',function(e){if(e.key==='Tab'){e.preventDefault();var c=document.activeElement.id;document.getElementById(c==='t1'?'t2':'t1').focus();}});</script>"##,
    )
    .await;
    let mut seen = Vec::new();
    for _ in 0..6 {
        c.key("Tab", "", 0).await;
        seen.push(
            c.eval_value("document.activeElement.id")
                .await
                .as_str()
                .unwrap_or("")
                .to_string(),
        );
    }
    assert_eq!(
        seen,
        ["a1", "t1", "t2", "t1", "t2", "t1"],
        "focus stays inside the dialog and never reaches #out"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn preventing_the_default_of_a_keydown_stops_the_character_being_typed() {
    let (mut c, _fx) = load(r#"<input id="i"><script>document.getElementById('i').addEventListener('keydown',function(e){if(e.key==='x')e.preventDefault();});</script>"#).await;
    c.click("#i").await;
    c.type_text("axb").await;
    assert_eq!(
        c.eval_value("document.getElementById('i').value").await,
        "ab"
    );
}
