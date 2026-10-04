use serde::{Deserialize, Serialize};
use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};

pub type NodeId = String;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NodeRef {
    pub bus_name: String,
    pub object_path: String,
}

impl NodeRef {
    pub fn id(&self) -> NodeId {
        format!("{}{}", self.bus_name, self.object_path)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Bounds {
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
}

impl Bounds {
    pub fn center(&self) -> (i32, i32) {
        (self.x + self.width / 2, self.y + self.height / 2)
    }
}

/// A fingerprint of "the element this handle was minted for," taken at observation time.
/// `bus_name` already plays the role a PID would elsewhere — AT-SPI/D-Bus hands each running
/// application its own unique connection name, and that name never survives a restart — so
/// there's no separate process-identity lookup to make. `object_path` is the structural
/// address within that application's own accessibility tree. Role, name, and bounds are the
/// observable state most likely to have changed if the UI reshaped itself underneath a stale
/// handle. Any drift in any of these — including a window simply moving or resizing — is
/// treated as staleness on purpose: a coordinate click computed from the old bounds would land
/// in the wrong place, so "the bounds moved" has to invalidate the handle just as surely as
/// "the element is gone."
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct IdentityHash(u64);

impl IdentityHash {
    pub fn compute(node_ref: &NodeRef, role: &str, name: &str, bounds: Option<&Bounds>) -> Self {
        let mut hasher = DefaultHasher::new();
        node_ref.bus_name.hash(&mut hasher);
        node_ref.object_path.hash(&mut hasher);
        role.hash(&mut hasher);
        name.hash(&mut hasher);
        match bounds {
            Some(b) => {
                true.hash(&mut hasher);
                b.x.hash(&mut hasher);
                b.y.hash(&mut hasher);
                b.width.hash(&mut hasher);
                b.height.hash(&mut hasher);
            }
            None => false.hash(&mut hasher),
        }
        Self(hasher.finish())
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct UiNode {
    /// Opaque, staleness-checked handle minted by the [`crate::registry::RefRegistry`] at
    /// observation time. This — not `r#ref` — is what a caller passes back to `click_element`
    /// or `expand_element`; it is what gets re-validated against a fresh [`IdentityHash`]
    /// before any action is allowed to use it.
    pub handle: String,
    /// The raw D-Bus address this handle currently resolves to. Kept for the crate's own
    /// re-validation and drill-down lookups; deliberately not sent over the wire (MCP callers
    /// only ever need the opaque `handle`, and exposing bus names/object paths would leak
    /// addressing internals an agent has no legitimate use for).
    #[serde(skip_serializing)]
    pub r#ref: NodeRef,
    pub role: String,
    pub name: String,
    pub description: Option<String>,
    pub bounds: Option<Bounds>,
    pub states: Vec<String>,
    pub children: Vec<UiNode>,
    /// `Some(true)` when this node has children that were not walked because the traversal
    /// hit its depth limit here — the signal a caller needs to know `expand_element(handle)`
    /// would return more. Absent (not `Some(false)`) everywhere else, so the field disappears
    /// from the wire for the common case instead of padding every leaf node with `"truncated":
    /// false`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub truncated: Option<bool>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bounds_center_is_top_left_plus_half_extent() {
        let b = Bounds {
            x: 100,
            y: 200,
            width: 50,
            height: 30,
        };
        assert_eq!(b.center(), (125, 215));
    }

    #[test]
    fn bounds_center_handles_zero_origin() {
        let b = Bounds {
            x: 0,
            y: 0,
            width: 10,
            height: 10,
        };
        assert_eq!(b.center(), (5, 5));
    }

    #[test]
    fn node_ref_id_concatenates_bus_and_path() {
        let r = NodeRef {
            bus_name: ":1.42".into(),
            object_path: "/org/a11y/atspi/accessible/123".into(),
        };
        assert_eq!(r.id(), ":1.42/org/a11y/atspi/accessible/123");
    }

    fn sample_ref() -> NodeRef {
        NodeRef {
            bus_name: ":1.0".into(),
            object_path: "/x".into(),
        }
    }

    #[test]
    fn identity_hash_is_stable_for_identical_inputs() {
        let bounds = Bounds {
            x: 0,
            y: 0,
            width: 10,
            height: 10,
        };
        let a = IdentityHash::compute(&sample_ref(), "push button", "Open", Some(&bounds));
        let b = IdentityHash::compute(&sample_ref(), "push button", "Open", Some(&bounds));
        assert_eq!(a, b);
    }

    #[test]
    fn identity_hash_changes_when_bounds_move() {
        let a = IdentityHash::compute(
            &sample_ref(),
            "push button",
            "Open",
            Some(&Bounds {
                x: 0,
                y: 0,
                width: 10,
                height: 10,
            }),
        );
        let b = IdentityHash::compute(
            &sample_ref(),
            "push button",
            "Open",
            Some(&Bounds {
                x: 5,
                y: 0,
                width: 10,
                height: 10,
            }),
        );
        assert_ne!(a, b);
    }

    #[test]
    fn identity_hash_changes_when_name_changes() {
        let a = IdentityHash::compute(&sample_ref(), "push button", "Open", None);
        let b = IdentityHash::compute(&sample_ref(), "push button", "Close", None);
        assert_ne!(a, b);
    }

    #[test]
    fn identity_hash_distinguishes_present_from_absent_bounds() {
        let with = IdentityHash::compute(
            &sample_ref(),
            "push button",
            "Open",
            Some(&Bounds {
                x: 0,
                y: 0,
                width: 0,
                height: 0,
            }),
        );
        let without = IdentityHash::compute(&sample_ref(), "push button", "Open", None);
        assert_ne!(with, without);
    }

    #[test]
    fn ui_node_serializes_handle_not_raw_ref() {
        let n = UiNode {
            handle: "e0".into(),
            r#ref: sample_ref(),
            role: "push button".into(),
            name: "Open".into(),
            description: None,
            bounds: Some(Bounds {
                x: 0,
                y: 0,
                width: 10,
                height: 10,
            }),
            states: vec!["enabled".into(), "showing".into()],
            children: vec![],
            truncated: None,
        };
        let json = serde_json::to_value(&n).unwrap();
        assert_eq!(json["handle"], "e0");
        assert!(
            json.get("ref").is_none(),
            "raw NodeRef must not be on the wire"
        );
        assert!(
            json.get("truncated").is_none(),
            "absent truncation must not pad the wire"
        );
    }

    #[test]
    fn ui_node_serializes_truncated_when_set() {
        let n = UiNode {
            handle: "e1".into(),
            r#ref: sample_ref(),
            role: "list".into(),
            name: "".into(),
            description: None,
            bounds: None,
            states: vec![],
            children: vec![],
            truncated: Some(true),
        };
        let json = serde_json::to_value(&n).unwrap();
        assert_eq!(json["truncated"], true);
    }
}
