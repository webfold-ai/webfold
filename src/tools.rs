//! **tools.rs — webfold tool registry** — single source of truth for all tool
//! definitions consumed by both the CLI (--list-tools) and the MCP server.
//!
//! To add a tool: append one `ToolSpec` entry here, implement it in the
//! relevant module, then wire it in `mcp.rs`'s `handle_tool` and/or `main.rs`'s
//! CLI subcommand match.  The name + description + schema are NEVER duplicated
//! — they live only here.

//! **tools.rs — webfold tool registry**

// ─────────────────────────────────────────────────────────────────────────────
// Tool spec — one per tool, declared once
// ─────────────────────────────────────────────────────────────────────────────

/// One entry in the registry.  `input_schema` is a JSON Schema string
/// (used verbatim in MCP's tools/list response and CLI's --list-tools output).
#[derive(Clone)]
pub struct ToolSpec {
    /// MCP tool name, also used as the CLI subcommand name
    pub name: &'static str,
    /// Human-readable description
    pub description: &'static str,
    /// JSON Schema for the tool's input (MCP tools/call arguments)
    pub input_schema: &'static str,
}

/// All webfold tools, in registry order.
pub const TOOL_DEFINITIONS: &[ToolSpec] = &[
    // ── 1. seo_analyze ───────────────────────────────────────────────────────
    ToolSpec {
        name: "seo_analyze",
        description: "Fetch a URL and return a full structured SEO analysis: title, meta description, headings, OG tags, Twitter cards, JSON-LD schema, word count, link counts, emails, phone numbers, social handles, and quality signals.",
        input_schema: r#"{"type":"object","properties":{"url":{"type":"string","description":"The URL to analyze"}},"required":["url"]}"#,
    },
    // ── 2. scrape_page ───────────────────────────────────────────────────────
    ToolSpec {
        name: "scrape_page",
        description: "Fetch a URL and return clean markdown (content/chrome split via webfold's to_blocks renderer).",
        input_schema: r#"{"type":"object","properties":{"url":{"type":"string","description":"The URL to scrape"}},"required":["url"]}"#,
    },
    // ── 3. extract_reel ──────────────────────────────────────────────────────
    ToolSpec {
        name: "extract_reel",
        description: "Extract a video reel (Instagram Reels, TikTok, YouTube Shorts) and return structured metadata: caption, hashtags, mentions, music, author, like_count, comment_count, view_count, and platform. Falls back to og: meta if JS auth-gated.",
        input_schema: r#"{"type":"object","properties":{"url":{"type":"string","description":"The reel URL"},"auth_cookies":{"type":"string","description":"Optional semicolon-separated cookie string for auth-gated content"}},"required":["url"]}"#,
    },
    // ── 4. search_crawl ───────────────────────────────────────────────────────
    ToolSpec {
        name: "search_crawl",
        description: "Search the crawl index using a term-frequency relevance score: query-term boundary matches normalised by the log of page length. Returns ranked results with scores.",
        input_schema: r#"{"type":"object","properties":{"query":{"type":"string","description":"The search query"},"limit":{"type":"number","description":"Max results to return (default 10)"}},"required":["query"]}"#,
    },
    // ── 5. crawl_start ────────────────────────────────────────────────────────
    ToolSpec {
        name: "crawl_start",
        description: "Start a streaming crawl. Returns immediately with a session id; progress events are emitted as JSON-RPC notifications to stdout.",
        input_schema: r#"{"type":"object","properties":{"url":{"type":"string","description":"The starting URL"},"max_pages":{"type":"number","description":"Maximum pages to crawl (default 50)"},"max_depth":{"type":"number","description":"Maximum link-follow depth (default 3)"},"rate_limit_ms":{"type":"number","description":"Minimum ms between requests to the same domain (default 1000)"}},"required":["url"]}"#,
    },
    // ── 6. crawl_status ──────────────────────────────────────────────────────
    ToolSpec {
        name: "crawl_status",
        description: "Get the status of the active crawl session.",
        input_schema: r#"{"type":"object","properties":{"session_id":{"type":"string","description":"The session id returned by crawl_start"}}}"#,
    },
    // ── 7. crawl_cancel ──────────────────────────────────────────────────────
    ToolSpec {
        name: "crawl_cancel",
        description: "Cancel the active crawl session.",
        input_schema: r#"{"type":"object","properties":{"session_id":{"type":"string","description":"The session id returned by crawl_start"}}}"#,
    },
    // ── 8. crawl_pause ────────────────────────────────────────────────────────
    ToolSpec {
        name: "crawl_pause",
        description: "Pause the active crawl session and save its state to a snapshot file. Returns the path to the saved snapshot.",
        input_schema: r#"{"type":"object","properties":{"session_id":{"type":"string","description":"The session id returned by crawl_start"},"path":{"type":"string","description":"Path to save the snapshot file"}}}"#,
    },
    // ── 9. crawl_resume ──────────────────────────────────────────────────────
    ToolSpec {
        name: "crawl_resume",
        description: "Resume a paused crawl from a snapshot file. Loads the saved crawl state and restarts crawling from where it left off.",
        input_schema: r#"{"type":"object","properties":{"session_id":{"type":"string","description":"The session id for the resumed crawl"},"path":{"type":"string","description":"Path to the snapshot file from crawl_pause"},"max_pages":{"type":"number","description":"Maximum pages to crawl (default 50)"}},"required":["path"]}"#,
    },
    // ── 10. summarize ─────────────────────────────────────────────────────────
    ToolSpec {
        name: "summarize",
        description: "Summarize a page into a short paragraph. Uses the page's existing summary if present in the record, otherwise generates one.",
        input_schema: r#"{"type":"object","properties":{"url":{"type":"string","description":"The URL to summarize"},"max_words":{"type":"number","description":"Maximum word count for the summary (default 80)"}},"required":["url"]}"#,
    },
    // ── 11. extract_structured ───────────────────────────────────────────────
    ToolSpec {
        name: "extract_structured",
        description: "Extract structured data from a page's markdown using a JSON schema. The schema can be a product, article, FAQ, or any structured type — returns matched fields.",
        input_schema: r#"{"type":"object","properties":{"url":{"type":"string","description":"The URL to extract from"},"schema":{"type":"object","description":"JSON Schema describing the fields to extract"},"schema_type":{"type":"string","description":"Named schema type hint: product, article, faq, person, event, or custom"}},"required":["url","schema"]}"#,
    },
    // ── 12. brand_assets ─────────────────────────────────────────────────────
    ToolSpec {
        name: "brand_assets",
        description: "Extract brand assets from a URL: favicon, Open Graph images, theme colors, font families, and social profile handles.",
        input_schema: r#"{"type":"object","properties":{"url":{"type":"string","description":"The URL to extract brand assets from"}},"required":["url"]}"#,
    },
    // ── 13. diff_snapshots ────────────────────────────────────────────────────
    ToolSpec {
        name: "diff_snapshots",
        description: "Compare two URL snapshots and return a block-level diff with added, removed, and changed sections, plus a summary.",
        input_schema: r#"{"type":"object","properties":{"url":{"type":"string","description":"The URL that was snapshotted"},"before":{"type":"string","description":"The previous snapshot (markdown)"},"after":{"type":"string","description":"The current snapshot (markdown)"}},"required":["url","before","after"]}"#,
    },
    // ── 14. sitemap_map ──────────────────────────────────────────────────────
    ToolSpec {
        name: "sitemap_map",
        description: "Fetch and parse a sitemap (or sitemap index) and return all discovered URLs with their lastmod, changefreq, and priority metadata. Does not fetch page content.",
        input_schema: r#"{"type":"object","properties":{"url":{"type":"string","description":"The sitemap or sitemap-index URL"}},"required":["url"]}"#,
    },
    // ── 15. sitemap_urls ─────────────────────────────────────────────────────
    ToolSpec {
        name: "sitemap_urls",
        description: "Fetch a sitemap and return a flat list of all URL strings found. Stops at the first non-index sitemap when given a sitemap-index.",
        input_schema: r#"{"type":"object","properties":{"url":{"type":"string","description":"The sitemap or sitemap-index URL"}},"required":["url"]}"#,
    },
    // ── 16. web_search ───────────────────────────────────────────────────────
    ToolSpec {
        name: "web_search",
        description: "Search the web via DuckDuckGo HTML and return structured results: title, URL, and snippet. Useful for SERP analysis and competitive research.",
        input_schema: r#"{"type":"object","properties":{"query":{"type":"string","description":"The search query"},"count":{"type":"number","description":"Number of results to return (default 10, max 50)"}},"required":["query"]}"#,
    },
    // ── 17. batch_scrape ──────────────────────────────────────────────────────
    ToolSpec {
        name: "batch_scrape",
        description: "Scrape multiple URLs in parallel and return all results. Each URL is fetched concurrently (bounded by concurrency limit), with markdown extraction and title parsing. Failed URLs are reported separately.",
        input_schema: r#"{"type":"object","properties":{"urls":{"type":"array","items":{"type":"string"},"description":"List of URLs to scrape"},"concurrency":{"type":"number","description":"Max concurrent fetches (default 8, max 64)"}},"required":["urls"]}"#,
    },
    // ── 18. keyword_research ─────────────────────────────────────────────────
    ToolSpec {
        name: "keyword_research",
        description: "Extract top keywords from a URL or markdown text using TF-IDF-style scoring. Returns ranked keywords with scores weighted by HTML structure (h1=5x, h2=3x, h3=2x, first paragraph=2x), plus suggested related terms.",
        input_schema: r#"{"type":"object","properties":{"url":{"type":"string","description":"The URL to extract keywords from"},"text":{"type":"string","description":"Alternatively, raw markdown/text to extract keywords from"},"max_keywords":{"type":"number","description":"Maximum number of keywords to return (default 10)"}},"required":["url"]}"#,
    },
    // ── 19. change_watch_check ───────────────────────────────────────────────
    ToolSpec {
        name: "change_watch_check",
        description: "Check a watched URL for changes. Fetches the current page, compares against the last stored snapshot (in storage_dir), and returns a diff with added/removed/modified blocks.",
        input_schema: r#"{"type":"object","properties":{"url":{"type":"string","description":"The URL to check"},"storage_dir":{"type":"string","description":"Directory to store snapshots for this watch"},"filter":{"type":"object","description":"Optional LLM filter: model, prompt_template, max_tokens"}},"required":["url"]}"#,
    },
    // ── 20. adaptive_parser ──────────────────────────────────────────────────
    ToolSpec {
        name: "adaptive_parser",
        description: "Fetch a URL and extract structured data using CSS selectors. Caches per-origin selector success/failure rates to improve extraction accuracy over time. Returns extracted fields and any selectors that failed.",
        input_schema: r#"{"type":"object","properties":{"url":{"type":"string","description":"The URL to parse"},"selectors":{"type":"object","description":"Optional CSS selector overrides as a map of field names to CSS selector strings"},"fields":{"type":"array","items":{"type":"string"},"description":"List of field names to extract from the page"}},"required":["url"]}"#,
    },
    // ── 21. proxy_pool ───────────────────────────────────────────────────────
    ToolSpec {
        name: "proxy_pool",
        description: "Create or manage a proxy pool for rotating through proxies. Supports round_robin (even distribution) and sticky_session (session affinity) strategies.",
        input_schema: r#"{"type":"object","properties":{"proxies":{"type":"array","items":{"type":"string"},"description":"List of proxy URLs"},"strategy":{"type":"string","enum":["round_robin","sticky_session"],"description":"Rotation strategy"},"action":{"type":"string","enum":["create","get","list"],"description":"Action: create, get, or list"},"session_id":{"type":"string","description":"For sticky_session: the session ID"}},"required":["action"]}"#,
    },
    // ── 22. site_audit ────────────────────────────────────────────────────────
    ToolSpec {
        name: "site_audit",
        description: "Crawl a site (up to max_pages, default 50) and audit it as a whole: robots.txt (including AI crawler access), sitemap (including URLs no crawled page links to), llms.txt, per-page SEO checks (title, description, canonical, robots meta, Open Graph, Twitter Card, favicon, lang, hreflang), duplicate titles and descriptions, canonicals pointing at noindex pages, broken internal links and redirect chains. Returns a 0-100 site score, a score per page, every finding with its category, and, when WEBFOLD_BROWSER_CDP_URL is set, the rendered-vs-static comparison for the start page. Core Web Vitals are not measured.",
        input_schema: r#"{"type":"object","properties":{"url":{"type":"string","description":"The starting URL"},"max_pages":{"type":"number","description":"Maximum pages to crawl (default 50)"},"render":{"type":"boolean","description":"Run page scripts in webfold's engine and compute layout facts for the start page (default true)"},"api_probes":{"type":"boolean","description":"Probe read-only API exposure paths such as GraphQL introspection (default true)"}},"required":["url"]}"#,
    },
    // ── 23. product_watch ─────────────────────────────────────────────────────
    ToolSpec {
        name: "product_watch",
        description: "Extract structured product data from a URL: name, price, currency, availability, brand, SKU, description, and images from JSON-LD schema.org/Product, OpenGraph product:price meta tags, and HTML microdata.",
        input_schema: r#"{"type":"object","properties":{"url":{"type":"string","description":"The product page URL"},"watch":{"type":"boolean","description":"If true, register the URL with the change_watch system for ongoing monitoring"},"storage_dir":{"type":"string","description":"Directory to store watch snapshots (default /tmp/webfold-watches)"}},"required":["url"]}"#,
    },
];

/// Total number of registered tools.
pub const TOOL_COUNT: usize = TOOL_DEFINITIONS.len();

/// Format a JSON array string for the MCP tools/list response, sourcing
/// tool names and descriptions from TOOL_DEFINITIONS.
pub fn tools_list_response() -> String {
    let items: Vec<String> = TOOL_DEFINITIONS
        .iter()
        .map(|t| {
            format!(
                r#"{{"name":"{}","description":"{}","inputSchema":{}}}"#,
                t.name, t.description, t.input_schema
            )
        })
        .collect();
    format!(r#"{{"tools":[{}]}}"#, items.join(","))
}

/// Print all tools in a human-readable table (used by `webfold tools --list`).
pub fn print_tools_list() {
    println!("webfold {} registered tools:\n", TOOL_COUNT);
    println!(" {:<24}  {}", "NAME", "DESCRIPTION");
    println!(" {}", "-".repeat(80));
    for t in TOOL_DEFINITIONS {
        // Truncate description at 72 chars for the table
        let desc = if t.description.len() > 72 {
            format!("{}…", &t.description[..69])
        } else {
            t.description.to_string()
        };
        println!(" {:<24}  {}", t.name, desc);
    }
    println!();
    println!("Usage: webfold tools --schema <name>  # print JSON schema for one tool");
}
