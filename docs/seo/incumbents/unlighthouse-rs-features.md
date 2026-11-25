# unlighthouse-rs feature catalogue

Source root: `/tmp/claude-0/-home-user/0512be1d-602f-547c-8bf3-6b63d2d16cbb/scratchpad/incumbent-src/unlighthouse-rs`
Paths below are relative to `packages/core-rs/` unless they start with `README.md`, `docs/`, `BENCHMARKS.md`, `.github/`, `dev-rs.sh`, `package.json`, `packages/`.
Read-only audit. Nothing was built or executed.

## What runs in Rust and what does not

- Rust (default `native` feature): CLI parsing, config load, discovery (robots.txt, sitemaps, crawling), queue, HTTP/WebSocket/MCP servers, SQLite, reporters, budgets. (`src/main.rs:1-18`, `Cargo.toml:16-30`)
- Node.js is needed only when `--lighthouse-process-path` is set and points to a `.js`/`.mjs`/`.cjs` file (run via `node`). Otherwise the binary tries to execute the path directly. (`src/queue/worker.rs:379-397`, `src/queue/pool.rs:50-60`)
- Node + `lighthouse` + `chrome-launcher` + `chrome-remote-interface` are imported by the Node worker, not by Rust. (`lighthouse.mjs:24-37`, `lighthouse.mjs:43`)
- Google Lighthouse (full mode) runs inside that Node worker and launches Chrome via `chrome-launcher` (`--headless --no-sandbox --disable-gpu --disable-dev-shm-usage`). (`lighthouse.mjs:110-114`)
- Full mode with no `--lighthouse-process-path`: the Lighthouse step fails for every route (`lighthouse_process_path is not configured`), so routes end `Failed`. (`src/queue/worker.rs:379-381`, `src/queue/worker.rs:255`)
- Fast mode (`--mode fast`) does not call Lighthouse. Web Vitals need a real JS engine, so they need `--browser headless_chrome` or `--browser chromiumoxide` (the `chromiumoxide` backend needs the non-default cargo feature). Chrome is needed here. (`src/queue/browser.rs:319-339`, `src/queue/browser.rs:859-862`)
- `--browser reqwest` (default) needs no Chrome for HTML inspection. Its `measure_vitals` returns `None`, so fast mode marks every route `Ignore`. (`src/queue/browser.rs:325-331`, `src/queue/worker.rs:175-180`)
- `--browser headless_chrome` needs a local Chrome/Chromium found by the `headless_chrome` crate; `launch_headless_chrome` starts one Browser at startup, sandbox disabled. (`src/queue/browser.rs:803-819`)
- `--browser chromiumoxide` without `--features chromiumoxide-backend` silently falls back to `headless_chrome`. (`src/queue/browser.rs:859-862`, `src/main.rs:285-289`)
- The Vue dashboard is not Rust. It is compiled into the binary at build time via `rust-embed` from `../client/dist/` (i.e. `packages/client/dist`), which must exist at compile time. (`src/server/mod.rs:29-31`, `.github/workflows/test.yml:97-98`)
- Cloudflare Browser Rendering auditor is a separate TypeScript worker, not part of this binary. (`deploy/cloudflare/worker.ts:1-7`)
- `packages/core/` is type stubs only; its header says the JS core was replaced by `packages/core-rs`. (`packages/core/index.d.ts:1-8`, `packages/core/package.json`)

## Site discovery

- robots.txt is fetched from the site origin when `scanner.robots_txt` is true (default true), 10 s timeout. (`src/discovery/routes.rs:141-157`, `src/config.rs:190-192`)
- robots.txt parsing: `User-agent`, `Allow`, `Disallow`, `Sitemap`, `Host` (Host is stored but unused); `#` comments stripped. Crawl-delay is not parsed. (`src/discovery/robots_txt.rs:26-122`)
- Robots rules are collected only from groups whose user-agent is `*`, contains `googlebot`, or contains `unlighthouse`. (`src/discovery/robots_txt.rs:190-204`)
- Robots matching: Google-style `*` and `$` wildcards; longest pattern wins, ties go to the later rule. (`src/discovery/robots_txt.rs:125-185`)
- Disallowed routes are dropped at discovery. (`src/discovery/routes.rs:210-221`)
- Robots rules are also applied to links found during crawling. (`src/queue/worker.rs:113-125`)
- Sitemaps: if robots.txt lists `Sitemap:` lines use them, otherwise `{origin}/sitemap.xml`. (`src/discovery/routes.rs:162-167`)
- Sitemap formats: XML `urlset`, XML `sitemapindex` (recursive, max depth 5), plain `.txt`, `.txt.gz`, `.xml.gz` (gzip decoded by extension or magic bytes). (`src/discovery/sitemap.rs:13-90`, `src/discovery/sitemap.rs:92-184`)
- Sitemap fetch: 15 s timeout per request; up to 5 sitemaps fetched concurrently (`buffer_unordered(5)`). (`src/discovery/sitemap.rs:28`, `src/discovery/sitemap.rs:217`)
- Cross-origin sitemap URLs are dropped and counted (warning). (`src/discovery/sitemap.rs:226-233`, `src/discovery/routes.rs:170-176`)
- Sitemap crawling-disable rule: when at least 50 same-origin sitemap URLs exist and the site string does not contain `localhost`, `crawler_enabled` is set false. This is a local variable only; the worker reads `config.scanner.crawler`, so crawling continues. (`src/discovery/routes.rs:181-185`, `src/discovery/routes.rs:160`, `src/queue/worker.rs:98`)
- Crawler: after each page is inspected, same-origin HTML `<a href>` links are queued, subject to `max_routes`, robots, include/exclude. Crawling is controlled only by `scanner.crawler` (default true). (`src/queue/worker.rs:98-139`)
- `discovery::routes::crawl_page` exists but is only called from its unit test, so it is not in the production path. (`src/discovery/routes.rs:289-313`, `src/discovery/routes.rs:446`)
- Link extraction (reqwest backend): `<base href>` honoured; `<link rel=canonical>`, `<title>`, `meta[name=description]`, internal/external link counts, HTML byte size, HTTP status, redirect target captured. Links returned are same-origin `a[href]` only. (`src/queue/browser.rs:20-120`)
- Link extraction (headless_chrome/chromiumoxide): an in-page JS script returns the same fields (status from Navigation Timing `responseStatus`, Chrome 109+). Canonical URL is not captured on these backends. (`src/queue/browser.rs:124-156`, `src/queue/browser.rs:171-198`)
- Only HTML-looking paths are kept. Extensions treated as non-HTML: `.js .css .png .jpg .jpeg .gif .svg .ico .woff .woff2 .ttf .eot .pdf .zip .tar .gz .mp4 .mp3 .webp .avif .json .xml .txt .csv`; no extension means HTML. (`src/util.rs:47-63`)
- Same-origin means scheme + host + port match (case-insensitive). (`src/util.rs:19-36`)
- Fragments are stripped; a bare origin is normalised to end with `/`. (`src/discovery/routes.rs:13-40`)
- Route identity: first 8 hex chars of MD5 of the absolute URL (query string included). Duplicates by ID are dropped. An 8-hex ID can collide; a collision silently drops a route. (`src/util.rs:3-7`, `src/discovery/routes.rs:33`, `src/discovery/routes.rs:207`)
- Include/exclude patterns (comma-separated via `--include`/`--exclude`, or config arrays): a pattern is a regex if written `/re/` (length > 2) or starts with `^`; a glob if it contains `*` or `?`; otherwise a prefix match on the path. (`src/discovery/routes.rs:44-82`)
- Include/exclude is applied at discovery and to crawled links. (`src/discovery/routes.rs:201-204`, `src/queue/worker.rs:126-130`)
- Root URL (`config.site`) is always inserted as a candidate. (`src/discovery/routes.rs:135`)
- Dynamic sampling (default `Some(5)`, config key `scanner.dynamicSampling`): routes are grouped by the first two path segments; if the second segment is all digits/dashes and longer than 4 characters, the group is the first segment only. Each group keeps its first N routes sorted by path. (`src/config.rs:193`, `src/discovery/routes.rs:224-248`, `src/discovery/routes.rs:269-286`)
- Sampling is applied to sitemap/root discovery only; crawled links bypass it. (`src/queue/worker.rs:98-139`)
- Sampling log message prints the post-truncate length, so it reports `N/N` instead of kept/total. (`src/discovery/routes.rs:239-243`)
- UUID-like second segments are not detected: the check accepts only digits and `-`, though the comment says "uuid-ish". (`src/discovery/routes.rs:279`)
- `max_routes` cap (default `Some(200)`, config key `scanner.maxRoutes`): applied after sampling by truncating a list built from HashMap iteration, so which routes survive is non-deterministic; the list is sorted afterwards. (`src/config.rs:189`, `src/discovery/routes.rs:250-258`, `src/discovery/routes.rs:227-233`)
- Crawl cap is checked against the count of all registered reports. (`src/queue/worker.rs:99-105`)
- Discovery HTTP client: custom User-Agent (default `Mozilla/5.0 (compatible; unlighthouse-rs/0.1)`), extra headers, cookies (as a Cookie header), basic auth, 30 s timeout. (`src/discovery/routes.rs:90-131`)
- Routes enqueued through the API or MCP (`/api/reports/enqueue`, `audit_url`) skip include/exclude, robots, sampling and the `max_routes` cap; only same-origin is checked. (`src/server/api.rs:522-551`)

## Job queue and workers

- Work channel: `tokio::sync::mpsc`, capacity 1024. Routes are sent by discovery, the crawler, and API/MCP rescans. (`src/server/mod.rs:62`, `src/main.rs:302`)
- Worker loop: receives routes, skips any already started (`inspect_html_task != Waiting`), and spawns one tokio task per route with no spawn-level cap. (`src/queue/worker.rs:494-521`)
- Concurrency gates: HTML-inspection step takes a `discovery_semaphore` permit of 50; Lighthouse/vitals step takes a `lighthouse_semaphore` of `workers` permits. (`src/server/mod.rs:68-69`, `src/queue/worker.rs:88`, `src/queue/worker.rs:156`)
- Default workers: `max(1, num_cpus / 2)`; CLI `--workers` overrides. (`src/config.rs:283-284`, `src/main.rs:78-79`)
- Step 2 runs even when step 1 failed (no check on inspection status). (`src/queue/worker.rs:155-156`)
- Persistent Lighthouse pool: created when `lighthouse_process_path` is non-empty and `workers > 0`; if creation fails, falls back to one-off processes. Pool creation is not gated on `--mode`, so fast mode still starts Node workers if a path is set. (`src/main.rs:336-346`)
- Pool acquisition: polls every 50 ms for an unlocked worker. (`src/queue/pool.rs:149-159`)
- Pool retry: on a failed audit the worker process is killed, respawned, and the task retried exactly once; a second failure is returned as an error. (`src/queue/pool.rs:122-131`)
- One-off Lighthouse fallback: one Node process per sample, no timeout; non-zero exit is an error. (`src/queue/worker.rs:374-434`)
- One-off fallback does not pass auth, cookies, storage, extra headers or User-Agent; only the pool path sends those in the task payload. (`src/queue/worker.rs:381-412` vs `src/queue/worker.rs:237-252`)
- Lighthouse subprocess and Chrome calls have no timeouts. (`src/queue/worker.rs:414`, `src/queue/pool.rs:104-119`)
- Retries: no retry for HTML inspection or one-off Lighthouse; only the pool respawn-once above. `TaskStatus::FailedRetry` is defined but never set. (`src/types.rs:15`, grep of `src/`)
- Failure states: inspection failure sets `inspect_html_task = Failed`; Lighthouse failure sets `run_lighthouse_task = Failed`; fast mode with reqwest sets `Ignore`. (`src/queue/worker.rs:141-144`, `src/queue/worker.rs:181-185`, `src/queue/worker.rs:175-180`)
- Throttling: no rate limiting or per-host delay exists. Lighthouse throttling (simulated network/CPU) is a separate option. (`lighthouse.mjs:128-131`, `src/queue/worker.rs:401-403`)
- Lighthouse throttle is `simulate` when on, otherwise `provided` with zero values. (`lighthouse.mjs:128-131`)
- Device emulation: 375x812 at 3x for mobile; 1350x940 at 1x for desktop. (`lighthouse.mjs:125-127`)
- Chrome lifecycle, Lighthouse path: each persistent Node worker launches its own Chrome lazily on the first audit and reuses it. Dropping a `PersistentWorker` only kills the Node child process; Chrome is killed only when stdin closes (`chrome.kill()`). (`lighthouse.mjs:110-114`, `lighthouse.mjs:216-217`, `src/queue/pool.rs:43-47`)
- Chrome lifecycle, one-off path: Chrome launched per invocation and killed at the end. (`lighthouse.mjs:221-239`)
- Chrome lifecycle, headless_chrome backend: one Browser for the process; one new tab per inspection or vitals call; tab closed only on success (a tab leaks on error). (`src/queue/browser.rs:803-819`, `src/queue/browser.rs:354-449`, `src/queue/browser.rs:448`)
- Chrome lifecycle, chromiumoxide backend: one Browser plus a background handler task; one `new_page` per call, closed after use. (`src/queue/browser.rs:826-857`, `src/queue/browser.rs:461-537`)
- Each route's inspection and vitals ran in fresh tabs, so state does not carry over between routes on the headless backends. (`src/queue/browser.rs:354`, `src/queue/browser.rs:551`)
- Startup sequence: resolve routes (discovery), pre-register all discovered routes as `Waiting`, send them to the queue, then start the worker loop. (`src/main.rs:357-385`)
- Caching: in full mode, if `config.cache` is true and `<output>/<hostname>/<routeId>/report.json` exists and parses, the Lighthouse step is skipped. There is no freshness check. (`src/queue/worker.rs:188-208`, `src/config.rs:244`, `src/config.rs:505`)
- `--no-cache` sets `cache = false`. (`src/config.rs:505`)
- Cache invalidation: rescan endpoints and MCP rescan tools delete `report.json` before re-queuing. (`src/server/api.rs:333-336`, `src/server/api.rs:352-355`, `src/server/mcp.rs:307-309`)
- Resumption across process restarts is not implemented: queue and reports are in memory; the SQLite file stores finished scores but not the queue. Per-route JSON cache is the only reuse. (`src/server/mod.rs:34-52`, `src/main.rs:305-331`)
- Multi-sample run: `samples` (default 1) runs Lighthouse N times per route. (`src/queue/worker.rs:213-289`, `src/config.rs:194`)
- Median selection: samples sorted by overall score, index `len/2` picked (upper median for even counts, not averaged). (`src/queue/worker.rs:355-369`)
- Multi-sample artifact mismatch: each sample overwrites `report.json`, `lighthouse.html` and screenshots in the same directory; the median JSON is rewritten to `report.json` afterwards, so the HTML and screenshots come from the last sample. (`src/queue/worker.rs:218-297`, `lighthouse.mjs:161-176`)
- Route finishing: after each route, if all routes are `Completed | Failed | Ignore` for Lighthouse, `finish_run` is called. (`src/queue/worker.rs:325-350`)
- Fast mode: `--mode fast` skips Lighthouse entirely (no cache, no samples, no device/throttle/warmup/block-assets/skip-javascript effects on vitals). (`src/queue/worker.rs:161-185`, `src/queue/browser.rs:325-339`)
- Browser setup order (chromiumoxide): `new_page(url)` navigates before UA, headers and cookies are set, so the first request may miss them. (`src/queue/browser.rs:461-507`, `src/queue/browser.rs:661-707`)
- Headless_chrome setup order: UA, headers/auth, cookies, storage script, then navigate. (`src/queue/browser.rs:354-438`)
- Auth/cookies/storage/UA/extra headers are applied on reqwest (client default headers and cookie jar), headless_chrome and chromiumoxide (CDP). Storage is set via `Page.addScriptToEvaluateOnNewDocument` on the CDP backends; reqwest ignores storage. (`src/queue/browser.rs:748-800`, `src/queue/browser.rs:369-436`)
- Lighthouse warmup (`--warmup`): a navigation with `Page.loadEventFired` before the audit, errors ignored. (`lighthouse.mjs:141-154`)

## Fast mode

- Selected with `--mode fast` (`full` default), config key `mode`. (`src/main.rs:150-151`, `src/config.rs:262`)
- Entry point: `BrowserHandle::measure_vitals`. Returns `None` for reqwest, otherwise runs the vitals script. (`src/queue/browser.rs:325-339`)
- Transport: CDP through `headless_chrome` (sync, `spawn_blocking`) or `chromiumoxide` (async). The CDP domains used directly are `Network` (UA override, extra HTTP headers, cookies) and `Page` (`addScriptToEvaluateOnNewDocument` for storage). Navigation uses the library's navigate and wait-for-navigation calls. (`src/queue/browser.rs:541-651`, `src/queue/browser.rs:656-738`)
- Metric collection is in-page JavaScript, not CDP events: the script reads `performance.getEntriesByType('navigation')` and `'paint'`, plus `PerformanceObserver` on `largest-contentful-paint`, `layout-shift`, `longtask` with `buffered: true`. The CDP call is `Runtime.evaluate` (via the library's `evaluate`, await_promise true on headless). (`src/queue/browser.rs:204-237`, `src/queue/browser.rs:639`)
- The script waits 1000 ms after load before resolving. (`src/queue/browser.rs:235`)
- TTFB: `navigation.responseStart`. (`src/queue/browser.rs:209-210`)
- FCP: `paint` entry named `first-contentful-paint`, its `startTime`. (`src/queue/browser.rs:213-215`)
- LCP: `startTime` of the last `largest-contentful-paint` entry seen during the window. (`src/queue/browser.rs:223-226`)
- CLS: plain sum of `layout-shift` values where `hadRecentInput` is false. No session-window grouping. (`src/queue/browser.rs:227-229`)
- TBT: sum over `longtask` entries of `max(0, duration - 50)`, over the whole observed window (not FCP-to-TTI). (`src/queue/browser.rs:230-232`)
- Missing values are `null` (Option). (`src/queue/browser.rs:280-293`)
- Per-metric score: 1.0 at or below "good", 0.0 at or above "poor", linear in between. (`src/queue/browser.rs:240-248`)
- Thresholds (good/poor): LCP 2500/4000 ms; CLS 0.1/0.25; TBT 200/600 ms; FCP 1800/3000 ms; TTFB 800/1800 ms. (`src/queue/browser.rs:271-275`)
- Composite score (stored as `WebVitalsSnapshot.score`, 0..1): weighted average LCP 0.25, CLS 0.25, TBT 0.25, FCP 0.15, TTFB 0.10; missing metrics are excluded and the weights renormalised. (`src/queue/browser.rs:253-278`, `src/queue/browser.rs:289-293`)
- The `WebVitalsSnapshot::compute_weighted_score` function (FCP 10 / LCP 25 / TBT 30 / CLS 25 / TTFB 10, missing = 0.90/0.95) is test-only and is not what is stored. The docs page and BENCHMARKS.md describe the FCP 10 / TBT 30 weights. (`src/types.rs:122-157`, `docs/index.html` section 2, `BENCHMARKS.md:13`)
- Per-route output: `WebVitalsSnapshot { fcp, lcp, cls, ttfb, tbt, score }` in `RouteReport.webVitals`; route marked `Completed`. (`src/types.rs:95-120`, `src/queue/worker.rs:163-174`)
- Fast mode and device/emulation: no device emulation or throttling is applied to the vitals page, so `--device`, `--throttle` have no effect on fast-mode vitals. (`src/queue/browser.rs:325-339`, `src/queue/browser.rs:541-651`)
- `--skip-javascript`, `--block-assets`, `--warmup`, `--samples` have no effect in fast mode. (`src/queue/worker.rs:161-185`)
- Fast mode with the default reqwest backend yields no vitals; all routes become `Ignore`. (`src/queue/worker.rs:175-180`)
- Fast mode still starts persistent Node Lighthouse workers when `lighthouse_process_path` is set, contrary to the `ScanMode::Fast` doc comment that says no Node process is spawned. (`src/main.rs:336`, `src/config.rs:44-49`)
- Fast mode CI budgets: average uses the vitals composite when no Lighthouse report exists. (`src/main.rs:499-507`)

## Scores and history

- SQLite file: `<output>/unlighthouse.db`, WAL journal, foreign keys on, busy timeout 5000 ms, pool max 5 connections. (`src/main.rs:305`, `src/db.rs:116-141`)
- Schema is applied with `CREATE TABLE IF NOT EXISTS` on each open. (`src/db.rs:24-57`, `src/db.rs:138`)
- Table `runs`: `id TEXT PK`, `site TEXT NOT NULL`, `started_at INTEGER NOT NULL` (ms), `finished_at INTEGER`, `mode TEXT NOT NULL DEFAULT 'full'`, `route_count INTEGER`. (`src/db.rs:25-32`)
- Table `route_scores`: `id INTEGER PK AUTOINCREMENT`, `run_id` FK to runs with ON DELETE CASCADE, `path`, `url`, `score`, `performance`, `accessibility`, `best_practices`, `seo_score`, `status_code INTEGER`, `lcp`, `cls`, `fcp`, `ttfb`, `tbt` (all REAL), `recorded_at INTEGER NOT NULL`. (`src/db.rs:34-51`)
- Indexes: `idx_rs_run_id`, `idx_rs_path`, `idx_runs_site`, `idx_rs_run_path`. (`src/db.rs:53-56`)
- Run ID: MD5 of site + current ms timestamp, hex. (`src/main.rs:318-323`)
- Run registration: `INSERT OR IGNORE` at startup with the mode. (`src/db.rs:156-174`, `src/main.rs:325-331`)
- Run finish: `finished_at` and `route_count` set when all routes are finished (server mode and CI mode). `finish_run` can run more than once. (`src/db.rs:176-188`, `src/queue/worker.rs:344-350`, `src/main.rs:470`)
- Persisted per route only when the Lighthouse/vitals step is `Completed` or `Failed`; `Ignore` routes are not stored. (`src/queue/worker.rs:313-323`)
- Stored score: Lighthouse aggregate (0..1), else vitals composite. Per-category columns come from Lighthouse only: performance, accessibility, best-practices, seo. (`src/db.rs:195-243`)
- Stored HTTP status from the inspection (`seo.statusCode`). (`src/db.rs:231-236`)
- Stored vitals: lcp, cls, fcp, ttfb, tbt (fast mode only). (`src/db.rs:238-243`)
- Scores are stored as 0..1 (not 0..100). (`src/types.rs:47-48`, `src/db.rs:202-207`)
- Run history API: last 50 runs for the configured site, newest first. (`src/server/api.rs:421-433`, `src/db.rs:275-292`)
- Per-run scores: all routes of one run, sorted by path. (`src/db.rs:295-311`, `src/server/api.rs:435-450`)
- Per-route trend: all finished runs of the configured site for one path, oldest first (`ORDER BY r.started_at ASC`). (`src/db.rs:315-345`, `src/server/api.rs:452-478`)
- Run-to-run comparison (diff endpoint or assertions): not implemented. The Rust side has only per-run scores and per-path trends; there is no compare endpoint. (`src/server/mod.rs:336-348`, grep of `src/` for compare/assert)
- Retention: at startup, runs with `started_at` older than N days are deleted for every site in the file; ON DELETE CASCADE removes their scores. Default N = 30. (`src/main.rs:310-316`, `src/db.rs:143-152`, `src/config.rs:296`, `src/main.rs:153-155`)
- Live scan stats: `ScanMeta { routes, score (average, 0..1), monitor }`; `monitor` has status, doneTargets, allTargets, donePercStr, errorPerc, timeRunning, timeRemaining (seconds, -1 if unknown), pagesPerSecond, workers, cpuUsage. (`src/types.rs:188-221`, `src/server/api.rs:204-281`)
- `cpuUsage` is pool-busy workers over configured workers, not measured CPU. (`src/server/api.rs:250-260`)
- Average score uses Lighthouse score or vitals composite; routes with neither (failed, ignored) are excluded. (`src/server/api.rs:283-310`)

## Budgets and CI

- Global budget: `--budget <f64>` (no 0-100 validation) or `ci.budget`. Average of route scores (0..100). Fails if average < budget. (`src/main.rs:74-75`, `src/main.rs:497-521`, `src/config.rs:211`)
- Exit code 1 on global failure (`std::process::exit(1)`). (`src/main.rs:514-516`)
- If no route has a score, the global check logs a warning and passes (exit 0). This happens in fast mode with reqwest, where every route is `Ignore`. (`src/main.rs:509-512`, `src/queue/worker.rs:175-180`)
- Failed routes (no report) are excluded from the average, so a run with failures can still pass the budget. (`src/main.rs:499-507`)
- Per-route budgets: `[[budgets]]` in the config file only (no CLI flag). Fields: `path` (glob, first matching rule wins), `score` (composite), `performance`, `accessibility`, `bestPractices`, `seo`. Scores are 0..100. (`src/config.rs:85-136`, `src/config.rs:227-231`, `src/config.rs:301-328`)
- Route path matching uses the `glob` crate. (`src/main.rs:529-533`, `src/server/api.rs:596-600`)
- Per-route violations: printed as error logs, then exit 1. Fast mode checks only `score` on the vitals composite. (`src/main.rs:524-572`)
- Global check runs before per-route checks; if the global check fails, the process exits before per-route checks. (`src/main.rs:497-572`)
- Budget checks run only in CI/batch mode (`--ci` or `--build-static`); server mode does not exit on failure; `/api/budgets` and MCP `check_budgets` report `passed`. (`src/main.rs:214`, `src/server/api.rs:569-640`, `src/server/mcp.rs:369-376`)
- `/api/budgets` JSON: `passed`, `globalBudget`, `averageScore`, `globalPassed`, `violations[]` (path, category, actual, threshold). (`src/server/api.rs:627-634`)
- Exit codes: `0` success or no scores; `1` global budget failure, per-route budget failure, or any error returned from `main` (anyhow). Missing `--site` is an error (exit 1). Report write and LHCI upload failures are logged only (exit 0). (`src/main.rs:210-212`, `src/main.rs:483-495`, `src/main.rs:660-663`)
- Usage errors from clap exit with clap's default code (2); this is clap's default, not set in the code. (`src/main.rs:28-30`)
- CI wait loop: polls every 100 ms until every route's Lighthouse task is `Completed | Failed | Ignore`; prints progress every 2 s. (`src/main.rs:415-460`)
- Lighthouse CI (LHCI) upload: `--reporter lhci` with `--lhci-host`, `--lhci-build-token`, optional `--lhci-auth user:pass` (sent as Basic auth on every request). (`src/reporters/lhci.rs:20-67`)
- LHCI flow: POST `{host}/api/projects/lookup` with `{token}` → project id; POST `{host}/api/projects/{id}/builds` with header `x-lhci-token`; POST `{host}/api/projects/{id}/builds/{buildId}/runs` per route with the raw LHR, `representativeResult` (`category_<key>` scores), and URL. (`src/reporters/lhci.rs:69-180`)
- LHCI build metadata comes from `git rev-parse HEAD`, branch, last commit author/subject/date; falls back to `GITHUB_SHA`, `GITHUB_REF_NAME`, and placeholder values. (`src/reporters/lhci.rs:34-52`)
- LHCI output: logs the compare URL `{host}/app/projects/{id}/compare`. Routes without `report.json` (e.g. fast mode) are skipped with a warning. (`src/reporters/lhci.rs:117-123`, `src/reporters/lhci.rs:182-183`)
- LHCI: `lhciHost`, `lhciBuildToken`, `lhciAuth` also accepted in config under `ci`. (`src/config.rs:215-217`, `src/config.rs:354-358`)
- Lighthouse CI assertions (LHCI `assert` presets/rules): not implemented; budgets are the only gating. (grep of `src/` for assertion)
- Batch mode: `--ci` or `--build-static`; no HTTP server starts. (`src/main.rs:214`, `src/main.rs:387-390`)
- Static build: `--build-static` writes `<output>/client/index.html` with the payload injected and `__unlighthouse_static = true`, and copies embedded client assets that are not already on disk. (`src/server/mod.rs:414-471`, `src/main.rs:474-480`)
- CI with no routes: warns "No routes matched filters or were discovered" and exits 0. (`src/main.rs:428-431`)

## Reports

- Written only when `--reporter` is set (default `none`). Files go to `<output-path>/` (not per host). (`src/reporters/mod.rs:23-67`, `src/config.rs:11-12`)
- Reporter names accepted (case-sensitive): `json` / `jsonSimple` / `json-simple`; `jsonExpanded` / `json-expanded`; `csv` / `csvSimple` / `csv-simple`; `csvExpanded` / `csv-expanded`; `markdown` / `md`; `lhci` / `lhciServer` / `lhci-server`; `none` / `false`. `lighthouseServer` (used by the Node docs) is rejected. (`src/config.rs:21-34`)
- Output files: `report.json` (jsonSimple), `report-expanded.json` (jsonExpanded), `report.csv` (csvSimple), `report-expanded.csv` (csvExpanded), `report.md` (markdown). (`src/reporters/mod.rs:43-61`)
- Routes are sorted by path before writing. (`src/reporters/mod.rs:40-41`)
- JSON simple: array of `{ path, score, categories{key: score}, status_code, redirect_to, vitals_score, lcp, cls, fcp, ttfb, tbt }`; snake_case keys; `score` is Lighthouse else vitals (0..1); empty `categories` and null fields omitted. (`src/reporters/json.rs:9-43`, `src/reporters/json.rs:45-89`)
- JSON expanded: the full serialized `RouteReport` array (camelCase): `reportId`, `route{id,path,url,definition{name,path}}`, `artifactPath`, `artifactUrl`, `tasks{inspectHtmlTask,runLighthouseTask}`, `report{score,categories,audits}`, `seo{title,description,internalLinks,externalLinks,htmlSize,statusCode,redirectTo,canonicalUrl}`, `webVitals{fcp,lcp,cls,ttfb,tbt,score}`. (`src/reporters/json.rs:92-94`, `src/types.rs:169-186`, `src/types.rs:56-81`)
- CSV simple: header `URL,Score,<category titles>`; the URL column holds the route path, not the full URL; category columns from the first report that has categories, sorted; scores are integers 0..100. (`src/reporters/csv.rs:10-66`, `src/reporters/csv.rs:22`, `src/reporters/csv.rs:31`)
- CSV expanded: adds `Status,Redirect,Title,Description,Canonical,HTML-Bytes,Internal-Links,External-Links,FCP-ms,LCP-ms,CLS,TTFB-ms,TBT-ms`. CLS is 3 decimals, times are integers. (`src/reporters/csv.rs:70-213`)
- Category title conversion: `bestPractices` → `BEST-PRACTICES`. (`src/reporters/csv.rs:215-227`)
- Markdown: title `# Unlighthouse Report`, a summary line with routes scanned and average score (0..100), then a table. Fast-only runs get a vitals table (Path, Score, FCP ms, LCP ms, CLS, TTFB ms, TBT ms, optional Status). Otherwise a Lighthouse table (Path, Score, Performance, Accessibility, Best Practices, SEO, PWA, optional Status). Status cell adds redirect target with `→`. (`src/reporters/markdown.rs:4-140`)
- LHCI: see Budgets and CI. (`src/reporters/lhci.rs`)
- No SARIF, HTML report, or per-route file export exists in the Rust code. The docs page claims SARIF v2.1.0; the code has none. (`docs/index.html:397`, grep of `src/` for sarif)
- Per-route artifacts on disk (not a reporter): `report.json`, `lighthouse.html`, `screenshot.jpeg`, `full-screenshot.jpeg` under `<output>/<hostname>/<routeId>/`. Written by the Node worker. (`lighthouse.mjs:161-176`, `src/queue/worker.rs:188`)

## HTTP server and dashboard

- Bind: `--host` (default `localhost`), `--port` (default 5678). If busy, tries up to 10 more ports (11 attempts total). (`src/main.rs:86-91`, `src/main.rs:219-258`)
- Not started in batch mode (`--ci`/`--build-static`) or MCP mode (`--mcp`). (`src/main.rs:219`, `src/main.rs:393-396`)
- Router prefix: whole app nested under `routerPrefix` config key when set. (`src/server/mod.rs:401-406`)
- CORS: any origin, any method, any header. (`src/server/mod.rs:367-370`)
- Compression: `CompressionLayer::new()` (gzip/brotli/etc. via tower-http `compression-full`). (`src/server/mod.rs:398`, `Cargo.toml:79`)
- Security headers on every response: HSTS (`max-age=31536000; includeSubDomains; preload`), COOP `same-origin`, `X-Frame-Options: SAMEORIGIN`, `X-Content-Type-Options: nosniff`, and a CSP. (`src/server/mod.rs:268-293`)
- Cache-Control: `/assets/`, `/fonts/` → immutable 1 year; `.js .css .svg .ico .woff2`, `/`, `/index.html` → 1 hour. (`src/server/mod.rs:296-309`)
- Endpoints (method and path; 14 explicit routes):
  1. `GET /api/reports`: completed-inspection route reports (array of RouteReport). (`src/server/mod.rs:337`, `src/server/api.rs:193-202`)
  2. `GET /api/scan-meta`: `ScanMeta` snapshot. (`src/server/mod.rs:338`, `src/server/api.rs:312-315`)
  3. `GET /api/budgets`: budget evaluation JSON. (`src/server/mod.rs:339`, `src/server/api.rs:637-640`)
  4. `POST /api/reports/enqueue`: body `{url?, path?}`; queues the route; 200 `{queued, route}` or 400 `{error}`. (`src/server/mod.rs:340`, `src/server/api.rs:553-567`)
  5. `POST /api/reports/rescan`: clears all reports, deletes cached `report.json`, re-queues everything; 200. (`src/server/mod.rs:341`, `src/server/api.rs:317-339`)
  6. `POST /api/reports/:id/rescan`: re-queues one report by route id; 200 or 404. (`src/server/mod.rs:342`, `src/server/api.rs:341-359`)
  7. `GET /api/crux/*site`: proxies the Chrome UX Report History API with `crux_api_token`; returns normalised `{dates, cls, lcp, inp}` or `{exists:false}`; no token → `{exists:false}`. Trailing `/history` stripped. (`src/server/mod.rs:343`, `src/server/api.rs:361-417`, `src/server/api.rs:71-191`)
  8. `GET /api/runs`: last 50 runs for the configured site. (`src/server/mod.rs:345`, `src/server/api.rs:421-433`)
  9. `GET /api/runs/:run_id/scores`: per-route scores for one run. (`src/server/mod.rs:346`, `src/server/api.rs:435-450`)
  10. `GET /api/history/route?path=...`: trend for one path; 400 if `path` missing. (`src/server/mod.rs:347`, `src/server/api.rs:452-478`)
  11. `GET /api/ws`: WebSocket upgrade. On connect, sends a `task-complete` event for every current report, then streams events. (`src/server/mod.rs:349`, `src/server/websocket.rs:17-65`)
  12. `GET /`: `index.html` with `window.__unlighthouse_payload` injected (reports, scanMeta, options, columns). (`src/server/mod.rs:355`, `src/server/mod.rs:162-228`)
  13. `GET /index.html`: same handler as `/`. (`src/server/mod.rs:356`)
  14. `GET /favicon.ico`: `<output>/client/assets/logo.svg`, else embedded copy. (`src/server/mod.rs:357`, `src/server/mod.rs:230-266`)
- Static fallback (not counted above): `ServeDir` on `<output>/client/`, then `ServeDir` on `<output>/` for per-route artifacts, then embedded assets. (`src/server/mod.rs:390-396`, `src/server/mod.rs:364-388`)
- Dashboard HTML: `<output>/client/index.html` if present on disk, otherwise the embedded copy; if neither, a 404 text with build instructions. (`src/server/mod.rs:163-190`)
- Payload fields: `appName` ("UnLighthouse-RS"), `version` ("0.0.1", hard-coded; Cargo is 0.1.0), `options{site, websocketUrl, apiUrl, routerPrefix, lighthouseOptions, scanner{dynamicSampling, throttle, device}, client{groupRoutesKey, columns}}`, `reports`, `scanMeta`. (`src/server/mod.rs:120-160`, `src/server/mod.rs:197-203`, `Cargo.toml:3`)
- `apiUrl` and `websocketUrl` are built from host and port and omit the router prefix, though the router nests everything under it. (`src/server/mod.rs:125-126`, `src/server/mod.rs:402-405`)
- Payload column definitions are hard-coded (overview, performance, accessibility, best-practices, seo). (`src/server/mod.rs:84-117`)
- CSP: `default-src 'self'`, allows inline script/style, `connect-src` to ws/wss and localhost/127.0.0.1 and `https://api.iconify.design`. (`src/server/mod.rs:225`, `src/server/mod.rs:292`)
- WebSocket events (kebab-case, `{event, data}`): `task-added`, `task-started`, `task-complete` (carries full RouteReport), `scan-meta-update` (carries ScanMeta). (`src/types.rs:223-232`, `src/queue/worker.rs:84-151`, `src/server/api.rs:483-513`)
- WebSocket broadcast channel: capacity 1024; lagged clients log a warning and drop messages. (`src/server/mod.rs:62`, `src/server/websocket.rs:44-55`)
- Clients' messages are read and ignored. (`src/server/websocket.rs:60-62`)
- Live progress: every route state change and scan meta is broadcast; the dashboard receives the updated `monitor` stats. (`src/server/api.rs:483-513`)
- MCP server is stdio JSON-RPC, not HTTP (see CLI and MCP below). (`src/server/mcp.rs:6-31`)

## CLI and configuration

Flags (clap struct `Cli`, `src/main.rs:22-156`). 30 user flags; clap adds `-h/--help` and `-V/--version` (32 total).

- `--site <SITE>`: site to audit; env `UNLIGHTHOUSE_SITE`; default none (required). (`src/main.rs:29-31`)
- `--output-path <OUTPUT_PATH>`: default `.unlighthouse`. (`src/main.rs:33-35`, `src/config.rs:273`)
- `-d, --debug`: debug log level (`debug,html5ever=error`), else `info,html5ever=error`; `RUST_LOG` overrides. (`src/main.rs:37-39`, `src/main.rs:163-174`)
- `--no-cache`: disable cached `report.json` reuse. Default cache on. (`src/main.rs:41-43`, `src/config.rs:276`)
- `-c, --config <FILE>`: config file; default search `unlighthouse.config.toml` then `unlighthouse.config.json` in the working directory. (`src/main.rs:45-47`, `src/config.rs:399-407`)
- `--device <DEVICE>`: `mobile` or `desktop`; default `mobile`. (`src/main.rs:49-51`, `src/config.rs:196`)
- `--samples <N>`: Lighthouse runs per route; default 1; full mode only. (`src/main.rs:53-55`, `src/config.rs:194`)
- `--throttle`: simulated throttling in Lighthouse; default off. (`src/main.rs:57-59`, `src/config.rs:195`)
- `--max-routes <N>`: default 200 (config default; CLI has no default). (`src/main.rs:61-63`, `src/config.rs:189`)
- `--reporter <REPORTER>`: see Reports; default `none`. (`src/main.rs:65-67`, `src/config.rs:11-12`)
- `--build-static`: export static dashboard (batch mode); default off. (`src/main.rs:69-71`)
- `--budget <BUDGET>`: f64 global average threshold; no range check. (`src/main.rs:73-75`)
- `--workers <N>`: concurrent Lighthouse workers; default `max(1, num_cpus/2)`. (`src/main.rs:77-79`, `src/config.rs:283-284`)
- `--ci`: batch mode, no server. (`src/main.rs:81-83`)
- `--port <PORT>`: default 5678. (`src/main.rs:85-87`)
- `--host <HOST>`: default `localhost`. (`src/main.rs:89-91`)
- `--lighthouse-process-path <PATH>`: Lighthouse worker script or binary; default none (empty). (`src/main.rs:93-95`, `src/config.rs:281`)
- `--include <PATHS>`: comma-separated patterns. (`src/main.rs:97-99`)
- `--exclude <PATHS>`: comma-separated patterns. (`src/main.rs:101-103`)
- `--skip-javascript`: passed to Lighthouse only (`disableJavascript`); default off. (`src/main.rs:105-107`, `lighthouse.mjs:132`)
- `--warmup`: navigate before Lighthouse; default off. (`src/main.rs:109-111`)
- `--block-assets`: block png/jpg/jpeg/gif/svg/woff/woff2/ttf in Lighthouse; default off. (`src/main.rs:113-115`, `lighthouse.mjs:133-135`)
- `--browser <BROWSER>`: `reqwest` (default), `headless_chrome`, `chromiumoxide`. (`src/main.rs:117-123`)
- `--mcp`: MCP JSON-RPC server over stdio. (`src/main.rs:125-127`)
- `--lhci-host <URL>`, `--lhci-build-token <TOKEN>`, `--lhci-auth <USER:PASS>`: LHCI upload settings. (`src/main.rs:129-139`)
- `--crux-api-token <KEY>`: env `CRUX_API_TOKEN`; no default. (`src/main.rs:141-144`)
- `--mode <MODE>`: `full` (default) or `fast`. (`src/main.rs:146-151`)
- `--purge-runs-older-than-days <N>`: default 30. (`src/main.rs:153-155`)

Config file keys (TOML or JSON; `camelCase`; unknown keys silently ignored). Top level (22): `site`, `outputPath` (`.unlighthouse`), `debug` (parsed, never read), `cache` (true), `routerPrefix` (""), `apiPrefix` (`/api/`, parsed, never read), `port` (5678), `host` (localhost), `lighthouseProcessPath` (""), `workers`, `auth{username,password}`, `cookies[{name,value,domain,path}]`, `localStorage`, `sessionStorage`, `extraHeaders`, `userAgent`, `cruxApiToken`, `mode` (`full`), `budgets[...]`, `purgeRunsOlderThanDays` (30), `scanner{...}`, `ci{...}`. (`src/config.rs:238-267`, `src/config.rs:304-329`, `src/config.rs:150-167`, `src/config.rs:228-234`)
- `scanner` (13 keys): `maxRoutes` (200), `crawler` (true), `sitemap` (true), `robotsTxt` (true), `dynamicSampling` (5), `samples` (1), `throttle` (false), `device` (mobile), `skipJavascript` (false), `warmup` (false), `blockAssets` (false), `exclude` ([]), `include` ([]). (`src/config.rs:168-204`, `src/config.rs:332-347`)
- `ci` (7 keys): `budget` (none), `buildStatic` (false), `reporter` (none), `enabled` (false), `lhciHost`, `lhciBuildToken`, `lhciAuth`. (`src/config.rs:208-218`, `src/config.rs:349-359`)
- `budgets[]` (6 keys): `path` (required glob), `score`, `performance`, `accessibility`, `bestPractices`, `seo`. (`src/config.rs:85-101`)
- Config loading order: file (if found), then CLI overrides. A `-c` path that does not exist is silently ignored. (`src/config.rs:396-432`)
- Config file with snake_case keys (as in the README example, e.g. `lighthouse_process_path`, `max_routes`, `dynamic_sampling`) is silently ignored, because keys must be camelCase. (`src/config.rs:304-306`, `README.md:184-206`)
- File-only settings: `budgets`, `cookies`, `auth`, `localStorage`, `sessionStorage`, `extraHeaders`, `userAgent`, `scanner.crawler`, `scanner.sitemap`, `scanner.robotsTxt`, `scanner.dynamicSampling`, `routerPrefix`, `apiPrefix`, `workers` (no CLI flag for these). (`src/config.rs:437-530`)
- Environment variables read: `UNLIGHTHOUSE_SITE`, `CRUX_API_TOKEN`, and `RUST_LOG` (tracing filter). (`src/main.rs:30`, `src/main.rs:143`, `src/main.rs:170-171`)
- Output path guard: absolute paths under `/sys`, `/proc`, `/dev`, `/etc` are refused. (`src/main.rs:266-275`)

## MCP server

- Started with `--mcp`; reads one JSON-RPC message per line from stdin, writes one response line per request. Lines that are not JSON are skipped silently. (`src/server/mcp.rs:6-31`)
- Methods: `initialize` (returns `protocolVersion` 2024-11-05, serverInfo `unlighthouse-rs` 0.1.0, and tool schemas under `capabilities.tools`), `tools/list`, `tools/call`; anything else → `-32601 Method not found`. (`src/server/mcp.rs:34-42`, `src/server/mcp.rs:384-389`)
- Tools (9): `list_reports`, `get_report_details`, `list_runs` (default limit 10), `get_run_scores`, `get_route_history`, `rescan_route`, `rescan_all`, `audit_url`, `check_budgets`. (`src/server/mcp.rs:45-208`)
- `list_reports` score is Lighthouse only (0 when absent). (`src/server/mcp.rs:217-222`)
- `rescan_route` matches the first route with that path; `audit_url` accepts `url` or `path`, rejects cross-origin with `-32602`. (`src/server/mcp.rs:292-329`, `src/server/mcp.rs:350-368`)

## Capability list

1. Scans the site given by `--site` (or `UNLIGHTHOUSE_SITE`) and requires it (`src/main.rs:210-212`).
2. Loads config from a TOML or JSON file, auto-discovered in the working directory or given with `-c` (`src/config.rs:396-432`).
3. Applies CLI flags over file config (CLI wins) (`src/config.rs:428-430`).
4. Reads robots.txt and honours its Disallow/Allow rules for `*`, googlebot and unlighthouse groups (`src/discovery/routes.rs:141-157`, `src/discovery/robots_txt.rs:190-204`).
5. Lists sitemap URLs from robots.txt `Sitemap:` lines or `/sitemap.xml` (`src/discovery/routes.rs:162-168`).
6. Parses sitemap indexes recursively to depth 5 (`src/discovery/sitemap.rs:20-23`, `src/discovery/sitemap.rs:170-180`).
7. Reads gzip-compressed sitemaps (.xml.gz and .txt.gz) (`src/discovery/sitemap.rs:53-63`).
8. Reads plain-text sitemaps (one URL per line) (`src/discovery/sitemap.rs:68-84`).
9. Drops sitemap URLs from other origins and reports how many (`src/discovery/sitemap.rs:226-233`).
10. Crawls internal HTML links from each audited page (`src/queue/worker.rs:98-139`).
11. Logs that the crawler is disabled when a sitemap has 50+ URLs, but link crawling continues in practice (`src/discovery/routes.rs:181-185`, `src/queue/worker.rs:98`).
12. Filters routes with include patterns (prefix, glob, or regex) (`src/discovery/routes.rs:44-82`).
13. Filters routes with exclude patterns (prefix, glob, or regex) (`src/discovery/routes.rs:44-60`).
14. Treats `/.../` or `^`-prefixed patterns as regular expressions (`src/discovery/routes.rs:66-76`).
15. Skips non-HTML URLs by extension (`src/util.rs:47-63`).
16. Normalises URLs: strips fragments, adds trailing slash to the root (`src/discovery/routes.rs:13-40`).
17. Identifies each route by an 8-character MD5 prefix of its URL (`src/util.rs:3-7`).
18. Groups similar routes by their first two path segments, collapsing numeric or date-like second segments to the first segment (`src/discovery/routes.rs:269-286`).
19. Samples N routes per group, keeping the first N sorted by path (default N = 5) (`src/discovery/routes.rs:224-248`).
20. Caps the route count at `max_routes` (default 200) (`src/discovery/routes.rs:250-256`).
21. Inspects each page over HTTP with reqwest for title, description, canonical, status, redirect, link counts and HTML size (`src/queue/browser.rs:20-120`).
22. Inspects pages in headless Chrome for the same fields (`src/queue/browser.rs:344-449`).
23. Inspects pages in chromiumoxide Chrome (needs the non-default feature) (`src/queue/browser.rs:456-537`).
24. Falls back from chromiumoxide to headless_chrome when the feature is not built (`src/queue/browser.rs:859-862`).
25. Sends a custom User-Agent to every request and browser (`src/queue/browser.rs:748-751`, `src/discovery/routes.rs:90-93`).
26. Sends extra HTTP headers to every request and browser (`src/discovery/routes.rs:95-105`, `src/queue/browser.rs:756-762`).
27. Sends HTTP basic auth to every request and browser (`src/discovery/routes.rs:118-125`, `src/queue/browser.rs:764-770`).
28. Sends cookies to every request and browser (`src/discovery/routes.rs:106-117`, `src/queue/browser.rs:776-795`).
29. Injects localStorage and sessionStorage before page load in Chrome-based backends and Lighthouse (`src/queue/browser.rs:412-435`, `lighthouse.mjs:79-90`).
30. Runs a Lighthouse audit per route through a Node worker (`src/queue/worker.rs:186-310`, `lighthouse.mjs:105-183`).
31. Keeps a pool of persistent Lighthouse Node workers (`src/queue/pool.rs:135-170`).
32. Restarts a failed persistent Lighthouse worker and retries the audit once (`src/queue/pool.rs:122-131`).
33. Runs Lighthouse one process per audit when no pool is available (`src/queue/worker.rs:374-434`).
34. Runs Lighthouse multiple times per route and keeps the median score (`src/queue/worker.rs:213-289`, `src/queue/worker.rs:355-369`).
35. Reuses an existing per-route `report.json` instead of re-running Lighthouse (`src/queue/worker.rs:188-208`).
36. Disables report reuse with `--no-cache` (`src/main.rs:41-43`, `src/config.rs:505`).
37. Sets device emulation to mobile or desktop for Lighthouse (`src/main.rs:49-51`, `lighthouse.mjs:125-127`).
38. Applies simulated network and CPU throttling in Lighthouse on request (`src/main.rs:57-59`, `lighthouse.mjs:128-131`).
39. Skips JavaScript during Lighthouse audits on request (`src/main.rs:105-107`, `lighthouse.mjs:132`).
40. Blocks image and font requests during Lighthouse audits on request (`src/main.rs:113-115`, `lighthouse.mjs:133-135`).
41. Navigates to each page before the Lighthouse audit on request (`src/main.rs:109-111`, `lighthouse.mjs:141-154`).
42. Measures Web Vitals (FCP, LCP, CLS, TTFB, TBT) in Chrome without Lighthouse (`--mode fast`) (`src/queue/browser.rs:204-237`, `src/queue/worker.rs:161-174`).
43. Computes a composite 0-100 Web Vitals score from weighted per-metric scores (`src/queue/browser.rs:253-278`).
44. Marks routes as ignored in fast mode when using the reqwest backend (`src/queue/worker.rs:175-180`).
45. Stores per-route scores in a SQLite database per output directory (`src/db.rs:24-57`, `src/db.rs:195-243`).
46. Records every scan run, its mode, start and finish time, and route count (`src/db.rs:156-188`).
47. Deletes runs older than N days at startup (default 30) (`src/main.rs:310-316`, `src/db.rs:143-152`).
48. Lists the last 50 runs for the configured site (`src/server/api.rs:421-433`).
49. Lists per-route scores for one historical run (`src/server/api.rs:435-450`).
50. Shows score trend over finished runs for one route path (`src/server/api.rs:452-478`).
51. Proxies Chrome UX Report history for the site when a CrUX token is set (`src/server/api.rs:361-417`).
52. Serves the Vue dashboard over HTTP with the scan payload injected (`src/server/mod.rs:162-228`).
53. Serves a standalone static dashboard export with `--build-static` (`src/server/mod.rs:414-471`).
54. Streams live scan events and progress over a WebSocket (`src/server/websocket.rs:17-65`, `src/server/api.rs:483-513`).
55. Reports live progress stats (done, total, pages per second, time remaining) (`src/server/api.rs:204-281`).
56. Adds a page to the queue on demand by path or same-origin URL (`/api/reports/enqueue`) (`src/server/api.rs:522-567`).
57. Re-queues one route with its cache cleared (`/api/reports/:id/rescan`) (`src/server/api.rs:341-359`).
58. Clears and re-queues all routes (`/api/reports/rescan`) (`src/server/api.rs:317-339`).
59. Evaluates global and per-route score budgets (`src/server/api.rs:569-635`, `src/main.rs:497-572`).
60. Exits with code 1 when the average score is below `--budget` (`src/main.rs:497-521`).
61. Exits with code 1 when a per-route budget is violated (`src/main.rs:524-572`).
62. Writes JSON reports, simple or expanded (`src/reporters/json.rs:45-94`).
63. Writes CSV reports, simple or expanded (`src/reporters/csv.rs:10-213`).
64. Writes Markdown reports, Lighthouse or vitals table (`src/reporters/markdown.rs:4-140`).
65. Uploads Lighthouse results to a Lighthouse CI server and prints the compare URL (`src/reporters/lhci.rs:20-184`).
66. Runs without an HTTP server in CI mode (`--ci`) (`src/main.rs:214`, `src/main.rs:387-390`).
67. Serves the dashboard on the next free port when the requested one is busy (up to 10 fallbacks) (`src/main.rs:219-258`).
68. Enforces an output path guard against system directories (`src/main.rs:266-275`).
69. Runs as an MCP JSON-RPC server over stdio with nine tools (`src/server/mcp.rs:6-31`, `src/server/mcp.rs:45-208`).
70. Serves the dashboard under a configurable URL prefix (`src/server/mod.rs:401-406`).
71. Sends CORS headers that allow any origin (`src/server/mod.rs:367-370`).
72. Compresses HTTP responses (`src/server/mod.rs:398`).
73. Sends security headers (HSTS, COOP, frame, nosniff, CSP) on every response (`src/server/mod.rs:268-293`).
74. Sets long cache lifetimes for hashed assets and short ones for entry points (`src/server/mod.rs:296-309`).
75. Serves per-route artifacts (Lighthouse HTML, screenshots) from the output directory (`src/server/mod.rs:390-396`).

## Numbers

- Capabilities (numbered list above): 75 items.
- CLI flags: 30 user-defined flags (`src/main.rs:28-156`); 32 including clap's `-h/--help` and `-V/--version`.
- HTTP endpoints: 14 explicit method+path routes (11 `/api/*` including `/api/ws`, plus `/`, `/index.html`, `/favicon.ico`) in `src/server/mod.rs:336-357`; static fallback not counted. Methods: 11 GET, 3 POST.
- Config file keys: 22 top-level keys, 13 `scanner` keys, 7 `ci` keys, 6 `budgets[]` keys, 2 `auth` keys, 4 `cookies[]` keys.
- MCP tools: 9. MCP methods: 3 (`initialize`, `tools/list`, `tools/call`).
- Reporter names accepted: 7 values (`json`, `jsonExpanded`, `csv`, `csvExpanded`, `markdown`, `lhci`, `none`) plus aliases (`jsonSimple`, `md`, `csvSimple`, `lhciServer`, `false`, etc.).
- Report output formats: 5 files (JSON simple/expanded, CSV simple/expanded, Markdown) plus LHCI upload.
