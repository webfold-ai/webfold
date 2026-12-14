//! Rule `css-orientation-lock`: a media query must not lock the display orientation.

use crate::css::{collect_stylesheet, MediaFeatures, MediaQueryList};
use crate::lighthouse::axe::structure::util::{
    all_elements, attr, html_element, node, tag_of, undecided, verdict,
};
use crate::lighthouse::axe::{AxeCx, Outcome, RuleDef};

pub(super) const CSS_ORIENTATION_LOCK: RuleDef = RuleDef {
    id: "css-orientation-lock",
    impact: "serious",
    tags: &[
        "cat.structure",
        "wcag134",
        "wcag21aa",
        "EN-301-549",
        "EN-9.1.3.4",
        "RGAAv4",
        "RGAA-13.9.1",
        "experimental",
    ],
    check: check_css_orientation_lock,
};

/// What a transform does to the orientation.
enum Rotation {
    /// The rotation, in degrees.
    Degrees(f64),
    /// No rotation about the z axis.
    None,
    /// The rotation cannot be read, and the string says why.
    Unknown(String),
}

/// Rule `css-orientation-lock`.
///
/// The facts the rule reads are the media queries of the page's stylesheets and the rotation the
/// rules inside them apply. axe reads them out of the CSSOM, where every `@media` block is still
/// in place; the sheet the other rules read has had its `@media` blocks resolved for the emulated
/// orientation (`seo_probe::layoutfacts` flattens them before the cascade), so this rule reads the
/// document's own `<style>` blocks instead, through `css::collect_stylesheet`, whose rules keep
/// their `media` list.
///
/// Two facts webfold cannot read, and both are reviews:
///
/// * a rotation written with a variable or a function (`rotate(var(--angle))`);
/// * the stylesheets the document only links. `collect_stylesheet` reads the `<style>` blocks; a
///   `<link rel="stylesheet">` (or an `@import`) is fetched by the audit but its `@media` blocks
///   are not in the document the rule is given, so whether it locks the orientation is undecided.
fn check_css_orientation_lock(cx: &AxeCx<'_>) -> Outcome {
    let doc = cx.doc;
    let Some(html) = html_element(doc) else {
        return Outcome::NotApplicable;
    };
    let sheet = collect_stylesheet(doc);
    if sheet.rules.is_empty() && !has_linked_sheet(doc) {
        return undecided(vec![node(
            doc,
            html,
            "The page has no stylesheet at all (axe's CSSOM is empty), so no media query can be judged; axe asks for a review here.",
        )]);
    }
    let mut violations = Vec::new();
    let mut reviews = Vec::new();
    for rule in &sheet.rules {
        if !rule.media.iter().any(orientation_query) {
            continue;
        }
        // axe reads the transform and the rotate property of the rule and adds them up.
        let transform = ["transform", "-webkit-transform", "-ms-transform"]
            .iter()
            .find_map(|p| declared(rule, p));
        let rotate = declared(rule, "rotate");
        let mut degrees = 0.0;
        let mut unknown: Option<String> = None;
        for value in [transform, rotate].into_iter().flatten() {
            match rotation_degrees(&value) {
                Rotation::Degrees(d) => degrees += d,
                Rotation::None => {}
                Rotation::Unknown(why) => {
                    unknown.get_or_insert(why);
                }
            }
        }
        if let Some(why) = unknown {
            reviews.push(node(
                doc,
                html,
                &format!("A media query that asks about the orientation rotates the content, but the rotation cannot be read: {why}."),
            ));
        } else if locks_orientation(degrees) {
            violations.push(node(
                doc,
                html,
                &format!(
                    "A media query that asks about the orientation turns the content by {degrees:.0} degrees, which locks the page to one orientation."
                ),
            ));
        }
    }
    if !violations.is_empty() {
        return verdict(violations);
    }
    if has_linked_sheet(doc) {
        reviews.push(node(
            doc,
            html,
            "The page's stylesheet is linked, and the media queries of a linked sheet are not in the document this rule is given, so whether it locks the orientation cannot be decided.",
        ));
    }
    undecided(reviews)
}

/// Does the document link a stylesheet, or import one from inside a `<style>` block? Either way
/// the stylesheet's own `@media` blocks are a fact the rule cannot read.
fn has_linked_sheet(doc: &crate::dom::Document) -> bool {
    all_elements(doc).into_iter().any(|el| {
        let tag = tag_of(doc, el);
        (tag == "link"
            && attr(doc, el, "rel").is_some_and(|rel| {
                rel.split_whitespace()
                    .any(|t| t.eq_ignore_ascii_case("stylesheet"))
            }))
            || (tag == "style" && doc.inner_text(el).contains("@import"))
    })
}

/// The value a declaration in a rule has, if the rule declares it. The last declaration wins, as
/// in CSS.
fn declared(rule: &crate::css::Rule, property: &str) -> Option<String> {
    rule.declarations
        .iter()
        .rposition(|(p, _)| p.eq_ignore_ascii_case(property))
        .map(|i| rule.declarations[i].1.clone())
}

/// Does the media query ask about the orientation?
///
/// webfold's `MediaQueryList` keeps the structure of the query, not its text, so the port cannot
/// match `orientation:` the way axe matches the media rule's `cssText`. It asks the query
/// instead: a query that mentions the orientation answers differently for a viewport that is
/// portrait and one that is landscape, and it answers differently while the width (or the height)
/// stays the same, so no width or height condition can explain the difference. The two viewports
/// are large enough that no ordinary width or height condition separates them.
fn orientation_query(query: &MediaQueryList) -> bool {
    let square = MediaFeatures {
        width: 50_000,
        height: 50_000,
        ..MediaFeatures::default()
    };
    let flat = MediaFeatures {
        width: 50_000,
        height: 49_999,
        ..MediaFeatures::default()
    };
    let tall = MediaFeatures {
        width: 50_001,
        height: 50_000,
        ..MediaFeatures::default()
    };
    query.matches(&square) != query.matches(&flat) && query.matches(&square) != query.matches(&tall)
}

/// axe's `degreeThreshold` option: a rotation this many degrees away from a quarter turn still
/// counts as one.
const DEGREE_THRESHOLD: f64 = 2.0;

/// Does the rotation lock the orientation? A quarter turn does; a half turn — a multiple of 180
/// degrees — does not, because the content still reads the same way up. The tolerance is axe's
/// `degreeThreshold`, so a rotation a degree or two off the quarter turn still counts.
fn locks_orientation(degrees: f64) -> bool {
    let d = degrees.abs();
    if d == 0.0 {
        return false;
    }
    if (d - 180.0).rem_euclid(180.0) <= DEGREE_THRESHOLD {
        return false;
    }
    (d - 90.0).rem_euclid(90.0) <= DEGREE_THRESHOLD
}

/// The rotation a transform applies, in degrees: the last rotation function in the value, as
/// axe reads it.
fn rotation_degrees(value: &str) -> Rotation {
    let lower = value.to_ascii_lowercase();
    let mut last: Option<(String, String)> = None;
    let mut i = 0usize;
    while i < lower.len() {
        let Some(open) = lower[i..].find('(').map(|p| i + p) else {
            break;
        };
        let name_start = lower[..open]
            .rfind(|c: char| !(c.is_ascii_alphanumeric() || c == '-'))
            .map_or(0, |p| p + 1);
        let name = lower[name_start..open].to_string();
        let Some(close) = lower[open..].find(')').map(|p| open + p) else {
            return Rotation::Unknown(format!("`{value}` has an unclosed rotation function"));
        };
        let args = lower[open + 1..close].to_string();
        if matches!(
            name.as_str(),
            "rotate" | "rotatez" | "rotate3d" | "matrix" | "matrix3d"
        ) {
            last = Some((name, args));
        }
        i = close + 1;
    }
    let Some((name, args)) = last else {
        return Rotation::None;
    };
    match name.as_str() {
        "rotate" | "rotatez" => angle_degrees(&args),
        "rotate3d" => {
            let parts: Vec<&str> = args.split(',').map(str::trim).collect();
            if parts.len() < 4 {
                return Rotation::Unknown(format!("`rotate3d({args})` has no four arguments"));
            }
            match parts[2].parse::<f64>() {
                Ok(z) if z == 0.0 => Rotation::None,
                Ok(_) => angle_degrees(parts[3]),
                Err(_) => Rotation::Unknown(format!("`rotate3d({args})` has no number for z")),
            }
        }
        "matrix" => {
            let parts: Vec<&str> = args.split(',').map(str::trim).collect();
            if parts.len() < 2 {
                return Rotation::Unknown(format!("`matrix({args})` has no two arguments"));
            }
            match (parts[0].parse::<f64>(), parts[1].parse::<f64>()) {
                (Ok(a), Ok(b)) => Rotation::Degrees((b.atan2(a).to_degrees()).round()),
                _ => Rotation::Unknown(format!("`matrix({args})` has no numbers")),
            }
        }
        _ => Rotation::Unknown(format!("`{name}(...)` cannot be read")),
    }
}

/// An angle in degrees.
fn angle_degrees(argument: &str) -> Rotation {
    let text = argument.trim();
    if text.contains("var(") || text.contains("calc(") {
        return Rotation::Unknown(format!(
            "`{argument}` is written with a variable or a function"
        ));
    }
    let split = text
        .find(|c: char| c.is_ascii_alphabetic())
        .unwrap_or(text.len());
    let (number, unit) = text.split_at(split);
    let Ok(value) = number.trim().parse::<f64>() else {
        // A number without a unit is not an angle: the browser drops the declaration.
        return Rotation::None;
    };
    if !value.is_finite() {
        return Rotation::Unknown(format!("`{argument}` is not a number"));
    }
    match unit.trim() {
        // axe reads a degree angle as an integer and rounds the other units to one.
        "deg" => Rotation::Degrees(value.trunc()),
        "grad" => Rotation::Degrees((value * 0.9).round()),
        "rad" => Rotation::Degrees(value.to_degrees().round()),
        "turn" => Rotation::Degrees((value * 360.0).round()),
        // axe reads an angle in an unknown unit as no rotation at all.
        _ => Rotation::None,
    }
}
