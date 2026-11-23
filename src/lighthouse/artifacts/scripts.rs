//! Scripts, stylesheets and fonts of the page, with their sizes and what the engine measured while
//! running them, plus the source maps and the main-thread work of the render.

use super::context::{gap, is_first_party, resolve, url_key, walk, Ctx};
use super::{facts, Gap, ScriptCalibration};
use super::{
    FontFace, MainThreadTask, NetworkRequest, ResourceType, ScriptArtifact, SourceMap,
    StylesheetArtifact, UserTiming,
};
use crate::seo_probe::render::RenderFacts;
use std::collections::HashSet;

/// One executable script of the page, from the engine when it ran and from the served markup
/// otherwise. The DOM does not hold executable `<script>` elements, so the markup is scanned.
#[derive(Clone)]
pub(super) struct ScriptInfo {
    /// The resolved URL; empty for an inline script.
    pub url: String,
    pub inline: bool,
    pub is_module: bool,
    pub is_async: bool,
    pub is_defer: bool,
    pub in_head: bool,
    pub content: Option<String>,
    /// Bytes of the script text (for an external script, the body the engine fetched).
    pub bytes: u64,
    pub evaluate_ms: Option<f64>,
    pub source_map_url: Option<String>,
    /// Bytes outside every function that never ran (see the render's function coverage); None when unknown.
    pub executed_bytes: Option<u64>,
}

/// Every script of the page, in document order.
pub(super) fn script_list(cx: &Ctx<'_>) -> Vec<ScriptInfo> {
    if let Some(render) = cx.render {
        return render
            .scripts
            .iter()
            .map(|s| ScriptInfo {
                url: s.url.clone(),
                inline: s.inline,
                is_module: s.is_module,
                is_async: s.is_async,
                is_defer: s.is_defer,
                in_head: s.in_head,
                content: s.content.clone(),
                bytes: s.bytes as u64,
                evaluate_ms: s.evaluate_ms,
                source_map_url: s.source_map_url.clone(),
                executed_bytes: s.executed_bytes,
            })
            .collect();
    }
    scan_scripts(&cx.page.html)
        .into_iter()
        .map(|t| {
            let src = t.src.as_deref().and_then(|s| resolve(&cx.base, s));
            let inline = src.is_none();
            let bytes = if inline { t.content.len() as u64 } else { 0 };
            ScriptInfo {
                url: src.unwrap_or_default(),
                inline,
                is_module: t.is_module,
                is_async: t.is_async,
                is_defer: t.is_defer,
                in_head: t.in_head,
                content: if inline { Some(t.content) } else { None },
                bytes,
                evaluate_ms: None,
                source_map_url: None,
                executed_bytes: None,
            }
        })
        .collect()
}

/// One `<script>` tag of served markup.
struct ScriptTag {
    src: Option<String>,
    is_module: bool,
    is_async: bool,
    is_defer: bool,
    in_head: bool,
    content: String,
}

/// Script tags scanned from the markup: bounded in count and in text length.
const MAX_SCRIPT_TAGS: usize = 2000;
const MAX_SCRIPT_TEXT: usize = 512 * 1024;

fn scan_scripts(html: &str) -> Vec<ScriptTag> {
    let lower = html.to_ascii_lowercase();
    let head_end = ["</head", "<body"]
        .iter()
        .filter_map(|p| lower.find(p))
        .min()
        .unwrap_or(lower.len());
    let mut out = Vec::new();
    let mut at = 0usize;
    while let Some(rel) = lower[at..].find("<script") {
        if out.len() >= MAX_SCRIPT_TAGS {
            break;
        }
        let start = at + rel;
        let after = start + "<script".len();
        let delimiter = matches!(
            lower.as_bytes().get(after),
            Some(b' ' | b'\t' | b'\n' | b'\r' | b'\x0c' | b'>' | b'/')
        );
        if !delimiter {
            at = after;
            continue;
        }
        let Some(tag_end) = tag_close(html, after) else {
            break;
        };
        let attrs = parse_attrs(&html[after..tag_end]);
        let has = |n: &str| attrs.iter().any(|(k, _)| k == n);
        let value = |n: &str| {
            attrs
                .iter()
                .find(|(k, _)| k == n)
                .and_then(|(_, v)| v.clone())
        };
        let self_closing = html[after..tag_end].trim_end().ends_with('/');
        let body_start = tag_end + 1;
        let (content, next) = if self_closing {
            (String::new(), body_start)
        } else {
            let close = lower[body_start..]
                .find("</script")
                .map_or(lower.len(), |c| body_start + c);
            let mut end = close.min(body_start + MAX_SCRIPT_TEXT);
            while end > body_start && !html.is_char_boundary(end) {
                end -= 1;
            }
            (html[body_start..end].to_string(), close)
        };
        out.push(ScriptTag {
            src: value("src"),
            is_module: value("type").is_some_and(|t| t.trim().eq_ignore_ascii_case("module")),
            is_async: has("async"),
            is_defer: has("defer"),
            in_head: start < head_end,
            content,
        });
        at = (next + "</script".len()).min(lower.len());
    }
    out
}

/// The index of the `>` that closes the tag whose attributes begin at `from`, outside quotes.
fn tag_close(html: &str, from: usize) -> Option<usize> {
    let mut quote: Option<u8> = None;
    for (i, b) in html.as_bytes().iter().enumerate().skip(from) {
        match quote {
            Some(q) if *b == q => quote = None,
            Some(_) => {}
            None if *b == b'"' || *b == b'\'' => quote = Some(*b),
            None if *b == b'>' => return Some(i),
            None => {}
        }
    }
    None
}

/// The attributes of a tag's text as (lower-case name, value). A bare attribute has no value.
fn parse_attrs(text: &str) -> Vec<(String, Option<String>)> {
    let b = text.as_bytes();
    let mut out = Vec::new();
    let mut i = 0usize;
    while i < b.len() {
        while i < b.len() && (b[i].is_ascii_whitespace() || b[i] == b'/') {
            i += 1;
        }
        if i >= b.len() {
            break;
        }
        let name_start = i;
        if b[i] == b'=' {
            i += 1;
            continue;
        }
        while i < b.len() && !b[i].is_ascii_whitespace() && b[i] != b'=' && b[i] != b'/' {
            i += 1;
        }
        let name = text[name_start..i].to_ascii_lowercase();
        while i < b.len() && b[i].is_ascii_whitespace() {
            i += 1;
        }
        let mut value = None;
        if i < b.len() && b[i] == b'=' {
            i += 1;
            while i < b.len() && b[i].is_ascii_whitespace() {
                i += 1;
            }
            if i < b.len() && (b[i] == b'"' || b[i] == b'\'') {
                let q = b[i];
                i += 1;
                let vs = i;
                while i < b.len() && b[i] != q {
                    i += 1;
                }
                value = Some(text[vs..i].to_string());
                if i < b.len() {
                    i += 1;
                }
            } else {
                let vs = i;
                while i < b.len() && !b[i].is_ascii_whitespace() {
                    i += 1;
                }
                value = Some(text[vs..i].to_string());
            }
        }
        out.push((name, value));
    }
    out
}

/// The script elements of the page, in document order, with the engine's measurements for each
/// one that ran.
pub(super) fn scripts(cx: &Ctx<'_>, gaps: &mut Vec<Gap>) -> Vec<ScriptArtifact> {
    let main = cx.main_url().to_string();
    let out: Vec<ScriptArtifact> = script_list(cx)
        .into_iter()
        .map(|s| {
            let transfer = if s.inline {
                0
            } else {
                let key = url_key(&s.url);
                cx.linkscan
                    .assets
                    .iter()
                    .find(|a| url_key(&a.url) == key)
                    .map_or(s.bytes, |a| a.content_length.unwrap_or(a.body_bytes))
            };
            let resource_size = if s.inline {
                s.content.as_ref().map_or(0, |c| c.len() as u64)
            } else {
                s.bytes
            };
            let length = s
                .content
                .as_ref()
                .map_or(resource_size, |c| c.chars().count() as u64);
            ScriptArtifact {
                first_party: s.inline || is_first_party(&s.url, &main),
                url: s.url,
                inline: s.inline,
                is_module: s.is_module,
                is_async: s.is_async,
                is_defer: s.is_defer,
                in_head: s.in_head,
                content: s.content,
                resource_size,
                transfer_size: transfer,
                executed_bytes: s.executed_bytes,
                evaluate_ms: s.evaluate_ms,
                source_map_url: s.source_map_url,
                length,
            }
        })
        .collect();
    if cx.render.is_none() && !out.is_empty() {
        gap(
            gaps,
            facts::JS_EVALUATION,
            "the page was not rendered, so no script ran and no evaluation time exists",
        );
    }
    out
}

/// The stylesheets of the page: the layout's list (linked and inline, with usage) when the layout
/// ran, otherwise the markup's `link` and `style` elements.
pub(super) fn stylesheets(cx: &Ctx<'_>, gaps: &mut Vec<Gap>) -> Vec<StylesheetArtifact> {
    let base = cx.base.clone();
    let Some(layout) = cx.layout else {
        gap(
            gaps,
            facts::CSS_RULE_USAGE,
            "the layout collector did not run, so rule usage per stylesheet is not known",
        );
        return markup_stylesheets(cx, &base);
    };
    let mut out = Vec::new();
    let mut usage_missing = false;
    for sheet in &layout.stylesheets {
        let transfer = if sheet.inline || sheet.url.is_empty() {
            0
        } else {
            cx.linkscan
                .assets
                .iter()
                .find(|a| url_key(&a.url) == url_key(&sheet.url))
                .map_or(sheet.bytes as u64, |a| {
                    a.content_length.unwrap_or(a.body_bytes)
                })
        };
        if sheet.unused_bytes.is_none() {
            usage_missing = true;
        }
        out.push(StylesheetArtifact {
            url: sheet.url.clone(),
            inline: sheet.inline,
            media: sheet.media.clone(),
            content: sheet.content.clone(),
            resource_size: sheet.bytes as u64,
            transfer_size: transfer,
            unused_bytes: sheet.unused_bytes,
            render_blocking: sheet.render_blocking,
        });
    }
    if usage_missing {
        gap(
            gaps,
            facts::CSS_RULE_USAGE_PARTIAL,
            "unused rules are not computed for some stylesheets (the check ran out of budget or did not reach them)",
        );
    }
    if layout.css.unused_check_truncated {
        gap(
            gaps,
            facts::CSS_UNUSED_BOUND,
            "the unused-rule check ran out of its match budget, so unused bytes are a lower bound",
        );
    }
    out
}

/// Stylesheets read from the markup alone: `link rel=stylesheet` and `style`. Render blocking is
/// the head with no media query; usage is unknown.
fn markup_stylesheets(cx: &Ctx<'_>, base: &str) -> Vec<StylesheetArtifact> {
    let mut out = Vec::new();
    for visit in walk(&cx.dom) {
        let Some(el) = cx.dom.elements.get(visit.idx) else {
            continue;
        };
        let tag = el.local_name().to_ascii_lowercase();
        let media = el.attr("media").map(str::to_string);
        let no_media = media.as_deref().is_none_or(|m| m.trim().is_empty());
        if tag == "link"
            && el.attr("rel").is_some_and(|r| {
                r.split_ascii_whitespace()
                    .any(|t| t.eq_ignore_ascii_case("stylesheet"))
            })
        {
            let url = el
                .attr("href")
                .and_then(|h| resolve(base, h))
                .unwrap_or_default();
            out.push(StylesheetArtifact {
                url,
                inline: false,
                media,
                render_blocking: visit.in_head && no_media,
                ..StylesheetArtifact::default()
            });
        } else if tag == "style" {
            let text = cx.dom.inner_text(visit.idx);
            out.push(StylesheetArtifact {
                inline: true,
                media,
                resource_size: text.len() as u64,
                content: Some(text),
                render_blocking: visit.in_head && no_media,
                ..StylesheetArtifact::default()
            });
        }
    }
    out
}

/// The `@font-face` rules, with whether the page requested the file.
pub(super) fn font_faces(
    cx: &Ctx<'_>,
    requests: &[NetworkRequest],
    gaps: &mut Vec<Gap>,
) -> Vec<FontFace> {
    let Some(layout) = cx.layout else {
        gap(
            gaps,
            facts::FONT_FACE_RULES,
            "the layout collector did not run, so the @font-face rules are not known",
        );
        return Vec::new();
    };
    let fonts: HashSet<String> = requests
        .iter()
        .filter(|r| r.resource_type == ResourceType::Font)
        .map(|r| url_key(&r.url))
        .collect();
    layout
        .css
        .font_face
        .iter()
        .map(|f| {
            let loaded = f
                .src
                .as_deref()
                .and_then(|s| resolve(&cx.base, s))
                .is_some_and(|abs| fonts.contains(&url_key(&abs)));
            FontFace {
                family: f.family.clone(),
                src: f.src.clone(),
                font_display: f.font_display.clone(),
                loaded,
            }
        })
        .collect()
}

/// The source maps the render collector read for first-party scripts.
pub(super) fn source_maps(cx: &Ctx<'_>, gaps: &mut Vec<Gap>) -> Vec<SourceMap> {
    let Some(render) = cx.render else {
        gap(
            gaps,
            facts::SOURCE_MAPS,
            "the page was not rendered, so its scripts' source maps were not read",
        );
        return Vec::new();
    };
    render
        .source_maps
        .iter()
        .map(|m| SourceMap {
            script_url: m.script_url.clone(),
            map_url: m.map_url.clone(),
            status: m.status,
            valid: m.valid,
            sources: m.sources.clone(),
            missing_sources_content: m.missing_sources_content,
            error: m.error.clone(),
            source_sizes: m.source_sizes.clone(),
        })
        .collect()
}

/// The benchmark index of Lighthouse's default reference host: the High-End Desktop class, whose BenchmarkIndex range
/// is 1500 to 2000 (`lighthouse/docs/throttling.md`, "Benchmarking CPU Power"). The default simulated throttling assumes
/// this host: its constant 4x `cpuSlowdownMultiplier` (`lantern/simulation/Constants.js`, `mobileSlow4G`) moves a
/// high-end desktop run into the mid-tier mobile bracket (`docs/throttling.md`, "Calibrating the CPU slowdown"). The
/// range's midpoint, 1750, is used; the docs give a range and no single value.
pub(crate) const REFERENCE_INDEX: f64 = 1750.0;

/// Clock reads (`Date.now()`, `new Date()`, `performance.now()`, counted by the runtime however they are called) a
/// script makes before it counts as waiting on the page's clock. A loop that waits for a deadline reads the clock on
/// every pass, so a count this large is a loop, not a call for a timestamp.
pub(crate) const CLOCK_BOUND_READS: u32 = 16;

/// The main-thread work of the render, moved onto the navigation clock (the render starts when the document's body
/// ends, `render_base`) and put at the reference host's speed.
///
/// Each script's time is split at the parse boundary the render measured. The parse and compile share is webfold's
/// own parser, which is native code, so the JavaScript benchmark index does not measure it and it is kept as measured
/// (`scriptParseCompile`). The execution share (`scriptEvaluation`) runs on webfold's interpreter, which the index does
/// measure: it is scaled by `interpreter index / REFERENCE_INDEX`, except for a script the page's clock bounds.
///
/// What the scaling assumes: that webfold's interpreter is slower than the reference host's engine by the same ratio on
/// a page's scripts as on the benchmark routine. The routine is two tight loops, which an optimising engine speeds up
/// more than it speeds up code that runs once during load, so the scaled execution time is a lower bound on what the
/// reference host would spend, and the metrics that use it are marked as modelled.
pub(super) fn main_thread_tasks(
    cx: &Ctx<'_>,
    render_base: f64,
    gaps: &mut Vec<Gap>,
) -> (Vec<MainThreadTask>, Option<ScriptCalibration>) {
    let Some(render) = cx.render else {
        gap(
            gaps,
            facts::MAIN_THREAD,
            "the page was not rendered, so no main-thread work was measured",
        );
        return (Vec::new(), None);
    };
    if !render.tasks.is_empty() {
        gap(
            gaps,
            facts::FORCED_REFLOW,
            "forced reflows are not observed: a layout read is a method of each element, and the runtime does not route an \
             element's call through a replacement on its prototype (getBoundingClientRect, getComputedStyle through a bare \
             global name, and the offset, client and scroll properties cannot be counted), so forced_reflow is false",
        );
    }
    let (out, calibration) = split_tasks(render, render_base, &cx.page.url);
    match &calibration {
        Some(c) => gap_partial(
            gaps,
            format!(
                "script execution is calibrated to the reference host: webfold's interpreter benchmark index is {:.2}, \
                 Lighthouse's reference index is {:.0} (factor {:.5}); {} script(s) are scaled, {} waiting on the page's \
                 clock are left as measured, and parse and compile are not scaled; the scaled time is a lower bound, because \
                 the benchmark routine is tight loops that an optimising engine speeds up more than load-time code",
                c.interpreter_index, c.reference_index, c.factor, c.scaled_tasks, c.clock_bound_tasks
            ),
        ),
        None => gap_partial(
            gaps,
            "script cost is measured on webfold's interpreter, and no benchmark index was measured, so it is not \
             calibrated to the reference host"
                .to_string(),
        ),
    }
    (out, calibration)
}

/// The render's tasks as Lighthouse's groups, scaled as `main_thread_tasks` describes. Pure: the tests call it directly.
pub(super) fn split_tasks(
    render: &RenderFacts,
    render_base: f64,
    document_url: &str,
) -> (Vec<MainThreadTask>, Option<ScriptCalibration>) {
    let calibration = render
        .benchmark_index
        .filter(|i| i.is_finite() && *i > 0.0)
        .map(|interpreter_index| ScriptCalibration {
            interpreter_index,
            reference_index: REFERENCE_INDEX,
            factor: interpreter_index / REFERENCE_INDEX,
            scaled_tasks: 0,
            clock_bound_tasks: 0,
        });
    let mut calibration = calibration;
    let mut out = Vec::with_capacity(render.tasks.len());
    for t in &render.tasks {
        // Lifecycle dispatch and timer callbacks run page JavaScript (a `load` handler is script work), so they are
        // scripting too, attributed to the document when no script is named.
        let is_script = t.group == "scriptEvaluation" || t.group == "other";
        if !is_script {
            out.push(MainThreadTask {
                start_ms: render_base + t.start_ms,
                duration_ms: t.duration_ms,
                group: t.group,
                url: t.url.clone(),
                forced_reflow: t.forced_reflow,
            });
            continue;
        }
        let url = t
            .url
            .clone()
            .or_else(|| (t.group == "other").then(|| document_url.to_string()));
        let parse_ms = t.parse_ms.clamp(0.0, t.duration_ms);
        let exec_ms = t.duration_ms - parse_ms;
        let clock_bound = t.clock_reads >= CLOCK_BOUND_READS;
        let mut factor = 1.0;
        if let Some(c) = calibration.as_mut() {
            if clock_bound {
                c.clock_bound_tasks += 1;
            } else {
                c.scaled_tasks += 1;
                factor = c.factor;
            }
        }
        let start = render_base + t.start_ms;
        if parse_ms > 0.0 {
            out.push(MainThreadTask {
                start_ms: start,
                duration_ms: parse_ms,
                group: "scriptParseCompile",
                url: url.clone(),
                forced_reflow: false,
            });
        }
        out.push(MainThreadTask {
            start_ms: start + parse_ms,
            duration_ms: exec_ms * factor,
            group: "scriptEvaluation",
            url,
            forced_reflow: t.forced_reflow,
        });
    }
    (out, calibration)
}

/// A non-blocking gap for the main-thread fact: the durations are usable and the warning says how they were made.
fn gap_partial(gaps: &mut Vec<Gap>, detail: String) {
    super::context::partial_gap(gaps, facts::MAIN_THREAD, &detail);
}

/// `performance.mark` and `performance.measure`: the runtime keeps no timeline, so none is listed.
pub(super) fn user_timings(cx: &Ctx<'_>, gaps: &mut Vec<Gap>) -> Vec<UserTiming> {
    let Some(render) = cx.render else {
        gap(
            gaps,
            facts::USER_TIMINGS,
            "the page was not rendered, so its marks and measures are not known",
        );
        return Vec::new();
    };
    render
        .user_timings
        .iter()
        .map(|t| UserTiming {
            name: t.name.clone(),
            kind: t.kind,
            start_ms: t.start_ms,
            duration_ms: t.duration_ms,
        })
        .collect()
}
