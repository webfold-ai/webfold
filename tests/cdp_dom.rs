//! Item 3: DOM geometry, actionability and tree queries over a real WebSocket. Expected boxes
//! are computed independently from `layout::layout_page_with_geometry` on the same markup, so
//! the tests pin the CDP methods to the layout engine rather than to hard-coded numbers.

mod common;
use common::*;
use serde_json::{json, Value};

const VW: i64 = 1920;
const VH: i64 = 1080;

fn page(body: &str) -> String {
    format!("<!doctype html><html><head><title>t</title></head><body>{body}</body></html>")
}

async fn load(body: &str) -> (Cdp, Fixture) {
    let fx = fixture(vec![("/p", "text/html", page(body))]);
    let addr = start_server().await;
    let mut c = Cdp::with_page(addr).await;
    c.page("Page.enable", json!({})).await.unwrap();
    c.page("Runtime.enable", json!({})).await.unwrap();
    c.page("Page.navigate", json!({"url": fx.url("/p")}))
        .await
        .unwrap();
    (c, fx)
}

async fn node(c: &mut Cdp, selector: &str) -> u64 {
    let doc = c
        .page("DOM.getDocument", json!({"depth": 0}))
        .await
        .unwrap();
    let root = doc["root"]["nodeId"].as_u64().unwrap();
    let r = c
        .page(
            "DOM.querySelector",
            json!({"nodeId": root, "selector": selector}),
        )
        .await
        .unwrap();
    r["nodeId"].as_u64().unwrap()
}

/// The layout engine's own (rich-mode, screenshot) rect for the element with `id` in `body`.
fn layout_rect(body: &str, id: &str) -> webfold::layout::ElementRect {
    use webfold::layout::{layout_with, LayoutOptions, RichEnv};
    use webfold::render::{FontBook, ImageStore, NoImages};
    let doc = webfold::headless::build_dom_tree(&page(body), "about:blank");
    let book = FontBook::bundled().expect("bundled fonts");
    let images = NoImages;
    let store = ImageStore::new(&images);
    let env = RichEnv {
        text: book,
        images: &store,
        animation: Default::default(),
        scrollbar_w: 0,
        caret: false,
    };
    let l = layout_with(
        &doc,
        &LayoutOptions {
            viewport_w: VW,
            viewport_h: VH,
            rich: Some(&env),
            extra_sheet: None,
        },
    );
    let idx = doc.get_element_by_id(id).expect("element");
    *l.rects.iter().find(|r| r.el_idx == idx).expect("rect")
}

fn quad_bounds(q: &Value) -> (f64, f64, f64, f64) {
    let n: Vec<f64> = q
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v.as_f64().unwrap())
        .collect();
    (n[0], n[1], n[2] - n[0], n[5] - n[1])
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn box_model_and_content_quads_come_from_layout() {
    let body = r#"<div id="spacer" style="height:40px">x</div><div id="box" style="width:200px;height:100px;padding:10px;border:2px solid #000;margin:5px">hello</div>"#;
    let (mut c, _fx) = load(body).await;
    let want = layout_rect(body, "box");
    assert!(want.w > 0 && want.h > 0);
    let n = node(&mut c, "#box").await;

    let m = c
        .page("DOM.getBoxModel", json!({"nodeId": n}))
        .await
        .unwrap()["model"]
        .clone();
    let (bx, by, bw, bh) = quad_bounds(&m["border"]);
    assert_eq!(
        (bx as i64, by as i64, bw as i64, bh as i64),
        (want.x, want.y, want.w, want.h)
    );
    assert_eq!(m["width"], want.w);
    assert_eq!(m["height"], want.h);
    // padding box is inside the 2px border; content box is inside the 10px padding
    let (px, py, pw, ph) = quad_bounds(&m["padding"]);
    assert_eq!((px as i64, py as i64), (want.x + 2, want.y + 2));
    assert_eq!((pw as i64, ph as i64), (want.w - 4, want.h - 4));
    let (cx, cy, cw, ch) = quad_bounds(&m["content"]);
    assert_eq!((cx as i64, cy as i64), (want.x + 12, want.y + 12));
    assert_eq!((cw as i64, ch as i64), (want.w - 24, want.h - 24));
    // margin box is outside the border box
    let (mx, my, mw, mh) = quad_bounds(&m["margin"]);
    assert!(
        mx < bx && my < by && mw > bw && mh > bh,
        "margin {mx},{my},{mw},{mh}"
    );

    // getContentQuads (what Playwright clicks on) is the border box of the element
    let q = c
        .page("DOM.getContentQuads", json!({"nodeId": n}))
        .await
        .unwrap();
    assert_eq!(q["quads"].as_array().unwrap().len(), 1);
    let (qx, qy, qw, qh) = quad_bounds(&q["quads"][0]);
    assert_eq!(
        (qx as i64, qy as i64, qw as i64, qh as i64),
        (want.x, want.y, want.w, want.h)
    );

    // addressing by objectId (as Playwright does) gives the same answer
    let obj = c
        .page("DOM.resolveNode", json!({"nodeId": n}))
        .await
        .unwrap()["object"]["objectId"]
        .as_str()
        .unwrap()
        .to_string();
    let m2 = c
        .page("DOM.getBoxModel", json!({"objectId": obj}))
        .await
        .unwrap();
    assert_eq!(m2["model"]["border"], m["border"]);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn hidden_and_unknown_nodes_have_no_box() {
    let (mut c, _fx) = load(r#"<p id="shown">shown</p><div id="gone" style="display:none">gone</div><div id="hid" hidden>h</div>"#).await;
    for sel in ["#gone", "#hid"] {
        let n = node(&mut c, sel).await;
        assert!(n > 0);
        let e = c
            .page("DOM.getBoxModel", json!({"nodeId": n}))
            .await
            .unwrap_err();
        assert!(
            e["message"]
                .as_str()
                .unwrap()
                .contains("Could not compute box model"),
            "{sel}: {e}"
        );
        let e = c
            .page("DOM.getContentQuads", json!({"nodeId": n}))
            .await
            .unwrap_err();
        assert!(
            e["message"]
                .as_str()
                .unwrap()
                .contains("Could not compute content quads"),
            "{sel}: {e}"
        );
        let e = c
            .page("DOM.scrollIntoViewIfNeeded", json!({"nodeId": n}))
            .await
            .unwrap_err();
        assert!(
            e["message"]
                .as_str()
                .unwrap()
                .contains("does not have a layout object"),
            "{sel}: {e}"
        );
    }
    let e = c
        .page("DOM.getBoxModel", json!({"nodeId": 999_999}))
        .await
        .unwrap_err();
    assert!(e["message"]
        .as_str()
        .unwrap()
        .contains("Could not find node"));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn scroll_into_view_moves_the_viewport_and_quads_follow() {
    let body = r#"<div style="height:5000px">spacer</div><div id="far" style="width:100px;height:40px">far</div>"#;
    let (mut c, _fx) = load(body).await;
    let want = layout_rect(body, "far");
    assert!(
        want.y > 4000,
        "target must start far below the fold, y={}",
        want.y
    );
    let n = node(&mut c, "#far").await;

    let before = c
        .page("DOM.getContentQuads", json!({"nodeId": n}))
        .await
        .unwrap();
    let (_, y0, _, _) = quad_bounds(&before["quads"][0]);
    assert!(y0 > VH as f64, "off screen before scrolling: {y0}");

    c.page("DOM.scrollIntoViewIfNeeded", json!({"nodeId": n}))
        .await
        .unwrap();
    let after = c
        .page("DOM.getContentQuads", json!({"nodeId": n}))
        .await
        .unwrap();
    let (_, y1, _, h1) = quad_bounds(&after["quads"][0]);
    assert!(
        y1 >= 0.0 && y1 + h1 <= VH as f64,
        "in view after scrolling: {y1}"
    );
    assert!(y1 < y0 - 3000.0, "quad is viewport relative: {y0} -> {y1}");

    // an element already in view does not scroll the page
    let top = node(&mut c, "div").await;
    c.page("DOM.scrollIntoViewIfNeeded", json!({"nodeId": top}))
        .await
        .unwrap();
    let again = c
        .page("DOM.getContentQuads", json!({"nodeId": n}))
        .await
        .unwrap();
    let (_, y2, _, _) = quad_bounds(&again["quads"][0]);
    assert!(
        y2 > -1.0,
        "scrolling back to the top spacer element moved the page: {y2}"
    );

    // a new document starts at the top
    c.page("Page.navigate", json!({"url": "about:blank"}))
        .await
        .unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn node_for_location_hits_the_smallest_box_under_the_point() {
    let body = r#"<div id="wrap" style="width:300px;height:200px;padding:20px"><button id="btn" style="width:100px;height:30px">Go</button></div>"#;
    let (mut c, _fx) = load(body).await;
    let r = layout_rect(body, "btn");
    let n = node(&mut c, "#btn").await;
    let hit = c
        .page(
            "DOM.getNodeForLocation",
            json!({"x": r.x + r.w / 2, "y": r.y + r.h / 2}),
        )
        .await
        .unwrap();
    assert_eq!(
        hit["backendNodeId"], n,
        "button is under its own centre: {hit}"
    );
    assert_eq!(hit["frameId"], c.frame());
    // outside the button but inside the wrapper -> the wrapper
    let w = layout_rect(body, "wrap");
    let wn = node(&mut c, "#wrap").await;
    let hit = c
        .page(
            "DOM.getNodeForLocation",
            json!({"x": w.x + w.w - 3, "y": w.y + w.h - 3}),
        )
        .await
        .unwrap();
    assert_eq!(hit["backendNodeId"], wn);
    // far outside any box -> the root element, not an error
    let hit = c
        .page("DOM.getNodeForLocation", json!({"x": 1900, "y": 1070}))
        .await
        .unwrap();
    let html = node(&mut c, "html").await;
    assert_eq!(hit["backendNodeId"], html);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn resolve_describe_and_attributes_agree_about_a_node() {
    let (mut c, _fx) =
        load(r#"<input id="inp" class="a b" type="text" value="v" data-x="1"><p>t</p>"#).await;
    let n = node(&mut c, "#inp").await;
    let obj = c
        .page("DOM.resolveNode", json!({"nodeId": n}))
        .await
        .unwrap()["object"]
        .clone();
    assert_eq!(obj["subtype"], "node");
    assert_eq!(obj["className"], "HTMLInputElement");
    assert_eq!(obj["description"], "input#inp.a.b");
    let oid = obj["objectId"].as_str().unwrap().to_string();

    let d = c
        .page("DOM.describeNode", json!({"objectId": oid}))
        .await
        .unwrap()["node"]
        .clone();
    assert_eq!(d["nodeName"], "INPUT");
    assert_eq!(d["localName"], "input");
    assert_eq!(d["nodeType"], 1);
    assert_eq!(d["backendNodeId"], n);
    let attrs = c
        .page("DOM.getAttributes", json!({"nodeId": n}))
        .await
        .unwrap()["attributes"]
        .clone();
    let flat: Vec<&str> = attrs
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v.as_str().unwrap())
        .collect();
    for (k, v) in [
        ("id", "inp"),
        ("type", "text"),
        ("value", "v"),
        ("data-x", "1"),
    ] {
        let i = flat
            .iter()
            .position(|x| *x == k)
            .unwrap_or_else(|| panic!("{k} missing in {flat:?}"));
        assert_eq!(flat[i + 1], v);
    }
    // same node -> same id every time
    assert_eq!(node(&mut c, "input").await, n);
    // a different node resolves differently
    assert_ne!(node(&mut c, "p").await, n);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn dom_focus_follows_the_focus_rules_and_fires_events() {
    let (mut c, _fx) = load(
        r#"<input id="a" onfocus="document.title='a-focused'"><button id="b" disabled>b</button><div id="plain">p</div><div id="ti" tabindex="-1" onfocus="document.title='ti-focused'">t</div>"#,
    )
    .await;
    let a = node(&mut c, "#a").await;
    c.page("DOM.focus", json!({"nodeId": a})).await.unwrap();
    assert_eq!(c.eval_value("document.activeElement.id").await, "a");
    assert_eq!(c.eval_value("document.title").await, "a-focused");
    for sel in ["#b", "#plain"] {
        let n = node(&mut c, sel).await;
        let e = c.page("DOM.focus", json!({"nodeId": n})).await.unwrap_err();
        assert!(
            e["message"].as_str().unwrap().contains("not focusable"),
            "{sel}: {e}"
        );
    }
    // focus is unchanged by the refused attempts
    assert_eq!(c.eval_value("document.activeElement.id").await, "a");
    // tabindex=-1 is focusable by script
    let ti = node(&mut c, "#ti").await;
    c.page("DOM.focus", json!({"nodeId": ti})).await.unwrap();
    assert_eq!(c.eval_value("document.activeElement.id").await, "ti");
    assert_eq!(c.eval_value("document.title").await, "ti-focused");
    // page script can move focus too
    c.eval("document.getElementById('a').focus()").await;
    assert_eq!(c.eval_value("document.activeElement.id").await, "a");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn set_file_input_files_validates_and_fires_change() {
    // the files are really read, so they must exist
    let dir = std::env::temp_dir().join(format!("webfold-setfiles-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let (a, b) = (
        dir.join("a.txt").display().to_string(),
        dir.join("b.txt").display().to_string(),
    );
    std::fs::write(&a, "a").unwrap();
    std::fs::write(&b, "b").unwrap();
    let (mut c, _fx) = load(
        r#"<input id="one" type="file" onchange="document.title='one-changed'"><input id="many" type="file" multiple><input id="txt" type="text">"#,
    )
    .await;
    let one = node(&mut c, "#one").await;
    let e = c
        .page(
            "DOM.setFileInputFiles",
            json!({"nodeId": one, "files": [a.as_str(), b.as_str()]}),
        )
        .await
        .unwrap_err();
    assert!(
        e["message"].as_str().unwrap().contains("Multiple files"),
        "{e}"
    );
    assert_eq!(
        c.eval_value("document.title").await,
        "t",
        "no change event on a refused request"
    );
    c.page(
        "DOM.setFileInputFiles",
        json!({"nodeId": one, "files": [a.as_str()]}),
    )
    .await
    .unwrap();
    assert_eq!(c.eval_value("document.title").await, "one-changed");
    let many = node(&mut c, "#many").await;
    c.page(
        "DOM.setFileInputFiles",
        json!({"nodeId": many, "files": [a.as_str(), b.as_str()]}),
    )
    .await
    .unwrap();
    let txt = node(&mut c, "#txt").await;
    let e = c
        .page(
            "DOM.setFileInputFiles",
            json!({"nodeId": txt, "files": [a.as_str()]}),
        )
        .await
        .unwrap_err();
    assert!(e["message"].as_str().unwrap().contains("type file"), "{e}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn search_returns_selector_and_text_matches_until_discarded() {
    let (mut c, _fx) = load(
        r#"<ul><li>apple</li><li>banana</li><li class="x">cherry</li></ul><p>a banana split</p>"#,
    )
    .await;
    let s = c
        .page("DOM.performSearch", json!({"query": "ul > li"}))
        .await
        .unwrap();
    // a CSS query (no text in the page contains "ul > li")
    assert_eq!(
        s["resultCount"], 3,
        "css selector matches the three items: {s}"
    );
    let sid = s["searchId"].as_str().unwrap().to_string();
    let r = c
        .page(
            "DOM.getSearchResults",
            json!({"searchId": sid, "fromIndex": 0, "toIndex": 3}),
        )
        .await
        .unwrap();
    assert_eq!(r["nodeIds"].as_array().unwrap().len(), 3);
    let first = r["nodeIds"][0].as_u64().unwrap();
    let d = c
        .page("DOM.describeNode", json!({"nodeId": first}))
        .await
        .unwrap();
    assert_eq!(d["node"]["nodeName"], "LI");
    // a slice
    let r = c
        .page(
            "DOM.getSearchResults",
            json!({"searchId": sid, "fromIndex": 1, "toIndex": 2}),
        )
        .await
        .unwrap();
    assert_eq!(r["nodeIds"].as_array().unwrap().len(), 1);
    // plain text finds the <li> and the <p>
    let t = c
        .page("DOM.performSearch", json!({"query": "banana"}))
        .await
        .unwrap();
    assert_eq!(t["resultCount"], 2, "{t}");
    // out of range and XPath are errors, not silent empties
    assert!(c
        .page(
            "DOM.getSearchResults",
            json!({"searchId": sid, "fromIndex": 0, "toIndex": 99})
        )
        .await
        .is_err());
    assert!(c
        .page("DOM.performSearch", json!({"query": "//li"}))
        .await
        .is_err());
    c.page("DOM.discardSearchResults", json!({"searchId": sid}))
        .await
        .unwrap();
    assert!(c
        .page(
            "DOM.getSearchResults",
            json!({"searchId": sid, "fromIndex": 0, "toIndex": 1})
        )
        .await
        .is_err());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn document_tree_depth_flattening_and_scoped_queries() {
    let (mut c, _fx) =
        load(r#"<ul id="l1"><li>1</li><li>2</li></ul><ul id="l2"><li>3</li></ul>"#).await;
    let shallow = c
        .page("DOM.getDocument", json!({"depth": 0}))
        .await
        .unwrap()["root"]
        .clone();
    assert_eq!(shallow["nodeType"], 9);
    assert_eq!(shallow["nodeName"], "#document");
    // the doctype and the <html> element, as in Chrome
    assert_eq!(shallow["childNodeCount"], 2);
    assert!(shallow.get("children").is_none());
    let one = c
        .page("DOM.getDocument", json!({"depth": 1}))
        .await
        .unwrap()["root"]
        .clone();
    assert_eq!(
        one["children"][0]["nodeName"], "html",
        "the doctype comes first"
    );
    assert_eq!(one["children"][0]["nodeType"], 10);
    assert_eq!(one["children"][1]["nodeName"], "HTML");
    assert!(
        one["children"][1].get("children").is_none(),
        "depth 1 stops below <html>"
    );
    let deep = c
        .page("DOM.getDocument", json!({"depth": -1}))
        .await
        .unwrap()["root"]
        .clone();
    let text = deep.to_string();
    assert!(text.contains("\"nodeName\":\"LI\"") && text.contains("\"nodeName\":\"#text\""));

    let flat = c
        .page("DOM.getFlattenedDocument", json!({"depth": -1}))
        .await
        .unwrap()["nodes"]
        .clone();
    let nodes = flat.as_array().unwrap();
    assert_eq!(nodes[0]["nodeName"], "#document");
    for (i, n) in nodes.iter().enumerate().skip(1) {
        let parent = n["parentId"].as_u64().unwrap();
        let at = nodes.iter().position(|p| p["nodeId"] == parent).unwrap();
        assert!(
            at < i,
            "a parent precedes its children in the flattened list"
        );
        assert!(n.get("children").is_none());
    }

    // querySelectorAll scoped to a node only sees its subtree; no match is nodeId 0
    let l1 = node(&mut c, "#l1").await;
    let l2 = node(&mut c, "#l2").await;
    let in1 = c
        .page(
            "DOM.querySelectorAll",
            json!({"nodeId": l1, "selector": "li"}),
        )
        .await
        .unwrap();
    let in2 = c
        .page(
            "DOM.querySelectorAll",
            json!({"nodeId": l2, "selector": "li"}),
        )
        .await
        .unwrap();
    assert_eq!(in1["nodeIds"].as_array().unwrap().len(), 2);
    assert_eq!(in2["nodeIds"].as_array().unwrap().len(), 1);
    let none = c
        .page(
            "DOM.querySelector",
            json!({"nodeId": l1, "selector": "table"}),
        )
        .await
        .unwrap();
    assert_eq!(none["nodeId"], 0);

    // requestChildNodes announces children via setChildNodes
    c.clear_events();
    c.page("DOM.requestChildNodes", json!({"nodeId": l1, "depth": 1}))
        .await
        .unwrap();
    let ev = c.events_named("DOM.setChildNodes");
    assert_eq!(ev.len(), 1);
    assert_eq!(ev[0]["params"]["parentId"], l1);
    assert_eq!(ev[0]["params"]["nodes"].as_array().unwrap().len(), 2);

    // ids die with the document
    c.page("Page.navigate", json!({"url": "about:blank"}))
        .await
        .unwrap();
    let e = c
        .page("DOM.describeNode", json!({"nodeId": l1}))
        .await
        .unwrap_err();
    assert!(e["message"]
        .as_str()
        .unwrap()
        .contains("Could not find node"));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn get_frame_owner_distinguishes_main_and_unknown_frames() {
    let (mut c, _fx) = load("<p>x</p>").await;
    let main = c
        .page("DOM.getFrameOwner", json!({"frameId": c.frame()}))
        .await
        .unwrap_err();
    assert!(
        main["message"]
            .as_str()
            .unwrap()
            .contains("does not belong"),
        "{main}"
    );
    let unknown = c
        .page("DOM.getFrameOwner", json!({"frameId": "nope"}))
        .await
        .unwrap_err();
    assert!(
        unknown["message"].as_str().unwrap().contains("not found"),
        "{unknown}"
    );
}
