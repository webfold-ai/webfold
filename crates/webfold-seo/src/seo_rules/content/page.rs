//! Per-page checks for the core, canonical, robots, HTML validation and social families.

use std::collections::{BTreeSet, HashMap};

use super::html::{self, Tag, Token};
use super::{text, warn, Ctx, CORE, HTMLVAL, SOCIAL};
use crate::crawl_plan;
use crate::seo_audit::{CrawledPage, Finding};
use crate::seo_rules::{header_of, info};

/// Elements allowed directly inside `<head>`.
const HEAD_OK: &[&str] = &[
    "title", "meta", "link", "script", "style", "noscript", "base", "template",
];
/// Twitter card types the platform defines.
const TWITTER_CARDS: &[&str] = &["summary", "summary_large_image", "app", "player"];
/// Image types an og:image:type may declare without a warning.
const OG_IMAGE_TYPES: &[&str] = &["jpeg", "jpg", "png", "gif", "webp"];

pub(super) fn run(ctx: &Ctx<'_>, out: &mut Vec<Finding>) {
    htmlval(ctx, out);
    core_head(ctx, out);
    canonical(ctx, out);
    robots(ctx, out);
    social(ctx, out);
}

fn metas<'c>(ctx: &'c Ctx<'_>) -> Vec<&'c Tag> {
    ctx.doc.opens("meta").into_iter().map(|(_, t)| t).collect()
}

fn named_metas<'c>(ctx: &'c Ctx<'_>, name: &str) -> Vec<&'c Tag> {
    metas(ctx)
        .into_iter()
        .filter(|t| t.attr("name").is_some_and(|n| n.eq_ignore_ascii_case(name)))
        .collect()
}

fn has_value(map: &HashMap<String, String>, key: &str) -> bool {
    map.get(key).is_some_and(|v| !v.trim().is_empty())
}

fn scheme_of(raw: &str) -> String {
    url::Url::parse(raw.trim())
        .map(|u| u.scheme().to_string())
        .unwrap_or_default()
}

/// The charset named inside a `content` value such as `text/html; charset=utf-8`.
fn charset_in(content: &str) -> Option<String> {
    let lower = content.to_ascii_lowercase();
    let at = lower.find("charset=")? + "charset=".len();
    let value: String = content
        .get(at..)?
        .trim_start_matches(|c: char| c == '"' || c == '\'' || c.is_whitespace())
        .chars()
        .take_while(|c| !matches!(c, ';' | '"' | '\'' | ' ' | '\t' | '\n' | '\r'))
        .collect();
    (!value.is_empty()).then_some(value)
}

/// The canonical URL named by a `Link: <url>; rel=canonical` response header.
fn link_header_canonical(headers: &[(String, String)]) -> Option<String> {
    headers
        .iter()
        .filter(|(k, _)| k.eq_ignore_ascii_case("link"))
        .find_map(|(_, v)| {
            v.split(',').find_map(|entry| {
                let entry = entry.trim();
                let start = entry.find('<')?;
                let end = entry.find('>')?;
                if end < start {
                    return None;
                }
                let target = entry.get(start + 1..end)?;
                let params = entry.get(end + 1..)?.to_ascii_lowercase();
                let canonical =
                    params.contains("rel=canonical") || params.contains("rel=\"canonical\"");
                canonical.then(|| target.to_string())
            })
        })
}

fn doctype(page: &CrawledPage, out: &mut Vec<Finding>) {
    let url = Some(page.url.as_str());
    let mut trimmed = page.html.trim_start_matches('\u{feff}').trim_start();
    if trimmed.to_ascii_lowercase().starts_with("<?xml") {
        // An XML declaration may precede the doctype.
        match trimmed.find("?>") {
            Some(p) => trimmed = trimmed.get(p + 2..).unwrap_or("").trim_start(),
            None => trimmed = "",
        }
    }
    let lower = trimmed.to_ascii_lowercase();
    if lower.starts_with("<!doctype") {
        let decl_end = lower.find('>').unwrap_or(lower.len());
        let decl = lower.get(..decl_end).unwrap_or("").trim();
        if decl != "<!doctype html" {
            warn(
                out,
                HTMLVAL,
                "HTMLVAL_DOCTYPE",
                "Non-HTML5 doctype found; use <!DOCTYPE html>",
                url,
                true,
            );
        }
    } else if lower.contains("<!doctype") {
        warn(
            out,
            HTMLVAL,
            "HTMLVAL_DOCTYPE",
            "HTML5 doctype not at document start",
            url,
            true,
        );
    } else {
        warn(
            out,
            HTMLVAL,
            "HTMLVAL_DOCTYPE",
            "Missing <!DOCTYPE html> declaration",
            url,
            true,
        );
    }
}

fn charset(ctx: &Ctx<'_>, out: &mut Vec<Finding>) {
    let url = Some(ctx.page.url.as_str());
    let header = header_of(&ctx.page.headers, "content-type").and_then(charset_in);
    let meta = metas(ctx).into_iter().find_map(|t| {
        if let Some(c) = t.attr("charset") {
            return Some((t.start, c.trim().to_string()));
        }
        if t.attr("http-equiv")
            .is_some_and(|h| h.eq_ignore_ascii_case("content-type"))
        {
            return t.attr("content").and_then(charset_in).map(|c| (t.start, c));
        }
        None
    });
    if meta.is_none() {
        // The incumbents read the charset from the document: a header-only declaration is
        // reported so the document itself declares its encoding.
        let message = if header.is_none() {
            "No charset declared in a meta tag or the Content-Type header"
        } else {
            "Charset is only declared in the HTTP Content-Type header; add <meta charset=\"utf-8\"> to the head"
        };
        warn(out, HTMLVAL, "HTMLVAL_CHARSET", message, url, true);
        if header.is_none() {
            return;
        }
    }
    if let Some((pos, _)) = &meta {
        if *pos >= 1024 {
            warn(
                out,
                HTMLVAL,
                "HTMLVAL_CHARSET",
                "Meta charset appears after the first 1024 bytes",
                url,
                true,
            );
        }
    }
    let meta_value = meta.as_ref().map(|(_, c)| c.clone());
    if let (Some(h), Some(m)) = (&header, &meta_value) {
        if !h.eq_ignore_ascii_case(m) {
            warn(
                out,
                HTMLVAL,
                "HTMLVAL_CHARSET",
                format!("Conflicting charset declarations: header {h}, meta {m}"),
                url,
                true,
            );
        }
    }
    let effective = header.or(meta_value).unwrap_or_default();
    let normal = effective.to_ascii_lowercase().replace('-', "");
    if normal != "utf8" {
        warn(
            out,
            HTMLVAL,
            "HTMLVAL_CHARSET",
            format!("Charset {effective} is not UTF-8"),
            url,
            true,
        );
    }
}

fn htmlval(ctx: &Ctx<'_>, out: &mut Vec<Finding>) {
    let url = Some(ctx.page.url.as_str());
    doctype(ctx.page, out);
    charset(ctx, out);

    // Head contents: only metadata elements, and noscript holding only link, style or meta.
    let mut in_head = false;
    let mut bad_head: Vec<String> = Vec::new();
    let mut noscript_bad = false;
    for (idx, token) in ctx.doc.tokens.iter().enumerate() {
        match token {
            Token::Open(tag) if tag.name == "body" => break,
            Token::Open(tag) if tag.name == "head" => in_head = true,
            Token::Close(tag) if tag.name == "head" => in_head = false,
            Token::Open(tag) if in_head && !HEAD_OK.contains(&tag.name.as_str()) => {
                if !bad_head.contains(&tag.name) {
                    bad_head.push(tag.name.clone());
                }
            }
            Token::Open(tag) if in_head && tag.name == "noscript" && !tag.self_closing => {
                let stray = ctx.doc.inner(idx).iter().any(|t| {
                    matches!(t, Token::Open(child) if !matches!(child.name.as_str(), "link" | "style" | "meta"))
                });
                noscript_bad |= stray;
            }
            _ => {}
        }
    }
    if !bad_head.is_empty() {
        warn(
            out,
            HTMLVAL,
            "HTMLVAL_INVALID_HEAD",
            format!("Non-metadata elements inside head: {}", bad_head.join(", ")),
            url,
            true,
        );
    }
    if noscript_bad {
        warn(
            out,
            HTMLVAL,
            "HTMLVAL_NOSCRIPT_IN_HEAD",
            "noscript in head contains elements other than link, style and meta",
            url,
            true,
        );
    }
    if ctx.doc.count_opens("head") > 1 {
        warn(
            out,
            HTMLVAL,
            "HTMLVAL_MULTIPLE_HEADS",
            "More than one head element",
            url,
            true,
        );
    }

    let size = ctx.page.html.len();
    if size > 500_000 {
        super::fail(
            out,
            HTMLVAL,
            "HTMLVAL_SIZE_LIMIT",
            format!("HTML is {} KB (over 500 KB)", size / 1000),
            url,
            true,
        );
    } else if size > 250_000 {
        warn(
            out,
            HTMLVAL,
            "HTMLVAL_SIZE_LIMIT",
            format!("HTML is {} KB (over 250 KB)", size / 1000),
            url,
            true,
        );
    }

    if ctx
        .doc
        .visible()
        .to_ascii_lowercase()
        .contains("lorem ipsum")
    {
        warn(
            out,
            HTMLVAL,
            "HTMLVAL_LOREM_IPSUM",
            "Placeholder lorem ipsum text in the page copy",
            url,
            true,
        );
    }

    let titles = ctx.doc.titles();
    if titles.len() > 1 {
        warn(
            out,
            HTMLVAL,
            "HTMLVAL_MULTIPLE_TITLES",
            format!("{} title elements (expected one)", titles.len()),
            url,
            true,
        );
    }
    if titles.iter().any(|(idx, _)| ctx.doc.outside_head(*idx)) {
        warn(
            out,
            HTMLVAL,
            "HTMLVAL_TITLE_OUTSIDE_HEAD",
            "A title element sits outside the head",
            url,
            true,
        );
    }
    let descriptions = named_metas(ctx, "description").len();
    if descriptions > 1 {
        warn(
            out,
            HTMLVAL,
            "HTMLVAL_MULTIPLE_DESCRIPTIONS",
            format!("{descriptions} meta descriptions (expected one)"),
            url,
            true,
        );
    }

    let bases = ctx.doc.opens("base");
    if bases.len() > 1 {
        warn(
            out,
            HTMLVAL,
            "HTMLVAL_BASE_URL",
            format!("{} base elements (at most one allowed)", bases.len()),
            url,
            true,
        );
    } else if let Some((_, base)) = bases.first() {
        let valid = base
            .attr("href")
            .is_some_and(|h| crawl_plan::resolve(&ctx.page.url, h).is_some());
        if !valid {
            warn(
                out,
                HTMLVAL,
                "HTMLVAL_BASE_URL",
                "Base element has no valid href",
                url,
                true,
            );
        }
    }

    let body_opens = ctx.doc.opens("body");
    let head_close = ctx
        .doc
        .tokens
        .iter()
        .position(|t| matches!(t, Token::Close(tag) if tag.name == "head"));
    let body_before_head = match (body_opens.first(), head_close) {
        (Some((b, _)), Some(h)) => *b < h,
        _ => false,
    };
    if body_opens.len() > 1 || body_before_head {
        warn(
            out,
            HTMLVAL,
            "HTMLVAL_BODY_STRUCTURE",
            "Body element is repeated or opened before the head closes",
            url,
            false,
        );
    }
}

fn core_head(ctx: &Ctx<'_>, out: &mut Vec<Finding>) {
    let url = Some(ctx.page.url.as_str());
    let title = ctx.page.analysis.title.trim();
    if title.is_empty() {
        warn(
            out,
            CORE,
            "CORE_TITLE_PRESENT",
            "Missing page title",
            url,
            true,
        );
    } else {
        let n = title.chars().count();
        if !(30..=60).contains(&n) {
            warn(
                out,
                CORE,
                "CORE_TITLE_LENGTH",
                format!("Title is {n} characters (aim for 30-60)"),
                url,
                true,
            );
        }
    }

    let description = ctx.page.analysis.meta_description.trim();
    if description.is_empty() {
        warn(
            out,
            CORE,
            "CORE_DESCRIPTION_PRESENT",
            "Missing meta description",
            url,
            true,
        );
    } else {
        let n = description.chars().count();
        if !(120..=160).contains(&n) {
            warn(
                out,
                CORE,
                "CORE_DESCRIPTION_LENGTH",
                format!("Meta description is {n} characters (aim for 120-160)"),
                url,
                true,
            );
        }
    }

    let viewport = named_metas(ctx, "viewport").is_empty();
    if viewport {
        warn(
            out,
            CORE,
            "CORE_VIEWPORT_PRESENT",
            "Missing viewport meta tag",
            url,
            true,
        );
    }

    if ctx.page.analysis.favicon.is_none() {
        let probe_ok = ctx
            .inputs
            .probes
            .favicon
            .as_ref()
            .is_some_and(|p| (200..300).contains(&p.status));
        if !probe_ok {
            warn(
                out,
                CORE,
                "CORE_FAVICON_PRESENT",
                "No favicon link, and /favicon.ico did not load",
                url,
                true,
            );
        }
    }

    let headings = ctx.doc.headings();
    let h1s: Vec<&html::Heading> = headings.iter().filter(|h| h.level == 1).collect();
    if h1s.is_empty() {
        warn(out, CORE, "CORE_H1_PRESENT", "No H1 tag found", url, true);
    } else if h1s.len() == 1 && h1s[0].text.is_empty() {
        warn(out, CORE, "CORE_H1_PRESENT", "H1 tag is empty", url, true);
    }
    let visible_h1 = h1s.iter().filter(|h| !h.hidden).count();
    if visible_h1 > 1 {
        warn(
            out,
            CORE,
            "CORE_H1_SINGLE",
            format!("Multiple H1 tags found ({visible_h1})"),
            url,
            true,
        );
    }
}

fn canonical(ctx: &Ctx<'_>, out: &mut Vec<Finding>) {
    let url = Some(ctx.page.url.as_str());
    let tags: Vec<(usize, &Tag)> = ctx
        .doc
        .opens("link")
        .into_iter()
        .filter(|(_, t)| t.rel_has("canonical"))
        .collect();
    let header_canonical = link_header_canonical(&ctx.page.headers);
    if tags.is_empty() && header_canonical.is_none() {
        warn(
            out,
            CORE,
            "CORE_CANONICAL_PRESENT",
            "Missing canonical URL",
            url,
            true,
        );
    }
    if tags.len() > 1 {
        let distinct: BTreeSet<&str> = tags.iter().filter_map(|(_, t)| t.attr("href")).collect();
        warn(
            out,
            CORE,
            "CORE_CANONICAL_MULTIPLE",
            format!(
                "{} canonical link elements ({} distinct)",
                tags.len(),
                distinct.len()
            ),
            url,
            true,
        );
    }
    let Some((idx, first)) = tags.first().copied() else {
        return;
    };
    if first.attrs.iter().any(|(k, _)| k != "rel" && k != "href") {
        warn(
            out,
            CORE,
            "CORE_CANONICAL_ATTRIBUTES",
            "Canonical link carries attributes other than rel and href",
            url,
            true,
        );
    }
    if ctx.doc.outside_head(idx) {
        warn(
            out,
            CORE,
            "CORE_CANONICAL_OUTSIDE_HEAD",
            "Canonical link element sits outside the head",
            url,
            true,
        );
    }

    let href = first.attr("href").unwrap_or("").trim();
    if href.is_empty() {
        warn(
            out,
            CORE,
            "CORE_CANONICAL_VALID",
            "Canonical URL is empty",
            url,
            true,
        );
        return;
    }
    if !text::is_http_url(href) {
        let message = if href.starts_with("http") {
            "Invalid canonical URL format"
        } else {
            "Canonical URL should be absolute (https://...)"
        };
        warn(out, CORE, "CORE_CANONICAL_VALID", message, url, true);
        return;
    }

    let canonical_norm = text::norm_url(href);
    let page_norm = text::norm_url(&ctx.page.url);
    if scheme_of(href) != scheme_of(&ctx.page.url) {
        warn(
            out,
            CORE,
            "CORE_CANONICAL_HTTP_MISMATCH",
            "Canonical protocol differs from the page protocol",
            url,
            true,
        );
    }
    if href.contains('#') {
        warn(
            out,
            CORE,
            "CORE_CANONICAL_FRAGMENT",
            "Canonical URL contains a fragment (#)",
            url,
            false,
        );
    }
    if text::host_lower(href) != text::host_lower(&ctx.page.url) {
        warn(
            out,
            CORE,
            "CORE_CANONICAL_EXTERNAL",
            format!(
                "Canonical points to a different host ({}); verify it is intended",
                text::host_lower(href)
            ),
            url,
            false,
        );
    }
    if !ctx.is_start && canonical_norm == ctx.homepage && page_norm != ctx.homepage {
        warn(
            out,
            CORE,
            "CORE_CANONICAL_TO_HOMEPAGE",
            "Canonical points to the homepage from a different page",
            url,
            true,
        );
    }
    if ctx.noindex && canonical_norm != page_norm {
        warn(
            out,
            CORE,
            "CORE_CANONICAL_TO_NOINDEX",
            "Noindexed page canonicalises to a different URL",
            url,
            true,
        );
    }
    if let Some(header) = header_canonical {
        if text::norm_url(&header) != canonical_norm {
            warn(
                out,
                CORE,
                "CORE_CANONICAL_HEADER",
                format!("HTML canonical and Link header disagree (header: {header})"),
                url,
                true,
            );
        }
    }
}

fn robots(ctx: &Ctx<'_>, out: &mut Vec<Finding>) {
    let url = Some(ctx.page.url.as_str());
    let meta = &ctx.meta_robots;
    let header = &ctx.header_robots;
    let has = |set: &[String], d: &str| set.iter().any(|x| x == d);
    let noindex_meta = has(meta, "noindex") || has(meta, "none");
    let noindex_header = has(header, "noindex") || has(header, "none");
    let nofollow_meta = has(meta, "nofollow") || has(meta, "none");
    let nofollow_header = has(header, "nofollow") || has(header, "none");

    let mut parts = Vec::new();
    if noindex_meta {
        parts.push("noindex (robots meta tag)");
    }
    if noindex_header {
        parts.push("noindex (X-Robots-Tag header)");
    }
    if nofollow_meta {
        parts.push("nofollow (robots meta tag)");
    }
    if nofollow_header {
        parts.push("nofollow (X-Robots-Tag header)");
    }
    if !parts.is_empty() {
        warn(
            out,
            CORE,
            "CORE_ROBOTS_META",
            format!("Page is set to {}", parts.join(", ")),
            url,
            false,
        );
    }

    let nosnippet = [meta, header]
        .iter()
        .any(|set| has(set, "nosnippet") || has(set, "max-snippet:0"));
    if nosnippet {
        warn(
            out,
            CORE,
            "CORE_NOSNIPPET",
            "Page has a nosnippet or max-snippet:0 directive, so no search snippet is shown",
            url,
            true,
        );
    }

    if !meta.is_empty()
        && !header.is_empty()
        && (noindex_meta != noindex_header || nofollow_meta != nofollow_header)
    {
        warn(
            out,
            CORE,
            "CORE_ROBOTS_DIRECTIVE_MISMATCH",
            "Robots directives in the meta tag and the X-Robots-Tag header disagree",
            url,
            true,
        );
    }

    if [meta, header]
        .iter()
        .any(|set| has(set, "noodp") || has(set, "noydir"))
    {
        warn(
            out,
            CORE,
            "CORE_OBSOLETE_ROBOTS",
            "noodp and noydir do nothing any more; remove them",
            url,
            false,
        );
    }

    let raw: Vec<String> = named_metas(ctx, "robots")
        .into_iter()
        .filter_map(|t| t.attr("content").map(str::to_ascii_lowercase))
        .chain(
            ctx.page
                .headers
                .iter()
                .filter(|(k, _)| k.eq_ignore_ascii_case("x-robots-tag"))
                .map(|(_, v)| v.to_ascii_lowercase()),
        )
        .collect();
    for value in &raw {
        let Some(at) = value.find("unavailable_after:") else {
            continue;
        };
        let rest = value.get(at + "unavailable_after:".len()..).unwrap_or("");
        let date_text = rest.split(';').next().unwrap_or("");
        if let Some(date) = text::parse_date(date_text) {
            if date < ctx.today {
                warn(
                    out,
                    CORE,
                    "CORE_UNAVAILABLE_AFTER",
                    format!(
                        "unavailable_after date {}-{:02}-{:02} has passed; the page is removed from search",
                        date.0, date.1, date.2
                    ),
                    url,
                    false,
                );
            }
        }
    }
}

fn social(ctx: &Ctx<'_>, out: &mut Vec<Finding>) {
    let url = Some(ctx.page.url.as_str());
    let page = ctx.page;
    let og = &page.analysis.og;
    let tw = &page.analysis.twitter;

    if !has_value(og, "title") {
        warn(
            out,
            SOCIAL,
            "SOCIAL_OG_TITLE",
            "Missing og:title",
            url,
            true,
        );
    }
    if !has_value(og, "description") {
        warn(
            out,
            SOCIAL,
            "SOCIAL_OG_DESCRIPTION",
            "Missing og:description",
            url,
            true,
        );
    }
    if !has_value(og, "image") {
        warn(
            out,
            SOCIAL,
            "SOCIAL_OG_IMAGE",
            "Missing og:image; shares will have no preview image",
            url,
            true,
        );
    } else {
        let image = og.get("image").map(String::as_str).unwrap_or("");
        let absolute = crawl_plan::resolve(&page.url, image).is_some_and(|u| text::is_http_url(&u));
        if !absolute {
            warn(
                out,
                SOCIAL,
                "SOCIAL_OG_IMAGE",
                "og:image is not a valid absolute http(s) URL",
                url,
                true,
            );
        }
    }

    // Image geometry: the real file's natural size when the link scan fetched it, else the
    // declared og:image:width and og:image:height.
    let declared = |key: &str| {
        metas(ctx)
            .into_iter()
            .find(|t| {
                t.attr("property")
                    .is_some_and(|p| p.eq_ignore_ascii_case(key))
            })
            .and_then(|t| t.attr("content"))
            .map(|v| v.trim().to_string())
    };
    let declared_w = declared("og:image:width").and_then(|v| v.parse::<u32>().ok());
    let declared_h = declared("og:image:height").and_then(|v| v.parse::<u32>().ok());
    let real =
        super::visual::og_image_fact(ctx).and_then(|f| f.natural_width.zip(f.natural_height));
    let (width, height) = match real {
        Some((w, h)) => (Some(w), Some(h)),
        None => (declared_w, declared_h),
    };
    let mismatch = real.is_some_and(|(w, h)| {
        declared_w.is_some_and(|d| d != w) || declared_h.is_some_and(|d| d != h)
    });
    let small = width.is_some_and(|w| w < 1200) || height.is_some_and(|h| h < 630);
    if small || mismatch {
        let shown = format!("{}x{}", width.unwrap_or(0), height.unwrap_or(0));
        let mut message = if small {
            format!("og:image is {shown} (1200x630 recommended)")
        } else {
            format!("og:image is {shown}")
        };
        if mismatch {
            message.push_str(&format!(
                "; declared {}x{} does not match the real image",
                declared_w.unwrap_or(0),
                declared_h.unwrap_or(0)
            ));
        }
        warn(out, SOCIAL, "SOCIAL_OG_IMAGE_SIZE", message, url, true);
    }
    if let Some(kind) = declared("og:image:type") {
        let sub = kind
            .trim()
            .trim_start_matches("image/")
            .to_ascii_lowercase();
        if !OG_IMAGE_TYPES.contains(&sub.as_str()) {
            warn(
                out,
                SOCIAL,
                "SOCIAL_OG_IMAGE_SIZE",
                format!("og:image:type {kind} is not a supported image format"),
                url,
                true,
            );
        }
    }

    let canonical = ctx
        .doc
        .opens("link")
        .into_iter()
        .find(|(_, t)| t.rel_has("canonical"))
        .and_then(|(_, t)| t.attr("href"))
        .and_then(|h| crawl_plan::resolve(&page.url, h));
    match og.get("url").filter(|v| !v.trim().is_empty()) {
        None => warn(out, SOCIAL, "SOCIAL_OG_URL", "Missing og:url", url, true),
        Some(og_url) => {
            if let Some(canon) = &canonical {
                if text::norm_url(og_url) != text::norm_url(canon) {
                    warn(
                        out,
                        SOCIAL,
                        "SOCIAL_OG_URL_MATCH",
                        format!("og:url {og_url} differs from the canonical {canon}"),
                        url,
                        true,
                    );
                }
            }
        }
    }

    let mut seen: HashMap<String, usize> = HashMap::new();
    let mut twitter_attr = false;
    for t in metas(ctx) {
        let key = t
            .attr("property")
            .or_else(|| t.attr("name"))
            .unwrap_or("")
            .to_ascii_lowercase();
        if key.starts_with("og:") || key.starts_with("twitter:") {
            *seen.entry(key.clone()).or_insert(0) += 1;
        }
        if t.attr("property")
            .is_some_and(|p| p.to_ascii_lowercase().starts_with("twitter:"))
        {
            twitter_attr = true;
        }
    }
    let repeated: Vec<&String> = seen
        .iter()
        .filter(|(_, n)| **n > 1)
        .map(|(k, _)| k)
        .collect();
    if !repeated.is_empty() {
        let mut names: Vec<&str> = repeated.iter().map(|k| k.as_str()).collect();
        names.sort_unstable();
        warn(
            out,
            SOCIAL,
            "SOCIAL_META_MULTIPLE",
            format!("Declared more than once: {}", names.join(", ")),
            url,
            false,
        );
    }
    if twitter_attr {
        warn(
            out,
            SOCIAL,
            "SOCIAL_TWITTER_ATTRIBUTE",
            "twitter: tags use property= instead of name=",
            url,
            false,
        );
    }

    match tw.get("card").map(|c| c.trim().to_ascii_lowercase()) {
        None => {
            let og_complete = has_value(og, "title") && has_value(og, "description");
            if og_complete {
                warn(
                    out,
                    SOCIAL,
                    "SOCIAL_TWITTER_CARD",
                    "No twitter:card; X falls back to Open Graph tags",
                    url,
                    false,
                );
            } else {
                warn(
                    out,
                    SOCIAL,
                    "SOCIAL_TWITTER_CARD",
                    "No Twitter card or Open Graph tags for Twitter sharing",
                    url,
                    true,
                );
            }
        }
        Some(card) if !TWITTER_CARDS.contains(&card.as_str()) => warn(
            out,
            SOCIAL,
            "SOCIAL_TWITTER_CARD",
            format!("Invalid Twitter card type: {card}"),
            url,
            true,
        ),
        Some(card)
            if card == "summary_large_image"
                && !has_value(tw, "image")
                && !has_value(og, "image") =>
        {
            warn(
                out,
                SOCIAL,
                "SOCIAL_TWITTER_CARD",
                "summary_large_image card requires an image (twitter:image or og:image)",
                url,
                true,
            )
        }
        Some(_) => {}
    }

    let path = text::path_lower(&page.url);
    let content_page = ctx.article
        || ["/blog", "/article", "/post", "/news"]
            .iter()
            .any(|p| path.contains(p));
    if content_page && !has_share_markup(&page.html) {
        // Share buttons are optional on a static content page: an observation, not scored.
        out.push(info(
            SOCIAL,
            "SOCIAL_SHARE_BUTTONS",
            "No social share buttons on a content page",
            url,
        ));
    }
}

/// Share widgets or platform share links, by the same loose test the squirrelscan rule uses.
/// Whether a `class` or `id` attribute value on the page contains "share" (lower-case input).
fn share_attribute(lower: &str) -> bool {
    ["class=\"", "id=\""].iter().any(|attr| {
        lower.match_indices(attr).any(|(at, _)| {
            let rest = &lower[at + attr.len()..];
            rest.split('"')
                .next()
                .is_some_and(|value| value.contains("share"))
        })
    })
}

pub(super) fn has_share_markup(html: &str) -> bool {
    let lower = html.to_ascii_lowercase();
    let widget = ["addthis", "addtoany", "shareaholic", "sumo-share"]
        .iter()
        .any(|w| lower.contains(w));
    // A share control names "share" in its class or id, and a network. The word "share" in prose
    // and a social meta tag (twitter:card) are not a share control.
    let pattern = share_attribute(&lower)
        && ["facebook", "twitter", "linkedin"]
            .iter()
            .any(|w| lower.contains(w));
    let link = [
        "facebook.com/sharer",
        "twitter.com/intent/tweet",
        "linkedin.com/share",
    ]
    .iter()
    .any(|w| lower.contains(w));
    widget || pattern || link
}

#[cfg(test)]
mod tests {
    use super::super::page_checks;
    use super::super::tests::{codes, healthy_body, inputs, test_page, test_page_with};
    use super::*;

    fn run_on(html: &str) -> BTreeSet<&'static str> {
        let page = test_page("https://example.com/page", html);
        let site = inputs("https://example.com/", vec![page.clone()]);
        codes(&page_checks(&site, &page, false))
    }

    #[test]
    fn missing_doctype_and_charset_are_flagged() {
        let got = run_on("<html><head><title>x</title></head><body><h1>x</h1></body></html>");
        assert!(got.contains("HTMLVAL_DOCTYPE"));
        assert!(got.contains("HTMLVAL_CHARSET"));
        let ok = run_on(&healthy_body(""));
        assert!(!ok.contains("HTMLVAL_DOCTYPE"));
        assert!(!ok.contains("HTMLVAL_CHARSET"));
    }

    #[test]
    fn title_presence_and_length() {
        assert!(run_on("<html><head></head><body><h1>x</h1></body></html>")
            .contains("CORE_TITLE_PRESENT"));
        let short =
            run_on("<!DOCTYPE html><html><head><title>Short</title></head><body></body></html>");
        assert!(short.contains("CORE_TITLE_LENGTH"));
        assert!(!run_on(&healthy_body("")).contains("CORE_TITLE_LENGTH"));
    }

    #[test]
    fn description_presence_and_length() {
        assert!(
            run_on("<!DOCTYPE html><html><head></head><body></body></html>")
                .contains("CORE_DESCRIPTION_PRESENT")
        );
        let long = format!(
            "<!DOCTYPE html><html><head><meta name=\"description\" content=\"{}\"></head><body></body></html>",
            "x".repeat(200)
        );
        assert!(run_on(&long).contains("CORE_DESCRIPTION_LENGTH"));
        assert!(!run_on(&healthy_body("")).contains("CORE_DESCRIPTION_LENGTH"));
    }

    #[test]
    fn canonical_presence_absolute_and_mismatch() {
        let none = run_on("<!DOCTYPE html><html><head></head><body><h1>x</h1></body></html>");
        assert!(none.contains("CORE_CANONICAL_PRESENT"));
        let relative = run_on("<!DOCTYPE html><html><head><link rel=\"canonical\" href=\"/page\"></head><body></body></html>");
        assert!(relative.contains("CORE_CANONICAL_VALID"));
        let mismatch = run_on("<!DOCTYPE html><html><head><link rel=\"canonical\" href=\"http://example.com/page\"></head><body></body></html>");
        assert!(mismatch.contains("CORE_CANONICAL_HTTP_MISMATCH"));
        let fine = run_on(&healthy_body(""));
        assert!(!fine.contains("CORE_CANONICAL_VALID") && !fine.contains("CORE_CANONICAL_PRESENT"));
    }

    #[test]
    fn canonical_header_conflict_and_multiple() {
        let page = test_page_with(
            "https://example.com/page",
            200,
            &healthy_body(""),
            vec![(
                "Link".into(),
                "<https://example.com/other>; rel=\"canonical\"".into(),
            )],
        );
        let site = inputs("https://example.com/", vec![page.clone()]);
        assert!(codes(&page_checks(&site, &page, false)).contains("CORE_CANONICAL_HEADER"));
        let dup = run_on("<!DOCTYPE html><html><head><link rel=\"canonical\" href=\"https://example.com/a\"><link rel=\"canonical\" href=\"https://example.com/b\"></head><body></body></html>");
        assert!(dup.contains("CORE_CANONICAL_MULTIPLE"));
    }

    #[test]
    fn h1_presence_and_single() {
        assert!(
            run_on("<!DOCTYPE html><html><head></head><body><p>x</p></body></html>")
                .contains("CORE_H1_PRESENT")
        );
        assert!(run_on(
            "<!DOCTYPE html><html><head></head><body><h1>a</h1><h1>b</h1></body></html>"
        )
        .contains("CORE_H1_SINGLE"));
        assert!(!run_on(&healthy_body("")).contains("CORE_H1_SINGLE"));
    }

    #[test]
    fn robots_meta_nosnippet_and_mismatch() {
        let noindex = run_on("<!DOCTYPE html><html><head><meta name=\"robots\" content=\"noindex\"></head><body></body></html>");
        assert!(noindex.contains("CORE_ROBOTS_META"));
        let snippet = run_on("<!DOCTYPE html><html><head><meta name=\"robots\" content=\"nosnippet\"></head><body></body></html>");
        assert!(snippet.contains("CORE_NOSNIPPET"));
        let page = test_page_with(
            "https://example.com/page",
            200,
            "<!DOCTYPE html><html><head><meta name=\"robots\" content=\"noindex\"></head><body></body></html>",
            vec![("X-Robots-Tag".into(), "index".into())],
        );
        let site = inputs("https://example.com/", vec![page.clone()]);
        assert!(codes(&page_checks(&site, &page, false)).contains("CORE_ROBOTS_DIRECTIVE_MISMATCH"));
        assert!(!run_on(&healthy_body("")).contains("CORE_NOSNIPPET"));
    }

    #[test]
    fn unavailable_after_in_the_past_is_flagged() {
        let page = test_page_with(
            "https://example.com/page",
            200,
            "<!DOCTYPE html><html><head></head><body></body></html>",
            vec![(
                "X-Robots-Tag".into(),
                "unavailable_after: 2001-01-01".into(),
            )],
        );
        let site = inputs("https://example.com/", vec![page.clone()]);
        assert!(codes(&page_checks(&site, &page, false)).contains("CORE_UNAVAILABLE_AFTER"));
    }

    #[test]
    fn viewport_and_social_tags() {
        let bare = run_on("<!DOCTYPE html><html><head></head><body></body></html>");
        assert!(bare.contains("CORE_VIEWPORT_PRESENT"));
        assert!(bare.contains("SOCIAL_OG_TITLE"));
        assert!(bare.contains("SOCIAL_OG_IMAGE"));
        let fine = run_on(&healthy_body(""));
        assert!(!fine.contains("SOCIAL_OG_TITLE"));
        assert!(!fine.contains("CORE_VIEWPORT_PRESENT"));
    }

    #[test]
    fn declared_og_image_size_and_twitter_card() {
        let html = "<!DOCTYPE html><html><head><meta property=\"og:image:width\" content=\"600\"><meta property=\"og:image:height\" content=\"300\"><meta name=\"twitter:card\" content=\"bogus\"></head><body></body></html>";
        let got = run_on(html);
        assert!(got.contains("SOCIAL_OG_IMAGE_SIZE"));
        assert!(got.contains("SOCIAL_TWITTER_CARD"));
    }

    #[test]
    fn share_markup_detection() {
        assert!(has_share_markup(
            "<a href=\"https://www.facebook.com/sharer/sharer.php\">x</a>"
        ));
        assert!(has_share_markup("<div class=\"addtoany\"></div>"));
        assert!(!has_share_markup("<p>nothing here</p>"));
        // The word "share" in prose and a social meta tag are not a share control.
        assert!(!has_share_markup(
            "<meta name=\"twitter:card\" content=\"summary\"><p>Neighbors can share tips.</p>"
        ));
        assert!(has_share_markup(
            "<div class=\"post-share\"><a href=\"/x\">Twitter</a></div>"
        ));
    }

    #[test]
    fn charset_in_reads_content_type_values() {
        assert_eq!(
            charset_in("text/html; charset=UTF-8").as_deref(),
            Some("UTF-8")
        );
        assert_eq!(charset_in("text/html").as_deref(), None);
    }
}
