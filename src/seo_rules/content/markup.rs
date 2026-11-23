//! Per-page structure checks: headings, nesting, meta placement, text-to-markup ratio, article
//! link density, inline hidden text, development hosts and the response Content-Type.

use std::collections::{BTreeMap, HashSet};

use super::html::{self, Token};
use super::{text, warn, Ctx, CONTENT};
use crate::seo_audit::Finding;
use crate::seo_rules::header_of;

/// Class names that mark a deliberately visually hidden, screen-reader-only element.
const SCREEN_READER_CLASSES: &[&str] = &["sr-only", "visually-hidden", "screen-reader-text"];
/// Elements that may hold a booking or checkout hidden-link cluster; counted as hidden links.
const DEPRECATED: &[&str] = &["center", "font", "marquee", "blink", "strike"];
/// Shortest hidden block that is reported: the incumbent's bar (seomator content-hidden-text).
const HIDDEN_MIN_CHARS: usize = 80;
/// Preview and tunnel domains that are not production hosts.
const PREVIEW_DOMAINS: &[&str] = &[
    "vercel.app",
    "netlify.app",
    "pages.dev",
    "ngrok.io",
    "ngrok-free.app",
    "ngrok.app",
];

/// The Content-Type header must match the file type the URL names (CSS, JS, images, ...).
pub(super) fn mime_type(ctx: &Ctx<'_>, out: &mut Vec<Finding>) {
    let path = text::path_lower(&ctx.page.url);
    let file = path.rsplit('/').next().unwrap_or("");
    let ext = file.rsplit_once('.').map_or("", |(_, e)| e);
    let expected: &[&str] = match ext {
        "css" => &["text/css"],
        "js" | "mjs" => &["javascript", "ecmascript"],
        "json" => &["application/json", "text/json"],
        "xml" => &["xml"],
        "svg" => &["image/svg+xml"],
        "png" => &["image/png"],
        "jpg" | "jpeg" => &["image/jpeg"],
        "gif" => &["image/gif"],
        "webp" => &["image/webp"],
        "avif" => &["image/avif"],
        "pdf" => &["application/pdf"],
        "txt" => &["text/plain"],
        "html" | "htm" => &["text/html", "application/xhtml+xml"],
        _ => return,
    };
    let Some(content_type) = header_of(&ctx.page.headers, "content-type") else {
        return;
    };
    let mime = content_type
        .split(';')
        .next()
        .unwrap_or("")
        .trim()
        .to_ascii_lowercase();
    if !expected.iter().any(|e| mime.contains(e)) {
        warn(
            out,
            CONTENT,
            "CONTENT_MIME_TYPE",
            format!(
                "Served as {mime} but the URL extension .{ext} expects {}",
                expected[0]
            ),
            Some(ctx.page.url.as_str()),
            true,
        );
    }
}

/// Per-page structure checks for an HTML page with a body.
pub(super) fn run(ctx: &Ctx<'_>, out: &mut Vec<Finding>) {
    let url = Some(ctx.page.url.as_str());
    headings(ctx, url, out);
    title_relations(ctx, url, out);
    broken_html(ctx, url, out);
    meta_in_body(ctx, url, out);
    text_ratio(ctx, url, out);
    article_links(ctx, url, out);
    hidden_text(ctx, url, out);
    dev_leakage(ctx, url, out);
}

fn headings(ctx: &Ctx<'_>, url: Option<&str>, out: &mut Vec<Finding>) {
    let hs = ctx.doc.headings();

    let mut previous = 0u8;
    let mut skips = Vec::new();
    for h in &hs {
        if previous > 0 && h.level > previous + 1 {
            skips.push(format!("h{previous} to h{}", h.level));
        }
        previous = h.level;
    }
    if !skips.is_empty() {
        warn(
            out,
            CONTENT,
            "CONTENT_HEADING_HIERARCHY",
            format!("Skipped heading levels: {}", skips.join(", ")),
            url,
            true,
        );
    }

    let empty = hs.iter().filter(|h| !h.hidden && h.text.is_empty()).count();
    if empty > 0 {
        warn(
            out,
            CONTENT,
            "CONTENT_HEADING_EMPTY",
            format!("{empty} empty heading(s)"),
            url,
            true,
        );
    }

    let odd_length = hs
        .iter()
        .filter(|h| !h.text.is_empty())
        .filter(|h| !(10..=70).contains(&h.text.chars().count()))
        .count();
    if odd_length > 0 {
        warn(
            out,
            CONTENT,
            "CONTENT_HEADING_LENGTH",
            format!("{odd_length} heading(s) outside 10-70 characters"),
            url,
            true,
        );
    }

    let mut counts: BTreeMap<String, usize> = BTreeMap::new();
    for h in hs.iter().filter(|h| !h.text.is_empty()) {
        *counts.entry(h.text.to_lowercase()).or_insert(0) += 1;
    }
    let repeated = counts.values().filter(|n| **n > 1).count();
    if repeated > 0 {
        warn(
            out,
            CONTENT,
            "CONTENT_HEADING_UNIQUE",
            format!("{repeated} heading text(s) repeated on the page"),
            url,
            true,
        );
    }
}

/// Words of a title or heading that carry meaning (3+ letters, not function words).
fn content_words(s: &str) -> HashSet<String> {
    text::words_lower(s)
        .into_iter()
        .filter(|w| w.chars().count() >= 3 && !text::is_stopword(w))
        .collect()
}

fn title_relations(ctx: &Ctx<'_>, url: Option<&str>, out: &mut Vec<Finding>) {
    let title = html::collapse(ctx.page.analysis.title.trim());
    let description = html::collapse(ctx.page.analysis.meta_description.trim());
    let hs = ctx.doc.headings();
    let h1: Vec<&html::Heading> = hs
        .iter()
        .filter(|h| h.level == 1 && !h.text.is_empty())
        .collect();

    if h1.len() == 1 && !title.is_empty() && title.eq_ignore_ascii_case(&h1[0].text) {
        warn(
            out,
            CONTENT,
            "CONTENT_TITLE_SAME_H1",
            "Title and H1 are identical",
            url,
            false,
        );
    }
    if !title.is_empty() && title.eq_ignore_ascii_case(&description) {
        warn(
            out,
            CONTENT,
            "CONTENT_TITLE_SAME_DESCRIPTION",
            "Title and meta description are identical",
            url,
            false,
        );
    }
    if h1.len() == 1 && !title.is_empty() {
        let title_words = content_words(&title);
        let heading_words = content_words(&h1[0].text);
        if !title_words.is_empty()
            && !heading_words.is_empty()
            && title_words.is_disjoint(&heading_words)
        {
            warn(
                out,
                CONTENT,
                "CONTENT_H1_TITLE_ALIGNMENT",
                "Title and H1 share no meaningful word; the page names two topics",
                url,
                false,
            );
        }
    }
}

fn broken_html(ctx: &Ctx<'_>, url: Option<&str>, out: &mut Vec<Finding>) {
    let mut issues = Vec::new();
    let nested_links = ctx.doc.nested_pairs("a", "a");
    if nested_links > 0 {
        issues.push(format!("{nested_links} nested <a> tag(s)"));
    }
    let button_link = ctx.doc.nested_pairs("a", "button") + ctx.doc.nested_pairs("button", "a");
    if button_link > 0 {
        issues.push(format!(
            "{button_link} button inside link or link inside button"
        ));
    }
    let nested_forms = ctx.doc.nested_pairs("form", "form");
    if nested_forms > 0 {
        issues.push(format!("{nested_forms} nested form(s)"));
    }
    if let Some(tag) = DEPRECATED.iter().find(|t| ctx.doc.count_opens(t) > 0) {
        issues.push(format!("deprecated <{tag}>"));
    }
    let misnested = ctx.doc.misnested_formatting();
    if !misnested.is_empty() {
        issues.push(format!(
            "{} mis-nested inline element(s): {}",
            misnested.len(),
            misnested
                .iter()
                .take(3)
                .cloned()
                .collect::<Vec<_>>()
                .join("; ")
        ));
    }
    if !issues.is_empty() {
        warn(
            out,
            CONTENT,
            "CONTENT_BROKEN_HTML",
            format!("HTML issues found: {}", issues.join("; ")),
            url,
            true,
        );
    }
}

fn meta_in_body(ctx: &Ctx<'_>, url: Option<&str>, out: &mut Vec<Finding>) {
    let stray = ctx
        .doc
        .opens("meta")
        .into_iter()
        .filter(|(idx, tag)| {
            ctx.doc.outside_head(*idx) && !tag.has_attr("itemprop") && !tag.has_attr("itemscope")
        })
        .count();
    if stray > 0 {
        warn(
            out,
            CONTENT,
            "CONTENT_META_IN_BODY",
            format!("{stray} meta tag(s) sit in the body, where they are ignored"),
            url,
            true,
        );
    }
}

fn text_ratio(ctx: &Ctx<'_>, url: Option<&str>, out: &mut Vec<Finding>) {
    let visible = ctx.doc.visible().len();
    let total = ctx.page.html.len().max(1);
    let ratio = visible as f64 / total as f64;
    if ratio < 0.10 {
        warn(
            out,
            CONTENT,
            "CONTENT_TEXT_HTML_RATIO",
            format!(
                "Text-to-HTML ratio is {:.0}% (aim for over 10%)",
                ratio * 100.0
            ),
            url,
            true,
        );
    }
}

fn article_links(ctx: &Ctx<'_>, url: Option<&str>, out: &mut Vec<Finding>) {
    if !ctx.article {
        return;
    }
    let words = ctx.page.analysis.word_count;
    let (band, min_internal, min_external) = if words < 800 {
        ("short", 1, 1)
    } else if words < 1500 {
        ("medium", 2, 2)
    } else {
        ("long", 3, 2)
    };
    let internal = ctx
        .page
        .analysis
        .links
        .iter()
        .filter(|l| l.internal)
        .count();
    let external = ctx
        .page
        .analysis
        .links
        .iter()
        .filter(|l| !l.internal)
        .count();
    if internal < min_internal {
        warn(
            out,
            CONTENT,
            "CONTENT_ARTICLE_LINKS",
            format!("{band} article has {internal} internal links (min {min_internal})"),
            url,
            true,
        );
    }
    if external < min_external {
        warn(
            out,
            CONTENT,
            "CONTENT_ARTICLE_LINKS",
            format!("{band} article has {external} external links (min {min_external})"),
            url,
            true,
        );
    }
}

/// Long text hidden with an inline style, used only when layout facts are missing. Stylesheet
/// classes are not read, so only the inline `style` attribute counts here.
fn hidden_text(ctx: &Ctx<'_>, url: Option<&str>, out: &mut Vec<Finding>) {
    // The layout engine's computed style is the better fact; inline styles are the fallback.
    if let Some(layout) = super::visual::layout_of(ctx) {
        super::visual::hidden_text(layout, url, out);
        return;
    }
    let mut elements = 0usize;
    let mut chars = 0usize;
    let mut links = 0usize;
    for (idx, tag) in ctx.doc.opens_all() {
        if !html::hides_inline(&tag.style()) {
            continue;
        }
        let class = tag.class();
        if tag.has_attr("hidden")
            || tag.attr("aria-hidden") == Some("true")
            || SCREEN_READER_CLASSES.iter().any(|c| class.contains(c))
        {
            continue;
        }
        let text_len = ctx.doc.text_inside(idx).chars().count();
        if text_len < HIDDEN_MIN_CHARS {
            continue;
        }
        elements += 1;
        chars += text_len;
        links += ctx
            .doc
            .inner(idx)
            .iter()
            .filter(|t| matches!(t, Token::Open(a) if a.name == "a"))
            .count();
    }
    if elements == 0 {
        return;
    }
    let message = format!(
        "{elements} hidden element(s) containing {chars} characters of text ({links} link(s))"
    );
    if links >= 10 {
        super::fail(out, CONTENT, "CONTENT_HIDDEN_TEXT", message, url, true);
    } else {
        warn(out, CONTENT, "CONTENT_HIDDEN_TEXT", message, url, true);
    }
}

/// Whether a URL host is a development, local or preview host.
fn dev_host(raw: &str) -> Option<String> {
    let parsed = url::Url::parse(raw.trim()).ok()?;
    if !matches!(parsed.scheme(), "http" | "https") {
        return None;
    }
    let host = parsed.host_str()?.to_ascii_lowercase();
    let local = host == "localhost"
        || host.ends_with(".localhost")
        || host.ends_with(".local")
        || host.ends_with(".test")
        || host.ends_with(".internal")
        || host == "127.0.0.1"
        || host == "[::1]"
        || (!host.contains('.') && !host.contains(':'))
        || host.starts_with("10.")
        || host.starts_with("192.168.")
        || host.starts_with("169.254.")
        || host
            .strip_prefix("172.")
            .and_then(|r| r.split('.').next())
            .and_then(|o| o.parse::<u8>().ok())
            .is_some_and(|o| (16..=31).contains(&o));
    let preview = PREVIEW_DOMAINS
        .iter()
        .any(|d| host == *d || host.ends_with(&format!(".{d}")));
    (local || preview).then_some(host)
}

/// Phrases a staging build leaves in the visible copy (lowercase match). Specific phrases only:
/// no generic words such as "test" or "dev" on their own.
const DEV_NOTES: &[&str] = &[
    "staging preview",
    "staging site",
    "remove before launch",
    "do not index",
    "test environment",
    "internal notes",
];

fn dev_leakage(ctx: &Ctx<'_>, url: Option<&str>, out: &mut Vec<Finding>) {
    let page_host = text::host_lower(&ctx.page.url);
    let mut hits: Vec<String> = Vec::new();
    if dev_host(&ctx.page.url).is_none() {
        for (_, tag) in ctx.doc.opens_all() {
            for attr in ["href", "src", "action"] {
                let Some(value) = tag.attr(attr) else {
                    continue;
                };
                if let Some(host) = dev_host(value) {
                    if host != page_host && !hits.contains(&host) {
                        hits.push(host);
                    }
                }
            }
        }
    }
    let visible = ctx.doc.visible().to_ascii_lowercase();
    let notes: Vec<&str> = DEV_NOTES
        .iter()
        .copied()
        .filter(|m| visible.contains(m))
        .collect();
    if !hits.is_empty() {
        warn(
            out,
            CONTENT,
            "CONTENT_DEV_LEAKAGE",
            format!(
                "{} development or preview host reference(s) on a production page: {}",
                hits.len(),
                hits.iter().take(3).cloned().collect::<Vec<_>>().join(", ")
            ),
            url,
            true,
        );
    }
    if !notes.is_empty() {
        // Heuristic: a phrase match on the copy, reported and never scored.
        warn(
            out,
            CONTENT,
            "CONTENT_DEV_LEAKAGE",
            format!(
                "Heuristic: a staging or build note appears in the visible copy: {}",
                notes.join(", ")
            ),
            url,
            false,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::super::page_checks;
    use super::super::tests::{codes, healthy_body, inputs, test_page, test_page_with};
    use super::*;

    fn run_on(html: &str) -> std::collections::BTreeSet<&'static str> {
        let page = test_page("https://example.com/page", html);
        let site = inputs("https://example.com/", vec![page.clone()]);
        codes(&page_checks(&site, &page, false))
    }

    #[test]
    fn skipped_heading_levels_and_empty_headings() {
        let skipped = run_on("<!DOCTYPE html><html><body><h1>One</h1><h3>Three</h3></body></html>");
        assert!(skipped.contains("CONTENT_HEADING_HIERARCHY"));
        let empty = run_on("<!DOCTYPE html><html><body><h1>One</h1><h2></h2></body></html>");
        assert!(empty.contains("CONTENT_HEADING_EMPTY"));
        let clean = run_on(&healthy_body(""));
        assert!(!clean.contains("CONTENT_HEADING_HIERARCHY"));
    }

    #[test]
    fn heading_length_and_repeats() {
        let page = run_on("<!DOCTYPE html><html><body><h1>Hi</h1><h2>Same heading text</h2><h2>Same heading text</h2></body></html>");
        assert!(page.contains("CONTENT_HEADING_LENGTH"));
        assert!(page.contains("CONTENT_HEADING_UNIQUE"));
    }

    #[test]
    fn title_same_as_h1_and_description() {
        let same = run_on("<!DOCTYPE html><html><head><title>Same Title Words Here For Test</title></head><body><h1>Same Title Words Here For Test</h1></body></html>");
        assert!(same.contains("CONTENT_TITLE_SAME_H1"));
        assert!(!run_on(&healthy_body("")).contains("CONTENT_TITLE_SAME_H1"));
    }

    #[test]
    fn nested_interactive_and_deprecated_elements() {
        let nested = run_on(
            "<!DOCTYPE html><html><body><a href=\"/x\"><a href=\"/y\">y</a></a></body></html>",
        );
        assert!(nested.contains("CONTENT_BROKEN_HTML"));
        let font = run_on("<!DOCTYPE html><html><body><font>old</font></body></html>");
        assert!(font.contains("CONTENT_BROKEN_HTML"));
    }

    #[test]
    fn meta_in_body_is_flagged_but_microdata_is_not() {
        let stray = run_on("<!DOCTYPE html><html><head></head><body><meta name=\"description\" content=\"x\"></body></html>");
        assert!(stray.contains("CONTENT_META_IN_BODY"));
        let micro = run_on("<!DOCTYPE html><html><head></head><body><meta itemprop=\"name\" content=\"x\"></body></html>");
        assert!(!micro.contains("CONTENT_META_IN_BODY"));
    }

    #[test]
    fn mime_type_mismatch_for_css_url() {
        let page = test_page_with(
            "https://example.com/site.css",
            200,
            "body{color:red}",
            vec![("Content-Type".into(), "text/html".into())],
        );
        let site = inputs("https://example.com/", vec![page.clone()]);
        assert!(codes(&page_checks(&site, &page, false)).contains("CONTENT_MIME_TYPE"));
        let ok = test_page_with(
            "https://example.com/site.css",
            200,
            "body{color:red}",
            vec![("Content-Type".into(), "text/css; charset=utf-8".into())],
        );
        let site = inputs("https://example.com/", vec![ok.clone()]);
        assert!(!codes(&page_checks(&site, &ok, false)).contains("CONTENT_MIME_TYPE"));
    }

    #[test]
    fn inline_hidden_long_text_and_hidden_links() {
        let long = "lorem words and more words here to make this long enough ".repeat(3);
        let hidden = run_on(&format!(
            "<!DOCTYPE html><html><body><div style=\"display: none\">{long}</div></body></html>"
        ));
        assert!(hidden.contains("CONTENT_HIDDEN_TEXT"));
        let sr = run_on(&format!(
            "<!DOCTYPE html><html><body><span class=\"sr-only\" style=\"position:absolute;left:-9999px\">{long}</span></body></html>"
        ));
        assert!(!sr.contains("CONTENT_HIDDEN_TEXT"));
    }

    #[test]
    fn development_hosts_are_flagged() {
        let dev = run_on("<!DOCTYPE html><html><body><a href=\"http://localhost:3000/api\">api</a></body></html>");
        assert!(dev.contains("CONTENT_DEV_LEAKAGE"));
        assert!(dev_host("https://app.vercel.app/x").is_some());
        assert!(dev_host("https://example.com/x").is_none());
        assert!(dev_host("http://192.168.1.5/x").is_some());
    }

    #[test]
    fn text_html_ratio_flags_markup_heavy_pages() {
        let heavy = format!(
            "<!DOCTYPE html><html><body><p>Short</p><div>{}</div></body></html>",
            "<span class=\"x\" data-a=\"1\" data-b=\"2\"></span>".repeat(200)
        );
        assert!(run_on(&heavy).contains("CONTENT_TEXT_HTML_RATIO"));
    }
}
