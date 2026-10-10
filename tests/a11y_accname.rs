//! Accessible name / description computation (accname 1.2 subset, HTML-AAM labelling).
//! Each positive case is paired with a one-input-changed control asserting the opposite.

use webfold::a11y::{
    accessible_description, accessible_name, accessible_name_with_sheet, NameComputer, NameSource,
};
use webfold::css::collect_stylesheet;
use webfold::dom::Document;
use webfold::headless::build_dom_tree;

fn doc(body: &str) -> Document {
    build_dom_tree(&format!("<html><body>{body}</body></html>"), "http://test/")
}

fn name(d: &Document, id: &str) -> String {
    accessible_name(d, d.get_element_by_id(id).expect("fixture id"))
}

fn desc(d: &Document, id: &str) -> String {
    accessible_description(d, d.get_element_by_id(id).expect("fixture id"))
}

#[test]
fn labelledby_with_multiple_ids_concatenates_in_listed_order() {
    let d = doc(
        r#"<span id="a">Billing</span><span id="b">Address</span><input id="x" aria-labelledby="a b">"#,
    );
    assert_eq!(name(&d, "x"), "Billing Address");
    let d = doc(
        r#"<span id="a">Billing</span><span id="b">Address</span><input id="x" aria-labelledby="b a">"#,
    );
    assert_eq!(
        name(&d, "x"),
        "Address Billing",
        "order follows the attribute, not the DOM"
    );
}

#[test]
fn labelledby_skips_dangling_ids_and_falls_back_when_none_resolve() {
    let d = doc(r#"<span id="a">Real</span><input id="x" aria-labelledby="nope a missing">"#);
    assert_eq!(name(&d, "x"), "Real");
    let d = doc(r#"<input id="x" aria-labelledby="nope" aria-label="Fallback">"#);
    assert_eq!(name(&d, "x"), "Fallback");
}

#[test]
fn labelledby_recurses_into_referenced_content_including_alt_and_aria_label() {
    let d = doc(
        r#"<div id="l">Save <img alt="draft" src="a.png"> <span aria-label="now">x</span></div><button id="b" aria-labelledby="l"></button>"#,
    );
    assert_eq!(name(&d, "b"), "Save draft now");
}

#[test]
fn referenced_nodes_own_labelledby_is_not_followed() {
    let d = doc(
        r#"<span id="other">Ignored</span><span id="l" aria-labelledby="other">Own text</span><button id="b" aria-labelledby="l"></button>"#,
    );
    assert_eq!(name(&d, "b"), "Own text");
}

#[test]
fn labelledby_cycles_terminate() {
    let d = doc(
        r#"<div id="a" aria-labelledby="b">A</div><div id="b" aria-labelledby="a">B</div><button id="x" aria-labelledby="a"></button><button id="s" aria-labelledby="s">self</button>"#,
    );
    assert_eq!(name(&d, "x"), "A");
    assert_eq!(
        name(&d, "s"),
        "self",
        "self reference falls through to the node's own content"
    );
}

#[test]
fn hidden_node_is_included_only_when_directly_referenced() {
    let d = doc(r#"<div id="l" hidden>Secret label</div><input id="x" aria-labelledby="l">"#);
    assert_eq!(name(&d, "x"), "Secret label");
    let d = doc(r#"<button id="b">Save <span hidden>secret</span></button>"#);
    assert_eq!(name(&d, "b"), "Save", "hidden descendants are skipped");
    let d = doc(r#"<button id="b">Save <span aria-hidden="true">secret</span></button>"#);
    assert_eq!(name(&d, "b"), "Save");
    let d = doc(r#"<button id="b">Save <span style="display:none">secret</span></button>"#);
    assert_eq!(name(&d, "b"), "Save");
}

#[test]
fn stylesheet_hiding_needs_the_sheet_aware_entry_point() {
    let d = build_dom_tree(
        r#"<html><head><style>.h{display:none}</style></head><body><button id="b">Save <span class="h">secret</span></button></body></html>"#,
        "http://t/",
    );
    let idx = d.get_element_by_id("b").unwrap();
    assert_eq!(
        accessible_name(&d, idx),
        "Save secret",
        "no sheet: class-hidden text is visible"
    );
    let sheet = collect_stylesheet(&d);
    assert_eq!(accessible_name_with_sheet(&d, &sheet, idx), "Save");
}

#[test]
fn fieldset_is_named_by_its_first_legend() {
    let d = doc(r#"<fieldset id="f"><legend>Shipping address</legend><input></fieldset>"#);
    assert_eq!(name(&d, "f"), "Shipping address");
    let d = doc(r#"<fieldset id="f"><input></fieldset>"#);
    assert_eq!(name(&d, "f"), "", "control: no legend, no name");
}

#[test]
fn table_is_named_by_its_caption_and_figure_by_figcaption() {
    let d = doc(r#"<table id="t"><caption>Q3 sales</caption><tr><td>1</td></tr></table>"#);
    assert_eq!(name(&d, "t"), "Q3 sales");
    let d = doc(r#"<table id="t"><tr><td>1</td></tr></table>"#);
    assert_eq!(name(&d, "t"), "");
    let d =
        doc(r#"<figure id="f"><img alt="x" src="a.png"><figcaption>A chart</figcaption></figure>"#);
    assert_eq!(name(&d, "f"), "A chart");
}

#[test]
fn embedded_textbox_value_is_part_of_the_label_but_the_root_is_not() {
    // accname example: the label contains another control whose value reads as part of the name.
    let d = doc(
        r#"<label for="x">Flash the screen <input type="text" value="5"> times</label><input id="x" type="text">"#,
    );
    assert_eq!(name(&d, "x"), "Flash the screen 5 times");
    // The root control inside its own label does not contribute its value.
    let d = doc(r#"<label>Phone <input id="p" type="text" value="555-1234"></label>"#);
    assert_eq!(name(&d, "p"), "Phone");
}

#[test]
fn embedded_select_and_range_values_are_included() {
    let d = doc(
        r#"<label for="x">Sort by <select><option>Name</option><option selected>Date</option></select> now</label><input id="x">"#,
    );
    assert_eq!(name(&d, "x"), "Sort by Date now");
    let d =
        doc(r#"<label for="x">Volume <input type="range" value="30"> level</label><input id="x">"#);
    assert_eq!(name(&d, "x"), "Volume 30 level");
    let d = doc(
        r#"<label for="x">Pick <select><option>First</option><option>Second</option></select></label><input id="x">"#,
    );
    assert_eq!(
        name(&d, "x"),
        "Pick First",
        "no selected option: first option of a single select"
    );
}

#[test]
fn label_content_uses_nested_img_alt() {
    let d = doc(r#"<label><img alt="Email" src="a.png"> <input id="e" type="text"></label>"#);
    assert_eq!(name(&d, "e"), "Email");
}

#[test]
fn implicit_label_only_names_its_first_labelable_descendant() {
    let d = doc(r#"<label>Name <input id="a" type="text"> <input id="b" type="text"></label>"#);
    assert_eq!(name(&d, "a"), "Name");
    assert_eq!(
        name(&d, "b"),
        "",
        "second control is not labelled by the wrapper"
    );
}

#[test]
fn label_for_pointing_elsewhere_overrides_wrapping() {
    let d = doc(
        r#"<label for="other">Other</label><label>Wrap <input id="a" type="text"></label><input id="other">"#,
    );
    assert_eq!(name(&d, "a"), "Wrap");
    assert_eq!(name(&d, "other"), "Other");
}

#[test]
fn multiple_labels_are_concatenated_in_document_order() {
    let d = doc(r#"<label for="x">First</label><label for="x">Second</label><input id="x">"#);
    assert_eq!(name(&d, "x"), "First Second");
}

#[test]
fn name_from_content_depends_on_role() {
    let d = doc(r#"<h2 id="h">Section <em>title</em></h2>"#);
    assert_eq!(name(&d, "h"), "Section title");
    let d = doc(r#"<div id="d" role="button">Click <b>me</b></div>"#);
    assert_eq!(name(&d, "d"), "Click me");
    let d = doc(r#"<div id="d">Plain text</div>"#);
    assert_eq!(name(&d, "d"), "", "generic role does not name from content");
    let d = doc(r#"<div id="d" role="dialog">Text</div>"#);
    assert_eq!(
        name(&d, "d"),
        "",
        "dialog is named by the author, not its content"
    );
}

#[test]
fn aria_label_wins_over_native_labelling_and_content() {
    let d = doc(r#"<button id="b" aria-label="Close dialog">x</button>"#);
    assert_eq!(name(&d, "b"), "Close dialog");
    let d = doc(r#"<label for="x">Visible</label><input id="x" aria-label="Override">"#);
    assert_eq!(name(&d, "x"), "Override");
}

#[test]
fn img_alt_empty_stops_the_computation_but_missing_alt_falls_to_title() {
    let d = doc(r#"<img id="i" alt="" title="Tooltip" src="a.png">"#);
    assert_eq!(name(&d, "i"), "");
    let d = doc(r#"<img id="i" title="Tooltip" src="a.png">"#);
    assert_eq!(name(&d, "i"), "Tooltip");
}

#[test]
fn input_buttons_use_value_then_defaults_and_image_inputs_use_alt() {
    let d = doc(
        r#"<input id="a" type="submit"><input id="b" type="submit" value="Go"><input id="c" type="image" alt="Search" src="s.png"><input id="d" type="reset">"#,
    );
    assert_eq!(name(&d, "a"), "Submit");
    assert_eq!(name(&d, "b"), "Go");
    assert_eq!(name(&d, "c"), "Search");
    assert_eq!(name(&d, "d"), "Reset");
}

#[test]
fn title_beats_placeholder_and_placeholder_is_the_last_resort() {
    let d = doc(r#"<input id="a" type="text" title="From title" placeholder="From placeholder">"#);
    assert_eq!(name(&d, "a"), "From title");
    let d = doc(r#"<input id="a" type="text" placeholder="From placeholder">"#);
    assert_eq!(name(&d, "a"), "From placeholder");
    let c = NameComputer::new(&d);
    assert_eq!(
        c.name_source(d.get_element_by_id("a").unwrap()).source,
        NameSource::Placeholder
    );
}

#[test]
fn svg_is_named_by_its_title_child_and_link_content_picks_it_up() {
    let d = doc(r#"<a id="l" href="/"><svg><title>Home</title></svg></a>"#);
    assert_eq!(name(&d, "l"), "Home");
    let d = doc(r#"<a id="l" href="/"><svg></svg></a>"#);
    assert_eq!(name(&d, "l"), "");
}

#[test]
fn name_source_reports_the_step_that_produced_the_name() {
    let d = doc(
        r#"<span id="s">S</span><button id="a" aria-labelledby="s"></button><button id="b" aria-label="B"></button><button id="c">C</button><div id="e" title="E"></div><label for="f">F</label><input id="f">"#,
    );
    let c = NameComputer::new(&d);
    let src = |id: &str| c.name_source(d.get_element_by_id(id).unwrap()).source;
    assert_eq!(src("a"), NameSource::LabelledBy);
    assert_eq!(src("b"), NameSource::AriaLabel);
    assert_eq!(src("c"), NameSource::Contents);
    assert_eq!(src("e"), NameSource::Title);
    assert_eq!(src("f"), NameSource::RelatedElement);
}

// ── descriptions ────────────────────────────────────────────────────────────────────────

#[test]
fn describedby_concatenates_referenced_text_in_order() {
    let d = doc(
        r#"<p id="h1">At least 8</p><p id="h2">characters</p><input id="x" aria-label="Password" aria-describedby="h1 h2">"#,
    );
    assert_eq!(desc(&d, "x"), "At least 8 characters");
    let d = doc(r#"<p id="h1">At least 8</p><input id="x" aria-label="Password">"#);
    assert_eq!(desc(&d, "x"), "", "control: no describedby, no description");
}

#[test]
fn description_falls_back_to_aria_description_then_unused_title() {
    let d =
        doc(r#"<button id="b" aria-label="Save" aria-description="Saves the draft">x</button>"#);
    assert_eq!(desc(&d, "b"), "Saves the draft");
    let d = doc(r#"<button id="b" title="Tooltip text">Save</button>"#);
    assert_eq!(
        desc(&d, "b"),
        "Tooltip text",
        "title is the description when the name came from content"
    );
    let d = doc(r#"<div id="b" title="Only title"></div>"#);
    assert_eq!(
        desc(&d, "b"),
        "",
        "title already used as the name is not repeated"
    );
}

#[test]
fn describedby_can_reference_hidden_content_and_survives_cycles() {
    let d = doc(r#"<div id="h" hidden>Hidden help</div><input id="x" aria-describedby="h">"#);
    assert_eq!(desc(&d, "x"), "Hidden help");
    let d =
        doc(r#"<input id="x" aria-describedby="x y"><div id="y" aria-describedby="x">Why</div>"#);
    assert_eq!(desc(&d, "x"), "Why");
}
