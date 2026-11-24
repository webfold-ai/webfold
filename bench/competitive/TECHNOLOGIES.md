# Webfold comparison matrix

Evidence labels in this file describe the retained work in this repository. They
do not infer a result from a README or a source module: `MEASURED` has a saved
run and raw result, `CONFORMANCE` has a bounded contract check, `DIRECTIONAL`
has a matched observation whose quality or whole-stack boundary is still open,
and `UNMEASURED` has no apples-to-apples run. The Webfold rows use the supplied
dirty Fold binaries where the report says so; they are not a clean standalone
release build.

This matrix keeps unlike products on their actual job boundary. `MEASURED` refers to the saved or local runs in this repository; `UNMEASURED` means no apples-to-apples number has been run.

| Technology | Raw HTTP/content | JavaScript workflow | SERP normalization | Structured extraction | Crawl/recrawl | Archive/replay | Render output | Evidence status |
|---|---:|---:|---:|---:|---:|---:|---:|---|
| **Webfold** | Yes | **Contract check: goto, click, wait, evaluate, extract** | **Yes: six engines, 19/19 saved-fixture parity** | **Partial: workflow fields; structured tool not exposed in capability probe** | Yes | WARC/Common Crawl lanes | Markdown; PDF/screenshot CDP methods explicitly unsupported in probe | SERP field parity and local workflow conformance; general dynamic parity, full-stack cost and independent holdouts unmeasured |
| Firecrawl | Yes | Yes, browser/actions in applicable deployments | Adapter-dependent | Yes | Yes | No archive store | Markdown/HTML/JSON | Pinned converter component only plus configured live smoke; full stack blocked/unverified |
| Crawl4AI | Yes | Yes | No built-in OpenSERP contract | Yes | Yes | No archive store | Markdown/HTML/JSON | Matched T2 directional marker run; independent content quality and whole-stack browser RSS unmeasured |
| Maxun | Yes | **Yes: visual workflow recorder/core** | No | Yes | Yes | No archive store | Extracted records | Maxun core 5/5 status-only Page 2 run; full app and complete record semantics unmeasured |
| Steel | Browser-backed | **Yes: persistent sessions/CDP** | No | Via browser/API | Session-oriented | No archive store | Scrape, screenshot, PDF | Local T3/T8 directional run; whole-stack memory, startup, cost and independent quality unmeasured |
| OpenSERP | No fetch/browser workflow | No | **Yes: parser contract for six engines** | SERP rows | No | No | JSON rows | Public regression oracle 19 cases; Webfold field parity, parser timing and live relevance unmeasured |
| Scrapy | Yes | Via integrations | No | Selectors/items | **Yes** | No | Items/feeds | Applicable T1/T2/T4/T7 peer; not run in this programme |
| Crawlee | Yes | Via Playwright/Puppeteer | No | Selectors/LLM integrations | **Yes** | No | HTML/JSON | Applicable T2/T3/T4/T7 peer; not run in this programme |
| Colly | Yes | Limited; external browser for JS | No | Selectors | Yes | No | HTML/items | Applicable raw HTTP/T2/T7 peer; not run in this programme |
| Playwright/Puppeteer | Browser-backed | **Yes** | No | Via page code | Via custom crawler | No | Screenshot/PDF/HTML | Browser control comparators for T3/T8, not parser results; not run as peer arms |
| Lightpanda | Browser-backed | **Yes: CDP/WebDriver automation** | No | Via page code | Via custom crawler | No | DOM/HTML; rendering scope differs | Applicable T3/T8 browser peer; source capability only, not run |
| Heritrix | Yes, archival crawler | No page workflow contract | No | WARC records | **Yes, archival** | **Yes, WARC** | WARC | Loopback capture measured; no crawler performance comparison |
| Wayback Machine | Historical retrieval | No capture workflow | No | Retrieved page bytes | Historical index | **Yes, replay** | Archived bytes | Availability request rate-limited (HTTP 429); replay/live comparison unmeasured |
| Common Crawl | Public WARC dataset | No live workflow | No | WARC records | Large public corpus | **Yes, WARC snapshots** | Raw archived bytes | Bounded three-response archive conversion measured; archive-scale quality/freshness unmeasured |
| trafilatura | No | No | No | Main-text extraction | No | No | Text/Markdown | Applicable T1 content component peer; not run in this programme |
| selectolax | No | No | No | HTML tree/CSS selection | No | No | Text/HTML nodes | Applicable T1/T4 parser component peer; not run in this programme |
| WeasyPrint | Input HTML | No | No | No | No | No | **PDF renderer** | P1 recipe only; Bedrock htmlfold binary blocked by ENOSPC, so no matched render result |

The next fair extensions are matched Scrapy/Crawlee/Colly selector jobs, a
selectolax/trafilatura component lane, Playwright/Puppeteer/Lightpanda browser
workflow jobs, a WARC replay lane for Heritrix/Common Crawl/Wayback, and the
WeasyPrint print lane. Until those runs exist, the matrix records capability
scope rather than a win.

## Primary source links

These links are the authoritative product or project sources used to define the
applicable job boundary. They are not evidence that a run occurred.

| Peer | Primary source | Applicable job boundary |
|---|---|---|
| Firecrawl | [Firecrawl scrape docs](https://docs.firecrawl.dev/features/scrape) and [pinned source](https://github.com/firecrawl/firecrawl/tree/51bdd34f1ae5983dde2fedb66a867e048d0886d5) | Fetch, browser-backed scrape and extraction; current programme only measured a converter component and configured smoke |
| Crawl4AI | [Crawl4AI docs](https://docs.crawl4ai.com/) and [pinned source](https://github.com/unclecode/crawl4ai/tree/862f6bccb9c063f49b9d42701baa0eea17a4993f) | Async HTTP/browser crawl and extraction |
| Maxun | [Maxun source](https://github.com/getmaxun/maxun/tree/5b946a3d7c0676e53da92900c311e5ab21af4772) | Visual workflow/core browser extraction |
| Steel | [Steel source](https://github.com/steel-dev/steel-browser/tree/2b41124d8e2953b0afe355c534e3c9aa71edae26) | Browser sessions, CDP and scrape/screenshot/PDF quick actions |
| OpenSERP | [OpenSERP source](https://github.com/karust/openserp/tree/29c7b0fbe09640160efcfc1f1e04e60e0fbe60e9) | Saved SERP parser oracle |
| NEEDLE (Keenable AI) | [NEEDLE article](https://www.marktechpost.com/2026/08/31/keenable-ai-open-sources-needle-a-live-search-benchmark-that-rebuilds-its-query-set-every-hour/amp/) | Live search benchmark — 5 verticals (News, Finance, Scholar, Deep-tail, Legal) regenerated hourly/daily from public sources, scores 15 search APIs against a pooled-oracle `ultimate` ceiling; reference implementation in [`needle/`](needle/) |
| Scrapy | [Scrapy overview](https://docs.scrapy.org/en/latest/intro/overview.html) and [selectors](https://docs.scrapy.org/en/latest/topics/selectors.html) | Raw crawl, CSS/XPath selectors, items and feeds |
| Crawlee | [Crawlee docs](https://crawlee.dev/) and [Playwright crawler](https://crawlee.dev/js/docs/examples/playwright-crawler) | HTTP/browser crawling, queues, extraction and retries |
| Colly | [Colly source](https://github.com/gocolly/colly) | Go HTTP scraping/crawling, selectors, concurrency and caching |
| Playwright | [Playwright docs](https://playwright.dev/docs/intro) | Browser navigation, actions, isolation and screenshots |
| Puppeteer | [Puppeteer getting started](https://pptr.dev/guides/getting-started) | Browser navigation, actions, page evaluation and PDF workflows |
| Lightpanda | [Lightpanda docs](https://lightpanda.io/docs/) | Headless browser automation over CDP/WebDriver; rendering parity requires a separate check |
| Heritrix | [Heritrix docs](https://heritrix.readthedocs.io/en/latest/) | Archival crawl, WARC writing, checkpoint/recovery and crawl limits |
| Wayback Machine | [Wayback API docs](https://archive.org/help/wayback_api.php) | Historical availability and replay |
| Common Crawl | [Common Crawl getting started](https://commoncrawl.org/get-started) | Public WARC/index retrieval |
| trafilatura | [trafilatura docs](https://trafilatura.readthedocs.io/en/latest/) | Main-text, metadata and comment extraction |
| selectolax | [selectolax source](https://github.com/rushter/selectolax) | HTML parsing and CSS selection component |
| WeasyPrint | [WeasyPrint API](https://doc.courtbouillon.org/weasyprint/stable/api_reference.html) | HTML/CSS to PDF print rendering |
