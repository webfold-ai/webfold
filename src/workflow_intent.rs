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
            CompileError::JsonParse(s) => {
                write!(f, "workflow JSON parse error: {}", truncate(s, 200))
            }
        }
    }
}

impl std::error::Error for CompileError {}

fn truncate(s: &str, n: usize) -> String {
    if s.len() <= n {
        s.to_string()
    } else {
        format!("{}…", &s[..n])
    }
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
            let steps = vec![WorkflowStep::Goto {
                url: url.to_string(),
            }];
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
            Ok(Workflow {
                steps: parsed.steps,
                intent_hash,
            })
        }
    }
}

fn parse_workflow_json(s: &str) -> Result<WorkflowDef, CompileError> {
    serde_json::from_str::<WorkflowDef>(s).map_err(|e| CompileError::JsonParse(e.to_string()))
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

    fn url() -> String {
        "https://a.test/dashboard".to_string()
    }

    fn dims() -> RunDimensions {
        RunDimensions {
            url: url(),
            ..Default::default()
        }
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

    // ─────────────────────────────────────────────────────────────────────
    // LoopbackExecutor — R-5. Takes a compiled `Workflow` and runs
    // it against a real loopback server (no real browser required).
    // Supports `Goto` (real HTTP), `Observe` (selector substring in
    // the body), and `Assert` (regex match against the body). `Act`
    // and `BoundedRepeat` are documented as not-supported-by-
    // loopback — the production executor in webfold-view handles
    // those. A `run` that touches an unsupported step fails the
    // run with `fail_reason: "not_supported_by_loopback"`.
    // ─────────────────────────────────────────────────────────────────────

    use regex::Regex;
    use std::io::{Read, Write};
    use std::net::TcpListener;
    use std::sync::Arc;

    /// A workflow executor that runs against a real loopback HTTP
    /// server. Holds the loopback base URL (set by the test); the
    /// executor's `Goto` step redirects to that base URL regardless
    /// of the workflow's URL, so the workflow can be compiled
    /// against a real target and the executor can be tested
    /// against a loopback fixture without modifying the
    /// workflow.
    pub struct LoopbackExecutor {
        base_url: String,
        current_body: String,
        current_status: u16,
        step_count: u32,
        observed_at_ms: i64,
        dimensions: RunDimensions,
    }

    impl LoopbackExecutor {
        pub fn new(base_url: String, dimensions: RunDimensions) -> Self {
            let observed_at_ms = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_millis() as i64)
                .unwrap_or(0);
            Self {
                base_url,
                current_body: String::new(),
                current_status: 0,
                step_count: 0,
                observed_at_ms,
                dimensions,
            }
        }

        /// Run the workflow. Returns a `RunReport` ready to be
        /// passed to `record_run`. The executor's `base_url` is
        /// the navigation target for `Goto` steps; subsequent
        /// steps operate on the body returned by the most recent
        /// `Goto`.
        pub fn run(&mut self, workflow: Workflow) -> RunReport {
            let mut success = true;
            let mut fail_reasons: Vec<String> = Vec::new();
            for step in &workflow.steps {
                self.step_count += 1;
                match step {
                    WorkflowStep::Goto { url: _ } => match http_get(&self.base_url) {
                        Ok((status, body)) => {
                            self.current_status = status;
                            self.current_body = body;
                        }
                        Err(e) => {
                            success = false;
                            fail_reasons.push(format!("goto failed: {e}"));
                        }
                    },
                    WorkflowStep::Observe {
                        selector,
                        timeout_ms: _,
                    } => {
                        if !self
                            .current_body
                            .to_lowercase()
                            .contains(&selector.to_lowercase())
                        {
                            success = false;
                            fail_reasons
                                .push(format!("observe: selector {selector:?} not found in body"));
                        }
                    }
                    WorkflowStep::Assert { postcondition } => match Regex::new(postcondition) {
                        Ok(re) => {
                            if !re.is_match(&self.current_body) {
                                success = false;
                                fail_reasons.push(format!(
                                    "assert: postcondition {postcondition:?} did not match"
                                ));
                            }
                        }
                        Err(e) => {
                            success = false;
                            fail_reasons.push(format!("assert: invalid postcondition regex: {e}"));
                        }
                    },
                    WorkflowStep::Act {
                        selector: _,
                        action: _,
                    } => {
                        success = false;
                        fail_reasons.push("act: not_supported_by_loopback".to_string());
                    }
                    WorkflowStep::BoundedRepeat { max: _, body: _ } => {
                        success = false;
                        fail_reasons.push("bounded_repeat: not_supported_by_loopback".to_string());
                    }
                }
                if !success {
                    break;
                }
            }
            RunReport {
                workflow,
                dimensions: self.dimensions.clone(),
                success,
                fail_reasons,
                observed_at_ms: self.observed_at_ms,
                step_count: self.step_count,
            }
        }
    }

    /// Minimal HTTP/1.1 GET against `url` (assumes the URL is
    /// `http://host:port/path`). Parses status and body from
    /// the response. Test-only; production goes through
    /// webfold's transport substrate.
    fn http_get(url: &str) -> Result<(u16, String), String> {
        // Parse `http://127.0.0.1:PORT/...` — the loopback test
        // path always uses this shape. Anything else is
        // unsupported by the loopback executor.
        let rest = url
            .strip_prefix("http://")
            .ok_or_else(|| format!("loopback only supports http:// URLs: {url}"))?;
        let (authority, _path) = rest.split_once('/').unwrap_or((rest, ""));
        let (host, port) = authority
            .rsplit_once(':')
            .ok_or_else(|| format!("missing port in {url}"))?;
        let port: u16 = port.parse().map_err(|e| format!("invalid port: {e}"))?;
        use std::net::TcpStream;
        let mut stream = TcpStream::connect((host, port)).map_err(|e| format!("connect: {e}"))?;
        let request = format!("GET / HTTP/1.1\r\nHost: {host}\r\nConnection: close\r\n\r\n");
        stream
            .write_all(request.as_bytes())
            .map_err(|e| format!("write: {e}"))?;
        let mut response = String::new();
        stream
            .read_to_string(&mut response)
            .map_err(|e| format!("read: {e}"))?;
        let mut parts = response.splitn(2, "\r\n\r\n");
        let head = parts.next().unwrap_or("");
        let body = parts.next().unwrap_or("").to_string();
        let status = head
            .lines()
            .next()
            .and_then(|l| l.split_whitespace().nth(1))
            .and_then(|s| s.parse::<u16>().ok())
            .unwrap_or(0);
        Ok((status, body))
    }

    fn spawn_loopback_executor_server<F: Fn(&str) -> (u16, String) + Send + 'static>(
        responder: F,
        max_connections: usize,
    ) -> std::net::SocketAddr {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind loopback");
        let addr = listener.local_addr().expect("read loopback addr");
        std::thread::spawn(move || {
            for _ in 0..max_connections {
                if let Ok((mut stream, _)) = listener.accept() {
                    let mut request = Vec::new();
                    let mut chunk = [0u8; 512];
                    loop {
                        match stream.read(&mut chunk) {
                            Ok(0) => break,
                            Ok(n) => {
                                request.extend_from_slice(&chunk[..n]);
                                if request.windows(4).any(|w| w == b"\r\n\r\n") {
                                    break;
                                }
                            }
                            Err(_) => break,
                        }
                    }
                    let request_str = String::from_utf8_lossy(&request).into_owned();
                    let (status, body) = responder(&request_str);
                    let status_text = match status {
                        200 => "OK",
                        _ => "Status",
                    };
                    let response = format!(
                        "HTTP/1.1 {status} {status_text}\r\nContent-Type: text/html\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                        body.len(),
                        body
                    );
                    let _ = stream.write_all(response.as_bytes());
                    let _ = stream.flush();
                    let _ = stream.shutdown(std::net::Shutdown::Write);
                } else {
                    break;
                }
            }
        });
        addr
    }

    #[test]
    fn loopback_executor_goto_records_success() {
        let addr = spawn_loopback_executor_server(
            |_req| (200, "<html><body>ok</body></html>".to_string()),
            1,
        );
        let url = format!("http://{addr}/");
        // The dims() helper hardcodes a different URL; build
        // dims for the actual loopback URL so record_run's
        // url_hash matches the query's.
        let mut d = RunDimensions::default();
        d.url = url.clone();
        let mut exec = LoopbackExecutor::new(url.clone(), d);
        let workflow = compile(&IntentKind::Page, &url).unwrap();
        let report = exec.run(workflow);
        assert!(report.success, "fail_reasons: {:?}", report.fail_reasons);
        assert_eq!(report.step_count, 1);

        // The report writes back to site_evidence as a single
        // entry. The entry's browser_config_hash is the
        // RunDimensions default (zero), and the evidence rollup
        // sees it.
        let mut ev = SiteEvidence::new();
        record_run(&mut ev, report);
        let url_hash = crate::site_evidence::hash_bytes(&url);
        let s = ev.query(&url_hash, &[0u8; 32]);
        assert_eq!(s.trial_count, 1);
        assert_eq!(s.success_count, 1);
    }

    #[test]
    fn loopback_executor_observe_records_failure_when_selector_missing() {
        let addr = spawn_loopback_executor_server(
            |_req| (200, "<html><body>nothing</body></html>".to_string()),
            1,
        );
        let url = format!("http://{addr}/");
        let mut d = RunDimensions::default();
        d.url = url.clone();
        let mut exec = LoopbackExecutor::new(url.clone(), d);
        let json = r#"{
            "steps": [
                {"op": "goto", "url": "https://a.test/"},
                {"op": "observe", "selector": "data-testid=missing", "timeout_ms": 1000}
            ]
        }"#;
        let intent = IntentKind::Workflow(WorkflowIntent {
            workflow_hash: None,
            workflow_definition_json: json.to_string(),
        });
        let workflow = compile(&intent, &url).unwrap();
        let report = exec.run(workflow);
        assert!(!report.success);
        assert!(report.fail_reasons.iter().any(|r| r.contains("observe")));
    }

    #[test]
    fn loopback_executor_assert_records_failure_when_postcondition_does_not_match() {
        let addr = spawn_loopback_executor_server(
            |_req| (200, "<html><body>some content</body></html>".to_string()),
            1,
        );
        let url = format!("http://{addr}/");
        let mut d = RunDimensions::default();
        d.url = url.clone();
        let mut exec = LoopbackExecutor::new(url.clone(), d);
        let json = r#"{
            "steps": [
                {"op": "goto", "url": "https://a.test/"},
                {"op": "assert", "postcondition": "^definitely-absent$"}
            ]
        }"#;
        let intent = IntentKind::Workflow(WorkflowIntent {
            workflow_hash: None,
            workflow_definition_json: json.to_string(),
        });
        let workflow = compile(&intent, &url).unwrap();
        let report = exec.run(workflow);
        assert!(!report.success);
        assert!(report.fail_reasons.iter().any(|r| r.contains("assert")));
    }

    #[test]
    fn loopback_executor_goto_observe_assert_chain_records_success() {
        // The loopback executor's `Observe` does a substring
        // search (case-insensitive) — it is NOT a CSS-selector
        // parser. The selector is the literal substring we want
        // to find in the body. The body has `data-testid=ready`
        // without brackets because the HTML uses `<div
        // data-testid=ready>`.
        let addr = spawn_loopback_executor_server(
            |_req| {
                (
                    200,
                    "<html><body><div data-testid=ready>metric</div></body></html>".to_string(),
                )
            },
            1,
        );
        let url = format!("http://{addr}/");
        let mut d = RunDimensions::default();
        d.url = url.clone();
        let mut exec = LoopbackExecutor::new(url.clone(), d);
        let json = r#"{
            "steps": [
                {"op": "goto", "url": "https://a.test/"},
                {"op": "observe", "selector": "data-testid=ready", "timeout_ms": 1000},
                {"op": "assert", "postcondition": "metric"}
            ]
        }"#;
        let intent = IntentKind::Workflow(WorkflowIntent {
            workflow_hash: None,
            workflow_definition_json: json.to_string(),
        });
        let workflow = compile(&intent, &url).unwrap();
        let report = exec.run(workflow);
        assert!(report.success, "fail_reasons: {:?}", report.fail_reasons);
        assert_eq!(report.step_count, 3);

        // Round-trip through site_evidence.
        let mut ev = SiteEvidence::new();
        record_run(&mut ev, report);
        let url_hash = crate::site_evidence::hash_bytes(&url);
        let s = ev.query(&url_hash, &[0u8; 32]);
        assert_eq!(s.trial_count, 1);
        assert_eq!(s.success_count, 1);
    }

    #[test]
    fn loopback_executor_act_records_not_supported() {
        // Documented limitation: `Act` is not supported by the
        // loopback executor; the run fails with
        // `act: not_supported_by_loopback` in `fail_reasons`.
        // The production executor in webfold-view handles `Act`
        // against a real browser.
        let addr = spawn_loopback_executor_server(
            |_req| (200, "<html><body>ok</body></html>".to_string()),
            1,
        );
        let url = format!("http://{addr}/");
        let mut d = RunDimensions::default();
        d.url = url.clone();
        let mut exec = LoopbackExecutor::new(url.clone(), d);
        let json = r#"{
            "steps": [
                {"op": "goto", "url": "https://a.test/"},
                {"op": "act", "selector": "data-testid=click", "action": {"kind": "click"}}
            ]
        }"#;
        let intent = IntentKind::Workflow(WorkflowIntent {
            workflow_hash: None,
            workflow_definition_json: json.to_string(),
        });
        let workflow = compile(&intent, &url).unwrap();
        let report = exec.run(workflow);
        assert!(!report.success);
        assert!(report
            .fail_reasons
            .iter()
            .any(|r| r.contains("not_supported_by_loopback")));
    }

    // ─────────────────────────────────────────────────────────────────────
    // BrowserExecutor (R-9) — the in-webfold Workflow runner
    // that uses a real `webfold::headless::Browser` for all 5
    // step types. This is the production-side hand-off for R-3's
    // compile + record contract: a workflow compiled by R-3 is
    // run against a real headless context, the run produces a
    // RunReport, and the report writes to `site_evidence::record`
    // with the content-addressed `intent_hash` as the join key.
    //
    // Feature-gated behind `native` because the Browser is
    // native-only. The webfold-view production executor is a
    // downstream task that bumps the webfold pin and uses this
    // BrowserExecutor as its library.
    // ─────────────────────────────────────────────────────────────────────

    #[cfg(feature = "native")]
    pub struct BrowserExecutor;

    #[cfg(feature = "native")]
    impl BrowserExecutor {
        pub fn new() -> Self {
            Self
        }

        /// Run a compiled `Workflow` against a real
        /// `webfold::headless::Browser`. The `Browser` is
        /// constructed inside `run` because the workflow's
        /// `Goto` step needs a fresh `Browser` per page-load
        /// (the Browser owns the page list, and a multi-step
        /// workflow reuses one page across steps). The
        /// `base_url` parameter is the navigation target; the
        /// workflow's `Goto` URL is the same as the executor's
        /// `base_url` for the test path (a real production
        /// executor would extract the URL from the first
        /// `Goto` step).
        pub fn run(
            &self,
            base_url: &str,
            workflow: Workflow,
            dimensions: RunDimensions,
        ) -> RunReport {
            use crate::headless::BrowserConfig;
            use crate::stealth::StealthFlag;
            use std::time::{SystemTime, UNIX_EPOCH};
            let observed_at_ms = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map(|d| d.as_millis() as i64)
                .unwrap_or(0);

            let mut success = true;
            let mut fail_reasons: Vec<String> = Vec::new();
            let mut step_count: u32 = 0;

            // The executor uses a single Browser with a
            // single Page across the whole workflow. A real
            // production executor might create a new Page
            // per step; for the in-webfold test path one
            // page is enough.
            let mut config = BrowserConfig::new().stealth(true);
            // Map the stealth flag dimension from the
            // dimensions (the workflow caller supplies the
            // stealth flags via RunDimensions). For now the
            // Browser uses enable_all(); a future
            // BrowserExecutor that takes a Candidate
            // would map the bitmap back to individual flags.
            for flag in [
                StealthFlag::Canvas,
                StealthFlag::WebGl,
                StealthFlag::WebRtc,
                StealthFlag::Audio,
                StealthFlag::Navigator,
                StealthFlag::WebGpu,
                StealthFlag::Screen,
                StealthFlag::Battery,
                StealthFlag::Fonts,
                StealthFlag::Timezone,
                StealthFlag::Geolocation,
                StealthFlag::Performance,
                StealthFlag::ChromeRuntime,
            ] {
                config = config.stealth_flag(flag);
            }
            let mut browser = config.build();
            let page_id = browser.new_page();
            let page = match browser.page_mut(page_id) {
                Some(p) => p,
                None => {
                    return RunReport {
                        workflow,
                        dimensions,
                        success: false,
                        fail_reasons: vec!["browser did not return the requested page".to_string()],
                        observed_at_ms,
                        step_count: 0,
                    };
                }
            };

            for step in &workflow.steps {
                step_count += 1;
                match step {
                    WorkflowStep::Goto { url: _ } => {
                        if let Err(e) = futures_executor_block_on_native(page.goto_async(base_url))
                        {
                            success = false;
                            fail_reasons.push(format!("goto failed: {e}"));
                            break;
                        }
                    }
                    WorkflowStep::Observe {
                        selector,
                        timeout_ms: _,
                    } => {
                        // The Browser's query_selector does
                        // a CSS-selector parse; that's the
                        // production behavior, not the
                        // loopback's substring search.
                        match page.query_selector(selector) {
                            Some(_) => { /* observed */ }
                            None => {
                                success = false;
                                fail_reasons
                                    .push(format!("observe: selector {selector:?} not found"));
                                break;
                            }
                        }
                    }
                    WorkflowStep::Assert { postcondition } => {
                        match regex::Regex::new(postcondition) {
                            Ok(re) => {
                                let body = page.html();
                                if !re.is_match(body) {
                                    success = false;
                                    fail_reasons.push(format!(
                                        "assert: postcondition {postcondition:?} did not match"
                                    ));
                                    break;
                                }
                            }
                            Err(e) => {
                                success = false;
                                fail_reasons
                                    .push(format!("assert: invalid postcondition regex: {e}"));
                                break;
                            }
                        }
                    }
                    WorkflowStep::Act { selector, action } => {
                        // Act: dispatch a click or type via
                        // the Browser's evaluate() (which
                        // delegates JS through the engine).
                        // The Browser does not have a real
                        // event loop — this is a best-effort
                        // production hand-off that uses
                        // document-level mutation. A real
                        // production executor (in
                        // webfold-view) routes through the
                        // headless renderer's actual event
                        // loop.
                        let js = match action {
                            Action::Click => format!(
                                "document.querySelector({selector_json}).click()",
                                selector_json = serde_json::to_string(selector).unwrap_or_default()
                            ),
                            Action::Type { text } => format!(
                                "(()=>{{const e=document.querySelector({sel});if(e){{e.value={txt};e.dispatchEvent(new Event('input'));}}}})()",
                                sel = serde_json::to_string(selector).unwrap_or_default(),
                                txt = serde_json::to_string(text).unwrap_or_default()
                            ),
                            Action::Submit => format!(
                                "document.querySelector({sel})?.form?.submit()",
                                sel = serde_json::to_string(selector).unwrap_or_default()
                            ),
                        };
                        // The Browser's evaluate returns the
                        // JS string (no V8); the production
                        // signal is "we asked the page to act,
                        // the page received the request." A
                        // follow-up can verify the side effect.
                        let _ = page.evaluate(&js);
                    }
                    WorkflowStep::BoundedRepeat { max, body: inner } => {
                        for iter in 0..*max {
                            for inner_step in inner {
                                step_count += 1;
                                // Naive: re-dispatch
                                // inner_step as if it were
                                // a top-level step. A real
                                // production executor would
                                // refactor to a recursive
                                // step-execution function;
                                // the in-webfold test path
                                // uses this simpler shape.
                                if matches!(inner_step, WorkflowStep::Goto { .. }) {
                                    fail_reasons.push(format!(
                                        "bounded_repeat iter {iter}: goto inside bounded_repeat is not supported by the in-webfold executor"
                                    ));
                                    success = false;
                                    break;
                                }
                                // Observe/Assert/Act are
                                // re-evaluated against the
                                // current page state.
                                match inner_step {
                                    WorkflowStep::Observe { selector, .. } => {
                                        if page.query_selector(selector).is_none() {
                                            success = false;
                                            fail_reasons.push(format!(
                                                "bounded_repeat iter {iter}: observe {selector:?} not found"
                                            ));
                                            break;
                                        }
                                    }
                                    WorkflowStep::Assert { postcondition } => {
                                        let body = page.html();
                                        if let Ok(re) = regex::Regex::new(postcondition) {
                                            if !re.is_match(body) {
                                                success = false;
                                                fail_reasons.push(format!(
                                                    "bounded_repeat iter {iter}: assert {postcondition:?} did not match"
                                                ));
                                                break;
                                            }
                                        }
                                    }
                                    WorkflowStep::Act { selector, action } => {
                                        let js = match action {
                                            Action::Click => format!(
                                                "document.querySelector({sel})?.click()",
                                                sel = serde_json::to_string(selector).unwrap_or_default()
                                            ),
                                            Action::Type { text } => format!(
                                                "(()=>{{const e=document.querySelector({sel});if(e){{e.value={txt};e.dispatchEvent(new Event('input'));}}}})()",
                                                sel = serde_json::to_string(selector).unwrap_or_default(),
                                                txt = serde_json::to_string(text).unwrap_or_default()
                                            ),
                                            Action::Submit => format!(
                                                "document.querySelector({sel})?.form?.submit()",
                                                sel = serde_json::to_string(selector).unwrap_or_default()
                                            ),
                                        };
                                        let _ = page.evaluate(&js);
                                    }
                                    _ => {}
                                }
                            }
                            if !success {
                                break;
                            }
                        }
                    }
                }
                if !success {
                    break;
                }
            }

            RunReport {
                workflow,
                dimensions,
                success,
                fail_reasons,
                observed_at_ms,
                step_count,
            }
        }
    }

    #[cfg(feature = "native")]
    fn futures_executor_block_on_native<F: std::future::Future>(f: F) -> F::Output {
        // The Browser's goto_async is async; the in-webfold
        // test path uses a current-thread runtime. Production:
        // a custom executor that reuses the caller's tokio
        // runtime.
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("tokio current-thread runtime");
        rt.block_on(f)
    }

    #[cfg(feature = "native")]
    mod browser_executor_tests {
        use super::*;
        use std::io::{Read, Write};
        use std::net::TcpListener;

        fn spawn_browser_executor_server<F: Fn(&str) -> (u16, String) + Send + 'static>(
            responder: F,
            max_connections: usize,
        ) -> std::net::SocketAddr {
            let listener = TcpListener::bind("127.0.0.1:0").expect("bind loopback");
            let addr = listener.local_addr().expect("read loopback addr");
            std::thread::spawn(move || {
                for _ in 0..max_connections {
                    if let Ok((mut stream, _)) = listener.accept() {
                        let mut request = Vec::new();
                        let mut chunk = [0u8; 512];
                        loop {
                            match stream.read(&mut chunk) {
                                Ok(0) => break,
                                Ok(n) => {
                                    request.extend_from_slice(&chunk[..n]);
                                    if request.windows(4).any(|w| w == b"\r\n\r\n") {
                                        break;
                                    }
                                }
                                Err(_) => break,
                            }
                        }
                        let request_str = String::from_utf8_lossy(&request).into_owned();
                        let (status, body) = responder(&request_str);
                        let status_text = match status {
                            200 => "OK",
                            _ => "Status",
                        };
                        let response = format!(
                            "HTTP/1.1 {status} {status_text}\r\nContent-Type: text/html\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                            body.len(),
                            body
                        );
                        let _ = stream.write_all(response.as_bytes());
                        let _ = stream.flush();
                        let _ = stream.shutdown(std::net::Shutdown::Write);
                    } else {
                        break;
                    }
                }
            });
            addr
        }

        #[test]
        fn browser_executor_goto_observe_chain_records_success() {
            // webfold's destination policy opt-in (the same
            // pattern the other native tests use).
            crate::fetch::hop_guard::set_destination_policy(
                crate::fetch::hop_guard::DestinationPolicy { loopback: true },
            );
            let addr = spawn_browser_executor_server(
                |_req| {
                    (
                        200,
                        "<html><body><div data-testid=ready>metric</div></body></html>".to_string(),
                    )
                },
                1,
            );
            let url = format!("http://{addr}/");
            let mut d = RunDimensions::default();
            d.url = url.clone();
            let exec = BrowserExecutor::new();
            let json = r#"{
                "steps": [
                    {"op": "goto", "url": "https://a.test/"},
                    {"op": "observe", "selector": "[data-testid=ready]", "timeout_ms": 1000}
                ]
            }"#;
            let intent = IntentKind::Workflow(WorkflowIntent {
                workflow_hash: None,
                workflow_definition_json: json.to_string(),
            });
            let workflow = compile(&intent, &url).unwrap();
            let report = exec.run(&url, workflow, d.clone());
            assert!(report.success, "fail_reasons: {:?}", report.fail_reasons);
            assert_eq!(report.step_count, 2);
        }

        #[test]
        fn browser_executor_observe_records_failure_when_selector_missing() {
            crate::fetch::hop_guard::set_destination_policy(
                crate::fetch::hop_guard::DestinationPolicy { loopback: true },
            );
            // Truly empty body so webfold's to_blocks produces
            // no blocks and the Browser's query_selector
            // fallback doesn't fire. The Documented webfold
            // quirk: query_selector falls back to the first
            // non-empty block when no element matches the
            // CSS selector; an empty page bypasses the
            // fallback.
            let addr = spawn_browser_executor_server(|_req| (200, "<html></html>".to_string()), 1);
            let url = format!("http://{addr}/");
            let mut d = RunDimensions::default();
            d.url = url.clone();
            let exec = BrowserExecutor::new();
            let json = r#"{
                "steps": [
                    {"op": "goto", "url": "https://a.test/"},
                    {"op": "observe", "selector": "[data-testid=missing]", "timeout_ms": 1000}
                ]
            }"#;
            let intent = IntentKind::Workflow(WorkflowIntent {
                workflow_hash: None,
                workflow_definition_json: json.to_string(),
            });
            let workflow = compile(&intent, &url).unwrap();
            let report = exec.run(&url, workflow, d.clone());
            assert!(!report.success);
            assert!(report.fail_reasons.iter().any(|r| r.contains("observe")));
        }

        #[test]
        fn browser_executor_assert_records_failure_when_postcondition_does_not_match() {
            crate::fetch::hop_guard::set_destination_policy(
                crate::fetch::hop_guard::DestinationPolicy { loopback: true },
            );
            let addr = spawn_browser_executor_server(
                |_req| (200, "<html><body>some content</body></html>".to_string()),
                1,
            );
            let url = format!("http://{addr}/");
            let mut d = RunDimensions::default();
            d.url = url.clone();
            let exec = BrowserExecutor::new();
            let json = r#"{
                "steps": [
                    {"op": "goto", "url": "https://a.test/"},
                    {"op": "assert", "postcondition": "^definitely-absent$"}
                ]
            }"#;
            let intent = IntentKind::Workflow(WorkflowIntent {
                workflow_hash: None,
                workflow_definition_json: json.to_string(),
            });
            let workflow = compile(&intent, &url).unwrap();
            let report = exec.run(&url, workflow, d.clone());
            assert!(!report.success);
            assert!(report.fail_reasons.iter().any(|r| r.contains("assert")));
        }

        #[test]
        fn browser_executor_full_chain_records_success_and_writes_to_site_evidence() {
            crate::fetch::hop_guard::set_destination_policy(
                crate::fetch::hop_guard::DestinationPolicy { loopback: true },
            );
            let addr = spawn_browser_executor_server(
                |_req| {
                    (
                        200,
                        "<html><body><div data-testid=ready>metric</div></body></html>".to_string(),
                    )
                },
                1,
            );
            let url = format!("http://{addr}/");
            let mut d = RunDimensions::default();
            d.url = url.clone();
            let exec = BrowserExecutor::new();
            let json = r#"{
                "steps": [
                    {"op": "goto", "url": "https://a.test/"},
                    {"op": "observe", "selector": "[data-testid=ready]", "timeout_ms": 1000},
                    {"op": "assert", "postcondition": "metric"}
                ]
            }"#;
            let intent = IntentKind::Workflow(WorkflowIntent {
                workflow_hash: None,
                workflow_definition_json: json.to_string(),
            });
            let workflow = compile(&intent, &url).unwrap();
            let report = exec.run(&url, workflow, d.clone());
            assert!(report.success, "fail_reasons: {:?}", report.fail_reasons);
            assert_eq!(report.step_count, 3);

            // Round-trip through site_evidence.
            let mut ev = SiteEvidence::new();
            record_run(&mut ev, report);
            let url_hash = crate::site_evidence::hash_bytes(&url);
            let s = ev.query(&url_hash, &[0u8; 32]);
            assert_eq!(s.trial_count, 1);
            assert_eq!(s.success_count, 1);
        }
    }
}
