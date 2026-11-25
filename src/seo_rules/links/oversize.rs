//! Oversized image delivery: an image whose natural pixels are far more than its displayed box
//! needs at two device pixels per CSS pixel. The natural size comes from the image's own bytes
//! (`probes.linkscan.images`); the displayed box comes from webfold's layout at 1280x800 and
//! 390x844 (`probes.layout[i].images`), the larger of the two. Layout is modelled, not measured.

use super::facts;
use super::{flag, Parsed};
use crate::seo_audit::{Finding, SiteInputs};
use std::collections::HashSet;

/// Device pixels per CSS pixel the image is judged at.
const DENSITY: f64 = 2.0;
/// Natural pixels at least this many times what the display needs.
const OVERSIZE_RATIO: f64 = 2.5;
/// Bytes that the oversize would waste; smaller files are not worth a finding.
const MIN_WASTE_BYTES: f64 = 10_000.0;

pub(super) fn page_checks(inputs: &SiteInputs, p: &Parsed, out: &mut Vec<Finding>) {
    let url = p.page.url.as_str();
    let Some(layout) = facts::layout(inputs, p.page) else {
        return;
    };
    aspect_checks(inputs, layout, url, out);
    let mut seen: HashSet<&str> = HashSet::new();
    let mut hits: Vec<String> = Vec::new();
    for img in &layout.images {
        let Some(src) = img.src.as_deref() else {
            continue;
        };
        if !seen.insert(src) {
            continue;
        }
        let Some(fact) = inputs.probes.linkscan.images.iter().find(|f| f.url == src) else {
            continue;
        };
        let (Some(nw), Some(nh)) = (fact.natural_width, fact.natural_height) else {
            continue;
        };
        let boxes = [img.desktop, img.mobile];
        let w = boxes.iter().flatten().map(|r| r.w).max().unwrap_or(0);
        let h = boxes.iter().flatten().map(|r| r.h).max().unwrap_or(0);
        if w <= 0 || h <= 0 || nw == 0 || nh == 0 {
            continue;
        }
        let needed = (DENSITY * w as f64) * (DENSITY * h as f64);
        let natural = f64::from(nw) * f64::from(nh);
        let ratio = natural / needed;
        let waste = fact.bytes as f64 * (1.0 - 1.0 / ratio);
        if ratio >= OVERSIZE_RATIO && waste >= MIN_WASTE_BYTES {
            hits.push(format!(
                "{src} is {nw}x{nh} but shown at {w}x{h} (about {:.0} KB could be saved at 2x)",
                waste / 1000.0
            ));
        }
    }
    if !hits.is_empty() {
        let message = format!(
            "{} oversized image(s) in the modelled layout: {}",
            hits.len(),
            super::examples(&hits)
        );
        out.push(flag(
            "images",
            "IMG_OVERSIZED_DELIVERY",
            message,
            Some(url),
            false,
        ));
    }
}

/// Displayed aspect ratio against the image's natural one, as Lighthouse's image-aspect-ratio audit
/// judges it: a 2 px tolerance on the height the displayed width implies. SVG and images of 5 px
/// or less are skipped. `object-fit` is not collected, so an image that is cropped or stretched on
/// purpose is judged as displayed.
fn aspect_checks(
    inputs: &SiteInputs,
    layout: &crate::seo_probe::layoutfacts::LayoutFacts,
    url: &str,
    out: &mut Vec<Finding>,
) {
    const TOLERANCE_PX: f64 = 2.0;
    let mut hits: Vec<String> = Vec::new();
    let mut seen: HashSet<&str> = HashSet::new();
    for img in &layout.images {
        let Some(src) = img.src.as_deref() else {
            continue;
        };
        if !seen.insert(src) {
            continue;
        }
        let Some(fact) = inputs.probes.linkscan.images.iter().find(|f| f.url == src) else {
            continue;
        };
        if fact.format == Some("svg") {
            continue;
        }
        let (Some(nw), Some(nh)) = (fact.natural_width, fact.natural_height) else {
            continue;
        };
        if nw <= 5 || nh <= 5 {
            continue;
        }
        for r in [img.desktop, img.mobile].into_iter().flatten() {
            if r.w <= 0 || r.h <= 0 {
                continue;
            }
            let expected_h = r.w as f64 * f64::from(nh) / f64::from(nw);
            if (expected_h - r.h as f64).abs() > TOLERANCE_PX {
                hits.push(format!("{src} is {nw}x{nh} but shown at {}x{}", r.w, r.h));
                break;
            }
        }
    }
    if !hits.is_empty() {
        let message = format!(
            "{} image(s) lose their aspect ratio in the modelled layout: {}",
            hits.len(),
            super::examples(&hits)
        );
        out.push(flag(
            "images",
            "IMG_RENDERED_ASPECT_MISMATCH",
            message,
            Some(url),
            false,
        ));
    }
}
