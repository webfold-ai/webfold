//! The visual audits: `layout-shifts`, `non-composited-animations`, `unsized-images`, and the two
//! screenshot audits, which webfold cannot fill yet because `Artifacts` carries no screenshot.

use serde_json::{json, Map, Value};

use crate::lighthouse::artifacts::{ImageElement, LayoutShift};
use crate::lighthouse::audits::best_practices::common::{
    base, error, node, not_applicable, scored, table,
};
use crate::lighthouse::scoring::quantize_metric_savings;
use crate::lighthouse::{AuditCx, AuditResult, ScoreDisplayMode};

use super::shared::{curve, elide_data_uri, finish_savings, missing};

/// Layout shifts listed at most, the largest first.
const MAX_LAYOUT_SHIFTS: usize = 15;
const LAYOUT_NAMES: &[&str] = &["trace_elements", "TraceElements", "layout_shifts"];

/// The cause text of a layout shift, for the causes webfold recognises.
fn cause_label(cause: &str) -> Option<&'static str> {
    match cause {
        "unsized-image" => Some("Media element lacking an explicit size"),
        "web-font" => Some("Web font loaded"),
        "injected-content" => Some("Injected iframe"),
        "late-stylesheet" => Some("Stylesheet loaded after first paint"),
        _ => None,
    }
}

/// One layout-shift row: the element that moved most, and the cause when there is one.
fn shift_row(shift: &LayoutShift) -> Value {
    let mut row = Map::new();
    row.insert("node".to_string(), node(&shift.selector, &shift.snippet));
    row.insert("score".to_string(), json!(shift.score));
    if let Some(cause) = cause_label(shift.cause) {
        let extra = match &shift.cause_url {
            Some(url) => json!({"type": "url", "value": url}),
            None => Value::Null,
        };
        row.insert(
            "subItems".to_string(),
            json!({
                "type": "subitems",
                "items": [{"cause": cause, "extra": extra}],
            }),
        );
    }
    Value::Object(row)
}

/// `layout-shifts`: the largest layout shifts with their causes. Passes when the page's CLS is at
/// most its p10 (0.1); otherwise the CLS is the saving. Not applicable with no shifts.
pub(super) fn layout_shifts(cx: &AuditCx<'_>) -> AuditResult {
    let mut out = base(
        "layout-shifts",
        ScoreDisplayMode::MetricSavings,
        "Layout shifts",
        "Elements that moved while the page loaded, with the causes found for each.",
    );
    let shifts = &cx.artifacts.trace_elements.layout_shifts;
    if let Some(reason) = missing(cx.artifacts, shifts.is_empty(), LAYOUT_NAMES) {
        return error(out, reason);
    }
    let Some(cls) = cx.metrics.cumulative_layout_shift.as_ref() else {
        return error(
            out,
            "not gathered: the cumulative layout shift was not computed",
        );
    };
    let (p10, _) = match curve(cx, "cumulative-layout-shift") {
        Ok(curve) => curve,
        Err(reason) => return error(out, reason),
    };
    out.modelled = true;
    let mut largest: Vec<&LayoutShift> = shifts.iter().collect();
    largest.sort_by(|a, b| b.score.total_cmp(&a.score));
    largest.truncate(MAX_LAYOUT_SHIFTS);
    if largest.is_empty() {
        return not_applicable(out);
    }
    let passed = cls.value <= p10;
    out.display_value = Some(if largest.len() == 1 {
        "1 layout shift found".to_string()
    } else {
        format!("{} layout shifts found", largest.len())
    });
    out.details = Some(table(
        &[
            ("node", "node", "Element"),
            ("score", "numeric", "Layout shift score"),
        ],
        largest.iter().map(|s| shift_row(s)).collect(),
    ));
    let savings = [("CLS", cls.value)];
    if passed {
        out.score_display_mode = ScoreDisplayMode::Informative;
        out.metric_savings = quantize_metric_savings(&savings);
        scored(out, 1.0)
    } else {
        finish_savings(out, false, &savings)
    }
}

/// The compositor reads these properties without repainting; an animation of any other property
/// falls back to the main thread.
const COMPOSITED_PROPERTIES: &[&str] = &["transform", "opacity", "filter"];

/// The reason an animation's properties keep it off the compositor, one line per kind.
fn failure_reasons(properties: &[String]) -> Vec<String> {
    let custom: Vec<&str> = properties
        .iter()
        .filter(|p| p.starts_with("--"))
        .map(String::as_str)
        .collect();
    let other: Vec<&str> = properties
        .iter()
        .filter(|p| !p.starts_with("--") && !COMPOSITED_PROPERTIES.contains(&p.as_str()))
        .map(String::as_str)
        .collect();
    let mut reasons = Vec::new();
    if !other.is_empty() {
        reasons.push(format!("Unsupported CSS property: {}", other.join(", ")));
    }
    if !custom.is_empty() {
        reasons.push(format!(
            "Custom CSS properties cannot be animated on the compositor: {}",
            custom.join(", ")
        ));
    }
    if reasons.is_empty() {
        reasons
            .push("The compositor could not run this animation (no reason reported)".to_string());
    }
    reasons
}

/// The Chrome major version in a user agent, when it names one that is older than 86, the first
/// version with the compositor reporting this audit needs. Webfold's own engine names no Chrome
/// version, so the check does not apply to it.
fn chrome_too_old(user_agent: &str) -> bool {
    let Some(rest) = user_agent.split("Chrome/").nth(1) else {
        return false;
    };
    let digits: String = rest.chars().take_while(char::is_ascii_digit).collect();
    digits.parse::<u32>().is_ok_and(|major| major < 86)
}

/// `non-composited-animations`: CSS animations that the compositor cannot run, with the reason for
/// each. Informative, not applicable when there are none.
pub(super) fn non_composited_animations(cx: &AuditCx<'_>) -> AuditResult {
    let mut out = base(
        "non-composited-animations",
        ScoreDisplayMode::Informative,
        "Animations the compositor cannot run",
        "CSS animations that run on the main thread can be janky and increase layout shift.",
    );
    if chrome_too_old(&cx.artifacts.host_user_agent) {
        return not_applicable(out);
    }
    let animated = &cx.artifacts.trace_elements.non_composited_animations;
    if let Some(reason) = missing(
        cx.artifacts,
        animated.is_empty(),
        &["trace_elements", "TraceElements"],
    ) {
        return error(out, reason);
    }
    let mut rows: Vec<Value> = Vec::new();
    for element in animated {
        let name = element.animation_name.clone().unwrap_or_default();
        let items: Vec<Value> = failure_reasons(&element.properties)
            .into_iter()
            .map(|reason| json!({"failureReason": reason, "animation": name}))
            .collect();
        rows.push(json!({
            "node": node(&element.selector, &element.snippet),
            "subItems": {"type": "subitems", "items": items},
        }));
    }
    if rows.is_empty() {
        return not_applicable(out);
    }
    let count = rows.len();
    out.display_value = Some(if count == 1 {
        "1 animated element found".to_string()
    } else {
        format!("{count} animated elements found")
    });
    out.details = Some(table(&[("node", "node", "Element")], rows));
    out.metric_savings = quantize_metric_savings(&[("CLS", 0.0)]);
    scored(out, 0.0)
}

/// The shape of a page's image that the sizing check reads: the HTML attributes give an explicit
/// size when they are plain pixel counts.
fn explicit_attribute(value: Option<&str>) -> bool {
    value.is_some_and(|v| {
        let v = v.trim();
        let number = v.strip_suffix("px").unwrap_or(v);
        !number.is_empty() && number.chars().all(|c| c.is_ascii_digit())
    })
}

/// Lighthouse's `isSizedImage` on what webfold gathered: both HTML attributes, or a CSS width and
/// height. The CSS aspect ratio is not gathered, so an image sized by a width and an aspect ratio
/// alone is reported (a false failure, never a false pass).
fn is_sized(image: &ImageElement) -> bool {
    let html = explicit_attribute(image.attribute_width.as_deref())
        && explicit_attribute(image.attribute_height.as_deref());
    html || image.css_sized
}

/// Whether an image is an SVG held in a non-network scheme, which does not shift the layout.
fn is_non_network_svg(src: &str) -> bool {
    let lower = src.to_ascii_lowercase();
    let scheme = lower.split(':').next().unwrap_or("");
    let non_network = matches!(scheme, "data" | "blob" | "file");
    let path = lower.split(['?', '#']).next().unwrap_or("");
    let svg = lower.starts_with("data:image/svg+xml") || path.ends_with(".svg");
    non_network && svg
}

/// `unsized-images`: images without a width and height set. Binary, scored as a metricSavings
/// audit with no saving.
pub(super) fn unsized_images(cx: &AuditCx<'_>) -> AuditResult {
    let mut out = base(
        "unsized-images",
        ScoreDisplayMode::MetricSavings,
        "Images without explicit size",
        "Images that do not set a width and height reserve no space, so the layout shifts when \
         they load.",
    );
    let images = &cx.artifacts.image_elements;
    if let Some(reason) = missing(
        cx.artifacts,
        images.is_empty(),
        &["image_elements", "ImageElements"],
    ) {
        return error(out, reason);
    }
    let mut unsized_rows: Vec<Value> = Vec::new();
    for image in images.iter().filter(|i| !i.is_css) {
        if is_non_network_svg(&image.src) || is_sized(image) {
            continue;
        }
        // An image with no box does not take part in the layout.
        if image.displayed_width == 0 && image.displayed_height == 0 {
            continue;
        }
        unsized_rows.push(json!({
            "url": elide_data_uri(&image.src),
            "node": node(&image.selector, &image.snippet),
        }));
    }
    if !images.is_empty() {
        out.warnings.push(
            "The computed position is not gathered, so fixed and absolute images are not left out."
                .to_string(),
        );
        out.warnings.push(
            "The CSS aspect ratio is not gathered, so an image sized by a width and an aspect ratio \
             alone is reported."
                .to_string(),
        );
    }
    let passed = unsized_rows.is_empty();
    out.details = Some(table(
        &[("node", "node", "Element"), ("url", "url", "URL")],
        unsized_rows,
    ));
    finish_savings(out, passed, &[("CLS", 0.0)])
}

/// The reason a screenshot audit has nothing to show: `Artifacts` carries no screenshot yet.
fn screenshot_not_gathered(id: &'static str, title: &str, description: &str) -> AuditResult {
    let mut out = base(id, ScoreDisplayMode::Informative, title, description);
    out.display_value = Some("No screenshot was gathered".to_string());
    out.warnings.push(
        "Artifacts has no screenshot field. The render collector must supply a PNG as \
         Artifacts::final_screenshot before this audit can show one."
            .to_string(),
    );
    out
}

/// `final-screenshot`: the last screenshot of the load. Not applicable until a screenshot is
/// gathered.
pub(super) fn final_screenshot(_cx: &AuditCx<'_>) -> AuditResult {
    screenshot_not_gathered(
        "final-screenshot",
        "Final screenshot",
        "The last screenshot captured of the page load.",
    )
}

/// `screenshot-thumbnails`: screenshots across the load. Not applicable until a screenshot is
/// gathered.
pub(super) fn screenshot_thumbnails(_cx: &AuditCx<'_>) -> AuditResult {
    screenshot_not_gathered(
        "screenshot-thumbnails",
        "Screenshot thumbnails",
        "Screenshots across the page load.",
    )
}
