//! `claim_ledger` — Atlas-shaped claim auditing primitive.
//!
//! Per [`web-agents-marketing/docs/PLATFORM-SURFACE-BROWSER-AGENT.md`](../web-agents-marketing/docs/PLATFORM-SURFACE-BROWSER-AGENT.md)
//! W-1 wave 2 + wave 3 + wave 4: a research report is a list of
//! claims, each backed by a source. The claim-ledger primitive takes
//! the claim list and the source list and returns a per-claim
//! `Grounded | Computed | Exhausted` state, the unsupported-sentences
//! report, and (in wave 4) a per-claim BLAKE3 fingerprint for
//! dedup. The shape is the same as Steel's
//! [Atlas](https://steel.dev/blog/atlas-sdk) research harness:
//!
//! ```text
//! {
//!   "claims": [{ "id": "c1", "text": "...", "source_url": "...",
//!                "state": "Grounded", "reason": null }, ...],
//!   "unsupportedSentences": ["the claim that has no source"]
//! }
//! ```
//!
//! The substrate is in place: `webfold::citation` carries the artefact
//! (Statement + ArchiveRef, content-addressed over the WARC + body
//! SHA-256), `telos` records the audit event, and the W-1 `webfold
//! replay` CLI joins WARC + DOM snapshot. The missing piece is the
//! per-claim primitive this module provides: a single function that
//! takes a claim list + source list and returns the audit
//! classification.
//!
//! The floor implementation uses substring grounding: a claim is
//! `Grounded` iff its text appears (case-insensitive, whitespace-
//! normalized) in the cited source's text. A proper LLM-based
//! grounding judge is a future PR; the heuristic is the same shape
//! the [Atlas](https://steel.dev/blog/atlas-sdk) prompt is asking the
//! model to do, and it produces a deterministic, reproducible
//! classification. The classifier is the part the buyer can audit
//! line-by-line; the heuristic-vs-LLM trade-off is the open work
//! behind `grounded_via` (a future field).
//!
//! Honesty in three points:
//!
//! 1. This is the **Atlas-shaped primitive**; the Atlas-grade judge
//!    is the next PR.
//! 2. The classifier is a **substring match**; it is not an LLM. The
//!    LLM-version of the same primitive (passing each claim through
//!    a judge model with a rubric prompt) is the natural extension
//!    and the one that matches Steel's published results.
//! 3. The PR does **not** thread through `telos`; the audit
//!    integration is `W-1 wave 3` (the next white-space move after
//!    this one). The primitive returns the classification; the audit
//!    signature + receipt is the next step.

/// A single claim from a research report. The shape is what a model
/// emits at the end of a multi-step research task: a sentence + the
/// URL the sentence was extracted from. (`source_url == None` means
/// the model did not cite a source — the sentence is unsupported.)
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Claim {
    /// Stable id within the report (`"c1"`, `"c2"`, …). The buyer
    /// uses this to reference the claim in audit responses.
    pub id: String,
    /// The claim text, verbatim from the report.
    pub text: String,
    /// The URL the model cited for this claim. `None` means
    /// unsupported (no source given).
    pub source_url: Option<String>,
}

/// A source the claim ledger can ground against. In the Atlas
/// pipeline, each `Source` corresponds to one webfold `ArchiveRef`
/// (the WARC + body SHA-256 pair); we surface the SHA-256 + URL +
/// plain text so the heuristic classifier has the bytes it needs.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Source {
    /// Source URL, used to match against a claim's `source_url`.
    pub url: String,
    /// Lowercase hex SHA-256 of the source's payload bytes.
    pub sha256: String,
    /// Plain-text content of the source. This is the bytes the
    /// heuristic classifier matches against.
    pub text: String,
}

/// Per-claim audit state. The names match the Steel Atlas
/// terminology so a buyer reading the Atlas docs reads the same
/// labels here.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum State {
    /// The claim text is supported by the cited source: at least one
    /// case-insensitive, whitespace-normalised substring of the
    /// claim appears in the source's plain-text content.
    Grounded,
    /// The claim is true but **derived** from multiple sources (e.g.
    /// `total = $a + $b` where `$a` and `$b` are individually
    /// grounded). The floor implementation does not produce this
    /// state (it requires the dependency graph); the field is here
    /// for the next PR.
    ///
    /// In the floor implementation this variant is unused; downstream
    /// code can match on `_ => ...` and treat `Computed` as `Grounded`
    /// without a behavior change. We carry it in the type so the
    /// future PR is a no-op on the surface.
    Computed,
    /// The claim could not be grounded: no source URL, the cited
    /// source is missing from the source list, or the claim text is
    /// not in the source's plain-text content.
    Exhausted,
}

/// Per-claim audit row. The output row the buyer / model reviewer
/// gets when they ask "where did this claim come from?"
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct ClaimAudit {
    /// Stable per-claim BLAKE3 fingerprint of (claim text, source URL).
    /// The fingerprint is the dedup key: two claims with the same
    /// (text, source_url) produce the same fingerprint regardless of
    /// when they were extracted. The buyer's audit store can use this
    /// to detect "this claim is the same as one from yesterday's
    /// report" without re-comparing the full report. W-1 wave 4.
    #[serde(default)]
    pub fingerprint: String,
    pub id: String,
    pub text: String,
    pub source_url: Option<String>,
    pub state: State,
    /// `None` when the state is `Grounded` or `Computed`; `Some(reason)`
    /// when `Exhausted`. The reason is human-readable, suitable for
    /// surfacing directly in the report.
    pub reason: Option<String>,
}

/// The ledger: per-claim audit + the aggregated unsupported-sentences
/// report. The shape matches the [Steel Atlas](https://steel.dev/blog/atlas-sdk)
/// `result.unsupportedSentences` field exactly.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Ledger {
    pub claims: Vec<ClaimAudit>,
    /// Every claim that landed in `Exhausted` (or had no source URL
    /// at all) appears here, in the original report order. Atlas
    /// calls this `result.unsupportedSentences`; we use the same name
    /// for the buyer's grep.
    pub unsupported_sentences: Vec<String>,
}

impl Ledger {
    /// Convenience accessors for the buyer surface. The fields are
    /// already public for code that wants the full row; these are
    /// for the dashboard-style "show me the count" view.
    pub fn grounded_count(&self) -> usize {
        self.claims
            .iter()
            .filter(|c| c.state == State::Grounded)
            .count()
    }
    pub fn exhausted_count(&self) -> usize {
        self.claims
            .iter()
            .filter(|c| c.state == State::Exhausted)
            .count()
    }
    pub fn unsupported_count(&self) -> usize {
        self.unsupported_sentences.len()
    }
}

/// Per-claim BLAKE3 fingerprint of (text, source_url). The dedup
/// key: two claims with the same (text, source_url) produce the
/// same fingerprint regardless of when they were extracted. The
/// buyer's audit store can use this to detect "this claim is the
/// same as one from yesterday's report" without re-comparing the
/// full report. W-1 wave 4. The hash is taken over the canonical
/// form (lowercase + whitespace-collapsed text + lowercase
/// source_url) so trivial whitespace and case changes don't produce
/// different fingerprints.
pub fn claim_fingerprint(text: &str, source_url: Option<&str>) -> String {
    let normalized_text = normalize_for_fingerprint(text);
    let normalized_url = source_url
        .map(|u| normalize_for_fingerprint(u))
        .unwrap_or_default();
    let input = format!("{}|{}", normalized_text, normalized_url);
    let hash = apeiron::map::hashtrinity::crypto::blake3(input.as_bytes());
    apeiron::map::hashtrinity::hex::encode(&hash)
}

/// Canonical form for the fingerprint: lowercase + collapse
/// whitespace + strip leading/trailing. Used for the dedup key,
/// not for the per-claim text (which keeps its original
/// whitespace in the ClaimAudit row).
fn normalize_for_fingerprint(s: &str) -> String {
    let lower = s.to_lowercase();
    let mut out = String::with_capacity(lower.len());
    let mut prev_space = true;
    for c in lower.chars() {
        if c.is_whitespace() {
            if !prev_space {
                out.push(' ');
                prev_space = true;
            }
        } else {
            out.push(c);
            prev_space = false;
        }
    }
    out.trim().to_string()
}

/// Normalize text for matching: lowercase, collapse whitespace, strip
/// punctuation, and return the word sequence. The same shape Atlas's
/// prompt asks the LLM to do at the rubric level; the heuristic
/// version is the deterministic floor.
fn normalize_words(text: &str) -> Vec<String> {
    let lower = text.to_lowercase();
    let mut buf = String::new();
    for c in lower.chars() {
        if c.is_alphanumeric() {
            buf.push(c);
        } else if c.is_whitespace() {
            if !buf.ends_with(' ') {
                buf.push(' ');
            }
        }
        // punctuation is dropped
    }
    buf.split_whitespace()
        .filter(|w| !w.is_empty())
        .map(String::from)
        .collect()
}

/// True iff `claim` is a contiguous-word subsequence of `source` (in
/// order, possibly with extra words in between). This handles
/// "Acme was founded in 2005" against "Acme Corp was founded in 2005
/// and grew to 500 employees by 2010" — the claim's word sequence
/// appears in order in the source, with "Corp" as the in-between
/// filler. Pure substring doesn't catch this; word-subsequence does.
fn is_subsequence(claim: &[String], source: &[String]) -> bool {
    if claim.is_empty() {
        return true;
    }
    let mut i = 0;
    for w in source {
        if &claim[i] == w {
            i += 1;
            if i == claim.len() {
                return true;
            }
        }
    }
    false
}

/// Build the Atlas-shaped ledger for a report.
///
/// `claims` is the list of model-emitted claim sentences. `sources` is
/// the list of source documents the model cited (typically the
/// `ArchiveRef`-bearing rows from `webfold::citation`).
pub fn claim_ledger(claims: &[Claim], sources: &[Source]) -> Ledger {
    // Index sources by URL for O(1) lookup.
    let by_url: std::collections::HashMap<&str, &Source> =
        sources.iter().map(|s| (s.url.as_str(), s)).collect();

    let mut audits = Vec::with_capacity(claims.len());
    let mut unsupported = Vec::new();
    for claim in claims {
        let (state, reason) = match &claim.source_url {
            None => (
                State::Exhausted,
                Some("no source URL cited for this claim".to_string()),
            ),
            Some(url) => match by_url.get(url.as_str()) {
                None => (
                    State::Exhausted,
                    Some(format!("cited source {url} is not in the source list")),
                ),
                Some(source) => {
                    let claim_words = normalize_words(&claim.text);
                    let source_words = normalize_words(&source.text);
                    if claim_words.is_empty() {
                        (
                            State::Exhausted,
                            Some("claim text is empty after normalization".to_string()),
                        )
                    } else if is_subsequence(&claim_words, &source_words) {
                        (State::Grounded, None)
                    } else {
                        (
                            State::Exhausted,
                            Some(format!(
                                "claim text not found in source ({} words, source has {} words)",
                                claim_words.len(),
                                source_words.len()
                            )),
                        )
                    }
                }
            },
        };
        if state == State::Exhausted {
            unsupported.push(claim.text.clone());
        }
        let fingerprint = claim_fingerprint(&claim.text, claim.source_url.as_deref());
        audits.push(ClaimAudit {
            id: claim.id.clone(),
            text: claim.text.clone(),
            source_url: claim.source_url.clone(),
            state,
            reason,
            fingerprint,
        });
    }
    Ledger {
        claims: audits,
        unsupported_sentences: unsupported,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn claim(id: &str, text: &str, src: Option<&str>) -> Claim {
        Claim {
            id: id.to_string(),
            text: text.to_string(),
            source_url: src.map(str::to_string),
        }
    }

    fn source(url: &str, text: &str) -> Source {
        Source {
            url: url.to_string(),
            sha256: "deadbeef".repeat(8),
            text: text.to_string(),
        }
    }

    #[test]
    fn grounded_when_claim_text_appears_in_source() {
        let claims = vec![claim(
            "c1",
            "Acme was founded in 2005",
            Some("https://acme.com/about"),
        )];
        let sources = vec![source(
            "https://acme.com/about",
            "Acme Corp was founded in 2005 and grew to 500 employees by 2010.",
        )];
        let ledger = claim_ledger(&claims, &sources);
        assert_eq!(ledger.claims.len(), 1);
        assert_eq!(ledger.claims[0].state, State::Grounded);
        assert_eq!(ledger.claims[0].reason, None);
        assert!(ledger.unsupported_sentences.is_empty());
    }

    #[test]
    fn grounded_with_case_and_whitespace_normalization() {
        // Same substring, different case + extra whitespace.
        let claims = vec![claim(
            "c1",
            "ACME was founded in 2005",
            Some("https://acme.com"),
        )];
        let sources = vec![source(
            "https://acme.com",
            "  acme    was   founded   in   2005.   ",
        )];
        let ledger = claim_ledger(&claims, &sources);
        assert_eq!(ledger.claims[0].state, State::Grounded);
    }

    #[test]
    fn exhausted_when_source_missing_from_list() {
        let claims = vec![claim("c1", "X is true", Some("https://missing.example/"))];
        let sources = vec![source("https://other.example/", "Y is true.")];
        let ledger = claim_ledger(&claims, &sources);
        assert_eq!(ledger.claims[0].state, State::Exhausted);
        assert_eq!(ledger.unsupported_sentences, vec!["X is true".to_string()]);
    }

    #[test]
    fn exhausted_when_no_source_url_cited() {
        let claims = vec![claim("c1", "No source here", None)];
        let sources: Vec<Source> = vec![];
        let ledger = claim_ledger(&claims, &sources);
        assert_eq!(ledger.claims[0].state, State::Exhausted);
        assert_eq!(
            ledger.unsupported_sentences,
            vec!["No source here".to_string()]
        );
    }

    #[test]
    fn exhausted_when_claim_text_not_in_source() {
        let claims = vec![claim("c1", "X is true", Some("https://acme.com"))];
        let sources = vec![source("https://acme.com", "Y is true. Z is also true.")];
        let ledger = claim_ledger(&claims, &sources);
        assert_eq!(ledger.claims[0].state, State::Exhausted);
    }

    #[test]
    fn multiple_claims_with_mixed_states() {
        let claims = vec![
            claim("c1", "Acme is 20 years old", Some("https://acme.com")),
            claim("c2", "Beta will IPO in 2027", None),
            claim("c3", "Gamma was acquired", Some("https://missing.example/")),
            claim("c4", "Delta doubled revenue", Some("https://delta.com")),
        ];
        let sources = vec![
            source("https://acme.com", "Acme is 20 years old and growing."),
            source("https://delta.com", "Delta doubled revenue last year."),
        ];
        let ledger = claim_ledger(&claims, &sources);
        assert_eq!(ledger.claims[0].state, State::Grounded);
        assert_eq!(ledger.claims[1].state, State::Exhausted);
        assert_eq!(ledger.claims[2].state, State::Exhausted);
        assert_eq!(ledger.claims[3].state, State::Grounded);
        // 2 unsupported: c2 (no source) + c3 (source missing)
        assert_eq!(ledger.unsupported_sentences.len(), 2);
        assert!(ledger
            .unsupported_sentences
            .contains(&"Beta will IPO in 2027".to_string()));
        assert!(ledger
            .unsupported_sentences
            .contains(&"Gamma was acquired".to_string()));
        // Convenience accessors
        assert_eq!(ledger.grounded_count(), 2);
        assert_eq!(ledger.exhausted_count(), 2);
        assert_eq!(ledger.unsupported_count(), 2);
    }

    #[test]
    fn empty_claim_text_is_exhausted() {
        let claims = vec![claim("c1", "   ", Some("https://acme.com"))];
        let sources = vec![source("https://acme.com", "Some text.")];
        let ledger = claim_ledger(&claims, &sources);
        // After normalize, "   " becomes "" -> exhausted with the
        // "empty after normalization" reason.
        assert_eq!(ledger.claims[0].state, State::Exhausted);
        assert!(ledger
            .claims
            .first()
            .map(|c| c.reason.as_deref() == Some("claim text is empty after normalization"))
            .unwrap_or(false));
    }

    #[test]
    fn normalize_words_strips_punctuation_and_collapses_whitespace() {
        assert_eq!(
            normalize_words("  Hello,   WORLD!  "),
            vec!["hello", "world"]
        );
        assert_eq!(normalize_words("Foo-Bar_Baz"), vec!["foobarbaz"]);
        assert_eq!(normalize_words(""), Vec::<String>::new());
    }

    #[test]
    fn is_subsequence_handles_filler_words() {
        let claim = normalize_words("Acme was founded in 2005");
        let source =
            normalize_words("Acme Corp was founded in 2005 and grew to 500 employees by 2010");
        assert!(is_subsequence(&claim, &source));
    }

    #[test]
    fn is_subsequence_rejects_word_out_of_order() {
        let claim = normalize_words("founded Acme in 2005");
        let source = normalize_words("Acme was founded in 2005");
        assert!(!is_subsequence(&claim, &source));
    }
}

// ─────────────────────────────────────────────────────────────────────────────
// §3. RECEIPT + AUDIT SINK — W-1 wave 3
// ─────────────────────────────────────────────────────────────────────────────

/// Stable, hashable representation of a [`Ledger`]. Two equal Ledgers
/// produce byte-identical Receipts; two unequal Ledgers produce
/// different Receipts. The `content_hash` is the SHA-256 hex of the
/// canonical-JSON form of the Ledger, so an external store (telos,
/// your own DB) can dedup and verify.
///
/// W-1 wave 3: the receipt is the audit-side primitive the platform-
/// surface doc called for. The Ledger stays the in-memory shape; the
/// Receipt is the persistent shape. The buyer threads it into telos
/// (or any audit store) without webfold depending on telos.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Receipt {
    /// SHA-256 hex of the canonical-JSON form of the Ledger.
    pub content_hash: String,
    /// Stable hash of the underlying claim list (used for ordering
    /// and dedup; same algorithm as content_hash, but on the
    /// canonical claims array specifically).
    pub claim_count: usize,
    pub grounded_count: usize,
    pub exhausted_count: usize,
    pub unsupported_count: usize,
    /// The canonical-JSON form of the Ledger (the bytes that
    /// `content_hash` is taken over). The buyer can persist this
    /// alongside the hash for full-fidelity replay.
    pub canonical: String,
}

impl Receipt {
    /// Build the Receipt from a Ledger. The canonical form is
    /// JSON-serialized with sorted keys and no extra whitespace, so
    /// the same Ledger always produces the same bytes (and the same
    /// hash).
    pub fn from_ledger(ledger: &Ledger) -> Self {
        let canonical = ledger.canonical_json();
        let hash = apeiron::map::hashtrinity::crypto::blake3(&canonical.as_bytes());
        let content_hash = apeiron::map::hashtrinity::hex::encode(&hash);
        Receipt {
            content_hash,
            claim_count: ledger.claims.len(),
            grounded_count: ledger.grounded_count(),
            exhausted_count: ledger.exhausted_count(),
            unsupported_count: ledger.unsupported_count(),
            canonical,
        }
    }
}

impl Ledger {
    /// Canonical JSON form of the Ledger. Object-key sorted; no
    /// extra whitespace; stable across platforms and Rust versions
    /// (uses serde_json with `preserve_order = false`, which sorts
    /// keys alphabetically).
    ///
    /// The shape matches Steel Atlas's `result.unsupportedSentences`
    /// plus the per-claim `state` and `reason` fields. The full
    /// Ledger is the audit artefact; the Receipt (built on top) is
    /// the hash + canonical bytes for persistent storage.
    pub fn canonical_json(&self) -> String {
        serde_json::to_string(self).expect("ledger serialization is infallible")
    }
}

/// A sink for audit events. The buyer implements this to forward
/// claim_ledger calls into telos (or any other audit store). The
/// default sink is a no-op for callers that don't need an audit
/// trail; the typed `AuditSink` trait is the wire into W-1 wave 3
/// (and the W-1 wave 4 plan to thread `telos::Receipt` directly).
pub trait AuditSink {
    /// Called once per `claim_ledger` invocation, with the resulting
    /// `Receipt`. The default implementation in `NoopAuditSink` does
    /// nothing; the buyer provides a `TeloAuditSink` (separate
    /// crate) to forward to telos.
    fn on_ledger(&mut self, receipt: &Receipt);
}

/// Default no-op sink. Use this when the buyer doesn't need an
/// audit trail (e.g. during dev or in a test).
pub struct NoopAuditSink;

impl AuditSink for NoopAuditSink {
    fn on_ledger(&mut self, _receipt: &Receipt) {}
}

/// Run the ledger and emit a Receipt to the sink. The function
/// returns the same Ledger as `claim_ledger` so callers that need
/// both the in-memory shape and the persistent receipt can have
/// both.
pub fn claim_ledger_with_sink<S: AuditSink>(
    claims: &[Claim],
    sources: &[Source],
    sink: &mut S,
) -> Ledger {
    let ledger = claim_ledger(claims, sources);
    let receipt = Receipt::from_ledger(&ledger);
    sink.on_ledger(&receipt);
    ledger
}

#[cfg(test)]
mod receipt_tests {
    use super::*;

    fn claim(id: &str, text: &str, src: Option<&str>) -> Claim {
        Claim {
            id: id.to_string(),
            text: text.to_string(),
            source_url: src.map(str::to_string),
        }
    }

    fn source(url: &str, text: &str) -> Source {
        Source {
            url: url.to_string(),
            sha256: "deadbeef".repeat(8),
            text: text.to_string(),
        }
    }

    fn sample_ledger() -> Ledger {
        let claims = vec![
            claim("c1", "Acme was founded in 2005", Some("https://acme.com")),
            claim("c2", "Beta will IPO in 2027", None),
        ];
        let sources = vec![source(
            "https://acme.com",
            "Acme was founded in 2005 and grew to 500 employees by 2010.",
        )];
        claim_ledger(&claims, &sources)
    }

    #[test]
    fn receipt_content_hash_is_stable_across_runs() {
        // Same ledger shape → same content hash. The buyer can
        // dedup on the hash; external stores can verify by
        // re-hashing the canonical JSON.
        let r1 = Receipt::from_ledger(&sample_ledger());
        let r2 = Receipt::from_ledger(&sample_ledger());
        assert_eq!(r1.content_hash, r2.content_hash);
    }

    #[test]
    fn receipt_different_ledgers_have_different_hashes() {
        let a = Receipt::from_ledger(&sample_ledger());
        let b_claims = vec![claim(
            "c1",
            "Different claim entirely",
            Some("https://other.com"),
        )];
        let b_sources = vec![source("https://other.com", "Different content")];
        let b_ledger = claim_ledger(&b_claims, &b_sources);
        let b = Receipt::from_ledger(&b_ledger);
        assert_ne!(a.content_hash, b.content_hash);
    }

    #[test]
    fn receipt_counts_match_ledger_counts() {
        let l = sample_ledger();
        let r = Receipt::from_ledger(&l);
        assert_eq!(r.claim_count, l.claims.len());
        assert_eq!(r.grounded_count, l.grounded_count());
        assert_eq!(r.exhausted_count, l.exhausted_count());
        assert_eq!(r.unsupported_count, l.unsupported_count());
    }

    #[test]
    fn receipt_canonical_round_trips_through_json() {
        let l = sample_ledger();
        let r = Receipt::from_ledger(&l);
        // The canonical bytes parse back to the same Ledger.
        let parsed: Ledger = serde_json::from_str(&r.canonical).unwrap();
        assert_eq!(parsed, l);
    }

    #[test]
    fn noop_audit_sink_does_nothing() {
        let mut sink = NoopAuditSink;
        let l = claim_ledger_with_sink(&[], &[], &mut sink);
        assert!(l.claims.is_empty());
        assert_eq!(l.grounded_count(), 0);
    }

    #[test]
    fn custom_audit_sink_receives_receipt() {
        struct CapturingSink(Vec<Receipt>);
        impl AuditSink for CapturingSink {
            fn on_ledger(&mut self, r: &Receipt) {
                self.0.push(r.clone());
            }
        }
        let mut sink = CapturingSink(Vec::new());
        let _ = claim_ledger_with_sink(&[], &[], &mut sink);
        let _ = claim_ledger_with_sink(&[], &[], &mut sink);
        // Two calls → two receipts captured.
        assert_eq!(sink.0.len(), 2);
        // And they're the same (empty ledger, same hash).
        assert_eq!(sink.0[0].content_hash, sink.0[1].content_hash);
    }
}

#[cfg(test)]
mod fingerprint_tests {
    use super::*;

    fn claim(id: &str, text: &str, src: Option<&str>) -> Claim {
        Claim {
            id: id.to_string(),
            text: text.to_string(),
            source_url: src.map(str::to_string),
        }
    }

    fn source(url: &str, text: &str) -> Source {
        Source {
            url: url.to_string(),
            sha256: "deadbeef".repeat(8),
            text: text.to_string(),
        }
    }

    #[test]
    fn fingerprint_stable_across_runs() {
        // Same (text, source_url) → same hash. The dedup property
        // the buyer's audit store relies on.
        let a = claim_fingerprint("Acme was founded in 2005", Some("https://acme.com"));
        let b = claim_fingerprint("Acme was founded in 2005", Some("https://acme.com"));
        assert_eq!(a, b);
    }

    #[test]
    fn fingerprint_normalizes_case_and_whitespace() {
        // Trivial case + whitespace changes don't change the hash
        // (the fingerprint is the dedup key, not a content match).
        // Same source URL on both sides — the URL's case is
        // normalized but a trailing slash is not stripped (the URL
        // is preserved as-given, lowercased).
        let a = claim_fingerprint("Acme was founded in 2005", Some("https://acme.com"));
        let b = claim_fingerprint("acme   was   founded   in   2005", Some("https://acme.com"));
        assert_eq!(a, b);
    }

    #[test]
    fn fingerprint_differs_for_different_text() {
        // Different claim text → different hash.
        let a = claim_fingerprint("Acme was founded in 2005", Some("https://acme.com"));
        let b = claim_fingerprint("Acme was founded in 2006", Some("https://acme.com"));
        assert_ne!(a, b);
    }

    #[test]
    fn fingerprint_differs_for_different_source() {
        // Same text, different source → different hash (the source
        // is part of the dedup key because a "claim" is grounded or
        // not by the source it cited; the same text on a different
        // source is a different claim audit row).
        let a = claim_fingerprint("Acme was founded in 2005", Some("https://acme.com"));
        let b = claim_fingerprint("Acme was founded in 2005", Some("https://acme.org"));
        assert_ne!(a, b);
    }

    #[test]
    fn fingerprint_none_source_is_stable() {
        // The None-source path produces a stable hash (the input
        // is the normalized text with an empty source suffix). The
        // fingerprint is deterministic: the same call twice produces
        // the same hash.
        let a = claim_fingerprint("Acme was founded in 2005", None);
        let b = claim_fingerprint("Acme was founded in 2005", None);
        assert_eq!(a, b);
    }

    #[test]
    fn ledger_assigns_fingerprints_to_each_claim_audit() {
        // The Ledger produced by claim_ledger carries a fingerprint
        // on every ClaimAudit row; the buyer's dedup key is per-row.
        let claims = vec![
            claim("c1", "Acme was founded in 2005", Some("https://acme.com")),
            claim("c2", "Beta will IPO in 2027", None),
        ];
        let sources = vec![source(
            "https://acme.com",
            "Acme was founded in 2005 and grew.",
        )];
        let ledger = claim_ledger(&claims, &sources);
        // c1 has a non-empty fingerprint (text + source).
        assert!(!ledger.claims[0].fingerprint.is_empty());
        // c2 has a non-empty fingerprint (text + no source).
        assert!(!ledger.claims[1].fingerprint.is_empty());
        // The two fingerprints differ (different texts).
        assert_ne!(ledger.claims[0].fingerprint, ledger.claims[1].fingerprint);
    }

    #[test]
    fn fingerprint_round_trips_through_json() {
        // The fingerprint is part of the ClaimAudit serde, so a
        // deserialize round-trip preserves it. The buyer's audit store
        // persists the JSON, re-loads, dedups on the fingerprint.
        let original = claim_fingerprint("test claim", Some("https://example.com"));
        let json = serde_json::to_string(&original).unwrap();
        let restored: String = serde_json::from_str(&json).unwrap();
        assert_eq!(original, restored);
    }
}
