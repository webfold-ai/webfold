//! The one lexical pipeline in webfold: how text becomes terms.
//!
//! iotaDB owns the BM25 **formula** (`iotadb-bm25`: `K1`, `B`, `idf`, `tf_norm`, `term`). This module owns the
//! two things that were duplicated per caller and that decide **which terms exist** -- and therefore which scores are
//! possible at all.
//!
//! # The one rule
//!
//! A term is a maximal run of alphanumeric characters, **at least two characters long**, lowercased.
//!
//! The length test counts CHARACTERS of the original run, and the lowercasing happens after it. That order matters: a
//! run is admitted or rejected on the text the caller handed over, not on the text the lowercasing produced.
//!
//! # Why one rule and not four
//!
//! Before this module there were four tokenisers on the BM25 path, with four rules:
//!
//! | rule | where | what it did differently |
//! |---|---|---|
//! | two or more CHARACTERS | `folder.rs`, `folder_ix`, `arxiv/index.rs` | the majority rule |
//! | two or more BYTES | `doctree/mod.rs` (and `search/answer.rs`, which indexes with it) | kept a one-character non-ASCII token (`é` is two bytes); lowercased ASCII only, so `Ünïcode` stayed capitalised |
//! | three or more BYTES | `search/service/index.rs`, `bin/webfold_mcp.rs` | the crawl-index path, not a BM25 scorer |
//! | none | `search/answer.rs::words` | every alphanumeric run, which answers a different question |
//!
//! Two callers that indexed the SAME corpus disagreed about the terms, and a disagreement about terms is a retrieval
//! defect that looks like a ranking regression. So it is fixed here rather than preserved.
//!
//! # What this module deliberately does not do
//!
//! It does not score. The score is `iotadb_bm25::term`, and the per-caller differences that remain -- field weights,
//! the length unit, pruning, tie-break -- are named, with their callers, in `docs/BM25-INVENTORY.md`. The storage a
//! caller keeps its postings in is still the caller's own.

/// BM25 term-frequency saturation. Re-exported from iotaDB, which owns the formula; named here so a caller does not
/// have to reach into the iotaDB crate for a constant it will hand straight back.
pub const K1: f64 = iotadb_bm25::K1;

/// BM25 length normalisation. Same home as [`K1`].
pub const B: f64 = iotadb_bm25::B;

/// The terms of `text`, under the one rule.
///
/// The rule: maximal runs of alphanumeric characters, at least two characters long, lowercased.
#[must_use]
pub fn tokenize(text: &str) -> Vec<String> {
    text.split(|c: char| !c.is_alphanumeric())
        .filter(|t| t.chars().count() >= 2)
        .map(str::to_lowercase)
        .collect()
}

/// The terms of `text` with the position each one sits at, under the one rule.
///
/// The position is the index of the run among **all** the text's alphanumeric runs, counting the runs that are too
/// short to be terms. That is the positional boost's coordinate system: a query word's position and a document word's
/// position are only comparable if both count the same runs, and the runs they skip are the same runs.
///
/// [`tokenize`] and this function agree on the term set; only the positions are extra.
#[must_use]
pub fn tokenize_with_positions(text: &str) -> Vec<(u32, String)> {
    let mut out = Vec::new();
    let mut pos: u32 = 0;
    for run in text.split(|c: char| !c.is_alphanumeric()) {
        if run.is_empty() {
            continue;
        }
        let at = pos;
        pos += 1;
        if run.chars().count() >= 2 {
            out.push((at, run.to_lowercase()));
        }
    }
    out
}

/// The number of alphanumeric runs in `text`, counting the ones too short to be terms.
///
/// This is the positional boost's coordinate system: a dropped one-character run still occupies a position, so the
/// positions of the terms around it do not move. It is [`words`].len() without the allocation.
#[must_use]
pub fn run_count(text: &str) -> u32 {
    let mut n: u32 = 0;
    for run in text.split(|c: char| !c.is_alphanumeric()) {
        if !run.is_empty() {
            n = n.saturating_add(1);
        }
    }
    n
}

/// Every alphanumeric run of `text`, lowercased, with no length rule.
///
/// This is not a term set: it answers "how long is this passage" and "what did the caller type", where a one-character
/// run still counts. The BM25 term set is [`tokenize`]; a caller that indexes must use that one.
#[must_use]
pub fn words(text: &str) -> Vec<String> {
    text.split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .map(str::to_lowercase)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_term_is_two_or_more_characters() {
        assert_eq!(
            tokenize("a ab abc"),
            vec!["ab".to_string(), "abc".to_string()]
        );
        assert_eq!(tokenize("x y z"), Vec::<String>::new());
    }

    #[test]
    fn a_run_is_split_on_everything_that_is_not_alphanumeric() {
        assert_eq!(
            tokenize("cs.AI, rust-lang"),
            vec![
                "cs".to_string(),
                "ai".to_string(),
                "rust".to_string(),
                "lang".to_string()
            ]
        );
    }

    /// The defect this module exists for: the old rule counted BYTES, so a one-character non-ASCII run was admitted,
    /// and it lowercased ASCII only, so a capitalised non-ASCII run stayed capitalised.
    #[test]
    fn one_non_ascii_character_is_not_a_term_and_non_ascii_is_lowercased() {
        // `é` is one character and two bytes: the old byte rule kept it.
        assert_eq!(tokenize("é abc"), vec!["abc".to_string()]);
        // The old rule lowercased ASCII only, so this stayed capitalised there.
        assert_eq!(tokenize("Ünïcode"), vec!["ünïcode".to_string()]);
    }

    #[test]
    fn the_length_test_counts_the_original_run_not_the_lowercased_one() {
        // Lowercasing `İ` produces two characters; the run is one character, so it is not a term.
        assert_eq!(tokenize("İ"), Vec::<String>::new());
        assert_eq!(tokenize("İz"), vec!["i̇z".to_string()]);
    }

    #[test]
    fn positions_count_every_run_not_only_the_terms() {
        // Runs: `a` (too short), `bc` (a term), `d` (too short), `ef` (a term).
        assert_eq!(
            tokenize_with_positions("a bc d ef"),
            vec![(1, "bc".to_string()), (3, "ef".to_string())]
        );
    }

    #[test]
    fn positions_and_terms_agree() {
        let text = "a bc d ef gh";
        let terms: Vec<String> = tokenize(text);
        let positioned: Vec<String> = tokenize_with_positions(text)
            .into_iter()
            .map(|(_, t)| t)
            .collect();
        assert_eq!(terms, positioned);
    }

    #[test]
    fn words_keeps_the_short_runs() {
        assert_eq!(words("a ab"), vec!["a".to_string(), "ab".to_string()]);
    }

    #[test]
    fn the_run_count_is_the_number_of_runs_not_the_number_of_terms() {
        assert_eq!(run_count("a bc d ef"), 4);
        assert_eq!(run_count("a bc d ef"), words("a bc d ef").len() as u32);
        assert_eq!(tokenize("a bc d ef").len() as u32, 2);
    }
}
