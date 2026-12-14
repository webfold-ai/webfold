//! Offline tests for the render's cost counters: clock reads, the parse share of each script, and the
//! host benchmark index (measured on the first rendered page only).

use super::*;
use crate::fetch::{FetchBackend, FetchResponse};
use crate::seo_probe::AuditOptions;
use std::future::Future;
use std::pin::Pin;

const SITE: &str = "https://site.test";

/// Serves nothing: every page in these tests is inline.
struct NoSite;

impl FetchBackend for NoSite {
    fn fetch<'a>(
        &'a self,
        _url: &'a str,
        _options: &'a FetchOptions,
    ) -> Pin<Box<dyn Future<Output = Result<FetchResponse, String>> + Send + 'a>> {
        Box::pin(async move {
            Ok(FetchResponse {
                status: 404,
                headers: Vec::new(),
                body: Vec::new(),
            })
        })
    }
}

fn page(path: &str, html: &str) -> CrawledPage {
    let url = format!("{SITE}{path}");
    CrawledPage {
        final_url: None,
        analysis: crate::seo::analyze(&url, &url, "", html),
        url,
        status: 200,
        html: html.to_string(),
        headers: vec![("content-type".to_string(), "text/html".to_string())],
        fetch_ms: 1,
        ..Default::default()
    }
}

fn run(pages: &[CrawledPage]) -> Vec<RenderFacts> {
    run_with(pages, true)
}

fn run_with(pages: &[CrawledPage], lighthouse: bool) -> Vec<RenderFacts> {
    let rt = tokio::runtime::Runtime::new().expect("runtime");
    let options = AuditOptions {
        lighthouse,
        ..AuditOptions::offline()
    };
    let cx = ProbeCx {
        max_pages: 50,
        rt: rt.handle(),
        backend: &NoSite,
        start: SITE,
        origin: SITE,
        options: &options,
    };
    collect(&cx, pages)
}

fn script_tasks(facts: &RenderFacts) -> Vec<&TaskFact> {
    facts
        .tasks
        .iter()
        .filter(|t| t.group == "scriptEvaluation")
        .collect()
}

#[test]
fn deadline_loop_reads_the_clock_and_a_plain_script_does_not() {
    let html = r#"<html><head><title>x</title></head><body>
        <script>var end = performance.now() + 30; while (performance.now() < end) {}</script>
        <script>var q = 1 + 1;</script>
        </body></html>"#;
    let facts = run(&[page("/", html)]);
    let f = &facts[0];
    assert!(f.error.is_none(), "error: {:?}", f.error);
    let tasks = script_tasks(f);
    assert_eq!(tasks.len(), 2);
    assert!(
        tasks[0].clock_reads >= 16,
        "a deadline loop polls the clock: {} reads",
        tasks[0].clock_reads
    );
    assert_eq!(tasks[1].clock_reads, 0);
}

#[test]
fn every_way_of_reading_the_clock_is_counted_per_script() {
    // The runtime counts the reads itself, so a direct call, a call through a value and a constructed date all count.
    let html = r#"<html><head><title>x</title></head><body>
        <script>var a = Date.now(); var now = Date.now; var b = now(); var c = new Date(); var d = +new Date();</script>
        <script>var end = Date.now() + 30; while (Date.now() < end) {}</script>
        <script>var stop = +new Date() + 30; while (new Date().getTime() < stop) {}</script>
        </body></html>"#;
    let facts = run(&[page("/", html)]);
    let tasks = script_tasks(&facts[0]);
    assert_eq!(tasks.len(), 3);
    assert_eq!(tasks[0].clock_reads, 4);
    assert!(tasks[1].clock_reads >= 16, "{} reads", tasks[1].clock_reads);
    assert!(tasks[2].clock_reads >= 16, "{} reads", tasks[2].clock_reads);
}

#[test]
fn a_plain_audit_does_not_pay_for_the_cost_model() {
    let html = r#"<html><head><title>x</title></head><body>
        <script>var acc = 0; for (var i = 0; i < 2000; i++) { acc += i; }</script>
        </body></html>"#;
    let facts = run_with(&[page("/", html)], false);
    assert!(facts[0].benchmark_index.is_none());
    assert_eq!(script_tasks(&facts[0])[0].parse_ms, 0.0);
}

#[test]
fn the_parse_probe_leaves_the_page_as_the_script_left_it() {
    // The probe parses the text again and runs nothing, so a function the script defined is still there afterwards.
    let html = r#"<html><head><title>x</title></head><body>
        <script>function label() { return 'kept'; } var n = 1;</script>
        <script>n = n + 1; document.title = label() + ':' + n;</script>
        </body></html>"#;
    let facts = run(&[page("/", html)]);
    assert_eq!(
        facts[0].rendered.as_ref().map(|a| a.title.as_str()),
        Some("kept:2")
    );
}

#[test]
fn the_parse_share_is_measured_apart_from_execution() {
    let html = r#"<html><head><title>x</title></head><body>
        <script>var acc = 0; for (var i = 0; i < 20000; i++) { acc = (acc + i) % 1000003; }</script>
        </body></html>"#;
    let facts = run(&[page("/", html)]);
    let t = script_tasks(&facts[0])[0];
    assert!(t.parse_ms > 0.0, "the parse share is measured");
    assert!(
        t.parse_ms < t.duration_ms,
        "the parse share is part of the evaluation time: {} of {}",
        t.parse_ms,
        t.duration_ms
    );
}

#[test]
fn the_benchmark_index_is_measured_on_the_first_rendered_page_only() {
    let html = "<html><head><title>x</title></head><body><p>hi</p></body></html>";
    let facts = run(&[page("/", html), page("/second", html)]);
    let first = facts[0]
        .benchmark_index
        .expect("the first page has an index");
    // The index is a rate measured over a 125 ms budget inside the page runtime, so under a loaded
    // suite (3900 tests in parallel) a starved interpreter can complete no units and land on 0.0.
    // What this test is about is *where* the index is measured - the first rendered page and only
    // that one - so it checks the value is a real number and leaves the magnitude to a run with the
    // machine to itself. It was failing one full-suite run in three on this alone.
    assert!(first.is_finite() && first >= 0.0, "index {first}");
    assert!(facts[1].benchmark_index.is_none());
}

#[test]
fn a_page_may_replace_performance_now() {
    // `performance.now` is an ordinary writable property in a browser; a page's replacement is what it then calls.
    let html = r#"<html><head><title>x</title></head><body>
        <script>performance.now = function () { return 42; }; document.title = 'v:' + performance.now();</script>
        </body></html>"#;
    let facts = run(&[page("/", html)]);
    assert_eq!(
        facts[0].rendered.as_ref().map(|a| a.title.as_str()),
        Some("v:42")
    );
}

#[test]
fn a_script_that_reads_layout_after_changing_the_page_has_forced_layouts() {
    let html = r#"<html><head><title>x</title></head><body><div id="a">x</div>
        <script>var a = document.getElementById('a'); for (var i = 0; i < 4; i++) { a.setAttribute('data-n', String(i)); var w = a.offsetWidth; }</script>
        <script>var q = 1 + 1;</script>
        </body></html>"#;
    let facts = run(&[page("/", html)]);
    let tasks = script_tasks(&facts[0]);
    assert_eq!(tasks.len(), 2);
    assert!(tasks[0].forced_reflow);
    assert_eq!(tasks[0].forced_layouts, 4);
    assert!(tasks[0].forced_layout_ms <= tasks[0].duration_ms);
    assert!(!tasks[1].forced_reflow);
    assert_eq!(tasks[1].forced_layouts, 0);
}

#[test]
fn the_document_at_load_is_kept_only_when_later_work_adds_elements() {
    // A script that inserts while the document loads: in place before the first frame, so nothing is kept.
    let sync = r#"<html><head><title>x</title></head><body><p id="t">text</p>
        <script>var b = document.createElement('div'); b.id = 'banner'; document.body.insertBefore(b, document.getElementById('t'));</script>
        </body></html>"#;
    // The same insertion from a timer: it happens after the load, so the document at load is kept without it.
    let later = r#"<html><head><title>x</title></head><body><p id="t">text</p>
        <script>setTimeout(function () { var b = document.createElement('div'); b.id = 'banner'; document.body.insertBefore(b, document.getElementById('t')); }, 500);</script>
        </body></html>"#;
    let facts = run(&[page("/", sync), page("/later", later)]);
    assert!(facts[0].rendered_html.contains("banner"));
    assert!(facts[0].html_at_load.is_none());
    assert!(facts[1].rendered_html.contains("banner"));
    let at_load = facts[1].html_at_load.as_deref().expect("kept");
    assert!(!at_load.contains("id=\"banner\""), "{at_load}");
}
