//! Checks that read the page HTML directly: video elements and embeds, breadcrumb trails,
//! and whether structured data is present at all. Scanning uses an ASCII-lowercased copy, so
//! byte offsets stay valid in the original text.

use super::graph::{is_type, Doc};
use super::warn;
use crate::seo_audit::{CrawledPage, Finding};

/// Video elements past this count are not inspected, to bound the scan.
const MAX_ELEMENTS: usize = 64;

/// Video elements and embeds, against the video incumbents and the VideoObject requirement.
pub fn video(doc: &Doc, page: &CrawledPage, out: &mut Vec<Finding>) {
    let lower = page.html.to_ascii_lowercase();
    let spans = video_spans(&lower);
    let total = spans.len();
    let no_poster = spans
        .iter()
        .filter(|(s, _)| !tag_at(&lower, *s).contains("poster="))
        .count();
    let no_caption = spans
        .iter()
        .filter(|(s, e)| !has_caption_track(&lower[*s..*e]))
        .count();
    if no_poster > 0 {
        let msg = format!("{no_poster} of {total} video element(s) have no poster attribute");
        out.push(warn("SCHEMA_VIDEO_POSTER_MISSING", &page.url, msg, false));
    }
    if no_caption > 0 {
        let msg =
            format!("{no_caption} of {total} video element(s) have no captions or subtitles track");
        out.push(warn("SCHEMA_VIDEO_CAPTIONS_MISSING", &page.url, msg, true));
    }
    let embeds = embed_count(&lower);
    let has_object = doc.nodes.iter().any(|m| is_type(m, &["VideoObject"]));
    if (total > 0 || embeds > 0) && !has_object {
        let msg = format!(
            "Page has {} video(s) and no VideoObject markup",
            total + embeds
        );
        out.push(warn("SCHEMA_VIDEO_MARKUP_MISSING", &page.url, msg, true));
    }
}

/// The `<video>` elements as (start, end) byte offsets. Each runs to its close tag or the next
/// `<video`, whichever comes first.
fn video_spans(lower: &str) -> Vec<(usize, usize)> {
    let mut spans = Vec::new();
    let mut from = 0;
    while spans.len() < MAX_ELEMENTS {
        let Some(i) = lower[from..].find("<video").map(|r| r + from) else {
            break;
        };
        from = i + 6;
        let is_tag = matches!(
            lower.as_bytes().get(i + 6),
            Some(b' ' | b'\t' | b'\n' | b'\r' | b'>' | b'/')
        );
        if !is_tag {
            continue;
        }
        let close = lower[i..].find("</video");
        let next = lower[i + 6..].find("<video").map(|n| n + 6);
        let end = [close, next]
            .into_iter()
            .flatten()
            .min()
            .map_or(lower.len(), |n| i + n);
        spans.push((i, end));
    }
    spans
}

/// The opening tag starting at `start`, through its `>`.
fn tag_at(text: &str, start: usize) -> &str {
    let rest = &text[start..];
    &rest[..rest.find('>').map_or(rest.len(), |i| i + 1)]
}

fn has_caption_track(region: &str) -> bool {
    region.match_indices("<track").any(|(i, _)| {
        let t = tag_at(region, i);
        t.contains("captions") || t.contains("subtitles")
    })
}

/// Iframes that embed a YouTube or Vimeo player.
fn embed_count(lower: &str) -> usize {
    const HOSTS: [&str; 3] = [
        "youtube.com/embed",
        "youtube-nocookie.com/embed",
        "player.vimeo.com",
    ];
    lower
        .match_indices("<iframe")
        .filter(|(i, _)| {
            let t = tag_at(lower, *i);
            HOSTS.iter().any(|h| t.contains(h))
        })
        .count()
}

/// Whether some `breadcrumb` word sits in a class or aria-label attribute, which marks a visible
/// trail.
pub fn has_breadcrumb_markup(html: &str) -> bool {
    let lower = html.to_ascii_lowercase();
    lower.match_indices("breadcrumb").take(64).any(|(i, _)| {
        let Some(open) = lower[..i].rfind('<') else {
            return false;
        };
        if lower[open..i].contains('>') {
            return false;
        }
        let t = tag_at(&lower, open);
        t.contains("class=") || t.contains("aria-label=")
    })
}

/// Whether the page has structured data of any kind: JSON-LD (in the raw HTML or read by the
/// shared reader), or microdata and RDFa items.
pub fn structured_data_present(doc: &Doc, page: &CrawledPage, out: &mut Vec<Finding>) {
    if page.html.is_empty() || doc.blocks > 0 || doc.items > 0 {
        return;
    }
    if page
        .html
        .to_ascii_lowercase()
        .contains("application/ld+json")
    {
        return;
    }
    let msg = "Page has no JSON-LD or microdata".to_string();
    out.push(warn(
        "SCHEMA_STRUCTURED_DATA_MISSING",
        &page.url,
        msg,
        false,
    ));
}

/// The page's text with script and style blocks and tags removed, for checks that a value is
/// shown to readers. This is a static approximation: it does not run JavaScript.
pub fn visible_text(html: &str) -> String {
    let lower = html.to_ascii_lowercase();
    let mut out = String::new();
    let mut pos = 0;
    loop {
        let next = ["<script", "<style"]
            .iter()
            .filter_map(|t| lower[pos..].find(t))
            .min()
            .map(|n| n + pos);
        let end = next.unwrap_or(html.len());
        strip_tags(&html[pos..end], &mut out);
        let Some(start) = next else {
            break;
        };
        let close = if lower[start..].starts_with("<script") {
            "</script>"
        } else {
            "</style>"
        };
        pos = lower[start..]
            .find(close)
            .map_or(html.len(), |n| start + n + close.len());
    }
    out
}

fn strip_tags(s: &str, out: &mut String) {
    let mut in_tag = false;
    for c in s.chars() {
        match c {
            '<' => in_tag = true,
            '>' => {
                in_tag = false;
                out.push(' ');
            }
            _ if !in_tag => out.push(c),
            _ => {}
        }
    }
}
