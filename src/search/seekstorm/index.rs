//! The measurement index: webfold's own postings structure, scored by the one BM25 formula,
//! and the cell path's postings, scored by the cell algebra.
//!
//! The index is **transient and in RAM**: it is built from the corpus file at the start of
//! a run and dropped at the end. It is not a store, and it does not become one — the
//! durable index is iotaDB's (`PostingIndex`, the BM25 face, the tables), and the iotaDB
//! engine is the *baseline* arm of the reference run. What lives here is the structure
//! webfold already owns (`postings::Postings`), the cell path's postings beside it, and
//! the token streams the phrase shape needs.
//!
//! # Why the token streams are here
//!
//! The postings carry `(doc_id, term_freq)` and no positions, so a phrase cannot be
//! answered from them: the postings say which documents contain the phrase's terms, not
//! whether the terms are adjacent. The harness therefore keeps each document's token
//! stream and answers the phrase shape by checking adjacency over the candidates. That is
//! a structural fact about webfold's postings surface, and it shows up in the numbers —
//! it is a finding, not a bug in the harness.
//!
//! # The laws this module uses
//!
//! * the incumbent's score is `iotadb_bm25::term` — iotaDB owns BM25, webfold owns the
//!   postings;
//! * the cell path's score is the **meet** of the query's terms' cells and its ranking key
//!   is the **norm form** of that meet (`src/search/seekstorm/cellpath.rs`);
//! * the intersection of two posting lists is a merge, not a hash join;
//! * the fused ranking is `rrf::rrf_fuse_exact` — fixed-point integers, and its pruning
//!   never changes the answer.

use std::collections::HashMap;

use crate::postings::Postings;
use crate::rrf;
use crate::search::seekstorm::cellpath::{self, CellPostings};
use crate::search::seekstorm::corpus::CorpusDoc;
use crate::search::seekstorm::query::{self, Clause, ParsedQuery, Shape};
use apeiron::cell::Cell;

/// How many ids each arm contributes to the fusion — the candidate depth the fusion reads.
pub const ARM_DEPTH: usize = 100;

/// Which ranking an arm uses.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Arm {
    /// **The arm under test**: the meet of the query's terms' cells, ranked by the norm
    /// form of that meet.
    CellMeet,
    /// The incumbent: BM25 over the float postings, summed over the query's terms.
    Bm25Floats,
    /// The exact RRF fusion of the two arms above.
    RrfExact,
    /// The shuffled control: the cell path over a destroyed term-document correspondence.
    CellMeetShuffled,
}

impl Arm {
    /// The arm's name, as the results file and the report carry it.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::CellMeet => "cell-meet",
            Self::Bm25Floats => "bm25-floats",
            Self::RrfExact => "rrf-exact",
            Self::CellMeetShuffled => "cell-meet-shuffled",
        }
    }

    /// The arm with this name, if there is one.
    #[must_use]
    pub fn from_name(name: &str) -> Option<Self> {
        match name {
            "cell-meet" => Some(Self::CellMeet),
            "bm25-floats" => Some(Self::Bm25Floats),
            "rrf-exact" => Some(Self::RrfExact),
            "cell-meet-shuffled" => Some(Self::CellMeetShuffled),
            _ => None,
        }
    }

    /// Every arm, in the order the report lists them.
    #[must_use]
    pub fn all() -> [Self; 4] {
        [
            Self::CellMeet,
            Self::Bm25Floats,
            Self::RrfExact,
            Self::CellMeetShuffled,
        ]
    }

    /// The arms that answer the same count: the shuffled control is excluded on purpose
    /// (its correspondence is destroyed, so its counts are not the query's counts).
    #[must_use]
    pub fn counting() -> [Self; 3] {
        [Self::CellMeet, Self::Bm25Floats, Self::RrfExact]
    }
}

/// One ranked document.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Hit {
    /// The document's id (its position in the corpus).
    pub doc_id: u64,
    /// The score: the incumbent's BM25 score, or the cell path's ranking key.
    pub score: f64,
}

/// One ranked document of the cell path, with the cell it was ranked by.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CellHit {
    /// The document's id (its position in the corpus).
    pub doc_id: u64,
    /// The ranking key: the norm form of the score cell.
    pub key: i64,
    /// The score cell: the meet of the document's cells for the query's terms.
    pub cell: Cell<i64>,
}

/// The transient measurement index.
#[derive(Debug, Default)]
pub struct CorpusIndex {
    postings: Postings,
    cells: CellPostings,
    shuffled_cells: CellPostings,
    vocab: HashMap<String, u32>,
    terms: Vec<String>,
    doc_tokens: Vec<Vec<u32>>,
    doc_len: Vec<u32>,
    urls: Vec<String>,
    total_len: u64,
    params: iotadb_bm25::Params,
}

impl CorpusIndex {
    /// Build the index over a corpus.
    ///
    /// The documents are inserted in order, so every posting lands at the end of its list:
    /// the postings stay sorted by `doc_id` and the build stays linear in the number of
    /// postings.
    #[must_use]
    pub fn build(docs: &[CorpusDoc]) -> Self {
        let mut index = Self {
            params: iotadb_bm25::Params::default(),
            ..Self::default()
        };
        for (doc_id, doc) in docs.iter().enumerate() {
            let tokens = query::tokenize(&doc.text);
            let mut ids = Vec::with_capacity(tokens.len());
            let mut freqs: HashMap<u32, u32> = HashMap::new();
            for token in tokens {
                let id = match index.vocab.get(&token) {
                    Some(id) => *id,
                    None => {
                        let id = index.terms.len() as u32;
                        index.terms.push(token.clone());
                        index.vocab.insert(token, id);
                        id
                    }
                };
                ids.push(id);
                *freqs.entry(id).or_insert(0) += 1;
            }
            for (id, tf) in freqs {
                let term = index.terms[id as usize].clone();
                index.postings.insert(&term, doc_id as u64, tf);
            }
            index.doc_len.push(ids.len() as u32);
            index.total_len += ids.len() as u64;
            index.doc_tokens.push(ids);
            index.urls.push(doc.id.clone());
        }
        // The cell postings need the document frequencies, so they are the second pass.
        index.cells = cellpath::build(
            &index.postings,
            &index.doc_len,
            index.avgdl(),
            index.n_docs(),
            index.params,
        );
        index.shuffled_cells = shuffle_cells(&index.cells);
        index
    }

    /// The number of documents in the index.
    #[must_use]
    pub fn n_docs(&self) -> u32 {
        self.doc_len.len() as u32
    }

    /// The number of distinct terms.
    #[must_use]
    pub fn n_terms(&self) -> usize {
        self.postings.terms()
    }

    /// The number of postings (term, document) pairs.
    #[must_use]
    pub fn n_postings(&self) -> usize {
        self.postings.len()
    }

    /// The number of cell postings.
    #[must_use]
    pub fn n_cell_postings(&self) -> usize {
        self.cells.len()
    }

    /// The number of tokens in the corpus.
    #[must_use]
    pub fn total_len(&self) -> u64 {
        self.total_len
    }

    /// The corpus mean document length.
    #[must_use]
    pub fn avgdl(&self) -> f32 {
        let n = self.n_docs();
        if n == 0 {
            return 1.0;
        }
        (self.total_len as f32 / n as f32).max(1.0)
    }

    /// The document's identity.
    #[must_use]
    pub fn url(&self, doc_id: u64) -> Option<&str> {
        self.urls.get(doc_id as usize).map(String::as_str)
    }

    /// The postings the incumbent scored: the term → `(doc_id, term_freq)` structure,
    /// sorted by `doc_id`.
    #[must_use]
    pub fn postings(&self) -> &Postings {
        &self.postings
    }

    /// The cell postings: the term → `(doc_id, cell)` structure, sorted by `doc_id`.
    #[must_use]
    pub fn cells(&self) -> &CellPostings {
        &self.cells
    }

    /// The shuffled cell postings: the control's correspondence, destroyed.
    #[must_use]
    pub fn shuffled_cells(&self) -> &CellPostings {
        &self.shuffled_cells
    }

    /// The document's length in tokens — the `dl` of the BM25 formula.
    #[must_use]
    pub fn doc_len(&self, doc_id: u64) -> u32 {
        self.doc_len.get(doc_id as usize).copied().unwrap_or(0)
    }

    /// The candidate set under the query's own semantics — the set the count is over.
    ///
    /// A union query matches a document that carries any of its clauses; an intersection
    /// query matches a document that carries all of them; a phrase query matches a
    /// document that carries the phrase. A `must_not` clause removes.
    #[must_use]
    pub fn candidates(&self, q: &ParsedQuery) -> Vec<u64> {
        let mut docs = match q.shape() {
            Shape::Union => {
                let mut acc: Vec<u64> = Vec::new();
                for clause in q.deciding_clauses() {
                    acc = union_ids(&acc, &self.clause_docs(clause));
                }
                acc
            }
            Shape::Intersection | Shape::Phrase => {
                let mut acc: Option<Vec<u64>> = None;
                for clause in q.deciding_clauses() {
                    let docs = self.clause_docs(clause);
                    acc = Some(match acc {
                        None => docs,
                        Some(prev) => intersect_ids(&prev, &docs),
                    });
                    if acc.as_ref().is_some_and(|d| d.is_empty()) {
                        break;
                    }
                }
                acc.unwrap_or_default()
            }
        };
        for clause in &q.must_not {
            docs = difference_ids(&docs, &self.clause_docs(clause));
        }
        docs
    }

    /// The number of documents that match the query.
    #[must_use]
    pub fn count(&self, q: &ParsedQuery) -> u64 {
        self.candidates(q).len() as u64
    }

    /// Rank the candidates by BM25 over the postings — **the incumbent**.
    ///
    /// The scores are the one formula: `iotadb_bm25::term`, over `postings::Postings`. The
    /// candidate list and each term's posting list are both sorted by `doc_id`, so the
    /// scores are accumulated by a merge — the cost is the postings that matter, not a
    /// lookup per candidate per term.
    #[must_use]
    pub fn rank_bm25(&self, docs: &[u64], terms: &[String], n: usize) -> Vec<Hit> {
        let scores = self.score_candidates(docs, terms);
        let mut ranked: Vec<Hit> = docs
            .iter()
            .copied()
            .zip(scores)
            .filter(|(_, score)| *score > 0.0)
            .map(|(doc_id, score)| Hit {
                doc_id,
                score: f64::from(score),
            })
            .collect();
        ranked.sort_by(|a, b| {
            b.score
                .total_cmp(&a.score)
                .then_with(|| a.doc_id.cmp(&b.doc_id))
        });
        ranked.truncate(n);
        ranked
    }

    /// Rank the candidates by the **cell path**: the meet of the query's terms' cells,
    /// ranked by the norm form of that meet.
    ///
    /// The meet is a product, so it is scaled per query to stay inside `i64`; the scale
    /// is common to every candidate, so it cannot change the order. A candidate whose
    /// meet does not fit is not ranked, and the harness counts it.
    #[must_use]
    pub fn rank_cell(&self, q: &ParsedQuery, n: usize) -> Vec<CellHit> {
        self.rank_cell_over(&self.cells, q, n)
    }

    /// The cell path over the shuffled postings: the same cells, with the term-document
    /// correspondence destroyed. The control.
    #[must_use]
    pub fn rank_cell_shuffled(&self, q: &ParsedQuery, n: usize) -> Vec<CellHit> {
        self.rank_cell_over(&self.shuffled_cells, q, n)
    }

    /// The cell path over a given set of cell postings.
    fn rank_cell_over(&self, postings: &CellPostings, q: &ParsedQuery, n: usize) -> Vec<CellHit> {
        let candidates = self.candidates(q);
        let terms = q.terms();
        if candidates.is_empty() || terms.is_empty() {
            return Vec::new();
        }
        // One shift per term, so that the meet and its key stay inside i64.
        let max_weights: Vec<i64> = terms
            .iter()
            .map(|term| {
                postings
                    .get(term)
                    .iter()
                    .map(|p| p.cell.a)
                    .max()
                    .unwrap_or(0)
            })
            .collect();
        let shifts = cellpath::query_shifts(&max_weights);
        // The meet, accumulated per candidate. The meet is associative and commutative,
        // so the order of the terms does not matter (Gates.fold_perm).
        let mut acc: Vec<Option<Cell<i64>>> = vec![None; candidates.len()];
        for (term, shift) in terms.iter().zip(shifts.iter()) {
            let plist = postings.get(term);
            if plist.is_empty() {
                continue;
            }
            let mut i = 0usize;
            let mut j = 0usize;
            while i < plist.len() && j < candidates.len() {
                let posting_doc = plist[i].doc_id;
                let candidate = candidates[j];
                if posting_doc < candidate {
                    i += 1;
                } else if posting_doc > candidate {
                    j += 1;
                } else {
                    let cell = cellpath::shift_cell(plist[i].cell, *shift);
                    acc[j] = Some(match acc[j] {
                        None => cell,
                        Some(prev) => match prev.checked_mul(cellpath::DIAL, cell) {
                            Some(next) => next,
                            // The meet does not fit in i64: this candidate is not rankable
                            // by this query. It is dropped, and the harness reports how
                            // many candidates were dropped.
                            None => Cell::zero(),
                        },
                    });
                    i += 1;
                    j += 1;
                }
            }
        }
        let mut ranked: Vec<CellHit> = Vec::new();
        for (index, cell) in acc.into_iter().enumerate() {
            let Some(cell) = cell else { continue };
            // The norm form is zero exactly on the non-invertible cells: those documents
            // are not rankable by this query.
            let Some(key) = cellpath::key(cell) else {
                continue;
            };
            if key <= 0 {
                continue;
            }
            ranked.push(CellHit {
                doc_id: candidates[index],
                key,
                cell,
            });
        }
        ranked.sort_by(|a, b| b.key.cmp(&a.key).then_with(|| a.doc_id.cmp(&b.doc_id)));
        ranked.truncate(n);
        ranked
    }

    /// The fused ranking: the exact RRF over the cell path and the incumbent.
    ///
    /// The fusion is `rrf::rrf_fuse_exact` — fixed-point integers, two channels, and a
    /// pruning that never changes the answer. The score it returns is the fixed-point
    /// value over `rrf::ONE`, so the number reported is the exact one.
    #[must_use]
    pub fn rank_rrf(&self, q: &ParsedQuery, n: usize) -> Vec<Hit> {
        let terms = q.terms();
        let first: Vec<u64> = self
            .rank_cell(q, ARM_DEPTH)
            .into_iter()
            .map(|hit| hit.doc_id)
            .collect();
        let second: Vec<u64> = self
            .rank_bm25(&self.candidates(q), &terms, ARM_DEPTH)
            .into_iter()
            .map(|hit| hit.doc_id)
            .collect();
        let (fused, _report) = rrf::rrf_fuse_exact(&[&first, &second], rrf::DEFAULT_K, n);
        fused
            .into_iter()
            .map(|(doc_id, score)| Hit {
                doc_id,
                score: score as f64 / rrf::ONE as f64,
            })
            .collect()
    }

    /// Rank with the given arm, and report the bounds on the top one's score cell.
    ///
    /// The bounds are the cell's lower and upper channels — the hyperbolic face only. They
    /// are `None` for the arms that do not rank by a cell.
    #[must_use]
    pub fn rank_with_bounds(
        &self,
        q: &ParsedQuery,
        arm: Arm,
        n: usize,
    ) -> (Vec<Hit>, Option<(i64, i64)>) {
        match arm {
            Arm::CellMeet | Arm::CellMeetShuffled => {
                let hits = if arm == Arm::CellMeet {
                    self.rank_cell(q, n)
                } else {
                    self.rank_cell_shuffled(q, n)
                };
                let bounds = hits.first().and_then(|hit| cellpath::bounds(hit.cell));
                let hits = hits
                    .into_iter()
                    .map(|hit| Hit {
                        doc_id: hit.doc_id,
                        score: hit.key as f64,
                    })
                    .collect();
                (hits, bounds)
            }
            _ => (self.rank(q, arm, n), None),
        }
    }

    /// Rank with the given arm.
    #[must_use]
    pub fn rank(&self, q: &ParsedQuery, arm: Arm, n: usize) -> Vec<Hit> {
        match arm {
            Arm::CellMeet => self
                .rank_cell(q, n)
                .into_iter()
                .map(|hit| Hit {
                    doc_id: hit.doc_id,
                    score: hit.key as f64,
                })
                .collect(),
            Arm::Bm25Floats => self.rank_bm25(&self.candidates(q), &q.terms(), n),
            Arm::RrfExact => self.rank_rrf(q, n),
            Arm::CellMeetShuffled => self
                .rank_cell_shuffled(q, n)
                .into_iter()
                .map(|hit| Hit {
                    doc_id: hit.doc_id,
                    score: hit.key as f64,
                })
                .collect(),
        }
    }

    /// Answer a query: the number of matching documents and the ranking, from **one**
    /// candidate computation.
    ///
    /// The reference's `TOP_10_COUNT` counts and ranks in one search, and so does this:
    /// the count is the size of the candidate set the ranking is computed over.
    #[must_use]
    pub fn search(&self, q: &ParsedQuery, arm: Arm, n: usize) -> (u64, Vec<Hit>) {
        let candidates = self.candidates(q);
        let count = candidates.len() as u64;
        let hits = match arm {
            Arm::CellMeet => self
                .rank_cell(q, n)
                .into_iter()
                .map(|hit| Hit {
                    doc_id: hit.doc_id,
                    score: hit.key as f64,
                })
                .collect(),
            Arm::Bm25Floats => self.rank_bm25(&candidates, &q.terms(), n),
            Arm::RrfExact => self.rank_rrf(q, n),
            Arm::CellMeetShuffled => self
                .rank_cell_shuffled(q, n)
                .into_iter()
                .map(|hit| Hit {
                    doc_id: hit.doc_id,
                    score: hit.key as f64,
                })
                .collect(),
        };
        (count, hits)
    }

    /// The documents a clause matches.
    fn clause_docs(&self, clause: &Clause) -> Vec<u64> {
        match clause {
            Clause::Term(term) => self.term_docs(term),
            Clause::Phrase(terms) => self.phrase_docs(terms),
        }
    }

    /// The documents that carry a term, in `doc_id` order.
    fn term_docs(&self, term: &str) -> Vec<u64> {
        self.postings.get(term).iter().map(|p| p.doc_id).collect()
    }

    /// The documents that carry the phrase: the terms' intersection, filtered by adjacency.
    fn phrase_docs(&self, terms: &[String]) -> Vec<u64> {
        if terms.is_empty() {
            return Vec::new();
        }
        let mut run = Vec::with_capacity(terms.len());
        for term in terms {
            match self.vocab.get(term) {
                Some(id) => run.push(*id),
                None => return Vec::new(),
            }
        }
        let mut acc = self.term_docs(&terms[0]);
        for term in &terms[1..] {
            acc = intersect_ids(&acc, &self.term_docs(term));
            if acc.is_empty() {
                return acc;
            }
        }
        acc.into_iter()
            .filter(|doc_id| contains_run(&self.doc_tokens[*doc_id as usize], &run))
            .collect()
    }

    /// The BM25 score of every candidate, summed over the query's terms.
    fn score_candidates(&self, docs: &[u64], terms: &[String]) -> Vec<f32> {
        let mut scores = vec![0.0f32; docs.len()];
        if docs.is_empty() {
            return scores;
        }
        let n_docs = self.n_docs() as f32;
        let avgdl = self.avgdl();
        for term in terms {
            let plist = self.postings.get(term);
            if plist.is_empty() {
                continue;
            }
            let df = plist.len() as f32;
            let mut i = 0usize;
            let mut j = 0usize;
            while i < plist.len() && j < docs.len() {
                let posting_doc = plist[i].doc_id;
                let candidate = docs[j];
                if posting_doc < candidate {
                    i += 1;
                } else if posting_doc > candidate {
                    j += 1;
                } else {
                    let doc_len = self.doc_len[candidate as usize] as f32;
                    let score = iotadb_bm25::term(
                        plist[i].term_freq as f32,
                        df,
                        n_docs,
                        doc_len,
                        avgdl,
                        self.params,
                    );
                    scores[j] += score;
                    i += 1;
                    j += 1;
                }
            }
        }
        scores
    }
}

/// The shuffled control: the same cells, with the term-document correspondence destroyed.
///
/// Each term's postings keep their count and their weights; the documents they point at
/// are permuted. A pipeline that beats the floor but not the shuffle carries no signal.
fn shuffle_cells(cells: &CellPostings) -> CellPostings {
    let mut out = CellPostings::new();
    let mut state: u64 = 0x9E37_79B9_7F4A_7C15;
    for (term, plist) in cells.iter() {
        // The documents stay where they are; the weights move. The correspondence between
        // a term and a document is what is destroyed.
        let mut weights: Vec<Cell<i64>> = plist.iter().map(|p| p.cell).collect();
        for i in (1..weights.len()).rev() {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            let j = (state % (i as u64 + 1)) as usize;
            weights.swap(i, j);
        }
        for (posting, cell) in plist.iter().zip(weights) {
            out.insert(term, posting.doc_id, cell);
        }
    }
    out
}

/// The intersection of two sorted, duplicate-free id lists.
#[must_use]
pub fn intersect_ids(a: &[u64], b: &[u64]) -> Vec<u64> {
    let mut out = Vec::with_capacity(a.len().min(b.len()));
    let mut i = 0usize;
    let mut j = 0usize;
    while i < a.len() && j < b.len() {
        match a[i].cmp(&b[j]) {
            std::cmp::Ordering::Less => i += 1,
            std::cmp::Ordering::Greater => j += 1,
            std::cmp::Ordering::Equal => {
                out.push(a[i]);
                i += 1;
                j += 1;
            }
        }
    }
    out
}

/// The union of two sorted, duplicate-free id lists.
#[must_use]
pub fn union_ids(a: &[u64], b: &[u64]) -> Vec<u64> {
    let mut out = Vec::with_capacity(a.len() + b.len());
    let mut i = 0usize;
    let mut j = 0usize;
    while i < a.len() && j < b.len() {
        match a[i].cmp(&b[j]) {
            std::cmp::Ordering::Less => {
                out.push(a[i]);
                i += 1;
            }
            std::cmp::Ordering::Greater => {
                out.push(b[j]);
                j += 1;
            }
            std::cmp::Ordering::Equal => {
                out.push(a[i]);
                i += 1;
                j += 1;
            }
        }
    }
    out.extend_from_slice(&a[i..]);
    out.extend_from_slice(&b[j..]);
    out
}

/// The ids of `a` that are not in `b`. Both are sorted and duplicate-free.
#[must_use]
pub fn difference_ids(a: &[u64], b: &[u64]) -> Vec<u64> {
    let mut out = Vec::with_capacity(a.len());
    let mut j = 0usize;
    for id in a {
        while j < b.len() && b[j] < *id {
            j += 1;
        }
        if j < b.len() && b[j] == *id {
            continue;
        }
        out.push(*id);
    }
    out
}

/// Whether the token stream carries the run on consecutive positions.
#[must_use]
pub fn contains_run(tokens: &[u32], run: &[u32]) -> bool {
    if run.is_empty() || run.len() > tokens.len() {
        return false;
    }
    tokens.windows(run.len()).any(|window| window == run)
}
