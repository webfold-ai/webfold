//! The fusion: the exact rank fusion over the arms, with the query as one more arm.
//!
//! What it is: the ranking the service path answers with. The lists the engines
//! returned are the arms; the reranker's list is one more arm; the fusion is
//! [`crate::rrf::rrf_fuse_exact`], the fixed-point integer rank fusion whose
//! pruning never changes the answer.
//!
//! What it guarantees:
//!
//! * **The query is used.** The reranker scores the candidates against the query
//!   and its list is one more arm of the fusion. The reranker never replaces the
//!   other arms: it is one vote among the votes, exactly as the pipeline does it.
//! * **The scores are exact.** They are fixed-point integers (2^20 is one point),
//!   so two runs over the same candidates give the same numbers and the same
//!   order. A float sum cannot promise that.
//! * **The report says what was read.** How many arm positions were read, how
//!   many there were, and how many candidates were pruned, so the answer can be
//!   read after the fact.
//!
//! What it deliberately does not do: it does not fetch, it does not re-score the
//! candidates' text (the caller hands it the text it has), and it does not
//! weight one arm above another. The family weight is a selection and ordering
//! knob, not a multiplier on the score: the exact fusion gives every arm the
//! same contribution, and the arms are the families.

use super::SearchResult;
use crate::rrf::{self, FusionReport};
use crate::search::rerank::{rerank, RerankDoc};
use std::collections::{BTreeMap, BTreeSet};

/// The rank-fusion constant: the standard one.
pub const FUSION_K: usize = rrf::DEFAULT_K;

/// One candidate: the URL, the best title and snippet anybody gave it, and the
/// engines that returned it.
#[derive(Debug, Clone, Default)]
struct Candidate {
    url: String,
    title: String,
    snippet: String,
    engines: BTreeSet<String>,
    freshness_secs: Option<u64>,
}

/// What the fusion produced.
#[derive(Debug, Clone)]
pub struct Fused {
    /// The ranking, best first.
    pub results: Vec<SearchResult>,
    /// The exact fixed-point integer score of every result, in the same order.
    pub scores: Vec<i64>,
    /// What the fusion read and what it skipped.
    pub report: FusionReport,
}

/// What the fusion did, in the shape the answer carries.
#[derive(Debug, Clone, Copy, serde::Serialize)]
pub struct FusionSummary {
    /// How many arm positions were read.
    pub scored: usize,
    /// How many arm positions there were in total.
    pub total: usize,
    /// How many candidates were pruned: their bound could not reach the top-k.
    pub discarded: usize,
    /// The fraction of the arm positions that were not read.
    pub pruned_fraction: f64,
}

impl Fused {
    /// What the fusion did, in the shape the answer carries.
    #[must_use]
    pub fn summary(&self) -> FusionSummary {
        FusionSummary {
            scored: self.report.scored,
            total: self.report.total,
            discarded: self.report.discarded,
            pruned_fraction: self.report.pruned_fraction(),
        }
    }
}

/// Fuse the lists into one ranking.
///
/// Every list is one arm: the rows of one engine, one family or one source. The
/// reranker's list over the same candidates is one more arm. The fusion is the
/// exact one, so the scores are fixed-point integers and the pruning never
/// changes the answer.
///
/// A row whose score is not a finite, non-negative number is not a vote: a
/// broken row cannot poison the ranking. One voter cannot vote twice for the
/// same URL: a copy inside one arm (a cached copy of a row the same engine
/// already returned) is not a second vote.
#[must_use]
pub fn fuse(lists: &[Vec<SearchResult>], query: &str, n: usize) -> Fused {
    // The candidates, in the order they were first seen. The order decides the
    // fusion's tie-break, so it is the arms' order and not an accident.
    let mut index: BTreeMap<String, usize> = BTreeMap::new();
    let mut candidates: Vec<Candidate> = Vec::new();
    let mut arms: Vec<Vec<u64>> = Vec::new();

    for list in lists {
        let mut arm: Vec<u64> = Vec::new();
        let mut seen: BTreeSet<u64> = BTreeSet::new();
        for row in list {
            if !row.score.is_finite() || row.score < 0.0 {
                continue;
            }
            let id = match index.get(&row.url) {
                Some(id) => *id,
                None => {
                    let id = candidates.len();
                    index.insert(row.url.clone(), id);
                    candidates.push(Candidate {
                        url: row.url.clone(),
                        ..Candidate::default()
                    });
                    id
                }
            };
            let candidate = &mut candidates[id];
            if row.title.len() > candidate.title.len() {
                candidate.title = row.title.clone();
            }
            if row.snippet.len() > candidate.snippet.len() {
                candidate.snippet = row.snippet.clone();
            }
            candidate.engines.insert(row.engine.clone());
            candidate.freshness_secs = candidate
                .freshness_secs
                .into_iter()
                .chain(row.freshness_secs)
                .min();
            if seen.insert(id as u64) {
                arm.push(id as u64);
            }
        }
        if !arm.is_empty() {
            arms.push(arm);
        }
    }

    // The reranker is one more arm of the fusion, never the ranking itself. An
    // empty query is not a question, so it adds no arm.
    if !query.trim().is_empty() && !candidates.is_empty() {
        let docs: Vec<RerankDoc> = candidates
            .iter()
            .enumerate()
            .map(|(id, candidate)| {
                RerankDoc::new(
                    format!("{} {}", candidate.title, candidate.snippet),
                    id.to_string(),
                )
            })
            .collect();
        let ranked = rerank(query, &docs, docs.len());
        arms.push(ranked.iter().map(|(id, _)| *id as u64).collect());
    }

    let borrowed: Vec<&[u64]> = arms.iter().map(|arm| arm.as_slice()).collect();
    let (fused, report) = rrf::rrf_fuse_exact(&borrowed, FUSION_K, n);

    let mut results = Vec::with_capacity(fused.len());
    let mut scores = Vec::with_capacity(fused.len());
    for (id, score) in fused {
        let Some(candidate) = candidates.get(id as usize) else {
            continue;
        };
        results.push(SearchResult {
            url: candidate.url.clone(),
            title: candidate.title.clone(),
            snippet: candidate.snippet.clone(),
            engine: candidate
                .engines
                .iter()
                .cloned()
                .collect::<Vec<_>>()
                .join("+"),
            // The exact fixed-point score: 2^20 is one point, and the integer is
            // exactly representable, so nothing is rounded on the way out.
            score: score as f64,
            freshness_secs: candidate.freshness_secs,
        });
        scores.push(score);
    }
    Fused {
        results,
        scores,
        report,
    }
}

/// Fuse the lists and rank them. The query is used: the reranker's list is one
/// more arm of the fusion.
///
/// The score of a ranked result is the exact fixed-point integer of the fusion
/// (2^20 is one point).
#[must_use]
pub fn fuse_and_rank(lists: &[Vec<SearchResult>], query: &str, n: usize) -> Vec<SearchResult> {
    fuse(lists, query, n).results
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hit(engine: &str, url: &str, title: &str, snippet: &str) -> SearchResult {
        SearchResult {
            url: url.into(),
            title: title.into(),
            snippet: snippet.into(),
            engine: engine.into(),
            score: 1.0,
            freshness_secs: None,
        }
    }

    #[test]
    fn independent_votes_add_but_cache_copies_do_not() {
        let fused = fuse(
            &[
                vec![
                    hit("crossref", "https://a.test", "A", "B"),
                    hit("crossref", "https://a.test", "A", "B"),
                ],
                vec![hit("openalex", "https://a.test", "A", "B")],
                vec![hit("webfold-index", "https://a.test", "A", "B")],
            ],
            "",
            10,
        );
        assert_eq!(fused.results.len(), 1);
        // Three arms, three contributions: the copy inside one arm is not a fourth.
        assert_eq!(fused.scores[0], 3 * rrf::contribution(FUSION_K, 0));
    }

    #[test]
    fn nonfinite_votes_cannot_poison_ranking() {
        let mut row = hit("bad", "https://a.test", "A", "B");
        row.score = f64::NAN;
        assert!(fuse(&[vec![row]], "", 10).results.is_empty());
    }

    /// The query is one more arm of the fusion, and it changes the order.
    #[test]
    fn the_query_changes_the_order() {
        let lists = vec![
            vec![
                hit(
                    "a",
                    "https://x.test",
                    "cooking fusion cuisine",
                    "a pan and a stove",
                ),
                hit(
                    "a",
                    "https://y.test",
                    "rust ownership",
                    "the borrow checker",
                ),
            ],
            vec![
                hit(
                    "b",
                    "https://y.test",
                    "rust ownership",
                    "the borrow checker",
                ),
                hit(
                    "b",
                    "https://x.test",
                    "cooking fusion cuisine",
                    "a pan and a stove",
                ),
            ],
        ];
        let without = fuse(&lists, "", 10);
        let with = fuse(&lists, "rust borrow checker", 10);
        let order = |f: &Fused| f.results.iter().map(|r| r.url.clone()).collect::<Vec<_>>();
        assert_ne!(
            order(&without),
            order(&with),
            "the query did not reach the ranking"
        );
        assert_eq!(order(&without), vec!["https://x.test", "https://y.test"]);
        assert_eq!(order(&with), vec!["https://y.test", "https://x.test"]);
    }

    /// The scores are the exact fixed-point integers, not a float sum.
    #[test]
    fn the_scores_are_the_exact_integers() {
        let lists = vec![
            vec![
                hit("a", "https://x.test", "x", "x"),
                hit("a", "https://y.test", "y", "y"),
            ],
            vec![
                hit("b", "https://y.test", "y", "y"),
                hit("b", "https://x.test", "x", "x"),
            ],
        ];
        let fused = fuse(&lists, "y", 10);
        // The first result is first in one arm, second in the other and first in
        // the rerank arm: three exact contributions, and nothing else.
        let want = rrf::contribution(FUSION_K, 0)
            + rrf::contribution(FUSION_K, 1)
            + rrf::contribution(FUSION_K, 0);
        assert_eq!(fused.scores[0], want);
        // The score the answer carries is that integer, exactly.
        assert_eq!(fused.results[0].score, want as f64);
        // Without the query the same two candidates have two contributions each.
        let without = fuse(&lists, "", 10);
        assert_eq!(
            without.scores[0],
            rrf::contribution(FUSION_K, 0) + rrf::contribution(FUSION_K, 1)
        );
    }

    /// The report says how much was read and how much was skipped.
    #[test]
    fn the_report_says_what_was_read() {
        let mut arms = Vec::new();
        let mut ids: Vec<Vec<u64>> = Vec::new();
        for arm in 0..4u64 {
            let list: Vec<SearchResult> = (0..20)
                .map(|i| hit("e", &format!("https://{arm}-{i}.test"), "t", "s"))
                .collect();
            arms.push(list);
            ids.push((0..20).map(|i| arm * 20 + i).collect());
        }
        let fused = fuse(&arms, "", 3);
        assert_eq!(fused.report.total, 80);
        assert!(fused.report.scored <= fused.report.total);
        assert_eq!(fused.results.len(), 3);
        // The answer is the top-k the exhaustive fusion would give.
        let borrowed: Vec<&[u64]> = ids.iter().map(|arm| arm.as_slice()).collect();
        let exhaustive = rrf::rrf_fuse_integer(&borrowed, FUSION_K);
        let want: Vec<u64> = exhaustive.iter().take(3).map(|(id, _)| *id).collect();
        let got: Vec<u64> = fused.results.iter().map(|r| id_of(&r.url)).collect();
        assert_eq!(got, want);
        assert_eq!(fused.summary().total, 80);
        assert_eq!(fused.summary().scored, fused.report.scored);
    }

    /// The candidate id of a URL of the report test: `https://<arm>-<row>.test`.
    fn id_of(url: &str) -> u64 {
        let body = url.trim_start_matches("https://").trim_end_matches(".test");
        let (arm, row) = body.split_once('-').expect("the url of the report test");
        arm.parse::<u64>().unwrap() * 20 + row.parse::<u64>().unwrap()
    }

    /// The fusion is deterministic: the same candidates in the same order give
    /// the same numbers.
    #[test]
    fn the_fusion_is_deterministic() {
        let lists = vec![
            vec![
                hit("a", "https://x.test", "x", "x"),
                hit("a", "https://y.test", "y", "y"),
            ],
            vec![
                hit("b", "https://y.test", "y", "y"),
                hit("b", "https://x.test", "x", "x"),
            ],
        ];
        let first = fuse(&lists, "rust", 10);
        let second = fuse(&lists, "rust", 10);
        assert_eq!(first.scores, second.scores);
        let urls = |f: &Fused| f.results.iter().map(|r| r.url.clone()).collect::<Vec<_>>();
        assert_eq!(urls(&first), urls(&second));
    }
}
