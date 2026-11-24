# Verification run, 2026-11-03

Everything below was run on one shared 4-core VM, webfold at `19997ba` (branch `claude/totp-secrets`), superdocuments at `d193e15`, with the
commands named in each row. "Repeatable" means a clean checkout with the stated inputs reproduces the result; where it did, the first
run and the repeat agreed. Timings differed between runs by 15 to 100%: read ratios and pass counts, not milliseconds.

## Passed, and reproduced

| What | Result | Repeat of an earlier run? | Command |
|---|---|---|---|
| webfold library tests | 1,464 passed, 0 failed, 3 ignored | same | `cargo test --release --lib` |
| webfold full test suite | first run 2,288 passed, 85 failed, 7 ignored; after fixes **2,374 passed, 1 failed, 7 ignored** (see "Failing" below) | the first run repeated with the same 85 | `cargo test --release --no-fail-fast` |
| webfold `browser_acquisition_review` with a Chromium available | 26 of 26 | newly run (see below) | needs `/opt/google/chrome/chrome` (a `--no-sandbox` wrapper when root) |
| superdocuments library tests | 141 passed, 1 ignored | same | `cargo test --lib` |
| superdocuments OCR fallback test (Tesseract, needs `tesseract` and `pdftoppm`) | passed | same | `cargo test --lib pdf -- --ignored` |
| Lexbench, webfold, 1,928 attempts | 1,928 passed (1,740 scored protocol/driver, 64 of 188 workflow attempts tallied) | third full run, all 1,928 each time | `python3 -m runner.run run --engines webfold --score-mode independent ...` |
| `bench/tests/net-chaos` (WebSocket and EventSource under faultbox toxics) | 28 of 28 | same | `python3 bench/tests/net-chaos/run.py` |
| `bench/tests/a11y-live` (live accessibility audit vs seeded defects) | Chrome 8/8, webfold 8/8, engines agree on 6/6 fixtures; static audit 4/8 | same | `python3 bench/tests/a11y-live/run.py` |
| `bench/tests/cdp-coverage` | 242 of 640 Chrome commands answered; 98 vs 56 of 117 platform probes | byte-identical files | `probe.py`, `platform_probe.py` |
| `bench/tests/kernel-contract` | 14/14 on webfold and on Chrome | same | `bash bench/tests/kernel-contract/run.sh` |
| `bench/tests/login-mfa` | 8 of 8 | same | `bash bench/tests/login-mfa/run.sh` |
| `bench/tests/js-expr-parity` | Chrome 68/68, Moli 68/68, Lightpanda 68/68, **webfold 67/68** | same | `bash bench/tests/js-expr-parity/run.sh` |
| `bench/engine-h2h`, 3 repeats | 0 failed tasks of 363 for each of webfold, Chrome, Moli, Lightpanda | ordering held, numbers moved (below) | `python3 bench/engine-h2h/run.py` |
| WCXB, committed predictions re-scored with the benchmark's own `evaluate.py` | OK (F1 0.8146 and 0.8608, test) | same | `python3 -I bench/wcxb/verify.py <wcxb checkout>` |
| WCXB, fresh run of the current binary | test F1 0.8608, dev F1 0.8351 | matches the README (0.861, 0.835) | `run_webfold.py` + `evaluate.py` |
| `bench/competitive/contract_checks` workflow contracts | 13 cases, 0 failures, 1 documented unsupported | newly run | `run_workflow_contracts.py --webfold-bin ... --mcp-bin ...` |
| webfold CLI worked examples (`bench/docs/cli-examples.md`) | 11 of 11 offline examples run | newly run | `python3 bench/feature-smoke/run_cli_examples.py` |
| superdocuments-bench OCR harness | builds; 14 unit tests pass; 9 fixtures scored for the one target available (`tesseract-direct`, CER 0 to 0.027 on the clean ones) | newly run | `cargo test`, then the binary with `--fixtures fixtures` |
| MarathonDocBench lane, two documents, provisional text similarity | Tesseract 0.750 / 0.779, webfold 0.713 / 0.784, webfold as shipped 0.058 / 0.196 | identical to three decimals | `bench/marathondocbench/run.py` + `score_provisional.py` |
| faultbox `faultbox-core` integration tests | 7 of 7 after the proxy fix and a corrected bandwidth test | new | `cargo test -p faultbox-core --test integration` |

`engine-h2h` medians, run 1 then run 2 (warm task ms / concurrent tasks per s): webfold 70.7 / 106.6 then 76.6 / 75.4; Chrome 164.7 / 12.1 then 226.8 / 9.0; Moli 137.9 / 32.1 then 166.0 / 24.9; Lightpanda 113.9 / 65.1 then 122.4 / 56.0.
MarathonDocBench wall times roughly doubled between runs (Tesseract, `mp3lan_0105`: 298 s then 629 s) while the outputs and scores did not move.

## Failing, and why (webfold full suite)

The first full run had 85 failures. All but one are resolved (second full run: **2,374 passed, 1 failed, 7 ignored**; webfold commits `e388d36` to `a91d39d`). The breakdown, which the first version of this page left as "about 33 / about 14 / about 12, not triaged":

* **26 environmental** (22 needing a Chromium at `/opt/google/chrome/chrome`, 4 binding `[::1]`). Fixed in the product and the test: the browser is now found through `WEBFOLD_BROWSER`, `CHROME_BIN`, `PATH` or a Playwright cache, with `--no-sandbox` as root; the IPv6 listener is optional.
* **about 33 recorded client exchanges** (`bench/tests/fixtures/pw_wire.json`, real Playwright and Puppeteer traffic replayed against the server). Causes: the recording predated the doctype node (ids and `childNodeCount` shifted by one), Chrome's omission of `exceptionDetails` on success, and a retired stub handle for Puppeteer's bundle. Re-recorded with the real clients (31 operations, `compat/record_wire.mjs`); doing so found a real bug, Puppeteer `::-p-text()` failing because `Document.parentNode` was `undefined` instead of `null`.
* **about 26 others**: stale expectations checked against Chrome 141 (frame id equals target id; `Target.getTargets` lists the browser's initial page; `DOMSnapshot` colours as `rgb()`; hidden nodes absent from the full AX tree; an evaluation that opens a dialog answers only once the dialog is handled; classes, timers and `:has()` are supported now) and regressions after the interpreter rewrite, now fixed: `Runtime.addBinding`/`exposeFunction` bindings did not reach interpreted code, `navigator.language`/`languages`/`maxTouchPoints` and geolocation ignored the emulation, page handlers ran with script execution disabled, and a held object of another page was routed to that page instead of failing.
* **1 still failing, pre-existing**: `real_world_stress::test_massive_document_throughput_and_scaling` (5 MB extraction takes 217 to 314 ms against a 100 ms bound, measured again here; `bench/docs/DOD-REGISTER.md` already recorded it as failing and as "not established whether a regression"). Not fixed.

## Findings this run produced

* `webfold scrape <url> --json` prints Markdown, not one JSON object, so `bench/docs/cli-examples.md` example 1 fails (`--json` works for files). Not fixed.
* `getComputedStyle(document.body).display` is `inline` in webfold and `block` in Chrome (the one js-expr-parity difference). Not fixed.
* faultbox: the proxy forwarded nothing, so every echo test passed against it. Fixed in Ptyktos/faultbox#3 with a regression test that fails on the old code. The workspace-level `cargo test` also fails to build (`k8s-openapi` needs a Kubernetes version feature).
* `bench/competitive/README.md` names `bench/scripts/run_parsers.py`, which does not exist.
* superdocuments-bench's `tesseract-direct` target OCRs only page 1 (`-f 1 -l 1`), so it understates multi-page documents.

## Not repeatable from a clean checkout here

* **Seven of the eight webfold Rust harnesses do not build**: `document-h2h`, `document-vs-incumbents`, `document-throughput`, `document-cache-h2h`, `structured-h2h` and `serp-vs-openserp` pin a webfold revision whose `transport` dependency pulls `hashtrinity` from a private GitLab host (`gitlab.tas.twn.network`) that is not reachable; `ocr-vs-incumbents` uses `path =` dependencies under a developer's home directory. Their committed results (2026-09-24 to 2026-10-14) are therefore not reproduced and not contradicted. Only `calamine-h2h` builds (not run).
* The `serp-vs-openserp` / `competitive/openserp` lane needs the pinned third-party Go checkout and runs its tests; not run (it also overwrites committed evidence under `raw/`).

## Not run, and what was wrongly listed here

An earlier version listed Crawl4AI, Maxun, Steel and Firecrawl as not run. They were run on 2026-09-15 and are reported in `bench/competitive/RESULTS.md`; they were not *re-run* in this verification. The accurate status of every peer is in `bench/docs/BENCHMARK-CATALOG.md`. New in this update: Scrapling (`bench/scrapling-h2h`) and xerj (`bench/xerj-h2h`) were added and run.

Still not run: ptyktos-qa (private dependency pins, a transitive GPL-3.0 crate; large build), caretaker's QA gate against a real report, glossa, the spbench entry points, the official MPDocBench-Parse scorer (it executes unreviewed external code; the environment declined), the 16 other OCR-harness targets (they need servers or CLIs not installed), Firecrawl's full stack (blocked: restricted eval), NEEDLE (stub), DevDex (no API key), the k6 robustness lane, the docker chaos stack, tas-media-proxy, the WARC micro-benchmark, browser-use (only its CDP library `cdp-use` is exercised), and every search, social, index, news-crawl and MCP tool that needs the live network.

## Feature index

`feature-matrix.csv` maps the 324 rows of the marketing repo's feature index for webfold, superdocuments, webfold and superdocuments-bench to what this run did. The mapping is by feature area and is a judgement, not a per-row test:

| Repo (rows) | Ran this session, passing | Area covered by passing tests, not checked per row | Index says blocked | Harness does not build here | Not exercised |
|---|---:|---:|---:|---:|---:|
| webfold (240) | 30 | 34 | 20 | 0 | 156 |
| superdocuments (26) | 6 | 15 | 0 | 0 | 5 |
| webfold (38) | 3 | 0 | 0 | 7 | 28 |
| superdocuments-bench (20) | 1 | 0 | 0 | 0 | 19 |
| **total (324)** | **40** | **49** | **20** | **7** | **208** |

The index itself dates from 2026-10-12 to 15 and says 750 of its 1,852 rows are unmeasured; several webfold rows it lists as blocked or unsupported (stealth spoofs, `Page.printToPDF`, screenshots) have since changed. The 13 stealth rows are still not working: `Object.defineProperty` on `navigator.languages` and `screen.width` has no effect on the current build.
