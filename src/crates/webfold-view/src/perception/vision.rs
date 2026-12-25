//! The vision channel: a region capture and one question, answered in the fast path's terms.
//!
//! The call is behind [`VisionModel`]. That is the seam, not a shortcut: this lane can reach no
//! serving endpoint, so [`UnavailableVision`] is the default and refuses in the shared
//! vocabulary, while the tests drive a deterministic [`ScriptedVision`]. A real adapter (our
//! engine, our router, our device chain) implements the same trait; nothing here bundles a side
//! engine.

use super::{PerceivedNode, Refusal, Region, Revision};
use crate::a11y::AxNode;
use crate::layout::ElementRect;

/// Everything one look needs: the instruction, the region, the captured frame, the tree
/// revision, and the fast path's candidate handles so the answer can name one of them.
#[derive(Debug, Clone, PartialEq)]
pub struct VisionRequest {
    pub instruction: String,
    pub region: Region,
    /// PNG bytes of the region, from the existing render path.
    pub image_png: Vec<u8>,
    pub revision: Revision,
    pub candidates: Vec<PerceivedNode>,
}

/// What the model saw and what it means, in our vocabulary.
#[derive(Debug, Clone, PartialEq)]
pub struct VisionAnswer {
    /// The node id to act on, when the region contains a tree node.
    pub node_id: Option<String>,
    /// Page coordinates, only when the tree knows nothing.
    pub coordinates: Option<(f64, f64)>,
    /// What the model can read in the region.
    pub text: String,
    /// The serving model that answered (recorded on the receipt).
    pub served_by: String,
    pub prompt_tokens: u64,
    pub completion_tokens: u64,
    /// Cost in millionths of a currency unit, when a price is known. `None` is unknown cost,
    /// never zero: a receipt must not claim a free call it did not price.
    pub micros: Option<u64>,
}

/// A failed look, mapped into the one refusal vocabulary.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum VisionError {
    /// No model is configured or reachable.
    Unavailable(String),
    /// The model was reached and declined.
    Refused(String),
    /// The call itself failed (transport, decode).
    Failed(String),
}

impl VisionError {
    pub fn refusal(&self) -> Refusal {
        match self {
            VisionError::Unavailable(why) => Refusal::VisionUnavailable(why.clone()),
            VisionError::Refused(why) => Refusal::VisionRefused(why.clone()),
            VisionError::Failed(why) => {
                Refusal::VisionUnavailable(format!("vision call failed: {why}"))
            }
        }
    }
}

/// The seam. One synchronous look; an adapter owns its own transport.
pub trait VisionModel {
    fn look(&mut self, request: &VisionRequest) -> Result<VisionAnswer, VisionError>;

    /// Can a look be attempted at all? Checked before a region is captured, so an
    /// unconfigured adapter refuses without paying for a render. The default is yes.
    fn is_available(&self) -> bool {
        true
    }
}

/// The default when no serving path is configured: refuse, do not pretend.
#[derive(Debug, Default, Clone, Copy)]
pub struct UnavailableVision;

impl VisionModel for UnavailableVision {
    fn look(&mut self, _request: &VisionRequest) -> Result<VisionAnswer, VisionError> {
        Err(VisionError::Unavailable(
            "no vision model is configured for this build".into(),
        ))
    }

    fn is_available(&self) -> bool {
        false
    }
}

/// A deterministic test double: answers in the order given and counts the calls. Never used in
/// production; it exists so the fast-path/escalation ordering is provable without a model.
#[derive(Debug, Default, Clone)]
pub struct ScriptedVision {
    answers: std::collections::VecDeque<Result<VisionAnswer, VisionError>>,
    calls: usize,
}

impl ScriptedVision {
    pub fn new(answers: Vec<Result<VisionAnswer, VisionError>>) -> Self {
        ScriptedVision {
            answers: answers.into(),
            calls: 0,
        }
    }

    /// How many times [`VisionModel::look`] was called.
    pub fn calls(&self) -> usize {
        self.calls
    }
}

impl VisionModel for ScriptedVision {
    fn look(&mut self, _request: &VisionRequest) -> Result<VisionAnswer, VisionError> {
        self.calls += 1;
        self.answers.pop_front().unwrap_or_else(|| {
            Err(VisionError::Unavailable(
                "scripted vision has no answer left".into(),
            ))
        })
    }
}

/// A handle the act can use: the node id the fast path already acts on, or coordinates when the
/// tree knows nothing.
#[derive(Debug, Clone, PartialEq)]
pub enum Grounding {
    Node {
        node_id: String,
        element: Option<usize>,
        role: String,
        name: String,
        rect: Option<Region>,
    },
    Point {
        x: f64,
        y: f64,
        region: Region,
        /// The node under the point, when one is there.
        hit: Option<String>,
    },
}

impl Grounding {
    pub fn node_id(&self) -> Option<&str> {
        match self {
            Grounding::Node { node_id, .. } => Some(node_id),
            Grounding::Point { hit, .. } => hit.as_deref(),
        }
    }

    pub fn to_json(&self) -> serde_json::Value {
        match self {
            Grounding::Node {
                node_id,
                element,
                role,
                name,
                rect,
            } => serde_json::json!({
                "kind": "node",
                "node_id": node_id,
                "element": element,
                "role": role,
                "name": name,
                "rect": rect.map(|r| r.to_json()),
            }),
            Grounding::Point { x, y, region, hit } => serde_json::json!({
                "kind": "point",
                "x": x,
                "y": y,
                "region": region.to_json(),
                "hit": hit,
            }),
        }
    }
}

fn node_rect(node: &AxNode, rects: &[ElementRect]) -> Option<Region> {
    node.el_idx
        .and_then(|i| rects.iter().find(|r| r.el_idx == i))
        .map(|r| Region::from_rect(*r))
}

/// The topmost laid-out element under a page point (smallest box, later element on ties).
fn hit(rects: &[ElementRect], x: f64, y: f64) -> Option<usize> {
    rects
        .iter()
        .filter(|r| r.w > 0 && r.h > 0)
        .filter(|r| {
            x >= r.x as f64 && x < (r.x + r.w) as f64 && y >= r.y as f64 && y < (r.y + r.h) as f64
        })
        .min_by_key(|r| (r.w * r.h, std::cmp::Reverse(r.el_idx)))
        .map(|r| r.el_idx)
}

/// Turn an answer into a handle, enforcing the two rules of the contract:
///
/// - a named node id must exist in the *current* tree and not be ignored, or the answer is
///   refused with [`Refusal::NotFound`] (the same code an act returns for the same id);
/// - coordinates are used only when no node id was named, so a tree-known element is never acted
///   on by pixels.
pub fn ground(
    answer: &VisionAnswer,
    tree: &[AxNode],
    rects: &[ElementRect],
    region: Region,
) -> Result<Grounding, Refusal> {
    if let Some(id) = &answer.node_id {
        let node = tree
            .iter()
            .find(|n| n.id.as_str() == id.as_str() && !n.ignored)
            .ok_or_else(|| Refusal::NotFound(id.clone()))?;
        return Ok(Grounding::Node {
            node_id: node.id.clone(),
            element: node.el_idx,
            role: node.role.clone(),
            name: node.name.clone(),
            rect: node_rect(node, rects),
        });
    }
    if let Some((x, y)) = answer.coordinates {
        let hit = hit(rects, x, y).map(|el| format!("ax:{el}"));
        return Ok(Grounding::Point { x, y, region, hit });
    }
    Err(Refusal::Ungrounded)
}
