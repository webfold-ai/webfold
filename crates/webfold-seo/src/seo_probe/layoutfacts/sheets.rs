//! Stylesheets: linked sheets in document order, fetched through the backend with a cache shared across
//! the pages of one run, one level of `@import`, inline `<style>` blocks, the combined CSS text, and the
//! per-sheet facts.

use super::css_scan::{block_end, import_url, items, keyword, strip_comments};
use super::tree::ancestor_tagged;
use super::{ProbeCx, SheetFact};
use crate::css::media::MediaQueryList;
use crate::css::MediaFeatures;
use crate::dom::{ChildRef, Document};
use crate::fetch::FetchOptions;
use crate::layout::resolve_url;
use std::collections::HashMap;

/// `<link rel=stylesheet>` elements read per page, and inline blocks given a `SheetFact`.
pub(super) const MAX_LINKS: usize = 20;
/// Largest stylesheet body that is parsed.
pub(super) const MAX_SHEET_BYTES: usize = 1_048_576;
/// `@import` rules followed per sheet.
const MAX_IMPORTS: usize = 20;
/// Sheet text kept per sheet in the facts.
const MAX_CONTENT_BYTES: usize = 512 * 1024;
/// Sheet text kept per page in the facts.
pub(super) const PAGE_CONTENT_BYTES: usize = 4 * 1024 * 1024;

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

/// One `<link rel=stylesheet>`.
struct LinkRef {
    /// Absolute URL of the href.
    href: String,
    /// The media query the sheet is wrapped in: `None` for `all` or no media.
    media: Option<String>,
    /// The `media` attribute as written, trimmed; `None` when absent or empty.
    attr_media: Option<String>,
    in_head: bool,
}

/// What the linked sheets contributed to a page.
pub(super) struct Linked {
    /// One entry per link, in document order (`content`, `inline` and `unused_bytes` filled by the caller
    /// or left unset as noted in `SheetFact`).
    pub sheets: Vec<SheetFact>,
    /// The sheets' comment-stripped text in cascade order: each link's `@import`s, then the link's
    /// own text (inside `@media <attr>` when the link has a media attribute). Relative `url()` values are
    /// absolute. Not media-flattened.
    pub text: String,
    /// Deepest `@import` nesting seen (see `CssFacts::import_chain_depth`).
    pub import_depth: usize,
    /// `(start, end)` byte range in `text` of each entry of `sheets`, in the same order.
    pub spans: Vec<(usize, usize)>,
}

/// Fetch the page's linked sheets and assemble their text. `budget` is the page's remaining
/// content budget (see `PAGE_CONTENT_BYTES`).
pub(super) fn assemble(
    cx: &ProbeCx<'_>,
    cache: &mut SheetCache,
    doc: &Document,
    order: &[usize],
    parents: &[Option<usize>],
    page_url: &str,
    budget: &mut usize,
) -> Linked {
    let mut out = Linked {
        sheets: Vec::new(),
        text: String::new(),
        import_depth: 0,
        spans: Vec::new(),
    };
    for link in stylesheet_links(doc, order, parents, page_url) {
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
        let start = out.text.len();
        for url in imports.iter().take(MAX_IMPORTS) {
            let imported = cache.get(cx, url);
            if let Some(body) = &imported.body {
                if items(body)
                    .iter()
                    .any(|it| it.body.is_none() && keyword(it.prelude) == "@import")
                {
                    out.import_depth = out.import_depth.max(2);
                }
                out.text.push_str(&absolutize_urls(body, url));
                out.text.push('\n');
            }
        }
        if let Some(body) = &fetched.body {
            let body = absolutize_urls(body, &link.href);
            match &link.media {
                Some(media) => out
                    .text
                    .push_str(&format!("@media {media} {{\n{body}\n}}\n")),
                None => {
                    out.text.push_str(&body);
                    out.text.push('\n');
                }
            }
        }
        out.spans.push((start, out.text.len()));
        let content = fetched
            .body
            .as_deref()
            .and_then(|b| keep_content(b, budget));
        out.sheets.push(SheetFact {
            url: link.href,
            status: fetched.status,
            bytes: fetched.bytes,
            imports,
            note: fetched.note,
            content,
            inline: false,
            media: link.attr_media,
            in_head: link.in_head,
            unused_bytes: None,
            render_blocking: false,
        });
    }
    out
}

/// Stylesheet links in document order: `rel` lists `stylesheet` and not `alternate`, with an `href`.
/// At most `MAX_LINKS`.
fn stylesheet_links(
    doc: &Document,
    order: &[usize],
    parents: &[Option<usize>],
    page_url: &str,
) -> Vec<LinkRef> {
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
        let attr_media = non_empty_attr(el, "media");
        out.push(LinkRef {
            href: resolve_url(page_url, href),
            media: attr_media
                .clone()
                .filter(|m| !m.eq_ignore_ascii_case("all")),
            attr_media,
            in_head: ancestor_tagged(doc, parents, idx, "head").is_some(),
        });
        if out.len() >= MAX_LINKS {
            break;
        }
    }
    out
}

/// A `<style>` block: its comment-stripped text as written (relative `url()` not yet absolute).
pub(super) struct InlineBlock {
    pub text: String,
    pub media: Option<String>,
    pub in_head: bool,
}

/// The `<style>` blocks of the document, in document order.
pub(super) fn style_blocks(
    doc: &Document,
    order: &[usize],
    parents: &[Option<usize>],
) -> Vec<InlineBlock> {
    order
        .iter()
        .filter_map(|&idx| {
            let el = doc.elements.get(idx)?;
            el.tag_name
                .eq_ignore_ascii_case("style")
                .then(|| InlineBlock {
                    text: strip_comments(&doc.inner_text(idx)),
                    media: non_empty_attr(el, "media"),
                    in_head: ancestor_tagged(doc, parents, idx, "head").is_some(),
                })
        })
        .collect()
}

/// The `SheetFact`s of the inline blocks (the first `MAX_LINKS`). `unused` is aligned with `blocks`.
pub(super) fn inline_facts(
    blocks: &[InlineBlock],
    unused: &[usize],
    budget: &mut usize,
    mobile: &MediaFeatures,
) -> Vec<SheetFact> {
    blocks
        .iter()
        .take(MAX_LINKS)
        .enumerate()
        .map(|(i, b)| SheetFact {
            url: String::new(),
            status: 0,
            bytes: b.text.len(),
            imports: Vec::new(),
            note: None,
            content: keep_content(&b.text, budget),
            inline: true,
            media: b.media.clone(),
            in_head: b.in_head,
            unused_bytes: unused.get(i).map(|&n| n as u64),
            render_blocking: blocks_render(b.in_head, b.media.as_deref(), mobile),
        })
        .collect()
}

/// True when a sheet in the head blocks rendering: its media query is absent or matches the mobile
/// viewport.
pub(super) fn blocks_render(in_head: bool, media: Option<&str>, mobile: &MediaFeatures) -> bool {
    in_head
        && match media {
            None => true,
            Some(m) => MediaQueryList::parse(m).matches(mobile),
        }
}

/// The start of `text` that the budget still has, at most `MAX_CONTENT_BYTES` and cut at a character
/// boundary; charges the budget. `None` when the budget is spent.
fn keep_content(text: &str, budget: &mut usize) -> Option<String> {
    let room = MAX_CONTENT_BYTES.min(*budget);
    if room == 0 {
        return None;
    }
    let mut end = text.len().min(room);
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    *budget -= end;
    Some(text[..end].to_string())
}

/// `css` with every relative `url(...)` made absolute against `base`, quoted. `url(#id)` references and
/// empty values are left as written, and `@font-face` blocks are copied verbatim so their `src` stays as
/// the author wrote it.
pub(super) fn absolutize_urls(css: &str, base: &str) -> String {
    let lower = css.to_ascii_lowercase();
    let mut out = String::with_capacity(css.len());
    let mut at = 0usize;
    loop {
        let url_at = lower[at..].find("url(").map(|r| at + r);
        let face_at = lower[at..].find("@font-face").map(|r| at + r);
        match (url_at, face_at) {
            (Some(start), face) if face.is_none_or(|x| start < x) => {
                let inner_start = start + 4;
                let Some(close) = css[inner_start..].find(')') else {
                    break;
                };
                let inner_end = inner_start + close;
                out.push_str(&css[at..start]);
                let raw = css[inner_start..inner_end]
                    .trim()
                    .trim_matches(|c| c == '"' || c == '\'')
                    .trim();
                if raw.is_empty() || raw.starts_with('#') {
                    out.push_str(&css[start..=inner_end]);
                } else {
                    let abs = resolve_url(base, raw);
                    out.push_str("url(\"");
                    out.push_str(&abs.replace('\\', "\\\\").replace('"', "\\\""));
                    out.push_str("\")");
                }
                at = inner_end + 1;
            }
            (_, Some(face)) => {
                let Some(open) = css[face..].find('{') else {
                    break;
                };
                let Some(end) = block_end(css.as_bytes(), face + open) else {
                    break;
                };
                out.push_str(&css[at..end]);
                at = end;
            }
            _ => break,
        }
    }
    out.push_str(&css[at..]);
    out
}

/// A trimmed, non-empty attribute value.
fn non_empty_attr(el: &crate::dom::Element, name: &str) -> Option<String> {
    el.attr(name)
        .map(str::trim)
        .filter(|m| !m.is_empty())
        .map(str::to_string)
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
