//! `webfold search`: one job, flags not subcommands.
//!
//! What it is: the CLI face of the search core. The query is classified, planned and compiled,
//! the compiled expressions are run against the engines of a tab, and the answers are fused and
//! reranked into one ranking. Every flag of the job is read once, here, so the plan and the run
//! cannot disagree about what was asked for.
//!
//! What it guarantees:
//!
//! * `--plan-only` makes **no request at all**: the plan and the compiled expressions are printed
//!   and the run stops before a fetcher exists. The test that says so counts the requests of a
//!   fetcher that never sees one.
//! * The budget is a cap on backend requests, not a hint: the ladder is truncated to the budget
//!   and every rung costs one request.
//! * The flag path and the legacy path print the same JSON shape, so a caller can move from one
//!   to the other without parsing two dialects.
//! * The old entry points (`ask`, `arxiv search`, `arxiv get`, `serp`, `search-eval`) still run
//!   and still print what they printed.
//!
//! What it does not do: it does not reach the network for `--plan-only`, and it does not compile
//! an expression the plan did not ask for.
use crate::cli_document::{query_component, read_source_with_timeout};
use crate::{arg_present, arg_usize, arg_val};

use webfold::search::engine::EngineTab;
use webfold::search::plan::compile::{ArxivCompiler, WebCompiler};
use webfold::search::plan::deterministic::DeterministicPlanner;
use webfold::search::plan::llm_planner::LlmPlanner;
use webfold::search::plan::types::{
    Concept, Lang, Origin, PlanError, PlannedSearch, PlannerId, QueryPlan, Relax, TraceStep,
    POLICY_VERSION,
};
use webfold::search::plan::{
    classify::classify, lang::detect, BackendCompiler, PlanRequest, Planner,
};
use webfold::search::pipeline::{PipelineConfig, PipelineOutput};
use webfold::search::rerank::RerankQuery;
use webfold::serp::{mentions_query, SerpResponse, SerpRow};

/// The usage the search job prints when it is called with nothing to search for.
const SEARCH_USAGE: &str = "usage: webfold search <query> [--count n] [--backend auto|ddg|bing|ecosia] \
[--consensus [--profile web|tech|academic|all | --engines a,b,c]] [--corpus <dir>] \
[--planner none|stopword|rake|linguistic|llm] [--budget n] [--lang xx] [--plan-only] [--trace] \
[--tab general|news|code|images|videos|maps|music|science|files|social] \
[--rerank|--no-rerank] [--rerank-query plan|question] [--answer [--pages n] [--passages n] [--llm [--model m]]]";

/// Build the SERP URL for an HTML engine. `q` is already percent-encoded.
pub(crate) fn search_url(engine: &str, q: &str) -> String {
    // A registered engine builds its own URL, so a vertical is just another
    // entry rather than another branch here.
    if let Some(spec) = webfold::search::engine::registry::default_registry().get(engine) {
        return spec.url.prefix.to_string() + q + spec.url.suffix;
    }
    match engine {
        "bing" => format!("https://www.bing.com/search?q={q}"),
        "ecosia" => format!("https://www.ecosia.org/search?q={q}"),
        // default + duckduckgo
        _ => format!("https://html.duckduckgo.com/html/?q={q}"),
    }
}

/// The engine's own request timeout, from the registry.
fn engine_timeout_ms(engine: &str) -> u16 {
    webfold::search::engine::registry::default_registry()
        .get(engine)
        .map(|e| e.capabilities.timeout_ms)
        .unwrap_or(15_000)
}

/// Why an engine did not answer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum AttemptError {
    /// The engine could not be reached.
    Unreachable(String),
    /// The engine answered, and webfold could not read the answer.
    Unparsable(String),
}

impl std::fmt::Display for AttemptError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            AttemptError::Unreachable(message) | AttemptError::Unparsable(message) => {
                f.write_str(message)
            }
        }
    }
}

/// One engine's attempt at a query: the parsed response (if any) and the body size.
pub(crate) struct Attempt {
    pub(crate) engine: String,
    pub(crate) resp: Option<webfold::serp::SerpResponse>,
    pub(crate) bytes: Option<usize>,
    /// Requests made for this engine (a soft-blocked answer is retried).
    pub(crate) tries: usize,
    /// Why the engine did not answer, when it did not.
    pub(crate) error: Option<AttemptError>,
}

pub(crate) const HTML_ENGINES: &[&str] = &["duckduckgo", "ddg", "bing", "ecosia"];

/// Engine profiles: which engines suit which kind of question.
pub(crate) fn profile_engines(profile: &str) -> Option<&'static str> {
    match profile {
        "web" => Some("duckduckgo,bing,ecosia,wikipedia"),
        "tech" => Some("duckduckgo,bing,hn,wikipedia"),
        "academic" => Some("arxiv,openalex,crossref,wikipedia"),
        "all" => Some("duckduckgo,bing,ecosia,wikipedia,hn,arxiv,openalex,crossref"),
        _ => None,
    }
}

/// `--engines a,b,c` or `--profile web|tech|academic|all` (default web); unknown names are an
/// error, never silently another engine.
pub(crate) fn engines_from_args(args: &[String]) -> Vec<String> {
    let profile = arg_val(args, "--profile").unwrap_or_else(|| "web".into());
    let list = arg_val(args, "--engines").unwrap_or_else(|| {
        profile_engines(&profile)
            .unwrap_or_else(|| {
                eprintln!("unknown --profile {profile:?}; expected web, tech, academic or all");
                std::process::exit(2)
            })
            .to_string()
    });
    let engines: Vec<String> = list
        .split(',')
        .map(|e| e.trim().to_ascii_lowercase())
        .filter(|e| !e.is_empty())
        .collect();
    for e in &engines {
        // A registered engine is always a valid name; the rest have to be an
        // HTML engine the SERP layer knows or an API engine it can parse.
        let registered = webfold::search::engine::registry::default_registry().get(e).is_some();
        if !registered && !HTML_ENGINES.contains(&e.as_str()) && !webfold::search::api::is_api(e) {
            eprintln!(
                "unsupported engine {e:?}; expected a registered engine, one of: {}, or one of: {}",
                HTML_ENGINES.join(", "),
                webfold::search::api::API_ENGINES.join(", ")
            );
            std::process::exit(2);
        }
    }
    engines
}

/// The engines of one tab, in registry order: the tab decides which engines the job may ask.
pub(crate) fn engines_of_tab(tab: EngineTab) -> Vec<String> {
    webfold::search::engine::registry::default_registry()
        .enabled_for_tab(tab)
        .iter()
        .map(|spec| spec.name.to_owned())
        .collect()
}

/// The planner a `--planner` flag names.
pub(crate) fn planner_from_args(args: &[String]) -> Option<webfold::search::plan::PlannerId> {
    use webfold::search::plan::PlannerId;
    match arg_val(args, "--planner").as_deref() {
        Some("none") | Some("verbatim") => Some(PlannerId::Verbatim),
        Some("stopword") => Some(PlannerId::Stopword),
        Some("rake") => Some(PlannerId::Rake),
        Some("linguistic") => Some(PlannerId::Linguistic),
        Some("llm") => Some(PlannerId::Llm),
        _ => None,
    }
}

/// The tab a `--tab` flag names.
pub(crate) fn tab_from_args(args: &[String]) -> Option<webfold::search::engine::EngineTab> {
    use webfold::search::engine::EngineTab;
    match arg_val(args, "--tab").as_deref() {
        Some("general") => Some(EngineTab::General),
        Some("news") => Some(EngineTab::News),
        Some("code") => Some(EngineTab::Code),
        Some("images") => Some(EngineTab::Images),
        Some("videos") => Some(EngineTab::Videos),
        Some("maps") => Some(EngineTab::Maps),
        Some("music") => Some(EngineTab::Music),
        Some("science") => Some(EngineTab::Science),
        Some("files") => Some(EngineTab::Files),
        Some("social") => Some(EngineTab::Social),
        _ => None,
    }
}

/// Whether the run should go through the planner rather than the legacy path.
pub(crate) fn wants_plan(args: &[String]) -> bool {
    arg_present(args, "--plan-only")
        || arg_present(args, "--trace")
        || planner_from_args(args).is_some()
        || arg_present(args, "--budget")
        || arg_present(args, "--rerank")
        || arg_present(args, "--no-rerank")
        || arg_present(args, "--answer")
        || arg_present(args, "--tab")
}

/// The budget a `--budget` flag names, capped at the hard maximum.
pub(crate) fn budget_from_args(args: &[String]) -> u8 {
    let budget = arg_usize(args, "--budget").unwrap_or(4) as u8;
    budget.min(webfold::search::plan::HARD_MAX_SEARCHES as u8)
}

/// The language a `--lang` flag names.
pub(crate) fn lang_from_args(args: &[String]) -> Option<webfold::search::plan::Lang> {
    use webfold::search::plan::Lang;
    match arg_val(args, "--lang").as_deref() {
        Some("en") => Some(Lang::En),
        Some("es") => Some(Lang::Es),
        Some("fr") => Some(Lang::Fr),
        Some("de") => Some(Lang::De),
        Some("pt") => Some(Lang::Pt),
        Some("it") => Some(Lang::It),
        Some("tr") => Some(Lang::Tr),
        Some("id") => Some(Lang::Id),
        Some("ru") => Some(Lang::Ru),
        Some("ja") => Some(Lang::Ja),
        Some("zh") => Some(Lang::Zh),
        Some("ko") => Some(Lang::Ko),
        Some("ar") => Some(Lang::Ar),
        Some("hi") => Some(Lang::Hi),
        Some("el") => Some(Lang::El),
        Some("he") => Some(Lang::He),
        Some("th") => Some(Lang::Th),
        _ => None,
    }
}

/// The plan of `question`, with no network call.
pub(crate) fn plan_of(
    question: &str,
    planner: webfold::search::plan::PlannerId,
    budget: u8,
    lang: Option<webfold::search::plan::Lang>,
) -> Result<QueryPlan, String> {
    let mut request = PlanRequest::new(question);
    request.budget = budget;
    request.lang_hint = lang;
    planner_for(planner).plan(&request).map_err(|e| format!("{e}"))
}

/// The planner a `--planner` flag names, as the planner itself.
fn planner_for(id: PlannerId) -> Box<dyn Planner> {
    match id {
        PlannerId::Stopword => Box::new(DeterministicPlanner::stopword()),
        PlannerId::Rake => Box::new(DeterministicPlanner::rake()),
        PlannerId::Linguistic => Box::new(DeterministicPlanner::linguistic()),
        PlannerId::Llm => Box::new(LlmPlanner::default()),
        PlannerId::Verbatim => Box::new(VerbatimPlanner),
    }
}

/// The verbatim planner: the question is searched as it was written.
///
/// The other planners extract concepts from the question; this one does not, because `--planner
/// none` is the statement that the question is already the query.
struct VerbatimPlanner;

impl Planner for VerbatimPlanner {
    fn id(&self) -> PlannerId {
        PlannerId::Verbatim
    }

    fn plan(&self, req: &PlanRequest) -> Result<QueryPlan, PlanError> {
        let question = req.question.trim().to_owned();
        if question.is_empty() {
            return Err(PlanError::EmptyQuestion);
        }
        let classified = classify(&question);
        if classified.kind == webfold::search::plan::types::QueryKind::Empty {
            return Err(PlanError::EmptyQuestion);
        }
        let (lang, lang_source) = detect(&question, req.lang_hint);
        let mut trace = vec![
            TraceStep::Classified(classified.clone()),
            TraceStep::Lang {
                lang,
                source: lang_source.to_owned(),
            },
        ];
        trace.push(TraceStep::Compiled {
            search: 0,
            backend: "web".to_owned(),
            text: question.clone(),
        });
        let plan = QueryPlan {
            question: question.clone(),
            kind: classified.kind,
            lang,
            concepts: vec![Concept {
                id: 0,
                surface: question,
                alternatives: Vec::new(),
                required: true,
                weight: 1.0,
                protected: false,
                origin: Origin::Stopword,
            }],
            filters: req.filters.clone(),
            searches: vec![PlannedSearch {
                id: 0,
                concepts: vec![0],
                relax: Relax::Strict,
                max_results: req.max_results,
            }],
            policy_version: POLICY_VERSION.to_owned(),
            planner: PlannerId::Verbatim,
            trace,
        };
        plan.validate()?;
        Ok(plan)
    }
}

/// The compiler the engines of the job understand.
fn compiler_for(engines: &[String]) -> Box<dyn BackendCompiler> {
    if engines.first().is_some_and(|engine| engine == "arxiv") {
        Box::new(ArxivCompiler)
    } else {
        Box::new(WebCompiler)
    }
}

/// Where a search job's requests go.
///
/// The CLI's own run uses [`SerpFetcher`], which reaches the network. A test uses a fake that
/// counts the requests, which is how "the plan-only path makes no request" is checked.
pub(crate) trait Fetcher: Send + Sync {
    /// Asks `engine` for `query`, the text as it was written.
    fn fetch(&self, engine: &str, query: &str, count: usize) -> Attempt;
}

/// The fetcher that reaches the network: the engines webfold already had.
struct SerpFetcher;

impl Fetcher for SerpFetcher {
    fn fetch(&self, engine: &str, query: &str, count: usize) -> Attempt {
        serp_attempt(engine, query, count)
    }
}

pub(crate) fn serp_attempt(engine: &str, query: &str, count: usize) -> Attempt {
    let q = query_component(query);
    if let Some(url) = webfold::search::api::api_url(engine, &q, count) {
        let rt = match tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
        {
            Ok(rt) => rt,
            Err(e) => {
                return Attempt {
                    engine: engine.into(),
                    resp: None,
                    bytes: None,
                    tries: 1,
                    error: Some(AttemptError::Unreachable(format!("tokio runtime: {e}"))),
                }
            }
        };
        let fetched = rt.block_on(async {
            use webfold::fetch::FetchBackend;
            // API engines (Wikimedia, arXiv, Crossref, OpenAlex) ask for a descriptive agent with a contact address.
            let contact = std::env::var("WEBFOLD_CONTACT")
                .ok()
                .filter(|c| !c.trim().is_empty());
            let agent = match &contact {
                Some(c) => format!(
                    "webfold/{} (+https://github.com/webfold-ai/webfold; mailto:{})",
                    env!("CARGO_PKG_VERSION"),
                    c.trim()
                ),
                None => format!(
                    "webfold/{} (+https://github.com/webfold-ai/webfold)",
                    env!("CARGO_PKG_VERSION")
                ),
            };
            let opts = webfold::fetch::FetchOptions {
                follow_redirects: true,
                max_redirects: 3,
                timeout_ms: 15_000,
                user_agent: Some(agent),
                ..Default::default()
            };
            webfold::fetch::native::NativeFetcher::new()
                .fetch(&url, &opts)
                .await
        });
        return match fetched {
            Ok(r) => {
                let body = String::from_utf8_lossy(&r.body).into_owned();
                Attempt {
                    engine: engine.into(),
                    resp: Some(webfold::search::api::normalize_api(engine, r.status, &body)),
                    bytes: Some(body.len()),
                    tries: 1,
                    error: None,
                }
            }
            Err(e) => {
                if std::env::var_os("WEBFOLD_DEBUG").is_some() {
                    eprintln!("[serp] {engine}: {e}");
                }
                Attempt {
                    engine: engine.into(),
                    resp: None,
                    bytes: None,
                    tries: 1,
                    error: Some(AttemptError::Unreachable(e.to_string())),
                }
            }
        };
    }
    let url = search_url(engine, &q);
    let timeout = engine_timeout_ms(engine).to_string();
    match read_source_with_timeout(&url, &timeout) {
        Ok((html, _)) => match webfold::serp::normalize(engine, &html, &url) {
            Ok(resp) => Attempt {
                engine: engine.into(),
                bytes: Some(html.len()),
                resp: Some(resp),
                tries: 1,
                error: None,
            },
            Err(e) => Attempt {
                engine: engine.into(),
                resp: None,
                bytes: Some(html.len()),
                tries: 1,
                error: Some(AttemptError::Unparsable(e.to_string())),
            },
        },
        Err(e) => Attempt {
            engine: engine.into(),
            resp: None,
            bytes: None,
            tries: 1,
            error: Some(AttemptError::Unreachable(format!("{e}"))),
        },
    }
}

/// A transport failure is worth one more request. A **soft block is not**.
///
/// The verdict screen marks an engine whose answer does not overlap the query
/// as soft-blocked. That engine answered with something unrelated, and asking
/// again has been measured to cost three requests and three seconds per
/// engine, which is what put the meta search's p95 at 20 s. An engine that
/// cannot answer this question does not answer it better the second time, so
/// the retry now covers only the case where the engine never answered at all.
fn attempt_with_retry(fetcher: &dyn Fetcher, engine: &str, query: &str, count: usize) -> Attempt {
    let mut a = fetcher.fetch(engine, query, count);
    while a.tries < 2 && a.resp.is_none() {
        std::thread::sleep(std::time::Duration::from_millis(500));
        let mut next = fetcher.fetch(engine, query, count);
        next.tries = a.tries + 1;
        a = next;
    }
    a
}

/// Query every engine concurrently; only engines whose verdict is healthy vote.
pub(crate) fn run_consensus(
    query: &str,
    engines: &[String],
    count: usize,
) -> (Vec<Attempt>, Vec<webfold::search::consensus::ConsensusHit>) {
    let fetcher = SerpFetcher;
    run_consensus_with(query, engines, count, &fetcher)
}

/// Query every engine concurrently, through the fetcher the caller names.
pub(crate) fn run_consensus_with(
    query: &str,
    engines: &[String],
    count: usize,
    fetcher: &dyn Fetcher,
) -> (Vec<Attempt>, Vec<webfold::search::consensus::ConsensusHit>) {
    let attempts: Vec<Attempt> = std::thread::scope(|scope| {
        let handles: Vec<_> = engines
            .iter()
            .map(|e| scope.spawn(|| attempt_with_retry(fetcher, e, query, count)))
            .collect();
        handles.into_iter().filter_map(|h| h.join().ok()).collect()
    });
    let voters: Vec<webfold::serp::SerpResponse> = attempts
        .iter()
        .filter(|a| attempt_verdict(query, a) == webfold::search::consensus::Verdict::Healthy)
        .filter_map(|a| a.resp.clone())
        .collect();
    let mut hits = webfold::search::consensus::consensus(&voters);
    hits.truncate(count);
    (attempts, hits)
}

/// API engines answer in JSON and do not soft-block, so only HTML engines get the relevance screen.
pub(crate) fn attempt_verdict(query: &str, a: &Attempt) -> webfold::search::consensus::Verdict {
    let q = (!webfold::search::api::is_api(&a.engine)).then_some(query);
    webfold::search::consensus::verdict(a.resp.as_ref(), a.bytes, q)
}

pub(crate) fn engine_report(query: &str, attempts: &[Attempt]) -> Vec<serde_json::Value> {
    attempts
        .iter()
        .map(|a| {
            serde_json::json!({
                "engine": a.engine,
                "family": webfold::search::consensus::family(&a.engine),
                "classification": a.resp.as_ref().map(|r| r.classification.clone()),
                "rows": a.resp.as_ref().map_or(0, |r| r.results.len()),
                "tries": a.tries,
                "verdict": attempt_verdict(query, a),
            })
        })
        .collect()
}

// --- The job: the flags, read once.

/// The flags of one search job.
///
/// The flags are read once, here, so the plan and the run cannot disagree about what was asked
/// for. An unknown value is an error, never silently another planner or another tab.
#[derive(Debug, Clone)]
pub(crate) struct SearchFlags {
    /// Which planner plans the question.
    pub(crate) planner: PlannerId,
    /// Which tab of engines the job runs on.
    pub(crate) tab: Option<EngineTab>,
    /// The cap on backend requests.
    pub(crate) budget: u8,
    /// Whether the reranker runs. It runs unless `--no-rerank` says otherwise.
    pub(crate) rerank: bool,
    /// What the rerank compares against.
    pub(crate) rerank_query: RerankQuery,
    /// Whether the job stops after the plan, before any request.
    pub(crate) plan_only: bool,
    /// Whether the trace is printed.
    pub(crate) trace: bool,
    /// Whether the pages are read and the question answered.
    pub(crate) answer: bool,
    /// The language hint for the planner.
    pub(crate) lang: Option<Lang>,
    /// How many results the job returns.
    pub(crate) count: usize,
}

impl SearchFlags {
    /// The flags the arguments name.
    pub(crate) fn from_args(args: &[String]) -> Self {
        // An unknown value is an error, never silently another planner or another tab.
        let unknown = |flag: &str, expected: &str| {
            if let Some(value) = arg_val(args, flag) {
                eprintln!("unknown {flag} {value:?}; expected {expected}");
                std::process::exit(2);
            }
        };
        let planner = planner_from_args(args).unwrap_or_else(|| {
            unknown("--planner", "none, stopword, rake, linguistic or llm");
            PlannerId::Rake
        });
        let tab = tab_from_args(args).or_else(|| {
            unknown("--tab", "one of the ten tabs");
            None
        });
        let lang = lang_from_args(args).or_else(|| {
            unknown("--lang", "a two-letter language code");
            None
        });
        let rerank_query = match arg_val(args, "--rerank-query").as_deref() {
            Some("plan") => RerankQuery::Plan,
            Some("question") | None => RerankQuery::Question,
            Some(other) => {
                eprintln!("unknown --rerank-query {other:?}; expected plan or question");
                std::process::exit(2);
            }
        };
        SearchFlags {
            planner,
            tab,
            budget: budget_from_args(args),
            // The reranker is on unless it is turned off.
            rerank: !arg_present(args, "--no-rerank"),
            rerank_query,
            plan_only: arg_present(args, "--plan-only"),
            trace: arg_present(args, "--trace"),
            answer: arg_present(args, "--answer"),
            lang,
            count: arg_usize(args, "--count").unwrap_or(10).clamp(1, 50),
        }
    }
}

/// The flags of the search job that take a value. The query is the first argument that is not a
/// flag and not a flag's value.
const VALUE_FLAGS: &[&str] = &[
    "--count",
    "--backend",
    "--profile",
    "--engines",
    "--corpus",
    "--planner",
    "--tab",
    "--budget",
    "--lang",
    "--rerank-query",
    "--pages",
    "--passages",
    "--model",
    "--policy",
    "--email",
    "--flaresolverr",
    "--proxy-datacentre",
    "--proxy-residential",
    "--proxy-tor",
];

/// The query of the job: the first positional argument.
pub(crate) fn query_from_args(args: &[String]) -> Option<String> {
    let mut skip_value = false;
    let mut positional_only = false;
    for a in args.iter().skip(2) {
        if skip_value {
            skip_value = false;
            continue;
        }
        if positional_only {
            return Some(a.clone());
        }
        if a == "--" {
            positional_only = true;
            continue;
        }
        if VALUE_FLAGS.contains(&a.as_str()) {
            skip_value = true;
            continue;
        }
        if a.starts_with("--") {
            continue;
        }
        return Some(a.clone());
    }
    None
}

/// One search job: the query and the flags that shape it.
pub(crate) struct SearchJob {
    /// The query, as it was asked.
    pub(crate) query: String,
    /// The flags.
    pub(crate) flags: SearchFlags,
    /// The engines the job may ask.
    pub(crate) engines: Vec<String>,
    /// The backend chain of the legacy path.
    pub(crate) backend: String,
    /// Whether the legacy path asks every engine at once.
    pub(crate) consensus: bool,
    /// Whether the transport errors stay quiet.
    pub(crate) quiet: bool,
}

impl SearchJob {
    /// The job the arguments name.
    pub(crate) fn from_args(args: &[String]) -> Self {
        let query = query_from_args(args).unwrap_or_else(|| {
            eprintln!("{SEARCH_USAGE}");
            std::process::exit(2);
        });
        let flags = SearchFlags::from_args(args);
        // The tab decides which engines the job may ask; `--engines` narrows them further and
        // `--profile` is the profile of a job with no tab.
        let engines = match flags.tab {
            Some(tab) => {
                let tab_engines = engines_of_tab(tab);
                match arg_val(args, "--engines") {
                    Some(list) => {
                        let wanted: Vec<String> = list
                            .split(',')
                            .map(|e| e.trim().to_ascii_lowercase())
                            .filter(|e| !e.is_empty())
                            .collect();
                        tab_engines.into_iter().filter(|e| wanted.contains(e)).collect::<Vec<String>>()
                    }
                    None => tab_engines,
                }
            }
            None => engines_from_args(args),
        };
        SearchJob {
            query,
            flags,
            engines,
            backend: arg_val(args, "--backend").unwrap_or_else(|| "auto".into()),
            consensus: arg_present(args, "--consensus"),
            quiet: arg_present(args, "--quiet"),
        }
    }
}

// --- The planned path: plan, compile, run, rerank, fuse.

/// Runs the compiled expressions against the engines of the job.
///
/// One rung of the ladder costs one request, and the requests are spread over the engines in
/// turn, so the budget is a cap on requests and not on rungs of one engine.
struct EngineExecutor<'a> {
    fetcher: &'a dyn Fetcher,
    engines: Vec<String>,
    question: String,
    count: usize,
    budget: usize,
    spent: std::sync::atomic::AtomicUsize,
}

impl EngineExecutor<'_> {
    /// The engine this rung goes to.
    fn engine_for(&self, search: u8) -> Option<&str> {
        if self.engines.is_empty() {
            return None;
        }
        let index = usize::from(search) % self.engines.len();
        self.engines.get(index).map(String::as_str)
    }
}

impl webfold::search::plan::Executor for EngineExecutor<'_> {
    async fn run(
        &self,
        q: &webfold::search::plan::types::CompiledQuery,
    ) -> Result<Vec<webfold::search::plan::types::Candidate>, String> {
        use std::sync::atomic::Ordering;
        use webfold::search::plan::types::Candidate;
        // The budget is a cap on requests: a rung that would spend one more is refused, and the
        // refusal is recorded as a failed search rather than as a silent stop.
        let spent = self.spent.fetch_add(1, Ordering::SeqCst);
        if spent >= self.budget {
            return Err("the request budget is spent".to_owned());
        }
        let engine = self
            .engine_for(q.search)
            .ok_or_else(|| "the job names no engine".to_owned())?
            .to_owned();
        let attempt = self.fetcher.fetch(&engine, &q.text, self.count);
        // The verdict screen: an engine that answers with a page about something else is
        // soft-blocked, and a soft block is not a result. The screen is the one the consensus
        // path uses, so the two paths agree on what an answer is worth.
        if attempt_verdict(&self.question, &attempt) != webfold::search::consensus::Verdict::Healthy {
            return Err(format!("{engine} answered with something else"));
        }
        let Some(response) = attempt.resp else {
            return Err(match attempt.error {
                Some(error) => format!("{error}"),
                None => format!("{engine} did not answer"),
            });
        };
        Ok(response
            .results
            .iter()
            .filter(|row| !row.ad)
            .map(|row| Candidate {
                id: format!("{engine}-{}", row.rank),
                url: row.url.clone(),
                title: row.title.clone(),
                text: row.snippet.clone(),
                backend: engine.clone(),
                search: q.search,
                rank: row.rank.saturating_sub(1),
            })
            .collect())
    }
}

/// The plan of the job, and the expressions it compiles to. No request is made.
fn plan_only_output(job: &SearchJob) -> Result<serde_json::Value, String> {
    let plan = plan_of(&job.query, job.flags.planner, job.flags.budget, job.flags.lang)?;
    let compiler = compiler_for(&job.engines);
    let mut compiled = Vec::new();
    for search in &plan.searches {
        let value = match compiler.compile(&plan, search) {
            Ok(query) => serde_json::to_value(&query).unwrap_or(serde_json::Value::Null),
            Err(error) => serde_json::json!({
                "backend": compiler.backend(), "search": search.id, "error": format!("{error}"),
            }),
        };
        compiled.push(value);
    }
    let mut plan_value = serde_json::to_value(&plan).map_err(|e| format!("{e}"))?;
    if !job.flags.trace {
        if let Some(object) = plan_value.as_object_mut() {
            object.remove("trace");
        }
    }
    Ok(serde_json::json!({
        "plan": plan_value,
        "compiled": compiled,
    }))
}

/// The run of the job: the plan, the compiled expressions, the reports and the ranking.
fn run_planned(job: &SearchJob, fetcher: &dyn Fetcher) -> Result<PipelineOutput, String> {
    let mut request = PlanRequest::new(&job.query);
    request.budget = job.flags.budget;
    request.lang_hint = job.flags.lang;
    request.max_results = u16::try_from(job.flags.count).unwrap_or(u16::MAX);
    let planner = planner_for(job.flags.planner);
    let compiler = compiler_for(&job.engines);
    let executor = EngineExecutor {
        fetcher,
        engines: job.engines.clone(),
        question: job.query.clone(),
        count: job.flags.count,
        budget: usize::from(job.flags.budget),
        spent: std::sync::atomic::AtomicUsize::new(0),
    };
    let config = PipelineConfig {
        rerank: job.flags.rerank,
        rerank_query: job.flags.rerank_query,
        early_stop: true,
        top_k: job.flags.count,
        target: job.flags.count,
    };
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|e| format!("tokio runtime: {e}"))?;
    runtime
        .block_on(webfold::search::pipeline::run(
            planner.as_ref(),
            compiler.as_ref(),
            &executor,
            &request,
            &config,
        ))
        .map_err(|e| format!("{e}"))
}

/// The ranking of a planned run, in the shape the legacy path prints.
fn response_of(output: &PipelineOutput, count: usize) -> SerpResponse {
    let mut results: Vec<SerpRow> = Vec::new();
    for (index, (candidate, _score)) in output.results.iter().enumerate() {
        if results.len() >= count {
            break;
        }
        results.push(SerpRow {
            rank: results.len() + 1,
            absolute_rank: index + 1,
            url: candidate.url.clone(),
            title: candidate.title.clone(),
            snippet: candidate.text.clone(),
            ad: false,
        });
    }
    let engine = output
        .results
        .first()
        .map(|(candidate, _)| candidate.backend.clone())
        .or_else(|| output.reports.first().map(|r| r.compiled.backend.to_string()))
        .unwrap_or_else(|| "web".to_owned());
    let error = if results.is_empty() {
        output
            .reports
            .iter()
            .find_map(|report| report.error.clone())
            .or_else(|| Some("no search engine returned a response".to_owned()))
    } else {
        None
    };
    SerpResponse {
        engine,
        classification: if results.is_empty() { "empty".into() } else { "results".into() },
        error,
        results,
    }
}

/// The trace of a run: the planner's decisions, and what was compiled and executed after them.
fn full_trace(output: &PipelineOutput) -> Vec<TraceStep> {
    let mut trace = output.plan.trace.clone();
    for report in &output.reports {
        trace.push(TraceStep::Compiled {
            search: report.search,
            backend: report.compiled.backend.to_string(),
            text: report.compiled.text.clone(),
        });
        trace.push(TraceStep::Executed {
            search: report.search,
            ms: report.ms,
            n: report.candidates,
            error: report.error.clone(),
        });
    }
    trace
}

// --- The answer: the pages, the passages and the citations.

/// The answer to the query, read from the pages the search found.
fn answer_payload(query: &str, rows: &[SerpRow], args: &[String]) -> serde_json::Value {
    let pages = arg_usize(args, "--pages").unwrap_or(5).clamp(1, 20);
    let want = arg_usize(args, "--passages").unwrap_or(6).clamp(1, 20);
    let sources = read_sources(rows, pages, args);
    answer_from_sources(query, &sources, want, args)
}

/// The pages of the ranking, read through the policy router.
fn read_sources(rows: &[SerpRow], pages: usize, args: &[String]) -> Vec<webfold::search::answer::Source> {
    let top: Vec<&SerpRow> = rows.iter().take(pages).collect();
    let router = match crate::cli_route::build_router(args, 16) {
        Ok(router) => router,
        Err(error) => {
            eprintln!("{error}");
            std::process::exit(2);
        }
    };
    let urls: Vec<String> = top.iter().map(|row| row.url.clone()).collect();
    let (set, _records) = webfold::search::route::build_urlset(&urls);
    let runtime = tokio::runtime::Runtime::new().unwrap_or_else(|error| {
        eprintln!("tokio runtime: {error}");
        std::process::exit(2);
    });
    let records = runtime.block_on(router.run(&set));
    top.iter()
        .filter_map(|row| {
            let canonical = webfold::search::urlset::canonicalize(&row.url)?;
            let record = records
                .iter()
                .find(|r| r.entry.canonical == canonical && r.outcome.is_usable())?;
            Some(webfold::search::answer::Source {
                url: row.url.clone(),
                title: row.title.clone(),
                markdown: record.text.clone()?,
                agree: 1,
            })
        })
        .collect()
}

/// The answer, from the sources that were read.
fn answer_from_sources(
    query: &str,
    sources: &[webfold::search::answer::Source],
    want: usize,
    args: &[String],
) -> serde_json::Value {
    let passages = webfold::search::answer::rank(query, sources, want, 90);
    let quick = webfold::search::answer::quick_answer(query, &passages);
    let mut out = serde_json::json!({
        "sources": sources.iter().enumerate().map(|(i, s)| serde_json::json!({
            "n": i, "url": s.url, "title": s.title, "agree": s.agree,
            "bytes_markdown": s.markdown.len(),
        })).collect::<Vec<_>>(),
        "passages": passages.iter().enumerate().map(|(i, p)| serde_json::json!({
            "n": i + 1, "source": p.source, "url": sources[p.source].url,
            "section": p.heading_path, "byte_range": p.byte_range,
            "score": p.score, "text": p.text,
        })).collect::<Vec<_>>(),
        "quick_answer": quick.as_ref().map(|(text, from)| serde_json::json!({
            "text": text, "source": sources[*from].url,
        })),
    });
    if arg_present(args, "--llm") && !passages.is_empty() {
        let mut opts = webfold::llm::ChatOptions {
            max_tokens: 700,
            ..Default::default()
        };
        if let Some(model) = arg_val(args, "--model") {
            opts.model = model;
        }
        let prompt = webfold::search::answer::citation_prompt(query, &passages, sources);
        match webfold::llm::chat_completion(&prompt, &opts) {
            Ok(answer) => {
                out["llm_answer"] = serde_json::json!(answer);
                out["citation_checks"] =
                    serde_json::to_value(webfold::search::answer::check_citations(&answer, &passages))
                        .unwrap_or(serde_json::Value::Null);
            }
            Err(error) => out["llm_error"] = serde_json::json!(error),
        }
    }
    out
}

// --- The dispatch.

/// `webfold search <query>`: one job, flags not subcommands.
pub(crate) fn search_cmd(args: &[String]) {
    let output = search_output(args, None);
    println!("{output}");
    // An engine that blocked us is a failure, not an empty answer: the JSON above carries the
    // reason, stderr repeats it, and the exit status says it did not work. A genuinely empty
    // result set (`empty`) is still a successful search.
    if let Ok(value) = serde_json::from_str::<serde_json::Value>(&output) {
        let class = value.get("classification").and_then(serde_json::Value::as_str);
        if matches!(class, Some("captcha" | "blocked" | "decoy")) {
            let why = value
                .get("error")
                .and_then(serde_json::Value::as_str)
                .unwrap_or("the search engines blocked this client");
            eprintln!("search: {why}");
            std::process::exit(1);
        }
    }
}

/// The JSON the search job prints.
///
/// `fetcher` is `None` for the CLI's own run — the real fetcher is built then — and `Some` in a
/// test, where the fake counts the requests. The `--plan-only` path never reaches the fetcher at
/// all: the fetcher does not exist yet when the plan is printed.
pub(crate) fn search_output(args: &[String], fetcher: Option<&dyn Fetcher>) -> String {
    let job = SearchJob::from_args(args);
    // The plan and nothing else: no fetcher is built, so no request can be made.
    if job.flags.plan_only {
        return match plan_only_output(&job) {
            Ok(value) => serde_json::to_string_pretty(&value).unwrap_or_else(|_| "{}".to_owned()),
            Err(error) => {
                eprintln!("planning failed: {error}");
                std::process::exit(1);
            }
        };
    }
    let owned;
    let fetcher: &dyn Fetcher = match fetcher {
        Some(fetcher) => fetcher,
        None => {
            owned = SerpFetcher;
            &owned
        }
    };
    if wants_plan(args) {
        return planned_output(&job, fetcher, args);
    }
    if job.consensus {
        let (attempts, hits) = run_consensus_with(&job.query, &job.engines, job.flags.count, fetcher);
        return serde_json::json!({ "query": job.query, "engines": engine_report(&job.query, &attempts), "hits": hits })
            .to_string();
    }
    legacy_output(&job, fetcher)
}

/// The planned path: the ranking, in the shape the legacy path prints.
fn planned_output(job: &SearchJob, fetcher: &dyn Fetcher, args: &[String]) -> String {
    let output = match run_planned(job, fetcher) {
        Ok(output) => output,
        Err(error) => {
            eprintln!("planning failed: {error}");
            std::process::exit(1);
        }
    };
    let response = response_of(&output, job.flags.count);
    let mut extras: Vec<(String, serde_json::Value)> = Vec::new();
    if job.flags.trace {
        extras.push((
            "trace".to_owned(),
            serde_json::to_value(full_trace(&output)).unwrap_or(serde_json::Value::Null),
        ));
        extras.push((
            "plan".to_owned(),
            serde_json::to_value(&output.plan).unwrap_or(serde_json::Value::Null),
        ));
    }
    if job.flags.answer {
        extras.push((
            "answer".to_owned(),
            answer_payload(&job.query, &response.results, args),
        ));
    }
    render(&response, &extras)
}

/// The legacy path: one backend, or the chain of them.
///
/// The chain is unchanged: `--backend auto` tries duckduckgo, then bing, then ecosia, and the
/// first engine that answers with results wins. A captcha or an empty page falls through to the
/// next engine.
fn legacy_output(job: &SearchJob, fetcher: &dyn Fetcher) -> String {
    let backends: Vec<&str> = match job.backend.as_str() {
        "auto" => vec!["duckduckgo", "bing", "ecosia"],
        "ddg" | "duckduckgo" => vec!["duckduckgo"],
        "bing" => vec!["bing"],
        "ecosia" => vec!["ecosia"],
        other => {
            eprintln!("unknown --backend {other:?}; expected one of auto, ddg, bing, ecosia");
            std::process::exit(2);
        }
    };
    let mut result: Option<SerpResponse> = None;
    let mut last_response: Option<SerpResponse> = None;
    // Why each engine that did not answer did not, for the error when none does.
    let mut tried: Vec<String> = Vec::new();
    for engine in &backends {
        let attempt = fetcher.fetch(engine, &job.query, job.flags.count);
        if let Some(error) = &attempt.error {
            match error {
                AttemptError::Unparsable(message) => {
                    eprintln!("search normalize error from {engine}: {message}");
                    std::process::exit(1);
                }
                AttemptError::Unreachable(message) => {
                    tried.push(format!("{engine}: unreachable ({message})"));
                    if !job.quiet {
                        eprintln!("search fetch error from {engine}: {message}");
                    }
                }
            }
        }
        let Some(mut response) = attempt.resp else {
            continue;
        };
        // A page of well-formed results that are not about the query is a block, not an answer:
        // engines that suspect automation serve unrelated pages. Reject it and move on.
        if response.classification == "results" && !mentions_query(&job.query, &response.results) {
            response.classification = "decoy".into();
            response.error = Some(
                "none of the leading results mention the query: the engine is serving unrelated pages to this client".into(),
            );
            response.results.clear();
        }
        if response.classification == "results" {
            result = Some(response);
            break;
        }
        // captcha | blocked | empty | decoy — try the next engine. The last response is reported
        // if no engine returned results, with every engine's reason.
        tried.push(match &response.error {
            Some(error) => format!("{engine}: {} ({error})", response.classification),
            None => format!("{engine}: {}", response.classification),
        });
        last_response = Some(response);
    }
    let mut result = match result {
        Some(result) => result,
        None => last_response.unwrap_or_else(|| SerpResponse {
            engine: job.backend.clone(),
            classification: "empty".into(),
            error: Some("no search engine returned a response".into()),
            results: Vec::new(),
        }),
    };
    if result.classification != "results" && !tried.is_empty() {
        result.error = Some(format!("no search engine returned usable results: {}", tried.join("; ")));
    }
    result.results.truncate(job.flags.count);
    render(&result, &[])
}

/// The JSON of one response: the legacy shape, plus whatever the flags asked for.
fn render(response: &SerpResponse, extras: &[(String, serde_json::Value)]) -> String {
    if extras.is_empty() {
        // The legacy path prints the response as it stands, so the two paths are the same bytes.
        return serde_json::to_string(response).expect("serialize search results");
    }
    let mut value = serde_json::to_value(response).expect("serialize search results");
    if let Some(object) = value.as_object_mut() {
        for (key, extra) in extras {
            object.insert(key.clone(), extra.clone());
        }
    }
    serde_json::to_string(&value).expect("serialize search results")
}

/// `webfold search-eval --queries <labelled.json>`: nDCG@10, MRR, recall@20 and hit@10 for the
/// consensus ranking and for each engine on its own, over a labelled query set. An engine that is
/// blocked for a query scores zero for it; `answered` says how often each engine returned rows.
pub(crate) fn search_eval_cmd(args: &[String]) {
    use webfold::search::eval::{mean, score_query, LabelledQuery, Metrics};
    let path = arg_val(args, "--queries").unwrap_or_else(|| {
        eprintln!("usage: webfold search-eval --queries <labelled.json> [--profile p | --engines a,b] [--limit n] [--delay-ms ms] [--kind k]");
        std::process::exit(2)
    });
    let mut queries: Vec<LabelledQuery> =
        serde_json::from_str(&std::fs::read_to_string(&path).unwrap_or_else(|e| {
            eprintln!("cannot read {path:?}: {e}");
            std::process::exit(1)
        }))
        .unwrap_or_else(|e| {
            eprintln!("{path}: {e}");
            std::process::exit(1)
        });
    if let Some(k) = arg_val(args, "--kind") {
        queries.retain(|q| q.kind == k);
    }
    if let Some(n) = arg_usize(args, "--limit") {
        queries.truncate(n);
    }
    let engines = engines_from_args(args);
    let delay =
        std::time::Duration::from_millis(arg_usize(args, "--delay-ms").unwrap_or(1500) as u64);
    let mut per: std::collections::BTreeMap<String, Vec<Metrics>> =
        std::collections::BTreeMap::new();
    let mut answered: std::collections::BTreeMap<String, usize> =
        std::collections::BTreeMap::new();
    let mut by_kind: std::collections::BTreeMap<String, Vec<Metrics>> =
        std::collections::BTreeMap::new();
    for (i, q) in queries.iter().enumerate() {
        if i > 0 {
            std::thread::sleep(delay);
        }
        let (attempts, hits) = run_consensus(&q.query, &engines, 20);
        let consensus: Vec<String> = hits.iter().map(|h| h.url.clone()).collect();
        let m = score_query(&consensus, &q.relevant);
        per.entry("consensus".into()).or_default().push(m);
        by_kind.entry(q.kind.clone()).or_default().push(m);
        for a in &attempts {
            let rows: Vec<String> = a
                .resp
                .as_ref()
                .filter(|_| {
                    attempt_verdict(&q.query, a) == webfold::search::consensus::Verdict::Healthy
                })
                .map(|r| {
                    r.results
                        .iter()
                        .filter(|x| !x.ad)
                        .map(|x| x.url.clone())
                        .collect()
                })
                .unwrap_or_default();
            if !rows.is_empty() {
                *answered.entry(a.engine.clone()).or_default() += 1;
            }
            per.entry(a.engine.clone())
                .or_default()
                .push(score_query(&rows, &q.relevant));
        }
        eprintln!(
            "[{}/{}] {} -> consensus nDCG@10 {:.2}",
            i + 1,
            queries.len(),
            q.query,
            m.ndcg10
        );
    }
    let fmt = |m: Metrics| serde_json::json!({ "ndcg10": (m.ndcg10 * 1000.0).round() / 1000.0, "mrr": (m.mrr * 1000.0).round() / 1000.0, "recall20": (m.recall20 * 1000.0).round() / 1000.0, "hit10": (m.hit10 * 1000.0).round() / 1000.0 });
    let systems: serde_json::Map<String, serde_json::Value> = per
        .iter()
        .map(|(name, ms)| {
            let mut v = fmt(mean(ms));
            v["answered"] = serde_json::json!(if name == "consensus" {
                queries.len()
            } else {
                *answered.get(name).unwrap_or(&0)
            });
            (name.clone(), v)
        })
        .collect();
    let kinds: serde_json::Map<String, serde_json::Value> = by_kind
        .iter()
        .map(|(k, ms)| (k.clone(), fmt(mean(ms))))
        .collect();
    println!(
        "{}",
        serde_json::json!({ "queries": queries.len(), "engines": engines, "systems": systems, "consensus_by_kind": kinds })
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{Arc, Mutex};

    /// A fetcher that counts the requests and answers from a table.
    ///
    /// It is the control for "the plan-only path makes no request": the count is zero when the
    /// job stops after the plan.
    struct FakeFetcher {
        calls: Arc<Mutex<Vec<(String, String)>>>,
        answer: Box<dyn Fn(&str, &str) -> Vec<SerpRow> + Send + Sync>,
    }

    impl FakeFetcher {
        fn new(
            answer: impl Fn(&str, &str) -> Vec<SerpRow> + Send + Sync + 'static,
        ) -> (Self, Arc<Mutex<Vec<(String, String)>>>) {
            let calls = Arc::new(Mutex::new(Vec::new()));
            (Self { calls: calls.clone(), answer: Box::new(answer) }, calls)
        }
    }

    impl Fetcher for FakeFetcher {
        fn fetch(&self, engine: &str, query: &str, _count: usize) -> Attempt {
            self.calls
                .lock()
                .expect("the calls")
                .push((engine.to_owned(), query.to_owned()));
            Attempt {
                engine: engine.to_owned(),
                resp: Some(SerpResponse {
                    engine: engine.to_owned(),
                    classification: "results".to_owned(),
                    error: None,
                    results: (self.answer)(engine, query),
                }),
                bytes: Some(16),
                tries: 1,
                error: None,
            }
        }
    }

    /// One result row.
    fn row(rank: usize, url: &str, title: &str, snippet: &str) -> SerpRow {
        SerpRow {
            rank,
            absolute_rank: rank,
            url: url.to_owned(),
            title: title.to_owned(),
            snippet: snippet.to_owned(),
            ad: false,
        }
    }

    /// The arguments of a `webfold search` call.
    fn args(list: &[&str]) -> Vec<String> {
        let mut out = vec!["webfold".to_owned(), "search".to_owned()];
        out.extend(list.iter().map(|value| (*value).to_owned()));
        out
    }

    /// The compiled expressions of a plan-only output.
    fn compiled_texts(output: &str) -> Vec<String> {
        let value: serde_json::Value = serde_json::from_str(output).expect("the output is JSON");
        value["compiled"]
            .as_array()
            .expect("the compiled expressions")
            .iter()
            .map(|entry| entry["text"].as_str().unwrap_or_default().to_owned())
            .collect()
    }

    /// The keys of a JSON object, sorted.
    fn keys(value: &serde_json::Value) -> Vec<String> {
        let mut keys: Vec<String> = value.as_object().expect("a JSON object").keys().cloned().collect();
        keys.sort();
        keys
    }

    /// The number of requests the fake saw.
    fn requests(calls: &Arc<Mutex<Vec<(String, String)>>>) -> usize {
        calls.lock().expect("the calls").len()
    }

    /// The engines the fake was asked.
    fn asked(calls: &Arc<Mutex<Vec<(String, String)>>>) -> Vec<String> {
        calls
            .lock()
            .expect("the calls")
            .iter()
            .map(|(engine, _)| engine.clone())
            .collect()
    }

    #[test]
    fn a_decoy_page_falls_through_to_the_next_engine() {
        // duckduckgo and bing answer with well-formed pages that are not about the query.
        let (fetcher, calls) = FakeFetcher::new(|engine, _| {
            if engine == "ecosia" {
                vec![row(1, "https://tokio.rs/", "Tokio - an asynchronous Rust runtime", "async")]
            } else {
                vec![row(1, "https://spit.example/", "Spit roast hire Melbourne", "Packages")]
            }
        });
        let output = search_output(&args(&["tokio async runtime", "--count", "5"]), Some(&fetcher));
        let value: serde_json::Value = serde_json::from_str(&output).expect("the output is JSON");
        assert_eq!(value["classification"], "results", "{output}");
        assert_eq!(value["engine"], "ecosia", "{output}");
        assert_eq!(asked(&calls), ["duckduckgo", "bing", "ecosia"]);
    }

    #[test]
    fn when_every_engine_serves_decoys_none_is_returned_and_each_is_named() {
        let (fetcher, _calls) =
            FakeFetcher::new(|_, _| vec![row(1, "https://spit.example/", "Spit roast hire", "Melbourne")]);
        let output = search_output(&args(&["tokio async runtime"]), Some(&fetcher));
        let value: serde_json::Value = serde_json::from_str(&output).expect("the output is JSON");
        assert_eq!(value["classification"], "decoy", "{output}");
        assert_eq!(value["results"].as_array().map(Vec::len), Some(0), "decoys must not be passed on: {output}");
        let error = value["error"].as_str().expect("the reason");
        for engine in ["duckduckgo", "bing", "ecosia"] {
            assert!(error.contains(engine), "{engine} missing from {error}");
        }
    }

    #[test]
    fn a_relevant_result_set_is_untouched_by_the_decoy_check() {
        let (fetcher, calls) =
            FakeFetcher::new(|_, _| vec![row(1, "https://tokio.rs/", "Tokio runtime", "async I/O")]);
        let output = search_output(&args(&["tokio async runtime"]), Some(&fetcher));
        let value: serde_json::Value = serde_json::from_str(&output).expect("the output is JSON");
        assert_eq!(value["classification"], "results");
        assert_eq!(asked(&calls), ["duckduckgo"], "the first engine answered, so the chain stops");
    }

    #[test]
    fn the_plan_only_path_makes_no_request() {
        let (fetcher, calls) = FakeFetcher::new(|_, _| vec![row(1, "https://a.test", "A", "a")]);
        let output = search_output(&args(&["a question", "--plan-only", "--planner", "rake"]), Some(&fetcher));
        assert_eq!(requests(&calls), 0, "--plan-only made a request");
        let value: serde_json::Value = serde_json::from_str(&output).expect("the output is JSON");
        assert!(value.get("plan").is_some(), "the plan is missing");
        assert!(value.get("compiled").is_some(), "the expressions are missing");
    }

    #[test]
    fn two_planners_compile_different_expressions() {
        // The question is one whose two extractions differ: the stopword planner drops the
        // two-letter word, the phrase extractor keeps it.
        let question = "which ai model improves upon GRPO";
        let (fetcher, calls) = FakeFetcher::new(|_, _| Vec::new());
        let stopword = search_output(&args(&[question, "--plan-only", "--planner", "stopword"]), Some(&fetcher));
        let rake = search_output(&args(&[question, "--plan-only", "--planner", "rake"]), Some(&fetcher));
        assert_eq!(requests(&calls), 0);
        assert_ne!(
            compiled_texts(&stopword),
            compiled_texts(&rake),
            "the two planners compiled the same expression"
        );
    }

    #[test]
    fn the_verbatim_planner_compiles_the_question_as_it_was_written() {
        let question = "which paper improves upon GRPO";
        let (fetcher, calls) = FakeFetcher::new(|_, _| Vec::new());
        let output = search_output(&args(&[question, "--plan-only", "--planner", "none"]), Some(&fetcher));
        assert_eq!(requests(&calls), 0);
        assert_eq!(compiled_texts(&output), vec![question.to_owned()]);
    }

    #[test]
    fn an_answer_about_something_else_is_not_a_result() {
        // The verdict screen: six rows that never mention the question are a decoy page.
        let rows: Vec<SerpRow> = (0..6)
            .map(|i| row(i + 1, &format!("https://{i}.test"), "x", "nothing here"))
            .collect();
        let (fetcher, _) = FakeFetcher::new(move |_, _| rows.clone());
        let output = search_output(&args(&["alpha", "--planner", "rake"]), Some(&fetcher));
        let value: serde_json::Value = serde_json::from_str(&output).expect("the output is JSON");
        let rows = value["results"].as_array().expect("the rows");
        assert!(rows.is_empty(), "a decoy page was a result");
    }

    #[test]
    fn the_budget_caps_the_requests() {
        for (budget, expected) in [("1", 1), ("2", 2)] {
            let (fetcher, calls) =
                FakeFetcher::new(|_, _| vec![row(1, "https://a.test", "A", "alpha")]);
            let call = &args(&[
                "alpha",
                "--planner",
                "rake",
                "--engines",
                "duckduckgo,bing",
                "--budget",
                budget,
            ]);
            search_output(call, Some(&fetcher));
            assert_eq!(requests(&calls), expected, "the budget of {budget} was not honoured");
        }
    }

    #[test]
    fn the_tab_selects_the_engines() {
        let (fetcher, calls) = FakeFetcher::new(|_, _| vec![row(1, "https://a.test", "A", "alpha")]);
        let call = &args(&["alpha", "--planner", "rake", "--tab", "news", "--budget", "4"]);
        search_output(call, Some(&fetcher));
        let asked = asked(&calls);
        assert!(!asked.is_empty(), "the tab asked no engine");
        let news = engines_of_tab(EngineTab::News);
        for engine in &asked {
            assert!(news.contains(engine), "{engine} is not an engine of the news tab");
        }
    }

    #[test]
    fn the_trace_is_printed_only_when_it_is_asked_for() {
        let (fetcher, _) = FakeFetcher::new(|_, _| vec![row(1, "https://a.test", "A", "alpha")]);
        let with = search_output(&args(&["alpha", "--planner", "rake", "--trace"]), Some(&fetcher));
        let value: serde_json::Value = serde_json::from_str(&with).expect("the output is JSON");
        assert!(value.get("trace").is_some(), "the trace is missing");
        let without = search_output(&args(&["alpha", "--planner", "rake"]), Some(&fetcher));
        let value: serde_json::Value = serde_json::from_str(&without).expect("the output is JSON");
        assert!(value.get("trace").is_none(), "the trace was printed unasked");
        assert!(value.get("plan").is_none(), "the plan was printed unasked");
    }

    #[test]
    fn the_flag_path_and_the_legacy_path_print_the_same_shape() {
        let (fetcher, _) = FakeFetcher::new(|_, _| vec![row(1, "https://a.test", "A", "alpha")]);
        let legacy = search_output(&args(&["alpha"]), Some(&fetcher));
        let flagged = search_output(&args(&["alpha", "--planner", "rake"]), Some(&fetcher));
        let legacy: serde_json::Value = serde_json::from_str(&legacy).expect("the output is JSON");
        let flagged: serde_json::Value = serde_json::from_str(&flagged).expect("the output is JSON");
        assert_eq!(keys(&legacy), keys(&flagged), "the two paths print two dialects");
        let legacy_rows = legacy["results"].as_array().expect("the rows");
        let flagged_rows = flagged["results"].as_array().expect("the rows");
        assert!(!legacy_rows.is_empty(), "the fake answered nothing");
        assert!(!flagged_rows.is_empty(), "the fake answered nothing");
        assert_eq!(keys(&legacy_rows[0]), keys(&flagged_rows[0]));
    }

    #[test]
    fn the_reranker_changes_the_ranking_and_no_rerank_does_not() {
        // Two engines that disagree about the order: the fusion ties, and the rerank breaks the
        // tie towards the document that answers the question.
        let answer = |engine: &str, _query: &str| -> Vec<SerpRow> {
            if engine == "bing" {
                vec![
                    row(1, "https://alpha.test", "alpha", "alpha answers the question"),
                    row(2, "https://gamma.test", "gamma", "gamma says nothing"),
                ]
            } else {
                vec![
                    row(1, "https://gamma.test", "gamma", "gamma says nothing"),
                    row(2, "https://alpha.test", "alpha", "alpha answers the question"),
                ]
            }
        };
        let call = &args(&[
            "alpha",
            "--planner",
            "rake",
            "--engines",
            "duckduckgo,bing",
            "--budget",
            "2",
        ]);
        let (fetcher, _) = FakeFetcher::new(answer);
        let with = search_output(call, Some(&fetcher));
        let with: serde_json::Value = serde_json::from_str(&with).expect("the output is JSON");
        assert_eq!(
            with["results"][0]["url"], "https://alpha.test",
            "the reranker did not break the tie"
        );
        let mut off = call.clone();
        off.push("--no-rerank".to_owned());
        let (fetcher, _) = FakeFetcher::new(answer);
        let without = search_output(&off, Some(&fetcher));
        let without: serde_json::Value = serde_json::from_str(&without).expect("the output is JSON");
        assert_eq!(
            without["results"][0]["url"], "https://gamma.test",
            "--no-rerank still reranked"
        );
    }

    #[test]
    fn the_rerank_flags_are_read() {
        assert!(SearchFlags::from_args(&args(&["q"])).rerank, "the reranker is on by default");
        assert!(!SearchFlags::from_args(&args(&["q", "--no-rerank"])).rerank);
        assert!(SearchFlags::from_args(&args(&["q", "--rerank"])).rerank);
        let plan = SearchFlags::from_args(&args(&["q", "--rerank-query", "plan"]));
        assert_eq!(plan.rerank_query, RerankQuery::Plan);
        let question = SearchFlags::from_args(&args(&["q"]));
        assert_eq!(question.rerank_query, RerankQuery::Question);
    }

    #[test]
    fn the_query_is_the_first_positional_argument() {
        assert_eq!(
            query_from_args(&args(&["--count", "5", "a question"])).as_deref(),
            Some("a question")
        );
        assert_eq!(
            query_from_args(&args(&["a question", "--count", "5"])).as_deref(),
            Some("a question")
        );
        assert_eq!(query_from_args(&args(&["--count", "5"])), None);
    }

    #[test]
    fn the_old_entry_points_keep_their_engines() {
        // `webfold ask` and `webfold search-eval` read their engines through these helpers.
        assert_eq!(profile_engines("web"), Some("duckduckgo,bing,ecosia,wikipedia"));
        assert_eq!(
            engines_from_args(&args(&["q", "--profile", "academic"])),
            vec!["arxiv", "openalex", "crossref", "wikipedia"]
        );
        assert_eq!(
            engines_from_args(&args(&["q", "--engines", "bing, hn"])),
            vec!["bing", "hn"]
        );
    }
}
