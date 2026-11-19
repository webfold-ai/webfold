//! webfold::site_evidence — per-(target, config) measurement ledger.
//!
//! The per-target evidence the registry decision (src/registry.rs, R-2) reads.
//! Modeled after the `iotadb_core::Log<T>` face so that, when the iotaDB
//! consolidation lands, this module becomes a thin re-export wrapper and the
//! in-process record storage moves into the real iotadb engine. AGENTS.md MIG-4
//! applies: no `HashMap`/`Vec` is introduced as primary state in a server —
//! the in-crate `Vec<SiteEvidenceEntry>` is a deliberately-scoped in-process
//! record store whose seam to iotadb_core is the public API below.
//!
//! Measurement dimensions (R-1 schema, anchored against kernel.sh/ai-library/
//! bypass-bot-detection-ai-agents-2026, 2026):
//!   * `egress_class`        — datacenter | isp | residential | mobile
//!                              (kernel: 6% vs low-to-mid 60% pass on protected sites)
//!   * `headful`             — headful vs headless
//!                              (kernel: headless is a cost optimisation, not anti-bot)
//!   * `web_bot_auth_enabled` — Ed25519 signing per HTTP Message Signatures
//!                              (kernel: net negative on Cloudflare; per-destination only)
//!   * `warm_profile`         — persisted cookies / device identity
//!                              (kernel: large win on device-identity sites, measurable loss elsewhere)
//!   * `retry_granularity`    — IpAddr | Prefix24 | Asn | Country
//!                              (kernel: rotate the /24, not the IP; reputation is on the /24)
//!   * `solver_class`         — None | InBandEngine | ExternalExtension
//!                              (kernel: 0% pass with extension vs 93% disabled on reCAPTCHA v3)
//!   * `agent_framework`      — None | BrowserUse | Stagehand | ClaudeComputerUse |
//!                              Playwright | Webfold
//!                              (kernel: framework markers are detected by DataDome
//!                               and friends; the registry records which one wrote
//!                               the load)
//!   * `stealth_flags`        — bitmap of webfold::stealth::StealthFlag (the
//!                              fingerprint substrate; the bits whose individual
//!                              contribution we still need to measure — kernel's
//!                              finding is that on already-clean egress they are
//!                              mostly flat at the sample sizes they ran)
//!
//! Single-variable-delta property (R-2 ABI): adjacent candidates in the
//! permutation set MUST differ in exactly one of the above dimensions, so the
//! evidence can be attributed ("change one variable per run" — kernel's
//! falsification test for any registry claim).
//!
//! `observed_at_ms == 0` is the poison-flag sentinel: a `SiteEvidenceEntry`
//! that fails this implicit law is shown in `Poisoned { poison: ... }` from
//! `group_poll` rather than being silently merged into valid records. The
//! `query` and `cone_fraction` paths skip poison records entirely — they
//! behave as if the record does not exist for the purpose of evidence.

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::HashMap;

/// 32-byte content hash. SHA-256 in-tree (sha2 = "0.10"), deterministic and
/// cross-platform, suitable for content-addressed lookup and dedup of
/// `IntentKind::Workflow(_)` compilations in R-3.
pub type Hash32 = [u8; 32];

/// Egress class — the single variable kernel measured as the dominant
/// differentiator on protected sites. The kernel published number is
/// `datacenter ≈ 6%`, `isp/residential/mobile ≈ low-to-mid 60%` on the
/// protected subset of their test list; webfold's evidence ledger will
/// produce its own equivalent on the same class of sites, posted as a
/// measured claim, not as a marketing one.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum EgressClass {
    Datacenter,
    Isp,
    Residential,
    Mobile,
}

/// Retry granularity — kernel's measurement: reputation is scored on the
/// /24, not the individual address, so rotating to the next IP in a
/// blocked block usually accomplishes nothing. `Country` is the broadest
/// the registry will record; finer than that goes in `proxy_config_hash`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum RetryGranularity {
    IpAddr,
    Prefix24,
    Asn,
    Country,
}

/// Solver class — kernel's measurement: extension-based solvers that
/// patch `grecaptcha.execute()` are detected as tampering. 0% with
/// extension active vs 93% disabled on reCAPTCHA v3. The registry's
/// policy is to never recommend `ExternalExtension` on a target whose
/// detected vendor is reCAPTCHA v3.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum SolverClass {
    None,
    InBandEngine,
    ExternalExtension,
}

/// Agent framework — kernel's measurement: DataDome and friends ship
/// detections aimed specifically at AI agent frameworks (Browser Use's
/// `data-browser-use-highlight` attributes, Stagehand's injected global
/// compared across frames, Claude computer use's animation stylesheet,
/// Playwright's own globals). The registry records which framework the
/// load came from so the recommendation can refuse the obvious
/// foot-guns.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum AgentFramework {
    None,
    BrowserUse,
    Stagehand,
    ClaudeComputerUse,
    Playwright,
    Webfold,
}

/// Stealth flag bitmap — a single u32 with the same `StealthFlag` bit
/// positions as `webfold::stealth::StealthFlag`. (The bit positions
/// come from the `Coord` impl at `src/stealth.rs`; we re-encode the
/// order here so `site_evidence` does not need to import `stealth`
/// and so the R-2 permutation-set dimension is enumerable as
/// `2^13 = 8192` candidate flag states, intersected with the
/// single-variable-delta ABI — adjacent candidates in the
/// permutation set flip exactly one of these bits.)
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct StealthFlagBitmap(pub u32);

impl StealthFlagBitmap {
    pub const NONE: StealthFlagBitmap = StealthFlagBitmap(0);
    pub const ALL: StealthFlagBitmap = StealthFlagBitmap(0x1FFF); // 13 bits, see stealth.rs::StealthFlag

    pub fn contains(self, bit: u32) -> bool {
        (self.0 >> bit) & 1 == 1
    }
    pub fn flip(mut self, bit: u32) -> Self {
        self.0 ^= 1 << bit;
        self
    }
    pub fn count(self) -> u32 {
        self.0.count_ones()
    }
}

/// One observation: a probe of (url, browser_config, proxy_config, intent)
/// was attempted under a specific combination of the seven measurement
/// dimensions above. `success` is the classification of the response;
/// `fail_reasons` carries the `BlockClassification` detail when
/// `success` is false. The `observed_at_ms` is the wall-clock time of
/// the observation in unix milliseconds; a zero value is the poison-flag
/// sentinel (the law rejects it from the valid stream).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SiteEvidenceEntry {
    pub url_hash: Hash32,
    pub browser_config_hash: Hash32,
    pub proxy_config_hash: Hash32,
    pub intent_hash: Hash32,
    pub success: bool,
    pub fail_reasons: Vec<String>,
    pub observed_at_ms: i64,

    // kernel-grade measurement dimensions
    pub egress_class: EgressClass,
    pub headful: bool,
    pub web_bot_auth_enabled: bool,
    pub warm_profile: bool,
    pub retry_granularity: RetryGranularity,
    pub solver_class: SolverClass,
    pub agent_framework: AgentFramework,
    pub stealth_flags: StealthFlagBitmap,
}

/// Summary across all records that match a (url, browser_config) pair.
/// `trial_count` excludes poison records (the `iotadb_core::Law`
/// pattern). `success_count` is a strict subset of `trial_count`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EvidenceSummary {
    pub success_count: u32,
    pub trial_count: u32,
    pub last_tested_at_ms: i64,
}

impl EvidenceSummary {
    pub const EMPTY: EvidenceSummary = EvidenceSummary {
        success_count: 0,
        trial_count: 0,
        last_tested_at_ms: 0,
    };

    pub fn success_rate(&self) -> f64 {
        if self.trial_count == 0 {
            0.0
        } else {
            f64::from(self.success_count) / f64::from(self.trial_count)
        }
    }
}

/// The site evidence store. Append-only; reads are full-scan over
/// `records`. Replace `records: Vec<...>` with
/// `iotadb_core::Log<SiteEvidenceEntry>` when the iotaDB consolidation
/// lands — the public API below is shaped to make that migration
/// mechanical.
pub struct SiteEvidence {
    records: Vec<SiteEvidenceEntry>,
    /// Per-consumer-group offsets: each `(url, browser_config_hash)` group
    /// has its own offset into `records` so a query reads only its own
    /// slice. Mirrors `iotadb_core::ConsumerGroup::offset`.
    group_offsets: HashMap<(Hash32, Hash32), usize>,
}

impl Default for SiteEvidence {
    fn default() -> Self {
        Self::new()
    }
}

impl SiteEvidence {
    pub fn new() -> Self {
        Self {
            records: Vec::new(),
            group_offsets: HashMap::new(),
        }
    }

    /// Append one observation. Records with `observed_at_ms == 0` are
    /// stored (so the poison stream is observable) but are filtered
    /// out of `query`, `cone_fraction`, and the `valid` arm of
    /// `group_poll`.
    pub fn record(&mut self, entry: SiteEvidenceEntry) {
        self.records.push(entry);
    }

    /// Summarize all non-poison records for one `(url, browser_config)`
    /// pair. Returns `EvidenceSummary::EMPTY` for a non-existent pair.
    pub fn query(&self, url: &Hash32, browser_config_hash: &Hash32) -> EvidenceSummary {
        let mut success = 0u32;
        let mut trials = 0u32;
        let mut last = 0i64;
        for r in &self.records {
            if &r.url_hash != url || &r.browser_config_hash != browser_config_hash {
                continue;
            }
            if r.observed_at_ms == 0 {
                continue;
            } // skip poison
            trials += 1;
            if r.success {
                success += 1;
            }
            if r.observed_at_ms > last {
                last = r.observed_at_ms;
            }
        }
        EvidenceSummary {
            success_count: success,
            trial_count: trials,
            last_tested_at_ms: last,
        }
    }

    /// The fraction of distinct `(url, browser_config)` pairs that have
    /// at least `min_trials` recorded, non-poison observations. Returns
    /// 0.0 for an empty store regardless of `min_trials` (this is the
    /// negative control — the cone is the fraction of *pairs that
    /// exist in the store*, not of all possible pairs).
    pub fn cone_fraction(&self, min_trials: u32) -> f64 {
        let mut counts: HashMap<(Hash32, Hash32), u32> = HashMap::new();
        for r in &self.records {
            if r.observed_at_ms == 0 {
                continue;
            }
            *counts
                .entry((r.url_hash, r.browser_config_hash))
                .or_insert(0) += 1;
        }
        if counts.is_empty() {
            return 0.0;
        }
        let qualifying = counts.values().filter(|&&n| n >= min_trials).count() as f64;
        qualifying / counts.len() as f64
    }

    /// Read this consumer group's slice of new records (since its last
    /// `group_advance`). Splits valid (`observed_at_ms > 0`) from poison
    /// (`observed_at_ms == 0`) following the `iotadb_core::Law` pattern.
    /// A poison record is still consumed (flagged, not left to be
    /// re-read forever), never silently dropped either — it comes
    /// back in `poison`, the caller decides what to do with it.
    pub fn group_poll(&self, url: &Hash32, browser_config_hash: &Hash32) -> GroupPolled<'_> {
        let key = (*url, *browser_config_hash);
        let offset = self.group_offsets.get(&key).copied().unwrap_or(0);
        let mut valid = Vec::new();
        let mut poison = Vec::new();
        for r in &self.records[offset..] {
            if &r.url_hash != url || &r.browser_config_hash != browser_config_hash {
                continue;
            }
            if r.observed_at_ms == 0 {
                poison.push(r);
            } else {
                valid.push(r);
            }
        }
        GroupPolled { valid, poison }
    }

    /// Advance the consumer group's offset past the end of the log.
    /// Mirrors `iotadb_core::ConsumerGroup::poll` advancing the
    /// group's offset past everything just read.
    pub fn group_advance(&mut self, url: &Hash32, browser_config_hash: &Hash32) {
        let key = (*url, *browser_config_hash);
        self.group_offsets.insert(key, self.records.len());
    }

    pub fn len(&self) -> usize {
        self.records.len()
    }
    pub fn is_empty(&self) -> bool {
        self.records.is_empty()
    }
}

/// Result of one `group_poll` — valid and poison records, split,
/// never silently merged.
pub struct GroupPolled<'a> {
    pub valid: Vec<&'a SiteEvidenceEntry>,
    pub poison: Vec<&'a SiteEvidenceEntry>,
}

/// Hash a string into a Hash32 via SHA-256. Deterministic, cross-platform,
/// suitable for content-addressed lookup. Replaces the std SipHasher
/// fold that was in the pre-kernel draft (SipHash's randomized keys
/// made cross-run lookup non-deterministic, which is wrong for evidence
/// lookup).
pub fn hash_bytes(s: &str) -> Hash32 {
    let mut h = Sha256::new();
    h.update(s.as_bytes());
    let out = h.finalize();
    let mut hash = [0u8; 32];
    hash.copy_from_slice(&out);
    hash
}

#[cfg(test)]
mod tests {
    use super::*;

    fn h(s: &str) -> Hash32 {
        hash_bytes(s)
    }

    fn entry(url: &str, cfg: &str, success: bool, observed_at_ms: i64) -> SiteEvidenceEntry {
        SiteEvidenceEntry {
            url_hash: h(url),
            browser_config_hash: h(cfg),
            proxy_config_hash: h("none"),
            intent_hash: h("page"),
            success,
            fail_reasons: if success {
                vec![]
            } else {
                vec!["blocked".to_string()]
            },
            observed_at_ms,
            egress_class: EgressClass::Datacenter,
            headful: false,
            web_bot_auth_enabled: false,
            warm_profile: false,
            retry_granularity: RetryGranularity::IpAddr,
            solver_class: SolverClass::None,
            agent_framework: AgentFramework::Webfold,
            stealth_flags: StealthFlagBitmap::ALL,
        }
    }

    #[test]
    fn hash_bytes_is_deterministic_and_32_bytes() {
        let a = hash_bytes("https://example.test/");
        let b = hash_bytes("https://example.test/");
        assert_eq!(a, b);
        assert_eq!(a.len(), 32);
        let c = hash_bytes("https://other.test/");
        assert_ne!(a, c);
    }

    #[test]
    fn record_then_query_round_trip() {
        let mut se = SiteEvidence::new();
        se.record(entry("https://a.test/", "cfg1", true, 1_000));
        let s = se.query(&h("https://a.test/"), &h("cfg1"));
        assert_eq!(s.trial_count, 1);
        assert_eq!(s.success_count, 1);
        assert_eq!(s.last_tested_at_ms, 1_000);
    }

    #[test]
    fn query_miss_returns_empty_summary() {
        let se = SiteEvidence::new();
        let s = se.query(&h("https://nope.test/"), &h("cfg1"));
        assert_eq!(s, EvidenceSummary::EMPTY);
        assert_eq!(s.success_rate(), 0.0);
    }

    #[test]
    fn query_hit_accumulates_successes_and_failures() {
        let mut se = SiteEvidence::new();
        se.record(entry("https://a.test/", "cfg1", true, 1_000));
        se.record(entry("https://a.test/", "cfg1", false, 1_500));
        se.record(entry("https://a.test/", "cfg1", true, 2_000));
        let s = se.query(&h("https://a.test/"), &h("cfg1"));
        assert_eq!(s.trial_count, 3);
        assert_eq!(s.success_count, 2);
        assert_eq!(s.last_tested_at_ms, 2_000);
        assert!((s.success_rate() - 2.0 / 3.0).abs() < 1e-9);
    }

    #[test]
    fn query_skips_poison_records() {
        // Negative control: a record with `observed_at_ms == 0` is
        // poison and must NOT be counted in `trial_count`. This is the
        // difference between "we recorded nothing" and "we recorded a
        // poison record"; both have trial_count = 0 in the summary.
        let mut se = SiteEvidence::new();
        se.record(entry("https://a.test/", "cfg1", true, 1_000));
        se.record(entry("https://a.test/", "cfg1", true, 0)); // poison
        se.record(entry("https://a.test/", "cfg1", true, 2_000));
        let s = se.query(&h("https://a.test/"), &h("cfg1"));
        assert_eq!(s.trial_count, 2);
        assert_eq!(s.success_count, 2);
        assert_eq!(s.last_tested_at_ms, 2_000);
    }

    #[test]
    fn cone_fraction_zero_on_empty_store() {
        // Negative control: an empty store MUST report cone_fraction = 0.0
        // regardless of `min_trials`, because there are no pairs to
        // qualify.
        let se = SiteEvidence::new();
        assert_eq!(se.cone_fraction(0), 0.0);
        assert_eq!(se.cone_fraction(5), 0.0);
    }

    #[test]
    fn cone_fraction_excludes_under_trialled_pairs() {
        let mut se = SiteEvidence::new();
        // pair (a, cfg1): 6 trials → qualifies at min_trials=5
        for i in 0..6 {
            se.record(entry("https://a.test/", "cfg1", true, 1_000 + i));
        }
        // pair (a, cfg2): 2 trials → does NOT qualify at min_trials=5
        se.record(entry("https://a.test/", "cfg2", true, 1_000));
        se.record(entry("https://a.test/", "cfg2", false, 1_500));
        // poison-only (b, cfg1) is not a real pair for cone_fraction
        se.record(entry("https://b.test/", "cfg1", true, 0));
        // cone at min=5: 1/2 (cfg1-pair qualifies, cfg2-pair doesn't, poison excluded)
        assert!((se.cone_fraction(5) - 0.5).abs() < 1e-9);
    }

    #[test]
    fn group_poll_splits_valid_from_poison() {
        let mut se = SiteEvidence::new();
        se.record(entry("https://a.test/", "cfg1", true, 1_000));
        se.record(entry("https://a.test/", "cfg1", true, 0)); // poison
        se.record(entry("https://a.test/", "cfg1", true, 2_000));
        let p = se.group_poll(&h("https://a.test/"), &h("cfg1"));
        assert_eq!(p.valid.len(), 2);
        assert_eq!(p.poison.len(), 1);
        assert_eq!(p.poison[0].observed_at_ms, 0);
    }

    #[test]
    fn group_advance_consumes_records_so_next_poll_is_empty() {
        // Mirrors `iotadb_core::ConsumerGroup::poll` advancing the
        // group's offset past everything just read. After
        // `group_advance`, a follow-up `group_poll` returns empty.
        let mut se = SiteEvidence::new();
        se.record(entry("https://a.test/", "cfg1", true, 1_000));
        se.record(entry("https://a.test/", "cfg1", true, 0));
        se.record(entry("https://a.test/", "cfg1", true, 2_000));
        let p1 = se.group_poll(&h("https://a.test/"), &h("cfg1"));
        assert_eq!(p1.valid.len(), 2);
        assert_eq!(p1.poison.len(), 1);
        se.group_advance(&h("https://a.test/"), &h("cfg1"));
        let p2 = se.group_poll(&h("https://a.test/"), &h("cfg1"));
        assert_eq!(p2.valid.len(), 0);
        assert_eq!(p2.poison.len(), 0);
    }

    #[test]
    fn stealth_flag_bitmap_flip_is_single_variable_delta() {
        // The R-2 ABI: adjacent candidates in the permutation set differ
        // in exactly one bit of `stealth_flags`. Verify the primitive
        // supports that: `flip(bit)` changes exactly that bit.
        let b0 = StealthFlagBitmap::ALL;
        let b1 = b0.flip(0); // Canvas
        assert_eq!((b0.0 ^ b1.0).count_ones(), 1);
        assert!(b0.contains(0));
        assert!(!b1.contains(0));
    }
}
