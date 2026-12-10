//! webfold engine — the headless browser engine: page = substrate + lift + fold + syscall.
//!
//! One page = one `System` (substrate) + its DOM tree. The JS that runs on the page
//! goes through: `universalLift(js)` → `Term` → constant folding / structural reduction →
//! residual evaluates on the substrate. No V8, no wasmtime, no interpreter loop.
//!
//! Data structures:
//!   Presence set / HashSet     = blocked origins, stealth flags, page tags
//!   Key-value map / Table      = page id → Page, origin → substrate, syscall handlers
//!   Append-only accumulator    = the effect log (cross-boundary contacts)
//!   Contact graph              = inter-page contact graph

use crate::acquisition::coordinator::{
    select_execution, ExecutionOutcome, ExecutionPlan, ExecutionSupport, RuntimeOperation,
};
use crate::dom::{ChildRef, Document};
use crate::fold::spectral_fold;
use crate::headless::build_dom_tree;
use crate::lift::{
    decode_args, lift_expression, lift_statement, literal_local, parse_js, ArgNode, JsExpr, JsStmt,
    ARG_KINDS_MARK, ARG_NODES_MARK, TYPEOF_DOM_PREFIX,
};
use crate::stealth::StealthConfig;
use crate::substrate::{PrimOp, System, Term, Value};
use crate::syscall::{register_defaults, SyscallTable};
use std::collections::HashMap; // LOOP-EXEMPT: get_mut/remove on pages map
use tokio::{sync::mpsc, time};

pub(crate) mod cdp_hooks;
pub use cdp_hooks::{
    can_receive_focus, select_options, select_value, selected_positions, DialogRequest,
    DownloadAttr, PageEnv, PendingDownload,
};

// ─────────────────────────────────────────────────────────────────────────────
// §1. ENGINE — the top-level browser engine
// ─────────────────────────────────────────────────────────────────────────────

/// The headless browser engine. Owns all substrates (pages) and the syscall table
/// that mediates cross-substrate contact.
pub struct Engine {
    /// Page id → Page map
    pages: HashMap<u64, Page>, // LOOP-EXEMPT: get_mut/remove
    /// The syscall table (mediates cross-context calls)
    pub syscalls: SyscallTable,
    /// Next page id
    next_id: u64,
    /// Global stealth config
    stealth: StealthConfig,
    /// Global BotIdentity config (Web Bot Auth + honest UA). When set, every
    /// navigation the engine performs is signed and speaks as the configured
    /// bot. W-7 step 2. W-7 step 3 (separate PR) fixes the pre-existing
    /// transport::http_client::Client duplicate-User-Agent bug that this thread
    /// also surfaces.
    bot_identity: Option<crate::identity::BotIdentityConfig>,
    /// Set on the engine a CDP server owns: a navigation response that is a download is
    /// captured (`take_download`) instead of being rendered as a document. Other engines in the
    /// same process render it.
    capture_downloads: bool,
    /// Render the loaded document to Markdown when a navigation completes (the CLI wants it; the CDP server never reads it).
    markdown_on_load: bool,
    /// `localStorage` by origin, as of each page's last navigation away from it (a page's live copy is in the page). A
    /// document loads the entry for its own origin, so two origins never see each other's keys and a page opened later sees
    /// what an earlier one stored.
    origin_storage: HashMap<String, HashMap<String, String>>, // LOOP-EXEMPT: get/insert by origin
    /// What the CDP connection lends page script for its sub-requests during one call.
    net: Option<crate::cdp::NetCtx>,
    /// Performs a page sub-request when no connection lent a network context (the render collector's engine). None keeps
    /// the default: no request is sent.
    page_net: Option<crate::cdp::PageNet>,
    /// The connection running page script: a paused page listens on it for the debugger client.
    pause_hub: Option<std::sync::Arc<crate::cdp::Hub>>,
    /// Service worker registrations, per browser context.
    sw_regs: Vec<crate::cdp::SwReg>,
    /// Pages whose requests skip their service worker (`Network.setBypassServiceWorker`).
    sw_bypass: std::collections::HashSet<u64>,
    /// A registration was added or removed since the `ServiceWorker` domain last looked.
    sw_dirty: bool,
    /// Set on the engine a CDP server owns: pages hand their scripts and callbacks to the server's interpreter.
    defer: bool,
    /// Child pages created for `<iframe>`s whose documents have not been loaded yet: `(child, parent, iframe element)`.
    frame_requests: Vec<(u64, u64, usize)>,
    /// `postMessage` calls waiting for the target window's turn.
    inbox: Vec<(u64, crate::cdp::PendingMessage)>,
    /// `indexedDB` of every origin.
    idb: crate::cdp::IdbData,
    /// The wall-clock budget of one entry into page script, in milliseconds (`0`: none). See `cdp/pw/budget.rs`.
    js_budget_ms: u64,
    /// What the interpreter writes to the page console as `[js-trace]` lines (bit 1: exceptions thrown, caught and
    /// rejected; bit 2: calls). Starts at `WEBFOLD_JS_TRACE` (`throw`, `calls` or `all`, comma separated), else 0.
    js_trace: u8,
    /// The wall-clock budget of one navigation (response and body). `Duration::ZERO` means no limit.
    navigation_timeout: std::time::Duration,
}

/// `localStorage` of every origin: origin → key → value.
pub type LocalStorageSnapshot =
    std::collections::BTreeMap<String, std::collections::BTreeMap<String, String>>;

/// Wait for a navigation's response, bounded by `timeout`. A server that sends headers and then trickles the body
/// forever is refused by name instead of hanging the caller. `Duration::ZERO` means no limit.
async fn navigation_deadline<F, T>(
    timeout: std::time::Duration,
    future: F,
    url: &str,
) -> Result<Result<T, String>, String>
where
    F: std::future::Future<Output = Result<T, String>>,
{
    if timeout.is_zero() {
        return Ok(future.await);
    }
    match tokio::time::timeout(timeout, future).await {
        Ok(result) => Ok(result),
        Err(_) => Err(format!(
            "navigation timeout after {:.3}s: {url}",
            timeout.as_secs_f64()
        )),
    }
}

/// Longest a single style sheet may take (fetch, redirects and body together).
pub(crate) const STYLE_SHEET_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(5);
/// Longest the style sheets of one document may take together.
pub(crate) const STYLE_DOCUMENT_BUDGET: std::time::Duration = std::time::Duration::from_secs(20);
/// Redirects followed for one style sheet (each one re-checked for CSP and destination).
const STYLE_MAX_REDIRECTS: usize = 10;
/// A style sheet body larger than this is refused rather than parsed.
pub(crate) const MAX_STYLESHEET_BYTES: usize = 4 << 20;
/// Longest one paint subresource (an image) may take, and the whole prefetch pass.
const PAINT_RESOURCE_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(5);
const PAINT_DOCUMENT_BUDGET: std::time::Duration = std::time::Duration::from_secs(20);
/// Redirects followed for one paint subresource.
const PAINT_MAX_REDIRECTS: usize = 10;
/// Most subresources one paint prefetches, and the most bytes it keeps (the painter's own
/// per-image limit still applies to each).
const MAX_PAINT_RESOURCES: usize = 64;
const MAX_PAINT_RESOURCE_BYTES: usize = 32 << 20;

/// Call `f` with the inner text of every `url(...)` token in a CSS value or fragment.
fn scan_css_urls(css: &str, f: &mut impl FnMut(&str)) {
    let lower = css.to_ascii_lowercase();
    let mut from = 0;
    while let Some(rel) = lower[from..].find("url(") {
        let start = from + rel + 4;
        let Some(len) = lower[start..].find(')') else {
            break;
        };
        let raw = css[start..start + len]
            .trim()
            .trim_matches(|c| c == '"' || c == '\'');
        f(raw);
        from = start + len + 1;
    }
}

/// The same scheme, host and port, by the URL rules the destination policy uses.
fn same_origin(a: &str, b: &str) -> bool {
    match (
        crate::fetch::hop_guard::parse_authority(a),
        crate::fetch::hop_guard::parse_authority(b),
    ) {
        (Ok((sa, ha, pa)), Ok((sb, hb, pb))) => sa == sb && ha == hb && pa == pb,
        _ => false,
    }
}

/// A document served from loopback (a fixture, a local dev server). Its style sheets may
/// reach loopback too, but not a private address: that policy is applied per hop, never skipped.
/// Classification reads the authority only - no resolver runs outside the fetch deadline.
fn document_is_loopback(url: &str) -> bool {
    let Ok((_, host, _)) = crate::fetch::hop_guard::parse_authority(url) else {
        return false;
    };
    let host = host.trim_matches(['[', ']']);
    host.eq_ignore_ascii_case("localhost")
        || host
            .parse::<std::net::IpAddr>()
            .is_ok_and(|ip| ip.is_loopback())
}

/// May a subresource hop (style sheet, image) from `page_url` to `target` proceed? The
/// document's own origin is always allowed (an intranet page keeps its own CSS), and every
/// other hop is held to the destination policy - with loopback permitted when the document
/// itself is on loopback, so a fixture still loads its own sheets while a loopback page cannot
/// reach a private address.
fn subresource_hop_allowed(page_url: &str, target: &str) -> bool {
    if same_origin(page_url, target) {
        return true;
    }
    let policy = if document_is_loopback(page_url) {
        crate::fetch::hop_guard::DestinationPolicy { loopback: true }
    } else {
        crate::fetch::hop_guard::destination_policy()
    };
    crate::fetch::hop_guard::check_url_permitted(target, policy).is_ok()
}

#[cfg(test)]
mod paint_url_tests {
    use super::scan_css_urls;

    #[test]
    fn css_url_tokens_are_found_with_quotes_and_whitespace_trimmed() {
        let mut got = Vec::new();
        scan_css_urls(
            "background: url( a.png ) no-repeat, url(\"b c.png\"); content: 'x'",
            &mut |u| got.push(u.to_string()),
        );
        assert_eq!(got, vec!["a.png".to_string(), "b c.png".to_string()]);
        // A value with no url() contributes nothing, and an unterminated url( neither loops
        // nor invents a token.
        let mut none = Vec::new();
        scan_css_urls("color: red", &mut |u| none.push(u.to_string()));
        scan_css_urls("background: url(", &mut |u| none.push(u.to_string()));
        assert!(none.is_empty(), "{none:?}");
    }
}

#[cfg(test)]
mod style_hop_tests {
    use super::subresource_hop_allowed as style_hop_allowed;

    #[test]
    fn a_private_document_keeps_its_own_origin() {
        // An intranet page keeps its own CSS instead of rendering unstyled.
        assert!(style_hop_allowed(
            "http://10.1.2.3:8080/page",
            "http://10.1.2.3:8080/a.css"
        ));
        // Another private origin is still refused under the default policy.
        assert!(!style_hop_allowed(
            "http://10.1.2.3:8080/page",
            "http://10.9.9.9/a.css"
        ));
    }

    #[test]
    fn a_loopback_document_may_reach_loopback_but_not_a_private_address() {
        assert!(style_hop_allowed(
            "http://127.0.0.1:9000/p",
            "http://127.0.0.1:8000/a.css"
        ));
        assert!(!style_hop_allowed(
            "http://127.0.0.1:9000/p",
            "http://10.1.2.3/a.css"
        ));
    }
}

impl Engine {
    pub fn new() -> Self {
        let mut syscalls = SyscallTable::new();
        register_defaults(&mut syscalls);
        Self {
            pages: HashMap::new(), // LOOP-EXEMPT: get_mut/remove
            syscalls,
            next_id: 1,
            stealth: StealthConfig::new(),
            bot_identity: None,
            capture_downloads: false,
            markdown_on_load: true,
            origin_storage: HashMap::new(), // LOOP-EXEMPT: get/insert by origin
            net: None,
            page_net: None,
            pause_hub: None,
            sw_regs: Vec::new(),
            sw_bypass: std::collections::HashSet::new(),
            sw_dirty: false,
            defer: false,
            frame_requests: Vec::new(),
            inbox: Vec::new(),
            idb: Default::default(),
            js_budget_ms: crate::cdp::js_budget::initial_budget_ms(),
            js_trace: parse_js_trace(std::env::var("WEBFOLD_JS_TRACE").ok().as_deref()),
            navigation_timeout: std::time::Duration::from_secs(60),
        }
    }

    /// The wall-clock budget of one navigation (the fetch of the response AND its body). A server that sends headers
    /// and then trickles the body forever is refused with "navigation timeout after Ns" instead of hanging the caller.
    /// Starts at 60 s; `0` means no limit.
    pub fn navigation_timeout(&self) -> std::time::Duration {
        self.navigation_timeout
    }

    /// Set the navigation budget (see [`Engine::navigation_timeout`]). `0` means no limit.
    pub fn set_navigation_timeout(&mut self, timeout: std::time::Duration) {
        self.navigation_timeout = timeout;
    }

    /// The wall-clock budget of one entry into page script (an evaluation, a script, a timer or event callback, a
    /// microtask drain), in milliseconds; `0` means no limit. Starts at 30 s, or at `WEBFOLD_JS_BUDGET_MS`.
    pub fn js_budget_ms(&self) -> u64 {
        self.js_budget_ms
    }

    /// Set the budget (see [`Engine::js_budget_ms`]). A script that runs past it is aborted with the error
    /// "Script execution budget exceeded", which page code cannot catch; the page stays usable.
    pub fn set_js_budget_ms(&mut self, ms: u64) {
        self.js_budget_ms = ms;
    }

    /// The interpreter trace flags: [`JS_TRACE_THROW`] and [`JS_TRACE_CALLS`] (see `docs/js-debugging.md`).
    pub fn js_trace(&self) -> u8 {
        self.js_trace
    }

    /// Set the trace flags. The trace is `console.debug` lines starting `[js-trace]`, so a CDP client, the render
    /// audit and `WEBFOLD_DEBUG_JS` all see it where they see the page's own console.
    pub fn set_js_trace(&mut self, flags: u8) {
        self.js_trace = flags;
    }

    /// `localStorage` of every origin, pages' live copies included. Opaque origins (`null`, empty) are not storage a
    /// later session could reach, so they are left out.
    pub fn local_storage_snapshot(&self) -> LocalStorageSnapshot {
        let mut out: LocalStorageSnapshot = self
            .origin_storage
            .iter()
            .map(|(o, kv)| {
                (
                    o.clone(),
                    kv.iter().map(|(k, v)| (k.clone(), v.clone())).collect(),
                )
            })
            .collect();
        for page in self.pages.values() {
            if !page.origin.is_empty() {
                out.insert(
                    page.origin.clone(),
                    page.local_storage
                        .iter()
                        .map(|(k, v)| (k.clone(), v.clone()))
                        .collect(),
                );
            }
        }
        out.retain(|o, kv| o != "null" && !o.is_empty() && !kv.is_empty());
        out
    }

    /// Start the engine with `localStorage` from an earlier run (a profile).
    pub fn seed_local_storage(&mut self, snapshot: LocalStorageSnapshot) {
        for (origin, kv) in snapshot {
            self.origin_storage.insert(origin, kv.into_iter().collect());
        }
    }

    /// Capture download responses for the CDP layer (`take_download`) instead of rendering
    /// them. Only the engine a CDP server owns sets this.
    /// Whether a completed navigation also returns the page as Markdown (default on). A server that only
    /// reads the DOM turns it off and saves the extraction pass.
    pub fn set_markdown_on_load(&mut self, on: bool) {
        self.markdown_on_load = on;
    }

    pub fn set_capture_downloads(&mut self, on: bool) {
        self.capture_downloads = on;
    }

    pub fn with_stealth(mut self, stealth: StealthConfig) -> Self {
        self.stealth = stealth;
        self
    }

    /// Set the global BotIdentity config. Pages created from this engine
    /// inherit the config and pass it to the fetch path; existing pages
    /// keep their snapshot (no retroactive change). W-7 step 2.
    pub fn with_bot_identity(mut self, identity: crate::identity::BotIdentityConfig) -> Self {
        self.bot_identity = Some(identity);
        self
    }

    /// The WebMCP imperative tools `navigator.modelContext` registered on a page.
    pub fn model_context(&self, page_id: u64) -> Option<&crate::webmcp::ImperativeRegistry> {
        self.pages.get(&page_id).map(|page| &page.model_context)
    }

    /// Mutable access to a page's imperative tool registry.
    pub fn model_context_mut(
        &mut self,
        page_id: u64,
    ) -> Option<&mut crate::webmcp::ImperativeRegistry> {
        self.pages
            .get_mut(&page_id)
            .map(|page| &mut page.model_context)
    }

    /// Create a new page (substrate). Each page gets its own `System`.
    pub fn new_page(&mut self, url: &str) -> u64 {
        let id = self.next_id;
        self.next_id += 1;
        let origin = crate::syscall::url_to_origin(url);
        let system = System::new(65536, &origin);
        let (event_tx, event_rx) = mpsc::unbounded_channel();
        let (timer_tx, timer_rx) = mpsc::unbounded_channel();
        let page = Page {
            id,
            url: url.to_string(),
            origin,
            frame_parent: None,
            frame_slots: Vec::new(),
            loading: false,
            system,
            // A new page shows an empty document, as Chrome's blank page does, so DOM, accessibility and
            // emulation calls made before the first navigation answer for it instead of failing with "no document".
            document: Some(build_dom_tree(
                "<!doctype html><html><head></head><body></body></html>",
                url,
            )),
            history_same: Vec::new(),
            defer: self.defer,
            nav_request: None,
            notes: Vec::new(),
            partition: String::new(),
            last_dispatch_allowed: true,
            world: None,
            pending_scripts: Vec::new(),
            pending_script_elems: Vec::new(),
            pending_script_kinds: Vec::new(),
            held_scripts: Vec::new(),
            csp: Vec::new(),
            csp_violations: Vec::new(),
            bypass_csp: false,
            js_cache: apeiron::map::hashtrinity::Table::new(),
            cone_stats: None,
            stealth: self.stealth.clone(),
            event_rotors: apeiron::map::hashtrinity::Table::new(),
            listener_count: 0,
            event_tx,
            event_rx,
            timer_rotors: HashMap::new(), // LOOP-EXEMPT: .remove()
            timer_tx,
            timer_rx,
            next_timer_id: 1,
            local_storage: HashMap::new(), // LOOP-EXEMPT: .remove()/.clear()
            session_storage: HashMap::new(), // LOOP-EXEMPT: .remove()/.clear()
            cookies: HashMap::new(),       // LOOP-EXEMPT: .remove()
            cookie_writes: Vec::new(),
            history: vec![url.to_string()],
            history_index: 0,
            last_status: 0,
            last_headers: Vec::new(),
            defined_properties: std::collections::HashMap::new(),
            last_execution: None,
            hooks: cdp_hooks::PageHooks::default(),
            model_context: crate::webmcp::ImperativeRegistry::default(),
        };
        self.pages.insert(id, page);
        id
    }

    /// Navigate a page to a URL: fetch HTML, build DOM, lift scripts, run spectral fold.
    pub fn goto(&mut self, page_id: u64, url: &str) -> Result<String, String> {
        if tokio::runtime::Handle::try_current().is_ok() {
            return Err("cannot block inside a running Tokio runtime; use goto_async".to_string());
        }
        tokio::runtime::Builder::new_current_thread()
            .enable_io()
            .enable_time()
            .build()
            .map_err(|e| format!("tokio runtime: {e}"))?
            .block_on(self.goto_async(page_id, url))
    }

    /// Navigate a page with an `application/x-www-form-urlencoded` POST (a form submission), blocking like [`Engine::goto`].
    pub fn goto_post(&mut self, page_id: u64, url: &str, body: &str) -> Result<String, String> {
        if tokio::runtime::Handle::try_current().is_ok() {
            return Err(
                "cannot block inside a running Tokio runtime; use goto_post_async".to_string(),
            );
        }
        tokio::runtime::Builder::new_current_thread()
            .enable_io()
            .enable_time()
            .build()
            .map_err(|e| format!("tokio runtime: {e}"))?
            .block_on(self.goto_post_async(page_id, url, body))
    }

    /// Async navigation over the Tokio substrate.
    pub async fn goto_async(&mut self, page_id: u64, url: &str) -> Result<String, String> {
        self.goto_request(page_id, url, None).await
    }

    /// Navigate with an `application/x-www-form-urlencoded` POST body (form submission).
    pub async fn goto_post_async(
        &mut self,
        page_id: u64,
        url: &str,
        body: &str,
    ) -> Result<String, String> {
        self.goto_request(page_id, url, Some(body)).await
    }

    async fn goto_request(
        &mut self,
        page_id: u64,
        url: &str,
        post_body: Option<&str>,
    ) -> Result<String, String> {
        // The `download` attribute of the link this fetch follows (taken here, so it reaches
        // no later navigation).
        let download_attr = self
            .pages
            .get_mut(&page_id)
            .and_then(|p| p.hooks.download_attr.take());
        let (stealth, ua, extra, cookie) = {
            let page = self.pages.get(&page_id).ok_or("page not found")?;
            let stealth = page.stealth.clone();
            let ua = page
                .hooks
                .request_ua()
                .map(str::to_string)
                .unwrap_or_else(|| {
                    if stealth.is_enabled() {
                        stealth.user_agent()
                    } else {
                        concat!("webfold/", env!("CARGO_PKG_VERSION")).to_string()
                    }
                });
            (
                stealth,
                ua,
                page.hooks.request_headers().to_vec(),
                page.hooks.request_cookie().map(str::to_string),
            )
        };

        // Fetch HTML via the shared Tokio HTTP substrate. `_meta` (any status is `Ok`) rather
        // than the plain variant (errors on non-2xx): a real browser doesn't throw on a 403/503
        // response — the page loads with that content and a script can still run — and a
        // FlareSolverr-style caller specifically needs to execute a challenge page's script,
        // which by definition only ever arrives on a non-2xx status.
        let cache_disabled = self
            .pages
            .get(&page_id)
            .is_some_and(|p| p.hooks.cache_disabled);
        // `Network.setCacheDisabled` sends the no-cache request headers with or without a cache
        // store, on proxied and credentialed requests too, as Chrome does.
        let extra = if cache_disabled {
            crate::http_cache::cache_disabled_headers(extra)
        } else {
            extra
        };
        let final_url: Option<String>;
        let (body, status, headers) = if post_body.is_none() {
            // GET navigations go through the HTTP cache (`WEBFOLD_HTTP_CACHE`), with this page's
            // `Network.setCacheDisabled` bypass.
            let landed = std::sync::Arc::new(std::sync::Mutex::new(None));
            let backend: std::sync::Arc<dyn crate::fetch::FetchBackend> =
                std::sync::Arc::new(NavigationFetch {
                    stealth: stealth.clone(),
                    bot_identity: self.bot_identity.clone(),
                    cookie: cookie.clone(),
                    landed: landed.clone(),
                });
            let backend = crate::http_cache::with_http_cache(backend, None);
            let options = crate::fetch::FetchOptions {
                user_agent: Some(ua.clone()),
                extra_headers: Some(extra.clone()),
                cache_disabled,
                ..Default::default()
            };
            let response = match navigation_deadline(
                self.navigation_timeout,
                backend.fetch(url, &options),
                url,
            )
            .await
            {
                Ok(result) => result?,
                Err(e) => return Err(e),
            };
            final_url = landed.lock().ok().and_then(|mut s| s.take());
            (response.body, response.status, response.headers)
        } else {
            let fetched = crate::headless::fetch_bytes_traced(
                url,
                &ua,
                None,
                &stealth,
                self.bot_identity.as_ref(),
                cookie.as_deref(),
                post_body,
                &extra,
            );
            let (body, status, headers, landed) =
                match navigation_deadline(self.navigation_timeout, fetched, url).await {
                    Ok(result) => result?,
                    Err(e) => return Err(e),
                };
            final_url = landed;
            (body, status, headers)
        };
        let Some((body, headers)) =
            self.capture_if_download(page_id, url, status, headers, body, download_attr)
        else {
            return Ok(String::new());
        };
        let (text, encoding) = crate::headless::decode_document(&headers, &body);
        let html = crate::headless::inject_stealth(text, &stealth);
        // The document commits where the redirects ended; relative links and cookies resolve there.
        let committed = final_url.as_deref().unwrap_or(url);
        self.install_document(page_id, committed, html, encoding, status, headers)
            .await
    }

    /// A download commits no document: when the response is one (`cdp_is_download`, on an engine
    /// that captures downloads), it is captured byte for byte for the CDP layer
    /// (`take_download`) and `None` is returned; otherwise the body and headers come back.
    fn capture_if_download(
        &mut self,
        page_id: u64,
        url: &str,
        status: u16,
        headers: Vec<(String, String)>,
        body: Vec<u8>,
        download_attr: Option<DownloadAttr>,
    ) -> Option<(Vec<u8>, Vec<(String, String)>)> {
        let has_download_attr = download_attr.is_some();
        let attr_honoured = download_attr.as_ref().is_some_and(|a| a.honoured);
        if !(self.capture_downloads
            && crate::html_extract::algebra::cdp_is_download(
                response_disposition_attachment(&headers),
                response_renderable(&headers),
                has_download_attr,
                attr_honoured,
            ))
        {
            return Some((body, headers));
        }
        // A non-empty `download` value names the file, as Chromium does; otherwise the
        // response's own name.
        let suggested_name = download_attr
            .map(|a| a.name)
            .filter(|n| !n.is_empty())
            .unwrap_or_else(|| suggested_file_name(url, &headers));
        if let Some(page) = self.pages.get_mut(&page_id) {
            page.hooks.download = Some(PendingDownload {
                url: url.to_string(),
                suggested_name,
                status,
                expected_bytes: content_length(&headers),
                headers,
                body,
            });
        }
        None
    }

    /// Receive a response obtained without a fetch (request interception,
    /// `Fetch.fulfillRequest`) as navigation `url` of page `page_id`: a download is captured and
    /// returned, exactly as for a fetched response; anything else is committed as the page's
    /// document (`commit_document`).
    pub async fn receive_response(
        &mut self,
        page_id: u64,
        url: &str,
        body: Vec<u8>,
        status: u16,
        headers: Vec<(String, String)>,
        download_attr: Option<DownloadAttr>,
    ) -> Result<Option<PendingDownload>, String> {
        match self.capture_if_download(page_id, url, status, headers, body, download_attr) {
            None => Ok(self.take_download(page_id)),
            Some((body, headers)) => {
                let (html, encoding) = crate::headless::decode_document(&headers, &body);
                self.install_document(page_id, url, html, encoding, status, headers)
                    .await?;
                Ok(None)
            }
        }
    }

    /// Install an already-obtained response as the page's document: build the DOM, run init
    /// scripts and the document's scripts, and return the extracted Markdown. Used by
    /// navigation after the fetch and by request interception (`Fetch.fulfillRequest`).
    pub async fn commit_document(
        &mut self,
        page_id: u64,
        url: &str,
        html: &str,
        status: u16,
        headers: Vec<(String, String)>,
    ) -> Result<String, String> {
        // `html` is text already: whatever it was decoded from, it is UTF-8 here
        self.install_document(
            page_id,
            url,
            html.to_string(),
            encoding_rs::UTF_8,
            status,
            headers,
        )
        .await
    }

    /// Fetch the text of every `<link rel="stylesheet">` in the installed document and store it on the
    /// document (`Document::linked_styles`), so layout, computed style and `document.styleSheets` all
    /// see it. A browser blocks scripts on a pending style sheet; this runs before the document's
    /// scripts are scheduled for the same reason. Each sheet is fetched under its own deadline and
    /// the whole pass under a document budget, so a server that never answers cannot hang the load.
    fn document_stylesheet_texts(&mut self, page_id: u64, url: &str) {
        // With scripting enabled a <noscript> subtree is a fallback, not rendered; without it, it is.
        let noscript_inert = !self
            .pages
            .get(&page_id)
            .is_some_and(|p| p.hooks.scripts_disabled());
        let links: Vec<(usize, crate::dom::LinkStyleMeta)> = self
            .with_document(page_id, |doc| {
                doc.elements
                    .iter()
                    .enumerate()
                    .filter(|(idx, _)| !doc.is_inert(*idx, noscript_inert))
                    .filter_map(|(idx, el)| el.style_sheet_link().map(|m| (idx, m)))
                    .collect()
            })
            .unwrap_or_default();
        let budget = std::time::Instant::now() + STYLE_DOCUMENT_BUDGET;
        for (idx, meta) in links {
            if std::time::Instant::now() >= budget {
                break;
            }
            let Some(target) = url::Url::parse(url)
                .ok()
                .and_then(|base| base.join(&meta.href).ok())
            else {
                continue;
            };
            if !matches!(target.scheme(), "http" | "https") {
                continue;
            }
            if let Some(css) = self.fetch_stylesheet(page_id, url, target.as_str(), budget) {
                self.with_document_mut(page_id, |doc| {
                    doc.linked_styles
                        .push((idx, crate::dom::LinkedStyle { css, meta }))
                });
            }
        }
    }

    /// Fetch one style sheet through the page's network context, returning its text. CSP is
    /// checked on every hop (a refusal is recorded and ends the fetch), a redirect is followed
    /// only after the next target passes the same checks, and the destination policy is applied
    /// on the real transport for a document that is not itself local. `budget` is the pass's
    /// deadline; one sheet may use at most [`STYLE_SHEET_TIMEOUT`] of it.
    pub(crate) fn fetch_stylesheet(
        &mut self,
        page_id: u64,
        page_url: &str,
        target: &str,
        budget: std::time::Instant,
    ) -> Option<String> {
        let deadline = (std::time::Instant::now() + STYLE_SHEET_TIMEOUT).min(budget);
        let mut current = target.to_string();
        for _ in 0..=STYLE_MAX_REDIRECTS {
            if std::time::Instant::now() >= deadline {
                return None;
            }
            if !self.csp_allows_external_style(page_id, &current) {
                return None;
            }
            // Only the real transport is held to the destination policy; an embedder-supplied
            // performer (`page_net`) is the embedder's own decision.
            if self.net.is_some() && !subresource_hop_allowed(page_url, &current) {
                return None;
            }
            let req = crate::cdp::SubReq {
                url: current.clone(),
                method: "GET".to_string(),
                headers: Vec::new(),
                body: None,
                credentials: crate::cdp::Credentials::Include,
                redirect: crate::cdp::RedirectMode::Manual,
                referrer: page_url.to_string(),
                resource_type: "Stylesheet",
            };
            let fetched = self.net_fetch_until(&req, deadline).ok()?;
            if matches!(fetched.status, 301 | 302 | 303 | 307 | 308) {
                let location = fetched
                    .headers
                    .iter()
                    .find(|(k, _)| k.eq_ignore_ascii_case("location"))
                    .map(|(_, v)| v.clone())?;
                let next = crate::cdp::resolve_url(&fetched.url, &location);
                if !(next.starts_with("http://") || next.starts_with("https://")) {
                    return None;
                }
                current = next;
                continue;
            }
            if fetched.status >= 400 || fetched.body.len() > MAX_STYLESHEET_BYTES {
                return None;
            }
            return Some(String::from_utf8_lossy(&fetched.body).into_owned());
        }
        None
    }

    /// The bytes for every subresource the screenshot painter can ask an `ImageSource` for:
    /// every `<img src>` and every `url()` in the document's author stylesheet and inline
    /// styles, resolved against the document base URL (the same resolution the layout does).
    /// Each is fetched once through the page's network context, under the same destination
    /// policy and a per-resource deadline. A failure is a missing image (the painter draws its
    /// deterministic placeholder), never a failed screenshot. `data:` URLs are skipped: the
    /// painter decodes them itself. Content-Security-Policy is not consulted here; the
    /// destination policy is.
    pub(crate) fn paint_images(&mut self, page_id: u64) -> crate::render::images::MemoryImages {
        let mut images = crate::render::images::MemoryImages::default();
        let Some((page_url, urls)) = self.with_document(page_id, |doc| {
            let base = doc.base_uri.clone();
            let mut urls = std::collections::BTreeSet::new();
            {
                let mut push = |raw: &str| {
                    let raw = raw.trim();
                    if raw.is_empty() || raw.starts_with('#') || raw.starts_with("data:") {
                        return;
                    }
                    let abs = crate::layout::resolve_url(&base, raw);
                    if abs.starts_with("http://") || abs.starts_with("https://") {
                        urls.insert(abs);
                    }
                };
                for el in &doc.elements {
                    if el.tag_name.eq_ignore_ascii_case("img") {
                        if let Some(src) = el.attr("src") {
                            push(src);
                        }
                    }
                    if let Some(st) = el.attr("style") {
                        scan_css_urls(st, &mut push);
                    }
                }
                let sheet = crate::layout::paint_stylesheet(doc);
                for rule in &sheet.rules {
                    for (_, v) in &rule.declarations {
                        scan_css_urls(v, &mut push);
                    }
                }
            }
            (base, urls.into_iter().collect::<Vec<String>>())
        }) else {
            return images;
        };
        let budget = std::time::Instant::now() + PAINT_DOCUMENT_BUDGET;
        let mut total = 0usize;
        for url in urls.into_iter().take(MAX_PAINT_RESOURCES) {
            if std::time::Instant::now() >= budget {
                break;
            }
            if let Some(bytes) = self.fetch_paint_resource(&page_url, &url, budget) {
                total = total.saturating_add(bytes.len());
                if total > MAX_PAINT_RESOURCE_BYTES {
                    break;
                }
                images.insert(&url, bytes);
            }
        }
        images
    }

    /// Fetch one paint subresource (an image), following redirects with every hop re-checked.
    /// Returns the body only for a 2xx/3xx-final response that fits the image size limit.
    fn fetch_paint_resource(
        &mut self,
        page_url: &str,
        target: &str,
        budget: std::time::Instant,
    ) -> Option<Vec<u8>> {
        let deadline = (std::time::Instant::now() + PAINT_RESOURCE_TIMEOUT).min(budget);
        let mut current = target.to_string();
        for _ in 0..=PAINT_MAX_REDIRECTS {
            if std::time::Instant::now() >= deadline {
                return None;
            }
            // Only the real transport is held to the destination policy; an embedder-supplied
            // performer (`page_net`) is the embedder's own decision.
            if self.net.is_some() && !subresource_hop_allowed(page_url, &current) {
                return None;
            }
            let req = crate::cdp::SubReq {
                url: current.clone(),
                method: "GET".to_string(),
                headers: Vec::new(),
                body: None,
                credentials: crate::cdp::Credentials::Include,
                redirect: crate::cdp::RedirectMode::Manual,
                referrer: page_url.to_string(),
                resource_type: "Image",
            };
            let fetched = self.net_fetch_until(&req, deadline).ok()?;
            if matches!(fetched.status, 301 | 302 | 303 | 307 | 308) {
                let location = fetched
                    .headers
                    .iter()
                    .find(|(k, _)| k.eq_ignore_ascii_case("location"))
                    .map(|(_, v)| v.clone())?;
                let next = crate::cdp::resolve_url(&fetched.url, &location);
                if !(next.starts_with("http://") || next.starts_with("https://")) {
                    return None;
                }
                current = next;
                continue;
            }
            if fetched.status >= 400 || fetched.body.len() > crate::render::images::MAX_IMAGE_BYTES
            {
                return None;
            }
            return Some(fetched.body);
        }
        None
    }

    /// The script texts a document runs, in document order. An external script is fetched through the connection's
    /// network context (and its cache) when the connection lent one; without one, or under an enforced Content-Security-
    /// Policy that refuses them, external scripts are not run.
    fn document_script_texts(
        &mut self,
        page_id: u64,
        url: &str,
        items: Vec<ScriptItem>,
        enforce: bool,
    ) -> (Vec<String>, Vec<Option<usize>>, Vec<ScriptKind>) {
        let mut texts = Vec::new();
        let mut elems = Vec::new();
        let mut kinds = Vec::new();
        let mut cursor = 0usize;
        for item in items {
            // the `<script>` element this item came from, found before the item can be dropped, so that
            // `document.currentScript` is the right element for the scripts that do run
            let elem = match &item {
                ScriptItem::Inline(text) => {
                    self.find_script_element(page_id, &mut cursor, text, None, false)
                }
                ScriptItem::ModuleInline(text) => {
                    self.find_script_element(page_id, &mut cursor, text, None, true)
                }
                ScriptItem::External(src, _) => {
                    self.find_script_element(page_id, &mut cursor, "", Some(src), false)
                }
                ScriptItem::ModuleExternal(src, _) => {
                    self.find_script_element(page_id, &mut cursor, "", Some(src), true)
                }
            };
            let before = texts.len();
            match item {
                ScriptItem::Inline(text) => {
                    texts.push(text);
                    kinds.push(ScriptKind::Classic);
                }
                ScriptItem::ModuleInline(text) => {
                    texts.push(text);
                    kinds.push(ScriptKind::ModuleInline);
                }
                ScriptItem::ModuleExternal(src, nonce) => {
                    // the interpreter fetches the module (and what it imports) itself, through the same network
                    // context and Content-Security-Policy as a classic external script
                    if self.net.is_none() {
                        continue;
                    }
                    let Some(target) = url::Url::parse(url)
                        .ok()
                        .and_then(|base| base.join(&src).ok())
                    else {
                        continue;
                    };
                    if !matches!(target.scheme(), "http" | "https") {
                        continue;
                    }
                    if enforce {
                        let refused = self.pages.get(&page_id).and_then(|p| {
                            crate::csp::check_external(
                                &p.csp,
                                target.as_str(),
                                url,
                                nonce.as_deref(),
                            )
                        });
                        if let Some(v) = refused {
                            if let Some(p) = self.pages.get_mut(&page_id) {
                                p.csp_violations.push(v);
                            }
                            continue;
                        }
                    }
                    let mut abs = target.to_string();
                    if let Some(i) = abs.find('#') {
                        abs.truncate(i);
                    }
                    texts.push(String::new());
                    kinds.push(ScriptKind::ModuleExternal(abs));
                }
                ScriptItem::External(src, nonce) => {
                    if self.net.is_none() {
                        continue;
                    }
                    let Some(target) = url::Url::parse(url)
                        .ok()
                        .and_then(|base| base.join(&src).ok())
                    else {
                        continue;
                    };
                    if !matches!(target.scheme(), "http" | "https") {
                        continue;
                    }
                    // the page's Content-Security-Policy decides whether this script may load at all
                    if enforce {
                        let refused = self.pages.get(&page_id).and_then(|p| {
                            crate::csp::check_external(
                                &p.csp,
                                target.as_str(),
                                url,
                                nonce.as_deref(),
                            )
                        });
                        if let Some(v) = refused {
                            if let Some(p) = self.pages.get_mut(&page_id) {
                                p.csp_violations.push(v);
                            }
                            continue;
                        }
                    }
                    let req = crate::cdp::SubReq {
                        url: target.to_string(),
                        method: "GET".to_string(),
                        headers: Vec::new(),
                        body: None,
                        credentials: crate::cdp::Credentials::Include,
                        redirect: crate::cdp::RedirectMode::Follow,
                        referrer: url.to_string(),
                        resource_type: "Script",
                    };
                    // the client's `Fetch` patterns want to see this request: it is held for them, and the script runs
                    // (as an async script) once they let it through
                    if self.net_intercepts(&req) {
                        if let Some(p) = self.pages.get_mut(&page_id) {
                            p.held_scripts.push(req.url.clone());
                        }
                        continue;
                    }
                    if let Ok(fetched) = self.net_fetch(&req) {
                        if fetched.status < 400 {
                            texts.push(String::from_utf8_lossy(&fetched.body).into_owned());
                            kinds.push(ScriptKind::Classic);
                        }
                    }
                }
            }
            if texts.len() > before {
                elems.push(elem);
            }
        }
        (texts, elems, kinds)
    }

    /// The arena index of the next classic `<script>` element at or after `*cursor` that matches: one whose `src`
    /// attribute is `src`, or (no `src`) whose trimmed text is `text`. `*cursor` moves past it, so equal scripts are
    /// matched in document order. `None` when there is no such element (an event handler attribute, say).
    pub(crate) fn find_script_element(
        &self,
        page_id: u64,
        cursor: &mut usize,
        text: &str,
        src: Option<&str>,
        module: bool,
    ) -> Option<usize> {
        let found = self.with_document(page_id, |d| {
            (*cursor..d.elements.len()).find(|&i| {
                let el = &d.elements[i];
                // the element of a classic script, or (`module`) of a module script; a data block is neither
                let ty = el.attr("type");
                if !el.tag_name.eq_ignore_ascii_case("script")
                    || (module && !module_script_type(ty.as_deref()))
                    || (!module && !classic_script_type(ty.as_deref()))
                {
                    return false;
                }
                match (src, el.attr("src").filter(|s| !s.trim().is_empty())) {
                    (Some(want), Some(have)) => have.trim() == want.trim(),
                    (None, None) => script_element_text(d, i).trim() == text.trim(),
                    _ => false,
                }
            })
        })??;
        *cursor = found + 1;
        Some(found)
    }

    async fn install_document(
        &mut self,
        page_id: u64,
        url: &str,
        html: String,
        encoding: &'static encoding_rs::Encoding,
        status: u16,
        headers: Vec<(String, String)>,
    ) -> Result<String, String> {
        let (mut doc, depth_exceeded) = crate::headless::build_document_for_scripts(&html, url);
        if depth_exceeded {
            return Err(format!(
                "HTML exceeds the maximum DOM nesting depth of {}",
                crate::headless::MAX_DOM_DEPTH
            ));
        }
        doc.character_set = encoding.name().to_string();
        self.drop_frames(page_id);
        let (items, enforce) = {
            let page = self.pages.get_mut(&page_id).ok_or("page not found")?;
            page.url = url.to_string();
            page.last_status = status;
            page.last_headers = headers;
            page.csp = page
                .last_headers
                .iter()
                .filter(|(k, _)| k.eq_ignore_ascii_case("content-security-policy"))
                .flat_map(|(_, v)| crate::csp::Policy::parse_header(v))
                .collect();
            page.csp_violations.clear();
            let new_origin = crate::syscall::url_to_origin(url);
            // Storage follows the origin: keep what the document we are leaving stored, load what the one we are
            // entering has (including what other pages of that origin stored since).
            if !page.origin.is_empty() {
                let leaving = std::mem::take(&mut page.local_storage);
                self.origin_storage
                    .insert(ctx_storage_key(&page.partition, &page.origin), leaving);
            }
            page.local_storage = self
                .origin_storage
                .get(&ctx_storage_key(&page.partition, &new_origin))
                .cloned()
                .unwrap_or_default();
            page.origin = new_origin;
            page_push_history(page, url);

            // Navigation replaces the document-scoped runtime. Reusing an event rotor from the
            // previous document would make a same-URL reload dispatch stale callbacks.
            page.event_rotors = apeiron::map::hashtrinity::Table::new();
            page.listener_count = 0;
            page.timer_rotors.clear();
            while page.event_rx.try_recv().is_ok() {}
            while page.timer_rx.try_recv().is_ok() {}
            page.hooks.reset_document();
            page.world = None;
            page.pending_scripts.clear();
            page.pending_script_elems.clear();
            page.pending_script_kinds.clear();
            page.held_scripts.clear();
            page.hooks.set_response_body(&html);

            // Install the bounded DOM tree; `document.characterSet` matches the decoded bytes.
            page.document = Some(doc);

            // `page`'s borrow ends here (NLL) — its last use is building the scripts list below,
            // which doesn't touch `page` — so `evaluate_once` can re-borrow `self.pages` per
            // script in the loop that follows.
            let enforce = !page.bypass_csp && !page.csp.is_empty();
            let policies = page.csp.clone();
            let mut refused = Vec::new();
            let items = scan_scripts_gated(&html, &mut |kind, nonce, body| {
                if !enforce {
                    return true;
                }
                match crate::csp::check_inline(&policies, kind, &crate::csp::Inline { nonce, body })
                {
                    Some(v) => {
                        refused.push(v);
                        false
                    }
                    None => true,
                }
            });
            page.csp_violations.extend(refused);
            (items, enforce)
        };

        // External stylesheets, before the document's scripts are scheduled (a browser blocks
        // script on a pending style sheet).
        self.document_stylesheet_texts(page_id, url);

        // Run each script through `evaluate_once` — the SAME per-statement lift→(DOM-syscall or
        // fold)→eval dispatch `evaluate_async`/`Runtime.evaluate` uses, rather than composing
        // the whole script into one folded term via `lift_js` and evaluating that as a unit.
        // That composed-term shape mattered: `lift_js` sequences multiple statements with a
        // SKI-combinator wrapper (`App(S, App(K, App(next, prev)))`), and a DOM syscall term
        // (e.g. a `document.cookie = …` write) buried inside that wrapper no longer matches
        // `eval_dom_term`'s pattern — so it silently fell through to `spectral_fold` (which has
        // no notion of DOM syscalls) and then the bare substrate `eval`, running the script
        // without error but never touching the DOM/cookie jar. `evaluate_once` doesn't have
        // this problem: it dispatches per statement, checking the DOM-syscall shape on each
        // statement's own (unwrapped) term before folding. This is exactly the case a
        // Cloudflare-style challenge script hits — its whole effect IS a DOM/cookie write.
        // Real browser semantics: if one script fails to parse or execute, log the error
        // and continue executing subsequent scripts on the page rather than aborting.
        let scripts = if self
            .pages
            .get(&page_id)
            .is_some_and(|p| p.hooks.scripts_disabled())
        {
            (Vec::new(), Vec::new(), Vec::new())
        } else {
            self.run_init_scripts(page_id)?;
            self.document_script_texts(page_id, url, items, enforce)
        };
        let (scripts, script_elems, script_kinds) = scripts;
        self.schedule_scripts(page_id, &scripts, &script_elems, &script_kinds);
        // A `<meta http-equiv=refresh>` with no delay navigates as soon as the document is in place, as Chromium does.
        let refresh = self
            .pages
            .get(&page_id)
            .and_then(|p| p.document.as_ref())
            .and_then(|d| crate::headless::meta_refresh(d, url));
        if let Some((_, target)) = refresh.filter(|(delay, _)| *delay == 0.0) {
            self.request_navigation(page_id, &target, true);
        }

        // Serialize mutated DOM only if scripts ran; else reuse original HTML to bypass DOM walk.
        let rendered_html = if !scripts.is_empty() {
            self.pages
                .get(&page_id)
                .and_then(|p| p.document.as_ref())
                .map(crate::dom::Document::serialize_html)
                .filter(|s| !s.is_empty())
                .unwrap_or(html)
        } else {
            html
        };
        if !self.markdown_on_load {
            return Ok(String::new());
        }
        let blocks = crate::to_blocks(&rendered_html, url);
        let (md, _, _) = crate::render(&blocks, None, 1);
        Ok(md)
    }

    /// Cookies accumulated on a page's substrate via `document.cookie` reads/writes during
    /// `goto_async`/`evaluate_async` (see `"document.cookie"` in `syscall_get`/`syscall_set`
    /// below) — what a caller needs after actually running a page's script, as opposed to just
    /// fetching its HTML. Returns an owned copy rather than `&Page`'s private `cookies` field
    /// directly, so callers outside this module don't need `Page` (or its private cookie map)
    /// exposed.
    pub fn page_cookies(&self, page_id: u64) -> Vec<(String, String)> {
        self.pages
            .get(&page_id)
            .map(|p| {
                p.cookies
                    .iter()
                    .map(|(k, v)| (k.clone(), v.clone()))
                    .collect()
            })
            .unwrap_or_default()
    }

    /// The raw `document.cookie` writes of page `page_id` since the last call, attributes
    /// included, in write order, each with the URL of the document that wrote it.
    pub fn take_page_cookie_writes(&mut self, page_id: u64) -> Vec<(String, String)> {
        self.pages
            .get_mut(&page_id)
            .map(|p| std::mem::take(&mut p.cookie_writes))
            .unwrap_or_default()
    }

    /// Evaluate a JavaScript expression on a page, going through the full lift→fold→eval pipeline.
    /// Variable declarations are evaluated individually to populate the substrate's locals store
    /// before the final expression runs.
    pub fn evaluate(&mut self, page_id: u64, js: &str) -> Result<Value, String> {
        if tokio::runtime::Handle::try_current().is_ok() {
            return Err(
                "cannot block inside a running Tokio runtime; use evaluate_async".to_string(),
            );
        }
        tokio::runtime::Builder::new_current_thread()
            .enable_io()
            .enable_time()
            .build()
            .map_err(|e| format!("tokio runtime: {e}"))?
            .block_on(self.evaluate_async(page_id, js))
    }

    /// Async evaluation over the Tokio substrate, including queued page timers/events.
    pub async fn evaluate_async(&mut self, page_id: u64, js: &str) -> Result<Value, String> {
        let value = self.evaluate_once(page_id, js)?;
        let page = self.pages.get_mut(&page_id).ok_or("page not found")?;
        pump_runtime_async(page).await?;
        Ok(value)
    }

    /// **Apply a lifted arrow/function to argument Values** — the closure completion. Bind the
    /// params (handling `{x}` destructure → project from the arg record) to local slots, lift
    /// the body with those names in scope, and evaluate. This is how Playwright's InjectedScript
    /// `(injected, {info}) => injected.querySelectorAll(info.parsed, document)…` runs through the
    /// one evaluator — `info`/`injected` are bound locals, member/call chains lift to `local:`
    /// paths the resolver projects (UniversalEncoding: a record is a Term, projection is access).
    pub async fn eval_arrow_async(
        &mut self,
        page_id: u64,
        src: &str,
        args: Vec<Value>,
    ) -> Result<Value, String> {
        use crate::lift::JsExpr;
        let mut params: Vec<String> = Vec::new();
        let mut body: Option<JsExpr> = None;
        for s in parse_js(src).map_err(|e| format!("parse error: {e}"))? {
            if let JsStmt::Expr(JsExpr::ArrowFunction { params: p, body: b }) = s {
                params = p;
                body = Some(*b);
                break;
            }
        }
        let body = match body {
            Some(b) => b,
            None => return self.evaluate_async(page_id, src).await, // not an arrow — plain eval
        };
        let page = self.pages.get_mut(&page_id).ok_or("page not found")?;
        let mut scope: apeiron::map::hashtrinity::Table<String, usize> =
            apeiron::map::hashtrinity::Table::new();
        let mut next = 0usize;
        for (i, p) in params.iter().enumerate() {
            let argv = args.get(i).cloned().unwrap_or(Value::Null);
            let pn = p.trim();
            if let Some(inner) = pn.strip_prefix('{').and_then(|s| s.strip_suffix('}')) {
                // `{ key, key:local }` destructure — bind the local name to arg.key.
                for f in inner.split(',') {
                    let (key, local) = match f.split_once(':') {
                        Some((k, l)) => (k.trim(), l.trim()),
                        None => (f.trim(), f.trim()),
                    };
                    let slot = next;
                    next += 1;
                    scope.put(local.to_string(), slot);
                    page.system.bind(slot, argv.project(key));
                }
            } else {
                let slot = next;
                next += 1;
                scope.put(pn.to_string(), slot);
                page.system.bind(slot, argv);
            }
        }
        // A block body runs statement-by-statement (bind `const`, return the result) — the
        // same loop `evaluate_once` uses, so inner `const elements = …` binds before
        // `return …`. A bare-expression body just evaluates.
        if let crate::lift::JsExpr::Block(stmts) = &body {
            let mut result = Value::Null;
            for stmt in stmts {
                match stmt {
                    JsStmt::Var { name, init } => {
                        let val = match init {
                            Some(e) => eval_arrow_value(page, &mut scope, &mut next, e)?,
                            None => Value::Null,
                        };
                        let slot = next;
                        next += 1;
                        scope.put(name.clone(), slot);
                        page.system.bind(slot, val);
                    }
                    JsStmt::Return(Some(e)) => {
                        return eval_return_value(page, &mut scope, &mut next, e)
                    }
                    JsStmt::Return(None) => return Ok(Value::Null),
                    JsStmt::Expr(e) => {
                        result = eval_arrow_value(page, &mut scope, &mut next, e)?;
                    }
                    _ => {} // If/For/While/Assign — not needed by the InjectedScript ops yet
                }
            }
            return Ok(result);
        }
        eval_arrow_value(page, &mut scope, &mut next, &body)
    }

    /// The CDP server runs this engine's page scripts in its own interpreter.
    pub fn set_defer_callbacks(&mut self, on: bool) {
        self.defer = on;
        for p in self.pages.values_mut() {
            p.defer = on;
        }
    }

    pub(crate) fn set_net_ctx(&mut self, ctx: Option<crate::cdp::NetCtx>) {
        self.net = ctx;
    }

    pub(crate) fn take_net_ctx(&mut self) -> Option<crate::cdp::NetCtx> {
        self.net.take()
    }

    /// Perform a request for page script; `Err` when the connection lent no network context.
    /// The client's `Fetch` patterns ask to see this page request before it is made.
    pub(crate) fn net_intercepts(&self, req: &crate::cdp::SubReq) -> bool {
        self.net.as_ref().is_some_and(|c| c.intercepts(req))
    }

    /// The client's `Fetch` patterns ask to see this request's response before the page does.
    pub(crate) fn net_intercepts_response(&self, req: &crate::cdp::SubReq) -> bool {
        self.net
            .as_ref()
            .is_some_and(|c| c.intercepts_response(req))
    }

    /// An HTTP authentication challenge is the client's to answer (`Fetch.enable` `handleAuthRequests`).
    pub(crate) fn net_handles_auth(&self) -> bool {
        self.net.as_ref().is_some_and(|c| c.handle_auth)
    }

    pub(crate) fn set_pause_hub(&mut self, hub: Option<std::sync::Arc<crate::cdp::Hub>>) {
        self.pause_hub = hub;
    }

    pub(crate) fn pause_hub(&self) -> Option<std::sync::Arc<crate::cdp::Hub>> {
        self.pause_hub.clone()
    }

    pub(crate) fn has_pause_hub(&self) -> bool {
        self.pause_hub.is_some()
    }

    /// The `Cookie` header a request to `url` would carry.
    pub(crate) fn net_cookie_header(&self, url: &str) -> Option<String> {
        self.net.as_ref().and_then(|c| c.cookie_header(url))
    }

    pub(crate) fn net_fetch(
        &mut self,
        req: &crate::cdp::SubReq,
    ) -> Result<crate::cdp::Fetched, String> {
        match self.net.as_mut() {
            Some(ctx) => ctx.fetch(req),
            None => match self.page_net.as_ref() {
                Some(hook) => hook.call(req),
                None => Err("net::ERR_INTERNET_DISCONNECTED".to_string()),
            },
        }
    }

    /// [`net_fetch`](Self::net_fetch) bounded by `deadline`: the transport request (redirects and
    /// body included) or the embedder's answer is abandoned when it passes, and the call fails
    /// with a network error instead of hanging.
    pub(crate) fn net_fetch_until(
        &mut self,
        req: &crate::cdp::SubReq,
        deadline: std::time::Instant,
    ) -> Result<crate::cdp::Fetched, String> {
        match self.net.as_mut() {
            Some(ctx) => ctx.fetch_until(req, deadline),
            None => match self.page_net.as_ref() {
                Some(hook) => hook.call_until(req, deadline),
                None => Err("net::ERR_INTERNET_DISCONNECTED".to_string()),
            },
        }
    }

    /// Install (or remove) the performer of page sub-requests for an engine with no network context.
    pub(crate) fn set_page_net(&mut self, hook: Option<crate::cdp::PageNet>) {
        self.page_net = hook;
    }

    /// The navigation or form submission a page script requested since the last take, if any.
    pub(crate) fn take_nav_request(&mut self, page_id: u64) -> Option<NavRequest> {
        self.pages
            .get_mut(&page_id)
            .and_then(|p| p.nav_request.take())
    }

    /// `history.pushState` and fragment changes: a new entry in the same document.
    pub(crate) fn push_same_document_entry(&mut self, page_id: u64, url: &str) {
        if let Some(p) = self.pages.get_mut(&page_id) {
            let keep = p.history_index.saturating_add(1);
            p.history.truncate(keep);
            p.history_same.truncate(keep);
            p.history_same.resize(p.history.len(), false);
            p.history.push(url.to_string());
            p.history_same.push(true);
            p.history_index = p.history.len() - 1;
            p.url = url.to_string();
            p.origin = crate::syscall::url_to_origin(url);
            p.sync_target();
        }
    }

    /// Move the history cursor to `entry` without loading anything (the caller loads the document).
    pub(crate) fn set_history_cursor(&mut self, page_id: u64, entry: usize) {
        if let Some(p) = self.pages.get_mut(&page_id) {
            if entry < p.history.len() {
                p.history_index = entry;
            }
        }
    }

    /// Traverse to `entry` if every step to it stays in one document; returns the URLs before and after.
    pub(crate) fn traverse_same_document(
        &mut self,
        page_id: u64,
        entry: usize,
    ) -> Option<(String, String)> {
        let p = self.pages.get_mut(&page_id)?;
        if entry >= p.history.len() || entry == p.history_index {
            return None;
        }
        p.history_same.resize(p.history.len(), false);
        let (lo, hi) = if entry < p.history_index {
            (entry + 1, p.history_index)
        } else {
            (p.history_index + 1, entry)
        };
        if !(lo..=hi).all(|i| p.history_same[i]) {
            return None;
        }
        let old = p.url.clone();
        p.history_index = entry;
        p.url = p.history[entry].clone();
        p.origin = crate::syscall::url_to_origin(&p.url);
        p.sync_target();
        Some((old, p.url.clone()))
    }

    pub(crate) fn history_position(&self, page_id: u64) -> (usize, usize) {
        self.pages
            .get(&page_id)
            .map_or((0, 1), |p| (p.history_index, p.history.len().max(1)))
    }

    pub(crate) fn history_len(&self, page_id: u64) -> usize {
        self.pages
            .get(&page_id)
            .map_or(1, |p| p.history.len().max(1))
    }

    /// `history.replaceState` / `location.replace` within the document: the current entry now names `url`.
    pub(crate) fn replace_history_entry(&mut self, page_id: u64, url: &str) {
        if let Some(p) = self.pages.get_mut(&page_id) {
            let at = p.history_index.min(p.history.len().saturating_sub(1));
            if p.history.is_empty() {
                p.history.push(url.to_string());
            } else {
                p.history[at] = url.to_string();
            }
            p.url = url.to_string();
            p.origin = crate::syscall::url_to_origin(url);
            p.sync_target();
        }
    }

    /// A page script asked to load `url`; the CDP server performs it once the script's call returns.
    pub(crate) fn request_navigation(&mut self, page_id: u64, url: &str, replace: bool) {
        if let Some(p) = self.pages.get_mut(&page_id) {
            p.nav_request = Some(NavRequest::Url(url.to_string(), replace));
            p.notes.push(PageNote::RequestedNavigation(
                url.to_string(),
                "scriptInitiated",
            ));
        }
    }

    /// A page script asked to submit `form` (see `NavRequest::Submit`); the CDP server sends it once the script's call returns.
    pub(crate) fn request_form_submit(
        &mut self,
        page_id: u64,
        form: usize,
        submitter: Option<usize>,
    ) {
        if let Some(p) = self.pages.get_mut(&page_id) {
            p.nav_request = Some(NavRequest::Submit(form, submitter));
        }
    }

    pub(crate) fn request_download(&mut self, page_id: u64, url: &str, name: &str) {
        if let Some(p) = self.pages.get_mut(&page_id) {
            p.nav_request = Some(NavRequest::Download(url.to_string(), name.to_string()));
        }
    }

    /// Record something for the CDP server to announce.
    pub(crate) fn note(&mut self, page_id: u64, n: PageNote) {
        if let Some(p) = self.pages.get_mut(&page_id) {
            p.notes.push(n);
        }
    }

    pub(crate) fn take_notes(&mut self, page_id: u64) -> Vec<PageNote> {
        self.pages
            .get_mut(&page_id)
            .map(|p| std::mem::take(&mut p.notes))
            .unwrap_or_default()
    }

    pub(crate) fn request_history_navigation(&mut self, page_id: u64, delta: i64) {
        if let Some(p) = self.pages.get_mut(&page_id) {
            p.nav_request = Some(NavRequest::History(delta));
        }
    }

    pub(crate) fn has_navigation_request(&self, page_id: u64) -> bool {
        self.pages
            .get(&page_id)
            .is_some_and(|p| p.nav_request.is_some())
    }

    pub(crate) fn take_navigation_request(&mut self, page_id: u64) -> Option<NavRequest> {
        self.pages.get_mut(&page_id)?.nav_request.take()
    }

    pub(crate) fn page_loading(&self, page_id: u64) -> bool {
        self.pages.get(&page_id).is_some_and(|p| p.loading)
    }

    /// Run the timers and events that have come due on `page_id` (what `evaluate_async` does after each script).
    pub(crate) fn drain_page_runtime(&mut self, page_id: u64) -> Result<(), String> {
        let page = self.pages.get_mut(&page_id).ok_or("page not found")?;
        drain_runtime(page)
    }

    pub(crate) fn evaluate_once(&mut self, page_id: u64, js: &str) -> Result<Value, String> {
        let page = self.pages.get_mut(&page_id).ok_or("page not found")?;
        if let Some(outcome) = cdp_hooks::playwright_controller_call(page, js) {
            return outcome;
        }

        let stmts = parse_js(js).map_err(|e| format!("parse error: {e}"))?;
        let mut scope = apeiron::map::hashtrinity::Table::new();
        let mut next_idx = 0;

        // If the *only* statement is `return …;` (followed by the parser's trailing
        // Expr(Null) for the semicolon), inline the lift+eval here so the return value
        // actually returns. The side-effect loop below would otherwise ignore the Return
        // (every arm falls into `_ => {}`), leaving the trailing Expr(Null) as the result.
        if stmts.len() == 2
            && matches!(&stmts[0], JsStmt::Return(Some(_)))
            && matches!(&stmts[1], JsStmt::Expr(JsExpr::Null))
        {
            let only = stmts[0].clone();
            if let JsStmt::Return(Some(e)) = only {
                return eval_return_value(page, &mut scope, &mut next_idx, &e);
            }
        }

        // Evaluate all but the last statement for side effects (var declarations populate locals)
        for stmt in &stmts[..stmts.len().saturating_sub(1)] {
            match stmt {
                JsStmt::Var { name, init } => {
                    let val = match init {
                        Some(e) => {
                            let term = lift_expression(e, &mut scope, &mut next_idx)
                                .map_err(|e| format!("lift var init: {e}"))?;
                            eval_page_term(page, &term)
                                .map_err(|e| format!("eval var init: {e}"))?
                        }
                        None => Value::Num(0),
                    };
                    let idx = next_idx;
                    next_idx += 1;
                    // A binding argument may send the initializer's literal instead of the bound
                    // value (`literal_local`); the record is valid while the slot keeps this binding.
                    let literal = match init {
                        Some(e) => literal_local(e, &scope),
                        None => Some(ArgNode::Undefined),
                    };
                    scope.put(name.clone(), idx);
                    page.system.bind(idx, val);
                    let token = page.system.local_token(idx);
                    page.hooks.set_local_literal(idx, token, literal);
                }
                JsStmt::Expr(e) => {
                    let term = lift_expression(e, &mut scope, &mut next_idx)
                        .map_err(|e| format!("lift stmt: {e}"))?;
                    eval_page_term(page, &term).map_err(|e| format!("eval stmt: {e}"))?;
                }
                _ => {}
            }
        }

        // Lift, fold, and eval the last statement as the result
        if let Some(last) = stmts.last() {
            let term = match last {
                JsStmt::Expr(e) => lift_expression(e, &mut scope, &mut next_idx),
                _ => lift_statement(last, &mut scope, &mut next_idx),
            }
            .map_err(|e| format!("lift error: {e}"))?;

            let cone_result = spectral_fold(&term);
            page.cone_stats = Some(cone_result.spectrum.clone());

            if let Some(v) = eval_dom_term(page, &term)? {
                return Ok(v);
            }

            let residual = &cone_result.residual;
            if *residual == Term::Num(0) {
                let collapsed = &cone_result.collapsed;
                if *collapsed != Term::Num(0) {
                    return eval_page_term(page, collapsed).map_err(|e| format!("eval error: {e}"));
                }
                return Ok(Value::Null);
            }

            return eval_page_term(page, residual).map_err(|e| format!("eval error: {e}"));
        }

        Ok(Value::Num(0))
    }

    /// Query a page's DOM via CSS selector, through the substrate.
    pub fn query(&self, page_id: u64, selector: &str) -> Option<String> {
        let page = self.pages.get(&page_id)?;
        let doc = page.document.as_ref()?;

        if let Some(id) = selector.strip_prefix('#') {
            return doc
                .get_element_by_id(id)
                .and_then(|idx| Some(doc.inner_text(idx)));
        }
        if let Some(class) = selector.strip_prefix('.') {
            if let Some(_root_el) = doc.document_element {
                let mut out = String::new();
                doc.walk_children(_root_el, &mut |_, el| {
                    if el.has_class(class) && out.is_empty() {
                        out = el.node.node_value.clone();
                    }
                });
                if !out.is_empty() {
                    return Some(out);
                }
            }
        }
        let tag = selector.trim();
        if !tag.contains(' ') && !tag.contains('.') && !tag.contains('#') {
            if let Some(_root_el) = doc.document_element {
                let ids = doc.get_elements_by_tag_name(tag);
                if let Some(&first) = ids.first() {
                    return Some(doc.inner_text(first));
                }
            }
        }
        None
    }

    /// Return the text of every node matching a CSS selector.  This is the structured-workflow
    /// read surface; it uses the same selector matcher as layout and CDP rather than a second
    /// parser.
    pub fn query_all_text(&self, page_id: u64, selector: &str) -> Vec<String> {
        let Some(doc) = self.pages.get(&page_id).and_then(|p| p.document.as_ref()) else {
            return Vec::new();
        };
        crate::css::select_all(doc, selector)
            .into_iter()
            .map(|idx| doc.inner_text(idx))
            .collect()
    }

    /// Return one optional attribute value per matching node. Missing attributes remain absent
    /// so structured extraction can distinguish them from an explicitly empty attribute.
    pub fn query_all_attr(&self, page_id: u64, selector: &str, attr: &str) -> Vec<Option<String>> {
        let Some(doc) = self.pages.get(&page_id).and_then(|p| p.document.as_ref()) else {
            return Vec::new();
        };
        crate::css::select_all(doc, selector)
            .into_iter()
            .map(|idx| {
                doc.elements
                    .get(idx)
                    .and_then(|e| e.attr(attr))
                    .map(str::to_string)
            })
            .collect()
    }

    /// Current rendered DOM text. This reads the live document after workflow actions rather
    /// than returning the pre-navigation extraction cache.
    pub fn page_text(&self, page_id: u64) -> Option<String> {
        let doc = self.pages.get(&page_id)?.document.as_ref()?;
        doc.document_element.map(|root| doc.inner_text(root))
    }

    /// Get the console output of a page (append-only log).
    pub fn console(&self, page_id: u64) -> Option<&[String]> {
        self.pages
            .get(&page_id)
            .map(|p| p.system.console.as_slice())
    }

    /// Get the spectral fold stats for a page (cone fraction, etc.).
    pub fn cone_stats(&self, page_id: u64) -> Option<&crate::fold::ConeSpectrum> {
        self.pages.get(&page_id)?.cone_stats.as_ref()
    }

    /// Block an origin at the engine level (presence set).
    pub fn block_origin(&mut self, origin: &str) {
        self.syscalls.block_origin(origin);
    }

    /// The items of page `page_id`'s `localStorage` (or `sessionStorage`), sorted by key.
    pub fn storage_items(&self, page_id: u64, local: bool) -> Vec<(String, String)> {
        let Some(p) = self.pages.get(&page_id) else {
            return Vec::new();
        };
        let map = if local {
            &p.local_storage
        } else {
            &p.session_storage
        };
        let mut items: Vec<(String, String)> =
            map.iter().map(|(k, v)| (k.clone(), v.clone())).collect();
        items.sort();
        items
    }

    /// Set (`Some`) or remove (`None`) one storage key; `None` with an empty key clears the area.
    pub fn storage_set(&mut self, page_id: u64, local: bool, key: &str, value: Option<&str>) {
        let Some(p) = self.pages.get_mut(&page_id) else {
            return;
        };
        let map = if local {
            &mut p.local_storage
        } else {
            &mut p.session_storage
        };
        match value {
            Some(v) => {
                map.insert(key.to_string(), v.to_string());
            }
            None if key.is_empty() => map.clear(),
            None => {
                map.remove(key);
            }
        }
        if local {
            // `localStorage` is one area per origin: every page (tab, frame) of the origin sees the write
            let origin = p.origin.clone();
            let partition = p.partition.clone();
            let area = p.local_storage.clone();
            if !origin.is_empty() && origin != "null" {
                for other in self
                    .pages
                    .values_mut()
                    .filter(|o| o.id != page_id && o.origin == origin && o.partition == partition)
                {
                    other.local_storage = area.clone();
                }
                self.origin_storage
                    .insert(ctx_storage_key(&partition, &origin), area);
            }
        }
    }

    /// Forget a page's navigation history except the current entry (`Page.resetNavigationHistory`).
    pub fn reset_history(&mut self, page_id: u64) {
        if let Some(p) = self.pages.get_mut(&page_id) {
            let cur = p
                .history
                .get(p.history_index)
                .cloned()
                .unwrap_or_else(|| p.url.clone());
            p.history = vec![cur];
            p.history_index = 0;
        }
    }

    /// An `about:srcdoc` frame takes its embedder's origin, and with it the origin's `localStorage`.
    pub fn inherit_origin(&mut self, child: u64, parent: u64) {
        let Some((origin, storage, part)) = self.pages.get(&parent).map(|p| {
            (
                p.origin.clone(),
                p.local_storage.clone(),
                p.partition.clone(),
            )
        }) else {
            return;
        };
        if let Some(c) = self.pages.get_mut(&child) {
            c.partition = part;
            c.origin = origin;
            c.local_storage = storage;
        }
    }

    /// Put page `page_id` in browser context `partition` (before it loads anything).
    pub fn set_partition(&mut self, page_id: u64, partition: &str) {
        if let Some(p) = self.pages.get_mut(&page_id) {
            p.partition = if partition == "default" {
                String::new()
            } else {
                partition.to_string()
            };
        }
    }

    /// The ids of every page of `origin` (frames included) other than `except`, ascending.
    pub fn pages_of_origin(&self, origin: &str, except: u64) -> Vec<u64> {
        let part = self
            .pages
            .get(&except)
            .map(|p| p.partition.clone())
            .unwrap_or_default();
        let mut ids: Vec<u64> = self
            .pages
            .iter()
            .filter(|(k, p)| **k != except && p.origin == origin && p.partition == part)
            .map(|(k, _)| *k)
            .collect();
        ids.sort_unstable();
        ids
    }

    /// The ids of the open pages, ascending.
    pub fn page_ids(&self) -> Vec<u64> {
        let mut ids: Vec<u64> = self
            .pages
            .iter()
            .filter(|(_, p)| p.frame_parent.is_none())
            .map(|(k, _)| *k)
            .collect();
        ids.sort_unstable();
        ids
    }

    /// Close a page and reclaim its substrate.
    pub fn close_page(&mut self, page_id: u64) {
        if let Some(p) = self.pages.remove(&page_id) {
            for (_, child) in p.frame_slots {
                self.close_page(child);
            }
        }
        self.frame_requests.retain(|(c, ..)| *c != page_id);
        self.inbox.retain(|(t, _)| *t != page_id);
    }

    // ───────────── frames ─────────────

    /// The page's document is being replaced: the documents of its iframes go with it.
    fn drop_frames(&mut self, page_id: u64) {
        let slots = self
            .pages
            .get_mut(&page_id)
            .map(|p| std::mem::take(&mut p.frame_slots))
            .unwrap_or_default();
        for (_, child) in slots {
            self.close_page(child);
        }
        self.frame_requests
            .retain(|(_, parent, _)| *parent != page_id);
    }

    /// The `<iframe>`/`<frame>` elements of page `page_id`'s document, in tree order.
    fn iframe_elements(&self, page_id: u64) -> Vec<usize> {
        let Some(doc) = self.pages.get(&page_id).and_then(|p| p.document.as_ref()) else {
            return Vec::new();
        };
        let mut out = Vec::new();
        // Nearly every page has no frame: one flat pass over the element table settles that, where walking the tree
        // costs a recursive visit of every element on each command (this runs before and after every one).
        let is_frame =
            |t: &str| t.eq_ignore_ascii_case("iframe") || t.eq_ignore_ascii_case("frame");
        if !doc.elements.iter().any(|e| is_frame(&e.tag_name)) {
            return out;
        }
        fn walk(d: &Document, el: usize, out: &mut Vec<usize>) {
            let Some(e) = d.elements.get(el) else { return };
            if e.tag_name.eq_ignore_ascii_case("iframe") || e.tag_name.eq_ignore_ascii_case("frame")
            {
                out.push(el);
            }
            for c in &e.node.children {
                if let ChildRef::Element(k) = c {
                    walk(d, *k, out);
                }
            }
        }
        if let Some(root) = doc.document_element {
            walk(doc, root, &mut out);
        }
        out
    }

    /// Bring the child pages of `page_id` in line with its document's `<iframe>`s: a page for each new iframe (queued to
    /// be loaded), none for iframes that left the document. Returns `(iframe element, child page)` in tree order.
    pub(crate) fn sync_frames(&mut self, page_id: u64) -> Vec<(usize, u64)> {
        if !self.pages.contains_key(&page_id) {
            return Vec::new();
        }
        let order = self.iframe_elements(page_id);
        let old = self
            .pages
            .get(&page_id)
            .map(|p| p.frame_slots.clone())
            .unwrap_or_default();
        // child frames keep the order they were created in (as `window.frames` does), whatever their place in the tree
        let mut slots: Vec<(usize, u64)> = Vec::new();
        for (el, child) in &old {
            if order.contains(el) {
                slots.push((*el, *child));
            } else {
                self.close_page(*child);
            }
        }
        for el in order {
            if slots.iter().any(|(e, _)| *e == el) {
                continue;
            } else {
                let child = self.new_page("about:blank");
                if let Some(c) = self.pages.get_mut(&child) {
                    c.frame_parent = Some((page_id, el));
                }
                self.frame_requests.push((child, page_id, el));
                slots.push((el, child));
            }
        }
        if let Some(p) = self.pages.get_mut(&page_id) {
            p.frame_slots = slots.clone();
        }
        slots
    }

    /// The child pages of `page_id` as last synced.
    pub(crate) fn frame_children(&self, page_id: u64) -> Vec<(usize, u64)> {
        self.pages
            .get(&page_id)
            .map(|p| p.frame_slots.clone())
            .unwrap_or_default()
    }

    pub(crate) fn frame_parent(&self, page_id: u64) -> Option<(u64, usize)> {
        self.pages.get(&page_id)?.frame_parent
    }

    /// The page at the top of the chain of frames `page_id` is in.
    pub(crate) fn frame_root(&self, page_id: u64) -> u64 {
        let mut cur = page_id;
        while let Some((p, _)) = self.frame_parent(cur) {
            cur = p;
        }
        cur
    }

    /// `page_id` and every page below it, parents before children.
    pub(crate) fn frame_subtree(&self, page_id: u64) -> Vec<u64> {
        let mut out = vec![page_id];
        let mut i = 0;
        while i < out.len() {
            let kids: Vec<u64> = self
                .frame_children(out[i])
                .into_iter()
                .map(|(_, c)| c)
                .collect();
            out.extend(kids);
            i += 1;
        }
        out
    }

    pub(crate) fn take_frame_requests(&mut self) -> Vec<(u64, u64, usize)> {
        std::mem::take(&mut self.frame_requests)
    }

    pub(crate) fn idb_data(&mut self) -> &mut crate::cdp::IdbData {
        &mut self.idb
    }

    pub(crate) fn queue_message(&mut self, target: u64, msg: crate::cdp::PendingMessage) {
        self.inbox.push((target, msg));
    }

    pub(crate) fn take_messages(&mut self) -> Vec<(u64, crate::cdp::PendingMessage)> {
        std::mem::take(&mut self.inbox)
    }

    /// Number of active pages.
    pub fn active_pages(&self) -> usize {
        self.pages.len()
    }

    /// Access a page's url (for CDP frame tree).
    pub fn page_url(&self, page_id: u64) -> Option<&str> {
        self.pages.get(&page_id).map(|p| p.url.as_str())
    }

    /// HTTP status retained by the most recent document navigation.
    pub fn page_status(&self, page_id: u64) -> Option<u16> {
        self.pages.get(&page_id).map(|p| p.last_status)
    }

    /// Response headers retained by the most recent document navigation.
    pub fn page_headers(&self, page_id: u64) -> Option<Vec<(String, String)>> {
        self.pages.get(&page_id).map(|p| p.last_headers.clone())
    }

    /// Access a page's DOM Document (for CDP DOM domain).
    pub fn page_document(&self, page_id: u64) -> Option<&Document> {
        self.pages.get(&page_id)?.document.as_ref()
    }

    /// Mutate a page's DOM Document: what a workflow's form-value action does (setting the value a form
    /// submission carries).
    pub fn page_document_mut(&mut self, page_id: u64) -> Option<&mut Document> {
        self.pages.get_mut(&page_id)?.document.as_mut()
    }

    /// Snapshot the page's same-tab navigation stack: `(entries, current_index)`.
    /// `entries[0]` is the first navigation; `current_index` is the live entry.
    /// `Page.getNavigationHistory` reads from here without holding mutable access to `self`.
    pub fn page_history(&self, page_id: u64) -> Option<(Vec<String>, usize)> {
        let p = self.pages.get(&page_id)?;
        Some((p.history.clone(), p.history_index))
    }

    /// Append a URL onto the same-tab navigation stack and move the cursor to it. Used by
    /// `Input.dispatchMouseEvent` after a click on an `<a>` so the click appears as a real
    /// navigation even if the subsequent fetch fails (Chromium commits the navigation
    /// before the response arrives). Idempotent: a duplicate trailing entry is not added.
    pub fn push_history_entry(&mut self, page_id: u64, url: &str) {
        if let Some(p) = self.pages.get_mut(&page_id) {
            if p.history.last().map(|u| u.as_str()) != Some(url) {
                p.history.push(url.to_string());
            }
            p.history_index = p.history.len().saturating_sub(1);
            p.url = url.to_string();
            p.origin = crate::syscall::url_to_origin(url);
            p.sync_target();
        }
    }

    /// Truncate the same-tab navigation stack to `entry_index + 1` and move the cursor
    /// back to that entry. Used by `Page.navigateToHistoryEntry` before re-navigating so
    /// the goto pipeline's `page_push_history` does not leave a trailing duplicate. Safe
    /// to call with any index — out-of-range is a no-op.
    pub fn truncate_history_at(&mut self, page_id: u64, entry_index: usize) {
        if let Some(p) = self.pages.get_mut(&page_id) {
            if entry_index < p.history.len() {
                p.history.truncate(entry_index + 1);
                p.history_index = entry_index;
            }
        }
    }

    /// Replay a same-tab navigation to `entry_index`. Drives `goto_async` (async), so the
    /// caller must be in an async context (the CDP handler awaits it; tests use
    /// `#[tokio::test]`).
    pub async fn goto_history_entry(
        &mut self,
        page_id: u64,
        entry_index: usize,
    ) -> Result<(), String> {
        let url = {
            let p = self.pages.get(&page_id).ok_or("page not found")?;
            p.history
                .get(entry_index)
                .ok_or("entry index out of range")?
                .clone()
        };
        self.goto_async(page_id, &url)
            .await
            .map_err(|e| format!("history navigation: {e}"))?;
        // `goto_async` calls `page_push_history`. If the entry at index `entry_index` had
        // already been pushed at truncate-time, the call will be a no-op; otherwise the
        // new URL will be appended. Either way, set `history_index` to `entry_index` so
        // the live entry is the one requested.
        if let Some(p) = self.pages.get_mut(&page_id) {
            if entry_index < p.history.len() {
                p.history_index = entry_index;
            }
        }
        Ok(())
    }

    /// Test-only navigation that does NOT fetch. Updates the URL and reuses the existing
    /// document so `goto_history_entry` can be verified without the network. Mirrors what
    /// the CDP handler does after a real fetch: history_index is moved to `entry_index`,
    /// and the page URL is updated.
    pub fn goto_history_entry_local(
        &mut self,
        page_id: u64,
        entry_index: usize,
    ) -> Result<(), String> {
        let page = self.pages.get_mut(&page_id).ok_or("page not found")?;
        let url = page
            .history
            .get(entry_index)
            .ok_or("entry index out of range")?
            .clone();
        page.url = url.clone();
        page.origin = crate::syscall::url_to_origin(&url);
        page.sync_target();
        page.history_index = entry_index;
        Ok(())
    }

    /// Find the `<a>` element (smallest rendered rect containing `(x, y)`) and return its
    /// `href` if the element or any of its `<a>` ancestors has one. `None` when no element
    /// covers the point or the element is not an anchor. Used by `Input.dispatchMouseEvent`
    /// (mousePressed+mouseReleased on `button=0`) to translate the CDP mouse-event stream
    /// into webfold's native link-navigation path.
    ///
    /// Per-click cost: this re-runs the full layout pass on the current document every time
    /// it is called. `layout_page_with_geometry` is O(N) over the DOM and allocates a fresh
    /// `Vec<ElementRect>` per call. Mouse events arrive as pairs (pressed + released), so a
    /// single `page.mouse.click()` costs two full layouts. This is acceptable for the
    /// ComputeSDK throughput loop (a 10-action sequence is < 10 clicks on a small fixture)
    /// and intentional — webfold has no incremental layout and the document is a single
    /// arena; re-laying-out the page is cheaper than tracking dirty subtrees through the
    /// DOM/syscall hot path. If a higher-volume driver is ever added, swap the call site
    /// for a cached `(document_id, rects)` pair stored on the page after the first layout.
    pub fn hit_test_anchor_href(&self, page_id: u64, x: i64, y: i64) -> Option<String> {
        let doc = self.pages.get(&page_id)?.document.as_ref()?;
        let (_, rects) =
            crate::layout::layout_page_with_geometry(doc, DEFAULT_VIEWPORT_W, DEFAULT_VIEWPORT_H);
        // Smallest rect first so a child is preferred over its parent when both cover the point.
        let mut hits: Vec<&crate::layout::ElementRect> = rects
            .iter()
            .filter(|r| x >= r.x && x <= r.x + r.w && y >= r.y && y <= r.y + r.h)
            .collect();
        hits.sort_by_key(|r| r.w * r.h);
        for r in &hits {
            // The hit-test target: walk from the smallest hit upward through its ancestors.
            if let Some(h) = walk_to_anchor_href(doc, r.el_idx) {
                return Some(h);
            }
        }
        // No hit returned an `<a>` href; the click landed on a non-link element.
        None
    }

    /// Set a page's HTML document in-memory (useful for testing or local extraction).
    /// Pushes the new URL onto the same-tab navigation stack, matching what
    /// `goto_async` does — so a CDP `Page.getNavigationHistory` query after a sequence of
    /// `set_page_html` calls sees the full stack. Forward history past the new entry is
    /// truncated (matches a real browser's behaviour on a fresh navigation).
    pub fn set_page_html(&mut self, page_id: u64, html: &str, url: &str) -> Result<(), String> {
        self.drop_frames(page_id);
        let page = self.pages.get_mut(&page_id).ok_or("page not found")?;
        page.url = url.to_string();
        page.origin = crate::syscall::url_to_origin(url);
        page.sync_target();
        let doc = crate::headless::build_document(html, url);
        page.document = Some(doc);
        page_push_history(page, url);
        Ok(())
    }

    /// Update a page's URL without rebuilding the document or pushing history. Used by
    /// the CDP `Page.navigate` handler to short-circuit local-only schemes
    /// (`about:blank`, the empty string) that the transport client rejects with
    /// "URL: no host". Does NOT touch history — the page is already at that URL
    /// (Chromium never adds an entry for a same-URL `about:blank` reload either).
    pub fn set_page_url(&mut self, page_id: u64, url: &str) -> Result<(), String> {
        let page = self.pages.get_mut(&page_id).ok_or("page not found")?;
        page.url = url.to_string();
        page.origin = crate::syscall::url_to_origin(url);
        page.sync_target();
        Ok(())
    }

    /// Register a WASM sandbox for a page — the isolated execution context hook.
    /// The module path is registered with the syscall table; actual instantiation
    /// happens at the one cut (`wasm.instantiate`) when the page invokes it.   CITATION-EXEMPT: the WebAssembly JS API, not a declaration
    pub fn wasm_sandbox(&mut self, page_id: u64, module: &str) -> Result<String, String> {
        let page = self.pages.get(&page_id).ok_or("page not found")?;
        let origin = page.origin.clone();
        let result = self
            .syscalls
            .invoke("wasm.instantiate", &[module.into()], &origin)?;
        self.syscalls
            .effects
            .push(crate::syscall::SyscallEffect::Wasm {
                module: module.to_string(),
                origin,
                action: "instantiate".to_string(),
            });
        Ok(result)
    }

    /// The coordinator outcome of the last page operation, or `None` before the
    /// page has been asked to execute anything.
    pub fn last_execution(&self, page_id: u64) -> Option<&ExecutionOutcome> {
        self.pages.get(&page_id)?.last_execution.as_ref()
    }

    /// Take the recorded coordinator outcome, leaving `None` until the next request.
    pub fn take_execution(&mut self, page_id: u64) -> Option<ExecutionOutcome> {
        self.pages.get_mut(&page_id)?.last_execution.take()
    }

    /// The effect log from the syscall table (append-only log).
    pub fn effect_log(&mut self) -> Vec<crate::syscall::SyscallEffect> {
        self.syscalls.drain_effects()
    }
}

/// Execute one requested page operation under the coordinator's plan and record its
/// outcome on the page. `applied` is `None` when the runtime has no implementation
/// for the request, which the coordinator turns into a named refusal; the request
/// itself is never run in that case.
fn execute_requested(
    page: &mut Page,
    operation: RuntimeOperation,
    applied: Option<Result<Value, String>>,
) -> Result<Value, String> {
    let support = match applied {
        Some(_) => ExecutionSupport::Supported,
        None => ExecutionSupport::Unsupported,
    };
    match select_execution(operation, support) {
        ExecutionPlan::Execute(_) => {
            let value = match applied {
                Some(value) => value?,
                None => Value::Null,
            };
            page.last_execution = Some(ExecutionOutcome::Executed { operation });
            Ok(value)
        }
        ExecutionPlan::Refuse { refusal, .. } => {
            page.last_execution = Some(ExecutionOutcome::Refused { operation, refusal });
            Ok(Value::Null)
        }
    }
}

const DOM_SEP: char = '\x1f';

fn eval_page_term(page: &mut Page, term: &Term) -> Result<Value, String> {
    if let Some(v) = eval_dom_term(page, term)? {
        return Ok(v);
    }
    let resolved = resolve_nested_dom_gets(page, term)?;
    page.system.eval(&resolved)
}

/// Replace every `DomGet` read nested inside a larger term (an operand of `+`, the argument of
/// `console.log`) with its current value, so the substrate sees literals. Only pure reads are
/// resolved here; calls and assignments keep their position and order.
fn resolve_nested_dom_gets(page: &mut Page, term: &Term) -> Result<Term, String> {
    let Term::App(f, x) = term else {
        return Ok(term.clone());
    };
    if let Some((PrimOp::DomGet, _)) = dom_prim_payload(term) {
        return Ok(match eval_dom_term(page, term)? {
            Some(Value::Null) | None => Term::Str(String::new()),
            Some(v) => v.into_term(),
        });
    }
    Ok(Term::App(
        Box::new(resolve_nested_dom_gets(page, f)?),
        Box::new(resolve_nested_dom_gets(page, x)?),
    ))
}

fn eval_dom_term(page: &mut Page, term: &Term) -> Result<Option<Value>, String> {
    let Some((op, payload)) = dom_prim_payload(term) else {
        return Ok(None);
    };
    let parts: Vec<&str> = payload.split(DOM_SEP).collect();
    let path = parts.first().copied().unwrap_or("");
    let call = split_call_parts(&parts[1..]);
    let args = call.args;
    let value = match op {
        PrimOp::DomGet => dom_get(page, path),
        PrimOp::DomSet => {
            // The structure of the assigned value (lift.rs `ARG_NODES_MARK`), which a global keeps.
            let node = call
                .nodes
                .and_then(|text| decode_args(text, 1))
                .and_then(|mut nodes| nodes.pop());
            dom_set(
                page,
                path,
                args.first().copied().unwrap_or(""),
                node.as_ref(),
            )
        }
        PrimOp::DomCall if call.kinds.contains('r') => refused_dom_call(page, path),
        PrimOp::DomCall => {
            // The structures of the arguments (lift.rs `ARG_NODES_MARK`) are what the binding
            // protocol evaluates; a payload without them keeps the text of each argument.
            let nodes = call
                .nodes
                .and_then(|text| decode_args(text, args.len()))
                .unwrap_or_default();
            page.hooks.set_call_args(call.kinds, nodes);
            let outcome = dom_call(page, path, args);
            page.hooks.set_call_args("", Vec::new());
            outcome
        }
        _ => Ok(Value::Null),
    }?;
    Ok(Some(value))
}

/// The parts of a DOM call after its path: the arguments, then (for a call lowered with
/// [`ARG_KINDS_MARK`] / [`ARG_NODES_MARK`]) the literal kinds and the argument structures.
struct CallParts<'a> {
    args: &'a [&'a str],
    kinds: &'a str,
    nodes: Option<&'a str>,
}

fn split_call_parts<'a>(parts: &'a [&'a str]) -> CallParts<'a> {
    let mut rest = parts;
    let mut nodes = None;
    if let Some((last, init)) = rest.split_last() {
        if let Some(text) = last.strip_prefix(ARG_NODES_MARK) {
            nodes = Some(text);
            rest = init;
        }
    }
    match rest.split_last() {
        Some((last, init)) if last.starts_with(ARG_KINDS_MARK) => CallParts {
            args: init,
            kinds: &last[ARG_KINDS_MARK.len_utf8()..],
            nodes,
        },
        _ => CallParts {
            args: rest,
            kinds: "",
            nodes,
        },
    }
}

/// A call whose arguments cannot be evaluated (lift.rs `binding_call_term`). A binding throws,
/// since its call has no value it could carry; any other bare name keeps the value its call always
/// had, its own name. Other paths are refused.
fn refused_dom_call(page: &mut Page, path: &str) -> Result<Value, String> {
    if cdp_hooks::binding_is_function(page, path) {
        return Err("TypeError: an argument of this call cannot be evaluated".to_string());
    }
    if path.contains(['.', '(', '[']) {
        return Err(format!("unsupported DOM call argument in {path}"));
    }
    Ok(Value::Str(path.to_string()))
}

fn dom_prim_payload(term: &Term) -> Option<(PrimOp, &str)> {
    match term {
        Term::App(f, x) => match (f.as_ref(), x.as_ref()) {
            (
                Term::Prim(op @ (PrimOp::DomGet | PrimOp::DomSet | PrimOp::DomCall)),
                Term::Str(s),
            ) => Some((*op, s.as_str())),
            _ => None,
        },
        _ => None,
    }
}

/// Split `target.last_segment` → `(target, last_segment)` for `defined_properties`
/// lookups. The defined-property registry stores entries keyed by
/// `(target_path, prop_name)` — `prop_name` is the LAST identifier after the last `.`
/// in the full property path. Used by `dom_get` to recognize `Object.defineProperty`
/// mutations.
fn split_path_property(path: &str) -> Option<(String, String)> {
    let idx = path.rfind('.')?;
    Some((path[..idx].to_string(), path[idx + 1..].to_string()))
}

fn dom_get(page: &mut Page, path: &str) -> Result<Value, String> {
    if let Some(target) = path.strip_prefix(TYPEOF_DOM_PREFIX) {
        return Ok(Value::Str(dom_typeof(page, target)?.to_string()));
    }
    if let Some(v) = location_dispatch(page, path, &[]) {
        return Ok(v);
    }
    if let Some(v) = storage_dispatch(page, path, &[]) {
        return Ok(v);
    }
    if let Some(v) = history_dispatch(page, path, &[]) {
        return Ok(v);
    }

    // `Object.defineProperty` mutations — stealth-injection sets `navigator.webdriver`,
    // `navigator.plugins`, `navigator.languages` etc. by calling defineProperty. If a
    // descriptor was registered, return its `value` (or undefined for getter-only).
    // `__null__` is the sentinel `dom_call` writes when the getter body was the JS literal
    // `undefined` — the runtime otherwise can't tell apart "value really is the empty
    // string" from "value is undefined" without a marker.
    if let Some((prop, key)) = split_path_property(path) {
        if let Some(entry) = page.defined_properties.get(&(prop.clone(), key.clone())) {
            return Ok(match &entry.value {
                None => Value::Null,
                Some(v) if v == "__null__" => Value::Null,
                Some(v) => Value::Str(v.clone()),
            });
        }
    }

    if let Some(v) = cdp_hooks::env_get(page, path) {
        return Ok(v);
    }

    match path {
        "document.title" => {
            return Ok(Value::Str(
                page.document
                    .as_ref()
                    .map(|d| d.title.clone())
                    .unwrap_or_default(),
            ))
        }
        "document.cookie" => return Ok(Value::Str(cookie_string(&page.cookies))),
        // What clients poll to know a page is ready, and the other document state a script reads.
        "document.readyState" => {
            return Ok(Value::Str(
                if page.loading {
                    "loading"
                } else if page.document.is_some() {
                    "complete"
                } else {
                    "uninitialized"
                }
                .to_string(),
            ))
        }
        "document.visibilityState" => return Ok(Value::Str("visible".to_string())),
        "document.hidden" => return Ok(Value::Bool(false)),
        "document.URL" | "document.documentURI" | "document.baseURI" => {
            return Ok(Value::Str(page.url.clone()))
        }
        "document.referrer" => return Ok(Value::Str(String::new())),
        "document.contentType" => return Ok(Value::Str("text/html".to_string())),
        "document.compatMode" => return Ok(Value::Str("CSS1Compat".to_string())),
        "document.domain" => {
            return Ok(Value::Str(
                page.url
                    .split_once("://")
                    .map(|(_, r)| {
                        r.split(['/', '?', '#', ':'])
                            .next()
                            .unwrap_or("")
                            .to_string()
                    })
                    .unwrap_or_default(),
            ))
        }
        "document.characterSet" | "document.charset" => {
            return Ok(Value::Str(
                page.document
                    .as_ref()
                    .map(|d| d.character_set.clone())
                    .unwrap_or_else(|| "UTF-8".to_string()),
            ));
        }
        "navigator.userAgent" => return Ok(Value::Str(page_user_agent(page))),
        "navigator.webdriver" => return Ok(Value::Null),
        "navigator.platform" => return Ok(Value::Str(page.stealth.platform.clone())),
        "navigator.languages" => return Ok(Value::Str("[\"en-US\",\"en\"]".to_string())),
        "navigator.plugins.length" => {
            return Ok(Value::Num(if page.stealth.is_enabled() { 3 } else { 0 }))
        }
        "screen.width" => return Ok(Value::Num(1920)),
        "screen.height" => return Ok(Value::Num(1080)),
        "screen.availHeight" => return Ok(Value::Num(1040)),
        "screen.availWidth" => return Ok(Value::Num(1920)),
        _ => {}
    }

    // querySelectorAll(sel).length / .item access — the DOM-Web select read. `.length` is
    // the count (preduce); `.item(i)`/`[i]` resolves to that node. ONE select primitive.
    if let Some(rest) = path.strip_prefix("document.querySelectorAll(") {
        if let Some(end) = rest.find(')') {
            let sel = &rest[..end];
            let field = rest[end + 1..].trim_start_matches('.');
            if let Some(doc) = page.document.as_ref() {
                let nodes = query_selector_all_idx(doc, sel);
                if field == "length" {
                    return Ok(Value::Num(nodes.len() as i64));
                }
                if let Some(i) = field
                    .strip_prefix("item(")
                    .and_then(|s| s.strip_suffix(')'))
                    .and_then(|s| s.trim().parse::<usize>().ok())
                {
                    return Ok(nodes
                        .get(i)
                        .map(|n| Value::Str(format!("node:{n}")))
                        .unwrap_or(Value::Null));
                }
            }
        }
    }

    // Member/index access on a bound record/list local — projection + indexing
    // (`info.parsed`, `elements.length`, `elements[0]`). GATED to Record/List locals, so
    // node-ref (`node:i`) locals fall through untouched (the DOM-mutation tests).
    if let Some(rest) = path.strip_prefix("local:") {
        let split = rest.find(['.', '[']).unwrap_or(rest.len());
        if let Ok(idx) = rest[..split].parse::<usize>() {
            if let Some(v) = page.system.get_local(idx).cloned() {
                if matches!(v, Value::Record(_) | Value::List(_)) {
                    return Ok(resolve_accessor(&v, &rest[split..]));
                }
            }
        }
    }

    if let Some((idx, field)) = resolve_dom_field(page, path) {
        if let Some(v) = cdp_hooks::element_prop(page, idx, field) {
            return Ok(v);
        }
        let doc = page.document.as_ref().unwrap();
        return match field {
            "" => Ok(Value::Str(format!("node:{idx}"))),
            "innerText" | "textContent" => Ok(Value::Str(element_text(doc, idx))),
            "innerHTML" => Ok(Value::Str(doc.inner_html(idx))),
            "id" => Ok(Value::Str(
                doc.elements
                    .get(idx)
                    .and_then(|e| e.id.clone())
                    .unwrap_or_default(),
            )),
            "className" => Ok(Value::Str(
                doc.elements
                    .get(idx)
                    .and_then(|e| e.attr("class").map(str::to_string))
                    .unwrap_or_default(),
            )),
            _ => Ok(Value::Str(
                doc.elements
                    .get(idx)
                    .and_then(|e| e.attr(field).map(str::to_string))
                    .unwrap_or_default(),
            )),
        };
    }

    if let Some(v) = cdp_hooks::global_get(page, path) {
        return Ok(v);
    }

    Ok(Value::Null)
}

/// `typeof <path>` at run time. A binding registered with `Runtime.addBinding` (or exposed
/// by Playwright) is a function; otherwise the type of what the path reads, where an unset
/// path (`Null`) is `undefined`.
fn dom_typeof(page: &mut Page, target: &str) -> Result<&'static str, String> {
    if cdp_hooks::binding_is_function(page, target) {
        return Ok("function");
    }
    // A free identifier that names no binding is typed as its lowering always typed it.
    if !target.contains(['.', '(', '[']) && !target.starts_with("local:") {
        return Ok("string");
    }
    Ok(match dom_get(page, target)? {
        Value::Num(_) => "number",
        Value::Bool(_) => "boolean",
        Value::Str(_) => "string",
        Value::Closure { .. } => "function",
        Value::Null => "undefined",
        Value::Record(_) | Value::List(_) | Value::Term(_) => "object",
    })
}

fn resolve_dom_val(page: &mut Page, value: &str) -> String {
    if let Some(pos) = value.find("navigator.") {
        let (prefix, prop) = (&value[..pos], &value[pos..]);
        let s = match dom_get(page, prop).unwrap_or(Value::Null) {
            Value::Str(s) => s,
            Value::Num(n) => n.to_string(),
            Value::Bool(b) => b.to_string(),
            _ => "undefined".to_string(),
        };
        format!("{prefix}{s}")
    } else {
        value.to_string()
    }
}

/// Route a property assignment through the coordinator: a field the runtime
/// implements is a named `dom_mutation`, and any other path is a named refusal
/// instead of a silent null.
fn dom_set(
    page: &mut Page,
    path: &str,
    value: &str,
    node: Option<&ArgNode>,
) -> Result<Value, String> {
    // A value that names a bound local (`el.textContent = event.key`, `el.title = name`) is the
    // local's current value, not the text "local:N".
    let resolved;
    let value = if value.starts_with("local:") {
        resolved = local_scalar(page, value).unwrap_or_default();
        resolved.as_str()
    } else {
        value
    };
    let applied = match cdp_hooks::global_set(page, path, value, node) {
        Ok(Some(v)) => Some(Ok(v)),
        Ok(None) => dom_set_field(page, path, value).map(Ok),
        Err(e) => Some(Err(e)),
    };
    execute_requested(page, RuntimeOperation::DomMutation, applied)
}

/// The scalar value of a `local:N[.field]` reference as text.
fn local_scalar(page: &Page, path: &str) -> Option<String> {
    let rest = path.strip_prefix("local:")?;
    let split = rest.find(['.', '[']).unwrap_or(rest.len());
    let local = page
        .system
        .get_local(rest[..split].parse::<usize>().ok()?)?;
    match resolve_accessor(local, &rest[split..]) {
        Value::Str(s) => Some(s),
        Value::Num(n) => Some(n.to_string()),
        Value::Bool(b) => Some(b.to_string()),
        _ => None,
    }
}

/// The assignment paths the runtime implements. `None` marks a path with no
/// implementation, which `dom_set` reports as a refusal.
fn dom_set_field(page: &mut Page, path: &str, value: &str) -> Option<Value> {
    if path == "document.title" {
        let title_val = resolve_dom_val(page, value);
        let url = page.url.clone();
        page.document
            .get_or_insert_with(|| crate::dom::Document::new(&url))
            .title = title_val.clone();
        return Some(Value::Str(title_val));
    }

    match path {
        "document.cookie" => {
            // The raw write is kept for the CDP layer, which applies the cookie rules to it.
            if page.cookie_writes.len() >= COOKIE_WRITE_CAP {
                page.cookie_writes.remove(0);
            }
            page.cookie_writes
                .push((page.url.clone(), value.to_string()));
            set_cookie_pair(&mut page.cookies, value);
            return Some(Value::Str(value.to_string()));
        }
        "location.href" | "window.location.href" => {
            navigate_to(page, value, false);
            return Some(Value::Str(page.url.clone()));
        }
        _ => {}
    }

    if let Some((idx, field)) = resolve_dom_field(page, path) {
        if let Some(doc) = page.document.as_mut() {
            match field {
                "innerText" | "textContent" => doc.set_text_content(idx, value),
                "innerHTML" => set_inner_html(doc, idx, value, &page.url),
                "id" => {
                    if let Some(el) = doc.elements.get_mut(idx) {
                        el.set_attr("id", value);
                        doc.id_map.put(value.to_string(), idx);
                    }
                }
                "className" => {
                    if let Some(el) = doc.elements.get_mut(idx) {
                        el.set_attr("class", value);
                        el.class_list.clear();
                        el.parse_class_attr();
                    }
                }
                attr if attr.starts_with("dataset.") => {
                    let key = attr.trim_start_matches("dataset.");
                    let attr = format!("data-{}", js_prop_to_attr(key));
                    if let Some(el) = doc.elements.get_mut(idx) {
                        el.set_attr(&attr, value);
                    }
                }
                attr => {
                    if let Some(el) = doc.elements.get_mut(idx) {
                        el.set_attr(attr, value);
                    }
                }
            }
        }
        return Some(Value::Str(value.to_string()));
    }

    None
}

/// Replace an element's children with a parsed HTML fragment.  The browser
/// substrate intentionally has no stringly DOM shortcut: fragments are parsed
/// into the same `Document` graph used by navigation, then cloned under the
/// target node so subsequent selector extraction sees the post-click state.
pub(crate) fn set_inner_html(doc: &mut Document, parent: usize, html: &str, base_url: &str) {
    let parsed = build_dom_tree(html, base_url);
    if let Some(target) = doc.elements.get_mut(parent) {
        target.node.children.clear();
        target.inner_html.clear();
    }
    let roots: Vec<usize> = parsed
        .elements
        .iter()
        .enumerate()
        .filter_map(|(idx, element)| element.node.parent.is_none().then_some(idx))
        .collect();
    for root in roots {
        clone_fragment_element(doc, &parsed, root, parent);
    }
}

/// Append the nodes `html` parses to under `parent`, text included; returns how many children `parent` had before.
pub(crate) fn append_html(doc: &mut Document, parent: usize, html: &str, base_url: &str) -> usize {
    // the fragment is parsed in the context of `parent`: inside an SVG or MathML element (not an integration point) the
    // markup is foreign content, so the wrapper is a foreign element too
    let wrapper = match doc.elements.get(parent) {
        Some(p)
            if !p.is_html()
                && !p.is_html_integration_point()
                && !p.is_mathml_text_integration_point() =>
        {
            if p.namespace_uri.as_deref() == Some(crate::dom::SVG_NS) {
                "svg"
            } else {
                "math"
            }
        }
        _ => "div",
    };
    let wrapped = format!("<{wrapper} id=\"__wf_frag\">{html}</{wrapper}>");
    let parsed = crate::headless::build_dom_tree_for_script_markup(&wrapped, base_url);
    let before = doc
        .elements
        .get(parent)
        .map_or(0, |e| e.node.children.len());
    let Some(root) = parsed
        .elements
        .iter()
        .position(|e| e.attr("id") == Some("__wf_frag"))
    else {
        return before;
    };
    for k in parsed.elements[root].node.children.clone() {
        match k {
            ChildRef::Element(c) => {
                clone_fragment_element(doc, &parsed, c, parent);
            }
            ChildRef::Text(t) => {
                if let Some(n) = parsed.nodes.get(t) {
                    let text = format!("{}{}{}", n.ws_lead, n.node_value, n.ws_trail);
                    let idx = doc.create_text_node(&text);
                    doc.nodes[idx].node_type = n.node_type;
                    doc.nodes[idx].node_name = n.node_name.clone();
                    doc.append_text_child(parent, idx);
                }
            }
        }
    }
    before
}

/// Replace element `idx` with the elements `html` parses to, in place (`DOM.setOuterHTML`). `false` when `idx` has no parent.
pub(crate) fn replace_with_html(
    doc: &mut Document,
    idx: usize,
    html: &str,
    base_url: &str,
) -> bool {
    let Some(parent) = doc.elements.get(idx).and_then(|e| e.node.parent) else {
        return false;
    };
    let parsed = crate::headless::build_dom_tree_for_script_markup(html, base_url);
    let roots: Vec<usize> = parsed
        .elements
        .iter()
        .enumerate()
        .filter_map(|(i, e)| e.node.parent.is_none().then_some(i))
        .collect();
    let before = doc.elements[parent].node.children.len();
    for root in roots {
        clone_fragment_element(doc, &parsed, root, parent);
    }
    let kids = &mut doc.elements[parent].node.children;
    let fresh = kids.split_off(before);
    match kids
        .iter()
        .position(|c| *c == crate::dom::ChildRef::Element(idx))
    {
        Some(pos) => {
            kids.remove(pos);
            for (n, c) in fresh.into_iter().enumerate() {
                kids.insert(pos + n, c);
            }
        }
        None => kids.extend(fresh),
    }
    if let Some(e) = doc.elements.get_mut(idx) {
        e.node.parent = None;
        e.node.connected = false;
    }
    true
}

pub(crate) fn clone_fragment_element(
    dst: &mut Document,
    src: &Document,
    src_idx: usize,
    parent: usize,
) -> usize {
    let source = &src.elements[src_idx];
    let new_idx = dst.create_element(&source.tag_name);
    dst.elements[new_idx].namespace_uri = source.namespace_uri.clone();
    dst.elements[new_idx].xml = source.xml;
    for (key, value) in source.attrs() {
        dst.elements[new_idx].set_attr(key, value);
    }
    dst.elements[new_idx].parse_class_attr();
    dst.append_child(parent, new_idx);
    let children = source.node.children.clone();
    for child in children {
        match child {
            ChildRef::Element(child_idx) => {
                clone_fragment_element(dst, src, child_idx, new_idx);
            }
            ChildRef::Text(text_idx) => {
                if let Some(text) = src.nodes.get(text_idx) {
                    let idx = dst.create_text_node(&format!(
                        "{}{}{}",
                        text.ws_lead, text.node_value, text.ws_trail
                    ));
                    dst.nodes[idx].node_type = text.node_type;
                    dst.nodes[idx].node_name = text.node_name.clone();
                    dst.append_text_child(new_idx, idx);
                }
            }
        }
    }
    new_idx
}

fn dom_call(page: &mut Page, path: &str, args: &[&str]) -> Result<Value, String> {
    // InjectedScript / DOM select: `<anything>.querySelectorAll(selector, root)` is the
    // DOM-Web select — resolve the selector (a literal, or the css inside a bound
    // `info.parsed` record) and return the matching node List. ONE select, any caller
    // (document or Playwright's `injected`).
    if path.ends_with("querySelectorAll") || path.contains(".querySelectorAll") {
        let css = args
            .first()
            .map(|a| resolve_css(page, a))
            .unwrap_or_default();
        let nodes = page
            .document
            .as_ref()
            .map(|d| query_selector_all_idx(d, &css))
            .unwrap_or_default();
        return Ok(Value::List(
            nodes
                .into_iter()
                .map(|n| Value::Str(format!("node:{n}")))
                .collect(),
        ));
    }
    // injected.eval(callbackText) — the universal lift, recursively: return the callback
    // function SOURCE as a value (a closure carrying its source), applied later by the caller
    // (Bridge: `eval` is an open boundary closed by `apply` to universalLift; translation IS
    // application). Scoped to a `local:` (injected) so it can't shadow other `.eval` paths.
    if path.starts_with("local:") && path.ends_with(".eval") {
        return Ok(Value::Str(
            args.first()
                .map(|a| resolve_str(page, a))
                .unwrap_or_default(),
        ));
    }
    // injected.querySelector(parsed, root, strict) — single-element resolve, scoped to the
    // injected local so it never shadows document.querySelector / node-ref paths.
    if path.starts_with("local:") && path.ends_with(".querySelector") {
        let css = args
            .first()
            .map(|a| resolve_css(page, a))
            .unwrap_or_default();
        let first = page
            .document
            .as_ref()
            .and_then(|d| query_selector_all_idx(d, &css).first().copied());
        return Ok(first
            .map(|n| Value::Str(format!("node:{n}")))
            .unwrap_or(Value::Null));
    }
    // InjectedScript bookkeeping methods — no-ops that return the input/empty.
    if path.contains("checkDeprecatedSelectorUsage") || path.contains("markTargetElements") {
        return Ok(Value::Null);
    }
    match path {
        "document.createElement" => {
            return Ok(document_create(
                page,
                NodeKind::Element,
                args.first().copied().unwrap_or("div"),
            ));
        }
        "document.createTextNode" => {
            return Ok(document_create(
                page,
                NodeKind::Text,
                args.first().copied().unwrap_or(""),
            ));
        }
        "document.getElementById" => {
            return Ok(document_query(
                page,
                QueryBy::Id,
                args.first().copied().unwrap_or(""),
            ));
        }
        "document.querySelector" => {
            return Ok(document_query(
                page,
                QueryBy::Selector,
                args.first().copied().unwrap_or(""),
            ));
        }
        _ => {}
    }

    if let Some(v) = storage_dispatch(page, path, args) {
        return Ok(v);
    }
    if let Some(v) = history_dispatch(page, path, args) {
        return Ok(v);
    }
    if let Some(v) = location_dispatch(page, path, args) {
        return Ok(v);
    }

    // The runtime's support set decides the plan: a node action mutates the page,
    // the remaining implemented paths invoke a page function, and a path with no
    // implementation is recorded as a named refusal instead of a bare null.
    let node_action = NODE_ACTIONS
        .iter()
        .find_map(|(suf, act)| path.strip_suffix(suf).map(|p| (p, *act)));
    let operation = if node_action.is_some() {
        RuntimeOperation::DomMutation
    } else {
        RuntimeOperation::DomInvocation
    };
    let applied = match node_action {
        Some((target_path, action)) => Some(node_action_dispatch(page, target_path, action, args)),
        None => dom_call_tail(page, path, args),
    };
    execute_requested(page, operation, applied)
}

/// The remaining call paths the runtime implements. `None` marks a path with no
/// implementation, which `dom_call` reports as a refusal.
fn dom_call_tail(page: &mut Page, path: &str, args: &[&str]) -> Option<Result<Value, String>> {
    match path {
        "Object.defineProperty" => Some(Ok(apply_define_property(page, args))),
        "document.hasFocus" => Some(Ok(Value::Bool(page.hooks.has_focus()))),
        "setTimeout" | "window.setTimeout" => {
            let callback = args.first().copied().unwrap_or("");
            let delay_ms = args.get(1).and_then(|s| s.parse::<u64>().ok()).unwrap_or(0);
            Some(set_timeout(page, callback, delay_ms))
        }
        "requestAnimationFrame" | "window.requestAnimationFrame" => {
            let callback = args.first().copied().unwrap_or("");
            Some(set_timeout(page, callback, 16))
        }
        "navigator.geolocation.getCurrentPosition" | "navigator.geolocation.watchPosition" => {
            Some(Ok(cdp_hooks::geolocation_call(page, args)))
        }
        "alert" | "window.alert" => Some(Ok(cdp_hooks::record_dialog(page, "alert", args))),
        "confirm" | "window.confirm" => Some(Ok(cdp_hooks::record_dialog(page, "confirm", args))),
        "prompt" | "window.prompt" => Some(Ok(cdp_hooks::record_dialog(page, "prompt", args))),
        "clearTimeout"
        | "window.clearTimeout"
        | "cancelAnimationFrame"
        | "window.cancelAnimationFrame" => {
            if let Some(id) = args.first().and_then(|s| resolve_timer_id(page, s)) {
                page.timer_rotors.remove(&id);
            }
            Some(Ok(Value::Null))
        }
        // A free identifier that names no binding keeps the value its call always had: the name
        // itself. Dotted paths with no implementation stay refusals.
        other => cdp_hooks::record_binding_call(page, other, args).or_else(|| {
            (!other.contains(['.', '(', '['])).then(|| Ok(Value::Str(other.to_string())))
        }),
    }
}

/// `Object.defineProperty(target, prop, descriptor)` — store the descriptor on the page.
fn apply_define_property(page: &mut Page, args: &[&str]) -> Value {
    let target = args.first().copied().unwrap_or("");
    let prop = args.get(1).copied().unwrap_or("");
    let descriptor = args.get(2).copied().unwrap_or("");
    if !target.is_empty() && !prop.is_empty() {
        let mut entry = PropertyDescriptor::default();
        // Parse `key:value, key:value` pairs from the descriptor. The descriptor
        // from the lift looks like `{get:Null}` or `{get:"Win32"}` — wrap-strip
        // before splitting because the leading `{` would otherwise bind to the first
        // `get` key (giving "{get" as key and "..." as value).
        let body = descriptor.trim();
        let body = body.strip_prefix('{').unwrap_or(body);
        let body = body.strip_suffix('}').unwrap_or(body);
        // Walk key:value pairs without splitting commas inside array/object literals.
        for key in ["get", "set", "value", "writable"] {
            let key_prefix = format!("{key}:");
            if let Some(start) = body.find(&key_prefix) {
                let v_start = start + key_prefix.len();
                // The value runs from v_start to the next known key prefix (or end).
                let mut v_end = body.len();
                for next in &["get:", "set:", "value:", "writable:"] {
                    if *next == key_prefix {
                        continue;
                    }
                    if let Some(p) = body[v_start..].find(next) {
                        let abs = v_start + p;
                        if abs < v_end {
                            v_end = abs;
                        }
                    }
                }
                let v = body[v_start..v_end].trim().to_string();
                match key {
                    "get" => entry.get_source = Some(v),
                    "set" => entry.set_source = Some(v),
                    "value" => entry.value = Some(v),
                    "writable" => entry.writable = matches!(v.as_str(), "true" | "1"),
                    _ => {}
                }
            }
        }
        // For the common stealth pattern `get: () => <literal>` — resolve the
        // literal eagerly so subsequent `navigator.webdriver` / `navigator.platform`
        // reads return a real value. The body string from the lift is the JS source
        // of the arrow's body expression. `js_expr_source` emits:
        //   - `Null` (the bare keyword for JsExpr::Null — `undefined` in arrow body)
        //   - `"Win32"` (a JSON-style string with surrounding quotes for Str literals)
        //   - `[a,b,c]` (array literals) and `{a:1,b:2}` (object literals)
        // Anything else (function calls, arithmetic) is left as a getter-only entry
        // whose reads return Null.
        if entry.get_source.is_some() && entry.value.is_none() {
            let body = entry.get_source.as_deref().unwrap_or("");
            let stripped = body.trim();
            if stripped == "Null" {
                entry.value = Some("__null__".to_string());
            } else if stripped.starts_with('"') && stripped.ends_with('"') && stripped.len() >= 2 {
                entry.value = Some(stripped[1..stripped.len() - 1].to_string());
            } else if stripped.starts_with('\'') && stripped.ends_with('\'') && stripped.len() >= 2
            {
                entry.value = Some(stripped[1..stripped.len() - 1].to_string());
            } else if stripped.starts_with('[') && stripped.ends_with(']') {
                entry.value = Some(stripped.to_string());
            } else if stripped.starts_with('{') && stripped.ends_with('}') {
                entry.value = Some(stripped.to_string());
            }
        }
        page.defined_properties
            .insert((target.to_string(), prop.to_string()), entry);
    }
    Value::Null
}

fn page_document_mut(page: &mut Page) -> &mut Document {
    let base = page.url.clone();
    page.document.get_or_insert_with(|| Document::new(&base))
}

fn storage_get(
    storage: &HashMap<String, String>, // LOOP-EXEMPT: .remove() needed
    key: Option<&str>,
) -> Value {
    key.and_then(|k| storage.get(k).cloned())
        .map(Value::Str)
        .unwrap_or(Value::Null)
}

fn storage_set(
    storage: &mut HashMap<String, String>, // LOOP-EXEMPT: .remove() needed
    args: &[&str],
) {
    if let Some(key) = args.first() {
        let value = args.get(1).copied().unwrap_or("");
        storage.insert((*key).to_string(), value.to_string());
    }
}

fn storage_key(
    storage: &HashMap<String, String>, // LOOP-EXEMPT: .keys() used
    idx: Option<&str>,
) -> Value {
    let Some(idx) = idx.and_then(|s| s.parse::<usize>().ok()) else {
        return Value::Null;
    };
    let mut keys = storage.keys().cloned().collect::<Vec<_>>();
    keys.sort();
    keys.get(idx)
        .cloned()
        .map(Value::Str)
        .unwrap_or(Value::Null)
}

/// The cookie jar. Same std type as [`StorageMap`] and exempt for the same reason (`iter`/`keys`
/// over a live map), but aliased separately so the name still says what it holds.
type CookieJar = HashMap<String, String>; // LOOP-EXEMPT: iter/keys

/// How many raw `document.cookie` writes a page keeps for the CDP layer before the oldest is dropped.
const COOKIE_WRITE_CAP: usize = 1000;

fn cookie_string(cookies: &CookieJar) -> String {
    let mut pairs = cookies
        .iter()
        .map(|(k, v)| format!("{k}={v}"))
        .collect::<Vec<_>>();
    pairs.sort();
    pairs.join("; ")
}

fn set_cookie_pair(
    cookies: &mut HashMap<String, String>, // LOOP-EXEMPT: .remove()
    raw: &str,
) {
    let Some(first) = raw.split(';').next() else {
        return;
    };
    let Some((key, value)) = first.split_once('=') else {
        return;
    };
    let key = key.trim();
    if key.is_empty() {
        return;
    }
    cookies.insert(key.to_string(), value.trim().to_string());
}

fn page_push_history(page: &mut Page, url: &str) {
    if page
        .history
        .get(page.history_index)
        .is_some_and(|current| current == url)
    {
        return;
    }
    let keep = page.history_index.saturating_add(1);
    page.history.truncate(keep);
    page.history.push(url.to_string());
    page.history_index = page.history.len().saturating_sub(1);
    page.history_same.truncate(keep);
    page.history_same.resize(page.history.len(), false);
}

fn page_replace_history(page: &mut Page, url: &str) {
    if page.history.is_empty() {
        page.history.push(url.to_string());
        page.history_index = 0;
    } else if let Some(current) = page.history.get_mut(page.history_index) {
        *current = url.to_string();
    }
}

fn history_delta(page: &mut Page, delta: isize) {
    let next = if delta.is_negative() {
        page.history_index.saturating_sub(delta.unsigned_abs())
    } else {
        page.history_index
            .saturating_add(delta as usize)
            .min(page.history.len().saturating_sub(1))
    };
    page.history_index = next;
    if let Some(url) = page.history.get(next).cloned() {
        page.url = url;
        page.origin = crate::syscall::url_to_origin(&page.url);
        page.sync_target();
    }
}

fn resolve_page_url(base: &str, value: &str) -> String {
    if value.starts_with("http://") || value.starts_with("https://") {
        return value.to_string();
    }
    let origin = crate::syscall::url_to_origin(base);
    if value.starts_with('/') {
        return format!("{origin}{value}");
    }
    let prefix = base.rsplit_once('/').map(|(p, _)| p).unwrap_or(base);
    format!("{prefix}/{value}")
}

fn location_pathname(url: &str) -> String {
    let without_scheme = url.split_once("://").map(|(_, rest)| rest).unwrap_or(url);
    let path = without_scheme
        .find('/')
        .map(|idx| &without_scheme[idx..])
        .unwrap_or("/");
    let path = path.split(['?', '#']).next().unwrap_or(path);
    if path.is_empty() {
        "/".to_string()
    } else {
        path.to_string()
    }
}

// ─────────────────────────────────────────────────────────────────────────────
// HOST DISPATCH — cancelling signals folded to one primitive per interface
// ─────────────────────────────────────────────────────────────────────────────

/// `Page`'s storage maps are std `HashMap`s (`.remove()`/`.clear()` on a live &mut), so the
/// alias carries the exemption on a line short enough that rustfmt cannot displace the marker —
/// the trailing comment on the old 98-char signature is exactly what the 2026-08-11 fmt sweep
/// pushed into the body, turning an annotated line back into a counted violation.
type StorageMap = HashMap<String, String>; // LOOP-EXEMPT: .remove()/.clear()

fn storage_target<'a>(page: &'a mut Page, path: &str) -> Option<&'a mut StorageMap> {
    if path.starts_with("localStorage") || path.starts_with("window.localStorage") {
        Some(&mut page.local_storage)
    } else if path.starts_with("sessionStorage") || path.starts_with("window.sessionStorage") {
        Some(&mut page.session_storage)
    } else {
        None
    }
}

fn storage_dispatch(page: &mut Page, path: &str, args: &[&str]) -> Option<Value> {
    let target = storage_target(page, path)?;
    let method = path.rsplit_once('.')?.1;
    Some(match method {
        "getItem" => storage_get(target, args.first().copied()),
        "setItem" => {
            storage_set(target, args);
            Value::Null
        }
        "removeItem" => {
            if let Some(key) = args.first() {
                target.remove(*key);
            }
            Value::Null
        }
        "clear" => {
            target.clear();
            Value::Null
        }
        "key" => storage_key(target, args.first().copied()),
        "length" => Value::Num(target.len() as i64),
        _ => return None,
    })
}

fn navigate_to(page: &mut Page, url: &str, replace: bool) {
    page.url = resolve_page_url(&page.url, url);
    page.origin = crate::syscall::url_to_origin(&page.url);
    page.sync_target();
    let current = page.url.clone();
    if replace {
        page_replace_history(page, &current);
    } else {
        page_push_history(page, &current);
    }
}

fn history_dispatch(page: &mut Page, path: &str, args: &[&str]) -> Option<Value> {
    if !path.starts_with("history") && !path.starts_with("window.history") {
        return None;
    }
    let method = path.rsplit_once('.')?.1;
    Some(match method {
        "length" => Value::Num(page.history.len() as i64),
        "state" => Value::Null,
        "back" => {
            history_delta(page, -1);
            Value::Null
        }
        "forward" => {
            history_delta(page, 1);
            Value::Null
        }
        "pushState" => {
            if let Some(url) = args.get(2).copied().filter(|u| !u.is_empty()) {
                navigate_to(page, url, false);
            }
            Value::Null
        }
        "replaceState" => {
            if let Some(url) = args.get(2).copied().filter(|u| !u.is_empty()) {
                navigate_to(page, url, true);
            }
            Value::Null
        }
        _ => return None,
    })
}

fn location_dispatch(page: &mut Page, path: &str, args: &[&str]) -> Option<Value> {
    if !path.starts_with("location") && !path.starts_with("window.location") {
        return None;
    }
    let method = path.rsplit_once('.')?.1;
    Some(match method {
        "href" => Value::Str(page.url.clone()),
        "pathname" => Value::Str(location_pathname(&page.url)),
        "origin" => Value::Str(crate::syscall::url_to_origin(&page.url)),
        "assign" => {
            navigate_to(page, args.first().copied().unwrap_or(""), false);
            Value::Null
        }
        "replace" => {
            navigate_to(page, args.first().copied().unwrap_or(""), true);
            Value::Null
        }
        _ => return None,
    })
}

#[derive(Clone, Copy)]
enum NodeKind {
    Element,
    Text,
}

impl NodeKind {
    fn prefix(self) -> &'static str {
        match self {
            NodeKind::Element => "node",
            NodeKind::Text => "text",
        }
    }
}

fn document_create(page: &mut Page, kind: NodeKind, arg: &str) -> Value {
    let doc = page_document_mut(page);
    let idx = match kind {
        NodeKind::Element => doc.create_element(arg),
        NodeKind::Text => doc.create_text_node(arg),
    };
    Value::Str(format!("{}:{idx}", kind.prefix()))
}

#[derive(Clone, Copy)]
enum QueryBy {
    Id,
    Selector,
}

fn document_query(page: &Page, by: QueryBy, selector: &str) -> Value {
    let Some(doc) = page.document.as_ref() else {
        return Value::Null;
    };
    let idx = match by {
        QueryBy::Id => doc.get_element_by_id(selector),
        QueryBy::Selector => query_selector_idx(doc, selector),
    };
    idx.map(|i| Value::Str(format!("node:{i}")))
        .unwrap_or(Value::Null)
}

#[derive(Clone, Copy)]
enum NodeAction {
    GetAttr,
    SetAttr,
    AppendChild,
    RemoveChild,
    ClassListAdd,
    ClassListRemove,
    ClassListContains,
    AddEventListener,
    DispatchEvent,
    Click,
    Focus,
    Blur,
}

const NODE_ACTIONS: &[(&str, NodeAction)] = &[
    (".getAttribute", NodeAction::GetAttr),
    (".setAttribute", NodeAction::SetAttr),
    (".appendChild", NodeAction::AppendChild),
    (".removeChild", NodeAction::RemoveChild),
    (".classList.add", NodeAction::ClassListAdd),
    (".classList.remove", NodeAction::ClassListRemove),
    (".classList.contains", NodeAction::ClassListContains),
    (".addEventListener", NodeAction::AddEventListener),
    (".dispatchEvent", NodeAction::DispatchEvent),
    (".click", NodeAction::Click),
    (".focus", NodeAction::Focus),
    (".blur", NodeAction::Blur),
];

fn node_action_dispatch(
    page: &mut Page,
    target_path: &str,
    action: NodeAction,
    args: &[&str],
) -> Result<Value, String> {
    match action {
        NodeAction::GetAttr => {
            let Some((idx, _)) = resolve_dom_field(page, target_path) else {
                return Ok(Value::Null);
            };
            let attr = args.first().copied().unwrap_or("");
            let Some(doc) = page.document.as_ref() else {
                return Ok(Value::Null);
            };
            Ok(Value::Str(
                doc.elements
                    .get(idx)
                    .and_then(|e| e.attr(attr).map(str::to_string))
                    .unwrap_or_default(),
            ))
        }
        NodeAction::SetAttr => {
            let attr = args.first().copied().unwrap_or("");
            let value = args.get(1).copied().unwrap_or("");
            let set_path = format!("{target_path}.{attr}");
            dom_set(page, &set_path, value, None)
        }
        NodeAction::AppendChild => {
            let Some((parent, _)) = resolve_dom_field(page, target_path) else {
                return Ok(Value::Null);
            };
            let Some(child) = args.first().and_then(|arg| resolve_dom_ref(page, arg)) else {
                return Ok(Value::Null);
            };
            if let Some(doc) = page.document.as_mut() {
                match child {
                    ChildRef::Element(idx) => doc.append_child(parent, idx),
                    ChildRef::Text(idx) => doc.append_text_child(parent, idx),
                }
            }
            Ok(dom_ref_value(child))
        }
        NodeAction::RemoveChild => {
            let Some((parent, _)) = resolve_dom_field(page, target_path) else {
                return Ok(Value::Null);
            };
            let Some(child) = args.first().and_then(|arg| resolve_dom_ref(page, arg)) else {
                return Ok(Value::Null);
            };
            let removed =
                if let (Some(doc), ChildRef::Element(idx)) = (page.document.as_mut(), child) {
                    doc.remove_child(parent, idx)
                } else {
                    false
                };
            Ok(Value::Bool(removed))
        }
        NodeAction::ClassListAdd => {
            let class = args.first().copied().unwrap_or("");
            class_list_update(page, target_path, class, ClassListOp::Add)
        }
        NodeAction::ClassListRemove => {
            let class = args.first().copied().unwrap_or("");
            class_list_update(page, target_path, class, ClassListOp::Remove)
        }
        NodeAction::ClassListContains => {
            let class = args.first().copied().unwrap_or("");
            class_list_update(page, target_path, class, ClassListOp::Contains)
        }
        NodeAction::AddEventListener => {
            let event = args.first().copied().unwrap_or("");
            let callback = args.get(1).copied().unwrap_or("");
            add_event_listener(page, target_path, event, callback)
        }
        NodeAction::DispatchEvent => {
            let event = args.first().copied().unwrap_or("");
            dispatch_event(page, target_path, event)?;
            Ok(Value::Bool(true))
        }
        NodeAction::Click => {
            dispatch_event(page, target_path, "click")?;
            Ok(Value::Null)
        }
        NodeAction::Focus => {
            if let Some((idx, _)) = resolve_dom_field(page, target_path) {
                cdp_hooks::focus_node(page, idx)?;
            }
            Ok(Value::Null)
        }
        NodeAction::Blur => {
            if let Some((idx, _)) = resolve_dom_field(page, target_path) {
                cdp_hooks::blur_node(page, idx)?;
            }
            Ok(Value::Null)
        }
    }
}

fn dom_ref_value(child: ChildRef) -> Value {
    match child {
        ChildRef::Element(idx) => Value::Str(format!("node:{idx}")),
        ChildRef::Text(idx) => Value::Str(format!("text:{idx}")),
    }
}

fn resolve_dom_ref(page: &Page, raw: &str) -> Option<ChildRef> {
    let value = resolve_arg_value(page, raw);
    if let Some(idx) = value.strip_prefix("node:").and_then(|s| s.parse().ok()) {
        return Some(ChildRef::Element(idx));
    }
    if let Some(idx) = value.strip_prefix("text:").and_then(|s| s.parse().ok()) {
        return Some(ChildRef::Text(idx));
    }
    None
}

fn resolve_arg_value(page: &Page, raw: &str) -> String {
    if let Some(idx) = raw
        .strip_prefix("local:")
        .and_then(|s| s.parse::<usize>().ok())
    {
        return match page.system.get_local(idx) {
            Some(Value::Str(s)) => s.clone(),
            Some(Value::Num(n)) => n.to_string(),
            Some(Value::Bool(b)) => b.to_string(),
            _ => String::new(),
        };
    }
    raw.to_string()
}

fn resolve_timer_id(page: &Page, raw: &str) -> Option<u64> {
    resolve_arg_value(page, raw).parse::<u64>().ok()
}

fn js_prop_to_attr(prop: &str) -> String {
    let mut out = String::new();
    for c in prop.chars() {
        if c.is_ascii_uppercase() {
            out.push('-');
            out.push(c.to_ascii_lowercase());
        } else {
            out.push(c);
        }
    }
    out
}

enum ClassListOp {
    Add,
    Remove,
    Contains,
}

fn class_list_update(
    page: &mut Page,
    target_path: &str,
    class: &str,
    op: ClassListOp,
) -> Result<Value, String> {
    let Some((idx, _)) = resolve_dom_field(page, target_path) else {
        return Ok(Value::Null);
    };
    let Some(doc) = page.document.as_mut() else {
        return Ok(Value::Null);
    };
    let Some(el) = doc.elements.get_mut(idx) else {
        return Ok(Value::Null);
    };
    match op {
        ClassListOp::Add => {
            el.add_class(class);
            let mut classes = el
                .attr("class")
                .unwrap_or("")
                .split_whitespace()
                .map(str::to_string)
                .collect::<Vec<_>>();
            if !classes.iter().any(|c| c == class) {
                classes.push(class.to_string());
            }
            el.set_attr("class", &classes.join(" "));
            Ok(Value::Null)
        }
        ClassListOp::Remove => {
            el.remove_class(class);
            let classes = el
                .attr("class")
                .unwrap_or("")
                .split_whitespace()
                .filter(|c| *c != class)
                .collect::<Vec<_>>()
                .join(" ");
            el.set_attr("class", &classes);
            Ok(Value::Null)
        }
        ClassListOp::Contains => Ok(Value::Bool(el.has_class(class))),
    }
}

fn add_event_listener(
    page: &mut Page,
    target_path: &str,
    event: &str,
    callback: &str,
) -> Result<Value, String> {
    let target = event_target_id(page, target_path);
    let key = event_key(&target, event);
    if !callback.trim().is_empty() {
        page.listener_count += 1;
    }
    page.event_rotors
        .insert_with(key, callback.to_string(), |new, mut old| {
            if !old.is_empty() && !new.is_empty() {
                old.push('\x1e');
            }
            old.push_str(&new);
            old
        });
    Ok(Value::Null)
}

fn dispatch_event(page: &mut Page, target_path: &str, event: &str) -> Result<(), String> {
    let target = event_target_id(page, target_path);
    let _ = page.event_tx.send(PageEvent {
        target,
        event: event.to_string(),
    });

    drain_runtime(page)
}

fn set_timeout(page: &mut Page, callback: &str, delay_ms: u64) -> Result<Value, String> {
    let id = page.next_timer_id;
    page.next_timer_id = page.next_timer_id.wrapping_add(1).max(1);
    page.timer_rotors.insert(id, callback.to_string());
    let tx = page.timer_tx.clone();

    if tokio::runtime::Handle::try_current().is_ok() {
        tokio::spawn(async move {
            if delay_ms > 0 {
                time::sleep(time::Duration::from_millis(delay_ms)).await;
            }
            let _ = tx.send(TimerEvent { id });
        });
    } else {
        let _ = tx.send(TimerEvent { id });
    }

    Ok(Value::Num(id as i64))
}

fn drain_runtime(page: &mut Page) -> Result<(), String> {
    while let Ok(ev) = page.event_rx.try_recv() {
        run_page_event(page, ev)?;
    }
    while let Ok(timer) = page.timer_rx.try_recv() {
        run_timer_event(page, timer)?;
    }
    Ok(())
}

async fn pump_runtime_async(page: &mut Page) -> Result<(), String> {
    drain_runtime(page)?;

    let deadline = time::sleep(time::Duration::from_millis(250));
    tokio::pin!(deadline);

    while !page.timer_rotors.is_empty() {
        tokio::select! {
            _ = &mut deadline => break,
            maybe_event = page.event_rx.recv() => {
                let Some(ev) = maybe_event else { break };
                run_page_event(page, ev)?;
                drain_runtime(page)?;
            }
            maybe_timer = page.timer_rx.recv() => {
                let Some(timer) = maybe_timer else { break };
                run_timer_event(page, timer)?;
                drain_runtime(page)?;
            }
        }
    }

    Ok(())
}

fn run_page_event(page: &mut Page, ev: PageEvent) -> Result<(), String> {
    if page.hooks.scripts_disabled() {
        return Ok(());
    }
    if !page.defer {
        run_inline_event(page, &ev.target, &ev.event)?;
    }
    if let Some(rotor) = page
        .event_rotors
        .get(&event_key(&ev.target, &ev.event))
        .cloned()
    {
        for callback in rotor.split('\x1e').filter(|s| !s.trim().is_empty()) {
            run_event_script(page, callback)?;
        }
    }
    Ok(())
}

fn run_timer_event(page: &mut Page, timer: TimerEvent) -> Result<(), String> {
    if page.hooks.scripts_disabled() {
        return Ok(());
    }
    if let Some(callback) = page.timer_rotors.remove(&timer.id) {
        run_event_script(page, &callback)?;
    }
    Ok(())
}

fn run_inline_event(page: &mut Page, target: &str, event: &str) -> Result<(), String> {
    let attr = format!("on{event}");
    let Some(idx) = target
        .strip_prefix("node:")
        .and_then(|s| s.parse::<usize>().ok())
    else {
        return Ok(());
    };
    let script = page
        .document
        .as_ref()
        .and_then(|doc| doc.elements.get(idx))
        .and_then(|el| el.attr(&attr))
        .map(str::to_string);
    if let Some(script) = script {
        run_event_script(page, &script)?;
    }
    Ok(())
}

fn run_event_script(page: &mut Page, js: &str) -> Result<Value, String> {
    let (params, js) = cdp_hooks::split_callback_params(js);
    let stmts = parse_js(js).map_err(|e| format!("parse event: {e}"))?;
    let mut scope = apeiron::map::hashtrinity::Table::new();
    let mut next_idx = 0;
    // While an event is being dispatched, `event` (and the listener's first parameter) is the
    // event object, a record of its fields.
    if let Some(fields) = page.hooks.current_event().cloned() {
        scope.put("event".to_string(), 0);
        if let Some(first) = params.first() {
            scope.put(first.clone(), 0);
        }
        page.system.bind(0, Value::Record(fields));
        next_idx = 1;
    }
    let mut out = Value::Null;
    for stmt in &stmts {
        let term = match stmt {
            JsStmt::Expr(e) => lift_expression(e, &mut scope, &mut next_idx),
            _ => lift_statement(stmt, &mut scope, &mut next_idx),
        }
        .map_err(|e| format!("lift event: {e}"))?;
        out = eval_page_term(page, &term).map_err(|e| format!("eval event: {e}"))?;
    }
    Ok(out)
}

fn event_target_id(page: &Page, target_path: &str) -> String {
    if let Some((idx, _)) = resolve_dom_field(page, target_path) {
        format!("node:{idx}")
    } else if target_path == "document" || target_path == "window" {
        target_path.to_string()
    } else {
        target_path.to_string()
    }
}

fn event_key(target: &str, event: &str) -> String {
    format!("{target}\x1f{event}")
}

fn page_user_agent(page: &Page) -> String {
    if let Some(ua) = page.hooks.ua_override() {
        return ua.to_string();
    }
    if page.stealth.is_enabled() {
        page.stealth.user_agent()
    } else {
        concat!("webfold/", env!("CARGO_PKG_VERSION")).to_string()
    }
}

fn resolve_dom_field<'a>(page: &Page, path: &'a str) -> Option<(usize, &'a str)> {
    let doc = page.document.as_ref()?;
    if let Some(rest) = path.strip_prefix("local:") {
        let (local, field) = rest.split_once('.').unwrap_or((rest, ""));
        let idx = local.parse::<usize>().ok()?;
        let value = page.system.get_local(idx)?;
        if let Value::Str(raw) = value {
            if let Some(node) = raw.strip_prefix("node:").and_then(|s| s.parse().ok()) {
                return Some((node, field));
            }
        }
    }
    if let Some(rest) = path.strip_prefix("node:") {
        let (idx, field) = rest.split_once('.').unwrap_or((rest, ""));
        return idx.parse::<usize>().ok().map(|idx| (idx, field));
    }
    for root in [
        "document.body",
        "document.head",
        "document.documentElement",
        "document.activeElement",
    ] {
        if path == root || path.starts_with(&format!("{root}.")) {
            let field = path
                .strip_prefix(root)
                .and_then(|s| s.strip_prefix('.'))
                .unwrap_or("");
            let idx = match root {
                "document.documentElement" => doc.document_element?,
                "document.body" => query_selector_idx(doc, "body")?,
                "document.activeElement" => page
                    .hooks
                    .active_element()
                    .or_else(|| query_selector_idx(doc, "body"))?,
                "document.head" => query_selector_idx(doc, "head")?,
                _ => return None,
            };
            return Some((idx, field));
        }
    }
    for prefix in ["document.querySelector(", "document.getElementById("] {
        if let Some(rest) = path.strip_prefix(prefix) {
            let end = rest.find(')')?;
            let key = &rest[..end];
            let field = rest[end + 1..].strip_prefix('.').unwrap_or("");
            let idx = if prefix.starts_with("document.querySelector") {
                query_selector_idx(doc, key)?
            } else {
                doc.get_element_by_id(key)?
            };
            return Some((idx, field));
        }
    }
    None
}

/// Evaluate an arrow's RETURN expression. Object/Array literals become real `Record`/`List`
/// (Playwright's `{success, value}` resolve returns) — scoped to return position so it can't
/// disturb a block whose result is a stray object (the parser-robustness frontier).
fn eval_return_value(
    page: &mut Page,
    scope: &mut apeiron::map::hashtrinity::Table<String, usize>,
    next: &mut usize,
    e: &JsExpr,
) -> Result<Value, String> {
    match e {
        JsExpr::Object(entries) => {
            let mut fields = Vec::with_capacity(entries.len());
            for (k, ve) in entries {
                fields.push((k.clone(), eval_arrow_value(page, scope, next, ve)?));
            }
            Ok(Value::Record(fields))
        }
        JsExpr::Array(elems) => {
            let mut items = Vec::with_capacity(elems.len());
            for el in elems {
                items.push(eval_arrow_value(page, scope, next, el)?);
            }
            Ok(Value::List(items))
        }
        JsExpr::Group(inner) => eval_return_value(page, scope, next, inner),
        _ => eval_arrow_value(page, scope, next, e),
    }
}

/// Evaluate a JS expression to a Value in the arrow's scope. Object/Array **literals**
/// build real `Record`/`List` values (evaluating each field) — the last record-lift stub,
/// needed for Playwright's `{ success, value }` resolve returns. Everything else lifts to a
/// Term and reduces through the SKI engine + DOM primitives.
fn eval_arrow_value(
    page: &mut Page,
    scope: &mut apeiron::map::hashtrinity::Table<String, usize>,
    next: &mut usize,
    e: &JsExpr,
) -> Result<Value, String> {
    match e {
        // Note: Object/Array literals stay the Str/`[N]` lift-stub here. Promoting them to real
        // Record/List values IS the universal direction, but it unmasks that page.content()'s
        // block mis-parses (`new`/`if`/`+=`) into a stray object — the real fix is parser
        // robustness + the resolve→callback layer (injected.eval+closure), landed together.
        JsExpr::Group(inner) => eval_arrow_value(page, scope, next, inner),
        // Closure application: `callback(injected, element, …)` where `callback` is a local
        // bound to an arrow SOURCE (from injected.eval) — apply it (translation IS application,
        // the universal lift recursively). Non-closure calls fall through to the DOM path.
        JsExpr::Call { callee, args, .. } => {
            if let JsExpr::Ident(name) = callee.as_ref() {
                let src = scope
                    .get(name)
                    .and_then(|&slot| match page.system.get_local(slot) {
                        Some(Value::Str(s)) if s.contains("=>") => Some(s.clone()),
                        _ => None,
                    });
                if let Some(src) = src {
                    let mut argvals = Vec::with_capacity(args.len());
                    for a in args {
                        argvals.push(eval_arrow_value(page, scope, next, a)?);
                    }
                    return apply_closure_src(page, &src, argvals);
                }
            }
            let t = lift_expression(e, scope, next).map_err(|err| format!("lift: {err}"))?;
            match eval_dom_term(page, &t)? {
                Some(v) => Ok(v),
                None => eval_page_term(page, &t).map_err(|err| format!("eval: {err}")),
            }
        }
        _ => {
            let t = lift_expression(e, scope, next).map_err(|err| format!("lift: {err}"))?;
            match eval_dom_term(page, &t)? {
                Some(v) => Ok(v),
                None => eval_page_term(page, &t).map_err(|err| format!("eval: {err}")),
            }
        }
    }
}

/// Apply an arrow SOURCE to argument values — a synchronous mirror of `eval_arrow_async`
/// (the body eval is sync). Closures bind their params above the caller's locals. This is
/// the recursive universal lift: a callback string lifts and applies, no per-callback code.
fn apply_closure_src(page: &mut Page, src: &str, args: Vec<Value>) -> Result<Value, String> {
    let mut params: Vec<String> = Vec::new();
    let mut body: Option<JsExpr> = None;
    for s in parse_js(src).map_err(|e| format!("parse closure: {e}"))? {
        if let JsStmt::Expr(JsExpr::ArrowFunction { params: p, body: b }) = s {
            params = p;
            body = Some(*b);
            break;
        }
    }
    let body = match body {
        Some(b) => b,
        None => return Ok(Value::Null),
    };
    let mut scope: apeiron::map::hashtrinity::Table<String, usize> =
        apeiron::map::hashtrinity::Table::new();
    let mut next = page.system.locals_len();
    for (i, p) in params.iter().enumerate() {
        let argv = args.get(i).cloned().unwrap_or(Value::Null);
        let pn = p.trim();
        if let Some(inner) = pn.strip_prefix('{').and_then(|s| s.strip_suffix('}')) {
            for f in inner.split(',') {
                let (key, local) = match f.split_once(':') {
                    Some((k, l)) => (k.trim(), l.trim()),
                    None => (f.trim(), f.trim()),
                };
                let slot = next;
                next += 1;
                scope.put(local.to_string(), slot);
                page.system.bind(slot, argv.project(key));
            }
        } else {
            let slot = next;
            next += 1;
            scope.put(pn.to_string(), slot);
            page.system.bind(slot, argv.clone());
        }
    }
    if let JsExpr::Block(stmts) = &body {
        let mut result = Value::Null;
        for stmt in stmts {
            match stmt {
                JsStmt::Var { name, init } => {
                    let val = match init {
                        Some(e) => eval_arrow_value(page, &mut scope, &mut next, e)?,
                        None => Value::Null,
                    };
                    let slot = next;
                    next += 1;
                    scope.put(name.clone(), slot);
                    page.system.bind(slot, val);
                }
                JsStmt::Return(Some(e)) => {
                    return eval_return_value(page, &mut scope, &mut next, e)
                }
                JsStmt::Return(None) => return Ok(Value::Null),
                JsStmt::Expr(e) => result = eval_arrow_value(page, &mut scope, &mut next, e)?,
                _ => {}
            }
        }
        return Ok(result);
    }
    eval_arrow_value(page, &mut scope, &mut next, &body)
}

/// Resolve a call argument to a CSS selector: a literal, or the `css` buried in a bound
/// `info.parsed` record (Playwright's parsed-selector form). Walks the record for the first
/// `css` field — universal, no per-selector parsing.
fn resolve_css(page: &Page, arg: &str) -> String {
    if let Some(rest) = arg.strip_prefix("local:") {
        let (n, field) = rest.split_once('.').unwrap_or((rest, ""));
        if let Ok(idx) = n.parse::<usize>() {
            if let Some(v) = page.system.get_local(idx) {
                let projected = project_value_path(v, field);
                if let Some(css) = find_css(&projected) {
                    return css;
                }
            }
        }
    }
    arg.trim().trim_matches('"').trim_matches('\'').to_string()
}

/// Resolve a call argument to a plain string (a literal, or a bound local's `Str` value —
/// e.g. a callback source threaded through `injected.eval(callbackText)`).
fn resolve_str(page: &Page, arg: &str) -> String {
    if let Some(rest) = arg.strip_prefix("local:") {
        let n = rest.split(['.', '[']).next().unwrap_or(rest);
        if let Ok(idx) = n.parse::<usize>() {
            if let Some(Value::Str(s)) = page.system.get_local(idx) {
                return s.clone();
            }
        }
    }
    arg.trim().trim_matches('"').trim_matches('\'').to_string()
}

/// Resolve a `.field` / `[i]` accessor chain over a record/list value (member access +
/// indexing, e.g. `[0].parsed`, `.length`).
fn resolve_accessor(v: &Value, acc: &str) -> Value {
    let acc = acc.trim();
    if acc.is_empty() {
        return v.clone();
    }
    if let Some(rest) = acc.strip_prefix('[') {
        if let Some(end) = rest.find(']') {
            if let (Value::List(items), Ok(i)) = (v, rest[..end].trim().parse::<usize>()) {
                let item = items.get(i).cloned().unwrap_or(Value::Null);
                return resolve_accessor(&item, &rest[end + 1..]);
            }
        }
        return Value::Null;
    }
    if let Some(rest) = acc.strip_prefix('.') {
        let fsplit = rest.find(['.', '[']).unwrap_or(rest.len());
        let projected = v.project(&rest[..fsplit]);
        return resolve_accessor(&projected, &rest[fsplit..]);
    }
    Value::Null
}

/// Project a dotted field path (`a.b.c`) through nested records.
fn project_value_path(v: &Value, path: &str) -> Value {
    let mut cur = v.clone();
    for f in path.split('.').filter(|s| !s.is_empty()) {
        cur = cur.project(f);
    }
    cur
}

/// Find the first `css` leaf in a (possibly nested) record/list — the parsed selector's text.
fn find_css(v: &Value) -> Option<String> {
    match v {
        Value::Record(fields) => {
            // a field literally KEYED `css` is the selector text; check those first.
            for (k, val) in fields {
                if k == "css" {
                    if let Value::Str(s) = val {
                        return Some(s.clone());
                    }
                }
            }
            // otherwise recurse into nested records/lists — NOT into bare strings (a
            // `name:"css"` field's value is the string "css", not a selector).
            fields.iter().find_map(|(_, val)| find_css(val))
        }
        Value::List(items) => items.iter().find_map(find_css),
        _ => None,
    }
}

/// **The DOM-Web select** (`Web.lean` `wmap`/filter): walk the node adjacency and collect
/// EVERY element matching the selector — `querySelectorAll` as the select over the web of
/// nodes, generalizing the single-node `query_selector_idx`. `.length` over the result is
/// the count (`preduce` summing 1 per node). ONE primitive, not a per-API case.
fn query_selector_all_idx(doc: &crate::dom::Document, selector: &str) -> Vec<usize> {
    let sel = selector.trim().trim_matches('"').trim_matches('\'');
    if let Some(id) = sel.strip_prefix('#') {
        return doc.get_element_by_id(id).into_iter().collect();
    }
    if let Some(class) = sel.strip_prefix('.') {
        let Some(root) = doc.document_element else {
            return vec![];
        };
        let mut out = Vec::new();
        doc.walk_children(root, &mut |idx, el| {
            if el.has_class(class) {
                out.push(idx);
            }
        });
        return out;
    }
    doc.get_elements_by_tag_name(sel)
}

fn query_selector_idx(doc: &crate::dom::Document, selector: &str) -> Option<usize> {
    if let Some(id) = selector.strip_prefix('#') {
        return doc.get_element_by_id(id);
    }
    if let Some(class) = selector.strip_prefix('.') {
        let root = doc.document_element?;
        let mut found = None;
        doc.walk_children(root, &mut |idx, el| {
            if found.is_none() && el.has_class(class) {
                found = Some(idx);
            }
        });
        return found;
    }
    doc.get_elements_by_tag_name(selector).first().copied()
}

fn element_text(doc: &crate::dom::Document, idx: usize) -> String {
    let text = doc.inner_text(idx);
    if text.is_empty() {
        doc.inner_html(idx).trim().to_string()
    } else {
        text
    }
}

/// CDP's fixed viewport size — same constant `Page.getLayoutMetrics` and
/// `Page.captureScreenshot` use. Kept here so a caller that uses hit-testing gets the same
/// box layout the page already painted, rather than a re-laid-out, viewport-dependent rect.
const DEFAULT_VIEWPORT_W: i64 = 1920;
const DEFAULT_VIEWPORT_H: i64 = 1080;

/// Walk up from `el_idx` to find the nearest ancestor `<a>` element's `href`, if any.
fn walk_to_anchor_href(doc: &crate::dom::Document, el_idx: usize) -> Option<String> {
    let mut current = Some(el_idx);
    while let Some(idx) = current {
        let Some(el) = doc.elements.get(idx) else {
            return None;
        };
        if el.tag_name == "a" {
            if let Some(href) = el.attr("href") {
                return Some(href.to_string());
            }
        }
        let parent = el.node.parent?;
        // ChildRef maps to a Document node; resolve to the enclosing element.
        current = doc.elements.iter().position(|other| {
            other
                .node
                .children
                .iter()
                .any(|c| matches!(c, crate::dom::ChildRef::Element(e) if *e == parent))
        });
    }
    None
}

// ─────────────────────────────────────────────────────────────────────────────
// §2. PAGE — one substrate + its DOM tree
// ─────────────────────────────────────────────────────────────────────────────

/// A single page/tab. One substrate (System) + the parsed DOM tree.
impl Page {
    /// `:target`: the document's fragment is whatever the page's URL says.
    fn sync_target(&mut self) {
        let frag = self.url.split_once('#').map(|(_, f)| f.to_string());
        if let Some(d) = self.document.as_mut() {
            d.target = frag;
        }
    }
}

struct Page {
    id: u64,
    url: String,
    origin: String,
    /// The page whose `<iframe>` this page is the document of, and that iframe element.
    frame_parent: Option<(u64, usize)>,
    /// The `<iframe>`s of this page's document and the child pages that hold their documents.
    frame_slots: Vec<(usize, u64)>,
    /// Inline scripts of the document being installed are running: `document.readyState` is "loading".
    loading: bool,
    system: System,
    document: Option<Document>,
    /// Cache of lifted JS → Term (B Map: script hash → Term)
    /// Per history entry: created by `history.pushState` / a fragment change, so the same document as the entry before.
    history_same: Vec<bool>,
    nav_request: Option<NavRequest>,
    notes: Vec<PageNote>,
    /// The browser context the page lives in: `localStorage` is shared by origin only within one.
    partition: String,
    /// The CDP server's interpreter runs this page's inline `on<event>` attributes.
    defer: bool,
    last_dispatch_allowed: bool,
    /// The page's persistent script world (see `cdp::pw::world`).
    world: Option<crate::cdp::WorldBox>,
    /// Scripts of the loaded document the CDP server will run in its interpreter.
    pending_scripts: Vec<String>,
    /// For each of `pending_scripts`, the arena index of its `<script>` element, or `None` for one with no element.
    pending_script_elems: Vec<Option<usize>>,
    /// For each of `pending_scripts`, how it runs (classic or module).
    pending_script_kinds: Vec<ScriptKind>,
    /// External scripts whose requests the client's `Fetch` patterns hold: announced once the document is installed.
    held_scripts: Vec<String>,
    /// The `Content-Security-Policy` of the loaded document, and what it refused.
    csp: Vec<crate::csp::Policy>,
    csp_violations: Vec<crate::csp::Violation>,
    /// `Page.setBypassCSP`: policies are not enforced.
    bypass_csp: bool,
    #[expect(dead_code, reason = "unconnected: see docs/DISCONNECTED-CODE.md")]
    js_cache: apeiron::map::hashtrinity::Table<u64, Term>,
    /// Last spectral fold stats
    cone_stats: Option<crate::fold::ConeSpectrum>,
    /// Stealth config for this page
    stealth: StealthConfig,
    /// Event listener rotors: one composed callback string per target+event.
    event_rotors: apeiron::map::hashtrinity::Table<String, String>,
    /// The callbacks `addEventListener` registered on the current document (`Performance`).
    listener_count: u64,
    event_tx: mpsc::UnboundedSender<PageEvent>,
    event_rx: mpsc::UnboundedReceiver<PageEvent>,
    /// Timer rotors: one callback string per timer id, cleared by timeout or cancel.
    timer_rotors: HashMap<u64, String>, // LOOP-EXEMPT: .remove()
    timer_tx: mpsc::UnboundedSender<TimerEvent>,
    timer_rx: mpsc::UnboundedReceiver<TimerEvent>,
    next_timer_id: u64,
    /// Persistent page-origin storage exposed through localStorage.
    local_storage: HashMap<String, String>, // LOOP-EXEMPT: .remove()/.clear()
    /// Per-page storage exposed through sessionStorage.
    session_storage: HashMap<String, String>, // LOOP-EXEMPT: .remove()/.clear()
    /// Cookie map for document.cookie.
    cookies: HashMap<String, String>, // LOOP-EXEMPT: .remove()
    /// The raw `document.cookie` writes, attributes included, not yet taken by the CDP layer,
    /// each with the URL of the document that wrote it.
    cookie_writes: Vec<(String, String)>,
    /// Same-tab navigation stack for history/location APIs.
    history: Vec<String>,
    history_index: usize,
    /// HTTP metadata from the most recent document navigation.
    last_status: u16,
    last_headers: Vec<(String, String)>,
    /// `Object.defineProperty(target, prop, descriptor)` mutations — keyed by
    /// `(target_path, prop_name)`. Stealth injection uses this to redefine
    /// `navigator.webdriver` / `navigator.plugins` etc. When `dom_get` reads one
    /// of these paths, the stored descriptor's `value` is returned (or the
    /// `__null__` marker for getter-only `() => undefined`).
    defined_properties: std::collections::HashMap<(String, String), PropertyDescriptor>,
    /// The coordinator outcome of the last page operation this runtime was asked for.
    last_execution: Option<ExecutionOutcome>,
    /// State the CDP server reads and writes (init scripts, dialogs, bindings, script errors).
    hooks: cdp_hooks::PageHooks,
    /// WebMCP imperative tools registered through `navigator.modelContext`.
    model_context: crate::webmcp::ImperativeRegistry,
}

/// A stored descriptor from `Object.defineProperty`. The runtime supports the
/// read-mostly stealth pattern (getter returning a literal value); write-side
/// setters are kept as source for a future write-path implementation.
#[derive(Debug, Clone, Default)]
struct PropertyDescriptor {
    /// `get: () => value` — kept as source. Currently we evaluate simple literals
    /// eagerly (Null / string / array / object) at defineProperty time and cache as
    /// `value`. Function-body getters stay unevaluated (reads return Null).
    get_source: Option<String>,
    /// `set: (v) => …` — stored for future write-side support.
    set_source: Option<String>,
    /// Direct value: `value: …` OR the result of an eager eval of a literal getter.
    value: Option<String>,
    /// `writable: false` flag — if false, writes via `dom_set` are rejected.
    writable: bool,
}

/// The key of one origin's `localStorage` in one browser context (the default context's keys are the bare origins).
fn ctx_storage_key(partition: &str, origin: &str) -> String {
    if partition.is_empty() {
        origin.to_string()
    } else {
        format!("{partition}\u{1}{origin}")
    }
}

/// A navigation a page script asked for.
#[derive(Clone, Debug)]
pub(crate) enum NavRequest {
    Url(String, bool),
    History(i64),
    /// A link with a `download` attribute was activated: the URL and the suggested name.
    Download(String, String),
    /// A page script submitted a form (`form.submit()`, or `requestSubmit()` once its event was not cancelled): the
    /// form's element index and the submitter's, sent without firing `submit` again.
    Submit(usize, Option<usize>),
}

/// Something a page did that the CDP server announces as a `Page.*` event.
#[derive(Clone, Debug)]
pub(crate) enum PageNote {
    /// `Page.navigatedWithinDocument`: the URL and `fragment`/`historyApi`.
    WithinDocument(String, &'static str),
    /// `Page.frameRequestedNavigation`: the URL and the reason.
    RequestedNavigation(String, &'static str),
    /// `Page.windowOpen`: the URL and the window name.
    WindowOpen(String, String),
    /// `Page.fileChooserOpened`: the input element and whether it takes several files.
    FileChooser(usize, bool),
}

struct PageEvent {
    target: String,
    event: String,
}

struct TimerEvent {
    id: u64,
}

// ─────────────────────────────────────────────────────────────────────────────
// §4. SCRIPT EXTRACTION — find inline JS in HTML (for lift→fold→eval pipeline)
// ─────────────────────────────────────────────────────────────────────────────

/// Extract all inline scripts from an HTML document (both `<script>` blocks and
/// inline event handlers).
/// The text of each `<script>` element of `html`, in document order.
pub fn document_scripts(html: &str) -> Vec<String> {
    extract_scripts(html)
}

fn extract_scripts(html: &str) -> Vec<String> {
    extract_scripts_gated(html, &mut |_, _, _| true)
}

/// The value of attribute `name` in the text of a start tag (`script nonce="x"`).
fn tag_attr(tag: &str, name: &str) -> Option<String> {
    let lower = tag.to_ascii_lowercase();
    let mut from = 0;
    while let Some(p) = lower[from..].find(name) {
        let at = from + p;
        let before_ok = at == 0 || lower.as_bytes()[at - 1].is_ascii_whitespace();
        let rest = tag[at + name.len()..].trim_start();
        if before_ok && rest.starts_with('=') {
            let v = rest[1..].trim_start();
            return Some(match v.chars().next() {
                Some(q @ ('"' | '\'')) => v[1..].split(q).next().unwrap_or("").to_string(),
                _ => v
                    .split(|c: char| c.is_whitespace() || c == '>')
                    .next()
                    .unwrap_or("")
                    .to_string(),
            });
        }
        from = at + name.len();
    }
    None
}

/// [`extract_scripts`] where `allow(kind, nonce)` decides, for each inline `<script>` body and event handler attribute,
/// whether it is kept (a Content-Security-Policy may refuse it).
/// The text of a `<script>` element: its text children, as written.
fn script_element_text(doc: &crate::dom::Document, idx: usize) -> String {
    let mut out = String::new();
    if let Some(el) = doc.elements.get(idx) {
        for c in &el.node.children {
            if let crate::dom::ChildRef::Text(t) = c {
                if let Some(n) = doc.nodes.get(*t) {
                    out.push_str(&n.ws_before);
                    out.push_str(&n.ws_lead);
                    out.push_str(&n.node_value);
                    out.push_str(&n.ws_trail);
                }
            }
        }
    }
    out
}

/// A script of a document, in document order: the body of an inline `<script>` (or an event handler), or the `src` of
/// a classic external `<script>`.
enum ScriptItem {
    Inline(String),
    External(String, Option<String>),
    /// An inline `<script type="module">`.
    ModuleInline(String),
    /// A `<script type="module" src>`.
    ModuleExternal(String, Option<String>),
}

/// How the interpreter runs one of a document's scripts.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum ScriptKind {
    /// A classic script, run in the global scope during parsing.
    Classic,
    /// An inline module script (relative specifiers resolve against the document).
    ModuleInline,
    /// An external module script: its absolute URL (the interpreter fetches it).
    ModuleExternal(String),
}

/// Whether a `<script type>` is the `module` type.
fn module_script_type(ty: Option<&str>) -> bool {
    ty.is_some_and(|t| t.trim().eq_ignore_ascii_case("module"))
}

/// Whether a `<script type>` is a classic script (no `type`, or a JavaScript MIME type).
fn classic_script_type(ty: Option<&str>) -> bool {
    match ty.map(|t| t.trim().to_ascii_lowercase()) {
        None => true,
        Some(t) => {
            t.is_empty()
                || matches!(
                    t.as_str(),
                    "text/javascript"
                        | "application/javascript"
                        | "text/ecmascript"
                        | "application/ecmascript"
                        | "text/jscript"
                        | "text/livescript"
                )
        }
    }
}

/// Inline script bodies of a document, as [`scan_scripts_gated`] keeps them, without external scripts.
fn extract_scripts_gated(
    html: &str,
    allow: &mut dyn FnMut(crate::csp::Kind, Option<&str>, &str) -> bool,
) -> Vec<String> {
    scan_scripts_gated(html, allow)
        .into_iter()
        .filter_map(|item| match item {
            ScriptItem::Inline(text) | ScriptItem::ModuleInline(text) => Some(text),
            ScriptItem::External(..) | ScriptItem::ModuleExternal(..) => None,
        })
        .collect()
}

fn scan_scripts_gated(
    html: &str,
    allow: &mut dyn FnMut(crate::csp::Kind, Option<&str>, &str) -> bool,
) -> Vec<ScriptItem> {
    let mut scripts = Vec::new();
    let b = html.as_bytes();
    let n = b.len();
    let mut i = 0;

    while i < n {
        if b[i] == b'<' {
            // Find end of tag
            let mut j = i + 1;
            while j < n && b[j] != b'>' {
                j += 1;
            }
            if j >= n {
                break;
            }
            let tag = &b[i + 1..j];
            i = j + 1;

            let lower = tag.to_ascii_lowercase();
            // a template's content is inert: its scripts never run
            if lower.starts_with(b"template")
                && lower
                    .get(8)
                    .is_none_or(|c| c.is_ascii_whitespace() || *c == b'/')
            {
                if let Some(end) = find_ascii_ci(html, i, "</template") {
                    i = end;
                }
                continue;
            }
            // Check for <script> tags
            if lower.starts_with(b"script") && !lower.starts_with(b"/script") {
                // Find closing </script>
                if let Some(end) = find_close_tag(html, i, "script") {
                    let tag_text = String::from_utf8_lossy(tag);
                    let content = &html[i..end].trim();
                    let nonce = tag_attr(&tag_text, "nonce");
                    match tag_attr(&tag_text, "src").filter(|src| !src.trim().is_empty()) {
                        // a `src` script's own body is ignored, as in a browser
                        Some(src) if module_script_type(tag_attr(&tag_text, "type").as_deref()) => {
                            scripts.push(ScriptItem::ModuleExternal(
                                src.trim().to_string(),
                                nonce.clone(),
                            ));
                        }
                        Some(src) => {
                            let nomodule = tag_text.to_ascii_lowercase().contains("nomodule");
                            if classic_script_type(tag_attr(&tag_text, "type").as_deref())
                                && !nomodule
                            {
                                scripts.push(ScriptItem::External(
                                    src.trim().to_string(),
                                    nonce.clone(),
                                ));
                            }
                        }
                        None => {
                            if !content.is_empty()
                                && allow(crate::csp::Kind::Element, nonce.as_deref(), content)
                            {
                                if module_script_type(tag_attr(&tag_text, "type").as_deref()) {
                                    scripts.push(ScriptItem::ModuleInline(content.to_string()));
                                } else {
                                    scripts.push(ScriptItem::Inline(content.to_string()));
                                }
                            }
                        }
                    }
                    i = end;
                }
            }
            // Check for inline event handlers (onclick, onload, etc.)
            if let Some(attr_start) = find_on_event(&lower) {
                // Extract the value after the =
                let rest = &b[attr_start..j];
                if let Some(eq_pos) = rest.iter().position(|&c| c == b'=') {
                    let after_eq = &rest[eq_pos + 1..];
                    if let Some(&q) = after_eq.first() {
                        if q == b'"' || q == b'\'' {
                            let val_start = 1;
                            if let Some(val_end) = after_eq[1..].iter().position(|&c| c == q) {
                                let handler =
                                    std::str::from_utf8(&after_eq[val_start..val_start + val_end])
                                        .unwrap_or("");
                                if !handler.is_empty()
                                    && allow(crate::csp::Kind::Attribute, None, handler)
                                {
                                    scripts.push(ScriptItem::Inline(handler.to_string()));
                                }
                            }
                        }
                    }
                }
            }
        } else {
            i += 1;
        }
    }

    scripts
}

fn find_close_tag(html: &str, from: usize, tag: &str) -> Option<usize> {
    find_ascii_ci(html, from, &format!("</{tag}"))
}

/// Offset of the first ASCII-case-insensitive `needle` (given in lower case) at or after `from`, without copying
/// the rest of the document (a lowered copy per `<script>` was quadratic, and `to_lowercase` can change lengths).
fn find_ascii_ci(html: &str, from: usize, needle: &str) -> Option<usize> {
    let (h, nd) = (html.as_bytes(), needle.as_bytes());
    let first = *nd.first()?;
    let mut i = from;
    while i + nd.len() <= h.len() {
        match h[i..=h.len() - nd.len()]
            .iter()
            .position(|&c| c.to_ascii_lowercase() == first)
        {
            None => return None,
            Some(p) => {
                i += p;
                if h[i..i + nd.len()].eq_ignore_ascii_case(nd) {
                    return Some(i);
                }
                i += 1;
            }
        }
    }
    None
}

fn find_on_event(tag_bytes: &[u8]) -> Option<usize> {
    // Almost no tag carries an `on…` attribute: one pass for "on" spares building 14 substring searchers per tag.
    if !tag_bytes.windows(2).any(|w| w == b"on") {
        return None;
    }
    let tag = std::str::from_utf8(tag_bytes).unwrap_or("");
    let events = [
        "onclick",
        "onload",
        "onsubmit",
        "onchange",
        "onmouseover",
        "onmouseout",
        "onkeydown",
        "onkeyup",
        "onfocus",
        "onblur",
        "onscroll",
        "onresize",
        "oninput",
        "onerror",
    ];
    for ev in &events {
        if let Some(p) = tag.find(ev) {
            return Some(p);
        }
    }
    None
}

// ─────────────────────────────────────────────────────────────────────────────
// §5. CRAWL — template fold over multiple pages (same interface as headless.rs)
// ─────────────────────────────────────────────────────────────────────────────

pub struct CrawlEngine {
    engine: Engine,
    template: crate::Template,
}

impl CrawlEngine {
    pub fn new(stealth: StealthConfig) -> Self {
        Self {
            engine: Engine::new().with_stealth(stealth),
            template: crate::Template::new(),
        }
    }

    /// Crawl a list of URLs, aggregating recurring boilerplate into a shared template
    /// and returning content-delta per page.
    pub fn run(&mut self, urls: &[String]) -> Vec<(String, String)> {
        let mut results = Vec::new();

        for url in urls {
            let page_id = self.engine.new_page(url);
            match self.engine.goto(page_id, url) {
                Ok(md) => {
                    // Fold blocks into template
                    let blocks = crate::to_blocks(&md, url);
                    self.template.fold(&blocks);
                    results.push((url.clone(), md));
                }
                Err(_) => continue,
            }
        }

        // Second pass: render with template (drop chrome)
        let mut filtered = Vec::new();
        for (url, _) in &results {
            let page_id = self.engine.new_page(url);
            if let Ok(md) = self.engine.goto(page_id, url) {
                let blocks = crate::to_blocks(&md, url);
                let (content, _, _) = crate::render(&blocks, Some(&self.template), 2);
                filtered.push((url.clone(), content));
            }
        }

        filtered
    }

    pub fn engine(&self) -> &Engine {
        &self.engine
    }

    pub fn engine_mut(&mut self) -> &mut Engine {
        &mut self.engine
    }
}

#[cfg(test)]
#[path = "engine/tests.rs"]
mod tests;

/// The network fetch under a navigation: the same request `headless::fetch_with_options` makes,
/// as a [`FetchBackend`](crate::fetch::FetchBackend) so the HTTP cache can sit in front of it.
struct NavigationFetch {
    stealth: crate::stealth::StealthConfig,
    bot_identity: Option<crate::identity::BotIdentityConfig>,
    cookie: Option<String>,
    /// Where the last redirect landed, written by `fetch` for the navigation that built this.
    landed: std::sync::Arc<std::sync::Mutex<Option<String>>>,
}

impl crate::fetch::FetchBackend for NavigationFetch {
    fn fetch<'a>(
        &'a self,
        url: &'a str,
        options: &'a crate::fetch::FetchOptions,
    ) -> std::pin::Pin<
        Box<
            dyn std::future::Future<Output = Result<crate::fetch::FetchResponse, String>>
                + Send
                + 'a,
        >,
    > {
        Box::pin(async move {
            let ua = options
                .user_agent
                .clone()
                .unwrap_or_else(|| concat!("webfold/", env!("CARGO_PKG_VERSION")).to_string());
            let extra = options.extra_headers.clone().unwrap_or_default();
            let (body, status, headers, landed) = crate::headless::fetch_bytes_traced(
                url,
                &ua,
                None,
                &self.stealth,
                self.bot_identity.as_ref(),
                self.cookie.as_deref(),
                None,
                &extra,
            )
            .await?;
            if let Ok(mut slot) = self.landed.lock() {
                *slot = landed;
            }
            Ok(crate::fetch::FetchResponse {
                status,
                headers,
                body,
            })
        })
    }
}

/// Whether a response's `Content-Disposition` asks for an attachment.
fn response_disposition_attachment(headers: &[(String, String)]) -> bool {
    headers.iter().any(|(k, v)| {
        k.eq_ignore_ascii_case("content-disposition")
            && v.trim_start()
                .to_ascii_lowercase()
                .starts_with("attachment")
    })
}

/// The `Content-Length` of a response, when it is a number.
fn content_length(headers: &[(String, String)]) -> Option<u64> {
    headers
        .iter()
        .find(|(k, _)| k.eq_ignore_ascii_case("content-length"))
        .and_then(|(_, v)| v.trim().parse::<u64>().ok())
}

/// The `text/*` subtypes Chromium does not render as a document: calendars, contacts, tables and
/// rich text. Chromium downloads them (`net::IsUnsupportedTextMimeType`).
const UNSUPPORTED_TEXT_TYPES: &[&str] = &[
    "text/calendar",
    "text/x-calendar",
    "text/vcalendar",
    "text/x-vcalendar",
    "text/vcard",
    "text/x-vcard",
    "text/x-vcf",
    "text/directory",
    "text/ldif",
    "text/qif",
    "text/x-qif",
    "text/csv",
    "text/x-csv",
    "text/comma-separated-values",
    "text/tab-separated-values",
    "text/tsv",
    "text/ofx",
    "text/x-ofx",
    "text/rtf",
    "text/vnd.sun.j2me.app-descriptor",
];

/// The `application/*` types Chromium renders as a document (`net::IsSupportedNonImageMimeType`):
/// scripts shown as text, JSON, XML and the feed formats. The `+json` and `+xml` suffix families
/// are rendered too, and are matched separately.
const RENDERED_APPLICATION_TYPES: &[&str] = &[
    "application/javascript",
    "application/x-javascript",
    "application/ecmascript",
    "application/x-ecmascript",
    "application/json",
    "application/xml",
    "application/xhtml+xml",
    "application/rss+xml",
    "application/atom+xml",
];

/// Whether the page renders a response's type, as Chromium decides it: images, `text/*` except
/// the unsupported text types, and the markup, script and JSON types. Any other type is a
/// download under `Browser.setDownloadBehavior`. A response without a type is rendered, as a
/// browser sniffs it.
fn response_renderable(headers: &[(String, String)]) -> bool {
    let Some((_, ty)) = headers
        .iter()
        .find(|(k, _)| k.eq_ignore_ascii_case("content-type"))
    else {
        return true;
    };
    let ty = ty
        .split(';')
        .next()
        .unwrap_or("")
        .trim()
        .to_ascii_lowercase();
    if ty.is_empty() || ty.starts_with("image/") {
        return true;
    }
    if ty.starts_with("text/") {
        return !UNSUPPORTED_TEXT_TYPES.contains(&ty.as_str());
    }
    RENDERED_APPLICATION_TYPES.contains(&ty.as_str())
        || (ty.starts_with("application/") && (ty.ends_with("+xml") || ty.ends_with("+json")))
}

#[cfg(test)]
mod response_renderable_tests {
    use super::response_renderable;

    fn typed(ty: &str) -> Vec<(String, String)> {
        vec![("Content-Type".to_string(), ty.to_string())]
    }

    #[test]
    fn follows_chromiums_rendered_types() {
        for ty in [
            "text/html; charset=utf-8",
            "text/plain",
            "TEXT/HTML",
            "image/png",
            "application/json",
            "application/javascript",
            "application/x-javascript",
            "application/ecmascript",
            "application/xml",
            "application/xhtml+xml",
            "application/rss+xml",
            "application/atom+xml",
            "application/problem+json",
            "application/ld+json",
            "application/vnd.api+json",
            "application/soap+xml",
            "",
        ] {
            assert!(response_renderable(&typed(ty)), "{ty} renders");
        }
        assert!(response_renderable(&[]), "no type renders");
    }

    #[test]
    fn downloads_what_chromium_downloads() {
        for ty in [
            "text/csv",
            "text/calendar",
            "text/vcard",
            "text/tab-separated-values",
            "text/rtf",
            "application/octet-stream",
            "application/pdf",
            "application/zip",
            "application/vnd.ms-excel",
            "video/mp4",
        ] {
            assert!(!response_renderable(&typed(ty)), "{ty} downloads");
        }
    }
}

/// The name a download suggests: the `filename` of `Content-Disposition`, else the last segment
/// of the URL path, else `download`.
fn suggested_file_name(url: &str, headers: &[(String, String)]) -> String {
    let from_header = headers
        .iter()
        .find(|(k, _)| k.eq_ignore_ascii_case("content-disposition"))
        .and_then(|(_, v)| {
            v.split(';').find_map(|part| {
                let part = part.trim();
                let (key, value) = part.split_once('=')?;
                key.trim()
                    .eq_ignore_ascii_case("filename")
                    .then(|| value.trim().trim_matches('"').to_string())
            })
        });
    let from_url = url
        .split(['?', '#'])
        .next()
        .unwrap_or(url)
        .rsplit('/')
        .next()
        .filter(|s| !s.is_empty() && !s.contains(':'))
        .map(str::to_string);
    from_header
        .or(from_url)
        .unwrap_or_else(|| "download".to_string())
}

#[cfg(test)]
mod script_scan_tests {
    use super::{find_ascii_ci, find_on_event, scan_scripts_gated, ScriptItem};

    #[test]
    fn closing_tags_are_found_whatever_their_case_and_after_multibyte_text() {
        assert_eq!(find_ascii_ci("ab</SCRIPT>", 0, "</script"), Some(2));
        assert_eq!(find_ascii_ci("İİ</Script>x", 0, "</script"), Some(4));
        assert_eq!(find_ascii_ci("no close", 0, "</script"), None);
        assert_eq!(find_ascii_ci("</script", 1, "</script"), None);
    }

    #[test]
    fn scripts_and_handlers_are_still_collected_and_templates_stay_inert() {
        let html = "<p>İ</p><SCRIPT>one()</SCRIPT><template><script>never()</script></TEMPLATE><button onclick=\"two()\">b</button><script>three()</script>";
        let items = scan_scripts_gated(html, &mut |_, _, _| true);
        let inline: Vec<&str> = items
            .iter()
            .filter_map(|i| {
                if let ScriptItem::Inline(s) = i {
                    Some(s.as_str())
                } else {
                    None
                }
            })
            .collect();
        assert_eq!(inline, ["one()", "two()", "three()"]);
        assert_eq!(find_on_event(b"td"), None);
        assert_eq!(find_on_event(b"button onclick=\"x()\""), Some(7));
    }
}

/// Trace exceptions: every `throw` of a non-Error value, every `catch` entered (the swallowed ones), every promise
/// rejection and every module that failed to evaluate, each with the error's stack.
pub const JS_TRACE_THROW: u8 = 1;
/// Trace every call of a page function (name, position, depth), up to a bounded number of lines.
pub const JS_TRACE_CALLS: u8 = 2;

/// The trace flags a `WEBFOLD_JS_TRACE` / `--js-trace` value names: `throw` (or `errors`), `calls`, `all` or `1`.
pub fn parse_js_trace(value: Option<&str>) -> u8 {
    value.map_or(0, |v| {
        v.split(',').fold(0, |acc, t| {
            acc | match t.trim().to_ascii_lowercase().as_str() {
                "throw" | "errors" => JS_TRACE_THROW,
                "calls" | "call" => JS_TRACE_CALLS,
                "all" | "1" | "true" => JS_TRACE_THROW | JS_TRACE_CALLS,
                _ => 0,
            }
        })
    })
}
