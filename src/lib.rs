//! webfold — HTML/document conversion and web acquisition.
//!
//! Core extraction (`to_blocks`/`render`) operates on strings without a browser
//! process. The crate has Rust dependencies and allocates output and parser state.
//!
//! Native fetch is feature-gated behind `native` (default on). `Webfold` accepts
//! a `FetchBackend`; non-native target support must be validated separately.
//! Native task APIs require `native`; string extraction remains available without it.

// The proof kernels in proof/extract_algebra_parts include reference functions the runtime does not call (they are what
// the Lean proofs are about); those, and the other items nothing uses yet, carry `#[expect(dead_code, reason = ...)]`
// (docs/DISCONNECTED-CODE.md), so a new unconnected item fails the build and a stale marker does too. `unused_imports`,
// `unused_variables`, `unused_assignments` and `unreachable_patterns` are enforced; `clippy::all` is still allowed.
#![allow(clippy::all)]

pub mod a11y;
#[cfg(feature = "native")]
pub mod arxiv; // arXiv search, retrieval and warming (native): see src/arxiv/mod.rs
               // Expands compressed PDF object streams for the pinned parser; the binary includes the same file.
#[cfg(feature = "native")]
#[path = "cli/pdf_objstm.rs"]
pub(crate) mod pdf_objstm;
pub mod acquisition {
    #[cfg(feature = "native")]
    #[path = "browser.rs"]
    pub mod browser;
    #[path = "coordinator.rs"]
    pub mod coordinator;
    #[path = "core.rs"]
    pub mod core;
    #[path = "evaluation.rs"]
    pub mod evaluation;
    #[path = "frames.rs"]
    pub mod frames;
    #[path = "plan.rs"]
    pub mod plan;
    #[path = "readiness.rs"]
    pub mod readiness;
}
#[cfg(feature = "native")]
pub mod cdp;
pub mod citation; // content-addressed Statement over the existing WARC/ArchiveRef coordinates
pub mod claim_ledger; // Atlas-shaped claim audit (W-1 wave 2): grounded | computed | exhausted
#[cfg(feature = "cookie-import")]
pub mod cookie_import; // Chrome/Firefox cookie-store import (iotadb's read-only SQLite reader, AES decryptors)
pub mod corpus; // sources in, answers with citations out; a citation resolves to an archived snapshot
pub mod crawl_index;
pub use webfold_core::csp; // Content-Security-Policy: what a page's inline scripts are held to
pub mod postings; // Inverted index (postings) — the public API over CrawlIndex's per-corpus term → (doc, term-freq) map
pub mod rrf; // Reciprocal Rank Fusion — the engine math for the exa-d trichotomy hybrid retrieval (PR #12 in the super-stack sequence)
             // BotIdentity mode — Web Bot Auth (RFC 9421 HTTP Message Signatures) + BotIdentityConfig.
             // Per the W-7 white-space move in web-agents-marketing/docs/PLATFORM-SURFACE-BROWSER-AGENT.md:
             // the implementation ships on the original `feat/bot-identity-mode` branch (commit fd7b85d);
             // this PR ports the new modules into main without yet wiring the headless.rs CDP path
             // or engine.rs. Threading is a follow-up PR per the W-7 spec.
#[cfg(feature = "native")]
pub mod charset; // byte -> text decoding with repair of mislabelled, mixed and double-encoded text
pub mod crawl_plan; // crawl planning: URL identity, shape budgets, robots.txt, sitemaps, non-HTML link discovery
pub mod css;
pub mod dns;
#[cfg(feature = "native")]
pub mod document;
pub mod dom;
#[cfg(feature = "native")]
pub mod embed; // text embeddings from an operator-configured OpenAI-compatible endpoint (TEI, vLLM, LiteLLM)
#[cfg(feature = "native")]
pub mod engine;
pub mod fetch;
pub use webfold_core::fold;
pub mod folder; // ranked passage search over a local folder (walk + BM25), the local counterpart of crawl_index
#[cfg(feature = "native")]
pub mod folder_cli; // the `webfold folder-search` command: one-shot, regex, semantic and `serve`
pub mod folder_ix; // the saved, memory-mapped, positional index behind folder search, and its `serve` loop
#[cfg(feature = "native")]
pub mod headless;
pub use webfold_core::identity;
#[cfg(feature = "native")]
pub mod iotadb; // iotaDB durable row and posting clients (webfold-ai/iotadb)
pub use webfold_core::webbotauth;
// HTTP cache (ported from moli-http-cache); `http_cache::CachingFetcher` wraps a FetchBackend.
#[cfg(feature = "native")]
pub mod bm25_parity; // the BM25 parity dump over a fixed corpus: every BM25 call site, ranked, side by side
#[cfg(feature = "native")]
pub mod bulk; // sitemap or URL list -> one Markdown file per page, with manifest, failure ledger and resume
#[cfg(feature = "native")]
pub mod doctree; // PageIndex-shaped document tree + vectorless BM25 beam walk (ported from memoryfold)
#[cfg(feature = "native")]
pub mod http_cache;
pub mod layout;
pub mod lexical; // the ONE lexical tokeniser: how text becomes terms (the BM25 formula itself is iotaDB's)
pub use webfold_core::lift;
#[cfg(feature = "native")]
pub mod llm;
#[cfg(feature = "native")]
pub mod metrics; // Prometheus counters/gauges/histograms — used by src/bin/flaresolverr.rs
#[cfg(feature = "native")]
pub mod news_crawl; // news crawling: feed/sitemap discovery -> frontier -> fetch -> WARC (the webfold-native news-crawl DAG)
pub mod node_signature;
#[cfg(feature = "native")]
pub mod osint; // account-existence checks over a maigret-format site database
pub mod pdf_guard; // refuse PDFs whose Flate streams inflate beyond a budget, before a parser inflates them
pub mod pdf_out; // vector PDF output (embedded fonts, paths, per-op raster) for CDP Page.printToPDF
pub mod pii;
#[cfg(feature = "osint")]
pub mod policy; // collection doctrine: what a probe may ask, of whom, and why (docs/ee/EE-SCOPE.md)
#[cfg(feature = "native")]
pub mod profile; // persistent browser profile: locked, atomic, optionally sealed cookie store
pub mod promotion; // promotion registry + admission adapter (docs/VERIFIED-RECOVERY-ENGINE.md §4)
#[cfg(feature = "native")]
pub mod proxy;
pub mod record;
#[cfg(feature = "native")]
#[path = "acquisition/redoc.rs"]
pub mod redoc;
pub mod registry; // registry::resolve — deterministic single-variable-delta fanout over the seven kernel-anchored dimensions (R-2)
pub mod registry_bench; // kernel-aligned egress measurement (R-7)
pub mod render;
pub mod residential_proxy; // residential-rotation URL builder (Bright Data / Oxylabs / Smartproxy), used by `Browser` for Country/Zip targets. Wire-format only; sticky sessions and pool rotation are a follow-up crate.
#[cfg(feature = "residential-proxy")]
pub mod residential_session; // W-2 v2 real rotation: SessionManager with sticky sessions + auto-rotation on errors. The session is the state machine behind the URL the stub builds.
#[cfg(feature = "native")]
pub mod router; // minimal HTTP/1.1 Router/serve — used by src/bin/flaresolverr.rs
#[cfg(feature = "sandbox")]
pub mod sandbox; // Landlock-backed sandbox primitive — closes CTI-LANE.md §7 sandbox gap
#[cfg(feature = "scan")]
pub mod scan;
#[cfg(feature = "native")]
pub mod search; // engines, consensus, passage ranking and cited answers, retrieval metrics
#[cfg(feature = "secrets")]
pub mod secrets; // TOTP codes from kleis-sealed secrets
#[cfg(feature = "native")]
pub mod serp;
#[cfg(feature = "sink")]
pub mod sink; // webfold sink jsonl|parquet|iceberg — extract4llm/auspublic-core + iceberg-sink migration
pub mod site_evidence; // per-(target, config) evidence ledger on the (iotadb_core-shaped) Log<T> face (R-1)
pub mod social;
pub use webfold_core::stealth;
pub use webfold_core::substrate;
#[cfg(feature = "native")]
pub mod summarize;
pub mod syscall;
/// AI-tell detector — the 35 "signs of AI writing" (Wikipedia's list, the source of
/// `blader/humanizer`) as a deterministic one-pass scanner. The third text-quality
/// face beside [`crate::pii`] and `density`: pii redacts, density compresses,
/// tells measures.
pub mod tells;
#[cfg(feature = "secrets")]
pub mod totp; // RFC 6238 TOTP (SHA-1/256/512), moved from apeiron
#[cfg(feature = "native")]
#[cfg(feature = "view")]
pub mod view; // embedded browser-like render/interaction engine (docs/view/SPEC.md)
pub mod warc; // WARC writer + CDX index (closes CTI-LANE.md §7 gap; needs uuid + chrono)
pub use webfold_core::wasm;
#[cfg(feature = "native")]
pub mod webmcp;
#[cfg(feature = "native")]
pub mod workflow;
pub mod workflow_intent; // typed IntentKind → in-webfold Workflow + EffectEvidence → site_evidence (R-3)
#[cfg(feature = "native")] // serde and serde_json are optional, enabled by `native`
pub mod youtube; // YouTube transcripts: Innertube player -> caption track -> timed text

#[cfg(feature = "native")]
pub mod batch; // parallel multi-URL scrape
pub mod brand; // brand asset extraction
pub mod diff; // Record snapshot comparison
#[cfg(feature = "native")]
pub mod extract; // LLM → structured JSON + summarize
pub mod jobs; // one fetch, many pluggable checks (seo/tells/pii/brand), one-shot or recurring
pub mod lighthouse; // Lighthouse-compatible audits on webfold's own engine: artifacts, Lantern, scoring, result JSON
#[cfg(feature = "native")]
pub mod mcp; // MCP server + tools
pub mod net_policy; // network authority: destination class, resolution binding, credential scope
#[cfg(feature = "native")]
pub mod scanner; // GitHub product-basis scanner: fingerprint packs -> evidence -> scores
pub mod scrape_options; // GTM scrape options: formats, selectors, plain_text
pub mod security_headers; // security-header presence checks (HSTS/CSP/X-Frame-Options/etc)
pub mod seo; // SEO analysis
pub mod seo_audit; // site-level SEO audit: crawl-wide checks, scoring, JS-render comparison
pub mod seo_gsc; // Search Console Pages export joined to an audit report
pub mod seo_logs; // server access-log analysis: crawler classes, bot verification, audit join
pub mod seo_probe; // fact collectors for the site audit: engine render, layout, vitals, network, sitemaps, link scan
pub mod seo_report; // reporting for the site audit: pages table, exports, history, diff, rule catalogue, policy, extractor
pub mod seo_rules; // rule families judged by seo_audit (one file per family)
pub mod seo_score; // SEO audit scoring: canonical categories, weights, category and site scores
pub mod seo_urls; // URL list checker: status, redirects, timing, headers, title, robots, canonical
pub mod sitemap; // sitemap.xml discovery + URL enumeration
pub mod ssl_chain; // TLS certificate chain inspection (real verify via rustls, DER metadata reader)
#[cfg(feature = "native")]
pub mod streaming_crawl;
#[cfg(feature = "native")]
pub mod verify; // batch URL liveness probe (status, type, length, latency, redirects)

#[cfg(feature = "native")]
pub mod au_l0; // AU-L0 open-data core connectors (CKAN/ABR/ASIC) — see au_l0/mod.rs
pub mod au_l2; // AU-L2 universities + research harvest (seed + OAI-PMH + rights) — see au_l2/mod.rs
#[cfg(feature = "native")]
pub mod catalogue; // typed saved items (product, listing, job, event ...) from JSON-LD, microdata and meta tags
#[cfg(feature = "native")]
pub mod dataset; // schema.org/Dataset harvesting, the harvested-record archive, dataset_search (docs/DATASETS.md)
pub mod tech_stack; // CMS/framework/analytics/CDN fingerprinting from HTML + headers
pub mod watch; // change/price watching over Record snapshots
pub mod whois; // WHOIS lookup via IANA referral (registrar/dates/nameservers, best-effort)

pub use crate::scrape_options::{OutputFormat, ScrapeOptions};
pub use crate::stealth::{
    classify_response, detect_challenge, is_challenge_page, BlockClassification, ChallengeType,
};
pub use fetch::{FetchBackend, FetchOptions, FetchResponse};
pub use record::{Record, Source, WebSource};
#[cfg(feature = "native")]
pub use social::extract_reel;

// ─────────────────────────────────────────────────────────────────────────────
// §0. WEBFOLD — platform-agnostic entry point
// ─────────────────────────────────────────────────────────────────────────────

pub struct Webfold<B: FetchBackend> {
    backend: B,
}

const MAX_NATIVE_TRACE_SOURCE_BYTES: usize = 10 * 1024 * 1024;

/// One exact backend response retained in a native tiered-acquisition trace.
#[derive(Clone, Debug)]
#[cfg_attr(feature = "native", derive(serde::Serialize))]
pub struct NativeTraceResponse {
    pub request_url: String,
    pub effective_url: Option<String>,
    pub status: u16,
    pub headers: Vec<(String, String)>,
    pub body_encoding: String,
    pub body_bytes: usize,
    pub body_hex: String,
}

/// Operation identity returned by the OpenAPI operation the renderer selected.
#[derive(Clone, Debug)]
#[cfg_attr(feature = "native", derive(serde::Serialize))]
pub struct NativeTraceOperation {
    pub tag: String,
    pub operation_id: String,
    pub method: String,
    pub path: String,
}

#[derive(Clone, Debug)]
#[cfg_attr(feature = "native", derive(serde::Serialize))]
pub struct NativeTraceOutcome {
    pub strategy: String,
    pub markdown: String,
}

#[derive(Clone, Debug)]
#[cfg_attr(feature = "native", derive(serde::Serialize))]
pub struct NativeTraceObservations {
    pub page: NativeTraceResponse,
    pub openapi: Option<NativeTraceResponse>,
    /// Slice B does not observe the headless backend's terminal response or route.
    pub headless: Option<NativeTraceResponse>,
}

/// Same-execution native tiered acquisition evidence.
#[derive(Clone, Debug)]
#[cfg_attr(feature = "native", derive(serde::Serialize))]
pub struct NativeTieredTrace {
    pub schema: String,
    pub requested_url: String,
    pub initial_request_url: String,
    pub final_url: Option<String>,
    pub selector_fragment: Option<String>,
    pub action_budget: u32,
    pub actions_remaining: u32,
    pub outcome: NativeTraceOutcome,
    pub selected_operation: Option<NativeTraceOperation>,
    pub observations: NativeTraceObservations,
}

/// The result of [`Webfold::scrape_selected`].
#[cfg(feature = "native")]
#[derive(Clone, Debug)]
pub struct SelectedScrape {
    pub markdown: String,
    pub status: u16,
    pub final_url: Option<String>,
    pub bytes_body: usize,
    pub blocks_total: usize,
    pub blocks_content: usize,
    /// `"html"` or `"document_conversion"`.
    pub strategy: &'static str,
}

struct TieredScrapeRun {
    markdown: String,
    trace: Option<NativeTieredTrace>,
}

fn strategy_name(strategy: crate::acquisition::coordinator::Strategy) -> &'static str {
    use crate::acquisition::coordinator::Strategy;
    match strategy {
        Strategy::ReturnMarkdown => "return_markdown",
        Strategy::DomNavigation => "dom_navigation",
        Strategy::OpenApiThenDomNavigation => "openapi_then_dom_navigation",
        Strategy::RefuseBlocked => "refuse_blocked",
        Strategy::PreserveEmpty => "preserve_empty",
    }
}

/// The kind of a fetched document that is not HTML: what the response says it is (Content-Type, then the
/// `%PDF-` / ZIP magic, then the URL's file extension), as the extension `document::convert_bytes` takes,
/// or `"pdf"`. `None` for anything that should be read as HTML.
#[cfg(feature = "native")]
fn document_kind(url: &str, headers: &[(String, String)], body: &[u8]) -> Option<&'static str> {
    let content_type = headers
        .iter()
        .rfind(|(k, _)| k.eq_ignore_ascii_case("content-type"))
        .map(|(_, v)| {
            v.split(';')
                .next()
                .unwrap_or("")
                .trim()
                .to_ascii_lowercase()
        })
        .unwrap_or_default();
    let by_type = match content_type.as_str() {
        "application/pdf" | "application/x-pdf" => Some("pdf"),
        "application/vnd.openxmlformats-officedocument.wordprocessingml.document" => Some("docx"),
        "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet" => Some("xlsx"),
        "application/vnd.openxmlformats-officedocument.presentationml.presentation" => Some("pptx"),
        "application/vnd.ms-excel" => Some("xls"),
        "text/csv" => Some("csv"),
        _ => None,
    };
    if by_type.is_some() {
        return by_type;
    }
    if body.starts_with(b"%PDF-") {
        return Some("pdf");
    }
    // A generic or missing type (octet-stream, binary/octet-stream, none): trust the file extension, but never
    // for a response that declares itself HTML or text.
    if content_type.starts_with("text/")
        || content_type.contains("html")
        || content_type.contains("xml")
    {
        return None;
    }
    let path = url
        .split(['?', '#'])
        .next()
        .unwrap_or(url)
        .to_ascii_lowercase();
    let extension = path.rsplit_once('.').map(|(_, e)| e)?;
    match extension {
        "pdf" => Some("pdf"),
        "docx" => Some("docx"),
        "xlsx" => Some("xlsx"),
        "pptx" => Some("pptx"),
        "xls" => Some("xls"),
        "csv" => Some("csv"),
        _ => None,
    }
}

/// Markdown for a fetched PDF or Office document, by the same converters `webfold pdf` and `webfold convert`
/// use. `Err` or empty text means "not convertible": the caller falls back to the HTML path.
#[cfg(feature = "native")]
fn convert_document_body(kind: &str, body: &[u8]) -> Result<String, String> {
    if kind == "pdf" {
        if body.len() > superdocuments::pdf::MAX_PDF_BYTES {
            return Err("PDF exceeds the size limit".to_owned());
        }
        let expanded =
            crate::pdf_objstm::expand_object_streams(body).unwrap_or_else(|_| body.to_vec());
        return superdocuments::pdf::extract_markdown(&expanded).map_err(|e| e.to_string());
    }
    crate::document::convert_bytes(kind, body)
}

fn trace_final_url(page_effective_url: Option<&str>, used_headless: bool) -> Option<String> {
    if used_headless {
        None
    } else {
        page_effective_url.map(str::to_string)
    }
}

fn encode_native_trace_response(
    fetched: &crate::fetch::FetchedResponse,
    request_url: &str,
    total_body_bytes: &mut usize,
) -> Result<NativeTraceResponse, String> {
    let body = &fetched.response.body;
    let next_total = total_body_bytes
        .checked_add(body.len())
        .ok_or_else(|| "native trace source byte count overflow".to_string())?;
    if next_total > MAX_NATIVE_TRACE_SOURCE_BYTES {
        return Err("native trace source byte limit exceeded".to_string());
    }
    let hex_capacity = body
        .len()
        .checked_mul(2)
        .ok_or_else(|| "native trace hex length overflow".to_string())?;
    let mut body_hex = String::with_capacity(hex_capacity);
    const HEX: &[u8; 16] = b"0123456789abcdef";
    for byte in body {
        body_hex.push(HEX[(byte >> 4) as usize] as char);
        body_hex.push(HEX[(byte & 0x0f) as usize] as char);
    }
    *total_body_bytes = next_total;
    Ok(NativeTraceResponse {
        request_url: request_url.to_string(),
        effective_url: fetched.effective_url.clone(),
        status: fetched.response.status,
        headers: fetched.response.headers.clone(),
        body_encoding: "hex".to_string(),
        body_bytes: body.len(),
        body_hex,
    })
}

/// One isolated browser navigation and its converted visible documents.
/// Frames are appended in observed frame-tree order, not interleaved with the parent.
#[cfg(feature = "native")]
#[derive(serde::Serialize)]
pub struct RenderedAcquisition {
    pub snapshot: acquisition::browser::BrowserSnapshot,
    pub markdown: String,
    pub action_budget: u32,
    pub actions_remaining: u32,
}

impl<B: FetchBackend + Clone> Webfold<B> {
    pub fn new(backend: B) -> Self {
        Self { backend }
    }

    pub fn backend(&self) -> &B {
        &self.backend
    }

    /// Acquire a rendered document with an explicit browser capability.
    /// Navigation, each viewport move and each disclosure activation consume one action.
    /// Browser network bounds are separate; an error stops acquisition without reuse.
    /// Non-rendered outcomes retain their diagnostic snapshot and yield no Markdown.
    #[cfg(feature = "native")]
    pub async fn scrape_rendered_with_budget(
        &self,
        url: &str,
        action_budget: u32,
        browser_options: &acquisition::browser::BrowserOptions,
        extraction_options: &html_extract::ExtractionOptions,
    ) -> Result<RenderedAcquisition, String> {
        if !acquisition::core::action_eligible(action_budget, true) {
            return Err("acquisition action budget exhausted".into());
        }
        if browser_options.max_disclosures > 16 || browser_options.max_ui_actions > 32 {
            return Err("invalid browser disclosure bounds".into());
        }
        let mut actions_remaining = acquisition::core::reserve_action(action_budget, true);
        let mut bounded_browser = browser_options.clone();
        bounded_browser.max_ui_actions = bounded_browser
            .max_ui_actions
            .min(actions_remaining as usize);
        bounded_browser.max_disclosures = bounded_browser
            .max_disclosures
            .min(actions_remaining as usize);
        let snapshot = acquisition::browser::acquire(url, &bounded_browser).await?;
        let ui_actions = snapshot
            .disclosures_clicked
            .checked_add(snapshot.scroll_steps)
            .ok_or("browser UI action count overflow")?;
        if ui_actions > actions_remaining as usize {
            return Err("browser UI action budget exceeded".into());
        }
        for _ in 0..ui_actions {
            actions_remaining = acquisition::core::reserve_action(actions_remaining, true);
        }
        let mut markdown = String::new();
        if snapshot.state == acquisition::browser::BrowserState::Rendered {
            for (html, base) in std::iter::once((&snapshot.html, &snapshot.final_url))
                .chain(
                    snapshot
                        .frames
                        .iter()
                        .map(|frame| (&frame.html, &frame.url)),
                )
                .chain(
                    snapshot
                        .disclosures
                        .iter()
                        .map(|panel| (&panel.html, &panel.url)),
                )
            {
                let blocks = html_extract::to_blocks_with_options(html, base, extraction_options);
                let (document, _, _) = render(&blocks, None, 1);
                if !document.trim().is_empty() {
                    if !markdown.is_empty() {
                        markdown.push_str("\n\n");
                    }
                    markdown.push_str(document.trim());
                }
            }
        }
        Ok(RenderedAcquisition {
            snapshot,
            markdown,
            action_budget,
            actions_remaining,
        })
    }

    /// Fetch a URL and extract clean markdown.
    /// This performs one backend request and converts its response directly.
    pub async fn scrape(&self, url: &str) -> Result<String, String> {
        let opts = FetchOptions {
            follow_redirects: true,
            max_redirects: 10,
            timeout_ms: 30000,
            ..Default::default()
        };
        let resp = self.backend.fetch(url, &opts).await?;
        let html = String::from_utf8_lossy(&resp.body).into_owned();
        let blocks = to_blocks(&html, url);
        let (md, _, _) = render(&blocks, None, 1);
        Ok(md)
    }

    /// Fetch and extract a URL, optionally acquiring a selected Redoc operation document
    /// or building a page with the in-process headless runtime for blocked/empty responses.
    pub async fn scrape_tiered(&self, url: &str) -> Result<String, String> {
        self.scrape_tiered_with_budget(url, 3).await
    }

    /// One plain fetch to Markdown with single-page main-content selection, the machine-readable twin of
    /// `webfold scrape <url> --json`: a PDF or Office response is converted by the document converters, an
    /// HTML response is decoded in its declared charset, the blocks are selected by `select_main` at
    /// `threshold`, and the HTTP status and final URL are reported rather than dropped. No block
    /// classification and no headless escalation: a bot-wall or an error page comes back as the text it
    /// is, with its `status`, and the caller decides.
    #[cfg(feature = "native")]
    pub async fn scrape_selected(
        &self,
        url: &str,
        threshold: f64,
    ) -> Result<SelectedScrape, String> {
        let opts = FetchOptions {
            follow_redirects: true,
            max_redirects: 10,
            timeout_ms: 30000,
            ..Default::default()
        };
        let request_url = url.split('#').next().unwrap_or(url);
        let fetched = self.backend.fetch_with_metadata(request_url, &opts).await?;
        let resp = &fetched.response;
        let mut out = SelectedScrape {
            markdown: String::new(),
            status: resp.status,
            final_url: fetched.effective_url.clone(),
            bytes_body: resp.body.len(),
            blocks_total: 0,
            blocks_content: 0,
            strategy: "html",
        };
        if (200..300).contains(&resp.status) {
            if let Some(kind) = document_kind(request_url, &resp.headers, &resp.body) {
                if let Ok(document_md) = convert_document_body(kind, &resp.body) {
                    if !document_md.trim().is_empty() {
                        out.markdown = document_md;
                        out.strategy = "document_conversion";
                        return Ok(out);
                    }
                }
            }
        }
        let html = crate::headless::decode_document(&resp.headers, &resp.body).0;
        let (all, ctxs) = html_extract::to_blocks_with_ctx(&html, url);
        out.blocks_total = all.len();
        let blocks = html_extract::main_select::select_main(all, &ctxs, threshold);
        let (md, kept, _) = render(&blocks, None, 1);
        out.blocks_content = kept;
        out.markdown = md;
        Ok(out)
    }

    /// Scrape with a finite count of top-level acquisition actions.
    ///
    /// The budget counts the initial backend fetch, a selected-operation document
    /// fetch, and a headless navigation. Redirects, transport retries, and robots
    /// requests performed inside a backend are outside this caller-level budget.
    pub async fn scrape_tiered_with_budget(
        &self,
        url: &str,
        action_budget: u32,
    ) -> Result<String, String> {
        self.scrape_tiered_inner(url, action_budget, false)
            .await
            .map(|run| run.markdown)
    }

    /// Scrape once and return a bounded trace of backend-observed page and selected-spec
    /// responses alongside the same Markdown result.
    #[cfg(feature = "native")]
    pub async fn scrape_tiered_trace_with_budget(
        &self,
        url: &str,
        action_budget: u32,
    ) -> Result<NativeTieredTrace, String> {
        self.scrape_tiered_inner(url, action_budget, true)
            .await?
            .trace
            .ok_or_else(|| "native acquisition trace was not collected".to_string())
    }

    async fn scrape_tiered_inner(
        &self,
        url: &str,
        action_budget: u32,
        collect_trace: bool,
    ) -> Result<TieredScrapeRun, String> {
        if !crate::acquisition::core::action_eligible(action_budget, true) {
            return Err("acquisition action budget exhausted".to_string());
        }
        let mut remaining = crate::acquisition::core::reserve_action(action_budget, true);
        let opts = FetchOptions {
            follow_redirects: true,
            max_redirects: 10,
            timeout_ms: 30000,
            ..Default::default()
        };
        let request_url = url.split('#').next().unwrap_or(url);
        let page_response = self.backend.fetch_with_metadata(request_url, &opts).await?;
        let mut trace_source_bytes = 0usize;
        let page_observation = if collect_trace {
            Some(encode_native_trace_response(
                &page_response,
                request_url,
                &mut trace_source_bytes,
            )?)
        } else {
            None
        };
        let resp = &page_response.response;
        // A PDF or Office document is converted by the document converters. Reading its bytes as HTML
        // yields an empty page or mojibake (Firecrawl scrape-content-dataset-v1: 17 of 850 pages).
        #[cfg(feature = "native")]
        if (200..300).contains(&resp.status) {
            if let Some(kind) = document_kind(request_url, &resp.headers, &resp.body) {
                if let Ok(document_md) = convert_document_body(kind, &resp.body) {
                    if !document_md.trim().is_empty() {
                        let trace = page_observation.map(|page| NativeTieredTrace {
                            schema: "webfold.native-acquisition-trace.v1".to_string(),
                            requested_url: url.to_string(),
                            initial_request_url: request_url.to_string(),
                            final_url: trace_final_url(
                                page_response.effective_url.as_deref(),
                                false,
                            ),
                            selector_fragment: url
                                .split_once('#')
                                .map(|(_, fragment)| fragment.to_string()),
                            action_budget,
                            actions_remaining: remaining,
                            outcome: NativeTraceOutcome {
                                strategy: "document_conversion".to_string(),
                                markdown: document_md.clone(),
                            },
                            selected_operation: None,
                            observations: NativeTraceObservations {
                                page,
                                openapi: None,
                                headless: None,
                            },
                        });
                        return Ok(TieredScrapeRun {
                            markdown: document_md,
                            trace,
                        });
                    }
                }
            }
        }
        // Decode in the charset the response declares (Content-Type, BOM, <meta>); lossy UTF-8 turned a
        // Shift_JIS or GBK page into replacement characters.
        #[cfg(feature = "native")]
        let html = crate::headless::decode_document(&resp.headers, &resp.body).0;
        #[cfg(not(feature = "native"))]
        let html = String::from_utf8_lossy(&resp.body).into_owned();
        let blocks = to_blocks(&html, url);
        let (md, _, _) = render(&blocks, None, 1);
        let word_count = md.split_whitespace().count();

        // Classify response per WA-2
        let classification = classify_response(resp.status, &html, &resp.headers, word_count);

        let response_kind = match &classification {
            BlockClassification::Clean => crate::acquisition::coordinator::ResponseKind::Clean,
            BlockClassification::Blocked { .. } => {
                crate::acquisition::coordinator::ResponseKind::Blocked
            }
            BlockClassification::Empty => crate::acquisition::coordinator::ResponseKind::Empty,
        };
        #[cfg(feature = "native")]
        let capability = crate::acquisition::coordinator::RuntimeCapability::DomNavigation;
        #[cfg(not(feature = "native"))]
        let capability = crate::acquisition::coordinator::RuntimeCapability::ConversionOnly;
        let strategy = crate::acquisition::coordinator::select_strategy(response_kind, capability);

        let mut openapi_observation = None;
        let mut selected_operation = None;
        let mut used_headless = false;

        let markdown = match strategy {
            crate::acquisition::coordinator::Strategy::ReturnMarkdown => md,
            crate::acquisition::coordinator::Strategy::DomNavigation => {
                // Tier 2 Escalation (Headless Browser with Stealth)
                #[cfg(feature = "native")]
                {
                    used_headless = true;
                    if !crate::acquisition::core::action_eligible(remaining, true) {
                        return Err("acquisition action budget exhausted".to_string());
                    }
                    remaining = crate::acquisition::core::reserve_action(remaining, true);
                    use crate::headless::Browser;
                    let mut browser = Browser::config().stealth(true).build();
                    let page_id = browser.new_page();
                    let page = browser
                        .page_mut(page_id)
                        .ok_or_else(|| "Failed to create headless page".to_string())?;
                    page.goto_async(url)
                        .await
                        .map_err(|_e| classification.format_diagnostic(url))?;
                    let page_md = page.markdown.clone();
                    if page_md.trim().is_empty() {
                        return Err(classification.format_diagnostic(url));
                    } else {
                        page_md
                    }
                }
                #[cfg(not(feature = "native"))]
                {
                    return Err(classification.format_diagnostic(url));
                }
            }
            crate::acquisition::coordinator::Strategy::OpenApiThenDomNavigation => {
                // A public Redoc shell points to a separate OpenAPI document. Read only the
                // operation selected by the caller before attempting generic browser rendering.
                #[cfg(feature = "native")]
                {
                    let recovery = if (200..300).contains(&resp.status) {
                        crate::redoc::recover_with_budget(&self.backend, url, &html, &mut remaining)
                            .await?
                    } else {
                        None
                    };
                    if let Some(recovery) = recovery {
                        if collect_trace {
                            openapi_observation = Some(encode_native_trace_response(
                                &recovery.fetched_spec,
                                &recovery.spec_request_url,
                                &mut trace_source_bytes,
                            )?);
                            selected_operation = Some(NativeTraceOperation {
                                tag: recovery.selected_operation.tag,
                                operation_id: recovery.selected_operation.operation_id,
                                method: recovery.selected_operation.method,
                                path: recovery.selected_operation.path,
                            });
                        }
                        recovery.markdown
                    } else {
                        // Non-Redoc empty pages retain the existing client-rendering fallback.
                        if !crate::acquisition::core::action_eligible(remaining, true) {
                            return Err("acquisition action budget exhausted".to_string());
                        }
                        remaining = crate::acquisition::core::reserve_action(remaining, true);
                        used_headless = true;
                        use crate::headless::Browser;
                        let mut browser = Browser::config().stealth(true).build();
                        let page_id = browser.new_page();
                        let page = browser
                            .page_mut(page_id)
                            .ok_or_else(|| "Failed to create headless page".to_string())?;
                        page.goto_async(url)
                            .await
                            .map_err(|_e| classification.format_diagnostic(url))?;
                        let page_md = page.markdown.clone();
                        if page_md.trim().is_empty() {
                            return Err(classification.format_diagnostic(url));
                        }
                        page_md
                    }
                }
                #[cfg(not(feature = "native"))]
                {
                    md
                }
            }
            crate::acquisition::coordinator::Strategy::RefuseBlocked => {
                return Err(classification.format_diagnostic(url));
            }
            crate::acquisition::coordinator::Strategy::PreserveEmpty => md,
        };

        let trace = if collect_trace {
            let page = page_observation
                .ok_or_else(|| "native page response missing from acquisition trace".to_string())?;
            Some(NativeTieredTrace {
                schema: "webfold.native-acquisition-trace.v1".to_string(),
                requested_url: url.to_string(),
                initial_request_url: request_url.to_string(),
                final_url: trace_final_url(page_response.effective_url.as_deref(), used_headless),
                selector_fragment: url
                    .split_once('#')
                    .map(|(_, fragment)| fragment.to_string()),
                action_budget,
                actions_remaining: remaining,
                outcome: NativeTraceOutcome {
                    strategy: strategy_name(strategy).to_string(),
                    markdown: markdown.clone(),
                },
                selected_operation,
                observations: NativeTraceObservations {
                    page,
                    openapi: openapi_observation,
                    headless: None,
                },
            })
        } else {
            None
        };
        Ok(TieredScrapeRun { markdown, trace })
    }

    /// Scrape a list of URLs in parallel, emitting JSONL results.
    ///
    /// `urls` is an iterator yielding one URL per item.
    /// `concurrency` limits how many pages are fetched simultaneously (default 16).
    ///
    /// Output JSONL: `{"url":"...","markdown":"...","error":"..."}` — markdown is empty
    /// and error is populated on failure.
    ///
    /// Returns `(pages_scraped, pages_per_second)` on success.
    #[cfg(feature = "native")]
    pub async fn batch_scrape<C>(&self, urls: C, concurrency: usize) -> Result<(usize, f64), String>
    where
        C: IntoIterator<Item = String>,
        C::IntoIter: Send,
        B: 'static,
    {
        use std::sync::Arc;
        use tokio::sync::Semaphore;
        use tokio::task::JoinSet;

        let urls: Vec<String> = urls.into_iter().collect();
        let total = urls.len();
        let start = std::time::Instant::now();

        let sem = Arc::new(Semaphore::new(concurrency));
        let backend = self.backend.clone();

        let mut set = JoinSet::new();

        for url in urls {
            let sem = Arc::clone(&sem);
            let backend = backend.clone();
            set.spawn(async move {
                let _permit = sem.acquire().await.map_err(|e| e.to_string())?;
                let opts = FetchOptions {
                    follow_redirects: true,
                    max_redirects: 10,
                    timeout_ms: 30000,
                    ..Default::default()
                };
                let resp = backend.fetch(&url, &opts).await?;
                let html = String::from_utf8_lossy(&resp.body).into_owned();
                let blocks = to_blocks(&html, &url);
                let (md, _, _) = render(&blocks, None, 1);
                Ok::<_, String>((url, md))
            });
        }

        let mut ok_count = 0usize;
        let mut output = String::new();

        while let Some(result) = set.join_next().await {
            let (url, entry) = match result {
                Ok(Ok((url, md))) => (url, Ok(md)),
                Ok(Err(e)) => (String::new(), Err(e)),
                Err(e) => (String::new(), Err(format!("join error: {e}"))),
            };
            let line = match entry {
                Ok(md) => {
                    ok_count += 1;
                    format!(
                        "{{\"url\":{},\"markdown\":{},\"error\":\"\"}}",
                        json_escape(&url),
                        json_escape(&md)
                    )
                }
                Err(e) => format!(
                    "{{\"url\":{},\"markdown\":\"\",\"error\":{}}}",
                    json_escape(&url),
                    json_escape(&e)
                ),
            };
            output.push_str(&line);
            output.push('\n');
        }

        print!("{output}");

        let elapsed = start.elapsed().as_secs_f64();
        let pps = total as f64 / elapsed;
        Ok((ok_count, pps))
    }

    /// Fetch multiple URLs and extract content, aggregating a shared boilerplate template.
    /// Equivalent to `webfold crawl <url> --max <count>`.
    pub async fn crawl(&self, urls: &[String]) -> Result<Vec<(String, String)>, String> {
        let opts = FetchOptions {
            follow_redirects: true,
            max_redirects: 10,
            timeout_ms: 30000,
            ..Default::default()
        };
        let mut all: Vec<(String, Vec<Block>)> = Vec::new();
        let mut tmpl = Template::new();

        for url in urls {
            let resp = self.backend.fetch(url, &opts).await?;
            let html = String::from_utf8_lossy(&resp.body).into_owned();
            let blocks = to_blocks(&html, url);
            tmpl.fold(&blocks);
            all.push((url.clone(), blocks));
        }

        let mut results = Vec::new();
        for (url, blocks) in &all {
            let (md, _, _) = render(blocks, Some(&tmpl), 2);
            results.push((url.clone(), md));
        }
        Ok(results)
    }
}

// ─────────────────────────────────────────────────────────────────────────────
// §1. SITEMAP_MAP — sitemap.xml recursive discovery + URL enumeration
// ─────────────────────────────────────────────────────────────────────────────

/// A single URL entry extracted from a sitemap.
#[derive(Debug, Clone)]
#[cfg_attr(feature = "native", derive(serde::Serialize))]
pub struct SitemapUrl {
    pub url: String,
    #[cfg_attr(feature = "native", serde(skip_serializing_if = "Option::is_none"))]
    pub lastmod: Option<String>,
    #[cfg_attr(feature = "native", serde(skip_serializing_if = "Option::is_none"))]
    pub changefreq: Option<String>,
    #[cfg_attr(feature = "native", serde(skip_serializing_if = "Option::is_none"))]
    pub priority: Option<f32>,
}

/// Fetch and enumerate all URLs from a sitemap.xml (or sitemap_index.xml).
///
/// Recursively follows `<sitemap>` entries in index files.
/// Extracts `<loc>`, `<lastmod>`, `<changefreq>`, and `<priority>` for each URL.
///
/// Returns JSON: `{"url":"...","lastmod":"...","changefreq":"...","priority":0.5}`
pub async fn sitemap_map<B: FetchBackend + Clone>(
    backend: &B,
    sitemap_url: &str,
) -> Result<Vec<SitemapUrl>, String> {
    sitemap_recursive(backend, sitemap_url, false).await
}

async fn sitemap_recursive<B: FetchBackend + Clone>(
    backend: &B,
    url: &str,
    is_sitemap_index: bool,
) -> Result<Vec<SitemapUrl>, String> {
    let opts = FetchOptions {
        follow_redirects: true,
        max_redirects: 10,
        timeout_ms: 30000,
        ..Default::default()
    };
    let resp = backend.fetch(url, &opts).await?;
    let body = String::from_utf8_lossy(&resp.body).into_owned();

    let is_index = is_sitemap_index
        || body.contains("<sitemapindex")
        || body.contains("<sitemap_index")
        || body.lines().any(|l| {
            let t = l.trim();
            t.starts_with("<sitemap>") || t.starts_with("<sitemap ")
        });

    let locs: Vec<String> = xml_matches(&body, "loc");

    let mut results = Vec::new();

    if is_index {
        for loc in locs {
            let sub = Box::pin(sitemap_recursive(backend, &loc, false)).await?;
            results.extend(sub);
        }
    } else {
        for loc in locs {
            let lastmod = xml_text_at(&body, &loc, "lastmod");
            let changefreq = xml_text_at(&body, &loc, "changefreq");
            let priority = xml_float_at(&body, &loc, "priority");
            results.push(SitemapUrl {
                url: loc,
                lastmod,
                changefreq,
                priority,
            });
        }
    }

    Ok(results)
}

// ─────────────────────────────────────────────────────────────────────────────
// §2. XML HELPER — minimal sitemap/tag extraction without external deps
// ─────────────────────────────────────────────────────────────────────────────

/// Find all XML element values between matching open/close tags.
fn xml_matches(xml: &str, tag: &str) -> Vec<String> {
    let open_pat = format!("<{tag}");
    let close_pat = format!("</{tag}>");
    let mut results = Vec::new();
    let mut i = 0;
    while i < xml.len() {
        if let Some(start) = xml[i..].find(&open_pat) {
            let abs = i + start;
            if let Some(end_tag) = xml[abs..].find('>') {
                let after_open = abs + end_tag + 1;
                if xml[abs + open_pat.len()..=abs + end_tag].contains('/') {
                    i = after_open;
                    continue;
                }
                if let Some(close_start) = xml[after_open..].find(&close_pat) {
                    let content = &xml[after_open..after_open + close_start];
                    results.push(content.to_string());
                    i = after_open + close_start + close_pat.len();
                    continue;
                }
            }
        }
        i += 1;
    }
    results
}

fn xml_text_at(xml: &str, parent_loc: &str, tag: &str) -> Option<String> {
    let open_url = "<url>";
    let close_url = "</url>";
    let loc_pos = xml.find(parent_loc)?;
    let url_start = loc_pos.checked_sub(open_url.len())?;
    let url_block_start = xml[..url_start].rfind(open_url)? + open_url.len();
    let url_block_rest = &xml[url_block_start..];
    let url_block_end = url_block_rest.find(close_url)? + close_url.len();
    let url_block = &xml[url_block_start..url_block_start + url_block_end];

    let open_pat = format!("<{tag}>");
    let close_pat = format!("</{tag}>");
    let tag_start = url_block.find(&open_pat)?;
    let content_start = tag_start + open_pat.len();
    let content_end = content_start + url_block[content_start..].find(&close_pat)?;
    let text = url_block[content_start..content_end].trim();
    if text.is_empty() {
        None
    } else {
        Some(text.to_string())
    }
}

fn xml_float_at(xml: &str, parent_loc: &str, tag: &str) -> Option<f32> {
    xml_text_at(xml, parent_loc, tag)?.parse().ok()
}

// ─────────────────────────────────────────────────────────────────────────────
// §3. JSON ESCAPE — minimal utility for JSONL output
// ─────────────────────────────────────────────────────────────────────────────

fn json_escape(s: &str) -> String {
    let mut r = String::with_capacity(s.len() + 2);
    r.push('"');
    for c in s.chars() {
        match c {
            '"' => r.push_str("\\\""),
            '\\' => r.push_str("\\\\"),
            '\n' => r.push_str("\\n"),
            '\r' => r.push_str("\\r"),
            '\t' => r.push_str("\\t"),
            c if c.is_ascii_control() => {
                r.push_str(&format!("\\u{:04x}", c as u32));
            }
            c => r.push(c),
        }
    }
    r.push('"');
    r
}

pub mod html_extract;

pub use html_extract::{
    chunk_markdown, insert_with, links, render, resolve, Block, ChunkSeed, Template, TextChunk,
};

/// Extract HTML through Webfold's active parser while preserving the shared Block API.
/// Document conversion and its graph/streaming APIs remain delegated to Superdocuments.
pub fn to_blocks(html: &str, base: &str) -> Vec<Block> {
    html_extract::to_blocks(html, base)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn native_trace_does_not_claim_prefetch_url_as_headless_final_route() {
        assert_eq!(
            trace_final_url(Some("https://example.test/redirected"), false),
            Some("https://example.test/redirected".to_string())
        );
        assert_eq!(trace_final_url(Some("https://example.test/"), true), None);
        assert_eq!(trace_final_url(None, false), None);
    }

    #[test]
    fn public_html_block_api_uses_repaired_extraction_path() {
        let html = "<nav>Chrome</nav><main><h1>Title</h1><p><a href='/guide'>Guide</a></p><pre><code>  x\n</code></pre></main>";
        let blocks = to_blocks(html, "https://example.test/");
        assert_eq!(
            render(&blocks, None, 1).0,
            "# Title\n\n[Guide](https://example.test/guide)\n\n```\n  x\n```"
        );
        assert_eq!(blocks.len(), 3);
        assert!(blocks.iter().all(|block| !block.md.contains("Chrome")));
    }

    #[test]
    fn chunk_markdown_tiles_without_losing_bytes() {
        let md = "# Title\n\nFirst sentence. Second sentence. Third sentence.\n\nTail.";
        let chunks = chunk_markdown(md, 24);
        assert!(chunks.len() > 1);
        assert_eq!(chunks.chunk(0).unwrap().start, 0);
        assert_eq!(chunks.chunk(chunks.len() - 1).unwrap().end, md.len());
        let mut last = 0;
        for (_, chunk) in chunks.iter() {
            assert_eq!(chunk.start, last);
            last = chunk.end;
        }
    }

    #[test]
    fn chunk_markdown_keeps_utf8_boundaries() {
        let md = "Intro。第二段は長い。Tail paragraph with words.";
        let chunks = chunk_markdown(md, 10);
        for (_, c) in chunks.iter() {
            assert!(md.is_char_boundary(c.start));
            assert!(md.is_char_boundary(c.end));
            assert!(!c.as_str(md).is_empty());
        }
    }

    #[test]
    fn chunk_read_is_table_get() {
        let md = "First sentence. Second sentence. Third sentence.";
        let chunks = chunk_markdown(md, 16);
        assert_eq!(chunks.chunk(0).unwrap().as_str(md), "First sentence.");
    }

    #[test]
    fn json_escape_basic() {
        assert_eq!(&json_escape("hello"), "\"hello\"");
        assert_eq!(&json_escape("a\"b"), "\"a\\\"b\"");
        assert_eq!(&json_escape("a\nb"), "\"a\\nb\"");
        assert_eq!(&json_escape("a\\b"), "\"a\\\\b\"");
    }

    #[test]
    fn xml_matches_basic() {
        let xml = r#"<url><loc>https://example.com/</loc><lastmod>2024-01-01</lastmod></url>"#;
        let locs = xml_matches(xml, "loc");
        assert_eq!(locs, vec!["https://example.com/"]);
        let lastmods = xml_matches(xml, "lastmod");
        assert_eq!(lastmods, vec!["2024-01-01"]);
    }

    #[test]
    fn xml_matches_sitemap_index() {
        let xml = r#"<sitemapindex><sitemap><loc>https://example.com/sitemap1.xml</loc></sitemap></sitemapindex>"#;
        let locs = xml_matches(xml, "loc");
        assert_eq!(locs, vec!["https://example.com/sitemap1.xml"]);
    }

    #[test]
    #[cfg(feature = "native")]
    fn sitemap_url_struct_serialization() {
        let u = SitemapUrl {
            url: "https://example.com/".to_string(),
            lastmod: Some("2024-01-01".to_string()),
            changefreq: Some("daily".to_string()),
            priority: Some(0.8),
        };
        let json = serde_json::to_string(&u).unwrap();
        assert!(json.contains("\"url\":\"https://example.com/\""));
        assert!(json.contains("\"lastmod\":\"2024-01-01\""));
        assert!(json.contains("\"changefreq\":\"daily\""));
        assert!(json.contains("\"priority\":0.8"));
    }

    #[test]
    fn public_string_extraction_and_sitemap_types_need_no_native_runtime() {
        let html = "<nav>Chrome</nav><main><h1>Portable extraction</h1><p>Body text</p><pre><code>  x\n</code></pre></main>";
        let blocks = to_blocks(html, "https://example.test/");
        let (md, kept, dropped) = render(&blocks, None, 1);
        assert_eq!(md, "# Portable extraction\n\nBody text\n\n```\n  x\n```");
        assert_eq!((kept, dropped), (3, 0));
        let entry = SitemapUrl {
            url: "https://example.test/".to_string(),
            lastmod: None,
            changefreq: None,
            priority: None,
        };
        assert_eq!(entry.clone().url, "https://example.test/");
    }
}
