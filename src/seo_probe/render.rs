//! One entry per crawled page, index-aligned with `pages`. Runs the page's scripts in webfold's engine and records the rendered DOM, console output and script errors.
//!
//! Contract: this file owns `RenderFacts` and `collect`. Add fields to `RenderFacts` as needed; every field
//! needs a doc comment saying what it holds and when it is empty.
//!
//! Each rendered page runs in a fresh `crate::engine::Engine`. External scripts are fetched through the audit's
//! fetch backend and inlined before the document is committed, because the engine only loads external scripts
//! when it has a network context. Interactions are synthetic: a `click()` is dispatched on clickable elements and
//! its duration recorded. Nothing here judges the facts.

use super::ProbeCx;
use crate::dom::{ChildRef, Document, Element};
use crate::fetch::FetchOptions;
use crate::seo::SeoAnalysis;
use crate::seo_audit::CrawledPage;
use std::collections::HashSet;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::time::Instant;

/// Script budget for one page's document and its scripts, in milliseconds.
const SCRIPT_BUDGET_MS: u64 = 3000;
/// External scripts fetched per page.
const MAX_EXTERNAL_SCRIPTS: usize = 30;
/// Largest external script body that is inlined, in bytes.
const MAX_SCRIPT_BYTES: usize = 2 * 1024 * 1024;
/// Clickable elements dispatched per page.
const MAX_INTERACTIONS: usize = 10;
/// Hrefs recorded in `links_added_by_script`.
const MAX_ADDED_LINKS: usize = 200;
/// Elements visited per walk; a bound against a mutated DOM that loops.
const MAX_WALK_NODES: usize = 200_000;
/// The clickable selector. Interaction indexes count matches of this selector in document order.
const CLICKABLE_SELECTOR: &str = r##"button, a[href^="#"], [role="button"], input[type="button"], input[type="submit"]"##;

/// One external script the page referenced, in document order. Empty when the page has no `<script src>`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ScriptFact {
    /// Absolute URL the script was fetched from.
    pub url: String,
    /// Body length in bytes. 0 when the request errored.
    pub bytes: usize,
    /// HTTP status of the fetch. 0 when the request errored.
    pub status: u16,
    /// True when the body was inlined into the document and so ran. False for a non-2xx response, a body over
    /// `MAX_SCRIPT_BYTES`, or a body containing `</script`.
    pub inlined: bool,
}

/// One synthetic click on a clickable element of the rendered DOM.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct InteractionFact {
    /// The element's tag, its `#id` when it has one, and its index among the clickable selector's matches in
    /// document order (for example `button#save[2]`).
    pub selector: String,
    /// `button`, `hash-link` (an `a[href^="#"]`), `role-button` or `input`.
    pub kind: String,
    /// Wall-clock milliseconds the dispatched `click()` call took.
    pub handler_ms: u64,
    /// The engine's error text when the call failed. None when it ran.
    pub error: Option<String>,
}

/// See the module doc. Every field is empty, zero or `None` when the fact was not collected.
#[derive(Debug, Clone, Default)]
pub struct RenderFacts {
    /// Why collection failed or was skipped, when it was. Skipped pages read `not rendered: <reason>`; a page
    /// whose engine run failed carries the engine's error text.
    pub error: Option<String>,
    /// True when webfold's engine installed the document and ran its scripts.
    pub ran: bool,
    /// The DOM serialised after scripts ran. Empty when `ran` is false.
    pub rendered_html: String,
    /// Console lines the page's scripts wrote, in order. Empty when the engine recorded none.
    pub console: Vec<String>,
    /// Uncaught script errors, one message each, plus console lines that begin with `error`. Empty when none.
    pub js_errors: Vec<String>,
    /// Wall-clock milliseconds spent installing the document and running its scripts.
    pub script_ms: u64,
    /// External scripts referenced by the static HTML, in document order. Empty when there are none or the page
    /// was not rendered.
    pub external_scripts: Vec<ScriptFact>,
    /// `(url, status)` for each external script that could not be loaded: status 0 when the request errored,
    /// otherwise the non-2xx HTTP status. Empty when every script loaded.
    pub failed_scripts: Vec<(String, u16)>,
    /// Total bytes of inline (no `src`) JavaScript in the static HTML. 0 when there is none.
    pub inline_script_bytes: usize,
    /// The same SEO analysis the crawl runs on the static HTML, run on `rendered_html`. None when `ran` is false.
    pub rendered: Option<SeoAnalysis>,
    /// Visible text characters (non-whitespace, outside script, style, noscript, template and head) in the
    /// static HTML. 0 when the static HTML could not be parsed.
    pub static_text_len: usize,
    /// Visible text characters in the rendered DOM, counted as `static_text_len`. 0 when `ran` is false.
    pub rendered_text_len: usize,
    /// Elements reachable from the document element in the static HTML.
    pub static_node_count: usize,
    /// Elements reachable from the document element in the rendered DOM. 0 when `ran` is false.
    pub rendered_node_count: usize,
    /// Hrefs of `<a>` elements in the rendered DOM that the static HTML did not have, in document order, deduplicated
    /// and capped at 200. Empty when none were added or `ran` is false.
    pub links_added_by_script: Vec<String>,
    /// True when a script's source text (inline or fetched and inlined) contains `document.write(`.
    pub document_write_used: bool,
    /// True when an `<a href>` in the static or rendered DOM contains `#!`.
    pub uses_hashbang_routing: bool,
    /// Synthetic clicks, at most 10, in document order. Empty when `ran` is false or no element is clickable.
    /// A click is skipped when it would submit a form or sits in a form with an `action`.
    pub interactions: Vec<InteractionFact>,
    /// Keys present in localStorage or sessionStorage after scripts and interactions ran, sorted and
    /// deduplicated. The engine starts each page with empty storage, so these are what the page wrote.
    pub storage_writes: Vec<String>,
}

/// One entry per crawled page, index-aligned with `pages`. Runs the page's scripts in webfold's engine and records the rendered DOM, console output and script errors.
///
/// Only the first `options.max_render_pages` pages with a 2xx status are rendered; every other page gets a default
/// entry whose `error` reads `not rendered: <reason>`. With `options.render` false, no page is rendered.
pub fn collect(cx: &ProbeCx<'_>, pages: &[CrawledPage]) -> Vec<RenderFacts> {
    let mut out = Vec::with_capacity(pages.len());
    let mut rendered = 0usize;
    for page in pages {
        if !cx.options.render {
            out.push(not_rendered("rendering is disabled in the audit options"));
            continue;
        }
        if !(200..300).contains(&page.status) {
            out.push(not_rendered(&format!("HTTP status {}", page.status)));
            continue;
        }
        if rendered >= cx.options.max_render_pages {
            out.push(not_rendered("render page budget reached"));
            continue;
        }
        rendered += 1;
        let facts = match catch_unwind(AssertUnwindSafe(|| render_page(cx, page))) {
            Ok(facts) => facts,
            Err(_) => RenderFacts {
                error: Some("engine panicked while rendering this page".to_string()),
                ..RenderFacts::default()
            },
        };
        out.push(facts);
    }
    out
}

fn not_rendered(reason: &str) -> RenderFacts {
    RenderFacts {
        error: Some(format!("not rendered: {reason}")),
        ..RenderFacts::default()
    }
}

/// Fetch, inline and run one page. Returns facts; never panics on its own (the caller catches engine panics).
fn render_page(cx: &ProbeCx<'_>, page: &CrawledPage) -> RenderFacts {
    let mut facts = RenderFacts::default();
    let base = page.url.as_str();

    let (mut doc, depth_exceeded) = crate::headless::build_document_checked(&page.html, base);
    if depth_exceeded {
        facts.error = Some(format!(
            "HTML exceeds the maximum DOM nesting depth of {}",
            crate::headless::MAX_DOM_DEPTH
        ));
        return facts;
    }
    facts.static_text_len = visible_text_chars(&doc);
    facts.static_node_count = reachable_elements(&doc, None).len();
    let static_hrefs = anchor_hrefs(&doc);
    let static_set: HashSet<&str> = static_hrefs.iter().map(String::as_str).collect();

    // Fetch and inline external scripts, in document order.
    let script_idx: Vec<usize> = reachable_elements(&doc, None)
        .into_iter()
        .filter(|&i| doc.elements[i].tag_name.eq_ignore_ascii_case("script"))
        .collect();
    let mut sources: Vec<String> = Vec::new();
    let mut fetched = 0usize;
    let mut changed = false;
    for idx in script_idx {
        let el = &doc.elements[idx];
        if !is_javascript_type(el) {
            continue;
        }
        let src = el.attr("src").map(str::to_string);
        match src {
            None => {
                let text = doc.inner_text(idx);
                facts.inline_script_bytes += text.len();
                sources.push(text);
            }
            Some(src) => {
                if fetched >= MAX_EXTERNAL_SCRIPTS {
                    continue;
                }
                // Unresolvable sources (javascript:, data:, empty) are not network scripts: nothing to fetch.
                let Some(abs) = crate::crawl_plan::resolve(base, &src) else {
                    continue;
                };
                fetched += 1;
                match cx.rt.block_on(cx.backend.fetch(&abs, &FetchOptions::default())) {
                    Err(_) => {
                        facts.external_scripts.push(ScriptFact {
                            url: abs.clone(),
                            bytes: 0,
                            status: 0,
                            inlined: false,
                        });
                        facts.failed_scripts.push((abs, 0));
                    }
                    Ok(resp) => {
                        let bytes = resp.body.len();
                        let mut fact = ScriptFact {
                            url: abs.clone(),
                            bytes,
                            status: resp.status,
                            inlined: false,
                        };
                        if !(200..300).contains(&resp.status) {
                            facts.failed_scripts.push((abs, resp.status));
                            facts.external_scripts.push(fact);
                            continue;
                        }
                        if bytes <= MAX_SCRIPT_BYTES {
                            let text = String::from_utf8_lossy(&resp.body).into_owned();
                            if !text.to_ascii_lowercase().contains("</script") {
                                // Replace the src attribute with the fetched text, so the engine runs it inline.
                                doc.elements[idx].remove_attr("src");
                                doc.set_text_content(idx, &text);
                                changed = true;
                                fact.inlined = true;
                                sources.push(text);
                            }
                        }
                        facts.external_scripts.push(fact);
                    }
                }
            }
        }
    }
    facts.document_write_used = sources.iter().any(|s| s.contains("document.write("));
    let engine_html = if changed { doc.serialize_html() } else { page.html.clone() };

    // Run the document in a fresh engine.
    let mut engine = crate::engine::Engine::new();
    engine.set_js_budget_ms(SCRIPT_BUDGET_MS);
    engine.set_markdown_on_load(false);
    let pid = engine.new_page(base);
    let started = Instant::now();
    let committed = cx.rt.block_on(engine.commit_document(
        pid,
        base,
        &engine_html,
        page.status,
        page.headers.clone(),
    ));
    facts.script_ms = elapsed_ms(started);
    if let Err(e) = committed {
        facts.error = Some(e);
        return facts;
    }
    facts.ran = true;
    facts.console = engine
        .console(pid)
        .map(|lines| lines.to_vec())
        .unwrap_or_default();
    facts.js_errors = engine.take_script_errors(pid);
    facts.js_errors.extend(
        facts
            .console
            .iter()
            .filter(|line| line.to_ascii_lowercase().starts_with("error"))
            .cloned(),
    );

    // Read the rendered DOM. The borrow of `engine` ends with this block.
    let candidates = {
        let Some(live) = engine.page_document(pid) else {
            facts.error = Some("engine has no document after commit".to_string());
            return facts;
        };
        facts.rendered_html = live.serialize_html();
        facts.rendered_text_len = visible_text_chars(live);
        facts.rendered_node_count = reachable_elements(live, None).len();
        let rendered_hrefs = anchor_hrefs(live);
        let mut seen: HashSet<&str> = HashSet::new();
        for href in &rendered_hrefs {
            if facts.links_added_by_script.len() >= MAX_ADDED_LINKS {
                break;
            }
            if !static_set.contains(href.as_str()) && seen.insert(href.as_str()) {
                facts.links_added_by_script.push(href.clone());
            }
        }
        facts.uses_hashbang_routing = rendered_hrefs
            .iter()
            .chain(static_hrefs.iter())
            .any(|h| h.contains("#!"));
        clickable_candidates(live)
    };

    // The rendered analysis, built as `crate::mcp::site_audit` builds its static one.
    let blocks = crate::html_extract::to_blocks(&facts.rendered_html, base);
    let (md, _, _) = crate::html_extract::render(&blocks, None, 1);
    facts.rendered = Some(crate::seo::analyze(base, base, &md, &facts.rendered_html));

    // Synthetic clicks. Stop when a click moves the page to another document.
    let start_url = strip_fragment(base).to_string();
    for candidate in candidates.iter().filter(|c| !c.skip).take(MAX_INTERACTIONS) {
        let js = format!(
            "document.querySelectorAll('{CLICKABLE_SELECTOR}')[{}].click()",
            candidate.index
        );
        let started = Instant::now();
        let result = cx.rt.block_on(engine.evaluate_async(pid, &js));
        let handler_ms = elapsed_ms(started);
        facts.interactions.push(InteractionFact {
            selector: format!("{}{}[{}]", candidate.tag, candidate.id, candidate.index),
            kind: candidate.kind.to_string(),
            handler_ms,
            error: result.err(),
        });
        let moved = engine
            .page_url(pid)
            .is_some_and(|u| strip_fragment(u) != start_url);
        if moved {
            break;
        }
    }
    facts.js_errors.extend(engine.take_script_errors(pid));

    let mut keys: Vec<String> = engine
        .storage_items(pid, true)
        .into_iter()
        .chain(engine.storage_items(pid, false))
        .map(|(k, _)| k)
        .collect();
    keys.sort();
    keys.dedup();
    facts.storage_writes = keys;
    facts
}

/// One element that matches the clickable selector.
struct Candidate {
    /// Index among all matches of `CLICKABLE_SELECTOR`, in document order.
    index: usize,
    tag: String,
    /// ` #id` text for the selector field, or empty.
    id: String,
    kind: &'static str,
    /// True when clicking would submit a form, or the element sits in a form with an `action`.
    skip: bool,
}

/// Every element matching `CLICKABLE_SELECTOR`, in document order, with the skip decision made.
fn clickable_candidates(doc: &Document) -> Vec<Candidate> {
    let mut in_action_form: HashSet<usize> = HashSet::new();
    let mut in_form: HashSet<usize> = HashSet::new();
    for form in reachable_elements(doc, None) {
        if !doc.elements[form].tag_name.eq_ignore_ascii_case("form") {
            continue;
        }
        let has_action = doc.elements[form].attr("action").is_some();
        for desc in reachable_elements(doc, Some(form)) {
            in_form.insert(desc);
            if has_action {
                in_action_form.insert(desc);
            }
        }
    }

    let mut out = Vec::new();
    for idx in reachable_elements(doc, None) {
        let el = &doc.elements[idx];
        let Some(kind) = clickable_kind(el) else {
            continue;
        };
        let skip = in_action_form.contains(&idx)
            || (in_form.contains(&idx) && would_submit(el));
        let index = out.len();
        let id = el
            .attr("id")
            .filter(|v| !v.is_empty())
            .map(|v| format!("#{v}"))
            .unwrap_or_default();
        out.push(Candidate {
            index,
            tag: el.tag_name.to_ascii_lowercase(),
            id,
            kind,
            skip,
        });
    }
    out
}

/// The kind of clickable element, or None when the element does not match `CLICKABLE_SELECTOR`.
fn clickable_kind(el: &Element) -> Option<&'static str> {
    let tag = el.tag_name.to_ascii_lowercase();
    if tag == "button" {
        return Some("button");
    }
    if tag == "a" && el.attr("href").is_some_and(|h| h.starts_with('#')) {
        return Some("hash-link");
    }
    if el.attr("role") == Some("button") {
        return Some("role-button");
    }
    if tag == "input"
        && el
            .attr("type")
            .is_some_and(|t| t.eq_ignore_ascii_case("button") || t.eq_ignore_ascii_case("submit"))
    {
        return Some("input");
    }
    None
}

/// True when a click on this button or input would submit its form.
fn would_submit(el: &Element) -> bool {
    let tag = el.tag_name.to_ascii_lowercase();
    let ty = el.attr("type").map(|t| t.trim().to_ascii_lowercase());
    match tag.as_str() {
        "button" => !matches!(ty.as_deref(), Some("button") | Some("reset")),
        "input" => matches!(ty.as_deref(), Some("submit") | Some("image")),
        _ => false,
    }
}

/// Whether a `<script>` element's type is JavaScript (absent, empty, or a JavaScript MIME type or `module`).
fn is_javascript_type(el: &Element) -> bool {
    match el.attr("type").map(|t| t.trim().to_ascii_lowercase()) {
        None => true,
        Some(t) => matches!(
            t.as_str(),
            "" | "text/javascript"
                | "application/javascript"
                | "application/x-javascript"
                | "text/ecmascript"
                | "application/ecmascript"
                | "application/x-ecmascript"
                | "text/jscript"
                | "text/livescript"
                | "module"
        ),
    }
}

/// Elements reachable from `root` (the document element when None), in document order. Subtrees of script, style,
/// noscript, template and head are excluded only by the visible-text walk, not here.
fn reachable_elements(doc: &Document, root: Option<usize>) -> Vec<usize> {
    let mut out = Vec::new();
    let Some(start) = root.or(doc.document_element) else {
        return out;
    };
    let mut stack = vec![start];
    while let Some(idx) = stack.pop() {
        let Some(el) = doc.elements.get(idx) else {
            continue;
        };
        out.push(idx);
        if out.len() >= MAX_WALK_NODES {
            break;
        }
        for child in el.node.children.iter().rev() {
            if let ChildRef::Element(c) = child {
                stack.push(*c);
            }
        }
    }
    out
}

/// Non-whitespace characters of text outside script, style, noscript, template and head.
fn visible_text_chars(doc: &Document) -> usize {
    const HIDDEN: [&str; 5] = ["script", "style", "noscript", "template", "head"];
    let mut count = 0usize;
    let mut stack: Vec<usize> = doc.document_element.into_iter().collect();
    let mut visited = 0usize;
    while let Some(idx) = stack.pop() {
        let Some(el) = doc.elements.get(idx) else {
            continue;
        };
        visited += 1;
        if visited >= MAX_WALK_NODES {
            break;
        }
        if HIDDEN.iter().any(|h| el.tag_name.eq_ignore_ascii_case(h)) {
            continue;
        }
        for child in el.node.children.iter().rev() {
            match child {
                ChildRef::Element(c) => stack.push(*c),
                ChildRef::Text(t) => {
                    if let Some(node) = doc.nodes.get(*t) {
                        count += node.node_value.chars().filter(|c| !c.is_whitespace()).count();
                    }
                }
            }
        }
    }
    count
}

/// Hrefs of every `<a>` element reachable from the document element, in document order.
fn anchor_hrefs(doc: &Document) -> Vec<String> {
    reachable_elements(doc, None)
        .into_iter()
        .filter_map(|i| {
            let el = &doc.elements[i];
            if el.tag_name.eq_ignore_ascii_case("a") {
                el.attr("href").map(str::to_string)
            } else {
                None
            }
        })
        .collect()
}

/// The URL without its fragment.
fn strip_fragment(url: &str) -> &str {
    url.split('#').next().unwrap_or(url)
}

fn elapsed_ms(started: Instant) -> u64 {
    u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fetch::{FetchBackend, FetchResponse};
    use crate::seo_probe::AuditOptions;
    use std::collections::HashMap;
    use std::future::Future;
    use std::pin::Pin;

    /// Serves fixed bodies by absolute URL; any other URL is a 404.
    struct MockBackend {
        routes: HashMap<String, (u16, String)>,
    }

    impl MockBackend {
        fn with(routes: &[(&str, u16, &str)]) -> Self {
            Self {
                routes: routes
                    .iter()
                    .map(|(u, s, b)| (u.to_string(), (*s, b.to_string())))
                    .collect(),
            }
        }
    }

    impl FetchBackend for MockBackend {
        fn fetch<'a>(
            &'a self,
            url: &'a str,
            _options: &'a FetchOptions,
        ) -> Pin<Box<dyn Future<Output = Result<FetchResponse, String>> + Send + 'a>> {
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
            analysis: crate::seo::analyze(&url, &url, "", html),
            url,
            status,
            html: html.to_string(),
            headers: vec![("content-type".to_string(), "text/html".to_string())],
            fetch_ms: 1,
        }
    }

    fn run(backend: &MockBackend, pages: &[CrawledPage]) -> Vec<RenderFacts> {
        let rt = tokio::runtime::Runtime::new().expect("runtime");
        let options = AuditOptions::offline();
        let cx = ProbeCx {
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
        assert_eq!(f.rendered.as_ref().map(|a| a.title.as_str()), Some("From file"));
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
    fn throwing_script_records_js_error_and_still_runs() {
        let html = r#"<html><body><p>x</p><script>throw new Error("boom");</script></body></html>"#;
        let facts = run(&MockBackend::with(&[]), &[page("/", 200, html)]);
        let f = &facts[0];
        assert!(f.ran, "error: {:?}", f.error);
        assert!(!f.js_errors.is_empty(), "no js_errors recorded");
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
        assert_eq!(f.interactions.len(), 1, "interactions: {:?}", f.interactions);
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
        assert!(facts[1].error.as_deref().is_some_and(|e| e.starts_with("not rendered: ")));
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
}
#[cfg(test)]
mod debug_probe {
    #[test]
    fn dbg_probe() {
        let html = r#"<html><head><title>Old</title></head><body><p>Hello</p><script src="/gone.js"></script><script>document.title = "New";</script></body></html>"#;
        let (doc, d) = crate::headless::build_document_checked(html, "https://site.test/");
        eprintln!("DBG depth={d} root={:?} elements={} nodes={}", doc.document_element, doc.elements.len(), doc.nodes.len());
        for (i, el) in doc.elements.iter().enumerate() {
            eprintln!("DBG el {i} tag={:?} children={:?} src={:?}", el.tag_name, el.node.children, el.attr("src"));
        }
        let mut e = crate::engine::Engine::new();
        e.set_js_budget_ms(3000);
        e.set_markdown_on_load(false);
        let pid = e.new_page("https://site.test/");
        let rt = tokio::runtime::Runtime::new().unwrap();
        let r = rt.block_on(e.commit_document(pid, "https://site.test/", html, 200, vec![]));
        eprintln!("DBG commit={:?}", r.map(|s| s.len()));
        let errs = e.take_script_errors(pid); eprintln!("DBG console={:?} errs={:?}", e.console(pid), errs);
        if let Some(d) = e.page_document(pid) { eprintln!("DBG live={}", d.serialize_html()); }
    }
}
