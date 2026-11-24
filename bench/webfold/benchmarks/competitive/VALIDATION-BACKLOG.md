# Webfold validation backlog

Evidence cut: 2026-09-15 Australia/Hobart. This is a status and next-test
ledger only. It does not run builds, install dependencies, make live loads, or
rewrite the retained raw evidence. `MEASURED` means the operation has a saved
result; `RECIPE` means a command or source contract exists without a run;
`UNMEASURED` means the property has no evidence in this programme.

## What is already tested

| Area | Recorded evidence | What it proves | Open boundary |
|---|---|---|---|
| T2 local HTTP | Crawl4AI report: 250/250 per arm, five paired blocks, marker checks 250/250; Webfold median 90.55 bench/docs/s versus Crawl4AI 8.19 bench/docs/s | Directional matched local-HTTP throughput observation | Marker smoke quality, browser process-tree RSS, cost, independent-gold quality and paired interval gate remain open |
| T1 saved HTML component | 25 warm conversions per arm; Webfold 15,475 ns median versus pinned Firecrawl converter 521,299 ns | Directional component timing on identical saved bytes | Not Firecrawl full API/crawl; independent content gold, startup/orchestration, whole-stack resources and cost unmeasured |
| T5 saved SERP parser | OpenSERP six parser packages pass; Webfold exact normalized parity 19/19 | Bounded field/classification conformance to public regression oracle | Public regression fixtures are not unseen holdout; broad captcha marker can false-positive; timing and live relevance/freshness unmeasured |
| Maxun core T3 | Five cold Maxun-core runs returned one expected `Page 2` status; median 6.08 s, max 6.49 s | Status-only core workflow conformance | Full app stack, complete record extraction, IDs, browser process tree, cost and independent gold unmeasured |
| Webfold Maxun-shaped workflow | Five local runs returned one expected `Page 2` status; median 7.92 ms, p95 15.92 ms | Webfold workflow contract can reach the fixture's status field | The earlier generic headless output was `Page 1`; `.record` ID checks failed/were absent; no general dynamic or Maxun parity |
| Steel T3/T8 | Five cold and five warm exact local workflow runs; scrape/screenshot/PDF quick actions HTTP 200 | Bounded Steel browser/API contract observations | Server startup, full process tree, independent dynamic quality, cost and equivalent Webfold quick actions unmeasured; no all-front result |
| W1 demo | Five saved public HTML pages; 12/12 named checks each arm; retained resources | Conversion smoke and timing boundary | Sparse checks are not extraction quality; local converter is not Firecrawl full stack |
| W2 demo | Three public static URLs, three repeats; 9/9 usable checks per client | Client-observed local versus configured remote smoke | Cache/queue/provider configuration and cost are confounded; not parity |
| W3 demo | Loopback supplier fixture typed metadata/content/link checks | Basic response envelope and link handling | Not general structured extraction |
| W4 demo | Google/Bing fetched-unvalidated, DuckDuckGo challenge-like block; optional SearXNG unconfigured | Outcome classification stays visible | No ranking, relevance, freshness or broad engine quality |
| W5 demo | Three complete responses from bounded Common Crawl prefix converted with bytes/resources | Archive range/WARC wiring | Three records do not establish corpus quality or archive-scale throughput |
| W6 demo | Wayback availability HTTP 429 before Webfold; latest owned Heritrix loopback capture expected pages 4/4 | Separate archive failure and crawler lifecycle evidence | No Wayback replay; no Heritrix throughput; Webfold conversion separate |
| W7 demo | Source stopped before three local index queries; expected URLs returned | Local index remains queryable after source stop | No MemoryFold/IotaDB integration or durability/recovery claim |

Raw references are the competitive reports under `benchmarks/competitive/*/raw`
and the latest demo results under the checkout named in
[RECORDING-STATUS.md](../../../competitive/RECORDING-STATUS.md). The aggregate `RESULTS.md` remains
owned by the root agent.

## Recorded failures and caveats

The canonical failure details are in
[FAILURE-LEDGER.json](FAILURE-LEDGER.json). The material boundaries are:

- The standalone `/home/ctown/projects/webfold` build is recorded blocked by missing ruler modules.
- The demo binaries came from a dirty Fold checkout with local dependency changes, including the ruler stub/patch; their hashes are known, but they are not clean release-upstream artifacts.
- p1 Bedrock `htmlfold` is blocked by `ENOSPC`; no PDF timing or visual result exists.
- Wayback availability returned HTTP 429 with no `Retry-After`; the request stopped before Webfold and was not retried.
- Heritrix retained inotify and Berkeley DB disk-space failures before the latest bounded loopback capture; no crawler-performance result exists.
- The full suite hung at `scrape_options::tests::test_plain_text_basic`; Ctrl-C interrupted it. That is not a passing full-suite result, and no retained raw command output currently exists.
- Maxun/Webfold dynamic checks asserted only the single `Page 2` status. The generic Webfold headless artifact says `Page 1`; `.record` IDs were not successfully checked. Do not call this general dynamic parity.
- The OpenSERP 19-case corpus is public regression data. The broad captcha marker can classify ordinary content falsely; this was not tested as an adversarial classifier or live engine.

## Robustness and stability backlog

This section preserves the initial backlog. Later bounded load results are
recorded in [robustness/RESULT-20260915.md](../../../competitive/robustness/RESULT-20260915.md);
those results do not close all rows below. Each row needs a fixed
fixture, command/binary hash, timeout policy, resource boundary, raw output and
failure denominator before it can be marked measured.

| ID | Test still needed | Minimum acceptance evidence |
|---|---|---|
| R1 | Malformed HTML/UTF-8/JSON/WARC/SERP/sitemap/workflow inputs | Explicit bounded error/classification, no panic, no false-success record |
| R2 | Per-request and whole-job timeout | Stage, elapsed deadline, exit status, child/task cleanup and no orphan process |
| R3 | 429/5xx/connection retry storm | Request count, backoff, retry cap, Retry-After behavior, terminal classification and no amplification |
| R4 | Concurrent tenant/session isolation | Cookies, DOM, headers, extracted records and output paths cannot cross jobs |
| R5 | Cancellation | Cancel fetch, browser, WARC, batch and MCP work; terminal cancellation result and cleanup |
| R6 | Restart/recovery | Interrupted index/WARC/job restart, duplicate handling, partial-success state and recovery evidence |
| R7 | Soak | Fixed duration/volume with latency percentiles, error rate, RSS, file descriptors and disk growth |
| R8 | CPU/memory/disk/file-descriptor limits | Explicit resource errors before host exhaustion; output remains inspectable |
| R9 | OOM/oversized page/WARC/queue | Bounded memory or explicit failure, no silent truncation, retained diagnostics |
| R10 | MCP JSON-RPC/CDP protocol stress | Fragmented, malformed, oversized and concurrent messages return protocol errors while server stays live |
| R11 | k6 load profile | Script, exact endpoint, VUs/rate/duration, thresholds, raw summary, system resources and binary hash |

The repository now contains a k6 bootstrap, workload script and runner under
`robustness/load/`. The dated report records steady-profile passes and overload
failures. Raw result directories referenced there are not tracked in this
checkout, so their absence must be resolved before independent replay/audit.

## Fair peer extensions

These peers are applicable to specific jobs; each remains `UNMEASURED` until a
matched run uses the same fixture bytes/URLs, output contract, timeout policy,
browser/runtime version and whole-stack resource accounting.

| Peer | Applicable task | Required next comparison |
|---|---|---|
| [Scrapy](https://docs.scrapy.org/en/latest/intro/overview.html) | T1/T2/T4/T7 raw crawl and selector extraction | CSS/XPath extraction against independent gold, redirects/errors/dedupe, cold/warm crawl and resource rows |
| [Crawlee](https://crawlee.dev/) | T2/T3/T4/T7 HTTP/browser crawl | Cheerio/Playwright strata, queue/retry behavior, exact final-state and record checks |
| [Colly](https://github.com/gocolly/colly) | T1/T2/T7 Go HTTP crawl | Same raw local corpus and selector contract; JS track must use an explicitly named browser adapter |
| [trafilatura](https://trafilatura.readthedocs.io/en/latest/) | T1 main-content extraction | Independent article/document gold with precision/recall, structure and metadata checks |
| [selectolax](https://github.com/rushter/selectolax) | T1/T4 parser and CSS selection component | Same saved HTML selectors and structured field gold; parser-only timing |
| [Playwright](https://playwright.dev/docs/intro) | T3/T8 browser actions, isolation and screenshots | Same local dynamic fixture, cold/persistent sessions, readiness, final DOM/IDs, process-tree RSS |
| [Puppeteer](https://pptr.dev/guides/getting-started) | T3/T8 browser actions and PDF/page workflows | Same browser fixture and output checks; startup and persistent-session strata |
| [Lightpanda](https://lightpanda.io/docs/) | T3/T8 headless DOM/CDP browser | Same workflow/DOM contract, browser/version disclosure, rendering limitations and full-stack memory |
| [Heritrix](https://heritrix.readthedocs.io/en/latest/) | Archive crawl, WARC and recovery | Separate archive lane: crawl completion, WARC bytes/records, restart/checkpoint, then independent Webfold conversion |
| [Wayback Machine](https://archive.org/help/wayback_api.php) | Historical availability/replay | Use a retained capture or a later allowed request; separate API rate-limit outcomes from replay timing |
| [Common Crawl](https://commoncrawl.org/get-started) | Public WARC/index retrieval | Freeze index/object/range, record transfer/decode/selection, then compare conversion only on retained bytes |
| [WeasyPrint](https://doc.courtbouillon.org/weasyprint/stable/api_reference.html) | HTML/CSS to PDF | Resume p1 only after Bedrock htmlfold binary exists; page/layout/link/image review plus resources |

## Priority order

1. Reproduce the full-suite hang with retained stdout/stderr and resolve the
   existing dynamic false-success/ID fixture boundary before publishing parity.
2. Finish the k6 harness on owned loopback fixtures for timeout, cancellation,
   isolation, restart and resource-limit evidence; keep rate and duration
   bounded.
3. Run independent-gold T1/T2/T3/T4 cases and whole-stack process-tree memory
   for the already measured peers.
4. Complete p2 PDF input, p3/p4 CDP negative/positive matrix, p5 sitemap, p6
   batch/streaming, p7 social, p8 proxy/service, p9 SEO/structured, and p10
   watch only with current launchers.
5. Add Scrapy, Crawlee, Colly, trafilatura, selectolax, Playwright/Puppeteer,
   Lightpanda, Heritrix/Wayback/Common Crawl and WeasyPrint in their applicable
   lanes. Preserve `UNMEASURED` when a prerequisite or quality gate is absent.
