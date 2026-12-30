# scrapling-h2h

webfold against [Scrapling](https://github.com/D4Vinci/Scrapling) 0.5 (`scrapling[fetchers]`) on local fixtures.

The harness is Rust (fixture server, expected values, webfold arms, report); `scrapling_arm.py` is the Scrapling arm and the only Python, because Scrapling is a Python library.

Scrapling is a Python library: an lxml-based `Selector`, an HTTP `Fetcher` with browser TLS impersonation (curl_cffi), and a `StealthyFetcher` that drives Chromium through Patchright. webfold is a Rust engine with a CLI, an MCP server and a CDP server. Three jobs overlap; each is its own lane and each task asserts its content, so an arm that is fast because it did less shows up as a failure.

```
WEBFOLD_BIN=… SCRAPLING_PY=<python with scrapling[fetchers]> CHROME_BIN=<chromium> cargo run --release -- [--n 15] [--json out.json]
```

| lane | Scrapling | webfold |
|---|---|---|
| parse: 2,000-row table in memory, title + every row's first cell + link count | `Selector(html)` in a warm Python process | `webfold scrape file.html`, a process per document |
| fetch: HTTP GET of the same page, then the same extraction | `FetcherSession.get` (curl_cffi, impersonate chrome) | CDP server over one raw WebSocket: create target, navigate, one `Runtime.evaluate` for title, cells and link count, close target |
| dynamic: a page whose script builds 200 rows and fetches `/api/data` | `StealthyFetcher.fetch` on Chromium (`--no-sandbox`) | the same CDP session, polling until the page's title says it is ready (webfold's JS interpreter, no browser) |

**Run.** 2026-11-04, 15 repeats per lane, 4-core VM, Chromium `chromium-1194`, webfold with the transport write fix. 0 failed tasks in every lane (`results/scrapling-h2h-2026-11-04.json`).

| lane | Scrapling median / p95 (ms) | webfold median / p95 (ms) |
|---|---:|---:|
| parse | 8.4 / 13.3 | 7.2 / 9.0 |
| fetch | 9.3 / 10.3 | 12.0 / 14.1 |
| dynamic | 908 / 977 | 3.3 / 4.1 |

`python -c "import scrapling.parser"` alone costs about 120 ms, which is what one Scrapling CLI call pays before doing anything.

**Read it as.** On a page that needs JavaScript, webfold's interpreter answers in 3.3 ms where Scrapling's Chromium takes about 0.9 s (about 270×); that gap is the browser, not Scrapling's code. On a static page the two are close: Scrapling's in-process fetch plus parse is 9.3 ms, webfold's create-navigate-evaluate-close round trip is 12.0 ms (a 2,000-row page navigates in about 5 ms; target creation, the 2,000-cell read and target close make up the rest). Scrapling's adaptive element relocation, Cloudflare solving, spiders and MCP server are not exercised.

An earlier version of this lane drove webfold through the Python Playwright client and measured 108 ms for the fetch lane and 57 ms for the dynamic lane. Most of that was the client (about 5 ms per call) and a 40 ms stall in webfold's own HTTP requests (see `bench/cdp-latency`), not the engine's work.

**What the first runs found in webfold.** Driving it with Python Playwright (1.64) sends `eval_on_selector("a", "els => …")` with `isFunction` absent, and webfold returned `null` for every such call; and `locator("li:not(.x)")` matched nothing, because Playwright lifts `:not() :is() :where() :has()` out of the CSS text. Both are fixed with regression tests (`bench/tests/cdp_pw.rs`). The recorded client batteries use Node Playwright 1.61, which never sent either form. The request-write stall was found next, by timing the same navigation on a raw WebSocket.

**Limits.** `webfold scrape <url>` refuses loopback destinations by policy, so the URL lanes drive the CDP server instead, which is not the CLI path a user would run on a real site. The fixture server answers on keep-alive connections with `TCP_NODELAY`. One 78 KB fixture, one fixture server, no real sites, no anti-bot pages (the `StealthyFetcher` features are unused), and Scrapling's published parser benchmarks were not re-run.

**Current-source gate:** build from the checked-out revision with `cargo build --release --locked -p webfold --bin webfold` at the repository root. The Rust runner rejects a binary whose `doctor --json` version, Git HEAD or release profile differs from the checkout; it records the binary SHA-256. Requires Git and `sha256sum`. To re-run a historical commit, check out that commit and build it, not the latest downloadable release.
