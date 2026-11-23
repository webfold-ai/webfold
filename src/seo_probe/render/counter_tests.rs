//! Offline tests for the render's cost counters: clock reads, forced layouts, the parse share of each script, and the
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
    let rt = tokio::runtime::Runtime::new().expect("runtime");
    let options = AuditOptions::offline();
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
fn date_now_reads_are_counted_per_script() {
    let html = r#"<html><head><title>x</title></head><body>
        <script>var a = Date.now(); var b = Date.now(); var c = Date.now();</script>
        </body></html>"#;
    let facts = run(&[page("/", html)]);
    let tasks = script_tasks(&facts[0]);
    assert_eq!(tasks.len(), 1);
    assert_eq!(tasks[0].clock_reads, 3);
}

#[test]
fn a_layout_read_after_a_write_is_a_forced_reflow() {
    let html = r#"<html><head><title>x</title></head><body><div id="a"></div>
        <script>
          var e = document.createElement('div');
          document.body.appendChild(e);
          var r = e.getBoundingClientRect();
          var r2 = e.getBoundingClientRect();
        </script>
        <script>var r3 = document.getElementById('a').getBoundingClientRect();</script>
        </body></html>"#;
    let facts = run(&[page("/", html)]);
    let tasks = script_tasks(&facts[0]);
    assert_eq!(tasks.len(), 2);
    // One write, then two reads: only the first read has to lay the document out again.
    assert_eq!(tasks[0].forced_reflows, 1);
    assert!(tasks[0].forced_reflow);
    // The second script reads without writing in its own task: no forced layout.
    assert_eq!(tasks[1].forced_reflows, 0);
    assert!(!tasks[1].forced_reflow);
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
    let first = facts[0].benchmark_index.expect("the first page has an index");
    assert!(first.is_finite() && first > 0.0, "index {first}");
    assert!(facts[1].benchmark_index.is_none());
}

#[test]
fn a_replaced_performance_now_is_read_back_by_the_page() {
    // The prelude replaces `performance.now` to count its calls. The replacement must be what the page reads.
    let html = r#"<html><head><title>x</title></head><body>
        <script>var seen = typeof performance.now; document.title = 'ok:' + seen;</script>
        </body></html>"#;
    let facts = run(&[page("/", html)]);
    assert_eq!(
        facts[0].rendered.as_ref().map(|a| a.title.as_str()),
        Some("ok:function")
    );
}

#[test]
fn zz_debug_prelude() {
    let html = r#"<html><head><title>x</title></head><body><script>var o = {c: 0}; o.c++; var p = {c: 0}; (function () { p.c++; p.c += 1; })(); var q = o; q.c++; var rec = __webfoldRecord; var b = rec.clock; rec.clock++; var a2 = rec.clock; var fn = function () { rec.clock++; }; fn(); document.title = 'T o=' + o.c + ' p=' + p.c + ' q=' + q.c + ' b=' + b + ' a2=' + a2 + ' after=' + rec.clock;</script></body></html>"#;
    let facts = run(&[page("/", html)]);
    eprintln!("DBG title={:?}", facts[0].rendered.as_ref().map(|a| a.title.clone()));
}
