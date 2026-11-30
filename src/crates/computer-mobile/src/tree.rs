//! The UI-tree node schema, selectors, and the source a backend offers.
//!
//! The schema is the mobile counterpart of `atspi-perception`'s tree: a flat list of nodes in
//! document order, each with a role from a closed vocabulary, a label, the app's own identifier
//! (`resource-id` on Android), a frame normalised to the display (`0..1`) and in pixels, and the
//! state an agent needs to decide whether to touch it.

use crate::kind::DisplayInfo;
use serde::{Deserialize, Serialize};
use std::fmt;

/// The closed role vocabulary (tapflow's `UIElementRole`; MIT, see `docs/third-party/tapflow-MIT.txt`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Role {
    /// A text field.
    Input,
    /// A checkbox, check mark or radio button.
    Checkbox,
    /// A switch or toggle.
    Switch,
    /// A slider or rating bar.
    Slider,
    /// A tab.
    Tab,
    /// A button.
    Button,
    /// An image.
    Image,
    /// A list, grid, pager or scroll view.
    List,
    /// A text label.
    Text,
    /// Anything else.
    Other,
}

/// A frame as fractions of the display. `x + width <= 1` and `y + height <= 1` always.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct NodeFrame {
    /// Left edge.
    pub x: f64,
    /// Top edge.
    pub y: f64,
    /// Width.
    pub width: f64,
    /// Height.
    pub height: f64,
}

impl NodeFrame {
    /// The centre, where a tap lands.
    pub fn center(&self) -> (f32, f32) {
        (
            (self.x + self.width / 2.0) as f32,
            (self.y + self.height / 2.0) as f32,
        )
    }
}

/// A frame in display pixels, clipped to the display.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct NodePx {
    /// Left.
    pub x1: i32,
    /// Top.
    pub y1: i32,
    /// Right (exclusive).
    pub x2: i32,
    /// Bottom (exclusive).
    pub y2: i32,
}

/// One element of the screen.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Node {
    /// Position in the list (stable for one dump).
    pub index: u32,
    /// Role.
    pub role: Role,
    /// Visible text, else content description.
    pub label: String,
    /// The app's own identifier (`resource-id`), when it set one.
    pub identifier: Option<String>,
    /// Placeholder / hint text, when the dump carries it.
    pub placeholder: Option<String>,
    /// Fraction-of-display frame.
    pub frame: NodeFrame,
    /// Pixel frame.
    pub px: NodePx,
    /// Enabled.
    pub enabled: bool,
    /// Checked.
    pub checked: bool,
    /// Has input focus.
    pub focused: bool,
    /// Scrolls.
    pub scrollable: bool,
    /// Responds to a tap.
    pub clickable: bool,
    /// The owning package.
    pub package: String,
    /// The widget class (`android.widget.Button`).
    pub class: String,
}

/// Where a tree came from.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TreeOrigin {
    /// `uiautomator dump`.
    Uiautomator,
    /// The `TreeDump` helper (same XML, bounded idle wait).
    TreeDump,
    /// A simulated device.
    Fake,
}

/// A whole screen.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct UiTree {
    /// The display the frames are relative to.
    pub display: DisplayInfo,
    /// Nodes in document order.
    pub nodes: Vec<Node>,
    /// How it was read.
    pub source: TreeOrigin,
}

/// How to pick nodes. Every field that is set must match.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct Selector {
    /// Exact role.
    pub role: Option<Role>,
    /// Exact label.
    pub label: Option<String>,
    /// Case-insensitive substring of the label.
    pub label_contains: Option<String>,
    /// Exact identifier.
    pub identifier: Option<String>,
    /// Required clickable state.
    pub clickable: Option<bool>,
    /// Required enabled state.
    pub enabled: Option<bool>,
}

impl Selector {
    /// True when `n` satisfies every set field.
    pub fn matches(&self, n: &Node) -> bool {
        self.role.is_none_or(|r| r == n.role)
            && self.label.as_ref().is_none_or(|l| *l == n.label)
            && self
                .label_contains
                .as_ref()
                .is_none_or(|s| n.label.to_lowercase().contains(&s.to_lowercase()))
            && self
                .identifier
                .as_ref()
                .is_none_or(|i| n.identifier.as_ref() == Some(i))
            && self.clickable.is_none_or(|c| c == n.clickable)
            && self.enabled.is_none_or(|e| e == n.enabled)
    }

    /// True when no field is set (such a selector would match everything and is refused by tools).
    pub fn is_empty(&self) -> bool {
        *self == Selector::default()
    }
}

impl UiTree {
    /// Nodes matching `sel`, in document order.
    pub fn find<'a>(&'a self, sel: &'a Selector) -> impl Iterator<Item = &'a Node> + 'a {
        self.nodes.iter().filter(move |n| sel.matches(n))
    }
}

/// Why no tree could be produced. A failure is always one of these: an empty tree is never
/// returned in place of an error.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TreeError {
    /// The device is not booted.
    NotBooted,
    /// The device cannot be reached.
    Unavailable(String),
    /// The device answered something that is not a UI hierarchy (for example
    /// "could not get idle state").
    NotAHierarchy(String),
    /// The dump could not be parsed.
    Parse(String),
    /// The dump has no node with usable bounds.
    NoUsableBounds,
    /// This kind of Computer has no UI tree.
    Unsupported,
}

impl fmt::Display for TreeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            TreeError::NotBooted => f.write_str("device not booted"),
            TreeError::Unavailable(m) => write!(f, "device unavailable: {m}"),
            TreeError::NotAHierarchy(m) => write!(f, "not a UI hierarchy: {m}"),
            TreeError::Parse(m) => write!(f, "cannot parse the UI dump: {m}"),
            TreeError::NoUsableBounds => f.write_str("the UI dump has no usable bounds"),
            TreeError::Unsupported => f.write_str("this Computer has no UI tree"),
        }
    }
}

impl std::error::Error for TreeError {}

/// A device's UI-tree reader. Dumps are serialised per device by the implementation; a call may take
/// seconds and must not be made under the Computer's lock.
pub trait UiTreeSource: Send + Sync {
    /// Reads the screen now.
    fn dump(&self) -> Result<UiTree, TreeError>;
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;
    use crate::kind::Rotation;

    fn node(i: u32, role: Role, label: &str, id: Option<&str>) -> Node {
        Node {
            index: i,
            role,
            label: label.into(),
            identifier: id.map(String::from),
            placeholder: None,
            frame: NodeFrame {
                x: 0.1,
                y: 0.2,
                width: 0.5,
                height: 0.1,
            },
            px: NodePx {
                x1: 108,
                y1: 480,
                x2: 648,
                y2: 720,
            },
            enabled: true,
            checked: false,
            focused: false,
            scrollable: false,
            clickable: true,
            package: "com.example.app".into(),
            class: "android.widget.Button".into(),
        }
    }

    fn tree() -> UiTree {
        UiTree {
            display: DisplayInfo {
                width: 1080,
                height: 2400,
                rotation: Rotation::default(),
                dpi: 411,
            },
            nodes: vec![
                node(0, Role::Button, "Login", Some("com.example.app:id/login")),
                node(1, Role::Text, "Welcome back", None),
                node(2, Role::Button, "login help", None),
            ],
            source: TreeOrigin::Fake,
        }
    }

    #[test]
    fn selectors_match_every_set_field() {
        let t = tree();
        let by = |s: Selector| t.find(&s).map(|n| n.index).collect::<Vec<_>>();
        assert_eq!(
            by(Selector {
                role: Some(Role::Button),
                ..Selector::default()
            }),
            vec![0, 2]
        );
        assert_eq!(
            by(Selector {
                label: Some("Login".into()),
                ..Selector::default()
            }),
            vec![0]
        );
        assert_eq!(
            by(Selector {
                label_contains: Some("LOGIN".into()),
                ..Selector::default()
            }),
            vec![0, 2]
        );
        assert_eq!(
            by(Selector {
                identifier: Some("com.example.app:id/login".into()),
                ..Selector::default()
            }),
            vec![0]
        );
        assert_eq!(
            by(Selector {
                role: Some(Role::Text),
                label_contains: Some("login".into()),
                ..Selector::default()
            }),
            Vec::<u32>::new()
        );
        assert!(Selector::default().is_empty());
    }

    #[test]
    fn frames_have_a_centre_and_the_schema_is_stable_json() {
        let n = node(0, Role::Button, "x", None);
        let c = n.frame.center();
        assert!((c.0 - 0.35).abs() < 1e-6 && (c.1 - 0.25).abs() < 1e-6);
        let v = serde_json::to_value(&n).unwrap();
        assert_eq!(v["role"], "button");
        for k in [
            "label",
            "identifier",
            "placeholder",
            "frame",
            "px",
            "enabled",
            "checked",
            "focused",
            "scrollable",
            "clickable",
            "package",
            "class",
        ] {
            assert!(v.get(k).is_some(), "{k}");
        }
        assert!(serde_json::from_str::<Selector>(r#"{"shell":"id"}"#).is_err());
    }
}
