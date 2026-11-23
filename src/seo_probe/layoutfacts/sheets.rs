//! Linked stylesheets: discovery in document order, fetching through the backend with a cache shared
//! across the pages of one run, one level of `@import`, and the combined CSS text.

use super::css_scan::{import_url, items, keyword, strip_comments};
use super::{ProbeCx, SheetFact};
use crate::dom::{ChildRef, Document};
use crate::fetch::FetchOptions;
use crate::layout::resolve_url;
use std::collections::HashMap;

/// `<link rel=stylesheet>` elements read per page.
pub(super) const MAX_LINKS: usize = 20;
/// Largest stylesheet body that is parsed.
pub(super) const MAX_SHEET_BYTES: usize = 1_048_576;
/// `@import` rules followed per sheet.
const MAX_IMPORTS: usize = 20;

/// One fetched sheet.
#[derive(Debug, Clone, Default)]
pub(super) struct Fetched {
    pub status: u16,
    /// Comment-stripped text, present only for a 2xx response within the size limit.
    pub body: Option<String>,
    pub bytes: usize,
    pub note: Option<String>,
}

/// Fetched sheets keyed by absolute URL, shared by every page of one collection run.
#[derive(Default)]
pub(super) struct SheetCache {
    map: HashMap<String, Fetched>,
}

impl SheetCache {
    pub(super) fn get(&mut self, cx: &ProbeCx<'_>, url: &str) -> Fetched {
        if let Some(hit) = self.map.get(url) {
            return hit.clone();
        }
        let fetched = fetch_one(cx, url);
        self.map.insert(url.to_string(), fetched.clone());
        fetched
    }
}

fn fetch_one(cx: &ProbeCx<'_>, url: &str) -> Fetched {
    let opts = FetchOptions {
        follow_redirects: true,
        max_redirects: 10,
        timeout_ms: 30_000,
        ..Default::default()
    };
    let resp = match cx.rt.block_on(cx.backend.fetch(url, &opts)) {
        Ok(resp) => resp,
        Err(e) => {
            return Fetched {
                status: 0,
                note: Some(format!("fetch failed: {e}")),
                ..Fetched::default()
            }
        }
    };
    let bytes = resp.body.len();
    if !(200..300).contains(&resp.status) {
        return Fetched {
            status: resp.status,
            bytes,
            note: Some(format!("HTTP {}", resp.status)),
            ..Fetched::default()
        };
    }
    if bytes > MAX_SHEET_BYTES {
        return Fetched {
            status: resp.status,
            bytes,
            note: Some("over 1 MB; not parsed".to_string()),
            ..Fetched::default()
        };
    }
    Fetched {
        status: resp.status,
        body: Some(strip_comments(&String::from_utf8_lossy(&resp.body))),
        bytes,
        note: None,
    }
}

/// One `<link rel=stylesheet>`: its absolute href and its `media` attribute, when any.
struct LinkRef {
    href: String,
    media: Option<String>,
}

/// What the linked sheets contributed to a page.
pub(super) struct Linked {
    /// One entry per link, in document order.
    pub sheets: Vec<SheetFact>,
    /// The sheets' comment-stripped text in cascade order: each link's `@import`s, then the link's
    /// own text (inside `@media <attr>` when the link has a media attribute). Not media-flattened.
    pub text: String,
    /// Deepest `@import` nesting seen (see `CssFacts::import_chain_depth`).
    pub import_depth: usize,
}

/// Fetch the page's linked sheets and assemble their text.
pub(super) fn assemble(
    cx: &ProbeCx<'_>,
    cache: &mut SheetCache,
    doc: &Document,
    order: &[usize],
    page_url: &str,
) -> Linked {
    let mut out = Linked {
        sheets: Vec::new(),
        text: String::new(),
        import_depth: 0,
    };
    for link in stylesheet_links(doc, order, page_url) {
        let fetched = cache.get(cx, &link.href);
        let mut imports = Vec::new();
        if let Some(body) = &fetched.body {
            for it in items(body) {
                if it.body.is_none() && keyword(it.prelude) == "@import" {
                    if let Some(u) = import_url(it.prelude) {
                        imports.push(resolve_url(&link.href, &u));
                    }
                }
            }
        }
        if !imports.is_empty() {
            out.import_depth = out.import_depth.max(1);
        }
        for url in imports.iter().take(MAX_IMPORTS) {
            let imported = cache.get(cx, url);
            if let Some(body) = &imported.body {
                if items(body)
                    .iter()
                    .any(|it| it.body.is_none() && keyword(it.prelude) == "@import")
                {
                    out.import_depth = out.import_depth.max(2);
                }
                out.text.push_str(body);
                out.text.push('\n');
            }
        }
        if let Some(body) = &fetched.body {
            match &link.media {
                Some(media) => out
                    .text
                    .push_str(&format!("@media {media} {{\n{body}\n}}\n")),
                None => {
                    out.text.push_str(body);
                    out.text.push('\n');
                }
            }
        }
        out.sheets.push(SheetFact {
            url: link.href,
            status: fetched.status,
            bytes: fetched.bytes,
            imports,
            note: fetched.note,
        });
    }
    out
}

/// Stylesheet links in document order: `rel` lists `stylesheet` and not `alternate`, with an `href`.
/// At most `MAX_LINKS`.
fn stylesheet_links(doc: &Document, order: &[usize], page_url: &str) -> Vec<LinkRef> {
    let mut out = Vec::new();
    for &idx in order {
        let Some(el) = doc.elements.get(idx) else {
            continue;
        };
        if !el.tag_name.eq_ignore_ascii_case("link") {
            continue;
        }
        let rel = el.attr("rel").unwrap_or("").to_ascii_lowercase();
        let tokens: Vec<&str> = rel.split_ascii_whitespace().collect();
        if !tokens.contains(&"stylesheet") || tokens.contains(&"alternate") {
            continue;
        }
        let Some(href) = el.attr("href").map(str::trim).filter(|h| !h.is_empty()) else {
            continue;
        };
        out.push(LinkRef {
            href: resolve_url(page_url, href),
            media: el
                .attr("media")
                .map(str::trim)
                .filter(|m| !m.is_empty() && !m.eq_ignore_ascii_case("all"))
                .map(str::to_string),
        });
        if out.len() >= MAX_LINKS {
            break;
        }
    }
    out
}

/// The comment-stripped text of the document's `<style>` blocks, in document order.
pub(super) fn style_text(doc: &Document, order: &[usize]) -> String {
    let mut out = String::new();
    for &idx in order {
        if doc.elements[idx].tag_name.eq_ignore_ascii_case("style") {
            out.push_str(&strip_comments(&doc.inner_text(idx)));
            out.push('\n');
        }
    }
    out
}

/// Child element indices of `idx`, in order.
pub(super) fn child_elements(doc: &Document, idx: usize) -> Vec<usize> {
    doc.elements
        .get(idx)
        .map(|el| {
            el.node
                .children
                .iter()
                .filter_map(|c| match c {
                    ChildRef::Element(e) => Some(*e),
                    ChildRef::Text(_) => None,
                })
                .collect()
        })
        .unwrap_or_default()
}
