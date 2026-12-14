//! The corpus-style API: sources in, answers with citations out, and a
//! citation that resolves to an archived snapshot.
//!
//! CLEAN ROOM. The *ideas* come from noetic-sys/corpus (Python) — the shape
//! of the three calls and the idea that a source is archived, indexed, and
//! then answerable with citations. The code here is ours, in Rust, and it
//! deliberately does NOT follow theirs, for two reasons that are on the record:
//!
//! 1. Their citation grounding is `document_id + quote_text` with fuzzy
//!    substring matching. Ours is an exact byte range with the invariant
//!    `doc[range.0..range.1] == quote`, a digest of the quote, and an
//!    `ArchiveRef` into the WARC — so a citation verifies with the source
//!    deleted, which is the property a regulated domain actually requires
//!    (21 CFR 11, FRE 902(14), AI Act Art. 12). Fuzzy substring is not that.
//! 2. Their retrieval ranks. Ours does not: v0 is BM25 over pages, because
//!    that is what we measured (the LLM-free tree arm failed its registered
//!    criterion; the tree is for citation granularity and navigation).
//!
//! The types below are the contract. The handlers live in the `osint` face; the wire is transport + apeiron, never serde_json.

pub mod ask;
pub mod citation;
pub mod doctree;
pub mod postings;
#[cfg(feature = "osint")]
pub mod source;

pub use ask::{Answer, AskRequest};
pub use citation::{Citation, CitationId};
#[cfg(feature = "osint")]
pub use source::{Source, SourceId, SourceKind, SourceStatus};

/// Where a source came from. Provenance starts at the request, not at the
/// answer: a request that cannot be archived is refused by `crate::policy`
/// before it is accepted, not after it has been answered.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Outcome<T> {
    Ok(T),
    /// A refusal with a reason that is a value, not a log line.
    Refused(String),
    /// The upstream shape's own failure mode: the thing was accepted but the
    /// answer cannot be grounded. Never silently degraded into a guess.
    Ungrounded,
}

impl<T> Outcome<T> {
    pub fn ok(self) -> Option<T> {
        match self {
            Self::Ok(v) => Some(v),
            _ => None,
        }
    }

    pub fn is_ok(&self) -> bool {
        matches!(self, Self::Ok(_))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_refusal_is_a_value_not_a_log_line() {
        let o: Outcome<u8> = Outcome::Refused("scope refused: covert profile aggregation".into());
        assert!(!o.is_ok());
        // and it keeps its reason, so a caller cannot proceed past it by ignoring a line
        match o {
            Outcome::Refused(why) => assert!(why.contains("refused")),
            _ => panic!("must carry its reason"),
        }
    }

    #[test]
    fn ungrounded_is_never_a_success() {
        let o: Outcome<u8> = Outcome::Ungrounded;
        assert!(!o.is_ok());
        assert!(o.ok().is_none());
    }
}
