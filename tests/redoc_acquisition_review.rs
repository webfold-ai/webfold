#![cfg(feature = "native")]

use std::{
    future::Future,
    pin::Pin,
    sync::{Arc, Mutex},
};
use webfold::acquisition::coordinator::{
    select_strategy, ResponseKind, RuntimeCapability, Strategy,
};
use webfold::redoc::render_saved_spec;
use webfold::{FetchBackend, FetchOptions, FetchResponse};

const PAGE_URL: &str = "https://www.dashdoc.eu/api/v4/docs/#tag/Transports/operation/readTransport";
const PAGE_REQUEST_URL: &str = "https://www.dashdoc.eu/api/v4/docs/";
const SPEC_URL: &str = "https://www.dashdoc.eu/openapi.json";
const SPEC: &str = r##"{
  "openapi":"3.0.3",
  "paths":{
    "/transports/{uid}/":{
      "get":{
        "operationId":"readTransport",
        "tags":["Transports"],
        "summary":"Read a transport",
        "parameters":[
          {"name":"uid","in":"path","required":true,"schema":{"type":"string"}},
          {"name":"lookup_field","in":"query","schema":{"type":"string"}}
        ],
        "responses":{"200":{"description":"The transport","content":{"application/json":{"schema":{"$ref":"#/components/schemas/Transport"}}}}}
      }
    },
    "/unrelated":{
      "get":{"operationId":"otherOperation","tags":["Other"],"summary":"Never include this summary","responses":{"200":{"description":"OK"}}}
    }
  },
  "components":{"schemas":{"Transport":{"type":"object","properties":{"uid":{"type":"string"},"state":{"type":"string","description":"Current state"}}}}}
}"##;

fn page(pointer_markup: &str) -> String {
    format!("<html><body>{pointer_markup}</body></html>")
}

fn render(markup: &str, url: &str) -> Result<Option<String>, String> {
    render_saved_spec(markup, url, SPEC.as_bytes())
}

#[test]
fn strategy_selection_covers_every_response_and_runtime_capability_pair() {
    use ResponseKind::{Blocked, Clean, Empty};
    use RuntimeCapability::{ConversionOnly, DomNavigation as CanNavigate};
    use Strategy::{
        DomNavigation, OpenApiThenDomNavigation, PreserveEmpty, RefuseBlocked, ReturnMarkdown,
    };

    let cases = [
        (Clean, CanNavigate, ReturnMarkdown),
        (Clean, ConversionOnly, ReturnMarkdown),
        (Blocked, CanNavigate, DomNavigation),
        (Blocked, ConversionOnly, RefuseBlocked),
        (Empty, CanNavigate, OpenApiThenDomNavigation),
        (Empty, ConversionOnly, PreserveEmpty),
    ];
    for (kind, capability, expected) in cases {
        assert_eq!(select_strategy(kind, capability), expected);
    }
}

#[derive(Clone, Default)]
struct RecordingBackend {
    requests: Arc<Mutex<Vec<String>>>,
}

impl FetchBackend for RecordingBackend {
    fn fetch<'a>(
        &'a self,
        url: &'a str,
        _options: &'a FetchOptions,
    ) -> Pin<Box<dyn Future<Output = Result<FetchResponse, String>> + Send + 'a>> {
        Box::pin(async move {
            self.requests.lock().unwrap().push(url.to_string());
            let (status, headers, body) = if url == PAGE_REQUEST_URL {
                (
                    200,
                    vec![("content-type".to_string(), "text/html".to_string())],
                    b"<html><body><redoc spec-url='/openapi.json'></redoc></body></html>".to_vec(),
                )
            } else if url == SPEC_URL {
                (
                    200,
                    vec![("content-type".to_string(), "application/json".to_string())],
                    SPEC.as_bytes().to_vec(),
                )
            } else {
                return Err(format!("unexpected acquisition request: {url}"));
            };
            Ok(FetchResponse {
                status,
                headers,
                body,
            })
        })
    }
}

#[tokio::test]
async fn budgeted_scrape_fetches_and_renders_only_the_selected_operation() {
    let backend = RecordingBackend::default();
    let webfold = webfold::Webfold::new(backend.clone());
    let markdown = webfold
        .scrape_tiered_with_budget(PAGE_URL, 2)
        .await
        .expect("the initial response and one selected-spec fetch fit budget two");

    assert!(
        markdown.contains("GET /transports/{uid}/"),
        "dispatcher did not recover requested operation: {markdown}"
    );
    assert!(markdown.contains("readTransport"), "{markdown}");
    assert!(
        !markdown.contains("Never include this summary"),
        "{markdown}"
    );
    assert!(!markdown.contains("otherOperation"), "{markdown}");
    assert_eq!(
        backend.requests.lock().unwrap().as_slice(),
        &[PAGE_REQUEST_URL.to_string(), SPEC_URL.to_string()]
    );
}

#[test]
fn frozen_dashdoc_case_selects_and_renders_only_the_fragment_operation() {
    let html =
        include_str!("../tests/fixtures/review/live-pages/analysis-all/static/977/input.html");
    let spec = include_bytes!(
        "../tests/fixtures/review/repairs/empty-wave6/acquisition/dashdoc-v4-public-spec.json"
    );
    let rendered = render_saved_spec(html, PAGE_URL, spec)
        .expect("captured case 977 shell and public spec should render")
        .expect("the literal Redoc shell should be recognized");
    for expected in [
        "# Transports",
        "Read a transport",
        "GET /transports/{uid}/",
        "readTransport",
        "lookup_field",
        "RetrievedTransport",
        "Transport",
    ] {
        assert!(
            rendered.contains(expected),
            "missing {expected:?} in:\n{rendered}"
        );
    }
    assert!(!rendered.contains("Never include this summary"));
}

#[test]
fn operation_selection_requires_a_unique_id_and_matching_tag() {
    let duplicated = SPEC.replace(
        "\"/unrelated\":{\n      \"get\":{\"operationId\":\"otherOperation\"",
        "\"/unrelated\":{\n      \"get\":{\"operationId\":\"readTransport\"",
    );
    assert!(render_saved_spec(
        &page("<redoc spec-url='/openapi.json'></redoc>"),
        PAGE_URL,
        duplicated.as_bytes(),
    )
    .unwrap_err()
    .contains("not unique"));

    let wrong_tag_url = "https://www.dashdoc.eu/docs#tag/Other/operation/readTransport";
    assert!(render_saved_spec(
        &page("<redoc spec-url='/openapi.json'></redoc>"),
        wrong_tag_url,
        SPEC.as_bytes(),
    )
    .unwrap_err()
    .contains("not tagged"));

    let missing_url = "https://www.dashdoc.eu/docs#tag/Transports/operation/missing";
    assert!(render_saved_spec(
        &page("<redoc spec-url='/openapi.json'></redoc>"),
        missing_url,
        SPEC.as_bytes(),
    )
    .unwrap_err()
    .contains("was not found"));
}

#[test]
fn only_one_visible_literal_redoc_pointer_authorizes_acquisition() {
    for markup in [
        "<!-- <redoc spec-url='/openapi.json'></redoc> -->",
        "<script>const example = \"<redoc spec-url='/openapi.json'>\";</script>",
        "<script>const example = '</scripture><redoc spec-url=\"/openapi.json\"></redoc>';</script>",
        "<textarea><redoc spec-url='/openapi.json'></textarea>",
        "<title><redoc spec-url='/openapi.json'></title>",
        "<plaintext><redoc spec-url='/openapi.json'>",
        "<div hidden><redoc spec-url='/openapi.json'></redoc></div>",
        "<div aria-hidden='true'><redoc spec-url='/openapi.json'></redoc></div>",
        "<div class='private'><redoc spec-url='/openapi.json'></redoc></div>",
        "<div style='display:none'><redoc spec-url='/openapi.json'></redoc></div>",
        "<template><redoc spec-url='/openapi.json'></redoc></template>",
        // HTML ignores a self-closing slash on non-void elements. These wrappers remain
        // ancestors and must not expose inert Redoc-looking markup as acquisition authority.
        "<div hidden/><redoc spec-url='/openapi.json'></redoc>",
        "<div aria-hidden='true'/><redoc spec-url='/openapi.json'></redoc>",
        "<template/><redoc spec-url='/openapi.json'></redoc>",
        "<div class='private><redoc spec-url='/openapi.json'></redoc>",
    ] {
        assert_eq!(render(&page(markup), PAGE_URL).unwrap(), None, "{markup}");
    }

    for markup in [
        "<redoc spec-url='/openapi.json'></redoc><redoc spec-url='/openapi.json'></redoc>",
        "<redoc spec-url='/openapi.json' spec-url='/other.json'></redoc>",
    ] {
        let error = render(&page(markup), PAGE_URL).unwrap_err();
        assert!(
            error.contains("duplicate") || error.contains("multiple"),
            "{error}"
        );
    }
}

#[test]
fn shell_scanner_stops_at_explicit_size_and_depth_bounds() {
    let too_large = " ".repeat(2 * 1024 * 1024 + 1);
    assert_eq!(
        render_saved_spec(&too_large, PAGE_URL, SPEC.as_bytes()).unwrap(),
        None
    );

    let deeply_nested_non_redoc = format!("{}body{}", "<div>".repeat(65), "</div>".repeat(65));
    assert_eq!(
        render_saved_spec(&deeply_nested_non_redoc, PAGE_URL, SPEC.as_bytes()).unwrap(),
        None
    );

    let deeply_nested_redoc = format!(
        "<redoc spec-url='/openapi.json'>{}</redoc>",
        "<div>".repeat(64)
    );
    assert!(
        render_saved_spec(&deeply_nested_redoc, PAGE_URL, SPEC.as_bytes())
            .unwrap_err()
            .contains("ancestor scanner bound")
    );
}

#[test]
fn pointer_and_fragment_guards_reject_ambiguous_or_cross_origin_inputs() {
    let html = page("<redoc spec-url='/openapi.json'></redoc>");
    for url in [
        "http://www.dashdoc.eu/docs#tag/Transports/operation/readTransport",
        "https://user@www.dashdoc.eu/docs#tag/Transports/operation/readTransport",
        "https://www.dashdoc.eu/docs#tag/Transports/operation/readTransport/extra",
        "https://www.dashdoc.eu/docs#tag/Transports/operation/readTransport?x",
        "https://www.dashdoc.eu/docs#tag/Transports/operation/read%2FTransport",
    ] {
        assert!(render(&html, url).is_err(), "accepted {url}");
    }
    for pointer in [
        "https://elsewhere.example/openapi.json",
        "http://www.dashdoc.eu/openapi.json",
        "//elsewhere.example/openapi.json",
        "https://user@www.dashdoc.eu/openapi.json",
        "https://www.dashdoc.eu:444/openapi.json",
        "/openapi.json?key=value",
        "/openapi.json#part",
        "/bad%escape.json",
        "https://127.0.0.1/openapi.json",
    ] {
        assert!(
            render(
                &page(&format!("<redoc spec-url='{pointer}'></redoc>")),
                PAGE_URL
            )
            .is_err(),
            "accepted {pointer}"
        );
    }
}

#[test]
fn rendered_selected_content_is_escaped_and_source_keeps_fragment_without_query() {
    let hostile = SPEC.replace("Current state", "<script>alert('x')</script>");
    let html = page("<redoc spec-url='/openapi.json'></redoc>");
    let url =
        "https://www.dashdoc.eu/docs?token=do-not-copy#tag/Transports/operation/readTransport";
    let rendered = render_saved_spec(&html, url, hostile.as_bytes())
        .unwrap()
        .unwrap();
    assert!(!rendered.contains("token=do-not-copy"));
    assert!(rendered.contains("#tag/Transports/operation/readTransport"));
    assert!(rendered.contains("&lt;script"));
    assert!(!rendered.contains("<script>alert('x')</script>"));
}

#[test]
fn saved_document_enforces_utf8_size_json_and_openapi_version() {
    let html = page("<redoc spec-url='/openapi.json'></redoc>");
    assert!(render_saved_spec(&html, PAGE_URL, &[0xff])
        .unwrap_err()
        .contains("UTF-8"));
    assert!(
        render_saved_spec(&html, PAGE_URL, &vec![b' '; 8 * 1024 * 1024 + 1])
            .unwrap_err()
            .contains("exceeds")
    );
    assert!(render_saved_spec(&html, PAGE_URL, b"not JSON")
        .unwrap_err()
        .contains("JSON"));
    assert!(
        render_saved_spec(&html, PAGE_URL, br#"{"openapi":"2.0","paths":{}}"#)
            .unwrap_err()
            .contains("unsupported")
    );
}

#[test]
fn valid_selected_openapi_with_unrelated_padding_hits_the_spec_byte_bound() {
    let mut spec = serde_json::json!({
        "openapi": "3.0.3",
        "paths": {
            "/transports/{uid}/": {
                "get": {
                    "operationId": "readTransport",
                    "tags": ["Transports"],
                    "summary": "Read a transport",
                    "responses": {"200": {"description": "OK"}}
                }
            }
        },
        "padding": ""
    });
    spec["padding"] = serde_json::Value::String("p".repeat(8 * 1024 * 1024));
    let body = serde_json::to_vec(&spec).expect("fixture remains valid JSON");
    assert!(body.len() > 8 * 1024 * 1024);
    assert!(serde_json::from_slice::<serde_json::Value>(&body).is_ok());

    let error = render_saved_spec(
        &page("<redoc spec-url='/openapi.json'></redoc>"),
        PAGE_URL,
        &body,
    )
    .unwrap_err();
    assert!(error.contains("exceeds 8388608 bytes"), "{error}");
}

#[test]
fn oversized_html_with_a_literal_redoc_pointer_declines_authority() {
    let large_shell = format!(
        "<redoc spec-url='/openapi.json'></redoc>{}",
        " ".repeat(2 * 1024 * 1024 + 1)
    );
    assert_eq!(
        render_saved_spec(&large_shell, PAGE_URL, SPEC.as_bytes()).unwrap(),
        None
    );
}

#[test]
fn bounded_valid_spec_that_expands_past_output_cap_is_refused() {
    let long_description = "d".repeat(512);
    let mut schemas = serde_json::Map::new();
    let mut responses = serde_json::Map::new();
    for response_index in 0..4 {
        let mut content = serde_json::Map::new();
        for media_index in 0..8 {
            let schema_name = format!("Response{response_index}Media{media_index}");
            let mut properties = serde_json::Map::new();
            for property_index in 0..8 {
                properties.insert(
                    format!("field{property_index}"),
                    serde_json::json!({
                        "type": "string",
                        "description": long_description.clone()
                    }),
                );
            }
            schemas.insert(
                schema_name.clone(),
                serde_json::json!({"type":"object","properties":properties}),
            );
            content.insert(
                format!("application/x-{response_index}-{media_index}"),
                serde_json::json!({"schema":{"$ref":format!("#/components/schemas/{schema_name}")}}),
            );
        }
        responses.insert(
            format!("20{}", response_index),
            serde_json::json!({"description":"OK","content":content}),
        );
    }
    let spec = serde_json::json!({
        "openapi":"3.0.3",
        "paths":{
            "/transports/{uid}/":{
                "get":{
                    "operationId":"readTransport",
                    "tags":["Transports"],
                    "summary":"Read a transport",
                    "responses":responses
                }
            }
        },
        "components":{"schemas":schemas}
    });
    let body = serde_json::to_vec(&spec).expect("bounded fixture serializes");
    assert!(body.len() < 8 * 1024 * 1024);
    assert!(serde_json::from_slice::<serde_json::Value>(&body).is_ok());

    let error = render_saved_spec(
        &page("<redoc spec-url='/openapi.json'></redoc>"),
        PAGE_URL,
        &body,
    )
    .unwrap_err();
    assert!(
        error.contains("rendered document exceeds 65536 bytes"),
        "{error}"
    );
}

#[test]
fn absent_operation_summary_is_not_invented_from_the_operation_id() {
    let spec = SPEC.replace("        \"summary\":\"Read a transport\",\n", "");
    let rendered = render_saved_spec(
        &page("<redoc spec-url='/openapi.json'></redoc>"),
        PAGE_URL,
        spec.as_bytes(),
    )
    .unwrap()
    .unwrap();
    assert!(!rendered.contains("# readTransport"), "{rendered}");
    assert!(
        rendered.contains("Operation ID: `readTransport`"),
        "{rendered}"
    );
}

#[test]
fn unsupported_and_overflowing_all_of_branches_are_marked_as_omitted() {
    let mut parts = vec![serde_json::json!({
        "type":"object",
        "properties":{"inlineField":{"type":"string"}}
    })];
    for index in 0..8 {
        parts.push(serde_json::json!({"type":"string","description":format!("branch {index}")}));
    }
    let spec = serde_json::json!({
        "openapi":"3.0.3",
        "paths":{
            "/transports/{uid}/":{
                "get":{
                    "operationId":"readTransport",
                    "tags":["Transports"],
                    "summary":"Read a transport",
                    "responses":{"200":{
                        "description":"OK",
                        "content":{"application/json":{"schema":{"$ref":"#/components/schemas/Composed"}}}
                    }}
                }
            }
        },
        "components":{"schemas":{"Composed":{"allOf":parts}}}
    });
    let body = serde_json::to_vec(&spec).unwrap();
    let rendered = render_saved_spec(
        &page("<redoc spec-url='/openapi.json'></redoc>"),
        PAGE_URL,
        &body,
    )
    .unwrap()
    .unwrap();
    assert!(rendered.contains("Inline composed schema branches omitted by the display policy."));
    assert!(rendered.contains("Additional composed schema branches omitted by the display bound."));
}

#[cfg(feature = "native")]
#[tokio::test]
#[ignore = "live public acquisition; parent runs after source barrier with network approval"]
async fn live_dashdoc_page_acquires_the_selected_public_operation() {
    let webfold = webfold::Webfold::new(std::sync::Arc::new(
        webfold::fetch::native::NativeFetcher::new(),
    ));
    let markdown = webfold
        .scrape_tiered(PAGE_URL)
        .await
        .expect("live public Redoc acquisition should succeed");
    assert!(markdown.contains("GET /transports/{uid}/"));
    assert!(markdown.contains("readTransport"));
}
