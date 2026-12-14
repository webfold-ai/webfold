//! The render-blocking set and the preload hints of one page, read from its HTML with webfold's DOM.

use crate::dom::Element;
use crate::headless::build_dom_tree;
use crate::seo_probe::layoutfacts::MOBILE_VIEWPORT;

/// Viewport features that `media` queries are evaluated against.
const VIEWPORT_W: f64 = MOBILE_VIEWPORT.0 as f64;
const VIEWPORT_H: f64 = MOBILE_VIEWPORT.1 as f64;
/// One `em` in CSS px, for `media` features written in `em`.
const EM_PX: f64 = 16.0;

/// What kind of render-blocking resource.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Kind {
    Stylesheet,
    Script,
}

/// One render-blocking resource of a page.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Blocking {
    pub kind: Kind,
    /// Absolute URL, resolved against the page URL, fragment removed.
    pub url: String,
}

/// What the page's HTML says about loading order.
#[derive(Debug, Default)]
pub(super) struct HeadScan {
    /// Stylesheets and synchronous scripts in `<head>`, in document order.
    pub blocking: Vec<Blocking>,
    /// Absolute URLs of every `<link rel="preload">` in the document.
    pub preloads: Vec<String>,
}

/// Read the render-blocking set and the preload hints of `html`, which was served at `page_url`.
pub(super) fn scan(html: &str, page_url: &str) -> HeadScan {
    let doc = build_dom_tree(html, page_url);
    let mut out = HeadScan::default();
    for idx in doc.get_elements_by_tag_name("link") {
        let Some(el) = doc.elements.get(idx) else {
            continue;
        };
        if has_token(el.attr("rel"), "preload") {
            if let Some(url) = el.attr("href").and_then(|h| resolve(page_url, h)) {
                out.preloads.push(url);
            }
        }
    }
    if let Some(&head) = doc.get_elements_by_tag_name("head").first() {
        doc.walk_children(head, &mut |_, el| {
            if el.tag_name.eq_ignore_ascii_case("link") {
                if let Some(url) = stylesheet_url(el, page_url) {
                    out.blocking.push(Blocking {
                        kind: Kind::Stylesheet,
                        url,
                    });
                }
            } else if el.tag_name.eq_ignore_ascii_case("script") {
                if let Some(url) = script_url(el, page_url) {
                    out.blocking.push(Blocking {
                        kind: Kind::Script,
                        url,
                    });
                }
            }
        });
    }
    out
}

/// The URL of a `<link rel="stylesheet">` that blocks rendering, `None` for any other link.
fn stylesheet_url(el: &Element, page_url: &str) -> Option<String> {
    let rel = el.attr("rel");
    if !has_token(rel, "stylesheet") || has_token(rel, "alternate") {
        return None;
    }
    if !media_matches(el.attr("media").unwrap_or("")) {
        return None;
    }
    resolve(page_url, el.attr("href")?)
}

/// The URL of a `<script src>` that blocks parsing, `None` for any script that does not.
fn script_url(el: &Element, page_url: &str) -> Option<String> {
    if el.attr("async").is_some() || el.attr("defer").is_some() {
        return None;
    }
    let ty = el
        .attr("type")
        .map(|t| t.trim().to_ascii_lowercase())
        .unwrap_or_default();
    let classic = matches!(
        ty.as_str(),
        "" | "text/javascript"
            | "application/javascript"
            | "application/x-javascript"
            | "text/ecmascript"
            | "application/ecmascript"
    );
    if !classic {
        return None;
    }
    let src = el.attr("src").map(str::trim).filter(|s| !s.is_empty())?;
    resolve(page_url, src)
}

fn has_token(value: Option<&str>, token: &str) -> bool {
    value.is_some_and(|v| {
        v.split_ascii_whitespace()
            .any(|t| t.eq_ignore_ascii_case(token))
    })
}

/// Resolve `href` against `base` and drop the fragment. `None` when either does not parse.
fn resolve(base: &str, href: &str) -> Option<String> {
    let base = url::Url::parse(base).ok()?;
    let mut url = base.join(href.trim()).ok()?;
    url.set_fragment(None);
    Some(url.to_string())
}

/// Whether a `media` attribute matches the mobile viewport. An empty attribute always matches.
pub(super) fn media_matches(media: &str) -> bool {
    let media = media.trim().to_ascii_lowercase();
    if media.is_empty() {
        return true;
    }
    media.split(',').any(query_matches)
}

/// One media query: an optional `not`, a media type, and parenthesised features that must all hold.
fn query_matches(query: &str) -> bool {
    let mut q = query.trim();
    let negate = match q.strip_prefix("not ") {
        Some(rest) => {
            q = rest.trim();
            true
        }
        None => false,
    };
    if let Some(rest) = q.strip_prefix("only ") {
        q = rest.trim();
    }
    let media_type = q.split('(').next().unwrap_or("").trim();
    let type_ok = !matches!(media_type, "print" | "speech");
    let features_ok = q
        .split('(')
        .skip(1)
        .all(|seg| feature_matches(seg.split(')').next().unwrap_or("")));
    (type_ok && features_ok) != negate
}

/// One `(name: value)` feature at the mobile viewport. Features this model does not evaluate hold.
fn feature_matches(feature: &str) -> bool {
    let Some((name, value)) = feature.split_once(':') else {
        return true;
    };
    let name = name.trim();
    let value = value.trim();
    match name {
        "min-width" => length_px(value).is_none_or(|px| VIEWPORT_W >= px),
        "max-width" => length_px(value).is_none_or(|px| VIEWPORT_W <= px),
        "orientation" => match value {
            "portrait" => VIEWPORT_H >= VIEWPORT_W,
            "landscape" => VIEWPORT_W > VIEWPORT_H,
            _ => true,
        },
        _ => true,
    }
}

/// A `px` or `em` length in CSS px, `None` for anything else.
fn length_px(value: &str) -> Option<f64> {
    if let Some(v) = value.strip_suffix("px") {
        return v.trim().parse().ok();
    }
    if let Some(v) = value.strip_suffix("em") {
        return v.trim().parse::<f64>().ok().map(|e| e * EM_PX);
    }
    None
}
