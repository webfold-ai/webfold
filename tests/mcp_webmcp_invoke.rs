//! The MCP `webmcp_invoke` tool through the real JSON-RPC dispatcher
//! (`webfold::mcp::ToolSession::dispatch_line`). The page comes from an in-memory backend; the
//! form's submission goes to a loopback fixture server that records the request it receives.

#[path = "common/mod.rs"]
mod common;

use std::future::Future;
use std::pin::Pin;
use std::sync::{Arc, Mutex};

use webfold::fetch::{FetchBackend, FetchOptions, FetchResponse};

const PAGE_URL: &str = "https://shop.test/catalogue/";

/// Serves one page whose search form submits to `action` (the loopback fixture).
struct Shop {
    action: String,
}

impl FetchBackend for Shop {
    fn fetch<'a>(
        &'a self,
        url: &'a str,
        _options: &'a FetchOptions,
    ) -> Pin<Box<dyn Future<Output = Result<FetchResponse, String>> + Send + 'a>> {
        Box::pin(async move {
            if url != PAGE_URL {
                return Err(format!("unexpected request: {url}"));
            }
            let html = format!(
                r#"<html><body>
                    <form toolname="search_products" tooldescription="Search the catalogue" action="{}" method="get">
                      <label for="q">Search term</label><input id="q" name="q" required>
                      <select name="sort"><option value="price">Price</option><option value="new">Newest</option></select>
                    </form></body></html>"#,
                self.action
            );
            Ok(FetchResponse {
                status: 200,
                headers: vec![("content-type".into(), "text/html".into())],
                body: html.into_bytes(),
            })
        })
    }
}

async fn rpc(backend: Arc<dyn FetchBackend>, line: &str) -> serde_json::Value {
    let session = webfold::mcp::ToolSession::new(backend);
    let sink: Arc<Mutex<dyn std::io::Write + Send>> = Arc::new(Mutex::new(Vec::new()));
    let response = session
        .dispatch_line(line, sink)
        .await
        .expect("a request with an id has a response");
    serde_json::from_str(&response).expect("response is JSON")
}

fn invoke(id: u32, arguments: &str) -> String {
    format!(
        r#"{{"jsonrpc":"2.0","id":{id},"method":"tools/call","params":{{"name":"webmcp_invoke","arguments":{arguments}}}}}"#
    )
}

#[tokio::test(flavor = "multi_thread")]
async fn webmcp_invoke_is_listed_on_the_dispatcher() {
    let backend: Arc<dyn FetchBackend> = Arc::new(Shop {
        action: "http://127.0.0.1:9/search".into(),
    });
    let list = rpc(backend, r#"{"jsonrpc":"2.0","id":1,"method":"tools/list"}"#).await;
    let names: Vec<&str> = list["result"]["tools"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|tool| tool["name"].as_str())
        .collect();
    assert!(names.contains(&"webmcp_invoke"), "{names:?}");
}

#[tokio::test(flavor = "multi_thread")]
async fn webmcp_invoke_submits_the_form_and_returns_the_resulting_page() {
    let fixture = common::fixture(vec![(
        "/search",
        "text/html",
        "<html><body><main>Results for kettle</main></body></html>".to_string(),
    )]);
    let backend: Arc<dyn FetchBackend> = Arc::new(Shop {
        action: format!("{}/search", fixture.base),
    });
    let response = rpc(
        backend,
        &invoke(
            2,
            &format!(
                r#"{{"url":"{PAGE_URL}","tool":"search_products","input":{{"q":"red kettle","sort":"new"}}}}"#
            ),
        ),
    )
    .await;

    let result = &response["result"];
    assert_eq!(result["submitted"], true, "{response}");
    assert_eq!(result["method"], "GET");
    assert_eq!(result["status"], 200);
    assert_eq!(
        result["url"],
        format!("{}/search?q=red+kettle&sort=new", fixture.base)
    );
    assert!(result["markdown"]
        .as_str()
        .unwrap()
        .contains("Results for kettle"));
    let heads = fixture.requests.lock().unwrap().clone();
    assert!(
        heads
            .last()
            .unwrap()
            .starts_with("GET /search?q=red+kettle&sort=new HTTP/1.1"),
        "{heads:?}"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn webmcp_invoke_without_submit_leaves_the_page_and_sends_nothing() {
    let fixture = common::fixture(vec![("/search", "text/html", "<html></html>".to_string())]);
    let backend: Arc<dyn FetchBackend> = Arc::new(Shop {
        action: format!("{}/search", fixture.base),
    });
    let response = rpc(
        backend,
        &invoke(
            3,
            &format!(
                r#"{{"url":"{PAGE_URL}","tool":"search_products","input":{{"q":"tea"}},"submit":false}}"#
            ),
        ),
    )
    .await;

    assert_eq!(response["result"]["submitted"], false, "{response}");
    assert!(fixture.requests.lock().unwrap().is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn webmcp_invoke_refuses_an_input_the_form_rejects() {
    let backend: Arc<dyn FetchBackend> = Arc::new(Shop {
        action: "http://127.0.0.1:9/search".into(),
    });
    let response = rpc(
        backend,
        &invoke(
            4,
            &format!(
                r#"{{"url":"{PAGE_URL}","tool":"search_products","input":{{"sort":"cheapest"}}}}"#
            ),
        ),
    )
    .await;

    let message = response["error"]["message"].as_str().unwrap();
    assert!(message.contains("does not satisfy"), "{message}");
}

/// A page whose script registers an imperative tool through `navigator.modelContext`.
struct Imperative;

impl FetchBackend for Imperative {
    fn fetch<'a>(
        &'a self,
        url: &'a str,
        _options: &'a FetchOptions,
    ) -> Pin<Box<dyn Future<Output = Result<FetchResponse, String>> + Send + 'a>> {
        Box::pin(async move {
            if url != PAGE_URL {
                return Err(format!("unexpected request: {url}"));
            }
            let html = r#"<html><body><main id="out">idle</main>
                <script>navigator.modelContext.registerTool({name: "greet", description: "Greet",
                    inputSchema: {type: "object", properties: {who: {type: "string"}}},
                    execute: async (input) => "hello " + input.who})</script></body></html>"#;
            Ok(FetchResponse {
                status: 200,
                headers: vec![("content-type".into(), "text/html".into())],
                body: html.as_bytes().to_vec(),
            })
        })
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn webmcp_invoke_calls_an_imperative_tool_the_page_registered() {
    let backend: Arc<dyn FetchBackend> = Arc::new(Imperative);
    let response = rpc(
        backend,
        &invoke(
            5,
            &format!(r#"{{"url":"{PAGE_URL}","tool":"greet","input":{{"who":"ada"}}}}"#),
        ),
    )
    .await;

    assert_eq!(response["result"]["kind"], "imperative", "{response}");
    assert_eq!(response["result"]["result"], "hello ada");
}
