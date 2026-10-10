//! Rule-engine behaviour that the fixture corpus does not pin: thresholds, parameters,
//! determinism classification, ordering and helper functions. Controls sit next to each
//! assertion (flip one input, expect the opposite).

use webfold::a11y::{
    audit_all, audit_rules, css_path, effective_colors, is_valid_autocomplete, is_valid_lang_tag,
    rule_catalog, A11yFinding, Confidence, Level, ViewportParams,
};
use webfold::css::{collect_stylesheet, ColorScheme, MediaFeatures};
use webfold::dom::Document;
use webfold::headless::build_dom_tree;
use webfold::layout::Color;

fn page(head: &str, body: &str) -> Document {
    build_dom_tree(
        &format!("<html lang=\"en\"><head><title>T</title>{head}</head><body>{body}</body></html>"),
        "http://t/",
    )
}

fn run(d: &Document, rule: &str) -> Vec<A11yFinding> {
    let sheet = collect_stylesheet(d);
    audit_rules(d, &sheet, ViewportParams::default(), &[rule])
}

fn run_with(
    d: &Document,
    rule: &str,
    media: MediaFeatures,
    vp: ViewportParams,
) -> Vec<A11yFinding> {
    let sheet = collect_stylesheet(d).with_media(media);
    audit_rules(d, &sheet, vp, &[rule])
}

// ── contrast ────────────────────────────────────────────────────────────────────────────

#[test]
fn contrast_threshold_is_exact_at_4_5_to_1() {
    // #767676 on white is 4.54:1, #777777 is 4.48:1.
    let ok = page("", r#"<p style="color:#767676">x</p>"#);
    assert!(run(&ok, "contrast-minimum").is_empty());
    let bad = page("", r#"<p style="color:#777777">x</p>"#);
    let f = run(&bad, "contrast-minimum");
    assert_eq!(f.len(), 1);
    assert_eq!(f[0].confidence, Confidence::Deterministic);
    assert!(f[0].evidence.contains("ratio=4.48"), "{}", f[0].evidence);
}

#[test]
fn large_text_threshold_depends_on_size_and_weight() {
    let gray = "color:#949494"; // 3.03:1
    let at = |style: &str| {
        run(
            &page("", &format!(r#"<p style="{gray};{style}">x</p>"#)),
            "contrast-minimum",
        )
        .len()
    };
    assert_eq!(at("font-size:24px"), 0, "24px is large");
    assert_eq!(at("font-size:23px"), 1, "23px regular is not large");
    assert_eq!(
        at("font-size:19px;font-weight:700"),
        0,
        "19px bold is large"
    );
    assert_eq!(
        at("font-size:18px;font-weight:700"),
        1,
        "18px bold is below 18.66px"
    );
    assert_eq!(
        at("font-size:19px;font-weight:400"),
        1,
        "19px regular is not large"
    );
}

#[test]
fn alpha_and_opacity_are_composited_before_measuring() {
    let faded = page("", r#"<p style="color:#000;opacity:0.4">x</p>"#);
    assert_eq!(run(&faded, "contrast-minimum").len(), 1);
    let solid = page("", r#"<p style="color:#000;opacity:1">x</p>"#);
    assert!(run(&solid, "contrast-minimum").is_empty());
    let tr = page("", r#"<p style="color:rgba(0,0,0,0.2)">x</p>"#);
    assert_eq!(run(&tr, "contrast-minimum").len(), 1);
}

#[test]
fn backdrop_stack_is_composited_from_ancestors() {
    // Semi-transparent white over a dark parent is still dark: white text passes.
    let d = page(
        "",
        r#"<div style="background:#001133"><div style="background:rgba(255,255,255,0.1)"><p style="color:#ffffff">x</p></div></div>"#,
    );
    assert!(run(&d, "contrast-minimum").is_empty());
    let d = page(
        "",
        r#"<div style="background:#001133"><div style="background:rgba(255,255,255,0.1)"><p style="color:#001133">x</p></div></div>"#,
    );
    assert_eq!(run(&d, "contrast-minimum").len(), 1);
}

#[test]
fn background_image_makes_the_finding_advisory() {
    let d = page(
        "",
        r#"<div style="background:url(a.png) #fff"><p style="color:#fff">x</p></div>"#,
    );
    let f = run(&d, "contrast-minimum");
    assert_eq!(f.len(), 1);
    assert_eq!(f[0].confidence, Confidence::Advisory);
    // Control: the same colours over a solid backdrop are deterministic.
    let d = page(
        "",
        r#"<div style="background:#fff"><p style="color:#fff">x</p></div>"#,
    );
    assert_eq!(
        run(&d, "contrast-minimum")[0].confidence,
        Confidence::Deterministic
    );
}

#[test]
fn disabled_controls_and_hidden_text_are_exempt() {
    let d = page(
        "",
        r#"<button disabled style="color:#ccc">x</button><p style="color:#ccc" hidden>x</p><p style="color:#ccc;display:none">x</p><p style="color:#ccc;visibility:hidden">x</p>"#,
    );
    assert!(run(&d, "contrast-minimum").is_empty());
    let d = page("", r#"<button style="color:#ccc">x</button>"#);
    assert_eq!(run(&d, "contrast-minimum").len(), 1);
}

#[test]
fn important_and_variables_reach_the_contrast_rule() {
    let d = page(
        "<style>p{color:#ccc !important}</style>",
        r#"<p style="color:#000">x</p>"#,
    );
    assert_eq!(
        run(&d, "contrast-minimum").len(),
        1,
        "author !important beats inline normal"
    );
    let d = page(
        "<style>:root{--c:#ccc}p{color:var(--c)}</style>",
        "<p>x</p>",
    );
    assert_eq!(run(&d, "contrast-minimum").len(), 1);
}

#[test]
fn emulated_color_scheme_changes_the_verdict() {
    let d = page(
        "<style>p{color:#111;background:#fff}@media (prefers-color-scheme: dark){p{color:#555;background:#222}}</style>",
        "<p>x</p>",
    );
    let light = MediaFeatures::default();
    let dark = MediaFeatures {
        color_scheme: ColorScheme::Dark,
        ..light
    };
    assert!(run_with(&d, "contrast-minimum", light, ViewportParams::default()).is_empty());
    assert_eq!(
        run_with(&d, "contrast-minimum", dark, ViewportParams::default()).len(),
        1
    );
}

#[test]
fn enhanced_contrast_is_aaa_and_stricter() {
    let d = page("", r#"<p style="color:#767676">x</p>"#);
    assert!(run(&d, "contrast-minimum").is_empty());
    let f = run(&d, "contrast-enhanced");
    assert_eq!(f.len(), 1);
    assert_eq!(f[0].level, Level::AAA);
}

#[test]
fn effective_colors_resolves_alpha_var_and_important() {
    let d = page(
        "<style>:root{--fg:#336699}p{color:var(--fg)} .i{color:#cc0000 !important}</style>",
        r#"<div style="background:#ffffff"><p id="a">x</p><p id="b" class="i" style="color:#000">y</p></div>"#,
    );
    let sheet = collect_stylesheet(&d);
    let a = d.get_element_by_id("a").unwrap();
    let b = d.get_element_by_id("b").unwrap();
    assert_eq!(
        effective_colors(&d, &sheet, a),
        (Color(0x33, 0x66, 0x99), Color(255, 255, 255))
    );
    assert_eq!(effective_colors(&d, &sheet, b).0, Color(0xcc, 0, 0));
    let d2 = page("", r#"<p id="a" style="color:rgba(0,0,0,0.5)">x</p>"#);
    let a2 = d2.get_element_by_id("a").unwrap();
    let s2 = collect_stylesheet(&d2);
    assert_eq!(
        effective_colors(&d2, &s2, a2).0,
        Color(128, 128, 128),
        "50% black over white"
    );
}

// ── viewport parameters ─────────────────────────────────────────────────────────────────

#[test]
fn reflow_width_is_a_parameter() {
    let d = page("", r#"<div style="width:600px">x</div>"#);
    let narrow = ViewportParams::default();
    assert_eq!(
        run_with(&d, "reflow", MediaFeatures::default(), narrow).len(),
        1
    );
    let wide = ViewportParams {
        reflow_width: 700,
        ..narrow
    };
    assert!(run_with(&d, "reflow", MediaFeatures::default(), wide).is_empty());
}

#[test]
fn reflow_exempts_two_dimensional_content_and_reports_only_the_outermost() {
    let d = page(
        "",
        r#"<table style="width:900px"><tr><td>x</td></tr></table><pre style="width:900px">p</pre>"#,
    );
    assert!(run(&d, "reflow").is_empty());
    let d = page(
        "",
        r#"<div style="width:600px"><div style="width:550px">inner</div></div>"#,
    );
    assert_eq!(run(&d, "reflow").len(), 1);
}

// ── focus visible ───────────────────────────────────────────────────────────────────────

#[test]
fn indicator_only_under_focus_visible_still_passes_for_keyboard_focus() {
    let d = page(
        "<style>button{outline:none}button:focus-visible{box-shadow:0 0 0 3px #04c}</style>",
        "<button>Go</button>",
    );
    assert!(run(&d, "focus-visible").is_empty());
    let d = page("<style>button{outline:none}</style>", "<button>Go</button>");
    assert_eq!(run(&d, "focus-visible").len(), 1);
}

#[test]
fn hover_only_styles_do_not_count_as_a_focus_indicator() {
    let d = page(
        "<style>button{outline:none}button:hover{box-shadow:0 0 0 3px #04c}</style>",
        "<button>Go</button>",
    );
    assert_eq!(run(&d, "focus-visible").len(), 1);
}

#[test]
fn unfocusable_and_hidden_elements_are_not_checked_for_focus_visibility() {
    let d = page(
        "<style>*{outline:none}</style>",
        r#"<button disabled>a</button><button hidden>b</button><div tabindex="-1">c</div><span>d</span>"#,
    );
    assert!(run(&d, "focus-visible").is_empty());
}

// ── 2.5.8 ───────────────────────────────────────────────────────────────────────────────

#[test]
fn target_size_spacing_exception_and_large_targets() {
    // A lone undersized target satisfies the spacing exception.
    let d = page("", r#"<button style="width:10px;height:10px">s</button>"#);
    assert!(run(&d, "target-size-minimum").is_empty());
    // Two large targets never fail, however close.
    let d = page(
        "",
        r#"<button style="width:48px;height:48px">a</button><br><button style="width:48px;height:48px">b</button>"#,
    );
    assert!(run(&d, "target-size-minimum").is_empty());
    // Control: two undersized links stacked a line apart conflict (circles overlap).
    let d = page("", r#"<a href="/a">a</a><br><a href="/b">b</a>"#);
    assert_eq!(run(&d, "target-size-minimum").len(), 2);
    // Control: the same links separated by a tall spacer do not.
    let d = page(
        "",
        r#"<a href="/a">a</a><br><div style="height:60px">gap</div><a href="/b">b</a>"#,
    );
    assert!(run(&d, "target-size-minimum").is_empty());
}

// ── ordering, scope, determinism ────────────────────────────────────────────────────────

#[test]
fn audit_all_is_deterministic_sorted_and_covers_every_rule_id() {
    let d = page(
        "",
        r#"<img src="a.png"><button></button><h1>t</h1><h4>u</h4>"#,
    );
    let sheet = collect_stylesheet(&d);
    let a = audit_all(&d, &sheet, ViewportParams::default());
    let b = audit_all(&d, &sheet, ViewportParams::default());
    assert_eq!(a, b);
    let keys: Vec<_> = a.iter().map(|f| (f.sc, f.rule)).collect();
    let mut sorted = keys.clone();
    sorted.sort();
    assert_eq!(keys, sorted, "ordered by SC then rule");
    let known: Vec<&str> = rule_catalog().iter().map(|r| r.id).collect();
    for f in &a {
        assert!(known.contains(&f.rule), "{} is a catalogued rule", f.rule);
        assert!(!f.selector.is_empty() || f.el_idx.is_none());
    }
}

#[test]
fn audit_rules_runs_only_the_requested_rules() {
    let d = page("", r#"<img src="a.png"><button></button>"#);
    let sheet = collect_stylesheet(&d);
    let only = audit_rules(&d, &sheet, ViewportParams::default(), &["non-text-content"]);
    assert!(!only.is_empty() && only.iter().all(|f| f.rule == "non-text-content"));
    assert!(audit_rules(&d, &sheet, ViewportParams::default(), &["no-such-rule"]).is_empty());
}

#[test]
fn the_catalog_names_every_required_success_criterion() {
    let scs: Vec<&str> = rule_catalog().iter().map(|r| r.sc).collect();
    for want in [
        "1.1.1", "1.3.1", "1.3.5", "1.4.3", "1.4.6", "1.4.10", "1.4.11", "1.4.12", "2.1.1",
        "2.1.2", "2.4.1", "2.4.2", "2.4.4", "2.4.6", "2.4.7", "2.5.3", "2.5.8", "3.1.1", "3.3.2",
        "4.1.1", "4.1.2",
    ] {
        assert!(scs.contains(&want), "missing rule for SC {want}");
    }
}

#[test]
fn finding_levels_match_the_success_criterion() {
    let d = page("", r#"<p style="color:#999">x</p>"#);
    let sheet = collect_stylesheet(&d);
    for f in audit_all(&d, &sheet, ViewportParams::default()) {
        let want = rule_catalog()
            .iter()
            .find(|r| r.id == f.rule)
            .unwrap()
            .level;
        assert_eq!(f.level, want);
    }
}

// ── helpers ─────────────────────────────────────────────────────────────────────────────

#[test]
fn css_path_is_unique_and_stable() {
    let d = page(
        "",
        r#"<div id="u"><p>a</p><p>b</p></div><span id="dup"></span><span id="dup"></span>"#,
    );
    let ps = d.get_elements_by_tag_name("p");
    assert_eq!(css_path(&d, ps[0]), "div#u > p:nth-of-type(1)");
    assert_eq!(css_path(&d, ps[1]), "div#u > p:nth-of-type(2)");
    let spans = d.get_elements_by_tag_name("span");
    assert_ne!(
        css_path(&d, spans[0]),
        css_path(&d, spans[1]),
        "duplicate ids fall back to position"
    );
    assert!(!css_path(&d, spans[0]).contains("#dup"));
}

#[test]
fn autocomplete_token_validation() {
    for ok in [
        "on",
        "off",
        "email",
        "given-name",
        "section-a shipping postal-code",
        "home tel",
        "billing cc-number",
        "username webauthn",
    ] {
        assert!(is_valid_autocomplete(ok), "{ok}");
    }
    for bad in [
        "",
        "firstname",
        "home postal-code",
        "email email",
        "shipping",
        "work given-name",
        "off email",
    ] {
        assert!(!is_valid_autocomplete(bad), "{bad}");
    }
}

#[test]
fn language_tag_validation() {
    for ok in [
        "en",
        "en-GB",
        "zh-Hant-TW",
        "fil",
        "x-private",
        "de-CH-1996",
    ] {
        assert!(is_valid_lang_tag(ok), "{ok}");
    }
    for bad in [
        "",
        "e",
        "en_US",
        "en--GB",
        "123",
        "en-",
        "toolonglanguagetag-x",
    ] {
        assert!(!is_valid_lang_tag(bad), "{bad}");
    }
}
