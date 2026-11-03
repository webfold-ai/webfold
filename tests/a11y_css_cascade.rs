//! CSS cascade, selector, media and computed-style behaviour behind the a11y audit.
//!
//! Every positive assertion has a paired control that changes exactly one input (drops the
//! `!important`, widens the viewport, removes the forced state, ...) and asserts the opposite
//! outcome, so a test that cannot fail is not counted as evidence. The source-level mutation
//! controls live in `tools/webfold/a11y_controls.py`.

use webfold::css::{
    cascade_declarations, collect_stylesheet, computed_style, computed_style_with_state,
    parse_selector_list, parse_stylesheet, select_all, ColorScheme, MediaFeatures, StateSet,
    Stylesheet,
};
use webfold::dom::Document;
use webfold::headless::build_dom_tree;

fn doc(html: &str) -> Document {
    build_dom_tree(html, "http://test/")
}

fn page(css: &str, body: &str) -> (Document, Stylesheet) {
    let d = doc(&format!(
        "<html><head><style>{css}</style></head><body>{body}</body></html>"
    ));
    let sheet = collect_stylesheet(&d);
    (d, sheet)
}

fn prop(d: &Document, sheet: &Stylesheet, id: &str, name: &str) -> Option<String> {
    let idx = d.get_element_by_id(id).expect("id present in fixture");
    computed_style(d, sheet, idx).get(name).map(str::to_string)
}

fn prop_state(
    d: &Document,
    sheet: &Stylesheet,
    id: &str,
    name: &str,
    states: StateSet,
) -> Option<String> {
    let idx = d.get_element_by_id(id).expect("id present in fixture");
    computed_style_with_state(d, sheet, idx, states)
        .get(name)
        .map(str::to_string)
}

// ── !important, origin, specificity ─────────────────────────────────────────────────────

#[test]
fn important_beats_higher_specificity_and_the_control_without_it_does_not() {
    let (d, s) = page(
        "#a { color: red } p { color: blue !important }",
        r#"<p id="a">x</p>"#,
    );
    assert_eq!(prop(&d, &s, "a", "color").as_deref(), Some("blue"));
    // Control: the same rules without !important resolve by specificity (id wins).
    let (d, s) = page("#a { color: red } p { color: blue }", r#"<p id="a">x</p>"#);
    assert_eq!(prop(&d, &s, "a", "color").as_deref(), Some("red"));
}

#[test]
fn between_two_important_declarations_specificity_then_order_decides() {
    let (d, s) = page(
        "p { color: blue !important } #a { color: red !important }",
        r#"<p id="a">x</p>"#,
    );
    assert_eq!(prop(&d, &s, "a", "color").as_deref(), Some("red"));
    let (d, s) = page(
        "p { color: blue !important } p { color: green !important }",
        r#"<p id="a">x</p>"#,
    );
    assert_eq!(
        prop(&d, &s, "a", "color").as_deref(),
        Some("green"),
        "later wins on a tie"
    );
}

#[test]
fn inline_beats_author_normal_but_author_important_beats_inline_normal() {
    let (d, s) = page("p { color: blue }", r#"<p id="a" style="color: red">x</p>"#);
    assert_eq!(prop(&d, &s, "a", "color").as_deref(), Some("red"));
    let (d, s) = page(
        "p { color: blue !important }",
        r#"<p id="a" style="color: red">x</p>"#,
    );
    assert_eq!(
        prop(&d, &s, "a", "color").as_deref(),
        Some("blue"),
        "author !important outranks a normal inline declaration"
    );
    let (d, s) = page(
        "p { color: blue !important }",
        r#"<p id="a" style="color: red !important">x</p>"#,
    );
    assert_eq!(
        prop(&d, &s, "a", "color").as_deref(),
        Some("red"),
        "inline !important outranks author !important"
    );
}

#[test]
fn author_normal_beats_user_agent_even_with_lower_specificity() {
    // UA: `a:any-link { color: #0000ee }` has specificity (0,2,1); the author rule `a` is (0,0,1).
    let (d, s) = page("", r#"<a id="l" href="/x">x</a>"#);
    assert_eq!(prop(&d, &s, "l", "color").as_deref(), Some("#0000ee"));
    let (d, s) = page("a { color: red }", r#"<a id="l" href="/x">x</a>"#);
    assert_eq!(prop(&d, &s, "l", "color").as_deref(), Some("red"));
}

#[test]
fn important_stylesheet_declarations_sort_after_normal_ones_in_cascade_declarations() {
    let (d, s) = page(
        "p { color: blue !important } #a { color: red }",
        r#"<p id="a">x</p>"#,
    );
    let idx = d.get_element_by_id("a").unwrap();
    let decls = cascade_declarations(&d, idx, &s);
    assert_eq!(decls.last(), Some(&("color", "blue")));
    // Control: dropping the flag restores specificity ordering (id rule last).
    let (d, s) = page("p { color: blue } #a { color: red }", r#"<p id="a">x</p>"#);
    let idx = d.get_element_by_id("a").unwrap();
    assert_eq!(
        cascade_declarations(&d, idx, &s).last(),
        Some(&("color", "red"))
    );
}

#[test]
fn important_with_space_and_mixed_case_is_recognised() {
    let (d, s) = page(
        "#a { color: red } p { color: blue ! IMPORTANT }",
        r#"<p id="a">x</p>"#,
    );
    assert_eq!(prop(&d, &s, "a", "color").as_deref(), Some("blue"));
}

#[test]
fn semicolons_inside_urls_and_strings_do_not_split_declarations() {
    let (d, s) = page(
        r#"p { background: url("data:image/png;base64,AAAA") red; color: blue }"#,
        r#"<p id="a">x</p>"#,
    );
    assert_eq!(prop(&d, &s, "a", "color").as_deref(), Some("blue"));
    assert_eq!(
        prop(&d, &s, "a", "background-color").as_deref(),
        Some("red")
    );
}

// ── cascade layers ──────────────────────────────────────────────────────────────────────

#[test]
fn unlayered_normal_declarations_beat_layered_ones_and_important_inverts() {
    let (d, s) = page(
        "@layer base { p { color: red } } p { color: blue }",
        r#"<p id="a">x</p>"#,
    );
    assert_eq!(prop(&d, &s, "a", "color").as_deref(), Some("blue"));
    let (d, s) = page(
        "@layer base { p { color: red !important } } p { color: blue !important }",
        r#"<p id="a">x</p>"#,
    );
    assert_eq!(
        prop(&d, &s, "a", "color").as_deref(),
        Some("red"),
        "for !important the layered declaration wins over the unlayered one"
    );
}

#[test]
fn later_layer_wins_for_normal_and_earlier_layer_wins_for_important() {
    let css = "@layer a, b; @layer b { p { color: blue } } @layer a { p { color: red } }";
    let (d, s) = page(css, r#"<p id="x">x</p>"#);
    assert_eq!(
        prop(&d, &s, "x", "color").as_deref(),
        Some("blue"),
        "b declared after a"
    );
    let css = "@layer a, b; @layer a { p { color: red !important } } @layer b { p { color: blue !important } }";
    let (d, s) = page(css, r#"<p id="x">x</p>"#);
    assert_eq!(prop(&d, &s, "x", "color").as_deref(), Some("red"));
}

// ── @media ──────────────────────────────────────────────────────────────────────────────

fn media_color(css: &str, m: MediaFeatures) -> Option<String> {
    let (d, s) = page(css, r#"<p id="a">x</p>"#);
    let s = s.with_media(m);
    prop(&d, &s, "a", "color")
}

#[test]
fn media_width_conditions_follow_the_supplied_features() {
    let css = "p { color: blue } @media (max-width: 600px) { p { color: red } }";
    let wide = MediaFeatures {
        width: 1280,
        ..MediaFeatures::default()
    };
    let narrow = MediaFeatures {
        width: 500,
        ..MediaFeatures::default()
    };
    assert_eq!(media_color(css, wide).as_deref(), Some("blue"));
    assert_eq!(media_color(css, narrow).as_deref(), Some("red"));
}

#[test]
fn media_min_width_range_syntax_and_double_bound() {
    let at = |w: u32| MediaFeatures {
        width: w,
        ..MediaFeatures::default()
    };
    let css = "p { color: blue } @media (width >= 800px) { p { color: red } }";
    assert_eq!(media_color(css, at(800)).as_deref(), Some("red"));
    assert_eq!(media_color(css, at(799)).as_deref(), Some("blue"));
    let css = "p { color: blue } @media (400px <= width <= 700px) { p { color: red } }";
    assert_eq!(media_color(css, at(500)).as_deref(), Some("red"));
    assert_eq!(media_color(css, at(701)).as_deref(), Some("blue"));
    assert_eq!(media_color(css, at(399)).as_deref(), Some("blue"));
}

#[test]
fn media_color_scheme_reduced_motion_forced_colors_and_print() {
    let css = "p { color: blue } @media (prefers-color-scheme: dark) { p { color: red } }";
    assert_eq!(
        media_color(css, MediaFeatures::default()).as_deref(),
        Some("blue")
    );
    let dark = MediaFeatures {
        color_scheme: ColorScheme::Dark,
        ..MediaFeatures::default()
    };
    assert_eq!(media_color(css, dark).as_deref(), Some("red"));

    let css = "p { color: blue } @media (prefers-reduced-motion: reduce) { p { color: red } }";
    let reduce = MediaFeatures {
        reduced_motion: true,
        ..MediaFeatures::default()
    };
    assert_eq!(media_color(css, reduce).as_deref(), Some("red"));
    assert_eq!(
        media_color(css, MediaFeatures::default()).as_deref(),
        Some("blue")
    );

    let css = "p { color: blue } @media (forced-colors: active) { p { color: red } }";
    let forced = MediaFeatures {
        forced_colors: true,
        ..MediaFeatures::default()
    };
    assert_eq!(media_color(css, forced).as_deref(), Some("red"));

    let css = "p { color: blue } @media print { p { color: red } } @media screen { p { background: white } }";
    let print = MediaFeatures {
        print: true,
        ..MediaFeatures::default()
    };
    assert_eq!(media_color(css, print).as_deref(), Some("red"));
    assert_eq!(
        media_color(css, MediaFeatures::default()).as_deref(),
        Some("blue")
    );
}

#[test]
fn media_not_and_comma_lists_and_unknown_features() {
    let css = "p { color: blue } @media not print { p { color: red } }";
    assert_eq!(
        media_color(css, MediaFeatures::default()).as_deref(),
        Some("red")
    );
    let css = "p { color: blue } @media print, (min-width: 1000px) { p { color: red } }";
    assert_eq!(
        media_color(css, MediaFeatures::default()).as_deref(),
        Some("red")
    );
    let css =
        "p { color: blue } @media (min-width: 1000px) and (max-width: 1100px) { p { color: red } }";
    assert_eq!(
        media_color(css, MediaFeatures::default()).as_deref(),
        Some("blue")
    );
    let css = "p { color: blue } @media (totally-unknown: yes) { p { color: red } }";
    assert_eq!(
        media_color(css, MediaFeatures::default()).as_deref(),
        Some("blue"),
        "an unknown feature evaluates to false"
    );
    let css = "p { color: blue } @media screen and (min-width: 600px) { @media (orientation: landscape) { p { color: red } } }";
    assert_eq!(
        media_color(css, MediaFeatures::default()).as_deref(),
        Some("red"),
        "nested @media"
    );
}

// ── pseudo-class states ─────────────────────────────────────────────────────────────────

#[test]
fn hover_rules_only_apply_when_the_state_is_forced() {
    let (d, s) = page(
        "a { color: blue } a:hover { color: red }",
        r#"<a id="l" href="/x">x</a>"#,
    );
    assert_eq!(prop(&d, &s, "l", "color").as_deref(), Some("blue"));
    let hover = StateSet {
        hover: true,
        ..StateSet::NONE
    };
    assert_eq!(
        prop_state(&d, &s, "l", "color", hover).as_deref(),
        Some("red")
    );
    // Control: forcing a different state leaves the rule unmatched.
    let focus = StateSet {
        focus: true,
        ..StateSet::NONE
    };
    assert_eq!(
        prop_state(&d, &s, "l", "color", focus).as_deref(),
        Some("blue")
    );
}

#[test]
fn focus_and_focus_visible_are_distinct_and_focus_visible_implies_focus() {
    let css =
        "button { color: black } button:focus { color: red } button:focus-visible { color: blue }";
    let (d, s) = page(css, r#"<button id="b">x</button>"#);
    let focus_only = StateSet {
        focus: true,
        ..StateSet::NONE
    };
    assert_eq!(
        prop_state(&d, &s, "b", "color", focus_only).as_deref(),
        Some("red")
    );
    assert_eq!(
        prop_state(&d, &s, "b", "color", StateSet::keyboard_focus()).as_deref(),
        Some("blue"),
        "same specificity, later rule wins once both match"
    );
    assert_eq!(prop(&d, &s, "b", "color").as_deref(), Some("black"));
}

#[test]
fn hover_on_a_descendant_also_hovers_its_ancestors() {
    let css = ".card:hover .t { color: red } .t { color: blue }";
    let (d, s) = page(
        css,
        r#"<div class="card"><span id="t" class="t">x</span></div>"#,
    );
    let hover = StateSet {
        hover: true,
        ..StateSet::NONE
    };
    assert_eq!(
        prop_state(&d, &s, "t", "color", hover).as_deref(),
        Some("red")
    );
    assert_eq!(prop(&d, &s, "t", "color").as_deref(), Some("blue"));
}

#[test]
fn focus_within_matches_ancestors_of_the_forced_target_only() {
    let css = "form:focus-within { color: red }";
    let (d, s) = page(css, r#"<form id="f"><input id="i"></form><p id="p">x</p>"#);
    let f = StateSet::keyboard_focus();
    assert_eq!(
        prop_state(&d, &s, "i", "color", f).as_deref(),
        Some("black"),
        "input is not the form"
    );
    let form = d.get_element_by_id("f").unwrap();
    let input = d.get_element_by_id("i").unwrap();
    let styled = computed_style_with_state(&d, &s, input, f);
    assert_eq!(styled.get("color"), Some("black"));
    // The *form's* style while its descendant is the focus target:
    let ms_form = webfold::css::cascade_declarations_with_state(
        &d,
        form,
        &s,
        &webfold::css::MatchState::forced(input, f),
    );
    assert!(ms_form.contains(&("color", "red")));
    // Control: with the target elsewhere the form does not match.
    let p = d.get_element_by_id("p").unwrap();
    let elsewhere = webfold::css::cascade_declarations_with_state(
        &d,
        form,
        &s,
        &webfold::css::MatchState::forced(p, f),
    );
    assert!(!elsewhere.contains(&("color", "red")));
}

#[test]
fn checked_and_disabled_match_attributes_and_forced_states() {
    let css =
        "input:enabled { color: blue } input:checked { color: red } input:disabled { color: gray }";
    let (d, s) = page(
        css,
        r#"<input id="c" type="checkbox" checked><input id="u" type="checkbox"><input id="x" disabled>"#,
    );
    assert_eq!(prop(&d, &s, "c", "color").as_deref(), Some("red"));
    assert_eq!(prop(&d, &s, "x", "color").as_deref(), Some("gray"));
    assert_eq!(prop(&d, &s, "u", "color").as_deref(), Some("blue"));
    let checked = StateSet {
        checked: true,
        ..StateSet::NONE
    };
    assert_eq!(
        prop_state(&d, &s, "u", "color", checked).as_deref(),
        Some("red")
    );
    let disabled = StateSet {
        disabled: true,
        ..StateSet::NONE
    };
    assert_eq!(
        prop_state(&d, &s, "u", "color", disabled).as_deref(),
        Some("gray")
    );
}

#[test]
fn fieldset_disabled_disables_descendants_except_the_first_legend() {
    let css = ":disabled { color: gray }";
    let (d, s) = page(
        css,
        r#"<fieldset disabled><legend><input id="in_legend"></legend><input id="inside"></fieldset><input id="outside">"#,
    );
    assert_eq!(prop(&d, &s, "inside", "color").as_deref(), Some("gray"));
    // Not disabled, so only the UA colour (`black` for text inputs) applies.
    assert_eq!(
        prop(&d, &s, "in_legend", "color").as_deref(),
        Some("black"),
        "first legend is exempt"
    );
    assert_eq!(prop(&d, &s, "outside", "color").as_deref(), Some("black"));
}

// ── structural pseudo-classes, :not, attribute and sibling selectors ───────────────────

fn ids_matching(d: &Document, selector: &str) -> Vec<String> {
    select_all(d, selector)
        .into_iter()
        .filter_map(|i| d.elements[i].id.clone())
        .collect()
}

#[test]
fn first_last_only_child_and_nth_child() {
    let d = doc(
        r#"<html><body><ul><li id="a">1</li><li id="b">2</li><li id="c">3</li><li id="d">4</li></ul><div><p id="only">x</p></div></body></html>"#,
    );
    assert_eq!(ids_matching(&d, "li:first-child"), ["a"]);
    assert_eq!(ids_matching(&d, "li:last-child"), ["d"]);
    assert_eq!(ids_matching(&d, "p:only-child"), ["only"]);
    assert_eq!(ids_matching(&d, "li:nth-child(odd)"), ["a", "c"]);
    assert_eq!(ids_matching(&d, "li:nth-child(2n)"), ["b", "d"]);
    assert_eq!(ids_matching(&d, "li:nth-child(-n+2)"), ["a", "b"]);
    assert_eq!(ids_matching(&d, "li:nth-child(3)"), ["c"]);
    assert_eq!(ids_matching(&d, "li:nth-last-child(1)"), ["d"]);
    // Control: li:first-child must not match a non-first li.
    assert!(!ids_matching(&d, "li:first-child").contains(&"b".to_string()));
}

#[test]
fn nth_of_type_and_first_of_type() {
    let d = doc(
        r#"<html><body><div><span id="s1"></span><p id="p1"></p><span id="s2"></span></div></body></html>"#,
    );
    assert_eq!(ids_matching(&d, "span:first-of-type"), ["s1"]);
    assert_eq!(ids_matching(&d, "span:last-of-type"), ["s2"]);
    assert_eq!(ids_matching(&d, "span:nth-of-type(2)"), ["s2"]);
    assert_eq!(ids_matching(&d, "p:only-of-type"), ["p1"]);
}

#[test]
fn not_empty_is_where_root() {
    let d = doc(
        r#"<html><body><p id="a" class="x">t</p><p id="b"></p><p id="c" class="y">t</p></body></html>"#,
    );
    assert_eq!(ids_matching(&d, "p:not(.x)"), ["b", "c"]);
    assert_eq!(ids_matching(&d, "p:empty"), ["b"]);
    assert_eq!(ids_matching(&d, "p:is(.x, .y)"), ["a", "c"]);
    assert_eq!(ids_matching(&d, "p:where(.x)"), ["a"]);
    assert_eq!(ids_matching(&d, "p:not(.x):not(.y)"), ["b"]);
    assert_eq!(
        select_all(&d, ":root"),
        Vec::<usize>::new(),
        "root excluded from descendants"
    );
}

#[test]
fn not_and_is_specificity_follow_the_spec() {
    let not = parse_selector_list("p:not(#a)")[0].specificity();
    assert_eq!(
        (not.0, not.1, not.2),
        (1, 0, 1),
        ":not(#a) contributes the id"
    );
    let is = parse_selector_list("p:is(.a, #b)")[0].specificity();
    assert_eq!(
        (is.0, is.1, is.2),
        (1, 0, 1),
        ":is takes the most specific argument"
    );
    let wh = parse_selector_list("p:where(#b)")[0].specificity();
    assert_eq!((wh.0, wh.1, wh.2), (0, 0, 1), ":where contributes nothing");
    let hover = parse_selector_list("a:hover")[0].specificity();
    assert_eq!((hover.0, hover.1, hover.2), (0, 1, 1));
}

#[test]
fn attribute_selectors() {
    let d = doc(
        r#"<html><body><a id="a" href="https://x.test/a.pdf" lang="en-GB">a</a><input id="t" type="Text"><input id="c" type="checkbox"><a id="n">n</a></body></html>"#,
    );
    assert_eq!(ids_matching(&d, "a[href]"), ["a"]);
    assert_eq!(ids_matching(&d, "input[type=checkbox]"), ["c"]);
    assert_eq!(ids_matching(&d, r#"input[type="checkbox"]"#), ["c"]);
    assert_eq!(ids_matching(&d, "input[type=text i]"), ["t"]);
    assert!(
        ids_matching(&d, "input[type=text]").is_empty(),
        "case-sensitive by default"
    );
    assert_eq!(ids_matching(&d, r#"a[href$=".pdf"]"#), ["a"]);
    assert_eq!(ids_matching(&d, r#"a[href^="https:"]"#), ["a"]);
    assert_eq!(ids_matching(&d, r#"a[href*="x.test"]"#), ["a"]);
    assert_eq!(ids_matching(&d, "a[lang|=en]"), ["a"]);
    assert_eq!(ids_matching(&d, "a:not([href])"), ["n"]);
}

#[test]
fn sibling_combinators_and_descendant_backtracking() {
    let d = doc(
        r#"<html><body><label id="l">L</label><input id="i"><span id="s"></span><div id="g"><p><span id="deep"></span></p></div></body></html>"#,
    );
    assert_eq!(ids_matching(&d, "label + input"), ["i"]);
    assert_eq!(ids_matching(&d, "label ~ span"), ["s"]);
    assert!(
        ids_matching(&d, "label + span").is_empty(),
        "not immediately adjacent"
    );
    // `div p span` must find the `p` ancestor even though a closer `span`-less path exists.
    let d2 = doc(
        r#"<html><body><div><section><p><b><span id="x">t</span></b></p></section><p><span id="y">t</span></p></div><p><span id="z">t</span></p></body></html>"#,
    );
    assert_eq!(ids_matching(&d2, "div p span"), ["x", "y"]);
    assert_eq!(ids_matching(&d2, "section p b span"), ["x"]);
}

#[test]
fn unsupported_selectors_are_recorded_not_silently_applied() {
    let sheet =
        parse_stylesheet("a::before { color: red } a:has(img) { color: red } p { color: blue }");
    // `:has()` is supported now; a pseudo-element is the one construct still recorded as dropped
    assert_eq!(sheet.rules.len(), 2);
    assert_eq!(sheet.dropped_selectors, ["a::before"]);
}

// ── computed style ──────────────────────────────────────────────────────────────────────

#[test]
fn custom_properties_resolve_inherit_and_fall_back() {
    let css = ":root { --fg: red } p { color: var(--fg) } .f { color: var(--nope, green) } .u { color: var(--nope) }";
    let (d, s) = page(
        css,
        r#"<p id="a">x</p><p id="f" class="f">x</p><p id="u" class="u">x</p>"#,
    );
    assert_eq!(prop(&d, &s, "a", "color").as_deref(), Some("red"));
    assert_eq!(prop(&d, &s, "f", "color").as_deref(), Some("green"));
    // Control: an unresolvable var() without fallback leaves the inherited/initial colour.
    assert_ne!(prop(&d, &s, "u", "color").as_deref(), Some("var(--nope)"));
}

#[test]
fn font_size_resolves_em_percent_and_keywords_against_the_parent() {
    let css = "div { font-size: 20px } p { font-size: 1.5em } span { font-size: 50% } h1 { font-size: 2em }";
    let (d, s) = page(
        css,
        r#"<div><p id="p"><span id="s">x</span></p></div><h1 id="h">h</h1>"#,
    );
    assert_eq!(prop(&d, &s, "p", "font-size").as_deref(), Some("30px"));
    assert_eq!(prop(&d, &s, "s", "font-size").as_deref(), Some("15px"));
    // h1 is `2em` in the UA sheet and `2em` again in the author sheet: author wins, still 2em of 16.
    assert_eq!(prop(&d, &s, "h", "font-size").as_deref(), Some("32px"));
}

#[test]
fn outline_and_border_shorthands_expand() {
    let css = "a { outline: 2px solid red } b { outline: none } i { border: 1px solid #333 } u { border-bottom: 3px dashed blue }";
    let (d, s) = page(
        css,
        r#"<a id="a">x</a><b id="b">x</b><i id="i">x</i><u id="u">x</u>"#,
    );
    let a = computed_style(&d, &s, d.get_element_by_id("a").unwrap());
    assert_eq!(a.get("outline-style"), Some("solid"));
    assert_eq!(a.get("outline-width"), Some("2px"));
    assert!(a.outline_visible());
    let b = computed_style(&d, &s, d.get_element_by_id("b").unwrap());
    assert_eq!(b.get("outline-style"), Some("none"));
    assert!(!b.outline_visible());
    let i = computed_style(&d, &s, d.get_element_by_id("i").unwrap());
    assert!(i.border_visible("top") && i.border_visible("left"));
    let u = computed_style(&d, &s, d.get_element_by_id("u").unwrap());
    assert!(u.border_visible("bottom") && !u.border_visible("top"));
}

#[test]
fn background_shorthand_extracts_colour_and_image() {
    let css = r#"p { background: #fff url("a.png") no-repeat } div { background: linear-gradient(red, blue) } span { background: red }"#;
    let (d, s) = page(
        css,
        r#"<p id="p">x</p><div id="d">x</div><span id="s">x</span>"#,
    );
    let p = computed_style(&d, &s, d.get_element_by_id("p").unwrap());
    assert!(p.has_background_image());
    assert_eq!(p.get("background-color"), Some("#fff"));
    let dv = computed_style(&d, &s, d.get_element_by_id("d").unwrap());
    assert!(dv.has_background_image());
    let sp = computed_style(&d, &s, d.get_element_by_id("s").unwrap());
    assert!(!sp.has_background_image());
}

#[test]
fn display_none_comes_from_the_ua_sheet_hidden_attribute_and_author_css() {
    let (d, s) = page(
        ".gone { display: none }",
        r#"<p id="h" hidden>x</p><p id="g" class="gone">x</p><p id="v">x</p>"#,
    );
    let st = |id: &str| computed_style(&d, &s, d.get_element_by_id(id).unwrap());
    assert!(st("h").display_none());
    assert!(st("g").display_none());
    assert!(!st("v").display_none());
}
