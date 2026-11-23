//! Tests for the structure rules: each rule has HTML that breaks it, HTML that passes it, and
//! (where the rule can select nothing) HTML that makes it not applicable.

use super::autocomplete::is_valid_autofill;
use super::iso639::is_valid_language;
use super::lang::base_lang;
use super::util::leading_int;
use super::RULES;
use crate::css::parse_stylesheet;
use crate::headless::build_dom_tree;
use crate::lighthouse::axe::{AxeCx, Outcome};

/// Wrap a fragment in a full document, as a real page is: the parser keeps only one top-level
/// element of a bare fragment.
fn page(html: &str) -> String {
    if html.contains("<html") {
        html.to_string()
    } else {
        format!("<!doctype html><html><head><title>t</title></head><body>{html}</body></html>")
    }
}

fn run(id: &str, html: &str) -> Outcome {
    let doc = build_dom_tree(&page(html), "https://example.test/page");
    let sheet = parse_stylesheet("");
    let cx = AxeCx {
        doc: &doc,
        sheet: &sheet,
        rects: &[],
        viewport_width: 1280,
        viewport_height: 800,
    };
    let rule = RULES
        .iter()
        .find(|r| r.id == id)
        .unwrap_or_else(|| panic!("rule {id} is not registered"));
    (rule.check)(&cx)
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
    ] {
        assert_eq!(ids.iter().filter(|&&i| i == id).count(), 1, "rule {id}");
    }
    assert_eq!(ids.len(), 23);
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
fn table_fake_caption_not_applicable_without_tables() {
    assert_not_applicable("table-fake-caption", "<p>x</p>");
}

const LARGE_TABLE_NO_HEADERS: &str = r#"<table summary="data"><tr><td>a</td><td>b</td><td>c</td></tr><tr><td>1</td><td>2</td><td>3</td></tr><tr><td>4</td><td>5</td><td>6</td></tr></table>"#;

const LARGE_TABLE_WITH_HEADERS: &str = r#"<table summary="data"><tr><th>A</th><th>B</th><th>C</th></tr><tr><td>1</td><td>2</td><td>3</td></tr><tr><td>4</td><td>5</td><td>6</td></tr></table>"#;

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
