//! The act: re-identify a grounding against the live tree before any side effect.
//!
//! The fast path's discipline is that an act names a node id and the node is looked up again,
//! live, at act time. [`resolve_act`] does exactly that: it recomputes the tree and its
//! [`Revision`], refuses if the page changed since the observation, and returns the handle the
//! arbiter acts on. Coordinates come back only for a point grounding the tree could not resolve.

use super::{Grounding, Refusal, Region, Revision};
use crate::css::Stylesheet;
use crate::dom::Document;

/// The resolved target of one act.
#[derive(Debug, Clone, PartialEq)]
pub struct ActTarget {
    /// The node id the arbiter acts on, when the tree resolved one.
    pub node_id: Option<String>,
    pub element: Option<usize>,
    pub role: Option<String>,
    pub name: Option<String>,
    pub rect: Option<Region>,
    /// Page coordinates, only when the grounding was a point the tree could not resolve.
    pub coordinates: Option<(f64, f64)>,
    pub grounding: Grounding,
}

impl ActTarget {
    pub fn to_json(&self) -> serde_json::Value {
        serde_json::json!({
            "node_id": self.node_id,
            "element": self.element,
            "role": self.role,
            "name": self.name,
            "rect": self.rect.map(|r| r.to_json()),
            "coordinates": self.coordinates.map(|(x, y)| serde_json::json!({"x": x, "y": y})),
            "grounding": self.grounding.to_json(),
        })
    }
}

/// Resolve `grounding` against the tree as it is now. A changed tree is [`Refusal::StaleRevision`]
/// (re-observe, do not act); a node id that is gone is [`Refusal::NotFound`]; a node with no
/// painted box is [`Refusal::NotActionable`].
pub fn resolve_act(
    doc: &Document,
    sheet: &Stylesheet,
    grounding: &Grounding,
    expected: Revision,
    viewport: (i64, i64),
) -> Result<ActTarget, Refusal> {
    let tree = crate::a11y::ax_tree(doc, sheet);
    let found = Revision::of(&tree);
    if found != expected {
        return Err(Refusal::StaleRevision {
            expected: expected.0,
            found: found.0,
        });
    }
    let rects = crate::layout::layout_page_with_geometry(doc, viewport.0, viewport.1).1;
    match grounding {
        Grounding::Node { node_id, .. } => {
            let node = tree
                .iter()
                .find(|n| n.id.as_str() == node_id.as_str() && !n.ignored)
                .ok_or_else(|| Refusal::NotFound(node_id.clone()))?;
            let rect = node
                .el_idx
                .and_then(|i| rects.iter().find(|r| r.el_idx == i))
                .map(|r| Region::from_rect(*r));
            if rect.is_none() {
                return Err(Refusal::NotActionable(node_id.clone()));
            }
            Ok(ActTarget {
                node_id: Some(node.id.clone()),
                element: node.el_idx,
                role: Some(node.role.clone()),
                name: Some(node.name.clone()),
                rect,
                coordinates: None,
                grounding: grounding.clone(),
            })
        }
        Grounding::Point { x, y, .. } => {
            let hit = rects
                .iter()
                .filter(|r| r.w > 0 && r.h > 0)
                .filter(|r| {
                    *x >= r.x as f64
                        && *x < (r.x + r.w) as f64
                        && *y >= r.y as f64
                        && *y < (r.y + r.h) as f64
                })
                .min_by_key(|r| (r.w * r.h, std::cmp::Reverse(r.el_idx)))
                .map(|r| r.el_idx);
            let node = hit.and_then(|i| tree.iter().find(|n| n.el_idx == Some(i) && !n.ignored));
            Ok(ActTarget {
                node_id: node.map(|n| n.id.clone()),
                element: hit,
                role: node.map(|n| n.role.clone()),
                name: node.map(|n| n.name.clone()),
                rect: hit
                    .and_then(|i| rects.iter().find(|r| r.el_idx == i))
                    .map(|r| Region::from_rect(*r)),
                coordinates: Some((*x, *y)),
                grounding: grounding.clone(),
            })
        }
    }
}
