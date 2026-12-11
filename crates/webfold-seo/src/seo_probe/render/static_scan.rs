//! Facts read from the rendered DOM and from the text of the scripts that ran. None of these run page code.
//! Each one says what it looked at in its doc comment, because a text match is weaker than a run.

use super::facts::{ListenerFact, ScriptRequestFact};
use crate::dom::Document;
use std::collections::HashSet;

/// Event attributes the render reports as listeners.
const LISTENER_ATTRS: [(&str, &str); 6] = [
    ("onpaste", "paste"),
    ("oncopy", "copy"),
    ("ontouchstart", "touchstart"),
    ("ontouchmove", "touchmove"),
    ("onwheel", "wheel"),
    ("onclick", "click"),
];

/// The `on*` attributes of `<body>` and `<html>`, which the browser installs as window listeners.
const WINDOW_ATTRS: [&str; 3] = ["onunload", "onbeforeunload", "onpagehide"];

/// Listeners the markup declares: the `on*` attributes of the rendered DOM, in document order.
/// `passive` is false for an attribute handler. `cancels_default` is a text match on the handler's source.
pub(super) fn attribute_listeners(doc: &Document) -> Vec<ListenerFact> {
    let mut out = Vec::new();
    let mut per_tag: std::collections::HashMap<String, usize> = std::collections::HashMap::new();
    for idx in super::reachable_elements(doc, None) {
        let el = &doc.elements[idx];
        let tag = el.tag_name.to_ascii_lowercase();
        let slot = per_tag.entry(tag).or_insert(0);
        let ordinal = *slot;
        *slot += 1;
        for (attr, event) in LISTENER_ATTRS {
            let Some(text) = el.attr(attr) else { continue };
            let id = el
                .attr("id")
                .filter(|v| !v.is_empty())
                .map(|v| format!("#{v}"))
                .unwrap_or_default();
            out.push(ListenerFact {
                selector: format!("{}{id}", el.tag_name.to_ascii_lowercase()),
                event: event.to_string(),
                passive: Some(false),
                cancels_default: Some(
                    text.contains("return false") || text.contains("preventDefault"),
                ),
                tag_ordinal: Some(ordinal),
            });
        }
    }
    out
}

/// The window-level listeners that `<body>` or `<html>` attributes install, as
/// `(unload, beforeunload, pagehide)`. Only attribute handlers are seen; `addEventListener` calls are not.
pub(super) fn window_attribute_flags(doc: &Document) -> (bool, bool, bool) {
    let mut flags = [false; 3];
    for idx in super::reachable_elements(doc, None) {
        let el = &doc.elements[idx];
        if !(el.tag_name.eq_ignore_ascii_case("body") || el.tag_name.eq_ignore_ascii_case("html")) {
            continue;
        }
        for (i, attr) in WINDOW_ATTRS.iter().enumerate() {
            if el.attr(attr).is_some_and(|v| !v.trim().is_empty()) {
                flags[i] = true;
            }
        }
    }
    (flags[0], flags[1], flags[2])
}

/// Deprecated or discouraged APIs named in the text of the scripts that ran. Each name is reported once, in the
/// order first seen. This is a text match: a name in a comment or string counts.
pub(super) fn deprecated_apis(texts: &[&str]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let add = |name: &str, out: &mut Vec<String>| {
        if !out.iter().any(|n| n == name) {
            out.push(name.to_string());
        }
    };
    for text in texts {
        if text.contains("document.write(") || text.contains("document.writeln(") {
            add("document.write", &mut out);
        }
        if assigns_document_domain(text) {
            add("document.domain setter", &mut out);
        }
        if text.contains("webkitStorageInfo") {
            add("window.webkitStorageInfo", &mut out);
        }
        if text.contains("addEventListener('unload'")
            || text.contains("addEventListener(\"unload\"")
        {
            add("unload listener", &mut out);
        }
        if has_sync_xhr_open(text) {
            add("synchronous XMLHttpRequest", &mut out);
        }
    }
    out
}

/// True when some `document.domain` is followed by a plain assignment.
fn assigns_document_domain(text: &str) -> bool {
    text.match_indices("document.domain").any(|(at, pat)| {
        let rest = text[at + pat.len()..].trim_start();
        rest.starts_with('=') && !rest.starts_with("==")
    })
}

/// True when some `.open(` call has three or more arguments and its third is the literal `false`.
fn has_sync_xhr_open(text: &str) -> bool {
    text.match_indices(".open(").any(|(at, pat)| {
        let args = &text[at + pat.len()..];
        let Some(close) = args.find(')') else {
            return false;
        };
        let parts: Vec<&str> = args[..close].split(',').map(str::trim).collect();
        parts.len() >= 3 && parts[2] == "false"
    })
}

/// Script and image elements the scripts inserted: a `script[src]` or `img[src]` of the rendered DOM whose URL
/// the static HTML did not have. Requests the scripts made without inserting an element are not seen.
pub(super) fn dynamic_requests(
    rendered: &Document,
    static_scripts: &HashSet<String>,
    static_images: &HashSet<String>,
    base: &str,
) -> Vec<ScriptRequestFact> {
    let mut out = Vec::new();
    let mut seen: HashSet<String> = HashSet::new();
    for idx in super::reachable_elements(rendered, None) {
        let el = &rendered.elements[idx];
        let (kind, known) = if el.tag_name.eq_ignore_ascii_case("script") {
            ("dynamic-script", static_scripts)
        } else if el.tag_name.eq_ignore_ascii_case("img") {
            ("dynamic-image", static_images)
        } else {
            continue;
        };
        let Some(src) = el.attr("src").map(str::trim).filter(|s| !s.is_empty()) else {
            continue;
        };
        let url = crate::crawl_plan::resolve(base, src).unwrap_or_else(|| src.to_string());
        if known.contains(&url) || !seen.insert(url.clone()) {
            continue;
        }
        out.push(ScriptRequestFact {
            url,
            kind,
            status: None,
            blocked: None,
        });
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn deprecated_names_come_from_script_text() {
        let found = deprecated_apis(&[
            "document.write('<p>x</p>'); document.write('y');",
            "document.domain = 'site.test';",
            "var x = new XMLHttpRequest(); x.open('GET', '/api', false);",
        ]);
        assert_eq!(
            found,
            vec![
                "document.write".to_string(),
                "document.domain setter".to_string(),
                "synchronous XMLHttpRequest".to_string(),
            ]
        );
    }

    #[test]
    fn asynchronous_open_is_not_reported() {
        assert!(
            deprecated_apis(&["x.open('GET', '/api', true);", "document.domain == 'a';"])
                .is_empty()
        );
    }
}
