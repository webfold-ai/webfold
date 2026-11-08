use super::*;
use crate::search::route::{ExecFuture, Raw};
use std::sync::atomic::{AtomicUsize, Ordering};

/// A scripted executor: the first rule whose needle is in the URL decides the answer.
struct Fake {
    rules: Vec<(&'static str, Result<Raw, String>, Duration)>,
    calls: AtomicUsize,
    seen: Mutex<Vec<String>>,
}

impl Fake {
    fn new(rules: Vec<(&'static str, Result<Raw, String>, Duration)>) -> Arc<Self> {
        Arc::new(Self { rules, calls: AtomicUsize::new(0), seen: Mutex::new(Vec::new()) })
    }
    fn calls(&self) -> usize {
        self.calls.load(Ordering::SeqCst)
    }
}

impl Executor for Fake {
    fn supports(&self, _route: Route) -> bool {
        true
    }
    fn run<'a>(&'a self, url: &'a str, _route: Route) -> ExecFuture<'a> {
        Box::pin(async move {
            self.calls.fetch_add(1, Ordering::SeqCst);
            lock(&self.seen).push(url.to_string());
            let (_, out, delay) = self.rules.iter().find(|(n, _, _)| url.contains(n)).cloned().unwrap_or(("", Err("no rule".into()), Duration::ZERO));
            tokio::time::sleep(delay).await;
            out
        })
    }
}

fn raw(status: u16, ct: &str, body: &str) -> Raw {
    Raw { status, content_type: Some(ct.into()), retry_after: None, body: body.as_bytes().to_vec() }
}
fn html(body: &str) -> Result<Raw, String> {
    Ok(raw(200, "text/html", body))
}
fn page(rows: &[(&str, &str)]) -> String {
    let cards: String = rows.iter().map(|(u, t)| format!("<div class='result'><h2><a href='{u}'>{t}</a></h2><div class='result__snippet'>snippet of {t}</div></div>")).collect();
    format!("<html><body>{cards}</body></html>")
}
const WIKI: &str = include_str!("../../../tests/fixtures/serp/wikipedia.json");
const HN: &str = include_str!("../../../tests/fixtures/serp/hn.json");
fn json(body: &str) -> Result<Raw, String> {
    Ok(raw(200, "application/json", body))
}
const CAPTCHA: &str = "<html><body><h1>Unfortunately, bots use DuckDuckGo too.</h1><p>Our system has detected unusual traffic from your IP address. Please complete the following captcha.</p></body></html>";

fn ms(n: u64) -> Duration {
    Duration::from_millis(n)
}
fn cfg() -> MetaConfig {
    MetaConfig { engine_timeout: ms(500), deadline: ms(700), quorum: 2, grace: ms(60), cache_ttl: Duration::from_secs(60), cache_cap: 4, block_pause: Duration::from_secs(60), transient_pause: Duration::from_secs(60), transient_limit: 2, route: DIRECT }
}
fn names(v: &[&str]) -> Vec<String> {
    v.iter().map(|s| s.to_string()).collect()
}
fn status<'a>(r: &'a MetaResponse, engine: &str) -> &'a EngineReport {
    r.engines.iter().find(|e| e.engine == engine).unwrap_or_else(|| panic!("no report for {engine}: {:?}", r.engines))
}

#[tokio::test]
async fn two_engines_are_fused_and_a_page_both_return_counts_twice() {
    let ddg = page(&[("https://a.test/1", "A one"), ("https://b.test/2", "B two")]);
    let wiki = r#"{"query":{"search":[{"title":"A one","pageid":1,"snippet":"s","size":1,"wordcount":1}]}}"#;
    let fake = Fake::new(vec![("duckduckgo", html(&ddg), ms(0)), ("wikipedia", Ok(raw(200, "application/json", wiki)), ms(0))]);
    let meta = Meta::new(fake.clone(), cfg());
    let r = meta.search("rust", 10, &names(&["duckduckgo", "wikipedia"])).await;
    assert_eq!(r.engines.len(), 2);
    assert_eq!(status(&r, "duckduckgo").status, "ok");
    assert_eq!(status(&r, "wikipedia").status, "ok");
    assert_eq!(status(&r, "duckduckgo").results, 2);
    assert!(r.hits.len() >= 2, "{:?}", r.hits);
    assert!(!r.cached);
}

#[tokio::test]
async fn the_call_returns_at_the_deadline_not_at_the_slowest_engine() {
    let fast = page(&[("https://a.test/1", "A")]);
    let fake = Fake::new(vec![("duckduckgo", html(&fast), ms(0)), ("bing", html(&fast), Duration::from_secs(30))]);
    let mut c = cfg();
    c.engine_timeout = Duration::from_secs(60);
    c.quorum = 5; // never met: only the deadline ends the call
    let meta = Meta::new(fake, c);
    let t0 = Instant::now();
    let r = meta.search("q", 5, &names(&["duckduckgo", "bing"])).await;
    assert!(t0.elapsed() < ms(1500), "took {:?}", t0.elapsed());
    assert_eq!(status(&r, "duckduckgo").status, "ok");
    assert_eq!(status(&r, "bing").status, "abandoned");
}

#[tokio::test]
async fn once_the_quorum_answers_stragglers_get_only_the_grace() {
    let fake = Fake::new(vec![("wikipedia", json(WIKI), ms(0)), ("hn.algolia", json(HN), ms(0)), ("duckduckgo", html(CAPTCHA), Duration::from_secs(30))]);
    let mut c = cfg();
    c.engine_timeout = Duration::from_secs(60);
    c.deadline = Duration::from_secs(20);
    c.quorum = 2;
    let meta = Meta::new(fake, c);
    let t0 = Instant::now();
    let r = meta.search("q", 5, &names(&["wikipedia", "hn", "duckduckgo"])).await;
    assert!(t0.elapsed() < ms(1500), "waited {:?} although two engines had answered", t0.elapsed());
    assert_eq!(r.answered(), 2, "{:?}", r.engines);
    assert_eq!(status(&r, "duckduckgo").status, "abandoned");
}

#[tokio::test]
async fn a_captcha_opens_the_breaker_so_the_engine_is_not_asked_again() {
    let fake = Fake::new(vec![("duckduckgo", html(CAPTCHA), ms(0)), ("wikipedia", json(WIKI), ms(0))]);
    let mut c = cfg();
    c.cache_cap = 0; // so the second call really runs
    let meta = Meta::new(fake.clone(), c);
    let first = meta.search("q", 5, &names(&["duckduckgo", "wikipedia"])).await;
    assert_eq!(status(&first, "duckduckgo").status, "challenge");
    assert_eq!(fake.calls(), 2);
    let second = meta.search("q", 5, &names(&["duckduckgo", "wikipedia"])).await;
    assert_eq!(status(&second, "duckduckgo").status, "skipped");
    assert!(status(&second, "duckduckgo").detail.as_deref().unwrap().contains("resting"));
    assert_eq!(fake.calls(), 3, "only wikipedia was asked the second time");
    assert!(second.hits.iter().any(|h| h.url.contains("wikipedia.org")), "the healthy engine still answers: {:?}", second.hits);
}

#[tokio::test]
async fn a_429_rests_for_the_retry_after_the_engine_gave() {
    let mut r429 = raw(429, "text/html", "slow down");
    r429.retry_after = Some(2);
    let fake = Fake::new(vec![("duckduckgo", Ok(r429), ms(0))]);
    let mut c = cfg();
    c.cache_cap = 0;
    let meta = Meta::new(fake.clone(), c);
    let first = meta.search("q", 5, &names(&["duckduckgo"])).await;
    assert_eq!(status(&first, "duckduckgo").status, "rate_limited");
    let again = meta.search("q", 5, &names(&["duckduckgo"])).await;
    assert_eq!(status(&again, "duckduckgo").status, "skipped");
    assert!(status(&again, "duckduckgo").detail.as_deref().unwrap().contains("resting"));
    assert_eq!(fake.calls(), 1);
}

#[tokio::test]
async fn repeated_transient_failures_rest_the_engine_but_a_success_resets_the_count() {
    let ok = page(&[("https://a.test/1", "A")]);
    let flaky = Fake::new(vec![("duckduckgo", Err("connection reset".into()), ms(0))]);
    let mut c = cfg();
    c.cache_cap = 0;
    c.transient_limit = 2;
    let meta = Meta::new(flaky.clone(), c.clone());
    for _ in 0..2 {
        let r = meta.search("q", 5, &names(&["duckduckgo"])).await;
        assert_eq!(status(&r, "duckduckgo").status, "transient");
    }
    let third = meta.search("q", 5, &names(&["duckduckgo"])).await;
    assert_eq!(status(&third, "duckduckgo").status, "skipped", "rested after two failures in a row");
    assert_eq!(flaky.calls(), 2);

    // A success in between keeps the engine in service.
    let alt = Fake::new(vec![("duckduckgo", html(&ok), ms(0))]);
    let m2 = Meta::new(alt, c);
    for _ in 0..4 {
        assert_eq!(status(&m2.search("q", 5, &names(&["duckduckgo"])).await, "duckduckgo").status, "ok");
    }
}

#[tokio::test]
async fn a_repeat_is_served_from_the_cache_and_an_empty_answer_is_not_cached() {
    let ok = page(&[("https://a.test/1", "A")]);
    let fake = Fake::new(vec![("duckduckgo", html(&ok), ms(0)), ("bing", html("<html><body></body></html>"), ms(0))]);
    let meta = Meta::new(fake.clone(), cfg());
    let a = meta.search("rust", 5, &names(&["duckduckgo"])).await;
    let b = meta.search("rust", 5, &names(&["duckduckgo"])).await;
    assert!(!a.cached && b.cached);
    assert_eq!(a.hits, b.hits);
    assert_eq!(fake.calls(), 1);
    // The same query with another engine set is another question.
    let _ = meta.search("rust", 5, &names(&["duckduckgo", "bing"])).await;
    assert_eq!(fake.calls(), 3);
    // An engine that finds nothing: reported as empty, and nothing is cached for it.
    let e1 = meta.search("zzz", 5, &names(&["bing"])).await;
    let e2 = meta.search("zzz", 5, &names(&["bing"])).await;
    assert_eq!(status(&e1, "bing").status, "empty");
    assert!(!e2.cached);
}

#[tokio::test]
async fn the_cache_is_bounded() {
    let ok = page(&[("https://a.test/1", "A")]);
    let fake = Fake::new(vec![("duckduckgo", html(&ok), ms(0))]);
    let mut c = cfg();
    c.cache_cap = 2;
    let meta = Meta::new(fake.clone(), c);
    for q in ["one", "two", "three"] {
        meta.search(q, 5, &names(&["duckduckgo"])).await;
    }
    assert_eq!(fake.calls(), 3);
    assert!(!meta.search("one", 5, &names(&["duckduckgo"])).await.cached, "the oldest entry was evicted");
    assert!(meta.search("three", 5, &names(&["duckduckgo"])).await.cached);
}

#[tokio::test]
async fn unknown_engines_and_bad_queries_are_reported_not_fatal() {
    let fake = Fake::new(vec![]);
    let meta = Meta::new(fake.clone(), cfg());
    let r = meta.search("q", 5, &names(&["nonesuch"])).await;
    assert_eq!(status(&r, "nonesuch").status, "unknown_engine");
    assert!(r.hits.is_empty());
    assert_eq!(fake.calls(), 0);
    for q in ["", "   ", &"x".repeat(MAX_QUERY + 1)] {
        let r = meta.search(q, 5, &names(&["duckduckgo"])).await;
        assert_eq!(status(&r, "duckduckgo").status, "skipped");
    }
    assert_eq!(fake.calls(), 0);
}

#[tokio::test]
async fn the_query_is_encoded_into_the_request_not_spliced_into_it() {
    let fake = Fake::new(vec![("duckduckgo", html(&page(&[("https://a.test/1", "A")])), ms(0))]);
    let meta = Meta::new(fake.clone(), cfg());
    meta.search("a&b=c d/é#x", 5, &names(&["duckduckgo"])).await;
    let seen = lock(&fake.seen).clone();
    assert_eq!(seen, ["https://html.duckduckgo.com/html/?q=a%26b%3Dc+d%2F%C3%A9%23x"]);
}

#[test]
fn every_engine_has_a_request_and_the_json_ones_are_marked_api() {
    for e in ["bing", "duckduckgo", "google", "ecosia", "yandex", "baidu"] {
        assert_eq!(request(e, "q", 10).unwrap().1, Kind::Html, "{e}");
    }
    for e in ["wikipedia", "openalex", "arxiv", "hn", "crossref"] {
        assert_eq!(request(e, "q", 10).unwrap().1, Kind::Api, "{e}");
    }
    assert!(request("altavista", "q", 10).is_none());
}

#[test]
fn outcome_labels_are_snake_case() {
    assert_eq!(outcome_label(Outcome::RateLimited), "rate_limited");
    assert_eq!(outcome_label(Outcome::Challenge), "challenge");
    assert_eq!(outcome_label(Outcome::ExtractionInvalid), "extraction_invalid");
}
