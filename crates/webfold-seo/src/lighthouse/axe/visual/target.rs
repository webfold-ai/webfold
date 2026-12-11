//! Rule `target-size`: a widget is at least 24x24 CSS px, or a smaller one has no other target
//! inside a 24px circle centred on it (axe's spacing exception). Boxes come from the layout at the
//! emulated viewport; with no layout the rule is undecided.
//!
//! What the rule selects is axe's `widget-not-inline` predicate: a focusable widget that is in the
//! tab order (or, when `tabindex="-1"` keeps it out of it, is not inside a widget that is in it),
//! and that is not inside a block of prose. The prose test is axe's `isInTextBlock`, whose detail
//! matters here: the text of a widget is not the surrounding prose, so a link inside the text of a
//! button is a target of its own, and a form field with a `<label>` beside it is not selected.
//!
//! A target webfold's layout produced no box for cannot be measured — axe reads the box the
//! browser paints — so it is undecided rather than passed.

use crate::css::StyleResolver;
use crate::dom::{ChildRef, Document};
use crate::layout::ElementRect;
use crate::lighthouse::axe::aria::roles::role_spec;
use crate::lighthouse::axe::aria::support::role_of;
use crate::lighthouse::axe::structure::util::{collapse, node, tag_of, undecided, verdict, View};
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

/// The displays axe's `isBlock` calls block-level (an `inline-block` box is not one).
const BLOCK_DISPLAYS: &[&str] = &["block", "list-item", "table", "flex", "grid"];

/// axe's `isWidgetType`: the type of the element's role — explicit, else HTML-AAM implicit — is
/// `widget`. The composite roles (`grid`, `menu`, `tablist`, ...) have a type of their own and are
/// not widgets, which the port's old role list did not distinguish.
fn is_widget_role(doc: &Document, el: usize) -> bool {
    role_of(doc, el)
        .and_then(role_spec)
        .is_some_and(|spec| spec.kind == "widget")
}

/// The computed `display` is one of axe's block-level ones.
fn is_block(styles: &StyleResolver<'_>, el: usize) -> bool {
    let display = styles
        .style(el)
        .get("display")
        .map(|d| d.trim().to_ascii_lowercase())
        .unwrap_or_default();
    BLOCK_DISPLAYS.contains(&display.as_str()) || display.starts_with("table-")
}

/// The nearest block-level ancestor of an inline element.
fn block_parent(doc: &Document, styles: &StyleResolver<'_>, el: usize) -> Option<usize> {
    let mut cur = doc.elements.get(el).and_then(|e| e.node.parent);
    while let Some(i) = cur {
        if is_block(styles, i) {
            return Some(i);
        }
        cur = doc.elements.get(i).and_then(|e| e.node.parent);
    }
    None
}

/// The state of axe's `isInTextBlock` walk over one block: the text seen so far, whether the walk
/// has passed the element it is asking about, and whether it has run into a block boundary after
/// it (which ends the walk).
struct TextWalk<'a, 'b> {
    doc: &'a Document,
    styles: &'b StyleResolver<'a>,
    el: usize,
    text: String,
    seen: bool,
    stop: bool,
}

impl TextWalk<'_, '_> {
    /// The text children and element children of `parent`, in document order.
    fn children_of(&mut self, parent: usize) {
        let Some(e) = self.doc.elements.get(parent) else {
            return;
        };
        for child in &e.node.children {
            match child {
                ChildRef::Text(i) => {
                    if let Some(n) = self.doc.nodes.get(*i) {
                        self.text.push_str(&n.node_value);
                        self.text.push(' ');
                    }
                }
                ChildRef::Element(i) => self.visit(*i),
            }
        }
    }

    /// One element of the walk: a block before the element clears the text collected so far, a
    /// block after it ends the walk, and neither is descended into.
    fn visit(&mut self, el: usize) {
        if self.stop {
            return;
        }
        let Some(e) = self.doc.elements.get(el) else {
            return;
        };
        let tag = e.tag_name.to_ascii_lowercase();
        if el == self.el {
            self.seen = true;
        }
        let block = is_block(self.styles, el);
        if block || tag == "br" || tag == "hr" {
            if !self.seen {
                self.text.clear();
            } else {
                self.stop = true;
                return;
            }
        }
        let style = self.styles.style(el);
        let positioned = style.get("position").is_some_and(|v| {
            !matches!(
                v.trim().to_ascii_lowercase().as_str(),
                "" | "static" | "relative"
            )
        });
        let floated = style
            .get("float")
            .is_some_and(|v| !matches!(v.trim().to_ascii_lowercase().as_str(), "" | "none"));
        let clipped = style
            .get("overflow")
            .is_some_and(|v| v.trim().eq_ignore_ascii_case("hidden"));
        if block || style.display_none() || clipped || floated || positioned {
            return;
        }
        // The text of a widget is the widget's own, not the prose around it.
        if is_widget_role(self.doc, el) {
            return;
        }
        self.children_of(el);
    }
}

/// axe's `isInTextBlock(node, { noLengthCompare: true, includeInlineBlock: true })`: does the
/// nearest block ancestor hold text outside the widgets inside it? An `inline-block` element is
/// not a text block of its own — which is what makes a widget's own text invisible to this test.
fn in_text_block(doc: &Document, styles: &StyleResolver<'_>, el: usize) -> bool {
    if is_block(styles, el) {
        return false;
    }
    let Some(block) = block_parent(doc, styles, el) else {
        return false;
    };
    let mut walk = TextWalk {
        doc,
        styles,
        el,
        text: String::new(),
        seen: false,
        stop: false,
    };
    walk.children_of(block);
    !collapse(&walk.text).is_empty()
}

/// A widget with an ancestor that is a widget in the tab order.
fn widget_ancestor_in_tab_order(view: &View<'_>, el: usize) -> bool {
    let doc = view.doc;
    let mut cur = doc.elements.get(el).and_then(|e| e.node.parent);
    while let Some(i) = cur {
        if is_widget_role(doc, i) && view.focusable(i) {
            return true;
        }
        cur = doc.elements.get(i).and_then(|e| e.node.parent);
    }
    false
}

/// A widget axe's `widget-not-inline` selects: a focusable widget, not an image-map area, not in a
/// block of prose, and — when `tabindex="-1"` keeps it out of the tab order — not nested inside a
/// widget that is in it.
fn is_widget(view: &View<'_>, el: usize) -> bool {
    let doc = view.doc;
    if tag_of(doc, el) == "area" || !is_widget_role(doc, el) {
        return false;
    }
    if doc
        .elements
        .get(el)
        .is_some_and(|e| e.namespace_uri.as_deref() == Some(crate::dom::SVG_NS))
    {
        return false;
    }
    if !view.focusable_in_general(el) {
        return false;
    }
    if !view.focusable(el) && widget_ancestor_in_tab_order(view, el) {
        return false;
    }
    !in_text_block(doc, &view.styles, el)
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
    let mut missing = Vec::new();
    let targets: Vec<(usize, ElementRect)> = widgets
        .into_iter()
        .filter_map(|el| match view.rect(el) {
            Some(r) if r.w > 0 && r.h > 0 => Some((el, r)),
            _ => {
                missing.push(el);
                None
            }
        })
        .collect();
    let mut bad = Vec::new();
    for &(el, r) in &targets {
        if r.w >= MIN_TARGET_PX && r.h >= MIN_TARGET_PX {
            continue;
        }
        let centre_x = r.x as f64 + r.w as f64 / 2.0;
        let centre_y = r.y as f64 + r.h as f64 / 2.0;
        // axe's `isSeparateTarget` asks whether the neighbour is a focusable widget, not whether
        // it is unrelated: a widget nested inside another one is a separate target whose offset
        // is zero, which is why a small link inside a small button fails twice.
        let crowded = targets.iter().any(|&(other, o)| {
            other != el && circle_meets_rect(centre_x, centre_y, MIN_TARGET_PX as f64 / 2.0, &o)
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
    if !bad.is_empty() {
        return verdict(bad);
    }
    // axe measures a target from the box the browser paints it in. webfold's layout gives no box
    // for a widget it did not place itself — the inside of a form control is painted by the
    // control layout, not by the inline formatter — so neither that target's size nor its
    // distance to the targets around it can be measured. That is a fact webfold cannot compute,
    // and the rule says so instead of passing the page.
    undecided(
        missing
            .into_iter()
            .map(|el| {
                node(
                    doc,
                    el,
                    "The layout produced no box for this target, so its size and its distance to the other targets cannot be measured.",
                )
            })
            .collect(),
    )
}
