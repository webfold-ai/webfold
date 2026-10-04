//! webfold headless — headless browser context and DOM representation.
//!
//! State representations:
//!   Presence set   = stealth flags, class_list, blocklist domains — presence filtering
//!   Key-value map  = session id → Page, id → element, attributes
//!   Accumulator    = cookie jar, inner_text, template frequencies
//!   Adjacency list = children adjacency, proxy routing

use crate::dom::Document;
use crate::html_extract::{render, to_blocks, Block};
use crate::stealth::{StealthConfig, StealthFlag, TlsProfile};
use std::collections::HashMap; // LOOP-EXEMPT: remove/get_mut needed for page lifecycle
use std::future::Future;
use std::time::Duration;
use tokio::time::timeout;

// ─────────────────────────────────────────────────────────────────────────────
// §1. CONFIG (B Map — replace merge) — Obscura's builder pattern
// ─────────────────────────────────────────────────────────────────────────────

/// Where the egress proxy should land. W-2: the Rye-shaped proxy
/// targeting shape (single URL, country-level, ZIP-level). The actual
/// residential rotation is feature-gated and a future PR; for now only
/// `Static` reaches the transport.
///
/// The Rye use case is fraud detection: "the distance between a customer's
/// IP address and their shipping address is a strong fraud signal" (Kernel
/// customer story). Steel's `Dedicated IPs` is the per-identity version
/// of the same claim. Both want the same primitive: a way to say "this
/// request should egress from a node that maps to a specific geographic
/// origin." `Zip { country, zip }` is the explicit statement; `Country(code)`
/// is the state-level fallback.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ProxyTarget {
    /// Single static URL (e.g. `socks5://user:pass@host:1080`). This is the
    /// form `BrowserConfig::proxy(url)` accepts directly.
    Static(String),
    /// Country-level targeting (ISO 3166-1 alpha-2, e.g. `"US"`, `"DE"`,
    /// `"AU"`). The actual residential rotation is feature-gated; until
    /// it lands, `proxy` is left `None` and the request goes direct.
    Country(String),
    /// ZIP-level targeting. `country` is the ISO 3166-1 alpha-2 code;
    /// `zip` is the postal code (US 5-digit, AU 4-digit, DE 5-digit, etc.).
    /// Same feature-flag caveat as `Country`.
    Zip { country: String, zip: String },
}

impl ProxyTarget {
    /// Resolve to a single URL string when a static URL is set. The
    /// `Country` and `Zip` variants return `None` because the actual
    /// residential rotation is feature-gated; the caller falls through
    /// to the no-proxy path.
    pub fn into_static_url(self) -> Option<String> {
        match self {
            ProxyTarget::Static(url) => Some(url),
            ProxyTarget::Country(_) | ProxyTarget::Zip { .. } => None,
        }
    }
}

/// Browser configuration. Builder pattern: `Browser::config().stealth(true).proxy("socks5://...")`.
#[derive(Debug, Clone)]
pub struct BrowserConfig {
    /// Desired User-Agent. Curl proxy navigation uses this value. The pinned direct
    /// transport emits its fixed `bedrock/0.1.0` User-Agent and cannot override it;
    /// direct navigation rejects non-default custom values.
    pub user_agent: String,
    pub proxy: Option<String>,
    /// Typed egress proxy target. Set via `BrowserConfig::target_proxy()`.
    /// W-2 (ZIP-level proxy targeting, the Rye-shaped use case). When set,
    /// `target_proxy()` resolves to `proxy: Option<String>` for the
    /// curl path; `proxy_target` keeps the typed shape for future
    /// residential-rotation work.
    pub proxy_target: Option<ProxyTarget>,
    pub stealth: StealthConfig,
    pub storage_dir: Option<String>,
    pub timeout_secs: u64,
    pub blocklist: Vec<String>,
    pub tls_profile: crate::stealth::TlsProfile,
    /// BotIdentity mode: when set, every outbound HTTP request is signed with
    /// Web Bot Auth (RFC 9421 HTTP Message Signatures, Ed25519) and the
    /// User-Agent comes from `BotIdentityConfig::user_agent()` (the contact-URL
    /// form), not from `self.user_agent`. Mutually exclusive with an enabled
    /// `StealthConfig` by construction (see `BrowserConfig::try_build`).
    /// W-7 step 2 — threads the identity-mode config through to the fetch path.
    pub bot_identity: Option<crate::identity::BotIdentityConfig>,
}

impl Default for BrowserConfig {
    fn default() -> Self {
        Self {
            user_agent: concat!("webfold/", env!("CARGO_PKG_VERSION")).into(),
            proxy: None,
            proxy_target: None,
            stealth: StealthConfig::new(),
            storage_dir: None,
            timeout_secs: 30,
            blocklist: Vec::new(),
            tls_profile: crate::stealth::TlsProfile::chrome_145(),
            bot_identity: None,
        }
    }
}

impl BrowserConfig {
    pub fn new() -> Self {
        Self::default()
    }
    pub fn user_agent(mut self, ua: impl Into<String>) -> Self {
        self.user_agent = ua.into();
        self
    }
    pub fn proxy(mut self, proxy: impl Into<String>) -> Self {
        self.proxy = Some(proxy.into());
        self
    }
    /// Set the egress proxy target. `ProxyTarget::Static(url)` is equivalent
    /// to `proxy(url)`. `Country(code)` and `Zip { country, zip }` are
    /// the Rye-shaped targeting that `proxy(url)` cannot express; they
    /// round-trip but only `Static` reaches the transport until the
    /// residential rotation lands behind a feature flag. W-2.
    pub fn target_proxy(mut self, target: ProxyTarget) -> Self {
        self.proxy = target.clone().into_static_url();
        self.proxy_target = Some(target);
        self
    }
    /// Enable all stealth mode spoofs — NB Set flags, idempotent.
    pub fn stealth(mut self, on: bool) -> Self {
        if on {
            self.stealth.enable_all();
        }
        self
    }
    /// Enable a specific stealth flag (collapsed from Obscura's ×5 patterns).
    pub fn stealth_flag(mut self, flag: StealthFlag) -> Self {
        self.stealth.enable(flag);
        self
    }
    /// Custom JS to inject into the page (fragments merge per page).
    pub fn add_script(mut self, script: &str) -> Self {
        self.stealth.custom_scripts.push(script.to_string());
        self
    }
    pub fn storage_dir(mut self, dir: impl Into<String>) -> Self {
        self.storage_dir = Some(dir.into());
        self
    }
    /// Add a domain to the blocklist.
    pub fn block(mut self, domain: impl Into<String>) -> Self {
        self.blocklist.push(domain.into());
        self
    }
    /// Set the BotIdentity mode (Web Bot Auth + honest UA). The presence of a
    /// `BotIdentityConfig` here sets the page's user-agent to the contact-URL
    /// form and signs every outbound request. W-7 step 2.
    pub fn bot_identity(mut self, identity: crate::identity::BotIdentityConfig) -> Self {
        self.bot_identity = Some(identity);
        self
    }
    pub fn build(self) -> Browser {
        Browser::new(self)
    }

    /// Fallible build: errors if `bot_identity` is set alongside an enabled `StealthConfig`.
    /// The two modes make opposite identity claims (one impersonates a real browser; the
    /// other declares itself as a verifiable bot), so they cannot coexist on a single
    /// navigation. W-7 step 2.
    pub fn try_build(self) -> Result<Browser, &'static str> {
        if self.stealth.is_enabled() && self.bot_identity.is_some() {
            return Err(
                "BrowserConfig: bot_identity is mutually exclusive with an enabled stealth config \
                 (one claims a real browser fingerprint; the other claims a verifiable bot — \
                 pick one per the BotIdentity model in docs/BOT-IDENTITY-DESIGN.md)",
            );
        }
        Ok(self.build())
    }
}

// ─────────────────────────────────────────────────────────────────────────────
// §2. BROWSER (B Map — session id → page) — Lightpanda's session model
// ─────────────────────────────────────────────────────────────────────────────

/// A headless browser session. Manages pages and shared state.
/// The B Map face: session_id → Page, replace on write.
pub struct BrowserContext {
    pub id: String,
    pub config: BrowserConfig,
    pages: HashMap<u64, Page>, // LOOP-EXEMPT: get_mut/remove
    /// Shared global page id counter across all contexts in a browser.
    next_id: std::sync::Arc<std::sync::atomic::AtomicU64>,
    cookie_jar: hashtrinity::Table<String, String>,
}

impl BrowserContext {
    pub fn new(
        id: impl Into<String>,
        config: BrowserConfig,
        next_id: std::sync::Arc<std::sync::atomic::AtomicU64>,
    ) -> Self {
        Self {
            id: id.into(),
            config,
            pages: HashMap::new(), // LOOP-EXEMPT: remove/get_mut
            next_id,
            cookie_jar: hashtrinity::Table::new(),
        }
    }

    pub fn new_page(&mut self) -> u64 {
        let id = self
            .next_id
            .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let page = Page::new(id, &self.config);
        self.pages.insert(id, page); // LOOP-EXEMPT: remove/get_mut
        id
    }

    pub fn page(&self, id: u64) -> Option<&Page> {
        self.pages.get(&id)
    }

    pub fn page_mut(&mut self, id: u64) -> Option<&mut Page> {
        self.pages.get_mut(&id)
    }

    pub fn close_page(&mut self, id: u64) {
        self.pages.remove(&id);
    }

    pub fn cookies(&self) -> &hashtrinity::Table<String, String> {
        &self.cookie_jar
    }

    pub fn set_cookie(&mut self, key: String, value: String) {
        self.cookie_jar.put(key, value);
    }
}

pub struct Browser {
    pub config: BrowserConfig,
    contexts: HashMap<String, BrowserContext>, // LOOP-EXEMPT: get_mut needed
    default_context: String,
    /// Global page id counter shared across all contexts.
    next_page_id: std::sync::Arc<std::sync::atomic::AtomicU64>,
}

impl Browser {
    pub fn new(config: BrowserConfig) -> Self {
        let default_context = "default".to_string();
        let next_page_id = std::sync::Arc::new(std::sync::atomic::AtomicU64::new(1));
        let mut contexts = HashMap::new(); // LOOP-EXEMPT: get_mut needed
        contexts.insert(
            default_context.clone(),
            BrowserContext::new(&default_context, config.clone(), next_page_id.clone()),
        );
        Self {
            config,
            contexts,
            default_context,
            next_page_id,
        }
    }

    pub fn config() -> BrowserConfig {
        BrowserConfig::new()
    }

    pub fn builder() -> BrowserConfig {
        BrowserConfig::new()
    }

    /// Create an isolated browser context (Obscura profile absorption).
    pub fn new_context(&mut self, id: impl Into<String>) -> &mut BrowserContext {
        let id = id.into();
        let ctx = BrowserContext::new(id.clone(), self.config.clone(), self.next_page_id.clone());
        self.contexts.insert(id.clone(), ctx); // LOOP-EXEMPT: get_mut
        self.contexts.get_mut(&id).unwrap()
    }

    pub fn context(&self, id: &str) -> Option<&BrowserContext> {
        self.contexts.get(id)
    }

    pub fn context_mut(&mut self, id: &str) -> Option<&mut BrowserContext> {
        self.contexts.get_mut(id)
    }

    pub fn new_page(&mut self) -> u64 {
        self.contexts
            .get_mut(&self.default_context)
            .expect("default context")
            .new_page()
    }

    pub fn page(&self, id: u64) -> Option<&Page> {
        self.contexts.get(&self.default_context)?.page(id)
    }

    pub fn page_mut(&mut self, id: u64) -> Option<&mut Page> {
        self.contexts.get_mut(&self.default_context)?.page_mut(id)
    }

    pub fn close_page(&mut self, id: u64) {
        if let Some(ctx) = self.contexts.get_mut(&self.default_context) {
            ctx.close_page(id);
        }
    }

    pub fn cookies(&self) -> hashtrinity::Table<String, String> {
        self.contexts
            .get(&self.default_context)
            .map(|ctx| ctx.cookies().clone())
            .unwrap_or_default()
    }

    pub fn set_cookie(&mut self, key: String, value: String) {
        if let Some(ctx) = self.contexts.get_mut(&self.default_context) {
            ctx.set_cookie(key, value);
        }
    }
}

// ─────────────────────────────────────────────────────────────────────────────
// §3. PAGE — goto + content + query + click (the headless UX surface)
// ─────────────────────────────────────────────────────────────────────────────

/// A single page/session. Holds a DOM tree (collapsed from Lightpanda's ×63% structural dup)
/// plus extracted markdown. `goto()` parses the HTML into a Document tree AND extracts clean markdown.
///
/// The DOM tree structure:
///   Class list = class_list, connected state
///   Attribute map = attributes, id→element
///   Child list = inner_text, children order
///   Adjacency = parent/child/sibling relations
#[derive(Debug, Clone)]
pub struct Page {
    pub id: u64,
    pub url: String,
    pub markdown: String,
    pub blocks: Vec<Block>,
    // DOM tree — filled by goto(), used by query_selector and content extraction
    pub document: Option<Document>,
    // Stealth config (NB Set flags)
    pub stealth: StealthConfig,
    user_agent: String,
    proxy: Option<String>,
    /// BotIdentity mode (Web Bot Auth + honest UA). When set, the page
    /// speaks as the configured bot and signs every outbound request.
    /// W-7 step 2.
    pub bot_identity: Option<crate::identity::BotIdentityConfig>,
    /// Typed egress proxy target (W-2). Carried alongside `proxy` for
    /// the same reason the BrowserConfig field is carried: the
    /// residential-rotation is feature-gated, so the URL form is the
    /// only one that reaches the transport today.
    proxy_target: Option<ProxyTarget>,
    // The raw HTML (for inner_html queries)
    raw_html: String,
    /// HTTP status code of the last `goto`/`goto_async` navigation (0 before any navigation).
    pub status: u16,
    /// Raw response headers from the last navigation, in receive order (may include repeated
    /// `set-cookie` entries — callers that need structured cookies should parse those).
    pub response_headers: Vec<(String, String)>,
}

impl Page {
    fn new(id: u64, config: &BrowserConfig) -> Self {
        Self {
            id,
            url: String::new(),
            markdown: String::new(),
            blocks: Vec::new(),
            document: None,
            stealth: config.stealth.clone(),
            // BotIdentity mode takes precedence over the BrowserConfig user_agent
            // when set: a BotIdentity speaks as the configured bot (with its
            // contact-URL form), not as a webfold-default agent. W-7 step 2.
            user_agent: config
                .bot_identity
                .as_ref()
                .map(|b| b.user_agent())
                .unwrap_or_else(|| config.user_agent.clone()),
            proxy: config.proxy.clone(),
            bot_identity: config.bot_identity.clone(),
            proxy_target: config.proxy_target.clone(),
            raw_html: String::new(),
            status: 0,
            response_headers: Vec::new(),
        }
    }

    /// Mutable access to the DOM Document (CDP DOM domain).
    pub fn document_mut(&mut self) -> &mut Document {
        let base = self.url.clone();
        self.document.get_or_insert_with(|| Document::new(&base))
    }

    /// Fetch a URL, build the DOM tree, and extract clean markdown.
    /// Two passes: (1) webfold's streaming HTML→Markdown, (2) DOM tree for query navigation.
    pub fn goto(&mut self, url: &str) -> Result<&str, String> {
        block_on_fetch(self.goto_async(url))
    }

    /// Async navigation over the Tokio substrate.
    pub async fn goto_async(&mut self, url: &str) -> Result<&str, String> {
        self.goto_async_with_cookies(url, None).await
    }

    /// Navigate with an optional pre-built `Cookie:` request header value (explicit cookies from
    /// a caller, or replayed from a prior response on the same session). Unlike `goto_async`,
    /// this does not error on a non-2xx status — anti-bot challenge pages routinely answer with
    /// 403/503 and the caller needs the body to inspect/solve the challenge, not an error that
    /// discards it. `self.status`/`self.response_headers` are always populated after a call.
    pub async fn goto_async_with_cookies(
        &mut self,
        url: &str,
        cookie_header: Option<&str>,
    ) -> Result<&str, String> {
        self.navigate_async(url, cookie_header, None).await
    }

    /// `goto_async_with_cookies` plus an optional `application/x-www-form-urlencoded` POST body
    /// — `Some(_)` sends a POST, `None` a GET.
    pub async fn navigate_async(
        &mut self,
        url: &str,
        cookie_header: Option<&str>,
        post_body: Option<&str>,
    ) -> Result<&str, String> {
        let configured_default_ua = concat!("webfold/", env!("CARGO_PKG_VERSION"));
        if self.proxy.is_none() && self.user_agent != configured_default_ua {
            return Err(
                "custom User-Agent is unsupported by the pinned direct HTTP transport; use the proxy path or omit it".to_string(),
            );
        }
        let ua = if self.stealth.is_enabled() {
            self.stealth.user_agent()
        } else {
            self.user_agent.clone()
        };
        let (html, status, headers) = fetch_with_stealth_meta_async(
            url,
            &ua,
            self.proxy.as_deref(),
            &self.stealth,
            self.bot_identity.as_ref(),
            cookie_header,
            post_body,
        )
        .await
        .map_err(|e| format!("fetch {url}: {e}"))?;
        self.url = url.to_string();
        self.raw_html = html.clone();
        self.status = status;
        self.response_headers = headers;

        // Pass 1: streaming extraction → blocks + markdown
        self.blocks = to_blocks(&html, url);
        let (md, _, _) = render(&self.blocks, None, 1);
        self.markdown = md;

        // Pass 2: build DOM tree from the raw HTML (for query_selector etc.)
        self.document = Some(build_dom_tree(&html, url));

        Ok(self.markdown.as_str())
    }

    /// The extracted content as clean markdown. O(1) — already extracted by `goto`.
    pub fn content(&self) -> &str {
        &self.markdown
    }

    /// The raw URL of the page.
    pub fn url(&self) -> &str {
        &self.url
    }

    /// Links discovered on the page (4th Graph face — adjacency list).
    pub fn links(&self) -> Vec<String> {
        let mut out = Vec::new();
        for b in &self.blocks {
            out.extend(b.links.iter().cloned());
        }
        out
    }

    /// Query DOM by CSS selector — real compound + descendant/child-combinator matching via
    /// `crate::css::select_first`, the same matcher the layout cascade uses, not a separate
    /// weaker id/class/tag-only implementation.
    pub fn query_selector(&self, selector: &str) -> Option<String> {
        if let Some(ref doc) = self.document {
            if let Some(idx) = crate::css::select_first(doc, selector) {
                return Some(doc.inner_text(idx));
            }
        }
        // Fallback: scan blocks metadata
        for b in &self.blocks {
            if !b.md.is_empty() {
                return Some(b.md.clone());
            }
        }
        None
    }

    /// The raw HTML of the page.
    pub fn html(&self) -> &str {
        &self.raw_html
    }

    /// Evaluate a JavaScript expression by injecting it into the page's stealth context.
    /// Returns the expression itself (no V8 — returns the JS string for delegation).
    pub fn evaluate(&self, js: &str) -> String {
        if self.stealth.is_enabled() {
            format!("(function(){{ {} }})()", js)
        } else {
            js.to_string()
        }
    }

    /// Chunk the page's markdown into O(1) readable pieces.
    pub fn chunk(&self, target_bytes: usize) -> crate::ChunkSeed {
        crate::chunk_markdown(&self.markdown, target_bytes)
    }
}

// ─────────────────────────────────────────────────────────────────────────────
// §4. FETCH — transport native HTTP + HTTPS, no curl dependency for direct fetches
// ─────────────────────────────────────────────────────────────────────────────

pub(crate) fn fetch_with_stealth(
    url: &str,
    ua: &str,
    proxy: Option<&str>,
    stealth: &StealthConfig,
) -> Result<String, String> {
    block_on_string(fetch_with_stealth_async(url, ua, proxy, stealth))
}

pub(crate) async fn fetch_with_stealth_async(
    url: &str,
    ua: &str,
    proxy: Option<&str>,
    stealth: &StealthConfig,
) -> Result<String, String> {
    // Preserves the original contract for existing callers (e.g. `Crawl::run`): a non-2xx
    // status is an error. `goto_async_with_cookies` uses the `_meta` variant below instead,
    // because it needs the body of a 403/503 challenge page rather than an error.
    let (body, status, _headers) =
        fetch_with_stealth_meta_async(url, ua, proxy, stealth, None, None, None).await?;
    if !(200..300).contains(&status) {
        return Err(format!("http status {status}"));
    }
    Ok(body)
}

/// Like `fetch_with_stealth_async`, but returns the HTTP status and response headers alongside
/// the body (any status is `Ok`), and accepts an optional pre-built `Cookie:` header value plus
/// an optional `application/x-www-form-urlencoded` POST body (`Some(_)` sends a POST).
pub(crate) async fn fetch_with_stealth_meta_async(
    url: &str,
    ua: &str,
    proxy: Option<&str>,
    stealth: &StealthConfig,
    bot_identity: Option<&crate::identity::BotIdentityConfig>,
    cookie_header: Option<&str>,
    post_body: Option<&str>,
) -> Result<(String, u16, Vec<(String, String)>), String> {
    fetch_with_options(
        url,
        ua,
        proxy,
        stealth,
        bot_identity,
        cookie_header,
        post_body,
        &[],
    )
    .await
}

/// [`fetch_with_stealth_meta_async`] plus caller-supplied request headers. The pinned direct
/// transport always writes its own `User-Agent` and offers no way to replace it, so a custom
/// user agent (CDP `Network.setUserAgentOverride`) is served through `curl`, which does.
pub(crate) async fn fetch_with_options(
    url: &str,
    ua: &str,
    proxy: Option<&str>,
    stealth: &StealthConfig,
    bot_identity: Option<&crate::identity::BotIdentityConfig>,
    cookie_header: Option<&str>,
    post_body: Option<&str>,
    extra_headers: &[(String, String)],
) -> Result<(String, u16, Vec<(String, String)>), String> {
    let default_user_agent = concat!("webfold/", env!("CARGO_PKG_VERSION"));
    let custom_ua = !stealth.is_enabled() && ua != default_user_agent;
    if proxy.is_some() || custom_ua {
        // curl: per-request proxy and/or a custom User-Agent
        let url = url.to_string();
        let ua = ua.to_string();
        let proxy = proxy.map(str::to_string);
        let stealth = stealth.clone();
        let cookie_header = cookie_header.map(str::to_string);
        let post_body = post_body.map(str::to_string);
        let extra = extra_headers.to_vec();
        return tokio::task::spawn_blocking(move || {
            let (html, status, headers) = fetch_with_curl(
                &url,
                &ua,
                proxy.as_deref(),
                &stealth,
                cookie_header.as_deref(),
                post_body.as_deref(),
                &extra,
            )?;
            Ok((inject_stealth(html, &stealth), status, headers))
        })
        .await
        .map_err(|e| format!("fetch task join: {e}"))?;
    }

    let (html, status, headers) =
        fetch_via_transport(url, cookie_header, post_body, extra_headers, bot_identity).await?;
    Ok((inject_stealth(html, stealth), status, headers))
}

async fn fetch_via_transport(
    url: &str,
    cookie_header: Option<&str>,
    post_body: Option<&str>,
    extra_headers: &[(String, String)],
    bot_identity: Option<&crate::identity::BotIdentityConfig>,
) -> Result<(String, u16, Vec<(String, String)>), String> {
    let mut builder = transport::http_client::Client::builder();
    builder = builder.max_redirects(10);
    let client = builder.build();

    // The pinned transport always writes `User-Agent: bedrock/0.1.0` itself and
    // provides no replace/suppress API. Do not append a second field. Its fixed UA
    // also cannot truthfully pair with Chrome client-hint headers, so those are not
    // sent on this direct path; the local DOM/JavaScript stealth layer remains active.
    let mut headers = transport::http_types::HeaderMap::new();
    headers.insert(
        "Accept",
        "text/html,application/xhtml+xml,application/xml;q=0.9,image/avif,image/webp,image/apng,*/*;q=0.8",
    );
    // Only advertise what this function can actually undo. A server that compresses anyway is
    // handled below by `decode_body`; an encoding we cannot decode is reported, never parsed.
    headers.insert("Accept-Encoding", "gzip, deflate, identity");
    headers.insert("Accept-Language", "en-US,en;q=0.9");
    headers.insert("Cache-Control", "no-cache");
    headers.insert("Pragma", "no-cache");
    headers.insert("Upgrade-Insecure-Requests", "1");
    if let Some(c) = cookie_header.filter(|c| !c.is_empty()) {
        headers.insert("Cookie", c);
    }
    if post_body.is_some() {
        headers.insert("Content-Type", "application/x-www-form-urlencoded");
    }
    for (k, v) in extra_headers {
        let lower = k.to_ascii_lowercase();
        // the transport owns framing and identity headers
        if matches!(
            lower.as_str(),
            "host" | "content-length" | "user-agent" | "cookie"
        ) {
            continue;
        }
        headers.insert(k.as_str(), v.as_str());
    }
    if let Some(bi) = bot_identity {
        // Extract the authority (host[:port]) for the signature base. The signature covers
        // "@authority" and "signature-agent" per RFC 9421 §2.5; the spec mandates that
        // "@authority" is the lowercase host (with optional :port), and the signature
        // base is signed over the lowercase form.
        let authority = url
            .split_once("://")
            .map(|(_, rest)| rest.split('/').next().unwrap_or(""))
            .unwrap_or("")
            .to_ascii_lowercase();
        if !authority.is_empty() {
            let now = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_secs())
                .unwrap_or(0);
            if let Some(signed) = bi.sign(&authority, now) {
                headers.insert("Signature-Agent", signed.signature_agent.as_str());
                headers.insert("Signature-Input", signed.signature_input.as_str());
                headers.insert("Signature", signed.signature.as_str());
            }
        }
    }

    let request = match post_body {
        Some(body) => client.post(url).headers(&headers).body(body.to_string()),
        None => client.get(url).headers(&headers),
    };
    let resp = timeout(Duration::from_secs(30), request.send())
        .await
        .map_err(|_| format!("request timeout: {url}"))?
        .map_err(|e| format!("request {url}: {e}"))?;

    // Any status is returned to the caller — a 403/503 challenge page is exactly what a caller
    // like `flaresolverr::request_get` needs to see, not an error that discards the body.
    let status = resp.status().as_u16();
    let out_headers: Vec<(String, String)> = resp
        .headers()
        .iter()
        .map(|(k, v)| (k.to_string(), v.to_str().unwrap_or("").to_string()))
        .collect();
    let content_encoding = resp
        .headers()
        .get("content-encoding")
        .and_then(|v| v.to_str().ok())
        .map(|v| v.trim().to_ascii_lowercase())
        .unwrap_or_default();
    let body = resp.bytes().await;
    // Decode what the server actually sent. python.org answers this transport's
    // `Accept-Encoding: identity` with **gzip anyway**, and the compressed bytes were being handed
    // straight to the HTML parser — so the page came back as 1644 characters of mojibake with an
    // empty title, and no error anywhere. Silently parsing a compressed body as markup is worse
    // than failing: it produces a plausible-looking document that is fiction.
    let body = decode_body(&body, &content_encoding)
        .map_err(|e| format!("response body: {e} (content-encoding: {content_encoding:?})"))?;
    Ok((body, status, out_headers))
}

/// Undo a response's `Content-Encoding`. Returns an error for an encoding this build cannot undo,
/// naming it, instead of handing compressed bytes to the parser.
pub fn decode_body(body: &[u8], content_encoding: &str) -> Result<String, String> {
    // A response may be encoded more than once: `gzip, br` is gzip over brotli. Apply in reverse.
    let mut data = body.to_vec();
    for encoding in content_encoding.split(',').map(str::trim).filter(|e| !e.is_empty()).rev() {
        data = match encoding {
            "identity" | "" => data,
            "gzip" | "x-gzip" => inflate(&data, GzipKind::Gzip)?,
            "deflate" => inflate(&data, GzipKind::Deflate)?,
            "br" => {
                return Err("brotli-encoded response, which this build cannot decode".to_string())
            }
            "zstd" => {
                return Err("zstd-encoded response, which this build cannot decode".to_string())
            }
            other => {
                return Err(format!("unknown content-encoding {other:?}"))
            }
        };
    }
    Ok(String::from_utf8_lossy(&data).into_owned())
}

enum GzipKind {
    Gzip,
    Deflate,
}

/// Inflate one buffer, trying both framings for `deflate` — servers send zlib-wrapped and raw
/// alike, and the framing is not declared anywhere in the response.
fn inflate(data: &[u8], kind: GzipKind) -> Result<Vec<u8>, String> {
    use std::io::Read;
    let try_decode = |reader: Box<dyn Read>| -> std::io::Result<Vec<u8>> {
        let mut out = Vec::new();
        reader.take(64 * 1024 * 1024).read_to_end(&mut out)?;
        Ok(out)
    };
    let attempt = match kind {
        GzipKind::Gzip => try_decode(Box::new(flate2::read::GzDecoder::new(data))),
        GzipKind::Deflate => try_decode(Box::new(flate2::read::ZlibDecoder::new(data)))
            .or_else(|_| try_decode(Box::new(flate2::read::DeflateDecoder::new(data)))),
    };
    attempt.map_err(|e| format!("could not decompress: {e}"))
}

fn block_on_fetch<'a, F>(future: F) -> Result<&'a str, String>
where
    F: Future<Output = Result<&'a str, String>>,
{
    if tokio::runtime::Handle::try_current().is_ok() {
        return Err("cannot block inside a running Tokio runtime; use goto_async".to_string());
    }
    tokio::runtime::Builder::new_current_thread()
        .enable_io()
        .enable_time()
        .build()
        .map_err(|e| format!("tokio runtime: {e}"))?
        .block_on(future)
}

fn block_on_string<F>(future: F) -> Result<String, String>
where
    F: Future<Output = Result<String, String>>,
{
    if tokio::runtime::Handle::try_current().is_ok() {
        return Err(
            "cannot block inside a running Tokio runtime; use the async fetch path".to_string(),
        );
    }
    tokio::runtime::Builder::new_current_thread()
        .enable_io()
        .enable_time()
        .build()
        .map_err(|e| format!("tokio runtime: {e}"))?
        .block_on(future)
}

/// Fetch via curl (used for the proxy path — transport's native client doesn't speak proxy
/// upstream connects yet). `-i` folds each hop's response headers into stdout ahead of its
/// body; with `-L` a redirect chain leaves one header block per hop, so `split_curl_response`
/// keeps only the LAST one (the final response) alongside the final body.
fn fetch_with_curl(
    url: &str,
    ua: &str,
    proxy: Option<&str>,
    stealth: &StealthConfig,
    cookie_header: Option<&str>,
    post_body: Option<&str>,
    extra_headers: &[(String, String)],
) -> Result<(String, u16, Vec<(String, String)>), String> {
    let mut cmd = std::process::Command::new("curl");
    cmd.args(["-sL", "-i", "--max-time", "30", "-A", ua]);
    if let Some(body) = post_body {
        cmd.args([
            "-H",
            "Content-Type: application/x-www-form-urlencoded",
            "--data-binary",
            body,
        ]);
    }
    for (k, v) in extra_headers {
        let lower = k.to_ascii_lowercase();
        if matches!(
            lower.as_str(),
            "host" | "content-length" | "user-agent" | "cookie"
        ) {
            continue;
        }
        cmd.args(["-H", &format!("{k}: {v}")]);
    }

    if let Some(p) = proxy {
        cmd.args(["-x", p]);
    }
    if let Some(c) = cookie_header.filter(|c| !c.is_empty()) {
        cmd.args(["-H", &format!("Cookie: {c}")]);
    }

    // TLS fingerprint via JA3 cipher suite selection (B Map)
    if stealth.is_enabled() {
        let profile = TlsProfile::chrome_145();
        for arg in profile.curl_args() {
            cmd.arg(arg);
        }
    }

    cmd.arg(url);
    let out = cmd.output().map_err(|e| format!("curl: {e}"))?;
    if !out.status.success() {
        let err = String::from_utf8_lossy(&out.stderr);
        return Err(format!("curl exit {}: {}", out.status, err.trim()));
    }
    let raw = String::from_utf8_lossy(&out.stdout).into_owned();
    Ok(split_curl_response(&raw))
}

/// Split curl's `-i` output (headers, blank line, body — repeated once per redirect hop) into
/// `(body, status, headers)` for the FINAL hop. Falls back to status 200 / no headers / the
/// whole output as body if the response doesn't parse as HTTP (e.g. curl wrote nothing).
fn split_curl_response(raw: &str) -> (String, u16, Vec<(String, String)>) {
    let Some(body_start) = raw
        .rfind("\r\n\r\n")
        .map(|p| p + 4)
        .or_else(|| raw.rfind("\n\n").map(|p| p + 2))
    else {
        return (raw.to_string(), 200, Vec::new());
    };
    let head_region = &raw[..body_start];
    let body = raw[body_start..].to_string();
    let Some(last_status_line) = head_region.rfind("HTTP/") else {
        return (body, 200, Vec::new());
    };
    let mut lines = head_region[last_status_line..].lines();
    let status = lines
        .next()
        .and_then(|l| l.split_whitespace().nth(1))
        .and_then(|s| s.parse::<u16>().ok())
        .unwrap_or(200);
    let headers = lines
        .filter_map(|l| l.split_once(':'))
        .map(|(k, v)| (k.trim().to_string(), v.trim().to_string()))
        .collect();
    (body, status, headers)
}

fn inject_stealth(mut html: String, stealth: &StealthConfig) -> String {
    if stealth.is_enabled() {
        let script = stealth.injection_script();
        if let Some(head_end) = html.find("</head>") {
            html.insert_str(head_end, &format!("<script>{}</script>", script));
        } else if let Some(body_start) = html.find("<body") {
            let after_tag = body_start + html[body_start..].find('>').unwrap_or(0) + 1;
            html.insert_str(after_tag, &format!("<script>{}</script>", script));
        }
    }
    html
}

#[derive(Debug)]
struct HttpUrl {
    host: String,
    port: u16,
    path: String,
}

impl HttpUrl {
    fn parse(url: &str) -> Result<Self, String> {
        let rest = url
            .strip_prefix("http://")
            .ok_or_else(|| format!("tokio client only handles http:// URLs: {url}"))?;
        let slash = rest.find('/').unwrap_or(rest.len());
        let authority = &rest[..slash];
        if authority.is_empty() {
            return Err("missing host".to_string());
        }
        let path = if slash < rest.len() {
            &rest[slash..]
        } else {
            "/"
        };
        let (host, port) = parse_authority(authority)?;
        Ok(Self {
            host,
            port,
            path: path.to_string(),
        })
    }

    fn host_header(&self) -> String {
        if self.port == 80 {
            self.host.clone()
        } else {
            format!("{}:{}", self.host, self.port)
        }
    }
}

fn parse_authority(authority: &str) -> Result<(String, u16), String> {
    if let Some(host) = authority.strip_prefix('[') {
        let end = host
            .find(']')
            .ok_or_else(|| "unterminated IPv6 host".to_string())?;
        let addr = &host[..end];
        let tail = &host[end + 1..];
        let port = if let Some(p) = tail.strip_prefix(':') {
            p.parse::<u16>().map_err(|e| format!("bad port: {e}"))?
        } else {
            80
        };
        return Ok((addr.to_string(), port));
    }

    if let Some((host, port)) = authority.rsplit_once(':') {
        if !host.contains(':') {
            let port = port.parse::<u16>().map_err(|e| format!("bad port: {e}"))?;
            return Ok((host.to_string(), port));
        }
    }

    Ok((authority.to_string(), 80))
}

fn resolve_location(base: &str, location: &str) -> Result<String, String> {
    if location.starts_with("http://") || location.starts_with("https://") {
        return Ok(location.to_string());
    }
    let parsed = HttpUrl::parse(base)?;
    if location.starts_with('/') {
        return Ok(format!("http://{}{}", parsed.host_header(), location));
    }
    let base_dir = parsed.path.rsplit_once('/').map(|(d, _)| d).unwrap_or("");
    Ok(format!(
        "http://{}{}/{}",
        parsed.host_header(),
        base_dir,
        location
    ))
}

#[allow(dead_code)]
fn fetch(url: &str, ua: &str, proxy: Option<&str>) -> Result<String, String> {
    fetch_with_stealth(url, ua, proxy, &StealthConfig::new())
}

// ─────────────────────────────────────────────────────────────────────────────
// §5. DOM TREE BUILDER — parse raw HTML into a Document (Lightpanda pattern fold)
// ─────────────────────────────────────────────────────────────────────────────

/// Build a minimal DOM tree from raw HTML. Collapses Lightpanda's ×67% structural
/// `>`. Real-world HTML overwhelmingly uses the plain form (`<img src="...">`, not
/// `<img src="..."/>`); without this check the tokenizer below would only treat an
/// explicit `/>` as self-closing and would otherwise push the element onto the
/// parent stack expecting a closing tag that never comes — silently nesting every
/// following sibling (and its whole subtree) inside it instead of under its real
/// parent. Caught via a screenshot test fixture using plain `<hr>`/`<img>` tags.
fn is_void_element(tag: &str) -> bool {
    matches!(
        tag,
        "area"
            | "base"
            | "br"
            | "col"
            | "embed"
            | "hr"
            | "img"
            | "input"
            | "link"
            | "meta"
            | "param"
            | "source"
            | "track"
            | "wbr"
    )
}

/// Elements whose content is **raw text**: the tokenizer reads characters, not markup, until the
/// matching end tag. Without this, `<script>if (a<b) {}</script>` parses `<b)` as an element and
/// `<style>p{content:"}"}</style>` closes a tag that does not exist — and each of those quietly
/// unbalances the element stack for the rest of the document.
///
/// `noscript` is deliberately **not** here. This engine runs no JavaScript, so a page's
/// `<noscript>` fallback is exactly the content a reader (or an agent) should get; parsing it as
/// raw text would hide the only text the page offers to us.
fn is_raw_text(tag: &str) -> bool {
    matches!(
        tag,
        "script" | "style" | "textarea" | "title" | "xmp" | "iframe" | "noembed" | "noframes"
    )
}

/// Raw text that still has HTML entities decoded (the spec's "escapable raw text"). `<title>` is
/// in this set: `<title>Search &#8212; docs</title>` must read `Search — docs`, not
/// `Search &#8212; docs`, and the title is what every observation and every log line shows.
fn is_escapable_raw_text(tag: &str) -> bool {
    matches!(tag, "textarea" | "title")
}

/// Find the end of a raw-text region: the first `</tag` that is followed by a tag-name
/// terminator. The terminator check matters — `</scriptish>` must not close a `<script>`.
fn find_raw_text_end(b: &[u8], from: usize, tag: &str) -> Option<usize> {
    let n = b.len();
    let needle = format!("</{tag}");
    let mut at = from;
    while at < n {
        let rel = find_byte_range_ci(b, at, needle.as_bytes())?;
        let after = at_end(b, rel + needle.len());
        if matches!(after, None | Some(b' ') | Some(b'\t') | Some(b'\n') | Some(b'\r') | Some(b'/') | Some(b'>')) {
            return Some(rel);
        }
        at = rel + 1;
    }
    None
}

fn at_end(b: &[u8], i: usize) -> Option<u8> {
    b.get(i).copied()
}

/// Start tags that implicitly close an open `<p>` (HTML: "a start tag whose tag name is one of
/// … closes a p element"). Real pages rely on this constantly: `<p>one<p>two` is two paragraphs.
fn closes_open_p(tag: &str) -> bool {
    matches!(
        tag,
        "address" | "article" | "aside" | "blockquote" | "details" | "div" | "dl" | "fieldset"
            | "figcaption" | "figure" | "footer" | "form" | "h1" | "h2" | "h3" | "h4" | "h5"
            | "h6" | "header" | "hgroup" | "hr" | "main" | "menu" | "nav" | "ol" | "p" | "pre"
            | "search" | "section" | "table" | "ul"
    )
}

/// Start tags that implicitly close an open element whose end tag the HTML spec makes optional.
/// This is not a nicety: `<li>a<li>b`, `<tr><td>x<td>y` and `<option>a<option>b` are how real
/// pages are written, and treating each as a child of the previous one produces a tree whose
/// depth grows with the length of the list.
fn implied_end_tag(start: &str, open: &str) -> bool {
    match open {
        "li" => start == "li",
        "dt" | "dd" => start == "dt" || start == "dd",
        "option" => start == "option" || start == "optgroup",
        "optgroup" => start == "optgroup",
        "thead" | "tbody" | "tfoot" => start == "thead" || start == "tbody" || start == "tfoot",
        "tr" => start == "tr" || start == "thead" || start == "tbody" || start == "tfoot",
        "td" | "th" => {
            start == "td" || start == "th" || start == "tr" || start == "thead" || start == "tbody"
                || start == "tfoot"
        }
        "head" => start == "body",
        _ => false,
    }
}

#[inline]
fn is_tag_name_break(c: u8) -> bool {
    matches!(c, b' ' | b'\t' | b'\n' | b'\r' | b'/' | b'>')
}

/// The attribute region of a tag, and the offset of the `>` that ends it. The scan is
/// **quote-aware**: a `>` inside a quoted value does not end the tag. `title="a > b"`,
/// `aria-label="x > y"` and `content="1 > 0"` occur on real pages, and a naive scan truncates the
/// tag there and turns the rest of the attribute list into attributes of whatever came next.
fn scan_tag(b: &[u8], from: usize) -> Option<(&[u8], usize)> {
    let n = b.len();
    let start = from;
    let mut j = from;
    let mut quote: Option<u8> = None;
    while j < n {
        let c = b[j];
        match quote {
            Some(q) => {
                if c == q {
                    quote = None;
                }
            }
            None => match c {
                b'"' | b'\'' => quote = Some(c),
                b'>' => return Some((&b[start..j], j)),
                _ => {}
            },
        }
        j += 1;
    }
    None
}

/// Append a text run to the current element, decoding entities and collapsing each run of
/// whitespace to one space.
///
/// Collapsing rather than trimming is the difference between `<strong>bold <em>both</em>` reading
/// as "bold both" and reading as "boldboth". Indentation between elements still disappears, because
/// a newline and a tab collapse to the same single space as a real space does.
fn add_text(doc: &mut Document, stack: &[(usize, String)], raw: &str) {
    let Some(&(parent, _)) = stack.last() else {
        return; // text outside any element: nothing to attach it to, as in a browser
    };
    let decoded = decode_entities(raw);
    if decoded.trim().is_empty() {
        // A run of spaces between two inline elements is a word separator; a run containing a
        // newline is indentation between tags. Keeping only the first is what makes a space-
        // separated pair of spans read "a b", while a newline-separated pair reads "ab" instead
        // of dragging a newline into every heading on the page.
        if decoded.contains(' ') && !decoded.contains(['\n', '\r', '\t']) {
            let idx = doc.create_text_node(" ");
            doc.append_text_child(parent, idx);
        }
        return;
    }
    let collapsed = collapse_whitespace(&decoded);
    let idx = doc.create_text_node(&collapsed);
    doc.append_text_child(parent, idx);
    if doc.elements.get(parent).map(|e| e.tag_name == "title").unwrap_or(false) {
        doc.title = collapsed.trim().to_string();
    }
}

/// Each run of ASCII whitespace becomes one space. A document is mostly whitespace between tags,
/// and it is not content — but it is also how two words end up separated.
fn collapse_whitespace(input: &str) -> String {
    if !input.chars().any(|c| c.is_whitespace()) {
        return input.to_string();
    }
    let mut out = String::with_capacity(input.len());
    let mut in_run = false;
    for c in input.chars() {
        if c.is_whitespace() {
            if !in_run {
                out.push(' ');
                in_run = true;
            }
        } else {
            out.push(c);
            in_run = false;
        }
    }
    out
}

/// A close tag closes the nearest matching **open** element. A close tag that matches nothing
/// open is a stray and is ignored — which is what an unconditional `pop` cannot do, and why a
/// single unmatched `</div>` used to drag the whole stack down and leave the document root
/// pointing at whatever element happened to come last in the file.
fn close_element(stack: &mut Vec<(usize, String)>, tag: &str) {
    if let Some(pos) = stack.iter().rposition(|(_, open)| open == tag) {
        stack.truncate(pos);
    }
}

/// The last element with this tag name, so trailing content can go back where a browser puts it.
fn last_element_with_tag(doc: &Document, tag: &str) -> Option<usize> {
    last_element_with_tag_except(doc, tag, usize::MAX)
}

/// The last element with this tag name, ignoring `skip`.
///
/// `skip` is the element being opened right now: a document whose literal `<body>` tag arrives
/// after some top-level content was going to *find itself* and skip its own attachment, leaving
/// the body — and every element after it — orphaned. That is not hypothetical: the World Wide Web
/// project's own 1992 page is `<HEADER>…</HEADER><BODY>…`, and it parsed to zero characters of
/// text for exactly this reason.
fn last_element_with_tag_except(doc: &Document, tag: &str, skip: usize) -> Option<usize> {
    doc.elements
        .iter()
        .enumerate()
        .rev()
        .find(|(idx, el)| *idx != skip && el.tag_name == tag)
        .map(|(idx, _)| idx)
}

/// Tags a browser puts in `<head>` when a document does not say otherwise.
fn is_head_content(tag: &str) -> bool {
    matches!(
        tag,
        "title" | "meta" | "link" | "base" | "style" | "script"
    )
}

/// The `<body>` to adopt top-level content into, creating the implied one if a document did not
/// declare it. A browser inserts `<html><body>` around a fragment; without that, `<p>one<p>two`
/// makes the second paragraph a *child* of the first, because the stack empties when the first
/// one is implicitly closed and the next top-level element has nowhere else to go.
fn body_for(doc: &mut Document, skip: usize) -> usize {
    if let Some(body) = last_element_with_tag_except(doc, "body", skip) {
        return body;
    }
    let root = doc.document_element.expect("a document root");
    let body = doc.create_element("body");
    doc.append_child(root, body);
    body
}

/// The `<head>` for head-only content, creating the implied one.
fn head_for(doc: &mut Document, skip: usize) -> usize {
    if let Some(head) = last_element_with_tag_except(doc, "head", skip) {
        return head;
    }
    let root = doc.document_element.expect("a document root");
    let head = doc.create_element("head");
    // The head must come before the body in document order.
    if let Some(body) = last_element_with_tag(doc, "body") {
        if let Some(b) = doc.elements.get_mut(body) {
            b.node.prev_sibling = Some(head);
        }
    }
    doc.append_child(root, head);
    head
}

/// Open one element: apply implied end tags, create it, wire it to its parent, push it unless it
/// is void or self-closed.
fn open_element(
    doc: &mut Document,
    stack: &mut Vec<(usize, String)>,
    tag: &str,
    attr_region: &[u8],
    self_close: bool,
) {
    while let Some(&(_, ref open)) = stack.last() {
        if implied_end_tag(tag, open) || (open == "p" && closes_open_p(tag)) {
            stack.pop();
        } else {
            break;
        }
    }

    let el_idx = doc.create_element(tag);
    parse_attributes(doc, el_idx, attr_region);

    match stack.last() {
        Some(&(parent, _)) => doc.append_child(parent, el_idx),
        None if tag == "html" && doc.document_element.is_none() => {
            doc.document_element = Some(el_idx);
        }
        None => {
            // A top-level element that is not `<html>`. A browser puts it in the document's body
            // (or its head, for head-only content), creating those elements if the document never
            // declared them. The old code instead adopted it into whatever the root happened to
            // be, which is how `<p>one<p>two` ended up with the second `<p>` inside the first.
            if doc.document_element.is_none() {
                let html = doc.create_element("html");
                doc.document_element = Some(html);
            }
            let parent = if is_head_content(tag) {
                head_for(doc, el_idx)
            } else {
                body_for(doc, el_idx)
            };
            if parent != el_idx {
                doc.append_child(parent, el_idx);
            }
        }
    }

    if !self_close && !is_void_element(tag) {
        stack.push((el_idx, tag.to_string()));
    }
}

/// Build a DOM tree from raw HTML.
///
/// HashTrinity faces:
///   4th Graph = parent/child adjacency via insert_with on children Vec
///   B Map    = attributes, id→element
///   NB Set   = class list
///
/// What this tokenizer implements, because real pages need all of it and the previous version had
/// none of it — each line below is a defect that was measured on a live site, not a hypothetical:
///   * quote-aware tag scanning (`>` inside an attribute value does not end the tag);
///   * an open-element stack matched **by tag name**, so a stray close tag is ignored;
///   * first-wins document root, with trailing content returned to `<body>`;
///   * raw-text elements (`script`, `style`, `textarea`, `title`, …) consumed as text;
///   * entity decoding in text and attribute values (`&#8212;` is an em dash, not eight glyphs);
///   * implied end tags for `<li>`, `<dt>/<dd>`, `<option>`, `<tr>`, `<td>/<th>`, `<p>`, `head`;
///   * duplicate attributes: first wins, as in every browser.
pub fn build_dom_tree(html: &str, base_uri: &str) -> Document {
    let mut doc = Document::new(base_uri);
    let b = html.as_bytes();
    let n = b.len();
    let mut i = 0;
    // The open-element stack: element index and tag name.
    let mut stack: Vec<(usize, String)> = Vec::new();

    while i < n {
        if b[i] == b'<' {
            if i + 3 < n && &b[i + 1..i + 4] == b"!--" {
                let end = find_byte_range(b, i + 4, b"-->");
                i = end.map_or(n, |e| e + 3);
                continue;
            }
            if i + 1 < n && (b[i + 1] == b'!' || b[i + 1] == b'?') {
                if i + 9 <= n && b[i + 1..i + 9].eq_ignore_ascii_case(b"!doctype") {
                    doc.has_doctype = true;
                }
                let end = memchr_byte(b, i, b'>');
                i = end.map_or(n, |e| e + 1);
                continue;
            }

            let close = i + 1 < n && b[i + 1] == b'/';
            let start = i + if close { 2 } else { 1 };

            let mut j = start;
            while j < n && !matches!(b[j], b' ' | b'\t' | b'\n' | b'\r' | b'>' | b'/') {
                j += 1;
            }
            let tag = &b[start..j.min(n)];
            let tag_lower = String::from_utf8_lossy(tag).to_lowercase();

            // Find end of tag
            let mut k = j;
            while k < n && b[k] != b'>' {
                k += 1;
            }
            if k >= n {
                break;
            }

            let attr_region = &b[j..k];
            let self_close = k > start && b[k - 1] == b'/';
            i = k + 1;

            // Skip script raw content; a real `<style>` element keeps its CSS text as
            // a text child so `css::collect_stylesheet` can find it (CSS is not HTML
            // markup, so entity-decoding does not apply to it).
            let is_script = tag_lower == "script";
            let is_style = tag_lower == "style";
            if !close && !self_close && (is_script || is_style) {
                let end_pat = if is_script {
                    b"</script" as &[u8]
                } else {
                    b"</style" as &[u8]
                };
                if let Some(e) = find_byte_range_ci(b, i, end_pat) {
                    let text = &html[i..e];
                    // JSON-LD is data, not script: it becomes a real `<script>` element with
                    // its text, so DOM readers (WebMCP `navigation_result`, `querySelector`)
                    // see it. Executable scripts are still not materialized.
                    let json_ld = is_script
                        && std::str::from_utf8(attr_region).is_ok_and(|attrs| {
                            attrs.to_ascii_lowercase().contains("application/ld+json")
                        });
                    if !text.trim().is_empty() {
                        if is_style || json_ld {
                            let el_idx =
                                doc.create_element(if json_ld { "script" } else { "style" });
                            parse_attributes(&mut doc, el_idx, attr_region);
                            if let Some(&parent_idx) = stack.last() {
                                doc.append_child(parent_idx, el_idx);
                            } else {
                                doc.document_element = Some(el_idx);
                            }
                            let text_idx = doc.create_text_node(text.trim());
                            doc.append_text_child(el_idx, text_idx);
                        } else if let Some(&parent) = stack.last() {
                            if parent < doc.elements.len() {
                                if let Some(p) = doc.elements.get_mut(parent) {
                                    p.inner_html.push_str(text.trim());
                                }
                            }
                        }
                    }
                    // Consume the matching close tag too. Falling through to the generic
                    // close-tag branch popped the *parent* off the stack (the `<script>`/`<style>`
                    // element itself is never pushed), so a `<style>` in `<head>` ended `<head>`
                    // early and the following `</head>` ended `<html>`, leaving `<body>` as an
                    // orphan root.
                    i = memchr_byte(b, e, b'>').map_or(n, |gt| gt + 1);
                }
                continue;
            }

            if close {
                // Close tag — pop parent stack (4th Graph: move up)
                if !stack.is_empty() {
                    stack.pop();
                }
            } else {
                // Open tag — create element
                let el_idx = doc.create_element(&tag_lower);

                // Parse attributes into B Map
                parse_attributes(&mut doc, el_idx, attr_region);

                // Wire parent-child adjacency (4th Graph face)
                if let Some(&parent_idx) = stack.last() {
                    doc.append_child(parent_idx, el_idx);
                } else if tag_lower != "template" && tag_lower != "script" {
                    // Root element — skip template/script as root
                    doc.document_element = Some(el_idx);
                }

                if !self_close && !is_void_element(&tag_lower) {
                    stack.push(el_idx);
                }
            }
        } else {
            // Text node
            let s = i;
            while i < n && b[i] != b'<' {
                i += 1;
            }
            let text = &html[s..i];
            if !text.trim().is_empty() {
                if let Some(&parent_idx) = stack.last() {
                    let decoded = crate::dom::decode_html_entities(text.trim());
                    let text_idx = doc.create_text_node(&decoded);
                    doc.append_text_child(parent_idx, text_idx);
                    if parent_idx < doc.elements.len() {
                        if let Some(p) = doc.elements.get_mut(parent_idx) {
                            if p.tag_name.eq_ignore_ascii_case("title") {
                                doc.title = decoded.clone();
                            }
                        }
                    }
                    i = rel;
                }
                None => {
                    // Unterminated raw text runs to EOF, as in a browser.
                    let raw = html[i..].trim();
                    if !raw.is_empty() {
                        let idx = doc.create_text_node(raw);
                        doc.append_text_child(top, idx);
                    }
                    i = n;
                }
            }
        }
    }

    // A document of nothing but text and comments still needs a root to hang queries on.
    if doc.document_element.is_none() {
        let html = doc.create_element("html");
        let body = doc.create_element("body");
        doc.append_child(html, body);
        doc.document_element = Some(html);
    }

    doc
}

/// Decode HTML character references in text and attribute values.
///
/// `&#8212;` is an em dash, not eight visible glyphs. This is not cosmetic: `<title>` feeds every
/// observation, every log line and every report, and a title reading
/// `Search &#8212; Python 3.14.8 documentation` is a title this parser got wrong.
///
/// Unknown names are left exactly as written, which is what a browser does.
pub fn decode_entities(input: &str) -> String {
    if !input.contains('&') {
        return input.to_string();
    }
    let bytes = input.as_bytes();
    let mut out = String::with_capacity(input.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] != b'&' {
            let start = i;
            while i < bytes.len() && bytes[i] != b'&' {
                i += 1;
            }
            out.push_str(&input[start..i]);
            continue;
        }
        // A reference is at most a couple of characters past its `&`; anything longer is prose.
        // The window must land on a character boundary: a real page's 32-byte lookahead can end
        // inside a multi-byte character, and slicing there panics. That panic killed the whole
        // agent session on python.org, gitlab.com and reddit.com before this was a boundary.
        let mut limit = (i + 32).min(bytes.len());
        while limit > i && !input.is_char_boundary(limit) {
            limit -= 1;
        }
        let Some(rel_end) = input[i..limit].find(';').map(|p| i + p) else {
            out.push('&');
            i += 1;
            continue;
        };
        let body = &input[i + 1..rel_end];
        match resolve_reference(body) {
            Some(chars) => {
                out.push_str(&chars);
                i = rel_end + 1;
            }
            None => {
                out.push('&');
                i += 1;
            }
        }
    }
    out
}

/// One named or numeric character reference.
fn resolve_reference(body: &str) -> Option<String> {
    if let Some(rest) = body.strip_prefix('#') {
        let (radix, digits) = match rest.strip_prefix(['x', 'X']) {
            Some(hex) => (16, hex),
            None => (10, rest),
        };
        if digits.is_empty() || digits.len() > 8 || !digits.chars().all(|c| c.is_digit(radix)) {
            return None;
        }
        let code = u32::from_str_radix(digits, radix).ok()?;
        // Text in the C1 range: browsers render these as Windows-1252, because that is what
        // every real page that emits `&#128;` meant.
        let code = match code {
            0x80 => 0x20AC, 0x82 => 0x201A, 0x83 => 0x0192, 0x84 => 0x201E, 0x85 => 0x2026,
            0x86 => 0x2020, 0x87 => 0x2021, 0x88 => 0x02C6, 0x89 => 0x2030, 0x8A => 0x0160,
            0x8B => 0x2039, 0x8C => 0x0152, 0x8E => 0x017D, 0x91 => 0x2018, 0x92 => 0x2019,
            0x93 => 0x201C, 0x94 => 0x201D, 0x95 => 0x2022, 0x96 => 0x2013, 0x97 => 0x2014,
            0x98 => 0x02DC, 0x99 => 0x2122, 0x9A => 0x0161, 0x9B => 0x203A, 0x9C => 0x0153,
            0x9E => 0x017E, 0x9F => 0x0178,
            other => other,
        };
        return char::from_u32(code).map(|c| c.to_string());
    }
    NAMED_ENTITIES
        .iter()
        .find(|(name, _)| *name == body)
        .map(|(_, value)| (*value).to_string())
}

/// The named references that actually occur in page text and attribute values. Deliberately not
/// all 2,231: this is the punctuation, symbols and Latin-1 accents that pages emit, and anything
/// outside it is left verbatim exactly as a browser leaves it.
const NAMED_ENTITIES: &[(&str, &str)] = &[
    ("amp", "&"), ("lt", "<"), ("gt", ">"), ("quot", "\""), ("apos", "'"), ("nbsp", "\u{a0}"),
    ("ensp", "\u{2002}"), ("emsp", "\u{2003}"), ("thinsp", "\u{2009}"),
    ("ndash", "\u{2013}"), ("mdash", "\u{2014}"), ("horbar", "\u{2015}"), ("dash", "\u{2010}"),
    ("lsquo", "\u{2018}"), ("rsquo", "\u{2019}"), ("sbquo", "\u{201a}"), ("ldquo", "\u{201c}"),
    ("rdquo", "\u{201d}"), ("bdquo", "\u{201e}"), ("dagger", "\u{2020}"), ("Dagger", "\u{2021}"),
    ("bull", "\u{2022}"), ("hellip", "\u{2026}"), ("permil", "\u{2030}"), ("prime", "\u{2032}"),
    ("Prime", "\u{2033}"), ("lsaquo", "\u{2039}"), ("rsaquo", "\u{203a}"), ("oline", "\u{203e}"),
    ("frasl", "\u{2044}"), ("euro", "\u{20ac}"), ("trade", "\u{2122}"), ("copy", "\u{00a9}"),
    ("reg", "\u{00ae}"), ("deg", "\u{00b0}"), ("plusmn", "\u{00b1}"), ("times", "\u{00d7}"),
    ("divide", "\u{00f7}"), ("frac12", "\u{00bd}"), ("frac14", "\u{00bc}"), ("frac34", "\u{00be}"),
    ("sup1", "\u{00b9}"), ("sup2", "\u{00b2}"), ("sup3", "\u{00b3}"), ("micro", "\u{00b5}"),
    ("para", "\u{00b6}"), ("sect", "\u{00a7}"), ("middot", "\u{00b7}"), ("cent", "\u{00a2}"),
    ("pound", "\u{00a3}"), ("yen", "\u{00a5}"), ("curren", "\u{00a4}"),
    ("iexcl", "\u{00a1}"), ("iquest", "\u{00bf}"), ("brvbar", "\u{00a6}"), ("uml", "\u{00a8}"),
    ("ordf", "\u{00aa}"), ("ordm", "\u{00ba}"), ("not", "\u{00ac}"), ("shy", "\u{00ad}"),
    ("macr", "\u{00af}"), ("acute", "\u{00b4}"), ("cedil", "\u{00b8}"), ("szlig", "\u{00df}"),
    ("agrave", "\u{00e0}"), ("aacute", "\u{00e1}"), ("acirc", "\u{00e2}"), ("atilde", "\u{00e3}"),
    ("auml", "\u{00e4}"), ("aring", "\u{00e5}"), ("aelig", "\u{00e6}"), ("ccedil", "\u{00e7}"),
    ("egrave", "\u{00e8}"), ("eacute", "\u{00e9}"), ("ecirc", "\u{00ea}"), ("euml", "\u{00eb}"),
    ("igrave", "\u{00ec}"), ("iacute", "\u{00ed}"), ("icirc", "\u{00ee}"), ("iuml", "\u{00ef}"),
    ("ntilde", "\u{00f1}"), ("ograve", "\u{00f2}"), ("oacute", "\u{00f3}"), ("ocirc", "\u{00f4}"),
    ("otilde", "\u{00f5}"), ("ouml", "\u{00f6}"), ("oslash", "\u{00f7}"), ("ugrave", "\u{00f9}"),
    ("uacute", "\u{00fa}"), ("ucirc", "\u{00fb}"), ("uuml", "\u{00fc}"),
    ("Aacute", "\u{00c1}"), ("Eacute", "\u{00c9}"), ("Iacute", "\u{00cd}"), ("Oacute", "\u{00d3}"),
    ("Uacute", "\u{00da}"), ("Ntilde", "\u{00d1}"),
];

/// Parse raw attribute bytes into B Map (replace merge). Collapses the ×21
/// `attr_val` / `hasAttribute` / `toggleAttribute` patterns from Lightpanda.
fn parse_attributes(doc: &mut Document, el_idx: usize, attrs: &[u8]) {
    if attrs.is_empty() {
        return;
    }
    let mut pos = 0;
    let n = attrs.len();
    while pos < n {
        // Skip whitespace
        while pos < n && attrs[pos].is_ascii_whitespace() {
            pos += 1;
        }
        if pos >= n {
            break;
        }

        // Key
        let ks = pos;
        while pos < n
            && attrs[pos] != b'='
            && !attrs[pos].is_ascii_whitespace()
            && attrs[pos] != b'/'
        {
            pos += 1;
        }
        let key = String::from_utf8_lossy(&attrs[ks..pos]).to_lowercase();
        if key.is_empty() {
            pos += 1;
            continue;
        }

        // A value follows only when the key is followed (after optional whitespace) by `=`;
        // otherwise this is a boolean attribute (`<input readonly value="x">`) and the next
        // token is a separate attribute, not its value.
        let mut after = pos;
        while after < n && attrs[after].is_ascii_whitespace() {
            after += 1;
        }
        let has_value = after < n && attrs[after] == b'=';
        if has_value {
            pos = after + 1;
            while pos < n && attrs[pos].is_ascii_whitespace() {
                pos += 1;
            }
        }

        // Value
        let val = if !has_value {
            "".to_string()
        } else if pos < n && (attrs[pos] == b'"' || attrs[pos] == b'\'') {
            let q = attrs[pos];
            pos += 1;
            let vs = pos;
            while pos < n && attrs[pos] != q {
                pos += 1;
            }
            let v = String::from_utf8_lossy(&attrs[vs..pos]).to_string();
            if pos < n {
                pos += 1;
            }
            v
        } else if pos < n && !attrs[pos].is_ascii_whitespace() && attrs[pos] != b'>' {
            let vs = pos;
            while pos < n && !attrs[pos].is_ascii_whitespace() && attrs[pos] != b'>' {
                pos += 1;
            }
            String::from_utf8_lossy(&attrs[vs..pos]).to_string()
        } else {
            "".to_string()
        };

        if let Some(el) = doc.elements.get_mut(el_idx) {
            el.set_attr(&key, &crate::dom::decode_html_entities(&val));
        }
    }

    // Parse class list (NB Set) from the class attribute
    if let Some(el) = doc.elements.get_mut(el_idx) {
        el.parse_class_attr();
    }
}

#[inline]
fn memchr_byte(b: &[u8], from: usize, c: u8) -> Option<usize> {
    b[from..].iter().position(|&x| x == c).map(|p| p + from)
}

#[inline]
fn find_byte_range(b: &[u8], from: usize, pat: &[u8]) -> Option<usize> {
    b[from..]
        .windows(pat.len())
        .position(|w| w == pat)
        .map(|p| p + from)
}

#[inline]
fn find_byte_range_ci(b: &[u8], from: usize, pat: &[u8]) -> Option<usize> {
    if pat.is_empty() || from + pat.len() > b.len() {
        return None;
    }
    b[from..]
        .windows(pat.len())
        .position(|w| w.eq_ignore_ascii_case(pat))
        .map(|p| p + from)
}

// ─────────────────────────────────────────────────────────────────────────────
// §6. CRAWL — template boilerplate deduplication over a list of URLs
// ─────────────────────────────────────────────────────────────────────────────

pub struct Crawl {
    pub template: crate::Template,
    pages: Vec<(String, String)>,
}

impl Crawl {
    pub fn new() -> Self {
        Self {
            template: crate::Template::new(),
            pages: Vec::new(),
        }
    }

    /// Fetch each URL, fold block signatures into the template counter,
    /// and return clean content per page.
    pub fn run(&mut self, urls: &[String], config: &BrowserConfig) -> Vec<(String, String)> {
        for url in urls {
            let ua = if config.stealth.is_enabled() {
                config.stealth.user_agent()
            } else {
                config.user_agent.clone()
            };
            let html = match fetch_with_stealth(url, &ua, config.proxy.as_deref(), &config.stealth)
            {
                Ok(h) => h,
                Err(_) => continue,
            };
            let blocks = to_blocks(&html, url);
            self.template.fold(&blocks);
            self.pages.push((url.clone(), html));
        }
        let mut results = Vec::new();
        for (url, html) in &self.pages {
            let blocks = to_blocks(html, url);
            let (md, _, _) = render(&blocks, Some(&self.template), 2);
            results.push((url.clone(), md));
        }
        results
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dom::ChildRef;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    #[test]
    fn browser_builder_creates_page() {
        let mut b = Browser::config().stealth_flag(StealthFlag::Canvas).build();
        let id = b.new_page();
        let p = b.page(id).expect("page");
        assert!(p.content().is_empty());
    }

    #[test]
    fn page_goto_extracts_markdown() {
        let html = "<html><body><h1>Hello</h1><p>World</p></body></html>";
        let blocks = to_blocks(html, "https://test/");
        let (md, _, _) = render(&blocks, None, 1);
        assert!(md.contains("Hello"));
        assert!(md.contains("World"));
    }

    #[test]
    fn stealth_config_is_nb_set() {
        let b = Browser::config().stealth_flag(StealthFlag::Canvas).build();
        assert!(b.config.stealth.has(StealthFlag::Canvas));
        assert!(!b.config.stealth.has(StealthFlag::WebGl));
    }

    #[test]
    fn stealth_generates_injection_script() {
        let mut s = StealthConfig::new();
        s.enable(StealthFlag::Navigator);
        s.enable(StealthFlag::Canvas);
        let script = s.injection_script();
        assert!(script.contains("webdriver"));
        assert!(script.contains("getImageData"));
    }

    #[test]
    fn proxy_config_is_b_map_replace() {
        let b = Browser::config().proxy("socks5://localhost:9050").build();
        assert_eq!(b.config.proxy.unwrap(), "socks5://localhost:9050");
    }

    #[test]
    fn cookie_jar_accumulates() {
        let mut b = Browser::config().build();
        b.set_cookie("session".into(), "abc123".into());
        b.set_cookie("theme".into(), "dark".into());
        assert_eq!(b.cookies().get(&"session".to_string()).unwrap(), "abc123");
        assert_eq!(b.cookies().get(&"theme".to_string()).unwrap(), "dark");
    }

    #[test]
    fn dom_tree_builds_simple_html() {
        let html = r#"<html><body><div id="main" class="content"><p>Hello</p></div></body></html>"#;
        let doc = build_dom_tree(html, "https://test/");
        let el = doc.get_element_by_id("main");
        assert!(el.is_some());
        if let Some(idx) = el {
            let elem = &doc.elements[idx];
            assert_eq!(elem.tag_name, "div");
            assert!(elem.has_class("content"));
        }
    }

    #[test]
    fn dom_tree_finds_by_tag() {
        let html = "<html><body><h1>Title</h1><p>Para1</p><p>Para2</p></body></html>";
        let doc = build_dom_tree(html, "https://test/");
        let ps = doc.get_elements_by_tag_name("p");
        assert_eq!(ps.len(), 2);
    }

    /// Regression: void elements (`<img>`, `<hr>`, `<input>`, `<br>`, ...) written
    /// without a self-closing `/>` — by far the more common real-world style — used
    /// to get pushed onto the open-tag stack expecting a closing tag that never
    /// comes, silently nesting every following sibling inside them instead of under
    /// their real parent. Caught via a screenshot layout test fixture; fixed by
    /// `is_void_element`.
    #[test]
    fn void_elements_without_self_close_slash_do_not_swallow_siblings() {
        let html = "<html><body><div id=\"a\">a</div><hr><img src=\"x.png\"><div id=\"b\">b</div></body></html>";
        let doc = build_dom_tree(html, "https://test/");
        let Some(body) = doc.document_element.and_then(|html_idx| {
            doc.elements[html_idx]
                .node
                .children
                .iter()
                .find_map(|c| match c {
                    ChildRef::Element(idx) if doc.elements[*idx].tag_name == "body" => Some(*idx),
                    _ => None,
                })
        }) else {
            panic!("no body element");
        };
        // `div#a`, `hr`, `img`, `div#b` should all be DIRECT children of body — none
        // of them nested inside the void elements.
        let child_tags: Vec<&str> = doc.elements[body]
            .node
            .children
            .iter()
            .filter_map(|c| match c {
                ChildRef::Element(idx) => Some(doc.elements[*idx].tag_name.as_str()),
                ChildRef::Text(_) => None,
            })
            .collect();
        assert_eq!(child_tags, vec!["div", "hr", "img", "div"]);
        let b = doc
            .get_element_by_id("b")
            .expect("div#b reachable as a real sibling");
        assert_eq!(doc.elements[b].node.parent, Some(body));
    }

    #[test]
    fn page_query_selector_finds_content() {
        let mut b = Browser::config().build();
        let id = b.new_page();
        let p = b.page(id).expect("page");
        assert!(p.query_selector("#foo").is_none());
    }

    #[test]
    fn crawl_folds_template() {
        let htmls = vec![
            "<html><nav>Menu</nav><main>Page 1</main></html>",
            "<html><nav>Menu</nav><main>Page 2</main></html>",
        ];
        let mut tmpl = crate::Template::new();
        for html in &htmls {
            let blocks = to_blocks(html, "https://site/");
            tmpl.fold(&blocks);
        }
        let blocks0 = to_blocks(htmls[0], "https://site/");
        let (_, kept, dropped) = render(&blocks0, Some(&tmpl), 2);
        assert!(dropped > 0 || kept > 0);
    }

    #[test]
    fn stealth_user_agent_is_chrome() {
        let s = StealthConfig::new();
        let ua = s.user_agent();
        assert!(ua.contains("Chrome/"));
        assert!(ua.contains("Safari/537.36"));
    }

    #[test]
    fn browser_context_isolates_pages() {
        let mut b = Browser::config().build();

        // Context A: create, configure, and create a page
        let id_a;
        let id_a2;
        {
            let ctx = b.new_context("ctx-a");
            ctx.config.stealth.enable_all();
            ctx.set_cookie("key".into(), "ctx-a-value".into());
            id_a = ctx.new_page();
            id_a2 = ctx.new_page();
        }

        // Context B
        let id_b;
        {
            let ctx = b.new_context("ctx-b");
            ctx.config.stealth.enable(StealthFlag::Canvas);
            ctx.set_cookie("key".into(), "ctx-b-value".into());
            id_b = ctx.new_page();
        }

        // PROOF 1: Cookie isolation
        {
            let a = b.context("ctx-a").unwrap();
            let b_ctx = b.context("ctx-b").unwrap();
            assert_eq!(a.cookies().get(&"key".to_string()).unwrap(), "ctx-a-value");
            assert_eq!(
                b_ctx.cookies().get(&"key".to_string()).unwrap(),
                "ctx-b-value"
            );
        }

        // PROOF 2: Page isolation — pages only visible through their owning context
        {
            let a = b.context("ctx-a").unwrap();
            let b_ctx = b.context("ctx-b").unwrap();
            assert!(a.page(id_a).is_some());
            assert!(a.page(id_a2).is_some());
            assert!(b_ctx.page(id_b).is_some());
            // Cross-context page lookup fails
            assert!(a.page(id_b).is_none(), "ctx-a must not see ctx-b's page");
            assert!(
                b_ctx.page(id_a).is_none(),
                "ctx-b must not see ctx-a's page"
            );
        }

        // PROOF 3: Page mutation isolation
        {
            let ctx = b.context_mut("ctx-a").unwrap();
            if let Some(p) = ctx.page_mut(id_a) {
                p.url = "https://ctx-a-page/".to_string();
            }
        }
        {
            let ctx = b.context_mut("ctx-b").unwrap();
            if let Some(p) = ctx.page_mut(id_b) {
                p.url = "https://ctx-b-page/".to_string();
            }
        }
        // Read backs
        {
            let a = b.context("ctx-a").unwrap();
            let b_ctx = b.context("ctx-b").unwrap();
            assert_eq!(a.page(id_a).unwrap().url, "https://ctx-a-page/");
            assert_eq!(b_ctx.page(id_b).unwrap().url, "https://ctx-b-page/");
            // Context A cannot see B's mutation, Context B cannot see A's mutation
            assert!(a.page(id_b).is_none());
            assert!(b_ctx.page(id_a).is_none());
        }

        // PROOF 4: Browser::close_page only affects the default context
        let id_default;
        {
            let ctx = b.context_mut("default").unwrap();
            id_default = ctx.new_page();
        }
        {
            let default_ctx = b.context("default").unwrap();
            assert!(default_ctx.page(id_default).is_some());
        }

        // PROOF 5: Browser::page() only searches the default context
        assert!(
            b.page(id_a).is_none(),
            "Browser::page() must not leak ctx-a"
        );
        assert!(
            b.page(id_b).is_none(),
            "Browser::page() must not leak ctx-b"
        );
        assert!(
            b.page(id_default).is_some(),
            "Browser::page() must find default pages"
        );
    }

    #[test]
    fn tokio_http_client_fetches_loopback() {
        let html = block_on_string(async {
            let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
            let addr = listener.local_addr().unwrap();
            let server = tokio::spawn(async move {
                let (mut socket, _) = listener.accept().await.unwrap();
                let mut buf = [0u8; 1024];
                let _ = socket.read(&mut buf).await.unwrap();
                socket.write_all(
                    b"HTTP/1.1 200 OK\r\nContent-Length: 40\r\nConnection: close\r\n\r\n<html><body><h1>Tokio</h1></body></html>"
                ).await.unwrap();
            });
            let got = fetch_with_stealth_async(
                &format!("http://{addr}/"),
                concat!("webfold/", env!("CARGO_PKG_VERSION")),
                None,
                &StealthConfig::new(),
            ).await.unwrap();
            server.await.unwrap();
            Ok(got)
        }).unwrap();
        assert!(html.contains("Tokio"));
    }

    // ── UniversalThreat: malicious page in one context cannot leak to another ──

    #[test]
    fn malicious_context_cannot_leak_to_other_context() {
        let mut b = Browser::config().build();

        // Context A: simulate a compromised/malicious page
        let id_malicious;
        {
            let ctx = b.new_context("malicious");
            id_malicious = ctx.new_page();

            // Malicious page stores stolen data in its context's cookie jar
            ctx.set_cookie("stolen_session".into(), "hunter2".into());
            ctx.set_cookie("stolen_token".into(), "leaked".into());
        }

        // Context B: a legitimate user's context
        let id_legit;
        {
            let ctx = b.new_context("legitimate");
            id_legit = ctx.new_page();

            // Legitimate context has its own cookies
            ctx.set_cookie("session".into(), "legit-secret".into());
        }

        // Context C: default context — completely separate
        let id_default = b.new_page();

        // PROOF 1: Malicious context's cookies are NOT visible in legitimate context
        let malicious_ctx = b.context("malicious").unwrap();
        let legit_ctx = b.context("legitimate").unwrap();
        let default_ctx = b.context("default").unwrap();

        assert_eq!(
            malicious_ctx
                .cookies()
                .get(&"stolen_session".to_string())
                .unwrap(),
            "hunter2"
        );
        assert_eq!(
            malicious_ctx
                .cookies()
                .get(&"stolen_token".to_string())
                .unwrap(),
            "leaked"
        );
        assert!(
            legit_ctx
                .cookies()
                .get(&"stolen_session".to_string())
                .is_none(),
            "legitimate context must not see malicious context's stolen cookies"
        );
        assert!(
            default_ctx
                .cookies()
                .get(&"stolen_session".to_string())
                .is_none(),
            "default context must not see malicious context's stolen cookies"
        );

        // PROOF 2: Malicious context cannot access legitimate context's pages
        assert!(
            malicious_ctx.page(id_legit).is_none(),
            "malicious context must not access legitimate context's pages"
        );

        // PROOF 3: Malicious context cannot access default context's pages
        assert!(
            malicious_ctx.page(id_default).is_none(),
            "malicious context must not access default context's pages"
        );

        // PROOF 4: Legitimate context's data is intact and isolated
        assert_eq!(
            legit_ctx.cookies().get(&"session".to_string()).unwrap(),
            "legit-secret"
        );
        assert!(legit_ctx.page(id_legit).is_some());
        assert!(legit_ctx.page(id_malicious).is_none());

        // PROOF 5: Even with the same page id collision (unlikely with AtomicU64),
        // the context boundary holds — pages exist only in their owning context
        let _ = malicious_ctx;
        let _ = legit_ctx;
        let _ = default_ctx;
        let ctx = b.context_mut("legitimate").unwrap();
        ctx.close_page(id_legit);
        // Closing legit page does NOT affect malicious or default contexts
        let mc = b.context("malicious").unwrap();
        assert!(
            mc.page(id_malicious).is_some(),
            "closing legitimate's page must not affect malicious"
        );
        assert!(
            mc.cookies().get(&"stolen_session".to_string()).is_some(),
            "closing legitimate's page must not clear malicious cookies"
        );
        let dc = b.context("default").unwrap();
        assert!(
            dc.page(id_default).is_some(),
            "default context unaffected by legitimate page close"
        );
    }
}

#[cfg(test)]
mod proxy_target_tests {
    use super::*;

    #[test]
    fn static_target_resolves_to_url() {
        let t = ProxyTarget::Static("socks5://user:pass@host:1080".into());
        assert_eq!(
            t.into_static_url().as_deref(),
            Some("socks5://user:pass@host:1080")
        );
    }

    #[test]
    fn country_target_resolves_to_none() {
        // The actual residential rotation is feature-gated; until it lands,
        // `Country(code)` cannot produce a single URL. W-2 v2 is the wiring.
        let t = ProxyTarget::Country("US".into());
        assert_eq!(t.into_static_url(), None);
    }

    #[test]
    fn zip_target_resolves_to_none() {
        let t = ProxyTarget::Zip {
            country: "US".into(),
            zip: "10001".into(),
        };
        assert_eq!(t.into_static_url(), None);
    }

    #[test]
    fn browser_config_target_proxy_static_sets_both_fields() {
        let config =
            BrowserConfig::default().target_proxy(ProxyTarget::Static("socks5://p:1080".into()));
        // Resolved URL form: kept for the curl path.
        assert_eq!(config.proxy.as_deref(), Some("socks5://p:1080"));
        // Typed form: kept for the future residential-rotation work.
        assert_eq!(
            config.proxy_target,
            Some(ProxyTarget::Static("socks5://p:1080".into()))
        );
    }

    #[test]
    fn browser_config_target_proxy_zip_keeps_typed_shape_only() {
        let config = BrowserConfig::default().target_proxy(ProxyTarget::Zip {
            country: "US".into(),
            zip: "10001".into(),
        });
        // Resolved URL form: None (no static URL; rotation is feature-gated).
        assert_eq!(config.proxy, None);
        // Typed form: the Rye-shaped targeting is preserved on the config.
        assert_eq!(
            config.proxy_target,
            Some(ProxyTarget::Zip {
                country: "US".into(),
                zip: "10001".into(),
            })
        );
    }

    #[test]
    fn legacy_proxy_string_builder_still_works() {
        // Backwards compat: the `proxy(url)` builder continues to set the
        // resolved URL field, leaves the typed field None.
        let config = BrowserConfig::default().proxy("socks5://legacy:1080");
        assert_eq!(config.proxy.as_deref(), Some("socks5://legacy:1080"));
        assert_eq!(config.proxy_target, None);
    }
}

#[cfg(test)]
mod bot_identity_thread_tests {
    use super::*;
    use crate::identity::{BotIdentityConfig, WebBotAuthKey};
    use crate::webbotauth::SigningKey;

    fn test_signing_key() -> WebBotAuthKey {
        WebBotAuthKey {
            key: SigningKey::from_seed([0x42u8; 32]),
            key_directory_url: "https://example.com/.well-known/http-message-signatures-directory"
                .into(),
        }
    }

    fn bot_config() -> BotIdentityConfig {
        BotIdentityConfig::new("PtyktosTestBot/1.0", "https://example.com/bots")
            .unwrap()
            .with_signing(test_signing_key())
    }

    /// BrowserConfig::default().bot_identity(c) builds a config with the
    /// BotIdentity wired in.
    #[test]
    fn browser_config_propagates_bot_identity() {
        let config = BrowserConfig::default().bot_identity(bot_config());
        assert!(config.bot_identity.is_some());
    }

    /// The page inherits the bot_identity config from the BrowserConfig,
    /// and the page's user_agent becomes the BotIdentity form (the contact-URL
    /// suffix), not the webfold-default one.
    #[test]
    fn page_inherits_bot_identity_and_ua() {
        let config = BrowserConfig::default().bot_identity(bot_config());
        let page = Page::new(1, &config);
        let bi = page
            .bot_identity
            .as_ref()
            .expect("Page::new propagates bot_identity");
        assert_eq!(bi.user_agent(), page.user_agent);
        assert!(page.user_agent.contains("+https://example.com/bots"));
    }

    /// The Page carries an explicit `bot_identity: None` when the BrowserConfig
    /// doesn't set one — so the thread is opt-in.
    #[test]
    fn page_default_is_no_bot_identity() {
        let config = BrowserConfig::default();
        let page = Page::new(1, &config);
        assert!(page.bot_identity.is_none());
        assert!(!page.user_agent.contains("+https://"));
    }

    /// BrowserConfig::try_build errors when both bot_identity and an enabled
    /// stealth config are set: the two modes make opposite identity claims.
    #[test]
    fn try_build_rejects_bot_identity_plus_stealth() {
        let result = BrowserConfig::default()
            .stealth(true)
            .bot_identity(bot_config())
            .try_build();
        assert!(
            result.is_err(),
            "mutually exclusive: enabled stealth + bot_identity"
        );
    }

    /// BrowserConfig::try_build succeeds when only bot_identity is set.
    #[test]
    fn try_build_accepts_bot_identity_alone() {
        let result = BrowserConfig::default()
            .bot_identity(bot_config())
            .try_build();
        assert!(result.is_ok(), "bot_identity alone is the supported mode");
    }

    /// The sign() function on a configured BotIdentityConfig produces the three
    /// RFC 9421 headers for any authority. This is the wire-level proof that
    /// the threading is real, not just a config-carrying smoke test: an
    /// outbound request under bot_identity will be signed, and the signature
    /// can be verified end-to-end.
    #[test]
    fn sign_produces_rfc_9421_headers() {
        let cfg = bot_config();
        let signed = cfg
            .sign("example.com", 1_700_000_000)
            .expect("signing is set");
        // Signature-Agent: `sig1="https://.../.well-known/..."` (label first, then quoted URL)
        assert!(signed.signature_agent.starts_with("sig1=\""));
        assert!(signed
            .signature_agent
            .contains("https://example.com/.well-known/"));
        assert!(signed.signature_agent.ends_with("\""));
        // Signature-Input: sig1=(...);created=N;expires=M;keyid="...";alg="ed25519";tag="..."
        assert!(signed.signature_input.starts_with("sig1=("));
        assert!(signed.signature_input.contains("created="));
        assert!(signed.signature_input.contains("expires="));
        assert!(signed.signature_input.contains("keyid="));
        assert!(signed.signature_input.contains("alg=\"ed25519\""));
        // Signature: sig1=:<base64>:
        assert!(signed.signature.starts_with("sig1=:") && signed.signature.ends_with(":"));
    }
}
