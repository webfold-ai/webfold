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
    duplicate_id: "duplicate-id-aria",
        fail = r#"<div id="a">x</div><div id="a">y</div><span aria-labelledby="a">z</span>"#, nodes = 2,
        pass = r#"<div id="a">x</div><div id="b">y</div>"#,
        na = "<p>x</p>";
    presentation_conflict: "presentation-role-conflict",
        fail = r#"<button role="presentation">Go</button>"#, nodes = 1,
        pass = r#"<h2 role="presentation">Title</h2>"#,
        na = "<p>x</p>";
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
fn zz_debug_dump() {
    let d = super::support::test_util::doc(r#"<div id="a">x</div><div id="a">y</div><span aria-labelledby="a">z</span>"#);
    let els = super::support::elements(&d);
    for el in els {
        let e = &d.elements[el];
        eprintln!("DBG {} id={:?} attr_id={:?} order={:?} lookup={:?}", e.tag_name, e.id, e.attr("id"), e.attr_order, d.get_element_by_id("a"));
    }
}
