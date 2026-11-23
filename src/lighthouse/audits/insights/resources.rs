//! The resource insights: image delivery, web font display, DOM size and the viewport. Models:
//! `ImageDelivery.js`, `FontDisplay.js`, `DOMSize.js` and `Viewport.js`.

use serde_json::{json, Value};

use super::common::{
    lantern_savings, list_gap, run_insight, Category, Insight, Spec, State, Verdict,
};
use crate::lighthouse::artifacts::{ImageElement, NetworkRequest, ResourceType};
use crate::lighthouse::audits::best_practices::common::{node, table};
use crate::lighthouse::{AuditCx, AuditResult};

// --- Image delivery --------------------------------------------------------------------------------

const IMAGE_DELIVERY: Spec = Spec {
    id: "image-delivery-insight",
    title: "Image size and format",
    description: "Images that are larger than they are shown, or in a heavier format than they need, waste bytes.",
    category: Category::Lcp,
    key: None,
};

/// Images above this size can be re-encoded as video (`GIF_SIZE_THRESHOLD`).
const GIF_SIZE_THRESHOLD: f64 = 100.0 * 1024.0;
/// Bytes per pixel an AVIF file should stay under (`TARGET_BYTES_PER_PIXEL_AVIF`).
const TARGET_BYTES_PER_PIXEL_AVIF: f64 = 2.0 / 12.0;
/// A format or size saving must beat this to be reported (`BYTE_SAVINGS_THRESHOLD`).
const BYTE_SAVINGS_THRESHOLD: f64 = 4096.0;
/// A picture or srcset image is only resized when the saving beats this.
const BYTE_SAVINGS_THRESHOLD_RESPONSIVE: f64 = 12288.0;

pub(super) fn image_delivery_insight(cx: &AuditCx<'_>) -> AuditResult {
    run_insight(&IMAGE_DELIVERY, cx, judge_image_delivery)
}

/// One image that can be delivered in a smaller form.
struct Optimizable {
    request: usize,
    element_index: usize,
    byte_savings: f64,
}

fn judge_image_delivery(cx: &AuditCx<'_>) -> Verdict {
    let requests = &cx.artifacts.network_requests;
    if let Some(v) = list_gap(cx, requests, "network") {
        return v;
    }
    if let Some(v) = list_gap(cx, &cx.artifacts.image_elements, "image") {
        return v;
    }
    let dpr = dpr(cx);
    let mut found: Vec<Optimizable> = Vec::new();
    for (index, request) in requests.iter().enumerate() {
        if request.resource_type != ResourceType::Image
            || request.mime_type.as_deref() == Some("image/svg+xml")
        {
            continue;
        }
        let painted: Vec<usize> = cx
            .artifacts
            .image_elements
            .iter()
            .enumerate()
            .filter(|(_, e)| e.src == request.url)
            .map(|(i, _)| i)
            .collect();
        if painted.is_empty() {
            continue;
        }
        // The painting with the most displayed pixels is the one that matters.
        let Some(&largest) = painted.iter().max_by(|a, b| {
            displayed_pixels(&cx.artifacts.image_elements[**a], dpr)
                .total_cmp(&displayed_pixels(&cx.artifacts.image_elements[**b], dpr))
        }) else {
            continue;
        };
        let element = &cx.artifacts.image_elements[largest];
        let (Some(nw), Some(nh)) = (element.natural_width, element.natural_height) else {
            return Verdict::Error(format!(
                "the natural size of {} was not gathered",
                request.url
            ));
        };
        let file_pixels = f64::from(nw) * f64::from(nh);
        if file_pixels == 0.0 {
            continue;
        }
        let image_bytes = request.resource_size.min(request.transfer_size) as f64;
        let mut optimizations: Vec<Value> = Vec::new();
        let mut best_format = 0.0_f64;
        if request.mime_type.as_deref() == Some("image/gif") {
            if image_bytes > GIF_SIZE_THRESHOLD && request.resource_size > 0 {
                let percent =
                    ((29.1 * (request.resource_size as f64).log10() - 100.7 + 0.5).floor()) / 100.0;
                let saving = (image_bytes * percent + 0.5).floor();
                optimizations.push(json!({"type": "VIDEO_FORMAT", "byteSavings": saving}));
                best_format = best_format.max(saving);
            }
        } else if image_bytes / file_pixels > TARGET_BYTES_PER_PIXEL_AVIF {
            let ideal = (TARGET_BYTES_PER_PIXEL_AVIF * file_pixels + 0.5).floor();
            let saving = image_bytes - ideal;
            let kind = match request.mime_type.as_deref() {
                Some("image/webp") | Some("image/avif") => "ADJUST_COMPRESSION",
                _ => "MODERN_FORMAT_OR_COMPRESSION",
            };
            optimizations.push(json!({"type": kind, "byteSavings": saving}));
            best_format = best_format.max(saving);
        }
        let displayed = displayed_pixels(element, dpr);
        let wasted_ratio = 1.0 - displayed / file_pixels;
        let mut image_savings = best_format;
        if wasted_ratio > 0.0 && !element.is_css {
            let saving = (wasted_ratio * image_bytes + 0.5).floor();
            let had_breakpoints =
                element.is_picture || element.has_srcset || element.srcset.is_some();
            if !had_breakpoints || saving > BYTE_SAVINGS_THRESHOLD_RESPONSIVE {
                image_savings += (wasted_ratio * (image_bytes - best_format) + 0.5).floor();
                optimizations.push(json!({
                    "type": "RESPONSIVE_SIZE",
                    "byteSavings": saving,
                    "fileDimensions": {"width": nw, "height": nh},
                    "displayDimensions": {
                        "width": (element.displayed_width as f64 * dpr + 0.5).floor(),
                        "height": (element.displayed_height as f64 * dpr + 0.5).floor(),
                    },
                }));
            }
        }
        optimizations.retain(|o| o["byteSavings"].as_f64().unwrap_or(0.0) > BYTE_SAVINGS_THRESHOLD);
        if !optimizations.is_empty() {
            found.push(Optimizable {
                request: index,
                element_index: largest,
                byte_savings: image_savings,
            });
        }
    }
    found.sort_by(|a, b| {
        b.byte_savings.total_cmp(&a.byte_savings).then(
            requests[b.request]
                .resource_size
                .cmp(&requests[a.request].resource_size),
        )
    });
    let total: f64 = found.iter().map(|f| f.byte_savings).sum();
    let wasted: Vec<(usize, u64)> = found
        .iter()
        .map(|f| (f.request, f.byte_savings.round() as u64))
        .collect();
    let items: Vec<Value> = found
        .iter()
        .map(|f| {
            let element = &cx.artifacts.image_elements[f.element_index];
            let request = &requests[f.request];
            json!({
                "node": node(&element.selector, &element.snippet),
                "url": request.url,
                "totalBytes": request.resource_size,
                "wastedBytes": f.byte_savings,
            })
        })
        .collect();
    let state = if found.is_empty() {
        State::Pass
    } else {
        State::Fail
    };
    Verdict::Judged(Insight {
        state,
        savings: Some(lantern_savings(cx, wasted)),
        wasted_bytes: Some(total),
        numeric: None,
        details: table(
            &[
                ("node", "node", "Element"),
                ("url", "url", "URL"),
                ("totalBytes", "bytes", "Resource size"),
                ("wastedBytes", "bytes", "Wasted bytes"),
            ],
            items,
        ),
        warnings: Vec::new(),
        modelled: true,
    })
}

/// The device pixel ratio the page was emulated at, or 1 when it was not recorded.
fn dpr(cx: &AuditCx<'_>) -> f64 {
    let ratio = cx.artifacts.viewport.device_pixel_ratio;
    if ratio > 0.0 && ratio.is_finite() {
        ratio
    } else {
        1.0
    }
}

/// Displayed size in device pixels: CSS pixels on the emulated viewport times the emulated ratio.
fn displayed_pixels(element: &ImageElement, dpr: f64) -> f64 {
    let w = element.displayed_width as f64 * dpr;
    let h = element.displayed_height as f64 * dpr;
    w * h
}

// --- Font display ----------------------------------------------------------------------------------

const FONT_DISPLAY: Spec = Spec {
    id: "font-display-insight",
    title: "Web font display",
    description:
        "Text can stay hidden while a web font loads. A swap or optional display keeps it readable.",
    category: Category::Inp,
    key: Some("FCP"),
};

/// The longest a font can be counted as blocking text (`Math.min(wastedTime, 3000)`).
const FONT_WASTE_CAP_MS: f64 = 3000.0;

pub(super) fn font_display_insight(cx: &AuditCx<'_>) -> AuditResult {
    run_insight(&FONT_DISPLAY, cx, judge_font_display)
}

fn judge_font_display(cx: &AuditCx<'_>) -> Verdict {
    let requests = &cx.artifacts.network_requests;
    if let Some(v) = list_gap(cx, requests, "network") {
        return v;
    }
    if let Some(v) = list_gap(cx, &cx.artifacts.font_faces, "font") {
        return v;
    }
    let mut fonts: Vec<(String, String, f64)> = Vec::new();
    for face in cx.artifacts.font_faces.iter().filter(|f| f.loaded) {
        // Chrome's default for a face without a descriptor is `auto`.
        let display = face.font_display.as_deref().unwrap_or("auto");
        if !matches!(display, "block" | "fallback" | "auto") {
            continue;
        }
        let Some(src) = face.src.as_deref() else {
            return Verdict::Error(format!(
                "the source of the {} font was not gathered",
                face.family
            ));
        };
        let Some(request) = requests
            .iter()
            .find(|r| r.resource_type == ResourceType::Font && src.contains(r.url.as_str()))
        else {
            return Verdict::Error(format!(
                "the request for the {} font was not gathered",
                face.family
            ));
        };
        let wasted = font_wasted_ms(request);
        if wasted == 0.0 {
            continue;
        }
        fonts.push((face.family.clone(), request.url.clone(), wasted));
    }
    fonts.sort_by(|a, b| b.2.total_cmp(&a.2));
    let worst = fonts.iter().map(|f| f.2).fold(0.0_f64, f64::max);
    let items: Vec<Value> = fonts
        .iter()
        .map(|(_, url, wasted)| json!({"url": url, "wastedMs": wasted}))
        .collect();
    let savings = if fonts.is_empty() {
        Vec::new()
    } else {
        vec![("FCP", worst)]
    };
    Verdict::Judged(Insight {
        state: if fonts.is_empty() {
            State::Pass
        } else {
            State::Fail
        },
        savings: Some(savings),
        wasted_bytes: None,
        numeric: None,
        details: table(
            &[("url", "url", "URL"), ("wastedMs", "ms", "Blocked time")],
            items,
        ),
        warnings: Vec::new(),
        modelled: false,
    })
}

/// The time a font request kept text hidden: its duration, to 5 ms, capped.
fn font_wasted_ms(request: &NetworkRequest) -> f64 {
    let ms = request.end_ms - request.start_ms;
    let floored = (ms / 5.0).floor() * 5.0;
    floored.max(0.0).min(FONT_WASTE_CAP_MS)
}

// --- DOM size --------------------------------------------------------------------------------------

const DOM_SIZE: Spec = Spec {
    id: "dom-size-insight",
    title: "DOM size and style updates",
    description:
        "A large page structure, and long style or layout updates, make every update slower.",
    category: Category::Inp,
    key: None,
};

/// A style or layout task at least this long is a large update.
const LARGE_UPDATE_MS: f64 = 40.0;

pub(super) fn dom_size_insight(cx: &AuditCx<'_>) -> AuditResult {
    run_insight(&DOM_SIZE, cx, judge_dom_size)
}

fn judge_dom_size(cx: &AuditCx<'_>) -> Verdict {
    let stats = &cx.artifacts.dom_stats;
    if stats.total_body_elements == 0 {
        return Verdict::Error("the DOM statistics were not gathered".to_string());
    }
    if let Some(v) = list_gap(cx, &cx.artifacts.main_thread_tasks, "mainthread") {
        return v;
    }
    let large_updates = cx
        .artifacts
        .main_thread_tasks
        .iter()
        .filter(|t| t.group == "styleLayout" && t.duration_ms >= LARGE_UPDATE_MS)
        .count();
    let rows = vec![
        json!({
            "statistic": "Total elements",
            "node": Value::Null,
            "value": {"type": "numeric", "granularity": 1, "value": stats.total_body_elements},
        }),
        json!({
            "statistic": "Maximum DOM depth",
            "node": stats.max_depth_selector.as_deref().map_or(Value::Null, |s| node(s, "")),
            "value": {"type": "numeric", "granularity": 1, "value": stats.max_depth},
        }),
        json!({
            "statistic": "Most children of one element",
            "node": stats.max_children_selector.as_deref().map_or(Value::Null, |s| node(s, "")),
            "value": {"type": "numeric", "granularity": 1, "value": stats.max_children},
        }),
    ];
    let state = if large_updates > 0 {
        State::Informative
    } else {
        State::Pass
    };
    Verdict::Judged(Insight {
        state,
        savings: None,
        wasted_bytes: None,
        numeric: Some((stats.total_body_elements as f64, "element")),
        details: table(
            &[
                ("statistic", "text", "Statistic"),
                ("node", "node", "Element"),
                ("value", "numeric", "Value"),
            ],
            rows,
        ),
        warnings: vec![
            "Style and layout updates are judged by their duration only: the dirty-object and element counts are not gathered."
                .to_string(),
        ],
        modelled: true,
    })
}

// --- Viewport --------------------------------------------------------------------------------------

const VIEWPORT: Spec = Spec {
    id: "viewport-insight",
    title: "Mobile viewport",
    description: "A viewport meta tag lets the page scale to the device width. Without one, touch input is delayed.",
    category: Category::Inp,
    key: Some("INP"),
};

pub(super) fn viewport_insight(cx: &AuditCx<'_>) -> AuditResult {
    run_insight(&VIEWPORT, cx, judge_viewport)
}

fn judge_viewport(cx: &AuditCx<'_>) -> Verdict {
    if let Some(v) = list_gap(cx, &cx.artifacts.meta_elements, "meta") {
        return v;
    }
    let viewport = cx.artifacts.meta_elements.iter().find(|m| {
        m.name
            .as_deref()
            .is_some_and(|n| n.eq_ignore_ascii_case("viewport"))
    });
    let optimized = viewport
        .and_then(|m| m.content.as_deref())
        .is_some_and(mobile_optimized_content);
    let rows: Vec<Value> = viewport
        .map(|m| vec![json!({"node": node(&m.selector, "")})])
        .unwrap_or_default();
    let warnings = if optimized {
        Vec::new()
    } else {
        vec!["The input delay of the interactions behind this finding is not gathered, so no savings are given.".to_string()]
    };
    Verdict::Judged(Insight {
        state: if optimized { State::Pass } else { State::Fail },
        savings: None,
        wasted_bytes: None,
        numeric: None,
        details: table(&[("node", "node", "Element")], rows),
        warnings,
        modelled: true,
    })
}

/// Whether a viewport declaration makes the page mobile-optimised. The compositor's own flag is
/// not gathered; this is the declaration Chrome reads for it: a device-width or an initial scale of 1.
fn mobile_optimized_content(content: &str) -> bool {
    let compact: String = content
        .chars()
        .filter(|c| !c.is_whitespace())
        .collect::<String>()
        .to_ascii_lowercase();
    compact.split(',').any(|part| {
        part == "width=device-width" || part == "initial-scale=1" || part == "initial-scale=1.0"
    })
}
