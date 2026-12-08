//! Source-compatibility guard for the downstream crate `webfold-qa` (`src/agent/rendered.rs`).
//! Every symbol it imports from `webfold::a11y` / `webfold::css` is pinned here by exact
//! function signature; a signature change fails to compile, a behaviour regression fails the
//! assertions.

use webfold::a11y::{
    accessible_name, describe_selector, drive_tab_traversal, effective_colors, effective_role,
    element_rect, focusable_elements, rects_overlap, validate_all_roles, RoleCheck, TabDirection,
    TabTrace,
};
use webfold::css::{cascade_declarations, collect_stylesheet, Stylesheet};
use webfold::dom::Document;
use webfold::headless::build_dom_tree;
use webfold::layout::{Color, ElementRect};

#[test]
fn downstream_signatures_are_unchanged() {
    let _: fn(&Document, usize) -> String = accessible_name;
    let _: fn(&Document, usize) -> String = describe_selector;
    let _: fn(&Document, &[ElementRect], usize, TabDirection) -> TabTrace = drive_tab_traversal;
    let _: fn(&Document, &Stylesheet, usize) -> (Color, Color) = effective_colors;
    let _: fn(&Document, usize) -> String = effective_role;
    let _: for<'a> fn(&'a [ElementRect], usize) -> Option<&'a ElementRect> = element_rect;
    let _: fn(&ElementRect, &ElementRect) -> bool = rects_overlap;
    let _: fn(&Document) -> Vec<usize> = focusable_elements;
    let _: fn(&Document) -> Vec<RoleCheck> = validate_all_roles;
    let _: for<'a> fn(&Document, usize, &'a Stylesheet) -> Vec<(&'a str, &'a str)> =
        cascade_declarations;
    let _: fn(&Document) -> Stylesheet = collect_stylesheet;
    let _ = Stylesheet::default();
}

#[test]
fn downstream_usage_patterns_still_behave() {
    // The `resolved_position` pattern from webfold-qa: last cascaded `position` wins.
    let doc = build_dom_tree(
        r#"<html><head><style>.a{position:sticky} #x{position:fixed}</style></head><body><header id="x" class="a">h</header><button id="b">Go</button></body></html>"#,
        "http://t/",
    );
    let sheet = collect_stylesheet(&doc);
    let idx = doc.get_element_by_id("x").unwrap();
    let last = cascade_declarations(&doc, idx, &sheet)
        .into_iter()
        .filter(|(p, _)| *p == "position")
        .map(|(_, v)| v)
        .next_back();
    assert_eq!(last, Some("fixed"));

    let b = doc.get_element_by_id("b").unwrap();
    assert_eq!(accessible_name(&doc, b), "Go");
    assert_eq!(effective_role(&doc, b), "button");
    assert_eq!(describe_selector(&doc, b), "#b");
    assert_eq!(focusable_elements(&doc), vec![b]);
    let (fg, bg) = effective_colors(&doc, &sheet, b);
    // UA stylesheet: buttons paint on ButtonFace (#efefef).
    assert_eq!((fg, bg), (Color(0, 0, 0), Color(239, 239, 239)));
}
