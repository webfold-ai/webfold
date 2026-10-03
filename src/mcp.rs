//! **mcp.rs — MCP server for webfold** — JSON-RPC 2.0 over stdio, zero new deps.
//!
//! Exposes the webfold crawling + SEO engine as an MCP server so AI agents
//! (Claude Code, OpenClaw, Hermes, etc.) can call it directly.
//!
//! ## Running
//! ```sh
//! # As a standalone binary
//! cargo run --bin webfold -- mcp
//!
//! # Or pipe any JSON-RPC request in:
//! echo '{"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":"seo_analyze","arguments":{"url":"https://example.com"}}}' | cargo run --bin webfold -- mcp
//! ```
//!
//! ## Protocol
//! MCP 2024-11-05 — JSON-RPC 2.0 over stdio:
//!   - Server reads requests from stdin, writes responses to stdout
//!   - Notifications (no id) are supported for progress / cancel
//!   - Transport: `stdio` (stdin/stdout byte streams)
//!
//! ## Implemented Tools
//!
//! | Tool | Description |
//! |---|---|
//! | `seo_analyze` | Fetch a URL, return structured SEO analysis |
//! | `scrape_page` | Acquire a URL through the acquisition coordinator; return markdown and the selected outcome |
//! | `search_crawl` | Search the crawl index with a term-frequency relevance score |
//! | `crawl_status` | Get current crawl state (active/idle, pages, failures) |
//! | `crawl_start` | Start a streaming crawl; returns immediately, events stream via notifications |
//! | `crawl_cancel` | Cancel the active crawl |
//!
//! ## Streaming crawl
//! `crawl_start` fires off an async crawl and returns immediately.  The crawl
//! runs in a background task, emitting `crawl/progress` JSON-RPC notifications
//! to stdout as pages are fetched.  The client receives events as they arrive
//! without waiting for the crawl to complete.

#[cfg(feature = "native")]
use std::io::{self, BufRead, Write as IoWrite};
#[cfg(feature = "native")]
use std::sync::{Arc, Mutex};

#[cfg(feature = "native")]
use std::marker::PhantomData;

#[cfg(feature = "native")]
use crate::streaming_crawl::streaming::{self, CrawlEvent, CrawlMetrics};
#[cfg(feature = "native")]
use crate::{
    crawl_index::{CrawlIndex, PageNode},
    fetch::{FetchBackend, FetchOptions},
    html_extract::{render, to_blocks},
    seo,
};

// ─────────────────────────────────────────────────────────────────────────────
// JSON-RPC types (no serde, pure std)
// ─────────────────────────────────────────────────────────────────────────────

#[derive(Debug, Clone)]
pub struct JsonRpcRequest {
    pub jsonrpc: String,
    pub id: Option<JsonValue>,
    pub method: String,
    pub params: JsonValue,
}

#[derive(Debug, Clone)]
pub enum JsonValue {
    Null,
    Bool(bool),
    Number(f64),
    String(String),
    Array(Vec<JsonValue>),
    Object(Vec<(String, JsonValue)>),
}

impl JsonValue {
    fn get(&self, key: &str) -> Option<&JsonValue> {
        match self {
            JsonValue::Object(fields) => fields.iter().find(|(k, _)| k == key).map(|(_, v)| v),
            _ => None,
        }
    }
    fn as_str(&self) -> Option<&str> {
        match self {
            JsonValue::String(s) => Some(s),
            _ => None,
        }
    }
    fn as_usize(&self) -> Option<usize> {
        match self {
            JsonValue::Number(n) => Some(*n as usize),
            _ => None,
        }
    }
    fn as_f64(&self) -> Option<f64> {
        match self {
            JsonValue::Number(n) => Some(*n),
            _ => None,
        }
    }
    /// A finite, non-negative, integral number. Fractional, negative and non-number
    /// values are `None`, so a caller cannot silently accept a truncated budget.
    fn as_u64(&self) -> Option<u64> {
        match self {
            JsonValue::Number(n) if n.is_finite() && n.fract() == 0.0 && *n >= 0.0 => {
                Some(*n as u64)
            }
            _ => None,
        }
    }
    fn as_bool(&self) -> Option<bool> {
        match self {
            JsonValue::Bool(b) => Some(*b),
            _ => None,
        }
    }
    fn as_array(&self) -> Option<&[JsonValue]> {
        match self {
            JsonValue::Array(a) => Some(a),
            _ => None,
        }
    }
}

/// `timeout_seconds` as a whole number, or `default` when absent or unusable.
fn timeout_arg(args: &JsonValue, default: u64) -> u64 {
    args.get("timeout_seconds")
        .and_then(|v| v.as_f64())
        .filter(|v| *v > 0.0)
        .map(|v| v as u64)
        .unwrap_or(default)
}

fn serde_json_value_to_json_value(v: &serde_json::Value) -> JsonValue {
    match v {
        serde_json::Value::Null => JsonValue::Null,
        serde_json::Value::Bool(b) => JsonValue::Bool(*b),
        serde_json::Value::Number(n) => JsonValue::Number(n.as_f64().unwrap_or(0.0)),
        serde_json::Value::String(s) => JsonValue::String(s.clone()),
        serde_json::Value::Array(arr) => {
            JsonValue::Array(arr.iter().map(serde_json_value_to_json_value).collect())
        }
        serde_json::Value::Object(obj) => JsonValue::Object(
            obj.iter()
                .map(|(k, v)| (k.clone(), serde_json_value_to_json_value(v)))
                .collect(),
        ),
    }
}

/// The inverse of [`serde_json_value_to_json_value`].
///
/// Needed wherever a request argument has to be deserialized into a typed
/// struct — the metrics document behind `score_user` is the first. Round-tripping
/// through `serde_json::Value` rather than hand-writing a field-by-field mapper
/// means a new field on the struct is picked up automatically.
fn json_value_to_serde(v: &JsonValue) -> serde_json::Value {
    match v {
        JsonValue::Null => serde_json::Value::Null,
        JsonValue::Bool(b) => serde_json::Value::Bool(*b),
        JsonValue::Number(n) => serde_json::Number::from_f64(*n)
            .map(serde_json::Value::Number)
            .unwrap_or(serde_json::Value::Null),
        JsonValue::String(s) => serde_json::Value::String(s.clone()),
        JsonValue::Array(a) => {
            serde_json::Value::Array(a.iter().map(json_value_to_serde).collect())
        }
        JsonValue::Object(o) => serde_json::Value::Object(
            o.iter()
                .map(|(k, v)| (k.clone(), json_value_to_serde(v)))
                .collect(),
        ),
    }
}

fn parse_value(s: &str) -> Option<JsonValue> {
    let s = s.trim();
    if s == "null" {
        return Some(JsonValue::Null);
    }
    if s == "true" {
        return Some(JsonValue::Bool(true));
    }
    if s == "false" {
        return Some(JsonValue::Bool(false));
    }
    if s.starts_with('"') {
        let end = s[1..].find('"')? + 1;
        let inner = &s[1..end];
        let unescaped: String = inner
            .replace("\\\"", "\"")
            .replace("\\\\", "\\")
            .replace("\\n", "\n")
            .replace("\\t", "\t");
        return Some(JsonValue::String(unescaped));
    }
    if s.starts_with('[') {
        let mut depth = 0;
        let mut items = Vec::new();
        let content = &s[1..s.len() - 1];
        let mut start = 0;
        for (i, c) in content.char_indices() {
            match c {
                '[' | '{' => depth += 1,
                ']' | '}' => depth -= 1,
                ',' if depth == 0 => {
                    let item = content[start..i].trim();
                    if !item.is_empty() {
                        items.push(parse_value(item)?);
                    }
                    start = i + 1;
                }
                _ => {}
            }
        }
        let last = content[start..].trim();
        if !last.is_empty() {
            items.push(parse_value(last)?);
        }
        return Some(JsonValue::Array(items));
    }
    if s.starts_with('{') {
        let mut fields = Vec::new();
        let content = &s[1..s.len() - 1];
        let mut depth = 0;
        let mut start = 0;
        let mut in_string = false;
        let mut escaped = false;
        for (i, c) in content.char_indices() {
            if escaped {
                escaped = false;
                continue;
            }
            match c {
                '"' => {
                    in_string = !in_string;
                }
                '\\' if in_string => {
                    escaped = true;
                }
                '{' | '[' => depth += 1,
                '}' | ']' => depth -= 1,
                ':' if !in_string && depth == 0 => {
                    let key_raw = content[start..i].trim();
                    if key_raw.starts_with('"') {
                        let key_end = key_raw[1..].find('"')? + 1;
                        let key = &key_raw[1..key_end];
                        let val_start = i + 1;
                        let mut val_depth = 0;
                        let mut val_in_str = false;
                        let mut val_escaped = false;
                        let mut val_end = start;
                        for (j, vc) in content[val_start..].char_indices() {
                            if val_escaped {
                                val_escaped = false;
                                continue;
                            }
                            match vc {
                                '"' => val_in_str = !val_in_str,
                                '\\' if val_in_str => val_escaped = true,
                                '{' | '[' if !val_in_str => val_depth += 1,
                                '}' | ']' if !val_in_str => {
                                    if val_depth == 0 {
                                        val_end = val_start + j;
                                        break;
                                    }
                                    val_depth -= 1;
                                }
                                ',' if !val_in_str && val_depth == 0 => {
                                    val_end = val_start + j;
                                    break;
                                }
                                _ => {}
                            }
                        }
                        if val_end == start {
                            val_end = content.len();
                        }
                        let val_raw = content[val_start..val_end].trim();
                        if let Some(val) = parse_value(val_raw) {
                            fields.push((key.to_string(), val));
                        }
                        start = val_end + 1;
                    }
                }
                _ => {}
            }
        }
        return Some(JsonValue::Object(fields));
    }
    if s.chars()
        .all(|c| c.is_ascii_digit() || c == '.' || c == '-')
    {
        if let Ok(n) = s.parse::<f64>() {
            return Some(JsonValue::Number(n));
        }
    }
    None
}

fn parse_request(line: &str) -> Option<JsonRpcRequest> {
    let v = parse_value(line.trim())?;
    let jsonrpc = v.get("jsonrpc")?.as_str()?.to_string();
    let method = v.get("method")?.as_str()?.to_string();
    let id = v.get("id").cloned();
    let params = v.get("params").cloned().unwrap_or(JsonValue::Null);
    Some(JsonRpcRequest {
        jsonrpc,
        id,
        method,
        params,
    })
}

fn json_error(code: i32, message: &str, id: Option<JsonValue>) -> String {
    let id_str = match id {
        Some(JsonValue::Number(n)) => format!("{}", n.round() as i64),
        Some(JsonValue::String(s)) => format!(r#""{}""#, s),
        _ => "null".to_string(),
    };
    format!(
        r#"{{"jsonrpc":"2.0","error":{{"code":{},"message":"{}"}},"id":{}}}"#,
        code, message, id_str
    )
}

fn json_result(result: &JsonValue, id: Option<JsonValue>) -> String {
    let id_str = match id {
        Some(JsonValue::Number(n)) => format!("{}", n.round() as i64),
        Some(JsonValue::String(s)) => format!(r#""{}""#, s),
        _ => "null".to_string(),
    };
    let result_str = json_value_to_string(result);
    format!(
        r#"{{"jsonrpc":"2.0","result":{},"id":{}}}"#,
        result_str, id_str
    )
}

fn json_value_to_string(v: &JsonValue) -> String {
    match v {
        JsonValue::Null => "null".into(),
        JsonValue::Bool(true) => "true".into(),
        JsonValue::Bool(false) => "false".into(),
        JsonValue::Number(n) => {
            if n.fract() == 0.0 && n.abs() < 1e15 {
                format!("{}", *n as i64)
            } else {
                format!("{}", n)
            }
        }
        JsonValue::String(s) => {
            let escaped = s
                .replace('\\', "\\\\")
                .replace('"', "\\\"")
                .replace('\n', "\\n")
                .replace('\t', "\\t");
            format!(r#""{}""#, escaped)
        }
        JsonValue::Array(arr) => {
            let items: Vec<String> = arr.iter().map(json_value_to_string).collect();
            format!("[{}]", items.join(","))
        }
        JsonValue::Object(fields) => {
            let pairs: Vec<String> = fields
                .iter()
                .map(|(k, v)| format!(r#""{}":{}"#, k, json_value_to_string(v)))
                .collect();
            format!("{{{}}}", pairs.join(","))
        }
    }
}

// ─────────────────────────────────────────────────────────────────────────────
// Tool definitions (MCP schema)
// ─────────────────────────────────────────────────────────────────────────────

struct ToolDef {
    name: &'static str,
    description: &'static str,
    input_schema: &'static str,
}

const TOOLS: &[ToolDef] = &[
    ToolDef {
        name: "media_platforms",
        description: "List the cloud share platforms webfold can acquire images from (iCloud, Dropbox, Google Photos, Google Drive; plus recognised-but-unimplemented OneDrive, Imgur, Flickr) and the video platforms served through yt-dlp.",
        input_schema: r#"{"type":"object","properties":{}}"#,
    },
    ToolDef {
        name: "media_pull",
        description: "Resolve a public cloud share link (iCloud Photos, Dropbox, Google Photos, Google Drive) to the underlying image and return its metadata. Refuses a video rather than returning a poster frame. Does not write to disk.",
        input_schema: r#"{"type":"object","properties":{"url":{"type":"string","description":"The share link"},"timeout_seconds":{"type":"number","description":"Page-load deadline in seconds (default 60)"}},"required":["url"]}"#,
    },
    ToolDef {
        name: "media_formats",
        description: "Probe a video URL (YouTube, X, Instagram, Threads, TikTok, and 1,800 more via yt-dlp) and list selectable formats with resolution, codec and estimated size. Returns base64 for the audio-only option rather than writing a file.",
        input_schema: r#"{"type":"object","properties":{"url":{"type":"string","description":"The video URL"},"timeout_seconds":{"type":"number","description":"Probe deadline in seconds (default 60)"}},"required":["url"]}"#,
    },
    ToolDef {
        name: "osint_ip_geo",
        description: "Geolocate a public IP address: country, region, city, coordinates, map link, ASN, ISP and timezone, from ipwho.is. Private and reserved addresses are refused — they have no public geolocation. The answer describes where a network announces from, not where a device or a person is.",
        input_schema: r#"{"type":"object","properties":{"ip":{"type":"string","description":"The IPv4 or IPv6 address"},"timeout_seconds":{"type":"number","description":"Deadline in seconds (default 20)"}},"required":["ip"]}"#,
    },
    ToolDef {
        name: "osint_self_ip",
        description: "This host's own public IP address, geolocated. Two requests: the address from ipify, then the geolocation for it.",
        input_schema: r#"{"type":"object","properties":{"timeout_seconds":{"type":"number","description":"Deadline in seconds (default 20)"}}}"#,
    },
    ToolDef {
        name: "osint_phone",
        description: "Parse, validate and format a phone number: E.164, international, national and RFC 3966 forms, region, country, validity and line type. `valid` is three-state — true, false, or null when the numbering plan on file cannot decide, and null is not 'invalid'. Carrier and geocoder are null by design: they need HLR-grade prefix data webfold does not ship.",
        input_schema: r#"{"type":"object","properties":{"number":{"type":"string","description":"The number, with or without a +country code"},"region":{"type":"string","description":"ISO 3166-1 alpha-2 region used to interpret a number with no +country code (default ID, matching upstream GhostTrack)"}},"required":["number"]}"#,
    },
    ToolDef {
        name: "osint_username",
        description: "Probe a table of social platforms for one username and report a verdict per site: FOUND, NOT_FOUND, INCONCLUSIVE or RETIRED. INCONCLUSIVE means the platform refused to answer — blocked, throttled, down, or an app shell — and is explicitly NOT evidence the account is absent. Three platforms answer 200 for any handle and are always inconclusive; upstream's status-only test reports every username as found on those.",
        input_schema: r#"{"type":"object","properties":{"username":{"type":"string","description":"The handle to probe"},"sites":{"type":"array","items":{"type":"string"},"description":"Site keys to probe (see osint_sites). Omit for every live site."},"concurrency":{"type":"number","description":"Sites probed at once (default 8)"},"timeout_seconds":{"type":"number","description":"Per-request deadline in seconds (default 15)"}},"required":["username"]}"#,
    },
    ToolDef {
        name: "osint_sites",
        description: "The username probe table: every site, its URL template, whether it is live or retired, and how much of a response counts as evidence for it.",
        input_schema: r#"{"type":"object","properties":{}}"#,
    },
    ToolDef {
        name: "osint_capabilities",
        description: "What the OSINT face can and cannot answer: geolocation caveats, which phone fields are unimplemented and why, numbering-plan coverage against libphonenumber's, and the username verdict set. Read this before quoting any other osint_* result.",
        input_schema: r#"{"type":"object","properties":{}}"#,
    },
    ToolDef {
        name: "score_user",
        description: "Deterministic 0-100 value and trust score for a GitHub account, with a five-tier verdict, the six-dimension breakdown, risk assessment and red flags. No LLM, no auth, no network: a metrics document goes in and the same score comes out every time.",
        input_schema: r#"{"type":"object","properties":{"metrics":{"type":"object","description":"A RawMetrics document: username, account_age_years, contribution_years_active, merged_pr_count, followers, and the rest. Optional fields may be omitted; an omitted metric is zero evidence, never a poison value."}},"required":["metrics"]}"#,
    },
    ToolDef {
        name: "compare_users",
        description: "Head-to-head deterministic comparison of two scored GitHub accounts, returning the winner and the score gap. Symmetric except for the sign of the gap.",
        input_schema: r#"{"type":"object","properties":{"a":{"type":"object","description":"RawMetrics for the first account"},"b":{"type":"object","description":"RawMetrics for the second account"}},"required":["a","b"]}"#,
    },
    ToolDef {
        name: "user_badge",
        description: "Render a score badge as standalone SVG for a GitHub account, from a metrics document. Safe to embed in a README: every interpolated value is XML-escaped.",
        input_schema: r#"{"type":"object","properties":{"metrics":{"type":"object","description":"A RawMetrics document"},"variant":{"type":"string","enum":["badge","card","mini"],"description":"Which SVG to emit (default badge)"}},"required":["metrics"]}"#,
    },
    ToolDef {
        name: "seo_analyze",
        description: "Fetch a URL and return a full structured SEO analysis: title, meta description, headings, OG tags, Twitter cards, JSON-LD schema, word count, link counts, emails, phone numbers, social handles, and quality signals.",
        input_schema: r#"{"type":"object","properties":{"url":{"type":"string","description":"The URL to analyze"}},"required":["url"]}"#,
    },
    ToolDef {
        name: "scrape_page",
        description: "Acquire a URL and return clean markdown plus the acquisition outcome the coordinator selected (strategy, action budget, and the OpenAPI operation when a documentation shell supplied one).",
        input_schema: r#"{"type":"object","properties":{"url":{"type":"string","description":"The URL to scrape"},"action_budget":{"type":"number","description":"Finite count of top-level acquisition actions: the initial fetch, one selected-operation specification fetch, and a headless navigation (default 3; 0 refuses before any request)"},"timeout_seconds":{"type":"number","description":"Whole-acquisition deadline in seconds (default 30)"}},"required":["url"]}"#,
    },
    ToolDef {
        name: "extract_reel",
        description: "Extract a video reel (Instagram Reels, TikTok, YouTube Shorts) and return structured metadata: caption, hashtags, mentions, music, author, like_count, comment_count, view_count, and platform. Falls back to og: meta if JS auth-gated.",
        input_schema: r#"{"type":"object","properties":{"url":{"type":"string","description":"The reel URL"},"auth_cookies":{"type":"string","description":"Optional semicolon-separated cookie string for auth-gated content (e.g. sessionid, csrftoken)"}},"required":["url"]}"#,
    },
    ToolDef {
        name: "search_crawl",
        description: "Search the crawl index using a term-frequency relevance score: query-term boundary matches normalised by the log of page length. Returns ranked results with scores.",
        input_schema: r#"{"type":"object","properties":{"query":{"type":"string","description":"The search query"},"limit":{"type":"number","description":"Max results to return (default 10)"}},"required":["query"]}"#,
    },
    ToolDef {
        name: "crawl_start",
        description: "Start a streaming crawl. Returns immediately with a session id; progress events are emitted as JSON-RPC notifications to stdout.",
        input_schema: r#"{"type":"object","properties":{"url":{"type":"string","description":"The starting URL"},"max_pages":{"type":"number","description":"Maximum pages to crawl (default 50)"},"max_depth":{"type":"number","description":"Maximum link-follow depth (default 3)"},"rate_limit_ms":{"type":"number","description":"Minimum ms between requests to the same domain (default 1000)"}},"required":["url"]}"#,
    },
    ToolDef {
        name: "crawl_status",
        description: "Get the status of the active crawl session.",
        input_schema: r#"{"type":"object","properties":{"session_id":{"type":"string","description":"The session id returned by crawl_start"}}}"#,
    },
    ToolDef {
        name: "crawl_cancel",
        description: "Cancel the active crawl session.",
        input_schema: r#"{"type":"object","properties":{"session_id":{"type":"string","description":"The session id returned by crawl_start"}}}"#,
    },
    ToolDef {
        name: "batch_scrape",
        description: "Scrape multiple URLs concurrently. Returns an array of page records with markdown and metadata. Failed URLs are listed in the errors field.",
        input_schema: r#"{"type":"object","properties":{"urls":{"type":"array","items":{"type":"string"},"description":"List of URLs to scrape concurrently"},"concurrency":{"type":"number","description":"Max concurrent requests (default 8, max 64)"}},"required":["urls"]}"#,
    },
    ToolDef {
        name: "summarize",
        description: "Summarize a page into a short paragraph. Uses the page's existing summary if present in the record, otherwise generates one.",
        input_schema: r#"{"type":"object","properties":{"url":{"type":"string","description":"The URL to summarize"},"max_words":{"type":"number","description":"Maximum word count for the summary (default 80)"}},"required":["url"]}"#,
    },
    ToolDef {
        name: "extract_structured",
        description: "Extract structured data from a page's markdown using a JSON schema. The schema can be a product, article, FAQ, or any structured type — returns matched fields.",
        input_schema: r#"{"type":"object","properties":{"url":{"type":"string","description":"The URL to extract from"},"schema":{"type":"object","description":"JSON Schema describing the fields to extract"},"schema_type":{"type":"string","description":"Named schema type hint: product, article, faq, person, event, or custom"}},"required":["url","schema"]}"#,
    },
    ToolDef {
        name: "brand_assets",
        description: "Extract brand assets from a URL: favicon, Open Graph images, theme colors, font families, and social profile handles.",
        input_schema: r#"{"type":"object","properties":{"url":{"type":"string","description":"The URL to extract brand assets from"}},"required":["url"]}"#,
    },
    ToolDef {
        name: "diff_snapshots",
        description: "Compare two URL snapshots and return a block-level diff with added, removed, and changed sections, plus a summary.",
        input_schema: r#"{"type":"object","properties":{"url":{"type":"string","description":"The URL that was snapshotted"},"before":{"type":"string","description":"The previous snapshot (markdown)"},"after":{"type":"string","description":"The current snapshot (markdown)"}},"required":["url","before","after"]}"#,
    },
    ToolDef {
        name: "sitemap_map",
        description: "Fetch and parse a sitemap (or sitemap index) and return all discovered URLs with their lastmod, changefreq, and priority metadata. Does not fetch page content.",
        input_schema: r#"{"type":"object","properties":{"url":{"type":"string","description":"The sitemap or sitemap-index URL"}},"required":["url"]}"#,
    },
    ToolDef {
        name: "sitemap_urls",
        description: "Fetch a sitemap (or sitemap index) and return a flat list of all URL strings found. Does not fetch page content.",
        input_schema: r#"{"type":"object","properties":{"url":{"type":"string","description":"The sitemap or sitemap-index URL"}},"required":["url"]}"#,
    },
    ToolDef {
        name: "web_search",
        description: "Search the web via DuckDuckGo HTML and return structured results: rank, title, URL, and snippet. Useful for SERP analysis and competitive research.",
        input_schema: r#"{"type":"object","properties":{"query":{"type":"string","description":"The search query"},"count":{"type":"number","description":"Number of results to return (default 10, max 50)"}},"required":["query"]}"#,
    },
    ToolDef {
        name: "run_job",
        description: "Run one or more analysis checks against a URL from a single fetch: seo, tells (AI-writing-tell density), pii, brand, security_headers, tech_stack, dns, whois, ssl_chain. Returns one result object per requested check kind. Omit `checks` to run all of them.",
        input_schema: r#"{"type":"object","properties":{"url":{"type":"string","description":"The URL to run checks against"},"checks":{"type":"array","items":{"type":"string","enum":["seo","tells","pii","brand","security_headers","tech_stack","dns","whois","ssl_chain"]},"description":"Which checks to run (default: all)"}},"required":["url"]}"#,
    },
    ToolDef {
        name: "capture_screenshot",
        description: "Fetch a URL and render it through webfold's own layout/paint pipeline into a PNG or JPEG screenshot (base64-encoded). Real layout/color fidelity for text, boxes, and borders — no images, gradients, or border-radius rounding (see PaintOp's own known limits). Not pixel-identical to a real browser; this is webfold's native, non-Chromium render, the same one CDP's Page.captureScreenshot uses.",
        input_schema: r#"{"type":"object","properties":{"url":{"type":"string","description":"The URL to screenshot"},"format":{"type":"string","enum":["png","jpeg"],"description":"Image format (default png)"},"quality":{"type":"number","description":"JPEG quality 1-100 (ignored for png, default 80)"},"width":{"type":"number","description":"Viewport width in px (default 1920)"},"height":{"type":"number","description":"Viewport height in px (default 1080)"}},"required":["url"]}"#,
    },
];

// ─────────────────────────────────────────────────────────────────────────────
// Crawl state shared between the background task and the main loop
// ─────────────────────────────────────────────────────────────────────────────

/// All state for one active crawl session.
#[cfg(feature = "native")]
struct CrawlSession {
    url: String,
    metrics: streaming::CrawlMetrics,
    cancelled: bool,
}

#[cfg(feature = "native")]
struct CrawlState<B: FetchBackend + ?Sized> {
    active: Option<CrawlSession>,
    index: Arc<Mutex<CrawlIndex<dyn FetchBackend>>>,
    _phantom: PhantomData<B>,
}

/// In-process proxy pool for the `proxy_pool` tool: a rotating set of proxy URLs with a strategy.
/// `round_robin` hands out proxies in turn; `sticky_session` maps a session id to a fixed proxy.
/// One process-global pool (the tool schema keys stickiness by session id, not by pool id).
#[derive(Default)]
struct ProxyPoolState {
    proxies: Vec<String>,
    strategy: String,
    cursor: usize,
    sticky: std::collections::HashMap<String, usize>,
}

#[cfg(feature = "native")]
static PROXY_POOL: std::sync::OnceLock<Mutex<ProxyPoolState>> = std::sync::OnceLock::new();

#[cfg(feature = "native")]
fn proxy_pool() -> &'static Mutex<ProxyPoolState> {
    PROXY_POOL.get_or_init(|| Mutex::new(ProxyPoolState::default()))
}

// ─────────────────────────────────────────────────────────────────────────────
// MCP protocol responses
// ─────────────────────────────────────────────────────────────────────────────

fn list_tools_result() -> JsonValue {
    let tools: Vec<JsonValue> = TOOLS
        .iter()
        .map(|t| {
            let schema: serde_json::Value = serde_json::from_str(t.input_schema).unwrap();
            JsonValue::Object(vec![
                ("name".to_string(), JsonValue::String(t.name.to_string())),
                (
                    "description".to_string(),
                    JsonValue::String(t.description.to_string()),
                ),
                (
                    "inputSchema".to_string(),
                    serde_json_value_to_json_value(&schema),
                ),
            ])
        })
        .collect();
    JsonValue::Object(vec![("tools".to_string(), JsonValue::Array(tools))])
}

fn error_result(code: i32, message: &str) -> String {
    format!(
        r#"{{"jsonrpc":"2.0","error":{{"code":{},"message":"{}"}},"id":null}}"#,
        code, message
    )
}

fn notification(method: &str, params: &JsonValue) -> String {
    format!(
        r#"{{"jsonrpc":"2.0","method":"{}","params":{}}}"#,
        method,
        json_value_to_string(params)
    )
}

// ─────────────────────────────────────────────────────────────────────────────
// Event → JSON-RPC notification
// ─────────────────────────────────────────────────────────────────────────────

#[cfg(feature = "native")]
fn crawl_event_to_notification(
    event: &CrawlEvent,
    pages_fetched: usize,
    pages_failed: usize,
    retries: usize,
    bytes_downloaded: u64,
) -> String {
    let params = match event {
        CrawlEvent::Discovered { url, depth } => JsonValue::Object(vec![
            (
                "type".to_string(),
                JsonValue::String("discovered".to_string()),
            ),
            ("url".to_string(), JsonValue::String(url.clone())),
            ("depth".to_string(), JsonValue::Number(*depth as f64)),
            (
                "pages_fetched".to_string(),
                JsonValue::Number(pages_fetched as f64),
            ),
            (
                "pages_failed".to_string(),
                JsonValue::Number(pages_failed as f64),
            ),
            ("retries".to_string(), JsonValue::Number(retries as f64)),
            (
                "bytes_downloaded".to_string(),
                JsonValue::Number(bytes_downloaded as f64),
            ),
        ]),
        CrawlEvent::Fetched {
            url,
            status,
            outlinks,
            depth,
        } => JsonValue::Object(vec![
            ("type".to_string(), JsonValue::String("fetched".to_string())),
            ("url".to_string(), JsonValue::String(url.clone())),
            ("status".to_string(), JsonValue::Number(*status as f64)),
            (
                "outlinks".to_string(),
                JsonValue::Array(
                    outlinks
                        .iter()
                        .map(|u| JsonValue::String(u.clone()))
                        .collect(),
                ),
            ),
            ("depth".to_string(), JsonValue::Number(*depth as f64)),
            (
                "pages_fetched".to_string(),
                JsonValue::Number(pages_fetched as f64),
            ),
            (
                "pages_failed".to_string(),
                JsonValue::Number(pages_failed as f64),
            ),
            ("retries".to_string(), JsonValue::Number(retries as f64)),
            (
                "bytes_downloaded".to_string(),
                JsonValue::Number(bytes_downloaded as f64),
            ),
        ]),
        CrawlEvent::Failed {
            url,
            error,
            retries_left,
        } => JsonValue::Object(vec![
            ("type".to_string(), JsonValue::String("failed".to_string())),
            ("url".to_string(), JsonValue::String(url.clone())),
            ("error".to_string(), JsonValue::String(error.clone())),
            (
                "retries_left".to_string(),
                JsonValue::Number(*retries_left as f64),
            ),
            (
                "pages_fetched".to_string(),
                JsonValue::Number(pages_fetched as f64),
            ),
            (
                "pages_failed".to_string(),
                JsonValue::Number(pages_failed as f64),
            ),
            ("retries".to_string(), JsonValue::Number(retries as f64)),
            (
                "bytes_downloaded".to_string(),
                JsonValue::Number(bytes_downloaded as f64),
            ),
        ]),
        CrawlEvent::Retried { url, status } => JsonValue::Object(vec![
            ("type".to_string(), JsonValue::String("retried".to_string())),
            ("url".to_string(), JsonValue::String(url.clone())),
            ("status".to_string(), JsonValue::Number(*status as f64)),
            // The counters travel with every progress notification, so a client reading
            // only `retried` still sees the totals. `pages_fetched` here is the count of
            // `Fetched` events, and the crawler sends `Fetched` for the retried page as
            // well, so the recovered page is included once — not twice, and not under
            // `pages_failed`.
            (
                "pages_fetched".to_string(),
                JsonValue::Number(pages_fetched as f64),
            ),
            (
                "pages_failed".to_string(),
                JsonValue::Number(pages_failed as f64),
            ),
            ("retries".to_string(), JsonValue::Number(retries as f64)),
            (
                "bytes_downloaded".to_string(),
                JsonValue::Number(bytes_downloaded as f64),
            ),
        ]),
        CrawlEvent::Done {
            total_fetched,
            total_failed,
        } => JsonValue::Object(vec![
            ("type".to_string(), JsonValue::String("done".to_string())),
            (
                "total_fetched".to_string(),
                JsonValue::Number(*total_fetched as f64),
            ),
            (
                "total_failed".to_string(),
                JsonValue::Number(*total_failed as f64),
            ),
            (
                "urls_discovered".to_string(),
                JsonValue::Number(pages_fetched as f64),
            ),
            ("retries".to_string(), JsonValue::Number(retries as f64)),
            (
                "bytes_downloaded".to_string(),
                JsonValue::Number(bytes_downloaded as f64),
            ),
        ]),
    };
    notification("crawl/progress", &params)
}

// ─────────────────────────────────────────────────────────────────────────────
// Tool handlers (native-only, require network)
// ─────────────────────────────────────────────────────────────────────────────

#[cfg(feature = "native")]
async fn handle_tool(
    name: &str,
    args: &JsonValue,
    backend: Arc<dyn FetchBackend>,
    crawl_state: Arc<Mutex<CrawlState<dyn FetchBackend>>>,
    session_counter: Arc<Mutex<u64>>,
    stdout: Arc<Mutex<dyn IoWrite + Send>>,
) -> Result<JsonValue, String> {
    match name {
        "media_platforms" => Ok(JsonValue::Object(vec![(
            "share_platforms".to_string(),
            JsonValue::Array(
                [
                    ("icloud", "iCloud Photos", true),
                    ("dropbox", "Dropbox", true),
                    ("gphotos", "Google Photos", true),
                    ("gdrive", "Google Drive", true),
                    ("onedrive", "OneDrive", false),
                    ("imgur", "Imgur", false),
                    ("flickr", "Flickr", false),
                ]
                .iter()
                .map(|(k, l, ok)| {
                    JsonValue::Object(vec![
                        ("key".to_string(), JsonValue::String((*k).to_string())),
                        ("label".to_string(), JsonValue::String((*l).to_string())),
                        ("supported".to_string(), JsonValue::Bool(*ok)),
                    ])
                })
                .collect(),
            ),
        ), (
            "video_platforms".to_string(),
            JsonValue::Array(
                crate::media::platform::video_platforms()
                    .into_iter()
                    .map(|(k, l)| {
                        JsonValue::Object(vec![
                            ("key".to_string(), JsonValue::String(k.to_string())),
                            ("label".to_string(), JsonValue::String(l.to_string())),
                        ])
                    })
                    .collect(),
            ),
        )])),

        "media_pull" => {
            let url = args.get("url").and_then(|v| v.as_str()).ok_or("missing url")?;
            let timeout = args
                .get("timeout_seconds")
                .and_then(|v| v.as_f64())
                .map(|v| v as u64)
                .unwrap_or(crate::media::DEFAULT_TIMEOUT_SECS);
            let platform = crate::media::detect_platform(url);
            let resolution = crate::media::share::resolve_share(url, timeout)
                .await
                .map_err(|e| e.to_string())?;
            let got = crate::media::share::download_asset(&resolution, timeout)
                .await
                .map_err(|e| e.to_string())?;
            Ok(JsonValue::Object(vec![
                ("platform".to_string(), JsonValue::String(platform.key().to_string())),
                ("source_url".to_string(), JsonValue::String(got.asset.source_url.clone())),
                ("method".to_string(), JsonValue::String(got.asset.method.clone())),
                ("content_type".to_string(), JsonValue::String(got.asset.content_type.clone())),
                ("size".to_string(), JsonValue::Number(got.asset.size as f64)),
                ("datetime".to_string(), JsonValue::String(got.asset.datetime.clone().unwrap_or_default())),
                (
                    "base64".to_string(),
                    JsonValue::String(crate::media::base64_encode(&got.bytes)),
                ),
            ]))
        }

        "media_formats" => {
            let url = args.get("url").and_then(|v| v.as_str()).ok_or("missing url")?;
            let timeout = args
                .get("timeout_seconds")
                .and_then(|v| v.as_f64())
                .map(|v| v as u64)
                .unwrap_or(crate::media::DEFAULT_TIMEOUT_SECS);
            let binary = crate::media::video::resolve_binary(true)
                .await
                .map_err(|e| e.to_string())?
                .ok_or("yt-dlp is not installed and could not be fetched automatically")?;
            let info = crate::media::video::probe(binary.path(), url, timeout)
                .await
                .map_err(|e| e.to_string())?;
            Ok(JsonValue::Object(vec![
                ("platform".to_string(), JsonValue::String(info.platform.key().to_string())),
                ("title".to_string(), JsonValue::String(info.title.unwrap_or_default())),
                ("duration_display".to_string(), JsonValue::String(info.duration_display.clone())),
                (
                    "formats".to_string(),
                    JsonValue::Array(
                        info.formats
                            .iter()
                            .map(|f| {
                                JsonValue::Object(vec![
                                    ("index".to_string(), JsonValue::Number(f.index as f64)),
                                    ("id".to_string(), JsonValue::String(f.id.clone())),
                                    ("label".to_string(), JsonValue::String(f.label())),
                                    ("size_display".to_string(), JsonValue::String(f.size_display())),
                                    ("has_video".to_string(), JsonValue::Bool(f.has_video)),
                                    ("has_audio".to_string(), JsonValue::Bool(f.has_audio)),
                                ])
                            })
                            .collect(),
                    ),
                ),
            ]))
        }

        "score_user" | "compare_users" | "user_badge" => {
            let metrics_from = |v: Option<&JsonValue>| -> Result<crate::gh::RawMetrics, String> {
                let v = v.ok_or("missing metrics")?;
                let serde_value = json_value_to_serde(v);
                serde_json::from_value(serde_value)
                    .map_err(|e| format!("metrics document did not parse: {e}"))
            };
            match name {
                "osint_ip_geo" => {
                    let ip = args.get("ip").and_then(|v| v.as_str()).ok_or("missing ip")?;
                    let timeout = timeout_arg(args, crate::osint::ip::DEFAULT_TIMEOUT_SECS);
                    let g = crate::osint::ip::lookup(ip, timeout)
                        .await
                        .map_err(|e| e.to_string())?;
                    Ok(serde_json_value_to_json_value(&serde_json::to_value(&g).unwrap_or_default()))
                }
                "osint_self_ip" => {
                    let timeout = timeout_arg(args, crate::osint::ip::DEFAULT_TIMEOUT_SECS);
                    let g = crate::osint::ip::self_report(timeout)
                        .await
                        .map_err(|e| e.to_string())?;
                    Ok(serde_json_value_to_json_value(&serde_json::to_value(&g).unwrap_or_default()))
                }
                "osint_phone" => {
                    let number = args.get("number").and_then(|v| v.as_str()).ok_or("missing number")?;
                    let region = args.get("region").and_then(|v| v.as_str()).unwrap_or("ID");
                    let info = crate::osint::phone::inspect(number, region).map_err(|e| e.to_string())?;
                    Ok(serde_json_value_to_json_value(&serde_json::to_value(&info).unwrap_or_default()))
                }
                "osint_username" => {
                    let username = args.get("username").and_then(|v| v.as_str()).ok_or("missing username")?;
                    let timeout = timeout_arg(args, crate::osint::username::DEFAULT_TIMEOUT_SECS);
                    let concurrency = args
                        .get("concurrency")
                        .and_then(|v| v.as_f64())
                        .map(|v| v as usize)
                        .unwrap_or(crate::osint::username::DEFAULT_CONCURRENCY);
                    // An explicit `sites` list is honoured verbatim, including a
                    // retired key: the caller asked for that platform by name and
                    // gets its verdict, which is RETIRED rather than an error.
                    let selected: Vec<&'static crate::osint::Site> = match args.get("sites") {
                        Some(JsonValue::Array(keys)) => keys
                            .iter()
                            .filter_map(|k| k.as_str())
                            .map(|k| {
                                crate::osint::sites::site_by_key(k)
                                    .ok_or_else(|| format!("no site keyed {k:?}"))
                            })
                            .collect::<Result<Vec<_>, String>>()?,
                        _ => crate::osint::sites::default_sites(),
                    };
                    let r = crate::osint::username::probe_username(
                        username,
                        &selected,
                        concurrency,
                        timeout,
                        crate::osint::username::DEFAULT_RATE_LIMIT_MS,
                    )
                    .await
                    .map_err(|e| e.to_string())?;
                    Ok(serde_json_value_to_json_value(&serde_json::to_value(&r).unwrap_or_default()))
                }
                "osint_sites" => {
                    let rows: Vec<serde_json::Value> = crate::osint::sites::SITES
                        .iter()
                        .map(|s| {
                            serde_json::json!({
                                "key": s.key,
                                "label": s.label,
                                "template": s.template,
                                "retired": s.retired,
                                "signal": format!("{:?}", s.signal),
                                "not_found_markers": s.not_found_markers,
                                "note": s.note,
                            })
                        })
                        .collect();
                    Ok(serde_json_value_to_json_value(&serde_json::json!({
                        "schema_version": crate::osint::SCHEMA_VERSION,
                        "live": crate::osint::sites::default_sites().len(),
                        "total": crate::osint::sites::SITES.len(),
                        "sites": rows,
                    })))
                }
                "osint_capabilities" => {
                    Ok(serde_json_value_to_json_value(&crate::osint::capabilities()))
                }
                "score_user" => {
                    let m = metrics_from(args.get("metrics"))?;
                    let s = crate::gh::score(&m);
                    let payload = crate::gh::score_response(&m.username, &s);
                    Ok(serde_json_value_to_json_value(&payload))
                }
                "compare_users" => {
                    let a = metrics_from(args.get("a"))?;
                    let b = metrics_from(args.get("b"))?;
                    let sa = crate::gh::score(&a);
                    let sb = crate::gh::score(&b);
                    let cmp = crate::gh::compare(&sa, &sb);
                    Ok(JsonValue::Object(vec![
                        ("a".to_string(), JsonValue::String(a.username.clone())),
                        ("b".to_string(), JsonValue::String(b.username.clone())),
                        ("a_score".to_string(), JsonValue::Number(sa.final_score)),
                        ("b_score".to_string(), JsonValue::Number(sb.final_score)),
                        (
                            "winner".to_string(),
                            JsonValue::String(cmp.winner.unwrap_or("tie").to_string()),
                        ),
                        ("gap".to_string(), JsonValue::Number(cmp.gap)),
                    ]))
                }
                _ => {
                    let m = metrics_from(args.get("metrics"))?;
                    let s = crate::gh::score(&m);
                    let variant = args.get("variant").and_then(|v| v.as_str()).unwrap_or("badge");
                    let svg = match variant {
                        "card" => crate::gh::card(&m.username, &s, &s.sub_scores),
                        "mini" => crate::gh::mini_card(&m.username, &s),
                        _ => crate::gh::score_badge(&m.username, &s),
                    };
                    Ok(JsonValue::Object(vec![
                        ("variant".to_string(), JsonValue::String(variant.to_string())),
                        ("svg".to_string(), JsonValue::String(svg)),
                    ]))
                }
            }
        }

        "seo_analyze" => {
            let url = args
                .get("url")
                .and_then(|v| v.as_str())
                .ok_or("missing url")?;
            let opts = FetchOptions {
                follow_redirects: true,
                max_redirects: 10,
                timeout_ms: 30000,
                ..Default::default()
            };
            let rt = tokio::runtime::Handle::current();
            let resp = rt
                .block_on(backend.fetch(url, &opts))
                .map_err(|e| e.to_string())?;
            let html = String::from_utf8_lossy(&resp.body).into_owned();

            let blocks = to_blocks(&html, url);
            let (md, _, _) = render(&blocks, None, 1);
            let analysis = seo::analyze(url, url, &md, &html);
            Ok(seo_to_json(&analysis))
        }

        "scrape_page" => {
            let url = args
                .get("url")
                .and_then(|v| v.as_str())
                .ok_or("missing url")?;
            // Acquisition options are the caller's: the finite action budget bounds the initial
            // fetch, one selected-operation specification fetch and a headless navigation, and
            // the deadline bounds the whole acquisition. A zero budget is a refusal, not a
            // default, and it is checked before the coordinator's first request.
            let action_budget = match args.get("action_budget") {
                Some(JsonValue::Null) | None => 3,
                Some(value) => u32::try_from(
                    value
                        .as_u64()
                        .ok_or("action_budget must be a non-negative integer")?,
                )
                .map_err(|_| "action_budget exceeds the supported maximum".to_string())?,
            };
            let timeout = match args.get("timeout_seconds") {
                Some(JsonValue::Null) | None => 30,
                Some(value) => value
                    .as_u64()
                    .ok_or("timeout_seconds must be a non-negative integer")?,
            };
            if timeout == 0 {
                return Err("acquisition timeout must be positive".into());
            }
            // The coordinator owns the response action. This branch never fetches and renders
            // on its own, so there is no direct-fetch route that could bypass the selection.
            let engine = crate::Webfold::new(backend.clone());
            let trace = tokio::time::timeout(
                std::time::Duration::from_secs(timeout),
                engine.scrape_tiered_trace_with_budget(url, action_budget),
            )
            .await
            .map_err(|_| "acquisition deadline exhausted".to_string())??;
            let selected_operation = trace.selected_operation.as_ref().map(|operation| {
                JsonValue::Object(vec![
                    ("tag".to_string(), JsonValue::String(operation.tag.clone())),
                    (
                        "operation_id".to_string(),
                        JsonValue::String(operation.operation_id.clone()),
                    ),
                    (
                        "method".to_string(),
                        JsonValue::String(operation.method.clone()),
                    ),
                    (
                        "path".to_string(),
                        JsonValue::String(operation.path.clone()),
                    ),
                ])
            });
            Ok(JsonValue::Object(vec![
                (
                    "url".to_string(),
                    JsonValue::String(trace.requested_url.clone()),
                ),
                (
                    "markdown".to_string(),
                    JsonValue::String(trace.outcome.markdown),
                ),
                // The backend-observed final URL. A headless terminal route is not observed
                // here, so that case reports the requested URL rather than a guess.
                (
                    "resolved_url".to_string(),
                    JsonValue::String(trace.final_url.unwrap_or_else(|| url.to_string())),
                ),
                (
                    "strategy".to_string(),
                    JsonValue::String(trace.outcome.strategy),
                ),
                (
                    "action_budget".to_string(),
                    JsonValue::Number(f64::from(trace.action_budget)),
                ),
                (
                    "actions_remaining".to_string(),
                    JsonValue::Number(f64::from(trace.actions_remaining)),
                ),
                (
                    "selected_operation".to_string(),
                    selected_operation.unwrap_or(JsonValue::Null),
                ),
            ]))
        }

        "extract_reel" => {
            let url = args
                .get("url")
                .and_then(|v| v.as_str())
                .ok_or("missing url")?;
            let auth_cookies = args.get("auth_cookies").and_then(|v| v.as_str());
            let reel = crate::social::extract_reel(url, auth_cookies);
            Ok(JsonValue::Object(vec![
                ("url".to_string(), JsonValue::String(reel.url)),
                ("shortcode".to_string(), JsonValue::String(reel.shortcode)),
                ("caption".to_string(), JsonValue::String(reel.caption)),
                ("author".to_string(), JsonValue::String(reel.author)),
                (
                    "hashtags".to_string(),
                    JsonValue::Array(reel.hashtags.into_iter().map(JsonValue::String).collect()),
                ),
                (
                    "mentions".to_string(),
                    JsonValue::Array(reel.mentions.into_iter().map(JsonValue::String).collect()),
                ),
                (
                    "music_title".to_string(),
                    JsonValue::String(reel.music_title.unwrap_or_default()),
                ),
                (
                    "music_artist".to_string(),
                    JsonValue::String(reel.music_artist.unwrap_or_default()),
                ),
                (
                    "like_count".to_string(),
                    JsonValue::Number(reel.like_count as f64),
                ),
                (
                    "comment_count".to_string(),
                    JsonValue::Number(reel.comment_count as f64),
                ),
                (
                    "view_count".to_string(),
                    JsonValue::Number(reel.view_count as f64),
                ),
                ("ts".to_string(), JsonValue::Number(reel.ts as f64)),
            ]))
        }

        "search_crawl" => {
            let query = args
                .get("query")
                .and_then(|v| v.as_str())
                .ok_or("missing query")?;
            let limit = args.get("limit").and_then(|v| v.as_usize()).unwrap_or(10);

            let state = crawl_state.lock().unwrap();
            let results = state.index.lock().unwrap().search(query, limit);
            let total_indexed = state.index.lock().unwrap().len();
            drop(state);

            let json_results: Vec<JsonValue> = results
                .into_iter()
                .map(|r| {
                    JsonValue::Object(vec![
                        ("url".to_string(), JsonValue::String(r.url)),
                        ("title".to_string(), JsonValue::String(r.title)),
                        ("score".to_string(), JsonValue::Number(r.score)),
                        ("matches".to_string(), JsonValue::Number(r.matches as f64)),
                    ])
                })
                .collect();

            Ok(JsonValue::Object(vec![
                ("query".to_string(), JsonValue::String(query.to_string())),
                (
                    "count".to_string(),
                    JsonValue::Number(json_results.len() as f64),
                ),
                (
                    "total_indexed".to_string(),
                    JsonValue::Number(total_indexed as f64),
                ),
                ("results".to_string(), JsonValue::Array(json_results)),
            ]))
        }

        "crawl_start" => {
            let url = args
                .get("url")
                .and_then(|v| v.as_str())
                .ok_or("missing url")?;
            let max_pages = args
                .get("max_pages")
                .and_then(|v| v.as_usize())
                .unwrap_or(50);
            let max_depth = args
                .get("max_depth")
                .and_then(|v| v.as_usize())
                .unwrap_or(3);
            let rate_limit_ms = args
                .get("rate_limit_ms")
                .and_then(|v| v.as_f64())
                .unwrap_or(1000.0) as u64;

            let session_id = {
                let mut counter = session_counter.lock().unwrap();
                *counter += 1;
                format!("crawl-{}", *counter)
            };

            // Mark session active
            {
                let mut state = crawl_state.lock().unwrap();
                state.active = Some(CrawlSession {
                    url: url.to_string(),
                    metrics: CrawlMetrics::default(),
                    cancelled: false,
                });
            }

            // Spawn the async crawl in the background; events are sent to stdout
            let _url_clone = url.to_string();
            let _crawl_state_clone = crawl_state.clone();
            let _stdout_clone = stdout.clone();
            let session_id_clone = session_id.clone();

            tokio::task::spawn_blocking({
                let url_clone = url.to_string();
                // Clone inside so the closure owns the Arc, not a reference to it
                let crawl_state_clone = crawl_state.clone();
                let stdout_clone = stdout.clone();
                let backend = backend.clone();
                // Clone again for crawl_streaming (moves its arg)
                let backend_for_crawl = backend.clone();
                // And again for the second fetch call after crawl_streaming
                let backend_for_index = backend.clone();

                move || {
                    let rt = tokio::runtime::Runtime::new().unwrap();
                    rt.block_on(async move {
                        let config = streaming::CrawlConfig {
                            max_pages,
                            max_depth,
                            rate_limit_ms,
                            max_retries: 2,
                            same_origin_only: true,
                            on_progress: None,
                        };

                        let (mut rx, _crawl_metrics) =
                            streaming::crawl_streaming(backend_for_crawl, &url_clone, config).await;

                        // Read events and emit notifications to stdout
                        let mut pages_fetched = 0usize;
                        let mut pages_failed = 0usize;
                        let bytes_downloaded = 0u64;
                        while let Some(event) = rx.recv().await {
                            let state = crawl_state_clone.lock().unwrap();
                            if state.active.as_ref().map(|s| s.cancelled).unwrap_or(false) {
                                break;
                            }
                            drop(state);

                            // Track metrics locally for notifications. `Retried` is its own
                            // count, not a fetch and not a failure: the retry it announces
                            // is *also* announced as `Fetched` by the crawler, so counting
                            // it here too would double-count the recovered page, and counting
                            // it as a failure would contradict `pages_failed`.
                            let mut retries = 0usize;
                            match &event {
                                CrawlEvent::Fetched { .. } => pages_fetched += 1,
                                CrawlEvent::Failed { .. } => pages_failed += 1,
                                CrawlEvent::Retried { .. } => retries += 1,
                                _ => {}
                            }
                            let notification = crawl_event_to_notification(
                                &event,
                                pages_fetched,
                                pages_failed,
                                retries,
                                bytes_downloaded,
                            );
                            if let Ok(mut out) = stdout_clone.lock() {
                                let _ = out.write_all(format!("{}\n", notification).as_bytes());
                                let _ = out.flush();
                            }

                            // Add to the crawl index on Fetched events
                            if let CrawlEvent::Fetched {
                                url: ref event_url,
                                status,
                                outlinks: _,
                                depth: _,
                            } = event
                            {
                                if status == 200 {
                                    let opts = FetchOptions {
                                        follow_redirects: true,
                                        max_redirects: 10,
                                        timeout_ms: 30000,
                                        ..Default::default()
                                    };
                                    if let Ok(resp) =
                                        backend_for_index.fetch(event_url, &opts).await
                                    {
                                        let html = String::from_utf8_lossy(&resp.body).into_owned();
                                        let blocks = to_blocks(&html, event_url);
                                        let (_md, _, _) = render(&blocks, None, 1);

                                        let _title = blocks
                                            .iter()
                                            .find_map(|b| {
                                                b.md.strip_prefix("# ").map(str::to_string)
                                            })
                                            .unwrap_or_default();

                                        let page_node = PageNode::from_html(event_url, &html);
                                        let state = crawl_state_clone.lock().unwrap();
                                        state
                                            .index
                                            .lock()
                                            .unwrap()
                                            .add(event_url.clone(), page_node);
                                    }
                                }
                            }

                            if matches!(event, CrawlEvent::Done { .. }) {
                                break;
                            }
                        }

                        // Mark session done
                        let mut state = crawl_state_clone.lock().unwrap();
                        state.active = None;
                    });
                }
            });

            Ok(JsonValue::Object(vec![
                (
                    "session_id".to_string(),
                    JsonValue::String(session_id_clone),
                ),
                ("url".to_string(), JsonValue::String(url.to_string())),
                (
                    "status".to_string(),
                    JsonValue::String("started".to_string()),
                ),
            ]))
        }

        "crawl_status" => {
            let session_id = args.get("session_id").and_then(|v| v.as_str());
            let state = crawl_state.lock().unwrap();

            if let Some(active) = &state.active {
                Ok(JsonValue::Object(vec![
                    (
                        "session_id".to_string(),
                        session_id
                            .map(|s| JsonValue::String(s.to_string()))
                            .unwrap_or(JsonValue::Null),
                    ),
                    (
                        "status".to_string(),
                        JsonValue::String("active".to_string()),
                    ),
                    ("url".to_string(), JsonValue::String(active.url.clone())),
                    (
                        "metrics".to_string(),
                        JsonValue::Object(vec![
                            (
                                "pages_fetched".to_string(),
                                JsonValue::Number(active.metrics.pages_fetched as f64),
                            ),
                            (
                                "pages_failed".to_string(),
                                JsonValue::Number(active.metrics.pages_failed as f64),
                            ),
                            (
                                "urls_discovered".to_string(),
                                JsonValue::Number(active.metrics.urls_discovered as f64),
                            ),
                            (
                                "bytes_downloaded".to_string(),
                                JsonValue::Number(active.metrics.bytes_downloaded as f64),
                            ),
                        ]),
                    ),
                    (
                        "total_indexed".to_string(),
                        JsonValue::Number(state.index.lock().unwrap().len() as f64),
                    ),
                ]))
            } else {
                Ok(JsonValue::Object(vec![
                    (
                        "session_id".to_string(),
                        session_id
                            .map(|s| JsonValue::String(s.to_string()))
                            .unwrap_or(JsonValue::Null),
                    ),
                    ("status".to_string(), JsonValue::String("idle".to_string())),
                    (
                        "total_indexed".to_string(),
                        JsonValue::Number(state.index.lock().unwrap().len() as f64),
                    ),
                ]))
            }
        }

        "crawl_cancel" => {
            let _session_id = args.get("session_id").and_then(|v| v.as_str());
            let mut state = crawl_state.lock().unwrap();
            if let Some(active) = &mut state.active {
                active.cancelled = true;
                Ok(JsonValue::Object(vec![(
                    "status".to_string(),
                    JsonValue::String("cancelled".to_string()),
                )]))
            } else {
                Ok(JsonValue::Object(vec![(
                    "status".to_string(),
                    JsonValue::String("no_active_crawl".to_string()),
                )]))
            }
        }

        "batch_scrape" => {
            let urls = args
                .get("urls")
                .and_then(|v| v.as_array())
                .map(|a| {
                    a.iter()
                        .filter_map(|v| v.as_str().map(String::from))
                        .collect::<Vec<_>>()
                })
                .ok_or("missing urls array")?;
            let concurrency = args
                .get("concurrency")
                .and_then(|v| v.as_usize())
                .unwrap_or(8);

            let opts = crate::batch::BatchOptions {
                concurrency,
                timeout_ms: 30_000,
            };
            let rt = tokio::runtime::Handle::current();
            let (records, errors) =
                rt.block_on(crate::batch::batch_scrape(backend.clone(), &urls, &opts));

            let results: Vec<JsonValue> = records
                .iter()
                .map(|r| {
                    JsonValue::Object(vec![
                        ("url".to_string(), JsonValue::String(r.url.clone())),
                        ("title".to_string(), JsonValue::String(r.title.clone())),
                        ("text".to_string(), JsonValue::String(r.text.clone())),
                        ("source".to_string(), JsonValue::String(r.source.clone())),
                        (
                            "timestamp".to_string(),
                            JsonValue::String(r.timestamp.clone()),
                        ),
                    ])
                })
                .collect();

            let error_list: Vec<JsonValue> = errors
                .into_iter()
                .map(|e| {
                    JsonValue::Object(vec![
                        ("url".to_string(), JsonValue::String(e.url)),
                        (
                            "elapsed_ms".to_string(),
                            JsonValue::Number(e.elapsed_ms as f64),
                        ),
                        ("error".to_string(), JsonValue::String(e.error)),
                    ])
                })
                .collect();

            Ok(JsonValue::Object(vec![
                ("results".to_string(), JsonValue::Array(results)),
                ("errors".to_string(), JsonValue::Array(error_list)),
            ]))
        }

        "summarize" => {
            let url = args
                .get("url")
                .and_then(|v| v.as_str())
                .ok_or("missing url")?;
            let max_words = args
                .get("max_words")
                .and_then(|v| v.as_usize())
                .unwrap_or(80);

            let opts = FetchOptions {
                follow_redirects: true,
                max_redirects: 10,
                timeout_ms: 30000,
                ..Default::default()
            };
            let rt = tokio::runtime::Handle::current();
            let resp = rt
                .block_on(backend.fetch(url, &opts))
                .map_err(|e| e.to_string())?;
            let html = String::from_utf8_lossy(&resp.body).into_owned();

            let blocks = to_blocks(&html, url);
            let (_md, _, _) = render(&blocks, None, 1);

            let summarize_opts = crate::summarize::SummarizeOptions {
                model: "gpt-4o-mini".into(),
                base_url: url.to_string(),
                max_content_chars: max_words * 5,
                max_tokens: 256,
            };
            let summary = crate::summarize::summarize_page(&html, &summarize_opts)
                .unwrap_or_else(|_| "Summary unavailable".to_string());

            Ok(JsonValue::Object(vec![
                ("url".to_string(), JsonValue::String(url.to_string())),
                ("summary".to_string(), JsonValue::String(summary)),
            ]))
        }

        "extract_structured" => {
            let url = args
                .get("url")
                .and_then(|v| v.as_str())
                .ok_or("missing url")?;
            let schema = args.get("schema").ok_or("missing schema")?;
            let _schema_type = args
                .get("schema_type")
                .and_then(|v| v.as_str())
                .unwrap_or("custom");

            let opts = FetchOptions {
                follow_redirects: true,
                max_redirects: 10,
                timeout_ms: 30000,
                ..Default::default()
            };
            let rt = tokio::runtime::Handle::current();
            let resp = rt
                .block_on(backend.fetch(url, &opts))
                .map_err(|e| e.to_string())?;
            let html = String::from_utf8_lossy(&resp.body).into_owned();

            let blocks = to_blocks(&html, url);
            let (md, _, _) = render(&blocks, None, 1);

            let extract_opts = crate::extract::ExtractOptions {
                model: "gpt-4o-mini".into(),
                schema: json_value_to_string(schema),
                base_url: url.to_string(),
                max_content_chars: 24_000,
                max_tokens: 1024,
            };
            let extracted = crate::extract::extract_json(&md, &extract_opts)
                .unwrap_or_else(|_| "{}".to_string());

            Ok(JsonValue::Object(vec![
                ("url".to_string(), JsonValue::String(url.to_string())),
                ("extracted".to_string(), JsonValue::String(extracted)),
                ("raw_markdown".to_string(), JsonValue::String(md)),
            ]))
        }

        "brand_assets" => {
            let url = args
                .get("url")
                .and_then(|v| v.as_str())
                .ok_or("missing url")?;

            let opts = FetchOptions {
                follow_redirects: true,
                max_redirects: 10,
                timeout_ms: 30000,
                ..Default::default()
            };
            let rt = tokio::runtime::Handle::current();
            let resp = rt
                .block_on(backend.fetch(url, &opts))
                .map_err(|e| e.to_string())?;
            let html = String::from_utf8_lossy(&resp.body).into_owned();

            let assets = crate::brand::extract_brand(&html, url);

            let og_images: Vec<JsonValue> = assets
                .all_images
                .iter()
                .filter(|s| s.contains("og:image"))
                .map(|s| JsonValue::String(s.clone()))
                .collect();

            Ok(JsonValue::Object(vec![
                ("url".to_string(), JsonValue::String(url.to_string())),
                (
                    "favicon".to_string(),
                    assets
                        .favicon
                        .map(JsonValue::String)
                        .unwrap_or(JsonValue::Null),
                ),
                ("og_images".to_string(), JsonValue::Array(og_images)),
                (
                    "theme_color".to_string(),
                    assets
                        .primary_color
                        .map(JsonValue::String)
                        .unwrap_or(JsonValue::Null),
                ),
                (
                    "font_families".to_string(),
                    JsonValue::Array(
                        assets
                            .fonts
                            .iter()
                            .map(|s| JsonValue::String(s.clone()))
                            .collect(),
                    ),
                ),
                (
                    "apple_touch_icons".to_string(),
                    JsonValue::Array(
                        assets
                            .apple_touch_icons
                            .iter()
                            .map(|s| JsonValue::String(s.clone()))
                            .collect(),
                    ),
                ),
            ]))
        }

        "run_job" => {
            let url = args
                .get("url")
                .and_then(|v| v.as_str())
                .ok_or("missing url")?;
            let checks: Vec<crate::jobs::CheckKind> = match args.get("checks") {
                Some(JsonValue::Array(items)) if !items.is_empty() => items
                    .iter()
                    .filter_map(|v| v.as_str())
                    .filter_map(crate::jobs::CheckKind::parse)
                    .collect(),
                _ => crate::jobs::CheckKind::all().to_vec(),
            };
            let rt = tokio::runtime::Handle::current();
            let report = rt
                .block_on(crate::jobs::run_job(backend.as_ref(), url, &checks))
                .map_err(|e| e.to_string())?;

            let results: Vec<JsonValue> = report
                .results
                .iter()
                .map(|(kind, result)| {
                    JsonValue::Object(vec![
                        (
                            "check".to_string(),
                            JsonValue::String(kind.label().to_string()),
                        ),
                        ("result".to_string(), check_result_to_json(result)),
                    ])
                })
                .collect();

            Ok(JsonValue::Object(vec![
                ("url".to_string(), JsonValue::String(report.url)),
                ("results".to_string(), JsonValue::Array(results)),
            ]))
        }

        "capture_screenshot" => {
            let url = args
                .get("url")
                .and_then(|v| v.as_str())
                .ok_or("missing url")?;
            let format = match args.get("format").and_then(|v| v.as_str()) {
                Some("jpeg" | "jpg") => crate::render::ScreenshotFormat::Jpeg,
                _ => crate::render::ScreenshotFormat::Png,
            };
            let quality = args
                .get("quality")
                .and_then(|v| v.as_usize())
                .map(|q| q.min(100) as u8);
            let width = args.get("width").and_then(|v| v.as_usize()).unwrap_or(1920) as i64;
            let height = args
                .get("height")
                .and_then(|v| v.as_usize())
                .unwrap_or(1080) as i64;

            let opts = FetchOptions {
                follow_redirects: true,
                max_redirects: 10,
                timeout_ms: 30000,
                ..Default::default()
            };
            let rt = tokio::runtime::Handle::current();
            let resp = rt
                .block_on(backend.fetch(url, &opts))
                .map_err(|e| e.to_string())?;
            let html = String::from_utf8_lossy(&resp.body).into_owned();
            let doc = crate::headless::build_dom_tree(&html, url);
            let ops = crate::layout::layout_page(&doc, width, height);
            let bytes = crate::render::ops_to_screenshot(
                &ops,
                width as usize,
                height as usize,
                None,
                format,
                quality,
            )?;

            let mime = match format {
                crate::render::ScreenshotFormat::Png => "image/png",
                crate::render::ScreenshotFormat::Jpeg => "image/jpeg",
            };
            Ok(JsonValue::Object(vec![
                ("mimeType".to_string(), JsonValue::String(mime.to_string())),
                ("width".to_string(), JsonValue::Number(width as f64)),
                ("height".to_string(), JsonValue::Number(height as f64)),
                (
                    "data".to_string(),
                    JsonValue::String(crate::render::base64_encode(&bytes)),
                ),
            ]))
        }

        "diff_snapshots" => {
            let url = args
                .get("url")
                .and_then(|v| v.as_str())
                .ok_or("missing url")?;
            let before = args
                .get("before")
                .and_then(|v| v.as_str())
                .ok_or("missing before snapshot")?;
            let after = args
                .get("after")
                .and_then(|v| v.as_str())
                .ok_or("missing after snapshot")?;

            let diff = crate::diff::diff_markdown(before, after);

            let added_list: Vec<JsonValue> = diff
                .added
                .iter()
                .map(|s| JsonValue::String(s.clone()))
                .collect();
            let removed_list: Vec<JsonValue> = diff
                .removed
                .iter()
                .map(|s| JsonValue::String(s.clone()))
                .collect();
            let modified_list: Vec<JsonValue> = diff
                .modified
                .iter()
                .map(|c| {
                    JsonValue::Object(vec![
                        (
                            "old_text".to_string(),
                            JsonValue::String(c.old_text.clone()),
                        ),
                        (
                            "new_text".to_string(),
                            JsonValue::String(c.new_text.clone()),
                        ),
                    ])
                })
                .collect();

            Ok(JsonValue::Object(vec![
                ("url".to_string(), JsonValue::String(url.to_string())),
                ("added".to_string(), JsonValue::Array(added_list)),
                ("removed".to_string(), JsonValue::Array(removed_list)),
                ("modified".to_string(), JsonValue::Array(modified_list)),
                (
                    "added_count".to_string(),
                    JsonValue::Number(diff.added.len() as f64),
                ),
                (
                    "removed_count".to_string(),
                    JsonValue::Number(diff.removed.len() as f64),
                ),
                (
                    "modified_count".to_string(),
                    JsonValue::Number(diff.modified.len() as f64),
                ),
                (
                    "old_line_count".to_string(),
                    JsonValue::Number(diff.old_count as f64),
                ),
                (
                    "new_line_count".to_string(),
                    JsonValue::Number(diff.new_count as f64),
                ),
            ]))
        }

        "sitemap_map" => {
            let url = args
                .get("url")
                .and_then(|v| v.as_str())
                .ok_or("missing sitemap url")?;
            let entries = crate::sitemap::fetch_sitemap(url).map_err(|e| e.to_string())?;

            let items: Vec<JsonValue> = entries
                .iter()
                .map(|e| {
                    JsonValue::Object(vec![
                        ("loc".to_string(), JsonValue::String(e.loc.clone())),
                        (
                            "lastmod".to_string(),
                            e.lastmod
                                .as_ref()
                                .map(|s| JsonValue::String(s.clone()))
                                .unwrap_or(JsonValue::Null),
                        ),
                        (
                            "changefreq".to_string(),
                            e.changefreq
                                .as_ref()
                                .map(|s| JsonValue::String(s.clone()))
                                .unwrap_or(JsonValue::Null),
                        ),
                        (
                            "priority".to_string(),
                            JsonValue::String(format!("{:.1}", e.priority)),
                        ),
                    ])
                })
                .collect();

            Ok(JsonValue::Object(vec![
                ("url".to_string(), JsonValue::String(url.to_string())),
                ("entries".to_string(), JsonValue::Array(items)),
                ("count".to_string(), JsonValue::Number(entries.len() as f64)),
            ]))
        }

        "sitemap_urls" => {
            let url = args
                .get("url")
                .and_then(|v| v.as_str())
                .ok_or("missing sitemap url")?;
            let entries = crate::sitemap::fetch_sitemap(url).map_err(|e| e.to_string())?;
            let urls: Vec<JsonValue> = entries
                .iter()
                .map(|e| JsonValue::String(e.loc.clone()))
                .collect();
            Ok(JsonValue::Object(vec![
                ("url".to_string(), JsonValue::String(url.to_string())),
                ("count".to_string(), JsonValue::Number(urls.len() as f64)),
                ("urls".to_string(), JsonValue::Array(urls)),
            ]))
        }

        "web_search" => {
            let query = args
                .get("query")
                .and_then(|v| v.as_str())
                .ok_or("missing query")?;
            let count = args
                .get("count")
                .and_then(|v| v.as_usize())
                .unwrap_or(10)
                .min(50);

            let ddg_url = format!(
                "https://html.duckduckgo.com/html/?q={}",
                urlencode_query(query)
            );
            let opts = FetchOptions {
                follow_redirects: true,
                max_redirects: 10,
                timeout_ms: 30000,
                ..Default::default()
            };
            let rt = tokio::runtime::Handle::current();
            let resp = rt
                .block_on(backend.fetch(&ddg_url, &opts))
                .map_err(|e| e.to_string())?;
            let html = String::from_utf8_lossy(&resp.body).into_owned();

            let serp = crate::serp::normalize("duckduckgo", &html, &ddg_url)?;

            let results: Vec<JsonValue> = serp
                .results
                .into_iter()
                .take(count)
                .map(|r| {
                    JsonValue::Object(vec![
                        ("rank".to_string(), JsonValue::Number(r.rank as f64)),
                        ("title".to_string(), JsonValue::String(r.title)),
                        ("url".to_string(), JsonValue::String(r.url)),
                        ("snippet".to_string(), JsonValue::String(r.snippet)),
                        ("ad".to_string(), JsonValue::Bool(r.ad)),
                    ])
                })
                .collect();

            Ok(JsonValue::Object(vec![
                ("query".to_string(), JsonValue::String(query.to_string())),
                ("engine".to_string(), JsonValue::String(serp.engine)),
                (
                    "classification".to_string(),
                    JsonValue::String(serp.classification),
                ),
                ("count".to_string(), JsonValue::Number(results.len() as f64)),
                ("results".to_string(), JsonValue::Array(results)),
            ]))
        }

        "keyword_research" => {
            let max_kw = args
                .get("max_keywords")
                .and_then(|v| v.as_f64())
                .unwrap_or(10.0) as usize;
            let md = if let Some(text) = args.get("text").and_then(|v| v.as_str()) {
                text.to_string()
            } else {
                let url = args
                    .get("url")
                    .and_then(|v| v.as_str())
                    .ok_or("missing url or text")?;
                let opts = FetchOptions {
                    follow_redirects: true,
                    max_redirects: 10,
                    timeout_ms: 30000,
                    ..Default::default()
                };
                let rt = tokio::runtime::Handle::current();
                let resp = rt
                    .block_on(backend.fetch(url, &opts))
                    .map_err(|e| e.to_string())?;
                let html = String::from_utf8_lossy(&resp.body).into_owned();
                let blocks = to_blocks(&html, url);
                let (md, _, _) = render(&blocks, None, 1);
                md
            };
            let keywords: Vec<JsonValue> = rank_keywords(&md, max_kw)
                .into_iter()
                .map(|(term, score)| {
                    JsonValue::Object(vec![
                        ("term".to_string(), JsonValue::String(term)),
                        ("score".to_string(), JsonValue::Number(score)),
                    ])
                })
                .collect();
            Ok(JsonValue::Object(vec![(
                "keywords".to_string(),
                JsonValue::Array(keywords),
            )]))
        }

        "change_watch_check" => {
            let url = args
                .get("url")
                .and_then(|v| v.as_str())
                .ok_or("missing url")?;
            let rt = tokio::runtime::Handle::current();
            let mut state = crate::watch::WatchState::new(url);
            let event = rt
                .block_on(state.check(&backend))
                .map_err(|e| e.to_string())?;
            Ok(watch_event_to_json(&event))
        }

        "adaptive_parser" => {
            let url = args
                .get("url")
                .and_then(|v| v.as_str())
                .ok_or("missing url")?;
            let opts = FetchOptions {
                follow_redirects: true,
                max_redirects: 10,
                timeout_ms: 30000,
                ..Default::default()
            };
            let rt = tokio::runtime::Handle::current();
            let resp = rt
                .block_on(backend.fetch(url, &opts))
                .map_err(|e| e.to_string())?;
            let html = String::from_utf8_lossy(&resp.body).into_owned();
            let doc = crate::headless::build_dom_tree(&html, url);
            // Field → CSS selector: explicit `selectors` map wins; otherwise each requested field
            // name is tried as a bare type/class selector. Failed selectors are reported.
            let mut fields = Vec::new();
            let mut failed = Vec::new();
            let sel_map: &[(String, JsonValue)] = match args.get("selectors") {
                Some(JsonValue::Object(m)) => m.as_slice(),
                _ => &[],
            };
            let field_names: Vec<String> = match args.get("fields") {
                Some(JsonValue::Array(a)) => a
                    .iter()
                    .filter_map(|v| v.as_str().map(str::to_string))
                    .collect(),
                _ => Vec::new(),
            };
            for field in &field_names {
                let selector = sel_map
                    .iter()
                    .find(|(k, _)| k == field)
                    .and_then(|(_, v)| v.as_str())
                    .unwrap_or(field.as_str());
                match crate::css::select_first(&doc, selector) {
                    Some(idx) => fields.push(JsonValue::Object(vec![
                        ("field".to_string(), JsonValue::String(field.clone())),
                        (
                            "value".to_string(),
                            JsonValue::String(doc.inner_text(idx).trim().to_string()),
                        ),
                    ])),
                    None => failed.push(JsonValue::String(field.clone())),
                }
            }
            Ok(JsonValue::Object(vec![
                ("url".to_string(), JsonValue::String(url.to_string())),
                ("fields".to_string(), JsonValue::Array(fields)),
                ("failed_selectors".to_string(), JsonValue::Array(failed)),
            ]))
        }

        "product_watch" => {
            let url = args
                .get("url")
                .and_then(|v| v.as_str())
                .ok_or("missing url")?;
            let opts = FetchOptions {
                follow_redirects: true,
                max_redirects: 10,
                timeout_ms: 30000,
                ..Default::default()
            };
            let rt = tokio::runtime::Handle::current();
            let resp = rt
                .block_on(backend.fetch(url, &opts))
                .map_err(|e| e.to_string())?;
            let html = String::from_utf8_lossy(&resp.body).into_owned();
            let blocks = to_blocks(&html, url);
            let (md, _, _) = render(&blocks, None, 1);
            let a = seo::analyze(url, url, &md, &html);
            let og = |k: &str| a.og.get(k).cloned().unwrap_or_default();
            let name = if a.title.is_empty() {
                og("og:title")
            } else {
                a.title.clone()
            };
            Ok(JsonValue::Object(vec![
                ("url".to_string(), JsonValue::String(url.to_string())),
                ("name".to_string(), JsonValue::String(name)),
                (
                    "price".to_string(),
                    JsonValue::String(og("product:price:amount")),
                ),
                (
                    "currency".to_string(),
                    JsonValue::String(og("product:price:currency")),
                ),
                (
                    "availability".to_string(),
                    JsonValue::String(og("og:availability")),
                ),
                ("brand".to_string(), JsonValue::String(og("product:brand"))),
                ("image".to_string(), JsonValue::String(og("og:image"))),
            ]))
        }

        "site_audit" => {
            let start = args
                .get("url")
                .and_then(|v| v.as_str())
                .ok_or("missing url")?;
            let max_pages = args
                .get("max_pages")
                .and_then(|v| v.as_f64())
                .unwrap_or(50.0) as usize;
            let opts = FetchOptions {
                follow_redirects: true,
                max_redirects: 10,
                timeout_ms: 30000,
                ..Default::default()
            };
            let rt = tokio::runtime::Handle::current();
            let host = url_host(start);
            let mut visited: hashtrinity::Table<String, bool> = hashtrinity::Table::new();
            let mut queue: std::collections::VecDeque<String> = std::collections::VecDeque::new();
            queue.push_back(start.to_string());
            let (mut pages, mut fails, mut warns) = (0usize, 0usize, 0usize);
            let mut per_page = Vec::new();
            // LOOP-EXEMPT: bounded BFS frontier; `visited` is the dedup Table face (has/put), the
            // queue is a work list, not a Table accumulation.
            while let Some(u) = queue.pop_front() {
                if pages >= max_pages || visited.has(&u) {
                    continue;
                }
                visited.put(u.clone(), true);
                let Ok(resp) = rt.block_on(backend.fetch(&u, &opts)) else {
                    continue;
                };
                let html = String::from_utf8_lossy(&resp.body).into_owned();
                let blocks = to_blocks(&html, &u);
                let (md, _, _) = render(&blocks, None, 1);
                let a = seo::analyze(&u, &u, &md, &html);
                pages += 1;
                let (mut pf, mut pw) = (0usize, 0usize);
                for s in &a.signals {
                    match s.severity {
                        seo::SignalSeverity::Fail => pf += 1,
                        seo::SignalSeverity::Warn => pw += 1,
                        seo::SignalSeverity::Pass => {}
                    }
                }
                fails += pf;
                warns += pw;
                per_page.push(JsonValue::Object(vec![
                    ("url".to_string(), JsonValue::String(u.clone())),
                    ("fails".to_string(), JsonValue::Number(pf as f64)),
                    ("warns".to_string(), JsonValue::Number(pw as f64)),
                ]));
                // LOOP-EXEMPT: enqueue same-origin internal links; `visited` guards dedup (has).
                for l in &a.links {
                    if l.internal
                        && l.href.starts_with("http")
                        && url_host(&l.href) == host
                        && !visited.has(&l.href)
                    {
                        queue.push_back(l.href.clone());
                    }
                }
            }
            let score = (100i64 - (fails as i64 * 10 + warns as i64 * 3)).max(0);
            Ok(JsonValue::Object(vec![
                ("url".to_string(), JsonValue::String(start.to_string())),
                (
                    "pages_analyzed".to_string(),
                    JsonValue::Number(pages as f64),
                ),
                ("overall_score".to_string(), JsonValue::Number(score as f64)),
                ("total_fails".to_string(), JsonValue::Number(fails as f64)),
                ("total_warns".to_string(), JsonValue::Number(warns as f64)),
                ("pages".to_string(), JsonValue::Array(per_page)),
            ]))
        }

        "proxy_pool" => {
            let action = args
                .get("action")
                .and_then(|v| v.as_str())
                .ok_or("missing action")?;
            let mut pool = proxy_pool().lock().unwrap();
            match action {
                "create" => {
                    let proxies: Vec<String> = match args.get("proxies") {
                        Some(JsonValue::Array(a)) => a
                            .iter()
                            .filter_map(|v| v.as_str().map(str::to_string))
                            .collect(),
                        _ => Vec::new(),
                    };
                    if proxies.is_empty() {
                        return Err("create requires a non-empty `proxies` list".into());
                    }
                    pool.strategy = args
                        .get("strategy")
                        .and_then(|v| v.as_str())
                        .unwrap_or("round_robin")
                        .to_string();
                    pool.proxies = proxies;
                    pool.cursor = 0;
                    pool.sticky.clear();
                    Ok(JsonValue::Object(vec![
                        ("created".to_string(), JsonValue::Bool(true)),
                        (
                            "strategy".to_string(),
                            JsonValue::String(pool.strategy.clone()),
                        ),
                        (
                            "count".to_string(),
                            JsonValue::Number(pool.proxies.len() as f64),
                        ),
                    ]))
                }
                "get" => {
                    if pool.proxies.is_empty() {
                        return Err("no pool created; call proxy_pool create first".into());
                    }
                    let n = pool.proxies.len();
                    let idx = if pool.strategy == "sticky_session" {
                        let sid = args
                            .get("session_id")
                            .and_then(|v| v.as_str())
                            .ok_or("sticky_session requires session_id")?
                            .to_string();
                        let next = pool.cursor % n;
                        let idx = *pool.sticky.entry(sid).or_insert(next);
                        // advance the cursor only when a NEW session is assigned
                        if idx == next {
                            pool.cursor = pool.cursor.wrapping_add(1);
                        }
                        idx % n
                    } else {
                        let idx = pool.cursor % n;
                        pool.cursor = pool.cursor.wrapping_add(1);
                        idx
                    };
                    Ok(JsonValue::Object(vec![
                        (
                            "proxy".to_string(),
                            JsonValue::String(pool.proxies[idx].clone()),
                        ),
                        ("index".to_string(), JsonValue::Number(idx as f64)),
                        (
                            "strategy".to_string(),
                            JsonValue::String(pool.strategy.clone()),
                        ),
                    ]))
                }
                "list" => Ok(JsonValue::Object(vec![
                    (
                        "strategy".to_string(),
                        JsonValue::String(pool.strategy.clone()),
                    ),
                    (
                        "proxies".to_string(),
                        JsonValue::Array(
                            pool.proxies
                                .iter()
                                .map(|p| JsonValue::String(p.clone()))
                                .collect(),
                        ),
                    ),
                    (
                        "count".to_string(),
                        JsonValue::Number(pool.proxies.len() as f64),
                    ),
                ])),
                other => Err(format!("unknown proxy_pool action: {other}")),
            }
        }

        "crawl_pause" => {
            let path = args
                .get("path")
                .and_then(|v| v.as_str())
                .ok_or("missing path")?;
            let mut state = crawl_state.lock().unwrap();
            let Some(active) = state.active.as_mut() else {
                return Err("no active crawl to pause".into());
            };
            // Snapshot the resumable identity: the starting URL and progress so far. The fetched
            // pages persist in the CrawlIndex, so a resume re-crawls and the index skips them.
            let snapshot = format!(
                "{{\"url\":\"{}\",\"pages_fetched\":{}}}",
                active.url.replace('\\', "\\\\").replace('"', "\\\""),
                active.metrics.pages_fetched
            );
            active.cancelled = true;
            std::fs::write(path, snapshot.as_bytes()).map_err(|e| e.to_string())?;
            Ok(JsonValue::Object(vec![
                ("paused".to_string(), JsonValue::Bool(true)),
                ("snapshot".to_string(), JsonValue::String(path.to_string())),
                (
                    "pages_fetched".to_string(),
                    JsonValue::Number(active.metrics.pages_fetched as f64),
                ),
            ]))
        }

        "crawl_resume" => {
            let path = args
                .get("path")
                .and_then(|v| v.as_str())
                .ok_or("missing path")?;
            let max_pages = args
                .get("max_pages")
                .and_then(|v| v.as_usize())
                .unwrap_or(50);
            let snap = std::fs::read_to_string(path).map_err(|e| format!("read snapshot: {e}"))?;
            let url = snap
                .split("\"url\":\"")
                .nth(1)
                .and_then(|s| s.split('"').next())
                .ok_or("snapshot missing url")?
                .replace("\\\"", "\"")
                .replace("\\\\", "\\");
            // Resume by restarting the crawl on the starting URL; the persistent CrawlIndex dedups the
            // pages already fetched before the pause, so it continues from where it left off.
            let resume_args = JsonValue::Object(vec![
                ("url".to_string(), JsonValue::String(url)),
                ("max_pages".to_string(), JsonValue::Number(max_pages as f64)),
            ]);
            // The recursive call is boxed: `handle_tool` is an async fn, so its future must not
            // contain itself. Indirection here is the whole reason for the box.
            Box::pin(handle_tool(
                "crawl_start",
                &resume_args,
                backend,
                crawl_state,
                session_counter,
                stdout,
            ))
            .await
        }

        _ => Err(format!("unknown tool: {}", name)),
    }
}

/// The host of an http(s) URL (scheme-and-path stripped), for same-origin BFS in `site_audit`.
fn url_host(u: &str) -> String {
    let rest = u
        .strip_prefix("https://")
        .or_else(|| u.strip_prefix("http://"))
        .unwrap_or(u);
    let end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    rest[..end].split('@').next_back().unwrap_or("").to_string()
}

/// Rank keywords from markdown: term frequency, boosted when the term appears in a heading line
/// (markdown `#`/`##`/`###` = 5x/3x/2x). Returns `(term, score)` descending, up to `n`. Stopwords
/// and short tokens dropped. A closed-form TF-with-structure-boost — no model, no external index.
fn rank_keywords(md: &str, n: usize) -> Vec<(String, f64)> {
    use hashtrinity::Table;
    const STOP: &[&str] = &[
        "the", "and", "for", "are", "but", "not", "you", "all", "can", "her", "was", "one", "our",
        "out", "his", "has", "him", "how", "its", "who", "get", "this", "that", "with", "from",
        "they", "will", "your", "have", "more", "than", "then", "them", "some", "what", "into",
        "over", "such", "only", "also", "when", "here", "were", "been", "each", "which",
    ];
    let mut score: Table<String, f64> = Table::new();
    for line in md.lines() {
        let trimmed = line.trim_start();
        let boost = if let Some(rest) = trimmed.strip_prefix("###") {
            let _ = rest;
            2.0
        } else if trimmed.starts_with("##") {
            3.0
        } else if trimmed.starts_with('#') {
            5.0
        } else {
            1.0
        };
        for raw in line.split(|c: char| !c.is_ascii_alphanumeric()) {
            let t = raw.to_ascii_lowercase();
            if t.len() < 3 || STOP.contains(&t.as_str()) || t.chars().all(|c| c.is_ascii_digit()) {
                continue;
            }
            let cur = score.get(&t).copied().unwrap_or(0.0);
            score.put(t, cur + boost);
        }
    }
    let mut ranked: Vec<(String, f64)> = score.iter().map(|(k, v)| (k.clone(), *v)).collect();
    ranked.sort_by(|a, b| {
        b.1.partial_cmp(&a.1)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then(a.0.cmp(&b.0))
    });
    ranked.truncate(n);
    ranked
}

/// Serialize a `watch::WatchEvent` to the MCP JSON result.
fn watch_event_to_json(e: &crate::watch::WatchEvent) -> JsonValue {
    let kind = match &e.kind {
        crate::watch::ChangeKind::FirstSeen => "first_seen".to_string(),
        crate::watch::ChangeKind::PriceChange {
            old_price,
            new_price,
        } => {
            format!("price_change:{old_price}->{new_price}")
        }
        crate::watch::ChangeKind::ContentChanged => "content_changed".to_string(),
        crate::watch::ChangeKind::Unavailable => "unavailable".to_string(),
        crate::watch::ChangeKind::Unchanged => "unchanged".to_string(),
    };
    JsonValue::Object(vec![
        ("url".to_string(), JsonValue::String(e.url.clone())),
        ("title".to_string(), JsonValue::String(e.title.clone())),
        ("change".to_string(), JsonValue::String(kind)),
        ("checked_at".to_string(), JsonValue::String(e.now.clone())),
    ])
}

/// Minimal percent-encoding for a query string component (RFC 3986 unreserved
/// set kept verbatim; everything else is `%XX`-escaped). Used to build the
/// DuckDuckGo HTML search URL for `web_search`.
#[cfg(feature = "native")]
fn urlencode_query(q: &str) -> String {
    use std::fmt::Write;
    let mut out = String::with_capacity(q.len() * 2);
    for b in q.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(b as char);
            }
            b' ' => out.push('+'),
            _ => {
                let _ = write!(out, "%{b:02X}");
            }
        }
    }
    out
}

fn origin_of(url: &str) -> String {
    let scheme_end = url.find("://").map(|i| i + 3).unwrap_or(0);
    let rest = &url[scheme_end..];
    let host_end = rest.find('/').unwrap_or(rest.len());
    format!("{}{}", &url[..scheme_end], &rest[..host_end])
}

#[cfg(feature = "native")]
/// Converts one [`crate::jobs::CheckResult`] into this module's `JsonValue` shape, for the
/// `run_job` tool. mcp.rs is `native`-only (see `lib.rs`), so `CheckResult::Dns`/`Whois` are
/// always their `native`-feature shape here — no `#[cfg]` needed in this matcher itself.
fn check_result_to_json(result: &crate::jobs::CheckResult) -> JsonValue {
    use crate::jobs::CheckResult;
    match result {
        CheckResult::Seo(a) => seo_to_json(a),
        CheckResult::AiTells(t) => JsonValue::Object(vec![
            ("total".to_string(), JsonValue::Number(t.total as f64)),
            ("words".to_string(), JsonValue::Number(t.words as f64)),
            (
                "tells_per_100_words".to_string(),
                JsonValue::Number(t.density()),
            ),
        ]),
        CheckResult::Pii(findings) => JsonValue::Array(
            findings
                .iter()
                .map(|f| {
                    JsonValue::Object(vec![
                        (
                            "entity".to_string(),
                            JsonValue::String(f.entity.to_string()),
                        ),
                        ("start".to_string(), JsonValue::Number(f.start as f64)),
                        ("end".to_string(), JsonValue::Number(f.end as f64)),
                    ])
                })
                .collect(),
        ),
        CheckResult::Brand(assets) => JsonValue::Object(vec![
            (
                "primary_color".to_string(),
                assets
                    .primary_color
                    .clone()
                    .map(JsonValue::String)
                    .unwrap_or(JsonValue::Null),
            ),
            (
                "favicon".to_string(),
                assets
                    .favicon
                    .clone()
                    .map(JsonValue::String)
                    .unwrap_or(JsonValue::Null),
            ),
            (
                "fonts".to_string(),
                JsonValue::Array(
                    assets
                        .fonts
                        .iter()
                        .map(|s| JsonValue::String(s.clone()))
                        .collect(),
                ),
            ),
        ]),
        CheckResult::SecurityHeaders(report) => JsonValue::Object(vec![
            (
                "present_count".to_string(),
                JsonValue::Number(report.present_count as f64),
            ),
            (
                "findings".to_string(),
                JsonValue::Array(
                    report
                        .findings
                        .iter()
                        .map(|f| {
                            JsonValue::Object(vec![
                                ("name".to_string(), JsonValue::String(f.name.to_string())),
                                ("present".to_string(), JsonValue::Bool(f.present)),
                                (
                                    "value".to_string(),
                                    f.value
                                        .clone()
                                        .map(JsonValue::String)
                                        .unwrap_or(JsonValue::Null),
                                ),
                            ])
                        })
                        .collect(),
                ),
            ),
        ]),
        CheckResult::TechStack(findings) => JsonValue::Array(
            findings
                .iter()
                .map(|f| {
                    JsonValue::Object(vec![
                        ("name".to_string(), JsonValue::String(f.name.to_string())),
                        (
                            "category".to_string(),
                            JsonValue::String(format!("{:?}", f.category)),
                        ),
                        (
                            "matched_on".to_string(),
                            JsonValue::String(f.matched_on.clone()),
                        ),
                    ])
                })
                .collect(),
        ),
        CheckResult::Dns(report) => JsonValue::Object(vec![
            (
                "a".to_string(),
                JsonValue::Array(
                    report
                        .a
                        .iter()
                        .map(|ip| JsonValue::String(ip.to_string()))
                        .collect(),
                ),
            ),
            (
                "aaaa".to_string(),
                JsonValue::Array(
                    report
                        .aaaa
                        .iter()
                        .map(|ip| JsonValue::String(ip.to_string()))
                        .collect(),
                ),
            ),
            (
                "mx".to_string(),
                JsonValue::Array(
                    report
                        .mx
                        .iter()
                        .map(|(pref, host)| {
                            JsonValue::Object(vec![
                                ("preference".to_string(), JsonValue::Number(*pref as f64)),
                                ("host".to_string(), JsonValue::String(host.clone())),
                            ])
                        })
                        .collect(),
                ),
            ),
            (
                "txt".to_string(),
                JsonValue::Array(
                    report
                        .txt
                        .iter()
                        .map(|s| JsonValue::String(s.clone()))
                        .collect(),
                ),
            ),
            (
                "ns".to_string(),
                JsonValue::Array(
                    report
                        .ns
                        .iter()
                        .map(|s| JsonValue::String(s.clone()))
                        .collect(),
                ),
            ),
            (
                "errors".to_string(),
                JsonValue::Array(
                    report
                        .errors
                        .iter()
                        .map(|(kind, msg)| JsonValue::String(format!("{kind}: {msg}")))
                        .collect(),
                ),
            ),
        ]),
        CheckResult::Whois(Ok(report)) => JsonValue::Object(vec![
            (
                "registrar".to_string(),
                report
                    .registrar
                    .clone()
                    .map(JsonValue::String)
                    .unwrap_or(JsonValue::Null),
            ),
            (
                "creation_date".to_string(),
                report
                    .creation_date
                    .clone()
                    .map(JsonValue::String)
                    .unwrap_or(JsonValue::Null),
            ),
            (
                "expiry_date".to_string(),
                report
                    .expiry_date
                    .clone()
                    .map(JsonValue::String)
                    .unwrap_or(JsonValue::Null),
            ),
            (
                "name_servers".to_string(),
                JsonValue::Array(
                    report
                        .name_servers
                        .iter()
                        .map(|s| JsonValue::String(s.clone()))
                        .collect(),
                ),
            ),
            (
                "status".to_string(),
                JsonValue::Array(
                    report
                        .status
                        .iter()
                        .map(|s| JsonValue::String(s.clone()))
                        .collect(),
                ),
            ),
        ]),
        CheckResult::SslChain(Ok(report)) => JsonValue::Object(vec![
            ("verified".to_string(), JsonValue::Bool(report.verified)),
            (
                "verify_error".to_string(),
                report
                    .verify_error
                    .clone()
                    .map(JsonValue::String)
                    .unwrap_or(JsonValue::Null),
            ),
            (
                "subject_cn".to_string(),
                report
                    .subject_cn
                    .clone()
                    .map(JsonValue::String)
                    .unwrap_or(JsonValue::Null),
            ),
            (
                "issuer_cn".to_string(),
                report
                    .issuer_cn
                    .clone()
                    .map(JsonValue::String)
                    .unwrap_or(JsonValue::Null),
            ),
            (
                "not_before".to_string(),
                report
                    .not_before
                    .clone()
                    .map(JsonValue::String)
                    .unwrap_or(JsonValue::Null),
            ),
            (
                "not_after".to_string(),
                report
                    .not_after
                    .clone()
                    .map(JsonValue::String)
                    .unwrap_or(JsonValue::Null),
            ),
            (
                "san_dns_names".to_string(),
                JsonValue::Array(
                    report
                        .san_dns_names
                        .iter()
                        .map(|s| JsonValue::String(s.clone()))
                        .collect(),
                ),
            ),
        ]),
        CheckResult::Whois(Err(e)) | CheckResult::SslChain(Err(e)) => {
            JsonValue::Object(vec![("error".to_string(), JsonValue::String(e.clone()))])
        }
    }
}

fn seo_to_json(a: &seo::SeoAnalysis) -> JsonValue {
    let signals: Vec<JsonValue> = a
        .signals
        .iter()
        .map(|s| {
            JsonValue::Object(vec![
                (
                    "severity".to_string(),
                    JsonValue::String(format!("{:?}", s.severity)),
                ),
                ("code".to_string(), JsonValue::String(s.code.to_string())),
                ("message".to_string(), JsonValue::String(s.message.clone())),
            ])
        })
        .collect();

    let headings: Vec<JsonValue> = a
        .headings
        .iter()
        .map(|h| {
            JsonValue::Object(vec![
                ("level".to_string(), JsonValue::Number(h.level as f64)),
                ("text".to_string(), JsonValue::String(h.text.clone())),
            ])
        })
        .collect();

    let json_ld: Vec<JsonValue> = a
        .json_ld
        .iter()
        .map(|j| {
            JsonValue::Object(vec![
                ("type".to_string(), JsonValue::String(j.type_name.clone())),
                ("raw".to_string(), JsonValue::String(j.raw.clone())),
            ])
        })
        .collect();

    let og: JsonValue = JsonValue::Object(
        a.og.iter()
            .map(|(k, v)| (k.clone(), JsonValue::String(v.clone())))
            .collect(),
    );

    let twitter: JsonValue = JsonValue::Object(
        a.twitter
            .iter()
            .map(|(k, v)| (k.clone(), JsonValue::String(v.clone())))
            .collect(),
    );

    let social = JsonValue::Object(vec![
        (
            "twitter".to_string(),
            JsonValue::Array(
                a.social_handles
                    .twitter
                    .iter()
                    .map(|s| JsonValue::String(s.clone()))
                    .collect(),
            ),
        ),
        (
            "github".to_string(),
            JsonValue::Array(
                a.social_handles
                    .github
                    .iter()
                    .map(|s| JsonValue::String(s.clone()))
                    .collect(),
            ),
        ),
        (
            "linkedin".to_string(),
            JsonValue::Array(
                a.social_handles
                    .linkedin
                    .iter()
                    .map(|s| JsonValue::String(s.clone()))
                    .collect(),
            ),
        ),
        (
            "facebook".to_string(),
            JsonValue::Array(
                a.social_handles
                    .facebook
                    .iter()
                    .map(|s| JsonValue::String(s.clone()))
                    .collect(),
            ),
        ),
        (
            "instagram".to_string(),
            JsonValue::Array(
                a.social_handles
                    .instagram
                    .iter()
                    .map(|s| JsonValue::String(s.clone()))
                    .collect(),
            ),
        ),
        (
            "youtube".to_string(),
            JsonValue::Array(
                a.social_handles
                    .youtube
                    .iter()
                    .map(|s| JsonValue::String(s.clone()))
                    .collect(),
            ),
        ),
        (
            "tiktok".to_string(),
            JsonValue::Array(
                a.social_handles
                    .tiktok
                    .iter()
                    .map(|s| JsonValue::String(s.clone()))
                    .collect(),
            ),
        ),
    ]);

    JsonValue::Object(vec![
        ("url".to_string(), JsonValue::String(a.url.clone())),
        (
            "resolved_url".to_string(),
            JsonValue::String(a.resolved_url.clone()),
        ),
        ("title".to_string(), JsonValue::String(a.title.clone())),
        (
            "meta_description".to_string(),
            JsonValue::String(a.meta_description.clone()),
        ),
        ("headings".to_string(), JsonValue::Array(headings)),
        ("og".to_string(), og),
        ("twitter".to_string(), twitter),
        ("json_ld".to_string(), JsonValue::Array(json_ld)),
        (
            "robots".to_string(),
            a.robots
                .as_ref()
                .map(|s| JsonValue::String(s.clone()))
                .unwrap_or(JsonValue::Null),
        ),
        (
            "canonical".to_string(),
            a.canonical
                .as_ref()
                .map(|s| JsonValue::String(s.clone()))
                .unwrap_or(JsonValue::Null),
        ),
        (
            "word_count".to_string(),
            JsonValue::Number(a.word_count as f64),
        ),
        (
            "internal_links".to_string(),
            JsonValue::Number(a.internal_links as f64),
        ),
        (
            "external_links".to_string(),
            JsonValue::Number(a.external_links as f64),
        ),
        (
            "emails".to_string(),
            JsonValue::Array(
                a.emails
                    .iter()
                    .map(|e| JsonValue::String(e.clone()))
                    .collect(),
            ),
        ),
        (
            "phones".to_string(),
            JsonValue::Array(
                a.phones
                    .iter()
                    .map(|p| JsonValue::String(p.clone()))
                    .collect(),
            ),
        ),
        ("social_handles".to_string(), social),
        ("signals".to_string(), JsonValue::Array(signals)),
    ])
}

// ─────────────────────────────────────────────────────────────────────────────
// Dispatch
// ─────────────────────────────────────────────────────────────────────────────

#[cfg(feature = "native")]
async fn dispatch(
    req: JsonRpcRequest,
    backend: Arc<dyn FetchBackend>,
    crawl_state: Arc<Mutex<CrawlState<dyn FetchBackend>>>,
    session_counter: Arc<Mutex<u64>>,
    stdout: Arc<Mutex<dyn IoWrite + Send>>,
) -> Option<String> {
    match req.method.as_str() {
        "initialize" => Some(json_result(
            &JsonValue::Object(vec![
                (
                    "protocolVersion".to_string(),
                    JsonValue::String("2024-11-05".to_string()),
                ),
                (
                    "capabilities".to_string(),
                    JsonValue::Object(vec![("tools".to_string(), JsonValue::Object(vec![]))]),
                ),
                (
                    "serverInfo".to_string(),
                    JsonValue::Object(vec![
                        ("name".to_string(), JsonValue::String("webfold".to_string())),
                        (
                            "version".to_string(),
                            JsonValue::String("0.2.0".to_string()),
                        ),
                    ]),
                ),
            ]),
            req.id,
        )),

        "tools/list" => Some(json_result(&list_tools_result(), req.id)),

        "tools/call" => {
            let tool_name = req.params.get("name").and_then(|v| v.as_str())?;
            let arguments = req
                .params
                .get("arguments")
                .cloned()
                .unwrap_or(JsonValue::Null);

            match handle_tool(
                tool_name,
                &arguments,
                backend,
                crawl_state,
                session_counter,
                stdout,
            )
            .await
            {
                Ok(result) => Some(json_result(&result, req.id)),
                Err(e) => Some(json_error(-32603, &e, req.id)),
            }
        }

        "ping" => Some(json_result(&JsonValue::Object(vec![]), req.id)),

        // Notifications (no id expected)
        "notifications/initialized" | "notifications/cancelled" => None,

        _ => Some(json_error(
            -32601,
            &format!("method not found: {}", req.method),
            req.id,
        )),
    }
}

// ─────────────────────────────────────────────────────────────────────────────
// Main loop (stdio)
// ─────────────────────────────────────────────────────────────────────────────

/// One stdio session's shared tool state.
///
/// `serve` owns exactly one session per connection. The crawl index and the session
/// counter are the only state `handle_tool` carries across requests, so a caller with
/// no stdio (an in-process client, or a test) drives the same dispatcher through
/// [`ToolSession::dispatch_line`] rather than reimplementing a tool call.
#[cfg(feature = "native")]
pub struct ToolSession {
    backend: Arc<dyn FetchBackend>,
    crawl_state: Arc<Mutex<CrawlState<dyn FetchBackend>>>,
    session_counter: Arc<Mutex<u64>>,
}

#[cfg(feature = "native")]
impl ToolSession {
    pub fn new(backend: Arc<dyn FetchBackend>) -> Self {
        let crawl_index = CrawlIndex::new(Arc::clone(&backend));
        Self {
            backend,
            crawl_state: Arc::new(Mutex::new(CrawlState {
                active: None,
                index: Arc::new(Mutex::new(crawl_index)),
                _phantom: PhantomData,
            })),
            session_counter: Arc::new(Mutex::new(0)),
        }
    }

    /// Route one JSON-RPC request line through the tool dispatcher and return the
    /// response line. `None` means the line was a notification and has no response.
    ///
    /// `stdout` receives this session's `crawl/progress` notifications, exactly as it
    /// does under [`serve`].
    pub async fn dispatch_line(
        &self,
        line: &str,
        stdout: Arc<Mutex<dyn IoWrite + Send>>,
    ) -> Option<String> {
        let Some(req) = parse_request(line) else {
            return Some(error_result(-32700, "parse error"));
        };
        dispatch(
            req,
            self.backend.clone(),
            self.crawl_state.clone(),
            self.session_counter.clone(),
            stdout,
        )
        .await
    }
}

/// Run the MCP server. Reads JSON-RPC requests from stdin, writes responses to stdout.
/// Requires the `native` feature (network access).
#[cfg(feature = "native")]
pub async fn serve(backend: Arc<dyn FetchBackend>) {
    let session = ToolSession::new(backend);

    let stdin = io::stdin();
    let stdout = Arc::new(Mutex::new(io::stdout()));

    for line in stdin.lock().lines() {
        let Ok(line) = line else { break };

        let line = line.trim();
        if line.is_empty() {
            continue;
        }

        if let Some(resp) = session.dispatch_line(line, stdout.clone()).await {
            let _ = stdout
                .lock()
                .unwrap()
                .write_all(format!("{}\n", resp).as_bytes());
            let _ = stdout.lock().unwrap().flush();
        }
    }
}

/// Run with a tokio-backed NativeFetcher (transport::http_client).
#[cfg(feature = "native")]
pub fn run_with_defaults() {
    use crate::fetch::native::NativeFetcher;
    let fetcher: Arc<dyn FetchBackend> = Arc::new(NativeFetcher::new());
    let rt = tokio::runtime::Runtime::new().unwrap();
    rt.block_on(serve(fetcher));
}
