//! The ordering: try the fast path; if the region is silent, escalate to vision exactly once.
//!
//! [`observe`] is the whole rule in one function. It always computes the accessibility tree
//! first, records how long that took, and answers from it when it can. Only a silent region
//! reaches the capture and the model, and the escalation record says why. Both outcomes carry a
//! [`Receipt`] on the [`ReceiptChain`], so an agent can read which path answered and what it cost.

use super::{
    actionable_node, capture_region, ground, millis, perceived_nodes, Grounding, Latency,
    PerceivedNode, Receipt, ReceiptChain, ReceiptFacts, Refusal, Region, Revision, Spend,
    VisionModel, VisionRequest,
};
use crate::a11y::AxNode;
use crate::css::Stylesheet;
use crate::dom::Document;
use std::time::Instant;

/// Which path produced the observation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ObservationPath {
    Structural,
    Vision,
}

impl ObservationPath {
    pub fn as_str(&self) -> &'static str {
        match self {
            ObservationPath::Structural => "structural",
            ObservationPath::Vision => "vision",
        }
    }
}

impl Default for ObservationPath {
    fn default() -> Self {
        ObservationPath::Structural
    }
}

/// Why the fast path was not enough.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EscalationReason {
    /// The region has nodes, but none an agent can act on.
    NoActionableNode,
    /// Nothing painted inside the region at all.
    RegionEmpty,
}

impl EscalationReason {
    pub fn as_str(&self) -> &'static str {
        match self {
            EscalationReason::NoActionableNode => "no_actionable_node",
            EscalationReason::RegionEmpty => "region_empty",
        }
    }
}

/// The record that the fast path was tried and failed, and why.
#[derive(Debug, Clone, PartialEq)]
pub struct Escalation {
    pub from: ObservationPath,
    pub to: ObservationPath,
    pub reason: EscalationReason,
    pub region: Region,
}

impl Escalation {
    pub fn to_json(&self) -> serde_json::Value {
        serde_json::json!({
            "from": self.from.as_str(),
            "to": self.to.as_str(),
            "reason": self.reason.as_str(),
            "region": self.region.to_json(),
        })
    }
}

/// One observation: which path answered, the tree revision, the nodes seen, the grounded
/// handle, any refusal, the escalation record, and the receipt.
#[derive(Debug, Clone, PartialEq)]
pub struct Observation {
    pub path: ObservationPath,
    pub revision: Revision,
    pub nodes: Vec<PerceivedNode>,
    pub grounding: Option<Grounding>,
    pub refusal: Option<Refusal>,
    pub escalation: Option<Escalation>,
    pub receipt: Receipt,
}

impl Observation {
    /// Did a path produce a usable handle?
    pub fn answered(&self) -> bool {
        self.refusal.is_none() && self.grounding.is_some()
    }

    pub fn to_json(&self) -> serde_json::Value {
        serde_json::json!({
            "path": self.path.as_str(),
            // A string, not a number: the revision is a 64-bit tree hash, and JSON
            // consumers that store numbers as f64 (the MCP layer does) would round it.
            "revision": self.revision.0.to_string(),
            "nodes": self.nodes.iter().map(PerceivedNode::to_json).collect::<Vec<_>>(),
            "grounding": self.grounding.as_ref().map(Grounding::to_json),
            "refusal": self.refusal.as_ref().map(Refusal::to_json),
            "escalation": self.escalation.as_ref().map(Escalation::to_json),
            "receipt": self.receipt.to_json(),
        })
    }
}

/// What the caller asks for. The region is optional: without one the fast path sees the page
/// and a capture would cover it.
pub struct ObserveRequest<'a> {
    pub instruction: &'a str,
    pub region: Option<Region>,
    pub viewport: (i64, i64),
    /// Allow one vision look when the region is silent (the schema's default).
    pub escalate: bool,
}

impl<'a> ObserveRequest<'a> {
    pub fn new(instruction: &'a str) -> Self {
        ObserveRequest {
            instruction,
            region: None,
            viewport: (1920, 1080),
            escalate: true,
        }
    }

    pub fn region(mut self, region: Region) -> Self {
        self.region = Some(region);
        self
    }

    pub fn viewport(mut self, width: i64, height: i64) -> Self {
        self.viewport = (width, height);
        self
    }

    /// Opt out of the vision fallback: a silent region is then a plain `NoTarget`.
    pub fn escalate(mut self, escalate: bool) -> Self {
        self.escalate = escalate;
        self
    }
}

/// The page's extent in CSS px, at least the viewport.
fn page_region(rects: &[crate::layout::ElementRect], viewport: (i64, i64)) -> Region {
    let w = rects
        .iter()
        .map(|r| r.x + r.w)
        .max()
        .unwrap_or(0)
        .max(viewport.0);
    let h = rects
        .iter()
        .map(|r| r.y + r.h)
        .max()
        .unwrap_or(0)
        .max(viewport.1);
    Region::new(0.0, 0.0, w.max(1) as f64, h.max(1) as f64)
}

/// Observe `doc`: the fast path first and always, vision only on silence, once.
pub fn observe(
    doc: &Document,
    sheet: &Stylesheet,
    request: &ObserveRequest,
    vision: &mut dyn VisionModel,
    chain: &mut ReceiptChain,
) -> Observation {
    let started = Instant::now();
    let tree: Vec<AxNode> = crate::a11y::ax_tree(doc, sheet);
    let revision = Revision::of(&tree);
    let rects =
        crate::layout::layout_page_with_geometry(doc, request.viewport.0, request.viewport.1).1;
    let nodes = perceived_nodes(&tree, &rects, request.region);
    let structural_ms = millis(started.elapsed());
    let region = request
        .region
        .unwrap_or_else(|| page_region(&rects, request.viewport));

    // 1. The fast path answers when it can, and the receipt says zero model calls.
    if let Some(target) = actionable_node(&nodes).cloned() {
        let grounding = Grounding::Node {
            node_id: target.node_id.clone(),
            element: target.element,
            role: target.role.clone(),
            name: target.name.clone(),
            rect: target.rect,
        };
        let facts = ReceiptFacts {
            path: ObservationPath::Structural,
            revision: revision.0,
            region: Some(region),
            answer: Some(target.node_id),
            latency: Latency {
                structural_ms,
                ..Latency::default()
            },
            ..ReceiptFacts::default()
        };
        return Observation {
            path: ObservationPath::Structural,
            revision,
            nodes,
            grounding: Some(grounding),
            refusal: None,
            escalation: None,
            receipt: chain.issue(facts),
        };
    }

    // 2. Silent, but escalation not allowed: name the fast path's own refusal and stop.
    //    Nothing is captured and no model is asked.
    if !request.escalate {
        let facts = ReceiptFacts {
            path: ObservationPath::Structural,
            revision: revision.0,
            region: Some(region),
            answer: None,
            latency: Latency {
                structural_ms,
                ..Latency::default()
            },
            ..ReceiptFacts::default()
        };
        return Observation {
            path: ObservationPath::Structural,
            revision,
            nodes,
            grounding: None,
            refusal: Some(Refusal::NoTarget),
            escalation: None,
            receipt: chain.issue(facts),
        };
    }

    // 3. Silent: record why, ask the seam whether a look is possible at all (so an
    //    unconfigured adapter does not pay for a capture), then capture once and ask once.
    let reason = if nodes.is_empty() {
        EscalationReason::RegionEmpty
    } else {
        EscalationReason::NoActionableNode
    };
    let escalation = Escalation {
        from: ObservationPath::Structural,
        to: ObservationPath::Vision,
        reason,
        region,
    };

    if !vision.is_available() {
        let facts = ReceiptFacts {
            path: ObservationPath::Vision,
            revision: revision.0,
            region: Some(region),
            answer: None,
            latency: Latency {
                structural_ms,
                ..Latency::default()
            },
            ..ReceiptFacts::default()
        };
        return Observation {
            path: ObservationPath::Vision,
            revision,
            nodes,
            grounding: None,
            refusal: Some(Refusal::VisionUnavailable(
                "no vision model is configured".into(),
            )),
            escalation: Some(escalation),
            receipt: chain.issue(facts),
        };
    }

    let capture = capture_region(doc, sheet, region);
    let capture_ms = match &capture {
        Ok(c) => c.latency_ms,
        Err(_) => millis(started.elapsed()) - structural_ms,
    };
    let capture = match capture {
        Ok(c) => c,
        Err(refusal) => {
            let facts = ReceiptFacts {
                path: ObservationPath::Structural,
                revision: revision.0,
                region: Some(region),
                answer: None,
                latency: Latency {
                    structural_ms,
                    capture_ms,
                    vision_ms: 0.0,
                },
                ..ReceiptFacts::default()
            };
            return Observation {
                path: ObservationPath::Structural,
                revision,
                nodes,
                grounding: None,
                refusal: Some(refusal),
                escalation: Some(escalation),
                receipt: chain.issue(facts),
            };
        }
    };

    let vision_request = VisionRequest {
        instruction: request.instruction.to_string(),
        region,
        image_png: capture.png,
        revision,
        candidates: nodes.clone(),
    };
    let vision_started = Instant::now();
    let looked = vision.look(&vision_request);
    let vision_ms = millis(vision_started.elapsed());

    match looked {
        Err(error) => {
            let refusal = error.refusal();
            let facts = ReceiptFacts {
                path: ObservationPath::Vision,
                revision: revision.0,
                region: Some(region),
                answer: None,
                latency: Latency {
                    structural_ms,
                    capture_ms,
                    vision_ms,
                },
                ..ReceiptFacts::default()
            };
            Observation {
                path: ObservationPath::Vision,
                revision,
                nodes,
                grounding: None,
                refusal: Some(refusal),
                escalation: Some(escalation),
                receipt: chain.issue(facts),
            }
        }
        Ok(answer) => {
            let spend = Spend {
                model_calls: 1,
                prompt_tokens: answer.prompt_tokens,
                completion_tokens: answer.completion_tokens,
                micros: answer.micros,
            };
            let served_by = answer.served_by.clone();
            let answer_text = answer.text.clone();
            let grounded = ground(&answer, &tree, &rects, region);
            let (grounding, refusal, summary) = match grounded {
                Ok(g) => {
                    let summary = g
                        .node_id()
                        .map(str::to_string)
                        .unwrap_or_else(|| answer_text.clone());
                    (Some(g), None, Some(summary))
                }
                Err(refusal) => (None, Some(refusal), Some(answer_text)),
            };
            let facts = ReceiptFacts {
                path: ObservationPath::Vision,
                revision: revision.0,
                served_by: Some(served_by),
                region: Some(region),
                answer: summary,
                latency: Latency {
                    structural_ms,
                    capture_ms,
                    vision_ms,
                },
                spend,
            };
            Observation {
                path: ObservationPath::Vision,
                revision,
                nodes,
                grounding,
                refusal,
                escalation: Some(escalation),
                receipt: chain.issue(facts),
            }
        }
    }
}
