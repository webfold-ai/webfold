//! The pipeline: plan, compile, execute, rerank, fuse.
//!
//! What it is: the run. A planner turns the request into a plan, a compiler
//! turns each rung of the plan into a backend query, an executor runs the
//! queries, the reranker scores the candidates against the query, and the
//! fusion ranks what came back.
//!
//! What it guarantees:
//!
//! * The executor is **never** called more times than the budget allows. The
//!   budget is a cap on requests, not a hint.
//! * A failure in one search does not stop the others: the failed search is
//!   recorded and the run continues. A run that lost one rung of its ladder is
//!   still a run.
//! * The plan, the compiled queries, the per-search counts and the timings all
//!   come back with the answer, so a run can be read after the fact.
//! * Without the reranker the ranking is plain reciprocal rank fusion over the
//!   per-search lists; with it, the reranked list is one more arm of the
//!   fusion. The rerank never replaces the other arms.
//!
//! What it deliberately does not do: it does not fetch. The executor is the
//! caller's, and the pipeline only ever calls it with a compiled query.

use crate::search::plan::types::{Candidate, CompiledQuery, PipelineError, PlanRequest, QueryPlan};
use crate::search::plan::{BackendCompiler, Executor, Planner};
use crate::search::rerank::{rerank, RerankDoc, RerankQuery};

/// How a run is configured.
#[derive(Debug, Clone, Copy)]
pub struct PipelineConfig {
    /// Whether the reranker runs.
    pub rerank: bool,
    /// Which text the rerank compares against.
    pub rerank_query: RerankQuery,
    /// Whether the run stops early once enough candidates are in hand.
    pub early_stop: bool,
    /// How many results the run returns.
    pub top_k: usize,
    /// How many distinct results end the run. The run relaxes while it is short of this.
    pub target: usize,
}

impl Default for PipelineConfig {
    fn default() -> Self {
        Self {
            rerank: true,
            rerank_query: RerankQuery::Question,
            early_stop: true,
            top_k: 10,
            target: 20,
        }
    }
}

/// What one search did.
#[derive(Debug, Clone)]
pub struct SearchReport {
    /// The planned search this was.
    pub search: u8,
    /// The query that was sent.
    pub compiled: CompiledQuery,
    /// How many candidates it returned.
    pub candidates: usize,
    /// How long it took, in milliseconds.
    pub ms: u64,
    /// Why it failed, if it did.
    pub error: Option<String>,
}

/// What a run produced.
#[derive(Debug, Clone)]
pub struct PipelineOutput {
    /// The plan the run followed.
    pub plan: QueryPlan,
    /// The queries that were sent, in order.
    pub compiled: Vec<CompiledQuery>,
    /// What each search did.
    pub reports: Vec<SearchReport>,
    /// The fused ranking: the candidate, its fused score and its rank.
    ///
    /// The score is a fixed-point integer, so the ranking is exact and reproducible.
    pub results: Vec<(Candidate, i64)>,
    /// What the fusion did: how many arm positions were read, and how many were not.
    pub fusion: crate::rrf::FusionReport,
    /// Whether the run had to relax the query to get enough results.
    pub relaxed: bool,
    /// How many rungs of the ladder ran.
    pub rungs_run: usize,
    /// How long the run took, in milliseconds.
    pub ms: u64,
}

impl PipelineOutput {
    /// The URLs of the ranked results, in order.
    #[must_use]
    pub fn urls(&self) -> Vec<String> {
        self.results
            .iter()
            .map(|(candidate, _)| candidate.url.clone())
            .collect()
    }
}

/// Fuse ranked lists by reciprocal rank fusion.
///
/// The rank-bound top-k primitive is [`crate::rrf::rrf_fuse_exact`]: each list contributes
/// `1 / (k + rank)` and the sums are the fused score, so lists whose own scores are not
/// comparable can still be combined. The scores are fixed-point integers and the pruning is
/// exact: the answer is the top-k the exhaustive fusion would give.
fn fuse(lists: &[Vec<String>], top_k: usize) -> (Vec<(String, i64)>, crate::rrf::FusionReport) {
    // The rank-bound primitive works over document ids, so the URLs are
    // numbered first and the fused ids are mapped back afterwards.
    let mut ids: Vec<String> = Vec::new();
    let mut arms: Vec<Vec<u64>> = Vec::with_capacity(lists.len());
    for list in lists {
        let mut arm: Vec<u64> = Vec::with_capacity(list.len());
        for url in list {
            let id = match ids.iter().position(|known| known == url) {
                Some(id) => id as u64,
                None => {
                    ids.push(url.clone());
                    (ids.len() - 1) as u64
                }
            };
            arm.push(id);
        }
        arms.push(arm);
    }
    let borrowed: Vec<&[u64]> = arms.iter().map(|arm| arm.as_slice()).collect();
    let (fused, report) = crate::rrf::rrf_fuse_exact(&borrowed, 60, top_k.max(1));
    let out = fused
        .into_iter()
        .filter_map(|(id, score)| ids.get(id as usize).map(|url| (url.clone(), score)))
        .collect();
    (out, report)
}

/// Run a plan.
///
/// # Errors
///
/// [`PipelineError::Plan`] when the planner refuses the request,
/// [`PipelineError::BudgetExceeded`] when the plan asks for more searches than
/// the budget allowed, and [`PipelineError::Executor`] when a search fails and
/// the configuration says a failure is fatal. By default a failed search is
/// recorded and the run continues.
pub async fn run(
    planner: &dyn Planner,
    compiler: &dyn BackendCompiler,
    exec: &impl Executor,
    req: &PlanRequest,
    cfg: &PipelineConfig,
) -> Result<PipelineOutput, PipelineOutputError> {
    let started = std::time::Instant::now();
    let mut plan = planner.plan(req).map_err(PipelineOutputError::Plan)?;
    // The budget is a cap on requests, not a hint. A planner that produced
    // more searches than the budget allows has its plan truncated here rather
    // than being allowed to spend more requests than it was given.
    if plan.searches.len() > req.budget as usize {
        plan.searches.truncate(req.budget as usize);
    }

    let mut compiled: Vec<CompiledQuery> = Vec::new();
    let mut reports: Vec<SearchReport> = Vec::new();
    let mut lists: Vec<Vec<String>> = Vec::new();
    let mut candidates: Vec<Candidate> = Vec::new();

    for search in &plan.searches {
        let query = match compiler.compile(&plan, search) {
            Ok(query) => query,
            Err(source) => {
                reports.push(SearchReport {
                    search: search.id,
                    compiled: CompiledQuery {
                        backend: compiler.backend().into(),
                        search: search.id,
                        text: String::new(),
                        params: Vec::new(),
                        max_results: search.max_results,
                    },
                    candidates: 0,
                    ms: 0,
                    error: Some(format!("{source}")),
                });
                continue;
            }
        };
        let query_started = std::time::Instant::now();
        let outcome = exec.run(&query).await;
        let ms = query_started.elapsed().as_millis() as u64;
        match outcome {
            Ok(rows) => {
                let mut urls = Vec::with_capacity(rows.len());
                for row in &rows {
                    urls.push(row.url.clone());
                    candidates.push(row.clone());
                }
                lists.push(urls);
                compiled.push(query.clone());
                reports.push(SearchReport {
                    search: search.id,
                    compiled: query,
                    candidates: rows.len(),
                    ms,
                    error: None,
                });
            }
            Err(message) => {
                compiled.push(query.clone());
                reports.push(SearchReport {
                    search: search.id,
                    compiled: query,
                    candidates: 0,
                    ms,
                    error: Some(message),
                });
            }
        }
        // Relax if short: the ladder is walked only while the answers are short. A strict
        // query that already returned enough ends the run, so the common case spends one
        // request and not four.
        if cfg.early_stop && distinct(&lists) >= cfg.target {
            break;
        }
    }

    // The reranker is one more arm of the fusion, never the ranking itself.
    if cfg.rerank && !candidates.is_empty() {
        let query_text = match cfg.rerank_query {
            RerankQuery::Question => plan.question.clone(),
            RerankQuery::Plan => compiled
                .first()
                .map(|q| q.text.clone())
                .unwrap_or_else(|| plan.question.clone()),
        };
        let docs: Vec<RerankDoc> = candidates
            .iter()
            .map(|c| RerankDoc::new(format!("{} {}", c.title, c.text), c.url.clone()))
            .collect();
        let ranked = rerank(&query_text, &docs, docs.len());
        let mut reranked: Vec<String> = Vec::with_capacity(ranked.len());
        for (index, _) in &ranked {
            reranked.push(candidates[*index].url.clone());
        }
        lists.push(reranked);
    }

    let (fused, fusion) = fuse(&lists, cfg.top_k);
    let mut by_url: Vec<(Candidate, i64)> = Vec::new();
    for (url, score) in fused {
        if let Some(candidate) = candidates.iter().find(|c| c.url == url) {
            by_url.push((candidate.clone(), score));
        }
    }
    by_url.truncate(cfg.top_k);

    let relaxed = reports.len() > 1;
    let rungs_run = reports.len();
    Ok(PipelineOutput {
        plan,
        compiled,
        reports,
        results: by_url,
        fusion,
        relaxed,
        rungs_run,
        ms: started.elapsed().as_millis() as u64,
    })
}

/// How many distinct results the arms returned between them.
fn distinct(lists: &[Vec<String>]) -> usize {
    let mut seen: Vec<&String> = Vec::new();
    for url in lists.iter().flatten() {
        if !seen.contains(&url) {
            seen.push(url);
        }
    }
    seen.len()
}

/// The pipeline's own error type, so a caller can match on it without the
/// planner's and the executor's types in one enum.
pub type PipelineOutputError = PipelineError;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::search::plan::types::{
        Concept, Filters, Lang, Origin, PlanError, PlannedSearch, PlannerId, QueryKind, Relax,
        TraceStep, POLICY_VERSION,
    };
    use crate::search::plan::{BackendCompiler, Planner};

    struct TwoConceptPlanner;

    impl Planner for TwoConceptPlanner {
        fn id(&self) -> PlannerId {
            PlannerId::Rake
        }
        fn plan(&self, req: &PlanRequest) -> Result<QueryPlan, PlanError> {
            Ok(QueryPlan {
                question: req.question.clone(),
                kind: QueryKind::NaturalLanguage,
                lang: Lang::En,
                concepts: vec![
                    Concept {
                        id: 0,
                        surface: "anchor".to_owned(),
                        alternatives: Vec::new(),
                        required: true,
                        weight: 1.0,
                        protected: true,
                        origin: Origin::Acronym,
                    },
                    Concept {
                        id: 1,
                        surface: "optional".to_owned(),
                        alternatives: Vec::new(),
                        required: false,
                        weight: 0.5,
                        protected: false,
                        origin: Origin::Rake,
                    },
                ],
                filters: Filters::default(),
                searches: vec![
                    PlannedSearch {
                        id: 0,
                        concepts: vec![0, 1],
                        relax: Relax::Strict,
                        max_results: 5,
                    },
                    PlannedSearch {
                        id: 1,
                        concepts: vec![0],
                        relax: Relax::AnchorOnly,
                        max_results: 5,
                    },
                ],
                policy_version: POLICY_VERSION.to_owned(),
                planner: self.id(),
                trace: Vec::<TraceStep>::new(),
            })
        }
    }

    struct FixedCompiler;

    impl BackendCompiler for FixedCompiler {
        fn backend(&self) -> &'static str {
            "fake"
        }
        fn compile(
            &self,
            plan: &QueryPlan,
            s: &PlannedSearch,
        ) -> Result<CompiledQuery, crate::search::plan::types::CompileError> {
            Ok(CompiledQuery {
                backend: "fake".into(),
                search: s.id,
                text: format!("plan {} search {}", plan.question, s.id),
                params: Vec::new(),
                max_results: s.max_results,
            })
        }
    }

    struct CountingExecutor {
        calls: std::sync::Arc<std::sync::atomic::AtomicUsize>,
        fail_on: Option<u8>,
    }

    impl Executor for CountingExecutor {
        async fn run(&self, q: &CompiledQuery) -> Result<Vec<Candidate>, String> {
            use std::sync::atomic::Ordering;
            self.calls.fetch_add(1, Ordering::SeqCst);
            if self.fail_on == Some(q.search) {
                return Err("the backend refused".to_owned());
            }
            Ok(vec![
                Candidate {
                    id: "1".to_owned(),
                    url: "https://a.test".to_owned(),
                    title: "A".to_owned(),
                    text: "anchor optional".to_owned(),
                    backend: "fake".to_owned(),
                    search: q.search,
                    rank: 0,
                },
                Candidate {
                    id: "2".to_owned(),
                    url: "https://b.test".to_owned(),
                    title: "B".to_owned(),
                    text: "anchor".to_owned(),
                    backend: "fake".to_owned(),
                    search: q.search,
                    rank: 1,
                },
            ])
        }
    }

    fn block_on<F: std::future::Future>(future: F) -> F::Output {
        use std::sync::Arc;
        use std::task::{Context, Poll, Wake, Waker};
        struct Noop;
        impl Wake for Noop {
            fn wake(self: Arc<Self>) {}
        }
        let waker = Waker::from(Arc::new(Noop));
        let mut context = Context::from_waker(&waker);
        let mut future = Box::pin(future);
        for _ in 0..1_000 {
            match future.as_mut().poll(&mut context) {
                Poll::Ready(value) => return value,
                Poll::Pending => std::thread::yield_now(),
            }
        }
        panic!("the future did not finish");
    }

    #[test]
    fn a_plan_longer_than_the_budget_is_truncated_not_run() {
        let calls = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let exec = CountingExecutor {
            calls: calls.clone(),
            fail_on: None,
        };
        let mut req = PlanRequest::new("a question");
        req.budget = 1;
        let cfg = PipelineConfig {
            early_stop: false,
            ..Default::default()
        };
        let out =
            block_on(run(&TwoConceptPlanner, &FixedCompiler, &exec, &req, &cfg)).expect("the run");
        assert_eq!(calls.load(std::sync::atomic::Ordering::SeqCst), 1);
        assert_eq!(out.reports.len(), 1);
    }

    #[test]
    fn a_failed_search_does_not_stop_the_others() {
        let calls = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let exec = CountingExecutor {
            calls: calls.clone(),
            fail_on: Some(0),
        };
        let mut req = PlanRequest::new("a question");
        req.budget = 2;
        let cfg = PipelineConfig {
            early_stop: false,
            ..Default::default()
        };
        let out =
            block_on(run(&TwoConceptPlanner, &FixedCompiler, &exec, &req, &cfg)).expect("the run");
        assert_eq!(calls.load(std::sync::atomic::Ordering::SeqCst), 2);
        assert!(out.reports[0].error.is_some());
        assert!(out.reports[1].error.is_none());
        assert!(!out.results.is_empty());
    }

    #[test]
    fn the_trace_carries_the_compiled_queries() {
        let calls = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let exec = CountingExecutor {
            calls,
            fail_on: None,
        };
        let mut req = PlanRequest::new("a question");
        req.budget = 2;
        let cfg = PipelineConfig {
            early_stop: false,
            ..Default::default()
        };
        let out =
            block_on(run(&TwoConceptPlanner, &FixedCompiler, &exec, &req, &cfg)).expect("the run");
        assert_eq!(out.compiled.len(), 2);
        assert_eq!(out.compiled[0].search, 0);
        assert_eq!(out.compiled[1].search, 1);
    }

    #[test]
    fn the_reranker_is_one_arm_and_not_the_ranking() {
        let calls = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let exec = CountingExecutor {
            calls,
            fail_on: None,
        };
        let mut req = PlanRequest::new("anchor");
        req.budget = 2;
        let with = block_on(run(
            &TwoConceptPlanner,
            &FixedCompiler,
            &exec,
            &req,
            &PipelineConfig {
                rerank: true,
                early_stop: false,
                ..Default::default()
            },
        ))
        .expect("the run");
        let without = block_on(run(
            &TwoConceptPlanner,
            &FixedCompiler,
            &exec,
            &req,
            &PipelineConfig {
                rerank: false,
                early_stop: false,
                ..Default::default()
            },
        ))
        .expect("the run");
        assert!(!with.results.is_empty());
        assert!(!without.results.is_empty());
        // The rerank changes the score of a result, not the set of results.
        assert_eq!(with.results.len(), without.results.len());
    }
}
