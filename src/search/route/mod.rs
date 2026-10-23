//! The router: link extraction, de-duplication, per-host queues and the policy-driven fetch loop.
//!
//! Blocks of an answer are scanned for links on the hashtrinity worker pool (no async needed for
//! CPU work), merged into a [`UrlSet`] in block order so ids are deterministic, then each distinct
//! URL is resolved to candidates and fetched under its host's [`HostPolicy`]. Network work runs on
//! tokio with two bounds: a per-host semaphore (the host's own concurrency, so one slow host never
//! occupies the global slots of the others) and a global semaphore. Every attempt is classified, every
//! next step comes from [`next_route`], and the whole run is written to a JSONL manifest.

use crate::search::fetch_policy::{
    classify, next_route, Egress, Execution, History, HostLimiter, HostPolicy, Next, Observation,
    Outcome, PolicyTable, Route,
};
use crate::search::resolve::{self, Candidate, Kind};
use crate::search::urlset::{Inserted, ManifestRecord, UrlSet};
use std::collections::HashMap;
use std::future::Future;
use std::pin::Pin;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tokio::sync::Semaphore;

/// What an executor brings back.
#[derive(Debug, Clone, Default)]
pub struct Raw {
    pub status: u16,
    pub content_type: Option<String>,
    pub retry_after: Option<u64>,
    pub body: Vec<u8>,
}

pub type ExecFuture<'a> = Pin<Box<dyn Future<Output = Result<Raw, String>> + Send + 'a>>;

/// Retrieves one URL by one route. Implementations: [`NativeExecutor`] (HTTP, direct or through a
/// configured proxy) and `FlareSolverrExecutor`. A route the executor does not list in `supports`
/// is never chosen: the policy is intersected with it before any decision.
pub trait Executor: Send + Sync {
    fn supports(&self, route: Route) -> bool;
    fn run<'a>(&'a self, url: &'a str, route: Route) -> ExecFuture<'a>;
}

/// Extracts text from a 2xx body. Returns `(text, valid)`.
pub type Extractor = dyn Fn(&str, &Raw) -> (String, bool) + Send + Sync;

/// Link extraction from one block of text/markdown: `[t](url)`, `<url>` and bare http(s) URLs,
/// plus DOIs written as `doi:10.x/y` or `https://doi.org/...`.
#[must_use]
pub fn extract_links(block: &str) -> Vec<String> {
    let mut out = Vec::new();
    let b = block.as_bytes();
    let mut i = 0;
    while i < b.len() {
        let rest = &block[i..];
        if rest.starts_with("http://") || rest.starts_with("https://") {
            let end = rest
                .find(|c: char| {
                    c.is_whitespace() || matches!(c, '<' | '>' | '"' | '\'' | '`' | ']')
                })
                .unwrap_or(rest.len());
            let mut u = &rest[..end];
            // trailing punctuation belongs to the sentence; an unbalanced ")" closes a markdown link
            loop {
                let t = u.trim_end_matches(['.', ',', ';', ':', '!', '?', '*']);
                let t = if t.ends_with(')') && t.matches('(').count() < t.matches(')').count() {
                    &t[..t.len() - 1]
                } else {
                    t
                };
                if t.len() == u.len() {
                    break;
                }
                u = t;
            }
            if u.len() > 8 {
                out.push(u.to_string());
            }
            i += end.max(1);
        } else if rest.len() >= 8 && rest[..4].eq_ignore_ascii_case("doi:") {
            let tail = rest[4..].trim_start();
            let end = tail
                .find(|c: char| c.is_whitespace() || c == ')')
                .unwrap_or(tail.len());
            let d = tail[..end].trim_end_matches(['.', ',', ';']);
            if d.starts_with("10.") && d.contains('/') {
                out.push(format!("https://doi.org/{d}"));
            }
            i += 4;
        } else {
            i += rest.chars().next().map_or(1, char::len_utf8);
        }
    }
    out
}

/// Extract links from every block in parallel on the hashtrinity pool, then build the [`UrlSet`] in block order.
#[must_use]
pub fn build_urlset(blocks: &[String]) -> (UrlSet, Vec<usize>) {
    let slots: Vec<Mutex<Vec<String>>> = blocks.iter().map(|_| Mutex::new(Vec::new())).collect();
    hashtrinity::par::Pool::global().dispatch(blocks.len(), |i| {
        *slots[i].lock().unwrap() = extract_links(&blocks[i]);
    });
    let mut set = UrlSet::with_capacity(blocks.len() * 8 + 16);
    let mut mentions = vec![0usize; blocks.len()];
    for (i, slot) in slots.into_iter().enumerate() {
        for u in slot.into_inner().unwrap() {
            if set.insert(&u, i as u32).is_some() {
                mentions[i] += 1;
            }
        }
    }
    (set, mentions)
}

pub struct Router {
    pub policy: PolicyTable,
    pub contact_email: Option<String>,
    exec: Arc<dyn Executor>,
    extract: Arc<Extractor>,
    limiter: HostLimiter,
    host_sems: Mutex<HashMap<String, Arc<Semaphore>>>,
    /// One result per candidate URL for the run: entries that resolve to the same open copy
    /// (a DOI and its publisher page) share one fetch, and concurrent askers wait on it.
    cache: Mutex<HashMap<String, Arc<tokio::sync::OnceCell<CandidateRun>>>>,
    global: Arc<Semaphore>,
}

fn host_of(url: &str) -> String {
    url::Url::parse(url)
        .ok()
        .and_then(|u| u.host_str().map(str::to_ascii_lowercase))
        .unwrap_or_default()
}

impl Router {
    #[must_use]
    pub fn new(
        policy: PolicyTable,
        exec: Arc<dyn Executor>,
        extract: Arc<Extractor>,
        concurrency: usize,
    ) -> Self {
        Self {
            policy,
            contact_email: None,
            exec,
            extract,
            limiter: HostLimiter::new(),
            host_sems: Mutex::new(HashMap::new()),
            cache: Mutex::new(HashMap::new()),
            global: Arc::new(Semaphore::new(concurrency.max(1))),
        }
    }

    fn host_sem(&self, host: &str, policy: &HostPolicy) -> Arc<Semaphore> {
        self.host_sems
            .lock()
            .unwrap()
            .entry(host.to_string())
            .or_insert_with(|| Arc::new(Semaphore::new(policy.max_concurrency.max(1))))
            .clone()
    }

    /// The host's policy restricted to what the executor can actually do.
    fn effective(&self, host: &str) -> HostPolicy {
        let mut p = self.policy.for_host(host).clone();
        let exec = &self.exec;
        p.executions.retain(|e| {
            Egress::all().iter().any(|g| {
                exec.supports(Route {
                    exec: *e,
                    egress: *g,
                })
            })
        });
        p.egresses.retain(|g| {
            p.executions.iter().any(|e| {
                exec.supports(Route {
                    exec: *e,
                    egress: *g,
                })
            })
        });
        p
    }

    async fn fetch_candidate(self: &Arc<Self>, c: &Candidate) -> CandidateRun {
        let cell = self
            .cache
            .lock()
            .unwrap()
            .entry(c.url.clone())
            .or_default()
            .clone();
        let mut first = false;
        let run = cell
            .get_or_init(|| async {
                first = true;
                self.fetch_candidate_uncached(c).await
            })
            .await
            .clone();
        if first {
            run
        } else {
            // a cache hit costs nothing and is recorded as such
            CandidateRun {
                cost: 0.0,
                trail: run.trail.iter().map(|t| format!("{t}(cached)")).collect(),
                ..run
            }
        }
    }

    /// One candidate to its final outcome under the host's policy.
    async fn fetch_candidate_uncached(self: &Arc<Self>, c: &Candidate) -> CandidateRun {
        let host = host_of(&c.url);
        let policy = self.effective(&host);
        let start_route = Route::DIRECT;
        let mut route = start_route;
        let mut history = History::default();
        let mut run = CandidateRun {
            outcome: Outcome::Transient,
            text: None,
            body: None,
            trail: vec![],
            cost: 0.0,
            route: route.label(),
        };
        loop {
            let hsem = self.host_sem(&host, &policy);
            let _hp = hsem.acquire().await.expect("host semaphore open");
            let _gp = self.global.acquire().await.expect("global semaphore open");
            let wait = self
                .limiter
                .reserve(&host, &policy, Instant::now())
                .unwrap_or_default();
            if !wait.is_zero() {
                tokio::time::sleep(wait).await;
            }
            let t0 = Instant::now();
            let res = tokio::time::timeout(Duration::from_secs(45), self.exec.run(&c.url, route))
                .await
                .unwrap_or_else(|_| Err("timed out".into()));
            let mut obs = Observation::default();
            let mut text = None;
            let mut body = None;
            match res {
                Ok(raw) => {
                    obs.status = Some(raw.status);
                    obs.content_type = raw.content_type.clone();
                    obs.retry_after = raw.retry_after;
                    obs.body_len = raw.body.len();
                    obs.body_head =
                        String::from_utf8_lossy(&raw.body[..raw.body.len().min(4096)]).into_owned();
                    if (200..300).contains(&raw.status) && classify_pre(&obs) {
                        match c.kind {
                            Kind::Fulltext => {
                                let (ex, url, r) =
                                    (Arc::clone(&self.extract), c.url.clone(), raw.clone());
                                // extraction is CPU work: keep it off the async workers
                                let (t, ok) = tokio::task::spawn_blocking(move || ex(&url, &r))
                                    .await
                                    .unwrap_or_default();
                                obs.extraction_valid = Some(ok);
                                if ok {
                                    text = Some(t);
                                }
                            }
                            Kind::Metadata => {
                                let t =
                                    resolve::metadata_text(c, &String::from_utf8_lossy(&raw.body));
                                obs.extraction_valid = Some(t.is_some());
                                obs.metadata_only = true;
                                text = t;
                            }
                            Kind::Lookup => {
                                obs.extraction_valid = Some(true);
                                obs.metadata_only = true;
                                body = Some(String::from_utf8_lossy(&raw.body).into_owned());
                            }
                        }
                    }
                }
                Err(e) => obs.error = Some(e),
            }
            let outcome = classify(&obs);
            self.limiter.release(
                &host,
                Instant::now(),
                outcome,
                obs.retry_after.map(Duration::from_secs),
            );
            run.cost += route.cost();
            run.trail.push(format!(
                "{}:{}",
                route.label(),
                serde_json::to_value(outcome)
                    .ok()
                    .and_then(|v| v.as_str().map(str::to_string))
                    .unwrap_or_default()
            ));
            run.route = route.label();
            run.outcome = outcome;
            run.text = text;
            run.body = body;
            history.tried.push((route, outcome));
            let _ = t0;
            drop((_hp, _gp));
            match next_route(&policy, route, outcome, obs.retry_after, &history) {
                Next::Done => return run,
                Next::Retry { route: r, pause } => {
                    if !self.limiter.take_retry(&host, &policy) {
                        return run;
                    }
                    if !pause.is_zero() {
                        tokio::time::sleep(pause).await;
                    }
                    route = r;
                }
            }
        }
    }

    /// Resolve and fetch one canonical URL: candidates in order, follow-ups from lookups, best result wins.
    async fn fetch_entry(self: &Arc<Self>, canonical: &str) -> EntryRun {
        let started = Instant::now();
        let mut queue: std::collections::VecDeque<Candidate> =
            resolve::plan(canonical, self.contact_email.as_deref()).into();
        let mut seen: Vec<String> = queue.iter().map(|c| c.url.clone()).collect();
        let mut best: Option<(Outcome, Option<String>, String)> = None;
        let mut trail = Vec::new();
        let (mut cost, mut attempts) = (0.0, 0u32);
        let mut last_route = Route::DIRECT.label();
        let mut detail = None;
        while let Some(c) = queue.pop_front() {
            let r = self.fetch_candidate(&c).await;
            attempts += r.trail.len() as u32;
            cost += r.cost;
            for t in &r.trail {
                trail.push(format!("{}@{}", t, c.via));
            }
            last_route = r.route.clone();
            if let Some(body) = &r.body {
                for f in resolve::follow_ups(&c, body) {
                    if !seen.contains(&f.url) {
                        seen.push(f.url.clone());
                        queue.push_front(f);
                    }
                }
            }
            if c.via == "crossref" && r.outcome.is_usable() {
                // Crossref also names full-text links; metadata alone is the floor, not the goal
                // (the body is not kept for Metadata kind, so links come from the text step below)
            }
            let rank = |o: Outcome| match o {
                Outcome::ResolvedFulltext => 3,
                Outcome::ResolvedMetadata => 2,
                Outcome::Paywalled => 1,
                _ => 0,
            };
            if best.as_ref().is_none_or(|(o, _, _)| {
                rank(r.outcome) > rank(*o)
                    || (rank(r.outcome) == 0 && rank(*o) == 0 && is_more_informative(r.outcome, *o))
            }) {
                best = Some((r.outcome, r.text.clone(), format!("{}:{}", c.via, r.route)));
            }
            if r.outcome == Outcome::ResolvedFulltext {
                break;
            }
            if best
                .as_ref()
                .is_some_and(|(o, _, _)| *o != Outcome::ResolvedFulltext)
                && r.outcome != Outcome::ResolvedFulltext
            {
                detail = Some(format!("{}: {:?}", c.via, r.outcome));
            }
        }
        let (outcome, text, via) = best.unwrap_or((Outcome::Unsupported, None, String::new()));
        EntryRun {
            outcome,
            text,
            route: if via.is_empty() { last_route } else { via },
            attempts,
            trail,
            cost,
            ms: started.elapsed().as_millis() as u64,
            detail,
        }
    }

    /// Fetch every distinct URL of `set`. Entries run concurrently; the semaphores bound the network.
    pub async fn run(self: &Arc<Self>, set: &UrlSet) -> Vec<ManifestRecord> {
        let mut handles = Vec::with_capacity(set.len());
        for e in set.entries() {
            let me = Arc::clone(self);
            let entry = e.clone();
            handles.push(tokio::spawn(async move {
                let r = me.fetch_entry(&entry.canonical).await;
                ManifestRecord {
                    host: host_of(&entry.canonical),
                    group: group_of(&host_of(&entry.canonical)).into(),
                    entry,
                    outcome: r.outcome,
                    attempts: r.attempts,
                    route: r.route,
                    detail: r.detail,
                    trail: r.trail,
                    ms: r.ms,
                    cost: r.cost,
                    text: r.text,
                }
            }));
        }
        let mut out = Vec::with_capacity(handles.len());
        for h in handles {
            if let Ok(r) = h.await {
                out.push(r);
            }
        }
        out
    }
}

fn classify_pre(o: &Observation) -> bool {
    // a 2xx that is really an interstitial must not reach extraction
    classify(&Observation {
        extraction_valid: Some(true),
        ..o.clone()
    }) != Outcome::Challenge
}

fn is_more_informative(new: Outcome, old: Outcome) -> bool {
    let w = |o: Outcome| match o {
        Outcome::Challenge | Outcome::Forbidden | Outcome::LoginRequired => 3,
        Outcome::ExtractionInvalid | Outcome::RateLimited => 2,
        Outcome::NotFound | Outcome::Unsupported => 1,
        _ => 0,
    };
    w(new) > w(old)
}

#[derive(Clone)]
struct CandidateRun {
    outcome: Outcome,
    text: Option<String>,
    body: Option<String>,
    trail: Vec<String>,
    cost: f64,
    route: String,
}

struct EntryRun {
    outcome: Outcome,
    text: Option<String>,
    route: String,
    attempts: u32,
    trail: Vec<String>,
    cost: f64,
    ms: u64,
    detail: Option<String>,
}

impl Egress {
    #[must_use]
    pub fn all() -> [Egress; 4] {
        [
            Egress::Direct,
            Egress::Datacentre,
            Egress::Tor,
            Egress::Residential,
        ]
    }
}

/// Source group for the per-source metrics.
#[must_use]
pub fn group_of(host: &str) -> &'static str {
    let h = host;
    if h.ends_with("ncbi.nlm.nih.gov") || h == "eutils.ncbi.nlm.nih.gov" {
        "pubmed_pmc"
    } else if h.ends_with("arxiv.org") {
        "arxiv"
    } else if h.ends_with("nature.com")
        || h.ends_with("springer.com")
        || h == "doi.org"
        || h.ends_with("crossref.org")
        || h.ends_with("unpaywall.org")
    {
        "publisher_doi"
    } else if h.ends_with("github.com") || h.ends_with("githubusercontent.com") {
        "github"
    } else if h.ends_with("aclanthology.org") {
        "acl"
    } else {
        "other"
    }
}

fn percentile(sorted: &[u64], p: f64) -> u64 {
    if sorted.is_empty() {
        return 0;
    }
    sorted[(((sorted.len() - 1) as f64) * p).round() as usize]
}

/// Coverage and cost metrics for a run, with the dedup arithmetic reconciled.
#[must_use]
pub fn metrics(records: &[ManifestRecord], mentions_by_block: &[usize]) -> serde_json::Value {
    let n = records.len().max(1) as f64;
    let total_mentions: usize = mentions_by_block.iter().sum();
    let unique = records.len();
    let usable = records.iter().filter(|r| r.outcome.is_usable()).count();
    let full = records.iter().filter(|r| r.outcome.is_success()).count();
    let mut by_outcome: std::collections::BTreeMap<String, usize> = Default::default();
    let mut by_host_fail: std::collections::BTreeMap<
        String,
        std::collections::BTreeMap<String, usize>,
    > = Default::default();
    let mut by_group: std::collections::BTreeMap<&str, (usize, usize, usize)> = Default::default();
    let (mut two_xx, mut valid) = (0usize, 0usize);
    let (mut escal_tried, mut escal_ok) = (0usize, 0usize);
    let (mut proxy_tried, mut proxy_ok) = (0usize, 0usize);
    for r in records {
        let o = serde_json::to_value(r.outcome)
            .ok()
            .and_then(|v| v.as_str().map(str::to_string))
            .unwrap_or_default();
        *by_outcome.entry(o.clone()).or_default() += 1;
        if !r.outcome.is_usable() {
            *by_host_fail
                .entry(r.host.clone())
                .or_default()
                .entry(o)
                .or_default() += 1;
        }
        let g = by_group
            .entry(match r.group.as_str() {
                "pubmed_pmc" => "pubmed_pmc",
                "arxiv" => "arxiv",
                "publisher_doi" => "publisher_doi",
                "github" => "github",
                "acl" => "acl",
                _ => "other",
            })
            .or_default();
        g.0 += 1;
        g.1 += usize::from(r.outcome.is_usable());
        g.2 += usize::from(r.outcome.is_success());
        for t in &r.trail {
            let label = t.split(':').next().unwrap_or("");
            let (exec, egress) = label.split_once('/').unwrap_or(("", ""));
            let ok = t.contains(":resolved_");
            two_xx +=
                usize::from(ok || t.contains(":extraction_invalid") || t.contains(":paywalled"));
            valid += usize::from(ok);
            if exec == "browser" || exec == "flare_solverr" {
                escal_tried += 1;
                escal_ok += usize::from(ok);
            }
            if egress != "direct" && !egress.is_empty() {
                proxy_tried += 1;
                proxy_ok += usize::from(ok);
            }
        }
    }
    let mut ms: Vec<u64> = records.iter().map(|r| r.ms).collect();
    ms.sort_unstable();
    let cost: f64 = records.iter().map(|r| r.cost).sum();
    serde_json::json!({
        "reconciliation": {
            "mentions_per_block": mentions_by_block,
            "total_mentions": total_mentions,
            "unique_urls": unique,
            "duplicate_mentions": total_mentions.saturating_sub(unique),
            "balanced": total_mentions >= unique,
        },
        "metadata_coverage": (usable as f64) / n,
        "fulltext_coverage": (full as f64) / n,
        "extraction_validity": if two_xx == 0 { serde_json::Value::Null } else { serde_json::json!(valid as f64 / two_xx as f64) },
        "outcomes": by_outcome,
        "failure_reason_by_host": by_host_fail,
        "by_source": by_group.iter().map(|(k, v)| (k.to_string(), serde_json::json!({ "urls": v.0, "usable": v.1, "fulltext": v.2 }))).collect::<serde_json::Map<_, _>>(),
        "browser_fallback": { "attempts": escal_tried, "successes": escal_ok },
        "proxy_incremental": { "attempts": proxy_tried, "successes": proxy_ok },
        "cost_per_usable_document": if usable == 0 { serde_json::Value::Null } else { serde_json::json!(cost / usable as f64) },
        "latency_ms": { "p50": percentile(&ms, 0.5), "p95": percentile(&ms, 0.95) },
    })
}

#[cfg(test)]
mod tests;
