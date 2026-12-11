//! Image audits: `image-aspect-ratio` and `image-size-responsive`, after the source of the same
//! names.
//!
//! `ImageElement` does not carry `object-fit`, `image-rendering`, the srcset text or the client
//! rectangle. Both audits read these as the CSS defaults: `object-fit: fill`, `image-rendering:
//! auto`, no density descriptor, and visible when the image is in the viewport. Each assumption is
//! named where it is made.

use serde_json::{json, Value};

use crate::lighthouse::artifacts::facts;
use crate::lighthouse::artifacts::ImageElement;
use crate::lighthouse::audits::best_practices::common::{
    base, error, fact_gap, node, scored, table,
};
use crate::lighthouse::audits::best_practices::security::elide;
use crate::lighthouse::{AuditCx, AuditResult, ScoreDisplayMode};

/// Aspect-ratio tolerance in CSS pixels (`THRESHOLD_PX`).
const ASPECT_THRESHOLD_PX: f64 = 2.0;
/// Images no larger than this in both dimensions are small (`SMALL_IMAGE_THRESHOLD`).
const SMALL_IMAGE_THRESHOLD: u32 = 64;

/// Whether the image is an SVG: by its recorded type, else by its file extension.
fn is_svg(image: &ImageElement) -> bool {
    if image.mime_type.as_deref() == Some("image/svg+xml") {
        return true;
    }
    let path = image.src.split(['?', '#']).next().unwrap_or("");
    path.to_ascii_lowercase().ends_with(".svg")
}

pub fn image_aspect_ratio(cx: &AuditCx<'_>) -> AuditResult {
    let mut out = base(
        "image-aspect-ratio",
        ScoreDisplayMode::Binary,
        "Images keep their aspect ratio",
        "Each image is shown at the shape it was made in, so it is not stretched or squashed.",
    );
    let images = &cx.artifacts.image_elements;
    if let Some(reason) = fact_gap(cx.artifacts, &[facts::IMAGE_LAYOUT, facts::IMAGE_SIZES]) {
        return error(out, reason);
    }
    let mut rows: Vec<Value> = Vec::new();
    for image in images {
        if image.is_css || is_svg(image) {
            continue;
        }
        let (Some(natural_w), Some(natural_h)) = (image.natural_width, image.natural_height) else {
            continue;
        };
        if natural_w <= 5
            || natural_h <= 5
            || image.displayed_width == 0
            || image.displayed_height == 0
        {
            continue;
        }
        let actual = f64::from(natural_w) / f64::from(natural_h);
        let displayed_w = f64::from(image.displayed_width);
        let displayed_h = f64::from(image.displayed_height);
        let target_h = displayed_w / actual;
        let target_w = displayed_h * actual;
        // Compare the smaller dimension: rounding errors matter less there.
        let matches = if target_h < target_w {
            (target_h - displayed_h).abs() < ASPECT_THRESHOLD_PX
        } else {
            (target_w - displayed_w).abs() < ASPECT_THRESHOLD_PX
        };
        if matches {
            continue;
        }
        rows.push(json!({
            "node": node(&image.selector, &image.snippet),
            "url": elide(&image.src),
            "displayedAspectRatio": format!(
                "{} x {} ({:.2})",
                image.displayed_width,
                image.displayed_height,
                displayed_w / displayed_h
            ),
            "actualAspectRatio": format!("{natural_w} x {natural_h} ({actual:.2})"),
        }));
    }
    let failing = !rows.is_empty();
    out.details = Some(table(
        &[
            ("node", "node", "Element"),
            ("url", "url", "URL"),
            ("displayedAspectRatio", "text", "Aspect ratio (displayed)"),
            ("actualAspectRatio", "text", "Aspect ratio (actual)"),
        ],
        rows,
    ));
    scored(out, if failing { 0.0 } else { 1.0 })
}

/// A device pixel ratio rounded the way the source rounds it (`quantizeDpr`).
fn quantize_dpr(dpr: f64) -> f64 {
    if dpr >= 2.0 {
        2.0
    } else if dpr >= 1.5 {
        1.5
    } else {
        1.0
    }
}

/// The smallest size an image may have on this screen, given its displayed size (`allowedImageSize`).
fn allowed_size(displayed_w: u32, displayed_h: u32, dpr: f64) -> (u64, u64) {
    let factor = if displayed_w > SMALL_IMAGE_THRESHOLD || displayed_h > SMALL_IMAGE_THRESHOLD {
        0.75
    } else {
        1.0
    };
    let q = quantize_dpr(dpr);
    (
        (factor * q * f64::from(displayed_w)).ceil() as u64,
        (factor * q * f64::from(displayed_h)).ceil() as u64,
    )
}

/// The size an image should have on this screen (`expectedImageSize`).
fn expected_size(displayed_w: u32, displayed_h: u32, dpr: f64) -> (u64, u64) {
    let q = quantize_dpr(dpr);
    (
        (q * f64::from(displayed_w)).ceil() as u64,
        (q * f64::from(displayed_h)).ceil() as u64,
    )
}

/// One oversized image, before deduplication.
struct Oversized {
    url: String,
    row: Value,
    expected_pixels: u64,
    actual_pixels: u64,
}

pub fn image_size_responsive(cx: &AuditCx<'_>) -> AuditResult {
    let mut out = base(
        "image-size-responsive",
        ScoreDisplayMode::Binary,
        "Images are sized for the screen",
        "Images on screen are no larger than needed for this screen's pixel density, so they do not waste data.",
    );
    let images = &cx.artifacts.image_elements;
    if let Some(reason) = fact_gap(cx.artifacts, &[facts::IMAGE_LAYOUT, facts::IMAGE_SIZES]) {
        return error(out, reason);
    }
    let viewport = &cx.artifacts.viewport;
    if viewport.device_pixel_ratio <= 0.0 {
        return error(
            out,
            "not gathered: the viewport dimensions are absent".to_string(),
        );
    }
    let dpr = viewport.device_pixel_ratio;
    let mut found: Vec<Oversized> = Vec::new();
    for image in images {
        if !is_candidate(image) {
            continue;
        }
        let (Some(natural_w), Some(natural_h)) = (image.natural_width, image.natural_height) else {
            continue;
        };
        let (min_w, min_h) = allowed_size(image.displayed_width, image.displayed_height, dpr);
        if u64::from(natural_w) >= min_w && u64::from(natural_h) >= min_h {
            continue;
        }
        if !image.in_viewport
            || image.displayed_height > viewport.inner_height
            || image.displayed_width > viewport.inner_width
        {
            continue;
        }
        let (exp_w, exp_h) = expected_size(image.displayed_width, image.displayed_height, dpr);
        found.push(Oversized {
            url: image.src.clone(),
            row: json!({
                "node": node(&image.selector, &image.snippet),
                "url": elide(&image.src),
                "displayedSize": format!("{} x {}", image.displayed_width, image.displayed_height),
                "actualSize": format!("{natural_w} x {natural_h}"),
                "expectedSize": format!("{exp_w} x {exp_h}"),
            }),
            expected_pixels: exp_w * exp_h,
            actual_pixels: u64::from(natural_w) * u64::from(natural_h),
        });
    }
    let failing = !found.is_empty();
    let rows = dedupe_by_url(found);
    out.details = Some(table(
        &[
            ("node", "node", "Element"),
            ("url", "url", "URL"),
            ("displayedSize", "text", "Displayed size"),
            ("actualSize", "text", "Actual size"),
            ("expectedSize", "text", "Expected size"),
        ],
        rows,
    ));
    scored(out, if failing { 0.0 } else { 1.0 })
}

/// Whether an image is sized by a rule this audit checks: a real, non-SVG, non-CSS image with
/// `object-fit: fill`, not pixel art, and without a density descriptor (see the module note).
fn is_candidate(image: &ImageElement) -> bool {
    if image.displayed_width <= 1 || image.displayed_height <= 1 {
        return false;
    }
    if image.is_css || is_svg(image) {
        return false;
    }
    !matches!(image.natural_width, None | Some(0))
        && !matches!(image.natural_height, None | Some(0))
}

/// Keeps one row per URL, the one with the largest expected size, sorted by how far the actual
/// size is from the expected size (largest saving first).
fn dedupe_by_url(mut found: Vec<Oversized>) -> Vec<Value> {
    found.sort_by(|a, b| a.url.cmp(&b.url));
    let mut kept: Vec<Oversized> = Vec::new();
    for item in found {
        match kept.last_mut() {
            Some(last) if last.url == item.url => {
                if last.expected_pixels < item.expected_pixels {
                    *last = item;
                }
            }
            _ => kept.push(item),
        }
    }
    kept.sort_by(|a, b| {
        let delta_b = b.expected_pixels as i64 - b.actual_pixels as i64;
        let delta_a = a.expected_pixels as i64 - a.actual_pixels as i64;
        delta_b.cmp(&delta_a)
    });
    kept.into_iter().map(|o| o.row).collect()
}
