# engine-h2h

Model-free engine head-to-head: webfold, Chrome, Moli and Lightpanda serving CDP on the same local fixtures.

```
WEBFOLD_BIN=… CHROME_BIN=… MOLI_BIN=… LIGHTPANDA_BIN=… cargo run --release -p webfold-engine-h2h -- [--repeats 3] [--warm 40] [--workers 8] [--per-worker 10] [--engines webfold,chrome,moli,lightpanda] [--json out.json]
```

Use `BLOOD_BIN=/absolute/path/to/blood-browser --engines webfold,chrome,moli,lightpanda,blood` to include Blood Browser (CDP launcher per https://bloodbrowser.context.dev/docs/cdp). An engine whose variable is unset is explicitly unavailable in JSON, not a successful zero-task run. The strict six-probe check refuses missing properties, and worker connection failures count all scheduled tasks. Old measurements are historical under their earlier harness revision. The harness is the Rust crate `bench/tests/harness/engine-h2h` (the earlier Python `run.py` was removed after the port reproduced its result; see that crate's README). The table under Result was measured with the Python client; the Rust client measures lower absolute times for every engine except webfold, so compare engines within one client.

**Task.** New target, navigate to `/app`, poll until the page's script has built 200 rows, fetched `/api/data`, run six small feature probes (timer, `localStorage`, `querySelectorAll` with `:nth-child`, `DOMParser`, JSON, regex) and set the title; read the result back; close the target. Each task asserts the rows, the fetched value and every probe, so an engine that is fast because it did less shows up as a failure.

**Measured per engine, on a fresh process, repeated and reported as medians.** Cold start (spawn to `/json/version` answering), first task, warm task median and p95 over sequential tasks, concurrent throughput (each worker has its own connection), resident memory and CPU time summed over the whole process tree after the run, and the number of failed tasks with the reason for each.

**Limits.** One shared VM, one fixture server, one page; ratios are meaningful, digits are not. The page contains a 60 ms timer, so no engine's task can finish faster than about 60 ms. Chrome is `chromium-1194` headless-new with `--no-sandbox`. Moli is run as `moli serve` (no layout); Lightpanda is the nightly build named below. Nothing here says anything about real sites, JavaScript-heavy pages, rendering fidelity or Lexbench scores; see `bench/docs/LEXBENCH-RESULTS.md` for correctness.

## Hosted and crawler H2H (separate lanes, not run by this local fixture harness)

| Lane | Candidates | Comparable outputs |
|---|---|---|
| Local CDP | Webfold, Chromium, Blood Browser, Lightpanda, Moli; add Firefox/Servo where a protocol adapter supports the same task | six exact probes, Lexbench, cold/first/p50/p95, successful throughput, RSS/CPU, binary size |
| Hosted CDP | Cloudflare Browser Run Chromium and Kitesurf, Browserbase, Kernel, Steel, Browserless, Bright Data | same owned public fixture, acquire/attach/task/close wall, correctness, limits, billed cost; remote RSS/CPU unknown unless supplied |
| Crawler | Cloudflare /crawl render=false and render=true, Crawl4AI, Firecrawl, Scrapling, Scrapy, Crawlee, Colly, Nutch, StormCrawler, Heritrix | same owned public frozen corpus, depth/limit/robots, cold and warm separately, completed page count, extraction fidelity, wall incl polling, network/bill |
| Extraction/search | Trafilatura, Readability, Mozilla, selectolax, Exa, Tavily, OpenSERP, Xerj | shared held-out data, accuracy/ranking, time-to-result, cost |
| Documents | AnyDoc, Docling, MarkItDown, Pandoc, Unstructured, PyMuPDF, pdfplumber, Poppler, Tesseract, MinerU, PaddleOCR | fidelity/format coverage, time, memory, failure count; separate OCR and native |
| Database and memory | DuckDB, ClickHouse, SQLite, PostgreSQL, Redis, Valkey, RocksDB, Quickwit, Meilisearch, Tantivy, Mem0, Graphiti, Supermemory | workload-matched query correctness, build/update/recovery, retrieval/answer quality separate |
| Wire/media/privacy/diff | serde_json, bincode, postcard, rkyv, zstd, Brotli; imgproxy, libvips, ImageMagick; Presidio, scrubadub; GumTree, OmniDiff, APTED, Git xdiff, imara-diff | equivalent output and operating mode, quality/correctness, cost, failures |

Cloudflare's local-loopback fixture cannot be reached by the hosted service. Use an expressly authorized public fixture copy, verify hashes, restrict origin and crawl scope; do not use third-party pages or secrets. See https://developers.cloudflare.com/browser-run/cdp/ and https://developers.cloudflare.com/browser-run/quick-actions/crawl-endpoint/ and https://developers.cloudflare.com/browser-run/pricing/. Cloudflare vendor benchmarks are references, not our results. Hosted calls require an authorized scoped token and usage budget; no call or deployment was made by this change.

## Result

Measured 2026-10-29, 3 repeats, 40 warm tasks, 8 workers × 10 tasks, 4-core shared VM (webfold at the commit that carries this file; Playwright chromium-1194; Moli 1.1.19; Lightpanda 1.1.0-nightly.11275).

| engine | cold start ms | first task ms | warm median ms | warm p95 ms | concurrent tasks/s | RSS MB | CPU s | failed tasks |
|---|---|---|---|---|---|---|---|---|
| webfold | 8 | 73 | 70.7 | 74.1 | 106.6 | 30 | 0.8 | 0 of 363 |
| chrome | 240 | 201 | 164.7 | 179.0 | 12.1 | 724 | 12.1 | 0 of 363 |
| moli | 7 | 149 | 137.9 | 146.3 | 32.1 | 88 | 6.7 | 0 of 363 |
| lightpanda | 23 | 115 | 113.9 | 119.9 | 65.1 | 31 | 1.4 | 0 of 363 |

Read it as: all four engines complete the task correctly; webfold's per-task time sits at the page's own 60 ms timer, Chrome pays for a full browser (about 24× the memory and 15× the CPU of webfold here), and the concurrency column mostly measures how little each engine serialises independent sessions. These are measurements of this fixture, not a claim about the engines in general.

## What the first runs found

The first runs against webfold failed or were slow, and each cause was an engine bug rather than a harness artefact:

* Every CDP reply waited about 40 ms for the client's delayed ACK (`TCP_NODELAY` was not set), so a task cost about 200 ms of which most was waiting. Fixed; the warm median fell from 196 ms to 71 ms.
* Page requests failed when an HTTP/1.1 server kept the connection alive: the transport pools connections process-wide, and a socket belongs to the I/O driver of the runtime that opened it, which differed per request. Page `fetch`, `XMLHttpRequest`, `EventSource` and navigation now share one runtime.
* Two connections running commands at once swapped each other's network context, so a page request on one failed as offline (`net::ERR_INTERNET_DISCONNECTED`) about one task in thirty. A command now takes the context slot for the length of its lend.
* Lightpanda failed 210 of 363 tasks when all eight workers shared one connection; with one connection per worker it passes, which is how the lane runs it.

**Current-source gate:** build from the checked-out revision with `cargo build --release --locked -p webfold --bin webfold` at the repository root. The Rust runner rejects a binary whose `doctor --json` version, Git HEAD or release profile differs from the checkout; it records the binary SHA-256. Requires Git and `sha256sum`. To re-run a historical commit, check out that commit and build it, not the latest downloadable release.
