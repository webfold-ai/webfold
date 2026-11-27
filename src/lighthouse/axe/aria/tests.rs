//! Tests of the ARIA rules: each rule fails on markup that breaks it, passes on markup that
//! complies, and is not applicable where the page has nothing for it to select.

use super::support::test_util::{assert_violation, find, run};
use super::RULES;
use crate::lighthouse::axe::Outcome;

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

/// One test per rule whose failures axe reports as a review (an incomplete) and never as a
/// violation: the failing HTML (with its node count), the passing HTML, and the HTML with
/// nothing to select.
macro_rules! review_cases {
    ($($test:ident: $id:literal, review = $review:literal, nodes = $n:literal, pass = $pass:literal, na = $na:literal;)*) => {
        $(
            #[test]
            fn $test() {
                let rule = find(RULES, $id);
                match run(rule, $review) {
                    Outcome::Incomplete(nodes) => assert_eq!(nodes.len(), $n, "{nodes:?}"),
                    other => panic!("expected a review, got {other:?}"),
                }
                assert!(matches!(run(rule, $pass), Outcome::Pass), "{} should pass", $id);
                assert!(matches!(run(rule, $na), Outcome::NotApplicable), "{} should be not applicable", $id);
            }
        )*
    };
}

rule_cases! {
    allowed_attr: "aria-allowed-attr",
        fail = r#"<div role="img" aria-checked="true">Hi</div>"#, nodes = 1,
        pass = r#"<div role="checkbox" aria-checked="true">Hi</div>"#,
        na = "<p>x</p>";
    allowed_role: "aria-allowed-role",
        fail = r#"<h1 role="button">Title</h1>"#, nodes = 1,
        pass = r#"<div role="button">Title</div>"#,
        na = "<p>x</p>";
    conditional_attr: "aria-conditional-attr",
        fail = r#"<input type="checkbox" aria-checked="true">"#, nodes = 1,
        pass = r#"<input type="checkbox" checked aria-checked="true">"#,
        na = "<p>x</p>";
    deprecated_role: "aria-deprecated-role",
        fail = r#"<div role="directory">x</div>"#, nodes = 1,
        pass = r#"<div role="list">x</div>"#,
        na = "<p>x</p>";
    hidden_focus: "aria-hidden-focus",
        fail = r#"<div aria-hidden="true"><button>Go</button></div>"#, nodes = 1,
        pass = r#"<div aria-hidden="true"><button tabindex="-1">Go</button></div>"#,
        na = "<p>x</p>";
    prohibited_attr: "aria-prohibited-attr",
        fail = r#"<div aria-label="Hello"></div>"#, nodes = 1,
        pass = r#"<button aria-label="Save">Save</button>"#,
        na = "<p>x</p>";
    required_attr: "aria-required-attr",
        fail = r#"<div role="checkbox">x</div>"#, nodes = 1,
        pass = r#"<div role="checkbox" aria-checked="false">x</div>"#,
        na = "<p>x</p>";
    required_children: "aria-required-children",
        fail = r#"<div role="feed"><p>x</p></div>"#, nodes = 1,
        pass = r#"<ul role="list"><li>one</li></ul>"#,
        na = "<p>x</p>";
    required_parent: "aria-required-parent",
        fail = r#"<div role="listitem">x</div>"#, nodes = 1,
        pass = r#"<ul><li role="listitem">x</li></ul>"#,
        na = "<div>x</div>";
    roles: "aria-roles",
        fail = r#"<div role="foo">x</div>"#, nodes = 1,
        pass = r#"<div role="button">x</div>"#,
        na = "<div>x</div>";
    text: "aria-text",
        fail = r#"<div role="text"><button>Go</button></div>"#, nodes = 1,
        pass = r#"<div role="text">plain words</div>"#,
        na = "<p>x</p>";
    valid_attr: "aria-valid-attr",
        fail = r#"<div aria-foo="x">y</div>"#, nodes = 1,
        pass = r#"<div aria-label="y">z</div>"#,
        na = "<p>y</p>";
    valid_attr_value: "aria-valid-attr-value",
        fail = r#"<div role="heading" aria-level="0">x</div>"#, nodes = 1,
        pass = r#"<div role="heading" aria-level="2">x</div>"#,
        na = "<p>x</p>";
    presentation_conflict: "presentation-role-conflict",
        fail = r#"<button role="presentation">Go</button>"#, nodes = 1,
        pass = r#"<h2 role="presentation">Title</h2>"#,
        na = "<p>x</p>";
    roledescription: "aria-roledescription",
        fail = r#"<div aria-roledescription="table of contents">x</div>"#, nodes = 1,
        pass = r#"<button aria-roledescription="table of contents">x</button>"#,
        na = "<p>x</p>";
    tab_name: "aria-tab-name",
        fail = r#"<div role="tab"></div>"#, nodes = 1,
        pass = r#"<div role="tab">Tab</div>"#,
        na = "<p>x</p>";
}

review_cases! {
    duplicate_id: "duplicate-id-aria",
        review = r#"<div id="a">x</div><div id="a">y</div><span aria-labelledby="a">z</span>"#, nodes = 1,
        pass = r#"<div id="a">x</div><span aria-labelledby="a">z</span>"#,
        na = r#"<div id="a">x</div><div id="a">y</div>"#;
    braille_equivalent: "aria-braille-equivalent",
        review = r#"<button id="b" aria-braillelabel="hello"></button>"#, nodes = 1,
        pass = r#"<button id="b" aria-braillelabel="hello">Hello</button>"#,
        na = "<p>x</p>";
}

#[test]
fn allowed_role_flags_a_document_role_on_an_element_of_another_type() {
    // axe's `getElementUnallowedRoles`: a dpub role may only go on an element whose implicit role
    // is the role's own type, so `doc-endnote` (a `listitem`) is not allowed on a `div`.
    let rule = find(RULES, "aria-allowed-role");
    assert_violation(&run(rule, r#"<div role="doc-endnote">a note</div>"#), 1);
    assert!(matches!(
        run(rule, r#"<ul><li role="doc-endnote">a note</li></ul>"#),
        Outcome::Pass
    ));
    // A role that names nothing is `aria-roles`' finding; axe's `matches` does not select it.
    assert!(matches!(
        run(rule, r#"<div role="not-a-role">x</div>"#),
        Outcome::NotApplicable
    ));
}

#[test]
fn allowed_role_is_a_review_when_the_element_is_hidden() {
    // axe returns `undefined` for a hidden element whose role is not allowed: it cannot say what
    // a screen reader made of a role it never sees.
    let rule = find(RULES, "aria-allowed-role");
    assert!(matches!(
        run(
            rule,
            r#"<div role="doc-endnote" style="display:none">a note</div>"#
        ),
        Outcome::Incomplete(n) if n.len() == 1
    ));
}

#[test]
fn presentation_conflict_selects_an_image_with_an_empty_alt() {
    // axe's selector is `img[alt=''], [role="none"], [role="presentation"]` and its `matches` asks
    // only for an implicit role — which `img[alt=""]` has (`presentation`).
    let rule = find(RULES, "presentation-role-conflict");
    assert_violation(
        &run(
            rule,
            r#"<img src="a.png" alt="" role="presentation" tabindex="0">"#,
        ),
        1,
    );
    assert!(matches!(
        run(rule, r#"<img src="a.png" alt="" role="presentation">"#),
        Outcome::Pass
    ));
}

#[test]
fn hidden_body_fails_and_passes() {
    let rule = find(RULES, "aria-hidden-body");
    assert_violation(
        &run(
            rule,
            r#"<html><body aria-hidden="true"><p>x</p></body></html>"#,
        ),
        1,
    );
    assert!(matches!(
        run(rule, "<html><body><p>x</p></body></html>"),
        Outcome::Pass
    ));
}

#[test]
fn prohibited_attr_passes_a_roleless_element_html_can_name() {
    // `<object aria-label>`: axe passes (its `standards/htmlElms` can name an object, and
    // `namingProhibited` is not set for it). Negative control: put back the blanket no-role default
    // in `prohibited_attr` and this test fails — that is the false positive the bench measured on
    // the `object-alt-pass` fixture in the 2026-11-24 and 2026-11-27 runs.
    let rule = find(RULES, "aria-prohibited-attr");
    assert!(
        matches!(
            run(
                rule,
                r#"<object data="frame.html" aria-label="An embedded page"></object>"#
            ),
            Outcome::Pass
        ),
        "a named object is not a prohibited name"
    );
}

#[test]
fn prohibited_attr_still_fails_naming_a_tag_nothing_knows() {
    // axe prohibits naming on an element its standards do not define; the object case above must
    // not turn into "any roleless element may be named".
    let rule = find(RULES, "aria-prohibited-attr");
    assert!(
        matches!(
            run(rule, r#"<foo aria-label="Hello"></foo>"#),
            Outcome::Violation(_)
        ),
        "an element nothing knows cannot be named"
    );
}

#[test]
fn prohibited_attr_with_text_is_a_review() {
    let rule = find(RULES, "aria-prohibited-attr");
    assert!(
        matches!(run(rule, r#"<div aria-label="Hi">text</div>"#), Outcome::Incomplete(n) if n.len() == 1)
    );
}

#[test]
fn valid_attr_value_checks_id_references() {
    let rule = find(RULES, "aria-valid-attr-value");
    assert_violation(&run(rule, r#"<div aria-labelledby="missing">x</div>"#), 1);
    assert!(matches!(
        run(
            rule,
            r#"<div id="t">x</div><div aria-labelledby="t">y</div>"#
        ),
        Outcome::Pass
    ));
}

#[test]
fn collapsed_control_may_name_a_missing_popup() {
    let rule = find(RULES, "aria-valid-attr-value");
    assert!(matches!(
        run(
            rule,
            r#"<button aria-expanded="false" aria-controls="menu">Menu</button>"#
        ),
        Outcome::Pass
    ));
}

#[test]
fn required_children_empty_list_is_a_review() {
    let rule = find(RULES, "aria-required-children");
    assert!(
        matches!(run(rule, r#"<ul role="list"></ul>"#), Outcome::Incomplete(n) if n.len() == 1)
    );
}

#[test]
fn conditional_attr_flags_aria_selected_on_a_plain_table_row() {
    let rule = find(RULES, "aria-conditional-attr");
    assert_violation(
        &run(rule, "<table><tr aria-level=\"2\"><td>x</td></tr></table>"),
        1,
    );
}

#[test]
fn required_attr_accepts_implicit_heading_level() {
    let rule = find(RULES, "aria-required-attr");
    assert!(matches!(
        run(rule, r#"<h2 role="heading">Title</h2>"#),
        Outcome::Pass
    ));
}

#[test]
fn required_parent_accepts_an_owner_through_aria_owns() {
    let rule = find(RULES, "aria-required-parent");
    assert!(matches!(
        run(
            rule,
            r#"<ul aria-owns="item"></ul><li role="listitem" id="item">x</li>"#
        ),
        Outcome::Pass
    ));
}

#[test]
fn hidden_focus_ignores_content_the_cascade_hides() {
    let rule = find(RULES, "aria-hidden-focus");
    assert!(matches!(
        run(
            rule,
            r#"<div aria-hidden="true"><button style="display:none">Go</button></div>"#
        ),
        Outcome::Pass
    ));
}

#[test]
fn braille_equivalent_reports_a_review_and_never_a_violation() {
    let rule = find(RULES, "aria-braille-equivalent");
    // Whether the braille label says what the visible label says cannot be read off the page,
    // so axe (and this port) report a review, not a violation.
    match run(
        rule,
        r#"<button id="b" aria-braillelabel="hello"></button>"#,
    ) {
        Outcome::Incomplete(nodes) => assert_eq!(nodes.len(), 1, "{nodes:?}"),
        other => panic!("expected a review, got {other:?}"),
    }
}

#[test]
fn braille_equivalent_needs_a_role_description_beside_the_braille_one() {
    let rule = find(RULES, "aria-braille-equivalent");
    assert!(matches!(
        run(
            rule,
            r#"<aside aria-brailleroledescription="table of contents"></aside>"#
        ),
        Outcome::Incomplete(n) if n.len() == 1
    ));
    assert!(matches!(
        run(
            rule,
            r#"<aside aria-roledescription="" aria-brailleroledescription="table of contents"></aside>"#
        ),
        Outcome::Incomplete(n) if n.len() == 1
    ));
    assert!(matches!(
        run(
            rule,
            r#"<aside aria-roledescription="table of contents" aria-brailleroledescription="table of contents"></aside>"#
        ),
        Outcome::Pass
    ));
}

#[test]
fn braille_equivalent_leaves_the_page_without_braille_attributes_alone() {
    let rule = find(RULES, "aria-braille-equivalent");
    assert!(matches!(
        run(rule, r#"<button>Hello</button>"#),
        Outcome::NotApplicable
    ));
}

#[test]
fn roledescription_on_a_role_that_does_not_support_it_is_a_review() {
    let rule = find(RULES, "aria-roledescription");
    assert!(matches!(
        run(rule, r#"<p aria-roledescription="table of contents">x</p>"#),
        Outcome::Incomplete(n) if n.len() == 1
    ));
}

#[test]
fn roledescription_keeps_the_implicit_role_when_the_presentation_is_contradicted() {
    let rule = find(RULES, "aria-roledescription");
    // ARIA's conflict resolution: a global aria attribute (or focus) keeps the implicit role,
    // so a <button role="none"> that carries a role description is still a button.
    assert!(matches!(
        run(
            rule,
            r#"<button role="none" aria-roledescription="go">Go</button>"#
        ),
        Outcome::Pass
    ));
}

#[test]
fn tab_name_takes_a_name_from_any_of_its_routes() {
    let rule = find(RULES, "aria-tab-name");
    assert!(matches!(
        run(rule, r#"<div role="tab" title="Item"></div>"#),
        Outcome::Pass
    ));
    assert!(matches!(
        run(rule, r#"<div role="tab" aria-label="Item"></div>"#),
        Outcome::Pass
    ));
    assert!(matches!(
        run(
            rule,
            r#"<span id="t">Tab Name</span><div role="tab" aria-labelledby="t"></div>"#
        ),
        Outcome::Pass
    ));
}

#[test]
fn tab_name_fails_when_the_labelledby_target_is_missing_or_empty() {
    let rule = find(RULES, "aria-tab-name");
    assert_violation(
        &run(rule, r#"<div role="tab" aria-labelledby="nope"></div>"#),
        1,
    );
    assert_violation(
        &run(
            rule,
            r#"<span id="t"></span><div role="tab" aria-labelledby="t"></div>"#,
        ),
        1,
    );
}

#[test]
fn tab_name_leaves_the_elements_html_aam_names_out() {
    let rule = find(RULES, "aria-tab-name");
    // A button is named by its own content, so aria-tab-name does not look at it.
    assert!(matches!(
        run(rule, r#"<button role="tab">Go</button>"#),
        Outcome::NotApplicable
    ));
}

#[test]
fn braille_equivalent_selects_an_element_with_an_empty_braille_attribute() {
    let rule = find(RULES, "aria-braille-equivalent");
    // axe's selector is the presence of the attribute, so the element is checked (and passes).
    assert!(matches!(
        run(rule, r#"<button id="b" aria-braillelabel=""></button>"#),
        Outcome::Pass
    ));
}
