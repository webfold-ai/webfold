//! Rules for headings: `empty-heading`, `heading-order`, `page-has-heading-one` and
//! `p-as-heading`.

use super::util::{
    all_elements, attr_nonblank, element_children, explicit_role, has_ancestor_tag, has_attr,
    html_element, leading_int, node, parent_of, tag_of, text_of, undecided, verdict, View,
};
use crate::a11y::{effective_role, is_valid_aria_role};
use crate::dom::Document;
use crate::lighthouse::axe::{AxeCx, Outcome, RuleDef};

pub(super) const EMPTY_HEADING: RuleDef = RuleDef {
    id: "empty-heading",
    impact: "minor",
    tags: &["cat.name-role-value", "best-practice"],
    check: check_empty_heading,
};

pub(super) const HEADING_ORDER: RuleDef = RuleDef {
    id: "heading-order",
    impact: "moderate",
    tags: &["cat.semantics", "best-practice"],
    check: check_heading_order,
};

pub(super) const PAGE_HAS_HEADING_ONE: RuleDef = RuleDef {
    id: "page-has-heading-one",
    impact: "moderate",
    tags: &["cat.semantics", "best-practice"],
    check: check_page_has_heading_one,
};

pub(super) const P_AS_HEADING: RuleDef = RuleDef {
    id: "p-as-heading",
    impact: "serious",
    tags: &[
        "cat.semantics",
        "wcag2a",
        "wcag131",
        "EN-301-549",
        "EN-9.1.3.1",
        "RGAAv4",
        "RGAA-9.1.3",
        "experimental",
    ],
    check: check_p_as_heading,
};

/// True for an element whose role is heading: `role="heading"`, or an h1 to h6 with no valid role.
pub(super) fn is_heading(doc: &Document, el: usize) -> bool {
    match explicit_role(doc, el).as_deref() {
        Some("heading") => true,
        Some(r) if is_valid_aria_role(r) => false,
        _ => matches!(
            tag_of(doc, el).as_str(),
            "h1" | "h2" | "h3" | "h4" | "h5" | "h6"
        ),
    }
}

/// The heading level axe uses: `aria-level` when it is a valid number, else the h-tag's level,
/// else 2.
pub(super) fn heading_level(doc: &Document, el: usize) -> i64 {
    let tag_level = tag_of(doc, el)
        .strip_prefix('h')
        .and_then(|d| d.parse::<i64>().ok())
        .filter(|l| (1..=6).contains(l));
    let aria = attr_nonblank(doc, el, "aria-level");
    match (tag_level, aria) {
        (Some(t), None) => t,
        (t, raw) => match raw.as_deref().and_then(leading_int) {
            Some(n) if n >= 1 => n,
            _ => t.unwrap_or(2),
        },
    }
}

fn check_empty_heading(cx: &AxeCx<'_>) -> Outcome {
    let view = View::new(cx);
    let headings = view.visible_elements(|el| is_heading(cx.doc, el));
    if headings.is_empty() {
        return Outcome::NotApplicable;
    }
    let bad = headings
        .into_iter()
        .filter(|&h| !heading_has_name(&view, h))
        .map(|h| {
            node(
                cx.doc,
                h,
                "The heading has no text, aria-label, aria-labelledby or title, so it is announced as empty.",
            )
        })
        .collect();
    verdict(bad)
}

fn heading_has_name(view: &View<'_>, h: usize) -> bool {
    if !view.visible_text(h).is_empty() {
        return true;
    }
    ["aria-label", "aria-labelledby", "title"]
        .iter()
        .any(|a| attr_nonblank(view.doc, h, a).is_some())
}

fn check_heading_order(cx: &AxeCx<'_>) -> Outcome {
    let view = View::new(cx);
    let headings = view.visible_elements(|el| is_heading(cx.doc, el));
    if headings.is_empty() {
        return Outcome::NotApplicable;
    }
    let levels: Vec<(usize, i64)> = headings
        .into_iter()
        .map(|h| (h, heading_level(cx.doc, h)))
        .collect();
    let mut bad = Vec::new();
    for pair in levels.windows(2) {
        let (_, prev) = pair[0];
        let (cur_el, cur) = pair[1];
        if cur - prev > 1 {
            bad.push(node(
                cx.doc,
                cur_el,
                &format!("Heading level {cur} follows level {prev}; heading levels should increase by one at a time."),
            ));
        }
    }
    verdict(bad)
}

// ── page-has-heading-one ────────────────────────────────────────────────────────────────

/// A level-one heading: an `h1` with neither a role nor an `aria-level`, a heading tag with no
/// role and `aria-level="1"`, or an element with `role="heading"` and `aria-level="1"`.
fn is_level_one_heading(doc: &Document, el: usize) -> bool {
    let tag = tag_of(doc, el);
    let has_role = has_attr(doc, el, "role");
    let level = attr_nonblank(doc, el, "aria-level").map(|v| v.trim().to_string());
    if has_role {
        return explicit_role(doc, el).as_deref() == Some("heading")
            && level.as_deref() == Some("1");
    }
    if !matches!(tag.as_str(), "h1" | "h2" | "h3" | "h4" | "h5" | "h6") {
        return false;
    }
    match level.as_deref() {
        None => tag == "h1",
        Some("1") => true,
        _ => false,
    }
}

/// `page-has-heading-one`: the page needs a level-one heading.
///
/// **Facts read:** the heading elements of the document and their `aria-level`. They are always
/// in the document, so the rule has no undecided case of its own — except that a heading may
/// live in one of the page's frames, and webfold does not fetch the frames' documents. When the
/// page has a frame and this document has no level-one heading, the rule says so instead of
/// claiming the page has none.
fn check_page_has_heading_one(cx: &AxeCx<'_>) -> Outcome {
    let view = View::new(cx);
    let doc = cx.doc;
    let Some(html) = html_element(doc) else {
        return Outcome::NotApplicable;
    };
    if !view
        .visible_elements(|el| is_level_one_heading(doc, el))
        .is_empty()
    {
        return Outcome::Pass;
    }
    let frames: Vec<usize> = all_elements(doc)
        .into_iter()
        .filter(|&el| matches!(tag_of(doc, el).as_str(), "frame" | "iframe"))
        .collect();
    if !frames.is_empty() {
        return undecided(vec![node(
            doc,
            html,
            "This document has no level-one heading; a frame of the page may hold one, and the frames' documents could not be fetched.",
        )]);
    }
    verdict(vec![node(doc, html, "The page has no level-one heading.")])
}

// ── p-as-heading ────────────────────────────────────────────────────────────────────────

/// What the comparison of a paragraph with the paragraph after it found.
enum Styled {
    /// The paragraph is not styled like a heading.
    NotHeading,
    /// The paragraph is styled like a heading.
    Heading,
    /// The comparison cannot decide.
    Undecided(&'static str),
}

/// The font the text of an element is drawn in.
struct TextStyle {
    weight: f64,
    size: f64,
    italic: bool,
}

/// One of axe's four ways in which a paragraph may be styled like a heading: the paragraph is
/// bigger, bolder or italic where the next paragraph is not.
struct Margin {
    /// The font size the paragraph has to exceed, as a multiple of the next paragraph's.
    size: Option<f64>,
    /// The font weight the paragraph has to exceed the next paragraph's by.
    weight: Option<f64>,
    /// The paragraph has to be italic where the next one is not.
    italic: bool,
}

/// The four margins axe compares a paragraph with.
const MARGINS: &[Margin] = &[
    Margin {
        size: None,
        weight: Some(150.0),
        italic: true,
    },
    Margin {
        size: Some(1.15),
        weight: Some(150.0),
        italic: false,
    },
    Margin {
        size: Some(1.15),
        weight: None,
        italic: true,
    },
    Margin {
        size: Some(1.4),
        weight: None,
        italic: false,
    },
];

/// Is the first style the style of a heading where the second is the style of a paragraph?
fn is_header_style(a: &TextStyle, b: &TextStyle) -> bool {
    MARGINS.iter().any(|m| {
        let size_ok = m.size.is_none_or(|s| a.size / s > b.size);
        let weight_ok = m.weight.is_none_or(|w| a.weight - w > b.weight);
        let italic_ok = !m.italic || (a.italic && !b.italic);
        size_ok && weight_ok && italic_ok
    })
}

/// The element whose text is the text of `el`: axe walks down to the element that holds all of
/// the paragraph's text, because that is the element the font is read from.
fn text_container(doc: &Document, el: usize) -> usize {
    let outer = text_of(doc, el, None);
    let mut current = el;
    loop {
        let children = element_children(doc, current);
        if children.is_empty() {
            return current;
        }
        let Some(&child) = children
            .iter()
            .find(|&&c| !text_of(doc, c, None).is_empty())
        else {
            return current;
        };
        if text_of(doc, child, None) != outer {
            return current;
        }
        current = child;
    }
}

/// The font the text of the element is drawn in.
fn styles_of(view: &View<'_>, el: usize) -> TextStyle {
    let doc = view.doc;
    let container = text_container(doc, el);
    let style = view.style(container);
    TextStyle {
        weight: f64::from(style.font_weight()),
        size: style.font_size_px(),
        italic: style
            .get("font-style")
            .is_some_and(|v| v.trim().eq_ignore_ascii_case("italic")),
    }
}

/// The number of sentence ends in the text: the marks `.`, `!`, `?`, `:` and `;` that are not
/// doubled.
fn sentence_ends(text: &str) -> usize {
    let chars: Vec<char> = text.chars().collect();
    chars
        .iter()
        .copied()
        .enumerate()
        .filter(|(i, c)| ".!?:;".contains(*c) && chars.get(i + 1) != Some(c))
        .count()
}

/// The paragraphs that axe looks at: a `p` that is not a heading, that holds one sentence or
/// less, and that is followed by a paragraph of its own.
fn candidate_paragraphs(view: &View<'_>) -> Vec<usize> {
    let doc = view.doc;
    all_elements(doc)
        .into_iter()
        .filter(|&el| tag_of(doc, el) == "p" && is_candidate_paragraph(view, el))
        .collect()
}

fn is_candidate_paragraph(view: &View<'_>, el: usize) -> bool {
    let doc = view.doc;
    if effective_role(doc, el) == "heading" {
        return false;
    }
    let text = text_of(doc, el, None);
    let text = text.trim();
    if text.is_empty() || sentence_ends(text) >= 2 {
        return false;
    }
    let Some(parent) = parent_of(doc, el) else {
        return false;
    };
    let siblings = element_children(doc, parent);
    let mut after = siblings.iter().skip_while(|&&s| s != el).skip(1);
    after.any(|&s| tag_of(doc, s) == "p" && !text_of(doc, s, None).trim().is_empty())
}

/// Compare the paragraph with the paragraph after it.
fn styled_as_heading(view: &View<'_>, el: usize) -> Styled {
    let doc = view.doc;
    let Some(parent) = parent_of(doc, el) else {
        return Styled::NotHeading;
    };
    let siblings = element_children(doc, parent);
    let index = siblings.iter().position(|&s| s == el).unwrap_or(0);
    let next = siblings[index + 1..]
        .iter()
        .copied()
        .find(|&s| tag_of(doc, s) == "p");
    let prev = siblings[..index]
        .iter()
        .rev()
        .copied()
        .find(|&s| tag_of(doc, s) == "p");

    let heading_len = text_of(doc, el, None).trim().chars().count() as f64;
    let paragraph_len = next.map(|n| text_of(doc, n, None).trim().chars().count() as f64);

    // A heading that is much longer than the paragraph after it is not a heading.
    if let Some(len) = paragraph_len {
        if heading_len > len {
            return Styled::NotHeading;
        }
    }
    let Some(next) = next else {
        return Styled::NotHeading;
    };
    let current_style = styles_of(view, el);
    let next_style = styles_of(view, next);
    if !is_header_style(&current_style, &next_style) {
        return Styled::NotHeading;
    }
    // In a quotation the paragraph may be the quotation's own lead-in; axe asks for a person to
    // look at it.
    if has_ancestor_tag(doc, el, &["blockquote"]) {
        return Styled::Undecided(
            "This paragraph is styled like a heading inside a quotation; it may be the quotation's lead-in rather than a heading.",
        );
    }
    // When the paragraph before it is not styled like a heading, this one may be the tail of a
    // sentence rather than a heading.
    if let Some(prev) = prev {
        let prev_style = styles_of(view, prev);
        if !is_header_style(&current_style, &prev_style) {
            return Styled::Undecided(
                "This paragraph is styled like a heading but the paragraph before it is not; it may be the end of a sentence rather than a heading.",
            );
        }
    }
    // A heading that is not much longer than the paragraph after it may be an ordinary
    // paragraph in bold.
    if let Some(len) = paragraph_len {
        if heading_len > len * 0.5 {
            return Styled::Undecided(
                "This paragraph is styled like a heading but is not clearly shorter than the paragraph after it.",
            );
        }
    }
    Styled::Heading
}

/// `p-as-heading`: a paragraph that is styled like a heading should be a heading element.
///
/// **Facts read:** the font weight, the font size and the italic style of the paragraph and of
/// the paragraphs around it, and the text of those paragraphs. webfold computes them from the
/// cascade, as axe does from the browser; the sizes are not truncated to whole pixels here, and
/// the text container is found by walking down to the element that holds all of the text.
fn check_p_as_heading(cx: &AxeCx<'_>) -> Outcome {
    let view = View::new(cx);
    let doc = cx.doc;
    let paragraphs = candidate_paragraphs(&view);
    if paragraphs.is_empty() {
        return Outcome::NotApplicable;
    }
    let mut violations = Vec::new();
    let mut reviews = Vec::new();
    for p in paragraphs {
        match styled_as_heading(&view, p) {
            Styled::NotHeading => {}
            Styled::Heading => violations.push(node(
                doc,
                p,
                "This paragraph is styled like a heading; use a heading element instead.",
            )),
            Styled::Undecided(why) => reviews.push(node(doc, p, why)),
        }
    }
    if !violations.is_empty() {
        verdict(violations)
    } else {
        undecided(reviews)
    }
}
