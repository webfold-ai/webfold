//! B3 MCP delivery: the actual `tools/call` dispatcher routes `scrape_page` through
//! the acquisition coordinator, and a direct-fetch route is refused by the same test.
//!
//! Every case drives `webfold::mcp::ToolSession::dispatch_line` with a real JSON-RPC
//! `tools/call` line over a hermetic `FetchBackend`, so the code under test is the
//! dispatcher the stdio server uses, not a re-implementation of a tool call.

#![cfg(feature = "native")]

use std::{
    future::Future,
    pin::Pin,
    sync::{Arc, Mutex},
    time::Duration,
};
use webfold::fetch::{FetchBackend, FetchOptions, FetchResponse, FetchedResponse};

const PAGE_URL: &str = "https://www.dashdoc.eu/api/v4/docs/#tag/Transports/operation/readTransport";
const PAGE_REQUEST_URL: &str = "https://www.dashdoc.eu/api/v4/docs/";
const PAGE_FINAL_URL: &str = "https://www.dashdoc.eu/api/v4/docs/index.html";
const SPEC_URL: &str = "https://www.dashdoc.eu/openapi.json";
const SPEC: &str = r##"{
  "openapi":"3.0.3",
  "paths":{
    "/transports/{uid}/":{
      "get":{
        "operationId":"readTransport",
        "tags":["Transports"],
        "summary":"Read a transport",
        "responses":{"200":{"description":"The transport"}}
      }
    },
    "/unrelated":{
      "get":{"operationId":"otherOperation","tags":["Other"],"summary":"Never include this summary","responses":{"200":{"description":"OK"}}}
    }
  }
}"##;

#[derive(Clone)]
struct RecordingBackend {
    requests: Arc<Mutex<Vec<String>>>,
    delay: Option<Duration>,
}

impl RecordingBackend {
    fn new() -> Self {
        Self {
            requests: Arc::new(Mutex::new(Vec::new())),
            delay: None,
        }
    }

    fn slow() -> Self {
        Self {
            requests: Arc::new(Mutex::new(Vec::new())),
            delay: Some(Duration::from_millis(1500)),
        }
    }

    fn paths(&self) -> Vec<String> {
        self.requests.lock().unwrap().clone()
    }
}

impl FetchBackend for RecordingBackend {
    fn fetch<'a>(
        &'a self,
        url: &'a str,
        _options: &'a FetchOptions,
    ) -> Pin<Box<dyn Future<Output = Result<FetchResponse, String>> + Send + 'a>> {
        Box::pin(async move {
            if let Some(delay) = self.delay {
                tokio::time::sleep(delay).await;
            }
            document(url)
        })
    }

    fn fetch_with_metadata<'a>(
        &'a self,
        url: &'a str,
        options: &'a FetchOptions,
    ) -> Pin<Box<dyn Future<Output = Result<FetchedResponse, String>> + Send + 'a>> {
        Box::pin(async move {
            self.requests.lock().unwrap().push(url.to_string());
            if let Some(delay) = self.delay {
                tokio::time::sleep(delay).await;
            }
            let response = FetchBackend::fetch(self, url, options).await?;
            Ok(FetchedResponse {
                response,
                effective_url: Some(match url {
                    PAGE_REQUEST_URL => PAGE_FINAL_URL.to_string(),
                    other => other.to_string(),
                }),
                protocol: None,
                ttfb_ms: None,
            })
        })
    }
}

fn document(url: &str) -> Result<FetchResponse, String> {
    // The fragment-bearing URL is served here only so a mutant that bypasses the
    // coordinator fetches successfully and fails on the *coordinator outcome*
    // assertion, instead of dying on this backend's own refusal. The green path's
    // `backend.paths()` assertion still requires the fragment to be stripped.
    if url == PAGE_REQUEST_URL || url == PAGE_URL {
        Ok(FetchResponse {
            status: 200,
            headers: vec![("content-type".to_string(), "text/html".to_string())],
            body: b"<html><body><redoc spec-url='/openapi.json'></redoc></body></html>".to_vec(),
        })
    } else if url == SPEC_URL {
        Ok(FetchResponse {
            status: 200,
            headers: vec![("content-type".to_string(), "application/json".to_string())],
            body: SPEC.as_bytes().to_vec(),
        })
    } else {
        Err(format!("unexpected MCP acquisition request: {url}"))
    }
}

/// One `tools/call` line through the real dispatcher, returning the response line.
async fn call(backend: RecordingBackend, arguments: &str) -> String {
    let backend: Arc<dyn FetchBackend> = Arc::new(backend);
    let session = webfold::mcp::ToolSession::new(backend);
    let sink: Arc<Mutex<dyn std::io::Write + Send>> = Arc::new(Mutex::new(Vec::new()));
    let line = format!(
        r#"{{"jsonrpc":"2.0","id":1,"method":"tools/call","params":{{"name":"scrape_page","arguments":{arguments}}}}}"#
    );
    session
        .dispatch_line(&line, sink)
        .await
        .expect("a tools/call request always has a response")
}

#[tokio::test]
async fn actual_mcp_dispatcher_acquires_the_coordinator_selected_operation() {
    let backend = RecordingBackend::new();
    let response = call(
        backend.clone(),
        &format!(r#"{{"url":"{PAGE_URL}","action_budget":2}}"#),
    )
    .await;

    assert!(
        !response.contains("\"error\""),
        "MCP scrape_page refused the requested operation: {response}"
    );
    let result: serde_json::Value = serde_json::from_str(&response).expect("JSON-RPC result");
    assert_eq!(result["id"], 1);
    let body = &result["result"];

    // The outcome the coordinator selected, not a default conversion.
    assert_eq!(
        body["strategy"], "openapi_then_dom_navigation",
        "dispatcher bypassed the coordinator selection"
    );
    assert_eq!(
        body["selected_operation"]["operation_id"], "readTransport",
        "dispatcher bypassed the coordinator selection"
    );
    assert_eq!(
        body["selected_operation"]["tag"], "Transports",
        "dispatcher bypassed the coordinator selection"
    );
    assert_eq!(
        body["selected_operation"]["method"], "GET",
        "dispatcher bypassed the coordinator selection"
    );
    assert_eq!(
        body["selected_operation"]["path"], "/transports/{uid}/",
        "dispatcher bypassed the coordinator selection"
    );

    // The acquisition options reached the coordinator: two actions spent, none left.
    assert_eq!(
        body["action_budget"], 2,
        "dispatcher bypassed the coordinator options"
    );
    assert_eq!(
        body["actions_remaining"], 0,
        "dispatcher bypassed the coordinator options"
    );

    // The backend-observed final URL, not the requested one.
    assert_eq!(
        body["url"], PAGE_URL,
        "dispatcher bypassed the coordinator outcome"
    );
    assert_eq!(
        body["resolved_url"], PAGE_FINAL_URL,
        "dispatcher bypassed the coordinator outcome"
    );

    let markdown = body["markdown"].as_str().expect("markdown string");
    assert!(
        markdown.contains("GET /transports/{uid}/") && markdown.contains("readTransport"),
        "MCP dispatcher did not recover the requested operation: {markdown}"
    );
    assert!(
        !markdown.contains("Never include this summary"),
        "MCP dispatcher rendered an unselected operation: {markdown}"
    );

    // Exactly the initial page and its selected specification: no headless fallback and
    // no refetch of the page. A direct fetch/render of the page alone cannot produce this pair.
    assert_eq!(
        backend.paths(),
        [PAGE_REQUEST_URL.to_string(), SPEC_URL.to_string()],
        "dispatcher bypassed the coordinator request plan"
    );
}

#[tokio::test]
async fn actual_mcp_dispatcher_options_refuse_before_any_request() {
    let backend = RecordingBackend::new();
    let refused = call(
        backend.clone(),
        &format!(r#"{{"url":"{PAGE_URL}","action_budget":0}}"#),
    )
    .await;
    assert!(
        refused.contains("budget exhausted"),
        "dispatcher bypassed the coordinator options: a zero action budget did not refuse: {refused}"
    );
    assert!(
        backend.paths().is_empty(),
        "dispatcher bypassed the coordinator options: a zero action budget reached the backend"
    );

    let backend = RecordingBackend::slow();
    let late = call(
        backend.clone(),
        &format!(r#"{{"url":"{PAGE_URL}","action_budget":2,"timeout_seconds":1}}"#),
    )
    .await;
    assert!(
        late.contains("deadline exhausted"),
        "dispatcher bypassed the coordinator options: the deadline did not bound the dispatcher: {late}"
    );
    assert_eq!(
        backend.paths(),
        [PAGE_REQUEST_URL.to_string()],
        "the deadline must abandon the in-flight acquisition before the specification fetch"
    );
}

#[tokio::test]
async fn actual_mcp_dispatcher_rejects_an_unusable_action_budget() {
    for arguments in [
        format!(r#"{{"url":"{PAGE_URL}","action_budget":-1}}"#),
        format!(r#"{{"url":"{PAGE_URL}","action_budget":1.5}}"#),
        format!(r#"{{"url":"{PAGE_URL}","timeout_seconds":0}}"#),
    ] {
        let backend = RecordingBackend::new();
        let response = call(backend.clone(), &arguments).await;
        assert!(
            response.contains("\"error\""),
            "an unusable acquisition option was accepted: {arguments} -> {response}"
        );
        assert!(
            backend.paths().is_empty(),
            "an unusable acquisition option reached the backend: {arguments}"
        );
    }
}
