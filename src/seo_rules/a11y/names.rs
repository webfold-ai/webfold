//! Naming, form, image and link-in-context checks. The concepts here read accessible names
//! (aria-labelledby, aria-label, labels, title, content) and compare them with the markup.

use std::collections::BTreeMap;

use super::html::Doc;
use super::rules::{
    has_destination, has_name_attr, is_presentational, norm_plain, norm_words, sample, visible,
};

// ─────────────────────────────────────────────────────────────────────────────
// Naming
// ─────────────────────────────────────────────────────────────────────────────

pub(super) fn button_name(doc: &Doc) -> Vec<String> {
    visible(doc)
        .filter(|&i| match doc.tag(i) {
            "button" => true,
            "input" => matches!(
                doc.attr(i, "type").map(str::to_ascii_lowercase).as_deref(),
                Some("button" | "submit" | "reset")
            ),
            _ => doc.role(i).as_deref() == Some("button"),
        })
        .filter(|&i| {
            if doc.tag(i) == "input" {
                let ty = doc.attr(i, "type").map(str::to_ascii_lowercase);
                // submit and reset get the browser's default label when they have no value.
                if matches!(ty.as_deref(), Some("submit" | "reset")) {
                    return false;
                }
                return doc.attr_text(i, "value").is_none() && doc.name_of(i, true).is_empty();
            }
            doc.name_of(i, true).is_empty()
        })
        .map(|i| sample(doc, i))
        .collect()
}

pub(super) fn icon_control_name(doc: &Doc) -> Vec<String> {
    visible(doc)
        .filter(|&i| doc.tag(i) == "svg" && (doc.has(i, "onclick") || doc.has(i, "tabindex")))
        .filter(|&i| {
            doc.attr_text(i, "aria-label").is_none()
                && doc.labelledby_text(i).is_empty()
                && doc.child_text(i, "title").is_empty()
        })
        .map(|i| sample(doc, i))
        .collect()
}

pub(super) fn link_empty(doc: &Doc) -> Vec<String> {
    visible(doc)
        .filter(|&i| doc.tag(i) == "a" && has_destination(doc, i))
        .filter(|&i| doc.name_of(i, true).is_empty())
        .map(|i| format!("{} (empty)", sample(doc, i)))
        .collect()
}

/// The 18 generic link phrases published on the squirrelscan rule page.
const GENERIC: &[&str] = &[
    "click here",
    "here",
    "read more",
    "learn more",
    "more",
    "link",
    "this",
    "go",
    "continue",
    "download",
    "view",
    "subscribe",
    "join",
    "submit",
    "next",
    "view details",
    "website",
    "discover",
];

/// Conventional labels that name their destination and are never generic (English list).
const CONVENTIONAL: &[&str] = &[
    "sign in",
    "sign up",
    "log in",
    "log out",
    "sign out",
    "register",
    "my account",
    "terms",
    "terms of service",
    "terms and conditions",
    "privacy",
    "privacy policy",
    "legal",
    "legal notice",
    "imprint",
    "dmca",
    "cookies",
    "cookie policy",
    "accessibility",
    "sitemap",
    "contact",
    "about",
    "help",
    "faq",
    "careers",
];

pub(super) fn link_generic(doc: &Doc) -> Vec<String> {
    let mut counts: BTreeMap<String, usize> = BTreeMap::new();
    for i in visible(doc) {
        if doc.tag(i) != "a" || !has_destination(doc, i) {
            continue;
        }
        let name = doc.name_of(i, true);
        let key = norm_words(&name);
        if GENERIC.contains(&key.as_str()) && !CONVENTIONAL.contains(&key.as_str()) {
            *counts.entry(key).or_insert(0) += 1;
        }
    }
    counts
        .into_iter()
        .map(|(phrase, n)| {
            if n > 1 {
                format!("\"{phrase}\" ({n} links)")
            } else {
                format!("\"{phrase}\"")
            }
        })
        .collect()
}

pub(super) fn is_form_control(doc: &Doc, i: usize) -> bool {
    match doc.tag(i) {
        "input" => !matches!(
            doc.attr(i, "type").map(str::to_ascii_lowercase).as_deref(),
            Some("hidden" | "submit" | "button" | "reset" | "image")
        ),
        "textarea" | "select" => true,
        _ => false,
    }
}

pub(super) fn form_label(doc: &Doc) -> Vec<String> {
    visible(doc)
        .filter(|&i| is_form_control(doc, i))
        .filter(|&i| {
            doc.label_elements(i).is_empty()
                && !has_name_attr(doc, i)
                && doc.attr_text(i, "title").is_none()
        })
        .map(|i| sample(doc, i))
        .collect()
}

pub(super) fn form_multiple_labels(doc: &Doc) -> Vec<String> {
    visible(doc)
        .filter(|&i| is_form_control(doc, i) && doc.label_elements(i).len() > 1)
        .map(|i| {
            format!(
                "{} ({} labels)",
                sample(doc, i),
                doc.label_elements(i).len()
            )
        })
        .collect()
}

pub(super) fn label_name_mismatch(doc: &Doc) -> Vec<String> {
    let mut out = Vec::new();
    for i in visible(doc) {
        let tag = doc.tag(i);
        let candidate = matches!(tag, "button" | "a" | "select")
            || matches!(doc.role(i).as_deref(), Some("button" | "link"));
        if !candidate {
            continue;
        }
        let Some(label) = doc.attr_text(i, "aria-label") else {
            continue;
        };
        let visible_text = doc.text(i);
        if !visible_text.chars().any(char::is_alphanumeric) {
            continue;
        }
        if !norm_plain(&label).contains(&norm_plain(&visible_text)) {
            out.push(format!(
                "{}: visible \"{}\" vs aria-label \"{}\"",
                sample(doc, i),
                truncate(&visible_text, 20),
                truncate(&label, 20)
            ));
        }
    }
    out
}

pub(super) fn truncate(s: &str, n: usize) -> String {
    s.chars().take(n).collect()
}

pub(super) fn command_name(doc: &Doc) -> Vec<String> {
    visible(doc)
        .filter(|&i| {
            matches!(
                doc.role(i).as_deref(),
                Some("menuitem" | "menuitemcheckbox" | "menuitemradio")
            )
        })
        .filter(|&i| doc.name_of(i, true).is_empty())
        .map(|i| sample(doc, i))
        .collect()
}

pub(super) fn dialog_name(doc: &Doc) -> Vec<String> {
    visible(doc)
        .filter(|&i| {
            let explicit = doc.role(i);
            match explicit.as_deref() {
                Some("dialog" | "alertdialog") => true,
                None => doc.tag(i) == "dialog",
                _ => false,
            }
        })
        .filter(|&i| !has_name_attr(doc, i) && doc.attr_text(i, "title").is_none())
        .map(|i| sample(doc, i))
        .collect()
}

pub(super) fn input_field_name(doc: &Doc) -> Vec<String> {
    visible(doc)
        .filter(|&i| {
            matches!(
                doc.role(i).as_deref(),
                Some("combobox" | "listbox" | "searchbox" | "slider" | "spinbutton" | "textbox")
            )
        })
        .filter(|&i| {
            !has_name_attr(doc, i)
                && doc.label_text(i).is_empty()
                && doc.attr_text(i, "title").is_none()
                && doc.attr_text(i, "placeholder").is_none()
        })
        .map(|i| sample(doc, i))
        .collect()
}

pub(super) fn meter_name(doc: &Doc) -> Vec<String> {
    named_element(doc, "meter", &["meter"])
}

pub(super) fn progress_name(doc: &Doc) -> Vec<String> {
    named_element(doc, "progress", &["progressbar"])
}

/// A widget named by aria-label, labelledby, title or a label element. Matches elements with
/// one of the explicit roles, or the native tag when it has no explicit role.
pub(super) fn named_element(doc: &Doc, native: &str, roles: &[&str]) -> Vec<String> {
    visible(doc)
        .filter(|&i| match doc.role(i) {
            Some(r) => roles.contains(&r.as_str()),
            None => doc.tag(i) == native,
        })
        .filter(|&i| {
            !has_name_attr(doc, i)
                && doc.attr_text(i, "title").is_none()
                && doc.label_text(i).is_empty()
        })
        .map(|i| sample(doc, i))
        .collect()
}

pub(super) fn toggle_name(doc: &Doc) -> Vec<String> {
    visible(doc)
        .filter(|&i| match doc.role(i) {
            Some(r) => matches!(r.as_str(), "checkbox" | "radio" | "switch"),
            None => {
                doc.tag(i) == "input"
                    && matches!(
                        doc.attr(i, "type").map(str::to_ascii_lowercase).as_deref(),
                        Some("checkbox" | "radio")
                    )
            }
        })
        .filter(|&i| {
            !has_name_attr(doc, i)
                && doc.attr_text(i, "title").is_none()
                && doc.label_text(i).is_empty()
                && doc.text(i).is_empty()
        })
        .map(|i| sample(doc, i))
        .collect()
}

pub(super) fn tooltip_name(doc: &Doc) -> Vec<String> {
    visible(doc)
        .filter(|&i| doc.role(i).as_deref() == Some("tooltip"))
        .filter(|&i| !has_name_attr(doc, i) && doc.text(i).is_empty())
        .map(|i| sample(doc, i))
        .collect()
}

pub(super) fn aria_text_focusable(doc: &Doc) -> Vec<String> {
    visible(doc)
        .filter(|&i| doc.role(i).as_deref() == Some("text"))
        .filter(|&i| doc.descendants(i).into_iter().any(|d| doc.focusable(d)))
        .map(|i| sample(doc, i))
        .collect()
}

pub(super) fn treeitem_name(doc: &Doc) -> Vec<String> {
    visible(doc)
        .filter(|&i| doc.role(i).as_deref() == Some("treeitem"))
        .filter(|&i| doc.name_of(i, false).is_empty())
        .map(|i| sample(doc, i))
        .collect()
}

pub(super) fn input_image_alt(doc: &Doc) -> Vec<String> {
    visible(doc)
        .filter(|&i| {
            doc.tag(i) == "input"
                && doc
                    .attr(i, "type")
                    .is_some_and(|t| t.eq_ignore_ascii_case("image"))
                && doc.attr_text(i, "alt").is_none()
                && !has_name_attr(doc, i)
        })
        .map(|i| sample(doc, i))
        .collect()
}

pub(super) fn select_name(doc: &Doc) -> Vec<String> {
    visible(doc)
        .filter(|&i| doc.tag(i) == "select")
        .filter(|&i| {
            !has_name_attr(doc, i)
                && doc.label_text(i).is_empty()
                && doc.attr_text(i, "title").is_none()
        })
        .map(|i| sample(doc, i))
        .collect()
}

pub(super) fn svg_img_alt(doc: &Doc) -> Vec<String> {
    visible(doc)
        .filter(|&i| doc.tag(i) == "svg" && doc.role(i).as_deref() == Some("img"))
        .filter(|&i| {
            doc.child_text(i, "title").is_empty()
                && doc.attr_text(i, "aria-label").is_none()
                && doc.labelledby_text(i).is_empty()
        })
        .map(|i| sample(doc, i))
        .collect()
}

pub(super) fn frame_title(doc: &Doc) -> Vec<String> {
    visible(doc)
        .filter(|&i| matches!(doc.tag(i), "iframe" | "frame") && !is_presentational(doc, i))
        .filter(|&i| doc.attr_text(i, "title").is_none() && !has_name_attr(doc, i))
        .map(|i| {
            let host = doc
                .attr(i, "src")
                .and_then(|s| s.split("//").nth(1).or(Some(s)))
                .and_then(|s| s.split('/').next())
                .unwrap_or("");
            if host.is_empty() {
                sample(doc, i)
            } else {
                format!("{} ({host})", doc.tag(i))
            }
        })
        .collect()
}

pub(super) fn object_alt(doc: &Doc) -> Vec<String> {
    visible(doc)
        .filter(|&i| doc.tag(i) == "object" && !is_presentational(doc, i))
        .filter(|&i| !has_name_attr(doc, i) && doc.text(i).is_empty())
        .map(|i| sample(doc, i))
        .collect()
}

pub(super) fn axe_image_alt(doc: &Doc) -> Vec<String> {
    visible(doc)
        .filter(|&i| doc.tag(i) == "img" && !doc.has(i, "alt") && !is_presentational(doc, i))
        .filter(|&i| !has_name_attr(doc, i) && doc.attr_text(i, "title").is_none())
        .map(|i| sample(doc, i))
        .collect()
}

// ─────────────────────────────────────────────────────────────────────────────
// Forms, images, links in context
// ─────────────────────────────────────────────────────────────────────────────

pub(super) fn autocomplete_token(doc: &Doc) -> Vec<String> {
    let mut out = Vec::new();
    for i in visible(doc).filter(|&i| doc.tag(i) == "input") {
        let kind = doc.attr(i, "type").map(str::to_ascii_lowercase);
        let tokens: Vec<String> = doc
            .attr(i, "autocomplete")
            .unwrap_or("")
            .split_whitespace()
            .map(str::to_ascii_lowercase)
            .collect();
        match kind.as_deref() {
            Some("email") if !tokens.iter().any(|t| t == "email") => {
                out.push(format!(
                    "{} (type=email) lacks autocomplete=\"email\"",
                    sample(doc, i)
                ));
            }
            Some("tel") if !tokens.iter().any(|t| t == "tel" || t.starts_with("tel-")) => {
                out.push(format!(
                    "{} (type=tel) lacks a tel autocomplete token",
                    sample(doc, i)
                ));
            }
            _ => {}
        }
    }
    out
}

/// Words a field's name, id, placeholder or label carries, split on non-letters.
pub(super) fn field_words(doc: &Doc, i: usize) -> Vec<String> {
    let mut text = String::new();
    for a in ["name", "id", "placeholder"] {
        text.push_str(doc.attr(i, a).unwrap_or(""));
        text.push(' ');
    }
    text.push_str(&doc.label_text(i));
    text.split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .map(str::to_ascii_lowercase)
        .collect()
}

pub(super) fn input_type(doc: &Doc) -> Vec<String> {
    const SKIP: &[&str] = &[
        "hidden", "submit", "button", "reset", "image", "checkbox", "radio", "file", "color",
        "range",
    ];
    let mut out = Vec::new();
    for i in visible(doc).filter(|&i| doc.tag(i) == "input") {
        let kind = doc
            .attr(i, "type")
            .map_or_else(|| "text".to_string(), str::to_ascii_lowercase);
        if SKIP.contains(&kind.as_str()) {
            continue;
        }
        let words = field_words(doc, i);
        let has = |list: &[&str]| words.iter().any(|w| list.contains(&w.as_str()));
        let digits = has(&[
            "postal",
            "zip",
            "postcode",
            "phone",
            "tel",
            "telephone",
            "mobile",
        ]);
        let inputmode = doc.attr(i, "inputmode").unwrap_or("").to_ascii_lowercase();
        if digits && kind == "number" {
            out.push(format!(
                "{} digit-string field uses type=number",
                sample(doc, i)
            ));
        } else if kind == "text" && inputmode.is_empty() {
            if has(&["email"]) {
                out.push(format!("{} should be type=email", sample(doc, i)));
            } else if has(&["phone", "tel", "telephone", "mobile"]) {
                out.push(format!("{} should be type=tel", sample(doc, i)));
            } else if has(&["url", "website"]) {
                out.push(format!("{} should be type=url", sample(doc, i)));
            }
        }
    }
    out
}

pub(super) fn redundant_alt(doc: &Doc) -> Vec<String> {
    const PREFIXES: &[&str] = &[
        "image of",
        "photo of",
        "photograph of",
        "picture of",
        "graphic of",
        "icon of",
        "illustration of",
        "diagram of",
        "screenshot of",
        "chart of",
        "graph of",
        "figure of",
        "infographic of",
    ];
    const BARE: &[&str] = &[
        "image",
        "photo",
        "photograph",
        "picture",
        "graphic",
        "icon",
        "illustration",
        "diagram",
        "screenshot",
        "chart",
        "graph",
        "figure",
        "infographic",
        "logo",
        "banner",
        "img",
        "thumbnail",
        "hero image",
        "cover image",
        "featured image",
        "placeholder",
        "untitled",
        "spacer",
        "divider",
    ];
    const EXT: &[&str] = &[
        "jpg", "jpeg", "png", "gif", "svg", "webp", "avif", "bmp", "tif", "tiff",
    ];
    let squash = |s: &str| -> String {
        s.chars()
            .filter(|c| !matches!(c, '-' | '_') && !c.is_whitespace())
            .collect::<String>()
            .to_ascii_lowercase()
    };
    let mut out = Vec::new();
    for i in visible(doc).filter(|&i| doc.tag(i) == "img") {
        let Some(alt) = doc.attr_text(i, "alt") else {
            continue;
        };
        let lower = alt.to_ascii_lowercase();
        let pattern = BARE.contains(&lower.as_str())
            || PREFIXES.iter().any(|p| lower.starts_with(p))
            || lower.strip_prefix('.').is_some_and(|e| EXT.contains(&e));
        let file_name = doc.attr(i, "src").and_then(|src| {
            let path = src.split(['?', '#']).next().unwrap_or("");
            let last = path.rsplit('/').next().unwrap_or("");
            let stem = last.rsplit_once('.').map_or(last, |(s, _)| s);
            (!stem.is_empty()).then(|| stem.to_string())
        });
        let by_file = file_name.is_some_and(|stem| {
            let name = squash(&stem);
            name.len() > 3
                && name == squash(&alt)
                && (!alt.contains(char::is_whitespace) || lower == stem.to_ascii_lowercase())
        });
        let by_parent = doc.parent(i).is_some_and(|p| {
            let pt = doc.text(p).to_ascii_lowercase();
            let a = lower.as_str();
            alt.len() > 10 && pt.len() > a.len() && pt.len() < 3 * a.len() && pt.contains(a)
        });
        if pattern || by_file || by_parent {
            out.push(format!("{} alt=\"{}\"", sample(doc, i), truncate(&alt, 40)));
        }
    }
    out
}

pub(super) fn identical_links(doc: &Doc) -> Vec<String> {
    let mut by_key: BTreeMap<(String, String), BTreeSetWrap> = BTreeMap::new();
    for i in visible(doc) {
        if doc.tag(i) != "a" || !has_destination(doc, i) {
            continue;
        }
        let text = norm_plain(&doc.text(i));
        if text.chars().count() < 2 {
            continue;
        }
        let context = doc
            .ancestors(i)
            .into_iter()
            .find_map(|a| {
                doc.attr_text(a, "aria-label")
                    .or_else(|| Some(doc.labelledby_text(a)).filter(|s| !s.is_empty()))
            })
            .unwrap_or_default();
        let href = normalize_href(doc.attr(i, "href").unwrap_or(""));
        by_key.entry((context, text)).or_default().0.insert(href);
    }
    by_key
        .into_iter()
        .filter(|(_, dests)| dests.0.len() > 1)
        .map(|((ctx, text), dests)| {
            let scope = if ctx.is_empty() {
                String::new()
            } else {
                format!(" in \"{}\"", truncate(&ctx, 30))
            };
            format!("\"{text}\"{scope} → {} different URLs", dests.0.len())
        })
        .collect()
}

/// Destinations compared as the squirrelscan rule does: lowercase, trailing slash stripped,
/// query string dropped.
pub(super) fn normalize_href(h: &str) -> String {
    let base = h.trim().split('?').next().unwrap_or("");
    base.trim_end_matches('/').to_ascii_lowercase()
}

/// A set of destinations, kept in a newtype so the map value has a `Default`.
#[derive(Default)]
struct BTreeSetWrap(std::collections::BTreeSet<String>);
