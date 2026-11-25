//! Self-hostable search machinery. Scope is supplied by a trusted caller after authentication.
//! No cloud account, billing, provisioning, or credential approval is required here.
#[cfg(test)]
#[path = "tests.rs"]
mod contract_tests;
pub mod fusion;
pub mod host;
pub mod http;
pub mod index;
pub mod meta;

use crate::fetch::FetchBackend;
use crate::iotadb::IoResult;
use index::SearchIndex;
use meta::MetaSearch;
use std::{collections::BTreeMap, future::Future, sync::Arc};

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct SearchResult {
    pub url: String,
    pub title: String,
    pub snippet: String,
    pub engine: String,
    /// The score. In a ranked result it is the exact fixed-point integer of the
    /// fusion (2^20 is one point); in a cached or operator row it is the
    /// weighted vote of that row in its own list.
    pub score: f64,
    pub freshness_secs: Option<u64>,
}
#[derive(Debug, Clone)]
pub struct SearchResponse {
    pub results: Vec<SearchResult>,
    pub engine: String,
}
#[derive(Debug, Clone, serde::Serialize)]
pub struct EngineReport {
    pub engine: String,
    pub ok: bool,
    pub count: usize,
    pub error: Option<String>,
    pub family: Option<String>,
    pub verdict: Option<String>,
}
pub type ProviderResults = Vec<(String, Result<SearchResponse, String>)>;

/// Values are explicit per call, avoiding request-time global environment mutation.
pub fn family_weights(raw: &str) -> BTreeMap<String, f64> {
    raw.split(',')
        .filter_map(|pair| {
            let (name, weight) = pair.split_once('=')?;
            let name = name.trim().to_ascii_lowercase();
            let weight: f64 = weight.trim().parse().ok()?;
            (!name.is_empty() && weight.is_finite() && weight > 0.0).then_some((name, weight))
        })
        .collect()
}

/// Linear family agreement: one contribution per independent family, never agreement squared.
///
/// The lists are the arms of the fusion, and the heavier a family is the earlier
/// its arm: the fusion's tie-break goes to the family the operator trusts.
pub fn meta_lists(
    meta: &meta::Meta,
    n: usize,
    weights: &BTreeMap<String, f64>,
) -> Vec<Vec<SearchResult>> {
    let mut lists: BTreeMap<String, Vec<SearchResult>> = BTreeMap::new();
    for hit in meta.hits.iter().take(n) {
        for family in &hit.families {
            lists.entry(family.clone()).or_default().push(SearchResult {
                url: hit.url.clone(),
                title: hit.title.clone(),
                snippet: hit.snippet.clone(),
                engine: family.clone(),
                score: weights.get(family).copied().unwrap_or(1.0),
                freshness_secs: None,
            });
        }
    }
    let mut arms: Vec<(f64, Vec<SearchResult>)> = lists
        .into_values()
        .map(|mut rows| {
            let weight = rows.first().map_or(1.0, |r| r.score);
            rank_votes(&mut rows, weight);
            (weight, rows)
        })
        .collect();
    arms.sort_by(|a, b| b.0.total_cmp(&a.0));
    arms.into_iter().map(|(_, rows)| rows).collect()
}

/// Calibrate heterogeneous providers by position, not incomparable raw BM25/flat scores.
pub fn rank_votes(rows: &mut [SearchResult], weight: f64) {
    for (rank, row) in rows.iter_mut().enumerate() {
        row.score = weight / (rank + 1) as f64;
    }
}

pub struct TieredResult {
    pub lists: Vec<Vec<SearchResult>>,
    pub reports: Vec<EngineReport>,
    /// Only public operator/native answers. Private caller-supplied lists are never copied here.
    pub operator_results: Vec<SearchResult>,
    pub tiers: Vec<&'static str>,
    pub cached: bool,
    pub operator_ran: bool,
}
impl TieredResult {
    /// The ranking: the exact fusion over the lists, with the query as one more
    /// arm. The query is used: the reranker scores the candidates against it.
    pub fn ranked(&self, query: &str, n: usize) -> Vec<SearchResult> {
        fusion::fuse_and_rank(&self.lists, query, n)
    }
    /// The ranking and what the fusion did: how many arm positions were read
    /// and how many were pruned.
    pub fn fused(&self, query: &str, n: usize) -> fusion::Fused {
        fusion::fuse(&self.lists, query, n)
    }
}

/// Cache -> scoped corpus -> concurrent native/operator search. The provider future is never
/// polled on a shared-cache hit. Credential approval and private-result persistence belong to callers.
/// Storage failure is an error, not an empty corpus. Caller must validate query/count first.
///
/// The meta search carries the engines' state: the breaker's cooldown survives from one search to
/// the next, so an engine that refused is not asked again while it is out of the rotation.
#[allow(clippy::too_many_arguments)]
pub async fn search_tiers<F, P>(
    fetcher: Arc<F>,
    meta: &MetaSearch,
    engines: &[String],
    weights: &BTreeMap<String, f64>,
    query: &str,
    n: usize,
    crawl_index: &SearchIndex,
    shared_hit: Option<Vec<SearchResult>>,
    private_hit: Option<Vec<SearchResult>>,
    providers: P,
) -> IoResult<TieredResult>
where
    F: FetchBackend + 'static,
    P: Future<Output = ProviderResults>,
{
    let mut out = TieredResult {
        lists: Vec::new(),
        reports: Vec::new(),
        operator_results: Vec::new(),
        tiers: Vec::new(),
        cached: false,
        operator_ran: false,
    };
    let shared_cached = shared_hit.is_some();
    for rows in [shared_hit, private_hit].into_iter().flatten() {
        if !out.cached {
            out.tiers.push("cache");
        }
        out.cached = true;
        out.lists.push(rows);
    }
    let mut own = crawl_index.search(query, n).await?;
    rank_votes(
        &mut own,
        weights.get("webfold-index").copied().unwrap_or(1.0),
    );
    if !own.is_empty() {
        out.reports.push(EngineReport {
            engine: "webfold-index".into(),
            ok: true,
            count: own.len(),
            error: None,
            family: None,
            verdict: None,
        });
        out.tiers.push("index");
        out.lists.push(own);
    }
    if !shared_cached {
        let (from_engines, ran) = tokio::join!(
            meta.search(fetcher.clone(), query, engines, n),
            providers
        );
        out.operator_ran = !engines.is_empty() || !ran.is_empty();
        for (engine, result) in ran {
            let (ok, count, error) = match result {
                Ok(mut r) => {
                    let count = r.results.len();
                    rank_votes(&mut r.results, weights.get(&engine).copied().unwrap_or(1.0));
                    out.operator_results.extend(r.results.clone());
                    out.lists.push(r.results);
                    (true, count, None)
                }
                Err(e) => (false, 0, Some(e)),
            };
            out.reports.push(EngineReport {
                engine,
                ok,
                count,
                error,
                family: None,
                verdict: None,
            });
        }
        for report in &from_engines.engines {
            let ok = report.verdict == "healthy";
            out.reports.push(EngineReport {
                engine: report.engine.clone(),
                ok,
                count: report.rows,
                error: (!ok).then(|| {
                    report
                        .reason
                        .clone()
                        .unwrap_or_else(|| report.verdict.clone())
                }),
                family: Some(report.family.clone()),
                verdict: Some(report.verdict.clone()),
            });
        }
        let lists = meta_lists(&from_engines, n, weights);
        if !lists.is_empty() {
            out.tiers.push("meta");
        }
        out.operator_results.extend(lists.iter().flatten().cloned());
        out.lists.extend(lists);
        if !out.operator_results.is_empty() {
            out.tiers.push("engines");
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_positive_finite_family_weights_are_admitted() {
        let w = family_weights("crossref=1.2,bad=inf,nan=NaN,negative=-1,zero=0,openalex=0.8");
        assert_eq!(w.len(), 2);
        assert_eq!(w["crossref"], 1.2);
    }
    /// The query reaches the ranking through the service path: the same lists,
    /// ranked with a query and without one, are not in the same order.
    #[test]
    fn the_query_reaches_the_ranking_through_the_service_path() {
        let hit = |engine: &str, url: &str, title: &str| SearchResult {
            url: url.into(),
            title: title.into(),
            snippet: String::new(),
            engine: engine.into(),
            score: 1.0,
            freshness_secs: None,
        };
        let tiered = TieredResult {
            lists: vec![
                vec![
                    hit("a", "https://x.test", "cooking fusion cuisine"),
                    hit("a", "https://y.test", "rust ownership"),
                ],
                vec![
                    hit("b", "https://y.test", "rust ownership"),
                    hit("b", "https://x.test", "cooking fusion cuisine"),
                ],
            ],
            reports: vec![],
            operator_results: vec![],
            tiers: vec![],
            cached: false,
            operator_ran: false,
        };
        let order = |rows: Vec<SearchResult>| {
            rows.into_iter().map(|r| r.url).collect::<Vec<_>>()
        };
        assert_ne!(
            order(tiered.ranked("rust borrow checker", 10)),
            order(tiered.ranked("", 10)),
            "the query did not reach the ranking"
        );
        // The ranking is the exact fusion, and the report says what it read.
        let fused = tiered.fused("rust borrow checker", 10);
        assert_eq!(fused.results.len(), 2);
        assert_eq!(fused.summary().total, fused.report.total);
        assert!(fused.summary().scored <= fused.summary().total);
    }

    /// Two families that agree are two contributions, and the score is the exact
    /// fixed-point integer the fusion computed.
    #[test]
    fn agreement_is_linear_over_the_families_and_the_scores_are_exact() {
        let meta = meta::Meta {
            hits: vec![crate::search::consensus::ConsensusHit {
                url: "https://example.org/".into(),
                title: "A".into(),
                snippet: "B".into(),
                engines: vec!["crossref".into(), "openalex".into()],
                families: vec!["crossref".into(), "openalex".into()],
                agree: 2,
                score: 1.0,
            }],
            engines: vec![],
        };
        let fused = fusion::fuse(
            &meta_lists(&meta, 10, &family_weights("crossref=1.2,openalex=0.8")),
            "",
            10,
        );
        assert_eq!(fused.results.len(), 1);
        assert_eq!(
            fused.scores[0],
            2 * crate::rrf::contribution(fusion::FUSION_K, 0)
        );
        assert_eq!(fused.results[0].score, fused.scores[0] as f64);
    }
}
