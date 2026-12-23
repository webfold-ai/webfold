//! The fast path: the accessibility tree, and which of its nodes an agent can act on.
//!
//! Everything here is deterministic and costs no model. The one judgement it makes is
//! [`is_actionable`]: the rule that decides whether the tree can answer at all, and therefore
//! whether [`super::observe`] escalates to vision.

use super::Region;
use crate::a11y::{AxNode, AxValue};
use crate::layout::ElementRect;

/// One accessibility node in the terms an agent sees: the id an act names, the role and name,
/// whether it is actionable, and where it is on the page (when it paints something).
#[derive(Debug, Clone, PartialEq)]
pub struct PerceivedNode {
    pub node_id: String,
    pub element: Option<usize>,
    pub role: String,
    pub name: String,
    pub ignored: bool,
    pub actionable: bool,
    pub rect: Option<Region>,
}

impl PerceivedNode {
    pub fn to_json(&self) -> serde_json::Value {
        serde_json::json!({
            "node_id": self.node_id,
            "element": self.element,
            "role": self.role,
            "name": self.name,
            "ignored": self.ignored,
            "actionable": self.actionable,
            "rect": self.rect.map(|r| r.to_json()),
        })
    }
}

/// Roles that are controls even when the tree gives them no accessible name.
fn is_control_role(role: &str) -> bool {
    matches!(
        role,
        "button"
            | "link"
            | "textbox"
            | "searchbox"
            | "checkbox"
            | "radio"
            | "combobox"
            | "listbox"
            | "menuitem"
            | "menuitemcheckbox"
            | "menuitemradio"
            | "option"
            | "slider"
            | "spinbutton"
            | "switch"
            | "tab"
            | "treeitem"
    )
}

/// Can the tree answer an act on this node?
///
/// A node is actionable when it is not ignored, it stands for a real element (the root web area
/// is a container, not a target), and it is either focusable or a control role. A focusable node
/// needs no name; a control role needs one, because "the button" with no name is not a target a
/// caller can tell apart. A canvas, a drawn region or a bare generic container is deliberately
/// not actionable: that is exactly the silence the vision path exists for.
pub fn is_actionable(node: &AxNode) -> bool {
    if node.ignored || node.el_idx.is_none() || node.role == "RootWebArea" {
        return false;
    }
    let focusable = node.property("focusable") == Some(&AxValue::Bool(true));
    let control = is_control_role(&node.role);
    if !(focusable || control) {
        return false;
    }
    if focusable {
        return true;
    }
    !node.name.trim().is_empty()
}

/// Every node of `tree` as a [`PerceivedNode`], restricted to `region` when one is given.
/// A node with no painted box is kept only when no region was asked for; it cannot be in a
/// region it has no rectangle for.
pub fn perceived_nodes(
    tree: &[AxNode],
    rects: &[ElementRect],
    region: Option<Region>,
) -> Vec<PerceivedNode> {
    tree.iter()
        .filter_map(|n| {
            let rect = n
                .el_idx
                .and_then(|i| rects.iter().find(|r| r.el_idx == i))
                .map(|r| Region::from_rect(*r));
            if let Some(region) = region {
                if !rect.is_some_and(|r| r.intersects(&region)) {
                    return None;
                }
            }
            Some(PerceivedNode {
                node_id: n.id.clone(),
                element: n.el_idx,
                role: n.role.clone(),
                name: n.name.clone(),
                ignored: n.ignored,
                actionable: is_actionable(n),
                rect,
            })
        })
        .collect()
}

/// The first actionable node, in tree order (the fast path's answer when it has one).
pub fn actionable_node(nodes: &[PerceivedNode]) -> Option<&PerceivedNode> {
    nodes.iter().find(|n| n.actionable)
}
