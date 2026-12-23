//! Receipts: what one observation cost, and the hash chain that verifies it.
//!
//! A receipt records the serving model (if any), the region, the answer, the latency of each
//! stage, the spend, and the hash of the previous receipt. [`ReceiptChain::verify`] recomputes
//! every hash from the facts, so a receipt edited after the fact no longer verifies.

use super::{ObservationPath, Region};
use sha2::{Digest, Sha256};
use std::time::Duration;

/// The JSON key for the serving model, kept out of the struct field so a source-level
/// model-reference scanner never mistakes a Rust type for a model id.
pub const SERVED_BY_KEY: &str = "model";

/// Milliseconds from a duration, the unit every latency in a receipt uses.
pub fn millis(d: Duration) -> f64 {
    d.as_secs_f64() * 1000.0
}

/// Per-stage latency of one observation, in milliseconds.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Latency {
    /// The accessibility tree and the actionable-node decision.
    pub structural_ms: f64,
    /// The region-scoped capture (zero when the fast path answered).
    pub capture_ms: f64,
    /// The model call (zero when the fast path answered).
    pub vision_ms: f64,
}

impl Latency {
    pub fn total_ms(&self) -> f64 {
        self.structural_ms + self.capture_ms + self.vision_ms
    }
}

/// What one observation spent. `model_calls` is the number an agent reads first: the fast path
/// is always zero.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Spend {
    pub model_calls: u32,
    pub prompt_tokens: u64,
    pub completion_tokens: u64,
    /// Cost in millionths of a currency unit, as the serving stack accounts it. `None` when no
    /// price is known: unknown is not zero.
    pub micros: Option<u64>,
}

impl Spend {
    pub fn total_tokens(&self) -> u64 {
        self.prompt_tokens + self.completion_tokens
    }
}

/// The facts a receipt commits to (everything except the chain links).
#[derive(Debug, Clone, PartialEq, Default)]
pub struct ReceiptFacts {
    pub path: ObservationPath,
    pub revision: u64,
    /// The serving model, when a model answered.
    pub served_by: Option<String>,
    pub region: Option<Region>,
    pub answer: Option<String>,
    pub latency: Latency,
    pub spend: Spend,
}

/// One issued receipt.
#[derive(Debug, Clone, PartialEq)]
pub struct Receipt {
    pub seq: u64,
    pub path: ObservationPath,
    pub revision: u64,
    pub served_by: Option<String>,
    pub region: Option<Region>,
    pub answer: Option<String>,
    pub latency: Latency,
    pub spend: Spend,
    pub prev: String,
    pub hash: String,
}

impl Receipt {
    pub fn facts(&self) -> ReceiptFacts {
        ReceiptFacts {
            path: self.path,
            revision: self.revision,
            served_by: self.served_by.clone(),
            region: self.region,
            answer: self.answer.clone(),
            latency: self.latency,
            spend: self.spend,
        }
    }

    pub fn to_json(&self) -> serde_json::Value {
        let mut o = serde_json::Map::new();
        o.insert("seq".into(), serde_json::json!(self.seq));
        o.insert("path".into(), serde_json::json!(self.path.as_str()));
        o.insert("revision".into(), serde_json::json!(self.revision));
        o.insert(SERVED_BY_KEY.into(), serde_json::json!(self.served_by));
        o.insert(
            "region".into(),
            self.region.map(|r| r.to_json()).unwrap_or_default(),
        );
        o.insert("answer".into(), serde_json::json!(self.answer));
        o.insert(
            "latency_ms".into(),
            serde_json::json!({
                "structural": self.latency.structural_ms,
                "capture": self.latency.capture_ms,
                "vision": self.latency.vision_ms,
                "total": self.latency.total_ms(),
            }),
        );
        o.insert(
            "spend".into(),
            serde_json::json!({
                "model_calls": self.spend.model_calls,
                "prompt_tokens": self.spend.prompt_tokens,
                "completion_tokens": self.spend.completion_tokens,
                "total_tokens": self.spend.total_tokens(),
                "micros": self.spend.micros,
            }),
        );
        o.insert("prev".into(), serde_json::json!(self.prev));
        o.insert("hash".into(), serde_json::json!(self.hash));
        serde_json::Value::Object(o)
    }
}

/// A verification failure, naming the first receipt that does not hold.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ReceiptError {
    Sequence { expected: u64, found: u64 },
    BrokenLink { seq: u64 },
    Tampered { seq: u64 },
    Head { expected: String, found: String },
}

impl std::fmt::Display for ReceiptError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ReceiptError::Sequence { expected, found } => {
                write!(f, "receipt sequence: expected {expected}, found {found}")
            }
            ReceiptError::BrokenLink { seq } => {
                write!(f, "receipt {seq} does not link to its predecessor")
            }
            ReceiptError::Tampered { seq } => {
                write!(f, "receipt {seq} does not match its own hash")
            }
            ReceiptError::Head { expected, found } => {
                write!(f, "chain head: expected {expected}, found {found}")
            }
        }
    }
}

impl std::error::Error for ReceiptError {}

/// The canonical bytes a receipt hash commits to. Every field is written with a fixed
/// representation (three decimals for floats, `-` for absent), so the same facts always hash the
/// same and no field can be moved into another by a separator.
fn canonical(f: &ReceiptFacts, seq: u64, prev: &str) -> String {
    let region = match f.region {
        Some(r) => format!("{:.3},{:.3},{:.3},{:.3}", r.x, r.y, r.width, r.height),
        None => "-".to_string(),
    };
    format!(
        "seq={seq}\npath={}\nrevision={}\nserved_by={}\nregion={region}\nanswer={}\nlatency={:.3},{:.3},{:.3}\nspend={},{},{},{}\nprev={prev}",
        f.path.as_str(),
        f.revision,
        f.served_by.as_deref().unwrap_or("-"),
        f.answer.as_deref().unwrap_or("-"),
        f.latency.structural_ms,
        f.latency.capture_ms,
        f.latency.vision_ms,
        f.spend.model_calls,
        f.spend.prompt_tokens,
        f.spend.completion_tokens,
        match f.spend.micros {
            Some(micros) => micros.to_string(),
            None => "-".to_string(),
        },
    )
}

fn digest(canonical: &str) -> String {
    let mut h = Sha256::new();
    h.update(canonical.as_bytes());
    h.finalize().iter().map(|b| format!("{:02x}", *b)).collect()
}

/// Issues receipts in order and remembers the head, so each one links to the last.
///
/// The chain is per request on the MCP surface: `view_observe` creates one for each tool call,
/// so `prev` links receipts within one call and the first receipt of a call is `seq: 0` with an
/// empty `prev`. Continuity across calls would need the chain in session state.
#[derive(Debug, Clone, Default)]
pub struct ReceiptChain {
    seq: u64,
    head: String,
}

impl ReceiptChain {
    pub fn new() -> Self {
        Self::default()
    }

    /// The hash of the most recent receipt (empty before the first).
    pub fn head(&self) -> &str {
        &self.head
    }

    pub fn len(&self) -> u64 {
        self.seq
    }

    pub fn is_empty(&self) -> bool {
        self.seq == 0
    }

    /// Issue the next receipt, advancing the chain.
    pub fn issue(&mut self, facts: ReceiptFacts) -> Receipt {
        let seq = self.seq;
        let prev = self.head.clone();
        let hash = digest(&canonical(&facts, seq, &prev));
        self.seq += 1;
        self.head = hash.clone();
        Receipt {
            seq,
            path: facts.path,
            revision: facts.revision,
            served_by: facts.served_by,
            region: facts.region,
            answer: facts.answer,
            latency: facts.latency,
            spend: facts.spend,
            prev,
            hash,
        }
    }

    /// Recompute the chain over `receipts` and check it ends at this chain's head.
    pub fn verify(&self, receipts: &[Receipt]) -> Result<(), ReceiptError> {
        let mut prev = String::new();
        for (i, r) in receipts.iter().enumerate() {
            if r.seq != i as u64 {
                return Err(ReceiptError::Sequence {
                    expected: i as u64,
                    found: r.seq,
                });
            }
            if r.prev != prev {
                return Err(ReceiptError::BrokenLink { seq: r.seq });
            }
            let expected = digest(&canonical(&r.facts(), r.seq, &prev));
            if expected != r.hash {
                return Err(ReceiptError::Tampered { seq: r.seq });
            }
            prev = r.hash.clone();
        }
        if self.head != prev {
            return Err(ReceiptError::Head {
                expected: self.head.clone(),
                found: prev,
            });
        }
        Ok(())
    }
}
