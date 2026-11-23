//! One entry per crawled page, index-aligned with `pages`. Runs the page's scripts in webfold's engine and records the rendered DOM, console output and script errors.
//!
//! Contract: this file owns `RenderFacts` and `collect`. Add fields to `RenderFacts` as needed; every field
//! needs a doc comment saying what it holds and when it is empty.
//!
//! Each rendered page runs in a fresh `crate::engine::Engine`. External scripts are fetched through the audit's
//! fetch backend and inlined before the document is committed, because the engine only loads external scripts
//! when it has a network context. Interactions are synthetic: a `click()` is dispatched on clickable elements and
//! its duration recorded. Nothing here judges the facts.

mod console;
mod facts;
mod runtime;
mod sourcemap;
mod static_scan;

pub use facts::{
    ConsoleEntry, ListenerFact, ScriptRequestFact, ScriptRun, SourceMapFact, TaskFact, UserTimingFact,
    WebMcpToolFact,
};

use super::ProbeCx;
use crate::dom::{ChildRef, Document, Element};
use crate::fetch::FetchOptions;
use crate::seo::SeoAnalysis;
use crate::seo_audit::CrawledPage;
use console::{classify, console_entry, exception_entry, Failure};
use runtime::{dispatch_lifecycle, eval_source, install_prelude, read_record, webmcp_tools, Lifecycle};
use std::collections::HashSet;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::time::{Duration, Instant};

/// Script budget for one page's document and its scripts, in milliseconds.
const SCRIPT_BUDGET_MS: u64 = 3000;
/// External scripts fetched per page.
const MAX_EXTERNAL_SCRIPTS: usize = 30;
/// Largest external script body that is inlined, in bytes.
const MAX_SCRIPT_BYTES: usize = 2 * 1024 * 1024;
/// Largest script text kept in `ScriptRun::content`, in bytes.
const MAX_CONTENT_BYTES_PER_SCRIPT: usize = 512 * 1024;
/// Script text kept per page in `ScriptRun::content`, in bytes.
const MAX_CONTENT_BYTES_PER_PAGE: usize = 4 * 1024 * 1024;
/// Clickable elements dispatched per page.
const MAX_INTERACTIONS: usize = 10;
/// Hrefs recorded in `links_added_by_script`.
const MAX_ADDED_LINKS: usize = 200;
/// Elements visited per walk; a bound against a mutated DOM that loops.
const MAX_WALK_NODES: usize = 200_000;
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
    /// Every console call and uncaught exception, in order. `console` is the console calls' text; exceptions are
    /// here with source `exception` and not in `console`. Empty when `ran` is false.
    pub console_entries: Vec<ConsoleEntry>,
    /// Every executable `<script>` of the document in document order, inline ones included. `nomodule` scripts and
    /// non-JavaScript types are left out. Empty when `ran` is false.
    pub scripts: Vec<ScriptRun>,
    /// Source maps of first-party scripts that name one, at most 10. Empty when none or `ran` is false.
    pub source_maps: Vec<SourceMapFact>,
    /// Main-thread work during load: the document parse, each script's evaluation and the lifecycle events.
    /// Times are relative to the start of the render. Empty when the page was not rendered.
    pub tasks: Vec<TaskFact>,
    /// When the `DOMContentLoaded` dispatch finished, in milliseconds from the render start. None when not rendered.
    pub dom_content_loaded_ms: Option<f64>,
    /// When the `load` dispatch finished, in milliseconds from the render start. None when not rendered.
    pub load_ms: Option<f64>,
    /// True when a `<body>` or `<html>` attribute declares `onunload`. `addEventListener('unload')` is not seen.
    pub unload_listener: bool,
    /// True when a `<body>` or `<html>` attribute declares `onbeforeunload`. `addEventListener` is not seen.
    pub beforeunload_listener: bool,
    /// True when a `<body>` or `<html>` attribute declares `onpagehide`. `addEventListener` is not seen.
    pub pagehide_listener: bool,
    /// `geolocation` and `notifications`, each once, when a script called the permission API during load.
    pub permission_requests: Vec<String>,
    /// Imperative WebMCP tools the page registered during load. Empty when none.
    pub webmcp_tools: Vec<WebMcpToolFact>,
    /// `performance.mark` and `performance.measure` entries. Always empty: the runtime keeps no performance timeline.
    pub user_timings: Vec<UserTimingFact>,
    /// Deprecated or discouraged APIs named in the text of the scripts that ran, each once. A text match.
    pub deprecated_apis: Vec<String>,
    /// Listeners declared in markup (`on*` attributes). Listeners added with `addEventListener` are not listed.
    pub listeners: Vec<ListenerFact>,
    /// Requests the scripts made during load: `fetch` calls, and script or image elements they inserted.
    /// Empty when none. `status` is always None: no network context is attached.
    pub script_requests: Vec<ScriptRequestFact>,
    /// Script features the runtime could not run, one line each (a parse failure, or a host object it lacks).
    /// These are not page errors and are not in `js_errors`.
    pub unsupported_features: Vec<String>,
    /// True when the page's scripts ran out of their wall budget and the rest were skipped.
    pub script_budget_exhausted: bool,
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
///
/// Scripts run in the page's own runtime (`crate::cdp`'s interpreter, reached through the engine), one at a time, as
/// global code. The engine only installs the document: with deferred callbacks it runs no script itself.
fn render_page(cx: &ProbeCx<'_>, page: &CrawledPage) -> RenderFacts {
    let started = Instant::now();
    let mut facts = RenderFacts::default();
    let base = page.url.as_str();

    let parse_started = Instant::now();
    let (doc, depth_exceeded) = crate::headless::build_document_checked(&page.html, base);
    facts.tasks.push(TaskFact {
        start_ms: ms_between(started, parse_started),
        duration_ms: ms_between(parse_started, Instant::now()),
        group: "parseHTML",
        url: None,
        forced_reflow: false,
    });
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
    let static_images: HashSet<String> = reachable_elements(&doc, None)
        .into_iter()
        .filter(|i| doc.elements[*i].tag_name.eq_ignore_ascii_case("img"))
        .filter_map(|i| doc.elements[i].attr("src"))
        .filter_map(|src| crate::crawl_plan::resolve(base, src.trim()))
        .collect();

    // The static DOM drops script elements, so scripts come from a scan of the raw HTML, as the engine reads them.
    let raw_scripts = scan_raw_scripts(&page.html);
    let head_end = page.html.to_ascii_lowercase().find("</head");
    let mut runs: Vec<ScriptRun> = Vec::new();
    // The text each run executes, parallel to `runs`. None when the run has no text (not fetched, failed, or not inlined).
    let mut texts: Vec<Option<String>> = Vec::new();
    let mut static_script_urls: HashSet<String> = HashSet::new();
    let mut fetched = 0usize;
    let mut content_bytes = 0usize;
    let mut replacements: Vec<(usize, usize, String)> = Vec::new();
    for script in &raw_scripts {
        if script.nomodule || !is_javascript_type(script.type_attr.as_deref()) {
            continue;
        }
        let is_module = script
            .type_attr
            .as_deref()
            .is_some_and(|t| t.trim().eq_ignore_ascii_case("module"));
        let mut run = ScriptRun {
            inline: true,
            is_module,
            is_async: script.is_async,
            is_defer: script.is_defer,
            in_head: head_end.is_some_and(|h| script.start < h),
            parser_blocking: !is_module && !script.is_async && !script.is_defer,
            ..ScriptRun::default()
        };
        match script
            .src
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            None => {
                facts.inline_script_bytes += script.body.len();
                run.bytes = script.body.len();
                run.content = keep_content(&script.body, &mut content_bytes);
                run.source_map_url = sourcemap::map_from_comment(&script.body);
                texts.push(Some(script.body.clone()));
                runs.push(run);
            }
            Some(src) => {
                // Unresolvable sources (javascript:, data:) are not network scripts: nothing to fetch.
                let Some(abs) = crate::crawl_plan::resolve(base, src) else {
                    continue;
                };
                run.inline = false;
                run.url = abs.clone();
                static_script_urls.insert(abs.clone());
                if fetched >= MAX_EXTERNAL_SCRIPTS {
                    texts.push(None);
                    runs.push(run);
                    continue;
                }
                fetched += 1;
                match cx
                    .rt
                    .block_on(cx.backend.fetch(&abs, &FetchOptions::default()))
                {
                    Err(_) => {
                        facts.external_scripts.push(ScriptFact {
                            url: abs.clone(),
                            bytes: 0,
                            status: 0,
                            inlined: false,
                        });
                        facts.failed_scripts.push((abs, 0));
                        texts.push(None);
                        runs.push(run);
                    }
                    Ok(resp) => {
                        let bytes = resp.body.len();
                        run.status = resp.status;
                        run.bytes = bytes;
                        let text = (bytes <= MAX_SCRIPT_BYTES)
                            .then(|| String::from_utf8_lossy(&resp.body).into_owned());
                        run.source_map_url = text
                            .as_deref()
                            .and_then(sourcemap::map_from_comment)
                            .or_else(|| sourcemap::map_from_headers(&resp.headers));
                        let mut fact = ScriptFact {
                            url: abs.clone(),
                            bytes,
                            status: resp.status,
                            inlined: false,
                        };
                        let mut body_text = None;
                        if !(200..300).contains(&resp.status) {
                            facts.failed_scripts.push((abs, resp.status));
                        } else if let Some(text) =
                            text.filter(|t| !t.to_ascii_lowercase().contains("</script"))
                        {
                            // Rewrite the element without its src, with the fetched text as its body.
                            replacements.push((
                                script.start,
                                script.end,
                                script.inline_with(&text),
                            ));
                            fact.inlined = true;
                            run.content = keep_content(&text, &mut content_bytes);
                            body_text = Some(text);
                        }
                        facts.external_scripts.push(fact);
                        texts.push(body_text);
                        runs.push(run);
                    }
                }
            }
        }
    }
    facts.document_write_used = texts
        .iter()
        .flatten()
        .any(|s| s.contains("document.write("));
    let engine_html = splice(&page.html, &replacements);

    // Install the document in a fresh engine. Deferred callbacks keep the engine from running any script itself.
    let mut engine = crate::engine::Engine::new();
    engine.set_js_budget_ms(SCRIPT_BUDGET_MS);
    engine.set_markdown_on_load(false);
    engine.set_defer_callbacks(true);
    let pid = engine.new_page(base);
    let committed_started = Instant::now();
    let committed = cx.rt.block_on(engine.commit_document(
        pid,
        base,
        &engine_html,
        page.status,
        page.headers.clone(),
    ));
    if let Err(e) = committed {
        facts.script_ms = elapsed_ms(committed_started);
        facts.error = Some(e);
        return facts;
    }
    facts.ran = true;
    if let Err(e) = install_prelude(&mut engine, pid) {
        facts
            .unsupported_features
            .push(format!("record prelude: {e}"));
    }

    // Run the scripts in document order, each in its own entry with its own budget.
    let budget = Duration::from_millis(SCRIPT_BUDGET_MS);
    let mut console_entries: Vec<ConsoleEntry> = Vec::new();
    let mut exhausted = false;
    for (run, text) in runs.iter_mut().zip(texts.iter()) {
        let Some(text) = text else {
            continue;
        };
        if exhausted || committed_started.elapsed() > budget {
            exhausted = true;
            facts.script_budget_exhausted = true;
            continue;
        }
        let log_url = if run.url.is_empty() {
            base.to_string()
        } else {
            run.url.clone()
        };
        let t = Instant::now();
        let result = eval_source(&mut engine, pid, text);
        let end = Instant::now();
        run.evaluate_ms = Some(ms_between(t, end));
        facts.tasks.push(TaskFact {
            start_ms: ms_between(started, t),
            duration_ms: ms_between(t, end),
            group: "scriptEvaluation",
            url: (!run.url.is_empty()).then(|| run.url.clone()),
            forced_reflow: false,
        });
        drain_console(&mut engine, pid, &log_url, &mut console_entries);
        if let Err(message) = result {
            record_failure(&mut facts, &mut console_entries, &log_url, &message);
        }
    }

    // The lifecycle events a browser fires after the scripts ran.
    for event in [Lifecycle::DomContentLoaded, Lifecycle::Load] {
        let t = Instant::now();
        let result = dispatch_lifecycle(&mut engine, pid, event);
        let end = Instant::now();
        facts.tasks.push(TaskFact {
            start_ms: ms_between(started, t),
            duration_ms: ms_between(t, end),
            group: "other",
            url: None,
            forced_reflow: false,
        });
        match event {
            Lifecycle::DomContentLoaded => {
                facts.dom_content_loaded_ms = Some(ms_between(started, end))
            }
            Lifecycle::Load => facts.load_ms = Some(ms_between(started, end)),
        }
        drain_console(&mut engine, pid, base, &mut console_entries);
        if let Err(message) = result {
            record_failure(&mut facts, &mut console_entries, base, &message);
        }
    }
    // The scripts above ran here, not in the engine's own loop: drop what the engine queued for them.
    let _ = engine.take_pending_scripts(pid);
    engine.set_loading(pid, false);
    facts.js_errors.extend(engine.take_script_errors(pid));

    // What the prelude recorded during load: before any synthetic interaction, so only load-time activity counts.
    let recorded = read_record(&mut engine, pid);
    facts.permission_requests = recorded.permissions;
    facts.script_requests = recorded
        .fetches
        .iter()
        .map(|u| ScriptRequestFact {
            url: crate::crawl_plan::resolve(base, u).unwrap_or_else(|| u.clone()),
            kind: "fetch",
            status: None,
        })
        .collect();
    facts.script_ms = elapsed_ms(committed_started);

    // Read the rendered DOM. The borrow of `engine` ends with this block.
    let candidates = {
        if let Some(live) = engine.page_document_mut(pid) {
            sync_title(live);
        }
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
        facts.listeners = static_scan::attribute_listeners(live);
        let (unload, beforeunload, pagehide) = static_scan::window_attribute_flags(live);
        facts.unload_listener = unload;
        facts.beforeunload_listener = beforeunload;
        facts.pagehide_listener = pagehide;
        facts.script_requests.extend(static_scan::dynamic_requests(
            live,
            &static_script_urls,
            &static_images,
            base,
        ));
        clickable_candidates(live)
    };
    facts.webmcp_tools = webmcp_tools(&engine, pid);
    let script_texts: Vec<&str> = texts.iter().flatten().map(String::as_str).collect();
    facts.deprecated_apis = static_scan::deprecated_apis(&script_texts);

    // The rendered analysis, built as `crate::mcp::site_audit` builds its static one.
    let blocks = crate::html_extract::to_blocks(&facts.rendered_html, base);
    let (md, _, _) = crate::html_extract::render(&blocks, None, 1);
    facts.rendered = Some(crate::seo::analyze(base, base, &md, &facts.rendered_html));

    // Synthetic clicks, dispatched to the page's listeners. Stop when a click moves the page to another document.
    let start_url = strip_fragment(base).to_string();
    for candidate in candidates.iter().filter(|c| !c.skip).take(MAX_INTERACTIONS) {
        let started_click = Instant::now();
        crate::cdp::dispatch_in_world(&mut engine, pid, candidate.element, "click", true, &[]);
        let handler_ms = elapsed_ms(started_click);
        let errors = engine.take_script_errors(pid);
        drain_console(&mut engine, pid, base, &mut console_entries);
        let error = errors.first().cloned();
        for message in &errors {
            record_failure(&mut facts, &mut console_entries, base, message);
        }
        facts.interactions.push(InteractionFact {
            selector: format!("{}{}[{}]", candidate.tag, candidate.id, candidate.index),
            kind: candidate.kind.to_string(),
            handler_ms,
            error,
        });
        let moved = engine
            .page_url(pid)
            .is_some_and(|u| strip_fragment(u) != start_url);
        if moved {
            break;
        }
    }

    let mut keys: Vec<String> = engine
        .storage_items(pid, true)
        .into_iter()
        .chain(engine.storage_items(pid, false))
        .map(|(k, _)| k)
        .collect();
    keys.sort();
    keys.dedup();
    facts.storage_writes = keys;
    facts.console = console_entries
        .iter()
        .filter(|e| e.source != "exception")
        .map(|e| e.text.clone())
        .collect();
    facts.console_entries = console_entries;
    facts.source_maps = sourcemap::collect(cx, &runs);
    facts.scripts = runs;
    facts
}

/// Drain the runtime's console calls since the last drain into `entries`, attributed to `url`.
fn drain_console(
    engine: &mut crate::engine::Engine,
    page: u64,
    url: &str,
    entries: &mut Vec<ConsoleEntry>,
) {
    for (level, args) in engine.take_console_calls(page) {
        entries.push(console_entry(&level, &args, Some(url)));
    }
}

/// Record one failed evaluation: a page exception goes to `js_errors` and the console entries, a runtime gap goes
/// to `unsupported_features` only.
fn record_failure(
    facts: &mut RenderFacts,
    entries: &mut Vec<ConsoleEntry>,
    url: &str,
    message: &str,
) {
    match classify(message) {
        Failure::Exception(text) => {
            entries.push(exception_entry(&text, Some(url)));
            facts.js_errors.push(text);
        }
        Failure::Unsupported(text) => facts
            .unsupported_features
            .push(format!("{url}: {text}")),
    }
}

/// `text` when it fits the per-script and per-page caps, otherwise None. `total` counts what was kept.
fn keep_content(text: &str, total: &mut usize) -> Option<String> {
    if text.len() > MAX_CONTENT_BYTES_PER_SCRIPT || *total + text.len() > MAX_CONTENT_BYTES_PER_PAGE {
        return None;
    }
    *total += text.len();
    Some(text.to_string())
}

/// Milliseconds from `from` to `to`, zero when `to` is earlier.
fn ms_between(from: Instant, to: Instant) -> f64 {
    to.saturating_duration_since(from).as_secs_f64() * 1000.0
}

/// One element that matches the clickable selector.
struct Candidate {
    /// Index among the clickable elements, in document order.
    index: usize,
    /// The element's index in the document arena, for dispatching the click.
    element: usize,
    tag: String,
    /// ` #id` text for the selector field, or empty.
    id: String,
    kind: &'static str,
    /// True when clicking would submit a form, or the element sits in a form with an `action`.
    skip: bool,
}

/// Every clickable element (a button, a hash link, a `role="button"`, or a button-type input), in document order,
/// with the skip decision made.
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
        let skip = in_action_form.contains(&idx) || (in_form.contains(&idx) && would_submit(el));
        let index = out.len();
        let id = el
            .attr("id")
            .filter(|v| !v.is_empty())
            .map(|v| format!("#{v}"))
            .unwrap_or_default();
        out.push(Candidate {
            index,
            element: idx,
            tag: el.tag_name.to_ascii_lowercase(),
            id,
            kind,
            skip,
        });
    }
    out
}

/// The kind of clickable element, or None when the element is not clickable.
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

/// Whether a script's `type` attribute names JavaScript (absent, empty, a JavaScript MIME type, or `module`).
fn is_javascript_type(ty: Option<&str>) -> bool {
    match ty.map(|t| t.trim().to_ascii_lowercase()) {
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

/// One `<script>` element of the raw HTML, as the engine's own scan finds it.
struct RawScript {
    /// Byte offset of the `<` of the open tag.
    start: usize,
    /// Byte offset just past the `>` of the close tag.
    end: usize,
    /// The open tag's attributes other than `src` and `type`, verbatim, in source order (each with its leading space).
    rest_attrs: String,
    /// The `src` attribute value, when present.
    src: Option<String>,
    /// The `type` attribute value, when present.
    type_attr: Option<String>,
    /// True when the open tag has a `nomodule` attribute: browsers that run modules skip the script.
    nomodule: bool,
    /// True when the open tag has an `async` attribute.
    is_async: bool,
    /// True when the open tag has a `defer` attribute.
    is_defer: bool,
    /// The text between the open and close tags.
    body: String,
}

impl RawScript {
    /// This element rewritten with no `src` and `text` as its body.
    fn inline_with(&self, text: &str) -> String {
        format!("<script{}>{}</script>", self.rest_attrs, text)
    }
}

/// Every `<script>` element of `html` in document order. Content of `<template>` is inert and is skipped, as the
/// engine skips it. Elements whose open or close tag is cut off by the end of the input are not returned.
fn scan_raw_scripts(html: &str) -> Vec<RawScript> {
    let lower = html.to_ascii_lowercase();
    let mut out = Vec::new();
    let mut i = 0usize;
    while let Some(rel) = lower.get(i..).and_then(|rest| rest.find('<')) {
        let at = i + rel;
        let rest = &lower[at + 1..];
        if tag_named(rest, "template") {
            match lower[at..].find("</template") {
                Some(end) => i = at + end,
                None => break,
            }
            continue;
        }
        if !tag_named(rest, "script") {
            i = at + 1;
            continue;
        }
        let Some(gt) = lower[at..].find('>') else {
            break;
        };
        let open_end = at + gt + 1;
        let attrs = parse_attrs(&html[at + 7..at + gt]);
        let Some(close) = lower[open_end..].find("</script") else {
            break;
        };
        let body_end = open_end + close;
        let close_end = lower[body_end..]
            .find('>')
            .map_or(html.len(), |g| body_end + g + 1);
        let mut rest_attrs = String::new();
        let mut src = None;
        let mut type_attr = None;
        let mut nomodule = false;
        let mut is_async = false;
        let mut is_defer = false;
        for attr in &attrs {
            match attr.name.as_str() {
                "src" => src = Some(attr.value.clone().unwrap_or_default()),
                "type" => type_attr = Some(attr.value.clone().unwrap_or_default()),
                "nomodule" => {
                    nomodule = true;
                    rest_attrs.push_str(&attr.text);
                }
                "async" => {
                    is_async = true;
                    rest_attrs.push_str(&attr.text);
                }
                "defer" => {
                    is_defer = true;
                    rest_attrs.push_str(&attr.text);
                }
                _ => rest_attrs.push_str(&attr.text),
            }
        }
        out.push(RawScript {
            start: at,
            end: close_end,
            rest_attrs,
            src,
            type_attr,
            nomodule,
            is_async,
            is_defer,
            body: html.get(open_end..body_end).unwrap_or_default().to_string(),
        });
        i = close_end;
    }
    out
}

/// True when `rest` (the text after `<`, lowercased) opens a tag named `name`.
fn tag_named(rest: &str, name: &str) -> bool {
    rest.starts_with(name)
        && rest
            .as_bytes()
            .get(name.len())
            .is_none_or(|c| c.is_ascii_whitespace() || *c == b'>' || *c == b'/')
}

/// One attribute of an open tag.
struct Attr {
    /// Lowercased name.
    name: String,
    /// Unquoted value, when the attribute has one.
    value: Option<String>,
    /// The attribute as written, including the leading space that separates it from the previous one.
    text: String,
}

/// The attributes of an open tag's inside (the text after `<script`), tolerant of quotes and bare words.
fn parse_attrs(inside: &str) -> Vec<Attr> {
    let b = inside.as_bytes();
    let n = b.len();
    let mut out = Vec::new();
    let mut i = 0usize;
    while i < n {
        while i < n && (b[i].is_ascii_whitespace() || b[i] == b'/') {
            i += 1;
        }
        if i >= n {
            break;
        }
        let name_start = i;
        while i < n && !b[i].is_ascii_whitespace() && b[i] != b'=' && b[i] != b'>' && b[i] != b'/' {
            i += 1;
        }
        let name = inside
            .get(name_start..i)
            .unwrap_or_default()
            .to_ascii_lowercase();
        let mut j = i;
        while j < n && b[j].is_ascii_whitespace() {
            j += 1;
        }
        let mut value = None;
        if j < n && b[j] == b'=' {
            j += 1;
            while j < n && b[j].is_ascii_whitespace() {
                j += 1;
            }
            if j < n && (b[j] == b'"' || b[j] == b'\'') {
                let quote = b[j];
                let vstart = j + 1;
                let mut vend = vstart;
                while vend < n && b[vend] != quote {
                    vend += 1;
                }
                value = Some(inside.get(vstart..vend).unwrap_or_default().to_string());
                i = (vend + 1).min(n);
            } else {
                let vstart = j;
                while j < n && !b[j].is_ascii_whitespace() && b[j] != b'>' {
                    j += 1;
                }
                value = Some(inside.get(vstart..j).unwrap_or_default().to_string());
                i = j;
            }
        }
        if name.is_empty() {
            i += 1;
            continue;
        }
        out.push(Attr {
            text: format!(" {}", inside.get(name_start..i).unwrap_or_default()),
            name,
            value,
        });
    }
    out
}

/// `html` with each `(start, end, replacement)` span swapped in. Spans are in order and do not overlap.
fn splice(html: &str, replacements: &[(usize, usize, String)]) -> String {
    if replacements.is_empty() {
        return html.to_string();
    }
    let mut out = String::with_capacity(html.len());
    let mut at = 0usize;
    for (start, end, text) in replacements {
        out.push_str(html.get(at..*start).unwrap_or_default());
        out.push_str(text);
        at = *end;
    }
    out.push_str(html.get(at..).unwrap_or_default());
    out
}

/// Copies the document's `title` field (what `document.title` writes) into its `<title>` element, so the
/// serialised DOM and the rendered analysis show the title the page set.
fn sync_title(doc: &mut Document) {
    if doc.title.is_empty() {
        return;
    }
    let Some(idx) = doc.get_elements_by_tag_name("title").first().copied() else {
        return;
    };
    if doc.inner_text(idx) != doc.title {
        let title = doc.title.clone();
        doc.set_text_content(idx, &title);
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
                        count += node
                            .node_value
                            .chars()
                            .filter(|c| !c.is_whitespace())
                            .count();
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
            final_url: None,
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
        assert!(f.console_entries.iter().any(|e| e.source == "exception" && e.text == "Error: boom"));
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
        assert_eq!((entry.level.as_str(), entry.source.as_str()), ("error", "console.error"));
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
        assert_eq!(head.bytes, "var a = 1;\n//# sourceMappingURL=app.js.map\n".len());
        assert!(head.content.is_some());
        assert_eq!(head.source_map_url.as_deref(), Some("app.js.map"));
        assert!(head.evaluate_ms.is_some());
        assert_eq!(head.executed_bytes, None);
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
            ("https://site.test/app.js", 200, "var a = 1;\n//# sourceMappingURL=app.js.map\n"),
            ("https://site.test/app.js.map", 200, map),
        ]);
        let html = r#"<html><head><script src="/app.js"></script></head><body></body></html>"#;
        let facts = run(&backend, &[page("/", 200, html)]);
        let maps = &facts[0].source_maps;
        assert_eq!(maps.len(), 1, "{maps:?}");
        assert!(maps[0].valid, "{:?}", maps[0]);
        assert_eq!(maps[0].status, 200);
        assert_eq!(maps[0].sources, vec!["src/a.ts".to_string(), "src/b.ts".to_string()]);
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
        assert!(facts[0].source_maps.is_empty(), "{:?}", facts[0].source_maps);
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
        assert!(f.tasks.iter().all(|t| t.start_ms >= 0.0 && t.duration_ms >= 0.0));
    }

    #[test]
    fn scriptless_page_has_no_script_evaluation_task() {
        let f = one_page(PLAIN);
        assert!(f.tasks.iter().all(|t| t.group != "scriptEvaluation"), "{:?}", f.tasks);
    }

    #[test]
    fn lifecycle_times_and_a_load_listener_run_after_scripts() {
        let html = r#"<html><head><title>Old</title></head><body onunload="">
            <script>window.addEventListener("load", function () { document.title = "loaded"; });</script>
            </body></html>"#;
        let f = one_page(html);
        assert!(f.ran, "error: {:?}", f.error);
        assert!(f.dom_content_loaded_ms.is_some());
        assert!(f.load_ms.is_some());
        assert_eq!(f.rendered.as_ref().map(|a| a.title.as_str()), Some("loaded"));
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
        assert_eq!(f.permission_requests, vec!["geolocation".to_string(), "notifications".to_string()]);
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
        assert_eq!(f.webmcp_tools[0].description.as_deref(), Some("Add two numbers"));
        assert!(f.webmcp_tools[0].input_schema_json.as_deref().is_some_and(|s| s.contains("object")));
    }

    #[test]
    fn webmcp_tools_are_empty_without_registration() {
        assert!(one_page(PLAIN).webmcp_tools.is_empty());
    }

    #[test]
    fn user_timings_stay_empty_because_the_runtime_keeps_no_timeline() {
        let f = one_page(r#"<html><body><script>performance.mark("m1");</script></body></html>"#);
        assert!(f.ran, "error: {:?}", f.error);
        assert!(f.user_timings.is_empty());
    }

    #[test]
    fn deprecated_document_write_is_named() {
        let f = one_page(r#"<html><body><script>document.write("<p>x</p>");</script></body></html>"#);
        assert!(f.deprecated_apis.contains(&"document.write".to_string()), "{:?}", f.deprecated_apis);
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
            }]
        );
    }

    #[test]
    fn listeners_are_empty_without_event_attributes() {
        assert!(one_page(r#"<html><body><input id="q"></body></html>"#).listeners.is_empty());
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
        assert!(f.script_requests.contains(&ScriptRequestFact {
            url: "https://site.test/api/items".to_string(),
            kind: "fetch",
            status: None,
        }), "{:?}", f.script_requests);
        assert!(f.script_requests.contains(&ScriptRequestFact {
            url: "https://site.test/late.js".to_string(),
            kind: "dynamic-script",
            status: None,
        }), "{:?}", f.script_requests);
    }

    #[test]
    fn script_requests_are_empty_on_a_plain_page() {
        assert!(one_page(PLAIN).script_requests.is_empty());
    }

    #[test]
    fn unsupported_host_write_is_not_a_page_error() {
        let f = one_page(r#"<html><body><script>document.domain = "site.test";</script></body></html>"#);
        assert!(f.ran, "error: {:?}", f.error);
        assert!(f.js_errors.is_empty(), "js_errors: {:?}", f.js_errors);
        assert_eq!(f.unsupported_features.len(), 1, "{:?}", f.unsupported_features);
    }
}

#[cfg(test)]
mod zz_probe_tests {
    use crate::cdp::call_page_function;
    #[test]
    fn zz_probe_persist() {
        let mut e = crate::engine::Engine::new();
        e.set_defer_callbacks(true);
        let pid = e.new_page("https://site.test/");
        let rt = tokio::runtime::Runtime::new().expect("rt");
        let _ = rt.block_on(e.commit_document(pid, "https://site.test/", "<html><body></body></html>", 200, vec![]));
        let ev = |e: &mut crate::engine::Engine, s: &str| call_page_function(e, pid, "(s) => (0, eval)(s)", &[serde_json::Value::String(s.into())]);
        let r1 = ev(&mut e, "window.__g = navigator.geolocation; navigator.geolocation.foo = 1; window.__n = navigator; navigator.zzprop = 2; var __f0 = window.fetch; window.fetch = function () { return 9; };");
        let r2 = ev(&mut e, "JSON.stringify([navigator.geolocation.foo, window.__g === navigator.geolocation, navigator.zzprop, window.__n === navigator, typeof window.__g, window.fetch(), typeof __f0])");
        let r3 = ev(&mut e, "var a1 = navigator.geolocation; var a2 = navigator.geolocation; JSON.stringify([a1 === a2, typeof navigator.geolocation.getCurrentPosition])");
        println!("PROBE r1={r1:?}\nPROBE r2={r2:?}\nPROBE r3={r3:?}");
        panic!("show");
    }
}
