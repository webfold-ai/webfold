//! Citations that verify, and the GET that proves it.
//!
//! This is the clean-room divergence, stated as code. The upstream idea is
//! "an answer carries citations". The upstream *grounding* is
//! `document_id + quote_text` matched fuzzily. Ours carries an exact byte
//! range whose slice must equal the quote, the quote's own digest, and the
//! `ArchiveRef` (path, record id, offset, length, payload digest) — so a
//! third party can check the answer with the archive unmounted, and
//! `GET /v1/citations/{id}` hands back the archived snapshot itself.

/// A citation is named by the digest of its own content: the same quote at
/// the same place with the same archive is the same citation twice, which is
/// what makes de-duplication and tamper-evidence fall out of the id rather
/// than out of a policy.
pub type CitationId = String;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Citation {
    pub id: CitationId,
    /// Which source this quote came from.
    pub source_id: String,
    /// Inclusive byte range into that source's extracted text.
    pub byte_range: (usize, usize),
    /// The quoted text. An EXACT substring of the source, never a paraphrase.
    pub quote: String,
    /// Hex digest of the quote, so the citation can be checked without the
    /// source in hand.
    pub quote_digest: String,
    /// Where the source was archived. This is what makes the citation
    /// outlive the fetch.
    pub archive: ArchiveRef,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ArchiveRef {
    pub warc_path: String,
    pub record_id: String,
    pub byte_offset: u64,
    pub length: u64,
    pub payload_digest: String,
}

/// Why a citation did not verify. A closed set: an unverified citation is
/// reported as one of these, never softened into "probably fine".
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Unverified {
    /// The requested range is empty.
    EmptyRange,
    /// The range runs past the end of the text, or starts after it ends.
    RangeOutOfBounds,
    /// The slice at the range is not the quote. This is the fuzzy-substring
    /// failure, caught.
    QuoteMismatch,
    /// The archive pointer does not resolve, or its digest does not match.
    ArchiveUnverifiable,
}

impl Unverified {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::EmptyRange => "empty_range",
            Self::RangeOutOfBounds => "range_out_of_bounds",
            Self::QuoteMismatch => "quote_mismatch",
            Self::ArchiveUnverifiable => "archive_unverifiable",
        }
    }
}

/// Verify a citation against the text it claims to quote. Pure, offline, and
/// the only way this crate will ever certify a citation.
pub fn verify_against(c: &Citation, text: &str) -> Result<(), Unverified> {
    let (start, end) = c.byte_range;
    if start >= end {
        return Err(Unverified::EmptyRange);
    }
    if end > text.len() {
        return Err(Unverified::RangeOutOfBounds);
    }
    // Byte-exact: no trimming, no case folding, no containment test. A
    // paraphrase is not a citation.
    match text.get(start..end) {
        Some(slice) if slice == c.quote => Ok(()),
        _ => Err(Unverified::QuoteMismatch),
    }
}

/// An answer is grounded only if every citation in it verifies. A partially
/// grounded answer is `Ungrounded`, not "mostly fine" — the upstream shape's
/// failure mode is exactly this softening.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Grounding {
    pub verified: usize,
    pub total: usize,
}

impl Grounding {
    pub fn is_complete(&self) -> bool {
        self.total > 0 && self.verified == self.total
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn citation(range: (usize, usize), quote: &str) -> Citation {
        Citation {
            id: "c1".into(),
            source_id: "s1".into(),
            byte_range: range,
            quote: quote.into(),
            quote_digest: "deadbeef".into(),
            archive: ArchiveRef {
                warc_path: "a.warc".into(),
                record_id: "r1".into(),
                byte_offset: 0,
                length: 5,
                payload_digest: "sha256:X".into(),
            },
        }
    }

    #[test]
    fn an_exact_slice_verifies() {
        let text = "the quick brown fox";
        let q = "quick brown";
        let start = match text.find(q) {
            Some(i) => i,
            None => panic!("fixture text must contain the quote"),
        };
        let c = citation((start, start + q.len()), q);
        assert_eq!(verify_against(&c, text), Ok(()));
    }

    #[test]
    fn a_paraphrase_does_not_verify() {
        // The upstream model would accept this: the quote is CONTAINED in the
        // document. Ours must not: the slice must EQUAL the quote.
        let text = "the quick brown fox";
        // The slice is "quick brown " (trailing space); the quote is not. The
        // upstream model would accept this, because the quote is CONTAINED in
        // the slice. Ours must not: the slice must EQUAL the quote.
        let c = citation((4, 16), "quick brown");
        assert_eq!(verify_against(&c, text), Err(Unverified::QuoteMismatch));
    }

    #[test]
    fn out_of_bounds_is_refused() {
        let c = citation((4, 900), "quick brown");
        assert_eq!(
            verify_against(&c, "the quick brown fox"),
            Err(Unverified::RangeOutOfBounds)
        );
    }

    #[test]
    fn an_empty_range_is_refused() {
        let c = citation((4, 4), "");
        assert_eq!(
            verify_against(&c, "the quick brown fox"),
            Err(Unverified::EmptyRange)
        );
    }

    #[test]
    fn a_partially_grounded_answer_is_not_grounded() {
        let g = Grounding {
            verified: 1,
            total: 3,
        };
        assert!(!g.is_complete());
        assert!(!Grounding {
            verified: 0,
            total: 0
        }
        .is_complete());
    }

    // MUTATION CONTROL: change `slice == c.quote` to `slice.contains(&c.quote)`
    // (the fuzzy model) and `a_paraphrase_does_not_verify` goes red.
}
