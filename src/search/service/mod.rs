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
use std::{collections::BTreeMap, future::Future, sync::Arc};

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct SearchResult {
    pub url: String,
    pub title: String,
    pub snippet: String,
    pub engine: String,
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
    lists
        .into_values()
        .map(|mut rows| {
            let weight = rows.first().map_or(1.0, |r| r.score);
            rank_votes(&mut rows, weight);
            rows
        })
        .collect()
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
    pub fn ranked(&self, query: &str, n: usize) -> Vec<SearchResult> {
        fusion::fuse_and_rank(self.lists.clone(), query, n)
    }
}

/// Cache -> scoped corpus -> concurrent native/operator search. The provider future is never
/// polled on a shared-cache hit. Credential approval and private-result persistence belong to callers.
/// Storage failure is an error, not an empty corpus. Caller must validate query/count first.
#[allow(clippy::too_many_arguments)]
pub async fn search_tiers<F, P>(
    fetcher: Arc<F>,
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
        let (meta, ran) = tokio::join!(meta::search(fetcher, query, engines, n), providers);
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
        for report in &meta.engines {
            let ok = report.verdict == "healthy";
            out.reports.push(EngineReport {
                engine: report.engine.clone(),
                ok,
                count: report.rows,
                error: (!ok).then(|| report.verdict.clone()),
                family: Some(report.family.clone()),
                verdict: Some(report.verdict.clone()),
            });
        }
        let lists = meta_lists(&meta, n, weights);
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
    #[test]
    fn agreement_is_linear_and_family_weighted() {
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
        let r = fusion::fuse_and_rank(
            meta_lists(&meta, 10, &family_weights("crossref=1.2,openalex=0.8")),
            "",
            10,
        );
        assert_eq!(r[0].score, 2.0);
    }
}
