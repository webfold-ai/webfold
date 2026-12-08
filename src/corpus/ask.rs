//! Ask: a question in, an answer with citations out.
//!
//! Retrieval in v0 is BM25 over pages. The section tree exists for citation
//! granularity and navigation, NOT for ranking — that decision is already
//! measured: the LLM-free tree arm failed its registered criterion (recall@5
//! 0.589 vs PageIndex 0.642, paired -0.147, CI [-0.287,-0.007]) and the flat
//! BM25 floor (0.632 / 0.779) beats it. Re-ranking the tree into the answer
//! path would be re-litigating a measurement that already went against us.

use super::citation::{Citation, Grounding};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AskRequest {
    pub question: String,
    /// Which sources to search. Empty means the whole indexed corpus.
    pub sources: Vec<String>,
    /// Cap on citations returned per answer. A budget, not a preference:
    /// an unbounded citation list is how a reader stops checking any of them.
    pub max_citations: usize,
}

impl AskRequest {
    pub fn new(question: &str) -> Self {
        Self {
            question: question.into(),
            sources: Vec::new(),
            max_citations: 8,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Answer {
    pub question: String,
    pub text: String,
    pub citations: Vec<Citation>,
    /// How many of the citations verified against their own source text.
    pub grounding: Grounding,
}

impl Answer {
    /// An answer is only returnable when every citation it carries verified.
    /// `self.grounding.is_complete()` is the whole gate; a partial answer is
    /// reported as ungrounded rather than trimmed to its good half.
    pub fn is_returnable(&self) -> bool {
        !self.text.is_empty() && self.grounding.is_complete()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::corpus::citation::{ArchiveRef, Grounding};

    fn cite() -> Citation {
        Citation {
            id: "c1".into(),
            source_id: "s1".into(),
            byte_range: (0, 5),
            quote: "hello".into(),
            quote_digest: "d".into(),
            archive: ArchiveRef {
                warc_path: "a.warc".into(),
                record_id: "r".into(),
                byte_offset: 0,
                length: 5,
                payload_digest: "p".into(),
            },
        }
    }

    #[test]
    fn a_fully_grounded_answer_is_returnable() {
        let a = Answer {
            question: "q".into(),
            text: "because".into(),
            citations: vec![cite()],
            grounding: Grounding {
                verified: 1,
                total: 1,
            },
        };
        assert!(a.is_returnable());
    }

    #[test]
    fn an_answer_with_one_bad_citation_is_not_returnable() {
        // Not trimmed to its good half. That trimming is how a claim that did not
        // verify reaches a reader wearing a verified one.
        let a = Answer {
            question: "q".into(),
            text: "because".into(),
            citations: vec![cite()],
            grounding: Grounding {
                verified: 0,
                total: 1,
            },
        };
        assert!(!a.is_returnable());
    }

    #[test]
    fn an_answer_with_no_text_is_never_returnable() {
        let a = Answer {
            question: "q".into(),
            text: String::new(),
            citations: vec![cite()],
            grounding: Grounding {
                verified: 1,
                total: 1,
            },
        };
        assert!(!a.is_returnable());
    }

    #[test]
    fn the_citation_budget_is_a_default_not_an_optional() {
        assert_eq!(AskRequest::new("q").max_citations, 8);
    }
}
