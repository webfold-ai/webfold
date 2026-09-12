# webfold Extraction Pipeline — Architecture Spec
**Author:** clay / hermes  
**Date:** 2026-08-20  
**Status:** Draft — review before implementation

---

## 1. Context

webfold is a platform-agnostic web extraction engine (Rust, `no_std`-friendly core, `native` feature flag for tokio + headless). It already has most of the structural primitives needed for a world-class scraping/retrieval pipeline. This spec identifies the remaining gaps versus the competitive set (webclaw, Scrapling, OpenSEO, changedetection.io) and lays out the concrete module plan to close them.

**Goal:** Solidify webfold as the extraction backbone for TWN's marketing + GTM + retrieval pipeline — usable in GTM workflows, AI agent toolchains, and SangDB-backed knowledge systems.

---

## 2. What's Already Implemented

| Module | What it does |
|---|---|
| `to_blocks` / `render` | Content/chrome split — pure string, no deps, any platform |
| `stealth` | TLS fingerprint + header normalization |
| `headless` | Real Chromium via CDP (Obscura/Lightpanda merged) |
| `fetch` | `FetchBackend` trait — any HTTP stack |
| `extract` | LLM → structured JSON via OpenAI-compatible API |
| `seo` | Full SEO signal extraction: OG, Twitter, JSON-LD, headings, links |
| `product_watch` | JSON-LD + OpenGraph + microdata product parsing |
| `change_watch` | Block-diff + optional LLM filter (`WatchLlmeFilter`) |
| `sitemap` | sitemap.xml discovery + URL enumeration |
| `brand` | Brand asset extraction (colors, fonts, logos) |
| `diff` | `RecordDiff` for snapshot comparison |
| `streaming_crawl` | Streaming crawl with rate limiting |
| `mcp` | MCP server + tools registry (`tools.rs`) |
| `tools.rs` | Single source of truth: all tool names/descriptions/schemas |
| `social` | Multi-platform reel extraction (Reddit, Twitter, TikTok, etc.) |
| `batch` | Parallel multi-URL scrape |

---

## 3. Feature Gaps vs. Competitive Set

### 3.1 High Priority (GTM pipeline — needed now)

#### F1: Visual Selector — `selector_watch`
> **Reference:** changedetection.io Visual Selector; Scrapling `auto_save`

Change detection targets specific DOM elements, not whole pages. The visual selector allows clicking an element on a rendered page to capture its selector (CSS, XPath) for monitoring.

```
design:
  - New module: src/selector_watch.rs
  - Headless screenshot → element picker via CDP Accessibility or bounding-box heuristics
  - Store: { watch_id, selector, selector_type: CSS|XPath }
  - Use selector in change_watch: extract only matched element's text, not whole page
  - Wire into change_watch WatchState as optional per-watch selector
```

#### F2: AI Change Summaries — extend `change_watch`
> **Reference:** changedetection.io LLM change summaries; `WatchLlmeFilter`

`WatchLlmeFilter` exists but is minimal. Extend it to produce plain-language diff summaries:
- "Price dropped from $89.99 to $67.00"
- "3 new products added to the listing"
- Per-watch configurable prompt template (not just keep/discard binary)

```
design:
  - Add WatchConfig { ..., llm_summary: bool, summary_prompt: String }
  - New fn: summarize_diff(before, after, prompt) -> String
  - Prompt template variables: {url}, {before_snippet}, {after_snippet}, {diff}
  - Notification carries summary, not raw diff
```

#### F3: JSON API Monitoring — `api_watch`
> **Reference:** changedetection.io JSONPath / jq filtering

Many modern sites expose JSON APIs instead of HTML. Monitor those directly.

```
design:
  - New module: src/api_watch.rs
  - Config: { url, method: GET|POST, headers, body, jsonpath_filter: Option<String> }
  - Compare successive JSON responses (structured diff, not HTML diff)
  - Wire same WatchState / WatchLlmeFilter / WatchNotification as change_watch
```

#### F4: Adaptive Element Relocation — extend `dom`
> **Reference:** Scrapling `adaptive=True` / `auto_save`

When site structure changes, selectors break. Scrapling solves this by recording element text/features and relocating on subsequent fetches.

```
design:
  - New fn: dom::relocate_element(html, old_selector, anchor_text) -> Option<String>
  - Strategy: find element by surrounding anchor text, fuzzy match by class/id evolution
  - Store element fingerprint: { tag, class_pattern, id_pattern, surrounding_text }
  - Fallback chain: exact selector → relaxed selector → anchor-based relocation
  - Export: adaptively_find(html, fingerprint) -> Option<Element>
```

#### F5: PDF Change Detection — extend `change_watch`
> **Reference:** changedetection.io PDF monitoring

```
design:
  - In change_watch: detect PDF content-type → route to pdf_diff()
  - pdf_diff(prev_bytes, next_bytes) -> diff_summary (text diff, not byte diff)
  - Use pdf extraction (已有 pdftoppm; check if any existing Rust crate in deps)
  - Track: text changes, size changes, checksum changes
```

### 3.2 Medium Priority (marketing + GTM)

#### F6: Per-Site Fetcher Configuration
> **Reference:** changedetection.io per-watch fetcher selection

```
design:
  - Add FetcherMode enum: Http, Playwright, WebDriver
  - WatchConfig { ..., fetcher: FetcherMode }
  - streaming_crawl + change_watch both respect per-watch fetcher
```

#### F7: Browser Steps — extend `headless`
> **Reference:** changedetection.io Browser Steps

Pre-fetch interactions: login forms, search queries, cookie acceptance.

```
design:
  - BrowserStep enum: Click(selector), Type(selector, text), Wait(ms), Scroll, AcceptDialog
  - Browser::run_steps(steps: Vec<BrowserStep>) -> ()
  - Store steps in WatchConfig, replay on each fetch cycle
  - Use CDP (already in headless.rs) for all interactions
```

#### F8: Conditional Triggers — extend `change_watch`
> **Reference:** changedetection.io conditional triggers

```
design:
  - Trigger enum: TextAppears(regex), TextDisappears(regex), PriceAbove(f64), PriceBelow(f64), SelectorAppears(css), SelectorDisappears(css)
  - New fn: evaluate_triggers(diff: RecordDiff, config: &WatchConfig) -> Vec<TriggerEvent>
  - Only fire notification when trigger condition met (in addition to LLM filter)
```

#### F9: RSS / Webhook from Changes
> **Reference:** changedetection.io RSS feeds

```
design:
  - change_watch emits WatchNotification (already exists)
  - Add NotificationChannel: Discord, Email, Slack, Telegram, Webhook, RSS
  - RSS feed: GET /watches/{id}/feed.xml — last N notifications as RSS items
  - Webhook: POST configured URL with JSON body on notification
```

### 3.3 Lower Priority (nice to have)

#### F10: Chrome Extension — separate crate
> **Reference:** changedetection.io browser extension

A browser extension that adds the current page to webfold's watch list in one click.

```
design:
  - New crate: webfold-extension/ (separate from this repo or as sub-crate)
  - Manifest V3 extension: popup with watch config (selector, interval, triggers)
  - Communicates with webfoldd daemon via local HTTP API
  - Low priority — do after core engine is solid
```

---

## 4. SangDB Integration — Structured Data Downcall

The extracted structured data flows into SangDB as the **knowledge plane**.

### 4.1 The Extraction → SangDB Path

```
webfold scrape/extract → structured Record →
  sangdb::Table<K, A> (hashtrinity backing) →
    SangORM ORM layer →
      Query / Search / Vector similarity
```

### 4.2 Ontology for Web-extracted Content

Every extracted page becomes a `Record` with typed provenance. The SangDB schema:

```
// The canonical web-extracted fact record
Record {
  coord: ContentCoord,        // hashtrinity coord: URL hash + timestamp
  source: WebSource,           // { url, resolved_url, fetch_ts, fetcher: Http|Browser }
  content: Term,              // the universal Term from to_blocks
  meta: PageMeta,             // seo + product + social synthesis
  signals: Vec<SeoSignal>,     // quality signals from seo.rs
  version: u64,               // monotonic version for sangdb fold
}

// PageMeta = sum type of all structured extraction variants
enum PageMeta {
  Article(ArticleMeta),
  Product(ProductMeta),
  Reel(ReelMeta),
  SearchResults(SearchMeta),
  Unknown,
}

// SearchMeta (new, for scraped SERPs)
SearchMeta {
  query: String,
  ads: Vec<AdUnit>,
  organic_results: Vec<SerpEntry>,
  knowledge_panel: Option<KpanelEntry>,
  related_searches: Vec<String>,
}
```

### 4.3 SangDB as the Change-event Store

`change_watch` feeds into SangDB's **row face** (key = watch_id + ts, value = notification). The `Log<T>` in sangdb (consumer-group stream) handles the notification pipeline:

```
change_watch tick → WatchNotification →
  sangdb::Log<WatchNotification> →
    consumer groups: [discord-handler, email-handler, webhook-handler, rss]
```

This replaces the custom notification dispatch in `change_watch` with SangDB's stream wiring.

---

## 5. Module Map (post-spec)

```
webfold/src/
  [existing, no change]
  to_blocks.rs     ← content/chrome split (pure, stable)
  render.rs        ← markdown/JSON/HTML output (pure, stable)
  fetch.rs         ← FetchBackend trait
  stealth.rs       ← TLS/header normalization
  headless.rs      ← Chromium CDP client
  fold.rs / layout.rs / dom.rs / css.rs / ...
  
  [extend existing]
  extract.rs       → add streaming support, tool-use format
  change_watch.rs  → F2 AI summaries, F5 PDF diff, F6 per-site fetcher, F8 triggers
  seo.rs           → F3 JSON API monitoring (new api_watch.rs wires here)
  dom.rs           → F4 adaptive element relocation
  
  [new modules]
  selector_watch.rs  F1  — visual selector + targeted element monitoring
  api_watch.rs       F3  — JSON API monitoring + structured diff
  serp_extract.rs    F3  — SERP structured extraction (Google, Bing, DuckDuckGo)
  
  [new crates]
  webfold-extension/  F10 — Chrome extension (separate repo or sub-crate)
```

---

## 6. API Design Principles

1. **Zero new external dependencies** — use only crates already in `Cargo.lock`
2. **Feature-gated native-only features** — `#[cfg(feature = "native")]` for browser-dependent code
3. **Error surfaced at call site** — `Result<T, String>` not `Option<T>`, no silent defaults on failure
4. **Tool registry is the contract** — all public tools listed in `tools.rs`, schemas never duplicated
5. **LLM optional everywhere** — no hard dependency on OpenAI API key; graceful degradation with clear error messages

---

## 7. Implementation Order

```
Phase 1 (this session):
  [x] F4  — dom::relocate_element (dom.rs, ~80 lines)
  [x] F2  — AI change summaries (change_watch.rs extend, ~60 lines)
  [ ] F1  — selector_watch.rs (~200 lines)
  [ ] F3  — api_watch.rs (~150 lines)

Phase 2 (next sprint):
  [ ] F5  — PDF change detection (extend change_watch)
  [ ] F8  — Conditional triggers
  [ ] serp_extract.rs — SERP structured extraction
  [ ] SangDB schema wiring (Record + PageMeta synthesis)

Phase 3 (later):
  [ ] F6  — Per-site fetcher config
  [ ] F7  — Browser steps (headless extension)
  [ ] F9  — RSS / Webhook channels
  [ ] F10 — Chrome extension
```

---

## 8. Verification

```bash
# webfold binary compiles clean
cargo build --release -p webfold

# All tests pass
cargo test -p webfold

# New modules compile (no new deps introduced)
cargo check -p webfold --all-features
```
