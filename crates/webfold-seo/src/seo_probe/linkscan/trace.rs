//! Hop-by-hop fetching with one cache for the whole collector. Every request is made with
//! `follow_redirects: false`, so each hop is seen and counted. A hop can continue through a
//! `Location` header, a `<meta http-equiv="refresh">`, or a one-line inline script redirect.

use super::css;
use super::html::{tokenize, Token};
use super::refs::resolve_ref;
use super::sniff::{self, ImageInfo};
use super::Hop;
use crate::fetch::{FetchBackend, FetchOptions, FetchResponse};
use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::time::Instant;

/// Redirects and client-side hops followed per trace.
pub const MAX_HOPS: usize = 10;
/// Requests the whole collector may make.
pub const REQUEST_BUDGET: usize = 1500;
/// Timeout for one request.
pub const REQUEST_TIMEOUT_MS: u64 = 15_000;
/// Timeout for one external link request.
pub const EXTERNAL_TIMEOUT_MS: u64 = 10_000;
/// HTML and CSS bodies up to this size are read for redirects, canonicals and style references.
const HTML_SCAN_CAP: usize = 1024 * 1024;
/// Response headers kept per response.
const HEADER_CAP: usize = 40;
/// `Set-Cookie` values kept per response.
const SET_COOKIE_CAP: usize = 20;
/// Characters kept from one header value.
const HEADER_VALUE_CAP: usize = 300;

/// What one hop response says. Bodies are not kept: anything the collectors need from a body is
/// read when the response arrives.
#[derive(Debug, Clone, Default)]
pub struct Entry {
    pub status: u16,
    /// Raw `Location` header.
    pub location: Option<String>,
    /// A meta or script redirect in a 2xx HTML body: its kind and resolved target.
    pub client: Option<(&'static str, String)>,
    pub content_type: Option<String>,
    pub content_length: Option<u64>,
    pub content_encoding: Option<String>,
    pub cache_control: Option<String>,
    pub etag: bool,
    pub last_modified: bool,
    /// Length of the body as returned by the backend.
    pub body_bytes: u64,
    /// Image format and size, when a 2xx body starts with an image signature.
    pub image: Option<ImageInfo>,
    /// Why the request failed, when it did.
    pub error: Option<String>,
    /// The protocol the backend reports for this response. None when the backend reports none.
    pub protocol: Option<String>,
    /// Milliseconds to the response head, as the backend reports it. None when it reports none.
    pub ttfb_ms: Option<u64>,
    /// When the backend call started and returned. The backend reports no connect or first-byte
    /// time, so this is the whole request, body included.
    pub timing: Option<(Instant, Instant)>,
    /// Response headers in response order: at most 40, names lowercased, values at most 300 characters.
    pub headers: Vec<(String, String)>,
    /// Every `Set-Cookie` value, at most 20, values at most 300 characters.
    pub set_cookie: Vec<String>,
    /// `@import` and `@font-face` URLs named by a 2xx CSS body, resolved, as `(kind, url)`.
    pub css_refs: Vec<(&'static str, String)>,
    /// The canonical href a 2xx HTML body declares, resolved. None otherwise.
    pub canonical: Option<String>,
}

impl Entry {
    fn failed(message: &str) -> Entry {
        Entry {
            error: Some(message.to_string()),
            ..Default::default()
        }
    }

    fn from_response(url: &str, resp: FetchResponse) -> Entry {
        let header = |name: &str| {
            resp.headers
                .iter()
                .find(|(k, _)| k.eq_ignore_ascii_case(name))
                .map(|(_, v)| v.trim().to_string())
        };
        let content_type = header("content-type");
        let headers: Vec<(String, String)> = resp
            .headers
            .iter()
            .take(HEADER_CAP)
            .map(|(k, v)| {
                let value = if k.eq_ignore_ascii_case("set-cookie") {
                    redact_set_cookie(v)
                } else {
                    v.clone()
                };
                (k.to_ascii_lowercase(), capped_value(&value))
            })
            .collect();
        let set_cookie: Vec<String> = resp
            .headers
            .iter()
            .filter(|(k, _)| k.eq_ignore_ascii_case("set-cookie"))
            .take(SET_COOKIE_CAP)
            .map(|(_, v)| capped_value(&redact_set_cookie(v)))
            .collect();
        let body = resp.body;
        let mut entry = Entry {
            status: resp.status,
            location: header("location"),
            content_length: header("content-length").and_then(|v| v.parse().ok()),
            content_encoding: header("content-encoding"),
            cache_control: header("cache-control"),
            etag: header("etag").is_some(),
            last_modified: header("last-modified").is_some(),
            body_bytes: body.len() as u64,
            content_type: content_type.clone(),
            headers,
            set_cookie,
            ..Default::default()
        };
        if (200..300).contains(&resp.status) {
            let html_like = content_type
                .as_deref()
                .is_none_or(|c| c.to_ascii_lowercase().contains("html"));
            let css_like = content_type
                .as_deref()
                .is_some_and(|c| c.to_ascii_lowercase().contains("css"));
            if html_like && body.len() <= HTML_SCAN_CAP {
                let text = String::from_utf8_lossy(&body);
                entry.client = client_redirect(&text)
                    .and_then(|(kind, raw)| resolve_ref(url, &raw).map(|t| (kind, t)));
                entry.canonical = canonical_of(&text).and_then(|raw| resolve_ref(url, &raw));
            }
            if css_like && body.len() <= HTML_SCAN_CAP {
                let text = String::from_utf8_lossy(&body);
                entry.css_refs = css::refs(&text)
                    .into_iter()
                    .filter_map(|(kind, raw)| resolve_ref(url, &raw).map(|t| (kind, t)))
                    .collect();
            }
            if let Some(format) = sniff::format_of(&body) {
                entry.image = Some(sniff::info(&body, format));
            }
        }
        entry
    }
}

/// Attributes a `Set-Cookie` value keeps, lowercase. Everything else is dropped.
const COOKIE_ATTRIBUTES: [&str; 8] = [
    "secure",
    "httponly",
    "samesite",
    "path",
    "domain",
    "max-age",
    "expires",
    "partitioned",
];

/// A `Set-Cookie` value with the cookie's value replaced by `<redacted>`. The name and the listed
/// attributes stay, in order: `sid=abc; Path=/; Secure` reads `sid=<redacted>; Path=/; Secure`.
/// A first segment with no `=` is replaced whole.
pub fn redact_set_cookie(value: &str) -> String {
    let mut parts = value.split(';');
    let first = parts.next().unwrap_or("").trim();
    let mut out: Vec<String> = vec![match first.split_once('=') {
        Some((name, _)) => format!("{}=<redacted>", name.trim()),
        None => "<redacted>".to_string(),
    }];
    for part in parts {
        let attribute = part.trim();
        let name = attribute.split('=').next().unwrap_or("").trim();
        if COOKIE_ATTRIBUTES.contains(&name.to_ascii_lowercase().as_str()) {
            out.push(attribute.to_string());
        }
    }
    out.join("; ")
}

/// A header value, trimmed and cut to `HEADER_VALUE_CAP` characters.
fn capped_value(value: &str) -> String {
    value.trim().chars().take(HEADER_VALUE_CAP).collect()
}

/// The `href` of the first `<link rel="canonical">` in an HTML body, as written.
fn canonical_of(html: &str) -> Option<String> {
    tokenize(html).into_iter().find_map(|tok| match tok {
        Token::Open(tag) if tag.name == "link" => {
            let is_canonical = tag.attr("rel").is_some_and(|rel| {
                rel.split_ascii_whitespace()
                    .any(|t| t.eq_ignore_ascii_case("canonical"))
            });
            tag.attr("href")
                .map(str::trim)
                .filter(|h| is_canonical && !h.is_empty())
                .map(str::to_string)
        }
        _ => None,
    })
}

/// One traced URL: its hops, where it ended, and the last response.
#[derive(Debug, Clone)]
pub struct Trace {
    pub hops: Vec<Hop>,
    pub final_url: String,
    /// Status of the last response received; 0 when the request failed.
    pub final_status: u16,
    pub loop_detected: bool,
    pub error: Option<String>,
    /// The last response received.
    pub entry: Rc<Entry>,
    /// From the start of the first request to the end of the last one. None when no request was made.
    pub timing: Option<(Instant, Instant)>,
}

/// The fetch side of the collector: budget, hop cache, and trace cache.
pub struct Tracer<'a> {
    rt: &'a tokio::runtime::Handle,
    backend: &'a dyn FetchBackend,
    budget: usize,
    hops: HashMap<String, Rc<Entry>>,
    traces: HashMap<String, Rc<Trace>>,
    used: usize,
    exhausted: bool,
}

impl<'a> Tracer<'a> {
    pub fn new(
        rt: &'a tokio::runtime::Handle,
        backend: &'a dyn FetchBackend,
        budget: usize,
    ) -> Self {
        Tracer {
            rt,
            backend,
            budget,
            hops: HashMap::new(),
            traces: HashMap::new(),
            used: 0,
            exhausted: false,
        }
    }

    /// Requests made so far.
    pub fn requests(&self) -> usize {
        self.used
    }

    /// True once the budget is spent. Further requests are refused.
    pub fn exhausted(&self) -> bool {
        self.exhausted
    }

    /// Fetch one URL without following redirects. Each URL is requested at most once.
    fn hop(&mut self, url: &str, timeout_ms: u64) -> Rc<Entry> {
        if let Some(entry) = self.hops.get(url) {
            return Rc::clone(entry);
        }
        if self.used >= self.budget {
            self.exhausted = true;
            return Rc::new(Entry::failed("request budget spent"));
        }
        self.used += 1;
        if self.used >= self.budget {
            self.exhausted = true;
        }
        let opts = FetchOptions {
            follow_redirects: false,
            max_redirects: 0,
            timeout_ms,
            ..Default::default()
        };
        let started = Instant::now();
        let response = self
            .rt
            .block_on(self.backend.fetch_with_metadata(url, &opts));
        let finished = Instant::now();
        let mut entry = match response {
            Ok(fetched) => {
                let mut entry = Entry::from_response(url, fetched.response);
                entry.protocol = fetched.protocol;
                entry.ttfb_ms = fetched.ttfb_ms;
                entry
            }
            Err(message) => Entry::failed(&message),
        };
        entry.timing = Some((started, finished));
        let entry = Rc::new(entry);
        self.hops.insert(url.to_string(), Rc::clone(&entry));
        entry
    }

    /// Follow `url` hop by hop, at most `MAX_HOPS` hops. Each trace is computed once.
    pub fn trace(&mut self, url: &str, timeout_ms: u64) -> Rc<Trace> {
        if let Some(trace) = self.traces.get(url) {
            return Rc::clone(trace);
        }
        let trace = Rc::new(self.walk(url, timeout_ms));
        self.traces.insert(url.to_string(), Rc::clone(&trace));
        trace
    }

    /// From the first request of a trace (its cached hop) to the end of the last response.
    fn span(&self, start: &str, last: &Entry) -> Option<(Instant, Instant)> {
        let first = self.hops.get(start)?.timing?.0;
        let end = last.timing?.1;
        Some((first, end))
    }

    fn walk(&mut self, start: &str, timeout_ms: u64) -> Trace {
        let mut hops: Vec<Hop> = Vec::new();
        let mut seen: HashSet<String> = HashSet::from([start.to_string()]);
        let mut current = start.to_string();
        loop {
            let entry = self.hop(&current, timeout_ms);
            let timing = self.span(start, &entry);
            if let Some(error) = entry.error.clone() {
                return Trace {
                    hops,
                    final_url: current,
                    final_status: 0,
                    loop_detected: false,
                    error: Some(error),
                    entry,
                    timing,
                };
            }
            let Some((kind, next, location)) = next_step(&current, &entry) else {
                return Trace {
                    hops,
                    final_url: current,
                    final_status: entry.status,
                    loop_detected: false,
                    error: None,
                    entry,
                    timing,
                };
            };
            if hops.len() >= MAX_HOPS {
                return Trace {
                    hops,
                    final_url: current,
                    final_status: entry.status,
                    loop_detected: false,
                    error: None,
                    entry,
                    timing,
                };
            }
            hops.push(Hop {
                url: current.clone(),
                status: entry.status,
                location,
                kind,
            });
            if !seen.insert(next.clone()) {
                return Trace {
                    hops,
                    final_url: next,
                    final_status: entry.status,
                    loop_detected: true,
                    error: None,
                    entry,
                    timing,
                };
            }
            current = next;
        }
    }
}

/// The next URL a response sends the trace to, with the hop kind and the raw location.
fn next_step(current: &str, entry: &Entry) -> Option<(&'static str, String, Option<String>)> {
    if (300..400).contains(&entry.status) {
        let location = entry.location.as_deref()?;
        let next = resolve_ref(current, location)?;
        return Some(("http", next, Some(location.to_string())));
    }
    let (kind, target) = entry.client.as_ref()?;
    Some((kind, target.clone(), Some(target.clone())))
}

/// The first meta refresh or one-line inline script redirect in an HTML document. Returns the hop
/// kind and the raw target, which the caller resolves.
pub fn client_redirect(html: &str) -> Option<(&'static str, String)> {
    let mut script_without_src = false;
    for tok in tokenize(html) {
        match tok {
            Token::Open(tag) if tag.name == "meta" => {
                let refresh = tag
                    .attr("http-equiv")
                    .is_some_and(|v| v.eq_ignore_ascii_case("refresh"));
                if refresh {
                    if let Some(target) = tag.attr("content").and_then(meta_refresh_target) {
                        return Some(("meta-refresh", target));
                    }
                }
            }
            Token::Open(tag) if tag.name == "script" => {
                script_without_src = tag.attr("src").is_none();
            }
            Token::Raw(body) if script_without_src => {
                script_without_src = false;
                if let Some(target) = js_redirect(body) {
                    return Some(("js", target));
                }
            }
            _ => {}
        }
    }
    None
}

/// The target of a refresh `content` value such as `0; url=/next`.
fn meta_refresh_target(content: &str) -> Option<String> {
    let idx = content.to_ascii_lowercase().find("url=")?;
    let rest = content[idx + 4..]
        .trim()
        .trim_matches(|c| c == '\'' || c == '"')
        .trim();
    (!rest.is_empty()).then(|| rest.to_string())
}

/// A script body that is exactly one redirect statement with a plain string literal target:
/// `location.href = "..."`, `location.replace("...")`, `location.assign("...")`,
/// `location = "..."`, each optionally prefixed by `window.`.
fn js_redirect(body: &str) -> Option<String> {
    let t = body.trim().trim_end_matches(';').trim();
    let t = t.strip_prefix("window.").unwrap_or(t);
    let arg = if let Some(rest) = t.strip_prefix("location.href") {
        rest.trim_start().strip_prefix('=')?
    } else if let Some(rest) = t
        .strip_prefix("location.replace")
        .or_else(|| t.strip_prefix("location.assign"))
    {
        rest.trim().strip_prefix('(')?.strip_suffix(')')?
    } else {
        t.strip_prefix("location")?.trim_start().strip_prefix('=')?
    };
    js_string(arg)
}

/// The contents of a single-quoted or double-quoted literal with no quote or concatenation inside.
fn js_string(s: &str) -> Option<String> {
    let s = s.trim();
    let quote = s.chars().next()?;
    if (quote != '"' && quote != '\'') || s.len() < 2 || !s.ends_with(quote) {
        return None;
    }
    let inner = &s[1..s.len() - 1];
    if inner.is_empty() || inner.contains(quote) || inner.contains('+') {
        return None;
    }
    Some(inner.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn meta_refresh_is_read() {
        let html =
            r#"<html><head><meta http-equiv="Refresh" content="0; URL='/next'"></head></html>"#;
        assert_eq!(
            client_redirect(html),
            Some(("meta-refresh", "/next".to_string()))
        );
        assert_eq!(
            client_redirect("<meta http-equiv=refresh content='5'>"),
            None
        );
    }

    #[test]
    fn only_simple_script_redirects_count() {
        assert_eq!(
            client_redirect("<script>window.location = \"/a\";</script>"),
            Some(("js", "/a".to_string()))
        );
        assert_eq!(
            client_redirect("<script>location.replace('/b')</script>"),
            Some(("js", "/b".to_string()))
        );
        assert_eq!(
            client_redirect("<script>location.href = '/c' + q</script>"),
            None
        );
        assert_eq!(
            client_redirect("<script>if (x) { location.href = '/d' }</script>"),
            None
        );
        assert_eq!(
            client_redirect("<script src=\"/x.js\">location.href = '/e'</script>"),
            None
        );
    }
}
