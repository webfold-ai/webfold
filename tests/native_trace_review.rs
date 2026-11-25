#![cfg(feature = "native")]

use std::{
    future::Future,
    pin::Pin,
    sync::{Arc, Mutex},
};
use webfold::fetch::FetchedResponse;
use webfold::{FetchBackend, FetchOptions, FetchResponse, Webfold};

const PAGE_URL: &str = "https://www.dashdoc.eu/api/v4/docs/#tag/Transports/operation/readTransport";
const PAGE_REQUEST_URL: &str = "https://www.dashdoc.eu/api/v4/docs/";
const PAGE_EFFECTIVE_URL: &str = "https://www.dashdoc.eu/api/v4/docs/";
const SPEC_URL: &str = "https://www.dashdoc.eu/openapi.json";
const PAGE_BODY: &[u8] = b"<html><body><redoc spec-url='/openapi.json'></redoc></body></html>";
const SPEC_BODY: &[u8] = br#"{"openapi":"3.0.3","paths":{"/transports/{uid}/":{"get":{"operationId":"readTransport","tags":["Transports"],"summary":"Read a transport","responses":{"200":{"description":"OK"}}}},"/unrelated":{"get":{"operationId":"otherOperation","tags":["Other"],"summary":"Never include this summary","responses":{"200":{"description":"OK"}}}}}}"#;

#[derive(Clone)]
struct FixtureBackend {
    calls: Arc<Mutex<Vec<String>>>,
    page_effective_url: Option<String>,
}

impl FixtureBackend {
    fn response(url: &str) -> Result<FetchedResponse, String> {
        let (status, headers, body, effective_url) = if url == PAGE_REQUEST_URL {
            (
                200,
                vec![("content-type".into(), "text/html".into())],
                PAGE_BODY.to_vec(),
                Some(PAGE_EFFECTIVE_URL.to_string()),
            )
        } else if url == SPEC_URL {
            (
                200,
                vec![("content-type".into(), "application/json".into())],
                SPEC_BODY.to_vec(),
                Some(SPEC_URL.to_string()),
            )
        } else {
            return Err(format!("unexpected fixture request: {url}"));
        };
        Ok(FetchedResponse {
            response: FetchResponse {
                status,
                headers,
                body,
            },
            effective_url,
            protocol: None,
            ttfb_ms: None,
        })
    }
}

impl FetchBackend for FixtureBackend {
    fn fetch<'a>(
        &'a self,
        url: &'a str,
        options: &'a FetchOptions,
    ) -> Pin<Box<dyn Future<Output = Result<FetchResponse, String>> + Send + 'a>> {
        Box::pin(async move {
            self.fetch_with_metadata(url, options)
                .await
                .map(|f| f.response)
        })
    }

    fn fetch_with_metadata<'a>(
        &'a self,
        url: &'a str,
        _options: &'a FetchOptions,
    ) -> Pin<Box<dyn Future<Output = Result<FetchedResponse, String>> + Send + 'a>> {
        Box::pin(async move {
            self.calls.lock().unwrap().push(url.to_string());
            let mut response = Self::response(url)?;
            if url == PAGE_REQUEST_URL {
                response.effective_url = self.page_effective_url.clone();
            }
            Ok(response)
        })
    }
}

fn decode_lower_hex(hex: &str) -> Vec<u8> {
    assert_eq!(hex.len() % 2, 0, "hex body must have complete bytes");
    assert!(
        hex.bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b)),
        "hex body must be lowercase hex"
    );
    hex.as_bytes()
        .chunks_exact(2)
        .map(|pair| {
            let digit = |b: u8| {
                if b.is_ascii_digit() {
                    b - b'0'
                } else {
                    b - b'a' + 10
                }
            };
            digit(pair[0]) * 16 + digit(pair[1])
        })
        .collect()
}

#[tokio::test]
async fn trace_contains_same_call_page_and_spec_bytes_and_exact_operation() {
    let backend = FixtureBackend {
        calls: Arc::default(),
        page_effective_url: Some(PAGE_EFFECTIVE_URL.into()),
    };
    let fold = Webfold::new(backend.clone());
    let trace = fold
        .scrape_tiered_trace_with_budget(PAGE_URL, 2)
        .await
        .unwrap();

    assert_eq!(trace.schema, "webfold.native-acquisition-trace.v1");
    assert_eq!(trace.requested_url, PAGE_URL);
    assert_eq!(
        trace.selector_fragment.as_deref(),
        Some("tag/Transports/operation/readTransport")
    );
    assert_eq!(trace.initial_request_url, PAGE_REQUEST_URL);
    assert_eq!(trace.final_url.as_deref(), Some(PAGE_EFFECTIVE_URL));
    assert_eq!(trace.observations.page.request_url, PAGE_REQUEST_URL);
    assert_eq!(
        trace.observations.page.effective_url.as_deref(),
        Some(PAGE_EFFECTIVE_URL)
    );
    assert_eq!(trace.outcome.strategy, "openapi_then_dom_navigation");
    assert_eq!(trace.observations.page.status, 200);
    assert_eq!(
        trace.observations.page.headers,
        vec![("content-type".to_string(), "text/html".to_string())]
    );
    assert_eq!(trace.observations.page.body_encoding, "hex");
    assert_eq!(
        decode_lower_hex(&trace.observations.page.body_hex),
        PAGE_BODY,
        "captured page body bytes must be exact"
    );
    assert_eq!(trace.observations.page.body_bytes, PAGE_BODY.len());

    let spec = trace
        .observations
        .openapi
        .as_ref()
        .expect("actual spec fetch must be retained");
    assert_eq!(spec.request_url, SPEC_URL);
    assert_eq!(spec.effective_url.as_deref(), Some(SPEC_URL));
    assert_eq!(spec.status, 200);
    assert_eq!(
        spec.headers,
        vec![("content-type".to_string(), "application/json".to_string())]
    );
    assert_eq!(spec.body_encoding, "hex");
    assert_eq!(
        decode_lower_hex(&spec.body_hex),
        SPEC_BODY,
        "captured OpenAPI body bytes must be exact"
    );
    assert_eq!(spec.body_bytes, SPEC_BODY.len());
    let op = trace
        .selected_operation
        .as_ref()
        .expect("renderer must report its matched operation");
    assert_eq!(
        (&*op.tag, &*op.operation_id, &*op.method, &*op.path),
        ("Transports", "readTransport", "GET", "/transports/{uid}/")
    );
    assert!(trace.outcome.markdown.contains("GET /transports/{uid}/"));
    assert!(!trace
        .outcome
        .markdown
        .contains("Never include this summary"));
    assert_eq!((trace.action_budget, trace.actions_remaining), (2, 0));
    assert_eq!(
        backend.calls.lock().unwrap().as_slice(),
        &[PAGE_REQUEST_URL.to_string(), SPEC_URL.to_string()]
    );
    assert!(trace.observations.headless.is_none());
}

#[tokio::test]
async fn missing_transport_effective_url_stays_null_in_trace() {
    let backend = FixtureBackend {
        calls: Arc::default(),
        page_effective_url: None,
    };
    let trace = Webfold::new(backend)
        .scrape_tiered_trace_with_budget(PAGE_URL, 2)
        .await
        .unwrap();
    assert!(
        trace.final_url.is_none(),
        "trace must not substitute requested URL for unknown effective URL"
    );
    assert!(
        trace.observations.page.effective_url.is_none(),
        "unknown backend effective URL must remain null in the response observation"
    );
}

#[tokio::test]
async fn trace_refuses_oversized_source_before_further_acquisition() {
    let calls = Arc::new(Mutex::new(Vec::new()));
    let backend = OversizeBackend {
        calls: calls.clone(),
    };
    let error = Webfold::new(backend)
        .scrape_tiered_trace_with_budget(PAGE_URL, 2)
        .await
        .expect_err("oversized trace sources must refuse before expansion");
    assert_eq!(error, "native trace source byte limit exceeded");
    assert_eq!(
        calls.lock().unwrap().as_slice(),
        &[PAGE_REQUEST_URL.to_string()]
    );
}

#[tokio::test]
async fn trace_and_legacy_entry_share_markdown_semantics() {
    let trace_backend = FixtureBackend {
        calls: Arc::default(),
        page_effective_url: Some(PAGE_EFFECTIVE_URL.into()),
    };
    let legacy_backend = FixtureBackend {
        calls: Arc::default(),
        page_effective_url: Some(PAGE_EFFECTIVE_URL.into()),
    };
    let trace = Webfold::new(trace_backend.clone())
        .scrape_tiered_trace_with_budget(PAGE_URL, 2)
        .await
        .unwrap();
    let legacy_markdown = Webfold::new(legacy_backend.clone())
        .scrape_tiered_with_budget(PAGE_URL, 2)
        .await
        .unwrap();
    assert_eq!(trace.outcome.markdown, legacy_markdown);
    let expected_calls = [PAGE_REQUEST_URL.to_string(), SPEC_URL.to_string()];
    assert_eq!(
        trace_backend.calls.lock().unwrap().as_slice(),
        expected_calls.as_slice()
    );
    assert_eq!(
        legacy_backend.calls.lock().unwrap().as_slice(),
        expected_calls.as_slice()
    );
}

#[derive(Clone)]
struct OversizeBackend {
    calls: Arc<Mutex<Vec<String>>>,
}

impl FetchBackend for OversizeBackend {
    fn fetch<'a>(
        &'a self,
        url: &'a str,
        _options: &'a FetchOptions,
    ) -> Pin<Box<dyn Future<Output = Result<FetchResponse, String>> + Send + 'a>> {
        Box::pin(async move {
            self.calls.lock().unwrap().push(url.to_string());
            let mut body = b"<html><body><p>Readable body</p><script>".to_vec();
            body.resize(
                10 * 1024 * 1024 + 1 - b"</script></body></html>".len(),
                b'x',
            );
            body.extend_from_slice(b"</script></body></html>");
            Ok(FetchResponse {
                status: 200,
                headers: vec![("content-type".to_string(), "text/html".to_string())],
                body,
            })
        })
    }
}

#[cfg(feature = "native")]
#[tokio::test]
#[ignore = "real public 977 trace; root runs after source/build/network barrier"]
async fn live_native_977_trace_reports_actual_transport_observations() {
    let fold = Webfold::new(Arc::new(webfold::fetch::native::NativeFetcher::new()));
    let trace = fold
        .scrape_tiered_trace_with_budget(PAGE_URL, 2)
        .await
        .unwrap();
    assert_eq!(trace.requested_url, PAGE_URL);
    assert_eq!(trace.initial_request_url, PAGE_REQUEST_URL);
    assert_eq!(trace.observations.page.request_url, PAGE_REQUEST_URL);
    assert_eq!(
        trace.observations.openapi.as_ref().unwrap().request_url,
        SPEC_URL
    );
    assert_eq!(
        trace.selector_fragment.as_deref(),
        Some("tag/Transports/operation/readTransport")
    );
    let final_url = trace
        .final_url
        .as_deref()
        .expect("native transport must report effective page URL");
    assert_eq!(
        trace.observations.page.effective_url.as_deref(),
        Some(final_url)
    );
    assert_eq!(
        (
            &*trace.selected_operation.as_ref().unwrap().operation_id,
            &*trace.selected_operation.as_ref().unwrap().method,
            &*trace.selected_operation.as_ref().unwrap().path
        ),
        ("readTransport", "GET", "/transports/{uid}/")
    );
    assert!(trace.outcome.markdown.contains("GET /transports/{uid}/"));
    assert!(!trace
        .outcome
        .markdown
        .contains("Never include this summary"));
    let spec = trace.observations.openapi.as_ref().unwrap();
    assert!(trace.observations.page.status / 100 == 2);
    assert!(trace
        .observations
        .page
        .headers
        .iter()
        .any(|(name, value)| name.eq_ignore_ascii_case("content-type")
            && value.starts_with("text/html")));
    assert!(spec.status / 100 == 2);
    assert!(spec
        .headers
        .iter()
        .any(|(name, value)| name.eq_ignore_ascii_case("content-type")
            && value.starts_with("application/json")));
    assert_eq!(
        decode_lower_hex(&trace.observations.page.body_hex).len(),
        trace.observations.page.body_bytes
    );
    assert_eq!(decode_lower_hex(&spec.body_hex).len(), spec.body_bytes);
    assert_eq!((trace.action_budget, trace.actions_remaining), (2, 0));
}
