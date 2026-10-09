//! webfold-mcp — stdio MCP boundary for the full Webfold web stack.
//!
//! The MCP surface is a control plane over Webfold. It calls native library seams where they are
//! exposed, and shells only for long-lived services or CLI-only batch/WARC surfaces.

#![warn(clippy::pedantic)]
#![allow(
    clippy::must_use_candidate,
    clippy::doc_markdown,
    clippy::missing_errors_doc,
    clippy::missing_panics_doc,
    clippy::cast_possible_truncation,
    clippy::cast_precision_loss,
    clippy::cast_sign_loss,
    clippy::cast_possible_wrap,
    clippy::too_many_lines,
    clippy::similar_names,
    clippy::module_name_repetitions
)]

use serde_json::{json, Value};
use std::hash::{Hash, Hasher};
use std::io::{self, BufRead, Write};
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use webfold::fetch::{FetchBackend, FetchOptions};
use webfold::social::Channel;

const VERSION: &str = env!("CARGO_PKG_VERSION");
const MAX_INLINE_BYTES: usize = 256 * 1024;

static SERVICES: OnceLock<Mutex<Vec<ManagedService>>> = OnceLock::new();
static RATE_LIMITS: OnceLock<Mutex<Vec<(String, u128)>>> = OnceLock::new();

// Single process-wide tokio runtime for fetch paths. Previously every fetch handler built
// `tokio::runtime::Runtime::new()` per call (~5–20 ms of worker-thread creation each, plus the
// transport connection pool's pooled connections got dropped alongside the runtime they lived
// in). Sharing one runtime across the process keeps the pool alive between calls and amortizes
// the runtime startup across all of them.
static FETCH_RUNTIME: OnceLock<tokio::runtime::Runtime> = OnceLock::new();

fn fetch_runtime() -> &'static tokio::runtime::Runtime {
    FETCH_RUNTIME.get_or_init(|| {
        tokio::runtime::Builder::new_multi_thread()
            .enable_all()
            .worker_threads(4)
            .thread_name("webfold-fetch")
            .build()
            .expect("build fetch runtime")
    })
}

fn run_fetch<F>(fut: F) -> F::Output
where
    F: std::future::Future,
{
    let _guard = fetch_runtime().enter();
    tokio::runtime::Handle::current().block_on(fut)
}

struct ManagedService {
    id: String,
    kind: String,
    endpoint: String,
    child: std::process::Child,
}

fn main() {
    let stdin = io::stdin();
    for line in stdin.lock().lines() {
        let Ok(line) = line else {
            break;
        };
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        let msg: Value = match serde_json::from_str(line) {
            Ok(v) => v,
            Err(_) => continue,
        };
        handle(&msg);
    }
}

fn handle(msg: &Value) {
    let id = msg.get("id").unwrap_or(&Value::Null);
    let method = msg.get("method").and_then(Value::as_str).unwrap_or("");
    match method {
        "initialize" => respond(
            id,
            &json!({
                "protocolVersion": "2025-03-26",
                "capabilities": { "tools": {} },
                "serverInfo": { "name": "webfold-mcp", "version": VERSION }
            }),
        ),
        "notifications/initialized" => {}
        "tools/list" => respond(id, &json!({ "tools": tools() })),
        "tools/call" => {
            let params = msg.get("params").unwrap_or(&Value::Null);
            let name = params.get("name").and_then(Value::as_str).unwrap_or("");
            let args = params.get("arguments").unwrap_or(&Value::Null);
            match call_tool(name, args) {
                Ok(text) => respond(
                    id,
                    &json!({ "content": [{ "type": "text", "text": text }] }),
                ),
                Err(e) => error(id, -32000, &e),
            }
        }
        _ => error(id, -32601, &format!("method not found: {method}")),
    }
}

fn tools() -> Value {
    json!([
        tool(
            "webfold_fetch",
            "Fetch a URL with Webfold and return markdown, raw HTML, or links.",
            json!({
                "url": string_schema(),
                "dump": { "type": "string", "enum": ["markdown", "text", "html", "original", "links"], "default": "markdown" },
                "timeout_seconds": int_schema(1, 300, 30),
                "json": { "type": "boolean", "default": false }
            }),
            &["url"]
        ),
        tool(
            "webfold_fetch_json",
            "Fetch through Webfold's native backend and return structured metadata plus markdown/links.",
            json!({
                "url": string_schema(),
                "timeout_seconds": int_schema(1, 300, 30),
                "user_agent": string_schema(),
                "proxy": string_schema(),
                "follow_redirects": { "type": "boolean", "default": true },
                "max_redirects": int_schema(0, 50, 10),
                "include_html": { "type": "boolean", "default": false },
                "fallback_flaresolverr": { "type": "boolean", "default": true },
                "flaresolverr_timeout_ms": int_schema(1000, 60000, 20000)
            }),
            &["url"]
        ),
        tool(
            "webfold_harness_fetch",
            "Policy fetch for harnesses: cache, retry, robots check, rate limit, fallback, confidence.",
            json!({
                "url": string_schema(),
                "timeout_seconds": int_schema(1, 300, 30),
                "retries": int_schema(0, 10, 2),
                "cache": { "type": "boolean", "default": true },
                "cache_ttl_seconds": int_schema(0, 2_592_000, 86400),
                "respect_robots": { "type": "boolean", "default": true },
                "rate_limit_ms": int_schema(0, 60000, 250),
                "fallback_headless": { "type": "boolean", "default": true },
                "proxy": string_schema()
            }),
            &["url"]
        ),
        tool(
            "webfold_scrape",
            "Scrape a URL or local HTML file with Webfold and return clean markdown or chunks.",
            json!({
                "url": string_schema(),
                "chunk_chars": int_schema(256, 1_000_000, 4096),
                "jsonl": { "type": "boolean", "default": false }
            }),
            &["url"]
        ),
        tool(
            "webfold_search",
            "Search through Webfold's subsumed search adapters. Defaults to the universal web adapter.",
            json!({
                "query": string_schema(),
                "platform": { "type": "string", "default": "web" },
                "timeout_seconds": int_schema(1, 300, 60)
            }),
            &["query"]
        ),
        tool(
            "webfold_search_json",
            "Search through Webfold's subsumed adapters and return normalized result rows.",
            json!({
                "query": string_schema(),
                "platform": { "type": "string", "default": "web" },
                "timeout_seconds": int_schema(1, 300, 60)
            }),
            &["query"]
        ),
        tool(
            "webfold_serp_normalize",
            "Normalize saved SERP HTML into the engine-neutral rank/url/title/snippet/ad contract.",
            json!({
                "engine": { "type": "string", "enum": ["baidu", "bing", "duckduckgo", "ecosia", "google", "yandex"] },
                "html": { "type": "string" },
                "path": string_schema(),
                "base_url": { "type": "string", "default": "https://serp.invalid/" }
            }),
            &["engine"]
        ),
        tool(
            "webfold_workflow",
            "Run navigation, click, bounded wait, evaluation and structured extraction. Accepts the supported where/what rule subset; unsupported actions return an error.",
            json!({
                "start_url": string_schema(),
                "url": string_schema(),
                "params": { "type": "object" },
                "steps": { "type": "array" },
                "workflow": { "type": "array" }
            }),
            &[]
        ),
        tool(
            "webfold_index_search",
            "Crawl from a seed URL, build the local Webfold index, and search it.",
            json!({
                "seed_url": string_schema(),
                "query": string_schema(),
                "max_pages": int_schema(1, 10000, 50),
                "depth": int_schema(0, 20, 2),
                "top": int_schema(1, 1000, 10),
                "timeout_seconds": int_schema(1, 1800, 300)
            }),
            &["seed_url", "query"]
        ),
        tool(
            "webfold_index_crawl",
            "Crawl from a seed URL and serialize the extracted local Webfold index as JSONL.",
            json!({
                "seed_url": string_schema(),
                "max_pages": int_schema(1, 10000, 50),
                "depth": int_schema(0, 20, 2),
                "out": string_schema(),
                "timeout_seconds": int_schema(1, 1800, 300)
            }),
            &["seed_url"]
        ),
        tool(
            "webfold_index_map",
            "Discover same-origin URLs from a seed URL: sitemap first (with lastmod/changefreq/priority metadata when present), then a bounded crawl fallback when the sitemap is thin or absent, which also harvests the unfetched frontier — the returned URL count is typically far larger than max_pages.",
            json!({
                "seed_url": string_schema(),
                "max_pages": int_schema(1, 10000, 150),
                "timeout_seconds": int_schema(1, 1800, 300)
            }),
            &["seed_url"]
        ),
        tool(
            "webfold_index_file_search",
            "Search a serialized Webfold index JSONL artifact without recrawling.",
            json!({
                "path": string_schema(),
                "query": string_schema(),
                "top": int_schema(1, 1000, 10)
            }),
            &["path", "query"]
        ),
        tool(
            "webfold_index_update",
            "Crawl and merge extracted pages into a deduped persistent Webfold index JSONL artifact.",
            json!({
                "path": string_schema(),
                "seed_url": string_schema(),
                "max_pages": int_schema(1, 10000, 50),
                "depth": int_schema(0, 20, 2),
                "timeout_seconds": int_schema(1, 1800, 300)
            }),
            &["path", "seed_url"]
        ),
        tool(
            "webfold_index_stats",
            "Inspect a persistent Webfold index JSONL artifact.",
            json!({
                "path": string_schema()
            }),
            &["path"]
        ),
        tool(
            "webfold_index_prune",
            "Compact a persistent Webfold index JSONL artifact by URL and optional age.",
            json!({
                "path": string_schema(),
                "max_age_seconds": int_schema(0, 315_360_000, 0)
            }),
            &["path"]
        ),
        tool(
            "webfold_crawl",
            "Crawl a URL or HTML directory, fold shared chrome once, and optionally emit page markdown.",
            json!({
                "target": string_schema(),
                "max_pages": int_schema(1, 1_000_000, 50),
                "min_pages": int_schema(1, 1_000_000, 2),
                "chunk_chars": int_schema(256, 1_000_000, 4096),
                "jsonl": { "type": "boolean", "default": false },
                "emit": { "type": "boolean", "default": true },
                "timeout_seconds": int_schema(1, 1800, 300)
            }),
            &["target"]
        ),
        tool(
            "webfold_links",
            "Fetch a URL with Webfold and return extracted links.",
            json!({
                "url": string_schema(),
                "timeout_seconds": int_schema(1, 300, 30)
            }),
            &["url"]
        ),
        tool(
            "webfold_chunk",
            "Convert HTML, markdown, text, PDF, or URL input to markdown chunks.",
            json!({
                "source": string_schema(),
                "size": int_schema(256, 1_000_000, 4096),
                "jsonl": { "type": "boolean", "default": true },
                "timeout_seconds": int_schema(1, 600, 120)
            }),
            &["source"]
        ),
        tool(
            "webfold_pdf",
            "Convert a PDF to clean markdown or chunks through Webfold/pdffold.",
            json!({
                "path": string_schema(),
                "chunk_chars": int_schema(256, 1_000_000, 4096),
                "timeout_seconds": int_schema(1, 600, 120)
            }),
            &["path"]
        ),
        tool(
            "webfold_warc",
            "Run Webfold WARC extraction benchmark/summary on a WARC or WARC.GZ stream.",
            json!({
                "path": string_schema(),
                "limit": int_schema(1, 100_000_000, 1_000_000),
                "threads": int_schema(1, 256, 1),
                "timeout_seconds": int_schema(1, 86400, 3600)
            }),
            &["path"]
        ),
        tool(
            "webfold_warc_dump",
            "Dump response HTML pages from a WARC.GZ into a directory for identical-corpus comparisons.",
            json!({
                "path": string_schema(),
                "outdir": string_schema(),
                "max_pages": int_schema(1, 1_000_000, 2000),
                "timeout_seconds": int_schema(1, 86400, 3600)
            }),
            &["path", "outdir"]
        ),
        tool(
            "webfold_capture",
            "Capture one URL into a WARC archive (warcinfo + request + response + metadata records, \
standard digests, true CDX offsets) under the configured archive directory, and return the citation \
identity of the captured record: url, final_url, status, fetched_at, warc_file, record_id, offset, \
length, payload_digest, content_sha. The output path is chosen inside the archive directory - a \
caller cannot supply an arbitrary filesystem path.",
            json!({
                "url": string_schema(),
                "collection": string_schema(),
                "tlp": string_schema(),
                "retention_days": int_schema(0, 36500, 30),
                "timeout_seconds": int_schema(1, 600, 60)
            }),
            &["url"]
        ),
        tool(
            "webfold_batch",
            "Run Webfold batch extraction over an HTML directory.",
            json!({
                "dir": string_schema(),
                "timeout_seconds": int_schema(1, 86400, 3600)
            }),
            &["dir"]
        ),
        tool(
            "webfold_headless",
            "Navigate with Webfold headless mode using stealth and optional proxy.",
            json!({
                "url": string_schema(),
                "stealth": { "type": "boolean", "default": true },
                "proxy": string_schema(),
                "timeout_seconds": int_schema(1, 600, 120)
            }),
            &["url"]
        ),
        tool(
            "webfold_social_platforms",
            "List Webfold's subsumed social/search platform registry.",
            json!({}),
            &[]
        ),
        tool(
            "webfold_media_platforms",
            "List the cloud share platforms Webfold can acquire images from (iCloud, Dropbox, Google Photos, Google Drive; plus recognised-but-unimplemented OneDrive, Imgur, Flickr) and the video platforms served through yt-dlp.",
            json!({}),
            &[]
        ),
        tool(
            "webfold_media_pull",
            "Resolve a public cloud share link (iCloud Photos, Dropbox, Google Photos, Google Drive) to the underlying image and return its metadata plus base64. Refuses a video rather than returning a poster frame.",
            json!({
                "url": string_schema(),
                "timeout_seconds": int_schema(1, 300, 60)
            }),
            &["url"]
        ),
        tool(
            "webfold_media_formats",
            "Probe a video URL (YouTube, X, Instagram, Threads, TikTok and 1,800 more via yt-dlp) and list selectable formats with resolution, codec and estimated size.",
            json!({
                "url": string_schema(),
                "timeout_seconds": int_schema(1, 300, 60)
            }),
            &["url"]
        ),
        tool(
            "webfold_osint_ip_geo",
            "Geolocate a public IP address: country, region, city, coordinates, map link, ASN, ISP and timezone, from ipwho.is. Private and reserved addresses are refused — they have no public geolocation. The answer is where a network announces from, not where a device or a person is.",
            json!({
                "ip": string_schema(),
                "timeout_seconds": int_schema(1, 300, 20)
            }),
            &["ip"]
        ),
        tool(
            "webfold_osint_self_ip",
            "This host's own public IP address, geolocated.",
            json!({ "timeout_seconds": int_schema(1, 300, 20) }),
            &[]
        ),
        tool(
            "webfold_osint_phone",
            "Parse, validate and format a phone number: E.164, international, national and RFC 3966 forms, region, country, validity and line type. `valid` is three-state — true, false, or null when the numbering plan on file cannot decide, and null is not 'invalid'. Carrier and geocoder are null by design: they need HLR-grade prefix data Webfold does not ship.",
            json!({
                "number": string_schema(),
                "region": { "type": "string", "description": "ISO 3166-1 alpha-2 region used to interpret a number with no +country code (default ID, matching upstream GhostTrack)" }
            }),
            &["number"]
        ),
        tool(
            "webfold_osint_username",
            "Probe a table of social platforms for one username and report a verdict per site: FOUND, NOT_FOUND, INCONCLUSIVE or RETIRED. INCONCLUSIVE means the platform refused to answer — blocked, throttled, down, or an app shell — and is NOT evidence the account is absent. Three platforms answer 200 for any handle and are always inconclusive.",
            json!({
                "username": string_schema(),
                "sites": { "type": "array", "items": { "type": "string" }, "description": "Site keys to probe (see webfold_osint_sites). Omit for every live site." },
                "concurrency": int_schema(1, 32, 8),
                "timeout_seconds": int_schema(1, 300, 15)
            }),
            &["username"]
        ),
        tool(
            "webfold_osint_sites",
            "The username probe table: every site, its URL template, whether it is live or retired, and how much of a response counts as evidence for it.",
            json!({}),
            &[]
        ),
        tool(
            "webfold_osint_capabilities",
            "What the OSINT face can and cannot answer: geolocation caveats, which phone fields are unimplemented and why, numbering-plan coverage against libphonenumber's, and the username verdict set. Read this before quoting any other webfold_osint_* result.",
            json!({}),
            &[]
        ),
        tool(
            "webfold_score_user",
            "Deterministic 0-100 value and trust score for a GitHub account from a metrics document: five-tier verdict, six-dimension breakdown, risk assessment and red flags. No LLM, no auth, no network.",
            json!({ "metrics": { "type": "object", "description": "A RawMetrics document. Optional fields may be omitted; an omitted metric is zero evidence, never a poison value." } }),
            &["metrics"]
        ),
        tool(
            "webfold_compare_users",
            "Head-to-head deterministic comparison of two scored GitHub accounts, returning the winner and the score gap.",
            json!({
                "a": { "type": "object", "description": "RawMetrics for the first account" },
                "b": { "type": "object", "description": "RawMetrics for the second account" }
            }),
            &["a", "b"]
        ),
        tool(
            "webfold_user_badge",
            "Render a score badge, profile card, or mini card as standalone SVG for a GitHub account. Safe to embed in a README: every interpolated value is XML-escaped.",
            json!({
                "metrics": { "type": "object", "description": "A RawMetrics document" },
                "variant": { "type": "string", "enum": ["badge", "card", "mini"], "default": "badge" }
            }),
            &["metrics"]
        ),
        tool(
            "webfold_social_read",
            "Read posts/content from a URL through Webfold's routed social scraper.",
            json!({
                "url": string_schema(),
                "timeout_seconds": int_schema(1, 300, 60)
            }),
            &["url"]
        ),
        tool(
            "webfold_social_search",
            "Search a named Webfold social/search platform.",
            json!({
                "platform": string_schema(),
                "query": string_schema(),
                "timeout_seconds": int_schema(1, 300, 60)
            }),
            &["platform", "query"]
        ),
        tool(
            "webfold_social_crawl",
            "Crawl a routed social graph from a start URL.",
            json!({
                "url": string_schema(),
                "max": int_schema(1, 10000, 10),
                "timeout_seconds": int_schema(1, 1800, 300)
            }),
            &["url"]
        ),
        tool(
            "webfold_cdp_start",
            "Start Webfold's CDP server and return its WebSocket endpoint.",
            json!({
                "port": int_schema(1, 65535, 9222),
                "stealth": { "type": "boolean", "default": true }
            }),
            &[]
        ),
        tool(
            "webfold_proxy_start",
            "Start Webfold's intercepting HTTP/HTTPS proxy.",
            json!({
                "port": int_schema(1, 65535, 8080)
            }),
            &[]
        ),
        tool(
            "webfold_flaresolverr_start",
            "Start Webfold's FlareSolverr-compatible service for Cloudflare-shaped flows.",
            json!({
                "host": { "type": "string", "default": "127.0.0.1" },
                "port": int_schema(1, 65535, 8191),
                "prometheus": { "type": "boolean", "default": false }
            }),
            &[]
        ),
        tool(
            "webfold_service_status",
            "List MCP-managed Webfold CDP/proxy/FlareSolverr services and process status.",
            json!({}),
            &[]
        ),
        tool(
            "webfold_service_stop",
            "Stop a service started by this Webfold MCP process.",
            json!({
                "id": string_schema()
            }),
            &["id"]
        )
    ])
}

fn call_tool(name: &str, args: &Value) -> Result<String, String> {
    match name {
        "webfold_fetch" => {
            let url = required(args, "url")?;
            let dump_raw = opt_str(args, "dump").unwrap_or("markdown");
            let dump = if dump_raw == "text" {
                "markdown"
            } else {
                dump_raw
            };
            let timeout = opt_u64(args, "timeout_seconds").unwrap_or(30);
            let out = fetch_dump(url, dump, timeout)?;
            if opt_bool(args, "json").unwrap_or(false) {
                Ok(pack_json(
                    "webfold_fetch",
                    &ToolOutput {
                        stdout: out,
                        stderr: String::new(),
                    },
                ))
            } else {
                Ok(out)
            }
        }
        "webfold_fetch_json" => fetch_json_tool(args),
        "webfold_harness_fetch" => harness_fetch(args),
        "webfold_scrape" => {
            let source = required(args, "url")?;
            let timeout = opt_u64(args, "timeout_seconds").unwrap_or(30);
            let markdown = markdown_source(source, timeout)?;
            if opt_bool(args, "jsonl").unwrap_or(false) {
                let chunk_chars = opt_u64(args, "chunk_chars").unwrap_or(4096) as usize;
                return Ok(markdown_chunks_jsonl(source, &markdown, chunk_chars));
            }
            Ok(markdown)
        }
        "webfold_search" => {
            let query = required(args, "query")?;
            let platform = opt_str(args, "platform").unwrap_or("web");
            let timeout = opt_u64(args, "timeout_seconds").unwrap_or(60);
            let text = search_text(platform, query, timeout)?;
            Ok(pack_json(
                "webfold_search",
                &ToolOutput {
                    stdout: text,
                    stderr: String::new(),
                },
            ))
        }
        "webfold_search_json" => search_json(args),
        "webfold_serp_normalize" => serp_normalize(args),
        "webfold_workflow" => workflow_run(args),
        "webfold_index_search" => index_search(args),
        "webfold_index_crawl" => index_crawl(args),
        "webfold_index_map" => index_map(args),
        "webfold_index_file_search" => index_file_search(args),
        "webfold_index_update" => index_update(args),
        "webfold_index_stats" => index_stats(args),
        "webfold_index_prune" => index_prune(args),
        "webfold_crawl" => {
            let target = required(args, "target")?;
            let max = opt_u64(args, "max_pages").unwrap_or(50).to_string();
            let min = opt_u64(args, "min_pages").unwrap_or(2).to_string();
            let timeout = opt_u64(args, "timeout_seconds").unwrap_or(300);
            let mut argv = vec![
                "crawl".to_string(),
                target.to_string(),
                "--max".into(),
                max,
                "--min".into(),
                min,
            ];
            if let Some(n) = opt_u64(args, "chunk_chars") {
                argv.push("--chunk".into());
                argv.push(n.to_string());
            }
            if opt_bool(args, "jsonl").unwrap_or(false) {
                argv.push("--jsonl".into());
            }
            let out = run_owned_with_emit(&argv, timeout, opt_bool(args, "emit").unwrap_or(true))?;
            Ok(pack_json("webfold_crawl", &out))
        }
        "webfold_links" => {
            required(args, "url")?;
            let mut fetch_args = args.clone();
            fetch_args["include_html"] = json!(false);
            let parsed: Value = serde_json::from_str(&fetch_json(&fetch_args)?)
                .map_err(|e| format!("fetch links json: {e}"))?;
            let links = parsed
                .get("links")
                .and_then(Value::as_array)
                .cloned()
                .unwrap_or_default();
            Ok(links
                .iter()
                .filter_map(Value::as_str)
                .collect::<Vec<_>>()
                .join("\n"))
        }
        "webfold_chunk" => {
            let src = required(args, "source")?;
            let timeout = opt_u64(args, "timeout_seconds").unwrap_or(120);
            let size = opt_u64(args, "size").unwrap_or(4096) as usize;
            let markdown = markdown_source(src, timeout)?;
            if opt_bool(args, "jsonl").unwrap_or(true) {
                Ok(markdown_chunks_jsonl(src, &markdown, size))
            } else {
                Ok(markdown_chunks_text(src, &markdown, size))
            }
        }
        "webfold_pdf" => {
            let path = required(args, "path")?;
            let timeout = opt_u64(args, "timeout_seconds").unwrap_or(120);
            let mut argv = vec!["pdf".to_string(), path.to_string()];
            if let Some(n) = opt_u64(args, "chunk_chars") {
                argv.push("--chunk".into());
                argv.push(n.to_string());
            }
            Ok(run_owned(&argv, timeout)?.stdout)
        }
        "webfold_warc" => {
            let path = required(args, "path")?;
            let timeout = opt_u64(args, "timeout_seconds").unwrap_or(3600);
            let threads = opt_u64(args, "threads").unwrap_or(1);
            let limit = opt_u64(args, "limit").unwrap_or(1_000_000).to_string();
            let out = if threads > 1 {
                run_webfold(
                    &["warc", path, "--threads", &threads.to_string()],
                    timeout,
                    false,
                )?
            } else {
                run_webfold(&["warc", path, "--max", &limit], timeout, false)?
            };
            Ok(pack_json("webfold_warc", &out))
        }
        "webfold_warc_dump" => {
            let path = required(args, "path")?;
            let outdir = required(args, "outdir")?;
            let max = opt_u64(args, "max_pages").unwrap_or(2000).to_string();
            let timeout = opt_u64(args, "timeout_seconds").unwrap_or(3600);
            let out = run_webfold(&["dump", path, outdir, "--max", &max], timeout, false)?;
            Ok(pack_json("webfold_warc_dump", &out))
        }
        "webfold_capture" => capture_tool(args),
        "webfold_batch" => {
            let dir = required(args, "dir")?;
            let timeout = opt_u64(args, "timeout_seconds").unwrap_or(3600);
            let out = run_webfold(&["batch", dir], timeout, false)?;
            Ok(pack_json("webfold_batch", &out))
        }
        "webfold_headless" => {
            let url = required(args, "url")?;
            let stealth = opt_bool(args, "stealth").unwrap_or(true);
            let proxy = opt_str(args, "proxy").filter(|p| !p.is_empty());
            Ok(headless_markdown(url, stealth, proxy)?)
        }
        "webfold_social_platforms" => Ok(social_platforms_json()),
        "webfold_media_platforms" => Ok(media_platforms_json()),
        "webfold_osint_ip_geo" => {
            let ip = required(args, "ip")?;
            let timeout = opt_u64(args, "timeout_seconds")
                .unwrap_or(webfold::osint::ip::DEFAULT_TIMEOUT_SECS);
            let geo = run_fetch(webfold::osint::ip::lookup(ip, timeout))
                .map_err(|e| e.to_string())?;
            Ok(serde_json::to_string(&geo).map_err(|e| e.to_string())?)
        }
        "webfold_osint_self_ip" => {
            let timeout = opt_u64(args, "timeout_seconds")
                .unwrap_or(webfold::osint::ip::DEFAULT_TIMEOUT_SECS);
            let geo = run_fetch(webfold::osint::ip::self_report(timeout))
                .map_err(|e| e.to_string())?;
            Ok(serde_json::to_string(&geo).map_err(|e| e.to_string())?)
        }
        "webfold_osint_phone" => {
            let number = required(args, "number")?;
            let region = opt_str(args, "region").unwrap_or("ID");
            let info = webfold::osint::phone::inspect(number, region).map_err(|e| e.to_string())?;
            Ok(serde_json::to_string(&info).map_err(|e| e.to_string())?)
        }
        "webfold_osint_username" => {
            let username = required(args, "username")?;
            let timeout = opt_u64(args, "timeout_seconds")
                .unwrap_or(webfold::osint::username::DEFAULT_TIMEOUT_SECS);
            let concurrency = opt_u64(args, "concurrency")
                .map(|v| v as usize)
                .unwrap_or(webfold::osint::username::DEFAULT_CONCURRENCY);
            // An explicit `sites` list is honoured verbatim, retired keys
            // included: the caller named that platform, so it gets a RETIRED
            // verdict rather than an error.
            let selected: Vec<&'static webfold::osint::Site> = match args.get("sites") {
                Some(Value::Array(keys)) => keys
                    .iter()
                    .filter_map(Value::as_str)
                    .map(|k| {
                        webfold::osint::sites::site_by_key(k)
                            .ok_or_else(|| format!("no site keyed {k:?}"))
                    })
                    .collect::<Result<Vec<_>, String>>()?,
                _ => webfold::osint::sites::default_sites(),
            };
            // `run_fetch`, not `Handle::current().block_on`: a tool call arrives
            // on the JSON-RPC thread, which is not inside a runtime, and
            // `Handle::current()` there panics rather than returning an error.
            let report = run_fetch(webfold::osint::username::probe_username(
                username,
                &selected,
                concurrency,
                timeout,
                webfold::osint::username::DEFAULT_RATE_LIMIT_MS,
            ))
            .map_err(|e| e.to_string())?;
            Ok(serde_json::to_string(&report).map_err(|e| e.to_string())?)
        }
        "webfold_osint_sites" => Ok(osint_sites_json()),
        "webfold_osint_capabilities" => {
            serde_json::to_string(&webfold::osint::capabilities()).map_err(|e| e.to_string())
        }

        "webfold_media_pull" => {
            let url = required(args, "url")?;
            let timeout = opt_u64(args, "timeout_seconds")
                .unwrap_or(webfold::media::DEFAULT_TIMEOUT_SECS);
            let platform = webfold::media::detect_platform(url);
            let rt = tokio::runtime::Handle::current();
            let resolution = rt
                .block_on(webfold::media::share::resolve_share(url, timeout))
                .map_err(|e| e.to_string())?;
            let got = rt
                .block_on(webfold::media::share::download_asset(&resolution, timeout))
                .map_err(|e| e.to_string())?;
            Ok(json!({
                "kind": "webfold_media_pull",
                "platform": platform.key(),
                "source_url": got.asset.source_url,
                "method": got.asset.method,
                "content_type": got.asset.content_type,
                "size": got.asset.size,
                "datetime": got.asset.datetime,
                "base64": webfold::media::base64_encode(&got.bytes),
            })
            .to_string())
        }
        "webfold_media_formats" => {
            let url = required(args, "url")?;
            let timeout = opt_u64(args, "timeout_seconds")
                .unwrap_or(webfold::media::DEFAULT_TIMEOUT_SECS);
            let rt = tokio::runtime::Handle::current();
            let binary = rt
                .block_on(webfold::media::video::resolve_binary(true))
                .map_err(|e| e.to_string())?
                .ok_or("yt-dlp is not installed and could not be fetched automatically")?;
            let info = rt
                .block_on(webfold::media::video::probe(binary.path(), url, timeout))
                .map_err(|e| e.to_string())?;
            let formats: Vec<Value> = info
                .formats
                .iter()
                .map(|f| {
                    json!({
                        "index": f.index,
                        "id": f.id,
                        "label": f.label(),
                        "size_display": f.size_display(),
                        "has_video": f.has_video,
                        "has_audio": f.has_audio,
                    })
                })
                .collect();
            Ok(json!({
                "kind": "webfold_media_formats",
                "platform": info.platform.key(),
                "title": info.title,
                "duration_display": info.duration_display,
                "is_live": info.is_live,
                "formats": formats,
            })
            .to_string())
        }
        "webfold_score_user" | "webfold_compare_users" | "webfold_user_badge" => {
            let metrics_from = |name: &str| -> Result<webfold::gh::RawMetrics, String> {
                let v = args
                    .get(name)
                    .ok_or_else(|| format!("missing {name}"))?;
                serde_json::from_value(v.clone())
                    .map_err(|e| format!("metrics document did not parse: {e}"))
            };
            match name {
                "webfold_score_user" => {
                    let m = metrics_from("metrics")?;
                    let s = webfold::gh::score(&m);
                    let mut payload = webfold::gh::score_response(&m.username, &s);
                    if let Some(obj) = payload.as_object_mut() {
                        obj.insert("kind".into(), json!("webfold_score_user"));
                    }
                    Ok(payload.to_string())
                }
                "webfold_compare_users" => {
                    let a = metrics_from("a")?;
                    let b = metrics_from("b")?;
                    let sa = webfold::gh::score(&a);
                    let sb = webfold::gh::score(&b);
                    let cmp = webfold::gh::compare(&sa, &sb);
                    Ok(json!({
                        "kind": "webfold_compare_users",
                        "a": a.username,
                        "b": b.username,
                        "a_score": sa.final_score,
                        "b_score": sb.final_score,
                        "winner": cmp.winner.unwrap_or("tie"),
                        "gap": cmp.gap,
                    })
                    .to_string())
                }
                _ => {
                    let m = metrics_from("metrics")?;
                    let s = webfold::gh::score(&m);
                    let variant = opt_str(args, "variant").unwrap_or("badge");
                    let svg = match variant {
                        "card" => webfold::gh::card(&m.username, &s, &s.sub_scores),
                        "mini" => webfold::gh::mini_card(&m.username, &s),
                        _ => webfold::gh::score_badge(&m.username, &s),
                    };
                    Ok(json!({
                        "kind": "webfold_user_badge",
                        "variant": variant,
                        "svg": svg,
                    })
                    .to_string())
                }
            }
        }
        "webfold_social_read" => {
            let url = required(args, "url")?;
            let mut scraper = webfold::social::Scraper::new();
            let posts = scraper.read(url);
            Ok(json!({
                "kind": "webfold_social_read",
                "url": url,
                "results": normalized_post_rows(url, &posts)
            })
            .to_string())
        }
        "webfold_social_search" => {
            let platform = required(args, "platform")?;
            let query = required(args, "query")?;
            let mut scraper = webfold::social::Scraper::new();
            let posts = scraper.search(platform, query);
            Ok(json!({
                "kind": "webfold_social_search",
                "platform": platform,
                "query": query,
                "results": normalized_post_rows(platform, &posts)
            })
            .to_string())
        }
        "webfold_social_crawl" => {
            let url = required(args, "url")?;
            let max = opt_u64(args, "max").unwrap_or(10) as usize;
            let mut scraper = webfold::social::Scraper::new();
            let posts = webfold::social::crawl(&mut scraper, url, max);
            Ok(json!({
                "kind": "webfold_social_crawl",
                "url": url,
                "max": max,
                "results": normalized_post_rows(url, &posts)
            })
            .to_string())
        }
        "webfold_cdp_start" => {
            let port = opt_u64(args, "port").unwrap_or(9222).to_string();
            let mut argv = vec!["headless".to_string(), "serve".to_string(), port.clone()];
            if opt_bool(args, "stealth").unwrap_or(true) {
                argv.push("--stealth".into());
            }
            let endpoint = format!("ws://127.0.0.1:{port}");
            let id = spawn_service("cdp", endpoint.as_str(), webfold_bin(), argv, &[])?;
            Ok(
                json!({ "id": id, "endpoint": endpoint, "command": "webfold headless serve" })
                    .to_string(),
            )
        }
        "webfold_proxy_start" => {
            let port = opt_u64(args, "port").unwrap_or(8080).to_string();
            let endpoint = format!("http://127.0.0.1:{port}");
            let id = spawn_service(
                "proxy",
                endpoint.as_str(),
                webfold_bin(),
                vec!["proxy".into(), port.clone()],
                &[],
            )?;
            Ok(json!({ "id": id, "endpoint": endpoint, "command": "webfold proxy" }).to_string())
        }
        "webfold_flaresolverr_start" => {
            let host = opt_str(args, "host").unwrap_or("127.0.0.1");
            let port = opt_u64(args, "port").unwrap_or(8191).to_string();
            let prometheus = if opt_bool(args, "prometheus").unwrap_or(false) {
                "1"
            } else {
                "0"
            };
            let endpoint = format!("http://{host}:{port}/v1");
            let id = spawn_service(
                "flaresolverr",
                endpoint.as_str(),
                flaresolverr_bin(),
                Vec::new(),
                &[
                    ("HOST", host),
                    ("PORT", &port),
                    ("PROMETHEUS_ENABLED", prometheus),
                ],
            )?;
            Ok(json!({ "id": id, "endpoint": endpoint, "health": format!("http://{host}:{port}/health"), "command": "flaresolverr" }).to_string())
        }
        "webfold_service_status" => service_status(),
        "webfold_service_stop" => service_stop(args),
        _ => Err(format!("unknown tool: {name}")),
    }
}

fn fetch_json(args: &Value) -> Result<String, String> {
    let url = required(args, "url")?;
    let timeout = opt_u64(args, "timeout_seconds").unwrap_or(30);
    let opts = FetchOptions {
        user_agent: opt_str(args, "user_agent").map(str::to_string),
        proxy: opt_str(args, "proxy")
            .filter(|s| !s.is_empty())
            .map(str::to_string),
        follow_redirects: opt_bool(args, "follow_redirects").unwrap_or(true),
        max_redirects: opt_u64(args, "max_redirects").unwrap_or(10) as u32,
        timeout_ms: timeout.saturating_mul(1000),
        rate_limit_ms: 0,
        extra_headers: None,
        // No credential headers are set on this route, so the origin that owns them is
        // the requested URL's own; `caller_credential_origin` reads it from the fetch
        // URL when this is `None`.
        effective_url: None,
    };
    let started = std::time::Instant::now();
    let resp = run_fetch(async {
        // The fetcher picks up the shared process-wide pool via `tokio::runtime::Handle::current()`,
        // which `run_fetch` enters before driving the future. Pooled keepalive connections
        // survive across calls within the same MCP process for the first time.
        webfold::fetch::native::NativeFetcher::new()
            .fetch(url, &opts)
            .await
    })?;
    let elapsed_ms = started.elapsed().as_millis();
    let html = String::from_utf8_lossy(&resp.body).into_owned();
    let blocks = webfold::to_blocks(&html, url);
    let (markdown, kept, dropped) = webfold::render(&blocks, None, 1);
    let links = webfold::links(&blocks);
    let content_type = header_value(&resp.headers, "content-type");
    let title = title_from_html_or_markdown(&html, &markdown);
    let mut out = json!({
        "url": url,
        "final_url": url,
        "status": resp.status,
        "content_type": content_type,
        "headers": resp.headers,
        "bytes": resp.body.len(),
        "elapsed_ms": elapsed_ms,
        "title": title,
        "markdown": markdown,
        "links": links,
        "blocks": { "total": blocks.len(), "kept": kept, "dropped": dropped },
        "confidence": confidence(&markdown, resp.status),
    });
    if opt_bool(args, "include_html").unwrap_or(false) {
        out["html"] = json!(html);
    }
    Ok(pack_value("webfold_fetch_json", &out))
}

// 5xx, 408 (Request Timeout), 429 (Too Many Requests) — transient and worth retrying.
// 4xx other than those (e.g. 403, 404, 401) are not transient — headless fallback may help
// with 403 bot-blocks but a retry on the same path won't.
fn is_transient_status(status: u16) -> bool {
    status == 408 || status == 429 || (500..600).contains(&status)
}

// Classify a fetch error string as transient (network/race) vs fatal (auth, gone).
// Conservative: anything we can't classify as transient is treated as fatal.
fn is_transient_error(err: &str) -> bool {
    let lower = err.to_ascii_lowercase();
    lower.contains("timeout")
        || lower.contains("connection reset")
        || lower.contains("connection refused")
        || lower.contains("temporarily unavailable")
        || lower.contains("handshake") // some TLS servers fail intermittent; one retry can pass
}

// ─────────────────────────────────────────────────────────────────────────────
// FlareSolverr fallback — kept in sync by hand with `bin/flaresolverr.rs`'s own
// `looks_like_challenge`: same five markers, same 403/503 gate. Not shared via the lib because
// it's a five-line heuristic and these are two independent binaries (webfold-mcp shells or calls
// flaresolverr as a service; it doesn't link against the flaresolverr binary).
// ─────────────────────────────────────────────────────────────────────────────

/// Text markers that show up on known Cloudflare/DDoS-Guard interstitials. Marker-only (no
/// status check) so it can also grade a FlareSolverr *solution* body, which may still be an
/// interstitial even when FlareSolverr itself answers "ok" at the wire-protocol level.
fn has_challenge_markers(text: &str) -> bool {
    let lower = text.to_lowercase();
    lower.contains("just a moment")
        || lower.contains("checking your browser")
        || lower.contains("cf-browser-verification")
        || lower.contains("cf_chl_opt")
        || lower.contains("ddos-guard")
        || lower.contains("attention required! | cloudflare")
}

/// A *fetch* response is only worth escalating to FlareSolverr when it's shaped like a known
/// challenge/bot-block: a 403/503 status carrying one of the interstitial markers above. Plain
/// low-confidence pages (thin content, no markers) never reach FlareSolverr — that's what keeps
/// ordinary fetches from paying its latency.
fn looks_like_challenge_response(status: u16, text: &str) -> bool {
    (status == 403 || status == 503) && has_challenge_markers(text)
}

/// What FlareSolverr actually solved, once its solution has passed the honesty gate below.
#[derive(Debug)]
struct FlareSolverrOutcome {
    html: String,
    final_url: String,
    status: u16,
}

/// An already-managed FlareSolverr service's endpoint, if `webfold_flaresolverr_start` (or this
/// module's own auto-start below) already registered one in this process's `services()`.
fn flaresolverr_endpoint() -> Option<String> {
    let guard = services().lock().ok()?;
    guard
        .iter()
        .find(|s| s.kind == "flaresolverr")
        .map(|s| s.endpoint.clone())
}

/// GET `health_url` with a short bound; true only on a 200. Used both to detect an
/// externally-started instance already listening on the default port, and to poll a freshly
/// spawned one until it accepts connections.
fn flaresolverr_healthy(health_url: &str) -> bool {
    run_fetch(async {
        let client = transport::http_client::Client::new();
        matches!(
            tokio::time::timeout(Duration::from_millis(700), client.get(health_url).send()).await,
            Ok(Ok(resp)) if resp.status().as_u16() == 200
        )
    })
}

/// Resolve a FlareSolverr `/v1` endpoint, starting one via the same service lifecycle
/// `webfold_flaresolverr_start` uses if none is available yet. Reuse order: (1) an instance this
/// process already manages (any port), (2) an instance already listening on the default port
/// (started outside this process — e.g. by hand for manual validation), (3) spawn a new one and
/// wait, bounded, for it to become healthy.
fn ensure_flaresolverr() -> Result<String, String> {
    if let Some(endpoint) = flaresolverr_endpoint() {
        return Ok(endpoint);
    }
    let host = "127.0.0.1";
    let port = "8191";
    let endpoint = format!("http://{host}:{port}/v1");
    let health_url = format!("http://{host}:{port}/health");
    if flaresolverr_healthy(&health_url) {
        return Ok(endpoint);
    }
    spawn_service(
        "flaresolverr",
        &endpoint,
        flaresolverr_bin(),
        Vec::new(),
        &[("HOST", host), ("PORT", port), ("PROMETHEUS_ENABLED", "0")],
    )?;
    let deadline = std::time::Instant::now() + Duration::from_secs(8);
    while std::time::Instant::now() < deadline {
        if flaresolverr_healthy(&health_url) {
            return Ok(endpoint);
        }
        std::thread::sleep(Duration::from_millis(200));
    }
    Err("flaresolverr did not become healthy within 8s of starting".to_string())
}

/// Call FlareSolverr's `/v1` `request.get` for `url`, bounded by `max_timeout_ms`.
///
/// `Ok(None)` means FlareSolverr answered but did NOT solve the challenge — its `solution`
/// still carries a 403/503 or challenge markers. That is reported as "not solved," never
/// upgraded to a success: a caller must not claim a challenge was solved when the service's own
/// solution is itself a challenge/block page. `Err` covers transport/service failures (can't
/// reach/start the service, malformed response).
fn flaresolverr_solve(
    url: &str,
    max_timeout_ms: u64,
) -> Result<Option<FlareSolverrOutcome>, String> {
    let endpoint = ensure_flaresolverr()?;
    let body = json!({
        "cmd": "request.get",
        "url": url,
        "maxTimeout": max_timeout_ms,
    })
    .to_string();
    let resp_text = run_fetch(async {
        let client = transport::http_client::Client::new();
        let resp = tokio::time::timeout(
            Duration::from_millis(max_timeout_ms.saturating_add(5_000)),
            client
                .post(&endpoint)
                .header(
                    transport::http_types::header::CONTENT_TYPE,
                    "application/json",
                )
                .body(body.into_bytes())
                .send(),
        )
        .await
        .map_err(|_| "flaresolverr request timed out".to_string())?
        .map_err(|e| format!("flaresolverr request failed: {e}"))?;
        let http_status = resp.status().as_u16();
        let bytes = resp.bytes().await;
        let text = String::from_utf8_lossy(&bytes).into_owned();
        if http_status != 200 {
            return Err(format!(
                "flaresolverr HTTP {http_status}: {}",
                preview(&text)
            ));
        }
        Ok(text)
    })?;

    let parsed: Value = serde_json::from_str(&resp_text)
        .map_err(|e| format!("flaresolverr: invalid JSON response: {e}"))?;
    let outer_status = parsed.get("status").and_then(Value::as_str).unwrap_or("");
    if outer_status != "ok" {
        let msg = parsed
            .get("message")
            .and_then(Value::as_str)
            .unwrap_or("unknown error");
        return Err(format!("flaresolverr: {msg}"));
    }
    let solution = parsed.get("solution").cloned().unwrap_or(Value::Null);
    let sol_status = solution.get("status").and_then(Value::as_u64).unwrap_or(0) as u16;
    let html = solution
        .get("response")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    let final_url = solution
        .get("url")
        .and_then(Value::as_str)
        .unwrap_or(url)
        .to_string();

    // Honesty gate: the /v1 call itself succeeding (outer "status":"ok") says nothing about
    // whether the CHALLENGE was solved — FlareSolverr still answers "ok" and hands back the
    // last page it saw even when that page is the unsolved 403/503 interstitial, or a 200 that
    // still carries challenge markers (Cloudflare serves some Turnstile pages with a 200).
    if sol_status == 403
        || sol_status == 503
        || has_challenge_markers(&html)
        || html.trim().is_empty()
    {
        return Ok(None);
    }
    Ok(Some(FlareSolverrOutcome {
        html,
        final_url,
        status: sol_status,
    }))
}

// MCP-side `webfold_fetch_json` tool entry: lifts the harness_fetch policy defaults
// (retry + headless fallback) so the *direct product path* doesn't underperform
// `webfold_harness_fetch`. The internals (harness_fetch's own retry loop) call
// `fetch_json(args)` directly, so this policy is only paid once per tool call.
fn fetch_json_tool(args: &Value) -> Result<String, String> {
    // Keep the response size honest by NOT pasting include_html into retries/fallback.
    let mut thin_args = args.clone();
    thin_args["include_html"] = json!(false);

    let retries: u64 = opt_u64(&thin_args, "retries").unwrap_or(1); // 0 = no retry, 1 = one retry
    let fallback_headless: bool = opt_bool(&thin_args, "fallback_headless").unwrap_or(true);
    let mut attempts: u64 = 0;
    let mut last_text: Option<String> = None;
    let mut last_err: Option<String> = None;
    for attempt in 0..=retries {
        attempts = attempt + 1;
        match fetch_json(&thin_args) {
            Ok(text) => {
                // Parse to inspect confidence and decide whether to retry / accept.
                let Ok(parsed) = serde_json::from_str::<Value>(&text) else {
                    last_text = Some(text);
                    break;
                };
                let conf = parsed
                    .get("confidence")
                    .and_then(Value::as_f64)
                    .unwrap_or(0.0);
                let status = parsed.get("status").and_then(Value::as_u64).unwrap_or(0) as u16;
                // Accept when confidence is good; otherwise, if there's still budget AND
                // the failure looks transient, retry. On the final attempt, break out and
                // let the headless fallback (if enabled) try to rescue low-confidence pages.
                if conf >= 0.35 {
                    last_text = Some(text);
                    last_err = None;
                    break;
                }
                let still_budget = attempt < retries;
                let transient = is_transient_status(status)
                    || (status == 0
                        && is_transient_error(
                            parsed.get("error").and_then(Value::as_str).unwrap_or(""),
                        ));
                if still_budget && transient {
                    std::thread::sleep(std::time::Duration::from_millis(150 * (attempt + 1)));
                    last_text = Some(text);
                    continue;
                }
                last_text = Some(text);
                last_err = None;
                break;
            }
            Err(e) => {
                last_err = Some(e.clone());
                let transient = is_transient_error(&e);
                if attempt < retries && transient {
                    std::thread::sleep(std::time::Duration::from_millis(150 * (attempt + 1)));
                    continue;
                }
                break;
            }
        }
    }

    if last_text.is_none() {
        return Err(last_err.unwrap_or_else(|| "fetch_json: no response".into()));
    }
    let mut text = last_text.unwrap();
    // Inline headless fallback when the parsed page looks like a JS shell or a
    // bot-friction placeholder — same `confidence` threshold as `harness_fetch`'s
    // outer fallback. 0.35 is the documented seam (see harness_fetch).
    let mut parsed: Value =
        serde_json::from_str(&text).map_err(|e| format!("fetch_json: parse post-retry: {e}"))?;
    let conf = parsed
        .get("confidence")
        .and_then(Value::as_f64)
        .unwrap_or(0.0);
    let status = parsed.get("status").and_then(Value::as_u64).unwrap_or(0) as u16;
    // Captured before the engine/headless fallback below can overwrite `status`/`markdown` in
    // `parsed` — the FlareSolverr tier needs to know whether the ORIGINAL response looked like a
    // recognized challenge, independent of whatever those cheaper tiers did with it afterward.
    let original_challenge = looks_like_challenge_response(
        status,
        &format!(
            "{} {}",
            parsed.get("title").and_then(Value::as_str).unwrap_or(""),
            parsed.get("markdown").and_then(Value::as_str).unwrap_or("")
        ),
    );
    if conf < 0.35 && fallback_headless && (status == 200 || status == 0 || status == 403) {
        let url = required(&thin_args, "url")?;
        let proxy = opt_str(&thin_args, "proxy").filter(|p| !p.is_empty());
        let mut fallback_outcome = "headless_failed";
        // Engine-based fallback: webfold's own browser engine (`webfold::engine::Engine`)
        // fetches + builds the DOM tree + extracts `<script>` blocks + lifts each one through
        // `crate::lift::parse_js` + evaluates on the page's substrate. The post-JS DOM is
        // reachable via `Engine::page_text`. The previous `headless_markdown` path was
        // transport + stealth headers only — it never ran JS, so it couldn't render any
        // page whose content lives in script-driven DOM.
        let engine_outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let mut eng = webfold::engine::Engine::new();
            let pid = eng.new_page(url);
            // The Engine runs async on its own runtime; bridge via `run_fetch` so we don't
            // create yet another per-call tokio runtime here.
            let url_owned = url.to_string();
            run_fetch(async move {
                match eng.goto_async(pid, &url_owned).await {
                    Ok(_) => {
                        // Pull the post-JS DOM text via the existing query path. `page_text`
                        // returns the inner_text of the rendered document; for sites where
                        // scripts mutated the DOM this is what the user sees, not the raw
                        // HTML the server sent.
                        let pt = eng.page_text(pid).unwrap_or_default();
                        let ttl = eng
                            .query(pid, "title")
                            .and_then(|s| if s.is_empty() { None } else { Some(s) })
                            .unwrap_or_else(|| {
                                pt.lines()
                                    .find_map(|l| l.strip_prefix("# ").map(str::to_string))
                                    .unwrap_or_default()
                            });
                        Ok::<_, String>((pt, ttl, eng.active_pages()))
                    }
                    Err(e) => Err(e),
                }
            })
        }));
        match engine_outcome {
            Ok(Ok((post_js_md, ttl, _active_pages))) if !post_js_md.trim().is_empty() => {
                let new_conf = confidence(&post_js_md, 200);
                if new_conf > conf {
                    let bytes = post_js_md.len();
                    let blocks_count = post_js_md.matches('\n').count() + 1;
                    parsed["markdown"] = json!(post_js_md);
                    parsed["title"] = json!(ttl);
                    parsed["status"] = json!(200);
                    parsed["content_type"] = json!("text/html; render=webfold-engine");
                    parsed["bytes"] = json!(bytes);
                    parsed["elapsed_ms"] = json!(parsed
                        .get("elapsed_ms")
                        .and_then(Value::as_u64)
                        .unwrap_or(0));
                    parsed["confidence"] = json!(new_conf);
                    parsed["blocks"] = json!({
                        "total": blocks_count,
                        "kept": blocks_count,
                        "dropped": 0,
                        "render": "webfold-engine"
                    });
                    fallback_outcome = "webfold_engine";
                }
            }
            Ok(Ok(_)) => {
                fallback_outcome = "engine_empty";
            }
            Ok(Err(_)) | Err(_) => {
                // Engine itself failed (TLS, transport, etc.) — fall back to the shallow
                // `headless_markdown` only if the URL would otherwise be empty. This keeps
                // the policy metadata honest: `webfold_engine` is the primary path,
                // `headless` is the legacy fallback used only when the engine itself errors.
                match headless_markdown(url, true, proxy) {
                    Ok(hmd) if !hmd.trim().is_empty() => {
                        let new_conf = confidence(&hmd, 200);
                        if new_conf > conf {
                            let bytes = hmd.len();
                            let title = title_from_html_or_markdown("", &hmd);
                            let blocks_count = hmd.matches('\n').count() + 1;
                            parsed["markdown"] = json!(hmd);
                            parsed["title"] = json!(title);
                            parsed["status"] = json!(200);
                            parsed["content_type"] = json!("text/html; render=headless");
                            parsed["bytes"] = json!(bytes);
                            parsed["elapsed_ms"] = json!(parsed
                                .get("elapsed_ms")
                                .and_then(Value::as_u64)
                                .unwrap_or(0));
                            parsed["confidence"] = json!(new_conf);
                            parsed["blocks"] = json!({
                                "total": blocks_count,
                                "kept": blocks_count,
                                "dropped": 0,
                                "render": "headless"
                            });
                            fallback_outcome = "headless";
                        } else {
                            fallback_outcome = "engine_then_headless_lower";
                        }
                    }
                    Ok(_) => {
                        fallback_outcome = "engine_error_headless_empty";
                    }
                    Err(_) => {
                        fallback_outcome = "engine_error_headless_error";
                    }
                }
            }
        }
        parsed["policy"] = json!({
            "attempts": attempts,
            "fallback": fallback_outcome,
            "transient_retries": retries,
        });
    } else {
        // Even on the happy path, surface the policy metadata so the boundary is visible.
        parsed["policy"] = json!({
            "attempts": attempts,
            "fallback": "native",
            "transient_retries": retries,
        });
    }

    // FlareSolverr tier — only reached when the ORIGINAL response was challenge-shaped (403/503
    // + a known interstitial marker) AND confidence is still low after whatever the engine/
    // headless tier above managed. Gating on `original_challenge` (not just low confidence) is
    // what keeps ordinary low-confidence-but-not-blocked fetches from ever paying FlareSolverr's
    // latency — a ~10s+ browser round trip is only worth it for a recognized bot-block.
    let fallback_flaresolverr = opt_bool(&thin_args, "fallback_flaresolverr").unwrap_or(true);
    let conf_after = parsed
        .get("confidence")
        .and_then(Value::as_f64)
        .unwrap_or(conf);
    if original_challenge && fallback_flaresolverr && conf_after < 0.35 {
        let url = required(&thin_args, "url")?;
        let max_timeout_ms = opt_u64(&thin_args, "flaresolverr_timeout_ms")
            .unwrap_or(20_000)
            .clamp(1_000, 60_000);
        let flare_outcome = match flaresolverr_solve(url, max_timeout_ms) {
            Ok(Some(outcome)) => {
                let blocks = webfold::to_blocks(&outcome.html, &outcome.final_url);
                let (markdown, kept, dropped) = webfold::render(&blocks, None, 1);
                let new_conf = confidence(&markdown, outcome.status);
                parsed["markdown"] = json!(markdown);
                parsed["title"] = json!(title_from_html_or_markdown(&outcome.html, &markdown));
                parsed["status"] = json!(outcome.status);
                parsed["final_url"] = json!(outcome.final_url);
                parsed["content_type"] = json!("text/html; render=flaresolverr");
                parsed["bytes"] = json!(outcome.html.len());
                parsed["confidence"] = json!(new_conf);
                parsed["blocks"] = json!({
                    "total": blocks.len(),
                    "kept": kept,
                    "dropped": dropped,
                    "render": "flaresolverr"
                });
                "solved"
            }
            Ok(None) => "challenge_not_solved",
            Err(e) => {
                parsed["policy"]["flaresolverr_error"] = json!(e);
                "error"
            }
        };
        parsed["policy"]["flaresolverr"] = json!(flare_outcome);
    }

    text = pack_value("webfold_fetch_json", &parsed);
    Ok(text)
}

fn harness_fetch(args: &Value) -> Result<String, String> {
    let url = required(args, "url")?;
    let cache_enabled = opt_bool(args, "cache").unwrap_or(true);
    let ttl = opt_u64(args, "cache_ttl_seconds").unwrap_or(86400);
    if cache_enabled {
        if let Some(cached) = read_cache(url, ttl) {
            return Ok(cached);
        }
    }

    let respect_robots = opt_bool(args, "respect_robots").unwrap_or(true);
    let rate_limit_ms = opt_u64(args, "rate_limit_ms").unwrap_or(250);

    if respect_robots && !robots_allows(url)? {
        return Ok(json!({
            "url": url,
            "policy": {
                "cache": cache_enabled,
                "robots": true,
                "robots_status": "disallowed",
                "rate_limit_ms": rate_limit_ms,
                "fallback": "none"
            },
            "result": {
                "url": url,
                "status": 0,
                "confidence": 0.0,
                "markdown": ""
            }
        })
        .to_string());
    }

    rate_limit(url, rate_limit_ms);

    let retries = opt_u64(args, "retries").unwrap_or(2);
    let fallback_headless = opt_bool(args, "fallback_headless").unwrap_or(true);
    let mut last = String::new();
    for attempt in 0..=retries {
        let mut fetch_args = args.clone();
        fetch_args["include_html"] = json!(false);
        match fetch_json(&fetch_args) {
            Ok(text) => {
                let parsed: Value =
                    serde_json::from_str(&text).unwrap_or_else(|_| json!({ "raw": text }));
                let conf = parsed
                    .get("confidence")
                    .and_then(Value::as_f64)
                    .unwrap_or(0.0);
                if conf >= 0.35 || (attempt == retries && !fallback_headless) {
                    let packed = json!({
                        "policy": {
                            "cache": cache_enabled,
                            "robots": respect_robots,
                            "robots_status": if respect_robots { "allowed" } else { "not_checked" },
                            "rate_limit_ms": rate_limit_ms,
                            "attempts": attempt + 1,
                            "fallback": "native"
                        },
                        "result": parsed
                    })
                    .to_string();
                    if cache_enabled {
                        write_cache(url, &packed);
                    }
                    return Ok(packed);
                }
                last = text;
            }
            Err(e) => last = e,
        }
        std::thread::sleep(Duration::from_millis(200 * (attempt + 1)));
    }

    if fallback_headless {
        let url = required(args, "url")?;
        let markdown =
            headless_markdown(url, true, opt_str(args, "proxy").filter(|p| !p.is_empty()))?;
        let conf = confidence(&markdown, 200);
        let packed = json!({
            "policy": {
                "cache": cache_enabled,
                "robots": respect_robots,
                "robots_status": if respect_robots { "allowed" } else { "not_checked" },
                "rate_limit_ms": rate_limit_ms,
                "fallback": "headless"
            },
            "result": {
                "url": url,
                "status": 200,
                "markdown": markdown,
                "stderr": "",
                "confidence": conf
            }
        })
        .to_string();
        if cache_enabled {
            write_cache(url, &packed);
        }
        return Ok(packed);
    }

    Err(last)
}

fn search_json(args: &Value) -> Result<String, String> {
    let query = required(args, "query")?;
    let platform = opt_str(args, "platform").unwrap_or("web");
    let timeout = opt_u64(args, "timeout_seconds").unwrap_or(60);
    let started = std::time::Instant::now();
    if platform == "web" {
        if let Ok(rows) = web_search_rows(query, timeout) {
            if !rows.is_empty() {
                return Ok(json!({
                    "query": query,
                    "platform": platform,
                    "elapsed_ms": started.elapsed().as_millis(),
                    "results": rows,
                    "stderr": ""
                })
                .to_string());
            }
        }
    }
    let mut scraper = webfold::social::Scraper::new();
    let posts = scraper.search(platform, query);
    Ok(json!({
        "query": query,
        "platform": platform,
        "elapsed_ms": started.elapsed().as_millis(),
        "results": normalized_post_rows(platform, &posts),
        "stderr": ""
    })
    .to_string())
}

fn serp_normalize(args: &Value) -> Result<String, String> {
    let engine = required(args, "engine")?;
    let base = opt_str(args, "base_url").unwrap_or("https://serp.invalid/");
    let html = if let Some(html) = opt_str(args, "html") {
        html.to_string()
    } else if let Some(path) = opt_str(args, "path") {
        std::fs::read_to_string(path).map_err(|e| format!("read SERP HTML: {e}"))?
    } else {
        return Err("webfold_serp_normalize requires html or path".into());
    };
    let normalized = webfold::serp::normalize(engine, &html, base)?;
    serde_json::to_string(&normalized).map_err(|e| format!("serialize SERP response: {e}"))
}

fn workflow_run(args: &Value) -> Result<String, String> {
    // A workflow array belongs to the top-level contract with params/start_url.
    // Only unwrap the optional legacy object envelope.
    let spec = args
        .get("workflow")
        .filter(|value| value.is_object())
        .unwrap_or(args);
    let result = webfold::workflow::run(spec)?;
    serde_json::to_string(&result).map_err(|e| format!("serialize workflow result: {e}"))
}

fn web_search_rows(query: &str, timeout: u64) -> Result<Vec<Value>, String> {
    let url = format!("https://duckduckgo.com/html/?q={}", query_encode(query));
    let opts = FetchOptions {
        user_agent: Some(
            "Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/120 Safari/537.36"
                .to_string(),
        ),
        follow_redirects: true,
        max_redirects: 5,
        timeout_ms: timeout.saturating_mul(1000),
        ..Default::default()
    };
    let rt = tokio::runtime::Runtime::new().map_err(|e| format!("tokio runtime: {e}"))?;
    let resp = rt.block_on(async {
        let fetcher = webfold::fetch::native::NativeFetcher::new();
        fetcher.fetch(&url, &opts).await
    })?;
    if resp.status >= 400 {
        return Ok(Vec::new());
    }

    let html = String::from_utf8_lossy(&resp.body);
    let mut rows = Vec::new();
    let mut rest = html.as_ref();
    while let Some(pos) = rest.find("result__a") {
        rest = &rest[pos..];
        let Some(href_at) = rest.find("href=\"") else {
            break;
        };
        let href_start = href_at + 6;
        let Some(href_end) = rest[href_start..].find('"') else {
            break;
        };
        let raw_href = &rest[href_start..href_start + href_end];
        let after = &rest[href_start + href_end..];
        let Some(gt) = after.find('>') else {
            break;
        };
        let Some(close) = after[gt + 1..].find("</a>") else {
            break;
        };
        let url = ddg_result_url(raw_href);
        let title = html_text(&after[gt + 1..gt + 1 + close]);
        if !url.is_empty() && !title.is_empty() && !is_ddg_ad_url(&url) {
            let rank = rows.len();
            rows.push(json!({
                "rank": rank,
                "kind": "web",
                "title": title,
                "url": url,
                "snippet": "",
                "source": "web",
                "community": "",
                "author": "",
                "timestamp": 0,
                "score": 1.0 / (rank as f64 + 1.0),
                "matches": 0,
                "stance": 0.0
            }));
            if rows.len() >= 20 {
                break;
            }
        }
        rest = after;
    }
    Ok(rows)
}

fn normalized_post_rows(source: &str, posts: &[webfold::social::Post]) -> Vec<Value> {
    posts
        .iter()
        .enumerate()
        .map(|(rank, post)| {
            let stance = webfold::social::lexicon_stance(&post.text);
            json!({
                "rank": rank,
                "kind": "post",
                "title": title_from_html_or_markdown("", &post.text),
                "url": post.url,
                "snippet": post.text.chars().take(360).collect::<String>().replace('\n', " "),
                "source": source,
                "community": post.community,
                "author": post.author,
                "timestamp": post.ts,
                "score": 1.0 / (rank as f64 + 1.0),
                "matches": 0,
                "stance": stance
            })
        })
        .collect()
}

fn fetch_dump(url: &str, dump: &str, timeout: u64) -> Result<String, String> {
    let opts = FetchOptions {
        follow_redirects: true,
        max_redirects: 10,
        timeout_ms: timeout.saturating_mul(1000),
        ..Default::default()
    };
    let rt = tokio::runtime::Runtime::new().map_err(|e| format!("tokio runtime: {e}"))?;
    let resp = rt.block_on(async {
        let fetcher = webfold::fetch::native::NativeFetcher::new();
        fetcher.fetch(url, &opts).await
    })?;
    if resp.status >= 400 {
        return Err(format!("HTTP {}", resp.status));
    }
    let html = String::from_utf8_lossy(&resp.body).into_owned();
    match dump {
        "html" | "original" => Ok(html),
        "links" => {
            let blocks = webfold::to_blocks(&html, url);
            Ok(webfold::links(&blocks).join("\n"))
        }
        _ => {
            let blocks = webfold::to_blocks(&html, url);
            let (markdown, _, _) = webfold::render(&blocks, None, 1);
            Ok(markdown)
        }
    }
}

fn search_text(platform: &str, query: &str, timeout: u64) -> Result<String, String> {
    if platform == "web" {
        let rows = web_search_rows(query, timeout)?;
        if !rows.is_empty() {
            return Ok(rows
                .iter()
                .enumerate()
                .map(|(i, row)| {
                    format!(
                        "[{}] {} · {}",
                        i,
                        row.get("title").and_then(Value::as_str).unwrap_or(""),
                        row.get("url").and_then(Value::as_str).unwrap_or("")
                    )
                })
                .collect::<Vec<_>>()
                .join("\n"));
        }
    }
    let mut scraper = webfold::social::Scraper::new();
    let posts = scraper.search(platform, query);
    Ok(posts
        .iter()
        .enumerate()
        .map(|(i, post)| {
            let preview = post
                .text
                .chars()
                .take(160)
                .collect::<String>()
                .replace('\n', " ");
            format!("[{}] ({}) {}", i, post.community, preview)
        })
        .collect::<Vec<_>>()
        .join("\n"))
}

/// The username probe table, as JSON.
///
/// Same content as `webfold osint sites --json`, produced by the same `Site`
/// values — the two surfaces cannot drift because neither holds a copy.
fn osint_sites_json() -> String {
    let rows: Vec<Value> = webfold::osint::sites::SITES
        .iter()
        .map(|s| {
            json!({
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
    json!({
        "kind": "webfold_osint_sites",
        "schema_version": webfold::osint::SCHEMA_VERSION,
        "live": webfold::osint::sites::default_sites().len(),
        "total": webfold::osint::sites::SITES.len(),
        "sites": rows,
    })
    .to_string()
}

fn media_platforms_json() -> String {
    let share: Vec<Value> = [
        ("icloud", "iCloud Photos", true),
        ("dropbox", "Dropbox", true),
        ("gphotos", "Google Photos", true),
        ("gdrive", "Google Drive", true),
        ("onedrive", "OneDrive", false),
        ("imgur", "Imgur", false),
        ("flickr", "Flickr", false),
    ]
    .iter()
    .map(|(k, l, ok)| json!({ "key": k, "label": l, "supported": ok }))
    .collect();
    let video: Vec<Value> = webfold::media::platform::video_platforms()
        .into_iter()
        .map(|(k, l)| json!({ "key": k, "label": l }))
        .collect();
    json!({
        "kind": "webfold_media_platforms",
        "share_platforms": share,
        "video_platforms": video,
    })
    .to_string()
}

fn social_platforms_json() -> String {
    let platforms: Vec<Value> = webfold::social::PLATFORMS
        .iter()
        .map(|p| {
            json!({
                "name": p.name,
                "host": p.host,
                "search": p.search,
                "backend": format!("{:?}", p.backend),
                "auth": format!("{:?}", p.auth),
                "origin": format!("{:?}", p.from)
            })
        })
        .collect();
    json!({
        "kind": "webfold_social_platforms",
        "count": platforms.len(),
        "platforms": platforms
    })
    .to_string()
}

fn markdown_source(source: &str, timeout: u64) -> Result<String, String> {
    if source.starts_with("http://") || source.starts_with("https://") {
        let opts = FetchOptions {
            follow_redirects: true,
            max_redirects: 10,
            timeout_ms: timeout.saturating_mul(1000),
            ..Default::default()
        };
        let rt = tokio::runtime::Runtime::new().map_err(|e| format!("tokio runtime: {e}"))?;
        let resp = rt.block_on(async {
            let fetcher = webfold::fetch::native::NativeFetcher::new();
            fetcher.fetch(source, &opts).await
        })?;
        if resp.status >= 400 {
            return Err(format!("HTTP {}", resp.status));
        }
        let html = String::from_utf8_lossy(&resp.body);
        let blocks = webfold::to_blocks(&html, source);
        let (markdown, _, _) = webfold::render(&blocks, None, 1);
        return Ok(markdown);
    }

    let text = std::fs::read_to_string(source).map_err(|e| format!("read source: {e}"))?;
    let blocks = webfold::to_blocks(&text, &format!("file://{source}"));
    let (markdown, _, _) = webfold::render(&blocks, None, 1);
    Ok(markdown)
}

fn markdown_chunks_jsonl(source: &str, markdown: &str, chunk_chars: usize) -> String {
    let mut out = String::new();
    for (i, chunk) in webfold::chunk_markdown(markdown, chunk_chars).iter() {
        let text = chunk.as_str(markdown);
        out.push_str(
            &json!({
                "source": source,
                "chunk": i,
                "start": chunk.start,
                "end": chunk.end,
                "text": text
            })
            .to_string(),
        );
        out.push('\n');
    }
    out
}

fn markdown_chunks_text(source: &str, markdown: &str, chunk_chars: usize) -> String {
    use std::fmt::Write as _;
    let mut out = String::new();
    for (i, chunk) in webfold::chunk_markdown(markdown, chunk_chars).iter() {
        let text = chunk.as_str(markdown);
        let _ = write!(
            out,
            "\n===== {source} :: chunk {i} [{}..{}] =====\n{text}",
            chunk.start, chunk.end
        );
    }
    out
}

fn headless_markdown(url: &str, stealth: bool, proxy: Option<&str>) -> Result<String, String> {
    let mut config = webfold::headless::Browser::config().stealth(stealth);
    if let Some(proxy) = proxy {
        config = config.proxy(proxy);
    }
    let mut browser = config.build();
    let id = browser.new_page();
    let page = browser
        .page_mut(id)
        .ok_or_else(|| "headless page missing".to_string())?;
    page.goto(url).map(str::to_string)
}

fn index_search(args: &Value) -> Result<String, String> {
    let seed = required(args, "seed_url")?;
    let query = required(args, "query")?;
    let max = opt_u64(args, "max_pages").unwrap_or(50) as usize;
    let depth = opt_u64(args, "depth").unwrap_or(2) as usize;
    let top = opt_u64(args, "top").unwrap_or(10) as usize;
    let started = std::time::Instant::now();
    let rt = tokio::runtime::Runtime::new().map_err(|e| format!("tokio runtime: {e}"))?;
    let (fetched, results) = rt.block_on(async {
        let fetcher = webfold::fetch::native::NativeFetcher::new();
        let mut index = webfold::crawl_index::CrawlIndex::new(Arc::new(fetcher));
        let fetched = index.crawl(seed, max, depth).await?;
        let results = index.search(query, top);
        Ok::<_, String>((fetched, results))
    })?;
    let rows: Vec<Value> = results
        .into_iter()
        .enumerate()
        .map(|(rank, r)| {
            json!({
                "kind": "page",
                "rank": rank,
                "title": r.title,
                "url": r.url,
                "snippet": "",
                "source": "webfold_index",
                "community": "",
                "author": "",
                "timestamp": 0,
                "score": r.score,
                "matches": r.matches,
                "stance": 0.0
            })
        })
        .collect();
    Ok(json!({
        "seed": seed,
        "query": query,
        "pages": fetched.len(),
        "elapsed_ms": started.elapsed().as_millis(),
        "results": rows
    })
    .to_string())
}

fn index_crawl(args: &Value) -> Result<String, String> {
    let seed = required(args, "seed_url")?;
    let max = opt_u64(args, "max_pages").unwrap_or(50) as usize;
    let depth = opt_u64(args, "depth").unwrap_or(2) as usize;
    let out_path = opt_str(args, "out").map_or_else(
        || {
            let dir = work_dir("index");
            let dir = dir.as_str();
            let _ = std::fs::create_dir_all(dir);
            format!("{dir}/index-{}.jsonl", now_ms())
        },
        str::to_string,
    );
    let (fetched, records) = crawl_index_records(seed, max, depth)?;
    write_index_records(&out_path, records)?;
    Ok(json!({
        "seed": seed,
        "pages": fetched.len(),
        "artifact": out_path,
        "format": "webfold-index-jsonl-v1"
    })
    .to_string())
}

fn index_map(args: &Value) -> Result<String, String> {
    let seed = required(args, "seed_url")?;
    // Sitemap-first, crawl-fallback-second (see CrawlIndex::map's doc comment): `max_pages` now
    // bounds pages the fallback crawl actually fetches, not the URL count returned — the whole
    // point of the layered strategy is that the returned set is usually far larger than the
    // fetch budget, via sitemap entries plus the crawl's harvested frontier.
    let opts = webfold::crawl_index::MapOptions {
        max_crawl_pages: opt_u64(args, "max_pages").unwrap_or(150) as usize,
        ..Default::default()
    };
    let rt = tokio::runtime::Runtime::new().map_err(|e| format!("tokio runtime: {e}"))?;
    let entries = rt.block_on(async {
        let fetcher = webfold::fetch::native::NativeFetcher::new();
        let mut index = webfold::crawl_index::CrawlIndex::new(Arc::new(fetcher));
        index.map(seed, &opts).await
    });
    let entries_json: Value = serde_json::from_str(&webfold::sitemap::entries_to_json(&entries))
        .map_err(|e| format!("serialize discovered entries: {e}"))?;
    Ok(json!({ "seed": seed, "urls": entries_json }).to_string())
}

fn index_file_search(args: &Value) -> Result<String, String> {
    let path = required(args, "path")?;
    let query = required(args, "query")?;
    let top = opt_u64(args, "top").unwrap_or(10) as usize;
    let text = std::fs::read_to_string(path).map_err(|e| format!("read index: {e}"))?;
    let terms = tokenize(query);
    let mut results = Vec::new();
    for line in text.lines() {
        let Ok(v) = serde_json::from_str::<Value>(line) else {
            continue;
        };
        let markdown = v.get("markdown").and_then(Value::as_str).unwrap_or("");
        let term_freq = record_term_freq(&v);
        let matches = if term_freq.is_empty() {
            let hay = markdown.to_lowercase();
            terms
                .iter()
                .map(|t| hay.matches(t).count() as u64)
                .sum::<u64>()
        } else {
            terms
                .iter()
                .map(|t| u64::from(*term_freq.get(t).unwrap_or(&0)))
                .sum::<u64>()
        };
        if matches == 0 {
            continue;
        }
        let total = tokenize(markdown).len().max(1) as f64;
        results.push(json!({
            "kind": "page",
            "url": v.get("url").and_then(Value::as_str).unwrap_or(""),
            "title": v.get("title").and_then(Value::as_str).unwrap_or(""),
            "source": "webfold_index_file",
            "community": "",
            "author": "",
            "timestamp": 0,
            "score": matches as f64 / total.ln_1p(),
            "matches": matches,
            "stance": 0.0,
            "snippet": snippet(markdown, &terms)
        }));
    }
    results.sort_by(|a, b| {
        let aa = a.get("score").and_then(Value::as_f64).unwrap_or(0.0);
        let bb = b.get("score").and_then(Value::as_f64).unwrap_or(0.0);
        bb.partial_cmp(&aa).unwrap_or(std::cmp::Ordering::Equal)
    });
    results.truncate(top);
    for (rank, row) in results.iter_mut().enumerate() {
        row["rank"] = json!(rank);
    }
    Ok(json!({ "path": path, "query": query, "results": results }).to_string())
}

fn index_update(args: &Value) -> Result<String, String> {
    let path = required(args, "path")?;
    let seed = required(args, "seed_url")?;
    let max = opt_u64(args, "max_pages").unwrap_or(50) as usize;
    let depth = opt_u64(args, "depth").unwrap_or(2) as usize;
    let before = read_index_records(path)?.len();
    let (fetched, records) = crawl_index_records(seed, max, depth)?;
    let after = merge_index_records(path, records)?;
    Ok(json!({
        "path": path,
        "seed": seed,
        "format": "webfold-index-jsonl-v1",
        "fetched": fetched.len(),
        "records_before": before,
        "records_after": after,
        "deduped": true
    })
    .to_string())
}

fn index_stats(args: &Value) -> Result<String, String> {
    let path = required(args, "path")?;
    let records = read_index_records(path)?;
    let mut urls = hashtrinity::Table::<String, bool>::new();
    let mut bytes = 0usize;
    let mut oldest = u128::MAX;
    let mut newest = 0u128;
    for record in &records {
        if let Some(url) = record.get("url").and_then(Value::as_str) {
            urls.mark(url.to_string());
        }
        if let Some(markdown) = record.get("markdown").and_then(Value::as_str) {
            bytes += markdown.len();
        }
        if let Some(ts) = record.get("crawled_at_ms").and_then(Value::as_u64) {
            let ts = u128::from(ts);
            oldest = oldest.min(ts);
            newest = newest.max(ts);
        }
    }
    let unique_urls = urls.iter().count();
    Ok(json!({
        "path": path,
        "records": records.len(),
        "unique_urls": unique_urls,
        "duplicates": records.len().saturating_sub(unique_urls),
        "markdown_bytes": bytes,
        "oldest_crawled_at_ms": if oldest == u128::MAX { 0 } else { oldest },
        "newest_crawled_at_ms": newest,
        "format": "webfold-index-jsonl-v1"
    })
    .to_string())
}

fn index_prune(args: &Value) -> Result<String, String> {
    let path = required(args, "path")?;
    let max_age = opt_u64(args, "max_age_seconds").unwrap_or(0);
    let before = read_index_records(path)?;
    let cutoff = if max_age == 0 {
        0
    } else {
        now_ms().saturating_sub(u128::from(max_age).saturating_mul(1000)) as u64
    };
    let mut by_url = hashtrinity::Table::<String, Value>::new();
    for record in before.iter().cloned() {
        let ts = record
            .get("crawled_at_ms")
            .and_then(Value::as_u64)
            .unwrap_or(0);
        if cutoff > 0 && ts < cutoff {
            continue;
        }
        let Some(url) = record.get("url").and_then(Value::as_str) else {
            continue;
        };
        let key = url.to_string();
        let replace = by_url
            .get(&key)
            .and_then(|old| old.get("crawled_at_ms"))
            .and_then(Value::as_u64)
            .is_none_or(|old_ts| ts >= old_ts);
        if replace {
            by_url.put(key, record);
        }
    }
    let mut records: Vec<Value> = by_url.iter().map(|(_, v)| v.clone()).collect();
    sort_records(&mut records);
    write_index_records(path, records.clone())?;
    Ok(json!({
        "path": path,
        "records_before": before.len(),
        "records_after": records.len(),
        "dropped": before.len().saturating_sub(records.len())
    })
    .to_string())
}

fn crawl_index_records(
    seed: &str,
    max: usize,
    depth: usize,
) -> Result<(Vec<String>, Vec<Value>), String> {
    let rt = tokio::runtime::Runtime::new().map_err(|e| format!("tokio runtime: {e}"))?;
    rt.block_on(async {
        let fetcher = webfold::fetch::native::NativeFetcher::new();
        let mut index = webfold::crawl_index::CrawlIndex::new(Arc::new(fetcher));
        let fetched = index.crawl(seed, max, depth).await?;
        let crawled_at_ms = now_ms() as u64;
        let mut records = Vec::new();
        for (url, page) in index.iter_pages() {
            records.push(index_record(
                seed,
                url,
                page,
                &index.outlinks(url),
                crawled_at_ms,
            ));
        }
        sort_records(&mut records);
        Ok::<_, String>((fetched, records))
    })
}

fn index_record(
    seed: &str,
    url: &str,
    page: &webfold::crawl_index::PageNode,
    outlinks: &[String],
    crawled_at_ms: u64,
) -> Value {
    let mut terms: Vec<Value> = page
        .term_freq
        .iter()
        .map(|(term, count)| json!([term, count]))
        .collect();
    terms.sort_by(|a, b| {
        let aa = a.get(0).and_then(Value::as_str).unwrap_or("");
        let bb = b.get(0).and_then(Value::as_str).unwrap_or("");
        aa.cmp(bb)
    });
    json!({
        "format": "webfold-index-jsonl-v1",
        "kind": "page",
        "source_seed": seed,
        "url": url,
        "title": &page.title,
        "terms": page.total_terms,
        "term_freq": terms,
        "outlinks": outlinks,
        "markdown_hash": content_hash(&page.markdown),
        "markdown_bytes": page.markdown.len(),
        "crawled_at_ms": crawled_at_ms,
        "markdown": &page.markdown
    })
}

fn read_index_records(path: &str) -> Result<Vec<Value>, String> {
    let text = match std::fs::read_to_string(path) {
        Ok(text) => text,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(format!("read index: {e}")),
    };
    let mut records = Vec::new();
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        if let Ok(record) = serde_json::from_str::<Value>(line) {
            records.push(record);
        }
    }
    Ok(records)
}

fn record_term_freq(record: &Value) -> hashtrinity::Table<String, u32> {
    let mut out = hashtrinity::Table::new();
    let Some(rows) = record.get("term_freq").and_then(Value::as_array) else {
        return out;
    };
    for row in rows {
        let Some(term) = row.get(0).and_then(Value::as_str) else {
            continue;
        };
        let Some(count) = row.get(1).and_then(Value::as_u64) else {
            continue;
        };
        out.put(term.to_string(), count.min(u64::from(u32::MAX)) as u32);
    }
    out
}

fn write_index_records(path: &str, mut records: Vec<Value>) -> Result<usize, String> {
    sort_records(&mut records);
    if let Some(parent) = std::path::Path::new(path).parent() {
        std::fs::create_dir_all(parent).map_err(|e| format!("create index dir: {e}"))?;
    }
    let tmp = format!("{path}.tmp-{}", now_ms());
    let mut body = String::new();
    for record in &records {
        body.push_str(&record.to_string());
        body.push('\n');
    }
    std::fs::write(&tmp, body).map_err(|e| format!("write index tmp: {e}"))?;
    std::fs::rename(&tmp, path).map_err(|e| format!("replace index: {e}"))?;
    Ok(records.len())
}

fn merge_index_records(path: &str, records: Vec<Value>) -> Result<usize, String> {
    let mut by_url = hashtrinity::Table::<String, Value>::new();
    for record in read_index_records(path)? {
        if let Some(url) = record.get("url").and_then(Value::as_str) {
            by_url.put(url.to_string(), record);
        }
    }
    for record in records {
        if let Some(url) = record.get("url").and_then(Value::as_str) {
            by_url.put(url.to_string(), record);
        }
    }
    let merged: Vec<Value> = by_url.iter().map(|(_, v)| v.clone()).collect();
    write_index_records(path, merged)
}

fn sort_records(records: &mut [Value]) {
    records.sort_by(|a, b| {
        let aa = a.get("url").and_then(Value::as_str).unwrap_or("");
        let bb = b.get("url").and_then(Value::as_str).unwrap_or("");
        aa.cmp(bb)
    });
}

fn content_hash(text: &str) -> String {
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    text.hash(&mut hasher);
    format!("{:016x}", hasher.finish())
}

struct ToolOutput {
    stdout: String,
    stderr: String,
}

fn run_owned(argv: &[String], timeout_secs: u64) -> Result<ToolOutput, String> {
    let refs: Vec<&str> = argv.iter().map(String::as_str).collect();
    run_webfold(&refs, timeout_secs, false)
}

fn run_owned_with_emit(
    argv: &[String],
    timeout_secs: u64,
    emit: bool,
) -> Result<ToolOutput, String> {
    let refs: Vec<&str> = argv.iter().map(String::as_str).collect();
    run_webfold(&refs, timeout_secs, emit)
}

fn run_webfold(args: &[&str], timeout_secs: u64, emit: bool) -> Result<ToolOutput, String> {
    let mut cmd = Command::new(webfold_bin());
    cmd.args(args);
    base_env(&mut cmd);
    if emit {
        cmd.env("WEBFOLD_EMIT", "1");
    }
    run_command(cmd, timeout_secs)
}

fn run_command(mut cmd: Command, timeout_secs: u64) -> Result<ToolOutput, String> {
    let mut child = cmd
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("spawn: {e}"))?;
    let start = std::time::Instant::now();
    loop {
        if start.elapsed() > Duration::from_secs(timeout_secs.max(1)) {
            let _ = child.kill();
            let out = child
                .wait_with_output()
                .map_err(|e| format!("wait after timeout: {e}"))?;
            return Err(format!(
                "timeout after {timeout_secs}s: {}",
                String::from_utf8_lossy(&out.stderr).trim()
            ));
        }
        match child.try_wait().map_err(|e| format!("wait: {e}"))? {
            Some(status) => {
                let out = child
                    .wait_with_output()
                    .map_err(|e| format!("output: {e}"))?;
                let stdout = String::from_utf8_lossy(&out.stdout).into_owned();
                let stderr = String::from_utf8_lossy(&out.stderr).into_owned();
                if status.success() {
                    return Ok(ToolOutput { stdout, stderr });
                }
                return Err(if stderr.trim().is_empty() {
                    format!("exit {status}")
                } else {
                    stderr.trim().to_string()
                });
            }
            None => std::thread::sleep(Duration::from_millis(50)),
        }
    }
}

fn spawn_service(
    kind: &str,
    endpoint: &str,
    bin: String,
    args: Vec<String>,
    envs: &[(&str, &str)],
) -> Result<String, String> {
    let mut cmd = Command::new(bin);
    cmd.args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    base_env(&mut cmd);
    for (k, v) in envs {
        cmd.env(k, v);
    }
    let child = cmd.spawn().map_err(|e| format!("spawn service: {e}"))?;
    let id = format!("{kind}-{}-{}", child.id(), now_ms());
    services()
        .lock()
        .map_err(|_| "service lock poisoned")?
        .push(ManagedService {
            id: id.clone(),
            kind: kind.to_string(),
            endpoint: endpoint.to_string(),
            child,
        });
    Ok(id)
}

fn service_status() -> Result<String, String> {
    let mut guard = services().lock().map_err(|_| "service lock poisoned")?;
    let mut rows = Vec::new();
    for svc in guard.iter_mut() {
        let status = match svc
            .child
            .try_wait()
            .map_err(|e| format!("service wait: {e}"))?
        {
            Some(exit) => json!({ "state": "exited", "exit": exit.to_string() }),
            None => json!({ "state": "running" }),
        };
        rows.push(json!({
            "id": svc.id,
            "kind": svc.kind,
            "endpoint": svc.endpoint,
            "pid": svc.child.id(),
            "status": status
        }));
    }
    Ok(json!({ "services": rows }).to_string())
}

fn service_stop(args: &Value) -> Result<String, String> {
    let id = required(args, "id")?;
    let mut guard = services().lock().map_err(|_| "service lock poisoned")?;
    let Some(pos) = guard.iter().position(|s| s.id == id) else {
        return Err(format!("unknown service id: {id}"));
    };
    let mut svc = guard.remove(pos);
    let _ = svc.child.kill();
    let status = svc.child.wait().map_err(|e| format!("service wait: {e}"))?;
    Ok(json!({ "id": id, "stopped": true, "exit": status.to_string() }).to_string())
}

fn base_env(cmd: &mut Command) {
    let scratch = work_dir("scratch");
    let _ = std::fs::create_dir_all(&scratch);
    cmd.env(
        "TMPDIR",
        std::env::var("TMPDIR").unwrap_or_else(|_| scratch.clone()),
    )
    .env(
        "TMP",
        std::env::var("TMP").unwrap_or_else(|_| scratch.clone()),
    )
    .env("TEMP", std::env::var("TEMP").unwrap_or(scratch));
}

fn pack_json(kind: &str, out: &ToolOutput) -> String {
    let mut value = json!({
        "kind": kind,
        "stdout": out.stdout,
        "stderr": out.stderr
    });
    let size = value.to_string().len();
    if size <= MAX_INLINE_BYTES {
        return value.to_string();
    }
    let dir = work_dir("artifacts");
    let dir = dir.as_str();
    let _ = std::fs::create_dir_all(dir);
    let ts = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_millis());
    let path = format!("{dir}/{kind}-{ts}.json");
    let full = value.to_string();
    let _ = std::fs::write(&path, full);
    value["stdout"] = json!(preview(&out.stdout));
    value["stderr"] = json!(preview(&out.stderr));
    value["truncated"] = json!(true);
    value["artifact_path"] = json!(path);
    value.to_string()
}

fn pack_value(kind: &str, value: &Value) -> String {
    let full = value.to_string();
    if full.len() <= MAX_INLINE_BYTES {
        return full;
    }
    let dir = work_dir("artifacts");
    let dir = dir.as_str();
    let _ = std::fs::create_dir_all(dir);
    let path = format!("{dir}/{kind}-{}.json", now_ms());
    let _ = std::fs::write(&path, &full);
    json!({
        "kind": kind,
        "truncated": true,
        "artifact_path": path,
        "preview": preview(&full)
    })
    .to_string()
}

fn preview(s: &str) -> String {
    s.chars().take(8000).collect()
}

fn services() -> &'static Mutex<Vec<ManagedService>> {
    SERVICES.get_or_init(|| Mutex::new(Vec::new()))
}

fn now_ms() -> u128 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_millis())
}

fn header_value(headers: &[(String, String)], name: &str) -> Option<String> {
    headers
        .iter()
        .find(|(k, _)| k.eq_ignore_ascii_case(name))
        .map(|(_, v)| v.clone())
}

fn title_from_html_or_markdown(html: &str, markdown: &str) -> String {
    let lower = html.to_lowercase();
    if let Some(start) = lower.find("<title>") {
        if let Some(end) = lower[start..].find("</title>") {
            return html[start + 7..start + end].trim().to_string();
        }
    }
    for line in markdown.lines() {
        if let Some(title) = line.trim().strip_prefix("# ") {
            return title.trim().to_string();
        }
    }
    String::new()
}

fn confidence(markdown: &str, status: u16) -> f64 {
    if status >= 400 {
        return 0.0;
    }
    let visible = markdown.chars().filter(|c| c.is_alphabetic()).count();
    let lower = markdown.to_lowercase();
    let friction = [
        "are you a robot",
        "captcha",
        "just a moment",
        "enable javascript",
    ]
    .iter()
    .any(|needle| lower.contains(needle));
    if friction {
        return 0.2;
    }
    if visible >= 800 {
        0.95
    } else if visible >= 200 {
        0.75
    } else if visible >= 40 {
        0.5
    } else {
        0.1
    }
}

fn tokenize(text: &str) -> Vec<String> {
    text.split(|c: char| !c.is_alphanumeric())
        .filter(|s| s.len() > 2)
        .map(str::to_lowercase)
        .collect()
}

fn query_encode(text: &str) -> String {
    use std::fmt::Write as _;
    let mut out = String::new();
    for b in text.bytes() {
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

fn percent_decode(text: &str) -> String {
    let mut out = Vec::new();
    let bytes = text.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            if let (Some(a), Some(b)) = (hex_val(bytes[i + 1]), hex_val(bytes[i + 2])) {
                out.push(a * 16 + b);
                i += 3;
                continue;
            }
        }
        out.push(if bytes[i] == b'+' { b' ' } else { bytes[i] });
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn hex_val(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

fn ddg_result_url(raw: &str) -> String {
    let href = html_unescape(raw);
    if let Some(start) = href.find("uddg=") {
        let value = &href[start + 5..];
        let end = value.find('&').unwrap_or(value.len());
        return percent_decode(&value[..end]);
    }
    if href.starts_with("//") {
        format!("https:{href}")
    } else {
        href
    }
}

fn is_ddg_ad_url(url: &str) -> bool {
    url.contains("duckduckgo.com/y.js") || url.contains("/y.js?")
}

fn html_text(raw: &str) -> String {
    let mut out = String::new();
    let mut in_tag = false;
    for ch in raw.chars() {
        match ch {
            '<' => in_tag = true,
            '>' => in_tag = false,
            _ if !in_tag => out.push(ch),
            _ => {}
        }
    }
    html_unescape(&out)
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

fn html_unescape(raw: &str) -> String {
    raw.replace("&amp;", "&")
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
}

fn snippet(markdown: &str, terms: &[String]) -> String {
    let lower = markdown.to_lowercase();
    let byte_pos = terms
        .iter()
        .filter_map(|t| lower.find(t))
        .min()
        .unwrap_or(0);
    let char_pos = lower[..byte_pos]
        .chars()
        .count()
        .min(markdown.chars().count());
    markdown
        .chars()
        .skip(char_pos.saturating_sub(160))
        .take(360)
        .collect::<String>()
        .replace('\n', " ")
}

fn cache_path(url: &str) -> String {
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    url.hash(&mut hasher);
    let dir = work_dir("cache");
    let dir = dir.as_str();
    let _ = std::fs::create_dir_all(dir);
    format!("{dir}/{:016x}.json", hasher.finish())
}

fn read_cache(url: &str, ttl_seconds: u64) -> Option<String> {
    if ttl_seconds == 0 {
        return None;
    }
    let path = cache_path(url);
    let meta = std::fs::metadata(&path).ok()?;
    let age = meta.modified().ok()?.elapsed().ok()?.as_secs();
    if age > ttl_seconds {
        return None;
    }
    let body = std::fs::read_to_string(path).ok()?;
    Some(
        json!({
            "policy": { "cache": true, "cache_hit": true },
            "cached": serde_json::from_str::<Value>(&body).unwrap_or_else(|_| json!({ "raw": body }))
        })
        .to_string(),
    )
}

fn write_cache(url: &str, body: &str) {
    let _ = std::fs::write(cache_path(url), body);
}

fn robots_allows(url: &str) -> Result<bool, String> {
    let Some(origin) = origin(url) else {
        return Ok(true);
    };
    let robots = format!("{origin}/robots.txt");
    let rt = tokio::runtime::Runtime::new().map_err(|e| format!("tokio runtime: {e}"))?;
    let text = rt.block_on(async {
        let fetcher = webfold::fetch::native::NativeFetcher::new();
        let opts = FetchOptions {
            follow_redirects: true,
            max_redirects: 5,
            timeout_ms: 10_000,
            ..Default::default()
        };
        fetcher.fetch(&robots, &opts).await
    });
    let Ok(resp) = text else {
        return Ok(true);
    };
    if resp.status >= 400 {
        return Ok(true);
    }
    let path = url_path(url);
    let body = String::from_utf8_lossy(&resp.body).to_lowercase();
    let mut active = false;
    for line in body.lines().map(str::trim) {
        if let Some(v) = line.strip_prefix("user-agent:") {
            let ua = v.trim();
            active = ua == "*" || ua.contains("webfold");
        } else if active {
            if let Some(v) = line.strip_prefix("disallow:") {
                let disallow = v.trim();
                if !disallow.is_empty() && path.starts_with(disallow) {
                    return Ok(false);
                }
            }
        }
    }
    Ok(true)
}

fn rate_limit(url: &str, ms: u64) {
    if ms == 0 {
        return;
    }
    let host = origin(url).unwrap_or_else(|| url.to_string());
    let now = now_ms();
    let guard = RATE_LIMITS.get_or_init(|| Mutex::new(Vec::new())).lock();
    let Ok(mut rows) = guard else {
        return;
    };
    if let Some((_, last)) = rows.iter_mut().find(|(h, _)| h == &host) {
        let elapsed = now.saturating_sub(*last);
        let ms_u128 = u128::from(ms);
        if elapsed < ms_u128 {
            std::thread::sleep(Duration::from_millis((ms_u128 - elapsed) as u64));
        }
        *last = now_ms();
    } else {
        rows.push((host, now));
    }
}

fn origin(url: &str) -> Option<String> {
    let scheme_end = url.find("://").map(|p| p + 3)?;
    let rest = &url[scheme_end..];
    let host_end = rest.find('/').unwrap_or(rest.len());
    Some(format!("{}{}", &url[..scheme_end], &rest[..host_end]))
}

fn url_path(url: &str) -> String {
    let Some(scheme_end) = url.find("://").map(|p| p + 3) else {
        return "/".to_string();
    };
    let rest = &url[scheme_end..];
    rest.find('/')
        .map_or_else(|| "/".to_string(), |i| rest[i..].to_string())
}

fn tool(name: &str, description: &str, properties: Value, required: &[&str]) -> Value {
    let mut schema = serde_json::Map::new();
    schema.insert("type".to_string(), Value::String("object".to_string()));
    schema.insert("properties".to_string(), properties);
    schema.insert("required".to_string(), json!(required));
    let mut obj = serde_json::Map::new();
    obj.insert("name".to_string(), Value::String(name.to_string()));
    obj.insert(
        "description".to_string(),
        Value::String(description.to_string()),
    );
    obj.insert("inputSchema".to_string(), Value::Object(schema));
    Value::Object(obj)
}

fn string_schema() -> Value {
    json!({ "type": "string" })
}

fn int_schema(min: u64, max: u64, default: u64) -> Value {
    json!({ "type": "integer", "minimum": min, "maximum": max, "default": default })
}

fn required<'a>(args: &'a Value, name: &str) -> Result<&'a str, String> {
    opt_str(args, name)
        .filter(|s| !s.trim().is_empty())
        .ok_or_else(|| format!("missing required string argument: {name}"))
}

fn opt_str<'a>(args: &'a Value, name: &str) -> Option<&'a str> {
    args.get(name).and_then(Value::as_str)
}

fn opt_u64(args: &Value, name: &str) -> Option<u64> {
    args.get(name).and_then(Value::as_u64)
}

fn opt_bool(args: &Value, name: &str) -> Option<bool> {
    args.get(name).and_then(Value::as_bool)
}

/// Root for everything this server writes (crawl indexes, truncated-result artifacts, the fetch
/// cache, child-process scratch): `$WEBFOLD_WORK_DIR`, else `$XDG_CACHE_HOME/webfold`, else
/// `$HOME/.cache/webfold`, else the system temp dir.
fn work_dir(sub: &str) -> String {
    let root = std::env::var("WEBFOLD_WORK_DIR")
        .ok()
        .or_else(|| {
            std::env::var("XDG_CACHE_HOME")
                .ok()
                .map(|d| format!("{d}/webfold"))
        })
        .or_else(|| {
            std::env::var("HOME")
                .ok()
                .map(|d| format!("{d}/.cache/webfold"))
        })
        .unwrap_or_else(|| {
            std::env::temp_dir()
                .join("webfold")
                .to_string_lossy()
                .into_owned()
        });
    format!("{root}/{sub}")
}

// ─────────────────────────────────────────────────────────────────────────────
// webfold_capture — write a WARC from MCP, mirroring `webfold capture`.
// ─────────────────────────────────────────────────────────────────────────────

/// Root the capture tool writes into: `$WEBFOLD_ARCHIVE_DIR` if set, else
/// `<work_dir>/archive`. Every capture lands under this root; a caller-supplied
/// path is NEVER honoured.
fn archive_dir() -> std::path::PathBuf {
    match std::env::var("WEBFOLD_ARCHIVE_DIR") {
        Ok(dir) if !dir.trim().is_empty() => std::path::PathBuf::from(dir),
        _ => std::path::PathBuf::from(work_dir("archive")),
    }
}

/// The capture tool's entry point: arguments in, citation JSON out.
fn capture_tool(args: &Value) -> Result<String, String> {
    let url = required(args, "url")?.to_string();
    let timeout = opt_u64(args, "timeout_seconds").unwrap_or(60);
    let tlp = opt_str(args, "tlp").map(str::to_string);
    let retention = opt_u64(args, "retention_days").map(|n| n as u32);
    let collection = opt_str(args, "collection").map(str::to_string);
    let root = archive_dir();
    let out = capture_to_warc(
        &root,
        &url,
        &CaptureOptions {
            collection: collection.as_deref(),
            tlp,
            retention_days: retention,
        },
        fetch_live(timeout),
    )
    .map_err(|e| format!("capture failed: {e}"))?;
    Ok(pack_value("webfold_capture", &out))
}

/// The production fetcher: a real request through the native backend, bounded
/// by `timeout_seconds`. Split from [`capture_to_warc`] so the handler logic is
/// testable with a fixture fetch and zero network.
fn fetch_live(
    timeout: u64,
) -> impl FnOnce(&str, &FetchOptions) -> Result<webfold::fetch::FetchResponse, String> {
    move |url: &str, opts: &FetchOptions| {
        let opts = FetchOptions {
            timeout_ms: opts.timeout_ms.min(timeout.saturating_mul(1000)),
            ..opts.clone()
        };
        run_fetch(async {
            let fetcher = webfold::fetch::native::NativeFetcher::new();
            fetcher.fetch(url, &opts).await.map_err(|e: String| e)
        })
    }
}

/// Reject anything that is not a single, safe path segment, then return
/// `root/<segment>`. This is the whole path-safety story for the tool: the
/// caller supplies at most ONE segment name, never a path, and a segment that
/// is absolute, `.`/`..`, or carries a separator or a NUL is refused outright.
fn archive_segment(root: &std::path::Path, segment: &str) -> Result<std::path::PathBuf, String> {
    if segment.is_empty()
        || segment == "."
        || segment == ".."
        || segment.contains('/')
        || segment.contains('\\')
        || segment.contains('\0')
        || segment.starts_with('-')
    {
        return Err(format!(
            "collection must be a single path segment (no separators, no `..`); got {segment:?}"
        ));
    }
    Ok(root.join(segment))
}

/// Filename for one capture: `<UTC timestamp>-<sanitized host+path hash>.warc.gz`
/// plus the `isPartOf` collection segment. The URL never becomes a path
/// component verbatim — only a hex digest of it — so a hostile URL cannot steer
/// the write.
fn archive_file_path(
    root: &std::path::Path,
    collection: Option<&str>,
    url: &str,
    fetched_at: chrono::DateTime<chrono::Utc>,
) -> Result<std::path::PathBuf, String> {
    let dir = match collection {
        Some(name) => archive_segment(root, name)?,
        None => root.to_path_buf(),
    };
    let digest = webfold::warc::payload_digest(url.as_bytes());
    let slug = digest.trim_start_matches("sha256:");
    let name = format!(
        "{}-{}.warc.gz",
        fetched_at.format("%Y%m%dT%H%M%SZ"),
        &slug[..16.min(slug.len())]
    );
    Ok(dir.join(name))
}

/// Caller-controlled capture settings. `collection` names the archive
/// subdirectory (`isPartOf` in the warcinfo record); the rest are the same
/// layered-policy fields the CLI's `--tlp` / `--retention-days` set.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
struct CaptureOptions<'a> {
    collection: Option<&'a str>,
    tlp: Option<String>,
    retention_days: Option<u32>,
}

/// Fetch one URL through `fetch` and write it as a WARC under `root`.
///
/// Returns the citation identity as JSON — `url`, `final_url`, `status`,
/// `fetched_at`, `warc_file`, `record_id`, `offset`, `length`,
/// `payload_digest`, `content_sha`. These exact field names are what a
/// citation later points at (record id + byte range + digests), so they are
/// part of this tool's contract, not incidental output.
fn capture_to_warc<F>(
    root: &std::path::Path,
    url: &str,
    options: &CaptureOptions<'_>,
    fetch: F,
) -> Result<Value, String>
where
    F: FnOnce(&str, &FetchOptions) -> Result<webfold::fetch::FetchResponse, String>,
{
    use webfold::warc::{WarcMeta, WarcRecord, WarcWriter};
    if !(url.starts_with("http://") || url.starts_with("https://")) {
        return Err(format!("webfold_capture needs an http(s) URL; got {url:?}"));
    }
    let opts = FetchOptions {
        follow_redirects: true,
        max_redirects: 10,
        timeout_ms: 60_000,
        ..Default::default()
    };
    let response = fetch(url, &opts)?;
    let fetched_at = chrono::Utc::now();

    let path = archive_file_path(root, options.collection, url, fetched_at)?;
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)
            .map_err(|e| format!("create archive dir {}: {e}", parent.display()))?;
    }
    let mut meta = WarcMeta::new();
    meta.fetched_at = fetched_at;
    meta.fetch_backend = "NativeFetcher";
    meta.is_part_of = options.collection.map(str::to_string);
    meta.tlp.clone_from(&options.tlp);
    meta.retention_days = options.retention_days;
    let rec = WarcRecord {
        response: &response,
        target_uri: url,
        meta: &meta,
    };
    let mut writer =
        WarcWriter::new_gz(&path).map_err(|e| format!("open {} for write: {e}", path.display()))?;
    let placement = writer
        .write_response(&rec)
        .map_err(|e| format!("write record: {e}"))?;
    let summary = writer
        .finish_with_trailer()
        .map_err(|e| format!("finish WARC: {e}"))?;

    Ok(json!({
        "url": url,
        "final_url": url,
        "status": response.status,
        "fetched_at": fetched_at.to_rfc3339(),
        "warc_file": summary.warc_path.display().to_string(),
        "record_id": placement.record_id,
        "offset": placement.offset,
        "length": placement.length,
        "payload_digest": placement.payload_digest,
        "content_sha": placement.content_sha,
        "cdx_file": summary.cdx_path.display().to_string(),
        "index_file": summary.idx_path.display().to_string(),
        "records_written": summary.records_written,
    }))
}

fn webfold_bin() -> String {
    // Resolved on PATH unless overridden.
    std::env::var("WEBFOLD_BIN").unwrap_or_else(|_| "webfold".into())
}

fn flaresolverr_bin() -> String {
    std::env::var("WEBFOLD_FLARESOLVERR_BIN").unwrap_or_else(|_| "flaresolverr".into())
}

fn respond(id: &Value, result: &Value) {
    if id.is_null() {
        return;
    }
    println!(
        "{}",
        json!({ "jsonrpc": "2.0", "id": id, "result": result })
    );
    let _ = io::stdout().flush();
}

fn error(id: &Value, code: i64, message: &str) {
    if id.is_null() {
        return;
    }
    println!(
        "{}",
        json!({ "jsonrpc": "2.0", "id": id, "error": { "code": code, "message": message } })
    );
    let _ = io::stdout().flush();
}

// ─────────────────────────────────────────────────────────────────────────────
// TESTS — FlareSolverr fallback: challenge detection, request/response/error handling against a
// mocked `/v1` service, and the latency guarantee for ordinary (non-challenge) fetches.
// ─────────────────────────────────────────────────────────────────────────────

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};

    /// Serializes every test that mutates the process-wide `services()` registry (the
    /// FlareSolverr fallback's service-discovery state). Without this, tests running on
    /// different threads could register/clear each other's fake service mid-call and produce
    /// flaky cross-talk — `services()` has no per-test namespacing, by design (it mirrors real
    /// process-wide service management).
    static REGISTRY_LOCK: Mutex<()> = Mutex::new(());

    /// Consume whatever the client has sent so far, bounded by a short read timeout (every
    /// payload in this test module is well under a kilobyte, sent in one write). Closing a
    /// socket with unread bytes still sitting in its receive buffer makes Linux send RST instead
    /// of FIN — the client then sees "connection reset by peer" even though the exchange
    /// actually completed; draining first avoids that.
    fn drain(stream: &mut std::net::TcpStream) {
        let _ = stream.set_read_timeout(Some(Duration::from_millis(200)));
        let mut buf = [0u8; 4096];
        loop {
            match stream.read(&mut buf) {
                Ok(0) | Err(_) => break,
                Ok(_) => {}
            }
        }
    }

    /// A minimal blocking (non-tokio) HTTP/1.1 mock server: accepts exactly one connection,
    /// drains its request, and replies with `status_line`/`content_type`/`body`. Blocking rather
    /// than async so it can run from a plain `#[test]` alongside `flaresolverr_solve`'s own
    /// `run_fetch` (which blocks on a separate static runtime — nesting two tokio runtimes on
    /// one thread panics, so this mock deliberately never enters one). Returns the bare
    /// `http://host:port` origin (no trailing slash).
    fn spawn_mock_http(status_line: &str, content_type: &str, body: String) -> String {
        // Operator-side test configuration: the mock binds loopback, which the
        // untrusted-caller destination guard refuses by default. The loopback class is
        // authorised here, in process, by a Rust call — nothing a request carries, and
        // no CLI flag or environment variable, participates in that decision.
        webfold::fetch::hop_guard::set_destination_policy(
            webfold::fetch::hop_guard::DestinationPolicy { loopback: true },
        );
        let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("bind mock listener");
        let addr = listener.local_addr().expect("mock listener addr");
        let status_line = status_line.to_string();
        let content_type = content_type.to_string();
        std::thread::spawn(move || {
            let Ok((mut stream, _)) = listener.accept() else {
                return;
            };
            drain(&mut stream);
            let resp = format!(
                "HTTP/1.1 {status_line}\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                body.len(),
                body
            );
            let _ = stream.write_all(resp.as_bytes());
            let _ = stream.flush();
        });
        format!("http://{addr}")
    }

    /// Registers `endpoint` as a managed `kind: "flaresolverr"` service, matching what
    /// `webfold_flaresolverr_start` would have produced — this is the "already managed" reuse
    /// path `ensure_flaresolverr` checks first.
    fn register_fake_flaresolverr(endpoint: &str) {
        let child = Command::new("sleep")
            .arg("30")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .expect("spawn placeholder child for fake service entry");
        services().lock().unwrap().push(ManagedService {
            id: format!("test-flaresolverr-{}", child.id()),
            kind: "flaresolverr".to_string(),
            endpoint: endpoint.to_string(),
            child,
        });
    }

    fn clear_flaresolverr_services() {
        let mut guard = services().lock().unwrap();
        let mut i = 0;
        while i < guard.len() {
            if guard[i].kind == "flaresolverr" {
                let mut svc = guard.remove(i);
                let _ = svc.child.kill();
            } else {
                i += 1;
            }
        }
    }

    #[test]
    fn has_challenge_markers_matches_known_interstitials() {
        assert!(has_challenge_markers("<title>Just a moment...</title>"));
        assert!(has_challenge_markers("served by ddos-guard protection"));
        assert!(has_challenge_markers(
            "<title>Attention Required! | Cloudflare</title>"
        ));
        assert!(!has_challenge_markers("<h1>Ordinary Article Title</h1>"));
    }

    #[test]
    fn looks_like_challenge_response_requires_both_status_and_marker() {
        assert!(looks_like_challenge_response(
            403,
            "Attention Required! | Cloudflare"
        ));
        assert!(looks_like_challenge_response(503, "Just a moment..."));
        assert!(
            !looks_like_challenge_response(200, "Just a moment..."),
            "a 200 page isn't a bot-block even if it happens to contain the phrase"
        );
        assert!(
            !looks_like_challenge_response(403, "Forbidden: no access for you"),
            "a bare 403 without a recognized marker isn't a recognized challenge"
        );
    }

    #[test]
    fn flaresolverr_solve_accepts_a_genuine_solution() {
        let _guard = REGISTRY_LOCK
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        clear_flaresolverr_services();

        let solved_html = "<html><body><h1>Real content once the challenge was actually \
             solved, with enough alphabetic text to clear the confidence floor for this \
             fixture used only by this test.</h1></body></html>";
        let body = json!({
            "status": "ok",
            "message": "Challenge solved!",
            "solution": {
                "url": "http://example.test/",
                "status": 200,
                "headers": {},
                "response": solved_html,
                "cookies": [],
                "userAgent": "test-agent"
            },
            "startTimestamp": 0,
            "endTimestamp": 0,
            "version": "test"
        })
        .to_string();
        let origin = spawn_mock_http("200 OK", "application/json", body);
        register_fake_flaresolverr(&format!("{origin}/v1"));

        let result = flaresolverr_solve("http://example.test/", 5_000);
        clear_flaresolverr_services();

        let outcome = result
            .expect("solve should not error")
            .expect("a genuine 200 solution must be accepted");
        assert_eq!(outcome.status, 200);
        assert!(outcome.html.contains("Real content"));
        assert_eq!(outcome.final_url, "http://example.test/");
    }

    #[test]
    fn flaresolverr_solve_rejects_when_solution_is_still_a_challenge_403() {
        let _guard = REGISTRY_LOCK
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        clear_flaresolverr_services();

        // A service that gave up still answers "ok" at the wire-protocol level — the honesty
        // gate lives in inspecting `solution.status`/body, not the outer envelope.
        let body = json!({
            "status": "ok",
            "message": "Challenge solved!",
            "solution": {
                "url": "http://example.test/",
                "status": 403,
                "headers": {},
                "response": "<html><title>Attention Required! | Cloudflare</title></html>",
                "cookies": [],
                "userAgent": "test-agent"
            },
            "startTimestamp": 0,
            "endTimestamp": 0,
            "version": "test"
        })
        .to_string();
        let origin = spawn_mock_http("200 OK", "application/json", body);
        register_fake_flaresolverr(&format!("{origin}/v1"));

        let result = flaresolverr_solve("http://example.test/", 5_000);
        clear_flaresolverr_services();

        assert!(
            matches!(result, Ok(None)),
            "a 403 solution must be reported as unsolved, not fabricated as success: {result:?}"
        );
    }

    #[test]
    fn flaresolverr_solve_rejects_a_200_that_still_carries_challenge_markers() {
        let _guard = REGISTRY_LOCK
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        clear_flaresolverr_services();

        // Some Turnstile pages come back with a 200 status; the marker check is what catches
        // those when the status alone would look like success.
        let body = json!({
            "status": "ok",
            "message": "Challenge solved!",
            "solution": {
                "url": "http://example.test/",
                "status": 200,
                "headers": {},
                "response": "<html><title>Just a moment...</title></html>",
                "cookies": [],
                "userAgent": "test-agent"
            },
            "startTimestamp": 0,
            "endTimestamp": 0,
            "version": "test"
        })
        .to_string();
        let origin = spawn_mock_http("200 OK", "application/json", body);
        register_fake_flaresolverr(&format!("{origin}/v1"));

        let result = flaresolverr_solve("http://example.test/", 5_000);
        clear_flaresolverr_services();

        assert!(matches!(result, Ok(None)), "got {result:?}");
    }

    #[test]
    fn flaresolverr_solve_errors_when_registered_service_is_unreachable() {
        let _guard = REGISTRY_LOCK
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        clear_flaresolverr_services();

        // A registered endpoint short-circuits `ensure_flaresolverr`'s spawn/health-check path
        // (see its own doc comment), so this deliberately-unreachable loopback port surfaces a
        // transport error immediately instead of waiting out an 8s spawn timeout.
        register_fake_flaresolverr("http://127.0.0.1:1/v1");

        let result = flaresolverr_solve("http://example.test/", 2_000);
        clear_flaresolverr_services();

        assert!(
            result.is_err(),
            "an unreachable service must surface as an error, not a silent non-solve: {result:?}"
        );
    }

    #[test]
    fn ordinary_200_fetch_never_touches_flaresolverr_and_stays_fast() {
        let _guard = REGISTRY_LOCK
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        clear_flaresolverr_services();

        let html = format!(
            "<html><head><title>Ordinary Page</title></head><body><p>{}</p></body></html>",
            "This is an ordinary, unblocked page with plenty of real paragraph text so the \
             native fetch clears the confidence floor on the very first attempt. "
                .repeat(6)
        );
        let origin = spawn_mock_http("200 OK", "text/html", html);

        let url = format!("{origin}/");
        let args = json!({ "url": url, "timeout_seconds": 5, "retries": 0 });

        let started = std::time::Instant::now();
        let result = fetch_json_tool(&args).expect("ordinary fetch should succeed");
        let elapsed = started.elapsed();
        clear_flaresolverr_services();

        let parsed: Value = serde_json::from_str(&result).expect("valid JSON result");
        assert!(
            parsed
                .get("policy")
                .and_then(|p| p.get("flaresolverr"))
                .is_none(),
            "an ordinary 200 fetch must never reach the flaresolverr tier: {parsed}"
        );
        assert!(
            elapsed < Duration::from_secs(3),
            "ordinary fetch took {elapsed:?} — looks like it paid flaresolverr-tier latency \
             (spawn/health-check is bounded at 8s, well above this)"
        );
    }

    #[test]
    fn challenge_response_triggers_flaresolverr_and_returns_solved_content() {
        let _guard = REGISTRY_LOCK
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        clear_flaresolverr_services();

        // Origin: answers with a Cloudflare-shaped 403 interstitial.
        let block_html = "<html><head><title>Attention Required! | Cloudflare</title></head>\
             <body>blocked</body></html>";
        let origin = spawn_mock_http("403 Forbidden", "text/html", block_html.to_string());

        let solved_html = format!(
            "<html><body><p>{}</p></body></html>",
            "This is the real article content once flaresolverr actually solved the challenge \
             on behalf of the caller and returned the underlying page text in full. "
                .repeat(6)
        );
        let flare_body = json!({
            "status": "ok",
            "message": "Challenge solved!",
            "solution": {
                "url": format!("{origin}/"),
                "status": 200,
                "headers": {},
                "response": solved_html,
                "cookies": [],
                "userAgent": "test-agent"
            },
            "startTimestamp": 0,
            "endTimestamp": 0,
            "version": "test"
        })
        .to_string();
        let flare_origin = spawn_mock_http("200 OK", "application/json", flare_body);
        register_fake_flaresolverr(&format!("{flare_origin}/v1"));

        let url = format!("{origin}/");
        let args = json!({
            "url": url,
            "timeout_seconds": 5,
            "retries": 0,
            "fallback_headless": false
        });
        let result = fetch_json_tool(&args).expect("fetch_json_tool should not hard-error");
        clear_flaresolverr_services();

        let parsed: Value = serde_json::from_str(&result).expect("valid JSON result");
        assert_eq!(
            parsed["policy"]["flaresolverr"],
            json!("solved"),
            "{parsed}"
        );
        assert_eq!(parsed["status"], json!(200));
        assert!(parsed["markdown"]
            .as_str()
            .unwrap_or_default()
            .contains("real article content"));
    }

    #[test]
    fn challenge_not_solved_does_not_claim_success() {
        let _guard = REGISTRY_LOCK
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        clear_flaresolverr_services();

        let block_html = "<html><head><title>Attention Required! | Cloudflare</title></head>\
             <body>blocked</body></html>";
        let origin = spawn_mock_http("403 Forbidden", "text/html", block_html.to_string());

        // FlareSolverr itself still reports the challenge unsolved (403 solution).
        let flare_body = json!({
            "status": "ok",
            "message": "Challenge solved!",
            "solution": {
                "url": format!("{origin}/"),
                "status": 403,
                "headers": {},
                "response": block_html,
                "cookies": [],
                "userAgent": "test-agent"
            },
            "startTimestamp": 0,
            "endTimestamp": 0,
            "version": "test"
        })
        .to_string();
        let flare_origin = spawn_mock_http("200 OK", "application/json", flare_body);
        register_fake_flaresolverr(&format!("{flare_origin}/v1"));

        let url = format!("{origin}/");
        let args = json!({
            "url": url,
            "timeout_seconds": 5,
            "retries": 0,
            "fallback_headless": false
        });
        let result = fetch_json_tool(&args).expect("fetch_json_tool should not hard-error");
        clear_flaresolverr_services();

        let parsed: Value = serde_json::from_str(&result).expect("valid JSON result");
        assert_eq!(
            parsed["policy"]["flaresolverr"],
            json!("challenge_not_solved"),
            "{parsed}"
        );
        assert_ne!(
            parsed["status"],
            json!(200),
            "must not report success when flaresolverr's own solution is still a 403: {parsed}"
        );
    }

    // ── webfold_capture: handler logic with a fixture fetch, zero network ──

    /// A capture fixture fetch: returns a canned `FetchResponse` and records
    /// the URL it was asked for, so a test can assert the handler passed the
    /// caller's URL through untouched.
    fn fixture_fetch(
        status: u16,
        content_type: &'static str,
        body: &'static str,
    ) -> impl FnOnce(&str, &FetchOptions) -> Result<webfold::fetch::FetchResponse, String> {
        move |url: &str, _opts: &FetchOptions| {
            let mut headers = vec![("content-type".to_string(), content_type.to_string())];
            if !url.starts_with("http") {
                headers.push(("x-webfold-bad-url".to_string(), "1".to_string()));
            }
            Ok(webfold::fetch::FetchResponse {
                status,
                headers,
                body: body.as_bytes().to_vec(),
            })
        }
    }

    fn capture_root(tag: &str) -> std::path::PathBuf {
        let dir =
            std::env::temp_dir().join(format!("webfold-mcp-capture-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    /// The whole handler contract, offline: a capture writes a real WARC under
    /// the configured archive root and returns the citation identity, and the
    /// returned `record_id` / `offset` / `length` really do address the record
    /// on disk (seek + decode one gzip member, compare the payload digest).
    #[test]
    fn capture_writes_a_warc_and_returns_a_resolvable_citation() {
        let root = capture_root("citation");
        let url = "https://example.com/article?utm=1";
        let out = capture_to_warc(
            &root,
            url,
            &CaptureOptions::default(),
            fixture_fetch(
                200,
                "text/html; charset=utf-8",
                "<html><body>captured</body></html>",
            ),
        )
        .expect("capture");

        for field in [
            "url",
            "final_url",
            "status",
            "fetched_at",
            "warc_file",
            "record_id",
            "offset",
            "length",
            "payload_digest",
            "content_sha",
        ] {
            assert!(
                out.get(field).is_some(),
                "citation JSON must carry `{field}`: {out}"
            );
        }
        assert_eq!(out["url"], json!(url));
        assert_eq!(out["final_url"], json!(url));
        assert_eq!(out["status"], json!(200));

        let warc_file = out["warc_file"].as_str().expect("warc_file");
        // The path is inside the configured archive root — never elsewhere.
        let warc_path = std::path::Path::new(warc_file);
        assert!(
            warc_path.starts_with(&root),
            "capture must land under the archive root {root:?}, got {warc_file:?}"
        );
        assert!(warc_path.extension().map(|e| e == "gz").unwrap_or(false));
        assert!(warc_path.exists(), "{warc_file} must exist");

        // The returned identity really addresses the record: seek to the
        // recorded offset, decode exactly one gzip member, verify digests.
        let offset = out["offset"].as_u64().expect("offset");
        let length = out["length"].as_u64().expect("length");
        assert!(offset > 0, "the warcinfo record precedes the response");
        let record = webfold::warc::read_record_at(warc_path, offset, length).expect("seek+decode");
        assert_eq!(record.warc_type, "response");
        assert_eq!(record.target_uri, url);
        assert_eq!(
            webfold::warc::random::record_id_of(&record),
            Some(out["record_id"].as_str().expect("record_id")),
            "the returned record id must be the id of the record at that offset"
        );
        assert_eq!(record.body, b"<html><body>captured</body></html>");
        assert_eq!(
            webfold::warc::verify_payload_digest(&record.headers, &record.body)
                .expect("payload digest verifies"),
            (),
            "the record on disk verifies its own digest"
        );
        assert_eq!(
            out["payload_digest"].as_str(),
            Some(webfold::warc::payload_digest(&record.body).as_str()),
            "the returned payload_digest must be the record's"
        );
        let content_sha = out["content_sha"].as_str().expect("content_sha");
        assert_eq!(
            record
                .headers
                .iter()
                .find(|(k, _)| k == "Webfold-Body-SHA256-B64")
                .map(|(_, v)| v.as_str()),
            Some(content_sha),
            "content_sha is the legacy Webfold-Body-SHA256-B64 value"
        );
        // And the CDX sidecar agrees with what was returned.
        let cdx = webfold::warc::index::read_cdx(std::path::Path::new(
            out["cdx_file"].as_str().expect("cdx_file"),
        ))
        .expect("cdx");
        assert_eq!(cdx.len(), 1);
        assert_eq!(cdx[0].offset, offset);
        assert_eq!(cdx[0].length, length);
        assert_eq!(cdx[0].url, url);
    }

    /// TLP / retention / collection reach the WARC as the CLI's flags do.
    #[test]
    fn capture_records_policy_metadata_and_the_is_part_of_collection() {
        let root = capture_root("policy");
        let out = capture_to_warc(
            &root,
            "https://example.com/private",
            &CaptureOptions {
                collection: Some("case-42"),
                tlp: Some("AMBER".to_string()),
                retention_days: Some(30),
            },
            fixture_fetch(200, "text/html", "secret"),
        )
        .expect("capture");
        let warc_path = std::path::PathBuf::from(out["warc_file"].as_str().unwrap());
        assert_eq!(warc_path.parent().unwrap(), root.join("case-42"));

        let bytes = std::fs::read(&warc_path).unwrap();
        let mut decoded = Vec::new();
        {
            use std::io::Read as _;
            flate2::read::MultiGzDecoder::new(&bytes[..])
                .read_to_end(&mut decoded)
                .unwrap();
        }
        let records = webfold::warc::read_all(&decoded[..]).expect("read_all");
        let types: Vec<&str> = records.iter().map(|r| r.warc_type.as_str()).collect();
        assert_eq!(types, vec!["warcinfo", "request", "response", "metadata"]);
        let header = |r: &webfold::warc::ReadRecord, name: &str| {
            r.headers
                .iter()
                .find(|(k, _)| k.eq_ignore_ascii_case(name))
                .map(|(_, v)| v.clone())
        };
        assert_eq!(header(&records[0], "isPartOf").as_deref(), Some("case-42"));
        assert_eq!(header(&records[2], "Webfold-TLP").as_deref(), Some("AMBER"));
        assert_eq!(
            header(&records[2], "Webfold-Retention-Days").as_deref(),
            Some("30")
        );
        let metadata = String::from_utf8(records[3].body.clone()).unwrap();
        assert!(metadata.contains("status: 200"), "{metadata}");
    }

    /// Path safety: a caller-supplied `collection` is ONE segment or nothing.
    /// Traversal, separators, absolute paths and NULs are refused before any
    /// filesystem call — a mutant that drops the guard turns this RED.
    #[test]
    fn capture_refuses_path_traversal_in_the_collection_name() {
        let root = capture_root("traversal");
        for hostile in [
            "../escape",
            "..",
            ".",
            "a/b",
            "a\\b",
            "/etc",
            "with\0nul",
            "",
        ] {
            let attempt = capture_to_warc(
                &root,
                "https://example.com/x",
                &CaptureOptions {
                    collection: Some(hostile),
                    ..Default::default()
                },
                fixture_fetch(200, "text/html", "x"),
            );
            assert!(
                attempt.is_err(),
                "collection {hostile:?} must be refused, got {:?}",
                attempt.map(|v| v["warc_file"].to_string())
            );
        }
        // A hostile URL cannot steer the filename either: the name is a digest
        // of the URL, not the URL.
        let out = capture_to_warc(
            &root,
            "https://example.com/../../etc/passwd",
            &CaptureOptions::default(),
            fixture_fetch(200, "text/html", "x"),
        )
        .expect("capture");
        let name = std::path::Path::new(out["warc_file"].as_str().unwrap())
            .file_name()
            .unwrap()
            .to_string_lossy()
            .into_owned();
        assert!(
            !name.contains("..") && !name.contains("passwd"),
            "filename must be digest-derived, got {name}"
        );
        assert!(std::path::Path::new(out["warc_file"].as_str().unwrap()).starts_with(&root));
    }

    /// Non-http URLs are refused before any fetch or write.
    #[test]
    fn capture_refuses_non_http_urls_without_calling_the_fetch() {
        let root = capture_root("scheme");
        let result = capture_to_warc(
            &root,
            "file:///etc/passwd",
            &CaptureOptions::default(),
            |_url: &str, _opts: &FetchOptions| {
                panic!("the fetcher must not run for a non-http URL");
            },
        );
        assert!(result.is_err());
        assert!(std::fs::read_dir(&root).unwrap().next().is_none());
    }

    /// A fetch failure surfaces as a tool error and writes nothing.
    #[test]
    fn capture_reports_fetch_failures_without_writing_a_warc() {
        let root = capture_root("fetchfail");
        let err = capture_to_warc(
            &root,
            "https://example.com/gone",
            &CaptureOptions::default(),
            |_url: &str, _opts: &FetchOptions| Err("connection refused".to_string()),
        )
        .expect_err("fetch failure must surface");
        assert!(err.contains("connection refused"), "{err}");
        assert!(
            std::fs::read_dir(&root).unwrap().next().is_none(),
            "a failed fetch must not leave a WARC behind"
        );
    }

    /// The tool is discoverable: it is listed with its schema and dispatched.
    #[test]
    fn webfold_capture_is_advertised_and_dispatched() {
        let listed = tools();
        let names: Vec<&str> = listed
            .as_array()
            .expect("tools is an array")
            .iter()
            .filter_map(|t| t.get("name").and_then(Value::as_str))
            .collect();
        assert!(
            names.contains(&"webfold_capture"),
            "tools/list must expose it"
        );
        let entry = listed
            .as_array()
            .unwrap()
            .iter()
            .find(|t| t.get("name").and_then(Value::as_str) == Some("webfold_capture"))
            .unwrap();
        assert_eq!(entry["inputSchema"]["required"], json!(["url"]));

        // Dispatch reaches the handler: a non-http URL fails inside the handler,
        // not with "unknown tool".
        let err = call_tool("webfold_capture", &json!({ "url": "file:///etc/passwd" }))
            .expect_err("file:// must be refused");
        assert!(err.contains("http"), "{err}");
    }
}
