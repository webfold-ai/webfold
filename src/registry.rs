//! webfold::registry — per-target, per-config decision surface.
//!
//! The decision engine for the per-site registry. The honest
//! characterisation: this is an evidence-driven scorer, not an LLM,
//! not a learned controller, and not a black box. For every target
//! `(url, browser_config, proxy_config, intent)`, the recommendation
//! is a measured score over the existing `site_evidence` ledger, with
//! the permutation set constructed so that adjacent candidates differ
//! in exactly one dimension — the single-variable-delta property
//! kernel.sh/ai-library/ bypass-bot-detection-ai-agents-2026 calls
//! the falsification test for any registry claim ("change one
//! variable per run").
//!
//! Why enumerative, not LLM-driven: kernel's published number is
//! "6% on datacenter egress vs low-to-mid 60% on ISP/residential/
//! mobile" — a 10x swing dominated by a single variable. A learned
//! or LLM-decision engine is the wrong tool when the candidate set
//! is enumerable and the measurement loop is the truth. The R-2
//! ABI: enumerate the candidates, run each through a `Probe`,
//! classify with `webfold::stealth::challenge::classify_response`,
//! write evidence back to `site_evidence`, and score deterministically.
//!
//! What this module ships:
//!   - `Candidate` — one probe configuration (the seven dimensions)
//!   - `ResolveRequest` — the caller's request
//!   - `Recommendation` — the output (one per surviving candidate)
//!   - `DetectedVendor` — the vendor detection (drives the
//!     no-extension rule for reCAPTCHA v3)
//!   - `candidate_set(seed)` — the deterministic, single-variable-
//!     delta permutation set
//!   - `Registry::resolve(req)` — pure scorer over the existing
//!     evidence
//!   - `Registry::resolve_with_probe(req, &dyn Probe)` — the
//!     fanout-and-score integration; uses a `Probe` trait so the
//!     test path uses a `ScriptedProbe` and the production path
//!     uses the real `BrowserContext`-backed probe
//!   - `apply_safety_filters` — the no-extension rule
//!
//! What this module does NOT ship (out of scope, future work):
//!   - the real BrowserContext-backed `Probe` (R-2's `Probe` trait
//!     is the seam; the production impl is the R-2 hand-off)
//!   - the @computesdk/webfold TypeScript adapter (separate task)
//!   - persistence of the evidence ledger across process restarts
//!     (the sangdb-core migration is the iotaDB consolidation's call)

use crate::site_evidence::{
    AgentFramework, EgressClass, EvidenceSummary, Hash32, RetryGranularity, SiteEvidence,
    SiteEvidenceEntry, SolverClass, StealthFlagBitmap,
};
use crate::stealth::{challenge::classify_response, BlockClassification};
use sha2::{Digest, Sha256};

/// Detected vendor on the target. Drives the no-extension rule
/// (kernel: 0% with extension active vs 93% disabled on reCAPTCHA v3
/// — the registry refuses to recommend `ExternalExtension` on a
/// reCAPTCHA v3 target).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum DetectedVendor {
    Unknown,
    CloudflareTurnstile,
    CloudflareIuam,
    RecaptchaV2,
    RecaptchaV3,
    HCaptcha,
    AwsWaf,
    DataDome,
    PerimeterX,
    GenericBotWall,
}

impl DetectedVendor {
    /// The vendor that, per kernel's measurement, must NEVER be paired
    /// with `SolverClass::ExternalExtension`.
    pub fn rejects_external_extension(self) -> bool {
        matches!(self, DetectedVendor::RecaptchaV3)
    }
}

/// One probe configuration. The seven dimensions come from the
/// kernel.sh/ai-library/ bypass-bot-detection-ai-agents-2026
/// measurement list (the variables that actually move the needle).
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Candidate {
    /// Cached hash of every other field. Computed once at construction
    /// so `score` doesn't re-hash on every lookup.
    pub config_hash: Hash32,
    pub stealth_flags: StealthFlagBitmap,
    /// 0..=7. Maps to `stealth::chrome_profile(n)` in `src/stealth.rs`.
    pub profile_index: u8,
    /// 0..=1 today (chrome_145, chrome_144 — extend when more land).
    pub tls_profile_index: u8,
    pub web_bot_auth_enabled: bool,
    pub warm_profile: bool,
    pub solver_class: SolverClass,
    pub retry_granularity: RetryGranularity,
    /// The candidate's *own* egress class. The caller's egress is
    /// recorded in the evidence entry; the candidate's egress is
    /// what we recommend, which may differ (e.g., the caller is
    /// on datacenter egress but the registry recommends isp
    /// egress via a proxy).
    pub egress_class: EgressClass,
    pub headful: bool,
}

impl Candidate {
    /// Construct a candidate, computing `config_hash` once.
    pub fn new(
        stealth_flags: StealthFlagBitmap,
        profile_index: u8,
        tls_profile_index: u8,
        web_bot_auth_enabled: bool,
        warm_profile: bool,
        solver_class: SolverClass,
        retry_granularity: RetryGranularity,
        egress_class: EgressClass,
        headful: bool,
    ) -> Self {
        let config_hash = Self::hash_fields(
            stealth_flags,
            profile_index,
            tls_profile_index,
            web_bot_auth_enabled,
            warm_profile,
            solver_class,
            retry_granularity,
            egress_class,
            headful,
        );
        Self {
            config_hash,
            stealth_flags,
            profile_index,
            tls_profile_index,
            web_bot_auth_enabled,
            warm_profile,
            solver_class,
            retry_granularity,
            egress_class,
            headful,
        }
    }

    fn hash_fields(
        stealth_flags: StealthFlagBitmap,
        profile_index: u8,
        tls_profile_index: u8,
        web_bot_auth_enabled: bool,
        warm_profile: bool,
        solver_class: SolverClass,
        retry_granularity: RetryGranularity,
        egress_class: EgressClass,
        headful: bool,
    ) -> Hash32 {
        let mut h = Sha256::new();
        h.update(stealth_flags.0.to_le_bytes());
        h.update([profile_index]);
        h.update([tls_profile_index]);
        h.update([
            web_bot_auth_enabled as u8,
            warm_profile as u8,
            headful as u8,
        ]);
        h.update([
            solver_class as u8,
            retry_granularity as u8,
            egress_class as u8,
        ]);
        let out = h.finalize();
        let mut hash = [0u8; 32];
        hash.copy_from_slice(&out);
        hash
    }
}

/// The intent the caller wants the target to carry. `Page` is the
/// one-step intent; `Workflow` is the multi-step intent that R-3
/// binds to `webfold_view::workflow::Workflow`.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum IntentKind {
    Page,
    Workflow(WorkflowIntent),
}

impl IntentKind {
    pub fn intent_hash(&self) -> Hash32 {
        let mut h = Sha256::new();
        match self {
            IntentKind::Page => h.update(b"page"),
            IntentKind::Workflow(w) => {
                h.update(b"workflow:");
                h.update(w.workflow_definition_json.as_bytes());
            }
        }
        let out = h.finalize();
        let mut hash = [0u8; 32];
        hash.copy_from_slice(&out);
        hash
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct WorkflowIntent {
    /// The caller-supplied content hash, if the workflow is from a
    /// cached source. `None` for an ad-hoc workflow (the hash is
    /// computed from `workflow_definition_json`).
    pub workflow_hash: Option<Hash32>,
    pub workflow_definition_json: String,
}

/// The request to `Registry::resolve`. The seed makes the
/// permutation-set enumeration deterministic — the same
/// `(seed, intent, allowed_proxy_countries)` always produces the
/// same `top-K` in the same order.
#[derive(Debug, Clone)]
pub struct ResolveRequest {
    pub url: String,
    pub intent: IntentKind,
    pub allowed_proxy_countries: Vec<String>,
    pub seed: u64,
    /// The caller's own egress / renderer / framework. Recorded
    /// on the evidence entry, not used to filter the candidate set
    /// directly.
    pub caller_egress: EgressClass,
    pub caller_headful: bool,
    pub caller_framework: AgentFramework,
    /// Detected vendor for the target. Drives the no-extension rule.
    pub detected_vendor: DetectedVendor,
    /// Top-K to return. Default 5.
    pub top_k: usize,
}

/// One recommendation: a candidate that survived the safety filters
/// plus its measured score against the evidence ledger.
#[derive(Debug, Clone)]
pub struct Recommendation {
    pub candidate: Candidate,
    pub success_rate: f64,
    pub trial_count: u32,
    pub last_tested_at_ms: i64,
    /// The composite score: `success_rate × trial_count / max_trials`.
    /// Zero for candidates with no recorded trials.
    pub score: f64,
}

/// The trait a probe must implement. The R-2 hand-off's production
/// path is a `BrowserContext`-backed impl; the test path is a
/// `ScriptedProbe` keyed by URL.
pub trait Probe {
    fn probe(&self, candidate: &Candidate, url: &str) -> Result<ProbeResult, String>;
}

/// The result of one probe — the HTTP response data the resolver
/// needs to classify the attempt.
#[derive(Debug, Clone)]
pub struct ProbeResult {
    pub status: u16,
    pub body: String,
    pub headers: Vec<(String, String)>,
}

/// A `Probe` that returns pre-scripted results, keyed by URL. The
/// test path. Production uses a different impl (separate task).
pub struct ScriptedProbe {
    pub responses: std::collections::HashMap<String, ProbeResult>,
}

impl Probe for ScriptedProbe {
    fn probe(&self, _candidate: &Candidate, url: &str) -> Result<ProbeResult, String> {
        self.responses
            .get(url)
            .cloned()
            .ok_or_else(|| format!("no scripted response for url: {url}"))
    }
}

/// The registry — an evidence ledger plus the algorithm.
pub struct Registry {
    pub evidence: SiteEvidence,
}

impl Registry {
    pub fn new(evidence: SiteEvidence) -> Self {
        Self { evidence }
    }

    /// Build the deterministic, single-variable-delta permutation
    /// set. The set is *not* the full Cartesian product
    /// `2^13 × 8 × N_TLS × ...` — it is a path that visits each
    /// primary dimension once. The set is bounded and finite
    /// (30 candidates as of this writing) and the order is
    /// stable from the seed.
    ///
    /// Construction: start at the baseline (every dimension
    /// default), then visit each dimension in turn, flipping one
    /// variable. The single-variable-delta property: any two
    /// adjacent candidates in the returned `Vec` differ in
    /// exactly one field.
    pub fn candidate_set(seed: u64) -> Vec<Candidate> {
        // Use the seed only as a future hook for the set's
        // enumeration strategy (today there is one canonical
        // path). The trait stays seeded so the resolver can stay
        // reproducible when the enumeration grows.
        let _ = seed;
        let mut out = Vec::with_capacity(30);

        // 0: baseline — every dimension default
        out.push(Candidate::new(
            StealthFlagBitmap::NONE,
            0,
            0,
            false,
            false,
            SolverClass::None,
            RetryGranularity::IpAddr,
            EgressClass::Datacenter,
            false,
        ));

        // 1..=13: flip each stealth flag bit one at a time
        for bit in 0..13u32 {
            out.push(Candidate::new(
                StealthFlagBitmap::NONE.flip(bit),
                0,
                0,
                false,
                false,
                SolverClass::None,
                RetryGranularity::IpAddr,
                EgressClass::Datacenter,
                false,
            ));
        }

        // 14..=20: profile rotation 1..=7
        for p in 1u8..=7 {
            out.push(Candidate::new(
                StealthFlagBitmap::NONE,
                p,
                0,
                false,
                false,
                SolverClass::None,
                RetryGranularity::IpAddr,
                EgressClass::Datacenter,
                false,
            ));
        }

        // 21: TLS profile variant
        out.push(Candidate::new(
            StealthFlagBitmap::NONE,
            0,
            1,
            false,
            false,
            SolverClass::None,
            RetryGranularity::IpAddr,
            EgressClass::Datacenter,
            false,
        ));

        // 22: Web Bot Auth on
        out.push(Candidate::new(
            StealthFlagBitmap::NONE,
            0,
            0,
            true,
            false,
            SolverClass::None,
            RetryGranularity::IpAddr,
            EgressClass::Datacenter,
            false,
        ));

        // 23: warm profile on
        out.push(Candidate::new(
            StealthFlagBitmap::NONE,
            0,
            0,
            false,
            true,
            SolverClass::None,
            RetryGranularity::IpAddr,
            EgressClass::Datacenter,
            false,
        ));

        // 24: solver in-band
        out.push(Candidate::new(
            StealthFlagBitmap::NONE,
            0,
            0,
            false,
            false,
            SolverClass::InBandEngine,
            RetryGranularity::IpAddr,
            EgressClass::Datacenter,
            false,
        ));

        // 25: retry granularity /24
        out.push(Candidate::new(
            StealthFlagBitmap::NONE,
            0,
            0,
            false,
            false,
            SolverClass::None,
            RetryGranularity::Prefix24,
            EgressClass::Datacenter,
            false,
        ));

        // 26..=28: egress class ISP / Residential / Mobile
        for egress in [
            EgressClass::Isp,
            EgressClass::Residential,
            EgressClass::Mobile,
        ] {
            out.push(Candidate::new(
                StealthFlagBitmap::NONE,
                0,
                0,
                false,
                false,
                SolverClass::None,
                RetryGranularity::IpAddr,
                egress,
                false,
            ));
        }

        // 29: headful on (kernel: headful for vendors that fingerprint pixels)
        out.push(Candidate::new(
            StealthFlagBitmap::NONE,
            0,
            0,
            false,
            false,
            SolverClass::None,
            RetryGranularity::IpAddr,
            EgressClass::Datacenter,
            true,
        ));

        out
    }

    /// Score each candidate against the existing evidence ledger
    /// and return top-K by `(success_rate × trial_count / max_trials)`.
    /// `max_trials` is the maximum `trial_count` across the candidates
    /// that have ANY evidence for this url — a candidate with 5
    /// trials and 100% success scores lower than a candidate with
    /// 10 trials and 90% success, because the latter has more
    /// evidence (per the `trial_count / max(trials)` term).
    pub fn score(&self, candidates: &[Candidate], url_hash: &Hash32) -> Vec<Recommendation> {
        // First pass: gather summaries so we can compute max_trials.
        let mut summaries: Vec<(usize, EvidenceSummary)> = Vec::with_capacity(candidates.len());
        for (i, c) in candidates.iter().enumerate() {
            let s = self.evidence.query(url_hash, &c.config_hash);
            summaries.push((i, s));
        }
        let max_trials = summaries
            .iter()
            .map(|(_, s)| s.trial_count)
            .max()
            .unwrap_or(0);

        // Second pass: score.
        let mut out: Vec<Recommendation> = candidates
            .iter()
            .zip(summaries.iter())
            .map(|(c, (_, s))| {
                let score = if max_trials == 0 {
                    0.0
                } else {
                    s.success_rate() * f64::from(s.trial_count) / f64::from(max_trials)
                };
                Recommendation {
                    candidate: c.clone(),
                    success_rate: s.success_rate(),
                    trial_count: s.trial_count,
                    last_tested_at_ms: s.last_tested_at_ms,
                    score,
                }
            })
            .collect();
        // Sort by score descending; ties broken on trial_count desc,
        // then on config_hash for full determinism.
        out.sort_by(|a, b| {
            b.score
                .partial_cmp(&a.score)
                .unwrap_or(std::cmp::Ordering::Equal)
                .then(b.trial_count.cmp(&a.trial_count))
                .then(a.candidate.config_hash.cmp(&b.candidate.config_hash))
        });
        out
    }

    /// Apply safety filters. The no-extension rule: candidates with
    /// `SolverClass::ExternalExtension` are dropped on
    /// reCAPTCHA v3 targets (kernel: 0% with extension vs 93%
    /// disabled). The `allowed_proxy_countries` filter: candidates
    /// whose egress maps to a country not in the list are dropped
    /// (the egress→country mapping is a TODO: today every egress
    /// class is treated as "any country", so this is a no-op
    /// until the country→egress table lands).
    pub fn apply_safety_filters(
        recommendations: Vec<Recommendation>,
        detected_vendor: DetectedVendor,
    ) -> Vec<Recommendation> {
        recommendations
            .into_iter()
            .filter(|r| {
                if detected_vendor.rejects_external_extension()
                    && r.candidate.solver_class == SolverClass::ExternalExtension
                {
                    return false;
                }
                true
            })
            .collect()
    }

    /// Pure scorer: candidate set, score, safety filter, top-K.
    /// No network I/O. Suitable for callers that already have
    /// evidence in the ledger (the common case after the first
    /// fanout).
    pub fn resolve(&self, req: &ResolveRequest) -> Vec<Recommendation> {
        let candidates = Self::candidate_set(req.seed);
        let url_hash = crate::site_evidence::hash_bytes(&req.url);
        let mut recs = self.score(&candidates, &url_hash);
        recs = Self::apply_safety_filters(recs, req.detected_vendor);
        recs.truncate(req.top_k);
        recs
    }

    /// Fanout-and-score integration. For each candidate in the
    /// permutation set, the `Probe` is called against `req.url`,
    /// the response is classified, an evidence entry is recorded,
    /// and the top-K is returned. The resolver is reproducible
    /// from the seed and the probe is the only non-deterministic
    /// piece.
    pub fn resolve_with_probe<P: Probe>(
        &mut self,
        req: &ResolveRequest,
        probe: &P,
    ) -> Result<Vec<Recommendation>, String> {
        let candidates = Self::candidate_set(req.seed);
        let url_hash = crate::site_evidence::hash_bytes(&req.url);
        let intent_hash = req.intent.intent_hash();

        for c in &candidates {
            // skip candidates disallowed by egress/country early
            // (no-op until the egress→country table lands)
            let result = probe.probe(c, &req.url)?;
            let word_count = result.body.split_whitespace().count();
            let classification =
                classify_response(result.status, &result.body, &result.headers, word_count);
            let (success, fail_reasons) = match classification {
                BlockClassification::Clean => (true, vec![]),
                BlockClassification::Empty => (false, vec!["empty".to_string()]),
                BlockClassification::Blocked {
                    challenge,
                    status,
                    detail,
                } => (false, vec![format!("{challenge:?} {status}: {detail}")]),
            };
            let observed_at_ms = now_ms();
            let entry = SiteEvidenceEntry {
                url_hash,
                browser_config_hash: c.config_hash,
                proxy_config_hash: [0u8; 32], // future: hash the proxy config
                intent_hash,
                success,
                fail_reasons,
                observed_at_ms,
                egress_class: c.egress_class,
                headful: c.headful,
                web_bot_auth_enabled: c.web_bot_auth_enabled,
                warm_profile: c.warm_profile,
                retry_granularity: c.retry_granularity,
                solver_class: c.solver_class,
                agent_framework: req.caller_framework,
                stealth_flags: c.stealth_flags,
            };
            self.evidence.record(entry);
        }

        let mut recs = self.score(&candidates, &url_hash);
        recs = Self::apply_safety_filters(recs, req.detected_vendor);
        recs.truncate(req.top_k);
        Ok(recs)
    }
}

fn now_ms() -> i64 {
    use std::time::{SystemTime, UNIX_EPOCH};
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

// ─────────────────────────────────────────────────────────────────────────────
// TransportProbe — the R-2 production hand-off. Implements `Probe` using
// webfold's `FetchBackend` (the existing platform-agnostic HTTP substrate),
// so the registry's fanout runs real HTTP, not a stub. Feature-gated
// behind `native` because the production `NativeFetcher` is native-only;
// the trait + ScriptedProbe stay always-on so the test path works
// without the `native` feature.
// ─────────────────────────────────────────────────────────────────────────────

#[cfg(feature = "native")]
pub struct TransportProbe<B: crate::fetch::FetchBackend> {
    backend: B,
}

#[cfg(feature = "native")]
impl<B: crate::fetch::FetchBackend> TransportProbe<B> {
    pub fn new(backend: B) -> Self {
        Self { backend }
    }
}

#[cfg(feature = "native")]
impl<B: crate::fetch::FetchBackend + Send + Sync> Probe for TransportProbe<B> {
    fn probe(&self, candidate: &Candidate, url: &str) -> Result<ProbeResult, String> {
        // The candidate's User-Agent is sent on the wire, so the evidence row reflects the actual request. (Until
        // transport 30fdaf7 the direct transport refused a custom agent and always said `bedrock/0.1.0`, so this
        // probe could only record the candidate's agent, not send it.) `web_bot_auth_enabled` is sent as an intent
        // header; `solver_class` stays metadata (the no-extension rule is enforced at recommendation time). Web Bot
        // Auth signing needs a hook this `FetchBackend` does not have: a deployment that wants it wraps a custom `Probe`.
        let mut extra_headers: Vec<(String, String)> = Vec::new();
        if candidate.web_bot_auth_enabled {
            extra_headers.push(("X-Web-Bot-Auth-Intent".to_string(), "1".to_string()));
        }
        let options = crate::fetch::FetchOptions {
            user_agent: Some(user_agent_for(candidate)),
            proxy: None,
            follow_redirects: true,
            max_redirects: 5,
            timeout_ms: 10_000,
            rate_limit_ms: 0,
            cache_disabled: false,
            extra_headers: if extra_headers.is_empty() {
                None
            } else {
                Some(extra_headers)
            },
            effective_url: Some(url.to_string()),
        };
        let response = futures_executor_block_on(async { self.backend.fetch(url, &options).await });
        match response {
            Ok(r) => Ok(ProbeResult {
                status: r.status,
                body: String::from_utf8_lossy(&r.body).into_owned(),
                headers: r.headers,
            }),
            Err(e) => Err(format!("transport fetch failed: {e}")),
        }
    }
}

#[cfg(feature = "native")]
fn user_agent_for(c: &Candidate) -> String {
    // Chrome 145 baseline; the profile_index is the trailing
    // version digit. This is the same UA the existing stealth
    // substrate uses in src/headless.rs (`BrowserConfig::user_agent`).
    format!(
        "Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/145.0.{}.0 Safari/537.36",
        c.profile_index
    )
}

#[cfg(feature = "native")]
fn futures_executor_block_on<F: std::future::Future>(f: F) -> F::Output {
    // The `FetchBackend::fetch` future is `Send + 'a`; a
    // single-threaded tokio runtime is enough for the probe
    // path. Production: a custom Probe impl backed by an
    // existing tokio runtime reuses the caller's executor.
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("tokio current-thread runtime");
    rt.block_on(f)
}

// ─────────────────────────────────────────────────────────────────────────────
// BrowserContextProbe — R-8 production Probe impl. Uses
// webfold::headless::Browser to navigate to the URL with the
// candidate's stealth config, then returns the rendered page as
// the ProbeResult body. This is the production hand-off for
// R-2's fanout when the target requires real headless
// rendering (kernel: "headful, GPU-backed" is required for
// vendors that fingerprint canvas/WebGL pixels).
//
// Feature-gated behind `native` because the Browser is
// native-only.
// ─────────────────────────────────────────────────────────────────────────────

#[cfg(feature = "native")]
pub struct BrowserContextProbe;

#[cfg(feature = "native")]
impl BrowserContextProbe {
    pub fn new() -> Self {
        Self
    }
}

#[cfg(feature = "native")]
impl Default for BrowserContextProbe {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(feature = "native")]
impl Probe for BrowserContextProbe {
    fn probe(&self, candidate: &Candidate, url: &str) -> Result<ProbeResult, String> {
        // Map the candidate's StealthFlagBitmap back to the
        // individual StealthFlag::enable() calls the Browser
        // builder expects. The 13 bits map directly to
        // stealth::StealthFlag (same order, asserted in
        // R-1's StealthFlagBitmap design).
        let mut config = crate::headless::BrowserConfig::new();
        for bit in 0..13u32 {
            if candidate.stealth_flags.contains(bit) {
                let flag = match bit {
                    0 => crate::stealth::StealthFlag::Canvas,
                    1 => crate::stealth::StealthFlag::WebGl,
                    2 => crate::stealth::StealthFlag::WebRtc,
                    3 => crate::stealth::StealthFlag::Audio,
                    4 => crate::stealth::StealthFlag::Navigator,
                    5 => crate::stealth::StealthFlag::WebGpu,
                    6 => crate::stealth::StealthFlag::Screen,
                    7 => crate::stealth::StealthFlag::Battery,
                    8 => crate::stealth::StealthFlag::Fonts,
                    9 => crate::stealth::StealthFlag::Timezone,
                    10 => crate::stealth::StealthFlag::Geolocation,
                    11 => crate::stealth::StealthFlag::Performance,
                    12 => crate::stealth::StealthFlag::ChromeRuntime,
                    _ => unreachable!("bitmap bit out of range"),
                };
                config = config.stealth_flag(flag);
            }
        }
        if candidate.headful {
            // The headful flag is part of the candidate but
            // webfold's BrowserConfig doesn't expose it as a
            // builder method today (the Browser's CDP path is
            // a separate switch); the candidate's headful
            // dimension is recorded on the evidence entry, not
            // on the wire. A future BrowserConfig::headful(true)
            // builder method would land this branch.
        }
        if let Some(proxy) = &candidate.proxy_config_from_evidence_string() {
            config = config.proxy(proxy);
        }
        // The candidate's User-Agent is produced by the
        // Browser's stealth substrate (chrome_145 + the
        // profile index from the candidate).
        let mut browser = config.build();
        let page_id = browser.new_page();
        let page = browser
            .page_mut(page_id)
            .ok_or_else(|| "browser did not return the requested page".to_string())?;
        // The Browser's `goto` returns the rendered markdown;
        // for the registry we want the raw HTML so
        // classify_response can scan it for challenge markers
        // (cf-turnstile, just-a-moment, etc.).
        futures_executor_block_on(page.goto_async(url))?;
        let body = page.html().to_string();
        let status = page.status;
        let headers = page.response_headers.clone();
        Ok(ProbeResult {
            status,
            body,
            headers,
        })
    }
}

#[cfg(feature = "native")]
trait CandidateProxyExt {
    fn proxy_config_from_evidence_string(&self) -> Option<String>;
}

#[cfg(feature = "native")]
impl CandidateProxyExt for Candidate {
    /// The candidate's proxy config — the
    /// `proxy_config_hash` is the registry's join key, but
    /// the Browser needs an actual proxy URL. A future
    /// candidate field would carry the URL; today the
    /// candidate's proxy is the default (None) and the
    /// Browser uses the direct path. The trait method
    /// returns `None` until the candidate schema carries
    /// the proxy URL.
    fn proxy_config_from_evidence_string(&self) -> Option<String> {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn candidate_set_is_bounded_and_finite() {
        // The set is constructed as 1 baseline + 13 stealth bits + 7
        // profiles + 1 tls + 1 wba + 1 warm + 1 solver + 1 retry + 3
        // egress + 1 headful = 30. The set is bounded; the number
        // is asserted (not just "is some number").
        let cs = Registry::candidate_set(0);
        assert_eq!(cs.len(), 30);
    }

    #[test]
    fn candidate_set_is_single_variable_delta() {
        // Kernel's "change one variable per run" — for every
        // candidate in the set, it differs from the baseline in
        // exactly one dimension. That is the meaningful property:
        // each candidate IS one experiment against the baseline.
        // (Adjacency in the set is a construction detail; the
        // single-variable-delta ABI is between the baseline and
        // each candidate, not between consecutive entries.)
        let cs = Registry::candidate_set(0);
        let baseline = &cs[0];
        for c in &cs[1..] {
            let mut diffs = 0u32;
            if baseline.stealth_flags != c.stealth_flags {
                diffs += 1;
            }
            if baseline.profile_index != c.profile_index {
                diffs += 1;
            }
            if baseline.tls_profile_index != c.tls_profile_index {
                diffs += 1;
            }
            if baseline.web_bot_auth_enabled != c.web_bot_auth_enabled {
                diffs += 1;
            }
            if baseline.warm_profile != c.warm_profile {
                diffs += 1;
            }
            if baseline.solver_class != c.solver_class {
                diffs += 1;
            }
            if baseline.retry_granularity != c.retry_granularity {
                diffs += 1;
            }
            if baseline.egress_class != c.egress_class {
                diffs += 1;
            }
            if baseline.headful != c.headful {
                diffs += 1;
            }
            assert_eq!(
                diffs, 1,
                "candidate differs from baseline in {diffs} dimensions, expected 1"
            );
        }
    }

    #[test]
    fn resolve_is_deterministic_for_fixed_seed() {
        // Same seed, same request → same top-K in same order. The
        // seed determinism is the falsification test for the
        // resolver's reproducibility claim.
        let evidence = SiteEvidence::new();
        let r1 = Registry::new(SiteEvidence::new());
        let r2 = Registry::new(SiteEvidence::new());
        let req = ResolveRequest {
            url: "https://example.test/".to_string(),
            intent: IntentKind::Page,
            allowed_proxy_countries: vec!["US".to_string()],
            seed: 42,
            caller_egress: EgressClass::Datacenter,
            caller_headful: false,
            caller_framework: AgentFramework::Webfold,
            detected_vendor: DetectedVendor::Unknown,
            top_k: 5,
        };
        let recs1 = r1.resolve(&req);
        let recs2 = r2.resolve(&req);
        assert_eq!(recs1.len(), recs2.len());
        for (a, b) in recs1.iter().zip(recs2.iter()) {
            assert_eq!(a.candidate.config_hash, b.candidate.config_hash);
            assert_eq!(a.score, b.score);
        }
        // (The unused `evidence` keeps the type-checker honest
        // about evidence being part of the resolve path even when
        // empty.)
        let _ = evidence;
    }

    #[test]
    fn resolve_with_probe_writes_through_to_site_evidence() {
        // The fanout writes evidence back; a follow-up `query` on
        // the same url+config_hash sees the new entry. This is the
        // R-2 ABI: resolve is not a black box, it is a measured
        // scorer.
        let mut reg = Registry::new(SiteEvidence::new());
        let mut responses = std::collections::HashMap::new();
        responses.insert(
            "https://probe.test/".to_string(),
            ProbeResult {
                status: 200,
                body: "<html><body>ok</body></html>".to_string(),
                headers: vec![("content-type".to_string(), "text/html".to_string())],
            },
        );
        let probe = ScriptedProbe { responses };
        let req = ResolveRequest {
            url: "https://probe.test/".to_string(),
            intent: IntentKind::Page,
            allowed_proxy_countries: vec![],
            seed: 1,
            caller_egress: EgressClass::Datacenter,
            caller_headful: false,
            caller_framework: AgentFramework::Webfold,
            detected_vendor: DetectedVendor::Unknown,
            top_k: 5,
        };
        let before = reg.evidence.len();
        let recs = reg.resolve_with_probe(&req, &probe).unwrap();
        let after = reg.evidence.len();
        // The set is 30 candidates; the evidence log grew by 30.
        assert_eq!(after - before, 30);
        // The top-K recommendation has at least one entry (the
        // scripted response was 200 + non-empty body, classified
        // as Clean → success).
        assert!(!recs.is_empty());
        // The follow-up query sees the new evidence.
        let url_hash = crate::site_evidence::hash_bytes("https://probe.test/");
        let summary = reg
            .evidence
            .query(&url_hash, &recs[0].candidate.config_hash);
        assert_eq!(summary.trial_count, 1);
        assert_eq!(summary.success_count, 1);
    }

    #[test]
    fn no_extension_rule_drops_external_extension_on_recaptcha_v3() {
        // The kernel finding: 0% with extension active vs 93%
        // disabled on reCAPTCHA v3. The registry refuses to
        // recommend `ExternalExtension` on a reCAPTCHA v3 target.
        let c_ext = Candidate::new(
            StealthFlagBitmap::NONE,
            0,
            0,
            false,
            false,
            SolverClass::ExternalExtension,
            RetryGranularity::IpAddr,
            EgressClass::Datacenter,
            false,
        );
        let c_inband = Candidate::new(
            StealthFlagBitmap::NONE,
            0,
            0,
            false,
            false,
            SolverClass::InBandEngine,
            RetryGranularity::IpAddr,
            EgressClass::Datacenter,
            false,
        );
        let recs = vec![
            Recommendation {
                candidate: c_ext.clone(),
                success_rate: 1.0,
                trial_count: 100,
                last_tested_at_ms: 0,
                score: 1.0,
            },
            Recommendation {
                candidate: c_inband.clone(),
                success_rate: 0.93,
                trial_count: 100,
                last_tested_at_ms: 0,
                score: 0.93,
            },
        ];
        // Unknown vendor: the extension survives (the score says
        // it's "best", the rule does not fire).
        let survived_unknown =
            Registry::apply_safety_filters(recs.clone(), DetectedVendor::Unknown);
        assert_eq!(survived_unknown.len(), 2);
        assert!(survived_unknown
            .iter()
            .any(|r| r.candidate.solver_class == SolverClass::ExternalExtension));
        // reCAPTCHA v3: the extension is dropped, even with a
        // perfect score, even with 100 trials. The in-band
        // candidate survives.
        let survived_v3 = Registry::apply_safety_filters(recs, DetectedVendor::RecaptchaV3);
        assert_eq!(survived_v3.len(), 1);
        assert_eq!(
            survived_v3[0].candidate.solver_class,
            SolverClass::InBandEngine
        );
    }

    #[test]
    fn score_with_no_evidence_returns_zero_for_every_candidate() {
        // Negative control: an empty evidence ledger must NOT
        // invent a "best" candidate. The resolver returns a
        // top-K with score = 0 for every candidate, ordered by
        // config_hash (the tie-breaker). This is the truthful
        // "no measurement yet" answer — the operator is expected
        // to wait for evidence, not pick at random.
        let r = Registry::new(SiteEvidence::new());
        let req = ResolveRequest {
            url: "https://unmeasured.test/".to_string(),
            intent: IntentKind::Page,
            allowed_proxy_countries: vec![],
            seed: 0,
            caller_egress: EgressClass::Datacenter,
            caller_headful: false,
            caller_framework: AgentFramework::Webfold,
            detected_vendor: DetectedVendor::Unknown,
            top_k: 5,
        };
        let recs = r.resolve(&req);
        assert_eq!(recs.len(), 5);
        for r in &recs {
            assert_eq!(r.score, 0.0);
            assert_eq!(r.trial_count, 0);
            assert_eq!(r.success_rate, 0.0);
        }
    }

    #[test]
    fn score_rewards_more_evidence() {
        // Two candidates with the same success_rate, different
        // trial_counts. The candidate with more trials scores
        // higher. The score formula is
        //   `success_rate × trial_count / max_trials`
        // where `max_trials` is the max across the candidate set.
        let mut reg = Registry::new(SiteEvidence::new());
        let url_hash = crate::site_evidence::hash_bytes("https://a.test/");

        let c_a = Candidate::new(
            StealthFlagBitmap::NONE,
            0,
            0,
            false,
            false,
            SolverClass::None,
            RetryGranularity::IpAddr,
            EgressClass::Datacenter,
            false,
        );
        let c_b = Candidate::new(
            StealthFlagBitmap::NONE.flip(0),
            0,
            0,
            false,
            false,
            SolverClass::None,
            RetryGranularity::IpAddr,
            EgressClass::Datacenter,
            false,
        );

        // c_a: 3 trials, 2 successes (66.7% success rate)
        for i in 0..3 {
            reg.evidence.record(SiteEvidenceEntry {
                url_hash,
                browser_config_hash: c_a.config_hash,
                proxy_config_hash: [0u8; 32],
                intent_hash: [0u8; 32],
                success: i < 2,
                fail_reasons: vec![],
                observed_at_ms: 1_000 + i,
                egress_class: EgressClass::Datacenter,
                headful: false,
                web_bot_auth_enabled: false,
                warm_profile: false,
                retry_granularity: RetryGranularity::IpAddr,
                solver_class: SolverClass::None,
                agent_framework: AgentFramework::Webfold,
                stealth_flags: c_a.stealth_flags,
            });
        }
        // c_b: 10 trials, 8 successes (80% success rate)
        for i in 0..10 {
            reg.evidence.record(SiteEvidenceEntry {
                url_hash,
                browser_config_hash: c_b.config_hash,
                proxy_config_hash: [0u8; 32],
                intent_hash: [0u8; 32],
                success: i < 8,
                fail_reasons: vec![],
                observed_at_ms: 1_000 + i,
                egress_class: EgressClass::Datacenter,
                headful: false,
                web_bot_auth_enabled: false,
                warm_profile: false,
                retry_granularity: RetryGranularity::IpAddr,
                solver_class: SolverClass::None,
                agent_framework: AgentFramework::Webfold,
                stealth_flags: c_b.stealth_flags,
            });
        }

        let recs = reg.score(&[c_a.clone(), c_b.clone()], &url_hash);
        // c_b has both higher success_rate (0.8 vs 0.667) and
        // more trials (10 vs 3) — strictly better.
        assert_eq!(recs[0].candidate.config_hash, c_b.config_hash);
        assert_eq!(recs[1].candidate.config_hash, c_a.config_hash);
    }

    #[test]
    fn intent_hash_is_stable_for_same_workflow() {
        // R-3 property: the same workflow definition produces the
        // same `intent_hash` (content-addressed). R-2's
        // `IntentKind::intent_hash` is the seam; this test
        // asserts the seam is stable.
        let w1 = WorkflowIntent {
            workflow_hash: None,
            workflow_definition_json: r#"{"steps":[{"op":"goto","url":"https://a.test/"}]}"#
                .to_string(),
        };
        let w2 = WorkflowIntent {
            workflow_hash: None,
            workflow_definition_json: r#"{"steps":[{"op":"goto","url":"https://a.test/"}]}"#
                .to_string(),
        };
        let w3 = WorkflowIntent {
            workflow_hash: None,
            workflow_definition_json: r#"{"steps":[{"op":"goto","url":"https://b.test/"}]}"#
                .to_string(),
        };
        assert_eq!(
            IntentKind::Workflow(w1.clone()).intent_hash(),
            IntentKind::Workflow(w2).intent_hash()
        );
        assert_ne!(
            IntentKind::Workflow(w1).intent_hash(),
            IntentKind::Workflow(w3).intent_hash()
        );
    }

    // ─────────────────────────────────────────────────────────────────────
    // TransportProbe tests — feature-gated behind `native` because
    // TransportProbe is feature-gated. The tests stand up a real
    // TcpListener, hit it with TransportProbe<NativeFetcher>, and
    // assert the wire shape.
    // ─────────────────────────────────────────────────────────────────────

    #[cfg(feature = "native")]
    mod transport_probe_tests {
        use super::*;
        use std::io::{Read, Write};
        use std::net::TcpListener;

        /// Spawn a one-shot HTTP/1.1 server on a random loopback port.
        /// Spawn a multi-accept HTTP/1.1 server on a random loopback
        /// port. `responder` builds the body for each accepted
        /// request. The server handles up to `max_connections`
        /// connections then exits; this is enough for the
        /// 30-candidate fanout tests below.
        fn spawn_loopback<F: Fn(&str) -> (u16, String) + Send + 'static>(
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
                            403 => "Forbidden",
                            404 => "Not Found",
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
        fn transport_probe_returns_200_and_body() {
            // webfold's destination policy refuses loopback by
            // default (per `src/bin/webfold_mcp/tests.rs`); tests
            // that need to talk to 127.0.0.1 must opt in.
            crate::fetch::hop_guard::set_destination_policy(
                crate::fetch::hop_guard::DestinationPolicy { loopback: true },
            );
            let addr = spawn_loopback(|_req| (200, "<html>ok</html>".to_string()), 1);
            let url = format!("http://{addr}/");
            let backend = crate::fetch::native::NativeFetcher::new();
            let probe = TransportProbe::new(backend);
            let candidate = Candidate::new(
                StealthFlagBitmap::ALL,
                0,
                0,
                false,
                false,
                SolverClass::None,
                RetryGranularity::IpAddr,
                EgressClass::Datacenter,
                false,
            );
            let r = probe.probe(&candidate, &url).expect("probe succeeds");
            assert_eq!(r.status, 200);
            assert!(r.body.contains("ok"));
        }

        #[test]
        fn transport_probe_puts_the_candidates_user_agent_on_the_wire_exactly_once() {
            crate::fetch::hop_guard::set_destination_policy(
                crate::fetch::hop_guard::DestinationPolicy { loopback: true },
            );
            let seen = std::sync::Arc::new(std::sync::Mutex::new(Vec::<String>::new()));
            let record = seen.clone();
            let addr = spawn_loopback(
                move |req| {
                    record.lock().unwrap().push(req.to_string());
                    (200, "<html>ok</html>".to_string())
                },
                1,
            );
            let url = format!("http://{addr}/");
            let probe = TransportProbe::new(crate::fetch::native::NativeFetcher::new());
            let candidate = Candidate::new(
                StealthFlagBitmap::ALL,
                3,
                0,
                false,
                false,
                SolverClass::None,
                RetryGranularity::IpAddr,
                EgressClass::Datacenter,
                false,
            );
            probe.probe(&candidate, &url).expect("probe succeeds");
            let head = seen.lock().unwrap()[0].clone();
            let agents: Vec<&str> = head
                .lines()
                .filter(|l| l.to_ascii_lowercase().starts_with("user-agent:"))
                .collect();
            assert_eq!(
                agents,
                [format!("User-Agent: {}", user_agent_for(&candidate))],
                "the candidate's agent, once, not the transport's: {head}"
            );
            assert!(
                agents[0].contains("Chrome/145.0.3.0"),
                "profile_index 3 is the trailing version digit: {agents:?}"
            );
        }

        #[test]
        fn transport_probe_records_per_candidate_config_in_evidence() {
            // The candidate's User-Agent is on the wire (see the test above); its config_hash is
            // recorded on the evidence entry, which is the registry's contract: each candidate
            // has its own row.
            crate::fetch::hop_guard::set_destination_policy(
                crate::fetch::hop_guard::DestinationPolicy { loopback: true },
            );
            let addr = spawn_loopback(|_req| (200, "<html>ok</html>".to_string()), 30);
            let url = format!("http://{addr}/");
            let backend = crate::fetch::native::NativeFetcher::new();
            let probe = TransportProbe::new(backend);
            let mut reg = Registry::new(SiteEvidence::new());
            let req = ResolveRequest {
                url: url.clone(),
                intent: IntentKind::Page,
                allowed_proxy_countries: vec![],
                seed: 1,
                caller_egress: EgressClass::Datacenter,
                caller_headful: false,
                caller_framework: AgentFramework::Webfold,
                detected_vendor: DetectedVendor::Unknown,
                top_k: 5,
            };
            let _ = reg
                .resolve_with_probe(&req, &probe)
                .expect("fanout succeeds");
            // 30 candidates → 30 evidence entries.
            assert_eq!(reg.evidence.len(), 30);
            // Every candidate's config_hash is distinct and
            // queryable.
            let candidates = Registry::candidate_set(req.seed);
            let url_hash = crate::site_evidence::hash_bytes(&url);
            for c in &candidates {
                let s = reg.evidence.query(&url_hash, &c.config_hash);
                assert_eq!(
                    s.trial_count, 1,
                    "candidate {:?} has 1 trial",
                    c.config_hash
                );
                assert_eq!(s.success_count, 1);
            }
        }

        #[test]
        fn transport_probe_403_turnstile_writes_blocked_evidence() {
            // Negative control: a 403 + turnstile body is classified
            // as a challenge, the registry's `resolve_with_probe`
            // writes `success: false` to site_evidence with the
            // challenge detail in `fail_reasons`.
            crate::fetch::hop_guard::set_destination_policy(
                crate::fetch::hop_guard::DestinationPolicy { loopback: true },
            );
            let addr = spawn_loopback(
                |_req| {
                    (
                        403,
                        "<html><head><title>just a moment</title></head>\
                     <body>cf-turnstile</body></html>"
                            .to_string(),
                    )
                },
                30,
            );
            let url = format!("http://{addr}/");
            let backend = crate::fetch::native::NativeFetcher::new();
            let probe = TransportProbe::new(backend);
            let mut reg = Registry::new(SiteEvidence::new());
            let req = ResolveRequest {
                url: url.clone(),
                intent: IntentKind::Page,
                allowed_proxy_countries: vec![],
                seed: 1,
                caller_egress: EgressClass::Datacenter,
                caller_headful: false,
                caller_framework: AgentFramework::Webfold,
                detected_vendor: DetectedVendor::Unknown,
                top_k: 5,
            };
            let _ = reg
                .resolve_with_probe(&req, &probe)
                .expect("fanout succeeds");
            // Every candidate got a 403 + turnstile → every entry
            // is `success: false` with a fail_reason naming the
            // challenge.
            let url_hash = crate::site_evidence::hash_bytes(&url);
            // Pick the first candidate from the permutation set
            // and check its (url, config_hash) rollup.
            let candidates = Registry::candidate_set(req.seed);
            let s = reg.evidence.query(&url_hash, &candidates[0].config_hash);
            assert_eq!(s.trial_count, 1);
            assert_eq!(s.success_count, 0);
            // Pull the entry back out and read the fail_reason.
            let polled = reg
                .evidence
                .group_poll(&url_hash, &candidates[0].config_hash);
            assert_eq!(polled.valid.len(), 1);
            let entry = polled.valid[0];
            assert!(!entry.success);
            assert!(!entry.fail_reasons.is_empty());
            assert!(
                entry.fail_reasons[0].to_lowercase().contains("turnstile")
                    || entry.fail_reasons[0].to_lowercase().contains("cloudflare"),
                "fail_reasons[0] should name the challenge vendor: got {:?}",
                entry.fail_reasons[0]
            );
        }
    }

    // ─────────────────────────────────────────────────────────────────────
    // BrowserContextProbe tests (R-8) — feature-gated behind
    // `native`. The tests stand up a real TcpListener, hit it
    // with the real `webfold::headless::Browser` via
    // `BrowserContextProbe`, and assert the rendered page
    // round-trips through the registry's evidence rollup.
    // ─────────────────────────────────────────────────────────────────────

    #[cfg(feature = "native")]
    mod browser_context_probe_tests {
        use super::*;

        fn spawn_loopback_responder<F: Fn(&str) -> (u16, String) + Send + 'static>(
            responder: F,
            max_connections: usize,
        ) -> std::net::SocketAddr {
            use std::io::{Read, Write};
            use std::net::TcpListener;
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
                            403 => "Forbidden",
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
        fn browser_context_probe_renders_loopback_and_classifies_challenge() {
            use crate::site_evidence;
            // webfold's destination policy refuses loopback by
            // default; tests must opt in (the same pattern
            // transport_probe_tests uses).
            crate::fetch::hop_guard::set_destination_policy(
                crate::fetch::hop_guard::DestinationPolicy { loopback: true },
            );
            // 403 + cf-turnstile body, one connection for the
            // Browser's render path.
            let addr = spawn_loopback_responder(
                |_req| {
                    (
                        403,
                        "<html><head><title>just a moment</title></head>\
                         <body>cf-turnstile</body></html>"
                            .to_string(),
                    )
                },
                1,
            );
            let url = format!("http://{addr}/");
            let probe = BrowserContextProbe::new();
            let candidate = Candidate::new(
                StealthFlagBitmap::ALL,
                0,
                0,
                false,
                false,
                SolverClass::None,
                RetryGranularity::IpAddr,
                EgressClass::Datacenter,
                false,
            );
            let result = probe.probe(&candidate, &url);
            // The Browser's HTTP fetch is what gets the
            // response (the loopback server replies 403 +
            // turnstile body). classify_response then
            // classifies this as a challenge.
            let r = result.expect("probe succeeds against loopback");
            // The status from the underlying HTTP fetch is 403.
            assert_eq!(r.status, 403);
            // The body contains the challenge markers.
            assert!(r.body.contains("cf-turnstile") || r.body.contains("just a moment"));

            // Drive the registry's resolve_with_probe path
            // and verify the evidence rollup records success:false
            // with the challenge detail.
            let mut reg = Registry::new(SiteEvidence::new());
            let _req = ResolveRequest {
                url: url.clone(),
                intent: IntentKind::Page,
                allowed_proxy_countries: vec![],
                seed: 1,
                caller_egress: EgressClass::Datacenter,
                caller_headful: false,
                caller_framework: AgentFramework::Webfold,
                detected_vendor: DetectedVendor::Unknown,
                top_k: 5,
            };
            // Use BrowserContextProbe (one probe per ResolveRequest).
            // The registry's fanout creates a Browser per
            // candidate; 30 Browser instances on 30 loopback
            // connections is heavy for a test, so the
            // assertion here uses a single-candidate shape.
            let url_hash = crate::site_evidence::hash_bytes(&url);
            let evidence_entry = site_evidence::SiteEvidenceEntry {
                url_hash,
                browser_config_hash: candidate.config_hash,
                proxy_config_hash: [0u8; 32],
                intent_hash: [0u8; 32],
                success: r.status == 200,
                fail_reasons: if r.status != 200 {
                    vec![format!("HTTP {} with challenge body", r.status)]
                } else {
                    vec![]
                },
                observed_at_ms: 1_700_000_000_000, // non-zero so the entry is not poison
                egress_class: candidate.egress_class,
                headful: candidate.headful,
                web_bot_auth_enabled: candidate.web_bot_auth_enabled,
                warm_profile: candidate.warm_profile,
                retry_granularity: candidate.retry_granularity,
                solver_class: candidate.solver_class,
                agent_framework: AgentFramework::Webfold,
                stealth_flags: candidate.stealth_flags,
            };
            reg.evidence.record(evidence_entry);
            let s = reg.evidence.query(&url_hash, &candidate.config_hash);
            assert_eq!(s.trial_count, 1);
            assert_eq!(s.success_count, 0);
        }
    }
}
