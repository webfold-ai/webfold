//! CSS animations and transitions: the elements that animate, the properties they animate, and
//! whether every such property can run on the compositor (transform, opacity or filter).
//!
//! The cascade stores `animation` and `transition` shorthands as written, so both the longhands and the
//! shorthands are read here. An animation is named by `animation-name` (or the shorthand); a transition
//! runs when its duration is above zero.

use super::css_scan::{items, keyword, walk};
use super::elements::Views;
use super::tree::snippet;
use super::AnimationFact;
use crate::a11y::css_path;
use crate::css::computed::ComputedStyle;
use crate::css::parse_declaration_block;
use std::collections::HashMap;

/// Elements kept per page; later elements in document order are dropped.
const MAX_ANIMATIONS: usize = 1000;
const COMPOSITED: [&str; 3] = ["transform", "opacity", "filter"];
const KEYWORDS: [&str; 11] = [
    "none",
    "normal",
    "reverse",
    "alternate",
    "alternate-reverse",
    "forwards",
    "backwards",
    "both",
    "infinite",
    "running",
    "paused",
];
const TIMINGS: [&str; 7] = [
    "ease",
    "linear",
    "ease-in",
    "ease-out",
    "ease-in-out",
    "step-start",
    "step-end",
];

/// The animating elements of `order`. `raw` is the comment-stripped stylesheet text holding the
/// `@keyframes` blocks.
pub(super) fn animations(v: &Views<'_>, order: &[usize], raw: &str) -> Vec<AnimationFact> {
    let frames = keyframe_properties(raw);
    let mut out = Vec::new();
    for &idx in order {
        if out.len() >= MAX_ANIMATIONS {
            break;
        }
        let cs = v.desk.style(idx);
        let names = animation_names(&cs);
        let transitions = transition_properties(&cs);
        if names.is_empty() && transitions.is_empty() {
            continue;
        }
        let mut properties: Vec<String> = Vec::new();
        for name in &names {
            for p in frames.get(name).into_iter().flatten() {
                push_unique(&mut properties, p);
            }
        }
        for p in &transitions {
            push_unique(&mut properties, p);
        }
        let composited =
            !properties.is_empty() && properties.iter().all(|p| COMPOSITED.contains(&p.as_str()));
        out.push(AnimationFact {
            selector: css_path(v.doc, idx),
            snippet: snippet(v.doc, idx),
            animation_name: (!names.is_empty()).then(|| names.join(", ")),
            properties,
            composited,
        });
    }
    out
}

/// Names of the animations on an element: `animation-name` when set, else the `animation` shorthand.
fn animation_names(cs: &ComputedStyle) -> Vec<String> {
    match cs.get("animation-name") {
        Some(value) if value.trim() != "none" => split_top(value, |c| c == ',')
            .into_iter()
            .map(|n| n.trim().trim_matches(|c| c == '"' || c == '\'').to_string())
            .filter(|n| !n.is_empty() && n.as_str() != "none")
            .collect(),
        _ => cs.get("animation").map(shorthand_names).unwrap_or_default(),
    }
}

/// The name of each comma-separated `animation` shorthand item: its first token that is not a time,
/// a timing function, a keyword or a number.
fn shorthand_names(value: &str) -> Vec<String> {
    if value.trim() == "none" {
        return Vec::new();
    }
    split_top(value, |c| c == ',')
        .into_iter()
        .filter_map(|item| {
            split_top(item, char::is_whitespace)
                .into_iter()
                .map(str::trim)
                .find(|t| !is_non_name(t))
                .map(str::to_string)
        })
        .collect()
}

/// The properties of the transitions that run on an element (empty when none runs).
fn transition_properties(cs: &ComputedStyle) -> Vec<String> {
    if let Some(value) = cs.get("transition") {
        if value.trim() != "none" {
            return shorthand_properties(value);
        }
    }
    let durations: Vec<f64> = cs
        .get("transition-duration")
        .map(|d| {
            split_top(d, |c| c == ',')
                .into_iter()
                .filter_map(|t| parse_time_ms(t.trim()))
                .collect()
        })
        .unwrap_or_default();
    if !durations.iter().any(|d| *d > 0.0) {
        return Vec::new();
    }
    cs.get("transition-property")
        .map(|p| {
            split_top(p, |c| c == ',')
                .into_iter()
                .map(|t| t.trim().to_string())
                .filter(|t| !t.is_empty() && t.as_str() != "none")
                .collect()
        })
        .unwrap_or_default()
}

/// The properties of a `transition` shorthand: for each comma item whose first time is above zero, its
/// first token that names a property (`all` when none does).
fn shorthand_properties(value: &str) -> Vec<String> {
    let mut out = Vec::new();
    for item in split_top(value, |c| c == ',') {
        let tokens: Vec<&str> = split_top(item, char::is_whitespace)
            .into_iter()
            .map(str::trim)
            .collect();
        let duration = tokens.iter().find_map(|t| parse_time_ms(t));
        if !duration.is_some_and(|d| d > 0.0) {
            continue;
        }
        let prop = tokens
            .iter()
            .find(|t| !is_non_name(t))
            .map_or_else(|| "all".to_string(), |t| t.to_string());
        push_unique(&mut out, &prop);
    }
    out
}

/// The properties each `@keyframes` block (by name) animates.
fn keyframe_properties(raw: &str) -> HashMap<String, Vec<String>> {
    let mut out: HashMap<String, Vec<String>> = HashMap::new();
    for found in walk(raw) {
        let Some(body) = found.body else { continue };
        if keyword(found.prelude) != "@keyframes" {
            continue;
        }
        let name = found
            .prelude
            .split_whitespace()
            .nth(1)
            .unwrap_or("")
            .trim_matches(|c| c == '"' || c == '\'');
        if name.is_empty() {
            continue;
        }
        let props = out.entry(name.to_string()).or_default();
        for frame in items(body) {
            let Some(decls) = frame.body else { continue };
            for (prop, _, _) in parse_declaration_block(decls) {
                push_unique(props, &prop);
            }
        }
    }
    out
}

/// A CSS time in milliseconds (`300ms`, `0.3s`), `None` for anything else.
fn parse_time_ms(token: &str) -> Option<f64> {
    let t = token.trim().to_ascii_lowercase();
    if let Some(n) = t.strip_suffix("ms") {
        n.parse::<f64>().ok()
    } else {
        t.strip_suffix('s')
            .and_then(|n| n.parse::<f64>().ok())
            .map(|s| s * 1000.0)
    }
}

fn is_timing(token: &str) -> bool {
    let t = token.to_ascii_lowercase();
    t.starts_with("cubic-bezier(") || t.starts_with("steps(") || TIMINGS.contains(&t.as_str())
}

/// True for a token of a shorthand that is not a property or animation name.
fn is_non_name(token: &str) -> bool {
    parse_time_ms(token).is_some()
        || is_timing(token)
        || token.parse::<f64>().is_ok()
        || KEYWORDS.contains(&token.to_ascii_lowercase().as_str())
}

/// Split `value` at the separators outside parentheses; empty pieces are dropped.
fn split_top<F: Fn(char) -> bool>(value: &str, is_sep: F) -> Vec<&str> {
    let mut out = Vec::new();
    let mut depth = 0i32;
    let mut start = 0usize;
    for (i, c) in value.char_indices() {
        match c {
            '(' => depth += 1,
            ')' => depth -= 1,
            c if depth <= 0 && is_sep(c) => {
                out.push(&value[start..i]);
                start = i + c.len_utf8();
            }
            _ => {}
        }
    }
    out.push(&value[start..]);
    out.into_iter().filter(|s| !s.trim().is_empty()).collect()
}

fn push_unique(list: &mut Vec<String>, value: &str) {
    if !list.iter().any(|x| x == value) {
        list.push(value.to_string());
    }
}
