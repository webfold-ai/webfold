//! Rules on document-level meta tags: `meta-refresh` and `meta-viewport`.

use super::util::{all_elements, attr, leading_float, node, tag_of, verdict};
use crate::lighthouse::axe::{AxeCx, Outcome, RuleDef};

pub(super) const META_REFRESH: RuleDef = RuleDef {
    id: "meta-refresh",
    impact: "critical",
    tags: &[
        "cat.time-and-media",
        "wcag2a",
        "wcag221",
        "TTv5",
        "TT8.a",
        "EN-301-549",
        "EN-9.2.2.1",
        "RGAAv4",
        "RGAA-13.1.2",
    ],
    check: check_meta_refresh,
};

pub(super) const META_VIEWPORT: RuleDef = RuleDef {
    id: "meta-viewport",
    impact: "critical",
    tags: &[
        "cat.sensory-and-visual-cues",
        "wcag2aa",
        "wcag144",
        "EN-301-549",
        "EN-9.1.4.4",
        "ACT",
        "RGAAv4",
        "RGAA-10.4.2",
    ],
    check: check_meta_viewport,
};

/// Longest delay axe allows before a refresh counts as a timed refresh, in seconds (20 hours).
const MAX_REFRESH_DELAY: f64 = 72000.0;

fn check_meta_refresh(cx: &AxeCx<'_>) -> Outcome {
    let doc = cx.doc;
    let metas: Vec<usize> = all_elements(doc)
        .into_iter()
        .filter(|&el| {
            tag_of(doc, el) == "meta"
                && attr(doc, el, "http-equiv")
                    .is_some_and(|v| v.trim().eq_ignore_ascii_case("refresh"))
                && attr(doc, el, "content").is_some()
        })
        .collect();
    if metas.is_empty() {
        return Outcome::NotApplicable;
    }
    let mut bad = Vec::new();
    for meta in metas {
        let content = attr(doc, meta, "content").unwrap_or_default();
        let first = content
            .trim()
            .split(|c: char| c == ';' || c == ',' || c.is_whitespace())
            .next()
            .unwrap_or("");
        // axe reads a delay only when the first token is digits and dots.
        if first.is_empty() || !first.chars().all(|c| c.is_ascii_digit() || c == '.') {
            continue;
        }
        let delay = leading_float(first);
        // A NaN delay is not in range, so axe reports it.
        let in_range = delay.is_nan() || (delay > 0.0 && delay <= MAX_REFRESH_DELAY);
        if in_range {
            bad.push(node(
                doc,
                meta,
                "The meta refresh reloads or redirects the page on a timer that users cannot control.",
            ));
        }
    }
    verdict(bad)
}

fn check_meta_viewport(cx: &AxeCx<'_>) -> Outcome {
    let doc = cx.doc;
    let metas: Vec<usize> = all_elements(doc)
        .into_iter()
        .filter(|&el| {
            tag_of(doc, el) == "meta" && attr(doc, el, "name").as_deref() == Some("viewport")
        })
        .collect();
    if metas.is_empty() {
        return Outcome::NotApplicable;
    }
    let mut bad = Vec::new();
    for meta in metas {
        let content = attr(doc, meta, "content").unwrap_or_default();
        if let Some(why) = viewport_problem(&content) {
            bad.push(node(doc, meta, why));
        }
    }
    verdict(bad)
}

/// Why the viewport content blocks zooming, if it does (axe's `meta-viewport-scale` with a minimum
/// maximum-scale of 2).
fn viewport_problem(content: &str) -> Option<&'static str> {
    if content.is_empty() {
        return None;
    }
    let mut user_scalable: Option<String> = None;
    let mut maximum_scale: Option<String> = None;
    for item in content.split([';', ',']) {
        let item = item.trim();
        if item.is_empty() {
            continue;
        }
        let mut parts = item.split('=');
        let (Some(key), Some(value)) = (parts.next(), parts.next()) else {
            continue;
        };
        let key = key.trim().to_ascii_lowercase();
        let mut value = value.trim().to_ascii_lowercase();
        if key.is_empty() || value.is_empty() {
            continue;
        }
        if key == "maximum-scale" && value == "yes" {
            value = "1".to_string();
        }
        if key == "maximum-scale" && leading_float(&value) < 0.0 {
            continue;
        }
        match key.as_str() {
            "user-scalable" => user_scalable = Some(value),
            "maximum-scale" => maximum_scale = Some(value),
            _ => {}
        }
    }
    if user_scalable.as_deref() == Some("no") {
        return Some(
            "The viewport meta sets user-scalable=no, which blocks zooming on mobile devices.",
        );
    }
    if let Some(v) = user_scalable.as_deref() {
        let f = leading_float(v);
        if f.is_finite() && f > -1.0 && f < 1.0 {
            return Some("The viewport meta sets user-scalable below 1, which blocks zooming on mobile devices.");
        }
    }
    if let Some(v) = maximum_scale.as_deref() {
        if leading_float(v) < 2.0 {
            return Some("The viewport meta sets a maximum-scale below 2, which limits zooming on mobile devices.");
        }
    }
    None
}
