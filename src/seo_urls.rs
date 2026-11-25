//! URL list checker (`webfold seo-urls`) and the URL helpers shared by the SEO log and Search
//! Console joins.
//!
//! The checker walks each URL's redirect chain itself: one backend request per hop, with
//! `follow_redirects` off, so every hop is a separate request through the backend, which runs
//! `hop_guard` before it opens a socket. The chain is capped at [`MAX_HOPS`].
//!
//! Pure parts (URL keys, list parsing, rendering) are plain functions so they can be tested
//! without a network. [`check_urls`] is the only function that touches the backend.

use crate::fetch::{FetchBackend, FetchOptions, FetchResponse};
use std::fmt::Write as _;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Instant;

/// Default cap on URLs checked in one run.
pub const DEFAULT_MAX_URLS: usize = 1000;
/// Default number of URLs fetched at once.
pub const DEFAULT_CONCURRENCY: usize = 8;
/// Largest concurrency accepted, whatever the flag says.
pub const MAX_CONCURRENCY: usize = 32;
/// Redirect hops followed before the chain is reported as too long.
pub const MAX_HOPS: u32 = 10;
/// Per-hop timeout handed to the backend.
pub const TIMEOUT_MS: u64 = 15_000;
/// Largest HTML body that is analysed for title, robots and canonical.
pub const MAX_HTML_BYTES: usize = 2 * 1024 * 1024;

/// Output format shared by the three SEO commands.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OutputFormat {
    Text,
    Json,
    Csv,
}

/// Parse `text`, `json` or `csv`.
pub fn parse_format(raw: &str) -> Option<OutputFormat> {
    match raw {
        "text" => Some(OutputFormat::Text),
        "json" => Some(OutputFormat::Json),
        "csv" => Some(OutputFormat::Csv),
        _ => None,
    }
}

/// The path of an absolute http or https URL, normalised with [`normalise_path`]. None when the
/// input is not an absolute http(s) URL.
pub fn path_of(url: &str) -> Option<String> {
    let parsed = url::Url::parse(url).ok()?;
    if !matches!(parsed.scheme(), "http" | "https") {
        return None;
    }
    Some(normalise_path(parsed.path()))
}

/// A join key for an absolute http(s) URL: lowercased host plus normalised path. The scheme,
/// port, query and fragment are dropped, so `http://WWW.x/a/?q=1` and `https://www.x/a` agree on
/// everything except the host label itself.
pub fn url_key(url: &str) -> Option<String> {
    let parsed = url::Url::parse(url).ok()?;
    if !matches!(parsed.scheme(), "http" | "https") {
        return None;
    }
    let host = parsed.host_str()?.to_ascii_lowercase();
    Some(format!("{host}{}", normalise_path(parsed.path())))
}

/// Normalise a request path or path-and-query: drop the fragment and the query, make it start
/// with `/`, collapse repeated slashes and remove a trailing slash (the root stays `/`).
pub fn normalise_path(raw: &str) -> String {
    let without_fragment = raw.split('#').next().unwrap_or("");
    let path = without_fragment.split('?').next().unwrap_or("");
    let mut out = if path.starts_with('/') {
        path.to_string()
    } else {
        format!("/{path}")
    };
    while out.contains("//") {
        out = out.replace("//", "/");
    }
    while out.len() > 1 && out.ends_with('/') {
        out.pop();
    }
    if out.is_empty() {
        out.push('/');
    }
    out
}

/// Quote one CSV field when it holds a comma, quote, CR or LF.
pub fn csv_escape(field: &str) -> String {
    if field.contains([',', '"', '\n', '\r']) {
        format!("\"{}\"", field.replace('"', "\"\""))
    } else {
        field.to_string()
    }
}

/// Split a URL list into trimmed, non-empty, non-comment lines. A leading byte-order mark is
/// dropped.
pub fn parse_url_list(text: &str) -> Vec<String> {
    text.trim_start_matches('\u{feff}')
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty() && !line.starts_with('#'))
        .map(str::to_string)
        .collect()
}

/// Keep the first `max` URLs and report how many were dropped.
pub fn take_urls(mut urls: Vec<String>, max: usize) -> (Vec<String>, usize) {
    let dropped = urls.len().saturating_sub(max);
    urls.truncate(max);
    (urls, dropped)
}

/// What the checker learned about one input line.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct UrlReport {
    pub input: String,
    /// Set when the URL could not be checked; the other fields are then partial.
    pub error: Option<String>,
    pub status: Option<u16>,
    pub final_url: Option<String>,
    pub redirect_hops: u32,
    /// Wall time for the whole chain, in milliseconds.
    pub response_ms: u64,
    pub content_type: Option<String>,
    pub content_length: Option<u64>,
    pub cache_control: Option<String>,
    pub x_robots_tag: Option<String>,
    pub content_encoding: Option<String>,
    pub hsts: bool,
    /// The URL in a `Link: <...>; rel="canonical"` response header.
    pub link_canonical: Option<String>,
    /// HTML only: the `<title>` text.
    pub title: Option<String>,
    /// HTML only: the meta robots content.
    pub meta_robots: Option<String>,
    /// HTML only: the canonical href from the document.
    pub canonical: Option<String>,
}

impl UrlReport {
    fn new(input: &str) -> Self {
        Self {
            input: input.to_string(),
            ..Self::default()
        }
    }

    fn failed(input: &str, message: &str) -> Self {
        Self {
            error: Some(message.to_string()),
            ..Self::new(input)
        }
    }
}

/// Parse and check an absolute http(s) URL. The error text is shown in the report.
fn validate(input: &str) -> Result<url::Url, String> {
    let parsed = url::Url::parse(input).map_err(|e| format!("invalid URL: {e}"))?;
    match parsed.scheme() {
        "http" | "https" => Ok(parsed),
        other => Err(format!("URL must be http or https, got {other}:")),
    }
}

/// The values of every header named `name`, compared case-insensitively.
fn header_values<'a>(headers: &'a [(String, String)], name: &str) -> Vec<&'a str> {
    headers
        .iter()
        .filter(|(k, _)| k.eq_ignore_ascii_case(name))
        .map(|(_, v)| v.as_str())
        .collect()
}

fn first_header(headers: &[(String, String)], name: &str) -> Option<String> {
    header_values(headers, name)
        .first()
        .map(|v| v.trim().to_string())
}

/// The URL from a `Link` header entry with `rel="canonical"`, if any.
fn canonical_from_link(headers: &[(String, String)]) -> Option<String> {
    for value in header_values(headers, "link") {
        for part in value.split(',') {
            let part = part.trim();
            let lower = part.to_ascii_lowercase();
            if !lower.contains("rel=\"canonical\"") && !lower.contains("rel=canonical") {
                continue;
            }
            let start = part.find('<')?;
            let end = part[start..].find('>')? + start;
            return Some(part[start + 1..end].to_string());
        }
    }
    None
}

/// Fill the report from the terminal response of the chain.
fn fill_from_response(report: &mut UrlReport, request_url: &str, resp: &FetchResponse) {
    report.status = Some(resp.status);
    report.content_type = first_header(&resp.headers, "content-type");
    report.content_length = first_header(&resp.headers, "content-length")
        .and_then(|v| v.parse::<u64>().ok())
        .or(Some(resp.body.len() as u64));
    report.cache_control = first_header(&resp.headers, "cache-control");
    report.x_robots_tag = first_header(&resp.headers, "x-robots-tag");
    report.content_encoding = first_header(&resp.headers, "content-encoding");
    report.hsts = !header_values(&resp.headers, "strict-transport-security").is_empty();
    report.link_canonical = canonical_from_link(&resp.headers);

    let is_html = match &report.content_type {
        Some(ct) => ct.to_ascii_lowercase().contains("html"),
        None => resp.body.trim_ascii_start().first() == Some(&b'<'),
    };
    if !is_html {
        return;
    }
    let body = &resp.body[..resp.body.len().min(MAX_HTML_BYTES)];
    let html = String::from_utf8_lossy(body);
    let analysis = crate::seo::analyze(request_url, request_url, "", &html);
    if !analysis.title.is_empty() {
        report.title = Some(analysis.title);
    }
    report.meta_robots = analysis.robots;
    report.canonical = analysis.canonical;
}

/// Check one URL: walk its redirect chain one backend request at a time.
async fn check_one(backend: &dyn FetchBackend, input: &str) -> UrlReport {
    let mut report = UrlReport::new(input);
    let mut current = match validate(input) {
        Ok(u) => u,
        Err(e) => {
            report.error = Some(e);
            return report;
        }
    };
    let started = Instant::now();
    let options = FetchOptions {
        follow_redirects: false,
        max_redirects: 0,
        timeout_ms: TIMEOUT_MS,
        ..FetchOptions::default()
    };
    loop {
        let request_url = current.to_string();
        report.final_url = Some(request_url.clone());
        let resp = match backend.fetch(&request_url, &options).await {
            Ok(resp) => resp,
            Err(e) => {
                report.error = Some(e);
                break;
            }
        };
        let location =
            first_header(&resp.headers, "location").filter(|_| (300..400).contains(&resp.status));
        let Some(location) = location else {
            fill_from_response(&mut report, &request_url, &resp);
            break;
        };
        report.status = Some(resp.status);
        if report.redirect_hops >= MAX_HOPS {
            report.error = Some(format!("more than {MAX_HOPS} redirects"));
            break;
        }
        match current.join(&location) {
            Ok(next) if matches!(next.scheme(), "http" | "https") => {
                current = next;
                report.redirect_hops += 1;
            }
            _ => {
                report.error = Some(format!("redirect to an unusable Location: {location}"));
                break;
            }
        }
    }
    report.response_ms = started.elapsed().as_millis() as u64;
    report
}

/// Check every URL with at most `concurrency` requests in flight. Results keep the input order.
/// Call from a thread that is not inside the runtime `rt` (the CLI uses a blocking thread).
pub fn check_urls(
    backend: &dyn FetchBackend,
    rt: &tokio::runtime::Handle,
    urls: &[String],
    concurrency: usize,
) -> Vec<UrlReport> {
    let workers = concurrency.clamp(1, MAX_CONCURRENCY).min(urls.len().max(1));
    let next = AtomicUsize::new(0);
    let mut slots: Vec<Option<UrlReport>> = (0..urls.len()).map(|_| None).collect();
    std::thread::scope(|scope| {
        let handles: Vec<_> = (0..workers)
            .map(|_| {
                scope.spawn(|| {
                    let mut done = Vec::new();
                    loop {
                        let i = next.fetch_add(1, Ordering::Relaxed);
                        if i >= urls.len() {
                            break;
                        }
                        done.push((i, rt.block_on(check_one(backend, &urls[i]))));
                    }
                    done
                })
            })
            .collect();
        for handle in handles {
            if let Ok(done) = handle.join() {
                for (i, report) in done {
                    slots[i] = Some(report);
                }
            }
        }
    });
    slots
        .into_iter()
        .enumerate()
        .map(|(i, slot)| slot.unwrap_or_else(|| UrlReport::failed(&urls[i], "the worker failed")))
        .collect()
}

fn opt_text(v: &Option<String>) -> &str {
    v.as_deref().unwrap_or("")
}

fn status_text(r: &UrlReport) -> String {
    match (r.status, &r.error) {
        (Some(s), _) => s.to_string(),
        (None, Some(_)) => "ERR".to_string(),
        (None, None) => "-".to_string(),
    }
}

/// Plain-text table: one line per URL, then the details of every URL with an error.
pub fn render_text(reports: &[UrlReport], dropped: usize) -> String {
    let mut out = String::new();
    let _ = writeln!(out, "URL check: {} URL(s)", reports.len());
    let _ = writeln!(out, "{:>5} {:>6} {:>4} URL", "STATUS", "MS", "HOPS");
    for r in reports {
        let shown = r.final_url.as_deref().unwrap_or(&r.input);
        let target = if shown == r.input {
            String::new()
        } else {
            format!(" -> {shown}")
        };
        let _ = writeln!(
            out,
            "{:>5} {:>6} {:>4} {}{}",
            status_text(r),
            r.response_ms,
            r.redirect_hops,
            r.input,
            target
        );
    }
    for r in reports.iter().filter(|r| r.error.is_some()) {
        let _ = writeln!(out, "error {}: {}", r.input, opt_text(&r.error));
    }
    if dropped > 0 {
        let _ = writeln!(out, "not checked: {dropped} URL(s) above the --max limit");
    }
    out.trim_end().to_string()
}

/// CSV with one row per URL and a header row.
pub fn render_csv(reports: &[UrlReport]) -> String {
    let mut out = String::from(
        "input,status,final_url,redirect_hops,response_ms,content_type,content_length,cache_control,x_robots_tag,content_encoding,hsts,link_canonical,title,meta_robots,canonical,error\n",
    );
    for r in reports {
        let cells = [
            r.input.clone(),
            r.status.map_or(String::new(), |s| s.to_string()),
            opt_text(&r.final_url).to_string(),
            r.redirect_hops.to_string(),
            r.response_ms.to_string(),
            opt_text(&r.content_type).to_string(),
            r.content_length.map_or(String::new(), |n| n.to_string()),
            opt_text(&r.cache_control).to_string(),
            opt_text(&r.x_robots_tag).to_string(),
            opt_text(&r.content_encoding).to_string(),
            r.hsts.to_string(),
            opt_text(&r.link_canonical).to_string(),
            opt_text(&r.title).to_string(),
            opt_text(&r.meta_robots).to_string(),
            opt_text(&r.canonical).to_string(),
            opt_text(&r.error).to_string(),
        ];
        let line: Vec<String> = cells.iter().map(|c| csv_escape(c)).collect();
        out.push_str(&line.join(","));
        out.push('\n');
    }
    out
}

/// JSON array with one object per URL.
pub fn render_json(reports: &[UrlReport], dropped: usize) -> String {
    let items: Vec<serde_json::Value> = reports
        .iter()
        .map(|r| {
            serde_json::json!({
                "input": r.input,
                "status": r.status,
                "final_url": r.final_url,
                "redirect_hops": r.redirect_hops,
                "response_ms": r.response_ms,
                "content_type": r.content_type,
                "content_length": r.content_length,
                "cache_control": r.cache_control,
                "x_robots_tag": r.x_robots_tag,
                "content_encoding": r.content_encoding,
                "hsts": r.hsts,
                "link_canonical": r.link_canonical,
                "title": r.title,
                "meta_robots": r.meta_robots,
                "canonical": r.canonical,
                "error": r.error,
            })
        })
        .collect();
    let doc = serde_json::json!({
        "checked": reports.len(),
        "not_checked": dropped,
        "urls": items,
    });
    serde_json::to_string_pretty(&doc).unwrap_or_else(|_| "{}".to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;
    use std::future::Future;
    use std::pin::Pin;

    /// A site served from memory. Each request answers one hop; `follow_redirects` is ignored
    /// on purpose, so the test sees exactly the requests the checker makes. `hits` counts them.
    struct MockSite {
        routes: HashMap<&'static str, (u16, Vec<(&'static str, &'static str)>, &'static str)>,
        hits: std::sync::Mutex<Vec<String>>,
    }

    impl FetchBackend for MockSite {
        fn fetch<'a>(
            &'a self,
            url: &'a str,
            _options: &'a FetchOptions,
        ) -> Pin<Box<dyn Future<Output = Result<FetchResponse, String>> + Send + 'a>> {
            Box::pin(async move {
                self.hits.lock().unwrap().push(url.to_string());
                match self.routes.get(url) {
                    Some((status, headers, body)) => Ok(FetchResponse {
                        status: *status,
                        headers: headers
                            .iter()
                            .map(|(k, v)| (k.to_string(), v.to_string()))
                            .collect(),
                        body: body.as_bytes().to_vec(),
                    }),
                    None if url.contains("unreachable") => Err("connection refused".to_string()),
                    None => Ok(FetchResponse {
                        status: 404,
                        headers: Vec::new(),
                        body: b"missing".to_vec(),
                    }),
                }
            })
        }
    }

    const PAGE: &str = "<html><head><title>Hello there page</title>\
        <meta name=\"robots\" content=\"noindex, follow\">\
        <link rel=\"canonical\" href=\"https://ex.test/home\"></head><body>x</body></html>";

    fn site() -> MockSite {
        let mut routes = HashMap::new();
        routes.insert(
            "https://ex.test/page",
            (
                200,
                vec![
                    ("Content-Type", "text/html; charset=utf-8"),
                    ("Cache-Control", "max-age=60"),
                    ("X-Robots-Tag", "noindex"),
                    ("Strict-Transport-Security", "max-age=31536000"),
                    ("Link", "<https://ex.test/home>; rel=\"canonical\""),
                ],
                PAGE,
            ),
        );
        routes.insert(
            "https://ex.test/old",
            (301, vec![("Location", "/page")], ""),
        );
        routes.insert(
            "https://ex.test/chain1",
            (302, vec![("Location", "https://ex.test/old")], ""),
        );
        routes.insert(
            "https://ex.test/loop",
            (302, vec![("Location", "/loop")], ""),
        );
        routes.insert(
            "https://ex.test/data.json",
            (
                200,
                vec![
                    ("Content-Type", "application/json"),
                    ("Content-Length", "11"),
                ],
                "{\"a\": 1  }",
            ),
        );
        routes.insert(
            "https://ex.test/gzip",
            (200, vec![("Content-Encoding", "gzip")], "zzzz"),
        );
        MockSite {
            routes,
            hits: std::sync::Mutex::new(Vec::new()),
        }
    }

    fn check(site: &MockSite, urls: &[&str]) -> Vec<UrlReport> {
        let rt = tokio::runtime::Runtime::new().unwrap();
        let list: Vec<String> = urls.iter().map(|u| u.to_string()).collect();
        check_urls(site, rt.handle(), &list, 4)
    }

    #[test]
    fn direct_page_reports_headers_and_html_fields() {
        let site = site();
        let r = &check(&site, &["https://ex.test/page"])[0];
        assert_eq!(r.error, None);
        assert_eq!(r.status, Some(200));
        assert_eq!(r.redirect_hops, 0);
        assert_eq!(r.final_url.as_deref(), Some("https://ex.test/page"));
        assert_eq!(r.content_type.as_deref(), Some("text/html; charset=utf-8"));
        assert_eq!(r.cache_control.as_deref(), Some("max-age=60"));
        assert_eq!(r.x_robots_tag.as_deref(), Some("noindex"));
        assert!(r.hsts);
        assert_eq!(r.link_canonical.as_deref(), Some("https://ex.test/home"));
        assert_eq!(r.title.as_deref(), Some("Hello there page"));
        assert_eq!(r.meta_robots.as_deref(), Some("noindex, follow"));
        assert_eq!(r.canonical.as_deref(), Some("https://ex.test/home"));
        assert_eq!(r.content_length, Some(PAGE.len() as u64));
    }

    #[test]
    fn redirect_chain_is_walked_one_hop_at_a_time() {
        let site = site();
        let r = &check(&site, &["https://ex.test/chain1"])[0];
        assert_eq!(r.error, None);
        assert_eq!(r.redirect_hops, 2);
        assert_eq!(r.status, Some(200));
        assert_eq!(r.final_url.as_deref(), Some("https://ex.test/page"));
        let hits = site.hits.lock().unwrap();
        assert_eq!(
            hits.as_slice(),
            [
                "https://ex.test/chain1",
                "https://ex.test/old",
                "https://ex.test/page"
            ]
        );
    }

    #[test]
    fn redirect_loop_stops_at_the_hop_cap() {
        let site = site();
        let r = &check(&site, &["https://ex.test/loop"])[0];
        assert_eq!(r.error.as_deref(), Some("more than 10 redirects"));
        assert_eq!(r.redirect_hops, MAX_HOPS);
        assert_eq!(r.status, Some(302));
        assert_eq!(site.hits.lock().unwrap().len(), MAX_HOPS as usize + 1);
    }

    #[test]
    fn not_found_and_backend_errors_are_reported_per_url() {
        let site = site();
        let reports = check(
            &site,
            &["https://ex.test/missing", "https://unreachable.test/x"],
        );
        assert_eq!(reports[0].status, Some(404));
        assert_eq!(reports[0].error, None);
        assert_eq!(reports[1].status, None);
        assert_eq!(reports[1].error.as_deref(), Some("connection refused"));
    }

    #[test]
    fn invalid_and_non_http_inputs_are_rejected_without_a_request() {
        let site = site();
        let reports = check(&site, &["not a url", "ftp://ex.test/a"]);
        assert!(reports[0]
            .error
            .as_deref()
            .unwrap()
            .starts_with("invalid URL"));
        assert_eq!(
            reports[1].error.as_deref(),
            Some("URL must be http or https, got ftp:")
        );
        assert!(site.hits.lock().unwrap().is_empty());
    }

    #[test]
    fn json_body_is_not_analysed_as_html_and_length_comes_from_the_header() {
        let site = site();
        let r = &check(&site, &["https://ex.test/data.json"])[0];
        assert_eq!(r.title, None);
        assert_eq!(r.meta_robots, None);
        assert_eq!(r.content_length, Some(11));
        assert_eq!(r.content_encoding, None);
        let gz = &check(&site, &["https://ex.test/gzip"])[0];
        assert_eq!(gz.content_encoding.as_deref(), Some("gzip"));
        assert_eq!(gz.content_length, Some(4), "no header: body length");
    }

    #[test]
    fn results_keep_input_order_under_concurrency() {
        let site = site();
        let urls = [
            "https://ex.test/page",
            "https://ex.test/old",
            "https://ex.test/missing",
            "https://ex.test/chain1",
        ];
        let got: Vec<String> = check(&site, &urls).into_iter().map(|r| r.input).collect();
        assert_eq!(got, urls);
    }

    #[test]
    fn url_keys_and_paths_normalise_host_case_slashes_and_query() {
        assert_eq!(
            url_key("https://WWW.Ex.test/a/b/?utm=1#x").as_deref(),
            Some("www.ex.test/a/b")
        );
        assert_eq!(url_key("http://ex.test").as_deref(), Some("ex.test/"));
        assert_eq!(url_key("ftp://ex.test/a"), None);
        assert_eq!(path_of("https://ex.test//a//b/").as_deref(), Some("/a/b"));
        assert_eq!(normalise_path(""), "/");
        assert_eq!(normalise_path("/"), "/");
        assert_eq!(normalise_path("x?y=1"), "/x");
        assert_eq!(normalise_path("/a/b/#frag"), "/a/b");
    }

    #[test]
    fn url_list_skips_blanks_comments_and_bom() {
        let text = "\u{feff}https://a.test/\n\n  # note\n  https://b.test/x  \r\n";
        assert_eq!(
            parse_url_list(text),
            vec![
                "https://a.test/".to_string(),
                "https://b.test/x".to_string()
            ]
        );
        let (kept, dropped) = take_urls(parse_url_list("a\nb\nc"), 2);
        assert_eq!((kept.len(), dropped), (2, 1));
    }

    #[test]
    fn csv_escapes_commas_quotes_and_newlines() {
        assert_eq!(csv_escape("plain"), "plain");
        assert_eq!(csv_escape("a,b"), "\"a,b\"");
        assert_eq!(csv_escape("say \"hi\""), "\"say \"\"hi\"\"\"");
        assert_eq!(csv_escape("two\nlines"), "\"two\nlines\"");
    }

    #[test]
    fn renderers_produce_one_row_per_url() {
        let site = site();
        let reports = check(&site, &["https://ex.test/page", "https://ex.test/old"]);
        let csv = render_csv(&reports);
        assert_eq!(csv.lines().count(), 3, "header plus two rows");
        assert!(csv
            .lines()
            .nth(1)
            .unwrap()
            .starts_with("https://ex.test/page,200,"));
        let text = render_text(&reports, 4);
        assert!(text.contains("https://ex.test/old -> https://ex.test/page"));
        assert!(text.contains("not checked: 4 URL(s) above the --max limit"));
        let json: serde_json::Value = serde_json::from_str(&render_json(&reports, 0)).unwrap();
        assert_eq!(json["checked"], 2);
        assert_eq!(json["urls"][1]["redirect_hops"], 1);
    }

    #[test]
    fn format_names_parse() {
        assert_eq!(parse_format("csv"), Some(OutputFormat::Csv));
        assert_eq!(parse_format("xml"), None);
    }
}
