# Catalog 2: webfold harnesses (bench/, bench/benches/, bench/tests/, bench/docs/verification-2026-11-03/)

Root: `/home/user/webfold-bench` (all paths below are relative to it unless absolute). Read-only research, 2026-11-03. Nothing was built or run; numbers below are read from committed READMEs, run scripts and result files, or recomputed from committed result JSON (marked "recomputed"). Where a markdown table and its JSON disagree, both are given and the disagreement is flagged.

## 0. Reading guide and cross-cutting findings

**Repeatability classes used below**
- **R-clean**: runs from a clean checkout with public inputs (needs only the listed binaries/pip/npm packages).
- **R-needs-binary**: needs a webfold binary (or other engines) that must be built/supplied separately; the harness itself is self-contained.
- **R-no-build**: Rust harness that cannot be built here. Per `bench/docs/verification-2026-11-03/README.md` ("Not repeatable from a clean checkout here"): `document-h2h`, `document-vs-incumbents`, `document-throughput`, `document-cache-h2h`, `structured-h2h`, `serp-vs-openserp` each pin webfold rev `391c3e290b19ebc6d16047c12d38104273956d6a` (confirmed in each `Cargo.toml`), whose `transport` dependency pulls `hashtrinity` from a private GitLab host (each Cargo.toml has a `[patch]` to `github.com/webfold-ai/hashtrinity` rev `2c36b99...`, which the verification run still found unreachable); `ocr-vs-incumbents` uses `path =` deps on sibling checkouts under a developer home dir (`../../../superdocuments`, `/home/user/orca/apeiron`). That is the "7 Rust harnesses". `calamine-h2h` is the only Rust harness that builds (it depends on `tafia/calamine` and `webfold-ai/calamine-apeiron` by git rev, not run). `bench/benches/warc_bench` uses `webfold = { path = "../../webfold" }`; `/home/user/bench/webfold` is an empty directory here (the real source is at `/home/user/webfold`), so it would not build as laid out (my inference from the path; not stated in a file).

**Cross-cutting caveats found while reading**
1. Committed numbers for the 7 non-building Rust harnesses are "not reproduced and not contradicted" (verification README). Timings also moved 15 to 100% between repeat runs of the harnesses that could be run, so read ratios, not digits.
2. `bench/STRUCTURED-CONVERSION.md` Track E table does not match the committed JSON for several rows (see section 15). Its Track F.8 SERP ratios were later withdrawn (see section 17).
3. The `low_repeat` workload in `document-throughput` is not low-repeat: both branches of the pick expression are `r % pool_size` (`bench/document-throughput/src/main.rs` lines 217-226), so both shapes cycle the same 17 fixtures.
4. Most speed comparisons put webfold in-process (often a cache hit) against subprocess or full-parse incumbents; quality is measured only in structured-h2h (HTML), wcxb, OCR (CER) and the review corpus.
5. Lexbench's webfold column went from 14.4% (2026-10-26 report) to 1,928/1,928 (run `full_webfold19`, 2026-11-03); the later runs live in a git-ignored `runs/` dir and are not scored by the harness (partial engine set). Details in section 3 On 2026-12-14 main (`26a71a91`, webfold v0.2.0) measured **1,681/1,928** with the default features and **1,925/1,928** with `--features js-coroutines`, k=1, per-task rows committed (`benchmarks/rerun/2026-12-14/lexbench/`), so the README carries 1,681 and 1,925; the 1,928 runs have no committed receipts.

---

## 1. bench/engine-h2h

- **Does**: Model-free head-to-head of four CDP-serving engines (webfold, Chrome headless-new, Moli, Lightpanda) on one local page: cold start, first task, warm task median/p95, concurrent throughput, RSS and CPU of the whole process tree, plus a correctness assertion per task.
- **Is**: `bench/engine-h2h/run.py` (314 lines, Python + `websockets`) with `README.md`. Starts a local `http.server` fixture (`/app`, `/api/data`). A "task" = `Target.createTarget`, `Target.attachToTarget(flatten)`, `Page.enable`, `Runtime.enable`, `Page.navigate /app`, poll `Runtime.evaluate` until the page's script has built 200 `<li>` rows, fetched `/api/data` (`{"answer":42}`) and run six probes (setTimeout, localStorage, `querySelectorAll('li.row:nth-child(even)')`, DOMParser, JSON, regex replace), then `Target.closeTarget`. Run: `WEBFOLD_BIN=… CHROME_BIN=… MOLI_BIN=… LIGHTPANDA_BIN=… python3 bench/engine-h2h/run.py [--repeats 3] [--warm 40] [--workers 8] [--per-worker 10] [--json out.json]`. Engines with unset env var are skipped. Fresh process per repeat, medians reported. Page has a 60 ms timer so no engine can finish a task under ~60 ms.
- **Shows** (`bench/engine-h2h/README.md`, measured 2026-10-29, 3 repeats, 4-core shared VM; Chrome = playwright chromium-1194, Moli 1.1.19, Lightpanda 1.1.0-nightly.11275):

  | engine | cold start ms | first task ms | warm median ms | warm p95 ms | concurrent tasks/s | RSS MB | CPU s | failed |
  |---|---|---|---|---|---|---|---|---|
  | webfold | 8 | 73 | 70.7 | 74.1 | 106.6 | 30 | 0.8 | 0 of 363 |
  | chrome | 240 | 201 | 164.7 | 179.0 | 12.1 | 724 | 12.1 | 0 of 363 |
  | moli | 7 | 149 | 137.9 | 146.3 | 32.1 | 88 | 6.7 | 0 of 363 |
  | lightpanda | 23 | 115 | 113.9 | 119.9 | 65.1 | 31 | 1.4 | 0 of 363 |

  Repeat on 2026-11-03 (`bench/docs/verification-2026-11-03/README.md`): 0 failed tasks again for all four, ordering held, numbers moved (webfold warm 76.6 ms / 75.4 tasks/s; Chrome 226.8 / 9.0; Moli 166.0 / 24.9; Lightpanda 122.4 / 56.0). README also lists bugs the harness found in webfold (TCP_NODELAY missing = 40 ms delayed-ACK per reply, warm median 196 to 71 ms after fix; connection pooling across runtimes; cross-connection network-context swap giving `ERR_INTERNET_DISCONNECTED` about 1 in 30). Lightpanda failed 210 of 363 tasks with 8 workers on one connection; the lane uses one connection per worker.
- **Covers**: CDP server startup, Target/Page/Runtime domains, HTML parse + inline script, DOM construction, page `fetch`, timers, localStorage, `:nth-child` selectors, DOMParser, concurrent sessions, memory/CPU footprint.
- **Not covered**: real sites, heavy JS, rendering/layout/screenshots, driver libraries (raw CDP only), any lexbench score, single shared VM and one fixture page ("ratios are meaningful, digits are not" per README).
- **Repeatable**: R-needs-binary. Needs `pip install websockets` and binaries for each engine. Reproduced once already (2026-11-03).

## 2. bench/feature-smoke

- **Does**: Runs every worked example in webfold's `bench/docs/cli-examples.md` and reports which still exit 0.
- **Is**: `bench/feature-smoke/run_cli_examples.py` (63 lines). Parses `$ ...` lines (with `\` continuations) from `<webfold-repo>/docs/cli-examples.md`, runs each in a temp PATH where `webfold` (and `webfold-mcp` if present) is the supplied binary, 60 s timeout, passes if the pipeline exits 0; examples flagged "network required"/containing example.com are reported separately as "live". Output is not compared with the doc's captured output. Run: `python3 run_cli_examples.py --webfold-repo /path --bin /path/target/release/webfold [--json out.json]`.
- **Shows**: 2026-11-03 run: 11 of 11 offline examples pass (`bench/docs/verification-2026-11-03/README.md`). It also found `webfold scrape <url> --json` prints Markdown, not one JSON object, so example 1 of the doc fails (works for files); not fixed.
- **Covers**: that documented CLI examples still run (exit status only).
- **Not covered**: output correctness, live-network examples (not run in verification), performance.
- **Repeatable**: R-needs-binary (needs the webfold repo checkout for the doc and fixtures plus a binary).

## 3. bench/tests/lexbench (detailed)

### 3.1 What it is
Copy of Lexmount's "Lexbench-Headless-Browser" (tasks, fixtures and most of the runner are no longer stored here: `cd bench && cargo run -p bench-fetch -- fetch lexbench`; Apache-2.0; `bench/tests/lexbench/README.md`, `LICENSE`, `THIRD_PARTY_NOTICES.md`), bench id `agent_browser_bench`, dataset version `0.4.2` (published runs pinned to `0.4.1`), harness version `0.1.0`. 1,928 tasks in 18 subsets. Idea: start every task from a real control path (raw CDP, or one of 13 pinned driver stacks), walk the whole control chain, and check both that the operation completed and that the page semantics came out right. Chrome for Testing is a reference column. webfold was added by this repo as a "local" fifth engine (`LOCAL_ENGINES = ("webfold",)` in `runner/run.py` line 87; `tools/prepare_local_set.py`, `tools/compare_engines.py`; `manifest.json` left byte-identical to upstream so the published SHA-256 evidence stays valid, per `bench/docs/reports/webfold-2026-10-26.md`). The upstream README's own results table is for Chrome / Moli / Lightpanda / Obscura (k=3, run id `four_engine_full_20260812`): Chrome 1,926/1,928 (99.90%), Moli 1,556 (80.71%), Lightpanda 845 (43.83%), Obscura 762 (39.52%). webfold is not in that upstream table.

Layout: `runner/` (run.py 8,659 lines, bindings.py, scenario.py, semantics.py, resources.py, coverage.py, 13 adapters under `runner/scripts/adapters/`), `tasks/`, `fixtures/` (self-hosted deterministic fixture tree served by the harness), `config/` (driver bindings, L2 capability map), `harness_pins.json`, `manifest.json`, `test/` (harness unit tests, "660 pass" per the 2026-10-26 report), `runs/` (git-ignored: `bench/tests/lexbench/.gitignore` lines for `runs/`, `node_modules/`, `build_artifacts/`; 92 run dirs present on disk), `bench/docs/`.

### 3.2 Levels
- **L1 = protocol and driver compatibility, 1,740 tasks** (task-attempt granularity).
  - L1 raw CDP (`l1.raw_cdp`, 375 tasks): talk CDP over the websocket with no driver library.
  - L1 via 13 pinned drivers: 1,233 of the L1 tasks are generated from 116 driver-independent scenario specs (`tasks/scenarios/*.scenario.json`, expanded per driver; each spec must record an explicit skip reason for any driver it does not bind; `python3 -m runner.run scenarios --check` verifies).
- **L2 = web-platform semantics / workflows, 188 tasks** (182 form subset `l2.web_platform`, plus 3 `l2.playwright` and 3 `l2.puppeteer`). Judged by what the page finally does, via a server-side grader. The 188 rows fold through `config/l2_semantic_capabilities.json` into 72 capabilities with roles `semantic_probe` (counts), `driver_cross_check` and `diagnostic` (reported but add no denominator unit); a capability passes only if all of its scored probes pass.
- There are no levels named L0 or L3 in the files; only `L1` and `L2` (`tasks/L1`, `tasks/L2`). Internal tag generations `version.v0_1 … v0_4` exist (1,332 tasks carry v0_4, 280 v0_2, 251 v0_1, 60 v0_3) but are task-vintage labels, not levels.

### 3.3 Task counts per directory (counted JSON files, `tasks/`)
Total JSON files under `tasks/L*/`: 1,928 (L1 1,740 + L2 188). Plus 116 scenario spec files in `tasks/scenarios/` (source for generated L1 tasks, not extra tasks).

| dir (subset id) | JSON files | driver kind in task files | grader |
|---|---:|---|---|
| L1/raw_cdp (`l1.raw_cdp`) | 375 | `raw_cdp` | inline_assertions |
| L1/playwright | 142 | framework_playwright | 115 server_side + 27 inline |
| L1/puppeteer | 143 | framework_puppeteer | 116 server_side + 27 inline |
| L1/stagehand | 92 | framework_stagehand | server_side |
| L1/selenium | 87 | webdriver_selenium | server_side |
| L1/chrome_remote_interface | 92 | thin_chrome_remote_interface | server_side |
| L1/cdp_use | 92 | thin_cdp_use | server_side |
| L1/pydoll | 92 | thin_pydoll | server_side |
| L1/chromedp (Go) | 92 | thin_chromedp | server_side |
| L1/rod (Go) | 92 | thin_rod | server_side |
| L1/chromiumoxide (Rust) | 92 | thin_chromiumoxide | server_side |
| L1/ferrum (Ruby) | 92 | thin_ferrum | server_side |
| L1/chrome_devtools_mcp | 90 | mcp_chrome_devtools | server_side |
| L1/agent_browser_scenarios (`l1.agent_browser_scenarios`) | 89 | tool_agent_browser | server_side |
| L1/agent_browser (`l1.agent_browser_tool`) | 78 | node_cdp_probe | inline_assertions |
| L2/web_platform | 182 | node_cdp_probe | server_side |
| L2/playwright | 3 | (L2) | |
| L2/puppeteer | 3 | (L2) | |

Categories within the big directories (computed from task files):
- **raw_cdp 375 by CDP domain (task `features` field)**: Runtime 80 (43 of them `expr` evaluation probes), Page 47, DOM 42, Network 29, Debugger 26, Fetch 24, Accessibility 20, Emulation 18, Target 17, Input 12, Profiler 11, Browser 9, Log 8, DOMDebugger 7, Performance 4, Layout 3, Tracing 3, Protocol 3, Security 3, Audits 2, DOMSnapshot 2, one each Autofill, DOMStorage, Storage, IO, Schema.
- **raw_cdp grading**: 146 of 375 only require `no_error` (every non-optional CDP step returns without a protocol error; the task text says "returned values are not graded"); the rest assert values, events, array contents or an expected `unsupported` reply.
- **116 scenario specs by family**: multi_step_flow 12, locator 12, network_interception 12, navigation_lifecycle 12, observation 11, frames_oopif 11, forms 11, waiting_dynamic 10, connect_session 9, dialog_download_upload 8, state 8. Each becomes up to 13 driver tasks (92 per full-bound driver).
- **L2/web_platform 182 by feature area**: css 56, storage 41, dom 27, url 14, crypto 12, encoding 11, intl 6, components 4, observer 2, structured_clone 2, html 2, and one each media, view_transitions, clipboard, animations, forms. Sub-tags: web_platform_a 42, web_platform_b 24, indexeddb 15, legacy 26, 75 untagged.
- Task kinds overall: 1,884 on a self-hosted fixture, 44 on `about:blank`.

### 3.4 Driver bindings / clients exercised (`harness_pins.json`, README table)
Raw CDP (no library) plus 13 pinned drivers: playwright-core 1.61.1 (Node, CDP), puppeteer-core 25.3.0 (Node, CDP), stagehand 3.7.0 (Node, CDP), selenium 4.46.0 (Python; WebDriver via chromedriver, route ids `native_webdriver`/`chromedriver_cdp` in `selenium_adapter.py`), chrome-remote-interface 0.34.0 (Node), cdp-use 1.4.5 (Python, browser-use's client), pydoll 2.23.1 (Python), chromedp v0.16.0 (Go), rod v0.116.2 (Go), chromiumoxide 0.9.1 (Rust), ferrum 0.17.2 (Ruby), chrome-devtools-mcp 1.6.0 (MCP over Puppeteer over CDP), agent-browser 0.31.1 (CLI session over CDP). Versions are checked by `doctor` before each run. All adapters speak a common stdin/stdout JSON contract (`runner/scripts/adapters/PROTOCOL.md`, `abb_scenario_adapter/1`). Not exercised: Playwright/Puppeteer over WebDriver BiDi, Cypress, Chrome-extension APIs, Safari/Firefox paths.

### 3.5 What "protocol", "driver" and "workflow" scoring mean (from `runner/run.py` lines ~8150-8200 and `bench/docs/RESULTS.md`)
- `scores.json` has two **evaluation axes**: `protocol_driver_compatibility` (source layer L1, unit = task attempt, question "Can this protocol/driver route connect, act, and produce verifiable evidence?") and `web_platform_workflow_semantic_correctness` (source layer L2, unit = capability attempt).
- **Protocol** = the `l1.raw_cdp` subset: the unit under test is the CDP method surface, graded by inline assertions over the raw reply (often only "no protocol error").
- **Driver** = the other 13 L1 subsets: the same behaviours (scenario specs) replayed through each ecosystem's real client; graded server-side (the fixture server's expected-answer registry, `fixtures/expected_answers.json`, `/__grade__/expected_answer`). A pass in Puppeteer and fail in Selenium is the finding. A whole-column 0% (e.g. Lightpanda chromedp/ferrum/pydoll/selenium in the 2026-10-26 report) should be read as a handshake/bootstrap failure, not 92 independent misses (`bench/docs/RESULTS.md`).
- **Workflow** = L2 multi-step grading: the driver's step checks must complete AND the server must accept the extracted final answer; driver-side equality alone never decides. L2 headline counts capabilities, not tasks (192 scoring units in the published run).
- **Status taxonomy**: pass / fail / unsupported (engine says not implemented; counts as not passing) / timeout / crash / infra (identity gate or environment failed; excluded, not counted against the engine). Failing rows carry `failure.class` and `failure.origin`.
- **Headline pass rule**: a task passes only if all k attempts pass (k=3 in published runs; the webfold runs here are k=1). Each engine is scored on its own attempts (`--score-mode independent`); Chrome is a reference column, not a gate (`--chrome-baseline`).
- **Identity gate**: each attempt does an HTTP `/json/version` probe and a live-transport check; mismatch = `infra`. In `runner/run.py` the expected product is taken from the engine's own `version_info["Browser"]` (lines ~4944-4954), i.e. a self-consistency check. The `full_webfold19` results rows record webfold's `/json/version` `Browser` as `Chrome/150.0.7871.49` (webfold reports a Chrome product string), alongside `binary_sha256` `176f1b84...` and launch command `webfold headless serve 9226`. Whether the gate could distinguish a Chrome stand-in from webfold beyond those recorded fields: unclear from files.
- **Resource rounds** are separate A/B-calibrated runs (`bench/docs/resource-cost.md`); webfold has no resource round in these files.

### 3.6 Headline results
- Upstream (Chrome/Moli/Lightpanda/Obscura, k=3, `four_engine_full_20260812`): see 3.1 (`bench/tests/lexbench/README.md`).
- **webfold, first full run, 2026-10-26, k=1** (`bench/tests/lexbench/docs/reports/webfold-2026-10-26.md`): Chrome 1927/1927 (100%), Moli 1545 (80.2%), Lightpanda 1183 (61.4%), webfold 278/1928 (14.4%: 1466 fail, 181 unsupported, 3 crash/timeout/infra). webfold by subset: raw_cdp 47.2%, agent_browser_tool 37.2%, playwright 14.8%, puppeteer 16.1%, l2.web_platform 0.0%, selenium/chromedp/chrome_devtools_mcp/chromiumoxide 0.0%. Report attributes it to JS evaluation (about 1,100 tasks; `bench/tests/js-expr-parity` 11/68 at the time), unsupported web-platform APIs (181 L2), and about 50 unimplemented CDP methods (about 70 tasks). It also says "webfold passes 0 tasks that every other engine fails".
- **Progression** (`/home/user/webfold/docs/LEXBENCH-RESULTS.md`): full_webfold8 86.8%, full_webfold10 91.6% (1766/1928), full_webfold15 99.9% (1926/1928), full_webfold16 100%. In `bench/tests/lexbench/runs/`, computed from `results.jsonl`: full_webfold 278 pass, full_webfold10 1766, full_webfold15 1926, **full_webfold17, 18 and 19 each 1928/1928 pass** (full_webfold19 completed 2026-11-03T15:05:03Z; manifest bench_version 0.4.2, `score_eligible: False` because only one engine ran). `scores.json` of full_webfold19: L1 1740/1740, L2 capability tally 64/64 with `scored_total` 0.
- Verification README (2026-11-03): "Lexbench, webfold, 1,928 attempts: 1,928 passed (1,740 scored protocol/driver, 64 of 188 workflow attempts tallied); third full run, all 1,928 each time".
- **webfold, 2026-12-14, k=1, main `26a71a91` (webfold v0.2.0)**: **1,681/1,928** with `cargo build --release` (default features; 246 `fail`, all `cdp_semantic`, and 1 `unsupported`) and **1,925/1,928** with `--features js-coroutines` (3 `fail`: two `l1.rod` scenario tasks and `l2.web_platform/r3_fv_computedstylemap`), with Chrome for Testing 151.0.7922.47 at 1,928/1,928 on the same host; per-task rows, summaries and run manifests are committed under `benchmarks/rerun/2026-12-14/lexbench/`. The default build's scenario failures carry the engine's own refusal (`suspending generators and async functions require the js-coroutines feature`, `lexbench/failure-samples.txt`). Failures concentrate in `l1.chrome_devtools_mcp` (0 of 90 passed), `l1.puppeteer` (81 of 143), `l1.playwright` (90 of 142), `l1.chromiumoxide` (70 of 92) and `l2.web_platform` (170 of 182); every `l1.raw_cdp`, `l1.selenium`, `l1.chromedp`, `l1.ferrum`, `l1.cdp_use`, `l1.pydoll`, `l1.stagehand`, `l1.chrome_remote_interface` and `l1.agent_browser_scenarios` task passes.
- Resource figures: upstream only (Chrome 697 MiB, Moli 92, Lightpanda 34, Obscura 39 median peak per task); none for webfold.

### 3.7 What lexbench cannot tell you
- It is a **compatibility** result on one suite: "says nothing about security or performance against Chrome" (`/home/user/webfold/docs/LEXBENCH-RESULTS.md`). No webfold resource round, no latency comparison (engine-h2h covers a single page instead).
- k=1, one 4-core host, one run per engine, tasks "say what an engine does under these drivers and fixtures, not how it fares on real sites" (2026-10-26 report, "Limits"). Fixtures are self-hosted deterministic pages; no real-web content, no bot detection, no CAPTCHAs, no auth against real sites.
- Screenshots, PDF and raster/pixel correctness are explicitly outside scope (`bench/docs/RESULTS.md`, "Boundaries").
- Many L1 raw_cdp checks only require "no protocol error" (146 of 375), so a method that is dispatched but returns inert values can pass. `cdp-coverage` (section 9) separately says only 242 of 640 Chrome protocol commands answer on webfold, and 56 of 117 web-platform probes (e.g. `Worker`, `SharedWorker`, `WebAssembly`, `OffscreenCanvas`) are false on webfold; the lexbench tasks do not touch most of that (grep finds `Worker`/`WebAssembly` only in `fixtures/expected_answers.json` and `fixtures/l2_round4/reader_idb.html`).
- The published headline definition (all k attempts) and the Chrome-baseline gate are not applied to the webfold runs (partial engine set), so the webfold figure is a per-task pass count computed from `results.jsonl`, not a harness score.
- Task membership is fixed by `manifest.json`; the 100% after tuning to the suite means the suite no longer discriminates for webfold. It can't catch regressions in areas it does not test (stealth surface, screenshots, JS beyond the probes; verification README notes 13 stealth rows still not working).
- Obscura and Kitesurf were not run for webfold (Kitesurf is on a separate upstream branch).
- **Repeatable**: R-needs-binary, heavy. Needs Linux cgroup v2, Python 3.11+, Node 20, `npm ci`, the engine binaries and the Chrome for Testing build under `build_artifacts/` (257,834 files on disk; `build_artifacts/`, `node_modules/` and `runs/` are git-ignored). Verification README shows three full webfold runs repeated identically (1,928 each).

---

## 4. bench/tests/js-expr-parity

- **Does**: Sends 68 ordinary JavaScript expressions through `Runtime.evaluate` (via puppeteer-core `page.evaluate`) to Chrome, webfold, Moli and Lightpanda and counts how many get the same JSON value as Chrome.
- **Is**: `bench/tests/js-expr-parity/{run.sh,run.mjs,exprs.json,page.html,page-wellformed.html}`. `run.sh` starts Chrome (9441), webfold (9442), Moli (9443), Lightpanda (9444) from `bench/tests/lexbench/build_artifacts`, serves `page.html` on 8398 and runs `node run.mjs chrome=… webfold=… [--diff] [--json out]`. Match = same JSON as Chrome; 4 s timeout per expression. `exprs.json` is a list of 68 strings (e.g. `1+2`, template literals, DOM property chains, JSON, Math, Promise, fetch).
- **Shows**: 2026-10-26 (`bench/tests/lexbench/docs/reports/webfold-2026-10-26.md`): Chrome 68/68, Moli 68/68, Lightpanda 68/68, webfold 11/68. 2026-11-03 (`bench/docs/verification-2026-11-03/README.md`): webfold 67/68; the one difference is `getComputedStyle(document.body).display` = `inline` in webfold vs `block` in Chrome (not fixed).
- **Covers**: general JS expression semantics through CDP, DOM reads from page script.
- **Not covered**: event handlers, async flows, real-world scripts, anything beyond 68 one-line expressions; not a conformance suite.
- **Repeatable**: R-needs-binary (needs the lexbench `build_artifacts` engines and `node_modules` with puppeteer-core). Reproduced 2026-11-03.

## 5. bench/tests/kernel-contract

- **Does**: Ports Kernel's CDP-endpoint contract tests and runs them against webfold and Chrome for Testing. "kernel.sh compatibility" in this repo means: whether the engine can sit where the Chrome inside Kernel's browser image (Kernel = browser-infrastructure product; repo `kernel/kernel-images`) sits, i.e. exposes the HTTP discovery + websocket surface Kernel's CDP proxy and agent clients rely on. The literal string "kernel.sh" does not appear in these files; they name `kernel/kernel-images` only, so the domain mapping is my inference.
- **Is**: `bench/tests/kernel-contract/run.sh` + `contract.py`. Ported from `kernel/kernel-images server/e2e: e2e_agent_browser_cdp_test.go (TestCDPProxyJSONEndpoints, TestAgentBrowserCDPProxy)` and `e2e_cdp_reconnect_test.go`. Starts a fixture page on 8391, starts webfold (`headless serve`) and Chrome in turn, and `contract.py PORT FIXTURE AGENT_BROWSER_BIN` prints PASS/FAIL per check: `/json` and `/json/list` return non-empty arrays whose `webSocketDebuggerUrl` uses the client's port (4 checks); `/json/version` has Browser, Protocol-Version and a ws URL; the browser websocket answers `Browser.getVersion`; a page websocket evaluates without a sessionId; reconnect (a page created by a closed connection survives, `/json/list` agrees; 2 checks); `agent-browser --cdp <port>|<url> snapshot --json`, `open`, `get url`, `get title` (5 checks). Total 14 per engine.
- **Shows**: 14/14 on webfold and on Chrome (2026-11-03, `bench/docs/verification-2026-11-03/README.md`; 2026-10-26 report says both pass all).
- **Covers**: CDP discovery endpoints, websocket reconnect, agent-browser attachment.
- **Not covered**: the container-level tests of Kernel's image (headful display, recording, extensions, restart behaviour; Kernel's own e2e needs Docker, not available); Kernel's API server, policies, session management. The Chrome column in lexbench stands in for Kernel's engine by inference from `images/chromium-headful/Dockerfile`, not a run of Kernel's service (2026-10-26 report).
- **Repeatable**: R-needs-binary (needs lexbench `build_artifacts` chrome + webfold, `npm ci` for agent-browser, `pip websocket-client`).

## 6. bench/tests/login-mfa

- **Does**: End-to-end test of webfold's credential and TOTP login features through its CDP server: password step, TOTP step with the code generated by webfold's own kleis-sealed `webfold totp`, session persistence; plus limit cases.
- **Is**: `fixture.py` (local site: password then `/mfa` then six-digit code then `/account`; TOTP validator is an independent stdlib RFC 6238 implementation so a pass means two unrelated generators agree), `lane.mjs` (unmodified puppeteer-core driving webfold CDP; 8 steps: connect, newPage, unauthenticated /account redirects, wrong password rejected, password lands on /mfa, wrong code rejected, TOTP lands on /account, session persists in cookie jar), `run.sh` (runs the lane with a kleis dir and seed), `generic.sh` (5 differently shaped sites a to e: TOTP page, identifier-first with label/aria-label, SMS code must stop as a challenge and type nothing, cross-origin re-prompt must refuse to type, wrong password must fail with a reason), `limits.sh` (cases f to j: XHR button without native submit, no form/button with Enter + fetch, SMS code supplied in a second MCP call, `check_url` visit, fake sign-in must fail with 0 cookies; needs `webfold-mcp`), `profile.sh` (persistence: login, kill, new process on same `--profile` still signed in; no profile = signed out; second process can't take a locked profile; sealed profile hides token and refuses wrong seed).
- **Shows**: `run.sh` 8 of 8 (2026-11-03 verification README, "same" as earlier). Results of generic/limits/profile are not recorded in a result file; the verification README lists only `run.sh` as 8 of 8 (generic/limits/profile outcomes: unclear from files). 2026-10-26 commit notes `limits.sh` states the XHR/fetch gap as an expected failure (commit b7ed59d message).
- **Covers**: `webfold login`/`login-put`/`totp-put`, kleis sealed store, TOTP generation, cookie persistence, challenge handling, `--profile` sealing.
- **Not covered**: real sites, CAPTCHAs, WebAuthn/passkeys, push-based MFA, bot detection; fixture is one hand-built site family.
- **Repeatable**: R-needs-binary (webfold with `secrets` feature; python3, node, puppeteer via `../../../webfold/compat/node_modules` or `PUPPETEER` env). Reproduced 2026-11-03.

## 7. bench/tests/net-chaos

- **Does**: Network-robustness lane for webfold's WebSocket and EventSource under faultbox (Webfold network-chaos proxy) toxics.
- **Is**: `bench/tests/net-chaos/run.py` + `README.md`. Starts its own page/echo servers, two faultbox proxies and a webfold, drives the page over CDP, 28 checks, exits non-zero on any failure. Scenarios: latency 400 ms; `reset_peer` (error then unclean close 1006, never open, CDP stays responsive); `timeout` 1.5 s stall; 3 s slow handshake (stays CONNECTING, `close()` while CONNECTING ends it); bandwidth 1 KB/s with 2000-byte echo; EventSource with `reset_peer` (reconnect, `Last-Event-ID`, monotonic ids, `close()` = CLOSED); CDP events `Network.webSocket*` and `eventSourceMessageReceived`. Run: `WEBFOLD_BIN=… FAULTBOX_BIN=… python3 bench/tests/net-chaos/run.py` (needs `websockets`).
- **Shows**: 28 of 28 (2026-11-03 verification README; same as earlier). First run found a real bug (`close()` while CONNECTING ignored until handshake finished), fixed.
- **Covers**: WS/SSE state machines under latency, reset, stall, throttle; CDP responsiveness under bad network.
- **Not covered**: HTTP/TLS fault injection, DNS failure, HTTP/2, fetch/XHR under toxics, long soaks. README caveat: faultbox at `ae0b6ee` forwarded nothing (each pipe wrote back to the side it read from) and the lane was run against a build with the two writers swapped; verification README says this was fixed in webfold-ai/faultbox#3 after finding "every echo test passed against it".
- **Repeatable**: R-needs-binary (webfold + faultbox binaries).

## 8. bench/tests/a11y-live

- **Does**: Live accessibility audit over CDP on Chrome and webfold, scored against defects seeded in fixtures; compares to webfold's static audit.
- **Is**: `bench/tests/a11y-live/run.py`, 6 fixture pages (`clean, trap, names, targets, mouse, focus`) with `fixtures/expected.json` listing 8 seeded defects, `out.json` (committed output). Checks via standard CDP: Tab-walk with `document.activeElement` (WCAG 2.1.2 keyboard trap, 2.1.1 unreachable), before/after screenshot of focused element neighbourhood (2.4.7 focus visible), `DOMDebugger.getEventListeners` (2.1.1 mouse-only), `Accessibility.getFullAXTree` empty names (4.1.2), `getBoundingClientRect` under 24x24 (2.5.8). Findings use caretaker's `a11y` envelope; `--caretaker out.json` writes a `caretaker.qa-report`. Run: `CHROME_BIN=… WEBFOLD_BIN=… python3 bench/tests/a11y-live/run.py [--json out.json]`.
- **Shows** (2026-10-29, `bench/tests/a11y-live/README.md`): Chrome live 8/8, webfold live 8/8, 0 extra findings, engines agree exactly on 6/6 fixtures; webfold static audit 4/8 (7 findings outside seeded list, 4 if deterministic only). Re-run 2026-11-03: same.
- **Covers**: keyboard focus handling, focus painting in screenshots, AX tree names, event listener introspection, element geometry.
- **Not covered**: contrast and other static rules (not re-done live), real sites. Eight defects on six tiny pages "measure whether the mechanism works, not how it behaves on real sites"; the trap detector assumes a trap is a cycle of at most two controls; focus-visible compares pixels in an 8 px margin. Building it found and fixed two webfold bugs (`preventDefault` on Tab keydown ignored; no `:focus`/outline painted).
- **Repeatable**: R-needs-binary (Chrome + webfold binaries, `websockets`).

## 9. bench/tests/cdp-coverage

- **Does**: Two probes of what webfold's CDP server and page world answer versus a real Chrome.
- **Is**: `probe.py`: loads Chrome's `/json/protocol` (committed as `protocol.json`, protocol 1.3, 53 domains), sends every command with empty params at page and browser level to `webfold headless serve`; "missing" = JSON-RPC -32601 on both, "present" = any other reply (even a param error), 8 destructive commands skipped. Output `coverage.json` (640 entries). `platform_probe.py`: 117 JS expressions (globals `typeof X!=='undefined'` plus behaviours: canvas 2D pixel readback, Worker, WebAssembly, private class fields, etc.) evaluated on Chrome and webfold; output `platform.json` (`{expr: {chrome, webfold}}`).
- **Shows** (2026-10-29 files; byte-identical on 2026-11-03 re-run): 242 present, 390 missing, 8 skipped of 640 protocol commands (recomputed from `coverage.json`); platform probes: Chrome 98 of 117 true, webfold 56 of 117 true (recomputed; matches verification README "98 vs 56 of 117"). Examples: webfold false for `Worker`, `SharedWorker`, `WebAssembly` where Chrome is true; webfold true for `navigator.serviceWorker` where the probed Chrome profile read false.
- **Covers**: breadth of CDP dispatch, breadth of web-platform globals.
- **Not covered**: behaviour. File header: "present means the server dispatches the command, not that it behaves like Chrome"; "Presence is not conformance". Debugger commands only served while paused read as missing. Does not weight commands by real-world use.
- **Repeatable**: R-needs-binary (webfold, Chrome for the protocol JSON and the platform side).

## 10. bench/wcxb

- **Does**: Scores `webfold md` single-page main-content extraction on the Web Content eXtraction Benchmark (WCXB; Foley 2026, 2,008 human-reviewed pages, 7 page types, 1,497 dev + 511 held-out test), using the benchmark's own unmodified `evaluate.py` (word-level F1 against `main_content`, plus `with`/`without` snippet checks).
- **Is**: `run_webfold.py` (runs `webfold md <file>` once per page, 4 workers, projects Markdown to plain text since the benchmark does not say how to score Markdown; writes `<split>.raw.json` and `<split>.text.json`), `verify.py` (re-scores committed predictions with WCXB's `evaluate.py` and fails if numbers in `expected.json` do not reproduce), `expected.json`, `predictions/webfold-md-before-test.text.json.gz`, `predictions/webfold-selection-test.text.json.gz`. WCXB data commit `c039d5ee…`, `evaluate.py` sha256 prefix `ae4ad6299e190177` (README).
- **Shows** (`bench/wcxb/README.md`): 2026-10-14 `md` as shipped: dev F1 0.779 (P 0.721, R 0.927), test F1 0.815 (P 0.743, R 0.968); unprojected F1 0.633 dev / 0.663 test. 2026-10-15 trained two-stage tree main-content selector: held-out test F1 0.861 (P 0.834, R 0.931, `without` leak 16.0%); dev in-sample 0.835 (not evidence; trained on it); dev 5-fold CV 0.812. Published baselines on test: rs-trafilatura 0.893, Trafilatura 0.833 (copied from the WCXB README, not re-run). 2026-10-23 superdocuments' HTML path: test 0.797, dev 0.7625. Verification 2026-11-03: `verify.py` OK (F1 0.8146 and 0.8608, test); fresh run of current binary test 0.8608, dev 0.8351.
- **Covers**: single-page article/doc/service/listing/collection/product/forum main-content extraction quality (precision/recall), process latency (median 6.1 ms per page including process start for the selection build; "single run, indicative only").
- **Not covered**: multi-page/site-template folding (README: "not webfold's best case"; WCXB has about one page per domain so the template-recurrence signal is absent), JS-rendered pages, other incumbents re-run, metadata extraction, Markdown fidelity. Page-type labels and ground truth are the benchmark's; third-party baselines are as published by the benchmark author (who also wrote rs-trafilatura).
- **Repeatable**: `verify.py` is R-clean given a checkout of the public WCXB repo (no webfold build, no token). `run_webfold.py` is R-needs-binary.

## 11. bench/structured-h2h and bench/STRUCTURED-CONVERSION.md Track A (HTML to Markdown, webfold vs Firecrawl html-extractor)

- **Does**: Offline HTML-to-Markdown head-to-head: webfold `to_blocks` + `render` vs `firecrawl/html-extractor` `extract` (metadata disabled) in one Rust binary; hot in-process and cold fresh-process timings plus quality scoring.
- **Is**: `bench/structured-h2h/src/main.rs` (172 lines). Corpus: html-extractor's 54 public fixtures at rev `0a2b7432…` (8 categories: articles 15, edge_cases 8, docs 6, forums 6, listings 5, products 5, service 5, collections 4; recomputed from result JSON), 52 with assertions. Quality = fraction of expected lines found (case/whitespace-normalised substring) plus forbidden phrases absent. 2 warmups, 7 hot samples of 50 conversions, 7 cold samples (child process of the same binary reads file and converts; page cache warm); tool order alternates by fixture. Run: `spbench/webfold-structured/run.sh` wrapper (not in this repo) or `taskset -c 8 ./target/release/webfold-structured-h2h --corpus … --out … --warmup 2 --samples 7 --iterations 50`.
- **Shows**:
  - Original 2026-09-24 (`bench/STRUCTURED-CONVERSION.md`, `bench/results/html-rust-cold-hot-2026-09-24.json`): webfold 54/54 complete, quality 0.955 mean (119/121 lines, 80/90 forbidden absent), hot median 14.0 us, cold 2.51 ms; html-extractor 1.000 (121/121, 90/90), hot 70.5 us, cold 18.72 ms. Recomputed per-fixture ratios from the JSON: html-extractor/webfold hot median 4.7x (range 1.6x to 43x), cold median 7.2x; webfold faster on all 54 in both lanes.
  - Fresh 2026-09-30, CPU-pinned (i9-14900KF, CPU 8), webfold `60ac8ce`: both tools quality 1.000 on all 52 asserted fixtures (121/121 lines, 90/90 forbidden absent); candidate B hot 4.127 to 4.251 us / cold 0.360 to 0.362 ms vs html-extractor hot 17.5 to 17.9 us / cold 4.03 ms (`bench/results/parity-refresh-2026-09-30.json`). Handover claim (5.4 us hot, 0.62 ms cold, 0.987 quality, 50/52 perfect) is labelled historical, not freshly measured.
  - Note: the committed `Cargo.toml` pins an older webfold than the final candidate; reproducing needs the bundle's recorded `[patch]` overrides.
- **Covers**: HTML-to-Markdown conversion speed and permissive quality on offline fixtures.
- **Not covered**: network acquisition, JS rendering, typed workflow capture, Firecrawl's LLM schema extraction, metadata, byte-identical Markdown (assertions are "permissive", upstream-authored; the doc says "not complete Markdown equivalence or browser parity"). Two fixtures have no assertions.
- **Repeatable**: R-no-build (pinned rev needs private GitLab hashtrinity). Committed evidence bundle `parity-refresh-2026-09-30.json` holds raw samples, run logs, fixture and binary hashes.

## 12. bench/document-h2h (Track B) - public document fixtures, webfold vs anydoc

- **Does**: Matched in-process hot and fresh-process cold conversion of 45 public office/ebook fixtures, `webfold::document::convert_bytes` vs `firecrawl/anydoc` `to_markdown_bytes`.
- **Is**: `bench/document-h2h/src/main.rs` (244 lines); corpus `firecrawl/anydoc` rev `261fc257…` `bench/tests/fixtures`: docx 11, pptx 7, odt 6, rtf 6, csv 4, epub 4, ods 3, xlsx 2, xls 1, xlsb 1 (recomputed). 2 warmups, 7 samples, 20 hot iterations; cold = same binary launched per sample (`one <tool> <path>` mode). Records success and output size only ("no independent gold quality score").
- **Shows** (`bench/results/document-rust-cold-hot-2026-09-24.json`, provenance in `.provenance.json`; i5-1340P; webfold commit `6144836`): doc table 45/45 complete both; hot medians webfold 27.7 us vs anydoc 155.5 us (~5.6x); cold 2.77 ms vs 3.17 ms. Recomputed per fixture: anydoc/webfold hot median ratio 5.95x (min 2.16x, max 97.6x, webfold faster on 45/45); cold ratio median 1.17x (webfold faster on 40/45).
- **Covers**: DOCX/PPTX/XLSX/XLS/XLSB/ODS/ODT/EPUB/RTF/CSV to Markdown speed on small files.
- **Not covered**: fidelity (explicit: "conversion success is not a fidelity score"; known gaps: DOCX/PPTX math to LaTeX, embedded objects, table merges, spreadsheet display formats, EPUB spine order), large documents, anydoc's private `samples/` corpus and image judge. XLS uses calamine inside both, so not an independent parser comparison.
- **Repeatable**: R-no-build.

## 13. bench/calamine-h2h (Track C) - calamine reader fork

- **Does**: Compares upstream `tafia/calamine` `0af05f4` with the `webfold-ai/calamine-apeiron` fork (apeiron::Map replaces ZIP path/relationship hash maps for XLSX/XLSB; XLS/ODS are unchanged controls). It benchmarks a spreadsheet reader library, not webfold's converter.
- **Is**: `bench/calamine-h2h/src/main.rs` (170 lines), 18 fixtures from calamine's `bench/tests/`; both crates linked in one binary via the same macro; ordered sheet names, range bounds and every cell's debug repr hashed with SHA-256 and digests compared before timing, cold child digests checked too. 2 warmups, 7 hot samples x 20, 7 cold.
- **Shows** (`bench/results/calamine-apeiron-cold-hot-2026-09-24.json`): digests equal on 17/17 successful fixtures (recomputed); `any_sheets.xlsb` excluded (both readers hit the same UnexpectedEof on the Chart sheet). Doc: XLSX/XLSB 12 fixtures hot 174.5 us vs 169.1 us, cold 1.902 vs 1.833 ms; all four formats hot 88.9 vs 94.5 us. Recomputed per-fixture hot ratio upstream/fork median 0.99 (0.93 to 1.35). The doc itself concludes: "difference is small; this run does not establish a general performance win". Formula parity post-check: fork's cell readers diff-empty vs upstream; formula API (`next_cell_with_formula`) not exercised.
- **Covers**: read-path correctness (digest parity) and speed of a storage-layer swap.
- **Not covered**: webfold's Markdown conversion of spreadsheets, writing, formulas.
- **Repeatable**: the only Rust harness the verification README says builds here (git deps only, not run). Corpus needs a calamine checkout at `/tmp/webfold-upstreams/calamine/tests`.

## 14. bench/document-cache-h2h (Track D) - streaming-fold cache

- **Does**: Measures `DocumentCache::convert` (BLAKE3 or identity-keyed cache; lift once, stream Markdown to a Write sink) cold-first vs warm vs the no-cache `convert_bytes` baseline on the 17 streaming-format fixtures (csv 4, xlsx 2, docx 11).
- **Is**: `bench/document-cache-h2h/src/main.rs` (292 lines); 2 warmups, 7 samples, 200 iterations (1 prime + 199 hits per fixture); peak RSS from `/proc/self/statm`; hit/miss counters recorded. Correctness backed by webfold unit tests (`streaming_fold_*`, byte-identical to `convert_bytes`), which are in the webfold repo, not here.
- **Shows** (`bench/results/document-cache-cold-hot-2026-09-25.json`): all 17 fixtures 199 hits / 0 misses. Warm speedup over baseline 3.3x to 11.5x, median 4.4x (recomputed; doc table says ~3.5x to 11.8x). Cold path of the cached call is slower than `convert_bytes` on 16 of 17 fixtures (recomputed from `cold_first_us`), which the doc acknowledges ("not a win over convert_bytes on these tiny public fixtures"). Peak RSS 3.1 to 3.6 MB.
- **Covers**: repeat-request conversion cost for csv/docx/xlsx.
- **Not covered**: the other 28 fixtures (fallback `Arc<String>` path), documents over ~100 KB, server request workload, eviction (none), cache-key adversarial cases. Provenance file says runner binary sha "see ... release manifest" (not pinned).
- **Repeatable**: R-no-build.

## 15. bench/document-throughput (Track E) - sustained throughput

- **Does**: Docs/sec, peak RSS and bench/docs/sec/MiB at 1, 4, 16, 64 concurrent workers (4,000 docs per worker, barrier start, 4 ms RSS monitor) for five configs: `webfold_nofold`, `webfold_fold_byhash`, `webfold_fold_identity`, `webfold_streaming`, `anydoc`; two workload shapes.
- **Is**: `bench/document-throughput/src/main.rs` (474 lines), same 17-fixture pool. Caller-supplied identity (BLAKE3-truncated or FxHash-style) is computed outside the timed region for the fold configs.
- **Shows** (`bench/results/document-throughput-2026-09-25.json`, high_repeat): 1 worker nofold 17,670 / byhash 684,831 / identity 693,066 / streaming 20,377 / anydoc 2,093 bench/docs/s. 64 workers: nofold 203,854 / byhash 19,778,831 / identity 15,522,748 / streaming 236,695 / anydoc 23,948 bench/docs/s. Peak RSS at 64 workers: byhash 19.2 MiB, anydoc 78.2 MiB. Doc narrative: fold up to ~1,112x anydoc at 64 workers high-repeat (`bench/STRUCTURED-CONVERSION.md`).
- **Discrepancies**: the markdown Track E table differs from the JSON for some rows (doc nofold 1 worker 24,302 vs JSON 17,670; doc byhash 64 workers 26,646,157 vs JSON 19,778,831; doc byhash 1 worker 805,182 vs JSON 684,831); identity and anydoc rows match. And the `low_repeat` shape is mislabelled (see section 0 item 3), so the "10% cache hit" label in the JSON (`workload_shapes`) is not true of the code. Provenance file's description of low_repeat ("shuffled access") also does not match its label in the JSON.
- **Covers**: cache-hit throughput of the fold under contention; memory scaling.
- **Not covered**: real unique-document workloads (so cold throughput under unique inputs is unmeasured), disk I/O, CPU per doc, fidelity, formats outside csv/docx/xlsx. The headline multiples compare a hash-table hit plus Markdown streaming to a full parse.
- **Repeatable**: R-no-build.

## 16. bench/document-vs-incumbents (Track F.7) - vs Pandoc and MarkItDown

- **Does**: Throughput and peak RSS at 1, 4, 16 workers (20 docs per worker) on the 17-fixture csv/xlsx/docx corpus for: webfold in-process (`DocumentCache::convert_by_identity`), `webfold_cli` (`webfold convert <path>` subprocess per call), Pandoc 3.1.11.1 (`pandoc -f <fmt> -t markdown`, subprocess), MarkItDown 0.1.8 (subprocess). Subprocess tools pay process start-up each call.
- **Is**: `bench/document-vs-incumbents/src/main.rs` (489 lines); no warm-up (each call a fresh subprocess).
- **Shows** (`bench/results/document-vs-incumbents-2026-09-25.json`): bench/docs/s at 1 / 4 / 16 workers: webfold in-process 9,702 / 30,526 / 128,531; webfold_cli 333 / 740 / 2,173; pandoc 39 / 159 / 329 (error_count 5 / 20 / 80 because Pandoc 3.x has no xlsx reader); markitdown 0.4 / 1.3 / 2.8. Doc claims webfold_cli 6.6x faster than Pandoc and 724x faster than MarkItDown.
- **Discrepancies**: `STRUCTURED-CONVERSION.md` says "markitdown 49,800 ms (50 sec/call)" but the JSON throughput 0.4 bench/docs/s with 20 docs implies about 2.5 s per call (50 s is about the total wall for 20 docs); the doc also quotes webfold_cli 1,135 bench/docs/s at 16 workers in a caveat while its own table says 2,173. Peak RSS in the JSON is about 5 MiB for every tool including subprocess tools (parent-side polling only), so the doc's "RSS essentially identical" statement says nothing about the child processes.
- **Covers**: deployment-shape comparison (library embed vs CLI vs incumbents CLI) for docx/csv/xlsx.
- **Not covered**: fidelity ("not the question this bench answers"), formats beyond csv/xlsx/docx, long-running MarkItDown service mode, Pandoc on xlsx. In-process webfold row is a cache-hit path, so it is not a cold single-call figure.
- **Repeatable**: R-no-build (also needs pandoc and markitdown installed).

## 17. bench/serp-vs-openserp (Track F.8) - SERP parser latency

- **Does**: Times `webfold::serp::normalize(engine, html, base)` on 19 saved SERP HTML fixtures from `karust/openserp` testdata (baidu, bing, duckduckgo, ecosia, google, yandex; classes results/empty/captcha/blocked), min of 3 repeats after 1 warm call, in process.
- **Is**: `bench/serp-vs-openserp/src/main.rs` (121 lines, Rust driver only). The OpenSERP side is a Go driver (`bench-openserp`, `openserp.ParseHTML`) that lives in the webfold repo / `bench/webfold/benchmarks/competitive/openserp/scripts/`, not in this crate.
- **Shows**: `bench/results/serp-vs-openserp-2026-09-25.json` holds only webfold rows: 19 fixtures, 1,325,836 bytes, summed min wall 25.65 ms, aggregate 49.30 MiB/s. Classification counts: 6 results, 6 empty, 6 captcha, 1 blocked. The OpenSERP numbers are in `bench/webfold/benchmarks/competitive/openserp/REPORT.md` (corrected 2026-09-30): median per-fixture OpenSERP/webfold ratio **2.607x**, aggregate 49.30 vs 13.59 MiB/s, largest page (baidu results 177 KB) 4.16 ms vs 20.90 ms (5.03x). **The older `STRUCTURED-CONVERSION.md` Track F.8 claims (4.7x median, 5.45 vs 1.19 MiB/s, "4.6x faster") are withdrawn by that REPORT ("do not reproduce from these retained records"); the old file still carries them.**
- **Covers**: parser throughput on saved SERPs; the same lane's field parity result is 19/19 exact normalized cases (`bench/competitive/README.md`, `bench/webfold/.../openserp/REPORT.md`).
- **Not covered**: live search, anti-bot behaviour, subprocess shape (separate jsonl), paired confidence intervals; fixtures are public to developers. A fresh matched run with a preregistered interval is still needed for a "WIN" (REPORT acceptance boundary).
- **Repeatable**: R-no-build for the Rust half; the Go half and OpenSERP checkout at a pinned rev (`29c7b0f`) are separate and the run overwrites committed evidence (verification README "Not run").

## 18. bench/ocr-vs-incumbents (PDF to text, quality/latency/RSS)

- **Does**: Compares PDF-to-text paths on identical fixtures with optional ground truth: `superdocuments_native` (in-process native parser), `superdocuments_ocr` (native + Poppler + Tesseract fallback, i.e. the route webfold ships), `tesseract_direct` (`pdftoppm` + `tesseract` every page), `pdftotext`, `pandoc` (cannot read PDF; recorded as error), `markitdown`.
- **Is**: `bench/ocr-vs-incumbents/src/main.rs` (937 lines) + `README.md`. Quality = CER on alphanumeric-lowercase text vs `<fixture>.expected.txt`; latency = median over sample medians; RSS = 4 ms `/proc/self/status` poll (parent only). Fixtures live in the superdocuments repo (`bench/tests/fixtures`, 8 PDFs including adversarial: rotated 15 deg, scanned fuzzy, mixed native+scanned, two-column, borderless table, ASCII85); they are not in this repo. Also emits Prometheus text and a DocumentGraph JSON (pages, regions, spans, bbox).
- **Shows** (`bench/results/ocr-vs-incumbents-2026-10-14.md`, superdocuments `786e8bd`, apeiron `a2b5093`, tesseract 5.3.4, 4 logical CPUs, `--warmup 1 --samples 3 --iterations 2`): shipped route recovers all 8 fixtures (CER 0.000 on 5; rotated 0.000; scanned-fuzzy 0.023; mixed 0.119; two-column 0.027). `pdftotext` is worse on 4 (rotated 0.678, fuzzy 0.628, mixed 0.212, two-column 0.240) and returns nothing for image-only. Native parser reads only 2 of 8 files (about 0.1 ms vs 15-19 ms for pdftotext); the other 6 use OCR fallback at 1.0-2.6 s, about raw tesseract cost; 3 of those (ASCII85, borderless table, two-column) are born-digital files a native parser should read. 2026-09-27 run (`ocr-vs-incumbents-2026-09-27.md/.json/.prom`, 6-way, i5-1340P, superdocuments v0.8.1) is superseded; the 10-14 note says it is internally inconsistent on `reportlab-ascii85.pdf` and that the earlier `bench/pdf-vs-poppler` harness result (PR 22) is withdrawn because it measured a route webfold does not use and scored agreement with poppler.
- **Covers**: native vs OCR PDF text extraction quality/latency on small synthetic PDFs.
- **Not covered**: table/layout/reading-order fidelity (CER is alphanumeric only; README points to OmniDocBench/olmOCR-Bench), large real PDFs, concurrency, subprocess RSS. The README's quickstart needs access to the retired internal GitLab host.
- **Repeatable**: R-no-build as committed (path deps); the 2026-10-14 run was made from a scratch copy using git deps on `webfold-ai/superdocuments` rev `786e8bd` (documented in the md), so it is reproducible only with access to those Webfold repos.

## 19. bench/measured-2026-09-20.md, bench/run-microbench.sh, bench/jobs-smoke-2026-09-20.md

- **measured-2026-09-20.md - Does/Is**: raw one-shot log on a 16-core dev box (9.8 GB used, not idle, release build, tmpfs target). **Shows**: `webfold scrape https://example.com` 0.09 s wall, 14,888 kB max RSS; `webfold headless run https://example.com` 0.09 s, 7,100 kB; `webfold fleet demo 3 --port-base 9400` idle warm pool, about 5.4-5.5 MB RSS per instance, 17 threads each, 0 cold starts, no orphans left. **Not covered** (its own list): concurrent load ceiling (no k6/wrk), real remote RTT, same-machine Chromium baseline. Single runs, no statistics. **Repeatable**: R-needs-binary; example.com needs network.
- **run-microbench.sh - Is**: reruns those one-shot measurements with `hyperfine` (`--warmup 2 --min-runs 10`) for `webfold scrape <URL>` and `webfold headless run <URL>`, falling back to a single `/usr/bin/time -v` pass; takes `WEBFOLD_BIN` or PATH and a URL (default https://example.com). No committed output from it.
- **jobs-smoke-2026-09-20.md - Does/Is**: smoke log for `webfold jobs` (debug build): `cargo test --lib jobs::` 2 passed; `webfold job run https://example.com` printed seo/tells/pii/brand results; `webfold job watch ... --interval 3 --checks seo,pii` produced 3 runs in an 8 s window with only the selected checks. **Shows** a real bug found and not fixed: `brand::extract_brand` prefixes the base URL to a `data:` favicon (`https://example.com/data:,`). **Covers**: jobs run/watch CLI on one live page. **Not covered**: anything beyond example.com, correctness of SEO/PII checks. **Repeatable**: R-needs-binary + network; status of the favicon bug since: unclear from files.

## 20. bench/tas-media-proxy-cold-hot-2026-09-20.md and ...-post-fix.md

- **Does**: Cache-state-matched cold vs hot comparison of `tas-media-proxy` (the imgproxy-API-compatible image proxy that webfold's README names as the artifact-delivery path for screenshots) vs upstream imgproxy. It benchmarks the media proxy, not the webfold browser engine.
- **Is**: imgproxy.net's `image-servers-benchmark` Docker Compose harness (path `/home/user/projects/image-servers-benchmark/`, not in this repo) with k6 v0.54.0 host binary; two added k6 scripts `coldrun.js` (100 distinct DIV2K jpgs each requested once, 2 VUs) and `hotrun.js` (same 5 URLs for 20 s at 2 VUs); transform `rs:fit:512:512/f:jpg/q:80`; no CPU/memory limits; single run per condition.
- **Shows**: before fix (2026-09-20): cold imgproxy 48.98 req/s (median 41.17 ms) vs tas-media-proxy 18.70 req/s (101.17 ms), i.e. 2.6x slower; hot imgproxy 52.99 req/s vs tas-media-proxy 695.34 req/s (1.96 ms median), 13.1x faster. Post-fix (same day; transcode decode fix; `...-post-fix.md`): cold 54.25 req/s, median 33.66 ms (about 1.1x faster than imgproxy's 48.98 from the earlier run, not re-measured); hot 1,101.16 req/s, median 1.37 ms; 100/100 status 200. The first file disproves the 3.87x claim in the media-proxy repo's `BENCHMARK_RESULTS.md` (warm cache vs imgproxy's only mode).
- **Covers**: image resize/transcode throughput through a cache; imgproxy parity of URL DSL.
- **Not covered**: webfold features directly, screenshots, signed URLs, non-jpg formats (png/webp dataset exists, not used), variance (single runs).
- **Repeatable**: not from a clean checkout; needs Docker, k6, the DIV2K dataset and the private tasmanian-cloud runtime build (the post-fix note describes repairing six broken path deps). The verification README lists tas-media-proxy under "Not run".

## 21. bench/webfold/ (moved evidence archive: review corpus, competitive receipts, dev-search-bench, dogfood)

`bench/webfold/README.md`: "Benchmark and review evidence that used to live in the webfold repository under benchmarks/ and bench/. Layout is unchanged." 213 files. Parts:

### 21a. benchmarks/review/ and review-bundle (complete-output corpus review)
- **Does**: Both real converters (webfold vs html-extractor) run over all 54 public fixtures, every output retained (108 complete outputs) with hashes; v2 "source checkpoints" (case-sensitive prose sequence, heading sequence/levels, resolved links, literal code, quotes, table rows within one Markdown table).
- **Is**: `benchmarks/review/corpus/README.md`, `contracts.json`/`contracts-v2.json`, `verification.json`, `repairs/*` (16 repair dirs with provenance), `review-bundle/part-000{1..4}.zip` + `manifest.json` + `index.json` (byte-pinned archive materialised by `tools/webfold/review_bundle.py` in the webfold repo), `live-pages/` (see 21b). Reviews are AI-authored (source review before reading outputs, anonymous A/B output review).
- **Shows** (tested 2026-09-30): v2 checkpoints baseline webfold 778/785 (47/54 fixtures), repaired webfold 785/785 (54/54), html-extractor 738/785 (40/54); original assertions 211/211 for all three. The same file says webfold repo check ran 411 Rust tests and audited 105 Lean declarations with empty axiom dependencies (model scope only; "do not prove the table parser"). Anonymous review: 33 equivalent pairs, 10 policy-dependent, 6 A-preferred, 5 B-preferred.
- **Not covered** (own list): hosted Firecrawl service, network acquisition, unseen pages, human-labelled gold; checkpoints are finite AI-authored contracts "not a universal quality score"; repaired outputs not human-adjudicated; no new speed result.
- **Repeatable**: needs the pinned html-extractor checkout at `/tmp/webfold-review-html-extractor`, the webfold repo tools, Chrome at `/opt/google/chrome/chrome` for browser fixtures; formal regeneration needs Charon/Aeneas. Not run in the verification.

### 21b. benchmarks/review/live-pages (Firecrawl URL corpus review, 2026-09-30)
- 1,000 upstream URLs (Firecrawl `scrape-content-dataset-v1` rev `aad2b002…`, CSV sha256 `47c0b99d…`) each with a retained acquisition outcome; both converters ran on 646 successful static HTML responses; 24 pages reviewed in a browser with before/after screenshots. README: "There is no corpus accuracy score." Not covered: hosted Firecrawl run, accuracy scoring.

### 21c. benchmarks/competitive/ (peer receipts)
- Peer harnesses and raw receipts for crawl4ai, firecrawl_maxun, openserp, steel, capabilities probe, contract_checks, robustness load. See also `bench/competitive/` below. Headline (OpenSERP): see item 17.

### 21d. bench/results/dev-search-bench-2026-09-30.md
- **Does**: Offline bench of webfold's `search`, `index search` and `index map` primitives: each row is a real subprocess run of the `webfold` CLI over saved fixture sites (devnotes, gearhaven, kitchentales; 3 queries each) scored against `fixtures/gold.json`.
- **Shows** (i5-1340P, rustc 1.96.1): search precision 0.56 / 0.39 / 0.33, recall 1.00 on all, nDCG@5 1.00 / 1.00 / 0.71; median latency 2.7 to 5.7 ms; peak RSS 6.6 to 7.8 MB; map precision/recall 1.00 (unranked). Baseline "self": no comparable offline Firecrawl search/map lane exists (explicit scope statement).
- **Not covered**: live search quality, large corpora, comparison to any peer. The harness source (`dev_search_bench.rs`) is not in this repo: unclear from files.

### 21e. bench/dogfood/2026-10-07-voip-regulatory
- User-experience records of running webfold on a real workload: 91 sources, 5.4 MB, with integrity notes, an adversarial review and responses, fetch scripts. Qualitative; the ranked gap list fed webfold issues in `bench/docs/ACQUISITION-ISSUES.md` (webfold repo). Not a measurement.

## 22. bench/competitive/ (adjacent; not on the request list but referenced by verification)

- `bench/competitive/README.md` + `RESULTS.md` (evidence cut 2026-09-15): peer scorecard. Measured rows: T2 local HTTP 5 x 50 pages vs Crawl4AI 0.9.3 (250/250 markers each; webfold median 90.55 bench/docs/s vs 8.19, "DIRECTIONAL" 11.74x); T1 saved HTML component vs Firecrawl converter (15,475 ns vs 521,299 ns median, "33.69x", component only; the Track F.9 refresh in `STRUCTURED-CONVERSION.md` re-measured 19.3x, 23,723 ns vs 458,545 ns); T5 OpenSERP 19/19 exact normalized cases; Steel cold 5/5 workflows median 1,542.52 ms, warm 204.65 ms; Maxun core 5/5; webfold's Maxun-shaped workflow contract 5/5 (median 7.92 ms). Robustness (k6 loopback, `robustness/RESULT-20260915.md`): smoke 14/14, normal 214/214, stability 301/301, but overload (recovery, spike) completed with dropped iterations and assertion failures. RESULTS.md states "No blanket 'Webfold beats everything' claim is justified" and Firecrawl full stack is NOT-RUN/BLOCKED. Capability probe: `Page.printToPDF` and `Page.captureScreenshot` returned unsupported at that time (dated; later changed per verification README). `contract_checks/run_workflow_contracts.py`: 13 cases, 0 failures, 1 documented unsupported (2026-11-03). Status doc says README names `bench/scripts/run_parsers.py` which does not exist.
- Repeatable: peer lanes need the peer stacks; not run in verification except contract_checks.

## 23. bench/benches/warc_bench

- **Does**: Head-to-head of `webfold::warc` (V1 and V2 SIMD substrate) WARC writer/reader vs Rust crates `warc` 0.4, `rust_warc` 1.2, `warc_parser` 2.0 and Python `warcio` 1.8.1.
- **Is**: Cargo crate `bench/benches/warc_bench` (git-ignored target not present): `src/main.rs` (`warc_compare`, synthetic 16 KiB payload records, write and read MB/s plus round-trip SHA-256), `src/bin/real_data_incumbents.rs` (real Common Crawl `CC-MAIN-2024-10` 7 MB prefix, 1,488 records, `fixtures/cc-sample.warc.gz`, 7,340,032 bytes; per-impl MB/s, bench/docs/s, peak RSS, body byte-identity, exit 0 iff round-trips preserved), two Criterion benches (`warc_write_throughput.rs`, `warc_read_throughput.rs`; record counts 100/1,000/5,000), `fixtures/run_warcio_bench.py` (warcio read throughput, VmHWM, round trip).
- **Shows**: no committed result file or recorded number found in this repo (`grep` for MB/s results in `bench/peer-lanes/ARCHIVE-LANE.md` finds only design text). The verification run lists "the WARC micro-benchmark" under Not run. Headline: unclear from files / none recorded.
- **Covers**: WARC read/write throughput and round-trip fidelity of webfold's archive substrate.
- **Not covered**: crawl-scale archives, CDX/index correctness, replay.
- **Repeatable**: not as laid out: path dependency `../../webfold` does not exist in this checkout; would need the webfold source placed there (Rust toolchain present, network for crates).

## 24. bench/docs/verification-2026-11-03/

- **Does/Is**: A verification session on one shared 4-core VM (webfold `19997ba` on branch `claude/totp-secrets`, superdocuments `d193e15`): `README.md` (pass/fail table, failing-test causes, findings, not-repeatable list) and `feature-matrix.csv` (324 rows: ID, Repo, Feature, Index evidence (2026-10), This session).
- **Shows** (all from `bench/docs/verification-2026-11-03/README.md`): webfold lib tests 1,464 passed; full suite 2,288 passed, 85 failed, 7 ignored (same 85 as before: 22 need Chromium at `/opt/google/chrome/chrome` (26/26 pass with one), 4 need IPv6, about 33 recorded client-battery exchanges differ from recordings, about 14 stale-looking id/value assertions, about 12 unclassified); superdocuments lib tests 141 passed; OCR fallback test passed; Lexbench webfold 1,928/1,928; net-chaos 28/28; a11y-live 8/8; cdp-coverage 242 of 640 and 98 vs 56 of 117; kernel-contract 14/14; login-mfa 8/8; js-expr-parity webfold 67/68; engine-h2h 0 failed of 363 per engine; WCXB OK; contract_checks 13 cases; CLI examples 11/11; MarathonDocBench lane (two documents, provisional text similarity: Tesseract 0.750/0.779, webfold 0.713/0.784, webfold as shipped 0.058/0.196; harness `bench/marathondocbench/run.py` is not in this repo tree); faultbox-core integration tests 7/7.
- **Not repeatable here**: the 7 Rust harnesses (section 0). **Not run**: webfold-qa, caretaker gate, glossa, spbench entry points, official MPDocBench-Parse scorer, 16 other OCR-harness targets, Crawl4AI/Maxun/Steel/Firecrawl peers, NEEDLE, DevDex, k6 robustness lane, docker chaos stack, tas-media-proxy, WARC micro-benchmark, every tool needing live network.
- **Feature matrix**: maps 324 index rows to this session: 40 ran and passed, 49 area covered by passing tests (not checked per row), 20 index says blocked, 7 harness does not build, 208 not exercised (webfold 240 rows: 30 / 34 / 20 / 0 / 156). The mapping is "by feature area and is a judgement, not a per-row test". The index itself says 750 of its 1,852 rows are unmeasured.
- **Findings**: `scrape --json` prints Markdown; body `display` inline vs block; faultbox proxy forwarded nothing (fixed in faultbox#3); `bench/competitive/README.md` names missing script; superdocuments-bench `tesseract-direct` OCRs only page 1; the 13 stealth rows still not working (`Object.defineProperty` on `navigator.languages`/`screen.width` ineffective).
- **Repeatable**: it is itself a log of commands; many need private deps.

---

## 25. Summary table

| item | what it measures | headline | source file |
|---|---|---|---|
| engine-h2h | CDP engine start/task/concurrency/RSS vs Chrome, Moli, Lightpanda on one fixture page | webfold warm 70.7 ms, 106.6 tasks/s, 30 MB; Chrome 164.7 ms, 12.1 tasks/s, 724 MB; 0 failed of 363 each (2026-10-29) | `bench/engine-h2h/README.md` |
| feature-smoke | documented CLI examples still run | 11/11 offline examples exit 0 (2026-11-03) | `bench/feature-smoke/run_cli_examples.py`, `bench/docs/verification-2026-11-03/README.md` |
| lexbench (L1 protocol + 13 drivers, L2 web platform) | CDP/driver compatibility and page semantics, 1,928 tasks | webfold 278/1,928 (14.4%) on 2026-10-26; 1,928/1,928 in runs 17-19 (to 2026-11-03, outputs not committed); **1,681/1,928 on 2026-12-14** with the default features and **1,925/1,928** with `js-coroutines` (main `26a71a91`, rows committed); k=1, not harness-scored; Chrome 1,928/1,928 (2026-12-14), Moli 80.2%, Lightpanda 61.4% | `bench/tests/lexbench/docs/reports/webfold-2026-10-26.md`, `benchmarks/rerun/2026-12-14/lexbench/README.md` |
| js-expr-parity | 68 JS expressions vs Chrome via Runtime.evaluate | webfold 11/68 (2026-10-26) then 67/68 (2026-11-03); others 68/68 | `bench/tests/lexbench/docs/reports/webfold-2026-10-26.md`, `bench/docs/verification-2026-11-03/README.md` |
| kernel-contract | Kernel's CDP endpoint contract (json endpoints, reconnect, agent-browser) | 14/14 on webfold and Chrome | `bench/tests/kernel-contract/contract.py`, `bench/docs/verification-2026-11-03/README.md` |
| login-mfa | webfold login/TOTP/profile through CDP on a local fixture | run.sh 8/8 | `bench/tests/login-mfa/lane.mjs`, `bench/docs/verification-2026-11-03/README.md` |
| net-chaos | WebSocket/EventSource under faultbox toxics | 28/28 | `bench/tests/net-chaos/README.md` |
| a11y-live | live a11y checks vs 8 seeded defects | Chrome 8/8, webfold 8/8, static audit 4/8 (2026-10-29) | `bench/tests/a11y-live/README.md` |
| cdp-coverage | CDP commands and web-platform globals answered | 242/640 commands present; 56 vs Chrome 98 of 117 platform probes | `bench/tests/cdp-coverage/coverage.json`, `platform.json` |
| wcxb | main-content extraction F1 on WCXB | test F1 0.815 (md), 0.861 (with trained selection); rs-trafilatura 0.893, Trafilatura 0.833 published | `bench/wcxb/README.md`, `bench/wcxb/expected.json` |
| structured-h2h / Track A | HTML to Markdown speed + quality vs Firecrawl html-extractor | 2026-09-24: ~5x hot, quality 0.955 vs 1.000; 2026-09-30 pinned: 4.1-4.3 us vs 17.5-17.9 us hot, both 1.000 | `bench/STRUCTURED-CONVERSION.md`, `bench/results/html-rust-cold-hot-2026-09-24.json`, `bench/results/parity-refresh-2026-09-30.json` |
| document-h2h / Track B | 45 public office fixtures vs anydoc | hot 27.7 vs 155.5 us (~5.6x), cold 2.77 vs 3.17 ms; no fidelity score | `bench/results/document-rust-cold-hot-2026-09-24.json` |
| calamine-h2h / Track C | calamine fork vs upstream reader | 17/17 digests equal; hot median ratio 0.99 (no general win) | `bench/results/calamine-apeiron-cold-hot-2026-09-24.json` |
| document-cache-h2h / Track D | warm cache vs no-cache convert on 17 fixtures | warm 3.3x-11.5x faster (median 4.4x); cold slower on 16/17 | `bench/results/document-cache-cold-hot-2026-09-25.json` |
| document-throughput / Track E | bench/docs/s at 1-64 workers | 64 workers high_repeat: fold byhash 19.8M, identity 15.5M, nofold 204k, anydoc 24k bench/docs/s (doc table says 26.6M for byhash); low_repeat mislabelled | `bench/results/document-throughput-2026-09-25.json` |
| document-vs-incumbents / F.7 | vs Pandoc and MarkItDown, subprocess shapes | 16 workers: webfold in-proc 128,531, webfold_cli 2,173, pandoc 329, markitdown 2.8 bench/docs/s | `bench/results/document-vs-incumbents-2026-09-25.json` |
| serp-vs-openserp / F.8 | SERP parser latency, 19 fixtures | webfold 49.3 MiB/s; corrected median 2.6x vs OpenSERP (old 4.7x withdrawn) | `bench/results/serp-vs-openserp-2026-09-25.json`, `bench/webfold/benchmarks/competitive/openserp/REPORT.md` |
| ocr-vs-incumbents | PDF text CER/latency vs pdftotext/tesseract/markitdown | shipped route recovers 8/8 fixtures; native reads 2/8 at ~0.1 ms; OCR fallback 1.0-2.6 s | `bench/results/ocr-vs-incumbents-2026-10-14.md` |
| measured-2026-09-20 / run-microbench.sh | one-shot scrape/headless wall and RSS; fleet idle RSS | 0.09 s, 14.9 MB / 7.1 MB; 5.4 MB per idle fleet instance | `bench/measured-2026-09-20.md` |
| jobs-smoke-2026-09-20 | `webfold job run/watch` smoke | works on example.com; favicon `data:` URI bug found, not fixed | `bench/jobs-smoke-2026-09-20.md` |
| tas-media-proxy cold/hot (2) | image proxy vs imgproxy | cold 18.7 to 54.3 req/s after fix vs 49.0; hot 695 to 1,101 req/s vs 53.0 | `bench/tas-media-proxy-cold-hot-2026-09-20.md`, `...-post-fix.md` |
| bench/webfold review corpus | complete-output review, v2 checkpoints | webfold repaired 785/785, baseline 778/785, html-extractor 738/785 (2026-09-30; AI-authored contracts) | `bench/webfold/benchmarks/review/corpus/README.md` |
| bench/webfold dev-search-bench | search/map precision, recall, latency | recall 1.00, precision 0.33-0.56, 2.7-5.7 ms | `bench/webfold/bench/results/dev-search-bench-2026-09-30.md` |
| bench/competitive (adjacent) | peer scorecard | Crawl4AI 11.74x (directional), no blanket win claimed | `bench/competitive/RESULTS.md` |
| warc_bench | WARC read/write vs Rust crates and warcio | no recorded result found; not run | `bench/benches/warc_bench/` |
| verification-2026-11-03 | cross-suite verification log | lib tests 1,464 pass; full suite 85 failures (env + stale recordings); 7 Rust harnesses do not build | `bench/docs/verification-2026-11-03/README.md` |
