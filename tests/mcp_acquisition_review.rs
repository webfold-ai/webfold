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

/// One `tools/call` line for a named tool through the real dispatcher.
async fn call_tool(backend: RecordingBackend, tool: &str, arguments: &str) -> String {
    let backend: Arc<dyn FetchBackend> = Arc::new(backend);
    let session = webfold::mcp::ToolSession::new(backend);
    let sink: Arc<Mutex<dyn std::io::Write + Send>> = Arc::new(Mutex::new(Vec::new()));
    let line = format!(
        r#"{{"jsonrpc":"2.0","id":1,"method":"tools/call","params":{{"name":"{tool}","arguments":{arguments}}}}}"#
    );
    session
        .dispatch_line(&line, sink)
        .await
        .expect("a tools/call request always has a response")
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

// ---------------------------------------------------------------------------
// Regression: an arm that called `Handle::current().block_on` panicked on every
// invocation.
//
// `handle_tool` is `async`, so it is already running inside a runtime. Asking the
// ambient handle to `block_on` a future there is a nested runtime, and tokio
// panics with "Cannot start a runtime from within a runtime" — verified directly
// during this work, not assumed. Every one of the thirteen arms written that way
// therefore panicked when reached, and no test reached them: this file drove
// `scrape_page`, which goes through the acquisition coordinator rather than a
// fetch arm.
//
// So the test drives a fetch arm by name. A panic inside `dispatch_line` fails
// the test; a JSON-RPC error response would pass it, which is why the assertion
// also checks that the response is a *result* and not an error.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_fetch_arm_runs_inside_the_runtime_without_a_nested_block_on() {
    // The backend answers exactly one URL; anything else is its own refusal, so
    // the test would pass on an error and prove nothing.
    let response = call_tool(
        RecordingBackend::new(),
        "seo_analyze",
        &format!(r#"{{"url":"{PAGE_URL}"}}"#),
    )
    .await;
    assert!(
        !response.contains("\"error\""),
        "a fetch arm must answer, not error: {response}"
    );
    assert!(response.contains("\"result\""), "expected a result: {response}");
}

/// The panic is a property of the *caller's* context too: entering a runtime and
/// then calling `block_on` on the ambient handle panics even outside an async
/// task. This pins that fact so the fix's rationale cannot be quietly reversed on
/// the theory that it only matters in some contexts.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn ambient_handle_block_on_panics_on_a_runtime_worker() {
    // Precisely `handle_tool`'s context: this test body is a task on a runtime
    // worker, and the ambient handle is that runtime's. Blocking the worker on a
    // future is what tokio refuses.
    //
    // Scoped deliberately. An earlier version of this test asserted the same
    // panic from a plain `std::thread` that had merely called `enter()`, and it
    // failed: on a thread the runtime is not actively driving, the ambient
    // `block_on` is allowed. So the panic is about *which thread* the call lands
    // on, not merely about being inside a runtime — and the fix above is correct
    // because `handle_tool` always runs as a task on a worker.
    let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        tokio::runtime::Handle::current().block_on(async { 1u8 })
    }));
    assert!(
        outcome.is_err(),
        "if a runtime worker ever accepts an ambient block_on again, the arms may use one"
    );
}
