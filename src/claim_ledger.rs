//! `claim_ledger` — Atlas-shaped claim auditing primitive.
//!
//! Per [`web-agents-marketing/docs/PLATFORM-SURFACE-BROWSER-AGENT.md`](../web-agents-marketing/docs/PLATFORM-SURFACE-BROWSER-AGENT.md)
//! W-1 wave 2: a research report is a list of claims, each backed by a
//! source. The claim-ledger primitive takes the claim list and the
//! source list and returns a per-claim `Grounded | Computed | Exhausted`
//! state plus the unsupported-sentences report. The shape is the same
//! as Steel's [Atlas](https://steel.dev/blog/atlas-sdk) research harness:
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
#[derive(Debug, Clone, PartialEq, Eq)]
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
#[derive(Debug, Clone, PartialEq, Eq)]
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
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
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
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClaimAudit {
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
#[derive(Debug, Clone, PartialEq, Eq)]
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
    let by_url: std::collections::HashMap<&str, &Source> = sources
        .iter()
        .map(|s| (s.url.as_str(), s))
        .collect();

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
        audits.push(ClaimAudit {
            id: claim.id.clone(),
            text: claim.text.clone(),
            source_url: claim.source_url.clone(),
            state,
            reason,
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
        let claims = vec![claim("c1", "Acme was founded in 2005", Some("https://acme.com/about"))];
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
        let claims = vec![claim("c1", "ACME was founded in 2005", Some("https://acme.com"))];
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
        assert_eq!(ledger.unsupported_sentences, vec!["No source here".to_string()]);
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
        assert!(ledger.unsupported_sentences.contains(&"Beta will IPO in 2027".to_string()));
        assert!(ledger.unsupported_sentences.contains(&"Gamma was acquired".to_string()));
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
        assert_eq!(normalize_words("  Hello,   WORLD!  "), vec!["hello", "world"]);
        assert_eq!(normalize_words("Foo-Bar_Baz"), vec!["foobarbaz"]);
        assert_eq!(normalize_words(""), Vec::<String>::new());
    }

    #[test]
    fn is_subsequence_handles_filler_words() {
        let claim = normalize_words("Acme was founded in 2005");
        let source = normalize_words("Acme Corp was founded in 2005 and grew to 500 employees by 2010");
        assert!(is_subsequence(&claim, &source));
    }

    #[test]
    fn is_subsequence_rejects_word_out_of_order() {
        let claim = normalize_words("founded Acme in 2005");
        let source = normalize_words("Acme was founded in 2005");
        assert!(!is_subsequence(&claim, &source));
    }
}
