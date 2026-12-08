//! Webfold's own meta search: ask several independent indexes at once and rank by agreement.
//!
//! This is the `webfold` crate's search (`search::api` for the engines with a stable JSON or Atom
//! answer, `serp` for the HTML result pages, `search::consensus` to fuse them), driven here over the
//! guarded `NativeFetcher` so every request passes the same destination check as a scrape. No tenant
//! supplies an engine or a key. An engine that is blocked, soft-blocked, rotted or unreachable does
//! not vote; `engines` in the answer says which engines did and why the others did not.
//!
//! What it guarantees, and why each of these is here:
//!
//! * **A per-engine deadline.** One engine gets [`ENGINE_DEADLINE_MS`] and no more. Before this
//!   the transport's own timeout (eight seconds) was the only bound, and one engine that hung set
//!   the latency of every search that asked it.
//! * **A global deadline.** The whole search ends at [`GLOBAL_DEADLINE_MS`], whatever the engines
//!   do, so the answer comes back in a bounded time.
//! * **A circuit breaker.** The registry's own state machine decides whether an engine is asked at
//!   all: an engine that refused twice in a row is out of the rotation until its cooldown expires,
//!   and the answer says so (`skipped`) rather than hiding it.
//! * **A selection policy.** The engines one search asks are the registry's eligible ones — one per
//!   index family, at most [`MAX_ENGINES`] of them — so enabling fifty general engines does not
//!   multiply the latency and the ban risk.
//!
//! What it deliberately does not do: it does not fetch (the transport is the caller's), it does not
//! hold a credential (the token is named by the engine and read from the environment by the
//! caller), and it does not rank (the ranking is the exact fusion in [`super::fusion`]).

use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, Mutex};

use crate::fetch::{FetchBackend, FetchOptions};
use crate::search::api;
use crate::search::consensus::{self, ConsensusHit, Verdict};
use crate::search::engine::{EngineParser, EngineRegistry, EngineSpec, EngineTab};
use crate::serp::SerpResponse;

/// Independent indexes (each its own consensus family): three with documented JSON or Atom answers
/// and no bot evasion, two HTML result pages.
pub const DEFAULT_ENGINES: &str = "wikipedia,hn,crossref,openalex,arxiv,duckduckgo,bing";

/// The deadline of the whole meta search, in milliseconds.
pub const GLOBAL_DEADLINE_MS: u64 = 3_000;

/// The deadline of one engine, in milliseconds.
pub const ENGINE_DEADLINE_MS: u64 = 2_500;

/// How many engines one search asks.
pub const MAX_ENGINES: usize = 8;

/// How the meta search runs.
#[derive(Debug, Clone, Copy)]
pub struct MetaPolicy {
    /// The deadline of the whole search, in milliseconds.
    pub deadline_ms: u64,
    /// The deadline of one engine, in milliseconds. An engine whose own timeout
    /// is shorter keeps it: the deadline is a cap, not a floor.
    pub engine_deadline_ms: u64,
    /// How many engines one search asks.
    pub max_engines: usize,
    /// The tab whose engines are eligible. `None` means the caller's list is the
    /// whole world; `Some(tab)` means the registry's engines of that tab.
    pub tab: Option<EngineTab>,
}

impl Default for MetaPolicy {
    fn default() -> Self {
        Self {
            deadline_ms: GLOBAL_DEADLINE_MS,
            engine_deadline_ms: ENGINE_DEADLINE_MS,
            max_engines: MAX_ENGINES,
            tab: None,
        }
    }
}

/// One engine the search will ask.
#[derive(Debug, Clone)]
pub struct EnginePlan {
    /// The engine's name.
    pub name: String,
    /// The index family it speaks for.
    pub family: String,
    /// How long it may take, in milliseconds.
    pub deadline_ms: u64,
    /// The registry's entry: the request template and the parser.
    pub spec: EngineSpec,
}

/// An engine the search did not ask, and why.
#[derive(Debug, Clone)]
pub struct Skipped {
    /// The engine's name.
    pub name: String,
    /// The index family it speaks for.
    pub family: String,
    /// Why it was not asked.
    pub reason: String,
}

/// What one engine told us.
#[derive(Debug, Clone, serde::Serialize)]
pub struct EngineReport {
    pub engine: String,
    pub family: String,
    pub verdict: String,
    pub rows: usize,
    /// Why the engine was not asked, when it was not asked.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
}

#[derive(Debug, Default)]
pub struct Meta {
    pub hits: Vec<ConsensusHit>,
    pub engines: Vec<EngineReport>,
}

struct Attempt {
    engine: String,
    resp: Option<SerpResponse>,
    bytes: Option<usize>,
    /// The engine did not answer within its deadline.
    timed_out: bool,
}

/// Engines from `WEBFOLD_SEARCH_ENGINES` (comma separated), else the default set; unknown names are
/// dropped, not guessed at.
pub fn configured_engines() -> Vec<String> {
    let raw =
        std::env::var("WEBFOLD_SEARCH_ENGINES").unwrap_or_else(|_| DEFAULT_ENGINES.to_string());
    raw.split(',')
        .map(|s| s.trim().to_ascii_lowercase())
        .filter(|e| api::is_api(e) || HTML_ENGINES.contains(&e.as_str()))
        .collect()
}

/// The HTML engines the service asks when the registry has no template for them.
const HTML_ENGINES: &[&str] = &["duckduckgo", "bing"];

/// The meta search: the engines it may ask, their state, and the policy it runs under.
///
/// The state lives here, not in the call, because the breaker's whole point is
/// that it survives from one search to the next: an engine that timed out once
/// is not asked again while it is in its cooldown.
pub struct MetaSearch {
    registry: Mutex<EngineRegistry>,
    policy: MetaPolicy,
    weights: BTreeMap<String, f64>,
}

impl MetaSearch {
    /// A meta search over the default registry.
    #[must_use]
    pub fn new(policy: MetaPolicy, weights: &BTreeMap<String, f64>) -> Self {
        Self::with_registry(
            policy,
            weights,
            crate::search::engine::registry::default_registry(),
        )
    }

    /// A meta search over a given registry.
    #[must_use]
    pub fn with_registry(
        policy: MetaPolicy,
        weights: &BTreeMap<String, f64>,
        registry: EngineRegistry,
    ) -> Self {
        Self {
            registry: Mutex::new(registry),
            policy,
            weights: weights.clone(),
        }
    }

    /// The policy this search runs under.
    #[must_use]
    pub fn policy(&self) -> MetaPolicy {
        self.policy
    }

    /// The engines one search asks, and the ones it does not.
    ///
    /// The eligible engines are the registry's: enabled, on the tab (when the
    /// policy names one), named by the caller (when the caller named any), and
    /// bound to a parser this service can read an answer with. Of those, one per
    /// index family — two engines of one index are one opinion — at most
    /// `max_engines` of them, and none that is in the registry's cooldown.
    #[must_use]
    pub fn select(&self, requested: &[String], now_ms: u64) -> (Vec<EnginePlan>, Vec<Skipped>) {
        let registry = self
            .registry
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let mut eligible: Vec<&EngineSpec> = if requested.is_empty() {
            match self.policy.tab {
                Some(tab) => registry.enabled_for_tab(tab),
                None => Vec::new(),
            }
        } else {
            requested
                .iter()
                .filter_map(|name| registry.resolve(name))
                .collect()
        };
        eligible.retain(|spec| registry.effective(spec).0);
        eligible.retain(|spec| self.policy.tab.is_none_or(|tab| spec.tab == tab));
        eligible.retain(|spec| spec.parser.is_some());
        // The heavier a family is, the earlier its engine is asked. The order the
        // caller gave is the tie-break, so an explicit list is an explicit order.
        // The family weight is the operator's; the engine's own weight is the
        // registry's.
        eligible.sort_by(|a, b| {
            let weight_of = |spec: &EngineSpec| {
                let family = self.weights.get(spec.family()).copied().unwrap_or(1.0);
                let (_, engine_weight, _, _) = registry.effective(spec);
                family * engine_weight
            };
            weight_of(b).total_cmp(&weight_of(a))
        });

        let named: BTreeSet<String> = requested
            .iter()
            .map(|name| name.to_ascii_lowercase())
            .collect();
        let mut families: BTreeSet<String> = BTreeSet::new();
        let mut plans: Vec<EnginePlan> = Vec::new();
        let mut skipped: Vec<Skipped> = Vec::new();
        for spec in eligible {
            let family = spec.family().to_string();
            let report = |reason: &str| Skipped {
                name: spec.name.to_string(),
                family: family.clone(),
                reason: reason.to_string(),
            };
            // An engine in its cooldown is not asked, and its family slot goes to
            // another engine of that family: the cooldown is the registry's, per
            // engine.
            if registry.is_cooling_down(spec.name, now_ms) {
                if named.contains(spec.name) {
                    skipped.push(report("the engine is in its cooldown"));
                }
                continue;
            }
            // One engine per family: the second engine of one index is not a
            // second opinion.
            if !families.insert(family.clone()) {
                if named.contains(spec.name) {
                    skipped.push(report("another engine of its family was selected"));
                }
                continue;
            }
            if plans.len() >= self.policy.max_engines {
                if named.contains(spec.name) {
                    skipped.push(report("over the engine budget"));
                }
                continue;
            }
            let (_, _, timeout_ms, _) = registry.effective(spec);
            plans.push(EnginePlan {
                name: spec.name.to_string(),
                family,
                deadline_ms: u64::from(timeout_ms).min(self.policy.engine_deadline_ms),
                spec: spec.clone(),
            });
        }
        (plans, skipped)
    }

    /// Query every eligible engine concurrently; only the engines whose verdict
    /// is healthy vote.
    pub async fn search<F: FetchBackend + 'static>(
        &self,
        fetcher: Arc<F>,
        query: &str,
        requested: &[String],
        count: usize,
    ) -> Meta {
        self.search_at(fetcher, query, requested, count, now_ms())
            .await
    }

    /// The same search, with the clock the caller supplies. The breaker's
    /// cooldown is measured against this clock.
    pub async fn search_at<F: FetchBackend + 'static>(
        &self,
        fetcher: Arc<F>,
        query: &str,
        requested: &[String],
        count: usize,
        now_ms: u64,
    ) -> Meta {
        let (plans, skipped) = self.select(requested, now_ms);
        let encoded = encode_query(query);
        let mut tasks = tokio::task::JoinSet::new();
        for plan in &plans {
            let (fetcher, plan, encoded, query) = (
                fetcher.clone(),
                plan.clone(),
                encoded.clone(),
                query.to_string(),
            );
            tasks.spawn(async move { attempt(&*fetcher, &plan, &encoded, &query, count).await });
        }
        // The global deadline: whatever the engines do, the search ends here.
        let deadline =
            tokio::time::Instant::now() + std::time::Duration::from_millis(self.policy.deadline_ms);
        let mut attempts: Vec<Attempt> = Vec::new();
        loop {
            let remaining = deadline.saturating_duration_since(tokio::time::Instant::now());
            match tokio::time::timeout(remaining, tasks.join_next()).await {
                Ok(Some(Ok(attempt))) => attempts.push(attempt),
                // A task that panicked is not an answer; the others still are.
                Ok(Some(Err(_))) => continue,
                Ok(None) => break,
                Err(_) => {
                    tasks.abort_all();
                    break;
                }
            }
        }

        let mut reports: Vec<EngineReport> = Vec::new();
        let mut voters: Vec<SerpResponse> = Vec::new();
        for skip in &skipped {
            reports.push(EngineReport {
                engine: skip.name.clone(),
                family: skip.family.clone(),
                verdict: "skipped".into(),
                rows: 0,
                reason: Some(skip.reason.clone()),
            });
        }
        for attempt in &attempts {
            let verdict = verdict_of(query, attempt);
            // The breaker: a refusal is remembered and an answer clears it.
            self.record(&attempt.engine, verdict, now_ms);
            reports.push(EngineReport {
                engine: attempt.engine.clone(),
                family: consensus::family(&attempt.engine),
                verdict: format!("{verdict:?}").to_ascii_lowercase(),
                rows: attempt.resp.as_ref().map_or(0, |r| r.results.len()),
                reason: None,
            });
            if verdict == Verdict::Healthy {
                if let Some(resp) = attempt.resp.clone() {
                    voters.push(resp);
                }
            }
        }
        reports.sort_by(|a, b| a.engine.cmp(&b.engine));

        let mut hits = consensus::consensus(&voters);
        hits.truncate(count);
        Meta {
            hits,
            engines: reports,
        }
    }

    /// Record what one engine did: a refusal is remembered, an answer clears it.
    fn record(&self, engine: &str, verdict: Verdict, now_ms: u64) {
        let mut registry = self
            .registry
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if verdict.is_failure() {
            registry.record_refusal(engine, now_ms);
        } else {
            registry.record_success(engine);
        }
    }
}

/// The milliseconds since the epoch, the clock the cooldown is measured against.
fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64
}

/// The request URL of one engine: the API layer's builder for the engines that
/// answer with a document (it carries the count and the polite-pool contact),
/// the registry's own template for the rest.
fn request_url(spec: &EngineSpec, encoded: &str, query: &str, count: usize) -> Option<String> {
    match spec.parser {
        Some(EngineParser::Api) => api::api_url(spec.name, encoded, count),
        _ => Some(spec.request_url(query)),
    }
}

/// One engine's attempt at a query, inside its own deadline.
async fn attempt<F: FetchBackend>(
    fetcher: &F,
    plan: &EnginePlan,
    encoded: &str,
    query: &str,
    count: usize,
) -> Attempt {
    let miss = || Attempt {
        engine: plan.name.clone(),
        resp: None,
        bytes: None,
        timed_out: false,
    };
    let Some(url) = request_url(&plan.spec, encoded, query, count) else {
        return miss();
    };
    let options = FetchOptions {
        timeout_ms: plan.deadline_ms,
        ..FetchOptions::default()
    };
    // The deadline is the caller's, not the transport's: a backend that ignores
    // its options still cannot hold the search past the deadline.
    let fetched = tokio::time::timeout(
        std::time::Duration::from_millis(plan.deadline_ms),
        fetcher.fetch(&url, &options),
    )
    .await;
    match fetched {
        Err(_elapsed) => Attempt {
            engine: plan.name.clone(),
            resp: None,
            bytes: None,
            timed_out: true,
        },
        Ok(Err(_)) => miss(),
        Ok(Ok(response)) => {
            let body = String::from_utf8_lossy(&response.body).into_owned();
            let resp = match plan.spec.parser {
                Some(EngineParser::Api) => api::normalize_api(&plan.name, response.status, &body),
                _ => plan
                    .spec
                    .parse(response.status, &body, &url)
                    .unwrap_or_else(|e| SerpResponse {
                        engine: plan.name.to_ascii_lowercase(),
                        classification: "empty".into(),
                        error: Some(e),
                        results: Vec::new(),
                    }),
            };
            Attempt {
                engine: plan.name.clone(),
                resp: Some(resp),
                bytes: Some(body.len()),
                timed_out: false,
            }
        }
    }
}

/// API engines answer in JSON and do not soft-block, so only HTML engines get the relevance screen.
fn verdict_of(query: &str, attempt: &Attempt) -> Verdict {
    if attempt.timed_out {
        return Verdict::Timeout;
    }
    let query = (!api::is_api(&attempt.engine)).then_some(query);
    consensus::verdict(attempt.resp.as_ref(), attempt.bytes, query)
}

/// Percent-encode a query for a URL query string.
fn encode_query(query: &str) -> String {
    query
        .bytes()
        .map(|b| {
            if b.is_ascii_alphanumeric() || b"-._~".contains(&b) {
                (b as char).to_string()
            } else {
                format!("%{b:02X}")
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fetch::FetchResponse;
    use crate::search::engine::{Capabilities, UrlTemplate};
    use crate::serp::SerpKind;
    use std::pin::Pin;

    /// A fetcher that answers each URL from a fixed table, so the test asserts on what was asked.
    struct Table(
        Vec<(&'static str, u16, &'static str)>,
        std::sync::Mutex<Vec<String>>,
    );

    impl FetchBackend for Table {
        fn fetch<'a>(
            &'a self,
            url: &'a str,
            _o: &'a FetchOptions,
        ) -> Pin<Box<dyn std::future::Future<Output = Result<FetchResponse, String>> + Send + 'a>>
        {
            self.1.lock().unwrap().push(url.to_string());
            let hit = self.0.iter().find(|(p, _, _)| url.contains(p)).copied();
            Box::pin(async move {
                match hit {
                    Some((_, status, body)) => Ok(FetchResponse {
                        status,
                        headers: vec![],
                        body: body.as_bytes().to_vec(),
                    }),
                    None => Err("no route".to_string()),
                }
            })
        }
    }

    /// A fetcher that never answers. The deadline is what ends it.
    struct Hangs(std::sync::atomic::AtomicUsize);

    impl Hangs {
        fn calls(&self) -> usize {
            self.0.load(std::sync::atomic::Ordering::SeqCst)
        }
    }

    impl Default for Hangs {
        fn default() -> Self {
            Self(std::sync::atomic::AtomicUsize::new(0))
        }
    }

    impl FetchBackend for Hangs {
        fn fetch<'a>(
            &'a self,
            _url: &'a str,
            _o: &'a FetchOptions,
        ) -> Pin<Box<dyn std::future::Future<Output = Result<FetchResponse, String>> + Send + 'a>>
        {
            self.0.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            Box::pin(async { std::future::pending().await })
        }
    }

    const FAM_BING: &[&str] = &["bing"];
    const FAM_GOOGLE: &[&str] = &["google"];
    const FAM_OTHER: &[&str] = &["other"];

    /// A registry with the given engines, each with a parser, so the service can
    /// ask them.
    fn registry_of(engines: &[(&'static str, &'static [&'static str])]) -> EngineRegistry {
        EngineRegistry::new(
            engines
                .iter()
                .map(|(name, families)| {
                    EngineSpec::serp(
                        name,
                        EngineTab::General,
                        families,
                        UrlTemplate::new("https://example.test/?q="),
                        Capabilities::default(),
                    )
                    .with_parser(EngineParser::Serp(SerpKind::Bing))
                })
                .collect(),
        )
    }

    /// The global deadline the synthetic test runs under.
    const TEST_GLOBAL_DEADLINE_MS: u64 = 800;
    /// The per-engine deadline the synthetic test runs under.
    const TEST_ENGINE_DEADLINE_MS: u64 = 150;
    /// The slack the test allows on top of a deadline.
    const DEADLINE_MARGIN_MS: u64 = 250;

    const WIKI: &str = r#"{"query":{"search":[{"title":"Rust (programming language)","snippet":"Rust is a language","pageid":1},{"title":"Rust","snippet":"iron oxide","pageid":2}]}}"#;

    /// The query set the latency measurement runs over. The same set is used
    /// before and after the change, on the same host, so the two runs are
    /// comparable.
    const LATENCY_QUERIES: &[&str] = &[
        "rust ownership model",
        "webfold search engine",
        "how to parse html in rust",
        "tokio runtime documentation",
        "arxiv attention transformer",
        "crossref open access works",
        "openalex works api",
        "wikipedia rust programming language",
        "hacker news api search",
        "duckduckgo html results",
    ];

    /// The live latency of the meta search: the median and the p95 over the
    /// query set, and what every engine answered.
    ///
    /// It reaches the network, so it is run by hand and never in the suite.
    #[tokio::test]
    #[ignore = "reaches the network"]
    async fn live_meta_latency() {
        let search = MetaSearch::new(MetaPolicy::default(), &Default::default());
        let fetcher = Arc::new(crate::fetch::native::NativeFetcher::new());
        let engines = configured_engines();
        let mut times: Vec<u64> = Vec::new();
        let mut voters = 0usize;
        let mut hits = 0usize;
        let mut agree = 0usize;
        let mut self_multi = 0usize;
        for q in LATENCY_QUERIES {
            let started = std::time::Instant::now();
            let m = search.search(fetcher.clone(), q, &engines, 10).await;
            let ms = started.elapsed().as_millis() as u64;
            times.push(ms);
            let healthy: Vec<&str> = m
                .engines
                .iter()
                .filter(|e| e.verdict == "healthy")
                .map(|e| e.engine.as_str())
                .collect();
            voters += healthy.len();
            hits += m.hits.len();
            let query_agree: usize = m.hits.iter().map(|h| h.agree).sum();
            let multi = m.hits.iter().filter(|h| h.agree >= 2).count();
            agree += query_agree;
            self_multi += multi;
            eprintln!(
                "[latency] {q:?} {ms} ms: {:?} | voters {:?} | hits {} | agree {query_agree} | multi {multi} | top {:?}",
                m.engines
                    .iter()
                    .map(|e| format!("{}={}({})", e.engine, e.verdict, e.rows))
                    .collect::<Vec<_>>(),
                healthy,
                m.hits.len(),
                m.hits
                    .iter()
                    .take(3)
                    .map(|h| h.url.clone())
                    .collect::<Vec<_>>()
            );
        }
        let mut sorted = times.clone();
        sorted.sort_unstable();
        let median = sorted[sorted.len() / 2];
        let p95 = sorted[((sorted.len() * 95) / 100).min(sorted.len() - 1)];
        eprintln!(
            "[latency] median {median} ms, p95 {p95} ms over {} queries: {times:?}",
            times.len()
        );
        eprintln!(
            "[latency] voters {voters}, hits {hits}, agree {agree}, multi {self_multi} over {} queries",
            times.len()
        );
    }

    #[test]
    fn unknown_engines_are_dropped() {
        std::env::set_var("WEBFOLD_SEARCH_ENGINES", "wikipedia, EVIL, bing,../x");
        assert_eq!(configured_engines(), vec!["wikipedia", "bing"]);
        std::env::remove_var("WEBFOLD_SEARCH_ENGINES");
        assert_eq!(
            configured_engines().len(),
            DEFAULT_ENGINES.split(',').count()
        );
    }

    /// The selection policy: one engine per family, at most the budget.
    #[test]
    fn the_selection_asks_one_engine_per_family_and_no_more_than_the_budget() {
        let registry = registry_of(&[
            ("bing", FAM_BING),
            ("duckduckgo", FAM_BING),
            ("yahoo", FAM_BING),
            ("google", FAM_GOOGLE),
            ("qwant", FAM_GOOGLE),
            ("marginalia", FAM_OTHER),
        ]);
        let policy = MetaPolicy {
            tab: Some(EngineTab::General),
            ..MetaPolicy::default()
        };
        let search = MetaSearch::with_registry(policy, &Default::default(), registry.clone());
        let (plans, _) = search.select(&[], 0);
        let names: Vec<&str> = plans.iter().map(|p| p.name.as_str()).collect();
        assert_eq!(names, vec!["bing", "google", "marginalia"]);
        // The budget caps it.
        let policy = MetaPolicy {
            tab: Some(EngineTab::General),
            max_engines: 1,
            ..MetaPolicy::default()
        };
        let search = MetaSearch::with_registry(policy, &Default::default(), registry.clone());
        assert_eq!(search.select(&[], 0).0.len(), 1);
    }

    /// The caller's list is the whole world when the policy names no tab.
    #[test]
    fn the_callers_list_is_the_whole_world_without_a_tab() {
        let registry = registry_of(&[("bing", FAM_BING), ("google", FAM_GOOGLE)]);
        let search =
            MetaSearch::with_registry(MetaPolicy::default(), &Default::default(), registry);
        assert!(search.select(&[], 0).0.is_empty());
        let (plans, _) = search.select(&["google".to_string()], 0);
        assert_eq!(plans.len(), 1);
        assert_eq!(plans[0].name, "google");
    }

    /// An engine that is not bound to a parser is never asked.
    #[test]
    fn an_engine_without_a_parser_is_not_eligible() {
        let registry = EngineRegistry::new(vec![EngineSpec::serp(
            "scope-only",
            EngineTab::General,
            FAM_OTHER,
            UrlTemplate::new("https://example.test/?q="),
            Capabilities::default(),
        )]);
        let policy = MetaPolicy {
            tab: Some(EngineTab::General),
            ..MetaPolicy::default()
        };
        let search = MetaSearch::with_registry(policy, &Default::default(), registry);
        assert!(search.select(&[], 0).0.is_empty());
    }

    #[tokio::test]
    async fn a_healthy_engine_votes_and_a_dead_one_is_reported_not_hidden() {
        let f = Arc::new(Table(
            vec![("wikipedia.org", 200, WIKI)],
            Default::default(),
        ));
        let engines = vec!["wikipedia".to_string(), "hn".to_string()];
        let search = MetaSearch::new(MetaPolicy::default(), &Default::default());
        let m = search.search(f.clone(), "rust language", &engines, 5).await;
        let wiki = m.engines.iter().find(|e| e.engine == "wikipedia").unwrap();
        assert_eq!(wiki.verdict, "healthy");
        assert!(wiki.rows >= 1);
        let hn = m.engines.iter().find(|e| e.engine == "hn").unwrap();
        assert_ne!(hn.verdict, "healthy", "an unreachable engine must not vote");
        assert!(!m.hits.is_empty());
        assert!(m
            .hits
            .iter()
            .all(|h| h.engines.iter().all(|e| e == "wikipedia")));
        // the query was percent-encoded into the request
        assert!(f
            .1
            .lock()
            .unwrap()
            .iter()
            .any(|u| u.contains("rust%20language")));
    }

    #[tokio::test]
    async fn a_blocked_html_engine_does_not_poison_the_result() {
        let f = Arc::new(Table(
            vec![
                ("wikipedia.org", 200, WIKI),
                (
                    "duckduckgo.com",
                    200,
                    "<html><body>Unusual traffic. Are you a robot? captcha</body></html>",
                ),
            ],
            Default::default(),
        ));
        let engines = vec!["wikipedia".to_string(), "duckduckgo".to_string()];
        let search = MetaSearch::new(MetaPolicy::default(), &Default::default());
        let m = search.search(f, "rust language", &engines, 5).await;
        let ddg = m.engines.iter().find(|e| e.engine == "duckduckgo").unwrap();
        assert_ne!(ddg.verdict, "healthy");
        assert!(m
            .hits
            .iter()
            .all(|h| !h.engines.contains(&"duckduckgo".to_string())));
    }

    /// The synthetic deadline: a fetcher that never answers cannot hold the
    /// search. The total stays at or below the global deadline plus the margin,
    /// and the engine's own deadline is what ended the attempt.
    #[tokio::test]
    async fn a_blocked_engine_cannot_set_the_latency_of_the_search() {
        let registry = registry_of(&[("hangs", FAM_OTHER)]);
        let policy = MetaPolicy {
            deadline_ms: TEST_GLOBAL_DEADLINE_MS,
            engine_deadline_ms: TEST_ENGINE_DEADLINE_MS,
            ..MetaPolicy::default()
        };
        let search = MetaSearch::with_registry(policy, &Default::default(), registry);
        let fetcher = Arc::new(Hangs::default());
        let started = std::time::Instant::now();
        let m = search
            .search_at(fetcher.clone(), "rust", &["hangs".to_string()], 5, 1_000)
            .await;
        let elapsed = started.elapsed();
        assert!(
            elapsed
                <= std::time::Duration::from_millis(TEST_GLOBAL_DEADLINE_MS + DEADLINE_MARGIN_MS),
            "the search took {elapsed:?}: the global deadline did not hold"
        );
        assert!(
            elapsed
                <= std::time::Duration::from_millis(TEST_ENGINE_DEADLINE_MS + DEADLINE_MARGIN_MS),
            "the search took {elapsed:?}: the engine's own deadline did not end the attempt"
        );
        assert_eq!(m.engines[0].verdict, "timeout");
        assert_eq!(fetcher.calls(), 1);
    }

    /// The breaker: an engine that timed out is out of the rotation for its
    /// cooldown, and is asked again after it.
    #[tokio::test]
    async fn an_engine_that_times_out_is_not_asked_again_within_its_cooldown() {
        let registry = registry_of(&[("hangs", FAM_OTHER)]);
        let policy = MetaPolicy {
            deadline_ms: TEST_GLOBAL_DEADLINE_MS,
            engine_deadline_ms: TEST_ENGINE_DEADLINE_MS,
            ..MetaPolicy::default()
        };
        let search = MetaSearch::with_registry(policy, &Default::default(), registry);
        let fetcher = Arc::new(Hangs::default());
        let asked = vec!["hangs".to_string()];
        // The registry's breaker opens after two refusals in a row.
        for _ in 0..2 {
            let m = search
                .search_at(fetcher.clone(), "rust", &asked, 5, 1_000)
                .await;
            assert_eq!(m.engines[0].verdict, "timeout");
        }
        assert_eq!(fetcher.calls(), 2);
        // Inside the cooldown the engine is not asked at all, and the answer says so.
        let m = search
            .search_at(fetcher.clone(), "rust", &asked, 5, 1_000)
            .await;
        assert_eq!(
            fetcher.calls(),
            2,
            "the engine was asked again inside its cooldown"
        );
        assert_eq!(m.engines[0].verdict, "skipped");
        assert!(m.engines[0]
            .reason
            .as_deref()
            .unwrap_or_default()
            .contains("cooldown"));
        // After the cooldown it is asked again.
        let after = crate::search::engine::REFUSAL_COOLDOWN_MS + 1;
        let m = search
            .search_at(fetcher.clone(), "rust", &asked, 5, 1_000 + after)
            .await;
        assert_eq!(
            fetcher.calls(),
            3,
            "the engine was not asked again after its cooldown"
        );
        assert_eq!(m.engines[0].verdict, "timeout");
    }
}
