//! Accessibility tree: shape, stable ids, roles/names/descriptions, states and properties,
//! ignored reasons, parent/child consistency. Each assertion has a control that flips the
//! input and expects the opposite output.

use std::collections::HashSet;
use webfold::a11y::{ax_node_for, ax_tree, query_ax_tree, AxNode, AxValue, ROOT_ID};
use webfold::css::collect_stylesheet;
use webfold::dom::Document;
use webfold::headless::build_dom_tree;

fn build(head: &str, body: &str) -> (Document, Vec<AxNode>) {
    let d = build_dom_tree(
        &format!("<html lang=\"en\"><head><title>Doc title</title>{head}</head><body>{body}</body></html>"),
        "http://t/",
    );
    let sheet = collect_stylesheet(&d);
    let tree = ax_tree(&d, &sheet);
    (d, tree)
}

fn node<'t>(d: &Document, tree: &'t [AxNode], id: &str) -> &'t AxNode {
    let el = d.get_element_by_id(id).expect("fixture id");
    tree.iter()
        .find(|n| n.el_idx == Some(el))
        .expect("node for element")
}

#[test]
fn root_is_the_web_area_named_by_the_title_and_ids_are_stable() {
    let (d, t1) = build("", "<p id=\"p\">hi</p>");
    assert_eq!(t1[0].id, ROOT_ID);
    assert_eq!(t1[0].role, "RootWebArea");
    assert_eq!(t1[0].name, "Doc title");
    assert_eq!(t1[0].parent_id, None);
    let sheet = collect_stylesheet(&d);
    let t2 = ax_tree(&d, &sheet);
    assert_eq!(t1, t2, "same document, same tree and ids");
    let (_, t3) = build("", "<p id=\"p\">changed</p>");
    assert_eq!(
        t1.iter().map(|n| &n.id).collect::<Vec<_>>(),
        t3.iter().map(|n| &n.id).collect::<Vec<_>>(),
        "ids depend on structure, not text"
    );
}

#[test]
fn parent_and_child_links_are_consistent() {
    let (_, tree) = build(
        "",
        "<nav id=\"n\"><a href=\"/a\">A</a><ul><li>one</li></ul></nav><button>Go</button>",
    );
    let ids: HashSet<&str> = tree.iter().map(|n| n.id.as_str()).collect();
    assert_eq!(ids.len(), tree.len(), "ids unique");
    for n in &tree {
        for c in &n.children {
            assert!(ids.contains(c.as_str()), "child {c} of {} exists", n.id);
            let child = tree.iter().find(|x| &x.id == c).unwrap();
            assert_eq!(child.parent_id.as_deref(), Some(n.id.as_str()));
        }
        if let Some(p) = &n.parent_id {
            let parent = tree.iter().find(|x| &x.id == p).unwrap();
            assert!(parent.children.contains(&n.id));
        }
    }
}

#[test]
fn roles_names_and_descriptions() {
    let (d, tree) = build(
        "",
        r#"<h2 id="h">Section <em>title</em></h2>
<span id="hint">At least 8 chars</span>
<label for="pw">Password</label><input id="pw" type="password" aria-describedby="hint" required>
<button id="b" title="Tooltip">Save</button>
<nav id="nv" aria-label="Main"><a id="a" href="/x">Home</a></nav>"#,
    );
    let h = node(&d, &tree, "h");
    assert_eq!(
        (h.role.as_str(), h.name.as_str()),
        ("heading", "Section title")
    );
    assert_eq!(h.property("level"), Some(&AxValue::Int(2)));
    let pw = node(&d, &tree, "pw");
    assert_eq!(
        (pw.role.as_str(), pw.name.as_str()),
        ("textbox", "Password")
    );
    assert_eq!(pw.description, "At least 8 chars");
    assert_eq!(pw.property("required"), Some(&AxValue::Bool(true)));
    assert_eq!(pw.property("focusable"), Some(&AxValue::Bool(true)));
    let b = node(&d, &tree, "b");
    assert_eq!(
        (b.name.as_str(), b.description.as_str()),
        ("Save", "Tooltip")
    );
    let nav = node(&d, &tree, "nv");
    assert_eq!(
        (nav.role.as_str(), nav.name.as_str()),
        ("navigation", "Main")
    );
    let a = node(&d, &tree, "a");
    assert_eq!(a.property("url"), Some(&AxValue::Str("/x".into())));
    // Controls: a heading without level attribute is level 1 for h1, and no `required` appears
    // on a non-required field.
    let (d2, t2) = build("", r#"<h1 id="h">T</h1><input id="i" aria-label="x">"#);
    assert_eq!(
        node(&d2, &t2, "h").property("level"),
        Some(&AxValue::Int(1))
    );
    assert_eq!(node(&d2, &t2, "i").property("required"), None);
}

#[test]
fn states_checked_expanded_disabled_selected_pressed_invalid() {
    let (d, tree) = build(
        "",
        r#"<input id="c1" type="checkbox" checked aria-label="a">
<input id="c2" type="checkbox" aria-label="b">
<div id="c3" role="checkbox" aria-checked="mixed" tabindex="0" aria-label="c"></div>
<details id="dt" open><summary id="sm">More</summary>x</details>
<button id="bd" disabled>Off</button>
<button id="bp" aria-pressed="true">On</button>
<div role="listbox" aria-label="l"><div id="o1" role="option" aria-selected="true">one</div></div>
<input id="inv" aria-label="e" aria-invalid="true">
<button id="ex" aria-expanded="false" aria-haspopup="menu">Menu</button>"#,
    );
    let tok = |s: &str| AxValue::Token(s.into());
    assert_eq!(
        node(&d, &tree, "c1").property("checked"),
        Some(&tok("true"))
    );
    assert_eq!(
        node(&d, &tree, "c2").property("checked"),
        Some(&tok("false"))
    );
    assert_eq!(
        node(&d, &tree, "c3").property("checked"),
        Some(&tok("mixed"))
    );
    assert_eq!(
        node(&d, &tree, "dt").property("expanded"),
        Some(&AxValue::Bool(true))
    );
    assert_eq!(
        node(&d, &tree, "sm").property("expanded"),
        Some(&AxValue::Bool(true))
    );
    assert_eq!(
        node(&d, &tree, "bd").property("disabled"),
        Some(&AxValue::Bool(true))
    );
    assert_eq!(
        node(&d, &tree, "bp").property("pressed"),
        Some(&tok("true"))
    );
    assert_eq!(
        node(&d, &tree, "o1").property("selected"),
        Some(&AxValue::Bool(true))
    );
    assert_eq!(
        node(&d, &tree, "inv").property("invalid"),
        Some(&tok("true"))
    );
    let ex = node(&d, &tree, "ex");
    assert_eq!(ex.property("expanded"), Some(&AxValue::Bool(false)));
    assert_eq!(ex.property("haspopup"), Some(&tok("menu")));
    // Control: an enabled button has no `disabled` property.
    assert_eq!(node(&d, &tree, "bp").property("disabled"), None);
}

#[test]
fn values_for_textbox_select_and_range() {
    let (d, tree) = build(
        "",
        r#"<input id="t" type="text" value="hello" aria-label="t">
<select id="s" aria-label="s"><option>A</option><option selected>B</option></select>
<input id="r" type="range" min="0" max="10" value="4" aria-label="r">
<div id="sl" role="slider" tabindex="0" aria-valuenow="3" aria-valuemin="1" aria-valuemax="5" aria-label="v"></div>"#,
    );
    assert_eq!(node(&d, &tree, "t").value.as_deref(), Some("hello"));
    assert_eq!(node(&d, &tree, "s").value.as_deref(), Some("B"));
    assert_eq!(
        node(&d, &tree, "r").property("valuenow"),
        Some(&AxValue::Num(4.0))
    );
    assert_eq!(
        node(&d, &tree, "r").property("valuemax"),
        Some(&AxValue::Num(10.0))
    );
    assert_eq!(
        node(&d, &tree, "sl").property("valuenow"),
        Some(&AxValue::Num(3.0))
    );
    assert_eq!(
        node(&d, &tree, "sl").property("valuemin"),
        Some(&AxValue::Num(1.0))
    );
}

#[test]
fn ignored_nodes_carry_chromium_style_reasons() {
    let (d, tree) = build(
        "<style>.gone{display:none}.inv{visibility:hidden}</style>",
        r#"<p id="h" hidden>x</p><p id="g" class="gone">x</p><p id="v" class="inv">x</p><div id="ah" aria-hidden="true"><button id="inside">in</button></div><div id="pres" role="presentation">p</div><div id="plain"><span id="sp"></span></div><p id="shown">visible</p>"#,
    );
    let reasons = |id: &str| node(&d, &tree, id).ignored_reasons.clone();
    assert_eq!(reasons("h"), ["notRendered"]);
    assert_eq!(reasons("g"), ["notRendered"]);
    assert_eq!(reasons("v"), ["notVisible"]);
    assert_eq!(reasons("ah"), ["ariaHiddenElement"]);
    assert_eq!(reasons("inside"), ["ariaHiddenSubtree"]);
    assert_eq!(reasons("pres"), ["presentationalRole"]);
    assert_eq!(reasons("plain"), ["uninteresting"]);
    assert!(
        !node(&d, &tree, "shown").ignored,
        "control: a visible paragraph is exposed"
    );
    assert!(node(&d, &tree, "h").ignored);
}

#[test]
fn static_text_nodes_follow_their_parent_ignored_state() {
    let (d, tree) = build("", r#"<p id="p">Hello</p><p id="q" hidden>Secret</p>"#);
    let p = node(&d, &tree, "p");
    let text = tree
        .iter()
        .find(|n| Some(&n.id) == p.children.first())
        .unwrap();
    assert_eq!(
        (text.role.as_str(), text.name.as_str(), text.ignored),
        ("StaticText", "Hello", false)
    );
    let q = node(&d, &tree, "q");
    let hidden_text = tree
        .iter()
        .find(|n| Some(&n.id) == q.children.first())
        .unwrap();
    assert!(hidden_text.ignored);
}

#[test]
fn ax_node_for_matches_the_tree_entry_for_the_same_element() {
    let (d, tree) = build(
        "",
        r#"<button id="b" aria-label="Go">x</button><input id="i" type="checkbox" checked aria-label="c">"#,
    );
    for id in ["b", "i"] {
        let el = d.get_element_by_id(id).unwrap();
        let single = ax_node_for(&d, el).expect("node");
        let from_tree = node(&d, &tree, id);
        assert_eq!(
            &single, from_tree,
            "single-node and full-tree results agree for #{id}"
        );
    }
    assert!(ax_node_for(&d, 9999).is_none());
}

#[test]
fn query_ax_tree_filters_by_role_and_name_and_skips_ignored() {
    let (_, tree) = build(
        "",
        r#"<button>Save</button><button>Cancel</button><button hidden>Save</button><a href="/x">Save</a>"#,
    );
    assert_eq!(query_ax_tree(&tree, Some("Save"), Some("button")).len(), 1);
    assert_eq!(query_ax_tree(&tree, None, Some("button")).len(), 2);
    // button + link + the StaticText child of each; the hidden button and its text are ignored.
    assert_eq!(query_ax_tree(&tree, Some("Save"), None).len(), 4);
}
