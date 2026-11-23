# RustySEO incumbent catalogue

Paths are relative to `/tmp/claude-0/-home-user/0512be1d-602f-547c-8bf3-6b63d2d16cbb/scratchpad/incumbent-src/`. "Desktop" = `RustySEO/` (Tauri + Next.js). "Headless" = `RustySEO-Headless/` (ratatui terminal app). The companion TSV is `/tmp/claude-0/-home-user/0512be1d-602f-547c-8bf3-6b63d2d16cbb/scratchpad/incumbent-out/rustyseo-rules.tsv`.

## Implemented checks by family

Total: 111 TSV rows (matches `wc -l`). Family counts from `cut -f2 | sort | uniq -c`:

- content: 48
- crawl: 18
- links: 22
- perf: 18
- schema: 2
- security: 3
- geo: 0 (no E-E-A-T, AI-readiness or local-SEO check found in code)
- a11y: 0 (no accessibility check; alt-text checks are filed under links/images)

Origin of the 111 rows:

- Desktop deep-crawl issue list, 28 rows: `RustySEO/app/global/_components/Sidebar/Issues/IssuesContainer.tsx:176-208` plus the hooks in `RustySEO/app/global/_components/Sidebar/Issues/libs/` (each hook file is cited on its row).
- Desktop single-page checks, 33 rows: `RustySEO/app/components/ui/Sidebar/checks/checks.tsx:116-176`.
- Headless per-page and whole-crawl issues, 39 rows that are not also on desktop: `RustySEO-Headless/src/helpers/issues.rs:30-173` (36 per-page handlers) and `:182-301` plus `RustySEO-Headless/src/app/issues.rs:21-53` (whole-crawl checks, plus robots).
- Headless SEO score factors, 7 rows: `RustySEO-Headless/src/app/menu_actions.rs:26-142`.
- Headless detail-modal checklist, 4 display-only rows: `RustySEO-Headless/src/ui/modals/details/modal_tabs/checklist.rs:9-91`.
- Merged rows, where both codebases use the same kebab id: `missing-page-title`, `multiple-h1-tags`, `thin-content-300-words`, `missing-schema`. Each counts once in the 111 and lists both sources. For `thin-content-300-words` the two conditions differ and the row description gives both.
- ID rule used: kebab-case of the tool's issue name, with prefixes. Single-page checks (the checks.tsx list, the Headless SEO score factors and the Headless checklist) take `page-` (for example `Page Title` becomes `page-title`). Bulk-crawl issues take `crawl-` when a single-page check covers the same concept with a different condition (for example `crawl-page-title-60-chars`, `crawl-missing-description`, `crawl-images-missing-alt-text`). Other bulk issues use plain kebab-case. Duplicate names across the two codebases share one row (`missing-page-title`, `multiple-h1-tags`, `thin-content-300-words`, `missing-schema`). Headless issues whose names differ from desktop keep separate rows even when the condition is the same (for example `crawl-missing-page-description` and the desktop `missing-description`). Near-duplicates in concept are therefore possible.
- Severity is the desktop frontend's High/Medium/Low (IssuesContainer.tsx:177-203). Headless and single-page checks state no severity, so they are `-`. The Headless SEO score gives points, not severities; those are described in the description column.
- Surface disagreements that do NOT get their own row:
  - `RustySEO/app/components/ui/Improvements/SEOimprovements.tsx:166` tests description `< 160`, while checks.tsx:137-141 tests `<= 160 && > 0`.
  - `RustySEO/app/components/ui/Improvements/PerformanceImprovements.tsx:168,178,201,212` uses `< 1500`, `<= 2`, `=== 0` and `> 0.5` for DOM size, redirects, render-blocking and network requests. checks.tsx uses `<= 1500`, `<= 0`, `<= 0` and `<= 0.5`. The network-requests direction is inverted.
  - `SEOimprovements.tsx:154` tests title `<= 60` with no minimum length.
  - `SEOimprovements.tsx:249` tests every status code `=== 200`, which has no single-page counterpart.
  - Headless `RustySEO-Headless/src/app/menu_actions.rs:46-61` tests title 10-60, while the desktop single-page check tests 1-60.

## Data recorded per crawled page

Desktop deep crawl record: `DomainCrawlResults`, 45 pub fields (`RustySEO/src-tauri/src/domain_crawler/models.rs:45-91`), built in `RustySEO/src-tauri/src/domain_crawler/url_processor.rs:381-436`. Each deep-crawl record is stored as a JSON blob per URL in the `domain_crawl` table (`RustySEO/src-tauri/src/domain_crawler/database.rs:157-163`).

- Charset and security headers: the deep crawl has no charset field and no parsed security-header field. Only the raw `headers` list is stored (url_processor.rs:175-179), so HSTS, CSP and similar must be read from it.
- url / original_url: final URL after redirects, and the requested URL (url_processor.rs:382-383; url from `response.url()` at :148).
- status_code / status: final HTTP status (url_processor.rs:149, 394, 433).
- redirect_url / had_redirect / redirection_type / redirect_count / redirect_chain: each hop's URL and status is pushed; a `Location` loop check stops redirects; cap of 10 hops (`while redirect_count < 10`, url_processor.rs:59-143). `redirection_type` is `"<code> Redirect"` for the first hop only.
- response_time: sum of per-hop fetch durations in seconds (url_processor.rs:64-76, 146, 403). Fetch wrapper: `RustySEO/src-tauri/src/domain_crawler/helpers/fetch_with_exponential.rs:9-47`.
- url_depth: count of URL path segments (`helpers/url_depth.rs:3-4`).
- title: `Vec<TitleDetails{title, title_len}>`. Source order: `<title>`, then first `<h1>`, then first `<h2>`, then `<meta name=title|og:title>` (`helpers/title_selector.rs:25-78`). `title_len` is the Rust byte length (`title.len()`, title_selector.rs:29).
- description: `meta[name=description]` content, empty string if missing (`helpers/page_description.rs:6-12`; url_processor.rs:309).
- headings: map from tag name to the list of trimmed texts for h1-h6, in document order (`helpers/headings_selector.rs:7-30`).
- word_count: whitespace-split tokens with leading and trailing non-alphanumerics trimmed, counted over `p, h1-h6, li, blockquote` (`helpers/word_count.rs:6-22`).
- text_ratio: `[{html_length, text_length, text_ratio}]`, where text is the joined text of `<body>` and ratio is text bytes over the whole-document HTML bytes times 100 (`helpers/text_ratio.rs:14-43`).
- flesch: `Result<(score, class)>` from `<p>` text only. Formula: `206.835 - 1.015*(words/sentences) - 84.6*(syllables/words)`. Sentences split on `. ! ?`. Syllables are vowel groups, minus one for a trailing "e" when count > 1. Bands: >=90 Very Easy, >=80 Easy, >=70 Fairly Easy, >=60 Standard, >=50 Fairly Difficult, >=30 Difficult, else Very Difficult (`helpers/flesch_reader.rs:6-86`). The xlsx export shows the score and class in separate columns (`domain_crawler/excel/create_xlsx.rs:280-320`).
- keywords: top 10 `(word, count)`. Text is the visible text with script, style, noscript, code and pre excluded. Words are at least 3 bytes, contain an alphabetic character and are not all digits. Lowercased, with a stop-word list, and words with count above 1555 removed (`helpers/keyword_selector.rs:14-112`). No percentage is computed.
- language: `html[lang]`, falling back to `meta[http-equiv=Content-Language]` (`helpers/language_selector.rs:4-37`).
- mobile: presence of `meta[name="viewport"]` only; the content is not checked (`helpers/mobile_checker.rs:4-8`).
- canonicals: `Option<Vec<String>>` of all `link[rel='canonical']` href values (`helpers/canonical_selector.rs:8-29`).
- indexability: `{indexability: f32, indexability_reason}`. 1.0 for "index, follow"; 0.0 for any noindex value; 0.8 for "index, nofollow" or a canonical is present; 0.5 unknown. Checks `meta[name=robots]`, then `meta[name=googlebot]`, then the canonical (`helpers/indexability.rs:15-93`). The frontend's noindex and nofollow checks use `meta_robots`, not this field.
- meta_robots: list of `content` values from `meta[name='robots']` (`helpers/meta_robots_selector.rs:10-33`).
- opengraph: map from every `meta[property]` with a content value, not only og: keys (`helpers/opengraph.rs:4-20`).
- schema: the first JSON-LD `<script type="application/ld+json">` that parses, re-serialised. Only one block is kept (`helpers/schema_selector.rs:7-20`).
- images: `Result<Vec<(url, alt, size, content_type, status, size_unspecified)>>`. Sources are `img[src]` or `data-src`. `size_unspecified` is true when width or height is absent. Each image gets a HEAD request with a 5 s timeout. Size is `Content-Length / 1024` and only set for status 200 with an `image` content type, so the stored unit is KB (`helpers/images_selector.rs:18-156`).
- alt_tags: `with_alt_tags`, `without_alt_tags` and `alt_tags_total` for every `img` (`helpers/alt_tags.rs:14-38`).
- headers: every response header name and value (url_processor.rs:175-179).
- content_type: response Content-Type, or "Unknown" (url_processor.rs:408).
- content_length: body bytes after any JS re-fetch (url_processor.rs:268, 409).
- page_size: `[{length, kb}]` from the body bytes (`helpers/html_size_calculator.rs:9-20`).
- anchor_links: internal and external `a` lists with href, anchor text, rel, title and target. A link is internal when its host ends with the base domain string, so `evilexample.com` counts as internal to `example.com` (`helpers/anchor_links.rs:39-184`).
- inoutlinks_status_codes: per unique link, HEAD with GET fallback, then retries with exponential backoff and jitter, with per-domain delay on 429 (`helpers/links_status_code_checker.rs:23-497`). Internal classification uses the same suffix rule (`:489-497`).
- css: external `link[rel=stylesheet]` hrefs and non-empty inline `<style>` text (`helpers/css_selector.rs:15-38`).
- javascript: external script srcs and non-empty inline script text. Populated only when JS rendering is on (`helpers/javascript_selector.rs:14-37`; url_processor.rs:311-315).
- iframe: `iframe[src]` list, or None (`helpers/iframe_selector.rs:12-28`).
- hreflangs: `link[rel=alternate][hreflang]` pairs of code and href, or None (`helpers/hreflang_selector.rs:13-31`).
- pdf_files: the URL itself when the response is not HTML (url_processor.rs:249-271). `helpers/pdf_selector.rs` (PDF link extraction) is never called.
- https: final URL scheme is https (`helpers/https_checker.rs:4-8`).
- cross_origin (SecuritySummary counts): anchors with `target=_blank` and no `noopener`; iframes with no `sandbox`; http:// resource URLs on an https page for img, script, link, audio and video; resources with no `crossorigin` attribute, excluding data:; inline scripts containing fetch(, XMLHttpRequest, window.open, document.cookie, eval(, setTimeout( or setInterval( (`helpers/cross_origin.rs:59-164`).
- cookies: `name=value` strings from Set-Cookie, plus `document.cookie` from the Chrome render when JS is on (`helpers/cookies.rs:1-12`; `helpers/headless_fetch.rs:32-45`). Merged, sorted and de-duplicated (url_processor.rs:234-238).
- psi_results: raw PageSpeed Insights JSON values for the mobile and desktop strategies, only when bulk PSI is enabled (`page_speed/bulk.rs:489-560`).
- extractor.html: a boolean. True when the first custom extractor's CSS selector matches an element whose text contains the configured string (`extractors/html.rs:43-87`).
- ngrams: computed when the extract_ngrams setting is on, then discarded (`_ngrams_data` at url_processor.rs:303 and 337-341). Not stored.
- Not stored on desktop: favicon. It is fetched by `helpers/favicon.rs:4-72` and emitted as a progress event (`domain_crawler.rs:97-100`).

Headless per-page record: `PageData`, 33 pub fields (`RustySEO-Headless/src/crawler/helpers/html_parser.rs:100-130`, built near :258-405). It is converted into `PageSummary`, 36 fields (`RustySEO-Headless/src/models.rs:292`; built in `RustySEO-Headless/src/app/actions.rs:96-160`). Headless-specific computed fields:

- title_len and description_len: byte lengths (`html_parser.rs:380`).
- h1_len, h1_count, h2_count through h6_count from the headings list (`actions.rs:105-111`).
- has_schema: schema list non-empty (`actions.rs:112`).
- size: byte length of the `<body>` TEXT, not the HTML (`html_parser.rs:269-276`).
- word_count: `get_words` splits the whole document text on whitespace (`crawler/helpers/word_count.rs:3-12`), so script and style text is included (`html_parser.rs:277`).
- internal_link_count: anchors that are relative or whose href contains the base domain string (`actions.rs:116-123`).
- external_link_count (`actions.rs:124-131`).
- images_count and images_missing_alt (alt trimmed empty) (`actions.rs:132-137`).
- is_canonical: any canonical tag present (`actions.rs:138`).
- has_png_jpg: any image src ending in .png, .jpg or .jpeg (`actions.rs:139-143`).
- cwv_performance_desktop and cwv_performance_mobile: parsed PSI performance scores (`actions.rs:147-154`).
- has_generic_anchors: any anchor with empty text or containing "here" (`actions.rs:155-157`).
- has_noindex_header: X-Robots-Tag header containing noindex (`actions.rs:56-61`).
- canonical_count and canonical_target: target is the normalised first canonical, None when it equals the page URL (`actions.rs:63-77`).
- has_mixed_content: https page with an http:// image, CSS or JS URL. Iframes, audio and video are not checked (`actions.rs:82-93`).
- mobile: viewport meta presence (`html_parser.rs:177-178`).
- keywords: top 10 words of length above 2, lowercased, with a stop-word list, formatted as "(count) word" strings. Script, style, noscript, svg and canvas text is excluded (`crawler/helpers/keywords.rs:7-80`).
- CwvData per device: fcp, lcp, cls, tbt, speed_index and performance_score strings (`html_parser.rs:64-70`), filled by PSI in `RustySEO-Headless/src/crawler/fetching.rs:39-44` (assignments) with the PSI request at `fetching.rs:386`.
- Headless has no readability score, text ratio or Flesch calculation. `flesch` and `readab` appear only in the desktop code.

Desktop single-page record (shallow crawl): `CrawlResult` (`RustySEO/src-tauri/src/crawler.rs:74-104`), built in `crawl()` (`crawler.rs:193-648`):

- Same title, description, canonical, hreflang, schema and og fields. Charset is extracted here as `meta[charset]` values (`crawler.rs:374-379`), but the deep crawl has no charset field. OpenGraph is restricted to `meta[property^='og:']`, keys stripped of the prefix (`crawler.rs:511-533`).
- Link list of `(href, text)` pairs, text falling back to img alt, cleaned to 100 characters (`crawler.rs:288-307`).
- Google Tag Manager IDs from script text matching `GTM-[A-Z0-9]+` (`crawler.rs:323-357`).
- Keywords: top 10 from `crawler/content.rs:124-171`. Stop-word list of about 200 words in several languages. Words of length above 1 matching `\b[a-zA-Z'-]+\b`.
- Reading level: html2text, then Flesch, classes Very Easy to Very Confusing (`crawler/content.rs:179-237`).
- Word count: `\p{L}+` words inside h1-h6, p and span, skipping script, style, nav, footer, header, a, button and aria-hidden elements (`crawler/content.rs:24-60`).
- Reading time: word count over 250 words per minute, rounded up (`content.rs:173-175`).
- HTML-to-text ratio: `crawler/content.rs:115-121`.
- Charset, video and iframe or embed presence, favicon list, indexation status (`crawler/libs.rs:215-240`).
- Image info: HEAD for `fetch_image_info` with a 3 s timeout (`crawler.rs:563-571`).
- PageRank: Open PageRank score, 2 s timeout, defaulting to 0 (`crawler/page_rank.rs:24-57`; `crawler.rs:595-607`).
- Robots text and sitemap probe (`crawler.rs:548-560`). The sitemap result is only logged.

Headless and desktop differ on: title length units (bytes vs JS characters), reading level (desktop only), and link classification (desktop uses a suffix match, Headless a substring match).

## Capabilities beyond checks

Crawl modes and settings

- Shallow crawl, single URL (desktop): one GET with a fixed Chrome 94 user agent, no JS rendering (`RustySEO/src-tauri/src/crawler.rs:211-233`). Writes links and technical data to SQLite (`crawler.rs:610-612`).
- Deep crawl (desktop): `domain_crawl_command` with a semaphore sized by `settings.concurrent_requests` (default 50, `RustySEO/src-tauri/src/settings/settings.rs:71`). Per-task jitter of 10-49 ms (`RustySEO/src-tauri/src/domain_crawler/domain_crawler.rs:225-226`). Client timeout 60 s and connect 15 s (`settings.rs:65-66`). Per request 30 s (`url_processor.rs:69`).
- Retries (desktop): 5 retries with exponential backoff, base 500 ms, max 8000 ms, on 429 and transport errors (`settings.rs:68-70`; `fetch_with_exponential.rs:9-47`).
- Crawl limits (desktop): `max_depth` default 50 (`settings.rs:99`); `max_urls_per_domain` default 10,000,000 (`settings.rs:100`). The crawl loop actually stops at the constant `MAX_URLS_PER_DOMAIN = 50000` (`domain_crawler/state.rs:78-80` used at `domain_crawler.rs:161`; constants at `domain_crawler/constants.rs:16`). Crawl timeout default 28800 s (`settings.rs:64`).
- Crawler constants not used: `CONCURRENT_REQUESTS` (150), `JS_CONCURRENCY` (2), `MAX_RETRIES`, `BASE_DELAY` (`constants.rs:7-10, 20`). Settings values are used instead.
- Pattern dedupe (desktop): URLs are reduced to a pattern in which runs of 4+ digits, except years 1900-2099, become `N` (`helpers/extract_url_pattern.rs:2-53`). A pattern is skipped after 20 hits, or after 5 or 10 once the pattern table exceeds 1000 or 5000 entries (`url_processor.rs:483-509`).
- Link discovery (desktop): same host or subdomain, http(s) only, fragments removed, trailing slash trimmed (`helpers/links_selector.rs:25-121`). Skip list covers login, admin, cart, checkout, file extensions (.jpg, .png, .css, .js, .xml, .txt, .pdf and so on), any URL with more than 8 `&` or over 500 characters (`helpers/skip_url.rs:1-54`).
- Robots.txt (desktop): fetched and Disallow paths are listed as blocked URLs, but deep crawl does not skip them (`domain_crawler.rs:63-70`; `helpers/robots.rs:9-42`). The list is emitted as an event.
- Stall handling (desktop): pending entries older than 900 s (`MAX_PENDING_TIME`, `constants.rs:18`, applied in `state.rs:74`) are dropped. The `STALL_CHECK_INTERVAL` constant (`constants.rs:19`) is not referenced.
- JavaScript rendering (desktop): setting `javascript_rendering`, default off (`settings.rs:95`). Re-fetches HTML via `headless_chrome`, waits 3 s after navigation, reads `document.cookie` (`helpers/headless_fetch.rs:1-46`). Concurrency from `javascript_concurrency`, default 8 (`settings.rs:96`), with the semaphore at `domain_crawler.rs:148`.
- Cloudflare or CDN headers (`cf-ray`, `x-cdn`, `x-cache`) trigger a 2 s sleep (url_processor.rs:183-188).
- User agents (desktop): 27 UA strings (`RustySEO/src-tauri/src/domain_crawler/user_agents.rs`), one chosen at random per client (`domain_crawler.rs:48`).
- Events: `progress_update`, `crawl_result`, `crawl_complete`, `crawl_interrupted`, `robots`, `robots_blocked`, `favicon` (`domain_crawler.rs:70-100, 276-343`; url_processor.rs:589-604).
- Headless crawl defaults (`RustySEO-Headless/src/models.rs:105-128`): max_pages 300, concurrency 10, user agent "RustySEO/0.1.0", stay_on_domain true, timeout 15 s, enable_javascript false, check_external_links false, batch size 50, export_format csv, max_memory_pages 1000. Engine defaults are max 500 pages and concurrency 10 (`crawler/engine.rs:57-81`). `follow_redirects` is set in the default but not read by the crawler.
- Shallow image sizes (desktop) come from a HEAD per `<img>` found in the GET body, with a 3 s overall timeout (`crawler.rs:563-571, 748-825`).
- Headless: per-fetch jitter 100-500 ms (`crawler/fetching.rs:441-444`). User agent picked at random per fetch (`fetching.rs:72, 446-451`). Sitemap and robots discovery seeds the queue (`crawler/engine.rs:248-254`; `crawler/sitemap.rs:7-`). JS rendering through `headless_chrome` when enabled (`crawler/fetching.rs:22-27`). Headless has a `RateLimiter` (`crawler/helpers/rate_limiter.rs:19-64`) with `default_polite()` (200 ms start, 50 ms min, 30 s max), which is never constructed.
- Headless has no depth limit found in the engine.
- Link status checker (desktop settings): `links_max_concurrent_requests` 250, `links_max_retries` 3, `links_request_timeout` 15 s, `links_retry_delay` 500 ms (`settings.rs:76-80`); per-domain throttle with adaptive delay (`links_status_code_checker.rs:84-135`).

PageSpeed Insights and Core Web Vitals

- Desktop shallow: `get_page_speed_insights(url, strategy)` against `https://www.googleapis.com/pagespeedonline/v5/runPagespeed`, with the key from `api_keys.toml` or a fallback literal (`RustySEO/src-tauri/src/crawler.rs:651-747`; command `fetch_page_speed`, `main.rs:89-111`).
- Desktop bulk: both mobile and desktop strategies, two seconds apart (`page_speed/bulk.rs:19`, `:524-532`). Categories: performance, accessibility, best-practices, seo, pwa (`bulk.rs:315`). Timeout 30 s. Minimum 500 ms between requests. Up to 3 retries, with 3-10 s waits (`bulk.rs:98-109, 322-441`). Enabled via `toggle_page_speed_bulk` (`page_speed/store_key.rs:62-85`).
- Desktop metrics come from Lighthouse audit scores in the frontend store: performance category score, first-contentful-paint, largest-contentful-paint, interactive, total-blocking-time, cumulative-layout-shift, speed-index, server-response-time, total-byte-weight, dom-size, redirects, long-tasks, render-blocking-insight, network-requests (`RustySEO/store/StorePerformance.ts:20-62`). The CoreWebVitalsTable and exportPSIDataCsv.ts show them.
- Headless: CWV per device from PSI, with fcp, lcp, cls, tbt, speed_index and performance_score (`RustySEO-Headless/src/crawler/fetching.rs:39-44`, `html_parser.rs:64-70`). A CWV tab exists (`RustySEO-Headless/src/ui/tabs/cwv.rs`).

Google Search Console and Google Analytics

- Desktop OAuth: `start_gsc_auth_server` and `exchange_gsc_code` run a local server to catch the code, then exchange it at `oauth2.googleapis.com/token` (`RustySEO/src-tauri/src/gsc_auth.rs:1-61`).
- Desktop GSC data: Search Analytics `searchAnalytics/query` with dimensions `query` and `page`, `searchType: web`, `aggregationType: auto`, paginated by `startRow` with rowLimit `gsc_row_limit` (default 25000, `settings.rs:94`) (`RustySEO/src-tauri/src/crawler/libs.rs:554-865`, `:176` for dimensions). Date ranges: 1, 3, 6, 12 or 16 months, default 365 days, or a custom range with end dates capped at today (`crawler/libs.rs:554-700` range match).
- GSC rows are saved to SQLite and joined to log paths by normalised path with alternatives (`RustySEO/src-tauri/src/loganalyser/helpers/gsc_log.rs:99-226`), with impressions, clicks, CTR and position per path (`gsc_log.rs:245-262`). URL matching uses a similarity score (`loganalyser/helpers/gsc_query_match.rs:111-167`).
- Keyword tracking: tracked keywords are stored in `keyword_tracking.db` and matched to GSC data into a matched table (`RustySEO/src-tauri/src/crawler/db.rs:563-760`; commands at `commands.rs:227-320`).
- Desktop GA4: account summaries via `analyticsadmin.googleapis.com/v1beta/accountSummaries` and property reports via `analyticsdata.googleapis.com/v1beta/properties/{id}:runReport`. The request body is supplied by the caller. A 401 triggers a token refresh (`crawler/libs.rs:894-1210`; `:1114-1135`).
- Microsoft Clarity: endpoint and token saved to `clarity.toml`, data fetched from the configured host (`crawler/libs.rs:1211-1290`).
- Headless: Search Console project and token fields exist in settings and the Connectors tab (`RustySEO-Headless/src/ui/sidebar/settings.rs:285-306`). No API call was found.

Server log analyser (desktop)

- Input: Apache or Nginx combined log format (`loganalyser/helpers/parse_logs.rs:526-545`). Query strings are stripped from paths.
- Bot detection by user-agent substring, about 50 entries covering Google (search, image, video, news, Ads, Inspection tool, Extended, Other), Bing, GPTBot, ChatGPT-User, OpenAI SearchBot, Semrush, Ahrefs, Moz, Hubspot, Uptime and generic scrapers (`parse_logs.rs:447-525`). Browsers are detected from a short list (`parse_logs.rs:430-446`).
- Bot verification by IP range: Google from `developers.google.com/static/search/apis/ipranges/googlebot.json`, Bing from `bing.com/toolbox/bingbot.json`, and OpenAI from `openai.com/searchbot.json`, `chatgpt-user.json` and `gptbot.json` (`parse_logs.rs:109-352`; `loganalyser/helpers/google_ip_fetcher.rs:15-32`). The verified flag is set per entry in `parse_logs.rs:570`. Reverse DNS (`loganalyser/helpers/check_hostname.rs`) exists but is not used in verification.
- Claude bot: the `claude` bucket (`analyser.rs:142-168`, branch at `analyser.rs:486-488`) has no Claude pattern in the built-in `detect_bot` list (`parse_logs.rs:447-525`), so it is not filled from user agents. The settings `log_bots` list (`settings/utils/user_bots.rs`) is not referenced by the log analyser.
- Segmentation by taxonomy: default taxonomies `downloads`, `events`, `blog` (`loganalyser/log_state.rs:1-5`), classified by path segment (`parse_logs.rs:41-100`). Each segment records count, unique IPs, status codes, URLs and bot breakdown (`analyser.rs:17-58`).
- Reports: totals per bot family (Google, Bing, Semrush, Hrefs, Moz, Uptime, OpenAI, Claude) (`analyser.rs:124-160`), overall status code counts, success rate, unique IPs, unique user agents, per-bot top pages with frequency and per-page status codes (`analyser.rs:172-200`), and a `log_start_time` and `log_finish_time` pair (`analyser.rs:91-106`). Analysis runs in `analyse_log` (`analyser.rs:272`).
- Crawl budget views: per-bot page frequencies and status codes per page (`analyser.rs:124-200`). No explicit crawl-budget score was found.
- Commands: `check_logs_command`, `save_gsc_data`, `match_gsc_query_command`, `read_logs_from_db`, `get_logs_by_project_name_command` and project CRUD (`loganalyser/log_commands.rs:12-177`; `loganalyser/database.rs`). Chunk sizes from settings: 500000 lines per chunk, log batch 2 (`settings.rs:85-89`).

Other desktop features

- Topic generator and AI insights: `generate_ai_topics` via `genai::generate_topics`, using Gemini (`gemini.rs`) or Ollama (`genai.rs:83-140`). The AI-driven heading and JSON-LD helpers follow the same pattern (`genai.rs:141-250`).
- Keyword generator and heading scrape: `scrape_google_headings_command` scrapes Google result pages (`crawler/content.rs:256-470`), and `fetch_google_suggestions` scrapes Google search HTML at `content.rs:550-`. There is no official API.
- Headings outline: `get_headings_command` and `HeadingsTable.tsx`, backed by LLM generation.
- Schema generator: `get_jsonld_command` sends JSON-LD to the LLM for generation or improvement (`RustySEO/app/components/ui/PageSchemaTable.tsx:53`; `genai.rs:199-`). The "Schema Validator" menu item calls `openBrowserWindow(testURL)` and validates nothing in-app (`PageSchemaTable.tsx:165-170`).
- AI chat: `ask_rusty_command` (`RustySEO/src-tauri/src/server.rs:77-198`) calls Gemini `generativelanguage` v1beta with model default `gemini-1.5-flash-latest` (`server.rs:128-134`) or Ollama at `localhost:11434/api/generate` (`server.rs:175`). An OpenAI key is stored (`main.rs:333-380`) but no desktop OpenAI call was found.
- Image converter: `handle_image_conversion` (`RustySEO/src-tauri/src/image_converter/converter.rs:11-58`). Decodes base64, then writes JPEG, PNG and WebP at three sizes (given width and height, half, quarter) with Lanczos3. The `format` and `quality` arguments are unused.
- URL list checker: `check_url` (`RustySEO/src-tauri/src/url_checker/http_check.rs:17-83`). Sequential GET per URL with an optional interval. Returns status, response time in ms and headers. Errors are reported per URL.
- URL diff: `get_url_diff_command` (`domain_crawler/domain_commands.rs:143`) compares `current_crawl` and `previous_crawl` URL tables and returns added and removed URLs (`domain_crawler/database.rs:387-430`). `clone_crawl_data_command` snapshots the crawl (defined in `domain_commands.rs:147`, but not in the `generate_handler!` list).
- Crawl history: deep-crawl results are kept in `domain_crawl` (`domain_crawler/database.rs:157-163`), with history commands in `domain_crawler/db_deep/db.rs`.
- Sitemaps: `helpers/sitemap.rs:5-37` probes `sitemap.xml`, `sitemap_index.xml` and `custom_sitemap.xml`, but the deep crawl does not call it. `RustySEO/src-tauri/src/sitemaps.rs:10-56` (`crawl_sitemaps`) scrapes `<a href>` links from a page and is not registered. No sitemap generator was found.
- Robots tools: parsing of Disallow lines only (`helpers/robots.rs`). No robots editor or tester.
- Redirect checker: `RustySEO/src-tauri/src/redirects.rs` is a three-line placeholder (`fn hello()`). Redirect chains are only recorded during deep crawl.
- Exports: CSV via `generate_csv_command` and `generate_seo_csv` (`RustySEO/src-tauri/src/downloads/csv.rs`). Excel via `rust_xlsxwriter` (`domain_commands.rs:68-141`; `domain_crawler/excel/create_xlsx.rs`), with a main table of page columns, plus alt-text, CSS, keyword (10 keyword and frequency pairs), link and two-column sheets (`create_xlsx.rs:13, 69-93, 487-800`).
- Google Sheets: `RustySEO/src-tauri/src/downloads/google_sheets.rs` is empty. The frontend calls `sheets_command` (`RustySEO/app/components/ui/CrawlHistory/PerformanceSection.tsx:202`), which is not defined in the backend.
- PDF: the frontend uses jsPDF for topic-modeling results (`RustySEO/app/components/ui/TopicModeling/components/ResultsDisplay.tsx:3`). No backend PDF.
- Storage: deep-crawl SQLite via r2d2 pool with WAL and `synchronous=NORMAL` (`domain_crawler/database.rs:177-196`). `ProjectDirs("rustyseo")` data directory. Separate `deep_crawl_batches.db`, `diff.db` and `keyword_tracking.db`.
- Checklist board: `RustySEO/app/components/Checklist/todo-board.tsx` renders placeholder sections and people from `Sections.ts:17-98`. Its task state is local (`task-section.tsx:31`) and not persisted.
- Task Manager: `RustySEO/app/components/ui/TaskManager/` persists tasks in browser `localStorage` under the key `tasks` (`TaskManagerContainerItem.tsx:47-78`). No backend call and no check reads it.
- Machine learning: `RustySEO/src-tauri/src/machine_learning/keyword_frequency.rs:3-10`, a plain frequency counter. Not registered as a command.
- Version check: GitHub releases API for the latest version (`RustySEO/src-tauri/src/version.rs:11-20`).
- Custom extractor: one CSS selector and one search string, returning a boolean (`extractors/html.rs:43-87`).
- Frontend feature directories (desktop `RustySEO/app/`), one line each, with the backend link found:
  - `components/ui/AiContainer/`: AI assistant panel, calls `ask_rusty_command` (`AIcontainer.tsx`).
  - `components/Chat/`, `api/chat/`: chat bar. `api/chat/route.ts` is a Next.js route that streams from Ollama via `ollama-ai-provider` and fetches the model name from `http://127.0.0.1:8080/hello`, which the Rust server serves (`RustySEO/src-tauri/src/server.rs:53-56`, bind at `:56`).
  - `components/ui/CrawlHistory/`: crawl history table with CSV, Excel and GSC match calls (`generate_csv_command`, `generate_seo_csv`, `export_to_excel_command`, `call_gsc_match_url`, `clear_table_command`, `read_seo_data_from_db`). Also calls `sheets_command`, which is undefined.
  - `components/ui/DiffChecker/`: URL diff UI, calls `get_url_diff_command`.
  - `components/ui/Extractors/`: custom extractor UI, calls `store_custom_search`.
  - `components/ui/Analytics/`: GA4 view, calls `get_google_analytics_command`.
  - `components/ui/URLchecker/`: URL list checker UI. No invoke was found in the directory, but `check_url` is registered (`main.rs:321`).
  - `components/ui/Improvements/`: calls `generated_page_title` and `generated_page_description`, which are undefined in the backend.
  - `components/ui/SemrushContainer/`: no Semrush API call found. The app only links out to semrush.com (`components/ui/Sidebar/Topics/TopicsMenu.tsx:129`, `components/ui/Footer/SeoToolkit/seo-resources.tsx:48`).
  - `components/ui/TaskManager/`: task list stored in `localStorage` (see Checklist and Task Manager bullets above).
  - `components/ui/TopicModeling/` (8 files): the tab is commented out (`app/page.tsx:674-678`), so it is not mounted. No invoke or fetch in the directory; jsPDF is used for results (`components/ResultsDisplay.tsx:3`).
  - `components/ui/ContentPlanner/`, `components/ui/ContentSheet/`, `components/ui/TextGenerator/`, `components/ui/Stamp/`: no invoke or fetch found; purpose not traced further.
  - `components/ui/GeminiSelector/`, `components/ui/OllamaSelector/`: model selection, calling `set_gemini_api_key`, `get_gemini_config_command`, `ai_model_selected` and `write_model_to_disk`.
  - `components/ui/ShadCharts/`: recharts-based chart components (`package.json`).
  - `global/_components/URLTree/`: hierarchical URL tree using Mantine `Tree` with a context menu (`URLTreeContainer.tsx`, `TreeNodeContextMenu.tsx`). This is a tree, not a link graph.
  - `global/_components/KeywordTracking/`: tracked-keyword UI over the keyword tracking commands (`commands.rs:227-320`).
  - `serverlogs/` (37 files): log analyser UI calling `check_logs_command`, project CRUD, `fetch_all_bot_ranges` and the log read commands.
  - `sitemaps/` (2 files): sitemap page calling `sitemap_crawl` (`app/sitemaps/page.tsx:21`), which is undefined in the backend.
  - `images/` (10 files): client-side image compression with a canvas 2D context (`app/images/page.tsx:47-48`) and JSZip for batch download. No backend call.
  - `ppc/` (19 files): no invoke or fetch found; purpose not traced further.
- Link graph or visualisation: none found. `d3` is listed in `package.json` but no import was found in `app`, `components`, `store`, `hooks` or `lib`. The only textual matches were colour codes and an ad-preview class.
- Keyword clustering: none found. The only related item is an icon on the commented-out Topic Modeling tab (`app/page.tsx:676`).
- Reverse DNS: `reverse_lookup` is registered (`main.rs:298`) and implemented with trust-dns-resolver PTR lookup (`RustySEO/src-tauri/src/loganalyser/helpers/check_hostname.rs:5-33`). It is user-facing and not used in bot verification.
- Desktop frontend: about 423 TS and TSX files under app, components and store.

Headless (terminal) features

- ratatui 0.29 and crossterm 0.29 TUI (`RustySEO-Headless/Cargo.toml:7-8`). Tabs: Dashboard, External, Internal, Redirects, Images, CSS, JavaScript, CoreWebVitals, Content, Files, CustomExtractor (`RustySEO-Headless/src/app/state.rs`, enum AppState). Sidebar: summary, issues, sitemaps, robots, bookmarks, settings, actions and tree view (`RustySEO-Headless/src/ui/sidebar/mod.rs`).
- Issue table with per-issue counts and percentages (`helpers/issues.rs:825-851`; whole-crawl version at `:853-899`).
- SEO score modal (`RustySEO-Headless/src/ui/modals/seo_score.rs:10-94`) and link score as a PageRank-style 1-100 metric with damping 0.85 and 10 iterations on a log scale (`RustySEO-Headless/src/app/link_score.rs:14-100`).
- Screenshot: full-page PNG through headless_chrome (`RustySEO-Headless/src/app/menu_actions.rs:169-200`).
- Export: CSV per tab, XLSX via `rust_xlsxwriter`, and a zip of CSVs (`RustySEO-Headless/src/app/export.rs:47-300`; `crawler/export/csv.rs`).
- AI providers: OpenAI (`ai/openai.rs`) and Gemini (`ai/gemini.rs:16`, generateContent). The `rig-core` crate is a dependency. Both need a key in settings.
- Storage: rusqlite bundled, tables `pages` and `crawl_sessions` (`RustySEO-Headless/src/db.rs:25-34`). Bookmarks in `bookmarks.json` at the repo root. Settings are TOML with a file watcher (`RustySEO-Headless/src/settings/watcher.rs`, using notify).
- Headless has no image converter, log analyser, GSC/GA4 data, keyword tracking or topic generator in the code read.

## External services and keys it needs

- Google PageSpeed Insights API: key from `api_keys.toml` (desktop) or the Connectors tab (headless). Desktop falls back to literal keys in `RustySEO/src-tauri/src/crawler.rs:666-683`. The bulk store loads a key via `page_speed/store_key.rs`. Headless uses PSI in `crawler/fetching.rs:386`.
- Google OAuth 2.0 for Search Console and GA4: client id and secret from a downloaded credentials file, plus refresh tokens. Desktop: `gsc_auth.rs`, `crawler/libs.rs:453-520, 1040-1070`.
- Google Search Console API (`searchconsole.googleapis.com/webmasters/v3/...` in `crawler/libs.rs:742`).
- Google Analytics Admin and Data APIs (`crawler/libs.rs:957, 1114`).
- Microsoft Clarity: an endpoint and token the user enters (`crawler/libs.rs:1211-1290`).
- Google Gemini API: key set through `set_gemini_api_key` (`RustySEO/src-tauri/src/gemini.rs:113-160`). Headless also uses it (`ai/gemini.rs:16`).
- OpenAI: key in settings (headless `ai/openai.rs`). Stored on desktop but no desktop call found.
- Ollama, local: `http://localhost:11434` (`server.rs:175`; `genai.rs`).
- Open PageRank API: called with a literal key at `RustySEO/src-tauri/src/crawler/page_rank.rs:25-37`.
- GitHub releases API for version checks (`version.rs:19`). Unauthenticated.
- Public bot range files, no key: Google (`google_ip_fetcher.rs:16`), Bing (`parse_logs.rs:154`), OpenAI (`parse_logs.rs:216-238`).
- Google search result pages scraped without a key (`crawler/content.rs:256-560`).
- Credentials hygiene, reported without reproducing values: Google API key literals are hard-coded in `RustySEO/src-tauri/src/gemini.rs:7` and `RustySEO/src-tauri/src/crawler.rs:666, 673`. An Open PageRank API key literal is hard-coded in `RustySEO/src-tauri/src/crawler/page_rank.rs:25`. `RustySEO/src-tauri/.env` holds a GOOGLE_API_KEY line. `RustySEO/README.md:61` publishes a PageSpeed key. None of these should be reused or copied.

## Stated limits

- README states crawl limits are absent ("Without crawl limits"), but the loop stops at 50,000 URLs (`RustySEO/src-tauri/src/domain_crawler/state.rs:78-80`). The roadmap lists >100K URL support as not done (`RustySEO/README.md:119`).
- README lists "Reporting (... Google Sheets, PDF)" (README.md:89). Google Sheets is an empty file and the frontend invokes an undefined command. PDF exists only as frontend jsPDF for topic results.
- README lists "Machine Learning" as done (README.md:116). Only a frequency counter exists, not registered.
- README: "smaller local LLMs are not working properly" (README.md:66). Stated, not fixed.
- Frontend invokes commands that are not defined in the backend: `sheets_command`, `generated_page_title`, `generated_page_description` (`SEOimprovements.tsx:116`), `set_google_analytics_id`, `sitemap_crawl` (`RustySEO/app/sitemaps/page.tsx:21`). `get_taxonomies` is defined (`loganalyser/helpers/parse_logs.rs:35`) but not registered in `main.rs`.
- Robots disallow is reported but not enforced (desktop deep crawl; `domain_crawler.rs:63-70`).
- Desktop "5XX Response" counts only status 500 (`IssuesContainer.tsx:141`; `useResponseCodes.ts`).
- Desktop "Blocked by Robots.txt" count is the number of Disallow rules, not pages blocked (`IssuesContainer.tsx:144-152`).
- Desktop "Large Images (>100KB)" compares a KB value to 102400 (`useImageIssues.ts:27`; `images_selector.rs:97-100`), so it flags images near 100 MB.
- Desktop "Keyword Density" uses the raw count of the top keyword above 20, not a percentage (`checks.tsx:161-165`). Headless checklist text says "1.5% - 2.0%" (`checklist.rs:73`) with no computation.
- Desktop "Content Structure" always fails because the field is never set (`checks.tsx:175`; `storeContent.ts`).
- Desktop "Hreflangs" always passes: the shallow crawler inserts a placeholder entry (`crawler.rs:458-462`), `page.tsx:277` stores that list, and `checks.tsx:143` tests only `length > 0`. The SEOimprovements panel (`SEOimprovements.tsx:192`) does test the placeholder correctly.
- Desktop XLSX "Indexability" appears twice. The second column (index 24, `create_xlsx.rs:425-440`) writes "Indexable" for any numeric indexability, so it is always "Indexable" when the field exists.
- Headless `size` used for the large-HTML check is body text length, not HTML size (`html_parser.rs:269-276`).
- Headless "follow_redirects" setting: defined and defaulted, not read.
- Headless "JS rendering" setting: works via headless_chrome (`fetching.rs:22-27`).
- Headless README claims "Customizable crawling: depth limits, concurrency, timeouts"; a depth limit was not found in the engine.
- Desktop `is_internal` uses suffix matching, so `evilexample.com` counts as internal to `example.com` (`RustySEO/src-tauri/src/domain_crawler/helpers/anchor_links.rs:180-184`; `helpers/links_status_code_checker.rs:489-497`). Headless counts an anchor as internal when its href contains the base domain string (`RustySEO-Headless/src/app/actions.rs:116-123`), which has the same class of false positive.
- Desktop `should_skip_url` matches substrings: "admin" blocks any URL containing "admin", and ".js" also blocks ".json" (`helpers/skip_url.rs:8-41`).
- `is_verified_crawler` treats any Google bot UA as verified by IP-range membership only (`parse_logs.rs:352-372`). Reverse DNS is not used.
- Desktop shallow `page_rank` and PSI use literal keys in source (see credentials note above).
- The `RustySEO/.github/` folder contains both `workflow/` and `workflows/`. Surprising, not a feature.

Repository instructions found

- No CLAUDE.md, AGENTS.md or .cursor files found in either repo. A grep for common agent-directed phrases found none.
- `RustySEO-Headless/.claude/settings.local.json` is a local permissions allowlist for a personal machine path (`/home/mascanho/...`) and includes an entry that deletes rows from a local sqlite file. It is configuration, not an instruction to an AI, and was treated as data.

## Numbers

- Implemented checks in the TSV: 111.
- Tauri commands registered in `RustySEO/src-tauri/src/main.rs:233-326` (`generate_handler!`): 93.
- `#[tauri::command]` attributes in desktop source: 106 across 23 files, with one occurrence commented out. That is 13 more attributes than the 93 registered entries, so some attributed functions are not registered. Separately, several frontend-invoked names are not defined at all (see Stated limits).
- Distinct per-page data fields: 45 in desktop `DomainCrawlResults` (`models.rs:45-91`). Headless `PageData` has 33 fields and `PageSummary` has 36. The shallow single-page `CrawlResult` has 26 fields (`crawler.rs:74-104`).
- Headless per-page issue handlers: 36 (`helpers/issues.rs:30-173`); whole-crawl plus robots: 7.
- Desktop deep-crawl issues: 28 (`IssuesContainer.tsx:176-208`). Desktop single-page checks: 33 (`checks.tsx:116-176`).
