//! The agent-facing tool surface, with its measured cost in each description.
//!
//! An agent choosing between the fast path and the vision path should be able to read the price
//! before it chooses. [`ToolCost`] is the measured cost of one observation (see
//! [`measure_fast_path`]), and [`tool_specs`] renders it into the descriptions of the two tools:
//! `view_observe` (fast path first, vision only on silence) and `view_act` (re-identify a node id
//! live). The numbers are measured, not asserted: the caller passes what it timed, and the test
//! suite builds a description from a real run.

use super::{millis, Receipt};
use crate::css::Stylesheet;
use crate::dom::Document;

/// The measured cost of one observation, in the unit an agent reads.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct ToolCost {
    /// The fast path: accessibility tree plus the actionable-node decision.
    pub structural_ms: f64,
    /// The vision path, when it has been measured.
    pub vision_ms: Option<f64>,
    /// Model calls the vision path makes (one, or zero if never configured).
    pub vision_model_calls: u32,
}

impl ToolCost {
    pub fn fast_path_only(structural_ms: f64) -> Self {
        ToolCost {
            structural_ms,
            vision_ms: None,
            vision_model_calls: 0,
        }
    }

    pub fn with_vision(mut self, vision_ms: f64) -> Self {
        self.vision_ms = Some(vision_ms);
        self.vision_model_calls = 1;
        self
    }

    /// Read the cost of an observation from its receipt: the fast path is always timed; the
    /// vision stage only exists when a model was called.
    pub fn from_receipt(receipt: &Receipt) -> Self {
        let vision_ms = (receipt.spend.model_calls > 0).then_some(receipt.latency.vision_ms);
        ToolCost {
            structural_ms: receipt.latency.structural_ms,
            vision_ms,
            vision_model_calls: receipt.spend.model_calls,
        }
    }
}

/// One tool definition: its name, its description (with the measured cost), and its JSON schema.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ToolSpec {
    pub name: &'static str,
    pub description: String,
    pub input_schema: &'static str,
}

const OBSERVE_SCHEMA: &str = r#"{"type":"object","properties":{"url":{"type":"string","description":"The page to observe"},"reload":{"type":"boolean","description":"Discard the connection page and navigate again"},"audit":{"type":"boolean","description":"Run accessibility rules on this same DOM"},"instruction":{"type":"string","description":"What the agent is trying to do, in its own words"},"region":{"type":"object","description":"Limit the observation and the capture to this CSS-px rectangle","properties":{"x":{"type":"number"},"y":{"type":"number"},"width":{"type":"number"},"height":{"type":"number"}},"required":["x","y","width","height"]},"escalate":{"type":"boolean","description":"Allow one vision look when the region has no actionable node (default true)"}},"required":["url"]}"#;

const ACT_SCHEMA: &str = r#"{"type":"object","properties":{"url":{"type":"string","description":"The page the node id came from"},"action":{"enum":["resolve","click"],"default":"resolve","description":"Click dispatches input to the observed page after revision validation"},"node_id":{"type":"string","description":"The node id an observation returned"},"x":{"type":"number","description":"Page x of a point grounding, when the observation named no node"},"y":{"type":"number","description":"Page y of a point grounding, when the observation named no node"},"revision":{"type":"string","description":"The observation's revision, verbatim; the act refuses if the tree changed"}},"required":["url","revision"]}"#;

/// The two ported tools, with the measured cost in their descriptions.
pub fn tool_specs(cost: ToolCost) -> Vec<ToolSpec> {
    vec![observe_tool(cost), act_tool(cost)]
}

pub fn observe_tool(cost: ToolCost) -> ToolSpec {
    let vision = match cost.vision_ms {
        Some(ms) => format!(
            "one vision look (~{ms:.1} ms measured, {} model call)",
            cost.vision_model_calls
        ),
        None => format!(
            "one vision look ({} model call, latency recorded in the receipt)",
            cost.vision_model_calls
        ),
    };
    ToolSpec {
        name: "view_observe",
        description: format!(
            "Observe a page for an agent. The fast path answers first and always: the accessibility tree is deterministic and costs 0 model calls (~{:.1} ms measured). Only when the target region has no actionable node does it escalate once to vision: {vision}. The observation records which path answered, the node id to act on, and a receipt with latency, spend and the chain hash.",
            cost.structural_ms
        ),
        input_schema: OBSERVE_SCHEMA,
    }
}

pub fn act_tool(cost: ToolCost) -> ToolSpec {
    ToolSpec {
        name: "view_act",
        description: format!(
            "Re-identify an observed node id against the live tree and return the handle to act on (~{:.1} ms measured, 0 model calls). Refuses with stale_revision if the page changed, not_found if the id is gone, and not_actionable if it has no box; coordinates come back only for a point the tree could not resolve.",
            cost.structural_ms
        ),
        input_schema: ACT_SCHEMA,
    }
}

/// Time one real fast-path observation on `doc` and return it as a [`ToolCost`]. This is what
/// makes the number in a tool description measured rather than asserted.
pub fn measure_fast_path(doc: &Document, sheet: &Stylesheet) -> ToolCost {
    let started = std::time::Instant::now();
    let tree = crate::a11y::ax_tree(doc, sheet);
    std::hint::black_box(&tree);
    ToolCost::fast_path_only(millis(started.elapsed()))
}

/// The measured cost used for the live MCP tool list: one fast-path pass over a fixed tiny
/// page, timed now. Cheap enough to run when tools are listed, and real rather than a constant
/// that goes stale.
pub fn measure_default_tool_cost() -> ToolCost {
    let doc = crate::headless::build_dom_tree(
        "<html><body><button>Save</button></body></html>",
        "http://t/",
    );
    let sheet = crate::css::collect_stylesheet(&doc);
    measure_fast_path(&doc, &sheet)
}
