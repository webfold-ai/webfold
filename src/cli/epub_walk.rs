//! Exploded-EPUB and zipped-EPUB walking for `webfold fetch --dump text`.
//!
//! Extracted from `src/main.rs` to keep the CLI surface inside its registered
//! file-length ceiling (`exempt.txt`, file-length src/main.rs 1600). Behaviour
//! is unchanged apart from the additions recorded in the Operately task
//! `webfold-fetch-dump-text-EXKjhEiUZUKkajepyWLcF6`.

use super::cli_document::{read_source_bytes_with_timeout, read_source_with_timeout};
use webfold::{render, to_blocks};

/// Generic EPUB walk. Two paths, both with hard requirements on the body shape
/// and a quiet fall-through on anything that doesn't fit:
///
/// 1. **The response body IS an EPUB.** Detected by the ZIP local-file-header
///    magic (`PK\x03\x04`) or by the OCF-mandated `mimetypeapplication/epub+zip`
///    entry at the start of the archive. We pass the bytes to
///    `superdocuments::epub::read` and print the spine text. This is the
///    canonical case — someone passes a URL that points at a `.epub` file and
///    gets the body text back.
///
/// 2. **The response body is HTML that *contains* an EPUB.** Detected by the
///    page's MIME type and the leading bytes. We scan for:
///      - `<link rel="alternate" type="application/epub+zip" href="…">` (the
///        standard; the EPUB is an alternate representation of the same content);
///      - `<a href="…*.epub">` (any case);
///      - `<iframe src="…/OEBPS/…">` with an `id="epubFrame"` (the
///        legislation.gov.au convention; the EPUB root is the part before
///        `/OEBPS/`, and the file URL is `<root>.epub`);
///      - `<iframe src="…*.epub">` (any case).
///
///    We then download the EPUB and run the same walk. This is the
///    "page is an EPUB viewer" case — the user typed a viewer URL but
///    the body they want lives in the EPUB spine, not in the HTML chrome.
///
/// Both paths are *post-fetcher*: the request is the normal `webfold fetch`
/// request, the only difference is what we do with the bytes after they land.
/// Any path that fails (no EPUB found, EPUB download 4xx, container parse
/// error) returns `None` and the caller falls through to the existing HTML
/// render. The worst case is the old behaviour, not a regression.
fn looks_like_epub_body(body: &[u8]) -> bool {
    // ZIP local-file-header magic. Every ZIP starts with this, including every
    // EPUB; the OCF container is a ZIP.
    if body.len() >= 4 && &body[..4] == b"PK\x03\x04" {
        return true;
    }
    // OCF §4: the first entry in the archive is `mimetype` and its
    // uncompressed contents are exactly `application/epub+zip`. Some
    // archivers reorder, so we look for the literal 38-byte signature
    // anywhere in the first KB. Cheap and unambiguous when present.
    const SIG: &[u8] = b"mimetypeapplication/epub+zip";
    body.get(..1024)
        .is_some_and(|head| head.windows(SIG.len()).any(|w| w == SIG))
}

/// Extract the value of an attribute from an HTML tag, case-insensitively, on a
/// `lower = html.to_ascii_lowercase()` view. Returns the attribute name
/// boundary + a pointer into `html` (the *original*, since attributes can
/// carry mixed-case values) at the position right after the opening quote.
fn extract_attr<'a>(lower: &str, tag_pos: usize, name: &str, html: &'a str) -> Option<&'a str> {
    let name_pos = lower[tag_pos..].find(name)? + tag_pos;
    let after = name_pos + name.len();
    let mut i = after;
    while i < lower.len() && (lower.as_bytes()[i] == b' ' || lower.as_bytes()[i] == b'\t') {
        i += 1;
    }
    if i >= lower.len() || lower.as_bytes()[i] != b'=' {
        return None;
    }
    let i = i + 1;
    if i >= lower.len() {
        return None;
    }
    let q = lower.as_bytes()[i];
    if q != b'"' && q != b'\'' {
        return None;
    }
    let start = i + 1;
    let end = lower.as_bytes()[start..]
        .iter()
        .position(|&b| b == q)
        .map(|p| start + p)?;
    Some(&html[start..end])
}

/// Find a candidate EPUB URL anywhere in an HTML body. Looks at the most
/// specific selectors first (`<link rel="alternate" type="…epub…">` and the
/// `id="epubFrame"` iframe pattern) and falls back to any `<a href="*.epub">`
/// or `<iframe src="*.epub">`. The first match wins; the caller can refine.
fn find_epub_url_in_html(html: &str, base: &str) -> Option<String> {
    let lower = html.to_ascii_lowercase();

    // 1. <link rel="alternate" type="application/epub+zip" href="…"> —
    //    the OCF-recommended way to advertise the EPUB alongside the viewer
    //    page. Matches both `application/epub+zip` and the more general
    //    `application/epub` for older generators.
    for tag in link_tag_positions(&lower, "rel=\"alternate\"") {
        if let Some(ty) = extract_attr(&lower, tag, "type", html) {
            if ty.to_ascii_lowercase().contains("epub") {
                if let Some(href) = extract_attr(&lower, tag, "href", html) {
                    return resolve_url(base, href);
                }
            }
        }
    }

    // 2. <iframe id="epubFrame" src="…"> — legislation.gov.au's EPUB
    //    viewer convention. The `src` ends in `/OEBPS/document_1/document_1.html`,
    //    so the EPUB root is `…/text/original/epub/` and the file is
    //    `<root>.epub`.
    if let Some(tag) = lower.find("<iframe") {
        if lower[tag..].contains("id=\"epubframe\"") {
            if let Some(src) = extract_attr(&lower, tag, "src", html) {
                if let Some(resolved) = resolve_url(base, src) {
                    if resolved.to_ascii_lowercase().ends_with(".epub") {
                        return Some(resolved);
                    }
                    if let Some(cut) = resolved.find("/OEBPS/") {
                        return Some(format!("{}.epub", &resolved[..cut]));
                    }
                }
            }
        }
    }

    // 3. Any <a href="*.epub"> or <iframe src="*.epub">. The first match.
    for tag in tag_positions(&lower, "a") {
        if let Some(href) = extract_attr(&lower, tag, "href", html) {
            if href.to_ascii_lowercase().ends_with(".epub") {
                return resolve_url(base, href);
            }
        }
    }
    for tag in tag_positions(&lower, "iframe") {
        if let Some(src) = extract_attr(&lower, tag, "src", html) {
            if src.to_ascii_lowercase().ends_with(".epub") {
                return resolve_url(base, src);
            }
        }
    }

    None
}

/// Return the start positions of every `<tag …>` in `lower` where `tag` is the
/// element name. Used to iterate over `<a>` / `<iframe>` for href/src
/// extraction without a full HTML parser.
fn tag_positions(lower: &str, tag: &str) -> Vec<usize> {
    let needle = format!("<{tag}");
    let mut out = Vec::new();
    let mut i = 0;
    while let Some(p) = lower[i..].find(&needle) {
        let pos = i + p;
        out.push(pos);
        // Step past the tag opener so a self-closing tag doesn't loop.
        i = pos + needle.len();
    }
    out
}

/// Like `tag_positions` but only returns positions where the tag also carries
/// `matcher` as a substring (so a `<link rel="alternate" type="…">` is found
/// without having to scan every link tag).
fn link_tag_positions(lower: &str, matcher: &str) -> Vec<usize> {
    let mut out = Vec::new();
    let mut i = 0;
    while let Some(p) = lower[i..].find("<link") {
        let pos = i + p;
        if lower[pos..].contains(matcher) {
            out.push(pos);
        }
        i = pos + 5;
    }
    out
}

fn resolve_url(base: &str, href: &str) -> Option<String> {
    let href = href.trim();
    if href.starts_with("http://") || href.starts_with("https://") {
        return Some(href.to_string());
    }
    let base = url::Url::parse(base).ok()?;
    let joined = base.join(href).ok()?;
    Some(joined.to_string())
}

/// Maximum number of exploded-EPUB sub-pages one walk fetches. Bounds the
/// work a malformed or hostile TOC can trigger; a page advertising more than
/// this falls through to the old single-page render.
const MAX_OEBPS_SUBPAGES: usize = 1024;

/// Parse the `document_N/document_N.html` tail of an exploded-EPUB content
/// path (the OCF tree legislation.gov.au serves under `…/epub/OEBPS/`).
/// Returns `N` when the segment after `/OEBPS/` (any case) is exactly
/// `document_N/document_N.html`; package files, CSS and anything else are
/// not content pages.
fn oebps_document_number(path: &str) -> Option<u64> {
    let lower = path.to_ascii_lowercase();
    let tail = lower.rsplit("/oebps/").next()?;
    if tail.len() == lower.len() {
        return None; // no "/oebps/" separator present
    }
    let rest = tail.strip_prefix("document_")?;
    let digits = rest.bytes().take_while(|b| b.is_ascii_digit()).count();
    if digits == 0 {
        return None;
    }
    let n: u64 = rest[..digits].parse().ok()?;
    let expected = format!("{n}/document_{n}.html");
    rest.starts_with(&expected).then_some(n)
}

/// Collect the exploded-EPUB content pages an HTML TOC links to, deduplicated
/// (the same `document_N.html` is referenced once per `#_Toc…` anchor) and in
/// document order. Fragment-only variants of one page collapse to that page.
fn collect_oebps_document_links(html: &str, base: &str) -> Vec<String> {
    let lower = html.to_ascii_lowercase();
    let mut pages: Vec<(u64, String)> = Vec::new();
    let mut seen = std::collections::HashSet::new();
    for tag in tag_positions(&lower, "a") {
        if let Some(href) = extract_attr(&lower, tag, "href", html) {
            let path = href.split('#').next().unwrap_or(href).trim();
            if oebps_document_number(path).is_none() {
                continue;
            }
            if let Some(abs) = resolve_url(base, path) {
                if seen.insert(abs.clone()) {
                    let n = oebps_document_number(&abs).unwrap_or(0);
                    pages.push((n, abs));
                }
            }
        }
    }
    // Stable sort: TOC order is retained within one document number.
    pages.sort_by_key(|(n, _)| *n);
    pages.into_iter().map(|(_, url)| url).collect()
}

/// Fetch and assemble exploded-EPUB sub-pages in order. The fetch closure is
/// injected so the assembly's every-page property is testable without the
/// network: a walk that drops a page drops that page's text, and the tests
/// assert on exactly that. Any sub-page failure aborts the walk so the caller
/// falls through to the old single-page render instead of emitting a partial
/// document.
fn assemble_oebps_walk<F>(links: &[String], mut fetch: F) -> Option<String>
where
    F: FnMut(&str) -> Option<String>,
{
    if links.is_empty() || links.len() > MAX_OEBPS_SUBPAGES {
        return None;
    }
    let mut parts = Vec::with_capacity(links.len());
    for link in links {
        parts.push(fetch(link)?);
    }
    Some(parts.join("\n\n"))
}

/// One-call EPUB walk. Returns the rendered body text, or `None` if the
/// body is not an EPUB and has no EPUB link to follow.
pub(super) fn try_epub_walk(url: &str, body: &[u8], timeout: &str) -> Option<String> {
    // Path 1: the body is the EPUB.
    if looks_like_epub_body(body) {
        let book = superdocuments::epub::read(body).ok()?;
        return superdocuments::epub::extract_text(&book, body).ok();
    }
    // Path 2: the body is HTML that points at an EPUB.
    let head = &body[..body.len().min(2048)];
    let head_str = std::str::from_utf8(head).ok()?;
    let lower = head_str.to_ascii_lowercase();
    let html_like = lower.contains("<html")
        || lower.contains("<!doctype html")
        || lower.contains("<body")
        || lower.contains("<div");
    if html_like {
        // Re-parse the full body (not just the head) for href/src matching.
        let full = std::str::from_utf8(body).ok()?;
        if let Some(epub_url) = find_epub_url_in_html(full, url) {
            if let Ok((epub_bytes, _)) = read_source_bytes_with_timeout(&epub_url, timeout) {
                // The guessed zip URL can answer 200 with an HTML fallback
                // page (legislation.gov.au serves the TOC shell at
                // `<root>.epub`). Only real EPUB bytes end the walk here;
                // anything else keeps looking rather than aborting it.
                if looks_like_epub_body(&epub_bytes) {
                    if let Ok(book) = superdocuments::epub::read(&epub_bytes) {
                        if let Ok(text) = superdocuments::epub::extract_text(&book, &epub_bytes) {
                            return Some(text);
                        }
                    }
                }
            }
        }
        // Path 3: the page is the TOC of an *exploded* EPUB tree — every
        // content link points at `…/OEBPS/document_N/document_N.html` and the
        // body lives in the sub-pages (legislation.gov.au `/text` and
        // `/asmade/…/text` URLs serve this shape; there is no zipped EPUB to
        // follow). Walk the sub-pages in document order, convert each with
        // the same scanner as a normal HTML dump, and concatenate. The outer
        // page's own render travels as a leading HTML comment so the TOC and
        // its `#_Toc…` anchors stay attached to the body they index.
        // Sub-page hrefs are fetched under the same trust model as the
        // initial `fetch` request (this is a CLI fetcher, not a sandboxed
        // renderer); the page count is capped and every fetch keeps the
        // caller's timeout.
        let links = collect_oebps_document_links(full, url);
        if !links.is_empty() {
            let toc = {
                let blocks = to_blocks(full, url);
                let (md, _, _) = render(&blocks, None, 1);
                md
            };
            let body = assemble_oebps_walk(&links, |link| {
                read_source_with_timeout(link, timeout)
                    .ok()
                    .map(|(html, base)| {
                        let blocks = to_blocks(&html, &base);
                        let (md, _, _) = render(&blocks, None, 1);
                        md
                    })
            })?;
            // `--` is not legal inside an HTML comment; defuse any `-->` the
            // TOC render carries so it cannot close the comment early.
            let toc = toc.replace("-->", "-- >");
            return Some(format!("<!--\n{toc}\n-->\n\n{body}"));
        }
    }
    None
}

#[cfg(test)]
mod oebps_walk_tests {
    use super::*;

    const TOC_HTML: &str = r##"<!doctype html><html><body>
        <a href="https://www.legislation.gov.au/C2004A05145/x/text/original/epub/OEBPS/document_1/document_1.html">Contents</a>
        <a href="https://www.legislation.gov.au/C2004A05145/x/text/original/epub/OEBPS/document_1/document_1.html#_Toc1">s 7</a>
        <a href="https://www.legislation.gov.au/C2004A05145/x/text/original/epub/OEBPS/document_2/document_2.html#_Toc2">s 42</a>
        <a href="/C2004A05145/x/text/original/epub/OEBPS/document_3/document_3.html#_Toc3">s 87</a>
        <a href="https://www.legislation.gov.au/help">Help</a>
        <a href="https://www.legislation.gov.au/C2004A05145/x/text/original/epub/OEBPS/content.opf">package</a>
        <a href="https://www.legislation.gov.au/C2004A05145/x/text/original/epub/OEBPS/document_2/other.html">not a content page</a>
        </body></html>"##;

    #[test]
    fn document_number_accepts_only_content_pages() {
        assert_eq!(
            oebps_document_number("https://h/x/epub/OEBPS/document_12/document_12.html"),
            Some(12)
        );
        assert_eq!(
            oebps_document_number("https://h/x/oebps/document_3/document_3.html?x=1"),
            Some(3)
        );
        assert_eq!(oebps_document_number("https://h/x/OEBPS/content.opf"), None);
        assert_eq!(
            oebps_document_number("https://h/x/OEBPS/document_2/other.html"),
            None
        );
        assert_eq!(oebps_document_number("https://h/plain/page.html"), None);
        assert_eq!(
            oebps_document_number("https://h/x/OEBPS/document_/document_.html"),
            None
        );
    }

    #[test]
    fn collects_links_deduplicated_in_document_order() {
        let links = collect_oebps_document_links(
            TOC_HTML,
            "https://www.legislation.gov.au/C2004A05145/x/text",
        );
        assert_eq!(
            links,
            vec![
                "https://www.legislation.gov.au/C2004A05145/x/text/original/epub/OEBPS/document_1/document_1.html".to_string(),
                "https://www.legislation.gov.au/C2004A05145/x/text/original/epub/OEBPS/document_2/document_2.html".to_string(),
                "https://www.legislation.gov.au/C2004A05145/x/text/original/epub/OEBPS/document_3/document_3.html".to_string(),
            ],
            "fragments collapse, non-content links ignored, document order retained"
        );
    }

    #[test]
    fn every_linked_page_contributes_text_in_order() {
        // Negative mutation control for the walker loop: if the loop skips a
        // page (for example `links.iter().skip(1)` or an off-by-one index),
        // that page's sentinel is absent and this test goes RED. Restoring
        // the full walk returns it to GREEN.
        let links: Vec<String> = (1..=3)
            .map(|n| format!("https://h/x/epub/OEBPS/document_{n}/document_{n}.html"))
            .collect();
        let out = assemble_oebps_walk(&links, |link| Some(format!("TEXT-OF-{link}")))
            .expect("all pages fetch");
        let mut prev = 0;
        for link in &links {
            let marker = format!("TEXT-OF-{link}");
            let pos = out
                .find(&marker)
                .unwrap_or_else(|| panic!("missing {marker}"));
            assert!(pos >= prev, "page order broken at {link}");
            prev = pos;
        }
    }

    #[test]
    fn failed_subpage_aborts_walk_without_partial_output() {
        let links: Vec<String> = (1..=3)
            .map(|n| format!("https://h/x/epub/OEBPS/document_{n}/document_{n}.html"))
            .collect();
        let out = assemble_oebps_walk(&links, |link| {
            if link.contains("document_2") {
                None
            } else {
                Some(format!("TEXT-OF-{link}"))
            }
        });
        assert!(out.is_none(), "a failed sub-page must abort the whole walk");
    }

    #[test]
    fn walk_respects_page_cap() {
        let links: Vec<String> = (0..=MAX_OEBPS_SUBPAGES)
            .map(|n| format!("https://h/x/epub/OEBPS/document_{n}/document_{n}.html"))
            .collect();
        assert!(links.len() > MAX_OEBPS_SUBPAGES);
        assert!(assemble_oebps_walk(&links, |l| Some(l.to_string())).is_none());
    }

    #[test]
    fn finds_zipped_epub_from_alternate_link() {
        // Covers path 2 (zipped EPUB advertised by the page). RED while
        // `extract_attr` is called with the quote inside the attribute name
        // (the name then swallows `="` and the value parse always fails);
        // GREEN once the name is passed without the quote.
        let html = r##"<html><head><link rel="alternate" type="application/epub+zip" href="/book.epub"></head><body>x</body></html>"##;
        assert_eq!(
            find_epub_url_in_html(html, "https://h/page"),
            Some("https://h/book.epub".to_string())
        );
    }

    #[test]
    fn toc_comment_defuses_early_close() {
        let toc = "a --> b".replace("-->", "-- >");
        let wrapped = format!("<!--\n{toc}\n-->\n\nBODY");
        assert_eq!(
            wrapped.matches("-->").count(),
            1,
            "only the real terminator remains"
        );
        assert!(wrapped.ends_with("BODY"));
    }
}
