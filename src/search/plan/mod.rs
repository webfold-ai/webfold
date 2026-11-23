//! The search-query planner: the contract between classifying a question, planning it,
//! compiling it for a backend and running it.
//!
//! What it is: the frozen interface of the planner. A [`Planner`] turns a [`PlanRequest`] into a
//! [`QueryPlan`]; a [`BackendCompiler`] turns one rung of that plan into a [`CompiledQuery`]; an
//! [`Executor`] runs that query and returns [`Candidate`] rows. The three traits below are the
//! only seams between the stages, and the shared vocabulary they exchange lives in [`types`].
//!
//! What it guarantees: the shared types round-trip through `serde_json`; a plan carries at most
//! [`HARD_MAX_SEARCHES`] searches, and [`QueryPlan::validate`] refuses one that exceeds the cap;
//! every filter records where it came from, so a constraint that no flag, no explicit field
//! syntax and no sentence of the question produced is visible rather than silent; every plan
//! records the [`POLICY_VERSION`] and the trace that produced it.
//!
//! What it deliberately does not do: it does not classify, plan, compile, fetch or rank. This
//! module holds types and traits only; the stages that implement them arrive as sibling modules
//! of this directory, one per task. It never touches the network, and it never invents an
//! author, a date or a category.
//!
//! # The stages
//!
//! ```text
//! question + flags ─► classify ─► Planner ─► QueryPlan ─► BackendCompiler ─► Executor ─► results
//!                                 (det | llm)  (trace)     (arxiv | web)     (fake in tests)
//! ```
//!
//! # Frozen signatures
//!
//! The later tasks implement these bodies; the signatures are fixed here so the stages compose.
//!
//! | Signature | Task |
//! |---|---|
//! | `classify(input: &str) -> Classified` | T1 |
//! | `detect(text: &str, hint: Option<Lang>) -> (Lang, &'static str)` | T1 |
//! | `protected_spans(q: &str) -> Vec<ProtectedSpan>` | T2 |
//! | `AliasDict::v1() -> &'static AliasDict`, `AliasDict::alternatives(&self, surface: &str) -> &[String]` | T3 |
//! | `rake::concepts(q: &str, lang: Lang, protected: &[ProtectedSpan]) -> Vec<Concept>` | T4 |
//! | `chunk::concepts(q: &str, lang: Lang, protected: &[ProtectedSpan]) -> Vec<Concept>` | T4 |
//! | `compile::sanitize_term(s: &str) -> Option<String>` | T5 |
//! | `compile::ArxivCompiler`, `compile::WebCompiler` | T5 |
//! | `rerank::rerank(query: &str, docs: &[RerankDoc], limit: usize) -> Vec<(usize, f32)>` | T6 |
//! | `pipeline::run(planner: &dyn Planner, compiler: &dyn BackendCompiler, exec: &impl Executor, req: &PlanRequest, cfg: &PipelineConfig) -> Result<PipelineOutput, PipelineError>`, with `PipelineConfig { rerank: bool, rerank_query: RerankQuery, early_stop: bool, top_k: usize }` | T10 |
//!
//! `ProtectedSpan`, `RerankDoc`, `RerankQuery`, `PipelineConfig` and `PipelineOutput` belong to
//! the modules that own them (T2, T6, T10) and are not declared here.

pub mod alias;
pub mod classify;
pub mod chunk;
pub mod compile;
pub mod deterministic;
pub mod llm_planner;
pub mod lang;
pub mod parse;
pub mod protect;
pub mod rake;
pub mod types;

pub use types::*;

/// Turns a request into a plan.
///
/// A planner is a pure function of the request it is given: the same request yields the same
/// plan, trace included. It never touches the network.
pub trait Planner: Send + Sync {
    /// Which planner this is. The answer is recorded in every plan it produces.
    fn id(&self) -> PlannerId;

    /// Plans `req`.
    ///
    /// # Errors
    ///
    /// [`PlanError`] when the question is empty, holds nothing searchable, or the planner itself
    /// failed. A planner never returns a plan that breaks [`QueryPlan::validate`].
    fn plan(&self, req: &PlanRequest) -> Result<QueryPlan, PlanError>;
}

/// Compiles one planned search into the query text one backend understands.
///
/// A compiler is a pure function of `(plan, search)`: it never reinterprets the plan, and it
/// never reaches past the plan for context it was not given.
pub trait BackendCompiler: Send + Sync {
    /// The name of the backend this compiler targets (`arxiv`, `web`).
    fn backend(&self) -> &'static str;

    /// Compiles `search` of `plan` for this backend.
    ///
    /// # Errors
    ///
    /// [`CompileError`] when a term cannot be sanitised, a filter cannot be expressed, or the
    /// compiled text is unbalanced or over the backend's cap.
    fn compile(&self, plan: &QueryPlan, s: &PlannedSearch) -> Result<CompiledQuery, CompileError>;
}

/// Runs one compiled query and returns its candidates.
///
/// The trait is not object safe: an `async fn` in a trait has no `dyn` form. Callers take
/// `&impl Executor` and monomorphise, which is what the pipeline does.
///
/// The future this returns is not required to be `Send`. An executor whose future has to cross a
/// task boundary should box a `Send` future of its own.
#[allow(async_fn_in_trait)]
pub trait Executor: Send + Sync {
    /// Runs `q`.
    ///
    /// # Errors
    ///
    /// The failure message from the backend. One failed search does not stop the others; the
    /// pipeline decides what a failure means for the run.
    async fn run(&self, q: &CompiledQuery) -> Result<Vec<Candidate>, String>;
}

#[cfg(test)]
mod tests {
    use std::borrow::Cow;

    use super::*;

    struct FixedPlanner;

    impl Planner for FixedPlanner {
        fn id(&self) -> PlannerId {
            PlannerId::Verbatim
        }

        fn plan(&self, req: &PlanRequest) -> Result<QueryPlan, PlanError> {
            Ok(QueryPlan {
                question: req.question.clone(),
                kind: QueryKind::Keywords,
                lang: Lang::En,
                concepts: Vec::new(),
                filters: req.filters.clone(),
                searches: Vec::new(),
                policy_version: POLICY_VERSION.to_owned(),
                planner: self.id(),
                trace: Vec::new(),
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
        ) -> Result<CompiledQuery, CompileError> {
            Ok(CompiledQuery {
                backend: Cow::Borrowed(self.backend()),
                search: s.id,
                text: plan.question.clone(),
                params: Vec::new(),
                max_results: s.max_results,
            })
        }
    }

    struct FixedExecutor;

    impl Executor for FixedExecutor {
        async fn run(&self, q: &CompiledQuery) -> Result<Vec<Candidate>, String> {
            Ok(vec![Candidate {
                id: "1".to_owned(),
                url: "https://example.test/".to_owned(),
                title: q.text.clone(),
                text: "body".to_owned(),
                backend: q.backend.to_string(),
                search: q.search,
                rank: 0,
            }])
        }
    }

    #[test]
    fn the_planner_and_the_compiler_work_as_trait_objects() {
        let planner: &dyn Planner = &FixedPlanner;
        let compiler: &dyn BackendCompiler = &FixedCompiler;
        let request = PlanRequest::new("what is GRPO");
        let plan = planner.plan(&request).expect("the plan");
        assert_eq!(plan.planner, PlannerId::Verbatim);
        assert_eq!(plan.question, "what is GRPO");
        let search = PlannedSearch {
            id: 0,
            concepts: Vec::new(),
            relax: Relax::Strict,
            max_results: 5,
        };
        let compiled = compiler
            .compile(&plan, &search)
            .expect("the compiled query");
        assert_eq!(compiled.backend, "fake");
        assert_eq!(compiled.search, 0);
        assert_eq!(compiled.max_results, 5);
    }

    #[test]
    fn the_executor_is_awaitable_through_the_trait() {
        let query = CompiledQuery {
            backend: Cow::Borrowed("fake"),
            search: 3,
            text: "a question".to_owned(),
            params: Vec::new(),
            max_results: 1,
        };
        let candidates = block_on(FixedExecutor.run(&query)).expect("the candidates");
        assert_eq!(candidates.len(), 1);
        assert_eq!(candidates[0].backend, "fake");
        assert_eq!(candidates[0].search, 3);
    }

    /// Runs a future that needs no reactor: the test executor never waits on anything.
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
}
