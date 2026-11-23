//! `feature_usage`: the web platform features the page's CSS, markup and scripts use, by slug. The
//! slugs are webfold's own, written in web-features' kebab-case; each is found by a plain text
//! needle, so a feature named only in a comment or a string also counts. That is a heuristic and
//! is reported as such.

use super::context::Ctx;

/// A feature slug and the lower-case needles that show it in the text the page holds.
const FEATURES: &[(&str, &[&str])] = &[
    ("container-queries", &["@container"]),
    ("has", &[":has("]),
    ("is", &[":is("]),
    ("where", &[":where("]),
    ("cascade-layers", &["@layer"]),
    (
        "view-transitions",
        &[
            "startviewtransition",
            "view-transition-name",
            "@view-transition",
        ],
    ),
    ("popover", &["showpopover", "popovertarget"]),
    ("dialog", &["<dialog", "showmodal("]),
    ("subgrid", &["subgrid"]),
    ("css-grid", &["display: grid", "display:grid"]),
    ("flexbox", &["display: flex", "display:flex"]),
    ("color-mix", &["color-mix("]),
    ("oklch", &["oklch("]),
    ("oklab", &["oklab("]),
    ("css-clamp", &["clamp("]),
    (
        "text-wrap-balance",
        &[
            "text-wrap: balance",
            "text-wrap:balance",
            "text-wrap: pretty",
        ],
    ),
    (
        "scroll-driven-animations",
        &["animation-timeline", "scroll-timeline", "view-timeline"],
    ),
    ("anchor-positioning", &["anchor-name", "position-anchor"]),
    ("backdrop-filter", &["backdrop-filter"]),
    ("aspect-ratio", &["aspect-ratio"]),
    ("dynamic-viewport-units", &["dvh"]),
    (
        "logical-properties",
        &[
            "margin-inline",
            "padding-inline",
            "margin-block",
            "padding-block",
        ],
    ),
    ("css-variables", &["var(--"]),
    ("prefers-reduced-motion", &["prefers-reduced-motion"]),
    ("prefers-color-scheme", &["prefers-color-scheme"]),
    ("intersection-observer", &["intersectionobserver"]),
    ("resize-observer", &["resizeobserver"]),
    ("service-worker", &["serviceworker.register"]),
    ("web-share", &["navigator.share"]),
    ("structured-clone", &["structuredclone("]),
    ("declarative-shadow-dom", &["shadowrootmode"]),
    ("import-maps", &["importmap"]),
    ("speculation-rules", &["speculationrules"]),
    ("es-modules", &["type=\"module\"", "type='module'"]),
    ("lazy-loading", &["loading=\"lazy\"", "loading='lazy'"]),
    ("fetch-priority", &["fetchpriority"]),
];

/// The web platform features the page uses, in table order, each once.
pub(super) fn feature_usage(cx: &Ctx<'_>) -> Vec<String> {
    let mut haystack = String::new();
    for sheet in cx.layout.map(|l| l.stylesheets.as_slice()).unwrap_or(&[]) {
        if let Some(text) = &sheet.content {
            haystack.push_str(text);
            haystack.push('\n');
        }
    }
    haystack.push_str(&cx.rendered_html);
    haystack.push_str(&cx.page.html);
    for script in super::scripts::script_list(cx) {
        if let Some(text) = &script.content {
            haystack.push_str(text);
            haystack.push('\n');
        }
    }
    let lower = haystack.to_ascii_lowercase();
    FEATURES
        .iter()
        .filter(|(_, needles)| needles.iter().any(|n| lower.contains(n)))
        .map(|(id, _)| (*id).to_string())
        .collect()
}
