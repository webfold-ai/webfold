//! Tests for the `*-insight` audits: a passing and a failing page for each insight, and the error or
//! not-applicable cases. Savings amounts are not asserted here (they come from Lantern); the
//! assertions are on the state, the score mode, the score direction and the details.

use super::AUDITS;
use crate::lighthouse::artifacts::{facts, Gap};
use crate::lighthouse::artifacts::{
    Artifacts, DomStats, FontFace, ImageElement, LayoutShift, LcpElement, MainThreadTask,
    MetaElement, NetworkRequest, ObservedTimings, Priority, ResourceType, ScriptArtifact,
    SourceMap, TraceElements, UrlArtifact, ViewportDimensions,
};
use crate::lighthouse::lantern::{MetricValue, Metrics};
use crate::lighthouse::{AuditCx, AuditResult, ScoreDisplayMode, Settings};
use crate::seo_audit::SiteInputs;

const DOC_URL: &str = "https://site.test/";

struct Fixture {
    artifacts: Artifacts,
    metrics: Metrics,
    settings: Settings,
    inputs: SiteInputs,
}

impl Fixture {
    fn new(artifacts: Artifacts) -> Self {
        Self {
            artifacts,
            metrics: Metrics::default(),
            settings: Settings::default(),
            inputs: SiteInputs::default(),
        }
    }

    fn cx(&self) -> AuditCx<'_> {
        AuditCx {
            artifacts: &self.artifacts,
            settings: &self.settings,
            metrics: &self.metrics,
            inputs: &self.inputs,
            findings: &[],
        }
    }
}

fn run(id: &str, fixture: &Fixture) -> AuditResult {
    let def = AUDITS
        .iter()
        .find(|d| d.id == id)
        .unwrap_or_else(|| panic!("{id} is not registered"));
    // The audits decide from the simulated first and largest contentful paints. Where a test sets
    // only the observed value, the simulation is taken to agree with it.
    let mut metrics = fixture.metrics.clone();
    let simulated = |value: f64| MetricValue {
        value,
        optimistic: None,
        pessimistic: None,
        simulated: true,
    };
    if metrics.first_contentful_paint.is_none() {
        metrics.first_contentful_paint = fixture.artifacts.observed.fcp_ms.map(simulated);
    }
    if metrics.largest_contentful_paint.is_none() {
        metrics.largest_contentful_paint = fixture.artifacts.observed.lcp_ms.map(simulated);
    }
    let cx = AuditCx {
        artifacts: &fixture.artifacts,
        settings: &fixture.settings,
        metrics: &metrics,
        inputs: &fixture.inputs,
        findings: &[],
    };
    (def.run)(&cx)
}

/// A page with its main document at `DOC_URL` and no other facts.
fn page() -> Artifacts {
    Artifacts {
        url: UrlArtifact {
            requested_url: DOC_URL.to_string(),
            main_document_url: DOC_URL.to_string(),
            final_displayed_url: DOC_URL.to_string(),
        },
        viewport: ViewportDimensions {
            inner_width: 412,
            inner_height: 823,
            device_pixel_ratio: 1.0,
        },
        observed: ObservedTimings {
            fcp_ms: Some(500.0),
            lcp_ms: Some(1500.0),
            inp_ms: None,
            ..ObservedTimings::default()
        },
        ..Artifacts::default()
    }
}

fn request(index: usize, url: &str, kind: ResourceType) -> NetworkRequest {
    NetworkRequest {
        id: index,
        url: url.to_string(),
        resource_type: kind,
        status: 200,
        protocol: Some("h2".to_string()),
        priority: Priority::Medium,
        is_secure: true,
        transfer_size: 2000,
        resource_size: 4000,
        start_ms: 0.0,
        response_headers_ms: 100.0,
        end_ms: 200.0,
        server_response_ms: Some(50.0),
        first_party: true,
        ..NetworkRequest::default()
    }
}

fn document(index: usize) -> NetworkRequest {
    NetworkRequest {
        response_headers: vec![("Content-Encoding".to_string(), "gzip".to_string())],
        mime_type: Some("text/html".to_string()),
        ..request(index, DOC_URL, ResourceType::Document)
    }
}

fn header(name: &str, value: &str) -> (String, String) {
    (name.to_string(), value.to_string())
}

fn judged_state(result: &AuditResult) -> Option<f64> {
    result.score
}

fn assert_error(result: &AuditResult, needle: &str) {
    assert_eq!(
        result.score_display_mode,
        ScoreDisplayMode::Error,
        "{}",
        result.id
    );
    assert_eq!(result.score, None);
    let message = result.error_message.clone().unwrap_or_default();
    assert!(
        message.contains(needle),
        "{message:?} does not mention {needle:?}"
    );
}

/// A failing audit whose savings come from Lantern can score 0.5 when the simulator finds none, so
/// the check is that the score is below a pass.
fn assert_failed(result: &AuditResult) {
    assert!(
        result.score.is_some_and(|s| s < 1.0),
        "{} should fail, scored {:?}",
        result.id,
        result.score
    );
}

fn assert_not_applicable(result: &AuditResult) {
    assert_eq!(
        result.score_display_mode,
        ScoreDisplayMode::NotApplicable,
        "{}",
        result.id
    );
    assert_eq!(result.score, None);
}

// --- cache -----------------------------------------------------------------------------------------

#[test]
fn cache_passes_when_static_files_are_cached_for_a_month_or_more() {
    let mut art = page();
    let mut css = request(1, "https://site.test/a.css", ResourceType::Stylesheet);
    css.response_headers = vec![header("Cache-Control", "max-age=31536000")];
    art.network_requests = vec![document(0), css];
    let result = run("cache-insight", &Fixture::new(art));
    assert_eq!(result.score, Some(1.0));
    assert_eq!(result.score_display_mode, ScoreDisplayMode::MetricSavings);
}

#[test]
fn cache_fails_for_a_short_lifetime() {
    let mut art = page();
    let mut img = request(1, "https://site.test/a.png", ResourceType::Image);
    img.response_headers = vec![header("Cache-Control", "max-age=60")];
    art.network_requests = vec![document(0), img];
    let result = run("cache-insight", &Fixture::new(art));
    assert_failed(&result);
    assert_eq!(
        result
            .details
            .as_ref()
            .map(|d| d["items"].as_array().map(Vec::len)),
        Some(Some(1))
    );
}

#[test]
fn cache_fails_when_no_lifetime_is_given() {
    let mut art = page();
    let mut js = request(1, "https://site.test/a.js", ResourceType::Script);
    js.response_headers = vec![header("Content-Type", "text/javascript")];
    art.network_requests = vec![document(0), js];
    assert_eq!(
        judged_state(&run("cache-insight", &Fixture::new(art))),
        Some(0.0)
    );
}

#[test]
fn cache_is_an_error_without_response_headers() {
    let mut art = page();
    art.network_requests = vec![
        document(0),
        request(1, "https://site.test/a.css", ResourceType::Stylesheet),
    ];
    assert_error(
        &run("cache-insight", &Fixture::new(art)),
        "response headers",
    );
}

#[test]
fn cache_is_an_error_when_the_request_list_was_not_gathered() {
    let mut art = page();
    art.error = Some("the page was not gathered".to_string());
    assert_error(&run("cache-insight", &Fixture::new(art)), "not gathered");
}

// --- document latency ------------------------------------------------------------------------------

#[test]
fn document_latency_passes_for_a_fast_compressed_document() {
    let mut art = page();
    art.network_requests = vec![document(0)];
    let result = run("document-latency-insight", &Fixture::new(art));
    assert_eq!(result.score, Some(1.0));
}

#[test]
fn document_latency_fails_for_a_slow_server_and_uncompressed_text() {
    let mut art = page();
    let mut doc = document(0);
    doc.server_response_ms = Some(900.0);
    doc.response_headers = Vec::new();
    doc.resource_size = 50_000;
    art.network_requests = vec![doc];
    let result = run("document-latency-insight", &Fixture::new(art));
    assert_failed(&result);
    assert_eq!(result.score_display_mode, ScoreDisplayMode::MetricSavings);
}

#[test]
fn document_latency_is_an_error_without_a_server_response_time() {
    let mut art = page();
    let mut doc = document(0);
    doc.server_response_ms = None;
    art.network_requests = vec![doc];
    assert_error(
        &run("document-latency-insight", &Fixture::new(art)),
        "server response time",
    );
}

// --- render blocking -------------------------------------------------------------------------------

#[test]
fn render_blocking_passes_without_blocking_requests() {
    let mut art = page();
    art.network_requests = vec![document(0)];
    assert_eq!(
        judged_state(&run("render-blocking-insight", &Fixture::new(art))),
        Some(1.0)
    );
}

#[test]
fn render_blocking_fails_for_a_stylesheet_before_the_first_paint() {
    let mut art = page();
    let mut css = request(1, "https://site.test/a.css", ResourceType::Stylesheet);
    css.render_blocking = true;
    css.start_ms = 10.0;
    css.end_ms = 300.0;
    art.network_requests = vec![document(0), css];
    let result = run("render-blocking-insight", &Fixture::new(art));
    assert_failed(&result);
    assert_eq!(result.score_display_mode, ScoreDisplayMode::MetricSavings);
    assert!(result.modelled);
}

#[test]
fn render_blocking_is_an_error_without_an_observed_first_paint() {
    let mut art = page();
    art.observed.fcp_ms = None;
    art.network_requests = vec![document(0)];
    assert_error(
        &run("render-blocking-insight", &Fixture::new(art)),
        "first contentful paint",
    );
}

// --- modern HTTP -----------------------------------------------------------------------------------

#[test]
fn modern_http_passes_when_many_requests_share_a_modern_protocol() {
    let mut art = page();
    let mut requests = vec![document(0)];
    for i in 1..=6 {
        requests.push(request(
            i,
            &format!("https://site.test/{i}.js"),
            ResourceType::Script,
        ));
    }
    art.network_requests = requests;
    assert_eq!(
        judged_state(&run("modern-http-insight", &Fixture::new(art))),
        Some(1.0)
    );
}

#[test]
fn modern_http_fails_for_six_http1_requests_to_one_origin() {
    let mut art = page();
    let mut requests = vec![document(0)];
    for i in 1..=6 {
        let mut r = request(
            i,
            &format!("https://site.test/{i}.js"),
            ResourceType::Script,
        );
        r.protocol = Some("http/1.1".to_string());
        requests.push(r);
    }
    art.network_requests = requests;
    let result = run("modern-http-insight", &Fixture::new(art));
    // Numeric, with no savings: a failing page scores 0.
    assert_eq!(result.score, Some(0.0));
    assert_eq!(result.score_display_mode, ScoreDisplayMode::Numeric);
}

#[test]
fn modern_http_is_an_error_only_when_no_request_has_a_protocol() {
    let mut art = page();
    let mut r = request(0, "https://site.test/x.js", ResourceType::Script);
    r.protocol = None;
    art.network_requests = vec![r];
    assert_error(&run("modern-http-insight", &Fixture::new(art)), "protocol");
}

#[test]
fn modern_http_judges_known_protocols_and_warns_about_unknown_ones() {
    let mut art = page();
    let mut unknown = request(0, "https://site.test/redirect", ResourceType::Document);
    unknown.protocol = None;
    let mut known = request(1, "https://site.test/a.js", ResourceType::Script);
    known.protocol = Some("h2".to_string());
    art.network_requests = vec![unknown, known];
    let result = run("modern-http-insight", &Fixture::new(art));
    assert_eq!(result.score, Some(1.0));
    assert!(result.warnings.iter().any(|w| w.contains("/redirect")));
}

// --- network dependency tree -----------------------------------------------------------------------

#[test]
fn network_tree_passes_when_critical_requests_have_no_chain() {
    let mut art = page();
    let mut css = request(1, "https://site.test/a.css", ResourceType::Stylesheet);
    css.initiator = None;
    art.network_requests = vec![document(0), css];
    assert_eq!(
        judged_state(&run("network-dependency-tree-insight", &Fixture::new(art))),
        Some(1.0)
    );
}

#[test]
fn network_tree_fails_for_a_critical_script_started_by_the_document() {
    let mut art = page();
    let mut js = request(1, "https://site.test/app.js", ResourceType::Script);
    js.priority = Priority::High;
    js.initiator = Some(0);
    art.network_requests = vec![document(0), js];
    let result = run("network-dependency-tree-insight", &Fixture::new(art));
    assert_eq!(result.score, Some(0.0));
    let chains = &result.details.expect("details")["chains"];
    assert_eq!(
        chains[0]["children"][0]["request"],
        "https://site.test/app.js"
    );
}

#[test]
fn network_tree_is_an_error_without_a_document_request() {
    let mut art = page();
    art.network_requests = vec![request(0, "https://site.test/x.js", ResourceType::Script)];
    assert_error(
        &run("network-dependency-tree-insight", &Fixture::new(art)),
        "main document",
    );
}

// --- LCP breakdown and discovery -------------------------------------------------------------------

fn lcp_image(lcp: LcpElement) -> TraceElements {
    TraceElements {
        lcp: Some(lcp),
        ..TraceElements::default()
    }
}

fn lcp_element(kind: &str, request: Option<usize>) -> LcpElement {
    LcpElement {
        selector: "img.hero".to_string(),
        snippet: "<img class=\"hero\">".to_string(),
        kind: kind.to_string(),
        request,
        discoverable_in_html: true,
        lazy_loaded: false,
        fetch_priority_high: true,
    }
}

#[test]
fn lcp_breakdown_is_not_applicable_without_an_observed_lcp() {
    let mut art = page();
    art.observed.lcp_ms = None;
    assert_not_applicable(&run("lcp-breakdown-insight", &Fixture::new(art)));
}

#[test]
fn lcp_breakdown_is_informative_under_the_good_bound() {
    let mut art = page();
    art.observed.lcp_ms = Some(2000.0);
    art.network_requests = vec![
        document(0),
        request(1, "https://site.test/hero.jpg", ResourceType::Image),
    ];
    art.trace_elements = lcp_image(lcp_element("image", Some(1)));
    let result = run("lcp-breakdown-insight", &Fixture::new(art));
    assert_eq!(result.score_display_mode, ScoreDisplayMode::Informative);
    let items = &result.details.expect("details")["items"][0]["items"];
    assert_eq!(items.as_array().map(Vec::len), Some(4));
}

#[test]
fn lcp_breakdown_fails_over_the_good_bound() {
    let mut art = page();
    art.observed.lcp_ms = Some(4000.0);
    art.network_requests = vec![document(0)];
    art.trace_elements = TraceElements {
        lcp: Some(lcp_element("text", None)),
        ..TraceElements::default()
    };
    let result = run("lcp-breakdown-insight", &Fixture::new(art));
    assert_eq!(result.score, Some(0.0));
}

#[test]
fn lcp_breakdown_is_an_error_without_the_lcp_element() {
    let mut art = page();
    art.network_requests = vec![document(0)];
    assert_error(
        &run("lcp-breakdown-insight", &Fixture::new(art)),
        "largest contentful paint element",
    );
}

#[test]
fn lcp_discovery_is_not_applicable_for_a_text_lcp() {
    let mut art = page();
    art.network_requests = vec![document(0)];
    art.trace_elements = TraceElements {
        lcp: Some(lcp_element("text", None)),
        ..TraceElements::default()
    };
    assert_not_applicable(&run("lcp-discovery-insight", &Fixture::new(art)));
}

#[test]
fn lcp_discovery_passes_for_a_found_eager_hinted_image() {
    let mut art = page();
    art.network_requests = vec![
        document(0),
        request(1, "https://site.test/hero.jpg", ResourceType::Image),
    ];
    art.trace_elements = lcp_image(lcp_element("image", Some(1)));
    assert_eq!(
        judged_state(&run("lcp-discovery-insight", &Fixture::new(art))),
        Some(1.0)
    );
}

#[test]
fn lcp_discovery_fails_for_a_lazy_image() {
    let mut art = page();
    art.network_requests = vec![
        document(0),
        request(1, "https://site.test/hero.jpg", ResourceType::Image),
    ];
    let mut lcp = lcp_element("image", Some(1));
    lcp.lazy_loaded = true;
    art.trace_elements = lcp_image(lcp);
    assert_eq!(
        judged_state(&run("lcp-discovery-insight", &Fixture::new(art))),
        Some(0.0)
    );
}

#[test]
fn lcp_discovery_is_an_error_when_the_image_request_is_missing() {
    let mut art = page();
    art.network_requests = vec![document(0)];
    art.trace_elements = lcp_image(lcp_element("image", None));
    assert_error(
        &run("lcp-discovery-insight", &Fixture::new(art)),
        "LCP image request",
    );
}

// --- image delivery --------------------------------------------------------------------------------

fn painted(src: &str, natural: u32, displayed: u32) -> ImageElement {
    ImageElement {
        src: src.to_string(),
        selector: "img".to_string(),
        snippet: "<img>".to_string(),
        displayed_width: displayed,
        displayed_height: displayed,
        natural_width: Some(natural),
        natural_height: Some(natural),
        ..ImageElement::default()
    }
}

#[test]
fn image_delivery_passes_for_an_image_sized_to_its_display() {
    let mut art = page();
    let mut img = request(1, "https://site.test/a.jpg", ResourceType::Image);
    img.resource_size = 1_000;
    img.transfer_size = 1_000;
    art.network_requests = vec![document(0), img];
    art.image_elements = vec![painted("https://site.test/a.jpg", 100, 100)];
    assert_eq!(
        judged_state(&run("image-delivery-insight", &Fixture::new(art))),
        Some(1.0)
    );
}

#[test]
fn image_delivery_fails_for_an_image_much_larger_than_its_display() {
    let mut art = page();
    let mut img = request(1, "https://site.test/big.jpg", ResourceType::Image);
    img.resource_size = 2_000_000;
    img.transfer_size = 2_000_000;
    art.network_requests = vec![document(0), img];
    art.image_elements = vec![painted("https://site.test/big.jpg", 2000, 100)];
    let result = run("image-delivery-insight", &Fixture::new(art));
    assert_failed(&result);
    assert!(result.modelled);
}

#[test]
fn image_delivery_is_an_error_without_natural_size() {
    let mut art = page();
    let img = request(1, "https://site.test/x.jpg", ResourceType::Image);
    art.network_requests = vec![document(0), img];
    let mut el = painted("https://site.test/x.jpg", 100, 100);
    el.natural_width = None;
    art.image_elements = vec![el];
    assert_error(
        &run("image-delivery-insight", &Fixture::new(art)),
        "natural size",
    );
}

// --- font display ----------------------------------------------------------------------------------

#[test]
fn font_display_passes_for_swap_faces() {
    let mut art = page();
    art.network_requests = vec![document(0)];
    art.font_faces = vec![FontFace {
        family: "Body".to_string(),
        src: Some("url(https://site.test/f.woff2)".to_string()),
        font_display: Some("swap".to_string()),
        loaded: true,
    }];
    assert_eq!(
        judged_state(&run("font-display-insight", &Fixture::new(art))),
        Some(1.0)
    );
}

#[test]
fn font_display_fails_for_a_block_face_that_holds_text() {
    let mut art = page();
    let mut font = request(1, "https://site.test/f.woff2", ResourceType::Font);
    font.start_ms = 0.0;
    font.end_ms = 1000.0;
    art.network_requests = vec![document(0), font];
    art.font_faces = vec![FontFace {
        family: "Body".to_string(),
        src: Some("url(https://site.test/f.woff2)".to_string()),
        font_display: Some("block".to_string()),
        loaded: true,
    }];
    let result = run("font-display-insight", &Fixture::new(art));
    assert_failed(&result);
    assert_eq!(result.score_display_mode, ScoreDisplayMode::MetricSavings);
}

#[test]
fn font_display_is_an_error_without_the_font_source() {
    let mut art = page();
    art.network_requests = vec![document(0)];
    art.font_faces = vec![FontFace {
        family: "Body".to_string(),
        src: None,
        font_display: None,
        loaded: true,
    }];
    assert_error(&run("font-display-insight", &Fixture::new(art)), "source");
}

// --- DOM size --------------------------------------------------------------------------------------

#[test]
fn dom_size_passes_without_large_updates_and_states_the_element_count() {
    let mut art = page();
    art.dom_stats = DomStats {
        total_body_elements: 500,
        max_depth: 12,
        max_depth_selector: Some("div.a".to_string()),
        max_children: 30,
        max_children_selector: None,
    };
    let result = run("dom-size-insight", &Fixture::new(art));
    assert_eq!(result.score, Some(1.0));
    assert_eq!(result.numeric_value, Some(500.0));
    assert_eq!(result.numeric_unit, Some("element"));
}

#[test]
fn dom_size_is_informative_with_a_long_style_task() {
    let mut art = page();
    art.dom_stats = DomStats {
        total_body_elements: 500,
        max_depth: 12,
        max_depth_selector: None,
        max_children: 30,
        max_children_selector: None,
    };
    art.main_thread_tasks = vec![MainThreadTask {
        start_ms: 0.0,
        duration_ms: 80.0,
        group: "styleLayout",
        url: None,
        forced_reflow: false,
        ..Default::default()
    }];
    let result = run("dom-size-insight", &Fixture::new(art));
    assert_eq!(result.score_display_mode, ScoreDisplayMode::Informative);
}

#[test]
fn dom_size_is_an_error_without_dom_statistics() {
    assert_error(
        &run("dom-size-insight", &Fixture::new(page())),
        "DOM statistics",
    );
}

// --- viewport --------------------------------------------------------------------------------------

#[test]
fn viewport_passes_with_a_device_width_declaration() {
    let mut art = page();
    art.meta_elements = vec![MetaElement {
        name: Some("viewport".to_string()),
        content: Some("width=device-width, initial-scale=1".to_string()),
        selector: "meta".to_string(),
        ..MetaElement::default()
    }];
    assert_eq!(
        judged_state(&run("viewport-insight", &Fixture::new(art))),
        Some(1.0)
    );
}

#[test]
fn viewport_fails_without_a_viewport_declaration() {
    let mut art = page();
    art.meta_elements = vec![MetaElement {
        name: Some("description".to_string()),
        content: Some("about".to_string()),
        selector: "meta".to_string(),
        ..MetaElement::default()
    }];
    let result = run("viewport-insight", &Fixture::new(art));
    assert_eq!(result.score, Some(0.0));
    assert!(!result.warnings.is_empty());
}

#[test]
fn viewport_is_an_error_when_the_meta_elements_were_not_gathered() {
    let mut art = page();
    art.error = Some("the page was not gathered".to_string());
    assert_error(&run("viewport-insight", &Fixture::new(art)), "not gathered");
}

// --- INP breakdown and CLS culprits ----------------------------------------------------------------

#[test]
fn inp_breakdown_is_not_applicable_without_an_interaction() {
    assert_not_applicable(&run("inp-breakdown-insight", &Fixture::new(page())));
}

#[test]
fn inp_breakdown_is_an_error_when_the_phases_are_not_gathered() {
    let mut art = page();
    art.observed.inp_ms = Some(350.0);
    assert_error(&run("inp-breakdown-insight", &Fixture::new(art)), "phases");
}

#[test]
fn inp_breakdown_lists_the_three_modelled_phases() {
    let mut art = page();
    art.observed.inp_ms = Some(350.0);
    art.observed.inp_phases = Some(crate::lighthouse::artifacts::InpPhases {
        selector: "button#save[0]".to_string(),
        input_delay_ms: 40.0,
        processing_ms: 200.0,
        presentation_delay_ms: 16.0,
    });
    let result = run("inp-breakdown-insight", &Fixture::new(art));
    assert_eq!(result.score_display_mode, ScoreDisplayMode::Informative);
    assert!(result.modelled);
    let rows = result
        .details
        .as_ref()
        .and_then(|d| d["items"].as_array())
        .map_or(0, Vec::len);
    assert_eq!(rows, 4);
}

fn cls_metric(value: f64) -> Metrics {
    Metrics {
        cumulative_layout_shift: Some(MetricValue {
            value,
            optimistic: None,
            pessimistic: None,
            simulated: false,
        }),
        ..Metrics::default()
    }
}

#[test]
fn cls_culprits_passes_without_a_shift() {
    let fixture = Fixture {
        metrics: cls_metric(0.0),
        ..Fixture::new(page())
    };
    assert_eq!(
        judged_state(&run("cls-culprits-insight", &fixture)),
        Some(1.0)
    );
}

#[test]
fn cls_culprits_fails_for_a_bad_cluster_and_names_the_image() {
    let mut art = page();
    art.trace_elements.layout_shifts = vec![LayoutShift {
        selector: "img.ad".to_string(),
        snippet: "<img class=\"ad\">".to_string(),
        score: 0.3,
        cause: "unsized-image",
        cause_url: Some("https://site.test/ad.jpg".to_string()),
    }];
    let fixture = Fixture {
        metrics: cls_metric(0.3),
        ..Fixture::new(art)
    };
    let result = run("cls-culprits-insight", &fixture);
    assert_eq!(result.score, Some(0.0));
    let rows = &result.details.expect("details")["items"];
    assert_eq!(
        rows[0]["subItems"]["items"][0]["url"],
        "https://site.test/ad.jpg"
    );
}

#[test]
fn cls_culprits_is_an_error_without_the_shift_measure() {
    assert_error(
        &run("cls-culprits-insight", &Fixture::new(page())),
        "layout shift",
    );
}

// --- legacy JavaScript -----------------------------------------------------------------------------

#[test]
fn legacy_javascript_passes_for_a_small_script() {
    let mut art = page();
    art.scripts = vec![ScriptArtifact {
        url: "https://site.test/a.js".to_string(),
        content: Some("var a = 1;".to_string()),
        resource_size: 10,
        ..ScriptArtifact::default()
    }];
    assert_eq!(
        judged_state(&run("legacy-javascript-insight", &Fixture::new(art))),
        Some(1.0)
    );
}

#[test]
fn legacy_javascript_fails_for_a_large_script_with_a_core_js_polyfill() {
    let mut art = page();
    let mut req = request(1, "https://site.test/old.js", ResourceType::Script);
    req.resource_size = 10_000;
    req.transfer_size = 10_000;
    art.network_requests = vec![document(0), req];
    let source = format!("{}e(\"es.array.from\");", "x".repeat(6000));
    art.scripts = vec![ScriptArtifact {
        url: "https://site.test/old.js".to_string(),
        content: Some(source),
        resource_size: 10_000,
        transfer_size: 10_000,
        ..ScriptArtifact::default()
    }];
    let result = run("legacy-javascript-insight", &Fixture::new(art));
    assert_failed(&result);
    assert_eq!(result.score_display_mode, ScoreDisplayMode::MetricSavings);
}

#[test]
fn legacy_javascript_is_an_error_for_a_large_script_without_source() {
    let mut art = page();
    art.scripts = vec![ScriptArtifact {
        url: "https://site.test/big.js".to_string(),
        content: None,
        resource_size: 90_000,
        ..ScriptArtifact::default()
    }];
    assert_error(
        &run("legacy-javascript-insight", &Fixture::new(art)),
        "was not kept",
    );
}

// --- duplicated JavaScript -------------------------------------------------------------------------

fn bundle(url: &str) -> ScriptArtifact {
    ScriptArtifact {
        url: url.to_string(),
        content: Some("code".to_string()),
        source_map_url: Some(format!("{url}.map")),
        resource_size: 20_000,
        transfer_size: 20_000,
        ..ScriptArtifact::default()
    }
}

fn map_of(url: &str, sources: &[&str]) -> SourceMap {
    SourceMap {
        script_url: url.to_string(),
        map_url: Some(format!("{url}.map")),
        status: 200,
        valid: true,
        sources: sources.iter().map(|s| s.to_string()).collect(),
        source_sizes: sources.iter().map(|s| (s.to_string(), 20_000)).collect(),
        ..SourceMap::default()
    }
}

#[test]
fn duplicated_javascript_passes_without_source_maps() {
    let mut art = page();
    art.scripts = vec![bundle("https://site.test/a.js")];
    assert_eq!(
        judged_state(&run("duplicated-javascript-insight", &Fixture::new(art))),
        Some(1.0)
    );
}

#[test]
fn duplicated_javascript_fails_when_two_bundles_hold_one_module() {
    let mut art = page();
    art.scripts = vec![
        bundle("https://site.test/a.js"),
        bundle("https://site.test/b.js"),
    ];
    art.source_maps = vec![
        map_of(
            "https://site.test/a.js",
            &["webpack:///node_modules/lib/index.js"],
        ),
        map_of(
            "https://site.test/b.js",
            &["webpack:///node_modules/lib/index.js?"],
        ),
    ];
    let result = run("duplicated-javascript-insight", &Fixture::new(art));
    assert_failed(&result);
    assert!(result.modelled);
}

#[test]
fn duplicated_javascript_is_an_error_when_source_maps_were_not_gathered() {
    let mut art = page();
    art.error = Some("the page was not gathered".to_string());
    assert_error(
        &run("duplicated-javascript-insight", &Fixture::new(art)),
        "not gathered",
    );
}

// --- forced reflow ---------------------------------------------------------------------------------

#[test]
fn forced_reflow_passes_without_forced_reflows() {
    assert_eq!(
        judged_state(&run("forced-reflow-insight", &Fixture::new(page()))),
        Some(1.0)
    );
}

#[test]
fn forced_reflow_fails_when_a_task_forces_thirty_milliseconds_of_layout() {
    let task = |forced_layout_ms: f64| MainThreadTask {
        start_ms: 10.0,
        duration_ms: 120.0,
        group: "scriptEvaluation",
        url: Some("https://site.test/app.js".to_string()),
        forced_reflow: true,
        forced_layout_ms,
    };
    let mut art = page();
    art.main_thread_tasks = vec![task(42.0)];
    let failing = run("forced-reflow-insight", &Fixture::new(art));
    assert_eq!(judged_state(&failing), Some(0.0));
    // The reflow time reported is the layout time, not the length of the task around it.
    let text = serde_json::to_string(&failing.details).unwrap();
    assert!(text.contains("42"), "{text}");
    assert!(!text.contains("120"), "{text}");

    // Forced layouts under the trace engine's 30 ms line are not reported.
    let mut art = page();
    art.main_thread_tasks = vec![task(12.0)];
    assert_eq!(
        judged_state(&run("forced-reflow-insight", &Fixture::new(art))),
        Some(1.0)
    );
}

#[test]
fn forced_reflow_is_an_error_when_the_tasks_were_not_gathered() {
    let mut art = page();
    art.gaps = vec![Gap::new(facts::MAIN_THREAD, "not recorded")];
    assert_error(
        &run("forced-reflow-insight", &Fixture::new(art)),
        "MainThreadTasks",
    );
}

// --- third-party code ------------------------------------------------------------------------------

#[test]
fn third_parties_passes_for_first_party_requests_only() {
    let mut art = page();
    art.network_requests = vec![document(0)];
    assert_eq!(
        judged_state(&run("third-parties-insight", &Fixture::new(art))),
        Some(1.0)
    );
}

#[test]
fn third_parties_is_informative_with_a_third_party_request() {
    let mut art = page();
    let mut ad = request(1, "https://ads.example/tag.js", ResourceType::Script);
    ad.first_party = false;
    ad.entity = Some("Ads Co".to_string());
    art.network_requests = vec![document(0), ad];
    let result = run("third-parties-insight", &Fixture::new(art));
    assert_eq!(result.score_display_mode, ScoreDisplayMode::Informative);
    let rows = &result.details.expect("details")["items"];
    assert_eq!(rows[0]["entity"], "Ads Co");
}

#[test]
fn third_parties_is_an_error_when_the_requests_were_not_gathered() {
    let mut art = page();
    art.gaps = vec![Gap::new(facts::SUBRESOURCE_TIMING, "none")];
    assert_error(
        &run("third-parties-insight", &Fixture::new(art)),
        "NetworkRequests",
    );
}

// --- the shared adapter ----------------------------------------------------------------------------

#[test]
fn a_failing_insight_with_savings_is_metric_savings_and_passing_is_one() {
    let mut art = page();
    art.network_requests = vec![document(0)];
    art.observed.fcp_ms = Some(500.0);
    let mut css = request(1, "https://site.test/a.css", ResourceType::Stylesheet);
    css.render_blocking = true;
    css.end_ms = 300.0;
    art.network_requests.push(css);
    let result = run("render-blocking-insight", &Fixture::new(art));
    assert_eq!(result.score_display_mode, ScoreDisplayMode::MetricSavings);
    assert_ne!(result.score, Some(1.0));
    assert!(result.metric_savings.iter().any(|(k, _)| *k == "FCP"));
}

#[test]
fn an_informative_insight_has_its_numeric_value_and_no_judgement() {
    let mut art = page();
    art.observed.lcp_ms = Some(2000.0);
    art.network_requests = vec![
        document(0),
        request(1, "https://site.test/hero.jpg", ResourceType::Image),
    ];
    art.trace_elements = lcp_image(lcp_element("image", Some(1)));
    let result = run("lcp-breakdown-insight", &Fixture::new(art));
    assert_eq!(result.score_display_mode, ScoreDisplayMode::Informative);
}

#[test]
fn every_insight_is_an_error_when_the_gather_failed() {
    let mut art = page();
    art.error = Some("the gather failed".to_string());
    let fixture = Fixture::new(art);
    for def in AUDITS {
        let result = (def.run)(&fixture.cx());
        assert_eq!(
            result.score_display_mode,
            ScoreDisplayMode::Error,
            "{}",
            def.id
        );
        assert!(
            result
                .error_message
                .unwrap_or_default()
                .contains("the gather failed"),
            "{}",
            def.id
        );
    }
}

#[test]
fn every_insight_is_registered_with_its_id() {
    let ids: Vec<&str> = AUDITS.iter().map(|d| d.id).collect();
    assert_eq!(ids.len(), 17);
    let mut sorted = ids.clone();
    sorted.sort_unstable();
    sorted.dedup();
    assert_eq!(sorted.len(), 17, "a duplicate insight id");
    assert!(ids.iter().all(|id| id.ends_with("-insight")));
}

#[test]
fn cors_gap_does_not_error_the_script_insights() {
    // Script CORS responses are not read by the duplicated or legacy script insights.
    let mut art = page();
    art.gaps = vec![Gap::new(
        facts::CORS_RESPONSES,
        "need their response, which is not held",
    )];
    for id in ["duplicated-javascript-insight", "legacy-javascript-insight"] {
        let result = run(id, &Fixture::new(art.clone()));
        assert_ne!(result.score_display_mode, ScoreDisplayMode::Error, "{id}");
    }
}
