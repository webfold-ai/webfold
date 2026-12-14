//! Per-page checks. Each reads one page's own HTML and headers, so nothing here needs the rest
//! of the crawl. Cross-page checks live in `graph` and `site`.

use crate::crawl_plan::{normalize, resolve};
use crate::seo::{attr_in, SignalSeverity};
use crate::seo_audit::{CrawledPage, Finding};
use crate::seo_rules::{header_of, is_ok};

use super::graph::pagination;
use super::{
    canonical_url, header_noindex, is_html, is_noindex, path_only, push, query_of, scheme_host,
    tags, trim_fragment,
};

/// Googlebot reads the first 2 MB of an HTML document; the warning comes before that.
const HTML_WARN_BYTES: usize = 1024 * 1024;
const HTML_FAIL_BYTES: usize = 2 * 1024 * 1024;
/// Linked PDFs above this size are reported. A project choice; the incumbent states 10 MB.
const PDF_MAX_BYTES: u64 = 10 * 1024 * 1024;
/// Schema.org types that earn a rich result. A page carrying one of these should be indexable.
const RICH_RESULT_TYPES: [&str; 16] = [
    "Article",
    "NewsArticle",
    "BlogPosting",
    "Product",
    "Review",
    "Recipe",
    "Event",
    "FAQPage",
    "HowTo",
    "LocalBusiness",
    "Organization",
    "Person",
    "VideoObject",
    "BreadcrumbList",
    "WebSite",
    "SearchAction",
];
pub(super) fn page_checks(page: &CrawledPage) -> Vec<Finding> {
    let mut out = Vec::new();
    html_size(page, &mut out);
    pdf_size(page, &mut out);
    content_type(page, &mut out);
    empty_html(page, &mut out);
    form_get_password(page, &mut out);
    tag_ids(page, &mut out);
    consent_mode(page, &mut out);
    soft_404(page, &mut out);
    meta_refresh(page, &mut out);
    header_refresh(page, &mut out);
    js_redirect(page, &mut out);
    url_structure(page, &mut out);
    indexing(page, &mut out);
    canonical_checks(page, &mut out);
    canonical_invalid(page, &mut out);
    nosnippet(page, &mut out);
    pagination_checks(page, &mut out);
    out
}

/// A canonical that does not resolve to an http(s) URL (a script, a mail link, a bare scheme). A
/// relative path resolves against the page and is valid.
fn canonical_invalid(page: &CrawledPage, out: &mut Vec<Finding>) {
    if !is_ok(page) {
        return;
    }
    let Some(raw) = page
        .analysis
        .canonical
        .as_deref()
        .map(str::trim)
        .filter(|c| !c.is_empty())
    else {
        return;
    };
    let valid = resolve(&page.url, raw)
        .is_some_and(|c| c.starts_with("http://") || c.starts_with("https://"));
    if !valid {
        push(
            out,
            "CRAWL_CANONICAL_INVALID",
            SignalSeverity::Warn,
            true,
            Some(&page.url),
            format!("Canonical {raw} is not a valid http(s) URL"),
        );
    }
}

/// `nosnippet` in the robots meta or the X-Robots-Tag keeps search engines from showing a snippet.
fn nosnippet(page: &CrawledPage, out: &mut Vec<Finding>) {
    let in_meta = page.analysis.robots.as_deref().is_some_and(has_nosnippet);
    let in_header = page
        .headers
        .iter()
        .filter(|(k, _)| k.eq_ignore_ascii_case("x-robots-tag"))
        .any(|(_, v)| has_nosnippet(v));
    if in_meta || in_header {
        push(
            out,
            "CRAWL_NOSNIPPET",
            SignalSeverity::Warn,
            true,
            Some(&page.url),
            "Page sets nosnippet, so search results show no text snippet for it".to_string(),
        );
    }
}

/// Whether a robots directive list (comma, space or semicolon separated) has the `nosnippet` token.
fn has_nosnippet(directives: &str) -> bool {
    directives
        .split([',', ' ', ';'])
        .any(|d| d.trim().eq_ignore_ascii_case("nosnippet"))
}

fn html_size(page: &CrawledPage, out: &mut Vec<Finding>) {
    if !is_html(page) {
        return;
    }
    let kb = page.html.len() / 1024;
    if page.html.len() >= HTML_FAIL_BYTES {
        push(
            out,
            "CRAWL_HTML_SIZE",
            SignalSeverity::Fail,
            true,
            Some(&page.url),
            format!("HTML is {kb} KB, past the 2 MB Googlebot reads; the rest is ignored"),
        );
    } else if page.html.len() >= HTML_WARN_BYTES {
        push(
            out,
            "CRAWL_HTML_SIZE",
            SignalSeverity::Warn,
            true,
            Some(&page.url),
            format!("HTML is {kb} KB, approaching the 2 MB limit Googlebot reads"),
        );
    }
}

fn is_pdf(page: &CrawledPage) -> bool {
    path_only(&page.url).to_ascii_lowercase().ends_with(".pdf")
        || header_of(&page.headers, "content-type")
            .is_some_and(|ct| ct.to_ascii_lowercase().contains("application/pdf"))
}

/// Uses Content-Length only: the body is held as lossy text, so its length is not the file size.
fn pdf_size(page: &CrawledPage, out: &mut Vec<Finding>) {
    if !is_ok(page) || !is_pdf(page) {
        return;
    }
    let Some(bytes) =
        header_of(&page.headers, "content-length").and_then(|v| v.trim().parse::<u64>().ok())
    else {
        return;
    };
    if bytes > PDF_MAX_BYTES {
        push(
            out,
            "CRAWL_PDF_SIZE",
            SignalSeverity::Warn,
            true,
            Some(&page.url),
            format!("PDF is {} MB, over the 10 MB limit", bytes / (1024 * 1024)),
        );
    }
}

fn content_type(page: &CrawledPage, out: &mut Vec<Finding>) {
    if !is_ok(page) {
        return;
    }
    let Some(ct) = header_of(&page.headers, "content-type") else {
        push(
            out,
            "TECH_CONTENT_TYPE",
            SignalSeverity::Warn,
            true,
            Some(&page.url),
            "Response has no Content-Type header".to_string(),
        );
        return;
    };
    let body = page.html.trim_start();
    let declares_html = ct.to_ascii_lowercase().contains("text/html");
    if declares_html && (body.starts_with('{') || body.starts_with('[') || page.html.contains('\0'))
    {
        push(
            out,
            "TECH_CONTENT_TYPE",
            SignalSeverity::Warn,
            true,
            Some(&page.url),
            "Content-Type says text/html but the body is JSON or binary".to_string(),
        );
    }
}

fn empty_html(page: &CrawledPage, out: &mut Vec<Finding>) {
    if is_html(page) && page.html.trim().is_empty() {
        push(
            out,
            "TECH_EMPTY_HTML",
            SignalSeverity::Warn,
            true,
            Some(&page.url),
            "Page answers HTTP 200 with an empty body".to_string(),
        );
    }
}

/// A form that submits with GET and asks for a password puts the password in the URL. Only that
/// narrower case is judged; GET forms without a password field are normal (search boxes).
fn form_get_password(page: &CrawledPage, out: &mut Vec<Finding>) {
    if !is_html(page) {
        return;
    }
    let lower = page.html.to_ascii_lowercase();
    let mut from = 0;
    while let Some(i) = lower[from..].find("<form") {
        let start = from + i;
        let Some(gt) = lower[start..].find('>') else {
            break;
        };
        let next = lower.as_bytes().get(start + 5).copied();
        if !matches!(next, Some(b' ' | b'\t' | b'\n' | b'\r' | b'>' | b'/')) {
            from = start + 5;
            continue;
        }
        let open = &page.html[start..=start + gt];
        let body_end = lower[start..]
            .find("</form")
            .map_or(lower.len(), |e| start + e);
        let body = &lower[start..body_end];
        let method = attr_in(open, "method")
            .map_or_else(|| "get".to_string(), |m| m.trim().to_ascii_lowercase());
        let password = body.contains("type=\"password\"")
            || body.contains("type='password'")
            || body.contains("type=password");
        if method == "get" && password {
            push(
                out,
                "TECH_FORM_GET_PASSWORD",
                SignalSeverity::Warn,
                true,
                Some(&page.url),
                "A form with a password field submits with GET, which puts the password in the URL"
                    .to_string(),
            );
            return;
        }
        from = start + gt + 1;
    }
}

/// Distinct identifiers that begin with `prefix` and whose characters satisfy `allowed`, with a
/// length in `min..=max`. The character before the prefix must not be alphanumeric, so `MSG-`
/// does not match `G-`.
fn ids_after(
    html: &str,
    prefix: &str,
    allowed: impl Fn(char) -> bool,
    min: usize,
    max: usize,
) -> Vec<String> {
    let mut ids: Vec<String> = Vec::new();
    for (i, _) in html.match_indices(prefix) {
        if html[..i]
            .chars()
            .next_back()
            .is_some_and(|c| c.is_ascii_alphanumeric())
        {
            continue;
        }
        let run: String = html[i + prefix.len()..]
            .chars()
            .take_while(|&c| allowed(c))
            .take(max + 1)
            .collect();
        if (min..=max).contains(&run.len()) {
            let id = format!("{prefix}{run}");
            if !ids.contains(&id) {
                ids.push(id);
            }
        }
    }
    ids
}

fn tag_ids(page: &CrawledPage, out: &mut Vec<Finding>) {
    if !is_html(page) {
        return;
    }
    let upper_digit = |c: char| c.is_ascii_uppercase() || c.is_ascii_digit();
    let gtm = ids_after(&page.html, "GTM-", upper_digit, 4, 12);
    if gtm.len() > 1 {
        push(
            out,
            "TECH_DUPLICATE_GTM",
            SignalSeverity::Warn,
            true,
            Some(&page.url),
            format!(
                "{} Google Tag Manager containers: {}",
                gtm.len(),
                gtm.join(", ")
            ),
        );
    }
    let mut ga = ids_after(&page.html, "G-", upper_digit, 6, 12);
    ga.extend(ids_after(
        &page.html,
        "UA-",
        |c| c.is_ascii_digit() || c == '-',
        5,
        15,
    ));
    if ga.len() > 1 {
        push(
            out,
            "TECH_DUPLICATE_GA",
            SignalSeverity::Warn,
            true,
            Some(&page.url),
            format!(
                "{} Google Analytics properties: {}",
                ga.len(),
                ga.join(", ")
            ),
        );
    }
}

/// A gtag() page should also send a consent update. Heuristic: a `'consent'` argument followed
/// closely by `'update'`. Only the HTML is read, so a consent call in an external file is missed.
fn consent_mode(page: &CrawledPage, out: &mut Vec<Finding>) {
    if !is_html(page) {
        return;
    }
    let lower = page.html.to_ascii_lowercase();
    if !lower.contains("gtag(") {
        return;
    }
    let updated = ["'consent'", "\"consent\""].iter().any(|pat| {
        lower.match_indices(pat).any(|(i, _)| {
            lower
                .get(i..(i + 120).min(lower.len()))
                .is_some_and(|w| w.contains("'update'") || w.contains("\"update\""))
        })
    });
    if !updated {
        push(
            out,
            "TECH_CONSENT_MODE",
            SignalSeverity::Warn,
            true,
            Some(&page.url),
            "Google tag is present but no consent update call follows the consent default"
                .to_string(),
        );
    }
}

fn looks_not_found(text: &str) -> bool {
    let t = text.trim().to_ascii_lowercase();
    t == "404"
        || t.starts_with("404 ")
        || t.contains("page not found")
        || t.contains("404 not found")
        || t.contains("error 404")
}

/// Heuristic: a 200 page whose title or first heading says it is not found. The parser's own
/// soft-404 signal is not in the data passed here, so only the visible title and heading are read.
fn soft_404(page: &CrawledPage, out: &mut Vec<Finding>) {
    if !is_ok(page) || !is_html(page) {
        return;
    }
    let h1 = page
        .analysis
        .headings
        .iter()
        .find(|h| h.level == 1)
        .map_or("", |h| h.text.as_str());
    if looks_not_found(&page.analysis.title) || looks_not_found(h1) {
        push(
            out,
            "TECH_SOFT_404",
            SignalSeverity::Warn,
            true,
            Some(&page.url),
            format!(
                "Page is titled or headed as not found but answers HTTP {}",
                page.status
            ),
        );
    }
}

fn meta_refresh(page: &CrawledPage, out: &mut Vec<Finding>) {
    if !is_html(page) {
        return;
    }
    let refresh = tags(&page.html, "meta").into_iter().find(|tag| {
        attr_in(tag, "http-equiv").is_some_and(|v| v.trim().eq_ignore_ascii_case("refresh"))
    });
    if let Some(tag) = refresh {
        let target = attr_in(tag, "content").unwrap_or_default();
        push(
            out,
            "REDIRECT_META_REFRESH",
            SignalSeverity::Warn,
            true,
            Some(&page.url),
            format!("Meta refresh redirects the page ({target})"),
        );
    }
}

fn header_refresh(page: &CrawledPage, out: &mut Vec<Finding>) {
    if let Some(value) = header_of(&page.headers, "refresh") {
        push(
            out,
            "REDIRECT_HTTP_REFRESH",
            SignalSeverity::Warn,
            true,
            Some(&page.url),
            format!("HTTP Refresh header redirects the page ({value})"),
        );
    }
}

/// Whether script text assigns a location, as in `location.href = x` or `location.replace(x)`.
/// `==` comparisons and reads such as `location.search` do not count.
fn assigns_location(script: &str) -> bool {
    script.match_indices("location").any(|(i, _)| {
        let rest = &script[i + "location".len()..];
        if rest.starts_with(".replace(") || rest.starts_with(".assign(") {
            return true;
        }
        let rest = rest.trim_start();
        let rest = rest.strip_prefix(".href").unwrap_or(rest).trim_start();
        rest.starts_with('=') && !rest.starts_with("==")
    })
}

/// Scripts only: an onclick handler that sets the location is a user action, not a redirect.
fn js_redirect(page: &CrawledPage, out: &mut Vec<Finding>) {
    if !is_html(page) {
        return;
    }
    let lower = page.html.to_ascii_lowercase();
    let mut from = 0;
    while let Some(i) = lower[from..].find("<script") {
        let start = from + i;
        let Some(open_end) = lower[start..].find('>') else {
            break;
        };
        let body_start = start + open_end + 1;
        let body_end = lower[body_start..]
            .find("</script")
            .map_or(lower.len(), |e| body_start + e);
        if assigns_location(&lower[body_start..body_end]) {
            push(
                out,
                "REDIRECT_JAVASCRIPT",
                SignalSeverity::Warn,
                true,
                Some(&page.url),
                "A script sets the page location, which redirects the visitor in JavaScript"
                    .to_string(),
            );
            return;
        }
        from = body_end;
    }
}

/// Every string value of a `"@type"` key in a JSON-LD block, read from the raw text. Read here
/// rather than from the parser's first-type field, which can take the value of a later key.
fn schema_types(raw: &str) -> Vec<String> {
    let mut out = Vec::new();
    for (i, _) in raw.match_indices("\"@type\"") {
        let Some(rest) = raw[i + "\"@type\"".len()..].trim_start().strip_prefix(':') else {
            continue;
        };
        let Some(rest) = rest.trim_start().strip_prefix('"') else {
            continue;
        };
        let value: String = rest.chars().take_while(|&c| c != '"').take(64).collect();
        if !value.is_empty() {
            out.push(value);
        }
    }
    out
}

fn url_structure(page: &CrawledPage, out: &mut Vec<Finding>) {
    if !is_ok(page) {
        return;
    }
    let path = path_only(&page.url);
    if path.chars().any(|c| c.is_ascii_uppercase() || c == '_') {
        push(
            out,
            "TECH_URL_STRUCTURE",
            SignalSeverity::Warn,
            true,
            Some(&page.url),
            format!(
                "URL path {path} uses uppercase letters or underscores; use lowercase with hyphens"
            ),
        );
    }
}

/// Indexing signals not already reported by the page analysis: an X-Robots-Tag header noindex
/// (the meta tag is reported there), and rich-result schema on a page that is noindex.
fn indexing(page: &CrawledPage, out: &mut Vec<Finding>) {
    if !is_ok(page) {
        return;
    }
    if header_noindex(page) {
        push(
            out,
            "CRAWL_HEADER_NOINDEX",
            SignalSeverity::Warn,
            false,
            Some(&page.url),
            "X-Robots-Tag header says noindex, so the page is kept out of search".to_string(),
        );
    }
    if !is_noindex(page) {
        return;
    }
    let mut types: Vec<String> = page
        .analysis
        .json_ld
        .iter()
        .flat_map(|block| schema_types(&block.raw))
        .filter(|t| RICH_RESULT_TYPES.contains(&t.as_str()))
        .collect();
    types.sort_unstable();
    types.dedup();
    if !types.is_empty() {
        push(
            out,
            "CRAWL_SCHEMA_NOINDEX_CONFLICT",
            SignalSeverity::Warn,
            true,
            Some(&page.url),
            format!(
                "Rich-result schema ({}) on a page that is noindex",
                types.join(", ")
            ),
        );
    }
}

/// Canonical checks that need only this page: protocol, redirect-like targets, and form drift
/// (the canonical differs from the URL only in scheme, www or trailing slash).
fn canonical_checks(page: &CrawledPage, out: &mut Vec<Finding>) {
    if !is_ok(page) {
        return;
    }
    let Some(canon) = canonical_url(page) else {
        return;
    };
    if page.url.starts_with("https://") && canon.starts_with("http://") {
        push(
            out,
            "CRAWL_CANONICAL_PROTOCOL",
            SignalSeverity::Warn,
            true,
            Some(&page.url),
            format!("Canonical {canon} is HTTP on an HTTPS page"),
        );
    }
    if redirect_like(&canon) {
        push(
            out,
            "CRAWL_CANONICAL_REDIRECT_LIKE",
            SignalSeverity::Warn,
            true,
            Some(&page.url),
            format!("Canonical {canon} looks like a redirect or tracking URL"),
        );
    }
    if form_drift(&page.url, &canon) {
        push(
            out,
            "CRAWL_CANONICAL_FORM_DRIFT",
            SignalSeverity::Warn,
            true,
            Some(&page.url),
            format!(
                "Canonical {canon} differs from the page URL only in scheme, www or trailing slash"
            ),
        );
    }
}

fn redirect_like(canon: &str) -> bool {
    let lower = canon.to_ascii_lowercase();
    let path = path_only(&lower);
    ["/go/", "/out/", "/link/", "/r/"]
        .iter()
        .any(|s| path.contains(s))
        || query_of(&lower).contains("redirect")
}

fn strip_www(host: &str) -> &str {
    host.strip_prefix("www.").unwrap_or(host)
}

fn form_drift(page: &str, canon: &str) -> bool {
    let (p, c) = (trim_fragment(page), trim_fragment(canon));
    if p == c {
        return false;
    }
    let (Some((ps, ph)), Some((cs, ch))) = (scheme_host(p), scheme_host(c)) else {
        return false;
    };
    if ps != cs {
        return true;
    }
    if ph != ch {
        return strip_www(&ph) == strip_www(&ch);
    }
    let (pa, ca) = (path_only(p), path_only(c));
    pa != ca && pa.trim_end_matches('/') == ca.trim_end_matches('/') && query_of(p) == query_of(c)
}

/// Paginated pages: a noindex page drops its items from search, and a later page should
/// canonicalize to itself (the first page is exempt, since it holds the unpaginated items).
fn pagination_checks(page: &CrawledPage, out: &mut Vec<Finding>) {
    if !is_ok(page) {
        return;
    }
    let Some(p) = pagination(&page.url) else {
        return;
    };
    if is_noindex(page) {
        push(
            out,
            "CRAWL_PAGINATION_NOINDEX",
            SignalSeverity::Warn,
            true,
            Some(&page.url),
            "Paginated page is noindex, so the items it lists stay out of search".to_string(),
        );
    }
    if p.first {
        return;
    }
    if let Some(canon) = canonical_url(page) {
        if normalize(&canon) != normalize(&page.url) {
            push(
                out,
                "CRAWL_PAGINATION_CANONICAL",
                SignalSeverity::Warn,
                true,
                Some(&page.url),
                format!("Paginated page canonicalizes to {canon}, not to itself"),
            );
        }
    }
}
