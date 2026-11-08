//! Native metasearch: one query out to several engines, one fused answer back.
//!
//! This is the aggregator that sits above the pieces the crate already has: the engines' request shapes
//! (here), the executors that fetch them ([`Executor`]: direct, proxied, FlareSolverr), the outcome
//! classifier ([`classify`]), the SERP and JSON parsers ([`crate::serp`], [`super::api`]) and the
//! index-family fusion ([`consensus`]). What it adds is what makes a metasearch usable rather than merely
//! correct:
//!
//! * **Fan-out with a deadline and a quorum.** Every engine is asked at once. The call returns when the
//!   deadline passes, or shortly after `quorum` engines have answered (`grace` for stragglers), never at the
//!   pace of the slowest engine. An engine abandoned this way is reported as such.
//! * **A breaker per engine, driven by the classification.** An engine that shows a captcha or says
//!   "slow down" is not asked again until its pause is over; one that keeps failing is rested. A blocked
//!   engine costs nothing instead of a timeout on every query.
//! * **A bounded result cache** keyed by query, count and engine set, so a repeat is answered from memory.
//! * **A report for every engine**: what it did, how long it took, why it was skipped. An empty answer
//!   always says whether the engines found nothing or were blocked.
//!
//! The fetcher behind [`Executor`] is shared by every request, so connections are reused rather than made per
//! call. Which engines answer depends on the address the requests leave from: the harness in
//! `src/bin/webfold_meta_probe.rs` measures that, and the default engine set is chosen from its output, not
//! from a list.
//!
//! Provenance: written from webfold's own parsers and fixtures and from observed behaviour of the engines. The
//! AGPL metasearch projects (SearXNG, Websurfx) were read only for facts such as which engines exist; none of
//! their code is used.

use std::collections::{HashMap, VecDeque};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use serde::Serialize;

use super::api;
use super::consensus::{consensus, ConsensusHit};
use super::fetch_policy::{classify, Egress, Execution, Observation, Outcome, Route};
use super::route::Executor;
use crate::serp::{self, SerpResponse};

/// How an engine's answer is read.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// A results page parsed by [`crate::serp::normalize`].
    Html,
    /// A documented JSON or Atom answer parsed by [`super::api::normalize_api`].
    Api,
}

/// Longest query accepted, in bytes.
pub const MAX_QUERY: usize = 512;

fn encode(q: &str) -> String {
    q.bytes()
        .map(|b| match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => (b as char).to_string(),
            b' ' => "+".to_string(),
            _ => format!("%{b:02X}"),
        })
        .collect()
}

/// The request for `engine`, or `None` when the engine is not known. `q` is the raw query.
pub fn request(engine: &str, q: &str, n: usize) -> Option<(String, Kind)> {
    let e = encode(q);
    let n = n.clamp(1, 50);
    let name = engine.to_ascii_lowercase();
    if api::is_api(&name) {
        return api::api_url(&name, &e, n).map(|u| (u, Kind::Api));
    }
    let url = match name.as_str() {
        "bing" => format!("https://www.bing.com/search?q={e}&setlang=en&count={n}"),
        "duckduckgo" | "ddg" => format!("https://html.duckduckgo.com/html/?q={e}"),
        "google" => format!("https://www.google.com/search?q={e}&hl=en&num={n}"),
        "ecosia" => format!("https://www.ecosia.org/search?q={e}"),
        "yandex" => format!("https://yandex.com/search/?text={e}"),
        "baidu" => format!("https://www.baidu.com/s?wd={e}"),
        _ => return None,
    };
    Some((url, Kind::Html))
}

/// Tunables. The defaults are for an interactive search.
#[derive(Debug, Clone)]
pub struct MetaConfig {
    /// Longest one engine may take.
    pub engine_timeout: Duration,
    /// Longest the whole call may take.
    pub deadline: Duration,
    /// Engines that must have answered with results before the call starts winding down.
    pub quorum: usize,
    /// After the quorum is met, how long stragglers get.
    pub grace: Duration,
    /// How long an answer is served from memory.
    pub cache_ttl: Duration,
    /// Most answers kept.
    pub cache_cap: usize,
    /// Pause after a captcha, a block or a 429 with no `Retry-After`.
    pub block_pause: Duration,
    /// Pause after `transient_limit` failures in a row (timeouts, resets, 5xx).
    pub transient_pause: Duration,
    pub transient_limit: u32,
    /// How requests leave: direct, or through a proxied egress the executor knows.
    pub route: Route,
}

impl Default for MetaConfig {
    fn default() -> Self {
        Self {
            engine_timeout: Duration::from_secs(6),
            deadline: Duration::from_secs(8),
            quorum: 2,
            grace: Duration::from_millis(400),
            cache_ttl: Duration::from_secs(300),
            cache_cap: 512,
            block_pause: Duration::from_secs(300),
            transient_pause: Duration::from_secs(30),
            transient_limit: 3,
            route: DIRECT,
        }
    }
}

/// What one engine did for one query.
#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct EngineReport {
    pub engine: String,
    /// `ok`, the classifier's outcome (`challenge`, `rate_limited`, ...), `empty`, `skipped`, `abandoned`
    /// (still running at the deadline) or `unknown_engine`.
    pub status: String,
    pub results: usize,
    pub ms: u64,
    pub detail: Option<String>,
}

/// The fused answer.
#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct MetaResponse {
    pub hits: Vec<ConsensusHit>,
    pub engines: Vec<EngineReport>,
    /// Served from the cache.
    pub cached: bool,
}

impl MetaResponse {
    /// Engines that answered with at least one result.
    pub fn answered(&self) -> usize {
        self.engines.iter().filter(|e| e.status == "ok").count()
    }
}

#[derive(Default)]
struct Breaker {
    open_until: Option<Instant>,
    transient_run: u32,
    last: Option<String>,
}

struct Cache {
    cap: usize,
    ttl: Duration,
    map: HashMap<String, (Instant, MetaResponse)>,
    order: VecDeque<String>,
}

impl Cache {
    fn get(&mut self, key: &str, now: Instant) -> Option<MetaResponse> {
        match self.map.get(key) {
            Some((at, r)) if now.duration_since(*at) < self.ttl => Some(r.clone()),
            Some(_) => {
                self.map.remove(key);
                self.order.retain(|k| k != key);
                None
            }
            None => None,
        }
    }

    fn put(&mut self, key: String, r: MetaResponse, now: Instant) {
        if self.cap == 0 {
            return;
        }
        if self.map.insert(key.clone(), (now, r)).is_none() {
            self.order.push_back(key);
        }
        while self.map.len() > self.cap {
            match self.order.pop_front() {
                Some(old) => {
                    self.map.remove(&old);
                }
                None => break,
            }
        }
    }
}

/// The aggregator. Cheap to share: hold it in an `Arc` and call [`Meta::search`] from any task.
pub struct Meta {
    exec: Arc<dyn Executor>,
    cfg: MetaConfig,
    breakers: Mutex<HashMap<String, Breaker>>,
    cache: Mutex<Cache>,
}

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// Requests leave from this machine's own address.
pub const DIRECT: Route = Route { exec: Execution::Http, egress: Egress::Direct };

impl Meta {
    pub fn new(exec: Arc<dyn Executor>, cfg: MetaConfig) -> Arc<Self> {
        Arc::new(Self {
            exec,
            breakers: Mutex::new(HashMap::new()),
            cache: Mutex::new(Cache { cap: cfg.cache_cap, ttl: cfg.cache_ttl, map: HashMap::new(), order: VecDeque::new() }),
            cfg,
        })
    }

    fn pause_left(&self, engine: &str, now: Instant) -> Option<(Duration, String)> {
        let b = lock(&self.breakers);
        let br = b.get(engine)?;
        let until = br.open_until?;
        (until > now).then(|| (until - now, br.last.clone().unwrap_or_default()))
    }

    fn record(&self, engine: &str, outcome: Outcome, ok: bool, retry_after: Option<u64>, now: Instant) {
        let mut all = lock(&self.breakers);
        let br = all.entry(engine.to_string()).or_default();
        if ok {
            *br = Breaker::default();
            return;
        }
        let label = format!("{outcome:?}");
        match outcome {
            Outcome::Challenge | Outcome::RateLimited | Outcome::Forbidden | Outcome::LoginRequired => {
                let pause = retry_after.map(Duration::from_secs).unwrap_or(self.cfg.block_pause).max(Duration::from_secs(1));
                br.open_until = Some(now + pause.min(Duration::from_secs(3600)));
                br.last = Some(label);
            }
            Outcome::Timeout | Outcome::Transient | Outcome::ExtractionInvalid | Outcome::Unsupported | Outcome::NotFound => {
                br.transient_run += 1;
                if br.transient_run >= self.cfg.transient_limit {
                    br.open_until = Some(now + self.cfg.transient_pause);
                    br.last = Some(label);
                    br.transient_run = 0;
                }
            }
            _ => {}
        }
    }

    /// Search `engines` for `query`, returning at most `n` fused hits.
    pub async fn search(self: &Arc<Self>, query: &str, n: usize, engines: &[String]) -> MetaResponse {
        let query = query.trim();
        let n = n.clamp(1, 50);
        let mut reports: Vec<EngineReport> = Vec::new();
        if query.is_empty() || query.len() > MAX_QUERY {
            for e in engines {
                reports.push(EngineReport { engine: e.clone(), status: "skipped".into(), results: 0, ms: 0, detail: Some("empty or oversized query".into()) });
            }
            return MetaResponse { hits: Vec::new(), engines: reports, cached: false };
        }

        let mut names: Vec<String> = engines.iter().map(|e| e.to_ascii_lowercase()).collect();
        names.sort();
        names.dedup();
        let key = format!("{query}\u{1}{n}\u{1}{}", names.join(","));
        let start = Instant::now();
        if let Some(mut hit) = lock(&self.cache).get(&key, start) {
            hit.cached = true;
            return hit;
        }

        let mut set: tokio::task::JoinSet<(String, Option<SerpResponse>, EngineReport)> = tokio::task::JoinSet::new();
        let mut running: HashMap<tokio::task::Id, String> = HashMap::new();
        for name in &names {
            let Some((url, kind)) = request(name, query, n) else {
                reports.push(EngineReport { engine: name.clone(), status: "unknown_engine".into(), results: 0, ms: 0, detail: None });
                continue;
            };
            if let Some((left, why)) = self.pause_left(name, start) {
                reports.push(EngineReport {
                    engine: name.clone(),
                    status: "skipped".into(),
                    results: 0,
                    ms: 0,
                    detail: Some(format!("resting {}s after {why}", left.as_secs().max(1))),
                });
                continue;
            }
            let me = self.clone();
            let name2 = name.clone();
            let handle = set.spawn(async move { me.ask(name2, url, kind).await });
            running.insert(handle.id(), name.clone());
        }

        let hard_stop = start + self.cfg.deadline;
        let mut stop_at = hard_stop;
        let mut responses: Vec<SerpResponse> = Vec::new();
        let mut ok_count = 0usize;
        loop {
            let remaining = stop_at.saturating_duration_since(Instant::now());
            if set.is_empty() {
                break;
            }
            let next = tokio::time::timeout(remaining, set.join_next_with_id()).await;
            match next {
                Err(_) => break, // the deadline (or the grace after the quorum) is over
                Ok(None) => break,
                Ok(Some(Err(e))) => {
                    running.remove(&e.id());
                    tracing_warn(&format!("an engine task ended abnormally: {e}"));
                }
                Ok(Some(Ok((id, (name, resp, report))))) => {
                    running.remove(&id);
                    if let Some(r) = resp {
                        responses.push(r);
                    }
                    if report.status == "ok" {
                        ok_count += 1;
                        if ok_count >= self.cfg.quorum {
                            stop_at = stop_at.min(Instant::now() + self.cfg.grace);
                        }
                    }
                    let _ = name;
                    reports.push(report);
                }
            }
        }
        // Anything still running was abandoned: stop it and say so.
        set.abort_all();
        let now = Instant::now();
        for (_, name) in running {
            reports.push(EngineReport {
                engine: name,
                status: "abandoned".into(),
                results: 0,
                ms: now.duration_since(start).as_millis() as u64,
                detail: Some("still running when the call returned".into()),
            });
        }
        reports.sort_by(|a, b| a.engine.cmp(&b.engine));

        let mut hits = consensus(&responses);
        hits.truncate(n);
        let out = MetaResponse { hits, engines: reports, cached: false };
        if !out.hits.is_empty() {
            lock(&self.cache).put(key, out.clone(), now);
        }
        out
    }

    /// One engine: fetch, classify, parse, and tell the breaker.
    async fn ask(self: Arc<Self>, name: String, url: String, kind: Kind) -> (String, Option<SerpResponse>, EngineReport) {
        let t0 = Instant::now();
        let fetched = tokio::time::timeout(self.cfg.engine_timeout, self.exec.run(&url, self.cfg.route)).await;
        let ms = || t0.elapsed().as_millis() as u64;
        let report = |status: &str, results: usize, detail: Option<String>| EngineReport { engine: name.clone(), status: status.into(), results, ms: ms(), detail };

        let raw = match fetched {
            Err(_) => {
                self.record(&name, Outcome::Timeout, false, None, Instant::now());
                return (name.clone(), None, report("timeout", 0, Some(format!("no answer in {}s", self.cfg.engine_timeout.as_secs()))));
            }
            Ok(Err(e)) => {
                let outcome = classify(&Observation { error: Some(e.clone()), ..Observation::default() });
                self.record(&name, outcome, false, None, Instant::now());
                return (name.clone(), None, report(&outcome_label(outcome), 0, Some(e)));
            }
            Ok(Ok(raw)) => raw,
        };

        let j = judge(&name, &url, kind, &raw);
        match j.verdict {
            Verdict::Ok => {
                self.record(&name, j.outcome, true, None, Instant::now());
                (name.clone(), j.resp, report("ok", j.results, None))
            }
            // Reachable and parsed, but nothing in it: not a failure of the engine, not a result either.
            Verdict::Empty => {
                self.record(&name, Outcome::ResolvedFulltext, true, None, Instant::now());
                (name.clone(), None, report("empty", 0, Some("the engine answered with no results".into())))
            }
            Verdict::Failed => {
                self.record(&name, j.outcome, false, raw.retry_after, Instant::now());
                (name.clone(), None, report(&outcome_label(j.outcome), 0, j.detail))
            }
        }
    }
}

/// What a fetched page turned out to be for one engine.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Verdict {
    /// Results were parsed out of it.
    Ok,
    /// The engine answered and had nothing.
    Empty,
    /// Blocked, challenged, rate limited, unparseable or an error status.
    Failed,
}

/// The judgement of one fetched page, with no state: the aggregator feeds it to the breaker, the harness
/// prints it.
pub struct Judged {
    pub verdict: Verdict,
    pub outcome: Outcome,
    pub results: usize,
    pub resp: Option<SerpResponse>,
    pub detail: Option<String>,
}

/// Parse and classify `raw`, the answer of `engine` to `url`.
pub fn judge(engine: &str, url: &str, kind: Kind, raw: &super::route::Raw) -> Judged {
    let text = String::from_utf8_lossy(&raw.body).into_owned();
    let parsed: Result<SerpResponse, String> = match kind {
        Kind::Html => serp::normalize(engine, &text, url),
        Kind::Api => Ok(api::normalize_api(engine, raw.status, &text)),
    };
    let (resp, parse_err) = match parsed {
        Ok(r) => (Some(r), None),
        Err(e) => (None, Some(e)),
    };
    // The parser knows a captcha page from a results page better than the status line does.
    let parser_class = resp.as_ref().map(|r| r.classification.clone());
    let obs = Observation {
        status: Some(raw.status),
        content_type: raw.content_type.clone(),
        retry_after: raw.retry_after,
        body_head: text.chars().take(4000).collect(),
        body_len: raw.body.len(),
        error: None,
        extraction_valid: Some(resp.as_ref().is_some_and(|r| !r.results.is_empty())),
        metadata_only: false,
    };
    let mut outcome = classify(&obs);
    if matches!(parser_class.as_deref(), Some("captcha" | "blocked")) {
        outcome = Outcome::Challenge;
    }
    let results = resp.as_ref().map_or(0, |r| r.results.len());
    if results > 0 && outcome == Outcome::ResolvedFulltext {
        return Judged { verdict: Verdict::Ok, outcome, results, resp, detail: None };
    }
    if outcome == Outcome::ExtractionInvalid && parser_class.as_deref() == Some("empty") && raw.status == 200 {
        return Judged { verdict: Verdict::Empty, outcome, results: 0, resp: None, detail: None };
    }
    let detail = parse_err.or_else(|| resp.as_ref().and_then(|r| r.error.clone())).or_else(|| Some(format!("http {}", raw.status)));
    Judged { verdict: Verdict::Failed, outcome, results: 0, resp: None, detail }
}

pub fn outcome_label(o: Outcome) -> String {
    // snake_case like the classifier's serialised form
    let s = format!("{o:?}");
    let mut out = String::new();
    for (i, c) in s.chars().enumerate() {
        if c.is_uppercase() && i > 0 {
            out.push('_');
        }
        out.push(c.to_ascii_lowercase());
    }
    out
}

fn tracing_warn(msg: &str) {
    eprintln!("[meta] {msg}");
}

#[cfg(test)]
mod tests;
