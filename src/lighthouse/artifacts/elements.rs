//! Elements the audits point at: images (markup, displayed size, natural size and bytes), form
//! inputs, and the trace elements (the LCP element, layout shifts and non-composited animations).

use super::context::{gap, opening_tag, resolve, selector, url_key, walk, Ctx};
use super::{facts, Gap};
use super::{
    AnimatedElement, ImageElement, InputElement, LayoutShift, LcpElement, NetworkRequest,
    TraceElements,
};
use crate::seo_probe::layoutfacts::ImageBoxFact;

fn attr_opt(el: &crate::dom::Element, name: &str) -> Option<String> {
    el.attr(name).map(str::to_string)
}

/// The `<img>` elements of the document, each with its displayed size from the layout, its
/// natural size and bytes from the link scan, plus the CSS background images the layout placed.
pub(super) fn image_elements(cx: &Ctx<'_>, gaps: &mut Vec<Gap>) -> Vec<ImageElement> {
    let base = cx.base.clone();
    let boxes: &[ImageBoxFact] = cx.layout.map(|l| l.images.as_slice()).unwrap_or(&[]);
    let mut used = vec![false; boxes.len()];
    let mut out = Vec::new();

    for visit in walk(&cx.dom) {
        let Some(el) = cx.dom.elements.get(visit.idx) else {
            continue;
        };
        if !el.local_name().eq_ignore_ascii_case("img") {
            continue;
        }
        let raw = el.attr("src").unwrap_or("").to_string();
        let src = resolve(&base, &raw).unwrap_or(raw);
        let mut img = ImageElement {
            src: src.clone(),
            selector: selector(&cx.dom, visit.idx),
            snippet: opening_tag(&cx.dom, visit.idx),
            alt: attr_opt(el, "alt"),
            attribute_width: attr_opt(el, "width"),
            attribute_height: attr_opt(el, "height"),
            loading: attr_opt(el, "loading").map(|v| v.to_ascii_lowercase()),
            fetch_priority: attr_opt(el, "fetchpriority").map(|v| v.to_ascii_lowercase()),
            has_srcset: el.attr("srcset").is_some(),
            srcset: attr_opt(el, "srcset"),
            ..ImageElement::default()
        };
        if let Some(i) = (0..boxes.len()).find(|&i| {
            !used[i] && !boxes[i].is_css_background && boxes[i].src.as_deref() == Some(src.as_str())
        }) {
            used[i] = true;
            apply_box(&mut img, &boxes[i], cx.mobile());
        }
        enrich_from_scan(cx, &mut img);
        out.push(img);
    }

    for (i, b) in boxes.iter().enumerate() {
        if !b.is_css_background || used[i] {
            continue;
        }
        let mut img = ImageElement {
            src: b.src.clone().unwrap_or_default(),
            selector: b.selector.clone(),
            snippet: b.snippet.clone(),
            is_css: true,
            ..ImageElement::default()
        };
        apply_box(&mut img, b, cx.mobile());
        enrich_from_scan(cx, &mut img);
        out.push(img);
    }

    if cx.layout.is_none() {
        gap(
            gaps,
            facts::IMAGE_LAYOUT,
            "the layout collector did not run, so displayed sizes, CSS backgrounds and in-viewport flags are missing",
        );
    } else if !out.is_empty() {
        if cx.layout.is_some_and(|l| l.elements_truncated) {
            super::context::partial_gap(
                gaps,
                facts::IMAGE_SIZES,
                "every <img> has its displayed size, but CSS background images after the first 3000 elements of the document are not listed",
            );
        }
    }
    out
}

/// Copy the layout box of an image: the displayed size at the form factor, CSS sizing, viewport
/// membership and the picture flag.
fn apply_box(img: &mut ImageElement, b: &ImageBoxFact, mobile: bool) {
    // The displayed size at the form factor's Lighthouse viewport (412x823 or 1350x940).
    let rect = if mobile {
        b.lighthouse_mobile.as_ref()
    } else {
        b.lighthouse_desktop.as_ref()
    };
    if let Some(r) = rect {
        img.displayed_width = r.w.max(0) as u32;
        img.displayed_height = r.h.max(0) as u32;
    }
    img.css_sized = b.css_sized;
    img.object_fit = b.object_fit.clone();
    img.image_rendering = b.image_rendering.clone();
    img.position = b.position.clone();
    img.aspect_ratio = b.aspect_ratio.clone();
    img.in_viewport = if mobile {
        b.in_viewport_mobile
    } else {
        b.in_viewport_desktop
    };
    img.is_picture = b.in_picture;
    img.is_css = b.is_css_background;
    if img.fetch_priority.is_none() {
        img.fetch_priority = b.fetchpriority_attr.clone().map(|v| v.to_ascii_lowercase());
    }
    if img.loading.is_none() {
        img.loading = b.loading_attr.clone().map(|v| v.to_ascii_lowercase());
    }
}

/// Natural size, type, animation and bytes from the link scan's image and asset facts.
fn enrich_from_scan(cx: &Ctx<'_>, img: &mut ImageElement) {
    let key = url_key(&img.src);
    if let Some(fact) = cx.linkscan.images.iter().find(|f| url_key(&f.url) == key) {
        img.natural_width = fact.natural_width;
        img.natural_height = fact.natural_height;
        img.animated = fact.animated;
        img.mime_type = fact.format.map(|f| format!("image/{f}"));
    }
    if let Some(asset) = cx.linkscan.assets.iter().find(|a| url_key(&a.url) == key) {
        img.transfer_size = asset.content_length.or(Some(asset.body_bytes));
        img.resource_size = Some(asset.body_bytes);
        if img.mime_type.is_none() {
            img.mime_type = asset
                .content_type
                .as_deref()
                .map(|c| c.split(';').next().unwrap_or("").trim().to_string());
        }
    }
}

/// The form controls of the document. The layout's entries carry labels and the form's tool
/// attributes; without the layout only the markup is read.
pub(super) fn inputs(cx: &Ctx<'_>, gaps: &mut Vec<Gap>) -> Vec<InputElement> {
    if let Some(layout) = cx.layout {
        // `prevents_paste` is the attribute form only: an `onpaste` handler whose text cancels the
        // paste. A bare `paste` listener registered with addEventListener does not count, since
        // the runtime does not say whether it cancels the event.
        return layout
            .inputs
            .iter()
            .map(|f| InputElement {
                tag: f.tag.clone(),
                input_type: f.input_type.clone(),
                name: f.name.clone(),
                id: f.id.clone(),
                autocomplete: f.autocomplete.clone(),
                placeholder: f.placeholder.clone(),
                labels: f.labels.clone(),
                prevents_paste: f.onpaste.as_deref().is_some_and(cancels_paste),
                form_tool_name: f.form_tool_name.clone(),
                form_tool_description: f.form_tool_description.clone(),
                selector: f.selector.clone(),
                snippet: f.snippet.clone(),
            })
            .collect();
    }
    gap(
        gaps,
        facts::INPUT_LAYOUT,
        "the layout collector did not run, so labels and the enclosing form's tool attributes are missing",
    );
    let mut out = Vec::new();
    for visit in walk(&cx.dom) {
        let Some(el) = cx.dom.elements.get(visit.idx) else {
            continue;
        };
        let tag = el.local_name().to_ascii_lowercase();
        if !matches!(tag.as_str(), "input" | "select" | "textarea") {
            continue;
        }
        out.push(InputElement {
            input_type: if tag == "input" {
                attr_opt(el, "type").map(|t| t.to_ascii_lowercase())
            } else {
                None
            },
            name: attr_opt(el, "name"),
            id: attr_opt(el, "id"),
            autocomplete: attr_opt(el, "autocomplete"),
            placeholder: attr_opt(el, "placeholder"),
            prevents_paste: attr_opt(el, "onpaste")
                .as_deref()
                .is_some_and(cancels_paste),
            selector: selector(&cx.dom, visit.idx),
            snippet: opening_tag(&cx.dom, visit.idx),
            tag,
            ..InputElement::default()
        });
    }
    out
}

/// An `onpaste` handler whose text cancels the paste.
fn cancels_paste(handler: &str) -> bool {
    let h = handler.to_ascii_lowercase();
    h.contains("preventdefault") || h.contains("return false")
}

/// The LCP element, the layout shifts behind CLS and the non-composited animations.
pub(super) fn trace_elements(
    cx: &Ctx<'_>,
    requests: &[NetworkRequest],
    gaps: &mut Vec<Gap>,
) -> TraceElements {
    TraceElements {
        lcp: lcp(cx, requests, gaps),
        layout_shifts: layout_shifts(cx, gaps),
        non_composited_animations: animations(cx, gaps),
    }
}

fn lcp(cx: &Ctx<'_>, requests: &[NetworkRequest], gaps: &mut Vec<Gap>) -> Option<LcpElement> {
    let Some(vitals) = cx.vitals else {
        gap(
            gaps,
            facts::LCP_ELEMENT,
            "the LCP element comes from the vitals model, which did not run",
        );
        return None;
    };
    let sel = vitals.lcp_element.clone()?;
    let kind = vitals
        .lcp_kind
        .clone()
        .unwrap_or_else(|| "text".to_string());
    let largest = if cx.mobile() {
        cx.layout.and_then(|l| l.largest_above_fold_mobile.as_ref())
    } else {
        cx.layout
            .and_then(|l| l.largest_above_fold_desktop.as_ref())
    };
    let snippet = largest
        .filter(|l| l.selector == sel)
        .map(|l| l.snippet.clone())
        .or_else(|| {
            cx.layout
                .and_then(|l| l.images.iter().find(|b| b.selector == sel))
                .map(|b| b.snippet.clone())
        })
        .unwrap_or_default();
    let src = largest
        .filter(|l| l.selector == sel)
        .and_then(|l| l.src.clone())
        .or_else(|| {
            cx.layout
                .and_then(|l| l.images.iter().find(|b| b.selector == sel))
                .and_then(|b| b.src.clone())
        });
    let request = if kind == "image" {
        src.as_deref().and_then(|s| {
            requests.iter().position(|r| {
                url_key(&r.url) == url_key(s) && r.resource_type == super::ResourceType::Image
            })
        })
    } else {
        None
    };
    let discoverable = src.as_deref().is_some_and(|s| {
        let path = s.split_once("//").map_or(s, |(_, rest)| rest);
        let path = path.find('/').map_or("", |i| &path[i..]);
        cx.page.html.contains(s) || (!path.is_empty() && cx.page.html.contains(path))
    });
    let block = cx
        .layout
        .and_then(|l| l.images.iter().find(|b| b.selector == sel));
    Some(LcpElement {
        selector: sel,
        snippet,
        kind,
        request,
        discoverable_in_html: discoverable,
        lazy_loaded: block.is_some_and(|b| b.loading_attr.as_deref() == Some("lazy")),
        fetch_priority_high: block.is_some_and(|b| b.fetchpriority_attr.as_deref() == Some("high")),
    })
}

/// One layout shift per contributor in the vitals model. The model keeps each contributor as a
/// line whose score is its trailing number; a line it cannot read is a shift of unknown cause.
fn layout_shifts(cx: &Ctx<'_>, gaps: &mut Vec<Gap>) -> Vec<LayoutShift> {
    let Some(vitals) = cx.vitals else {
        gap(
            gaps,
            facts::LAYOUT_SHIFTS,
            "layout shifts come from the vitals model, which did not run",
        );
        return Vec::new();
    };
    vitals
        .cls_sources
        .iter()
        .map(|line| {
            if let Some(rest) = line.strip_prefix("image ") {
                let src = rest.split(" at y=").next().unwrap_or("").to_string();
                let block = cx.layout.and_then(|l| {
                    l.images
                        .iter()
                        .find(|b| b.src.as_deref() == Some(src.as_str()))
                });
                LayoutShift {
                    selector: block.map(|b| b.selector.clone()).unwrap_or_default(),
                    snippet: block.map(|b| b.snippet.clone()).unwrap_or_default(),
                    score: trailing_number(line, "= ").unwrap_or(0.0),
                    cause: "unsized-image",
                    cause_url: Some(src),
                }
            } else if let Some(rest) = line.strip_prefix("injected content ") {
                let inserted = rest.split(" moves ").next().unwrap_or("").to_string();
                LayoutShift {
                    selector: inserted,
                    snippet: String::new(),
                    score: trailing_number(line, "= ").unwrap_or(0.0),
                    cause: "injected-content",
                    cause_url: None,
                }
            } else if line.starts_with("web font ") {
                LayoutShift {
                    selector: String::new(),
                    snippet: String::new(),
                    score: trailing_number(line, "+").unwrap_or(0.0),
                    cause: "web-font",
                    cause_url: None,
                }
            } else {
                LayoutShift {
                    selector: String::new(),
                    snippet: String::new(),
                    score: 0.0,
                    cause: "unknown",
                    cause_url: None,
                }
            }
        })
        .collect()
}

/// The number after the last `marker` in `line`, up to the next `)` or the end.
fn trailing_number(line: &str, marker: &str) -> Option<f64> {
    let at = line.rfind(marker)? + marker.len();
    let tail: String = line[at..]
        .chars()
        .take_while(|c| c.is_ascii_digit() || *c == '.')
        .collect();
    tail.parse().ok()
}

fn animations(cx: &Ctx<'_>, gaps: &mut Vec<Gap>) -> Vec<AnimatedElement> {
    let Some(layout) = cx.layout else {
        gap(
            gaps,
            facts::ANIMATIONS,
            "animations come from the layout collector, which did not run",
        );
        return Vec::new();
    };
    layout
        .animations
        .iter()
        .filter(|a| !a.composited)
        .map(|a| AnimatedElement {
            selector: a.selector.clone(),
            snippet: a.snippet.clone(),
            animation_name: a.animation_name.clone(),
            properties: a.properties.clone(),
        })
        .collect()
}
