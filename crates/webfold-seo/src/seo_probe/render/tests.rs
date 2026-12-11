//! Offline tests for the render collector: an in-memory backend serves the pages and scripts.

use super::*;
use crate::fetch::{FetchBackend, FetchResponse};
use crate::seo_probe::AuditOptions;
use std::collections::HashMap;
use std::future::Future;
use std::pin::Pin;
use std::sync::atomic::{AtomicUsize, Ordering};

/// Serves fixed bodies by absolute URL; any other URL is a 404. Counts the fetches it answers.
struct MockBackend {
    routes: HashMap<String, (u16, String)>,
    hits: AtomicUsize,
}

impl MockBackend {
    fn with(routes: &[(&str, u16, &str)]) -> Self {
        Self {
            routes: routes
                .iter()
                .map(|(u, s, b)| (u.to_string(), (*s, b.to_string())))
                .collect(),
            hits: AtomicUsize::new(0),
        }
    }

    /// Fetches answered so far.
    fn hits(&self) -> usize {
        self.hits.load(Ordering::Relaxed)
    }
}

impl FetchBackend for MockBackend {
    fn fetch<'a>(
        &'a self,
        url: &'a str,
        _options: &'a FetchOptions,
    ) -> Pin<Box<dyn Future<Output = Result<FetchResponse, String>> + Send + 'a>> {
        self.hits.fetch_add(1, Ordering::Relaxed);
        Box::pin(async move {
            let (status, body) = self
                .routes
                .get(url)
                .cloned()
                .unwrap_or((404, String::new()));
            Ok(FetchResponse {
                status,
                headers: Vec::new(),
                body: body.into_bytes(),
            })
        })
    }
}

const SITE: &str = "https://site.test";

fn page(path: &str, status: u16, html: &str) -> CrawledPage {
    let url = format!("{SITE}{path}");
    CrawledPage {
        final_url: None,
        analysis: crate::seo::analyze(&url, &url, "", html),
        url,
        status,
        html: html.to_string(),
        headers: vec![("content-type".to_string(), "text/html".to_string())],
        fetch_ms: 1,
        ..Default::default()
    }
}

fn run(backend: &MockBackend, pages: &[CrawledPage]) -> Vec<RenderFacts> {
    let rt = tokio::runtime::Runtime::new().expect("runtime");
    let options = AuditOptions::offline();
    let cx = ProbeCx {
        max_pages: 50,
        rt: rt.handle(),
        backend,
        start: SITE,
        origin: SITE,
        options: &options,
    };
    collect(&cx, pages)
}

#[test]
fn inline_script_changes_title_and_adds_link() {
    let html = r#"<html><head><title>Old</title></head><body>
        <p>Hello world</p>
        <script>
          document.title = "New";
          var a = document.createElement("a");
          a.setAttribute("href", "/added");
          document.body.appendChild(a);
        </script></body></html>"#;
    let facts = run(&MockBackend::with(&[]), &[page("/", 200, html)]);
    let f = &facts[0];
    assert!(f.error.is_none(), "error: {:?}", f.error);
    assert!(f.ran);
    assert_eq!(f.rendered.as_ref().map(|a| a.title.as_str()), Some("New"));
    assert!(f.links_added_by_script.iter().any(|h| h == "/added"));
    assert!(f.inline_script_bytes > 0);
    assert!(!f.document_write_used);
    assert!(f.static_text_len > 0);
    assert!(f.rendered_text_len > 0);
}

#[test]
fn external_script_is_fetched_and_inlined() {
    let backend = MockBackend::with(&[(
        "https://site.test/app.js",
        200,
        r#"document.title = "From file";"#,
    )]);
    let html = r#"<html><head><title>Old</title><script src="/app.js"></script></head><body></body></html>"#;
    let facts = run(&backend, &[page("/", 200, html)]);
    let f = &facts[0];
    assert!(f.ran, "error: {:?}", f.error);
    assert!(f.failed_scripts.is_empty());
    assert_eq!(f.external_scripts.len(), 1);
    assert_eq!(f.external_scripts[0].status, 200);
    assert!(f.external_scripts[0].inlined);
    assert_eq!(
        f.rendered.as_ref().map(|a| a.title.as_str()),
        Some("From file")
    );
}

#[test]
fn missing_external_script_is_recorded_as_failed() {
    let html = r#"<html><body><script src="/gone.js"></script></body></html>"#;
    let facts = run(&MockBackend::with(&[]), &[page("/", 200, html)]);
    let f = &facts[0];
    assert!(f.ran, "error: {:?}", f.error);
    assert_eq!(
        f.failed_scripts,
        vec![("https://site.test/gone.js".to_string(), 404)]
    );
}

#[test]
fn throwing_script_is_reported_as_an_exception() {
    let html = r#"<html><body><p>x</p><script>throw new Error("boom");</script></body></html>"#;
    let facts = run(&MockBackend::with(&[]), &[page("/", 200, html)]);
    let f = &facts[0];
    assert!(f.ran, "error: {:?}", f.error);
    assert_eq!(f.js_errors, vec!["Error: boom".to_string()]);
    assert!(f
        .console_entries
        .iter()
        .any(|e| e.source == "exception" && e.text == "Error: boom"));
}

#[test]
fn console_error_call_is_a_console_entry_not_a_js_error() {
    let html = r#"<html><body><p>x</p><script>console.error("bad");</script></body></html>"#;
    let facts = run(&MockBackend::with(&[]), &[page("/", 200, html)]);
    let f = &facts[0];
    assert!(f.ran, "error: {:?}", f.error);
    assert!(f.js_errors.is_empty(), "js_errors: {:?}", f.js_errors);
    assert_eq!(f.console, vec!["bad".to_string()]);
    let entry = &f.console_entries[0];
    assert_eq!(
        (entry.level.as_str(), entry.source.as_str()),
        ("error", "console.error")
    );
}

#[test]
fn button_click_is_recorded_as_one_interaction() {
    let html = r#"<html><head><title>Old</title></head><body>
        <button id="go">Go</button>
        <script>
          document.getElementById("go").addEventListener("click", function () {
            document.title = "clicked";
          });
        </script></body></html>"#;
    let facts = run(&MockBackend::with(&[]), &[page("/", 200, html)]);
    let f = &facts[0];
    assert!(f.ran, "error: {:?}", f.error);
    assert_eq!(
        f.interactions.len(),
        1,
        "interactions: {:?}",
        f.interactions
    );
    assert_eq!(f.interactions[0].kind, "button");
    assert_eq!(f.interactions[0].selector, "button#go[0]");
    assert!(f.interactions[0].error.is_none(), "{:?}", f.interactions[0]);
}

#[test]
fn submit_button_in_form_is_not_clicked() {
    let html = r#"<html><body><form action="/x"><button>Send</button></form>
        <form><input type="submit" value="Go"></form></body></html>"#;
    let facts = run(&MockBackend::with(&[]), &[page("/", 200, html)]);
    let f = &facts[0];
    assert!(f.ran, "error: {:?}", f.error);
    assert!(f.interactions.is_empty(), "{:?}", f.interactions);
}

#[test]
fn non_2xx_page_is_not_rendered() {
    let pages = [page("/missing", 404, "<html><body>gone</body></html>")];
    let facts = run(&MockBackend::with(&[]), &pages);
    assert!(!facts[0].ran);
    assert!(facts[0]
        .error
        .as_deref()
        .is_some_and(|e| e.starts_with("not rendered: ")));
}

#[test]
fn render_budget_limits_rendered_pages() {
    let rt = tokio::runtime::Runtime::new().expect("runtime");
    let backend = MockBackend::with(&[]);
    let options = AuditOptions {
        max_render_pages: 1,
        ..AuditOptions::offline()
    };
    let cx = ProbeCx {
        max_pages: 50,
        rt: rt.handle(),
        backend: &backend,
        start: SITE,
        origin: SITE,
        options: &options,
    };
    let pages = [page("/a", 200, "<p>a</p>"), page("/b", 200, "<p>b</p>")];
    let facts = collect(&cx, &pages);
    assert_eq!(facts.len(), 2);
    assert!(facts[0].ran);
    assert!(!facts[1].ran);
    assert!(facts[1]
        .error
        .as_deref()
        .is_some_and(|e| e.starts_with("not rendered: ")));
}

#[test]
fn malformed_html_does_not_panic() {
    let html = "<div><p></span></div></p>>>&&<script>var x = ;</script><<<table><td>";
    let facts = run(&MockBackend::with(&[]), &[page("/", 200, html)]);
    assert_eq!(facts.len(), 1);
}

#[test]
fn hashbang_and_document_write_are_detected() {
    let html = r##"<html><body><a href="#!/home">Home</a>
        <script>document.write("<p>hi</p>");</script></body></html>"##;
    let facts = run(&MockBackend::with(&[]), &[page("/", 200, html)]);
    let f = &facts[0];
    assert!(f.uses_hashbang_routing);
    assert!(f.document_write_used);
}

const PLAIN: &str = "<html><head><title>Plain</title></head><body><p>x</p></body></html>";

fn one_page(html: &str) -> RenderFacts {
    let mut facts = run(&MockBackend::with(&[]), &[page("/", 200, html)]);
    assert_eq!(facts.len(), 1);
    facts.remove(0)
}

#[test]
fn console_entries_are_empty_when_the_page_logs_nothing() {
    let f = one_page(PLAIN);
    assert!(f.ran, "error: {:?}", f.error);
    assert!(f.console_entries.is_empty(), "{:?}", f.console_entries);
    assert!(f.console.is_empty());
}

#[test]
fn scripts_list_every_executable_script_in_document_order() {
    let backend = MockBackend::with(&[(
        "https://site.test/app.js",
        200,
        "var a = 1;\n//# sourceMappingURL=app.js.map\n",
    )]);
    let html = r#"<html><head><script src="/app.js"></script></head><body>
        <script>var b = 2;</script>
        <script async src="/gone.js"></script>
        <script type="application/ld+json">{"@type": "Thing"}</script>
        </body></html>"#;
    let facts = run(&backend, &[page("/", 200, html)]);
    let f = &facts[0];
    assert!(f.ran, "error: {:?}", f.error);
    assert_eq!(f.scripts.len(), 3, "{:?}", f.scripts);
    let head = &f.scripts[0];
    assert_eq!(head.url, "https://site.test/app.js");
    assert!(!head.inline && head.in_head && head.parser_blocking);
    assert_eq!(head.status, 200);
    assert_eq!(
        head.bytes,
        "var a = 1;\n//# sourceMappingURL=app.js.map\n".len()
    );
    assert!(head.content.is_some());
    assert_eq!(head.source_map_url.as_deref(), Some("app.js.map"));
    assert!(head.evaluate_ms.is_some());
    // no function in it: all of its bytes ran
    assert_eq!(head.executed_bytes, Some(head.bytes as u64));
    let inline = &f.scripts[1];
    assert!(inline.url.is_empty() && inline.inline && !inline.in_head);
    assert_eq!(inline.content.as_deref(), Some("var b = 2;"));
    let gone = &f.scripts[2];
    assert!(gone.is_async && !gone.parser_blocking);
    assert_eq!(gone.status, 404);
    assert!(gone.evaluate_ms.is_none(), "a failed script is not run");
}

#[test]
fn scriptless_page_has_no_scripts() {
    let f = one_page(PLAIN);
    assert!(f.scripts.is_empty());
}

#[test]
fn first_party_source_map_is_fetched_and_checked() {
    let map = r#"{"version":3,"sources":["src/a.ts","src/b.ts"],"mappings":"AAAA","sourcesContent":["x",null]}"#;
    let backend = MockBackend::with(&[
        (
            "https://site.test/app.js",
            200,
            "var a = 1;\n//# sourceMappingURL=app.js.map\n",
        ),
        ("https://site.test/app.js.map", 200, map),
    ]);
    let html = r#"<html><head><script src="/app.js"></script></head><body></body></html>"#;
    let facts = run(&backend, &[page("/", 200, html)]);
    let maps = &facts[0].source_maps;
    assert_eq!(maps.len(), 1, "{maps:?}");
    assert!(maps[0].valid, "{:?}", maps[0]);
    assert_eq!(maps[0].status, 200);
    assert_eq!(
        maps[0].sources,
        vec!["src/a.ts".to_string(), "src/b.ts".to_string()]
    );
    assert_eq!(maps[0].missing_sources_content, 1);
}

#[test]
fn third_party_script_map_is_not_fetched() {
    let html = r#"<html><head><script src="https://cdn.other.test/lib.js"></script></head><body></body></html>"#;
    let backend = MockBackend::with(&[(
        "https://cdn.other.test/lib.js",
        200,
        "var l = 1;\n//# sourceMappingURL=lib.js.map\n",
    )]);
    let facts = run(&backend, &[page("/", 200, html)]);
    assert!(
        facts[0].source_maps.is_empty(),
        "{:?}",
        facts[0].source_maps
    );
}

#[test]
fn tasks_record_the_parse_and_each_script_evaluation() {
    let f = one_page("<html><body><script>var a = 1;</script></body></html>");
    assert!(f.ran, "error: {:?}", f.error);
    assert!(f.tasks.iter().any(|t| t.group == "parseHTML"));
    let script = f
        .tasks
        .iter()
        .find(|t| t.group == "scriptEvaluation")
        .expect("a scriptEvaluation task");
    assert_eq!(script.url, None);
    assert!(!script.forced_reflow, "forced reflow is not observable");
    assert!(f
        .tasks
        .iter()
        .all(|t| t.start_ms >= 0.0 && t.duration_ms >= 0.0));
}

#[test]
fn scriptless_page_has_no_script_evaluation_task() {
    let f = one_page(PLAIN);
    assert!(
        f.tasks.iter().all(|t| t.group != "scriptEvaluation"),
        "{:?}",
        f.tasks
    );
}

#[test]
fn lifecycle_times_and_a_load_listener_run_after_scripts() {
    let html = r#"<html><head><title>Old</title></head><body onunload="track()">
        <script>window.addEventListener("load", function () { document.title = "loaded"; });</script>
        </body></html>"#;
    let f = one_page(html);
    assert!(f.ran, "error: {:?}", f.error);
    assert!(f.dom_content_loaded_ms.is_some());
    assert!(f.load_ms.is_some());
    assert_eq!(
        f.rendered.as_ref().map(|a| a.title.as_str()),
        Some("loaded")
    );
    assert!(f.unload_listener);
    assert!(!f.beforeunload_listener && !f.pagehide_listener);
}

#[test]
fn lifecycle_flags_are_false_without_unload_attributes() {
    let f = one_page(PLAIN);
    assert!(f.dom_content_loaded_ms.is_some());
    assert!(!f.unload_listener && !f.beforeunload_listener && !f.pagehide_listener);
}

#[test]
fn load_time_permission_calls_are_recorded() {
    let html = r#"<html><body><script>
        navigator.geolocation.getCurrentPosition(function () {});
        Notification.requestPermission();
        </script></body></html>"#;
    let f = one_page(html);
    assert!(f.ran, "error: {:?}", f.error);
    assert_eq!(
        f.permission_requests,
        vec!["geolocation".to_string(), "notifications".to_string()]
    );
}

#[test]
fn permission_requests_are_empty_without_permission_calls() {
    assert!(one_page(PLAIN).permission_requests.is_empty());
}

#[test]
fn webmcp_tool_registered_by_script_is_recorded() {
    let html = r#"<html><body><script>navigator.modelContext.registerTool({
        name: "add", description: "Add two numbers",
        inputSchema: {type: "object"}, execute: function () { return 1; }
        });</script></body></html>"#;
    let f = one_page(html);
    assert!(f.ran, "error: {:?}", f.error);
    assert_eq!(f.webmcp_tools.len(), 1, "{:?}", f.webmcp_tools);
    assert_eq!(f.webmcp_tools[0].name, "add");
    assert_eq!(
        f.webmcp_tools[0].description.as_deref(),
        Some("Add two numbers")
    );
    assert!(f.webmcp_tools[0]
        .input_schema_json
        .as_deref()
        .is_some_and(|s| s.contains("object")));
}

#[test]
fn webmcp_tools_are_empty_without_registration() {
    assert!(one_page(PLAIN).webmcp_tools.is_empty());
}

#[test]
fn executed_bytes_leave_out_only_the_functions_that_never_ran() {
    // `unused` is never called and holds a multi-byte string, so the byte count is what is checked
    let unused = r#"function unused(){return "ü";}"#;
    let body = format!(r#"function used(){{return 1;}}{unused}used();"#);
    let html = format!("<html><body><script>{body}</script></body></html>");
    let f = one_page(&html);
    assert!(f.ran, "error: {:?}", f.error);
    let run = &f.scripts[0];
    assert_eq!(run.bytes, body.len());
    assert_eq!(run.executed_bytes, Some((body.len() - unused.len()) as u64));
}

#[test]
fn user_timings_are_read_from_the_runtime_timeline() {
    let f = one_page(
        r#"<html><body><script>performance.mark("m1"); performance.measure("m2", "m1");</script></body></html>"#,
    );
    assert!(f.ran, "error: {:?}", f.error);
    let seen: Vec<(&str, &str)> = f
        .user_timings
        .iter()
        .map(|t| (t.name.as_str(), t.kind))
        .collect();
    assert_eq!(seen, vec![("m1", "mark"), ("m2", "measure")]);
}

#[test]
fn user_timings_are_empty_when_the_page_sets_none() {
    assert!(one_page(PLAIN).user_timings.is_empty());
}

#[test]
fn deprecated_document_write_is_named() {
    let f = one_page(r#"<html><body><script>document.write("<p>x</p>");</script></body></html>"#);
    assert!(
        f.deprecated_apis.contains(&"document.write".to_string()),
        "{:?}",
        f.deprecated_apis
    );
}

#[test]
fn deprecated_apis_are_empty_on_a_plain_page() {
    assert!(one_page(PLAIN).deprecated_apis.is_empty());
}

#[test]
fn paste_attribute_listener_is_recorded_with_cancel() {
    let f = one_page(r#"<html><body><input id="q" onpaste="return false"></body></html>"#);
    assert_eq!(
        f.listeners,
        vec![ListenerFact {
            selector: "input#q".to_string(),
            event: "paste".to_string(),
            passive: Some(false),
            cancels_default: Some(true),
            tag_ordinal: Some(0),
        }]
    );
}

#[test]
fn listeners_are_empty_without_event_attributes() {
    assert!(one_page(r#"<html><body><input id="q"></body></html>"#)
        .listeners
        .is_empty());
}

#[test]
fn fetch_and_inserted_script_are_script_requests() {
    let html = r#"<html><body><script>
        fetch("/api/items");
        var s = document.createElement("script");
        s.src = "/late.js";
        document.body.appendChild(s);
        </script></body></html>"#;
    let f = one_page(html);
    assert!(f.ran, "error: {:?}", f.error);
    assert!(
        f.script_requests.contains(&ScriptRequestFact {
            url: "https://site.test/api/items".to_string(),
            kind: "fetch",
            status: None,
            blocked: None,
        }),
        "{:?}",
        f.script_requests
    );
    assert!(
        f.script_requests.contains(&ScriptRequestFact {
            url: "https://site.test/late.js".to_string(),
            kind: "dynamic-script",
            status: None,
            blocked: None,
        }),
        "{:?}",
        f.script_requests
    );
}

#[test]
fn script_requests_are_empty_on_a_plain_page() {
    assert!(one_page(PLAIN).script_requests.is_empty());
}

#[test]
fn unsupported_host_write_is_not_a_page_error() {
    let f =
        one_page(r#"<html><body><script>document.domain = "site.test";</script></body></html>"#);
    assert!(f.ran, "error: {:?}", f.error);
    assert!(f.js_errors.is_empty(), "js_errors: {:?}", f.js_errors);
    assert_eq!(
        f.unsupported_features.len(),
        1,
        "{:?}",
        f.unsupported_features
    );
}

/// Page whose content is added by `snippet` (run as page script), checked in `rendered_html` and the rendered analysis.
fn inserted_content_page(snippet: &str) -> String {
    format!(
        r#"<html><head><title>T</title></head><body><main id="root"></main>
        <script>{snippet}</script></body></html>"#
    )
}

fn assert_inserted(f: &RenderFacts, marker: &str) {
    assert!(f.ran, "error: {:?}", f.error);
    assert!(
        // the heading the script built, not the script's own text (which now stays in the DOM, as in a browser)
        f.rendered_html.contains(&format!(">{marker}</h2>")),
        "rendered_html lacks {marker}: {}",
        f.rendered_html
    );
    let analysis = f.rendered.as_ref().expect("rendered analysis");
    assert!(
        analysis.headings.iter().any(|h| h.text == marker),
        "rendered analysis lacks {marker}: {:?}",
        analysis.headings
    );
}

const INSERT: &str = r#"var h = document.createElement("h2"); h.textContent = "%M%"; document.getElementById("root").appendChild(h);"#;

fn insert_with(marker: &str) -> String {
    INSERT.replace("%M%", marker)
}

#[test]
fn content_inserted_on_dom_content_loaded_reaches_the_rendered_dom() {
    let snippet = format!(
        r#"document.addEventListener("DOMContentLoaded", function () {{ {} }});"#,
        insert_with("dcl-content")
    );
    let f = one_page(&inserted_content_page(&snippet));
    assert_inserted(&f, "dcl-content");
}

#[test]
fn content_inserted_by_a_zero_delay_timer_reaches_the_rendered_dom() {
    let snippet = format!(
        "setTimeout(function () {{ {} }}, 0);",
        insert_with("timer0-content")
    );
    let f = one_page(&inserted_content_page(&snippet));
    assert_inserted(&f, "timer0-content");
    assert!(f
        .tasks
        .iter()
        .any(|t| t.group == "other" && t.url.is_none()));
}

#[test]
fn content_inserted_by_a_one_second_timer_reaches_the_rendered_dom() {
    let snippet = format!(
        "setTimeout(function () {{ {} }}, 1000);",
        insert_with("timer1s-content")
    );
    let f = one_page(&inserted_content_page(&snippet));
    assert_inserted(&f, "timer1s-content");
}

#[test]
fn timer_beyond_the_virtual_window_is_not_pumped() {
    let snippet = format!(
        "setTimeout(function () {{ {} }}, 60000);",
        insert_with("late-content")
    );
    let f = one_page(&inserted_content_page(&snippet));
    assert!(f.ran, "error: {:?}", f.error);
    assert!(!f.rendered_html.contains(">late-content</h2>"));
}

#[test]
fn content_inserted_in_a_resolved_promise_reaches_the_rendered_dom() {
    let snippet = format!(
        "Promise.resolve().then(function () {{ {} }});",
        insert_with("promise-content")
    );
    let f = one_page(&inserted_content_page(&snippet));
    assert_inserted(&f, "promise-content");
}

#[test]
fn content_inserted_by_a_deferred_external_script_reaches_the_rendered_dom() {
    let backend = MockBackend::with(&[(
        "https://site.test/late.js",
        200,
        &insert_with("defer-content"),
    )]);
    let html = r#"<html><head><title>T</title><script src="/late.js" defer></script></head>
        <body><main id="root"></main></body></html>"#;
    let facts = run(&backend, &[page("/", 200, html)]);
    assert_inserted(&facts[0], "defer-content");
    assert!(
        facts[0].scripts[0].parser_blocking == false,
        "defer script does not block the parser"
    );
}

#[test]
fn window_unload_listener_from_add_event_listener_is_flagged() {
    let f = one_page(
        r#"<html><body><script>window.addEventListener("pagehide", function () {});</script></body></html>"#,
    );
    assert!(f.ran, "error: {:?}", f.error);
    assert!(f.pagehide_listener);
    assert!(!f.unload_listener && !f.beforeunload_listener);
}

#[test]
fn element_paste_listener_from_add_event_listener_is_recorded() {
    let f = one_page(
        r#"<html><body><input id="q"><script>
            document.getElementById("q").addEventListener("paste", function () {});
            </script></body></html>"#,
    );
    assert!(f.ran, "error: {:?}", f.error);
    let fact = f
        .listeners
        .iter()
        .find(|l| l.selector == "input#q" && l.event == "paste")
        .unwrap_or_else(|| panic!("no paste listener: {:?}", f.listeners));
    assert_eq!(fact.passive, None);
    assert_eq!(fact.cancels_default, None);
}

#[test]
fn no_add_event_listener_means_no_window_lifecycle_flags() {
    let f = one_page(PLAIN);
    assert!(!f.unload_listener && !f.beforeunload_listener && !f.pagehide_listener);
}

/// The selector and the predicate are one fact: `clickable_candidates` takes its set from
/// `CLICKABLE_SELECTOR` through the shared matcher, and `clickable_kind` names each match. Each clause of the
/// selector must name an element kind the predicate returns, so a clause cannot be added on one side alone.
#[test]
fn the_clickable_selector_and_the_kind_predicate_name_the_same_kinds() {
    let clauses: Vec<&str> = CLICKABLE_SELECTOR.split(", ").collect();
    assert_eq!(
        clauses,
        vec![
            "button",
            "a[href^=\"#\"]",
            "[role=\"button\"]",
            "input[type=\"button\" i]",
            "input[type=\"submit\" i]",
        ],
        "the selector changed: `clickable_kind` must accept exactly these and nothing else"
    );
    let kinds = ["button", "hash-link", "role-button", "input"];
    for kind in kinds {
        assert!(
            clauses.iter().any(|c| match kind {
                "button" => *c == "button",
                "hash-link" => c.starts_with("a[href^"),
                "role-button" => c.starts_with("[role="),
                "input" => c.starts_with("input["),
                _ => false,
            }),
            "{kind} has no clause in CLICKABLE_SELECTOR: {clauses:?}"
        );
    }
}

/// The candidates are the selector's matches, in document order, and nothing else: the CSS matcher and the kind
/// predicate select the same elements from the same document.
#[test]
fn the_clickable_candidates_are_the_selector_matches() {
    let html = r##"<html><body>
        <button id="b">B</button>
        <a href="#top">Top</a>
        <a href="/elsewhere">Other</a>
        <div role="button" id="r">R</div>
        <input type="BUTTON" value="x">
        <input type="submit" value="y">
        <input type="text" value="z">
        <span>plain</span>
    </body></html>"##;
    let (doc, _) = crate::headless::build_document_checked(html, SITE);
    let candidates = clickable_candidates(&doc);
    assert_eq!(
        candidates.iter().map(|c| c.kind).collect::<Vec<_>>(),
        vec!["button", "hash-link", "role-button", "input", "input"]
    );
    assert_eq!(
        candidates.iter().map(|c| c.index).collect::<Vec<_>>(),
        vec![0, 1, 2, 3, 4]
    );
    assert_eq!(
        crate::css::select_all(&doc, CLICKABLE_SELECTOR),
        candidates.iter().map(|c| c.element).collect::<Vec<_>>()
    );
}

/// The seven facts `src/mcp/site_audit.rs` and `src/seo_rules/security/console.rs` read. Each is produced by the
/// collector; a field dropped from `RenderFacts` breaks this test at compile time, which is how main broke.
#[test]
fn every_fact_the_site_audit_reads_is_produced() {
    let html = r#"<html><head><title>T</title></head><body><p>x</p><script>
        console.error("boom");
        fetch("/api/data");
        location.href = "/next";
        document.domain = "site.test";
    </script></body></html>"#;
    let f = one_page(html);
    assert!(f.ran, "error: {:?}", f.error);
    assert!(
        f.console_entries
            .iter()
            .any(|e| e.level == "error" && e.text.contains("boom")),
        "{:?}",
        f.console_entries
    );
    assert!(
        f.deprecated_apis
            .iter()
            .any(|a| a == "document.domain setter"),
        "{:?}",
        f.deprecated_apis
    );
    assert!(
        f.script_requests
            .iter()
            .any(|r| r.kind == "fetch" && r.url.ends_with("/api/data")),
        "{:?}",
        f.script_requests
    );
    assert!(
        f.script_navigations.iter().any(|u| u.ends_with("/next")),
        "{:?}",
        f.script_navigations
    );
    assert_eq!(
        f.unsupported_features.len(),
        1,
        "the `document.domain` write is a runtime gap, not a page error: {:?}",
        f.unsupported_features
    );
    assert!(!f.script_budget_exhausted);
    assert!(!f.script_request_budget_exhausted);
}

/// One script named by three pages is fetched once for the audit, not once per page.
#[test]
fn an_external_script_is_fetched_once_for_the_whole_audit() {
    let backend =
        MockBackend::with(&[("https://site.test/app.js", 200, "document.title = 'app';")]);
    let html = r#"<html><head><title>Old</title><script src="/app.js"></script></head><body><p>x</p></body></html>"#;
    let pages: Vec<CrawledPage> = ["/a", "/b", "/c"]
        .iter()
        .map(|path| page(path, 200, html))
        .collect();
    let facts = run(&backend, &pages);
    assert!(
        facts.iter().all(|f| f.ran),
        "{:?}",
        facts.iter().map(|f| &f.error).collect::<Vec<_>>()
    );
    assert_eq!(backend.hits(), 1, "three pages name one script");
}
