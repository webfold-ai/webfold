//! Accessibility, CSS and DOMSnapshot domains plus `webfold.auditAccessibility`, over a real
//! WebSocket. The emulated medium (`Emulation.setEmulatedMedia`) must reach every one of them.

mod common;
use common::*;
use serde_json::{json, Value};

const HEAD: &str = r#"<style>
 body{margin:0;font-family:sans-serif}
 #btn{color:#111111;background:#eeeeee;display:block;width:120px;height:30px}
 #btn:hover{color:#cc0000}
 .lowc{color:#999999;background:#aaaaaa}
 @media (prefers-color-scheme: dark){ #btn{color:#00ff00;background:#000000;padding:10px} .lowc{color:#000000;background:#ffffff} }
</style>"#;

const BODY: &str = r#"<h1 id=h>Title</h1>
<button id=btn>Save</button>
<input id=inp aria-label="Your name" value="Bo">
<img id=pic src="x.png">
<p id=low class=lowc>Low contrast text here</p>
<div id=hid style="display:none">gone</div>
<div id=empty></div>
<div id=vh style="visibility:hidden;height:10px">v</div>
<div id=hattr hidden>h</div>"#;

async fn load() -> (Cdp, Fixture) {
    let html = format!(
        "<!doctype html><html lang=en><head><title>Inspect</title>{HEAD}</head><body>{BODY}</body></html>"
    );
    let fx = fixture(vec![("/p", "text/html", html)]);
    let addr = start_server().await;
    let mut c = Cdp::with_page(addr).await;
    c.page("Page.enable", json!({})).await.unwrap();
    c.page("Runtime.enable", json!({})).await.unwrap();
    c.page("DOM.enable", json!({})).await.unwrap();
    c.page("Page.navigate", json!({"url": fx.url("/p")}))
        .await
        .unwrap();
    c.clear_events();
    (c, fx)
}

async fn dark(c: &mut Cdp) {
    c.page(
        "Emulation.setEmulatedMedia",
        json!({"media": "", "features": [{"name": "prefers-color-scheme", "value": "dark"}]}),
    )
    .await
    .unwrap();
}

fn by_role<'a>(nodes: &'a [Value], role: &str) -> Vec<&'a Value> {
    nodes
        .iter()
        .filter(|n| n["role"]["value"] == role)
        .collect()
}

fn prop<'a>(node: &'a Value, name: &str) -> Option<&'a Value> {
    node["properties"]
        .as_array()?
        .iter()
        .find(|p| p["name"] == name)
        .map(|p| &p["value"]["value"])
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn accessibility_tree_names_roles_and_hidden_nodes() {
    let (mut c, _fx) = load().await;
    c.page("Accessibility.enable", json!({})).await.unwrap();
    let full = c
        .page("Accessibility.getFullAXTree", json!({}))
        .await
        .unwrap();
    let nodes = full["nodes"].as_array().unwrap();
    assert_eq!(nodes[0]["role"]["value"], "RootWebArea");
    assert_eq!(nodes[0]["name"]["value"], "Inspect");
    let btn = by_role(nodes, "button");
    assert_eq!(btn.len(), 1);
    assert_eq!(btn[0]["name"]["value"], "Save");
    assert_eq!(btn[0]["ignored"], false);
    assert_eq!(
        btn[0]["backendDOMNodeId"].as_u64().unwrap(),
        c.node("#btn").await,
        "AX nodes point at the DOM node ids the DOM domain hands out"
    );
    let h = by_role(nodes, "heading");
    assert_eq!(h[0]["name"]["value"], "Title");
    assert_eq!(prop(h[0], "level"), Some(&json!(1)));
    let tb = by_role(nodes, "textbox");
    assert_eq!(tb[0]["name"]["value"], "Your name");
    // Chrome's full tree is built from layout: a display:none block has no node at all (checked
    // against Chrome 141), so neither its text nor a `notRendered` entry appears.
    assert!(
        nodes.iter().all(|n| !n.to_string().contains("gone")),
        "display:none content is absent from the tree"
    );
    // parent/child links are consistent
    let root_children = nodes[0]["childIds"].as_array().unwrap();
    assert_eq!(root_children.len(), 1);
    assert!(nodes
        .iter()
        .any(|n| n["nodeId"] == root_children[0] && n["parentId"] == nodes[0]["nodeId"]));

    let shallow = c
        .page("Accessibility.getFullAXTree", json!({"depth": 0}))
        .await
        .unwrap();
    assert_eq!(shallow["nodes"].as_array().unwrap().len(), 1);
    assert!(c
        .page("Accessibility.getFullAXTree", json!({"depth": -1}))
        .await
        .is_err());
    let root = c
        .page("Accessibility.getRootAXNode", json!({}))
        .await
        .unwrap();
    assert_eq!(root["node"]["role"]["value"], "RootWebArea");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn partial_and_queried_trees_are_scoped_to_the_node() {
    let (mut c, _fx) = load().await;
    let btn = c.node("#btn").await;
    let alone = c
        .page(
            "Accessibility.getPartialAXTree",
            json!({"nodeId": btn, "fetchRelatives": false}),
        )
        .await
        .unwrap();
    assert_eq!(alone["nodes"].as_array().unwrap().len(), 1);
    assert_eq!(alone["nodes"][0]["role"]["value"], "button");
    let rel = c
        .page("Accessibility.getPartialAXTree", json!({"nodeId": btn}))
        .await
        .unwrap();
    let roles: Vec<&str> = rel["nodes"]
        .as_array()
        .unwrap()
        .iter()
        .map(|n| n["role"]["value"].as_str().unwrap())
        .collect();
    assert!(
        roles.contains(&"RootWebArea") && roles.contains(&"heading"),
        "ancestors and siblings: {roles:?}"
    );

    let doc = c
        .page("DOM.getDocument", json!({"depth": 0}))
        .await
        .unwrap();
    let root = doc["root"]["nodeId"].as_u64().unwrap();
    let q = |role: &'static str, name: Option<&'static str>| {
        let mut p = json!({"nodeId": root, "role": role});
        if let Some(n) = name {
            p["accessibleName"] = json!(n);
        }
        p
    };
    let r = c
        .page("Accessibility.queryAXTree", q("button", Some("Save")))
        .await
        .unwrap();
    assert_eq!(r["nodes"].as_array().unwrap().len(), 1);
    let none = c
        .page("Accessibility.queryAXTree", q("button", Some("Cancel")))
        .await
        .unwrap();
    assert!(none["nodes"].as_array().unwrap().is_empty());
    // scope: the heading's subtree holds no button
    let h = c.node("#h").await;
    let scoped = c
        .page(
            "Accessibility.queryAXTree",
            json!({"nodeId": h, "role": "button"}),
        )
        .await
        .unwrap();
    assert!(scoped["nodes"].as_array().unwrap().is_empty(), "{scoped}");
    let by_name = c
        .page(
            "Accessibility.queryAXTree",
            json!({"nodeId": root, "accessibleName": "Your name"}),
        )
        .await
        .unwrap();
    assert_eq!(by_name["nodes"][0]["role"]["value"], "textbox");
    assert!(c
        .page("Accessibility.queryAXTree", json!({"role": "button"}))
        .await
        .is_err());
}

fn color_of(v: &Value) -> String {
    v["computedStyle"]
        .as_array()
        .unwrap()
        .iter()
        .find(|p| p["name"] == "color")
        .map(|p| p["value"].as_str().unwrap().to_string())
        .expect("color")
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn computed_style_follows_media_forced_and_real_pseudo_state() {
    let (mut c, _fx) = load().await;
    c.page("CSS.enable", json!({})).await.unwrap();
    let btn = c.node("#btn").await;
    let get = |n: u64| json!({"nodeId": n});
    let light = color_of(
        &c.page("CSS.getComputedStyleForNode", get(btn))
            .await
            .unwrap(),
    );
    // emulated media reaches the cascade
    dark(&mut c).await;
    let dk = color_of(
        &c.page("CSS.getComputedStyleForNode", get(btn))
            .await
            .unwrap(),
    );
    assert_ne!(light, dk, "the dark @media rule applies once emulated");
    // ... and the box model's padding comes from the same medium
    let bm = c.page("DOM.getBoxModel", get(btn)).await.unwrap();
    let (pad, content) = (&bm["model"]["padding"], &bm["model"]["content"]);
    assert_eq!(
        content[0].as_f64().unwrap() - pad[0].as_f64().unwrap(),
        10.0,
        "padding:10px from the dark @media rule: {bm}"
    );
    c.page("Emulation.setEmulatedMedia", json!({"media": ""}))
        .await
        .unwrap();
    assert_eq!(
        color_of(
            &c.page("CSS.getComputedStyleForNode", get(btn))
                .await
                .unwrap()
        ),
        light
    );

    // forcing :hover applies the :hover rule, clearing removes it
    c.page(
        "CSS.forcePseudoState",
        json!({"nodeId": btn, "forcedPseudoClasses": ["hover"]}),
    )
    .await
    .unwrap();
    let hovered = color_of(
        &c.page("CSS.getComputedStyleForNode", get(btn))
            .await
            .unwrap(),
    );
    assert_ne!(hovered, light);
    c.page(
        "CSS.forcePseudoState",
        json!({"nodeId": btn, "forcedPseudoClasses": []}),
    )
    .await
    .unwrap();
    assert_eq!(
        color_of(
            &c.page("CSS.getComputedStyleForNode", get(btn))
                .await
                .unwrap()
        ),
        light
    );

    // the real pointer does the same
    let (x, y) = c.center("#btn").await;
    c.mouse("mouseMoved", x, y, "none", 0).await;
    assert_eq!(
        color_of(
            &c.page("CSS.getComputedStyleForNode", get(btn))
                .await
                .unwrap()
        ),
        hovered,
        "a real hover shows in the computed style"
    );
    c.mouse("mouseMoved", 900.0, 900.0, "none", 0).await;
    assert_eq!(
        color_of(
            &c.page("CSS.getComputedStyleForNode", get(btn))
                .await
                .unwrap()
        ),
        light
    );

    for bad in ["visited", "bogus"] {
        let e = c
            .page(
                "CSS.forcePseudoState",
                json!({"nodeId": btn, "forcedPseudoClasses": [bad]}),
            )
            .await
            .unwrap_err();
        assert_eq!(e["code"], -32602, "{bad}: {e}");
    }
    assert!(c
        .page("CSS.getComputedStyleForNode", json!({"nodeId": 424242}))
        .await
        .is_err());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn matched_rules_list_selectors_declarations_and_origin() {
    let (mut c, _fx) = load().await;
    let btn = c.node("#btn").await;
    let m = c
        .page("CSS.getMatchedStylesForNode", json!({"nodeId": btn}))
        .await
        .unwrap();
    let rules = m["matchedCSSRules"].as_array().unwrap();
    let regular: Vec<&Value> = rules
        .iter()
        .filter(|r| r["rule"]["origin"] == "regular")
        .collect();
    assert_eq!(
        regular.len(),
        1,
        "only #btn matches in light, not #btn:hover: {m}"
    );
    assert_eq!(regular[0]["rule"]["selectorList"]["text"], "#btn");
    assert_eq!(regular[0]["matchingSelectors"], json!([0]));
    let props = regular[0]["rule"]["style"]["cssProperties"]
        .as_array()
        .unwrap();
    assert!(props
        .iter()
        .any(|p| p["name"] == "color" && p["value"] == "#111111"));
    assert!(
        rules.iter().any(|r| r["rule"]["origin"] == "user-agent"),
        "the UA sheet is reported with its own origin (display:block for button et al.)"
    );

    // the dark @media rule is a matched rule only under the emulated medium
    dark(&mut c).await;
    let dm = c
        .page("CSS.getMatchedStylesForNode", json!({"nodeId": btn}))
        .await
        .unwrap();
    let n_regular = dm["matchedCSSRules"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|r| r["rule"]["origin"] == "regular")
        .count();
    assert_eq!(n_regular, 2);
    // :hover rule matches once forced
    c.page(
        "CSS.forcePseudoState",
        json!({"nodeId": btn, "forcedPseudoClasses": ["hover"]}),
    )
    .await
    .unwrap();
    let hm = c
        .page("CSS.getMatchedStylesForNode", json!({"nodeId": btn}))
        .await
        .unwrap();
    assert!(hm["matchedCSSRules"]
        .as_array()
        .unwrap()
        .iter()
        .any(|r| r["rule"]["selectorList"]["text"] == "#btn:hover"));
    // inline style is reported separately
    let pic = c.node("#hid").await;
    let inline = c
        .page("CSS.getMatchedStylesForNode", json!({"nodeId": pic}))
        .await
        .unwrap();
    assert_eq!(inline["inlineStyle"]["cssProperties"][0]["name"], "display");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn platform_fonts_report_the_bundled_face_and_glyph_count() {
    let (mut c, _fx) = load().await;
    let h = c.node("#h").await;
    let f = c
        .page("CSS.getPlatformFontsForNode", json!({"nodeId": h}))
        .await
        .unwrap();
    let font = &f["fonts"][0];
    assert_eq!(font["glyphCount"], 5, "'Title'");
    assert_eq!(font["isCustomFont"], false);
    assert!(
        font["postScriptName"].as_str().unwrap().ends_with("bold"),
        "h1 is bold: {font}"
    );
    assert!(font["familyName"].as_str().unwrap().starts_with("webfold-"));
    let p = c.node("#low").await;
    let pf = c
        .page("CSS.getPlatformFontsForNode", json!({"nodeId": p}))
        .await
        .unwrap();
    assert!(pf["fonts"][0]["postScriptName"]
        .as_str()
        .unwrap()
        .ends_with("regular"));
    let e = c.node("#empty").await;
    let none = c
        .page("CSS.getPlatformFontsForNode", json!({"nodeId": e}))
        .await
        .unwrap();
    assert!(
        none["fonts"].as_array().unwrap().is_empty(),
        "no text, no fonts"
    );
}

fn s(strings: &[Value], i: &Value) -> String {
    strings[i.as_u64().unwrap() as usize]
        .as_str()
        .unwrap()
        .to_string()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn dom_snapshot_joins_nodes_layout_and_styles() {
    let (mut c, _fx) = load().await;
    let snap = c
        .page(
            "DOMSnapshot.captureSnapshot",
            json!({"computedStyles": ["color", "display"], "includeDOMRects": true}),
        )
        .await
        .unwrap();
    let strings = snap["strings"].as_array().unwrap();
    let d = &snap["documents"][0];
    let nodes = &d["nodes"];
    let names: Vec<String> = nodes["nodeName"]
        .as_array()
        .unwrap()
        .iter()
        .map(|i| s(strings, i))
        .collect();
    assert_eq!(names[0], "#document");
    assert_eq!(nodes["parentIndex"][0], -1);
    let n = names.len();
    for k in ["parentIndex", "nodeType", "backendNodeId", "attributes"] {
        assert_eq!(
            nodes[k].as_array().unwrap().len(),
            n,
            "{k} is parallel to nodeName"
        );
    }
    let at = |tag: &str| {
        names
            .iter()
            .position(|x| x == tag)
            .unwrap_or_else(|| panic!("{tag}"))
    };
    let btn = at("BUTTON");
    assert_eq!(
        nodes["backendNodeId"][btn].as_u64().unwrap(),
        c.node("#btn").await
    );
    assert!(nodes["isClickable"]["index"]
        .as_array()
        .unwrap()
        .contains(&json!(btn)));
    // attributes are string-table pairs
    let attrs: Vec<String> = nodes["attributes"][btn]
        .as_array()
        .unwrap()
        .iter()
        .map(|i| s(strings, i))
        .collect();
    assert_eq!(attrs, ["id", "btn"]);
    // input value, text nodes
    let inp = at("INPUT");
    let pos = nodes["inputValue"]["index"]
        .as_array()
        .unwrap()
        .iter()
        .position(|i| *i == json!(inp))
        .unwrap();
    assert_eq!(s(strings, &nodes["inputValue"]["value"][pos]), "Bo");
    let texts: Vec<String> = nodes["textValue"]["value"]
        .as_array()
        .unwrap()
        .iter()
        .map(|i| s(strings, i))
        .collect();
    assert!(texts.iter().any(|t| t == "Save"), "{texts:?}");

    // layout exists for rendered boxes only, and matches getBoxModel (page coordinates)
    let layout = &d["layout"];
    let li = layout["nodeIndex"]
        .as_array()
        .unwrap()
        .iter()
        .position(|i| *i == json!(btn))
        .expect("button has layout");
    let btn_node = c.node("#btn").await;
    let bm = c
        .page("DOM.getBoxModel", json!({"nodeId": btn_node}))
        .await
        .unwrap();
    let q: Vec<f64> = bm["model"]["border"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v.as_f64().unwrap())
        .collect();
    let b: Vec<f64> = layout["bounds"][li]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v.as_f64().unwrap())
        .collect();
    assert_eq!(b, [q[0], q[1], q[2] - q[0], q[5] - q[1]]);
    assert!(
        b[2] >= 120.0,
        "width:120px plus the UA button border/padding: {b:?}"
    );
    // find nodes by id attribute through the string table
    let with_id = |want: &str| -> usize {
        (0..n)
            .find(|&k| {
                let a: Vec<String> = nodes["attributes"][k]
                    .as_array()
                    .unwrap()
                    .iter()
                    .map(|i| s(strings, i))
                    .collect();
                a.chunks(2).any(|p| p[0] == "id" && p[1] == want)
            })
            .unwrap_or_else(|| panic!("no #{want}"))
    };
    let has_layout = |k: usize| layout["nodeIndex"].as_array().unwrap().contains(&json!(k));
    assert!(!has_layout(with_id("hid")), "display:none has no layout");
    assert!(!has_layout(with_id("hattr")), "[hidden] has no layout");
    assert!(
        has_layout(with_id("vh")),
        "visibility:hidden keeps its box, as in Chrome"
    );
    assert!(has_layout(with_id("pic")));
    // requested styles come back in request order
    let styles: Vec<String> = layout["styles"][li]
        .as_array()
        .unwrap()
        .iter()
        .map(|i| s(strings, i))
        .collect();
    assert_eq!(styles[1], "block");
    // computed values, as Chrome serializes them (checked against Chrome 141)
    assert_eq!(styles[0], "rgb(17, 17, 17)", "{styles:?}");
    assert_eq!(d["contentWidth"].as_i64().unwrap(), 1920);
    assert_eq!(s(strings, &d["contentLanguage"]), "en");
    assert!(c
        .page("DOMSnapshot.captureSnapshot", json!({}))
        .await
        .is_err());

    // emulated dark scheme reaches the snapshot's styles
    dark(&mut c).await;
    let snap2 = c
        .page(
            "DOMSnapshot.captureSnapshot",
            json!({"computedStyles": ["color"]}),
        )
        .await
        .unwrap();
    let st2 = snap2["strings"].as_array().unwrap();
    let l2 = &snap2["documents"][0]["layout"];
    let names2: Vec<String> = snap2["documents"][0]["nodes"]["nodeName"]
        .as_array()
        .unwrap()
        .iter()
        .map(|i| s(st2, i))
        .collect();
    let b2 = names2.iter().position(|x| x == "BUTTON").unwrap();
    let li2 = l2["nodeIndex"]
        .as_array()
        .unwrap()
        .iter()
        .position(|i| *i == json!(b2))
        .unwrap();
    assert_eq!(s(st2, &l2["styles"][li2][0]), "rgb(0, 255, 0)");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn accessibility_audit_reports_findings_and_follows_emulated_media() {
    let (mut c, _fx) = load().await;
    let a = c
        .page("webfold.auditAccessibility", json!({}))
        .await
        .unwrap();
    let findings = a["findings"].as_array().unwrap();
    let rules: Vec<&str> = findings
        .iter()
        .map(|f| f["rule"].as_str().unwrap())
        .collect();
    assert!(
        rules.contains(&"non-text-content"),
        "img without alt: {rules:?}"
    );
    assert!(
        rules.contains(&"contrast-minimum"),
        "#999 on #aaa: {rules:?}"
    );
    let img = findings
        .iter()
        .find(|f| f["rule"] == "non-text-content")
        .unwrap();
    assert_eq!(img["sc"], "1.1.1");
    assert!(img["selector"].as_str().unwrap().contains("img"), "{img}");
    assert_eq!(img["backendNodeId"].as_u64().unwrap(), c.node("#pic").await);
    assert_eq!(
        a["summary"]["total"].as_u64().unwrap(),
        findings.len() as u64
    );

    // the dark @media rule makes the text black on white: the contrast finding goes away
    dark(&mut c).await;
    let d = c
        .page("webfold.auditAccessibility", json!({}))
        .await
        .unwrap();
    let drules: Vec<&str> = d["findings"]
        .as_array()
        .unwrap()
        .iter()
        .map(|f| f["rule"].as_str().unwrap())
        .collect();
    assert!(!drules.contains(&"contrast-minimum"), "{drules:?}");
    assert!(drules.contains(&"non-text-content"));

    // a rule filter runs only those rules; unknown ids are an error, not an empty result
    let only = c
        .page(
            "webfold.auditAccessibility",
            json!({"rules": ["non-text-content"]}),
        )
        .await
        .unwrap();
    assert!(only["findings"]
        .as_array()
        .unwrap()
        .iter()
        .all(|f| f["rule"] == "non-text-content"));
    assert_eq!(only["summary"]["rulesRun"], 1);
    let e = c
        .page(
            "webfold.auditAccessibility",
            json!({"rules": ["no-such-rule"]}),
        )
        .await
        .unwrap_err();
    assert_eq!(e["code"], -32602);
}
