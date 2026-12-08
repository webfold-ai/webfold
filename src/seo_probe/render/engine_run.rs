//! The engine half of a render. `run_with_network` runs it on its own thread, because the engine reaches the audit's
//! fetch backend only through a channel (`PageNet`): the audit's thread answers each page request with
//! `network::serve` while the engine thread runs the page. `run_engine` installs the document, runs the scripts one at
//! a time, pumps the queued work, reads the rendered DOM and dispatches the synthetic clicks.

use super::network::{self, Served};
use super::runtime::Counters;
use super::*;
use crate::cdp::{PageNet, PageNetCall};
use crate::engine::NavRequest;
use std::sync::mpsc::{channel, Sender};

/// Script navigations kept per page.
const MAX_SCRIPT_NAVIGATIONS: usize = 50;

/// What the static half of `render_page` hands to the engine half.
pub(super) struct EngineInput {
    pub base: String,
    /// The document with inline and fetched scripts in place, as the engine installs it.
    pub html: String,
    pub status: u16,
    pub headers: Vec<(String, String)>,
    /// When the render started; task times are relative to it.
    pub started: Instant,
    /// The `href` of every anchor in the static DOM.
    pub static_hrefs: Vec<String>,
    /// Absolute URLs of the images the static DOM names.
    pub static_images: HashSet<String>,
    /// Absolute URLs of the external scripts the static HTML names.
    pub static_script_urls: HashSet<String>,
    pub runs: Vec<ScriptRun>,
    /// The text each run executes, parallel to `runs`.
    pub texts: Vec<Option<String>>,
    /// The facts the static half has already filled in.
    pub facts: RenderFacts,
    /// Runs the engine's `commit_document`. A handle, so the engine thread needs no runtime of its own.
    pub rt: tokio::runtime::Handle,
    /// Measure the host benchmark index in this page's runtime, after its scripts ran (the first rendered page only).
    pub benchmark: bool,
    /// Gather what the Lighthouse cost model needs and a plain audit does not: the parse share of each script.
    pub cost_model: bool,
}

/// Nanoseconds the engine thread spent waiting for the audit's answers to page requests.
type Waited = std::sync::Arc<std::sync::atomic::AtomicU64>;

/// Time since `since` less the time spent waiting for answers: the engine's own time, which is what the script budget bounds.
fn engine_elapsed(since: Instant, waited: &Waited) -> Duration {
    let total = since.elapsed();
    let w = Duration::from_nanos(waited.load(std::sync::atomic::Ordering::Relaxed));
    total.saturating_sub(w)
}

/// Run the engine half on its own thread and answer its page requests here. Returns the facts, and the runs when the
/// document was installed (None when it was not, as before: no scripts are reported then).
pub(super) fn run_with_network(
    cx: &ProbeCx<'_>,
    input: EngineInput,
) -> (RenderFacts, Option<Vec<ScriptRun>>) {
    let (calls_tx, calls_rx) = channel::<PageNetCall>();
    let waited: Waited = Default::default();
    let engine_waited = waited.clone();
    std::thread::scope(|scope| {
        let spawned = std::thread::Builder::new()
            .name("webfold-render".to_string())
            .spawn_scoped(scope, move || run_engine(input, calls_tx, engine_waited));
        let mut served = Served::default();
        // The loop ends when the engine thread has dropped its channel, which it does when it finishes.
        for call in calls_rx.iter() {
            let answer = network::serve(cx, &call.req, &mut served);
            let _ = call.reply.send(answer);
        }
        let (mut facts, runs) = match spawned {
            Err(e) => {
                return (
                    RenderFacts {
                        error: Some(format!("could not start the render thread: {e}")),
                        ..RenderFacts::default()
                    },
                    None,
                )
            }
            Ok(handle) => match handle.join() {
                Ok(out) => out,
                Err(_) => {
                    return (
                        RenderFacts {
                            error: Some("engine panicked while rendering this page".to_string()),
                            ..RenderFacts::default()
                        },
                        None,
                    )
                }
            },
        };
        merge_served(&mut facts, served);
        (facts, runs)
    })
}

/// Requests the audit's thread served come first; the engine thread's DOM-based entries follow, minus any it repeats.
fn merge_served(facts: &mut RenderFacts, served: Served) {
    let dom_entries = std::mem::take(&mut facts.script_requests);
    facts.script_requests = served.facts;
    for entry in dom_entries {
        if !facts
            .script_requests
            .iter()
            .any(|f| f.url == entry.url && f.kind == entry.kind)
        {
            facts.script_requests.push(entry);
        }
    }
    facts.unsupported_features.extend(served.unsupported);
    facts.script_request_budget_exhausted = served.exhausted;
}

/// The engine half, on the engine thread. Returns the facts and the runs (None when the document was not installed).
fn run_engine(
    input: EngineInput,
    calls: Sender<PageNetCall>,
    waited: Waited,
) -> (RenderFacts, Option<Vec<ScriptRun>>) {
    let EngineInput {
        base,
        html,
        status,
        headers,
        started,
        static_hrefs,
        static_images,
        static_script_urls,
        mut runs,
        texts,
        mut facts,
        rt,
        benchmark,
        cost_model,
    } = input;
    let base = base.as_str();
    let static_set: HashSet<&str> = static_hrefs.iter().map(String::as_str).collect();

    // Install the document in a fresh engine. Deferred callbacks keep the engine from running any script itself.
    let mut engine = crate::engine::Engine::new();
    engine.set_js_budget_ms(SCRIPT_BUDGET_MS);
    engine.set_markdown_on_load(false);
    engine.set_defer_callbacks(true);
    let pid = engine.new_page(base);
    let committed_started = Instant::now();
    let committed = rt.block_on(engine.commit_document(pid, base, &html, status, headers));
    if let Err(e) = committed {
        facts.script_ms = elapsed_ms(committed_started);
        facts.error = Some(e);
        return (facts, None);
    }
    facts.ran = true;
    // From here on the page's own requests go to the audit's thread; the document above was installed without them.
    engine.set_page_net(Some(PageNet::new(calls, waited.clone())));
    if let Err(e) = install_prelude(&mut engine, pid) {
        facts
            .unsupported_features
            .push(format!("record prelude: {e}"));
    }

    // Function coverage is on for the scripts; each script's functions are attributed to its index in `runs`.
    set_coverage(&mut engine, pid, true);
    // Run the scripts in document order, each in its own entry with its own budget.
    let budget = Duration::from_millis(SCRIPT_BUDGET_MS);
    let mut console_entries: Vec<ConsoleEntry> = Vec::new();
    let mut exhausted = false;
    // Time the parse probes took so far: later tasks are placed as if the probes had not run.
    let mut probe_total_ms = 0.0_f64;
    let engine_time = |since: Instant| engine_elapsed(since, &waited);
    let mut script_cursor = 0usize;
    for (index, (run, text)) in runs.iter_mut().zip(texts.iter()).enumerate() {
        let Some(text) = text else {
            continue;
        };
        if exhausted || engine_time(committed_started) > budget {
            exhausted = true;
            facts.script_budget_exhausted = true;
            continue;
        }
        let log_url = if run.url.is_empty() {
            base.to_string()
        } else {
            run.url.clone()
        };
        let counted_before = Counters::read(&mut engine, pid);
        let probe_before_ms = probe_total_ms;
        let t = Instant::now();
        // the document's `<script>` element for this run, so `document.currentScript` is it while the text evaluates
        let element =
            engine.find_script_element(pid, &mut script_cursor, text, None, run.is_module);
        let result = if run.is_module {
            // a module script: strict, its own scope, its imports fetched through the audit's backend
            let module_base = if run.url.is_empty() {
                base
            } else {
                run.url.as_str()
            };
            eval_module_script(
                &mut engine,
                pid,
                &format!("{module_base}#module-{index}"),
                module_base,
                text,
                element,
            )
            .map(|()| serde_json::Value::Null)
        } else {
            eval_script(&mut engine, pid, text, index as u32 + 1, element)
        };
        let end = Instant::now();
        let counted = Counters::read(&mut engine, pid).since(counted_before);
        run.evaluate_ms = Some(ms_between(t, end));
        // The parse share of this script's time, from a pass that parses the text and runs nothing. Its time is
        // kept out of the timeline of later tasks.
        let parse_ms = if cost_model && result.is_ok() {
            let probe_started = Instant::now();
            let parse_ms = parse_probe(text);
            probe_total_ms += ms_between(probe_started, Instant::now());
            parse_ms
        } else {
            0.0
        };
        facts.tasks.push(TaskFact {
            start_ms: (ms_between(started, t) - probe_before_ms).max(0.0),
            duration_ms: ms_between(t, end),
            group: "scriptEvaluation",
            url: (!run.url.is_empty()).then(|| run.url.clone()),
            forced_reflow: counted.forced_layouts > 0,
            forced_layouts: counted.forced_layouts as u32,
            forced_layout_ms: counted.forced_layout_ms,
            clock_reads: counted.clock_reads as u32,
            parse_ms,
        });
        drain_console(&mut engine, pid, &log_url, &mut console_entries);
        drain_navigations(&mut engine, pid, base, &mut facts.script_navigations);
        if let Err(message) = result {
            record_failure(&mut facts, &mut console_entries, &log_url, &message);
        }
    }

    // The lifecycle events a browser fires after the scripts ran. The document is no longer loading from here on.
    engine.set_loading(pid, false);
    for event in [Lifecycle::DomContentLoaded, Lifecycle::Load] {
        let counted_before = Counters::read(&mut engine, pid);
        let t = Instant::now();
        let result = dispatch_lifecycle(&mut engine, pid, event);
        let end = Instant::now();
        let counted = Counters::read(&mut engine, pid).since(counted_before);
        facts.tasks.push(TaskFact {
            start_ms: ms_between(started, t),
            duration_ms: ms_between(t, end),
            group: "other",
            url: None,
            forced_reflow: counted.forced_layouts > 0,
            forced_layouts: counted.forced_layouts as u32,
            forced_layout_ms: counted.forced_layout_ms,
            clock_reads: counted.clock_reads as u32,
            parse_ms: 0.0,
        });
        match event {
            Lifecycle::DomContentLoaded => {
                facts.dom_content_loaded_ms = Some(ms_between(started, end))
            }
            Lifecycle::Load => facts.load_ms = Some(ms_between(started, end)),
        }
        drain_console(&mut engine, pid, base, &mut console_entries);
        drain_navigations(&mut engine, pid, base, &mut facts.script_navigations);
        if let Err(message) = result {
            record_failure(&mut facts, &mut console_entries, base, &message);
        }
    }
    // The document as the load leaves it, for the layout-shift model (see `RenderFacts::html_at_load`).
    let at_load = engine
        .page_document(pid)
        .map(|d| (d.serialize_html(), reachable_elements(d, None).len()));
    // Timers and promise jobs the scripts queued run before the rendered DOM is read, as the browser would run them.
    pump_queued_work(
        &mut engine,
        pid,
        started,
        base,
        &mut facts,
        &mut console_entries,
    );

    // The host benchmark index, once per audit run: after the scripts, so the page's own task times are not shifted.
    if benchmark {
        facts.benchmark_index = benchmark::run(&mut engine, pid);
    }

    // The scripts above ran here, not in the engine's own loop: drop what the engine queued for them.
    let _ = engine.take_pending_scripts(pid);
    engine.set_loading(pid, false);
    facts.js_errors.extend(engine.take_script_errors(pid));

    // Each script that ran: its bytes outside every function that never ran. Read after load and the timer pump,
    // before any synthetic interaction. Coverage is per function, so the unused bytes are a lower bound.
    let coverage = script_coverage(&mut engine, pid);
    set_coverage(&mut engine, pid, false);
    for (index, run) in runs.iter_mut().enumerate() {
        let Some(text) = texts.get(index).and_then(Option::as_ref) else {
            continue;
        };
        let script = index as u32 + 1;
        if let Some(c) = coverage.iter().find(|c| c.script == script && c.ran) {
            let unused = unused_bytes(&c.functions, &c.executed);
            run.executed_bytes = Some(text.len().saturating_sub(unused) as u64);
        }
    }

    // What the prelude recorded during load: before any synthetic interaction, so only load-time activity counts.
    let recorded = read_record(&mut engine, pid);
    facts.permission_requests = recorded.permissions;
    facts.user_timings = read_timeline(&mut engine, pid);
    facts.unsupported_features.extend(recorded.unsupported);
    for beacon in recorded.beacons {
        facts.script_requests.push(ScriptRequestFact {
            url: crate::crawl_plan::resolve(base, &beacon).unwrap_or(beacon),
            kind: "beacon",
            status: None,
            blocked: Some("method"),
        });
    }
    facts.script_ms = elapsed_ms(committed_started);

    // Read the rendered DOM. The borrow of `engine` ends with this block.
    let candidates = {
        if let Some(live) = engine.page_document_mut(pid) {
            sync_title(live);
        }
        let Some(live) = engine.page_document(pid) else {
            facts.error = Some("engine has no document after commit".to_string());
            engine.set_page_net(None);
            return (facts, None);
        };
        facts.rendered_html = live.serialize_html();
        facts.rendered_text_len = visible_text_chars(live);
        facts.rendered_node_count = reachable_elements(live, None).len();
        if let Some((html, nodes)) = at_load {
            if facts.rendered_node_count > nodes {
                facts.html_at_load = Some(html);
            }
        }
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
    collect_listeners(&mut engine, pid, &mut facts);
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
        drain_navigations(&mut engine, pid, base, &mut facts.script_navigations);
        let error = errors.first().cloned();
        for message in &errors {
            record_failure(&mut facts, &mut console_entries, base, message);
        }
        facts.interactions.push(InteractionFact {
            selector: format!("{}{}[{}]", candidate.tag, candidate.id, candidate.index),
            kind: candidate.kind.to_string(),
            handler_ms,
            error,
            dispatched_at_ms: Some(ms_between(started, started_click)),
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
    // The network channel closes with the engine: nothing else holds its sender.
    engine.set_page_net(None);
    (facts, Some(runs))
}

/// Milliseconds the runtime's parser takes on `text`, measured apart from the run: nothing is executed and the page is
/// not touched. Zero when the text does not parse (the probe then makes no claim about parse time).
fn parse_probe(text: &str) -> f64 {
    crate::cdp::parse_ms(text).unwrap_or(0.0)
}

/// Record the navigation a script asked for, if it asked for one since the last call. Nothing is fetched for it.
pub(super) fn drain_navigations(engine: &mut Engine, page: u64, base: &str, out: &mut Vec<String>) {
    let Some(request) = engine.take_nav_request(page) else {
        return;
    };
    let target = match request {
        NavRequest::Url(url, _) | NavRequest::Download(url, _) => url,
        NavRequest::Submit(form, _) => form_target(engine, page, form, base),
        NavRequest::History(_) => return,
    };
    if out.len() < MAX_SCRIPT_NAVIGATIONS {
        out.push(target);
    }
}

/// The URL a form submission would go to: its `action`, resolved against the page, or the page itself.
fn form_target(engine: &Engine, page: u64, form: usize, base: &str) -> String {
    let action = engine
        .page_document(page)
        .and_then(|doc| doc.elements.get(form))
        .and_then(|el| el.attr("action"))
        .map(str::trim)
        .filter(|a| !a.is_empty());
    match action {
        Some(a) => crate::crawl_plan::resolve(base, a).unwrap_or_else(|| a.to_string()),
        None => base.to_string(),
    }
}
