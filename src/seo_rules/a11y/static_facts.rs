//! Static fallbacks for the two layout-only a11y checks: text contrast and the removed focus
//! outline. They run only when the page has no layout facts (the layout pass covers the first
//! pages), so every page gets the same two checks. They read inline `style` attributes and the
//! page's own `<style>` blocks. External stylesheets are not read here: a page judged this way
//! is judged on what its own markup declares.

use super::html::{Doc, Kid};
use super::layout_facts::{contrast, parse_colour};
use super::wcag::capped;
use crate::seo::SignalSeverity;
use crate::seo_audit::{CrawledPage, Finding};
use crate::seo_rules::finding;

/// Largest number of style blocks or rules read from one page, to bound the work.
const MAX_RULES: usize = 2000;

/// Declared value of one CSS property in a declaration block, lowercased and trimmed.
fn declared(block: &str, prop: &str) -> Option<String> {
    block.split(';').find_map(|d| {
        let (name, value) = d.split_once(':')?;
        (name.trim().eq_ignore_ascii_case(prop)).then(|| value.trim().to_ascii_lowercase())
    })
}

/// The first colour in a value (`#fff`, `rgb(...)`, or a named colour), skipping other tokens.
fn colour_in(value: &str) -> Option<[u8; 3]> {
    value
        .split_whitespace()
        .find_map(|t| parse_colour(t.trim_end_matches(',')))
}

/// Contrast of text that sets its own colour and has a background declared inline on itself or
/// an ancestor. Text whose background is not declared inline is not judged.
pub(super) fn contrast_findings(doc: &Doc, page: &CrawledPage) -> Vec<Finding> {
    let mut found = Vec::new();
    for i in doc.all() {
        let Some(style) = doc.attr(i, "style") else {
            continue;
        };
        if doc.is_hidden(i) {
            continue;
        }
        let style = style.to_ascii_lowercase();
        let Some(fg) = declared(&style, "color").as_deref().and_then(colour_in) else {
            continue;
        };
        if !has_direct_text(doc, i) {
            continue;
        }
        let Some(bg) = background_of(doc, i) else {
            continue;
        };
        let large = is_large_text(&style);
        let needed = if large { 3.0 } else { 4.5 };
        let ratio = contrast(fg, bg);
        if ratio < needed {
            found.push(finding(
                "accessibility",
                "A11Y_WCAG_CONTRAST_MINIMUM",
                SignalSeverity::Warn,
                format!(
                    "Text {} on background {} has a contrast ratio of {ratio:.2}:1, below {needed}:1 for {} text (WCAG 1.4.3, static read of the inline style). Selector: {}.",
                    hex(fg),
                    hex(bg),
                    if large { "large" } else { "normal" },
                    doc.describe(i)
                ),
                Some(&page.url),
                true,
            ));
        }
    }
    capped(found)
}

fn hex(c: [u8; 3]) -> String {
    format!("#{:02x}{:02x}{:02x}", c[0], c[1], c[2])
}

fn has_direct_text(doc: &Doc, i: usize) -> bool {
    doc.elems.get(i).is_some_and(|e| {
        e.kids
            .iter()
            .any(|k| matches!(k, Kid::Text(t) if !t.trim().is_empty()))
    })
}

/// The nearest inline background colour, from the element itself up through its ancestors.
fn background_of(doc: &Doc, i: usize) -> Option<[u8; 3]> {
    std::iter::once(i).chain(doc.ancestors(i)).find_map(|a| {
        let style = doc.attr(a, "style")?.to_ascii_lowercase();
        let value =
            declared(&style, "background-color").or_else(|| declared(&style, "background"))?;
        colour_in(&value)
    })
}

/// WCAG large text: 24px or more, or 18.66px or more when bold.
fn is_large_text(style: &str) -> bool {
    let px = declared(style, "font-size").and_then(|v| {
        v.strip_suffix("px")
            .and_then(|n| n.trim().parse::<f64>().ok())
    });
    let bold = declared(style, "font-weight").is_some_and(|w| {
        matches!(
            w.as_str(),
            "bold" | "bolder" | "600" | "700" | "800" | "900"
        )
    });
    match px {
        Some(p) => p >= 24.0 || (bold && p >= 18.66),
        None => false,
    }
}

/// One CSS rule: its selector text and declaration block.
struct Rule {
    selectors: String,
    body: String,
}

/// The rules of a stylesheet. `@media` and `@supports` blocks are read through; other at-rules
/// are skipped. Bounded by [`MAX_RULES`].
fn rules(css: &str, out: &mut Vec<Rule>) {
    let css = strip_comments(css);
    let mut rest = css.as_str();
    while let Some(open) = rest.find('{') {
        if out.len() >= MAX_RULES {
            return;
        }
        let prelude = rest[..open]
            .rsplit(|c: char| c == '}' || c == ';')
            .next()
            .unwrap_or("")
            .trim();
        let Some(close) = matching_close(rest, open) else {
            return;
        };
        let body = &rest[open + 1..close];
        let lower = prelude.to_ascii_lowercase();
        if lower.starts_with("@media") || lower.starts_with("@supports") {
            rules(body, out);
        } else if !prelude.starts_with('@') {
            out.push(Rule {
                selectors: prelude.to_string(),
                body: body.to_ascii_lowercase(),
            });
        }
        rest = &rest[close + 1..];
    }
}

fn strip_comments(css: &str) -> String {
    let mut out = String::with_capacity(css.len());
    let mut rest = css;
    while let Some(start) = rest.find("/*") {
        out.push_str(&rest[..start]);
        match rest[start + 2..].find("*/") {
            Some(end) => rest = &rest[start + 2 + end + 2..],
            None => return out,
        }
    }
    out.push_str(rest);
    out
}

/// Index of the `}` that closes the `{` at `open`.
fn matching_close(s: &str, open: usize) -> Option<usize> {
    let mut depth = 0usize;
    for (i, b) in s.bytes().enumerate().skip(open) {
        match b {
            b'{' => depth += 1,
            b'}' => {
                depth = depth.checked_sub(1)?;
                if depth == 0 {
                    return Some(i);
                }
            }
            _ => {}
        }
    }
    None
}

/// The contents of every `<style>` element of the page, in order.
fn style_blocks(html: &str) -> Vec<&str> {
    let lower = html.to_ascii_lowercase();
    let mut out = Vec::new();
    let mut from = 0;
    while let Some(p) = lower[from..].find("<style") {
        let start = from + p;
        let Some(gt) = lower[start..].find('>') else {
            break;
        };
        let body_start = start + gt + 1;
        let Some(end) = lower[body_start..].find("</style") else {
            break;
        };
        out.push(&html[body_start..body_start + end]);
        from = body_start + end;
    }
    out
}

/// Focus outlines that the page's own stylesheets remove, with no replacement focus style.
/// Mirrors the layout rule: a removal is reported unless some `:focus` rule draws a box-shadow,
/// border, background or outline.
pub(super) fn focus_outline_findings(page: &CrawledPage) -> Vec<Finding> {
    let mut all = Vec::new();
    for block in style_blocks(&page.html) {
        rules(block, &mut all);
    }
    let focus: Vec<&Rule> = all
        .iter()
        .filter(|r| r.selectors.contains(":focus"))
        .collect();
    let replaced = focus.iter().any(|r| {
        ["box-shadow", "border", "background", "outline"]
            .iter()
            .any(|p| declares_visible(&r.body, p))
            && !removes_outline(&r.body)
    });
    if replaced {
        return Vec::new();
    }
    let mut seen: Vec<String> = Vec::new();
    let mut found = Vec::new();
    for r in focus.iter().filter(|r| removes_outline(&r.body)) {
        for sel in r.selectors.split(',').map(str::trim) {
            if !sel.contains(":focus") || seen.iter().any(|s| s == sel) {
                continue;
            }
            seen.push(sel.to_string());
            found.push(finding(
                "accessibility",
                "A11Y_FOCUS_OUTLINE_REMOVED",
                SignalSeverity::Warn,
                format!("Stylesheet removes the focus outline on `{sel}` with no replacement focus style (WCAG 2.4.7). Advisory: a script may add one."),
                Some(&page.url),
                false,
            ));
        }
    }
    capped(found)
}

/// Whether a declaration block sets `prop` to a value other than none.
fn declares_visible(body: &str, prop: &str) -> bool {
    body.split(';').any(|d| {
        d.split_once(':').is_some_and(|(name, value)| {
            name.trim() == prop && !matches!(value.trim(), "none" | "0" | "0px" | "")
        })
    })
}

/// Whether a declaration block removes the outline.
fn removes_outline(body: &str) -> bool {
    body.split(';').any(|d| {
        d.split_once(':').is_some_and(|(name, value)| {
            let v = value.trim();
            match name.trim() {
                "outline" | "outline-style" => matches!(v, "none" | "0" | "0px"),
                _ => false,
            }
        })
    })
}
