//! Tests for the probe-backed perf rules: modelled vitals and score, rendered-page checks and CSS
//! usage. Each rule has one input that triggers it and one that does not.

use super::*;
use crate::seo_probe::layoutfacts::LayoutFacts;
use crate::seo_probe::render::RenderFacts;
use crate::seo_probe::vitals::VitalsFacts;
use crate::seo_rules::Probes;

const URL: &str = "https://ex.test/";

fn site(
    vitals: Option<VitalsFacts>,
    render: Option<RenderFacts>,
    layout: Option<LayoutFacts>,
) -> SiteInputs {
    SiteInputs {
        start_url: URL.to_string(),
        pages: vec![CrawledPage {
            url: URL.to_string(),
            status: 200,
            html: "<body>x</body>".to_string(),
            fetch_ms: 100,
            headers: vec![("Cache-Control".to_string(), "max-age=60".to_string())],
            ..Default::default()
        }],
        probes: Probes {
            vitals: vitals.into_iter().collect(),
            render: render.into_iter().collect(),
            layout: layout.into_iter().collect(),
            ..Default::default()
        },
        ..Default::default()
    }
}

fn findings(inputs: &SiteInputs) -> Vec<Finding> {
    page_checks(inputs, &inputs.pages[0], true)
}

fn find<'a>(found: &'a [Finding], code: &str) -> Option<&'a Finding> {
    found.iter().find(|f| f.code == code)
}

fn vitals() -> VitalsFacts {
    VitalsFacts {
        method: "webfold-model-v1".to_string(),
        ttfb_ms: Some(300),
        fcp_ms: Some(1000),
        lcp_ms: Some(1500),
        lcp_element: Some("img.hero".to_string()),
        cls: Some(0.01),
        cls_sources: vec![],
        inp_ms: Some(80),
        tbt_ms: Some(0),
        ..Default::default()
    }
}

#[test]
fn lcp_bands_and_penalty() {
    let mut mid = vitals();
    mid.lcp_ms = Some(3000);
    let f = findings(&site(Some(mid), None, None));
    let lcp = find(&f, "PERF_CWV_LCP").expect("LCP over 2.5 s is flagged");
    assert_eq!(lcp.severity, SignalSeverity::Warn);
    assert!(!lcp.penalized);
    assert!(lcp.message.contains("webfold's modelled LCP"));

    let mut poor = vitals();
    poor.lcp_ms = Some(4500);
    let f = findings(&site(Some(poor), None, None));
    assert!(find(&f, "PERF_CWV_LCP").is_some_and(|f| f.penalized));

    let f = findings(&site(Some(vitals()), None, None));
    assert!(find(&f, "PERF_CWV_LCP").is_none());
}

#[test]
fn cls_inp_fcp_and_ttfb_use_their_thresholds() {
    let mut v = vitals();
    v.cls = Some(0.3);
    v.cls_sources = vec!["img.ad without width".to_string()];
    v.inp_ms = Some(600);
    v.fcp_ms = Some(3500);
    v.ttfb_ms = Some(900);
    let f = findings(&site(Some(v), None, None));
    assert!(find(&f, "PERF_CWV_CLS").is_some_and(|f| f.penalized && f.message.contains("img.ad")));
    assert!(find(&f, "PERF_CWV_INP").is_some_and(|f| f.penalized));
    assert!(find(&f, "PERF_CWV_FCP").is_some_and(|f| f.penalized));
    let ttfb = find(&f, "PERF_CWV_TTFB").expect("TTFB over 800 ms");
    assert!(!ttfb.penalized);
    assert!(ttfb.message.contains("modelled TTFB"));
}

#[test]
fn modelled_ttfb_replaces_the_fetch_time_estimate() {
    let mut slow_fetch = site(Some(vitals()), None, None);
    slow_fetch.pages[0].fetch_ms = 900;
    assert!(find(&findings(&slow_fetch), "PERF_TTFB_ESTIMATE").is_none());

    let mut no_model = site(None, None, None);
    no_model.pages[0].fetch_ms = 900;
    assert!(find(&findings(&no_model), "PERF_TTFB_ESTIMATE").is_some());
}

#[test]
fn errored_vitals_are_not_judged() {
    let mut broken = vitals();
    broken.lcp_ms = Some(9000);
    broken.error = Some("layout failed".to_string());
    assert!(find(&findings(&site(Some(broken), None, None)), "PERF_CWV_LCP").is_none());
}

#[test]
fn blocking_time_splits_into_long_tasks_and_high_tbt() {
    let mut some = vitals();
    some.tbt_ms = Some(300);
    let f = findings(&site(Some(some), None, None));
    assert!(find(&f, "PERF_LONG_TASKS").is_some_and(|f| !f.penalized));
    assert!(find(&f, "PERF_TBT_HIGH").is_none());

    let mut high = vitals();
    high.tbt_ms = Some(900);
    let f = findings(&site(Some(high), None, None));
    assert!(find(&f, "PERF_TBT_HIGH").is_some_and(|f| f.penalized));
    assert!(find(&f, "PERF_LONG_TASKS").is_none());
}

#[test]
fn performance_score_flags_only_poor_pages() {
    let mut poor = vitals();
    poor.fcp_ms = Some(6000);
    poor.lcp_ms = Some(9000);
    poor.tbt_ms = Some(1500);
    poor.cls = Some(0.5);
    let f = findings(&site(Some(poor), None, None));
    assert!(find(&f, "PERF_SCORE_LOW")
        .is_some_and(|f| f.message.contains("modelled performance score")));

    let f = findings(&site(Some(vitals()), None, None));
    assert!(find(&f, "PERF_SCORE_LOW").is_none());
}

#[test]
fn console_errors_come_from_a_rendered_page() {
    let render = RenderFacts {
        ran: true,
        js_errors: vec!["ReferenceError: foo is not defined".to_string()],
        ..Default::default()
    };
    let f = findings(&site(None, Some(render), None));
    assert!(find(&f, "JS_CONSOLE_ERRORS")
        .is_some_and(|f| !f.penalized && f.message.contains("webfold's script runtime")));

    let clean = RenderFacts {
        ran: true,
        ..Default::default()
    };
    assert!(find(
        &findings(&site(None, Some(clean), None)),
        "JS_CONSOLE_ERRORS"
    )
    .is_none());

    let not_run = RenderFacts {
        js_errors: vec!["x".to_string()],
        ..Default::default()
    };
    assert!(find(
        &findings(&site(None, Some(not_run), None)),
        "JS_CONSOLE_ERRORS"
    )
    .is_none());
}

#[test]
fn links_added_by_script_are_flagged() {
    let render = RenderFacts {
        ran: true,
        links_added_by_script: vec!["https://ex.test/pricing".to_string()],
        ..Default::default()
    };
    let f = findings(&site(None, Some(render), None));
    assert!(find(&f, "JS_RENDERED_LINKS_ONLY").is_some());
    assert!(find(&findings(&site(None, None, None)), "JS_RENDERED_LINKS_ONLY").is_none());
}

#[test]
fn unused_css_needs_twenty_kilobytes() {
    let mut big = LayoutFacts::default();
    big.css.unused_rule_bytes = 30 * KB;
    big.css.total_rule_bytes = 50 * KB;
    let f = findings(&site(None, None, Some(big)));
    assert!(
        find(&f, "PERF_UNUSED_CSS").is_some_and(|f| !f.penalized && f.message.contains("modelled"))
    );

    let mut small = LayoutFacts::default();
    small.css.unused_rule_bytes = 5 * KB;
    small.css.total_rule_bytes = 50 * KB;
    assert!(find(&findings(&site(None, None, Some(small))), "PERF_UNUSED_CSS").is_none());
}
