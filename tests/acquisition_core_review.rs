#![cfg(feature = "native")]

use std::{
    future::Future,
    pin::Pin,
    sync::{Arc, Mutex},
};
use webfold::{FetchBackend, FetchOptions, FetchResponse, Webfold};

const PAGE_URL: &str = "https://example.com/docs#tag/Things/operation/readThing";
const PAGE_REQUEST_URL: &str = "https://example.com/docs";
const SHELL: &[u8] = b"<html><body><redoc spec-url='/openapi.json'></redoc></body></html>";
const INVALID_POINTER_SHELL: &[u8] =
    b"<html><body><redoc spec-url='https://attacker.example/openapi.json'></redoc></body></html>";
const MALFORMED_POINTER_SHELL: &[u8] =
    b"<html><body><redoc spec-url='/openapi.json?unexpected=1'></redoc></body></html>";
const NO_POINTER_PAGE: &[u8] = b"<html><body><main><h1>Ordinary page</h1><p>Readable content without an optional specification pointer.</p></main></body></html>";
const SPEC: &[u8] = br#"{
  "openapi":"3.0.3",
  "paths":{"/things/{id}":{"get":{"operationId":"readThing","tags":["Things"],"summary":"Read one thing","responses":{"200":{"description":"OK"}}}}}
}"#;

#[derive(Clone)]
struct RecordingBackend {
    requests: Arc<Mutex<Vec<String>>>,
    page_body: &'static [u8],
}

impl Default for RecordingBackend {
    fn default() -> Self {
        Self::with_page_body(SHELL)
    }
}

impl FetchBackend for RecordingBackend {
    fn fetch<'a>(
        &'a self,
        url: &'a str,
        _options: &'a FetchOptions,
    ) -> Pin<Box<dyn Future<Output = Result<FetchResponse, String>> + Send + 'a>> {
        Box::pin(async move {
            self.requests.lock().unwrap().push(url.to_string());
            let (body, headers) = if url == PAGE_REQUEST_URL {
                (self.page_body.to_vec(), Vec::new())
            } else if url == "https://example.com/openapi.json" {
                (
                    SPEC.to_vec(),
                    vec![("content-type".to_string(), "application/json".to_string())],
                )
            } else {
                return Err(format!("unexpected fetch: {url}"));
            };
            Ok(FetchResponse {
                status: 200,
                headers,
                body,
            })
        })
    }
}

impl RecordingBackend {
    fn with_page_body(page_body: &'static [u8]) -> Self {
        Self {
            requests: Arc::new(Mutex::new(Vec::new())),
            page_body,
        }
    }
}

#[tokio::test]
async fn action_budget_bounds_initial_and_selected_operation_fetches() {
    let backend = RecordingBackend::default();
    let webfold = Webfold::new(backend.clone());

    let zero = webfold.scrape_tiered_with_budget(PAGE_URL, 0).await;
    assert!(zero
        .unwrap_err()
        .contains("acquisition action budget exhausted"));
    assert!(
        backend.requests.lock().unwrap().is_empty(),
        "zero budget must refuse before the initial backend fetch"
    );

    let one = webfold.scrape_tiered_with_budget(PAGE_URL, 1).await;
    assert!(
        one.is_err(),
        "secondary budget guard allowed an unreserved specification fetch"
    );
    let error = one.unwrap_err();
    assert!(
        error.contains("acquisition action budget exhausted"),
        "unexpected budget-one result: {error}"
    );
    assert_eq!(
        backend.requests.lock().unwrap().as_slice(),
        &[PAGE_REQUEST_URL.to_string()]
    );

    backend.requests.lock().unwrap().clear();
    let two = webfold
        .scrape_tiered_with_budget(PAGE_URL, 2)
        .await
        .expect("budget two permits the selected operation document");
    assert!(two.contains("GET /things/{id}"), "{two}");
    assert!(two.contains("readThing"), "{two}");
    assert_eq!(
        backend.requests.lock().unwrap().as_slice(),
        &[
            PAGE_REQUEST_URL.to_string(),
            "https://example.com/openapi.json".to_string()
        ]
    );
}

#[derive(Clone)]
struct FallbackBackend {
    requests: Arc<Mutex<Vec<String>>>,
    response: FetchResponse,
}

impl FetchBackend for FallbackBackend {
    fn fetch<'a>(
        &'a self,
        url: &'a str,
        _options: &'a FetchOptions,
    ) -> Pin<Box<dyn Future<Output = Result<FetchResponse, String>> + Send + 'a>> {
        Box::pin(async move {
            self.requests.lock().unwrap().push(url.to_string());
            Ok(self.response.clone())
        })
    }
}

async fn assert_fallback_refuses_at_budget_one(
    status: u16,
    headers: Vec<(String, String)>,
    body: &[u8],
    assertion_context: &str,
) {
    // Port zero is accepted by the fake initial backend. If a fallback guard
    // regresses, the real headless route fails locally before any external access.
    let url = "http://127.0.0.1:0/acquisition-fallback";
    let backend = FallbackBackend {
        requests: Arc::new(Mutex::new(Vec::new())),
        response: FetchResponse {
            status,
            headers,
            body: body.to_vec(),
        },
    };
    let webfold = Webfold::new(backend.clone());
    let error = webfold.scrape_tiered_with_budget(url, 1).await.unwrap_err();
    assert!(
        error.contains("acquisition action budget exhausted"),
        "{assertion_context}: {error}"
    );
    assert_eq!(
        backend.requests.lock().unwrap().as_slice(),
        &[url.to_string()]
    );
}

#[tokio::test]
async fn empty_fallback_budget_one_refuses_before_headless_navigation() {
    assert_fallback_refuses_at_budget_one(
        200,
        Vec::new(),
        b"<html><body></body></html>",
        "empty fallback navigation bypassed exhausted action budget",
    )
    .await;
}

#[tokio::test]
async fn blocked_fallback_budget_one_refuses_before_headless_navigation() {
    assert_fallback_refuses_at_budget_one(
        403,
        vec![("cf-mitigated".to_string(), "challenge".to_string())],
        b"<html><body></body></html>",
        "blocked fallback navigation bypassed exhausted action budget",
    )
    .await;
}

#[tokio::test]
async fn invalid_redoc_pointer_fails_before_a_secondary_fetch() {
    let backend = RecordingBackend::with_page_body(INVALID_POINTER_SHELL);
    let webfold = Webfold::new(backend.clone());

    let error = webfold
        .scrape_tiered_with_budget(PAGE_URL, 2)
        .await
        .unwrap_err();
    assert!(error.contains("must remain on the page origin"), "{error}");
    assert_eq!(
        backend.requests.lock().unwrap().as_slice(),
        &[PAGE_REQUEST_URL.to_string()]
    );
}

#[tokio::test]
async fn absent_pointer_does_not_trigger_an_optional_fetch() {
    let backend = RecordingBackend::with_page_body(NO_POINTER_PAGE);
    let webfold = Webfold::new(backend.clone());

    let markdown = webfold
        .scrape_tiered_with_budget(PAGE_URL, 1)
        .await
        .expect("clean page without a specification pointer uses its first fetch");
    assert!(markdown.contains("Ordinary page"), "{markdown}");
    assert_eq!(
        backend.requests.lock().unwrap().as_slice(),
        &[PAGE_REQUEST_URL.to_string()]
    );
}

#[tokio::test]
async fn malformed_pointer_fails_before_a_secondary_fetch() {
    let backend = RecordingBackend::with_page_body(MALFORMED_POINTER_SHELL);
    let webfold = Webfold::new(backend.clone());

    let error = webfold
        .scrape_tiered_with_budget(PAGE_URL, 2)
        .await
        .unwrap_err();
    assert!(error.contains("invalid path or query/fragment"), "{error}");
    assert_eq!(
        backend.requests.lock().unwrap().as_slice(),
        &[PAGE_REQUEST_URL.to_string()]
    );
}

#[test]
fn scalar_budget_kernels_preserve_unspent_and_unauthorized_budget() {
    use webfold::acquisition::core::{action_eligible, reserve_action};

    // No recognized pointer means no authority to spend an optional-action unit.
    let no_pointer = false;
    assert!(!action_eligible(1, no_pointer));
    assert_eq!(reserve_action(1, no_pointer), 1);
    assert!(!action_eligible(0, true));
    assert!(!action_eligible(2, false));
    assert!(action_eligible(1, true));
    assert_eq!(reserve_action(0, true), 0);
    assert_eq!(reserve_action(2, false), 2);
    assert_eq!(reserve_action(2, true), 1);
}
