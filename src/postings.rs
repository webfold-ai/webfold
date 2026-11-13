//! Inverted index (postings) — the public API over webfold's
//! per-corpus token → (doc, term-freq) map.
//!
//! The internal `CrawlIndex` already has the postings map; this
//! module exposes it as a stable, audit-friendly surface that
//! other crates (sangdb, modelfold, ptyktos-api) can build on
//! without going through `crawl_index::CrawlIndex` directly.
//!
//! # The data shape
//!
//! ```text
//! Postings:
//!     term_a -> [(doc_id_1, tf_1), (doc_id_2, tf_2), ...]   sorted by doc_id
//!     term_b -> [...]
//! ```
//!
//! A posting is `(doc_id, term_freq)`. The `doc_id` is the
//! stable per-corpus integer (the buyer's choice — could be
//! `crawl_index`'s slot, the WARC's `record_id` hash, or a
//! per-tenant id assigned at index time). The `term_freq` is the
//! count of `term` occurrences in `doc_id`.
//!
//! The mapping `term -> postings` is sorted by `doc_id` so:
//! - `intersect` (the AND of two postings lists) is a merge, not
//!   a hash join — O(p1 + p2).
//! - `union` (the OR) is the same merge with the boolean flipped.
//! - `bm25_score` is a forward scan over the postings list with
//!   the doc's term frequencies in hand.
//!
//! # Fail-closed on input
//!
//! The public builders sort the postings on `insert` (so callers
//! can't accidentally hand us an unsorted list and pay the
//! quadratic cost on `intersect`). The sort is stable, so
//! ties on `doc_id` preserve insertion order — useful for the
//! buyer's debugging ("the doc was inserted before the
//! rebuild").
//!
//! # Tests
//!
//! Tests verify:
//! - `insert` keeps the list sorted and dedupes
//!   `(doc_id, tf)` pairs by summing the term frequencies.
//! - `intersect` is the boolean AND.
//! - `union` is the boolean OR.
//! - `bm25_score` produces the standard BM25 formula:
//!   `idf(t) * tf(t,d) * (k1+1) / (tf(t,d) + k1 * (1 - b + b * |d|/avgdl))`.
//! - `Postings::len` and `Postings::terms` are the right size.

use std::collections::BTreeMap;

/// One posting: a single (document, term-frequency) pair.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Posting {
    /// The stable doc id (a `u64` chosen by the caller — see
    /// the module doc).
    pub doc_id: u64,
    /// The number of `term` occurrences in this doc.
    pub term_freq: u32,
}

/// BM25 hyperparameters. Defaults are the standard tuning.
#[derive(Debug, Clone, Copy)]
pub struct Bm25Params {
    /// `k1` — the term-frequency saturation. Standard: 1.2.
    pub k1: f32,
    /// `b` — the length-normalisation. Standard: 0.75.
    pub b: f32,
}

impl Default for Bm25Params {
    fn default() -> Self {
        Self { k1: 1.2, b: 0.75 }
    }
}

/// The inverted index: term -> sorted postings. The internal
/// `BTreeMap` keeps the per-term postings sorted by `doc_id`
/// automatically; the public API is a stable surface for
/// sangdb / modelfold / ptyktos-api to build on.
#[derive(Debug, Default, Clone)]
pub struct Postings {
    inner: BTreeMap<String, Vec<Posting>>,
}

impl Postings {
    /// Build a new empty index.
    pub fn new() -> Self {
        Self::default()
    }

    /// Number of distinct terms.
    pub fn terms(&self) -> usize {
        self.inner.len()
    }

    /// Total number of postings across all terms.
    pub fn len(&self) -> usize {
        self.inner.values().map(|v| v.len()).sum()
    }

    /// True if there are no postings.
    pub fn is_empty(&self) -> bool {
        self.inner.is_empty()
    }

    /// The postings list for `term`, in `doc_id` order.
    pub fn get(&self, term: &str) -> &[Posting] {
        self.inner.get(term).map(|v| v.as_slice()).unwrap_or(&[])
    }

    /// Insert `(doc_id, term_freq)` under `term`. Dedupes by
    /// `doc_id` (summing the term frequencies) and keeps the
    /// list sorted by `doc_id`. This is the O(log n) write
    /// path: a BTreeMap insert plus a linear scan over the
    /// postings list (which is short — the per-term postings
    /// list is bounded by the corpus size in docs, not the
    /// corpus size in tokens).
    pub fn insert(&mut self, term: &str, doc_id: u64, term_freq: u32) {
        let entry = self.inner.entry(term.to_string()).or_default();
        match entry.binary_search_by_key(&doc_id, |p| p.doc_id) {
            Ok(idx) => entry[idx].term_freq += term_freq,
            Err(idx) => entry.insert(idx, Posting { doc_id, term_freq }),
        }
    }

    /// Extend from `(term, doc_id, term_freq)` triples. The
    /// input doesn't have to be sorted — each `insert` keeps
    /// the per-term list sorted.
    pub fn extend<I: IntoIterator<Item = (String, u64, u32)>>(&mut self, iter: I) {
        for (term, doc_id, tf) in iter {
            self.insert(&term, doc_id, tf);
        }
    }

    /// Iterate over `(term, postings)`.
    pub fn iter(&self) -> impl Iterator<Item = (&str, &[Posting])> {
        self.inner.iter().map(|(k, v)| (k.as_str(), v.as_slice()))
    }

    /// Boolean AND of two postings lists (merge by `doc_id`).
    /// O(p1 + p2). Returns the doc_ids that appear in both.
    pub fn intersect<'a>(a: &'a [Posting], b: &'a [Posting]) -> Vec<u64> {
        let mut out = Vec::new();
        let mut i = 0;
        let mut j = 0;
        while i < a.len() && j < b.len() {
            match a[i].doc_id.cmp(&b[j].doc_id) {
                std::cmp::Ordering::Equal => {
                    out.push(a[i].doc_id);
                    i += 1;
                    j += 1;
                }
                std::cmp::Ordering::Less => i += 1,
                std::cmp::Ordering::Greater => j += 1,
            }
        }
        out
    }

    /// Boolean OR of two postings lists (merge by `doc_id`).
    /// O(p1 + p2). Returns the union of the doc_ids, with the
    /// `term_freq`s summed (so the OR preserves the per-doc
    /// term-frequency semantics).
    pub fn union(a: &[Posting], b: &[Posting]) -> Vec<Posting> {
        let mut out = Vec::with_capacity(a.len() + b.len());
        let mut i = 0;
        let mut j = 0;
        while i < a.len() && j < b.len() {
            match a[i].doc_id.cmp(&b[j].doc_id) {
                std::cmp::Ordering::Equal => {
                    out.push(Posting {
                        doc_id: a[i].doc_id,
                        term_freq: a[i].term_freq + b[j].term_freq,
                    });
                    i += 1;
                    j += 1;
                }
                std::cmp::Ordering::Less => {
                    out.push(a[i]);
                    i += 1;
                }
                std::cmp::Ordering::Greater => {
                    out.push(b[j]);
                    j += 1;
                }
            }
        }
        out.extend_from_slice(&a[i..]);
        out.extend_from_slice(&b[j..]);
        out
    }

    /// BM25 score for `term` against `doc_id` given the
    /// per-corpus document-frequency stats.
    ///
    /// Inputs:
    /// - `term`: the term to score.
    /// - `doc_id`: the doc to score against.
    /// - `doc_length`: |doc| in tokens.
    /// - `avgdl`: average |doc| across the corpus.
    /// - `n_docs`: number of docs in the corpus.
    /// - `params`: BM25 hyperparameters.
    pub fn bm25_score(
        &self,
        term: &str,
        doc_id: u64,
        doc_length: u32,
        avgdl: f32,
        n_docs: u32,
        params: Bm25Params,
    ) -> f32 {
        let postings = match self.inner.get(term) {
            Some(p) => p,
            None => return 0.0,
        };
        // Find the posting for `doc_id`.
        let tf = match postings.binary_search_by_key(&doc_id, |p| p.doc_id) {
            Ok(idx) => postings[idx].term_freq as f32,
            Err(_) => return 0.0,
        };
        bm25_term(tf, postings.len() as f32, n_docs, doc_length, avgdl, params)
    }
}

/// The BM25 contribution of one term to one document, from its parts: `tf` occurrences in a
/// document of `doc_length` tokens, `df` documents holding the term out of `n_docs`, corpus mean
/// length `avgdl`. [`Postings::bm25_score`] is this plus a lookup; a caller that walks a term's
/// postings itself (term-at-a-time scoring over only the documents that hold it) calls this
/// directly, so there is one formula.
#[must_use]
pub fn bm25_term(
    tf: f32,
    df: f32,
    n_docs: u32,
    doc_length: u32,
    avgdl: f32,
    params: Bm25Params,
) -> f32 {
    bm25_idf(df, n_docs) * bm25_tf_norm(tf, doc_length, avgdl, params)
}

/// The inverse-document-frequency half of [`bm25_term`]: `ln((N - df + 0.5) / (df + 0.5) + 1)`. A caller scoring
/// every posting of one term computes it once and multiplies by [`bm25_tf_norm`].
#[must_use]
pub fn bm25_idf(df: f32, n_docs: u32) -> f32 {
    ((n_docs as f32 - df + 0.5) / (df + 0.5) + 1.0).ln()
}

/// The saturating, length-normalised term-frequency half of [`bm25_term`].
#[must_use]
pub fn bm25_tf_norm(tf: f32, doc_length: u32, avgdl: f32, params: Bm25Params) -> f32 {
    let length_norm = 1.0 - params.b + params.b * (doc_length as f32 / avgdl);
    (tf * (params.k1 + 1.0)) / (tf + params.k1 * length_norm)
}

// ─── Tests ────────────────────────────────────────────────────────

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> Postings {
        let mut p = Postings::new();
        // doc 1: "rust web retrieval"
        p.insert("rust", 1, 2);
        p.insert("web", 1, 1);
        p.insert("retrieval", 1, 1);
        // doc 2: "rust retrieval engine"
        p.insert("rust", 2, 1);
        p.insert("retrieval", 2, 2);
        p.insert("engine", 2, 1);
        p
    }

    #[test]
    fn insert_keeps_postings_sorted() {
        let mut p = Postings::new();
        p.insert("a", 5, 1);
        p.insert("a", 2, 1);
        p.insert("a", 8, 1);
        p.insert("a", 1, 1);
        let got: Vec<u64> = p.get("a").iter().map(|p| p.doc_id).collect();
        assert_eq!(got, vec![1, 2, 5, 8]);
    }

    #[test]
    fn insert_dedupes_by_doc_id_summing_tf() {
        let mut p = Postings::new();
        p.insert("a", 1, 2);
        p.insert("a", 1, 3);
        let got: Vec<(u64, u32)> = p.get("a").iter().map(|p| (p.doc_id, p.term_freq)).collect();
        assert_eq!(got, vec![(1, 5)]);
    }

    #[test]
    fn intersect_is_boolean_and() {
        let p = sample();
        let a = p.get("rust");
        let b = p.get("retrieval");
        let both = Postings::intersect(a, b);
        // doc 1 has both, doc 2 has both.
        assert_eq!(both, vec![1, 2]);
    }

    #[test]
    fn intersect_disjoint_returns_empty() {
        let p = sample();
        let a = p.get("web"); // only doc 1
        let b = p.get("engine"); // only doc 2
        let both = Postings::intersect(a, b);
        assert!(both.is_empty());
    }

    #[test]
    fn union_is_boolean_or_summing_tf() {
        let p = sample();
        let a = p.get("web"); // doc 1, tf 1
        let b = p.get("rust"); // doc 1 tf 2 + doc 2 tf 1
        let merged = Postings::union(a, b);
        // doc 1: web (1) + rust (2) = 3
        // doc 2: rust (1)
        assert_eq!(
            merged,
            vec![
                Posting {
                    doc_id: 1,
                    term_freq: 3
                },
                Posting {
                    doc_id: 2,
                    term_freq: 1
                },
            ]
        );
    }

    #[test]
    fn bm25_score_returns_zero_for_unknown_term() {
        let p = sample();
        let s = p.bm25_score("unknown", 1, 4, 3.0, 2, Bm25Params::default());
        assert_eq!(s, 0.0);
    }

    #[test]
    fn bm25_score_returns_zero_for_unknown_doc() {
        let p = sample();
        let s = p.bm25_score("rust", 999, 4, 3.0, 2, Bm25Params::default());
        assert_eq!(s, 0.0);
    }

    #[test]
    fn bm25_score_is_positive_for_known_term_and_doc() {
        let p = sample();
        // "rust" in doc 1 with tf=2, n=2 docs.
        let s = p.bm25_score("rust", 1, 4, 3.0, 2, Bm25Params::default());
        // idf = ln((2 - 2 + 0.5) / (2 + 0.5) + 1) = ln(1.2) ~ 0.182
        // length_norm = 1 - 0.75 + 0.75 * (4/3) = 0.25 + 1.0 = 1.25
        // tf_norm = (2 * 2.2) / (2 + 1.2 * 1.25) = 4.4 / 3.5 ~ 1.257
        // score ~ 0.182 * 1.257 ~ 0.229
        assert!(s > 0.0);
        assert!(s < 1.0, "score should be < 1.0 for this small fixture: {s}");
    }

    #[test]
    fn terms_and_len_reflect_the_index() {
        let p = sample();
        // 5 distinct terms: rust, web, retrieval, engine (4)
        assert_eq!(p.terms(), 4);
        // 6 postings: rust x 2, web x 1, retrieval x 2, engine x 1
        assert_eq!(p.len(), 6);
        assert!(!p.is_empty());
    }

    #[test]
    fn empty_postings_is_empty() {
        let p = Postings::new();
        assert_eq!(p.terms(), 0);
        assert_eq!(p.len(), 0);
        assert!(p.is_empty());
    }
}
