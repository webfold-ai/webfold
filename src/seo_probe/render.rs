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
use std::collections::{HashMap, HashSet};
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::time::Instant;

/// Script budget for one page's document and its scripts, in milliseconds.
const SCRIPT_BUDGET_MS: u64 = 3000;
/// The external scripts fetched once per audit, keyed by URL.
///
/// The same script is named by many pages of one site: one key seen many times. It is fetched
/// once and the response shared, which is the count language model's fold over the script URLs.
/// Without it, a 120-page site fetches its one script 29 times -- once per rendered page -- and
/// pays for it again on every audit.
type ScriptCache = HashMap<String, (u16, Vec<u8>)>;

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
const CLICKABLE_SELECTOR: &str =
    r##"button, a[href^="#"], [role="button"], input[type="button"], input[type="submit"]"##;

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
    let mut scripts: ScriptCache = ScriptCache::default();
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
        let facts = match catch_unwind(AssertUnwindSafe(|| render_page(cx, page, &mut scripts))) {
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
fn render_page(cx: &ProbeCx<'_>, page: &CrawledPage, scripts: &mut ScriptCache) -> RenderFacts {
    let mut facts = RenderFacts::default();
    let base = page.url.as_str();

    let (doc, depth_exceeded) = crate::headless::build_document_checked(&page.html, base);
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

    // The static DOM drops script elements, so scripts come from a scan of the raw HTML, as the engine reads them.
    let raw_scripts = scan_raw_scripts(&page.html);
    let mut sources: Vec<String> = Vec::new();
    let mut fetched = 0usize;
    let mut replacements: Vec<(usize, usize, String)> = Vec::new();
    for script in &raw_scripts {
        if script.nomodule || !is_javascript_type(script.type_attr.as_deref()) {
            continue;
        }
        match script
            .src
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            None => {
                facts.inline_script_bytes += script.body.len();
                sources.push(script.body.clone());
            }
            Some(src) => {
                if fetched >= MAX_EXTERNAL_SCRIPTS {
                    continue;
                }
                // Unresolvable sources (javascript:, data:) are not network scripts: nothing to fetch.
                let Some(abs) = crate::crawl_plan::resolve(base, src) else {
                    continue;
                };
                fetched += 1;
                // One fetch per URL for the whole audit: the cache is keyed by the script's
                // absolute URL, and the response is shared by every page that names it.
                let (status, body) = match scripts.get(&abs) {
                    Some(hit) => hit.clone(),
                    None => {
                        let hit = match cx
                            .rt
                            .block_on(cx.backend.fetch(&abs, &FetchOptions::default()))
                        {
                            Ok(resp) => (resp.status, resp.body),
                            Err(_) => (0, Vec::new()),
                        };
                        scripts.insert(abs.clone(), hit.clone());
                        hit
                    }
                };
                {
                    {
                        let bytes = body.len();
                        let mut fact = ScriptFact {
                            url: abs.clone(),
                            bytes,
                            status,
                            inlined: false,
                        };
                        if !(200..300).contains(&status) {
                            facts.failed_scripts.push((abs, status));
                            facts.external_scripts.push(fact);
                            continue;
                        }
                        if bytes <= MAX_SCRIPT_BYTES {
                            let text = String::from_utf8_lossy(&body).into_owned();
                            if !text.to_ascii_lowercase().contains("</script") {
                                // Rewrite the element without its src, with the fetched text as its body.
                                replacements.push((
                                    script.start,
                                    script.end,
                                    script.inline_with(&text),
                                ));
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
    let engine_html = splice(&page.html, &replacements);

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
        let skip = in_action_form.contains(&idx) || (in_form.contains(&idx) && would_submit(el));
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
        for attr in &attrs {
            match attr.name.as_str() {
                "src" => src = Some(attr.value.clone().unwrap_or_default()),
                "type" => type_attr = Some(attr.value.clone().unwrap_or_default()),
                "nomodule" => {
                    nomodule = true;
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
    fn throwing_script_still_leaves_page_ran() {
        // The engine does not report `throw`, ReferenceError or TypeError: js_errors stays empty for them.
        // This pins the behaviour so a change in the engine shows up here.
        let html = r#"<html><body><p>x</p><script>throw new Error("boom");</script></body></html>"#;
        let facts = run(&MockBackend::with(&[]), &[page("/", 200, html)]);
        let f = &facts[0];
        assert!(f.ran, "error: {:?}", f.error);
        assert!(f.js_errors.is_empty(), "js_errors: {:?}", f.js_errors);
    }

    #[test]
    fn console_error_call_is_reported_as_js_error() {
        // The engine reports `console.error(...)` as an uncaught error ("eval stmt: cannot apply function"), so
        // js_errors is non-empty for it. That is the engine's own report, recorded as it is.
        let html = r#"<html><body><p>x</p><script>console.error("bad");</script></body></html>"#;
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
}

/// TEMPORARY PROBE (remove before finishing).
/// ```
/// std::fs::write("/tmp/claude-0/-home-user/0512be1d-602f-547c-8bf3-6b63d2d16cbb/scratchpad/probe.out", webfold::seo_probe::render::zz_probe()).unwrap();
/// ```
pub fn zz_probe() -> String {
    use crate::cdp::call_page_function;
    const SITE: &str = "https://site.test";
    let mut out = String::new();
    let page = |html: &str| -> (crate::engine::Engine, u64) {
        let mut e = crate::engine::Engine::new();
        e.set_js_budget_ms(3000);
        e.set_markdown_on_load(false);
        e.set_defer_callbacks(true);
        let pid = e.new_page(SITE);
        let rt = tokio::runtime::Runtime::new().expect("rt");
        let _ = rt.block_on(e.commit_document(pid, SITE, html, 200, vec![]));
        (e, pid)
    };
    let run = |e: &mut crate::engine::Engine, pid: u64, src: &str| {
        call_page_function(e, pid, "(s) => (0, eval)(s)", &[serde_json::Value::String(src.into())])
    };
    let base = "<html><head><title>o</title></head><body><button id=b>b</button><p>x</p></body></html>";
    let title = |e: &crate::engine::Engine, pid: u64| e.page_document(pid).map(|d| d.title.clone());
    let cases: [(&str, &str); 9] = [
        ("fetch-override", "window.fetch = function (u) { document.title = 'f:' + u; return 1; }; fetch('/a');"),
        ("docwrite-override", "document.write = function (s) { document.title = 'w:' + s; }; document.write('<p>q</p>');"),
        ("geo-override", "navigator.geolocation.getCurrentPosition = function () { document.title = 'geo'; }; navigator.geolocation.getCurrentPosition(function () {});"),
        ("perfmark-override", "performance.mark = function (n) { document.title = 'pm:' + n; }; performance.mark('q');"),
        ("eventtarget-proto", "var o = EventTarget.prototype.addEventListener; var log = []; EventTarget.prototype.addEventListener = function (t, f, x) { log.push(t); return o.call(this, t, f, x); }; document.addEventListener('zz', function () {}); document.title = 'et:' + log.join(',');"),
        ("dispatch-doc-dcl", "document.addEventListener('DOMContentLoaded', function () { document.title = 'dcl'; }); document.dispatchEvent(new Event('DOMContentLoaded'));"),
        ("dispatch-win-load", "window.addEventListener('load', function () { document.title = 'wload'; }); window.dispatchEvent(new Event('load'));"),
        ("xhr-ctor-override", "var R = window.XMLHttpRequest; window.XMLHttpRequest = function () { document.title = 'xhrctor'; }; new XMLHttpRequest();"),
        ("image-ctor-and-script-create", "var img = new Image(); img.src = '/i.png'; var s = document.createElement('script'); s.src = '/x.js'; document.head.appendChild(s); document.title = 'img:' + typeof Image + ' src:' + s.src;"),
    ];
    for (name, src) in cases {
        let (mut e, pid) = page(base);
        let r = run(&mut e, pid, src);
        out += &format!("{name}: {r:?} title={:?}\n", title(&e, pid));
    }
    {
        let (mut e, pid) = page("<html><head><title>o</title><script>var hoisted = 3; document.title = 'h' + hoisted;</script></head><body></body></html>");
        out += &format!("inline-run-by-engine(no defer): title={:?}\n", title(&e, pid));
        let _ = &mut e;
    }
    out
}
