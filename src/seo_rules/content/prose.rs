//! Per-page checks on visible copy: keyword density, placeholders and template leftovers,
//! unrendered markup, encoding damage, typography, misspellings, dated copy, footer years,
//! date and author signals, truncated snippets and conversion paths.

use std::collections::BTreeMap;

use super::html::{self, Token};
use super::{text, warn, Ctx, CONTENT};
use crate::crawl_plan;
use crate::seo_audit::Finding;

/// Path fragments of pages that show sample values on purpose.
const DOC_PATHS: &[&str] = &[
    "/docs",
    "/developers",
    "/api",
    "/reference",
    "/guides",
    "/tutorials",
    "/learn",
    "/sdk",
    "/examples",
];
/// Domains reserved for documentation; addresses on them are placeholders.
const PLACEHOLDER_DOMAINS: &[&str] = &[
    "example.com",
    "example.org",
    "example.net",
    "test.com",
    "yourdomain.com",
    "email.com",
];
/// Common English misspellings with their corrections.
const MISSPELLINGS: &[(&str, &str)] = &[
    ("recieve", "receive"),
    ("recieved", "received"),
    ("seperate", "separate"),
    ("seperately", "separately"),
    ("accomodation", "accommodation"),
    ("occured", "occurred"),
    ("occurence", "occurrence"),
    ("definately", "definitely"),
    ("untill", "until"),
    ("wich", "which"),
    ("teh", "the"),
    ("adress", "address"),
    ("begining", "beginning"),
    ("beleive", "believe"),
    ("concensus", "consensus"),
    ("existance", "existence"),
    ("goverment", "government"),
    ("independant", "independent"),
    ("publically", "publicly"),
    ("recomend", "recommend"),
    ("reccomend", "recommend"),
    ("succesful", "successful"),
    ("tomorow", "tomorrow"),
    ("wierd", "weird"),
    ("enviroment", "environment"),
    ("calender", "calendar"),
    ("grammer", "grammar"),
    ("neccessary", "necessary"),
    ("acheive", "achieve"),
    ("arguement", "argument"),
    ("bussiness", "business"),
    ("comming", "coming"),
    ("dissapoint", "disappoint"),
    ("embarass", "embarrass"),
    ("familar", "familiar"),
    ("foriegn", "foreign"),
    ("freind", "friend"),
    ("gaurantee", "guarantee"),
    ("harrass", "harass"),
    ("immediatly", "immediately"),
    ("knowlege", "knowledge"),
    ("millenium", "millennium"),
    ("noticable", "noticeable"),
    ("occassion", "occasion"),
    ("persue", "pursue"),
    ("prefered", "preferred"),
    ("refered", "referred"),
    ("relevent", "relevant"),
    ("sucess", "success"),
];
/// Hosts that serve placeholder images.
const PLACEHOLDER_IMAGE_HOSTS: &[&str] = &[
    "via.placeholder.com",
    "placehold.it",
    "placehold.co",
    "dummyimage.com",
    "lorempixel.com",
];
/// Phrases that mark copy as expired when a date follows them.
const EXPIRY_PAIRS: &[(&str, &str)] = &[
    ("sale", "ends"),
    ("offer", "ends"),
    ("offer", "expires"),
    ("deal", "ends"),
    ("register", "by"),
    ("valid", "through"),
    ("valid", "until"),
    ("coming", "in"),
    ("launching", "in"),
    ("arriving", "in"),
    ("opening", "in"),
    ("new", "for"),
];
/// Words after an expiry phrase searched for its date.
const DATE_WINDOW: usize = 5;
/// Social hosts that are not an on-site conversion path.
const SOCIAL_HOSTS: &[&str] = &[
    "linkedin.com",
    "x.com",
    "twitter.com",
    "facebook.com",
    "instagram.com",
    "tiktok.com",
    "youtube.com",
    "threads.net",
    "bsky.app",
    "t.me",
    "wa.me",
    "discord.gg",
];
/// Booking and checkout tools hosted off the site.
const BOOKING_HOSTS: &[&str] = &[
    "calendly.com",
    "cal.com",
    "savvycal.com",
    "tidycal.com",
    "acuityscheduling.com",
    "youcanbook.me",
    "meetings.hubspot.com",
    "checkout.stripe.com",
    "buy.stripe.com",
    "paypal.com",
    "gumroad.com",
    "lemonsqueezy.com",
    "paddle.com",
    "fastspring.com",
    "typeform.com",
];

pub(super) fn run(ctx: &Ctx<'_>, out: &mut Vec<Finding>) {
    let url = Some(ctx.page.url.as_str());
    let visible = ctx.doc.visible();
    let blocks = ctx.doc.visible_blocks();
    word_count(ctx, url, out);
    keyword_stuffing(&visible, url, out);
    placeholder_text(ctx, &visible, url, out);
    placeholder_contact(ctx, &visible, url, out);
    placeholder_media(ctx, url, out);
    unrendered_markup(&visible, url, out);
    mojibake(&visible, url, out);
    typography(ctx, url, out);
    misspellings(ctx, &visible, &blocks, url, out);
    stale_dated_copy(ctx, &visible, url, out);
    stale_footer(ctx, url, out);
    date_agreement(ctx, url, out);
    freshness(ctx, url, out);
    author_info(ctx, url, out);
    conversion_path(ctx, url, out);
    truncation(ctx, &visible, url, out);
}

fn word_count(ctx: &Ctx<'_>, url: Option<&str>, out: &mut Vec<Finding>) {
    let words = ctx.page.analysis.word_count;
    if words < 300 {
        warn(
            out,
            CONTENT,
            "CONTENT_WORD_COUNT",
            format!("Page has {words} words (aim for 300+)"),
            url,
            true,
        );
    }
}

fn keyword_stuffing(visible: &str, url: Option<&str>, out: &mut Vec<Finding>) {
    let content: Vec<String> = text::words_lower(visible)
        .into_iter()
        .filter(|w| w.chars().count() >= 3 && w.chars().all(char::is_alphabetic))
        .filter(|w| !text::is_stopword(w))
        .collect();
    let total = content.len();
    if total < 100 {
        return;
    }
    let mut counts: BTreeMap<&str, usize> = BTreeMap::new();
    for w in &content {
        *counts.entry(w.as_str()).or_insert(0) += 1;
    }
    let flagged: Vec<String> = counts
        .iter()
        .filter(|(_, n)| **n > 5)
        .filter_map(|(w, n)| {
            let density = *n as f64 / total as f64 * 100.0;
            (density > 3.0).then(|| format!("\"{w}\" ({density:.1}%)"))
        })
        .collect();
    if !flagged.is_empty() {
        warn(
            out,
            CONTENT,
            "CONTENT_KEYWORD_STUFFING",
            format!(
                "{} word(s) may be overused: {}",
                flagged.len(),
                flagged.join(", ")
            ),
            url,
            true,
        );
    }
}

fn placeholder_text(ctx: &Ctx<'_>, visible: &str, url: Option<&str>, out: &mut Vec<Finding>) {
    let mut families: Vec<&str> = Vec::new();
    if ["{{", "}}", "{%", "%}", "${", "<%"]
        .iter()
        .any(|m| visible.contains(m))
    {
        families.push("unrendered template syntax");
    }
    if visible.contains("[object ") {
        families.push("stringified object in copy");
    }
    let words: Vec<&str> = visible
        .split_whitespace()
        .map(|w| w.trim_matches(|c: char| !c.is_alphanumeric()))
        .collect();
    if words.iter().any(|w| *w == "undefined" || *w == "NaN") {
        families.push("JavaScript value in copy");
    }
    if words.iter().any(|w| *w == "TODO" || *w == "FIXME") {
        families.push("source-comment marker");
    }
    if !families.is_empty() {
        warn(
            out,
            CONTENT,
            "CONTENT_PLACEHOLDER_TEXT",
            format!(
                "Placeholder or template leftovers in visible text: {}",
                families.join(", ")
            ),
            url,
            true,
        );
    }

    let title = ctx.page.analysis.title.as_str();
    let segments = title.split(['|', '–', '—', '·', '•', '»', '›', '/', '-', ':']);
    let js_segment = segments
        .map(str::trim)
        .any(|s| matches!(s, "undefined" | "null" | "NaN"));
    if js_segment || title.contains("[object ") {
        warn(
            out,
            CONTENT,
            "CONTENT_PLACEHOLDER_TITLE",
            format!("Title shows a JavaScript value: {title}"),
            url,
            true,
        );
    }
}

/// Whether a token is a placeholder email address (its domain is a documentation domain).
fn placeholder_email(token: &str) -> bool {
    let Some((_, domain)) = token.rsplit_once('@') else {
        return false;
    };
    let domain = domain.trim_end_matches('.').to_ascii_lowercase();
    PLACEHOLDER_DOMAINS
        .iter()
        .any(|d| domain == *d || domain.ends_with(&format!(".{d}")))
}

fn placeholder_contact(ctx: &Ctx<'_>, visible: &str, url: Option<&str>, out: &mut Vec<Finding>) {
    let path = text::path_lower(&ctx.page.url);
    if DOC_PATHS.iter().any(|p| path.contains(p)) {
        return;
    }
    let lower = visible.to_ascii_lowercase();
    let mut found: Vec<&str> = Vec::new();

    let emails = visible
        .split(|c: char| c.is_whitespace() || matches!(c, '<' | '>' | '(' | ')' | '"' | '\'' | ','))
        .filter(|t| placeholder_email(t))
        .count();
    let mailto = ctx
        .doc
        .opens("a")
        .into_iter()
        .filter_map(|(_, a)| a.attr("href"))
        .filter(|h| h.to_ascii_lowercase().starts_with("mailto:"))
        .filter(|h| placeholder_email(&h[7..]))
        .count();
    if emails + mailto > 0 {
        found.push("placeholder email address");
    }
    let bytes = lower.as_bytes();
    let phone = lower.match_indices("555-01").any(|(p, _)| {
        bytes.get(p + 6).is_some_and(u8::is_ascii_digit)
            && bytes.get(p + 7).is_some_and(u8::is_ascii_digit)
    }) || lower.contains("07700 900")
        || lower.contains("000-000-0000");
    if phone {
        found.push("placeholder phone number");
    }
    if ["123 main st", "1234 street address", "city, state 12345"]
        .iter()
        .any(|p| lower.contains(p))
    {
        found.push("placeholder postal address");
    }
    if [
        "@yourhandle",
        "@username",
        "facebook.com/yourpage",
        "linkedin.com/company/yourcompany",
    ]
    .iter()
    .any(|p| lower.contains(p))
    {
        found.push("placeholder social handle");
    }
    if !found.is_empty() {
        warn(
            out,
            CONTENT,
            "CONTENT_PLACEHOLDER_CONTACT",
            format!("Placeholder contact details: {}", found.join(", ")),
            url,
            true,
        );
    }
}

/// Camera-default alt text such as DSC_0001 or IMG_1234.jpg.
fn camera_alt(alt: &str) -> bool {
    let mut base = alt.trim().to_ascii_uppercase();
    for ext in [".JPG", ".JPEG", ".PNG", ".GIF", ".WEBP"] {
        if let Some(stripped) = base.strip_suffix(ext) {
            base = stripped.to_string();
            break;
        }
    }
    let prefix_len = base.chars().take_while(|c| c.is_ascii_alphabetic()).count();
    let (prefix, rest) = base.split_at(prefix_len);
    let digits = rest.trim_start_matches(['_', '-']);
    const PREFIXES: &[&str] = &["DSC", "DSCN", "DSCF", "IMG", "IMGP", "PICT", "DCIM", "P"];
    PREFIXES.contains(&prefix) && digits.len() >= 3 && digits.bytes().all(|b| b.is_ascii_digit())
}

fn placeholder_media(ctx: &Ctx<'_>, url: Option<&str>, out: &mut Vec<Finding>) {
    let mut hits: Vec<String> = Vec::new();
    for (_, img) in ctx.doc.opens("img") {
        let lazy = ["data-src", "data-lazy-src", "data-original"]
            .iter()
            .any(|a| img.has_attr(a));
        let src = img.attr("src").unwrap_or("").to_ascii_lowercase();
        let placeholder_src = PLACEHOLDER_IMAGE_HOSTS.iter().any(|h| src.contains(h))
            || src.contains("source.unsplash.com/random")
            || src.contains("placeholder");
        if placeholder_src && !lazy {
            hits.push(format!("image source {src}"));
        }
        if let Some(alt) = img.attr("alt") {
            if camera_alt(alt) {
                hits.push(format!("camera-default alt text \"{alt}\""));
            }
        }
    }
    if !hits.is_empty() {
        warn(
            out,
            CONTENT,
            "CONTENT_PLACEHOLDER_MEDIA",
            format!(
                "{} placeholder image(s): {}",
                hits.len(),
                hits.iter().take(3).cloned().collect::<Vec<_>>().join("; ")
            ),
            url,
            true,
        );
    }
}

fn unrendered_markup(visible: &str, url: Option<&str>, out: &mut Vec<Finding>) {
    let mut found: Vec<&str> = Vec::new();
    let parts: Vec<&str> = visible.split("**").collect();
    if parts.len() >= 3
        && parts
            .iter()
            .enumerate()
            .any(|(i, seg)| i % 2 == 1 && i + 1 < parts.len() && !seg.trim().is_empty())
    {
        found.push("literal **bold** markdown");
    }
    if visible.contains("](http") || visible.contains("](/") {
        found.push("literal markdown link");
    }
    let chars: Vec<char> = visible.chars().collect();
    let tag_like = chars.iter().enumerate().any(|(i, c)| {
        if *c != '<' {
            return false;
        }
        let next = chars.get(i + 1).copied().unwrap_or(' ');
        let after = if next == '/' {
            chars.get(i + 2).copied().unwrap_or(' ')
        } else {
            next
        };
        after.is_ascii_alphabetic() && chars[i..].iter().take(40).any(|&x| x == '>')
    });
    if tag_like {
        found.push("visible HTML tag text");
    }
    if visible.contains("&nbsp;") {
        found.push("double-encoded entity (&nbsp;)");
    }
    if !found.is_empty() {
        warn(
            out,
            CONTENT,
            "CONTENT_UNRENDERED_MARKUP",
            format!("Unrendered markup in visible text: {}", found.join(", ")),
            url,
            true,
        );
    }
}

fn mojibake(visible: &str, url: Option<&str>, out: &mut Vec<Finding>) {
    let chars: Vec<char> = visible.chars().collect();
    let mut count = chars
        .windows(2)
        .filter(|w| {
            (w[0] == 'Ã' && ('\u{80}'..='\u{bf}').contains(&w[1]))
                || (w[0] == 'Â' && ('\u{a0}'..='\u{bf}').contains(&w[1]))
                || (w[0] == 'â' && w[1] == '€')
        })
        .count();
    count += chars.iter().filter(|c| **c == '\u{fffd}').count();
    count += visible.matches("&nbsp;").count();
    if count > 0 {
        warn(
            out,
            CONTENT,
            "CONTENT_MOJIBAKE",
            format!("{count} encoding corruption sequence(s) in the copy"),
            url,
            true,
        );
    }
}

fn typography(ctx: &Ctx<'_>, url: Option<&str>, out: &mut Vec<Finding>) {
    let mut double_spaces = 0usize;
    let mut space_before_punct = 0usize;
    let mut double_hyphens = 0usize;
    let mut straight_quotes = false;
    let mut curly_quotes = false;
    for chunk in ctx.doc.prose_chunks() {
        for line in chunk.split('\n').map(str::trim).filter(|l| !l.is_empty()) {
            double_spaces += line.matches("  ").count();
            space_before_punct += [" ,", " .", " ;", " :", " !", " ?"]
                .iter()
                .map(|p| line.matches(p).count())
                .sum::<usize>();
            double_hyphens += line.matches("--").count();
            straight_quotes |= line.contains('"');
            curly_quotes |= line.contains('\u{201c}') || line.contains('\u{201d}');
        }
    }
    let mut issues = Vec::new();
    if double_spaces > 0 {
        issues.push(format!("{double_spaces} double space(s)"));
    }
    if space_before_punct > 0 {
        issues.push(format!("{space_before_punct} space(s) before punctuation"));
    }
    if double_hyphens > 0 {
        issues.push(format!("{double_hyphens} double hyphen(s) used as a dash"));
    }
    if straight_quotes && curly_quotes {
        issues.push("mixed straight and curly quotes".to_string());
    }
    if !issues.is_empty() {
        warn(
            out,
            CONTENT,
            "CONTENT_TYPOGRAPHY",
            format!("Typographic issues: {}", issues.join(", ")),
            url,
            false,
        );
    }
}

fn misspellings(
    ctx: &Ctx<'_>,
    visible: &str,
    blocks: &[String],
    url: Option<&str>,
    out: &mut Vec<Finding>,
) {
    if ctx
        .page
        .analysis
        .lang
        .as_deref()
        .is_some_and(|l| !l.to_ascii_lowercase().starts_with("en"))
    {
        return;
    }
    let words = text::words_lower(visible);
    let mut hits: Vec<String> = Vec::new();
    for w in &words {
        if let Some((bad, fix)) = MISSPELLINGS.iter().find(|(bad, _)| *bad == w.as_str()) {
            hits.push(format!("{bad} -> {fix}"));
        }
    }
    // A repeat inside one block is a doubled word. A repeat across two blocks (two list items or
    // table cells that happen to end and start with the same word) is not.
    for block in blocks {
        let block_words = text::words_lower(block);
        for pair in block_words.windows(2) {
            let (a, b) = (&pair[0], &pair[1]);
            if a == b && a.chars().count() >= 3 && a != "that" && a != "had" {
                hits.push(format!("doubled \"{a} {a}\""));
            }
        }
    }
    if hits.is_empty() {
        return;
    }
    // Errors in the title, description or a heading are visible in results and count against the
    // page; errors in body copy are advisory.
    let prominent = [
        ctx.page.analysis.title.as_str(),
        ctx.page.analysis.meta_description.as_str(),
    ]
    .iter()
    .map(|s| text::words_lower(s))
    .chain(
        ctx.doc
            .headings()
            .iter()
            .map(|h| text::words_lower(&h.text)),
    )
    .any(|ws| {
        ws.iter()
            .any(|w| MISSPELLINGS.iter().any(|(bad, _)| *bad == w.as_str()))
    });
    warn(
        out,
        CONTENT,
        "CONTENT_COMMON_MISSPELLING",
        format!(
            "Misspelled or doubled words: {}",
            hits.iter().take(5).cloned().collect::<Vec<_>>().join("; ")
        ),
        url,
        prominent,
    );
}

/// The year, and the month if one is named, of a dated claim within a short window of words.
fn claim_date(words: &[String], start: usize, span: usize) -> Option<(i32, Option<u32>)> {
    let end = (start + span).min(words.len());
    let window = words.get(start..end)?;
    let year = window
        .iter()
        .find_map(|w| w.parse::<i32>().ok().filter(|y| (1990..=2100).contains(y)))?;
    let month = window.iter().find_map(|w| text::month_number(w));
    Some((year, month))
}

fn stale_dated_copy(ctx: &Ctx<'_>, visible: &str, url: Option<&str>, out: &mut Vec<Finding>) {
    if ctx.noindex {
        return;
    }
    let path = text::path_lower(&ctx.page.url);
    let title = ctx.page.analysis.title.to_ascii_lowercase();
    if ["/archive/", "/past-events/"]
        .iter()
        .any(|p| path.contains(p))
        || title.contains("recap")
        || title.contains("year in review")
    {
        return;
    }
    let words: Vec<String> = visible
        .split_whitespace()
        .map(|w| {
            w.trim_matches(|c: char| !c.is_alphanumeric())
                .to_ascii_lowercase()
        })
        .collect();
    let today = ctx.today;
    let mut expired: Vec<String> = Vec::new();
    for i in 0..words.len().saturating_sub(1) {
        let (a, b) = (words[i].as_str(), words[i + 1].as_str());
        if !EXPIRY_PAIRS.iter().any(|(x, y)| *x == a && *y == b) {
            continue;
        }
        let Some((year, month)) = claim_date(&words, i + 2, DATE_WINDOW) else {
            continue;
        };
        let passed = match month {
            Some(m) => (year, m) < (today.0, today.1),
            None => year < today.0,
        };
        if passed {
            expired.push(format!("{a} {b} {year}"));
        }
    }
    if !expired.is_empty() {
        warn(
            out,
            CONTENT,
            "CONTENT_STALE_DATED_COPY",
            format!(
                "{} expired claim(s) in the copy: {}",
                expired.len(),
                expired
                    .iter()
                    .take(3)
                    .cloned()
                    .collect::<Vec<_>>()
                    .join("; ")
            ),
            url,
            true,
        );
    }
}

fn is_footer(tag: &html::Tag) -> bool {
    tag.name == "footer"
        || tag
            .attr("role")
            .is_some_and(|r| r.eq_ignore_ascii_case("contentinfo"))
        || tag.class().contains("footer")
        || tag.attr("id").is_some_and(|i| {
            i.to_ascii_lowercase().contains("footer") || i.eq_ignore_ascii_case("colophon")
        })
}

fn stale_footer(ctx: &Ctx<'_>, url: Option<&str>, out: &mut Vec<Finding>) {
    let Some((idx, _)) = ctx.doc.opens_all().into_iter().find(|(_, t)| is_footer(t)) else {
        return;
    };
    // `&copy;` is the usual spelling of the symbol in markup, so the text is decoded first.
    let footer = html::decode_entities(&ctx.doc.text_inside(idx));
    let lower = footer.to_ascii_lowercase();
    let Some(pos) = lower.find('©').or_else(|| lower.find("copyright")) else {
        return;
    };
    let window: String = footer.get(pos..).unwrap_or("").chars().take(60).collect();
    let newest = window
        .split(|c: char| !c.is_ascii_digit())
        .filter(|w| w.len() == 4)
        .filter_map(|w| w.parse::<i32>().ok())
        .filter(|y| (1990..=2100).contains(y))
        .max();
    if let Some(year) = newest {
        if year < ctx.today.0 {
            warn(
                out,
                CONTENT,
                "CONTENT_STALE_COPYRIGHT",
                format!("Footer copyright year {year} is behind {}", ctx.today.0),
                url,
                true,
            );
        }
    }
}

/// The publication year in a JSON-LD block's datePublished value.
fn published_year(raw: &str) -> Option<i32> {
    let at = raw.find("datePublished")? + "datePublished".len();
    let window: String = raw.get(at..)?.chars().take(40).collect();
    let bytes = window.as_bytes();
    bytes.windows(4).find_map(|w| {
        let s = std::str::from_utf8(w).ok()?;
        if !w.iter().all(u8::is_ascii_digit) {
            return None;
        }
        s.parse::<i32>().ok().filter(|y| (1990..=2100).contains(y))
    })
}

/// A year segment in the URL path, such as /blog/2024/03/post.
fn url_year(url: &str) -> Option<i32> {
    url::Url::parse(url).ok()?.path_segments()?.find_map(|seg| {
        (seg.len() == 4 && seg.bytes().all(|b| b.is_ascii_digit()))
            .then(|| seg.parse::<i32>().ok())
            .flatten()
            .filter(|y| (1990..=2100).contains(y))
    })
}

fn date_agreement(ctx: &Ctx<'_>, url: Option<&str>, out: &mut Vec<Finding>) {
    let schema_year = ctx
        .page
        .analysis
        .json_ld
        .iter()
        .find_map(|b| published_year(&b.raw));
    let path_year = url_year(&ctx.page.url);
    if let (Some(s), Some(p)) = (schema_year, path_year) {
        if s != p {
            warn(
                out,
                CONTENT,
                "CONTENT_DATE_AGREEMENT",
                format!("URL year {p} differs from the schema datePublished year {s}"),
                url,
                true,
            );
        }
    }
}

fn freshness(ctx: &Ctx<'_>, url: Option<&str>, out: &mut Vec<Finding>) {
    let page = ctx.page;
    let header = crate::seo_rules::header_of(&page.headers, "last-modified").is_some();
    let schema = page
        .analysis
        .json_ld
        .iter()
        .any(|b| b.raw.contains("datePublished") || b.raw.contains("dateModified"));
    let time = ctx
        .doc
        .opens("time")
        .iter()
        .any(|(_, t)| t.has_attr("datetime"));
    let og = page.analysis.og.contains_key("article:published_time")
        || page.analysis.og.contains_key("article:modified_time");
    if !(header || schema || time || og) {
        warn(
            out,
            CONTENT,
            "CONTENT_FRESHNESS",
            "No freshness signals (Last-Modified, schema dates, time elements or article dates)",
            url,
            false,
        );
    }
}

fn author_info(ctx: &Ctx<'_>, url: Option<&str>, out: &mut Vec<Finding>) {
    if !ctx.article {
        return;
    }
    let page = ctx.page;
    let schema = page
        .analysis
        .json_ld
        .iter()
        .any(|b| b.raw.contains("\"author\""));
    let link = ctx.doc.opens("a").iter().any(|(_, t)| t.rel_has("author"));
    let og = page.analysis.og.contains_key("article:author");
    let byline = ctx.doc.opens_all().iter().any(|(_, t)| {
        let class = t.class();
        class.contains("author") || class.contains("byline")
    });
    if !(schema || link || og || byline) {
        warn(
            out,
            CONTENT,
            "CONTENT_AUTHOR_INFO",
            "No author information on this article",
            url,
            false,
        );
    }
}

/// A call to action on a commercial page: an anchor styled as a button, or any link inside a
/// button, outside the site chrome. Returns the hrefs of those calls to action.
fn prominent_calls(ctx: &Ctx<'_>) -> Vec<String> {
    let mut chrome = 0usize;
    let mut button = 0usize;
    let mut hrefs = Vec::new();
    for t in &ctx.doc.tokens {
        match t {
            Token::Open(tag) => match tag.name.as_str() {
                "header" | "nav" | "footer" | "aside" if !tag.self_closing => chrome += 1,
                "button" if !tag.self_closing => button += 1,
                "a" => {
                    let class = tag.class();
                    let styled = ["btn", "button", "cta"].iter().any(|c| class.contains(c))
                        || tag.attr("role") == Some("button");
                    if (styled || button > 0) && chrome == 0 {
                        if let Some(href) = tag.attr("href") {
                            hrefs.push(href.to_string());
                        }
                    }
                }
                _ => {}
            },
            Token::Close(tag) => match tag.name.as_str() {
                "header" | "nav" | "footer" | "aside" => chrome = chrome.saturating_sub(1),
                "button" => button = button.saturating_sub(1),
                _ => {}
            },
            Token::Text(_) => {}
        }
    }
    hrefs
}

fn conversion_path(ctx: &Ctx<'_>, url: Option<&str>, out: &mut Vec<Finding>) {
    let path = text::path_lower(&ctx.page.url);
    const MONEY: &[&str] = &[
        "pricing",
        "prices",
        "plans",
        "packages",
        "solutions",
        "service",
        "services",
        "product",
        "products",
    ];
    const NOT_MONEY: &[&str] = &[
        "/blog",
        "/news",
        "/articles",
        "/docs",
        "/help",
        "/support",
        "/learn",
        "/guides",
        "/changelog",
        "/case-studies",
    ];
    let money_path = path.split('/').any(|s| MONEY.contains(&s));
    let schema_money = ctx.page.analysis.json_ld.iter().any(|b| {
        ["Product", "Offer", "AggregateOffer", "Service"]
            .iter()
            .any(|t| b.type_name.contains(t))
    });
    if !(money_path || schema_money) || ctx.article || NOT_MONEY.iter().any(|p| path.contains(p)) {
        return;
    }
    let ctas = prominent_calls(ctx);
    if ctas.is_empty() {
        return;
    }
    let page_host = text::host_lower(&ctx.page.url);
    let has_form = ctx.doc.opens("form").iter().any(|(_, f)| {
        !f.attr("role").is_some_and(|r| r == "search")
            && !f.attr("action").is_some_and(|a| a.contains("search"))
    });
    let contact_link = ctx.doc.opens("a").iter().any(|(_, a)| {
        a.attr("href").is_some_and(|h| {
            let l = h.trim().to_ascii_lowercase();
            l.starts_with("mailto:") || l.starts_with("tel:")
        })
    });
    let onsite_target = ctx.doc.opens("a").iter().any(|(_, a)| {
        a.attr("href").is_some_and(|h| {
            let l = h.to_ascii_lowercase();
            [
                "contact", "book", "demo", "quote", "checkout", "cart", "signup", "sign-up",
                "trial",
            ]
            .iter()
            .any(|w| l.contains(w))
                && crawl_plan::resolve(&ctx.page.url, h)
                    .is_some_and(|abs| text::host_lower(&abs) == page_host)
        })
    });
    let resolved: Vec<String> = ctas
        .iter()
        .filter_map(|h| crawl_plan::resolve(&ctx.page.url, h))
        .map(|abs| text::host_lower(&abs))
        .collect();
    let onsite_cta = resolved.iter().any(|h| *h == page_host) || resolved.is_empty();
    if has_form || contact_link || onsite_target || onsite_cta {
        return;
    }
    let host_in = |list: &[&str]| {
        resolved.iter().all(|h| {
            list.iter()
                .any(|d| h == *d || h.ends_with(&format!(".{d}")))
        })
    };
    if host_in(SOCIAL_HOSTS) {
        warn(
            out,
            CONTENT,
            "CONTENT_CONVERSION_PATH",
            format!(
                "Every prominent call to action ({}) leaves the site for a social profile",
                resolved.len()
            ),
            url,
            true,
        );
    } else if host_in(BOOKING_HOSTS) {
        warn(
            out,
            CONTENT,
            "CONTENT_CONVERSION_PATH",
            format!(
                "The only conversion path is off-site, to a booking or checkout tool ({})",
                resolved
                    .iter()
                    .take(3)
                    .cloned()
                    .collect::<Vec<_>>()
                    .join(", ")
            ),
            url,
            false,
        );
    }
}

/// Visible copy cut mid-word by a length limit: the title or description ends in an ellipsis
/// that is glued to a letter, and a longer version of the same text appears on the page.
fn truncation(ctx: &Ctx<'_>, visible: &str, url: Option<&str>, out: &mut Vec<Finding>) {
    if ctx.noindex {
        return;
    }
    let fields = [
        ("title", ctx.page.analysis.title.trim(), 50..=70),
        (
            "description",
            ctx.page.analysis.meta_description.trim(),
            110..=170,
        ),
    ];
    let hay = visible.to_lowercase();
    let mut cut: Vec<&str> = Vec::new();
    for (name, value, round) in fields {
        let stem = value
            .strip_suffix("...")
            .or_else(|| value.strip_suffix('\u{2026}'));
        let Some(stem) = stem else {
            continue;
        };
        let needle = stem.trim_end().to_lowercase();
        if needle.is_empty() {
            continue;
        }
        let glued = stem.chars().last().is_some_and(char::is_alphanumeric);
        let longer = contains_longer(&hay, &needle);
        if longer || (glued && round.contains(&value.chars().count())) {
            cut.push(name);
        }
    }
    if !cut.is_empty() {
        warn(
            out,
            CONTENT,
            "CONTENT_TRUNCATION",
            format!("Truncated copy in the {}", cut.join(" and ")),
            url,
            true,
        );
    }
}

/// Whether `needle` occurs in `hay` followed directly by a letter or digit.
fn contains_longer(hay: &str, needle: &str) -> bool {
    let mut from = 0usize;
    while let Some(p) = hay.get(from..).and_then(|s| s.find(needle)) {
        let end = from + p + needle.len();
        if hay
            .get(end..)
            .and_then(|s| s.chars().next())
            .is_some_and(char::is_alphanumeric)
        {
            return true;
        }
        from = end;
        if from >= hay.len() {
            break;
        }
    }
    false
}

#[cfg(test)]
mod tests {
    use super::super::page_checks;
    use super::super::tests::{codes, healthy_body, inputs, test_page};
    use super::*;

    fn run_on(url: &str, html: &str) -> std::collections::BTreeSet<&'static str> {
        let page = test_page(url, html);
        let site = inputs("https://example.com/", vec![page.clone()]);
        codes(&page_checks(&site, &page, false))
    }

    fn body_with(extra: &str) -> String {
        healthy_body(extra)
    }

    #[test]
    fn placeholder_text_and_title() {
        let found = run_on(
            "https://example.com/page",
            &body_with("<p>Contact {{ name }} today</p>"),
        );
        assert!(found.contains("CONTENT_PLACEHOLDER_TEXT"));
        assert!(!run_on("https://example.com/page", &body_with(""))
            .contains("CONTENT_PLACEHOLDER_TEXT"));
        let title = "<!DOCTYPE html><html><head><title>undefined | Acme Widgets Shop Online</title></head><body><h1>x</h1></body></html>";
        assert!(run_on("https://example.com/page", title).contains("CONTENT_PLACEHOLDER_TITLE"));
    }

    #[test]
    fn placeholder_contact_skips_docs() {
        let body = body_with("<p>Mail info@example.com or call (212) 555-0123</p>");
        assert!(
            run_on("https://example.com/contact", &body).contains("CONTENT_PLACEHOLDER_CONTACT")
        );
        assert!(!run_on("https://example.com/docs/setup", &body)
            .contains("CONTENT_PLACEHOLDER_CONTACT"));
        assert!(placeholder_email("ana@example.com."));
        assert!(!placeholder_email("ana@example.com.au"));
    }

    #[test]
    fn placeholder_media_sources_and_alt() {
        let html = body_with("<img src=\"https://via.placeholder.com/300\" alt=\"Product\"><img src=\"/a.jpg\" alt=\"DSC_0001\">");
        assert!(run_on("https://example.com/page", &html).contains("CONTENT_PLACEHOLDER_MEDIA"));
        assert!(camera_alt("IMG_1234.jpg"));
        assert!(!camera_alt("A red bicycle"));
    }

    #[test]
    fn unrendered_markdown_and_entities() {
        let html = body_with("<p>This is **bold** text and [a link](https://x.test)</p>");
        assert!(run_on("https://example.com/page", &html).contains("CONTENT_UNRENDERED_MARKUP"));
        let entity = body_with("<p>Price &amp;nbsp; here</p>");
        assert!(run_on("https://example.com/page", &entity).contains("CONTENT_UNRENDERED_MARKUP"));
    }

    #[test]
    fn mojibake_detected() {
        let html = body_with("<p>Itâ€™s fine and cafÃ© too</p>");
        assert!(run_on("https://example.com/page", &html).contains("CONTENT_MOJIBAKE"));
        assert!(
            !run_on("https://example.com/page", &body_with("<p>clean café</p>"))
                .contains("CONTENT_MOJIBAKE")
        );
    }

    #[test]
    fn typography_is_advisory() {
        let html = body_with("<p>Hello  world , really -- yes</p>");
        let page = test_page("https://example.com/page", &html);
        let site = inputs("https://example.com/", vec![page.clone()]);
        let found = page_checks(&site, &page, false);
        let typo = found.iter().find(|f| f.code == "CONTENT_TYPOGRAPHY");
        assert!(typo.is_some_and(|f| !f.penalized));
    }

    #[test]
    fn doubled_word_across_a_block_boundary_is_not_a_doubled_word() {
        // Two related-guide titles that end and start with "winter" are two list items.
        let items = body_with("<ul><li>Winter sowing</li><li>Winter care</li></ul>");
        assert!(!run_on("https://example.com/page", &items).contains("CONTENT_COMMON_MISSPELLING"));
        let cells = body_with("<table><tr><td>the winter</td><td>winter</td></tr></table>");
        assert!(!run_on("https://example.com/page", &cells).contains("CONTENT_COMMON_MISSPELLING"));
        // Inside one block it is still a doubled word.
        let inline = body_with("<p>We kept the winter winter sowing.</p>");
        assert!(run_on("https://example.com/page", &inline).contains("CONTENT_COMMON_MISSPELLING"));
    }

    #[test]
    fn misspelling_detected() {
        let html = body_with("<p>We will recieve the parcel.</p>");
        assert!(run_on("https://example.com/page", &html).contains("CONTENT_COMMON_MISSPELLING"));
    }

    #[test]
    fn stale_dated_copy_flags_past_launch_promise() {
        let html = body_with("<p>Our new course is coming in 2019 to everyone.</p>");
        assert!(run_on("https://example.com/page", &html).contains("CONTENT_STALE_DATED_COPY"));
        let retro = body_with("<p>In 2019 we launched the first course.</p>");
        assert!(!run_on("https://example.com/page", &retro).contains("CONTENT_STALE_DATED_COPY"));
    }

    #[test]
    fn stale_footer_year() {
        let html = body_with("<footer>© 2015 Acme</footer>");
        assert!(run_on("https://example.com/page", &html).contains("CONTENT_STALE_COPYRIGHT"));
    }

    #[test]
    fn date_agreement_url_vs_schema() {
        let html = body_with(
            "<script type=\"application/ld+json\">{\"@type\":\"Article\",\"datePublished\":\"2019-04-02\"}</script>",
        );
        assert!(
            run_on("https://example.com/blog/2024/post", &html).contains("CONTENT_DATE_AGREEMENT")
        );
    }

    #[test]
    fn freshness_and_author_on_articles() {
        let bare = run_on("https://example.com/page", &body_with(""));
        assert!(bare.contains("CONTENT_FRESHNESS"));
        let article = "<!DOCTYPE html><html><head><meta property=\"og:type\" content=\"article\"></head><body><h1>Article title for testing</h1><p>text</p></body></html>";
        assert!(run_on("https://example.com/blog/post", article).contains("CONTENT_AUTHOR_INFO"));
    }

    #[test]
    fn conversion_path_social_only_on_pricing_page() {
        let html = body_with("<a class=\"btn\" href=\"https://www.linkedin.com/in/x\">Buy</a>");
        assert!(run_on("https://example.com/pricing", &html).contains("CONTENT_CONVERSION_PATH"));
        let with_form = body_with(
            "<form><input></form><a class=\"btn\" href=\"https://www.linkedin.com/in/x\">Buy</a>",
        );
        assert!(
            !run_on("https://example.com/pricing", &with_form).contains("CONTENT_CONVERSION_PATH")
        );
    }

    #[test]
    fn truncated_title_with_longer_version_on_page() {
        let html = "<!DOCTYPE html><html><head><title>Introducing the new dashbo...</title></head><body><h1>Introducing the new dashboard</h1><p>Body text here</p></body></html>";
        assert!(run_on("https://example.com/page", html).contains("CONTENT_TRUNCATION"));
    }

    #[test]
    fn keyword_stuffing_flags_repeated_word() {
        let body =
            "widget ".repeat(40) + &"alpha beta gamma delta epsilon zeta eta theta ".repeat(10);
        let html = format!("<!DOCTYPE html><html><body><p>{body}</p></body></html>");
        assert!(run_on("https://example.com/page", &html).contains("CONTENT_KEYWORD_STUFFING"));
    }

    #[test]
    fn word_count_threshold() {
        assert!(run_on(
            "https://example.com/page",
            "<!DOCTYPE html><html><body><p>Tiny.</p></body></html>"
        )
        .contains("CONTENT_WORD_COUNT"));
    }
}
