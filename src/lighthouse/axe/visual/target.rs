//! Rule `target-size`: a widget is at least 24x24 CSS px, or a smaller one has no other target
//! inside a 24px circle centred on it (axe's spacing exception). Boxes come from the layout at the
//! emulated viewport; with no layout the rule is undecided.

use super::link_text::text_block_of;
use crate::a11y::{is_focusable, is_valid_aria_role};
use crate::layout::ElementRect;
use crate::lighthouse::axe::structure::util::{
    attr, explicit_role, has_attr, is_ancestor_or_descendant, node, tag_of, undecided, verdict,
    View,
};
use crate::lighthouse::axe::{AxeCx, Outcome, RuleDef};

pub(super) const TARGET_SIZE: RuleDef = RuleDef {
    id: "target-size",
    impact: "serious",
    tags: &[
        "cat.sensory-and-visual-cues",
        "wcag22aa",
        "wcag258",
        "EN-301-549v4",
        "EN-9.2.5.8",
    ],
    check: check_target_size,
};

/// Minimum side of a target, in CSS px.
const MIN_TARGET_PX: i64 = 24;

const WIDGET_ROLES: &[&str] = &[
    "button",
    "checkbox",
    "combobox",
    "gridcell",
    "link",
    "listbox",
    "menuitem",
    "menuitemcheckbox",
    "menuitemradio",
    "option",
    "radio",
    "scrollbar",
    "searchbox",
    "slider",
    "spinbutton",
    "switch",
    "tab",
    "textbox",
    "treeitem",
    "grid",
    "menu",
    "menubar",
    "radiogroup",
    "tablist",
    "tree",
    "treegrid",
];

/// A focusable widget (by role or by element type) that is not an inline control inside a block of
/// text, as axe's `widget-not-inline` selects them.
fn is_widget(view: &View<'_>, el: usize) -> bool {
    let doc = view.doc;
    let tag = tag_of(doc, el);
    if tag == "area" || !is_focusable(doc, el) {
        return false;
    }
    let role = explicit_role(doc, el).filter(|r| is_valid_aria_role(r));
    let widget = match role.as_deref() {
        Some(r) => WIDGET_ROLES.contains(&r),
        None => match tag.as_str() {
            "a" => has_attr(doc, el, "href"),
            "button" | "select" | "textarea" => true,
            "input" => !attr(doc, el, "type").is_some_and(|t| t.eq_ignore_ascii_case("hidden")),
            _ => false,
        },
    };
    widget && text_block_of(view, el).is_none()
}

/// True when the circle of radius `r` centred on `(cx, cy)` touches the box `o`.
fn circle_meets_rect(cx: f64, cy: f64, r: f64, o: &ElementRect) -> bool {
    let nx = cx.clamp(o.x as f64, (o.x + o.w) as f64);
    let ny = cy.clamp(o.y as f64, (o.y + o.h) as f64);
    let (dx, dy) = (cx - nx, cy - ny);
    dx * dx + dy * dy < r * r
}

fn check_target_size(cx: &AxeCx<'_>) -> Outcome {
    let view = View::new(cx);
    let doc = cx.doc;
    let widgets = view.visible_elements(|el| is_widget(&view, el));
    if widgets.is_empty() {
        return Outcome::NotApplicable;
    }
    if view.rects.is_empty() {
        return undecided(
            widgets
                .into_iter()
                .map(|el| {
                    node(
                        doc,
                        el,
                        "No layout geometry is available, so the target size cannot be measured.",
                    )
                })
                .collect(),
        );
    }
    let targets: Vec<(usize, ElementRect)> = widgets
        .into_iter()
        .filter_map(|el| {
            view.rect(el)
                .filter(|r| r.w > 0 && r.h > 0)
                .map(|r| (el, r))
        })
        .collect();
    if targets.is_empty() {
        return Outcome::NotApplicable;
    }
    let mut bad = Vec::new();
    for &(el, r) in &targets {
        if r.w >= MIN_TARGET_PX && r.h >= MIN_TARGET_PX {
            continue;
        }
        let centre_x = r.x as f64 + r.w as f64 / 2.0;
        let centre_y = r.y as f64 + r.h as f64 / 2.0;
        let crowded = targets.iter().any(|&(other, o)| {
            other != el
                && !is_ancestor_or_descendant(doc, el, other)
                && circle_meets_rect(centre_x, centre_y, MIN_TARGET_PX as f64 / 2.0, &o)
        });
        if crowded {
            bad.push(node(
                doc,
                el,
                &format!(
                    "The target is {}x{} CSS px, below the 24x24 minimum, and another target lies within its 24px spacing circle.",
                    r.w, r.h
                ),
            ));
        }
    }
    verdict(bad)
}
