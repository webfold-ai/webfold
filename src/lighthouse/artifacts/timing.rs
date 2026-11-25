//! `observed`: the timings webfold measured or modelled on this host, on the navigation clock, and
//! the visual-progress curve modelled from the above-the-fold blocks.

use super::context::{gap, resolve, url_key, Ctx};
use super::network::DocTiming;
use super::{facts, Gap};
use super::{Completion, NetworkRequest, ObservedTimings, ResourceType, VisualBlock};
use std::collections::HashMap;

/// The observed timings of the page. `render_base` is the navigation time the render starts at.
pub(super) fn observed(
    cx: &Ctx<'_>,
    requests: &[NetworkRequest],
    doc: DocTiming,
    gaps: &mut Vec<Gap>,
) -> ObservedTimings {
    let ttfb_ms = cx
        .page
        .ttfb_ms
        .or(if cx.is_start_page() {
            cx.net.ttfb_ms
        } else {
            None
        })
        .map(|t| t as f64);
    let (dcl, load) = match cx.render {
        Some(r) => (
            r.dom_content_loaded_ms.map(|t| doc.end + t),
            r.load_ms.map(|t| doc.end + t),
        ),
        None => {
            gap(
                gaps,
                facts::DOM_LOAD_TIMES,
                "the page was not rendered, so DOMContentLoaded and load are not timed",
            );
            (None, None)
        }
    };
    let (fcp, lcp, cls, inp) = match cx.vitals {
        Some(v) => (
            v.fcp_ms.map(|t| t as f64),
            v.lcp_ms.map(|t| t as f64),
            v.cls.map(f64::from),
            v.inp_ms.map(|t| t as f64),
        ),
        None => (None, None, None, None),
    };
    if cx.vitals.is_none() {
        gap(
            gaps,
            facts::VITALS,
            "the vitals model did not run, so FCP, LCP, CLS and INP are not known",
        );
    }
    let (visual_progress, visual_blocks) = visual_progress(cx, requests, fcp, doc.end, gaps);
    ObservedTimings {
        ttfb_ms,
        fcp_ms: fcp,
        lcp_ms: lcp,
        dom_content_loaded_ms: dcl,
        load_ms: load,
        cls,
        inp_ms: inp,
        inp_phases: None,
        visual_progress,
        visual_blocks,
    }
}

/// Share of the above-the-fold area painted over time, and what each block waits for. A text block
/// paints at first paint, or at its web font's arrival when it names one; an image paints when its
/// request ends. The completions are returned too, so the simulation can time them on its clock.
fn visual_progress(
    cx: &Ctx<'_>,
    requests: &[NetworkRequest],
    fcp: Option<f64>,
    doc_end: f64,
    gaps: &mut Vec<Gap>,
) -> (Vec<(f64, f64)>, Vec<VisualBlock>) {
    let Some(layout) = cx.layout else {
        gap(
            gaps,
            facts::VISUAL_PROGRESS,
            "visual progress needs the layout collector, which did not run",
        );
        return (Vec::new(), Vec::new());
    };
    let area = |b: &crate::seo_probe::layoutfacts::AboveFoldBlock| {
        let v = if cx.mobile() {
            b.area_mobile
        } else {
            b.area_desktop
        };
        v.max(0) as f64
    };
    // A font family's arrival: the request of the font its faces name that ends last.
    let mut family_request: HashMap<&str, usize> = HashMap::new();
    for face in &layout.css.font_face {
        let Some(src) = face.src.as_deref().and_then(|s| resolve(&cx.base, s)) else {
            continue;
        };
        let key = url_key(&src);
        let Some(i) = requests
            .iter()
            .position(|r| r.resource_type == ResourceType::Font && url_key(&r.url) == key)
        else {
            continue;
        };
        let slot = family_request.entry(face.family.as_str()).or_insert(i);
        if requests[i].end_ms > requests[*slot].end_ms {
            *slot = i;
        }
    }
    let first_paint = match fcp {
        Some(t) => t,
        None => {
            gap(
                gaps,
                facts::FIRST_PAINT,
                "no first paint time exists, so text blocks are counted at the end of the document",
            );
            doc_end
        }
    };
    let mut items: Vec<(f64, f64)> = Vec::new();
    let mut blocks: Vec<VisualBlock> = Vec::new();
    let mut missing_image = false;
    for block in &layout.above_fold_blocks {
        let a = area(block);
        if a <= 0.0 {
            continue;
        }
        let completion = match block.kind {
            "text" => block
                .font_family
                .as_deref()
                .and_then(|f| family_request.get(f).copied())
                .map_or(Completion::FirstPaint, Completion::Request),
            _ => {
                let key = block.src.as_deref().map(url_key);
                match key.and_then(|k| requests.iter().position(|r| url_key(&r.url) == k)) {
                    Some(i) => Completion::Request(i),
                    None => {
                        missing_image = true;
                        Completion::DocumentEnd
                    }
                }
            }
        };
        let at = match completion {
            Completion::FirstPaint => first_paint,
            Completion::Request(i) => requests[i].end_ms,
            Completion::DocumentEnd => doc_end,
        };
        items.push((at, a));
        blocks.push(VisualBlock {
            area: a,
            completion,
        });
    }
    if missing_image {
        gap(
            gaps,
            facts::IMAGE_REQUEST,
            "an above-the-fold image has no request, so it is counted at the end of the document",
        );
    }
    let total: f64 = items.iter().map(|(_, a)| a).sum();
    if total <= 0.0 {
        gap(
            gaps,
            facts::VISIBLE_BLOCKS,
            "no visible above-the-fold block, so visual progress is empty",
        );
        return (Vec::new(), Vec::new());
    }
    items.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut out: Vec<(f64, f64)> = Vec::new();
    let mut cum = 0.0;
    for (at, a) in items {
        cum += a;
        let share = (cum / total).min(1.0);
        match out.last_mut() {
            Some(last) if last.0 == at => last.1 = share,
            _ => out.push((at, share)),
        }
    }
    if let Some(last) = out.last_mut() {
        last.1 = 1.0;
    }
    (out, blocks)
}

/// One frame, the presentation delay before any forced layout is added.
const FRAME_MS: f64 = 16.0;

/// The phases of the slowest dispatched interaction (the longest handler that ran without error).
/// `None` when no interaction ran, or the slowest one was not dispatched on the render clock.
pub(super) fn inp_phases(
    cx: &Ctx<'_>,
    tasks: &[super::MainThreadTask],
    doc_end: f64,
) -> Option<super::InpPhases> {
    let render = cx.render?;
    let slowest = render
        .interactions
        .iter()
        .filter(|i| i.error.is_none())
        .max_by_key(|i| i.handler_ms)?;
    let dispatched = doc_end + slowest.dispatched_at_ms?;
    let input_delay_ms = tasks
        .iter()
        .filter(|t| t.start_ms <= dispatched && dispatched < t.start_ms + t.duration_ms)
        .map(|t| t.start_ms + t.duration_ms - dispatched)
        .fold(0.0, f64::max);
    let processing_ms = slowest.handler_ms as f64;
    let handler_end = dispatched + processing_ms;
    let forced_layout_ms: f64 = tasks
        .iter()
        .filter(|t| {
            t.forced_reflow
                && t.group == "styleLayout"
                && t.start_ms >= dispatched
                && t.start_ms < handler_end
        })
        .map(|t| t.duration_ms)
        .sum();
    Some(super::InpPhases {
        selector: slowest.selector.clone(),
        input_delay_ms,
        processing_ms,
        presentation_delay_ms: FRAME_MS + forced_layout_ms,
    })
}
