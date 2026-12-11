//! Tests for the structure rules: each rule has HTML that breaks it, HTML that passes it, and
//! (where the rule can select nothing) HTML that makes it not applicable.

use super::autocomplete::is_valid_autofill;
use super::iso639::is_valid_language;
use super::lang::base_lang;
use super::util::leading_int;
use super::RULES;
use crate::css::parse_stylesheet;
use crate::headless::build_dom_tree;
use crate::layout::ElementRect;
use crate::lighthouse::axe::{AxeCx, Outcome, RuleDef};

/// Wrap a fragment in a full document, as a real page is: the parser keeps only one top-level
/// element of a bare fragment.
fn page(html: &str) -> String {
    if html.contains("<html") {
        html.to_string()
    } else {
        format!("<!doctype html><html><head><title>t</title></head><body>{html}</body></html>")
    }
}

/// The rule with id `id` from `rules`.
fn find<'a>(rules: &'a [RuleDef], id: &str) -> &'a RuleDef {
    rules
        .iter()
        .find(|r| r.id == id)
        .unwrap_or_else(|| panic!("no rule {id}"))
}

/// Run one rule over a page, with a stylesheet and with the boxes the rules that measure
/// something are given.
fn run_rule(
    rule: &RuleDef,
    html: &str,
    css: &str,
    boxes: &[(&str, i64, i64, i64, i64)],
) -> Outcome {
    let doc = build_dom_tree(&page(html), "https://example.test/page");
    let sheet = parse_stylesheet(css);
    let rects: Vec<ElementRect> = boxes
        .iter()
        .filter_map(|&(id_attr, x, y, w, h)| {
            doc.get_element_by_id(id_attr)
                .map(|el_idx| ElementRect { el_idx, x, y, w, h })
        })
        .collect();
    let cx = AxeCx {
        doc: &doc,
        sheet: &sheet,
        rects: &rects,
        viewport_width: 1280,
        viewport_height: 800,
    };
    (rule.check)(&cx)
}

fn run(id: &str, html: &str) -> Outcome {
    run_rule(find(RULES, id), html, "", &[])
}

fn violation_count(o: &Outcome) -> usize {
    match o {
        Outcome::Violation(n) => n.len(),
        _ => 0,
    }
}

fn assert_violation(id: &str, html: &str) {
    let o = run(id, html);
    assert!(
        violation_count(&o) > 0,
        "{id} should be a violation for {html}, got {o:?}"
    );
}

fn assert_pass(id: &str, html: &str) {
    let o = run(id, html);
    assert!(
        matches!(o, Outcome::Pass),
        "{id} should pass for {html}, got {o:?}"
    );
}

fn assert_not_applicable(id: &str, html: &str) {
    let o = run(id, html);
    assert!(
        matches!(o, Outcome::NotApplicable),
        "{id} should be not applicable for {html}, got {o:?}"
    );
}

fn assert_incomplete(id: &str, html: &str) {
    let o = run(id, html);
    assert!(
        matches!(o, Outcome::Incomplete(ref n) if !n.is_empty()),
        "{id} should be incomplete for {html}, got {o:?}"
    );
}

/// One test per rule: the failing HTML (with its node count), the undecided HTML, the passing
/// HTML, and the HTML with nothing to select.
///
/// A dash (`"-"`) in a slot means the rule has no such case: a rule that can only fail has no
/// passing page, a rule that always selects something has no page it does not apply to, and a
/// rule whose facts are always computable has no undecided page.
macro_rules! rule_cases {
    ($(
        $test:ident : $id:literal,
        kind = $kind:ident,
        fail = $fail:literal,
        nodes = $n:literal,
        css = $css:literal,
        boxes = [$($box:expr),*],
        undecided = $und:literal,
        undecided_css = $ucss:literal,
        undecided_boxes = [$($ubox:expr),*],
        pass = $pass:literal,
        pass_css = $pcss:literal,
        pass_boxes = [$($pbox:expr),*],
        na = $na:literal;
    )*) => {
        $(
            #[test]
            fn $test() {
                let rule = find(RULES, $id);
                let out = run_rule(rule, $fail, $css, &[$($box,)*]);
                match stringify!($kind) {
                    "violation" => match &out {
                        Outcome::Violation(nodes) => assert_eq!(nodes.len(), $n, "{nodes:?}"),
                        other => panic!("{} should be a violation, got {other:?}", $id),
                    },
                    "review" => match &out {
                        Outcome::Incomplete(nodes) => assert_eq!(nodes.len(), $n, "{nodes:?}"),
                        other => panic!("{} should be a review, got {other:?}", $id),
                    },
                    other => panic!("unknown kind {other}"),
                }
                if $und != "-" {
                    let out = run_rule(rule, $und, $ucss, &[$($ubox,)*]);
                    assert!(
                        matches!(out, Outcome::Incomplete(ref nodes) if !nodes.is_empty()),
                        "{} should be undecided, got {out:?}", $id
                    );
                }
                if $pass != "-" {
                    let out = run_rule(rule, $pass, $pcss, &[$($pbox,)*]);
                    assert!(matches!(out, Outcome::Pass), "{} should pass, got {out:?}", $id);
                }
                if $na != "-" {
                    let out = run_rule(rule, $na, "", &[]);
                    assert!(
                        matches!(out, Outcome::NotApplicable),
                        "{} should be not applicable, got {out:?}", $id
                    );
                }
            }
        )*
    };
}

#[test]
fn every_structure_rule_is_registered_once() {
    let ids: Vec<&str> = RULES.iter().map(|r| r.id).collect();
    for id in [
        "accesskeys",
        "bypass",
        "definition-list",
        "dlitem",
        "empty-heading",
        "heading-order",
        "html-has-lang",
        "html-lang-valid",
        "html-xml-lang-mismatch",
        "valid-lang",
        "landmark-one-main",
        "list",
        "listitem",
        "skip-link",
        "tabindex",
        "table-duplicate-name",
        "table-fake-caption",
        "td-has-header",
        "td-headers-attr",
        "th-has-data-cells",
        "autocomplete-valid",
        "meta-refresh",
        "meta-viewport",
        "duplicate-id",
        "duplicate-id-active",
        "empty-table-header",
        "focus-order-semantics",
        "frame-focusable-content",
        "frame-tested",
        "frame-title-unique",
        "hidden-content",
        "landmark-banner-is-top-level",
        "landmark-complementary-is-top-level",
        "landmark-contentinfo-is-top-level",
        "landmark-main-is-top-level",
        "landmark-no-duplicate-banner",
        "landmark-no-duplicate-contentinfo",
        "landmark-no-duplicate-main",
        "landmark-unique",
        "meta-refresh-no-exceptions",
        "meta-viewport-large",
        "page-has-heading-one",
        "p-as-heading",
        "region",
        "scope-attr-valid",
        "scrollable-region-focusable",
    ] {
        assert_eq!(ids.iter().filter(|&&i| i == id).count(), 1, "rule {id}");
    }
    assert_eq!(ids.len(), 46);
}

// ── lists ───────────────────────────────────────────────────────────────────────────────

#[test]
fn list_violation_has_a_non_item_child() {
    assert_violation("list", "<ul><div>x</div></ul>");
}

#[test]
fn list_pass_with_items() {
    assert_pass("list", "<ul><li>a</li><li>b</li></ul>");
}

#[test]
fn list_not_applicable_without_lists() {
    assert_not_applicable("list", "<p>no list here</p>");
}

#[test]
fn listitem_violation_outside_a_list() {
    assert_violation("listitem", "<div><li>a</li></div>");
}

#[test]
fn listitem_pass_inside_a_list() {
    assert_pass("listitem", "<ol><li>a</li></ol>");
}

#[test]
fn listitem_not_applicable_without_items() {
    assert_not_applicable("listitem", "<p>none</p>");
}

#[test]
fn definition_list_violation_when_dd_has_no_dt() {
    assert_violation("definition-list", "<dl><dd>orphan</dd></dl>");
}

#[test]
fn definition_list_pass_with_paired_terms() {
    assert_pass("definition-list", "<dl><dt>term</dt><dd>detail</dd></dl>");
}

#[test]
fn definition_list_not_applicable_without_dl() {
    assert_not_applicable("definition-list", "<p>no definitions</p>");
}

#[test]
fn dlitem_violation_outside_a_dl() {
    assert_violation("dlitem", "<div><dt>term</dt></div>");
}

#[test]
fn dlitem_pass_inside_a_dl() {
    assert_pass("dlitem", "<dl><dt>term</dt><dd>detail</dd></dl>");
}

#[test]
fn dlitem_not_applicable_without_terms() {
    assert_not_applicable("dlitem", "<ul><li>x</li></ul>");
}

// ── headings ────────────────────────────────────────────────────────────────────────────

#[test]
fn empty_heading_violation_has_no_text() {
    assert_violation("empty-heading", "<h2></h2>");
}

#[test]
fn empty_heading_pass_with_text() {
    assert_pass("empty-heading", "<h2>Title</h2>");
}

#[test]
fn empty_heading_pass_with_aria_label() {
    assert_pass("empty-heading", r#"<h2 aria-label="Menu"></h2>"#);
}

#[test]
fn empty_heading_not_applicable_without_headings() {
    assert_not_applicable("empty-heading", "<p>text</p>");
}

#[test]
fn heading_order_violation_skips_a_level() {
    assert_violation("heading-order", "<h1>a</h1><h3>b</h3>");
}

#[test]
fn heading_order_pass_when_levels_step_by_one() {
    assert_pass("heading-order", "<h1>a</h1><h2>b</h2><h3>c</h3><h2>d</h2>");
}

#[test]
fn heading_order_not_applicable_without_headings() {
    assert_not_applicable("heading-order", "<p>text</p>");
}

// ── language ────────────────────────────────────────────────────────────────────────────

#[test]
fn html_has_lang_violation_without_lang() {
    assert_violation("html-has-lang", "<html><body>x</body></html>");
}

#[test]
fn html_has_lang_violation_with_only_xml_lang() {
    assert_violation(
        "html-has-lang",
        r#"<html xml:lang="en"><body>x</body></html>"#,
    );
}

#[test]
fn html_has_lang_pass_with_lang() {
    assert_pass("html-has-lang", r#"<html lang="en"><body>x</body></html>"#);
}

#[test]
fn html_lang_valid_violation_for_unknown_code() {
    assert_violation(
        "html-lang-valid",
        r#"<html lang="xx-bogus"><body>x</body></html>"#,
    );
}

#[test]
fn html_lang_valid_pass_for_known_code_with_region() {
    assert_pass(
        "html-lang-valid",
        r#"<html lang="en-US"><body>x</body></html>"#,
    );
}

#[test]
fn html_lang_valid_not_applicable_without_lang() {
    assert_not_applicable("html-lang-valid", "<html><body>x</body></html>");
}

#[test]
fn html_xml_lang_mismatch_violation_for_different_languages() {
    assert_violation(
        "html-xml-lang-mismatch",
        r#"<html lang="en" xml:lang="fr"><body>x</body></html>"#,
    );
}

#[test]
fn html_xml_lang_mismatch_pass_for_same_primary_language() {
    assert_pass(
        "html-xml-lang-mismatch",
        r#"<html lang="en-GB" xml:lang="en"><body>x</body></html>"#,
    );
}

#[test]
fn html_xml_lang_mismatch_not_applicable_with_one_attribute() {
    assert_not_applicable(
        "html-xml-lang-mismatch",
        r#"<html lang="en"><body>x</body></html>"#,
    );
}

#[test]
fn valid_lang_violation_on_a_span_with_text() {
    assert_violation("valid-lang", r#"<p><span lang="klingon-x">text</span></p>"#);
}

#[test]
fn valid_lang_pass_for_a_known_span_language() {
    assert_pass("valid-lang", r#"<p><span lang="fr">texte</span></p>"#);
}

#[test]
fn valid_lang_not_applicable_without_lang_attributes() {
    assert_not_applicable("valid-lang", "<p>plain</p>");
}

// ── keyboard and navigation ─────────────────────────────────────────────────────────────

#[test]
fn accesskeys_violation_for_a_duplicate_key() {
    assert_violation(
        "accesskeys",
        r#"<a href="/a" accesskey="s">A</a><button accesskey="S">B</button>"#,
    );
}

#[test]
fn accesskeys_pass_for_distinct_keys() {
    assert_pass(
        "accesskeys",
        r#"<a accesskey="s">A</a><a accesskey="t">B</a>"#,
    );
}

#[test]
fn accesskeys_not_applicable_without_keys() {
    assert_not_applicable("accesskeys", "<p>x</p>");
}

#[test]
fn bypass_is_undecided_when_no_bypass_mechanism_exists() {
    assert_incomplete("bypass", r#"<a href="/x">x</a><div>y</div>"#);
}

#[test]
fn bypass_pass_with_an_internal_skip_link() {
    assert_pass(
        "bypass",
        r##"<a href="#main">skip</a><div id="main">x</div>"##,
    );
}

#[test]
fn bypass_not_applicable_without_links() {
    assert_not_applicable("bypass", "<p>no links</p>");
}

#[test]
fn landmark_one_main_violation_without_main() {
    assert_violation("landmark-one-main", "<div>x</div>");
}

#[test]
fn landmark_one_main_pass_with_main() {
    assert_pass("landmark-one-main", "<main>x</main>");
}

#[test]
fn landmark_one_main_fails_when_the_main_landmark_is_hidden() {
    // axe's `page-has-main` counts a main landmark *visible to assistive technology*, so a body
    // hidden with `aria-hidden="true"` leaves the page with none.
    assert_violation(
        "landmark-one-main",
        r#"<html><body aria-hidden="true"><main>x</main></body></html>"#,
    );
}

#[test]
fn skip_link_violation_when_target_is_missing() {
    assert_violation(
        "skip-link",
        r##"<a href="#nowhere" style="position:absolute;left:-9999px">Skip</a><main>x</main>"##,
    );
}

#[test]
fn skip_link_pass_when_target_exists() {
    assert_pass(
        "skip-link",
        r##"<a href="#main" style="position:absolute;left:-9999px">Skip</a><main id="main">x</main>"##,
    );
}

#[test]
fn skip_link_not_applicable_when_link_is_visible() {
    assert_not_applicable(
        "skip-link",
        r##"<a href="#main">Visible</a><main id="main">x</main>"##,
    );
}

#[test]
fn tabindex_violation_for_positive_value() {
    assert_violation("tabindex", r#"<div tabindex="2">x</div>"#);
}

#[test]
fn tabindex_pass_for_zero_and_negative() {
    assert_pass(
        "tabindex",
        r#"<div tabindex="0">x</div><button tabindex="-1">b</button>"#,
    );
}

#[test]
fn tabindex_not_applicable_without_attribute() {
    assert_not_applicable("tabindex", "<p>x</p>");
}

// ── tables ──────────────────────────────────────────────────────────────────────────────

#[test]
fn table_duplicate_name_violation_when_summary_repeats_caption() {
    assert_violation(
        "table-duplicate-name",
        r#"<table summary="Sales"><caption>sales</caption><tr><td>1</td></tr></table>"#,
    );
}

#[test]
fn table_duplicate_name_pass_with_distinct_summary() {
    assert_pass(
        "table-duplicate-name",
        r#"<table summary="Quarterly figures"><caption>Sales</caption><tr><td>1</td></tr></table>"#,
    );
}

#[test]
fn table_duplicate_name_not_applicable_without_tables() {
    assert_not_applicable("table-duplicate-name", "<p>x</p>");
}

#[test]
fn table_fake_caption_violation_for_merged_first_row() {
    assert_violation(
        "table-fake-caption",
        "<table><tr><th colspan=\"2\">Title</th></tr><tr><td>a</td><td>b</td></tr></table>",
    );
}

#[test]
fn table_fake_caption_pass_for_distinct_header_cells() {
    assert_pass(
        "table-fake-caption",
        "<table><tr><th>A</th><th>B</th></tr><tr><td>1</td><td>2</td></tr></table>",
    );
}

#[test]
fn table_fake_caption_violation_for_a_table_with_no_structural_markup() {
    // axe's `data-table-matches` is `isDataTable`, whose fallback chain calls a table with five
    // columns in its sample row a data table even with no `th`, caption or summary.
    assert_violation(
        "table-fake-caption",
        r#"<table><tr><td colspan="5"><strong>Sales</strong></td></tr><tr><td>Q1</td><td>10</td><td>12</td><td>14</td><td>16</td></tr><tr><td>Q2</td><td>20</td><td>22</td><td>24</td><td>26</td></tr></table>"#,
    );
}

#[test]
fn table_fake_caption_not_applicable_without_tables() {
    assert_not_applicable("table-fake-caption", "<p>x</p>");
}

#[test]
fn table_fake_caption_not_applicable_for_a_layout_table() {
    // One row, and a sample row of one plain cell, are axe's layout-table cases.
    assert_not_applicable("table-fake-caption", "<table><tr><td>x</td></tr></table>");
}

const LARGE_TABLE_NO_HEADERS: &str = r#"<table summary="data"><tr><td>a</td><td>b</td><td>c</td></tr><tr><td>1</td><td>2</td><td>3</td></tr><tr><td>4</td><td>5</td><td>6</td></tr></table>"#;

const LARGE_TABLE_WITH_HEADERS: &str = r#"<table summary="data"><tr><th>A</th><th>B</th><th>C</th></tr><tr><td>1</td><td>2</td><td>3</td></tr><tr><td>4</td><td>5</td><td>6</td></tr></table>"#;

/// The `table-fake-caption` fixture: no `th`, no `thead`, no `caption`, no `summary` — the data-table
/// question is only answerable through axe's `isDataTable` fallback chain, and axe fails
/// `td-has-header` on the cells. Measured before this test existed: axe-core `violation` (1 node),
/// the port `not-applicable`, on 2026-11-26.
const LARGE_TABLE_WITH_A_FAKE_CAPTION: &str = r#"<table><tr><td colspan="5"><strong>Sales</strong></td></tr><tr><td>Q1</td><td>10</td><td>12</td><td>14</td><td>16</td></tr><tr><td>Q2</td><td>20</td><td>22</td><td>24</td><td>26</td></tr></table>"#;

#[test]
fn td_has_header_violation_for_a_headerless_table_with_a_fake_caption() {
    // Negative control: put `is_data_table` back in `is_large_data_table` (tables.rs) and this goes
    // red — the port answers `NotApplicable`, because nothing in the table says "data table" in the
    // prefix's sense. The bench measured exactly that pair on 2026-11-26.
    assert_violation("td-has-header", LARGE_TABLE_WITH_A_FAKE_CAPTION);
}

#[test]
fn td_has_header_violation_for_unheaded_data_cells() {
    assert_violation("td-has-header", LARGE_TABLE_NO_HEADERS);
}

#[test]
fn td_has_header_pass_when_columns_have_headers() {
    assert_pass("td-has-header", LARGE_TABLE_WITH_HEADERS);
}

#[test]
fn td_has_header_not_applicable_for_a_small_layout_table() {
    assert_not_applicable("td-has-header", "<table><tr><td>a</td></tr></table>");
}

#[test]
fn td_headers_attr_violation_for_unknown_id() {
    assert_violation(
        "td-headers-attr",
        r#"<table summary="x"><tr><th id="h1">A</th><td headers="nope">1</td></tr></table>"#,
    );
}

#[test]
fn td_headers_attr_pass_for_a_header_cell_id() {
    assert_pass(
        "td-headers-attr",
        r#"<table summary="x"><tr><th id="h1">A</th></tr><tr><td headers="h1">1</td></tr></table>"#,
    );
}

#[test]
fn td_headers_attr_undecided_for_an_empty_headers_attribute() {
    assert_incomplete(
        "td-headers-attr",
        r#"<table summary="x"><tr><td headers="">1</td></tr></table>"#,
    );
}

#[test]
fn td_headers_attr_not_applicable_without_tables() {
    assert_not_applicable("td-headers-attr", "<p>x</p>");
}

#[test]
fn th_has_data_cells_undecided_for_a_header_with_no_data() {
    assert_incomplete(
        "th-has-data-cells",
        r#"<table summary="x"><tr><th>A</th><th>B</th></tr></table>"#,
    );
}

#[test]
fn th_has_data_cells_pass_when_each_header_has_data() {
    assert_pass(
        "th-has-data-cells",
        r#"<table summary="x"><tr><th>A</th></tr><tr><td>1</td></tr></table>"#,
    );
}

#[test]
fn th_has_data_cells_not_applicable_without_tables() {
    assert_not_applicable("th-has-data-cells", "<p>x</p>");
}

// ── forms, meta ─────────────────────────────────────────────────────────────────────────

#[test]
fn autocomplete_valid_violation_for_unknown_token() {
    assert_violation(
        "autocomplete-valid",
        r#"<input autocomplete="shipping nonsense">"#,
    );
}

#[test]
fn autocomplete_valid_pass_for_section_and_webauthn_forms() {
    assert_pass(
        "autocomplete-valid",
        r#"<input autocomplete="section-blue shipping street-address"><input autocomplete="username webauthn">"#,
    );
}

#[test]
fn autocomplete_valid_not_applicable_for_a_submit_button() {
    assert_not_applicable(
        "autocomplete-valid",
        r#"<input type="submit" autocomplete="off">"#,
    );
}

#[test]
fn meta_refresh_violation_for_a_timed_reload() {
    assert_violation("meta-refresh", r#"<meta http-equiv="refresh" content="5">"#);
}

#[test]
fn meta_refresh_pass_for_an_immediate_redirect() {
    assert_pass(
        "meta-refresh",
        r#"<meta http-equiv="refresh" content="0; url=/next">"#,
    );
}

#[test]
fn meta_refresh_not_applicable_without_refresh() {
    assert_not_applicable("meta-refresh", "<p>x</p>");
}

#[test]
fn meta_viewport_violation_when_zoom_is_disabled() {
    assert_violation(
        "meta-viewport",
        r#"<meta name="viewport" content="width=device-width, user-scalable=no">"#,
    );
}

#[test]
fn meta_viewport_pass_for_a_normal_viewport() {
    assert_pass(
        "meta-viewport",
        r#"<meta name="viewport" content="width=device-width, initial-scale=1">"#,
    );
}

#[test]
fn meta_viewport_not_applicable_without_viewport_meta() {
    assert_not_applicable("meta-viewport", "<p>x</p>");
}

// ── helper units ────────────────────────────────────────────────────────────────────────

#[test]
fn iso_639_accepts_one_two_and_three_letter_codes() {
    assert!(is_valid_language("en"));
    assert!(is_valid_language("fr"));
    assert!(is_valid_language("zh"));
    assert!(is_valid_language("eng"));
    assert!(is_valid_language("fra"));
    assert!(is_valid_language("fre"));
    assert!(!is_valid_language("xx"));
    assert!(!is_valid_language("klingon"));
    assert!(!is_valid_language(""));
}

#[test]
fn base_lang_takes_the_primary_subtag() {
    assert_eq!(base_lang("en-US"), "en");
    assert_eq!(base_lang(" FR "), "fr");
    assert_eq!(base_lang("en_US"), "en_us");
}

#[test]
fn autofill_grammar_accepts_the_spec_forms() {
    for v in [
        "on",
        "off",
        "name",
        "shipping street-address",
        "section-x billing postal-code",
        "home tel",
        "work email",
        "cc-number webauthn",
        "photo",
    ] {
        assert!(is_valid_autofill(v), "{v} should be valid");
    }
}

#[test]
fn autofill_grammar_rejects_bad_orders_and_fields() {
    for v in [
        "",
        "webauthn",
        "shipping",
        "home name",
        "name shipping",
        "on name",
        "section- name",
        "name webauthn extra",
        "bogus-field",
    ] {
        assert!(!is_valid_autofill(v), "{v} should be invalid");
    }
}

#[test]
fn leading_int_reads_the_prefix_like_parse_int() {
    assert_eq!(leading_int("12px"), Some(12));
    assert_eq!(leading_int("  -3"), Some(-3));
    assert_eq!(leading_int("+7"), Some(7));
    assert_eq!(leading_int("x1"), None);
}

// ── the twenty-three structure rules of axe-core 4.14.0 this group owns ───────────────────

rule_cases! {
    // ── the document's ids ──
    duplicate_id: "duplicate-id",
        kind = violation,
        fail = r#"<div id="a">x</div><span id="a">y</span>"#, nodes = 1,
        css = "", boxes = [],
        undecided = "-", undecided_css = "", undecided_boxes = [],
        pass = r#"<div id="a">x</div>"#,
        pass_css = "", pass_boxes = [],
        na = r#"<div id="a">x</div><div aria-labelledby="a">y</div>"#;
    duplicate_id_active: "duplicate-id-active",
        kind = violation,
        fail = r#"<button id="a">x</button><span id="a">y</span>"#, nodes = 1,
        css = "", boxes = [],
        undecided = "-", undecided_css = "", undecided_boxes = [],
        pass = r#"<button id="a">x</button>"#,
        pass_css = "", pass_boxes = [],
        na = r#"<div id="a">x</div>"#;

    // ── tables ──
    empty_table_header: "empty-table-header",
        kind = violation,
        fail = "<table><tr><th></th><td>x</td></tr></table>", nodes = 1,
        css = "", boxes = [],
        undecided = "-", undecided_css = "", undecided_boxes = [],
        pass = "<table><tr><th>Name</th><td>x</td></tr></table>",
        pass_css = "", pass_boxes = [],
        na = "<p>x</p>";
    scope_attr_valid: "scope-attr-valid",
        kind = violation,
        fail = r#"<table><tr><th scope="bogus">x</th></tr></table>"#, nodes = 1,
        css = "", boxes = [],
        undecided = "-", undecided_css = "", undecided_boxes = [],
        pass = r#"<table><tr><th scope="col">x</th></tr></table>"#,
        pass_css = "", pass_boxes = [],
        na = "<p>x</p>";

    // ── the keyboard ──
    focus_order_semantics: "focus-order-semantics",
        kind = violation,
        fail = r#"<div tabindex="0">x</div>"#, nodes = 1,
        css = "", boxes = [],
        undecided = "-", undecided_css = "", undecided_boxes = [],
        pass = r#"<div tabindex="0" role="button">x</div>"#,
        pass_css = "", pass_boxes = [],
        na = "<div>x</div>";
    scrollable_region_focusable: "scrollable-region-focusable",
        kind = violation,
        fail = r#"<div id="scroller" style="overflow:auto;height:50px"><p id="inner">Long text that does not fit</p></div>"#,
        nodes = 1,
        css = "", boxes = [("scroller", 0, 0, 100, 50), ("inner", 0, 0, 100, 80)],
        undecided = r#"<div id="scroller" style="overflow:auto;height:50px"><p id="inner">Long text that does not fit</p></div>"#,
        undecided_css = "", undecided_boxes = [],
        pass = r#"<div id="scroller" style="overflow:auto;height:50px"><button id="inner">x</button></div>"#,
        pass_css = "", pass_boxes = [("scroller", 0, 0, 100, 50), ("inner", 0, 0, 100, 80)],
        na = "<p>x</p>";

    // ── the frames ──
    frame_focusable_content: "frame-focusable-content",
        kind = review,
        fail = r#"<iframe src="frame.html" title="a"></iframe>"#, nodes = 1,
        css = "", boxes = [],
        undecided = "-", undecided_css = "", undecided_boxes = [],
        pass = "-", pass_css = "", pass_boxes = [],
        na = "<p>x</p>";
    frame_tested: "frame-tested",
        kind = review,
        fail = r#"<iframe src="frame.html" title="a"></iframe>"#, nodes = 1,
        css = "", boxes = [],
        undecided = "-", undecided_css = "", undecided_boxes = [],
        pass = "-", pass_css = "", pass_boxes = [],
        na = "<p>x</p>";
    frame_title_unique: "frame-title-unique",
        kind = review,
        fail = r#"<iframe src="a.html" title="same"></iframe><iframe src="b.html" title="same"></iframe>"#,
        nodes = 1,
        css = "", boxes = [],
        undecided = "-", undecided_css = "", undecided_boxes = [],
        pass = r#"<iframe src="a.html" title="one"></iframe><iframe src="b.html" title="two"></iframe>"#,
        pass_css = "", pass_boxes = [],
        na = "<p>x</p>";

    // ── the content the audit could not see ──
    hidden_content: "hidden-content",
        kind = review,
        fail = r#"<div style="display:none">hidden text</div>"#, nodes = 1,
        css = "", boxes = [],
        undecided = "-", undecided_css = "", undecided_boxes = [],
        pass = "<p>visible text</p>",
        pass_css = "", pass_boxes = [],
        na = "-";

    // ── the landmarks ──
    landmark_banner_is_top_level: "landmark-banner-is-top-level",
        kind = violation,
        fail = r#"<div role="banner"><header>x</header></div>"#, nodes = 1,
        css = "", boxes = [],
        undecided = "-", undecided_css = "", undecided_boxes = [],
        pass = "<header>x</header>",
        pass_css = "", pass_boxes = [],
        na = "<p>x</p>";
    landmark_complementary_is_top_level: "landmark-complementary-is-top-level",
        kind = violation,
        fail = r#"<div role="complementary"><aside>x</aside></div>"#, nodes = 1,
        css = "", boxes = [],
        undecided = "-", undecided_css = "", undecided_boxes = [],
        pass = "<main><aside>x</aside></main>",
        pass_css = "", pass_boxes = [],
        na = "<p>x</p>";
    landmark_contentinfo_is_top_level: "landmark-contentinfo-is-top-level",
        kind = violation,
        fail = r#"<div role="contentinfo"><footer>x</footer></div>"#, nodes = 1,
        css = "", boxes = [],
        undecided = "-", undecided_css = "", undecided_boxes = [],
        pass = "<footer>x</footer>",
        pass_css = "", pass_boxes = [],
        na = "<p>x</p>";
    landmark_main_is_top_level: "landmark-main-is-top-level",
        kind = violation,
        fail = r#"<div role="main"><main>x</main></div>"#, nodes = 1,
        css = "", boxes = [],
        undecided = "-", undecided_css = "", undecided_boxes = [],
        pass = "<main>x</main>",
        pass_css = "", pass_boxes = [],
        na = "<p>x</p>";
    landmark_no_duplicate_banner: "landmark-no-duplicate-banner",
        kind = violation,
        fail = "<header>a</header><header>b</header>", nodes = 1,
        css = "", boxes = [],
        undecided = "-", undecided_css = "", undecided_boxes = [],
        pass = "<header>a</header>",
        pass_css = "", pass_boxes = [],
        na = "<p>x</p>";
    landmark_no_duplicate_contentinfo: "landmark-no-duplicate-contentinfo",
        kind = violation,
        fail = "<footer>a</footer><footer>b</footer>", nodes = 1,
        css = "", boxes = [],
        undecided = "-", undecided_css = "", undecided_boxes = [],
        pass = "<footer>a</footer>",
        pass_css = "", pass_boxes = [],
        na = "<p>x</p>";
    landmark_no_duplicate_main: "landmark-no-duplicate-main",
        kind = violation,
        fail = "<main>a</main><main>b</main>", nodes = 1,
        css = "", boxes = [],
        undecided = "-", undecided_css = "", undecided_boxes = [],
        pass = "<main>a</main>",
        pass_css = "", pass_boxes = [],
        na = "<p>x</p>";
    landmark_unique: "landmark-unique",
        kind = violation,
        fail = "<main>a</main><main>b</main>", nodes = 1,
        css = "", boxes = [],
        undecided = "-", undecided_css = "", undecided_boxes = [],
        pass = "<main>a</main>",
        pass_css = "", pass_boxes = [],
        na = "<p>x</p>";

    // ── the document's meta tags ──
    meta_refresh_no_exceptions: "meta-refresh-no-exceptions",
        kind = violation,
        fail = r#"<meta http-equiv="refresh" content="86400">"#, nodes = 1,
        css = "", boxes = [],
        undecided = "-", undecided_css = "", undecided_boxes = [],
        pass = r#"<meta http-equiv="refresh" content="5">"#,
        pass_css = "", pass_boxes = [],
        na = "<p>x</p>";
    meta_viewport_large: "meta-viewport-large",
        kind = violation,
        fail = r#"<meta name="viewport" content="maximum-scale=4">"#, nodes = 1,
        css = "", boxes = [],
        undecided = "-", undecided_css = "", undecided_boxes = [],
        pass = r#"<meta name="viewport" content="maximum-scale=10">"#,
        pass_css = "", pass_boxes = [],
        na = "<p>x</p>";

    // ── the headings ──
    page_has_heading_one: "page-has-heading-one",
        kind = violation,
        fail = "<p>no heading</p>", nodes = 1,
        css = "", boxes = [],
        undecided = r#"<iframe src="frame.html" title="a"></iframe>"#,
        undecided_css = "", undecided_boxes = [],
        pass = "<h1>Title</h1>",
        pass_css = "", pass_boxes = [],
        na = "-";
    p_as_heading: "p-as-heading",
        kind = violation,
        fail = r#"<p style="font-size:24px;font-weight:bold">Short</p><p>Some longer text here</p>"#,
        nodes = 1,
        css = "", boxes = [],
        undecided = r#"<blockquote><p style="font-size:24px;font-weight:bold">Short</p><p>Some longer text here</p></blockquote>"#,
        undecided_css = "", undecided_boxes = [],
        pass = "<p>Some longer text here</p><p>Short</p>",
        pass_css = "", pass_boxes = [],
        na = "<p>Only one paragraph</p>";

    // ── the regions ──
    region: "region",
        kind = violation,
        fail = "<p>loose text</p>", nodes = 1,
        css = "", boxes = [],
        undecided = "-", undecided_css = "", undecided_boxes = [],
        pass = "<main><p>text</p></main>",
        pass_css = "", pass_boxes = [],
        na = "";
}

// ── the corners of the twenty-three rules ────────────────────────────────────────────────

#[test]
fn scope_attr_valid_reports_a_scope_on_a_data_cell() {
    assert_violation(
        "scope-attr-valid",
        r#"<table><tr><td scope="row">x</td></tr></table>"#,
    );
}

#[test]
fn landmark_unique_accepts_two_landmarks_with_names_of_their_own() {
    assert_pass(
        "landmark-unique",
        r#"<main aria-label="one">a</main><main aria-label="two">b</main>"#,
    );
}

#[test]
fn landmark_unique_reports_two_landmarks_with_the_same_name() {
    assert_violation(
        "landmark-unique",
        r#"<nav aria-label="menu">a</nav><nav aria-label="menu">b</nav>"#,
    );
}

#[test]
fn duplicate_id_leaves_the_focusable_ids_to_duplicate_id_active() {
    // A focusable holder makes the id the active rule's business.
    assert_not_applicable(
        "duplicate-id",
        r#"<button id="a">x</button><span id="a">y</span>"#,
    );
}

#[test]
fn page_has_heading_one_accepts_an_aria_level_of_one() {
    assert_pass("page-has-heading-one", r#"<h2 aria-level="1">Title</h2>"#);
}

#[test]
fn empty_table_header_accepts_the_alternative_text_of_an_image() {
    assert_pass(
        "empty-table-header",
        r#"<table><tr><th><img src="a.png" alt="Quarter"></th></tr></table>"#,
    );
}

#[test]
fn hidden_content_reports_an_audio_with_no_controls() {
    // Chromium's user-agent stylesheet hides an `<audio>` that offers no controls, so the content
    // inside it was never analysed and axe asks for a review. webfold's own user-agent stylesheet
    // does not carry that rule yet, and the rule reads the fact itself (see `page/hidden.rs`).
    assert_incomplete(
        "hidden-content",
        r#"<audio src="a.mp3" autoplay loop></audio>"#,
    );
}
