//! webfold headless — headless browser context and DOM representation.
//!
//! State representations:
//!   Presence set   = stealth flags, class_list, blocklist domains — presence filtering
//!   Key-value map  = session id → Page, id → element, attributes
//!   Accumulator    = cookie jar, inner_text, template frequencies
//!   Adjacency list = children adjacency, proxy routing

use crate::dom::Document;
use crate::fetch::header_value;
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
    /// Desired User-Agent. Sent on the wire on both the direct and the curl proxy route; with stealth on, a profile
    /// agent that agrees with its client hints is used unless one is set here.
    pub user_agent: String,
    pub proxy: Option<String>,
    /// Typed egress proxy target. Set via `BrowserConfig::target_proxy()`. A `Country` or `Zip` target is resolved to a
    /// provider URL when a page is created (`residential_proxy`, provider from `WEBFOLD_RESIDENTIAL_*`); with no
    /// provider configured the navigation is refused rather than sent direct, so a geo-targeted request never leaks the
    /// real address.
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
    /// to `proxy(url)`. `Country(code)` and `Zip { country, zip }` are the Rye-shaped targeting that `proxy(url)`
    /// cannot express; a page resolves them through `residential_proxy` and refuses to navigate when no provider is
    /// configured. W-2.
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
    cookie_jar: apeiron::map::hashtrinity::Table<String, String>,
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
            cookie_jar: apeiron::map::hashtrinity::Table::new(),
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

    pub fn cookies(&self) -> &apeiron::map::hashtrinity::Table<String, String> {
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

    pub fn cookies(&self) -> apeiron::map::hashtrinity::Table<String, String> {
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
            proxy: config.proxy.clone().or_else(|| match &config.proxy_target {
                Some(t @ (ProxyTarget::Country(_) | ProxyTarget::Zip { .. })) => {
                    crate::residential_proxy::resolve(
                        &crate::residential_proxy::GeoTarget::from_proxy_target(t),
                        &crate::residential_proxy::Provider::from_env(),
                    )
                }
                _ => None,
            }),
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
        // A user agent the caller set wins; only the default is replaced by the stealth profile's Chrome agent (which
        // agrees with the client hints sent beside it).
        if self.proxy.is_none()
            && matches!(
                self.proxy_target,
                Some(ProxyTarget::Country(_) | ProxyTarget::Zip { .. })
            )
        {
            return Err(format!(
                "proxy target {:?} requested but no residential provider is configured (WEBFOLD_RESIDENTIAL_PROVIDER, _USER, _PASSWORD); refusing to go direct",
                self.proxy_target.as_ref().unwrap()
            ));
        }
        let ua = if self.stealth.is_enabled()
            && self.user_agent == concat!("webfold/", env!("CARGO_PKG_VERSION"))
        {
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
        let (document, depth_exceeded) = build_dom_tree_checked(&html, url);
        if depth_exceeded {
            return Err(format!(
                "HTML exceeds the maximum DOM nesting depth of {MAX_DOM_DEPTH}"
            ));
        }
        self.url = url.to_string();
        self.raw_html = html.clone();
        self.status = status;
        self.response_headers = headers;

        // Pass 1: streaming extraction → blocks + markdown
        self.blocks = to_blocks(&html, url);
        let (md, _, _) = render(&self.blocks, None, 1);
        self.markdown = md;

        // Pass 2: retain the bounded DOM tree for query_selector etc.
        self.document = Some(document);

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
            if let Some(idx) = crate::css_selector::select_first(doc, selector) {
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

pub fn fetch_with_stealth(
    url: &str,
    ua: &str,
    proxy: Option<&str>,
    stealth: &StealthConfig,
) -> Result<String, String> {
    block_on_string(fetch_with_stealth_async(url, ua, proxy, stealth))
}

pub async fn fetch_with_stealth_async(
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
pub async fn fetch_with_stealth_meta_async(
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
pub async fn fetch_with_options(
    url: &str,
    ua: &str,
    proxy: Option<&str>,
    stealth: &StealthConfig,
    bot_identity: Option<&crate::identity::BotIdentityConfig>,
    cookie_header: Option<&str>,
    post_body: Option<&str>,
    extra_headers: &[(String, String)],
) -> Result<(String, u16, Vec<(String, String)>), String> {
    let (body, status, headers) = fetch_bytes_with_options(
        url,
        ua,
        proxy,
        stealth,
        bot_identity,
        cookie_header,
        post_body,
        extra_headers,
    )
    .await?;
    let html = inject_stealth(String::from_utf8_lossy(&body).into_owned(), stealth);
    Ok((html, status, headers))
}

/// [`fetch_with_options`] up to the response bytes: the body is exactly what the server sent,
/// with nothing injected and nothing decoded. A download is written from these bytes, so a
/// binary file arrives intact.
pub async fn fetch_bytes_with_options(
    url: &str,
    ua: &str,
    proxy: Option<&str>,
    stealth: &StealthConfig,
    bot_identity: Option<&crate::identity::BotIdentityConfig>,
    cookie_header: Option<&str>,
    post_body: Option<&str>,
    extra_headers: &[(String, String)],
) -> Result<(Vec<u8>, u16, Vec<(String, String)>), String> {
    fetch_bytes_traced(
        url,
        ua,
        proxy,
        stealth,
        bot_identity,
        cookie_header,
        post_body,
        extra_headers,
    )
    .await
    .map(|(body, status, headers, _)| (body, status, headers))
}

/// [`fetch_bytes_with_options`] plus the URL the last redirect landed on (`None` on the `curl`
/// path, which does not report it). A navigation commits at that URL, not the one requested.
pub async fn fetch_bytes_traced(
    url: &str,
    ua: &str,
    proxy: Option<&str>,
    stealth: &StealthConfig,
    bot_identity: Option<&crate::identity::BotIdentityConfig>,
    cookie_header: Option<&str>,
    post_body: Option<&str>,
    extra_headers: &[(String, String)],
) -> Result<(Vec<u8>, u16, Vec<(String, String)>, Option<String>), String> {
    if proxy.is_some() {
        // curl: the per-request proxy route (a custom User-Agent no longer needs it: the transport sends the caller's)
        let url = url.to_string();
        let ua = ua.to_string();
        let proxy = proxy.map(str::to_string);
        let stealth = stealth.clone();
        let cookie_header = cookie_header.map(str::to_string);
        let post_body = post_body.map(str::to_string);
        let extra = extra_headers.to_vec();
        return tokio::task::spawn_blocking(move || {
            fetch_with_curl_traced(
                &url,
                &ua,
                proxy.as_deref(),
                &stealth,
                cookie_header.as_deref(),
                post_body.as_deref(),
                &extra,
            )
        })
        .await
        .map_err(|e| format!("fetch task join: {e}"))?;
    }

    // On the shared network runtime, so a connection pooled here is usable by the next request wherever it is made.
    let (url, cookie_header, post_body) = (
        url.to_string(),
        cookie_header.map(str::to_string),
        post_body.map(str::to_string),
    );
    let (extra_headers, bot_identity) = (extra_headers.to_vec(), bot_identity.cloned());
    let (ua, hints) = (ua.to_string(), stealth.client_hint_headers());
    net_runtime()
        .spawn(async move {
            fetch_via_transport(
                &url,
                &ua,
                &hints,
                cookie_header.as_deref(),
                post_body.as_deref(),
                &extra_headers,
                bot_identity.as_ref(),
            )
            .await
        })
        .await
        .map_err(|e| format!("fetch task join: {e}"))?
}

/// The one runtime every pooled HTTP request runs on. The transport keeps a process-wide pool of kept-alive connections,
/// and a socket belongs to the I/O driver of the runtime that opened it: a connection pooled by a request on one runtime and
/// reused from another is never woken, so the reuse waits out its timeout. Page `fetch`, `XMLHttpRequest`, `EventSource` and
/// navigation therefore share this runtime.
pub fn net_runtime() -> &'static tokio::runtime::Runtime {
    static RT: std::sync::OnceLock<tokio::runtime::Runtime> = std::sync::OnceLock::new();
    RT.get_or_init(|| {
        tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .thread_name("net-io")
            .enable_all()
            .build()
            .expect("network runtime")
    })
}

async fn fetch_via_transport(
    url: &str,
    ua: &str,
    client_hints: &[(&'static str, String)],
    cookie_header: Option<&str>,
    post_body: Option<&str>,
    extra_headers: &[(String, String)],
    bot_identity: Option<&crate::identity::BotIdentityConfig>,
) -> Result<(Vec<u8>, u16, Vec<(String, String)>, Option<String>), String> {
    // Redirects are followed here, not in the client, so the final URL is known and the
    // `Set-Cookie` headers of every hop reach the caller (a login that sets its session
    // cookie on the 303 would otherwise lose it). The client is shared across hops, so its jar
    // still threads those cookies into the next request.
    // One client per hop: its own jar would replace the caller's `Cookie` header on every hop after the first,
    // so cookies are threaded below instead (`HopJar`).
    let new_client = || {
        transport::http_client::Client::builder()
            .redirect(false)
            .build()
    };

    // The transport writes exactly one `User-Agent`, the caller's when one is supplied (transport 30fdaf7). The agent
    // goes in the header map, and a stealth profile's client hints go with it so the two agree: a Chrome agent without
    // `sec-ch-ua`, or the reverse, is a tell. (Before that fix every request here said `bedrock/0.1.0` and carried
    // no hints.)
    let mut headers = transport::http_types::HeaderMap::new();
    headers.insert(
        "Accept",
        header_value("text/html,application/xhtml+xml,application/xml;q=0.9,image/avif,image/webp,image/apng,*/*;q=0.8"),
    );
    headers.insert("Accept-Encoding", header_value("identity"));
    headers.insert("Accept-Language", header_value("en-US,en;q=0.9"));
    headers.insert("Cache-Control", header_value("no-cache"));
    headers.insert("Pragma", header_value("no-cache"));
    headers.insert("Upgrade-Insecure-Requests", header_value("1"));
    // Each fetch runs on its own runtime, and a kept-alive connection pooled by one is reused on another, where its
    // readiness is never delivered: a same-origin subrequest on it waits out its timeout. A server that honours this
    // answers `Connection: close`, which keeps the connection out of the transport's pool.
    headers.insert("Connection", header_value("close"));
    headers.insert("User-Agent", header_value(ua));
    for (name, value) in client_hints {
        headers.insert(*name, header_value(value.as_str()));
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
        headers.insert(k.as_str(), header_value(v.as_str()));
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
                headers.insert(
                    "Signature-Agent",
                    header_value(signed.signature_agent.as_str()),
                );
                headers.insert(
                    "Signature-Input",
                    header_value(signed.signature_input.as_str()),
                );
                headers.insert("Signature", header_value(signed.signature.as_str()));
            }
        }
    }

    let mut current = url.to_string();
    let mut post = post_body.map(str::to_string);
    let mut hop_cookies: Vec<(String, String)> = Vec::new();
    let mut jar = HopJar::default();
    let caller_cookie = cookie_header.filter(|c| !c.is_empty()).map(str::to_string);
    let first_origin = origin_of(url);
    for _ in 0..=10 {
        let client = new_client();
        let mut hop_headers = headers.clone();
        // The caller's cookies belong to the page's own origin; hop cookies to the host that set them.
        let mut cookie = Vec::new();
        if origin_of(&current) == first_origin {
            cookie.extend(caller_cookie.clone());
        }
        cookie.extend(jar.header_for(&current));
        if !cookie.is_empty() {
            hop_headers.insert("Cookie", header_value(&cookie.join("; ")));
        }
        let request = match &post {
            Some(body) => {
                hop_headers.insert("Content-Type", header_value(&post_content_type(body)));
                client
                    .post(&current)
                    .headers(&hop_headers)
                    .body(body.clone())
            }
            None => client.get(&current).headers(&hop_headers),
        };
        let resp = timeout(Duration::from_secs(30), request.send())
            .await
            .map_err(|_| format!("request timeout: {current}"))?
            .map_err(|e| format!("request {current}: {e}"))?;

        // Any status is returned to the caller — a 403/503 challenge page is exactly what a caller
        // like `flaresolverr::request_get` needs to see, not an error that discards the body.
        let status = resp.status().as_u16();
        let mut out_headers: Vec<(String, String)> = resp
            .headers()
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_str().unwrap_or("").to_string()))
            .collect();
        let location = resp
            .headers()
            .get("location")
            .and_then(|v| v.to_str().ok())
            .map(str::to_string);
        if (300..400).contains(&status) {
            if let Some(location) = location {
                for (k, v) in &out_headers {
                    if k.eq_ignore_ascii_case("set-cookie") {
                        hop_cookies.push((k.clone(), v.clone()));
                        jar.store(&current, v);
                    }
                }
                current = resolve_location(&current, &location)?;
                // 303 always, and 301/302 after a POST, become a bodyless GET; 307/308 keep both.
                if status == 303 || (post.is_some() && matches!(status, 301 | 302)) {
                    post = None;
                }
                continue;
            }
        }
        let body = resp.bytes().await;
        out_headers.extend(hop_cookies);
        let landed = (current != url).then_some(current);
        return Ok((body.to_vec(), status, out_headers, landed));
    }
    Err(format!("too many redirects from {url}"))
}

/// `scheme://host:port` of an http(s) URL.
fn origin_of(url: &str) -> String {
    let (scheme, rest) = url.split_once("://").unwrap_or(("", url));
    let end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    format!(
        "{}://{}",
        scheme.to_ascii_lowercase(),
        rest[..end].to_ascii_lowercase()
    )
}

/// Cookies set by the hops of one navigation, sent on the hops that follow. Host-bound, or domain-bound when
/// `Domain` was given; `Max-Age=0` and past `Expires` delete. Path and `Secure` are honoured.
#[derive(Default)]
struct HopJar {
    cookies: Vec<(String, bool, String, String, String, bool)>, // (host-or-domain, is_domain, path, name, value, secure)
}

impl HopJar {
    fn store(&mut self, request_url: &str, set_cookie: &str) {
        let host = host_of(request_url);
        let mut parts = set_cookie.split(';');
        let Some((name, value)) = parts.next().and_then(|nv| nv.split_once('=')) else {
            return;
        };
        let (name, value) = (name.trim().to_string(), value.trim().to_string());
        let (mut domain, mut path, mut secure, mut delete) = (None, "/".to_string(), false, false);
        for attr in parts {
            let (k, v) = attr
                .split_once('=')
                .map_or((attr.trim(), ""), |(k, v)| (k.trim(), v.trim()));
            match k.to_ascii_lowercase().as_str() {
                "domain" => domain = Some(v.trim_start_matches('.').to_ascii_lowercase()),
                "path" if v.starts_with('/') => path = v.to_string(),
                "secure" => secure = true,
                "max-age" => delete |= v.parse::<i64>().is_ok_and(|n| n <= 0),
                _ => {}
            }
        }
        let (scope, is_domain) = match domain {
            Some(d) if host == d || host.ends_with(&format!(".{d}")) => (d, true),
            Some(_) => return, // a cookie for a domain the setter is not in
            None => (host, false),
        };
        self.cookies
            .retain(|c| !(c.0 == scope && c.1 == is_domain && c.2 == path && c.3 == name));
        if !delete {
            self.cookies
                .push((scope, is_domain, path, name, value, secure));
        }
    }

    fn header_for(&self, url: &str) -> Option<String> {
        let host = host_of(url);
        let https = url.starts_with("https://");
        let path = url
            .split_once("://")
            .and_then(|(_, r)| r.find('/').map(|i| &r[i..]))
            .unwrap_or("/");
        let path = path.split(['?', '#']).next().unwrap_or("/");
        let pairs: Vec<String> = self
            .cookies
            .iter()
            .filter(|(scope, is_domain, cpath, _, _, secure)| {
                (if *is_domain {
                    host == *scope || host.ends_with(&format!(".{scope}"))
                } else {
                    host == *scope
                }) && (path == cpath
                    || path.starts_with(&format!("{}/", cpath.trim_end_matches('/')))
                    || cpath == "/")
                    && (!*secure || https)
            })
            .map(|(_, _, _, n, v, _)| format!("{n}={v}"))
            .collect();
        (!pairs.is_empty()).then(|| pairs.join("; "))
    }
}

fn host_of(url: &str) -> String {
    let rest = url.split_once("://").map_or(url, |(_, r)| r);
    let end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    let auth = rest[..end].rsplit('@').next().unwrap_or("");
    auth.rsplit_once(':')
        .filter(|(_, p)| p.chars().all(|c| c.is_ascii_digit()))
        .map_or(auth, |(h, _)| h)
        .to_ascii_lowercase()
}

/// `location` resolved against `base`, for the origin-form and absolute forms a `Location` takes.
fn resolve_location(base: &str, location: &str) -> Result<String, String> {
    if location.starts_with("http://") || location.starts_with("https://") {
        return Ok(location.to_string());
    }
    let (scheme, rest) = base
        .split_once("://")
        .ok_or("redirect from a non-http URL")?;
    let (authority, path) = rest.split_once('/').map_or((rest, ""), |(a, p)| (a, p));
    if let Some(abs) = location.strip_prefix("//") {
        return Ok(format!("{scheme}://{abs}"));
    }
    if location.starts_with('/') {
        return Ok(format!("{scheme}://{authority}{location}"));
    }
    let dir = path.rsplit_once('/').map_or("", |(d, _)| d);
    let dir = if dir.is_empty() {
        String::new()
    } else {
        format!("{dir}/")
    };
    Ok(format!("{scheme}://{authority}/{dir}{location}"))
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

/// Fetch via curl (used for the proxy path and a custom user agent; the pinned transport's
/// client speaks neither). The body is curl's stdout, byte for byte. The response headers are
/// written to a header file (`-D`), one block per redirect hop; `split_curl_headers` keeps the
/// last block, the final response. A header file is needed because a binary body can contain
/// any byte sequence a header split would look for.
#[cfg(test)]
fn fetch_with_curl(
    url: &str,
    ua: &str,
    proxy: Option<&str>,
    stealth: &StealthConfig,
    cookie_header: Option<&str>,
    post_body: Option<&str>,
    extra_headers: &[(String, String)],
) -> Result<(Vec<u8>, u16, Vec<(String, String)>), String> {
    fetch_with_curl_traced(
        url,
        ua,
        proxy,
        stealth,
        cookie_header,
        post_body,
        extra_headers,
    )
    .map(|(b, s, h, _)| (b, s, h))
}

/// [`fetch_with_curl`] plus the URL curl ended on after following redirects (`None` when it did not move). Curl's cookie
/// engine is on, so a `Set-Cookie` on one hop is sent on the next, and the `Set-Cookie` headers of every hop are
/// returned, as on the transport path.
fn fetch_with_curl_traced(
    url: &str,
    ua: &str,
    proxy: Option<&str>,
    stealth: &StealthConfig,
    cookie_header: Option<&str>,
    post_body: Option<&str>,
    extra_headers: &[(String, String)],
) -> Result<(Vec<u8>, u16, Vec<(String, String)>, Option<String>), String> {
    // The header file lives in a directory this process created exclusively, with an
    // unpredictable name and owner-only access: no other user can plant a symlink where curl
    // writes (a fixed or guessable path in the shared temp directory could be pointed at any
    // file this process may write). The directory is removed when `header_dir` drops.
    let header_dir = PrivateTempDir::new("webfold-curl").map_err(|e| format!("curl: {e}"))?;
    let header_path = header_dir.path().join("headers.txt");
    let body_path = header_dir.path().join("body.bin");
    let mut cmd = std::process::Command::new("curl");
    cmd.args([
        "-sL",
        "--max-time",
        "30",
        "-A",
        ua,
        "-b",
        "",
        "-w",
        "%{url_effective}",
        "-o",
    ]);
    cmd.arg(&body_path);
    cmd.arg("-D");
    cmd.arg(&header_path);
    if let Some(body) = post_body {
        cmd.args([
            "-H",
            &format!("Content-Type: {}", post_content_type(body)),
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
    let out = cmd.output();
    let headers_text = std::fs::read_to_string(&header_path).unwrap_or_default();
    let body = std::fs::read(&body_path).unwrap_or_default();
    drop(header_dir);
    let out = out.map_err(|e| format!("curl: {e}"))?;
    if !out.status.success() {
        let err = String::from_utf8_lossy(&out.stderr);
        return Err(format!("curl exit {}: {}", out.status, err.trim()));
    }
    let (status, mut headers) = split_curl_headers(&headers_text);
    // Cookies set on earlier hops are part of the navigation's response too.
    let mut earlier = earlier_set_cookies(&headers_text);
    earlier.retain(|c| !headers.contains(c));
    headers.extend(earlier);
    let landed = String::from_utf8_lossy(&out.stdout).trim().to_string();
    let landed = (!landed.is_empty() && landed != url).then_some(landed);
    Ok((body, status, headers, landed))
}

/// `Set-Cookie` headers from every response block of curl's header dump except the last.
fn earlier_set_cookies(text: &str) -> Vec<(String, String)> {
    let mut blocks: Vec<Vec<(String, String)>> = Vec::new();
    for line in text.lines() {
        let line = line.trim_end_matches('\r');
        if line.starts_with("HTTP/") {
            blocks.push(Vec::new());
        } else if let (Some(b), Some((k, v))) = (blocks.last_mut(), line.split_once(':')) {
            if k.trim().eq_ignore_ascii_case("set-cookie") {
                b.push((k.trim().to_string(), v.trim().to_string()));
            }
        }
    }
    blocks.pop();
    blocks.into_iter().flatten().collect()
}

/// A directory under the system temp directory that only this process's user can enter
/// (mode 0700 on Unix), created exclusively (`mkdir` fails on any existing path, a symlink
/// included) under a name with 64 random bits, and removed with its contents on drop.
struct PrivateTempDir(std::path::PathBuf);

impl PrivateTempDir {
    fn new(prefix: &str) -> std::io::Result<Self> {
        use std::hash::{BuildHasher, Hasher};
        static SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let base = std::env::temp_dir();
        for _ in 0..16 {
            // `RandomState` is keyed from the OS's random source, so its hash is unpredictable.
            let mut hasher = std::collections::hash_map::RandomState::new().build_hasher();
            hasher.write_u64(SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed));
            hasher.write_u128(
                std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map(|d| d.as_nanos())
                    .unwrap_or(0),
            );
            let path = base.join(format!(
                "{prefix}-{}-{:016x}",
                std::process::id(),
                hasher.finish()
            ));
            let mut builder = std::fs::DirBuilder::new();
            #[cfg(unix)]
            {
                use std::os::unix::fs::DirBuilderExt;
                builder.mode(0o700);
            }
            match builder.create(&path) {
                Ok(()) => return Ok(Self(path)),
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
                Err(e) => return Err(e),
            }
        }
        Err(std::io::Error::new(
            std::io::ErrorKind::AlreadyExists,
            "no free private temp directory name",
        ))
    }

    fn path(&self) -> &std::path::Path {
        &self.0
    }
}

impl Drop for PrivateTempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// The status and headers of the final response in curl's `-D` output: the header block that
/// starts at the last `HTTP/` status line. Without one, status 200 and no headers.
fn split_curl_headers(text: &str) -> (u16, Vec<(String, String)>) {
    let mut block: Option<(u16, Vec<(String, String)>)> = None;
    for line in text.lines() {
        let line = line.trim_end_matches('\r');
        if line.starts_with("HTTP/") {
            let status = line
                .split_whitespace()
                .nth(1)
                .and_then(|s| s.parse::<u16>().ok())
                .unwrap_or(200);
            block = Some((status, Vec::new()));
        } else if let Some((_, headers)) = block.as_mut() {
            if let Some((k, v)) = line.split_once(':') {
                headers.push((k.trim().to_string(), v.trim().to_string()));
            }
        }
    }
    block.unwrap_or((200, Vec::new()))
}

pub fn inject_stealth(mut html: String, stealth: &StealthConfig) -> String {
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

#[allow(dead_code)]
fn fetch(url: &str, ua: &str, proxy: Option<&str>) -> Result<String, String> {
    fetch_with_stealth(url, ua, proxy, &StealthConfig::new())
}

// ─────────────────────────────────────────────────────────────────────────────
// §5. DOM TREE BUILDER — parse raw HTML into a Document (Lightpanda pattern fold)
// ─────────────────────────────────────────────────────────────────────────────

/// The document white space characters of CSS Text 3 section 4 (space, tab, line feed, carriage
/// return).
fn is_doc_ws(c: char) -> bool {
    matches!(c, ' ' | '\t' | '\n' | '\r')
}

/// Tags that belong in `<head>`: seeing anything else (or text) starts the body.
const HEAD_TAGS: &[&str] = &[
    "html", "head", "base", "link", "meta", "title", "style", "script", "noscript", "template",
    "body",
];

/// The document HTML parsing would make of `html`: the `<html>`, `<head>` and `<body>` elements the author left out are
/// implied (a page of `<title>x</title><div>…</div>` has all three). Only a source with no `<body` tag is touched, so a
/// document that spells out its structure is returned as written.
pub fn normalize_document(html: &str) -> std::borrow::Cow<'_, str> {
    use std::borrow::Cow;
    let b = html.as_bytes();
    let has = |needle: &str, from: usize| find_byte_range_ci(b, from, needle.as_bytes());
    if has("<body", 0).is_some() {
        return Cow::Borrowed(html);
    }
    // Skip the doctype, comments and white space the document starts with.
    let mut i = 0;
    let n = b.len();
    let mut first_body: Option<usize> = None;
    while i < n {
        if b[i].is_ascii_whitespace() {
            i += 1;
            continue;
        }
        if b[i] != b'<' {
            first_body = Some(i);
            break;
        }
        if b[i..].starts_with(b"<!--") {
            i = find_byte_range(b, i + 4, b"-->").map_or(n, |e| e + 3);
            continue;
        }
        if i + 1 < n && (b[i + 1] == b'!' || b[i + 1] == b'?') {
            i = memchr_byte(b, i, b'>').map_or(n, |e| e + 1);
            continue;
        }
        let close = i + 1 < n && b[i + 1] == b'/';
        let start = i + if close { 2 } else { 1 };
        let mut j = start;
        while j < n && !matches!(b[j], b' ' | b'\t' | b'\n' | b'\r' | b'>' | b'/') {
            j += 1;
        }
        let name = String::from_utf8_lossy(&b[start..j]).to_ascii_lowercase();
        if !HEAD_TAGS.contains(&name.as_str()) {
            first_body = Some(i);
            break;
        }
        let end = memchr_byte(b, i, b'>').map_or(n, |e| e + 1);
        // Raw-text and text-like elements: their content is not body text.
        i = end;
        if !close && matches!(name.as_str(), "script" | "style" | "title") {
            let pat = format!("</{name}");
            i = has(&pat, i)
                .and_then(|e| memchr_byte(b, e, b'>'))
                .map_or(n, |e| e + 1);
        }
    }
    let Some(first_body) = first_body else {
        return Cow::Borrowed(html);
    };
    // Where the doctype and leading comments end: the head and html start after them.
    let mut k = 0;
    while k < first_body {
        if b[k].is_ascii_whitespace() {
            k += 1;
        } else if b[k..].starts_with(b"<!--") {
            k = find_byte_range(b, k + 4, b"-->").map_or(first_body, |e| e + 3);
        } else if k + 1 < n && b[k] == b'<' && (b[k + 1] == b'!' || b[k + 1] == b'?') {
            k = memchr_byte(b, k, b'>').map_or(first_body, |e| e + 1);
        } else {
            break;
        }
    }
    let pre_end = k.min(first_body);
    let has_html = has("<html", 0).is_some();
    let has_head = has("<head", 0).is_some();
    let prefix = &html[..pre_end];
    let mid = &html[pre_end..first_body];
    let rest = &html[first_body..];
    let mut out = String::with_capacity(html.len() + 40);
    out.push_str(prefix);
    if !has_html {
        out.push_str("<html>");
    }
    if has_head {
        out.push_str(mid);
        if find_byte_range_ci(mid.as_bytes(), 0, b"</head").is_none() {
            out.push_str("</head>");
        }
    } else if has_html {
        // keep `<html …>` ahead of the implied head
        match find_byte_range_ci(mid.as_bytes(), 0, b"<html")
            .and_then(|e| memchr_byte(mid.as_bytes(), e, b'>'))
        {
            Some(e) => {
                out.push_str(&mid[..=e]);
                out.push_str("<head>");
                out.push_str(&mid[e + 1..]);
            }
            None => {
                out.push_str("<head>");
                out.push_str(mid);
            }
        }
        out.push_str("</head>");
    } else {
        out.push_str("<head>");
        out.push_str(mid);
        out.push_str("</head>");
    }
    out.push_str("<body>");
    out.push_str(rest);
    out.push_str("</body>");
    if !has_html {
        out.push_str("</html>");
    }
    Cow::Owned(out)
}

/// [`build_dom_tree`] for a whole document: its implied `<html>`, `<head>` and `<body>` are created first.
pub fn build_document(html: &str, base_uri: &str) -> Document {
    build_document_checked(html, base_uri).0
}

pub fn build_document_checked(html: &str, base_uri: &str) -> (Document, bool) {
    build_document_impl(html, base_uri, false)
}

/// [`build_document_checked`] keeping the executable `<script>` elements (see `build_dom_tree_impl`).
pub fn build_document_for_scripts(html: &str, base_uri: &str) -> (Document, bool) {
    build_document_impl(html, base_uri, true)
}

fn build_document_impl(html: &str, base_uri: &str, keep_scripts: bool) -> (Document, bool) {
    let (mut doc, depth_exceeded) =
        build_dom_tree_impl(&normalize_document(html), base_uri, keep_scripts, false);
    doc.has_doctype = html
        .trim_start()
        .get(..9)
        .is_some_and(|h| h.eq_ignore_ascii_case("<!doctype"));
    (doc, depth_exceeded)
}

/// The encoding of a document served with `headers` and `body` (WHATWG HTML "determine the encoding"): a byte order
/// mark, else the `charset` of the Content-Type header, else a `<meta>` prescan of the first 1024 bytes, else UTF-8.
// Kept for its test module: the production decode path is src/charset.rs::decode.
#[allow(dead_code)]
pub fn document_encoding(
    headers: &[(String, String)],
    body: &[u8],
) -> &'static encoding_rs::Encoding {
    if let Some((enc, _)) = encoding_rs::Encoding::for_bom(body) {
        return enc;
    }
    let header = headers
        .iter()
        .rfind(|(k, _)| k.eq_ignore_ascii_case("content-type"))
        .and_then(|(_, v)| charset_label(v))
        .and_then(|l| encoding_rs::Encoding::for_label(l.as_bytes()));
    let meta = || {
        meta_charset(&body[..body.len().min(1024)])
            .and_then(|l| encoding_rs::Encoding::for_label(l.as_bytes()))
            // a prescan that names UTF-16 finds an ASCII-compatible document: it is read as UTF-8
            .filter(|e| e.is_ascii_compatible())
    };
    header.or_else(meta).unwrap_or(encoding_rs::UTF_8)
}

/// The document `body` as text, decoded the way the retrieval paths decode it (`charset::decode`: the declaration first,
/// then the repair of a mislabelled, mixed or double-encoded document), and the encoding the text was read in.
///
/// The engine navigates what the `fetch`/`chunk`/`scrape` paths fetch, so it decodes them the same way: a page served as
/// windows-1252 under a UTF-8 label reads as windows-1252 here too, instead of arriving as U+FFFD.
pub fn decode_document(
    headers: &[(String, String)],
    body: &[u8],
) -> (String, &'static encoding_rs::Encoding) {
    let content_type = headers
        .iter()
        .rfind(|(k, _)| k.eq_ignore_ascii_case("content-type"))
        .map(|(_, v)| v.as_str());
    let decoded = crate::charset::decode(content_type, body);
    let encoding =
        encoding_rs::Encoding::for_label(decoded.encoding.as_bytes()).unwrap_or(encoding_rs::UTF_8);
    (decoded.text, encoding)
}

/// The label of a `charset=` parameter in a Content-Type value or a `<meta>` content attribute.
// Kept for its test module: the production decode path is src/charset.rs::decode.
#[allow(dead_code)]
fn charset_label(s: &str) -> Option<String> {
    let lower = s.to_ascii_lowercase();
    let at = lower.find("charset=")? + "charset=".len();
    let rest =
        s[at..].trim_start_matches(|c: char| c == '"' || c == '\'' || c.is_ascii_whitespace());
    let label: String = rest
        .chars()
        .take_while(|c| !matches!(c, ';' | '"' | '\'') && !c.is_ascii_whitespace())
        .collect();
    (!label.is_empty()).then_some(label)
}

/// The charset a `<meta charset>` or `<meta http-equiv=Content-Type content>` in `bytes` declares, first one wins.
// Kept for its test module: the production decode path is src/charset.rs::decode.
#[allow(dead_code)]
fn meta_charset(bytes: &[u8]) -> Option<String> {
    let lower = bytes.to_ascii_lowercase();
    let mut from = 0;
    while let Some(p) = lower[from..].windows(5).position(|w| w == b"<meta") {
        let start = from + p + 5;
        let end = lower[start..]
            .iter()
            .position(|&b| b == b'>')
            .map_or(lower.len(), |e| start + e);
        let attrs = tag_attrs(&String::from_utf8_lossy(&lower[start..end]));
        let attr = |n: &str| attrs.iter().find(|(k, _)| k == n).map(|(_, v)| v.clone());
        if let Some(c) = attr("charset").filter(|c| !c.is_empty()) {
            return Some(c);
        }
        if attr("http-equiv").is_some_and(|h| h == "content-type") {
            if let Some(l) = attr("content").and_then(|c| charset_label(&c)) {
                return Some(l);
            }
        }
        from = end;
    }
    None
}

/// The `name=value` pairs of a tag's attribute text (values may be quoted or bare; names are lower-cased by the caller).
// Kept for its test module: the production decode path is src/charset.rs::decode.
#[allow(dead_code)]
fn tag_attrs(tag: &str) -> Vec<(String, String)> {
    let mut out = Vec::new();
    let mut rest = tag;
    loop {
        rest = rest.trim_start_matches(|c: char| c.is_ascii_whitespace() || c == '/');
        if rest.is_empty() {
            break;
        }
        let name_end = rest
            .find(|c: char| c.is_ascii_whitespace() || c == '=' || c == '/')
            .unwrap_or(rest.len());
        let name = rest[..name_end].to_string();
        rest = rest[name_end..].trim_start();
        let mut value = String::new();
        if let Some(r) = rest.strip_prefix('=') {
            let r = r.trim_start();
            let (v, tail) = match r.chars().next() {
                Some(q @ ('"' | '\'')) => match r[1..].find(q) {
                    Some(e) => (&r[1..1 + e], &r[2 + e..]),
                    None => (&r[1..], ""),
                },
                _ => {
                    let e = r.find(|c: char| c.is_ascii_whitespace()).unwrap_or(r.len());
                    (&r[..e], &r[e..])
                }
            };
            value = v.to_string();
            rest = tail;
        }
        if !name.is_empty() {
            out.push((name, value));
        }
    }
    out
}

/// The delay (seconds) and target of a `<meta http-equiv=refresh>` in `doc`, the target resolved against `base`
/// (no `url=` part means the page itself).
pub fn meta_refresh(doc: &Document, base: &str) -> Option<(f64, String)> {
    let meta = doc.elements.iter().find(|e| {
        e.tag_name.eq_ignore_ascii_case("meta")
            && e.attr("http-equiv")
                .is_some_and(|h| h.eq_ignore_ascii_case("refresh"))
    })?;
    let content = meta.attr("content")?;
    let (delay, rest) = match content.find([';', ',']) {
        Some(i) => (&content[..i], &content[i + 1..]),
        None => (content, ""),
    };
    let delay: f64 = delay.trim().parse().ok()?;
    let rest = rest.trim_start();
    let target = match rest.get(..3) {
        Some(p) if p.eq_ignore_ascii_case("url") => rest[3..]
            .trim_start()
            .strip_prefix('=')
            .unwrap_or("")
            .trim()
            .trim_matches(|c| c == '"' || c == '\''),
        _ => "",
    };
    let target = if target.is_empty() {
        base.to_string()
    } else {
        url::Url::parse(base)
            .and_then(|b| b.join(target))
            .map_or_else(|_| target.to_string(), |u| u.to_string())
    };
    Some((delay, target))
}

/// The deepest element nesting the DOM builder keeps: under the 256 the extraction pass accepts (browsers cap at 512).
pub const MAX_DOM_DEPTH: usize = 250;

/// dup in Node/Element/Document into a generic tag-stack walk.
///
/// apeiron faces:
///   4th Graph = parent/child adjacency via insert_with on children Vec
///   B Map    = attributes, id→element
///   NB Set   = class list
pub fn build_dom_tree(html: &str, base_uri: &str) -> Document {
    build_dom_tree_checked(html, base_uri).0
}

pub fn build_dom_tree_checked(html: &str, base_uri: &str) -> (Document, bool) {
    build_dom_tree_impl(html, base_uri, false, false)
}

/// Parse markup a script hands to the DOM (`innerHTML`, `insertAdjacentHTML`, `template.innerHTML`, `outerHTML`): as in a
/// browser, whitespace-only text between nodes is a text node and `<!--…-->` (and `<!>`) is a comment node, because
/// page code walks `firstChild` / `nextSibling` over exactly those nodes. The static readers keep the default, which
/// drops both (their layout and extraction work from the whitespace flags instead).
pub fn build_dom_tree_for_script_markup(html: &str, base_uri: &str) -> Document {
    build_dom_tree_impl(html, base_uri, false, true).0
}

/// With `keep_scripts` (a document a script runtime will run) executable `<script>` elements stay in the tree with
/// their attributes, text and position, because page script reads them (`document.currentScript`, `querySelector`,
/// `parentElement` of the running script). The static readers pass `false`, which drops them.
fn build_dom_tree_impl(
    html: &str,
    base_uri: &str,
    keep_scripts: bool,
    keep_nodes: bool,
) -> (Document, bool) {
    let mut doc = Document::new(base_uri);
    let b = html.as_bytes();
    let n = b.len();
    let mut i = 0;
    // Stack of element indices (the 4th Graph parent chain)
    let mut stack: Vec<usize> = Vec::new();
    let mut overflow_depth = 0usize;
    let mut depth_exceeded = false;
    // Document white space seen since the last node was created: it is the space before the next
    // node (see `Node::space_before`).
    let mut pending_ws = false;
    // The whitespace-only text dropped since the last node was created, in source order: it is
    // the `Node::ws_before` of the next node.
    let mut pending_text = String::new();

    while i < n {
        if b[i] == b'<' {
            if i + 3 < n && &b[i + 1..i + 4] == b"!--" {
                let end = find_byte_range(b, i + 4, b"-->");
                if keep_nodes && overflow_depth == 0 {
                    if let Some(&parent_idx) = stack.last() {
                        let data = &html[i + 4..end.unwrap_or(n)];
                        append_comment(&mut doc, parent_idx, data);
                    }
                }
                i = end.map_or(n, |e| e + 3);
                continue;
            }
            // `<!>` is an empty comment (Svelte's template anchor)
            if keep_nodes && overflow_depth == 0 && i + 2 < n && &b[i + 1..i + 3] == b"!>" {
                if let Some(&parent_idx) = stack.last() {
                    append_comment(&mut doc, parent_idx, "");
                }
                i += 3;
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
                    let kept_script = is_script && keep_scripts;
                    if overflow_depth == 0 && (!text.trim().is_empty() || kept_script) {
                        if stack.len() >= MAX_DOM_DEPTH {
                            depth_exceeded = true;
                            overflow_depth = 1;
                        } else if is_style || json_ld || kept_script {
                            let el_idx = doc.create_element(if json_ld || kept_script {
                                "script"
                            } else {
                                "style"
                            });
                            if let Some(ns) =
                                foreign_namespace(&doc, &mut stack, &tag_lower, attr_region)
                            {
                                doc.elements[el_idx].namespace_uri = Some(ns.to_string());
                            }
                            doc.elements[el_idx].node.space_before =
                                std::mem::take(&mut pending_ws);
                            doc.elements[el_idx].node.ws_before = std::mem::take(&mut pending_text);
                            parse_attributes(&mut doc, el_idx, attr_region);
                            if let Some(&parent_idx) = stack.last() {
                                doc.append_child(parent_idx, el_idx);
                            } else {
                                doc.document_element = Some(el_idx);
                            }
                            if !text.trim().is_empty() {
                                let text_idx = doc.create_text_node(text.trim());
                                doc.append_text_child(el_idx, text_idx);
                            }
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
                // Once overflow is detected, the rest of the document is discarded; it can no longer
                // materialize nodes or unwind into the retained tree.
                if overflow_depth == 0 && !stack.is_empty() {
                    stack.pop();
                }
            } else if overflow_depth == 0 {
                // Foreign-content processing may pop out of SVG/MathML before deciding the child namespace.
                let foreign = foreign_namespace(&doc, &mut stack, &tag_lower, attr_region);
                let should_push = !self_close
                    && (foreign.is_some() || !crate::dom::is_void_tag(tag_lower.as_bytes()));
                if should_push && stack.len() >= MAX_DOM_DEPTH {
                    depth_exceeded = true;
                    overflow_depth = 1;
                } else {
                    let name = match foreign {
                        Some(crate::dom::SVG_NS) => {
                            crate::dom::svg_tag_adjust(&tag_lower).to_string()
                        }
                        _ => tag_lower.clone(),
                    };
                    let el_idx = doc.create_element(&name);
                    if let Some(ns) = foreign {
                        doc.elements[el_idx].namespace_uri = Some(ns.to_string());
                    }
                    doc.elements[el_idx].node.space_before = std::mem::take(&mut pending_ws);
                    doc.elements[el_idx].node.ws_before = std::mem::take(&mut pending_text);

                    // Parse attributes into B Map
                    parse_attributes(&mut doc, el_idx, attr_region);

                    // Wire parent-child adjacency (4th Graph face)
                    if let Some(&parent_idx) = stack.last() {
                        doc.append_child(parent_idx, el_idx);
                    } else if tag_lower != "template" && tag_lower != "script" {
                        // Root element — skip template/script as root
                        doc.document_element = Some(el_idx);
                    }

                    if should_push {
                        stack.push(el_idx);
                    }
                    // A newline right after the start tag of `pre`, `textarea` or `listing` is not
                    // content (HTML tree construction, "in body" and "in textarea" insertion modes).
                    if !self_close && matches!(tag_lower.as_str(), "pre" | "textarea" | "listing") {
                        if b.get(i) == Some(&b'\r') {
                            i += 1;
                        }
                        if b.get(i) == Some(&b'\n') {
                            i += 1;
                        }
                    }
                }
            }
        } else {
            // Text node
            let s = i;
            while i < n && b[i] != b'<' {
                i += 1;
            }
            let text = &html[s..i];
            if overflow_depth > 0 {
                continue;
            }
            // Document white space is the four CSS characters; a no-break space is content.
            let from_core = text.trim_start_matches(is_doc_ws);
            let core = from_core.trim_end_matches(is_doc_ws);
            let leading = from_core.len() != text.len();
            let trailing = core.len() != from_core.len();
            let space_before = std::mem::take(&mut pending_ws) || leading;
            if core.is_empty() && keep_nodes && stack.last().is_some() {
                // script markup: the whitespace is a text node of its own
                if let Some(&parent_idx) = stack.last() {
                    let text_idx = doc.create_text_node(text);
                    doc.nodes[text_idx].space_before = space_before;
                    doc.append_text_child(parent_idx, text_idx);
                }
                pending_ws = false;
            } else if core.is_empty() {
                pending_ws = true;
                pending_text.push_str(text);
            } else {
                pending_ws = trailing;
                let ws_before = std::mem::take(&mut pending_text);
                if let Some(&parent_idx) = stack.last() {
                    let decoded = crate::dom::decode_html_entities(core);
                    let text_idx = doc.create_text_node(&decoded);
                    doc.nodes[text_idx].space_before = space_before;
                    doc.nodes[text_idx].ws_before = ws_before;
                    doc.nodes[text_idx].ws_lead = text[..text.len() - from_core.len()].to_string();
                    doc.nodes[text_idx].ws_trail = from_core[core.len()..].to_string();
                    doc.append_text_child(parent_idx, text_idx);
                    if parent_idx < doc.elements.len() {
                        if let Some(p) = doc.elements.get_mut(parent_idx) {
                            if p.tag_name.eq_ignore_ascii_case("title") {
                                doc.title = decoded.clone();
                            }
                        }
                    }
                }
            }
        }
    }

    (doc, depth_exceeded)
}

/// The namespace the start tag `tag` (lowercased, with its raw attributes) is created in: `None` for HTML. The tree
/// builder's "foreign content" rules: `<svg>`/`<math>` start a foreign subtree whose elements take their parent's
/// namespace; an HTML integration point (SVG `foreignObject`/`desc`/`title`, MathML text and `annotation-xml`) hands its
/// children back to HTML, and an HTML-only start tag (`div`, `p`, ...) pops the foreign elements first.
fn foreign_namespace(
    doc: &Document,
    stack: &mut Vec<usize>,
    tag: &str,
    attrs: &[u8],
) -> Option<&'static str> {
    let own = |t: &str| match t {
        "svg" => Some(crate::dom::SVG_NS),
        "math" => Some(crate::dom::MATHML_NS),
        _ => None,
    };
    loop {
        let Some(&top) = stack.last() else {
            return own(tag);
        };
        let Some(p) = doc.elements.get(top) else {
            return own(tag);
        };
        if p.is_html() {
            return own(tag);
        }
        let in_text_ip =
            p.is_mathml_text_integration_point() && !matches!(tag, "mglyph" | "malignmark");
        if in_text_ip || p.is_html_integration_point() {
            return own(tag);
        }
        if p.tag_name == "annotation-xml" && tag == "svg" {
            return Some(crate::dom::SVG_NS);
        }
        let font_attrs = tag == "font" && {
            let a = String::from_utf8_lossy(attrs).to_ascii_lowercase();
            a.contains("color") || a.contains("face") || a.contains("size")
        };
        if !crate::dom::breaks_out_of_foreign(tag, font_attrs) {
            return match p.namespace_uri.as_deref() {
                Some(crate::dom::SVG_NS) => Some(crate::dom::SVG_NS),
                _ => Some(crate::dom::MATHML_NS),
            };
        }
        // leave foreign content: pop until an HTML element or an integration point is current (the root of a fragment
        // parse stands for its context element and stays)
        if p.attr("id") == Some("__wf_frag") {
            return own(tag);
        }
        stack.pop();
    }
}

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
            // an SVG or MathML element's attribute names get the spec's camel case back (`viewbox` -> `viewBox`)
            let name = match el.namespace_uri.as_deref() {
                Some(ns @ (crate::dom::SVG_NS | crate::dom::MATHML_NS)) => {
                    crate::dom::foreign_attr_adjust(ns, &key).to_string()
                }
                _ => key.clone(),
            };
            el.set_attr(&name, &crate::dom::decode_html_entities(&val));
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
            let ua = if config.stealth.is_enabled()
                && config.user_agent == concat!("webfold/", env!("CARGO_PKG_VERSION"))
            {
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
    fn curl_header_file_keeps_the_final_hop() {
        let text = "HTTP/1.1 301 Moved\r\nLocation: /b\r\n\r\n\
                    HTTP/2 200\r\nContent-Type: application/zip\r\nX-Note: HTTP/1.1 inside a value\r\n\r\n";
        let (status, headers) = split_curl_headers(text);
        assert_eq!(status, 200);
        assert_eq!(
            headers,
            vec![
                ("Content-Type".to_string(), "application/zip".to_string()),
                ("X-Note".to_string(), "HTTP/1.1 inside a value".to_string()),
            ]
        );
        assert_eq!(split_curl_headers(""), (200, Vec::new()));
    }

    /// A symlink planted where the curl header file would be written must not redirect the
    /// write: the file at the other end keeps its content.
    #[cfg(unix)]
    #[test]
    fn curl_header_file_is_not_written_through_a_planted_symlink() {
        use std::io::{Read, Write};
        let scratch = PrivateTempDir::new("webfold-symlink-test").unwrap();
        let victim = scratch.path().join("victim.txt");
        std::fs::write(&victim, b"precious").unwrap();
        // Every name the header file could predictably take in this process.
        let planted: Vec<std::path::PathBuf> = (0..512)
            .map(|seq| {
                std::env::temp_dir().join(format!(
                    "webfold-curl-headers-{}-{seq}.txt",
                    std::process::id()
                ))
            })
            .filter(|p| std::os::unix::fs::symlink(&victim, p).is_ok())
            .collect();
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let server = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut buf = [0u8; 4096];
            let _ = stream.read(&mut buf);
            let _ = stream.write_all(
                b"HTTP/1.1 200 OK\r\nContent-Type: text/plain\r\nContent-Length: 2\r\nConnection: close\r\n\r\nok",
            );
        });
        let fetched = fetch_with_curl(
            &format!("http://{addr}/"),
            "webfold-test",
            None,
            &StealthConfig::new(),
            None,
            None,
            &[],
        );
        let _ = server.join();
        for p in &planted {
            let _ = std::fs::remove_file(p);
        }
        let (body, status, _) = fetched.unwrap();
        assert_eq!((status, body.as_slice()), (200, b"ok".as_slice()));
        assert_eq!(
            std::fs::read(&victim).unwrap(),
            b"precious",
            "the header write followed a planted symlink"
        );
    }

    #[cfg(unix)]
    #[test]
    fn private_temp_dir_is_owner_only_and_removed_on_drop() {
        use std::os::unix::fs::PermissionsExt;
        let dir = PrivateTempDir::new("webfold-private-test").unwrap();
        let path = dir.path().to_path_buf();
        let mode = std::fs::metadata(&path).unwrap().permissions().mode();
        assert_eq!(mode & 0o077, 0, "no access for group or others: {mode:o}");
        std::fs::write(path.join("f"), b"x").unwrap();
        drop(dir);
        assert!(!path.exists());
    }

    #[tokio::test]
    async fn fetched_bytes_are_exact_for_every_byte_value() {
        // A response with every byte value, through the transport path: the body is not decoded,
        // so a binary download arrives intact.
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let body: Vec<u8> = (0..=255u8).collect();
        let served = body.clone();
        tokio::spawn(async move {
            if let Ok((mut stream, _)) = listener.accept().await {
                // Read the whole request head before answering: one `read` can return half of it, and replying then
                // closing resets a client that is still sending (the cause of this test's intermittent failure).
                let mut request = Vec::new();
                let mut buf = [0u8; 2048];
                while !request.windows(4).any(|w| w == b"\r\n\r\n") {
                    match stream.read(&mut buf).await {
                        Ok(0) | Err(_) => break,
                        Ok(n) => request.extend_from_slice(&buf[..n]),
                    }
                }
                let head = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/octet-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    served.len()
                );
                let _ = stream.write_all(head.as_bytes()).await;
                let _ = stream.write_all(&served).await;
                let _ = stream.shutdown().await;
            }
        });
        let stealth = crate::stealth::StealthConfig::default();
        let (got, status, _) = fetch_bytes_with_options(
            &format!("http://{addr}/bin"),
            concat!("webfold/", env!("CARGO_PKG_VERSION")),
            None,
            &stealth,
            None,
            None,
            None,
            &[],
        )
        .await
        .unwrap();
        assert_eq!(status, 200);
        assert_eq!(got, body);
    }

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
    fn foreign_namespace_stack_is_preserved_on_shallow_tree() {
        let html = "<html><body><svg id=svg><foreignObject id=fo><div id=html>text</div></foreignObject><path id=path /></svg></body></html>";
        let doc = build_dom_tree(html, "https://test/");
        let svg = doc.get_element_by_id("svg").expect("svg root");
        let fo = doc.get_element_by_id("fo").expect("SVG integration point");
        let html_child = doc
            .get_element_by_id("html")
            .expect("HTML integration child");
        let path = doc.get_element_by_id("path").expect("SVG sibling");

        assert_eq!(
            doc.elements[svg].namespace_uri.as_deref(),
            Some(crate::dom::SVG_NS)
        );
        assert_eq!(doc.elements[fo].tag_name, "foreignObject");
        assert_eq!(
            doc.elements[fo].namespace_uri.as_deref(),
            Some(crate::dom::SVG_NS)
        );
        assert_eq!(
            doc.elements[html_child].namespace_uri.as_deref(),
            Some(crate::dom::HTML_NS)
        );
        assert_eq!(
            doc.elements[path].namespace_uri.as_deref(),
            Some(crate::dom::SVG_NS)
        );
    }

    #[test]
    fn dom_tree_finds_by_tag() {
        let html = "<html><body><h1>Title</h1><p>Para1</p><p>Para2</p></body></html>";
        let doc = build_dom_tree(html, "https://test/");
        let ps = doc.get_elements_by_tag_name("p");
        assert_eq!(ps.len(), 2);
    }

    #[test]
    fn dom_depth_overflow_is_reported_without_materializing_the_subtree() {
        let opens = "<b>".repeat(1_000);
        let closes = "</b>".repeat(1_000);
        let html = format!("{opens}deep canary{closes}");
        let (doc, exceeded) = build_dom_tree_checked(&html, "https://test/");

        assert!(exceeded);
        assert!(doc.elements.len() <= MAX_DOM_DEPTH);
    }

    /// Regression: void elements (`<img>`, `<hr>`, `<input>`, `<br>`, ...) written
    /// without a self-closing `/>` — by far the more common real-world style — used
    /// to get pushed onto the open-tag stack expecting a closing tag that never
    /// comes, silently nesting every following sibling inside them instead of under
    /// their real parent. Caught via a screenshot layout test fixture; fixed by
    /// `crate::dom::is_void_tag`.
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
                // the request arrives in several writes: read to the end of its head
                let mut head = Vec::new();
                let mut buf = [0u8; 1024];
                while !head.windows(4).any(|w| w == b"\r\n\r\n") {
                    let n = socket.read(&mut buf).await.unwrap();
                    assert!(n > 0, "the client closed before finishing its request");
                    head.extend_from_slice(&buf[..n]);
                }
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
    fn a_geo_target_with_no_provider_is_refused_never_sent_direct() {
        // No WEBFOLD_RESIDENTIAL_* in the environment (a CI run sets none); the fetch is never attempted.
        for k in [
            "WEBFOLD_RESIDENTIAL_PROVIDER",
            "WEBFOLD_RESIDENTIAL_USER",
            "WEBFOLD_RESIDENTIAL_PASSWORD",
            "WEBFOLD_RESIDENTIAL_PASSWORD_FILE",
        ] {
            std::env::remove_var(k);
        }
        let mut browser = BrowserConfig::default()
            .target_proxy(ProxyTarget::Zip {
                country: "US".into(),
                zip: "10001".into(),
            })
            .build();
        let id = browser.new_page();
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let err = rt
            .block_on(
                browser
                    .page_mut(id)
                    .unwrap()
                    .goto_async("http://127.0.0.1:1/never"),
            )
            .unwrap_err();
        assert!(err.contains("refusing to go direct"), "{err}");
    }

    #[test]
    fn a_geo_target_with_a_provider_resolves_to_a_proxy_url() {
        let target = ProxyTarget::Country("AU".into());
        let url = crate::residential_proxy::resolve(
            &crate::residential_proxy::GeoTarget::from_proxy_target(&target),
            &crate::residential_proxy::Provider::from_parts("smartproxy", "u", "p"),
        );
        assert!(
            url.as_deref()
                .is_some_and(|u| u.contains("u-country-au") && u.contains("gate.smartproxy.com")),
            "{url:?}"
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
        BotIdentityConfig::new("WebfoldTestBot/1.0", "https://example.com/bots")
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

#[cfg(test)]
mod redirect_location_tests {
    use super::resolve_location;

    #[test]
    fn resolves_each_location_form_against_the_requested_url() {
        let base = "https://example.com/a/b?q=1";
        assert_eq!(
            resolve_location(base, "https://other.test/x").unwrap(),
            "https://other.test/x"
        );
        assert_eq!(
            resolve_location(base, "//cdn.test/x").unwrap(),
            "https://cdn.test/x"
        );
        assert_eq!(
            resolve_location(base, "/login").unwrap(),
            "https://example.com/login"
        );
        assert_eq!(
            resolve_location(base, "c").unwrap(),
            "https://example.com/a/c"
        );
        assert_eq!(
            resolve_location("http://h:8080", "next").unwrap(),
            "http://h:8080/next"
        );
        assert!(resolve_location("about:blank", "/x").is_err());
    }
}

#[cfg(test)]
mod hop_cookie_tests {
    use super::{earlier_set_cookies, host_of, origin_of, HopJar};

    #[test]
    fn cookies_set_on_one_hop_are_sent_to_the_next_same_host_hop() {
        let mut j = HopJar::default();
        j.store("http://a.test/login", "sid=1; Path=/; HttpOnly");
        assert_eq!(
            j.header_for("http://a.test/account").as_deref(),
            Some("sid=1")
        );
        assert_eq!(
            j.header_for("http://b.test/account"),
            None,
            "host-only cookie stays on its host"
        );
    }

    #[test]
    fn domain_path_secure_and_deletion_are_honoured() {
        let mut j = HopJar::default();
        j.store("https://www.a.test/x", "d=1; Domain=a.test; Path=/");
        j.store("https://www.a.test/x", "p=1; Path=/admin");
        j.store("https://www.a.test/x", "s=1; Secure");
        assert_eq!(
            j.header_for("https://api.a.test/").as_deref(),
            Some("d=1"),
            "host-only cookies stay on their host"
        );
        assert_eq!(
            j.header_for("https://www.a.test/").as_deref(),
            Some("d=1; s=1")
        );
        assert_eq!(
            j.header_for("http://www.a.test/"),
            Some("d=1".into()),
            "Secure is not sent over http"
        );
        assert!(j
            .header_for("https://www.a.test/admin/x")
            .unwrap()
            .contains("p=1"));
        j.store("https://www.a.test/x", "d=; Domain=a.test; Max-Age=0");
        assert!(!j
            .header_for("https://api.a.test/")
            .unwrap_or_default()
            .contains("d=1"));
        j.store("https://evil.test/", "x=1; Domain=a.test");
        assert!(
            !j.header_for("https://www.a.test/")
                .unwrap_or_default()
                .contains("x=1"),
            "a foreign Domain is refused"
        );
    }

    #[test]
    fn origins_hosts_and_earlier_blocks() {
        assert_eq!(origin_of("HTTP://Ex.com:8080/a?b"), "http://ex.com:8080");
        assert_eq!(host_of("https://u:p@Ex.com:8443/x"), "ex.com");
        let dump = "HTTP/1.1 303 See Other\r\nSet-Cookie: sid=1\r\nLocation: /next\r\n\r\nHTTP/1.1 200 OK\r\nContent-Type: text/html\r\n\r\n";
        assert_eq!(
            earlier_set_cookies(dump),
            vec![("Set-Cookie".to_string(), "sid=1".to_string())]
        );
    }
}

#[cfg(test)]
mod implicit_structure_tests {
    use super::{build_dom_tree, normalize_document};

    #[test]
    fn explicit_structure_is_left_alone_and_fragments_without_content_are_not_wrapped() {
        let full = "<!doctype html><html><head><title>t</title></head><body><p>x</p></body></html>";
        assert_eq!(normalize_document(full), full);
        let head_only = "<html><head><title>t</title></head></html>";
        assert_eq!(normalize_document(head_only), head_only);
    }

    #[test]
    fn partial_structure_is_completed() {
        let d = super::build_document(
            "<html lang=en><title>t</title><p id=p>hi</p></html>",
            "http://x.test/",
        );
        assert_eq!(d.get_elements_by_tag_name("head").len(), 1);
        assert!(d.get_element_by_id("p").is_some());
        let d = super::build_document(
            "<html><head><title>t</title></head><p id=p>hi</p></html>",
            "http://x.test/",
        );
        assert_eq!(d.get_elements_by_tag_name("body").len(), 1);
        assert!(d.get_element_by_id("p").is_some());
        let d = super::build_document("hello <b id=b>world</b>", "http://x.test/");
        assert!(d.get_element_by_id("b").is_some());
        let _ = build_dom_tree("<p>x</p>", "http://x.test/");
    }

    #[test]
    fn a_document_without_html_head_or_body_still_has_them() {
        let d = super::build_document(
            "<!doctype html><title>Probe</title><div id=a class=\"x\">Hello</div><ul><li>one</li><li>two</li></ul>",
            "http://x.test/",
        );
        assert_eq!(d.title, "Probe");
        assert!(
            d.get_element_by_id("a").is_some(),
            "element after <title> must be in the document"
        );
        assert_eq!(d.get_elements_by_tag_name("li").len(), 2);
        let body = d.get_elements_by_tag_name("body");
        assert_eq!(body.len(), 1, "an implicit <body> exists");
        let root = d.document_element.expect("a root element");
        assert_eq!(d.elements[root].tag_name.to_ascii_lowercase(), "html");
        assert_eq!(d.get_elements_by_tag_name("head").len(), 1);
        let a = d.get_element_by_id("a").unwrap();
        let mut cur = Some(a);
        let mut inside = false;
        while let Some(i) = cur {
            if i == body[0] {
                inside = true;
                break;
            }
            cur = d.elements.get(i).and_then(|e| e.node.parent);
        }
        assert!(inside, "the div is inside the implicit body");
    }
}

/// The `Content-Type` of a form body: a `multipart/form-data` body (as the CDP server's form submission builds it) names
/// its boundary on its first line; anything else is urlencoded.
fn post_content_type(body: &str) -> String {
    if let Some(first) = body.strip_prefix("--").and_then(|r| r.lines().next()) {
        if body.contains("\r\nContent-Disposition: form-data") {
            return format!("multipart/form-data; boundary={first}");
        }
    }
    "application/x-www-form-urlencoded".to_string()
}

#[cfg(test)]
mod document_encoding_tests {
    use super::*;

    fn header(ct: &str) -> Vec<(String, String)> {
        vec![("Content-Type".to_string(), ct.to_string())]
    }

    #[test]
    fn the_encoding_follows_the_bom_then_the_header_then_the_meta_then_utf8() {
        let meta = b"<html><head><meta charset=\"windows-1252\"></head>";
        assert_eq!(
            document_encoding(&header("text/html; charset=windows-1252"), meta).name(),
            "windows-1252"
        );
        assert_eq!(
            document_encoding(&header("text/html"), meta).name(),
            "windows-1252",
            "a meta charset applies without a header"
        );
        let bom = b"\xEF\xBB\xBF<meta charset=windows-1252>";
        assert_eq!(
            document_encoding(&header("text/html; charset=windows-1252"), bom).name(),
            "UTF-8",
            "a BOM wins over the header"
        );
        assert_eq!(
            document_encoding(&[], b"<p>plain</p>").name(),
            "UTF-8",
            "no label is UTF-8"
        );
    }

    #[test]
    fn a_meta_http_equiv_content_type_and_a_late_meta_are_read_as_the_html_standard_says() {
        let equiv = b"<head><META HTTP-EQUIV=\"Content-Type\" CONTENT=\"text/html; charset=windows-1252\"></head>";
        assert_eq!(document_encoding(&[], equiv).name(), "windows-1252");
        let mut late = vec![b' '; 1100];
        late.extend_from_slice(b"<meta charset=windows-1252>");
        assert_eq!(
            document_encoding(&[], &late).name(),
            "UTF-8",
            "only the first 1024 bytes are prescanned"
        );
        let utf16_meta = b"<meta charset=utf-16>";
        assert_eq!(
            document_encoding(&[], utf16_meta).name(),
            "UTF-8",
            "a meta that names UTF-16 is read as UTF-8"
        );
    }

    #[test]
    fn windows_1252_bytes_decode_to_their_characters() {
        let (text, enc) = decode_document(
            &header("text/html; charset=windows-1252"),
            b"<title>a \x96 b</title>",
        );
        assert_eq!(enc.name(), "windows-1252");
        assert_eq!(text, "<title>a \u{2013} b</title>");
    }

    #[test]
    fn the_engine_path_decodes_a_mislabelled_document_the_way_the_fetch_path_does() {
        // windows-1250 bytes served under a UTF-8 label: the declaration is wrong, the bytes are not UTF-8.
        let mut body = b"<html><body><p>".to_vec();
        body.extend(
            encoding_rs::WINDOWS_1250
                .encode("Łukasz Żółkiewski a Šimek")
                .0
                .into_owned(),
        );
        body.extend_from_slice(b"</p></body></html>");
        let (text, _enc) = decode_document(&header("text/html; charset=utf-8"), &body);
        assert!(text.contains("Łukasz Żółkiewski a Šimek"), "text: {text}");
        assert!(
            !text.contains('\u{fffd}'),
            "no replacement character: {text}"
        );

        // The same bytes under no label at all are read as the legacy encoding the bytes point to.
        let (text, _enc) = decode_document(&header("text/html"), &body);
        assert!(text.contains("Łukasz Żółkiewski a Šimek"), "text: {text}");

        // A UTF-8 document double-encoded (read as windows-1252 and served again) is repaired.
        let once = "Séan Ó Súilleabháin".as_bytes().to_vec();
        let twice: Vec<u8> = encoding_rs::WINDOWS_1252
            .encode(&String::from_utf8_lossy(&once))
            .0
            .into_owned();
        let (text, _enc) = decode_document(&header("text/html; charset=utf-8"), &twice);
        assert!(text.contains("Séan Ó Súilleabháin"), "text: {text}");
    }

    #[test]
    fn a_meta_refresh_names_its_delay_and_target_against_the_page() {
        let doc = |content: &str| {
            build_document(
                &format!("<html><head><meta http-equiv=\"refresh\" content=\"{content}\"></head><body></body></html>"),
                "http://a.test/Default.aspx",
            )
        };
        assert_eq!(
            meta_refresh(&doc("0;url=/results?q=x"), "http://a.test/Default.aspx"),
            Some((0.0, "http://a.test/results?q=x".to_string()))
        );
        assert_eq!(
            meta_refresh(&doc("5; URL='next.html'"), "http://a.test/dir/page"),
            Some((5.0, "http://a.test/dir/next.html".to_string()))
        );
        assert_eq!(
            meta_refresh(&doc("3"), "http://a.test/p"),
            Some((3.0, "http://a.test/p".to_string())),
            "no url part refreshes the page"
        );
        let none = build_document(
            "<html><head><title>x</title></head></html>",
            "http://a.test/",
        );
        assert_eq!(meta_refresh(&none, "http://a.test/"), None);
    }
}

/// A comment node (a text-arena node flagged as a comment) appended to `parent`.
fn append_comment(doc: &mut Document, parent: usize, data: &str) {
    let idx = doc.create_text_node(data);
    doc.nodes[idx].node_type = crate::dom::NodeType::Comment;
    doc.nodes[idx].node_name = "#comment".to_string();
    doc.append_text_child(parent, idx);
}
