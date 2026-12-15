use super::{host::HostService, http};
use crate::http_header::header_value;
use crate::{
    fetch::{FetchBackend, FetchOptions, FetchResponse},
    iotadb::{IotadbClient, PostingClient},
    router::{Method, Request, StatusCode},
};
use std::{
    pin::Pin,
    sync::{
        atomic::{AtomicUsize, Ordering},
        Arc,
    },
};

struct Fixture {
    calls: AtomicUsize,
}
impl Fixture {
    fn new() -> Self {
        Self {
            calls: AtomicUsize::new(0),
        }
    }
}
impl FetchBackend for Fixture {
    fn fetch<'a>(
        &'a self,
        url: &'a str,
        options: &'a FetchOptions,
    ) -> Pin<Box<dyn std::future::Future<Output = Result<FetchResponse, String>> + Send + 'a>> {
        self.calls.fetch_add(1, Ordering::Relaxed);
        Box::pin(async move {
            let body = if url.contains("wikipedia.org") {
                r#"{"query":{"search":[{"title":"Rust language","snippet":"rust compiler language","pageid":1},{"title":"Rust runtime","snippet":"rust runtime","pageid":2}]}}"#
            } else if url == "https://fixture.example/article" {
                if options.rate_limit_ms == 0 {
                    return Err("crawl robots gate was not enabled".into());
                }
                "<html><title>Rust local corpus</title><main><h1>Rust local corpus</h1><p>Rust compiler ownership guarantees memory safety. A durable local corpus document about the Rust language and runtime.</p></main></html>"
            } else {
                return Err("fixture has no route".into());
            };
            Ok(FetchResponse {
                status: 200,
                headers: vec![("content-type".into(), "text/html".into())],
                body: body.as_bytes().to_vec(),
            })
        })
    }
}
fn service(http: &str, resp: &str, scope: &str) -> Arc<HostService<Fixture>> {
    Arc::new(
        HostService::new(
            Arc::new(Fixture::new()),
            Arc::new(PostingClient::new(http)),
            Arc::new(IotadbClient::new(resp)),
            scope.into(),
            vec!["wikipedia".into()],
            "",
        )
        .unwrap(),
    )
}
const TOKEN: &str = "01234567890123456789012345678901";
fn request(path: &str, body: &str, auth: bool) -> Request {
    let r = Request::new(Method::POST, path.parse().unwrap()).with_body(body.as_bytes());
    if auth {
        r.with_header("authorization", header_value(&format!("Bearer {TOKEN}")))
    } else {
        r
    }
}
#[tokio::test]
async fn unauthorized_and_scope_or_byok_injection_never_reach_storage_or_network() {
    let s = service("127.0.0.1:1", "127.0.0.1:1", "fixed");
    let r = http::router(s.clone(), TOKEN.into()).unwrap();
    assert_eq!(
        r.handle(request("/v1/search", r#"{"q":"rust"}"#, false))
            .await
            .status(),
        StatusCode::UNAUTHORIZED
    );
    for b in [
        r#"{"q":"rust","scope":"victim"}"#,
        r#"{"q":"rust","external":["google"]}"#,
    ] {
        assert_eq!(
            r.handle(request("/v1/search", b, true)).await.status(),
            StatusCode::BAD_REQUEST
        );
    }
    assert_eq!(s.fetcher.calls.load(Ordering::Relaxed), 0);
}
#[tokio::test]
async fn unavailable_store_is_not_a_successful_empty_search() {
    let s = service("127.0.0.1:1", "127.0.0.1:1", "fixed");
    let r = http::router(s.clone(), TOKEN.into()).unwrap();
    assert_eq!(
        r.handle(request("/v1/search", r#"{"q":"rust"}"#, true))
            .await
            .status(),
        StatusCode::SERVICE_UNAVAILABLE
    );
    assert_eq!(s.fetcher.calls.load(Ordering::Relaxed), 0);
}
async fn restart_scenario(durable: bool) {
    use crate::iotadb::test_server::{live_dir, Server};
    let dir = live_dir(if durable { "core-durable" } else { "core-ram" });
    let s1 = Server::start(durable.then_some(dir.as_path())).await;
    let a = service(&s1.http_addr, &s1.addr, "owner-a");
    a.ready().await.unwrap();
    let r = http::router(a.clone(), TOKEN.into()).unwrap();
    let crawled = r
        .handle(request(
            "/v1/crawl",
            r#"{"url":"https://fixture.example/article","max_pages":1,"max_depth":0}"#,
            true,
        ))
        .await;
    assert_eq!(crawled.status(), StatusCode::OK);
    let crawl: serde_json::Value = serde_json::from_slice(&crawled.bytes().await).unwrap();
    assert_eq!(crawl["indexed"], 1);
    let before = a.search("rust compiler", 10).await.unwrap();
    assert!(!before.cached);
    assert!(before
        .results
        .iter()
        .any(|r| r.url == "https://fixture.example/article"));
    assert!(!before.results.iter().all(|r| r.engine == "webfold-index"));
    assert!(
        before
            .results
            .iter()
            .take(2)
            .any(|r| r.url == "https://fixture.example/article"),
        "best corpus hit must compete with the best independent web vote"
    );
    let calls = a.fetcher.calls.load(Ordering::Relaxed);
    assert!(a.search("rust compiler", 10).await.unwrap().cached);
    assert_eq!(
        calls,
        a.fetcher.calls.load(Ordering::Relaxed),
        "cache hit must not issue upstream requests"
    );
    let b = service(&s1.http_addr, &s1.addr, "owner-b");
    assert!(
        b.corpus
            .search("rust compiler", 10)
            .await
            .unwrap()
            .is_empty(),
        "scope isolation"
    );
    assert!(
        !b.search("rust compiler", 10).await.unwrap().cached,
        "cache scope isolation"
    );
    let private = super::SearchResult {
        url: "https://private.example/paid".into(),
        title: "Paid result".into(),
        snippet: "Customer-owned".into(),
        engine: "private-google".into(),
        score: 1.0,
        freshness_secs: None,
    };
    let core = super::search_tiers(
        a.fetcher.clone(),
        &super::meta::MetaSearch::new(super::meta::MetaPolicy::default(), &Default::default()),
        &[],
        &Default::default(),
        "rust compiler",
        10,
        &a.corpus,
        None,
        Some(vec![private]),
        async { Vec::new() },
    )
    .await
    .unwrap();
    assert!(
        core.operator_results.is_empty(),
        "private results must never enter public writeback"
    );
    assert!(core
        .ranked("rust compiler", 10)
        .iter()
        .any(|r| r.url == "https://private.example/paid"));
    drop(r);
    drop(a);
    drop(b);
    s1.crash();
    let s2 = Server::start(durable.then_some(dir.as_path())).await;
    let after = service(&s2.http_addr, &s2.addr, "owner-a");
    let hits = after.corpus.search("rust compiler", 10).await.unwrap();
    let answer = after.search("rust compiler", 10).await.unwrap();
    assert_eq!(
        !hits.is_empty(),
        durable,
        "posting persistence across SIGKILL"
    );
    assert_eq!(
        answer.cached, durable,
        "RESP cache persistence across SIGKILL"
    );
    if durable {
        assert_eq!(after.fetcher.calls.load(Ordering::Relaxed), 0);
        assert_eq!(
            serde_json::to_value(before.results).unwrap(),
            serde_json::to_value(answer.results).unwrap()
        );
    }
    s2.crash();
}
#[tokio::test]
#[ignore = "requires IOTADB_SERVER_BIN with durable posting face"]
async fn live_selfhost_survives_sigkill_and_separates_scopes() {
    restart_scenario(true).await;
}
#[tokio::test]
#[ignore = "requires IOTADB_SERVER_BIN; negative durability control"]
async fn live_ram_control_loses_the_same_corpus_and_cache() {
    restart_scenario(false).await;
}
