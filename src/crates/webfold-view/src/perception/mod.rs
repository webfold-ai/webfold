//! Perception: the fast path first, and a vision channel only where the tree is silent.
//!
//! This is the webfold half of the DeskDive port (parent spec
//! `deskdive-port-fast-path-vision.md`, item 847). The rule is not a preference, it is an
//! ordering:
//!
//! 1. **The fast path answers first and always.** The accessibility tree
//!    ([`crate::a11y::ax_tree`]) is computed from the DOM and the cascade: stable node ids,
//!    roles, names, properties and ignored nodes with reasons. It costs no model, no GPU and no
//!    frame, and it is measured in milliseconds ([`fast`]).
//! 2. **The vision path is a fallback, used once, only where the fast path has nothing.**
//!    When the target region has no actionable node, one region-scoped capture from the render
//!    path we already have ([`capture`]) is shown to a model behind [`vision::VisionModel`],
//!    which answers in the fast path's own terms: a node id to act on, or coordinates when the
//!    tree knows nothing ([`vision::ground`]).
//! 3. **Every observation records which path answered** ([`observe::ObservationPath`]) and
//!    carries a receipt: model, region, answer, latency, spend, and the hash chain that verifies
//!    it ([`receipt`]).
//!
//! The contract is shared with the computer-use platform (cubicle); this crate is the engine's
//! view of it. The refusal vocabulary ([`Refusal`]) is one enum for both paths: the vision path
//! does not invent a new code for a case the fast path can already name.
//!
//! The model call is a seam, not a bundled side engine. This lane can reach no serving endpoint,
//! so the default [`vision::UnavailableVision`] refuses in the shared vocabulary and the tests
//! use a deterministic [`vision::ScriptedVision`]. The receipts say exactly what was measured
//! (structural latency, capture latency) and what was not (real model latency and spend).

pub mod act;
pub mod capture;
pub mod fast;
pub mod observe;
pub mod receipt;
pub mod tools;
pub mod vision;

pub use act::{resolve_act, ActTarget};
pub use capture::{capture_region, RegionCapture};
pub use fast::{actionable_node, is_actionable, perceived_nodes, PerceivedNode};
pub use observe::{
    observe, Escalation, EscalationReason, Observation, ObservationPath, ObserveRequest,
};
pub use receipt::{millis, Latency, Receipt, ReceiptChain, ReceiptError, ReceiptFacts, Spend};
pub use tools::{measure_default_tool_cost, measure_fast_path, tool_specs, ToolCost, ToolSpec};
pub use vision::{
    ground, Grounding, ScriptedVision, UnavailableVision, VisionAnswer, VisionError, VisionModel,
    VisionRequest,
};

use crate::a11y::AxNode;
use crate::layout::ElementRect;

/// A rectangle in CSS px, page coordinates (the same units as [`crate::render::Clip`]).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Region {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

impl Region {
    pub fn new(x: f64, y: f64, width: f64, height: f64) -> Self {
        Region {
            x,
            y,
            width,
            height,
        }
    }

    /// The rectangle of one laid-out element.
    pub fn from_rect(r: ElementRect) -> Self {
        Region {
            x: r.x as f64,
            y: r.y as f64,
            width: r.w as f64,
            height: r.h as f64,
        }
    }

    pub fn area(&self) -> f64 {
        (self.width.max(0.0)) * (self.height.max(0.0))
    }

    pub fn is_empty(&self) -> bool {
        self.area() <= 0.0
    }

    /// Do the two rectangles overlap at all (axis-aligned, any nonzero intersection)?
    pub fn intersects(&self, other: &Region) -> bool {
        self.x < other.x + other.width
            && other.x < self.x + self.width
            && self.y < other.y + other.height
            && other.y < self.y + self.height
    }

    pub fn contains_point(&self, x: f64, y: f64) -> bool {
        x >= self.x && x < self.x + self.width && y >= self.y && y < self.y + self.height
    }

    pub fn centre(&self) -> (f64, f64) {
        (self.x + self.width / 2.0, self.y + self.height / 2.0)
    }

    pub fn to_json(&self) -> serde_json::Value {
        serde_json::json!({
            "x": self.x, "y": self.y, "width": self.width, "height": self.height
        })
    }
}

/// The shared refusal vocabulary of both paths.
///
/// The fast path and the vision path return this same enum. The vision-specific variants
/// (`CaptureUnavailable`, `VisionUnavailable`, `VisionRefused`, `Ungrounded`) are the only ones
/// it adds; a case the fast path can already name (`NoTarget`, `NotFound`, `StaleRevision`,
/// `NotActionable`, `CaptureEmpty`) is reused verbatim, and each variant has one stable
/// machine-readable [`Refusal::code`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Refusal {
    /// The page has no document to read.
    NoDocument,
    /// The fast path found nothing actionable in the target region; escalate once.
    NoTarget,
    /// A named node id is not in the current tree.
    NotFound(String),
    /// The page changed between observation and act; re-observe before acting.
    StaleRevision { expected: u64, found: u64 },
    /// The node exists but has no painted box to act on.
    NotActionable(String),
    /// The region has no area, or the renderer produced nothing for it.
    CaptureEmpty,
    /// The region could not be captured (fonts unavailable, render limits, encode failure).
    CaptureUnavailable(String),
    /// No vision model is configured or reachable.
    VisionUnavailable(String),
    /// The model was reached and declined.
    VisionRefused(String),
    /// The model answered with neither a node id nor coordinates.
    Ungrounded,
}

impl Refusal {
    /// The stable code an agent branches on; the human detail is in [`Refusal::detail`].
    pub fn code(&self) -> &'static str {
        match self {
            Refusal::NoDocument => "no_document",
            Refusal::NoTarget => "no_target",
            Refusal::NotFound(_) => "not_found",
            Refusal::StaleRevision { .. } => "stale_revision",
            Refusal::NotActionable(_) => "not_actionable",
            Refusal::CaptureEmpty => "capture_empty",
            Refusal::CaptureUnavailable(_) => "capture_unavailable",
            Refusal::VisionUnavailable(_) => "vision_unavailable",
            Refusal::VisionRefused(_) => "vision_refused",
            Refusal::Ungrounded => "ungrounded",
        }
    }

    pub fn detail(&self) -> String {
        match self {
            Refusal::NoDocument => "no document".into(),
            Refusal::NoTarget => "no actionable node in the target region".into(),
            Refusal::NotFound(id) => format!("node {id} is not in the current tree"),
            Refusal::StaleRevision { expected, found } => {
                format!("tree changed: revision {expected} became {found}")
            }
            Refusal::NotActionable(id) => format!("node {id} has no box to act on"),
            Refusal::CaptureEmpty => "the capture region has no area".into(),
            Refusal::CaptureUnavailable(why) => format!("capture unavailable: {why}"),
            Refusal::VisionUnavailable(why) => format!("vision unavailable: {why}"),
            Refusal::VisionRefused(why) => format!("vision refused: {why}"),
            Refusal::Ungrounded => "the answer named neither a node id nor coordinates".into(),
        }
    }

    pub fn to_json(&self) -> serde_json::Value {
        serde_json::json!({ "code": self.code(), "detail": self.detail() })
    }
}

/// A tree revision: the identity of one accessibility tree, so an act can prove it was
/// re-identified against the same tree the observation saw. A changed DOM gives a different
/// revision (FNV-1a over ids, roles, names, ignored flags and child links).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Revision(pub u64);

impl Revision {
    pub fn of(tree: &[AxNode]) -> Self {
        let mut h: u64 = 0xcbf2_9ce4_8422_2325;
        let mut feed = |bytes: &[u8]| {
            for b in bytes {
                h ^= u64::from(*b);
                h = h.wrapping_mul(0x0000_0100_0000_01b3);
            }
            h ^= 0xff;
            h = h.wrapping_mul(0x0000_0100_0000_01b3);
        };
        for n in tree {
            feed(n.id.as_bytes());
            feed(n.role.as_bytes());
            feed(n.name.as_bytes());
            feed(if n.ignored { b"1" } else { b"0" });
            if let Some(v) = &n.value {
                feed(v.as_bytes());
            }
            for p in &n.properties {
                feed(p.name.as_bytes());
                feed(format!("{:?}", p.value).as_bytes());
            }
            for c in &n.children {
                feed(c.as_bytes());
            }
        }
        Revision(h)
    }
}
