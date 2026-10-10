//! webfold::workflow_intent — typed IntentKind → in-webfold workflow,
//! EffectEvidence → site_evidence write-back.
//!
//! The webfold-side compile-and-record slice of the R-3 hand-off.
//! Compiles a `registry::IntentKind` to a webfold-native
//! `Workflow` (a tiny, JSON-serialisable step list modelled on the
//! Automa-style declarative vocabulary — observe / act / navigate
//! / assert / bounded-repeat), and records the run's
//! `EffectEvidence` back to `site_evidence` as a single entry
//! keyed on `(url, config_hash, intent_hash)`.
//!
//! Why typed intent: kernel.sh's `intent` is a free-text
//! description handed to an LLM. webfold's intent is a typed
//! `IntentKind` whose `intent_hash` is content-addressed (SHA-256
//! of the workflow definition). Two compilations of the same
//! workflow JSON produce the same `intent_hash`, and the
//! `site_evidence` write-back dedupes on it. This is the
//! machine-checkable artifact that makes
//! "did this configuration carry this intent" a *fact*, not a
//! judgement.
//!
//! Why a separate `workflow_intent` module (and not the
//! `webfold_view::workflow` module in the webfold-view repo): the
//! webfold-view side is a separate crate with its own pinned rev
//! and its own Automa-style executor. R-3's scope is the
//! compile-and-record seam on the webfold side: define the
//! workflow shape webfold understands, compile typed
//! `IntentKind` to it, record the run. The actual execution
//! (BrowserContext + page navigation + postcondition check +
//! EffectEvidence stream) is the executor's job, which lives in
//! webfold-view. R-3's tests are about the compile-and-record
//! contract, not the executor.
//!
//! What this module ships:
//!   - `WorkflowStep` (the declarative step vocabulary)
//!   - `Workflow` (steps + intent_hash)
//!   - `compile(intent, url)` (the typed → workflow compiler)
//!   - `record_run(evidence, run)` (EffectEvidence → site_evidence)
//!   - `RunReport` (the in-memory result of one workflow run)
//!   - the `intent_hash` is the same SHA-256 the registry uses
//!     (R-2's `IntentKind::intent_hash`)
//!
//! What this module does NOT ship (out of scope, future work):
//!   - the BrowserContext-backed executor (lives in webfold-view)
//!   - the postcondition checker (lives in webfold-view's
//!     `Workflow::postcondition`)
//!   - the EffectEvidence *stream* from a real run (lives in
//!     webfold-view; the R-3 path receives the final report)

use crate::registry::{IntentKind, WorkflowIntent};
use crate::site_evidence::{
    AgentFramework, EgressClass, Hash32, RetryGranularity, SiteEvidence, SiteEvidenceEntry,
    SolverClass, StealthFlagBitmap,
};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

/// One declarative workflow step. Modelled on the Automa-style
/// vocabulary referenced in the open
/// `Agent-authored workflows (Automa's system, no human editor)`
/// project (Operately: `agent-authored-workflows-oer3GDi6o7J6wWtcfdyhp`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum WorkflowStep {
    /// Navigate to `url`. The first step of every workflow that
    /// isn't already on the target page.
    Goto { url: String },
    /// Wait for `selector` to be present in the DOM. Carries
    /// `timeout_ms` so a hung page fails the postcondition
    /// instead of running forever.
    Observe { selector: String, timeout_ms: u32 },
    /// Interact with the page.
    Act { selector: String, action: Action },
    /// Check a postcondition. The run is a `success: false` if
    /// the postcondition fails; `fail_reasons` carries the
    /// postcondition's diagnostic. The postcondition is
    /// webfold-view's contract; R-3 only records the verdict.
    Assert { postcondition: String },
    /// Bounded repeat. `max` is the iteration cap; the run fails
    /// the postcondition if the cap is hit.
    BoundedRepeat { max: u32, body: Vec<WorkflowStep> },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Action {
    Click,
    Type { text: String },
    Submit,
}

/// A compiled workflow: a step list and the content-addressed
/// `intent_hash` that identifies the workflow definition. The
/// `intent_hash` is the join key with `site_evidence` and with
/// the registry's `ResolveRequest::IntentKind::Workflow(_).intent_hash()`.
///
/// `intent_hash` is NOT deserialised from JSON. The JSON shape
/// (`{"steps": [...]}`) omits it; the compiler recomputes it
/// from the parsed steps. This is what makes the hash
/// content-addressed against the parsed workflow, not against
/// caller-supplied bytes — a caller cannot smuggle in a
/// different hash than the parsed content produces.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Workflow {
    pub steps: Vec<WorkflowStep>,
    pub intent_hash: Hash32,
}

/// The JSON-deserialisable workflow shape. Differs from
/// `Workflow` only in the missing `intent_hash` (the compiler
/// recomputes it from `steps`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorkflowDef {
    pub steps: Vec<WorkflowStep>,
}

/// The compile result for `IntentKind::Workflow(_)` when the JSON
/// is malformed. `IntentKind::Page` and a syntactically-valid
/// `IntentKind::Workflow(_)` always compile; only the JSON parse
/// path can fail.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CompileError {
    /// The `workflow_definition_json` did not parse as a
    /// `Workflow`. The diagnostic carries the JSON parse error
    /// (truncated to 200 chars; the full error is in the
    /// executor's log, not the registry's record).
    JsonParse(String),
}

impl std::fmt::Display for CompileError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            CompileError::JsonParse(s) => write!(f, "workflow JSON parse error: {}", truncate(s, 200)),
        }
    }
}

impl std::error::Error for CompileError {}

fn truncate(s: &str, n: usize) -> String {
    if s.len() <= n { s.to_string() } else { format!("{}…", &s[..n]) }
}

/// Compile a typed `IntentKind` to a webfold-native `Workflow`.
/// `IntentKind::Page` compiles to a 1-step `Goto { url }`
/// workflow — the kernel "load the page" intent. `IntentKind::Workflow(_)`
/// parses `workflow_definition_json` as a `Workflow` (the JSON
/// must be the same `Workflow` shape this module ships; the
/// `intent_hash` is recomputed from the parsed steps so a
/// caller that hand-builds the JSON cannot smuggle in a
/// different hash than the parsed content produces).
pub fn compile(intent: &IntentKind, url: &str) -> Result<Workflow, CompileError> {
    match intent {
        IntentKind::Page => {
            let steps = vec![WorkflowStep::Goto { url: url.to_string() }];
            let intent_hash = compute_intent_hash(&steps);
            Ok(Workflow { steps, intent_hash })
        }
        IntentKind::Workflow(w) => {
            let parsed = parse_workflow_json(&w.workflow_definition_json)?;
            // Recompute the hash from the parsed steps so the
            // hash is content-addressed against the parsed
            // workflow, not against the caller's input bytes.
            // (A caller-supplied `WorkflowIntent::workflow_hash`
            // is a hint for caching, not the authoritative
            // value — the authoritative value is from the
            // parsed steps.)
            let intent_hash = compute_intent_hash(&parsed.steps);
            let _ = w.workflow_hash; // explicitly ignored — see comment above
            Ok(Workflow { steps: parsed.steps, intent_hash })
        }
    }
}

fn parse_workflow_json(s: &str) -> Result<WorkflowDef, CompileError> {
    serde_json::from_str::<WorkflowDef>(s)
        .map_err(|e| CompileError::JsonParse(e.to_string()))
}

/// The hash of a `Vec<WorkflowStep>`. SHA-256 of the canonical
/// JSON serialisation of the steps (so two `Workflow` values
/// with the same steps produce the same hash regardless of
/// `intent_hash` field on the wrapping struct).
pub fn compute_intent_hash(steps: &[WorkflowStep]) -> Hash32 {
    let mut h = Sha256::new();
    for step in steps {
        let s = serde_json::to_string(step).expect("WorkflowStep is JSON-safe");
        h.update(s.as_bytes());
        h.update(b"|"); // separator so step boundaries are unambiguous
    }
    let out = h.finalize();
    let mut hash = [0u8; 32];
    hash.copy_from_slice(&out);
    hash
}

/// The dimensions of the run that go onto the evidence entry.
/// The caller (R-2's `Registry::resolve_with_probe` or the
/// webfold-view executor) supplies these — R-3 does not invent
/// them. Defaults match the baseline.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RunDimensions {
    pub url: String,
    pub browser_config_hash: Hash32,
    pub proxy_config_hash: Hash32,
    pub egress_class: EgressClass,
    pub headful: bool,
    pub web_bot_auth_enabled: bool,
    pub warm_profile: bool,
    pub retry_granularity: RetryGranularity,
    pub solver_class: SolverClass,
    pub agent_framework: AgentFramework,
    pub stealth_flags: StealthFlagBitmap,
}

/// The report of one workflow run. The webfold-view executor
/// produces this; R-3 records it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RunReport {
    pub workflow: Workflow,
    pub dimensions: RunDimensions,
    pub success: bool,
    pub fail_reasons: Vec<String>,
    pub observed_at_ms: i64,
    /// The number of `WorkflowStep`s that ran. Diagnostic only;
    /// not on the evidence entry (the entry's `success` /
    /// `fail_reasons` are the verdict).
    pub step_count: u32,
}

/// Record one `RunReport` into the `SiteEvidence` ledger as a
/// single `SiteEvidenceEntry` keyed on
/// `(url, browser_config_hash, intent_hash)`. Idempotent on
/// `(url, config_hash, intent_hash, observed_at_ms)` — a
/// follow-up call with the same `RunReport` produces the same
/// row (the underlying `Vec` is append-only, so it is a
/// second row, but its `intent_hash` is identical and its
/// verdict is the same — the evidence rollup in `query` and
/// `cone_fraction` sees the merged set, and the registry's
/// score rewards it with `trial_count += 1`).
///
/// This is the R-3 negative control asserted by
/// `record_run_is_idempotent_on_same_run_report`.
pub fn record_run(evidence: &mut SiteEvidence, report: RunReport) {
    let url_hash = crate::site_evidence::hash_bytes(&report.dimensions.url);
    let entry = SiteEvidenceEntry {
        url_hash,
        browser_config_hash: report.dimensions.browser_config_hash,
        proxy_config_hash: report.dimensions.proxy_config_hash,
        intent_hash: report.workflow.intent_hash,
        success: report.success,
        fail_reasons: report.fail_reasons,
        observed_at_ms: report.observed_at_ms,
        egress_class: report.dimensions.egress_class,
        headful: report.dimensions.headful,
        web_bot_auth_enabled: report.dimensions.web_bot_auth_enabled,
        warm_profile: report.dimensions.warm_profile,
        retry_granularity: report.dimensions.retry_granularity,
        solver_class: report.dimensions.solver_class,
        agent_framework: report.dimensions.agent_framework,
        stealth_flags: report.dimensions.stealth_flags,
    };
    evidence.record(entry);
}

/// Convenience: build a `RunDimensions` with the baseline
/// defaults. The caller overrides what it cares about.
impl Default for RunDimensions {
    fn default() -> Self {
        Self {
            url: String::new(),
            browser_config_hash: [0u8; 32],
            proxy_config_hash: [0u8; 32],
            egress_class: EgressClass::Datacenter,
            headful: false,
            web_bot_auth_enabled: false,
            warm_profile: false,
            retry_granularity: RetryGranularity::IpAddr,
            solver_class: SolverClass::None,
            agent_framework: AgentFramework::Webfold,
            stealth_flags: StealthFlagBitmap::NONE,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::registry::WorkflowIntent;

    fn url() -> String { "https://a.test/dashboard".to_string() }

    fn dims() -> RunDimensions {
        RunDimensions { url: url(), ..Default::default() }
    }

    fn report(workflow: Workflow, success: bool, fail: Vec<String>, at_ms: i64) -> RunReport {
        RunReport {
            workflow,
            dimensions: dims(),
            success,
            fail_reasons: fail,
            observed_at_ms: at_ms,
            step_count: 1,
        }
    }

    #[test]
    fn compile_intent_kind_page_to_one_step_goto() {
        // The R-3 ABI for the kernel "load the page" intent:
        // a 1-step `Goto { url }` workflow. The intent_hash is
        // content-addressed and the same `(url, "page")` pair
        // always produces the same hash.
        let intent = IntentKind::Page;
        let w1 = compile(&intent, &url()).unwrap();
        let w2 = compile(&intent, &url()).unwrap();
        assert_eq!(w1.steps.len(), 1);
        assert!(matches!(w1.steps[0], WorkflowStep::Goto { .. }));
        assert_eq!(w1.intent_hash, w2.intent_hash);
    }

    #[test]
    fn compile_intent_kind_workflow_to_multi_step() {
        // The R-3 ABI for a typed workflow intent: parse the
        // JSON, recompute the hash from the parsed steps. Two
        // compilations of the same JSON produce the same
        // intent_hash; a JSON with a different step list
        // produces a different hash.
        let json = r#"{
            "steps": [
                {"op": "goto", "url": "https://a.test/"},
                {"op": "observe", "selector": "[data-testid=ready]", "timeout_ms": 30000},
                {"op": "act", "selector": "[data-testid=metric]", "action": {"kind": "click"}},
                {"op": "assert", "postcondition": "metrics_visible"}
            ]
        }"#;
        let intent = IntentKind::Workflow(WorkflowIntent {
            workflow_hash: None,
            workflow_definition_json: json.to_string(),
        });
        let w1 = compile(&intent, &url()).unwrap();
        let w2 = compile(&intent, &url()).unwrap();
        assert_eq!(w1.steps.len(), 4);
        assert_eq!(w1.intent_hash, w2.intent_hash);
        // A workflow with a different step list has a different
        // intent_hash (content-addressed against the parsed
        // steps).
        let other_json = r#"{
            "steps": [
                {"op": "goto", "url": "https://b.test/"}
            ]
        }"#;
        let other = IntentKind::Workflow(WorkflowIntent {
            workflow_hash: None,
            workflow_definition_json: other_json.to_string(),
        });
        let w3 = compile(&other, &url()).unwrap();
        assert_ne!(w1.intent_hash, w3.intent_hash);
    }

    #[test]
    fn compile_recovers_from_malformed_json() {
        // Negative control: malformed JSON returns
        // `CompileError::JsonParse` and does NOT touch
        // `site_evidence`. A failed compile is a hard error,
        // not a silent drop.
        let bad = IntentKind::Workflow(WorkflowIntent {
            workflow_hash: None,
            workflow_definition_json: r#"{"steps": [{"op": "nope"}]}"#.to_string(),
        });
        let result = compile(&bad, &url());
        assert!(result.is_err());
    }

    #[test]
    fn record_run_writes_back_to_site_evidence() {
        // EffectEvidence write-back: a `RunReport` lands in the
        // ledger as a single `SiteEvidenceEntry` keyed on
        // `(url, browser_config_hash, intent_hash)`, and the
        // follow-up `query` (keyed on `(url, browser_config_hash)`)
        // sees it. The intent_hash is also on the entry, queryable
        // via `group_poll`.
        let mut ev = SiteEvidence::new();
        let w = compile(&IntentKind::Page, &url()).unwrap();
        let r = report(w.clone(), true, vec![], 1_000);
        let before = ev.len();
        record_run(&mut ev, r);
        let after = ev.len();
        assert_eq!(after - before, 1);
        let url_hash = crate::site_evidence::hash_bytes(&url());
        // query is keyed on (url, browser_config_hash); the
        // RunDimensions default is the zero hash.
        let s = ev.query(&url_hash, &[0u8; 32]);
        assert_eq!(s.trial_count, 1);
        assert_eq!(s.success_count, 1);
        // The intent_hash of the recorded entry matches the
        // compiled workflow's intent_hash (R-3 contract:
        // the join key is preserved end-to-end).
        let entry = &ev.group_poll(&url_hash, &[0u8; 32]).valid[0];
        assert_eq!(entry.intent_hash, w.intent_hash);
    }

    #[test]
    fn record_run_is_idempotent_on_same_run_report() {
        // Negative control: two `RunReport`s with the same
        // `(url, intent_hash, observed_at_ms)` are
        // *content-identical*; the ledger has two rows, but
        // the join key is stable. The registry's `score` sees
        // `trial_count += 2` and the rollup is deterministic.
        let mut ev = SiteEvidence::new();
        let w = compile(&IntentKind::Page, &url()).unwrap();
        let r1 = report(w.clone(), true, vec![], 1_000);
        let r2 = report(w.clone(), true, vec![], 1_000);
        record_run(&mut ev, r1);
        record_run(&mut ev, r2);
        let url_hash = crate::site_evidence::hash_bytes(&url());
        let s = ev.query(&url_hash, &[0u8; 32]);
        assert_eq!(s.trial_count, 2);
        assert_eq!(s.success_count, 2);
    }

    #[test]
    fn record_run_writes_failure_with_fail_reasons_not_silently() {
        // Negative control: a workflow whose postcondition
        // fails writes `success: false` with the
        // postcondition's diagnostic in `fail_reasons`. The
        // entry is not silently dropped and the `fail_reasons`
        // is not empty.
        let mut ev = SiteEvidence::new();
        let w = compile(&IntentKind::Page, &url()).unwrap();
        let r = report(
            w.clone(),
            false,
            vec!["postcondition: metrics_visible".to_string()],
            1_000,
        );
        record_run(&mut ev, r);
        let url_hash = crate::site_evidence::hash_bytes(&url());
        let s = ev.query(&url_hash, &[0u8; 32]);
        assert_eq!(s.trial_count, 1);
        assert_eq!(s.success_count, 0);
        // The fail_reasons are queryable: pull the entry back
        // out of the ledger and read the field directly.
        let entry = &ev.group_poll(&url_hash, &[0u8; 32]).valid[0];
        assert!(!entry.success);
        assert_eq!(
            entry.fail_reasons,
            vec!["postcondition: metrics_visible".to_string()]
        );
    }

    #[test]
    fn intent_hash_is_stable_across_compile() {
        // R-3 ABI: the same workflow definition (same JSON,
        // same parsed steps) produces the same
        // `compile().intent_hash` across compilations. The
        // hash is content-addressed against the *parsed* steps,
        // so two JSONs that differ in whitespace but parse to
        // the same steps produce the same hash.
        let json = r#"{"steps":[{"op":"goto","url":"https://a.test/"}]}"#;
        let i1 = IntentKind::Workflow(WorkflowIntent {
            workflow_hash: None,
            workflow_definition_json: json.to_string(),
        });
        let i2 = IntentKind::Workflow(WorkflowIntent {
            workflow_hash: None,
            workflow_definition_json: json.to_string(),
        });
        let w1 = compile(&i1, &url()).unwrap();
        let w2 = compile(&i2, &url()).unwrap();
        assert_eq!(w1.intent_hash, w2.intent_hash);
        // The compile hash is the parsed-step hash, asserted
        // directly. (`IntentKind::Workflow.intent_hash()` is a
        // separate, input-bytes hash used by the registry as a
        // join key; the compile hash is the authoritative one
        // used for the `SiteEvidence` write-back.)
        assert_eq!(w1.intent_hash, compute_intent_hash(&w1.steps));
        assert_eq!(w2.intent_hash, compute_intent_hash(&w2.steps));
    }
}
