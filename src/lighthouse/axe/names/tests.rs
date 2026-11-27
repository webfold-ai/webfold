//! Tests of the name rules: each rule fails on markup with a missing or wrong name, passes on
//! markup with a name, and is not applicable where the page has nothing for it to select.

use super::RULES;
use crate::lighthouse::axe::aria::support::test_util::{assert_violation, doc, find, run};
use crate::lighthouse::axe::{AxeCx, Outcome, RuleDef};

/// Run `rule` against `html`, with the page's `<style>` elements as the author stylesheet — the
/// rules that read the cascade need it.
fn run_with_css(rule: &RuleDef, html: &str) -> Outcome {
    let d = doc(html);
    let sheet = crate::css::collect_stylesheet(&d);
    let cx = AxeCx {
        doc: &d,
        sheet: &sheet,
        rects: &[],
        viewport_width: 1350,
        viewport_height: 940,
    };
    (rule.check)(&cx)
}

/// One test per rule: the failing HTML (with its node count), the passing HTML, and the HTML with
/// nothing to select.
macro_rules! rule_cases {
    ($($test:ident: $id:literal, fail = $fail:literal, nodes = $n:literal, pass = $pass:literal, na = $na:literal;)*) => {
        $(
            #[test]
            fn $test() {
                let rule = find(RULES, $id);
                assert_violation(&run(rule, $fail), $n);
                assert!(matches!(run(rule, $pass), Outcome::Pass), "{} should pass", $id);
                assert!(matches!(run(rule, $na), Outcome::NotApplicable), "{} should be not applicable", $id);
            }
        )*
    };
}

rule_cases! {
    button: "button-name",
        fail = "<button></button>", nodes = 1,
        pass = "<button>Go</button>",
        na = "<p>x</p>";
    frame_title: "frame-title",
        fail = r#"<iframe src="x"></iframe>"#, nodes = 1,
        pass = r#"<iframe src="x" title="Map"></iframe>"#,
        na = "<p>x</p>";
    image_alt: "image-alt",
        fail = r#"<img src="a.png">"#, nodes = 1,
        pass = r#"<img src="a.png" alt="A cat"><img src="b.png" alt="">"#,
        na = "<p>x</p>";
    input_button: "input-button-name",
        fail = r#"<input type="button">"#, nodes = 1,
        pass = r#"<input type="button" value="Save">"#,
        na = "<p>x</p>";
    input_image: "input-image-alt",
        fail = r#"<input type="image" src="go.png">"#, nodes = 1,
        pass = r#"<input type="image" src="go.png" alt="Go">"#,
        na = "<p>x</p>";
    label: "label",
        fail = r#"<input type="text">"#, nodes = 1,
        pass = r#"<label>Name <input type="text"></label>"#,
        na = "<p>x</p>";
    link: "link-name",
        fail = r#"<a href="/x"></a>"#, nodes = 1,
        pass = r#"<a href="/x">Read more</a>"#,
        na = "<p>x</p>";
    object: "object-alt",
        fail = r#"<object data="x.swf"></object>"#, nodes = 1,
        pass = r#"<object data="x.swf" aria-label="Demo"></object>"#,
        na = "<p>x</p>";
    select: "select-name",
        fail = "<select><option>a</option></select>", nodes = 1,
        pass = "<label>Pick <select><option>a</option></select></label>",
        na = "<p>x</p>";
    svg: "svg-img-alt",
        fail = r#"<svg role="img"><circle r="2"/></svg>"#, nodes = 1,
        pass = r#"<svg role="img"><title>Chart</title><circle r="2"/></svg>"#,
        na = "<svg><circle r=\"2\"/></svg>";
    command: "aria-command-name",
        fail = r#"<div role="button"></div>"#, nodes = 1,
        pass = r#"<div role="button">Save</div>"#,
        na = "<p>x</p>";
    dialog: "aria-dialog-name",
        fail = r#"<div role="dialog">x</div>"#, nodes = 1,
        pass = r#"<div role="dialog" aria-label="Login">x</div>"#,
        na = "<p>x</p>";
    input_field: "aria-input-field-name",
        fail = r#"<div role="textbox"></div>"#, nodes = 1,
        pass = r#"<div role="textbox" aria-label="Email"></div>"#,
        na = "<p>x</p>";
    meter: "aria-meter-name",
        fail = r#"<div role="meter" aria-valuenow="3"></div>"#, nodes = 1,
        pass = r#"<div role="meter" aria-valuenow="3" aria-label="Disk"></div>"#,
        na = "<p>x</p>";
    progressbar: "aria-progressbar-name",
        fail = r#"<div role="progressbar"></div>"#, nodes = 1,
        pass = r#"<div role="progressbar" title="Loading"></div>"#,
        na = "<p>x</p>";
    toggle_field: "aria-toggle-field-name",
        fail = r#"<div role="checkbox" aria-checked="true"></div>"#, nodes = 1,
        pass = r#"<div role="checkbox" aria-checked="true">Agree</div>"#,
        na = "<p>x</p>";
    tooltip: "aria-tooltip-name",
        fail = r#"<div role="tooltip"></div>"#, nodes = 1,
        pass = r#"<div role="tooltip">Saved</div>"#,
        na = "<p>x</p>";
    treeitem: "aria-treeitem-name",
        fail = r#"<div role="treeitem"></div>"#, nodes = 1,
        pass = r#"<div role="treeitem">Docs</div>"#,
        na = "<p>x</p>";
    label_title_only: "label-title-only",
        fail = r#"<input type="text" title="Label">"#, nodes = 1,
        pass = r#"<label for="a">Name</label><input id="a" title="Label">"#,
        na = "<p>x</p>";
    nested_interactive: "nested-interactive",
        fail = r#"<button><a href="/x">link</a></button>"#, nodes = 1,
        pass = r#"<button>Press</button>"#,
        na = "<p>x</p>";
    role_img_alt: "role-img-alt",
        fail = r#"<div role="img"></div>"#, nodes = 1,
        pass = r#"<div role="img" aria-label="Chart"></div>"#,
        na = "<p>x</p>";
    summary_name: "summary-name",
        fail = r#"<details><summary></summary></details>"#, nodes = 1,
        pass = r#"<details><summary>More</summary></details>"#,
        na = "<p>x</p>";
}

#[test]
fn svg_img_alt_does_not_apply_to_a_non_svg_role_img() {
    // axe's `svg-namespace-matches`: the selector takes `[role="img"]` anywhere, and the match keeps
    // the rule inside an `svg`. A `<div role="img">` is `role-img-alt`'s element, and axe marks
    // `svg-img-alt` not-applicable on it. Negative control: drop `in_svg_namespace` from
    // `svg_img_alt` and this fails — the `role-img-alt` fixture, a false positive until 2026-11-27.
    let rule = find(RULES, "svg-img-alt");
    assert!(
        matches!(
            run(rule, r#"<div role="img"></div>"#),
            Outcome::NotApplicable
        ),
        "a non-SVG element with role img is not an svg-img-alt candidate"
    );
}

#[test]
fn svg_img_alt_applies_to_a_role_img_inside_an_svg() {
    let rule = find(RULES, "svg-img-alt");
    match run(rule, r#"<svg><g role="img"></g></svg>"#) {
        Outcome::Violation(nodes) => assert_eq!(nodes.len(), 1),
        other => panic!("expected a violation, got {other:?}"),
    }
}

#[test]
fn document_title_fails_without_a_title_and_passes_with_one() {
    let rule = find(RULES, "document-title");
    assert_violation(
        &run(rule, "<html><head></head><body><p>x</p></body></html>"),
        1,
    );
    assert!(matches!(
        run(
            rule,
            "<html><head><title>Home</title></head><body></body></html>"
        ),
        Outcome::Pass
    ));
}

#[test]
fn image_redundant_alt_flags_alt_that_repeats_the_text_beside_it() {
    let rule = find(RULES, "image-redundant-alt");
    // axe's selector is every image, and the text comes from the nearest `p`/`li`/`a[href]`/...
    assert_violation(
        &run(rule, r#"<p><img src="a.png" alt="Bananas">Bananas</p>"#),
        1,
    );
    assert_violation(
        &run(rule, r#"<a href="/"><img src="l.png" alt="Home"> Home</a>"#),
        1,
    );
    assert!(matches!(
        run(
            rule,
            r#"<p><img src="a.png" alt="A bunch of fruit">Bananas</p>"#
        ),
        Outcome::Pass
    ));
    // axe selects the image even with no text beside it: nothing is repeated, so it passes.
    assert!(matches!(
        run(rule, r#"<img src="a.png" alt="x">"#),
        Outcome::Pass
    ));
    // A presentational image is out of the check, and so is a page with no image at all.
    assert!(matches!(
        run(
            rule,
            r#"<p><img src="a.png" alt="" role="presentation">x</p>"#
        ),
        Outcome::Pass
    ));
    assert!(matches!(run(rule, "<p>x</p>"), Outcome::NotApplicable));
}

#[test]
fn form_field_multiple_labels_is_a_review_and_never_a_violation() {
    // axe's `multiple-label` check can only be `false` or `undefined`, so two labels on one field
    // are a review: assistive technologies disagree about which label they read.
    let rule = find(RULES, "form-field-multiple-labels");
    let out = run(
        rule,
        r#"<label for="a">One</label><label for="a">Two</label><input id="a">"#,
    );
    match out {
        Outcome::Incomplete(nodes) => assert_eq!(nodes.len(), 1, "{nodes:?}"),
        other => panic!("expected a review, got {other:?}"),
    }
    assert!(matches!(
        run(rule, r#"<label for="a">One</label><input id="a">"#),
        Outcome::Pass
    ));
    assert!(matches!(run(rule, "<p>x</p>"), Outcome::NotApplicable));
}

#[test]
fn label_content_name_mismatch_needs_the_visible_text_in_the_name() {
    let rule = find(RULES, "label-content-name-mismatch");
    assert_violation(
        &run(
            rule,
            r#"<button aria-label="Submit form">Send now</button>"#,
        ),
        1,
    );
    assert!(matches!(
        run(
            rule,
            r#"<button aria-label="Send now form">Send now</button>"#
        ),
        Outcome::Pass
    ));
    assert!(matches!(
        run(rule, "<button>Send</button>"),
        Outcome::NotApplicable
    ));
}

#[test]
fn identical_links_with_different_targets_are_a_review() {
    let rule = find(RULES, "identical-links-same-purpose");
    assert!(matches!(
        run(rule, r#"<a href="/a">More</a><a href="/b">More</a>"#),
        Outcome::Incomplete(n) if n.len() == 2
    ));
    assert!(matches!(
        run(rule, r#"<a href="/a">More</a><a href="/a">More</a>"#),
        Outcome::Pass
    ));
    assert!(matches!(run(rule, "<p>x</p>"), Outcome::NotApplicable));
}

#[test]
fn dialog_name_does_not_come_from_its_content() {
    let rule = find(RULES, "aria-dialog-name");
    assert_violation(
        &run(rule, r#"<div role="dialog"><h2>Confirm</h2></div>"#),
        1,
    );
}

#[test]
fn label_with_a_hidden_label_has_no_name() {
    let rule = find(RULES, "label");
    assert_violation(
        &run(rule, r#"<label for="e" hidden>Email</label><input id="e">"#),
        1,
    );
}

// ── the undecided cases: the facts these rules need that webfold cannot compute ──────────

#[test]
fn label_title_only_is_undecided_when_the_label_may_be_generated_text() {
    let rule = find(RULES, "label-title-only");
    let out = run_with_css(
        rule,
        r#"<style>label::before{content:"Name"}</style><label for="a"></label><input id="a" title="Label">"#,
    );
    assert!(
        matches!(out, Outcome::Incomplete(ref n) if n.len() == 1),
        "got {out:?}"
    );
}

#[test]
fn label_title_only_is_undecided_when_the_label_may_be_off_screen() {
    let rule = find(RULES, "label-title-only");
    let out = run_with_css(
        rule,
        r#"<style>#x{position:absolute;left:-9999px}</style><span id="x">Name</span><input aria-labelledby="x" title="Label">"#,
    );
    assert!(
        matches!(out, Outcome::Incomplete(ref n) if n.len() == 1),
        "got {out:?}"
    );
}

#[test]
fn nested_interactive_is_undecided_for_a_descendant_with_a_negative_tabindex() {
    let rule = find(RULES, "nested-interactive");
    let out = run(
        rule,
        r#"<button><a href="/x" tabindex="-1">link</a></button>"#,
    );
    assert!(
        matches!(out, Outcome::Incomplete(ref n) if n.len() == 1),
        "got {out:?}"
    );
}

#[test]
fn role_img_alt_is_undecided_when_the_name_may_be_generated_text() {
    let rule = find(RULES, "role-img-alt");
    let out = run_with_css(
        rule,
        r#"<style>#x::before{content:"Chart"}</style><span id="x"></span><div role="img" aria-labelledby="x"></div>"#,
    );
    assert!(
        matches!(out, Outcome::Incomplete(ref n) if n.len() == 1),
        "got {out:?}"
    );
}

#[test]
fn summary_name_is_undecided_when_the_text_may_be_generated_text() {
    let rule = find(RULES, "summary-name");
    let out = run_with_css(
        rule,
        r#"<style>summary::before{content:"More"}</style><details><summary></summary></details>"#,
    );
    assert!(
        matches!(out, Outcome::Incomplete(ref n) if n.len() == 1),
        "got {out:?}"
    );
}
