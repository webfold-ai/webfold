# Catalog 1: competitive / peer benchmarks in webfold

Scope read (read-only, 2026-11-03): `/home/user/bench/bench/competitive/**`, `bench/peer-lanes/**`, `bench/stealth/**`, `bench/parity-harness/**`, `bench/external-eval/**`, `bench/research/**`, `bench/governance/**`.
Root of all relative paths below: `/home/user/bench/`. Every number is quoted from a file I opened; the file is cited next to it. "unclear from files" is used where files do not say.

## 0. Read this first (headline facts and traps)

1. **Evidence cut of the main competitive programme is 2026-09-15 (Australia/Hobart)** (`bench/competitive/RESULTS.md`, `RESULTS.json` `evidence_cut`). Overall status field: `PARTIAL_DIRECTIONAL_RESULTS`, `strict_all_front_dominance: false` (`bench/competitive/RESULTS.json`). The programme's own text says "No blanket 'Webfold beats everything' claim is justified" (`RESULTS.md`).
2. **Peers actually run head-to-head with Webfold (saved raw evidence):** Crawl4AI 0.9.3 (T2 only), Firecrawl converter component (T1 only, one 920-byte fixture), Maxun core (T3 only, not full app), Steel (T3/T8), OpenSERP (T5 parser). Plus voidaccess regex (offline, 8 fixtures) and, in `bench/external-eval/`, ~9 open-source main-content extractors (trafilatura, readability-lxml, readability.js, justext, boilerpy3, newspaper4k, goose3, resiliparse, html_text) on public benchmarks.
3. **Peers with no run at all in the files:** Firecrawl full stack (BLOCKED, restricted eval), kernel.sh, browser-use, Browserbase/Browserless/Zyte etc. (BLOCKED, no account), Scrapy, Crawlee, Colly, selectolax, standalone Playwright/Puppeteer/Selenium driver comparison, WeasyPrint (BLOCKED, ENOSPC), Nutch/StormCrawler (BLOCKED, no Maven), NEEDLE (stub, all `tbd`), DevDex (blocked, no Anthropic key), all scanner/CTI peers (classified only, nothing executed).
4. **Stale / contradictory statements inside the files** (flagged in section 21): `RESULTS.md` still says "OpenSERP exposes a real Webfold parser gap" while the same file reports 19/19 exact; `openserp/summary.json` top-level `status` says `FIELD_PARITY_PERFORMANCE_UNMEASURED` although `performance` says measured; `FAILURE-LEDGER.json`/`VALIDATION-BACKLOG.md` say k6 never run while `robustness/RESULT-20260915.md` has runs; `TECHNOLOGIES.md`/`PARITY-MATRIX.md` say trafilatura and Lightpanda were "not run" while `bench/external-eval/` ran trafilatura and `bench/stealth/` ran a live Lightpanda binary; OpenSERP aggregate throughput 5.45 vs 49.30 MiB/s; Webfold perf jsonl has 17 fixtures vs 19; stealth README vs RESULTS contradict on whether curl rejects Webfold's TLS profile.
5. **Binary provenance caveat on every Sep-2026 competitive number:** measured with a "supplied dirty Fold build" (`bench/competitive/capabilities/summary.json` `source_label`; `FAILURE-LEDGER.json` entries `standalone-build-missing-ruler-modules`, `canonical-binary-dirty-fold-dependency-patches`). The standalone webfold build was recorded BLOCKED by missing `ruler` modules. `bench/competitive/verification/build-provenance.json` shows a compile-only (`cargo test --lib --no-run`) success with a stripped `ruler` patch, exit_code 0, 88.013 s, started 2026-09-14T23:05:20Z; that is not a test pass.
6. **Out-of-scope pointer (not read in depth):** `bench/tests/lexbench/` (vendored third-party "Lexbench-Headless-Browser" by Lexmount) pins 13 drivers incl. Playwright 1.61.1, Puppeteer 25.3.0, Selenium 4.46.0, **cdp-use 1.4.5 (browser-use's CDP library)**, stagehand 3.7.0 (Browserbase), against Chrome/Moli/Lightpanda/Obscura (`bench/tests/lexbench/README.md`, `generated/browser-driver-bindings.md`). Its README table: Chrome 1,926/1,928, Moli 1,556/1,928 (80.71%), Lightpanda 845/1,928 (43.83%), Obscura 762/1,928 (39.52%). I only read its README header; whether Webfold is a tested engine there is unclear from files I read. Another catalog agent should cover `bench/tests/`.

---

## 1. Programme-level documents (what they are)

### bench/competitive/PLAN.md (frozen protocol, revision 1 + Steel amendment, approved 2026-09-15)
- Does: defines the equal-playing-field rules, tracks T1-T8, decision rules and ownership (M0-M4). Product target: Webfold should outperform Maxun, OpenSERP, Crawl4AI, Firecrawl, Steel "on their applicable jobs"; "a target is not a measured claim".
- Is: planning doc, reviewed by an "Astra" reviewer (`PLAN-REVIEW.json`: status `APPROVED_WITH_CORRECTIONS_INCORPORATED; STEEL_AMENDMENT_VERIFIED`, plan sha256 `6a0b7484...680a92`, reviewed 2026-09-15).
- Tracks: T1 saved HTML to Markdown; T2 local HTTP corpus to docs; T3 dynamic page/workflow; T4 HTML to structured records; T5 saved SERP to normalized results; T6 live query; T7 crawl/site map/recrawl; T8 product coverage/operation.
- Win rule: a WIN needs the quality gate AND a paired 95% interval beyond a preregistered 10% advantage; otherwise DIRECTIONAL or INCONCLUSIVE. Unobserved cost/whole-stack memory is UNMEASURED and blocks strict dominance. BLOCKED is never a win.
- Quality gates preselected: T1 >= 0.98 macro token F1 on independent gold; T4 100% schema validity and >= 0.99 field P/R; T8 "each capability proven by an actual acceptance case".
- Not covered: T4, T6, T7 have no executed row anywhere (see below).

### bench/competitive/RESULTS.md / RESULTS.json (aggregate scorecard, evidence cut 2026-09-15)
- Measured rows: T2 Crawl4AI (11.74x paired median, DIRECTIONAL), T1 Firecrawl converter (33.69x component, DIRECTIONAL COMPONENT), T5 OpenSERP (19/19 exact, "performance UNMEASURED" in this file but later measured, see OpenSERP), Maxun core (5/5, median 6.08 s), Steel (cold median 1,542.52 ms, warm 204.65 ms).
- Blocked: Firecrawl full stack (`RESULTS.json` `blocked.firecrawl_full_stack`: "Restricted official eval surface; no authorized credentials").
- Webfold capability baseline (7 MCP tools exposed; CDP `Page.printToPDF` and `Page.captureScreenshot` unsupported).
- Also embeds robustness/k6 summary (see section on robustness).

### bench/competitive/TECHNOLOGIES.md (peer technology map)
- Matrix of 18 technologies x 7 job columns with an evidence-status column; only capability scope, not wins. Explicitly "not run in this programme": Scrapy, Crawlee, Colly, Playwright/Puppeteer, Lightpanda, trafilatura, selectolax. WeasyPrint "P1 recipe only; Bedrock htmlfold binary blocked by ENOSPC". Wayback "Availability request rate-limited (HTTP 429)". Common Crawl "Bounded three-response archive conversion measured". Heritrix "Loopback capture measured; no crawler performance comparison".
- Also lists NEEDLE (Keenable AI) source link, primary-source links for every peer.

### bench/competitive/CONTRACTS.md
- Two parity contracts: SERP normalization (`webfold serp <engine> <html-file> [base-url]` / MCP `webfold_serp_normalize`; fields `rank, absolute_rank, url, title, snippet, ad`; classifications `results | empty | captcha | blocked`; engines Baidu, Bing, DuckDuckGo, Ecosia, Google, Yandex) and dynamic workflow (`webfold workflow <workflow.json>` / MCP `webfold_workflow`; compact `steps` and Maxun `where/what`; actions goto/navigate, click, wait/wait_for_selector, evaluate/eval, extract/scrapeSchema).
- Shows: OpenSERP oracle 19/19 exact; Maxun-shaped local fixture reaches "Page 2" on 5/5 runs (Webfold-only timing observations).

### bench/competitive/upstreams.json (pins)
- `getmaxun/maxun@5b946a3d7c0676e53da92900c311e5ab21af4772`; `karust/openserp@29c7b0fbe09640160efcfc1f1e04e60e0fbe60e9`; `unclecode/crawl4ai@862f6bccb9c063f49b9d42701baa0eea17a4993f`; `firecrawl/firecrawl@51bdd34f1ae5983dde2fedb66a867e048d0886d5`; `steel-dev/steel-browser@2b41124d8e2953b0afe355c534e3c9aa71edae26`. (README says "four upstream peers"; file has five.)

### bench/competitive/OPERATELY-PROJECT.md
- Remote project tracker `webfold-competitive-and-DYIWjPYAr6HHVKixx6VbSg`; milestone table M0 complete locally, M1 in progress, M2-M4 pending. PLAN.md says the Operately MCP was unreachable at planning time. Not a benchmark.

### bench/competitive/RECORDING-STATUS.md (evidence cut 2026-09-15; demo runs prefix `20260914T140...`)
- Is: ledger of the marketing "recording" demos w1-w7 and p1-p13, results live in a sibling checkout (`.agent-work/marketing-checkouts/...ptyktos-webfold-autofold-2026-09-14/results/`) that is NOT in this repo.
- Shows: w1 saved HTML conversion MEASURED, both arms 12/12 sparse named checks (vs Firecrawl converter); w2 live request, 9/9 usable-content checks per client (local Webfold vs configured remote Firecrawl service); w3 loopback metadata/link PASS; w4 search discovery PARTIAL (Google/Bing fetched-unvalidated, DuckDuckGo challenge-like block, SearXNG unconfigured); w5 Common Crawl three complete responses from a bounded prefix; w6 Wayback HTTP 429, Heritrix loopback 4/4; w7 local index after source stop, 3 queries PASS. p1 (Bedrock htmlfold vs WeasyPrint) BLOCKED; p2 PDF UNVERIFIED; p3 PARTIAL; p4 CDP screenshot/print UNSUPPORTED; p5-p10 UNVERIFIED; p11-p12 PLANNED; p13 UNVERIFIED. Videos are retained artifacts but the pack "does not establish the capture tool"; terminal.cast is "not a PTY recording".
- Not covered: none of the p-faces or robustness faces has a recording with acceptance results.

### bench/competitive/VALIDATION-BACKLOG.md (evidence cut 2026-09-15)
- Is: "what is tested / open boundary" table (T2, T1, T5, Maxun T3, Webfold workflow, Steel, W1-W7), recorded failures, robustness backlog R1-R11, fair-peer-extension table (Scrapy, Crawlee, Colly, trafilatura, selectolax, Playwright, Puppeteer, Lightpanda, Heritrix, Wayback, Common Crawl, WeasyPrint all UNMEASURED), priority order 1-5.
- Stale: says "no k6 script or result" (contradicted by `robustness/`).

### bench/competitive/FAILURE-LEDGER.json (evidence cut 2026-09-15)
- 9 `entries` + 10 `unmeasured_robustness`, none resolved. Entries: `standalone-build-missing-ruler-modules` BLOCKED; `canonical-binary-dirty-fold-dependency-patches` BOUNDARY; `bedrock-htmlfold-enospc` BLOCKED; `wayback-http-429` BLOCKED (HTTP 429, 117-byte HTML body, nginx/1.31.3, no Retry-After, body sha256 `ae138caf...3902c`, webfold_invoked=false, automatic_retries=0); `heritrix-host-constraints` BLOCKED_THEN_MEASURED_LOOPBACK (earlier inotify + Berkeley DB DiskLimitException needing 5 GiB with about 199 MiB free; later loopback capture of the expected four pages); `maxun-fixture-status-only` DIRECTIONAL; `openserp-public-regression-corpus` CONFORMANCE; `full-suite-plain-text-hang` FAILURE_RECORDED (hung at `scrape_options::tests::test_plain_text_basic`, no raw output retained); `k6-load-not-run` UNMEASURED (stale).

### bench/competitive/README.md
- Index and "how to run". Says other peers "adapters in progress" and NEEDLE "first run pending".

---

## 2. Peer: Crawl4AI (`bench/competitive/crawl4ai/`)

### Crawl4AI T2 local-HTTP crawl, matched derivative
- **Does:** runs the same 50-page local HTTP job through Crawl4AI and Webfold, five independent blocks, to compare whole-job throughput and sampled RSS.
- **Is:** harness `bench/scripts/run_t2_block.sh` + `run_crawl4ai_job.py` + `run_webfold_job.py`; inputs `fixtures/hermetic-v1/block-00..05` (six 50-page blocks, per-page fixed PRNG seed, five 200-word paragraphs + three lazy images, one local SVG; frozen by `source-fixture-manifest.sha256`); block-00 is warm-up only (`run-order.json`); alternating arm order. Crawl4AI arm: upstream `AsyncWebCrawler.arun_many`, `MemoryAdaptiveDispatcher(max_session_permit=4)`, `CacheMode.BYPASS`, `wait_for_images=False`, Crawl4AI 0.9.3 with Playwright Chromium 138.0.7204.23. Webfold arm: its real `scrape` CLI per URL at 4 in flight via an external launcher, each subprocess startup included (no released batch CLI). Scorer: required page marker per document (smoke check). RSS = `/usr/bin/time` of the timed command.
- **Shows:** 250/250 completed and 250/250 marker checks for both arms; median whole-job throughput Webfold 90.55 bench/docs/s vs Crawl4AI 8.19 bench/docs/s; paired ratios 9.84, 8.72, 17.40, 11.74, 14.70 (median 11.74x); median sampled RSS 27,284 KiB vs 120,124 KiB (`crawl4ai/REPORT.md`, `summary.json`, `raw-results.json`; mirrored in `bench/competitive/RESULTS.json`). Date: evidence cut 2026-09-15; raw files `raw/t2-block-0{1..5}-{webfold,crawl4ai}.json` + `.resource.txt` (e.g. block-01 resource lines `1.14 1.10 0.62 27284` and `7.13 10.05 1.65 120124`).
- **Covers (Webfold features):** `scrape` single-URL fetch + main-content-to-Markdown on static pages at 4 concurrent requests, including process startup.
- **Not covered:** independent-gold content quality (marker only; `summary.json` says DIRECTIONAL_T2_ONLY); browser process-tree/cgroup RSS (timed command RSS only); CPU time, output bytes, cost (UNMEASURED); paired 95% interval gate; JS/dynamic content; T1/T3/T4/T6/T7 vs Crawl4AI; Webfold has no batch CLI (a T8 capability gap, per `crawl4ai/README.md`); the cgroup 4 CPU/4 GiB cap was not enforced by the runners.
- **Status: RUN** (T2). Evidence: five measured blocks in `crawl4ai/raw/`.

### Crawl4AI upstream quick profile (untouched upstream `bench/tests/memory/test_stress_sdk.py`)
- **Does/Is:** upstream memory stress (50 URLs, 4 sessions, 10-URL chunks, random content, external picsum.photos images).
- **Status: NOT RUN** (README: "PREPARED, not used for matched result"; no `raw/upstream-quick` output exists in `crawl4ai/raw/`; upstream clone is task-local scratch and not committed). 100-URL/8-session profile also not run.

### Crawl4AI T1 Webfold component lane
- **Does:** times Webfold's Rust `to_blocks + render` (`content_demo_bench`) on `fixtures/hermetic-v1/block-01`, 10 repeats (`raw/t1-webfold-block-01.json`).
- **Shows:** Webfold-only; "Crawl4AI's published memory benchmark has no raw-HTML converter entry point" so no peer number.
- **Status: Webfold-only; Crawl4AI T1 NOT RUN.**

### Crawl4AI T3 coverage note
- `crawl4ai/REPORT.md` "T3 dynamic coverage: FAIL / capability gap" refers to Webfold CDP: `Browser.getVersion` responded; `Page.printToPDF`/`Page.captureScreenshot` returned -32601 (see Capability probe). No Crawl4AI T3 run.

---

## 3. Peer: Firecrawl (converter vs full stack)

### Firecrawl converter component, T1 (`bench/competitive/firecrawl_maxun/`)
- **Does:** times HTML-to-Markdown conversion on identical saved bytes, 25 warm conversions per arm, file reads/JSON outside the loop.
- **Is:** Firecrawl arm = Go adapter `bench/scripts/firecrawl-current/` (module `github.com/firecrawl/go-html-to-md-service`, requires `github.com/firecrawl/html-to-markdown v0.0.0-20260312013131-1af9901a5d61`), built by `bench/scripts/run_firecrawl_t1.sh`; Webfold arm = existing Rust `content_demo_bench` (`to_blocks + render`) via `crawl4ai/scripts/run_content_adapter.py`. Input: ONE fixture `fixtures/t1_article.html` (920 bytes; heading, list, rust code fence, GFM table, relative link, nav/marketing text). Gold: `fixtures/gold.json` `t1_article` (content tokens, required fragments/structures, prohibited tokens "fixture navigation", "marketing copy").
- **Shows:** Firecrawl median 521,299 ns vs Webfold 15,475 ns, 33.69x lower component time (`firecrawl_maxun/REPORT.md`, `summary.json`; raw `raw/firecrawl-t1-component.json`, `raw/webfold-t1-component.json`). Date: evidence cut 2026-09-15. Quality (from REPORT): Firecrawl kept a full GFM table and rust code fence but leaked nav/marketing text; Webfold omitted the prohibited tokens but its table/code output was less complete (Webfold raw output shows the table as `|  | Feature | State` rows and code fence without language). Independent-gold quality UNMEASURED.
- **Covers:** Webfold main-content extraction/Markdown render component only.
- **Not covered:** Firecrawl API, crawl, scrape-with-browser, actions, map, search, extract (LLM); network, startup, retries, resources, cost; any corpus beyond one 920-byte page.
- **Status: RUN (component only).**
- **Cross-reference with later numbers (other files, not in these dirs):** `bench/parity-harness/HARNESS-MAP.md`/`PARITY-MATRIX.md` say `bench/` Track A (54 HTML fixtures vs `firecrawl/html-extractor@0a2b7432...`) gives Webfold 0.955 mean quality vs Firecrawl 1.000 at about 5.0x hot speed, and a single re-measurement row F.9 reports 19.3x (the doc says the earlier 33.69x was "a coincidence of warmer caches"). I did not open those result files (outside my paths); cited via the parity-harness docs.

### Firecrawl full stack / official scrape-evals
- **Status: BLOCKED.** `PLAN.md`: separate `firecrawl/scrape-evals` repo returns unauthenticated 404; workflow needs org membership + PAT. `RESULTS.json` `blocked.firecrawl_full_stack`: "Restricted official eval surface; no authorized credentials". No self-hosted pinned stack was run (RESULTS.md "run a self-hosted pinned stack or obtain the authorized eval surface").
- Demo w2 (`RECORDING-STATUS.md`) compared local Webfold with a "configured Firecrawl service" on three public static URLs, 9/9 usable-content checks per client; provider configuration/cost confounded, "not parity". The w2 raw result lives in a sibling checkout not in this repo.

### Firecrawl LLM-extract (T4)
- Not run. `bench/research/NEXT-BENCHES-HUBRIS.md` Lane H says it is "the only Firecrawl primitive still BLOCKED on credentials" and proposes comparing against GPT-4o-mini / Claude / Ollama instead (plan only).

---

## 4. Peer: Maxun (`bench/competitive/firecrawl_maxun/`)

### Maxun core T3 click-then-extract
- **Does:** runs a click-then-schema-extract workflow on a local dynamic page via the real `maxun-core` interpreter, 5 cold runs.
- **Is:** `bench/scripts/maxun-core-runner.js` + `fixtures/maxun_t3_click_then_extract.json` + `fixtures/t3_dynamic.html` (Page 1 with records one/two; click `#next` gives Page 2 with records three/four); gold `Page 2` + ids three, four (`fixtures/gold.json`, `steel/fixtures/gold.json`). Maxun-core 0.0.38, local Chromium; built after installing missing TypeScript/rimraf. Fixtures are "newly authored conformance cases, not an official Maxun benchmark".
- **Shows:** 5/5 produced "Page 2"; median 6.08 s, max 6.49 s, median sampled RSS 214,120 KiB (`firecrawl_maxun/REPORT.md`, `summary.json`, `raw/maxun-t3.json`, `raw/maxun-runs/run-*.time`). Date: evidence cut 2026-09-15.
- **Not covered:** full Maxun application/service stack; record-ID assertion (only the status string is checked); browser process-tree RSS; cost; independent gold.
- **Status: RUN (core only).**

### Webfold workflow arm on the same fixture
- **Does:** Webfold `workflow` contract (Maxun-shaped) on the same served page; 5 cold runs, process timing.
- **Shows:** 5/5 reach "Page 2"; median 7.92 ms, p95/max 15.92 ms (`raw/webfold-t3-workflow.json`: runs 15.92, 5.45, 7.92, 8.49, 7.68 ms). Prior generic headless output `raw/webfold-t3-headless.txt` stays at "Page 1" (before-measurement, fails to click).
- **Caveats:** Webfold's headless engine is in-process, so 7.92 ms vs Maxun's 6.08 s are differently scoped (Maxun includes a separate Chromium + node); status-only (the `.record` ID assertion "failed/was absent", `FAILURE-LEDGER.json` `maxun-fixture-status-only`). `summary.json` field `webfold_same_job` still reads `IMPLEMENTATION_UNDER_REVIEW` (stale vs RESULTS.json `MEASURED_WORKFLOW_CONTRACT`).

### Maxun T4 structured extraction
- **Status: NOT RUN (stub).** `fixtures/maxun_t4_schema.json` (scrapeList over `.record` with id/name/date/price) and `gold.json` `t4_records` (three/four with dates 2026-09-17/18 and prices 39.00/49.25) exist; no runner invocation and no `raw/maxun-t4*.json` (`bench/parity-harness/HARNESS-MAP.md` says the same; I also grepped `firecrawl_maxun/raw` for "t4": no result). Note: the Webfold headless output in `raw/webfold-t3-headless.txt` shows records "One/Two" with dates 2026-09-15/16 and prices 19.95/29.50 (Page 1 content).

---

## 5. Peer: Steel (`bench/competitive/steel/`)

### Steel T3 cold/warm session workflow + T8 quick actions
- **Does:** runs the same click-then-extract workflow through a local Steel Browser server via Puppeteer/CDP (cold: create session, navigate, click, wait, extract; warm: persistent session), and exercises Steel's `/v1/scrape`, `/v1/screenshot`, `/v1/pdf`.
- **Is:** `bench/scripts/run_t3.mjs` (puppeteer-core connect to Steel WS endpoint), fixture `fixtures/t3_dynamic.html`, gold `fixtures/gold.json` (Page 2, ids three/four). Steel `steel-dev/steel-browser@2b41124d...`, Node API built locally (`npm ci --ignore-scripts`, `npm rebuild duckdb`, `npm run build -w api`), Chromium at `/usr/bin/chromium` (HARNESS-MAP says 149.0.7827.102), `DEFAULT_TIMEZONE=Australia/Hobart`, port 3310.
- **Shows:** cold 5/5 exact (status + ids), median 1,542.52 ms, p95 1,931.75 ms; warm 5/5 exact, median 204.65 ms, max 359.30 ms; scrape HTTP 200, 2,246 HTML bytes, client wall 0.18 s / RSS 11,952 KiB; screenshot HTTP 200, 29,075 bytes, 0.18 s / 12,072 KiB; PDF HTTP 200, 21,095 bytes, 0.23 s / 12,176 KiB (`steel/REPORT.md`, `steel/summary.json`, raw `steel/raw/t3-cold.json`, `t3-warm.json`, `scrape.time`, etc.). Date: evidence cut 2026-09-15.
- **Covers (Webfold features):** by contrast, Webfold T3 workflow contract (`webfold workflow`), and T8 capability probe (PDF/screenshot CDP methods unsupported).
- **Not covered:** server startup excluded; client RSS is not whole-stack (11,952-12,176 KiB is the HTTP client, not Steel+Chromium); cost; independent rendering quality; no equivalent Webfold quick-action numbers (`RESULTS.md`/`VALIDATION-BACKLOG.md`). Steel's own numbers are not paired in the same file with a Webfold Steel-style session run; the only Webfold timing on this fixture is the 7.92 ms workflow above, which is a different scope. `steel/summary.json` lists T5 as not applicable.
- **Status: RUN** (Steel). Webfold-vs-Steel paired scoring: unclear from files (no combined table).

---

## 6. Peer: OpenSERP (`bench/competitive/openserp/`)

### OpenSERP T5 saved-SERP parser: field parity
- **Does:** replays 19 saved upstream HTML SERP fixtures through OpenSERP's real parser and through `webfold serp`, compares normalized output.
- **Is:** `bench/scripts/run_oracle.sh`, `run_offline.sh`, `normalize.py`, `run_upstream_units.sh`, `run_webfold_probe.py`; oracle `raw/openserp-oracle.jsonl`, Webfold `raw/webfold-serp-normalized.jsonl`, per-case `raw/webfold/`. Pin `karust/openserp@29c7b0fb...`; six engines (baidu, bing, duckduckgo, ecosia, google, yandex); cases cover results / empty / captcha / blocked. Fixtures are public upstream regression data, not holdout.
- **Shows:** OpenSERP's six parser-unit packages pass (`raw/upstream-parser-units.txt`: baidu 0.500s, bing 0.384s, duckduckgo 0.599s, ecosia 0.595s, google 0.608s, yandex 0.550s, all `ok`); Webfold matched 19/19 exact on rank, absolute_rank, url, title, snippet, ad, classification/error (`openserp/REPORT.md`, `summary.json` `quality: 19_OF_19_EXACT`, 19 exit-code-zero). Date: evidence cut 2026-09-15 (raw mtimes 15 Sep per HARNESS-MAP).
- **Covers:** `webfold serp` / `webfold_serp_normalize` for six engines, block/empty/captcha classification, relative-control filtering, canonical URL dedupe.
- **Not covered:** live engine queries (T6), relevance/freshness, adversarial classification (CONTRACTS.md: "a broad captcha marker can false-positive on ordinary content"), unseen holdout.
- **Status: RUN.**

### OpenSERP in-process parser performance
- **Does:** times OpenSERP's `ParseHTML(io.Reader)` against `webfold::serp::normalize` on the same fixture bytes, warm, in-process.
- **Is:** authored Go driver `bench/scripts/bench-openserp/main.go` (OpenSERP has no `BenchmarkParse*HTML`), 3 repeats per fixture, min of 3; Webfold side `webfold-serp-vs-openserp` in webfold; raw `raw/perf/openserp-perf.jsonl` (19 rows), `raw/perf/webfold-serp-perf.jsonl` (17 rows; this one is the webfold CLI subprocess, 5-15 ms/call), `bench/results/serp-vs-openserp-2026-09-25.json` (19 rows, webfold in-process; no `.provenance.json`).
- **Shows (`openserp/REPORT.md`, dated by file `bench/results/serp-vs-openserp-2026-09-25.json`, commit 29c7b0f):** median per-fixture ratio 4.7x faster; e.g. baidu `search_results` 177,056 B: Webfold 4.16 ms vs OpenSERP 20.90 ms (5.0x); bing 4.51 vs 21.05 (4.7x); duckduckgo 3.06 vs 8.56 (2.8x); ecosia `search_results` 0.99 vs 3.98 (4.0x); google 3.56 vs 9.96 (2.8x); yandex 1.58 vs 7.47 (4.7x); baidu captcha 0.10 vs 0.11 (1.1x). `summary.json`: Webfold 1.31 ms geometric mean per parse vs OpenSERP 5.64 ms across 19 fixtures. REPORT says aggregate 5.45 MiB/s (Webfold) vs 1.19 MiB/s (OpenSERP); but `bench/results/serp-vs-openserp-2026-09-25.json` says `aggregate_throughput_mib_per_sec` 49.296 over 1,325,836 bytes / 19 fixtures / 0.02565 s. These conflict; unclear from files which is right (the arithmetic of the JSON, 1,325,836 B / 0.0256 s, supports 49.3).
- **Covers:** SERP parse latency only. **Not covered:** subprocess/CLI cost parity, RSS, repeats <5 (3 repeats; `bench/parity-harness/REGRESSION-PLAN.md` flags this), live fetch.
- **Status: RUN (in-process perf).**

---

## 7. Peer: NEEDLE (`bench/competitive/needle/`)

- **Does (intended):** pipes a search engine's top-5 URLs from Keenable AI's NEEDLE live-search benchmark (5 verticals: News, Finance, Scholar, Deep-tail, Legal, query sets regenerated hourly/daily; 15 engines scored against an `ultimate` pooled-oracle ceiling) through `webfold scrape`, then compares engine-snippet nDCG@5 vs Webfold-cleaned markdown.
- **Is:** `bench/scripts/pipeline_webfold.py` (reads `needle run` JSONL, runs `webfold scrape` on top-5, writes JSONL), `bench/scripts/compare.py`; `REPORT.md` skeleton. README says NEEDLE is "a reference — a public external benchmark, not a Webfold-internal harness" and that Webfold is "not directly comparable" to the 15 search APIs (it is an extraction layer).
- **Shows:** nothing. `needle/REPORT.md` headline table: 5 verticals x 3 engines (Keenable, Exa, Perplexity) = 15 cells, all `tbd` (verified by reading the file). No `RESULTS.json`, no raw. No NEEDLE version pin anywhere (HARNESS-MAP: only a marketing article URL, marktechpost 2026-08-31).
- **Needs:** OpenRouter key for the judge (`openrouter/anthropic/claude-sonnet-4.5`) plus one API key per engine; none documented as present.
- **Not covered:** everything; also note NEEDLE measures search engines, so even a finished run measures extraction downstream effect, not Webfold search quality.
- **Status: NOT RUN (stub; scripts real, unexecuted).** README of `bench/competitive` says "first run pending".

---

## 8. Peers: DevDex and voidaccess (`bench/competitive/devdex_voidaccess/`) (registered 2026-09-30)

### DevDex (firecrawl/benchmark-devdex), H2H vs KatrielMoses/voidaccess
- **Does (intended):** developer-search benchmark (repo/docs/issue tracks, recall@10 + MRR@10, Claude Opus driver). Published leaderboard quoted in README: Firecrawl Dev Index 0.631 recall / 0.596 MRR; Parallel 0.577; Mintlify 0.546; Exa 0.537. Webfold arm = NEEDLE-style pipe (engine top-10 to `webfold scrape` to citations).
- **Status: NOT RUN / BLOCKED.** README: "arm defined, run blocked on an Anthropic API key (the Opus driver needs one; none in this environment)". Plan: run `run_benchmark.py` twice (voidaccess arm vs webfold scrape arm) on the same 594-item public sample. No results file.

### voidaccess offline H2H (`run_h2h.py`, `results_h2h.json`)
- **Does:** compares IOC entity recall of voidaccess's own regex extractor on raw tag-stripped HTML (arm A) vs the same voidaccess regex extractor on `webfold scrape` output (arm B).
- **Is:** 8 planted-IOC synthetic dark-web-style fixtures (`fixtures/thread_0..7.html`, gold counts in `fixtures/gold.json`), types bitcoin_wallet/onion_url/email/handle/cve/malware/organization; metric micro entity recall + over-extraction noise; voidaccess run from a source clone (`VOIDACCESS_SRC`, PyPI wheel is broken: "ships 5 of the repo's modules"); `WEBFOLD_BIN` default is a `debug` binary.
- **Shows:** both arms 0.688 recall / 0.0 noise (`results_h2h.json`: `[0.688, 0.0]` for each arm). README interprets: 0.688 ceiling is the `flatten()` type-mapping, "not extraction loss". Date: registered 2026-09-30; exact run date unclear from files.
- **Covers:** Webfold `scrape` as a content layer under a downstream IOC extractor.
- **Not covered:** voidaccess's Tor search, paste sites, LLM stage, STIX/MISP export; real dark-web content; any speed/RSS; arms are not independent (arm B reuses voidaccess's extractor). Note both arms are identical by construction of the metric ceiling, so the test can only show no loss.
- **Status: RUN (voidaccess regex arm only, offline).**

### commoncrawl/news-crawl workload ("a webfold CAPABILITY")
- **Does:** Webfold `news-crawl <seeds> --out news.warc` (RSS/Atom/sitemap/Google-News discovery, frontier with per-host politeness, WARC 1.0 + CDX), single process.
- **Shows:** MEASURED 2026-10-02 live, `webfold@93993e1`: BBC News RSS seed, 20 pages in 3.91 s at ENFORCED 100 ms per-host politeness = 5.1 pages/s; burst ceiling 12.2 pages/s at 50 ms; 0 failures; first cut curl-per-URL: 5 pages/4.7 s = 1.06 pages/s (`devdex_voidaccess/README.md`). No raw artifact in this directory.
- **Not covered:** no upstream StormCrawler/news-crawl (JVM 17 + OpenSearch) was run; "H2H vs the upstream pipeline" is described as the intended bench (throughput + discovery recall on shared seeds) but only Webfold's own number exists. Consumption side is in `bench/benches/warc_bench` (`cc-sample.warc.gz`), not read.
- **Status: peer NOT RUN; Webfold-only live measurement.**

---

## 9. Peer: kernel.sh

- grep for `kernel.sh|kernel-sh|onkernel` across all assigned paths and the whole repo: **no matches**. A case-insensitive `kernel` grep in the scope returns only algebraic-kernel usage in scanner docs (Lean/Aeneas "kernel"), unrelated.
- **Status: not mentioned anywhere; not run, not planned.** (`bench/tests/kernel-contract/` exists in the repo root; I did not open it and its name is not evidence about kernel.sh.)

## 10. Peer: browser-use (and cdp-use)

- grep for `browser-use`, `browser_use`, `cdp_use`, `cdp-use` in the assigned paths: **no matches**. Whole-repo grep finds them only in `bench/tests/lexbench/` (out of scope): driver `cdp_use` (pinned `cdp-use` 1.4.5, `https://github.com/browser-use/cdp-use`), adapter `runner/scripts/adapters/cdp_use_adapter.py`, tasks `tasks/L1/cdp_use/*__cdpu.json`; README mentions browser-use as an example agent framework control path.
- **Status in competitive programme: not mentioned, not run, not planned.** In lexbench (third-party vendored bench) only the thin CDP client library, not the browser-use agent, is a driver; whether Webfold is an engine in those runs is unclear from files I read.

## 11. Peer: Browserbase (and the managed/unblocking API family)

- Only mention: `bench/peer-lanes/LANES-EXTENSION.md` section D (dated 2026-09-29): Zyte, Bright Data, Oxylabs, ZenRows, ScrapingBee, ScrapFly, Jina Reader, **Browserbase**, Browserless are all "BLOCKED - no authorized account". Rationale: no live third-party traffic without engagement, budget cap, ToS review. Intended fixtures if sanctioned: Track A 54-HTML corpus for extraction vendors, T2 50-page blocks for crawl vendors, Steel/Maxun T3 cold+warm protocol for Browserbase/Browserless. Design stops there.
- `bench/research/NEXT-BENCHES-HUBRIS.md` Lane A proposes Jina Reader as the one self-hostable managed-API peer (plan only, wave W2).
- Browserbase's `stagehand` library appears only in out-of-scope `bench/tests/lexbench`.
- **Status: NOT RUN, BLOCKED (no account).**

## 12. Peer: Lightpanda

- **Run (live) in `bench/stealth/`:** prebuilt `1.0.0-nightly.9909+f086b75d5` Linux binary run locally and probed over CDP (`bench/stealth/RESULTS.md` section 4, `bench/stealth/PROBES/results/lightpanda.cdp.json`, raw log `bench/stealth/PROBES/raw/lightpanda-serve.log` is not in the checkout).
  - Shows: `navigator.webdriver` false; `window.chrome` false; `navigator.plugins.length` 0 (Chromium 5); no WebGL; user-agent `Lightpanda/1.0` (CLI forbids UAs containing "Mozilla"); `accept-encoding: deflate, gzip, br` (Chrome `gzip, deflate, br, zstd`); canvas 2D supported (114-byte data URL); CDP server enforces a websocket Origin check; screen reports 1920x1080. Date: 2026-09-29/30 pass (engine_isolation result carries a 29 Sep 2026 Last-Modified header).
  - Not covered: TLS ClientHello capture (UNMEASURED), from-source build (BLOCKED: no `zig` 0.15.2, no nix), speed, RSS, workflow parity, T3 fixture.
- **T3/T8 browser-peer lane (same fixture as Steel/Maxun):** NOT RUN (TECHNOLOGIES.md "source capability only, not run"; PARITY-MATRIX "Lightpanda: Lanes that exist: none", says RSS should be the primary metric for this peer).
- Out of scope: `bench/tests/lexbench/README.md` Lightpanda 1.0.0-dev.321+b04c99a9 845/1,928 (43.83%).
- **Status: probed (stealth surface only); competitive T3/T8 NOT RUN.**

## 13. Peers: Playwright / Puppeteer / Selenium as drivers

- **Standalone driver-vs-Webfold lane: NOT RUN** (`TECHNOLOGIES.md` "not run as peer arms"; `PARITY-MATRIX.md`: "0 (Playwright only as Crawl4AI's engine)"; plan is to copy the Steel harness with a different driver script, same `t3_dynamic.html` fixture).
- **Used incidentally as infrastructure:** Playwright Chromium 138.0.7204.23 underneath Crawl4AI (`crawl4ai/REPORT.md`); `puppeteer-core` is the client in `steel/scripts/run_t3.mjs`; the robustness load harness drives Webfold's CDP WebSocket with k6 (`robustness/load/webfold_cdp.js`), not Puppeteer.
- **Selenium:** only appears as a stealth-probe artifact check (`cdc_*`, `__selenium*` names in `bench/stealth/PROBES/probe_page.py`) and in `LANES-EXTENSION.md` as SeleniumBase UC / undetected-chromedriver (FEASIBLE-CONDITIONAL, not installed; imports all `ModuleNotFoundError` on 2026-09-29). Selenium/Playwright/Puppeteer as pinned drivers are in out-of-scope `bench/tests/lexbench`.
- **Stealth browser extension lane (planned, nothing run):** `bench/peer-lanes/LANES-EXTENSION.md` section B: Camoufox 0.5.6 and Patchright 1.63.0 BLOCKED (heavy browser download); SeleniumBase 4.54.12 and undetected-chromedriver 3.5.5 FEASIBLE-CONDITIONAL; Botasaurus 4.0.97 UNVERIFIED-FEASIBILITY; nodriver 0.50.3 reference only. Section A protocol impersonation: curl_cffi 0.16.3, tls-client 1.0.1, scrapling 0.4.15 INSTALLABLE, NOT RUN (resolution-only probes on 2026-09-29).
- **Status: NOT RUN.**

## 14. Peers: Scrapy, Crawlee, Colly

- **Does/Is:** only listed as applicable T1/T2/T4/T7 (Scrapy), T2/T3/T4/T7 (Crawlee), T1/T2/T7 (Colly) peers in `TECHNOLOGIES.md` and `VALIDATION-BACKLOG.md`. No pin, adapter, fixture or result found (`PARITY-MATRIX.md`: "none ... no adapter code found in this audit's scope"). Plan: reuse T2 50-page local corpus and the Crawl4AI driver template.
- **Also:** Nutch and StormCrawler (`LANES-EXTENSION.md` section C) BLOCKED: `which mvn` not found on the 2026-09-29 host (JDK 21.0.11 present); StormCrawler also needs Elasticsearch, none in `docker-compose.yml`.
- **Status: NOT RUN (Scrapy/Crawlee/Colly unmeasured; Nutch/StormCrawler BLOCKED by missing Maven).**

## 15. Peers: trafilatura, selectolax (and other main-content extractors)

- **TECHNOLOGIES.md/PARITY-MATRIX.md say "not run"; that is stale.** `bench/external-eval/` (see section 17) actually ran trafilatura (plus readability-lxml, readability.js 0.6.0, justext, boilerpy3, newspaper4k, goose3, resiliparse, html_text, and a naive baseline) against published benchmarks, with Webfold as one of the tools. This is a content-extraction-quality comparison on external data, not the planned T1 matched lane.
- **selectolax:** NOT RUN (only mentioned in `TECHNOLOGIES.md`, `VALIDATION-BACKLOG.md`, `PARITY-MATRIX.md`, `REGRESSION-PLAN.md`; grep of `bench/external-eval/scripts` finds no use). Intended: parser-only timing on Track A corpus.
- **Status: trafilatura RUN (external-eval); selectolax NOT RUN.**

## 16. Peers: Heritrix, Wayback Machine, Common Crawl; archive lanes (`bench/peer-lanes/ARCHIVE-LANE.md`, written September 2026, probes dated 2026-09-29)

- **Does:** inventories Webfold's WARC surface (`webfold warc`, `webfold dump` in `bench/webfold/src/main.rs`; readers parse only `Content-Length` and `WARC-Type`, zero references to `WARC-Target-URI`, `WARC-Date`, `WARC-Record-ID`, `WARC-Truncated`) and defines new lanes. Document states "No new lane was run."
- **Evidence that exists (sibling checkout, not in repo):**
  - w5 Common Crawl demo: real 2 MiB HTTP range prefix (HTTP 206, 1863.58 ms, 2,097,152 bytes, CloudFront hit) of `crawl-data/CC-MAIN-2026-34/segments/1786091384908.68/warc/CC-MAIN-20260807101845-20260807131845-00000.warc.gz`, `warcio==1.8.1` reframed 3 complete response records, `webfold md` per record 4.73-8.44 ms, RSS 3,076-3,404 KiB; `webfold warc --threads 1` on 3-record WARC 7.50 ms, 3,788 KiB. Self-disclaimer: "nonempty output is a wiring check, not judged extraction accuracy". Date 2026-09-14.
  - w6 Heritrix: real Heritrix 3.17.1 on synthetic loopback fixture, captured 4/4 pages to `.warc.gz`, readable by warcio; elapsed includes JVM startup; no Webfold conversion stage; no throughput claim. Earlier attempts BLOCKED (inotify, Berkeley DB DiskLimitException 5 GiB needed, about 199 MiB free).
  - w6 Wayback: availability request HTTP 429, no Retry-After, stopped before Webfold (`FAILURE-LEDGER.json` `wayback-http-429`). Replay UNVERIFIED.
- **Planned lanes (all NOT RUN):** A-1 WARC read parity Webfold vs warcio==1.8.1 on the 54-fixture HTML corpus repackaged as WARC (INSTALLABLE, NOT RUN; expected to expose the missing `WARC-Truncated`/`Record-ID`/`Date` parsing); A-2 Heritrix 3.17.1 (binary present, RUNNABLE) vs browsertrix-crawler (FEASIBLE-BLOCKED-ON-PULL, image not pulled, must pin tag+digest), N=50 pages like T2; A-3 pywb==2.10.0 replay parity (INSTALLABLE; openwayback BLOCKED, no Maven); Common Crawl bounded ingest N=5 segments (contingent on re-verifying `data.commoncrawl.org`).
- **CTI-4** (`CTI-LANE.md`): CDX query to WARC record byte-exact, peer `cdx_toolkit` + `warcio`; designed, NOT RUN.
- **Webfold-side later change noted in CTI-LANE section 7:** WARC writer + CDX sidecar closed in `webfold#10`; Tor transport `webfold#14`; `webfold capture`; claims not independently measured in these files.
- **Status:** Heritrix = measured as capture-only loopback (no comparison); Wayback = BLOCKED (HTTP 429); Common Crawl = Webfold-only 3-record wiring check; Wayback/CC/Heritrix competitive lanes NOT RUN. `bench/research/NEXT-BENCHES-HUBRIS.md` Lanes I and J propose the CC and Wayback lanes (plan only).

## 17. Peer: WeasyPrint

- **Does (intended):** p1 demo compares Bedrock `htmlfold` PDF rendering vs WeasyPrint on three matched fixtures.
- **Status: BLOCKED.** `FAILURE-LEDGER.json` `bedrock-htmlfold-enospc`: p1 `result.json` BLOCKED, reason "Build or configure executable: .../cargo-target/release/htmlfold"; the Bedrock build failed with ENOSPC. "WeasyPrint capability is source-documented only." No PDF timing, layout or visual result (`RECORDING-STATUS.md`, `TECHNOLOGIES.md`). Also Webfold's own CDP `Page.printToPDF` is unsupported (Capability probe).

---

## 18. Scanner peers and CTI/archive lanes (`bench/peer-lanes/`)

All of this is design + classification. `INTERNET-SCAN-LANE.md`: "No scan lane was run and no host was scanned." `CTI-LANE.md`: "No lane below was run. No onion service, leak site, forum or paste site was contacted."

### Scanner product-surface classification (`results/internet-scan-2026-09-30.txt`, `INTERNET-SCAN-LANE.md` section 1)
- **Does:** `webfold-scanner scan <repo> --packs bench/peer-lanes/packs` with `packs/internet-scan.yaml` (`internet-scan@v1`) over shallow clones; classes PORT_SCANNER, L7_GRABBER, DNS_ENUM, FINGERPRINT_DB, TLS_FINGERPRINT, GEOIP_ASN, CT_LOG, SCAN_PLATFORM. Hand-checked rows.
- **Is:** 19 repos (heads/date in file, pass run 2026-09-30): zmap/zmap `9c28f45` PORT_SCANNER (conf medium, 7 rows); masscan `94e118c` PORT_SCANNER (medium, 1; AGPL-3.0); projectdiscovery/naabu `88bbcd0`; zmap/zgrab2 `a123179` (~30 protocol modules); stanford-esrg/lzr `fe26000`; httpx `d3b9d3d`; tlsx `ffe1cfe`; zmap/zdns `ed0c479`; dnsx `7228e47`; nmap/nmap `11fd5e7` FINGERPRINT_DB (nmap-service-probes 11,969 `match` lines; NPSL licence); rapid7/recog `2d19677` (51 evidence rows, 52 XML DBs, BSD-2); nuclei `54f9310`; salesforce/jarm `e00ad79`; FoxIO-LLC/ja4 `16b96d9` (split licence: JA4 client BSD-3, JA4S/H/X/T/SSH FoxIO License 1.1 with competing-use clause); d-Rickyy-b/certstream-server-go `6ae7d17`; owasp-amass/amass `79299dc`; maxmind/GeoIP2-python `21dfc89` (DB separately licensed); ivre/ivre `92f0c5d` SCAN_PLATFORM + PORT_SCANNER + TLS_FINGERPRINT (63 rows, GPL-3.0, "closest whole-product peer"); smicallef/spiderfoot `0f815a2` (last commit 2023-11-05, stale). Shodan/Censys are explicitly not used as a data feed.
- **Shows:** category decomposes into five separable engines plus one platform (IVRE); licence spread is the constraint. Scanner defects found (recorded, not fixed): transitive Go deps over-tag (httpx/nuclei tagged CT_LOG via tlsx), substring-match hazard.
- **Not covered:** nothing executed against any scanner; no performance comparison.
- **Status: classified only (no peer run).**

### Scanner feature parity matrix (`SCANNER-PARITY.md`, code status from webfold branch `claude/festive-goldberg-08rdyb` as of 2026-09-30)
- **Does:** feature-by-feature table, 23 rows, ZMap/masscan/RustScan/naabu/nmap/ZGrab2 vs Webfold scanner. 
- **Shows:** by author's count "7 DONE, 8 PARTIAL, 7 MISSING" of 22 capability rows, about 50% of incumbent capability surface. DONE: address permutation, SYN build + RFC 1071 checksum, raw-socket send (loopback-verified, needs CAP_NET_RAW), raw reply capture, port-state classification, dedup key, worker sharding. MISSING: high-rate async engine (11), TCP connect scan (13), non-HTTP L7 grab (15), OS detection (17), JARM/JA4 (19), IPv6 (21). Row 23 "formal correctness guarantees" ours only. This is self-assessment from code/docs, not a measured head-to-head.
- **Status: feature gap analysis; no peer binary run.**

### Scanner test harness (`SCANNER-TEST-HARNESS.md`)
- **Verified in ordinary container:** `cargo test --features scan` 13 tests (target planning, RFC 1071 checksums, wire::sweep over mock transport, real loopback UDP socket); `scan-raw` raw end-to-end test is `#[ignore]`; kernel properties "checked numerically". **Blocked:** raw-socket E2E (needs CAP_NET_RAW, noted this container happened to have it), any non-loopback probe (needs authorized range), Lean proof check (no Lean/Aeneas toolchain; "treat the Lean theorems as stated-and-numerically-confirmed, not machine-checked"). Harness A/B/C recipes given.
- **Status: Webfold-only tests; peer comparison NOT RUN.**

### Scanner clean-room plan (`SCANNER-CLEANROOM-PLAN.md`)
- Method doc: model incumbents' logic (ZMap/masscan permutation, RustScan batching, ZGrab2 state, ZDNS, recog/nmap) as Aeneas-translatable no_std kernel, prove in Lean 4 (v4.31.0), re-implement from apeiron + hashtrinity. Not a benchmark.

### Internet-scan lanes IS-1..IS-7 (all UNMEASURED, design only)
- IS-1 L7 grab vs zgrab2 on local containers; IS-2 mass-DNS vs zdns/dnsx on local zone; IS-3 fingerprint coverage vs recog/nmap-service-probes; IS-4 TLS fingerprint vs jarm / JA4-client (JA4+ server excluded for licence); IS-5 GeoIP/ASN vs geoip2 on MaxMind test DBs; IS-6 redaction gate on scan output (mandatory, gates all others); IS-7 result store vs IVRE (iotadb). Gate: authorized local range only. Zmap and masscan are not planned to be executed at all (no lane compares to their throughput; Mpps "MISSING").

### CTI lane peers (`results/cti-scan-2026-09-30.txt`, `CTI-LANE.md` section 1)
- **Does:** `cti@v1` fingerprint pack classification of 12 repos (pass 2026-09-30). Rows: MISP/MISP `fb54b3e` TI_EVENT_HUB (high); OpenCTI `eb9b96e` TI_GRAPH + RULE_ENGINE (high, 13 rows); ransomware.live `0bc8afd` TOR_COLLECTOR (medium, 32 rows, 154 per-group parsers); JarryShaw/darc `61293f7` TOR_COLLECTOR; KatrielMoses/voidaccess `be276d1` CTI_FEED_CLIENT (medium); XposedOrNot-API `9d587db` CTI_FEED_CLIENT; VigilantOnion `6c98216` (2023); TorCrawl.py `2fb5d78`; TorBot `1cc500f` MISS; OnionIngestor `b05599b` MISS (2020); Open-Source-Threat-Intel-Feeds MISS (expected); dark-web-osint-tools MISS (expected).
- **Shows:** only MISP/OpenCTI are platforms; none of the collectors ship document converter, change-diff model, PII redaction, or content-addressed history. Scanner gaps: exact-name `requirements.txt` only, source patterns not matched in YAML/INI, substring dependency match (first run produced 9 false TOR_COLLECTOR rows).
- **Test run (MEASURED 2026-09-30, Webfold-only):** branch `feat/tiered-algebraic-extraction` head `60ac8ce`: `red_team_stress` 14 passed, `firecrawl_compat` 33 passed (main has 31), `real_world_stress` 9 passed, `flaresolverr` unit tests 3 passed. Does not re-run `bench/stealth/PROBES` (P0.1/P0.2 closed at unit level, UNMEASURED at probe level).
- **Lanes CTI-1..CTI-7 (all UNMEASURED, designed):** CTI-1 leak-site listing extraction + delta vs ransomware.live per-group parsers (can run offline from saved HTML); CTI-2 forum revision model vs darc raw archive; CTI-3 advisory to IOC vs `iocextract`/`ioc-finder` (Webfold has no dedicated IOC extractor, gap); CTI-4 CDX to WARC vs `cdx_toolkit` + `warcio`; CTI-5 feed ingest (URLhaus, CISA KEV, ransomware.live API); CTI-6 redaction gate (mandatory); CTI-7 rule matching sangsec vs yara-python/pySigma. Hard boundaries: no live dark-web, synthetic fixtures only.
- **Companion check (`verify_darkweb_chain.sh`, `packs/darkweb-iocs.yaml`):** script that runs `webfold-scanner` over sangsec, corpusforge, domain-ontologies repos and asserts classes IOC_RULES/ONTOLOGY/ORCHESTRATION/STIX_EXPORT/REDACTION_GATE/COMPLIANCE_TSV; skips with exit 2 if scanner not on PATH; no retained output in this directory. Not a peer comparison.
- **Status: classification run; no peer behavioural run (voidaccess offline arm is the only CTI-peer execution, section 8).**

---

## 19. Webfold self-tests inside competitive/ (capabilities, contract_checks, robustness, verification)

### capabilities/ (T8 Webfold capability baseline), `probe.py`, `summary.json`, `results/20260914T143253Z/`
- **Does:** lists MCP tools of `webfold-mcp` and sends three raw CDP methods to `webfold headless serve`.
- **Shows (UTC 2026-09-14T14:32:53Z):** EXPOSED: `webfold_fetch_json`, `webfold_headless`, `webfold_search_json`, `webfold_social_search`, `webfold_pdf`; NOT_EXPOSED: `extract_structured`, `sitemap_map`, `crawl_start`; CDP `Browser.getVersion` responds (product `Chrome/145.0.0.0`, revision `@webfold`); `Page.printToPDF` and `Page.captureScreenshot` return -32601. Binary sha256 `webfold` `5b25f139...d4b5`, `webfold-mcp` `85ea00de...c0fbe`. Performance and cost UNMEASURED. NB: `RESULTS.md` says "seven MCP tools" exposed (includes `webfold_serp_normalize` and `webfold_workflow` added later); this probe's file lists only 5 of its 8 probed names EXPOSED.
- **Status:** Webfold self-probe, no peer.

### contract_checks/run_workflow_contracts.py
- **Does:** CLI + stdio MCP conformance for the dynamic workflow contract. Cases: `compact_t3_full_result`, `sequential_where_what_full_result`, `maxun_original_reverse_rules` (verdict `unsupported_reverse_rule_parity`), negatives `missing_click`, `wait_timeout`, `invalid_regex`, `unsupported_action` (hover), `extraction_null_and_order`, `same_url_goto_reset`, `explicit_capture_order`, MCP `mcp_initialize_and_tools_list`, `mcp_top_level_workflow_array_retains_params`, `mcp_legacy_object_envelope`, `mcp_transport`.
- **Shows:** nothing retained: default output `workflow-contract-evidence.jsonl` does not exist (HARNESS-MAP: "script real, zero retained output"). CONTRACTS.md/PLAN.md claim "5/5 local conformance"; that refers to the Maxun-shaped click/extract runs, not this script's output.
- **Status: script real, not evidenced.** Note `maxun_original_reverse_rules` verdict implies Webfold does not support Maxun's original reverse-order rule semantics.

### robustness/ (k6 load against `webfold headless serve`), `README.md`, `RESULT-20260915.md`
- **Does:** k6 v1.7.1 loops `Target.createTarget`, `Page.navigate`, `Runtime.evaluate` of `#marker`, `Target.closeTarget` over the Webfold CDP WebSocket against a Python fixture server (`/ok`, `/redirect`, `/slow`, `/malformed`, `/rate429`, `/unavailable503`, `/truncated`). Profiles smoke (30 s), normal (65 s), spike (50 s), stability (75 s), recovery (65 s); full-soak 2 h opt-in, NOT run. Candidate from commit `7bbd0eb` plus local fixes, isolated build.
- **Shows (first batch):** smoke 14/14 completed, 10/12 content, 12/14 task; normal 214 iterations, 153/183 content, 184/214 tasks; recovery 225 iterations, 117 dropped, p95 5,473.2 ms; spike 303 iterations, 76 dropped, p95 5,003 ms; stability 301 iterations, 258/301 tasks. After adding `Page.navigate.responseCode`/headers and an eight-permit navigation gate (queue wait 1.5 s, error -32005): smoke `20260915T090801Z` 14/14 task and status, p95 642.4 ms; normal `20260915T090817Z` 214/214, p95 528.35 ms; recovery `20260915T090932Z` 249 completed, 93 dropped, 246/249, p95 5,002 ms; spike `20260915T091050Z` 314 completed, 66 dropped, 307/314, p95 4,989.95 ms; stability `20260915T091150Z` 301/301, 0 dropped, p95 586 ms. Zero CDP protocol/WebSocket errors in all. Full library suite 186/186. (`robustness/RESULT-20260915.md`; the `results/` directory is gitignored and absent in this checkout, so raw run files could not be inspected; HARNESS-MAP says 10 run dirs exist elsewhere.)
- **Covers:** Webfold CDP server under load, 429/503 body handling, truncated response error, backpressure. **Not covered:** any peer; Webfold HTTP API (none); k6 vs a peer browser service; soak; the other R1-R10 items.
- **Status:** Webfold-only; overload profiles still fail thresholds; steady profiles pass.

### verification/
- `build-provenance.json`: compile-only `cargo test --offline --lib --no-run`, local path patches of hashtrinity/bedrock/transcode/ruler, `ruler-layout-only` copy with missing mod declarations removed, exit_code 0, 88.013 s, disk free before 29,516,873,728 / after 28,977,119,232 bytes. `ruler-layout-only.patch` strips `pub mod crossterm; image; terminal; tui; ratatui_compat` from `ruler/src/lib.rs`. A 407 KB `build.log` is mentioned by HARNESS-MAP but not present in this checkout. Not a peer test.

---

## 20. Stealth (`bench/stealth/`), `RESULTS.md`, `STEALTH-PARITY-PLAN.md`, `SURFACES.md`, `PROBES/`

### Probe battery (what each probe is and its sites)
- **No third-party probe sites or anti-bot vendors were used.** Every probe target is a local fixture server or local listener: no CreepJS, no Cloudflare/DataDome/PerimeterX test pages, no browserleaks. `RESULTS.md` BLOCKED table: "Real anti-bot-vendor scoring (Cloudflare/DataDome/PerimeterX-class) for any engine" BLOCKED, out of scope without an engagement.
- `PROBES/capture_clienthello.py`: raw local TCP listener captures the TLS ClientHello bytes before handshake and computes JA3 independently; targets: curl-with-Webfold-profile flags, plain curl, real Chromium 149.
- `PROBES/probe_page.py` + `cdp_probe.py` (+ `diag_cdp.py`): serves a page that reads ~15 navigator/window properties (webdriver, userAgent, platform, languages, plugins, `window.chrome`, screen, `cdc_*`/`__webdriver*`/`__selenium*`/`__driver*`/`__fxdriver` artifacts, canvas/WebGL) and drives a CDP endpoint to read `window.__FP__` via `Runtime.evaluate`.
- `PROBES/engine_isolation/{no_webdriver,read_webdriver,define_webdriver}.html` + `run_engine_isolation.py`: three tiny pages isolating which JS construct breaks Webfold's engine.
- Header probes (`echo-headers` fixture) for Lightpanda's request headers.
- Results files: `chromium.cdp.json`, `chromium.report.json`, `chromium-real.clienthello.json`, `webfold-curl-args.clienthello.json`, `curl-plain-baseline.clienthello.json`, `engine_isolation.json`, `lightpanda.cdp.json`, `webfold-stealth.cdp.json` and `webfold-nostealth.cdp.json` (both `status: NO_RESULT`).

### What the probes show (earlier baseline, 2026-09-29; engine versions: chromium 149.0.7827.102, curl 8.15.0/OpenSSL 3.5.6, webfold 0.1.0, lightpanda 1.0.0-nightly.9909+f086b75d5)
- TLS: Webfold proxy-path `TlsProfile::chrome_145()` via curl: JA3 `dd10221544ad1e67215a69b9bac18d81`, 15 cipher suites, 13 extensions, 3 point formats, no GREASE; real Chromium 149: one instance JA3 `a545d0fcfdc6ff0a22c74c35d5f1f917`, 16 suites incl. GREASE, 17 extensions incl. GREASE+ECH+ALPS+SCT, 1 point format (Chrome randomizes extension order so JA3 is not stable); plain curl: JA3 `7587a1ac9a4f17b4e4e5fe226716f4df`, 30 suites. Webfold default no-proxy rustls path: UNMEASURED (source-traced as never using `TlsProfile`). Lightpanda and Obscura TLS: UNMEASURED.
- Navigator surface: Chromium webdriver false, window.chrome true, plugins 5. Webfold: BLOCKED because its engine cannot complete navigation of a script that reads `navigator.webdriver` and writes a computed DOM value. Lightpanda: see section 12.
- Engine isolation (webfold with and without `--stealth`, identical): `document.title = "<literal>"` OK (200); `document.title = "<literal>" + navigator.webdriver` fails with "lift stmt: unsupported DOM assignment value for document.title"; `Object.defineProperty(navigator,'webdriver',{get(){...}})` fails with "eval stmt: cannot apply function to Str(\"navigator\")". Conclusion: every one of Webfold's 12 stealth spoofs relies on `Object.defineProperty` on DOM-backed objects (P0.1).
- Other confirmed Webfold defects (source + execution): `navigator_spoof()` is a JS SyntaxError at `stealth.rs:208` (`node --check`); `headless serve --stealth` is a no-op (P0.2: `StealthConfig::new()` never `.enable_all()`); `StealthFlag::WebGpu` dead; `TlsProfile.sigalgs` and `BrowserConfig.tls_profile` unused.
- Handover follow-up (2026-09-30, `RESULTS.md` top section): P0.1 `test_red_team_define_and_read_webdriver_in_engine` passes at `60ac8ce1789bc2f6100a76dcc42fda7ebb64bdbd` (title equals `OK_READ_WEBDRIVER:undefined`), red-team suite 14/14; P0.2 fixed by source inspection (`stealth.enable_all()` before `Engine::with_stealth`, graded "anchor"); hidden void element fix at `3f5a445c3551e95bb7086177c8a9d4c1a7c3ef88`; check/controls/red-team scripts exit 0 but Lean axiom audit finds `propext`, `Quot.sound`, `Classical.choice` so zero-axiom claim not made; Wikipedia 1.05 MB / 893 blocks / 191 KB Markdown / 9.6 ms is "historical, not independently re-measured". Probes were NOT re-run against the fixed branch, so P0.1/P0.2 remain UNMEASURED at probe level (CTI-LANE 3a). The full CDP fingerprint matrix, TLS captures and third-party browser comparisons "have not been repeated".
- Obscura (h4ckf0r0day/obscura): UNMEASURED live (no binary); characterized from `obscura-benchmark`'s `stealth-bench/run.py` source in SURFACES.md section 6. Also UNMEASURED for all engines: HTTP/2 pseudo-header order, IP/behavioral dimensions (mouse/scroll/timing), anti-bot vendor scoring.
- **`STEALTH-PARITY-PLAN.md`** ranks fixes: P0.1, P0.2, P1.1 (SyntaxError), P1.2 (TLS spoof proxy-path only), P1.3 (JA3 not Chrome), Tier 2, Tier 3 (WebGpu, profile rotation).
- **Peers in stealth:** Chromium 149 (reference), Lightpanda (live), Obscura (source-characterized), plus curl baseline. Not browser-use/Browserbase/Camoufox etc. (planned in `bench/peer-lanes/LANES-EXTENSION.md` sections A/B, not run).
- **Contradiction:** `bench/stealth/PROBES/README.md` says the Webfold curl cipher string "is unknown ... reproduced three times", and `bench/peer-lanes/LANES-EXTENSION.md` section A repeats "curl rejects ... never sends a ClientHello (MEASURED, reproduced 4x)" and uses it as the known-bad negative control; but `bench/stealth/RESULTS.md` section 1 says that claim "is directly contradicted by this pass's own live run", and `PROBES/results/webfold-curl-args.clienthello.json` has `status: OK` with 15 cipher suites. The raw JSON supports RESULTS.md; the LANES-EXTENSION negative control is therefore invalid as written.

---

## 21. bench/parity-harness/ (`HARNESS-MAP.md`, `PARITY-MATRIX.md`, `REGRESSION-PLAN.md`, 2026-09-29 inventory)

- **Does:** read-only inventory and plan; no harness re-executed. HARNESS-MAP section 0 integrity findings: (1) "~333 tests" in `bench/webfold/tests/` does not match: 40 `#[test]` there (31 `firecrawl_compat.rs`, 9 `real_world_stress.rs`), 396 repo-wide; (2) STRUCTURED-CONVERSION.md Track E headline diverges from raw for 2/5 configs (claims 26,646,157 bench/docs/s, raw 19,778,830.95); (3) `serp-vs-openserp-2026-09-25.json` and `ocr-vs-incumbents-2026-09-27.json` lack `.provenance.json`; (4) Firecrawl pinned to two different commits across harnesses (`firecrawl/html-extractor@0a2b7432a20e356c2254f17e1b0acb2e79d88917` vs `firecrawl/firecrawl@51bdd34f...`); (5) OpenSERP parity in three places, fixture-count mismatch 17 vs 19 (I confirmed: `webfold-serp-perf.jsonl` 17 rows, `openserp-perf.jsonl` 19 rows, `raw/perf/summary.json` per_engine sums to 17); (6) FAILURE-LEDGER and VALIDATION-BACKLOG stale vs robustness; (7) `contract_checks` and `needle/` scripts have zero retained execution evidence; (8) Track A provenance records 6 dirty files in webfold and 8 in bench; (9) `superdocuments/tests/` has fixtures only, 125 tests live in `src/`, none compare to a named incumbent; (10) FAILURE-LEDGER has 19 open items, 0 resolved; (11) no CI wiring anywhere.
- **PARITY-MATRIX.md:** per-incumbent "lanes that exist / missing / what a full harness needs" for Firecrawl (3 unreconciled lanes), Crawl4AI (T2 only), Maxun (T3 + T4 stub), OpenSERP (most complete, duplicated), Steel (cold + warm + quick actions), Scrapy/Crawlee/Colly (0), Playwright/Puppeteer (0), Lightpanda (0), Heritrix3 (partial), trafilatura/selectolax (0; "same-day task" recommended first). Addenda for CTI peers and internet-scan peers (no parity run).
- **REGRESSION-PLAN.md:** fixture registry, provenance discipline, saved-vs-live oracle policy, three-column REG-1 rule (quality / latency / RSS + baseline), 5-sample single-seed ban, build order for 12 unmeasured peers. Plan only.
- **Per-track facts quoted from HARNESS-MAP (not re-verified, raw files outside my paths):** Track A 54 HTML fixtures vs Firecrawl html-extractor: Webfold 0.955 mean quality, 119/121 expected lines, 80/90 forbidden-absent (truncated in my read); Track B 45 document fixtures vs `firecrawl/anydoc@261fc257...` about 5.6x hot; Track C calamine fork digests match 17/17 and 12/12; Track D DocumentCache warm speedup 3.5x-11.8x; Track F.7 vs Pandoc 3.1.11.1 and MarkItDown 0.1.8; F.9 Firecrawl re-measure 19.3x; OCR vs 6 incumbents (tesseract_direct, pdftotext, pandoc, markitdown). Those are in `bench/`, covered by another catalog.

---

## 22. bench/external-eval/ (main-content extraction vs open-source baselines on public benchmarks; round 5)

- **Does:** scores Webfold's main-content extraction (`webfold scrape <file> <base> --json`, markdown field, no flags) against 9 extractors on 8 published benchmark families with each benchmark's official metric, calibrating each against published numbers.
- **Is:** `bench/scripts/run_all.sh`, `run_extract.py`, `score_all.py`, `score_sh.py`, `webmainbench_eval.py`, `run_readability_js.py`, `calib_*.py`; data not committed (`data/` gitignored). Identical decoded HTML to every tool. Machine: 4 vCPU Xeon 2.80 GHz, 15 GB, shared with other agents (runtimes "indicative"). Webfold binary `/home/user/wfx/eval-bin/webfold` v0.1.0 sha256 `966fe7f7...b652` built from `origin/main` `2492ebeccbd7e86ac6bd48ae065bfba9fbc51bdf` (2026-10-14 23:52 UTC), binary mtime 2026-10-15; dirty-tree status unverified. Baselines: trafilatura 2.3.1 (unpinned) and 2.0.0 (pinned), readability-lxml 0.9/0.8.4.1, readability.js 0.6.0, justext 3.0.2, boilerpy3 1.0.7, newspaper4k 0.9.6, goose3 3.1.22, resiliparse 1.0.9, html_text 0.7.1, html2text. Date: round 5, data fetched 2026-10-15; calibration table references a trafilatura doc dated 2026-10-02; exact final scoring date unclear from files.
- **Shows (all from `bench/external-eval/results/summary.md`; Webfold vs trafilatura):**
  - ScrapingHub 181 pages, F1: Webfold 0.7957, trafilatura 0.9598, readability 0.9548; Webfold precision 0.6702, recall 0.9790; median ms/page 7.0 vs 24.1.
  - trafilatura internal eval 990 docs (tuned for trafilatura): F1 Webfold 0.7503, trafilatura 0.9261.
  - WCXB test 511 pages word F1: Webfold 0.8126 (CI 0.7945-0.8312), trafilatura 0.8632, readability.js 0.8283, resiliparse 0.7909; WCXB dev 1,497: Webfold 0.7794, trafilatura 0.8228.
  - Webis WCEB ROUGE-LSum macro (8 sub-datasets, 3,985 pages): Webfold 0.737, trafilatura 0.885, readability 0.892; best Webfold subset cleaneval 0.864 (trafilatura 0.857).
  - DANIEL multi CLEANEVAL F: Webfold 46.29, trafilatura 80.69, html_text 44.87.
  - Polish tsolewski news/forums F: Webfold 0.7137 / 0.6011, trafilatura 0.8821 / 0.6565.
  - WebMainBench 545 (official toolkit `9d991bd`, use_llm=False): text_edit Webfold 0.6877 (as delivered `webfold_asis` 0.5032), trafilatura md 0.7868; code_edit Webfold 0.7902 vs trafilatura 0.1801; table_edit Webfold 0.3493 vs 0.1694; formula_edit 0.3128 vs 0.2910 (not comparable to published).
  - Speed: single-thread ScrapingHub median 6.5 ms/page, 137.48 pages/s (Webfold) vs trafilatura 21.2 ms, 37.43 pages/s; resiliparse 1.6 ms, 445.89 pages/s; WebMainBench single-thread extraction 63.12 pages/s Webfold vs 13.81 trafilatura md.
  - Calibration: many reproduced within tolerance (e.g. ScrapingHub trafilatura 0.9575 vs 0.958; WCEB macro 0.8892 vs 0.8835; WebMainBench text_edit 0.7868 vs 0.7826, code_edit 0.1801 exact), open gaps listed (WCXB readability, PL news +0.0264, DANIEL trafilatura +5.0, table_edit +0.0492).
- **Covers (Webfold features):** `scrape` main-content extraction + Markdown for text/code/tables, CLI robustness to non-UTF-8 (rejected: trafeval 27/990, PL news 3/20, PL forums 6/15 as delivered).
- **Not covered:** WebMainBench full 7,809 pages (not run, disk), table_TEDS and overall (APTED missing), formula calibration, crawling, JS, search. Honest limitation: single-page `scrape` keeps all blocks (`blocks_content` equals `blocks_total` on 16 checked pages), so precision is low.
- **Net reading:** Webfold is faster but less accurate than trafilatura/readability on these external benchmarks (the opposite of the quality-first claims elsewhere); this directly bears on the PLAN.md T1 gate of 0.98 F1 that no run has met.
- **Status: RUN (extractor peers incl. trafilatura); this contradicts "trafilatura not run" in TECHNOLOGIES.md.**

---

## 23. bench/research/ (`NEXT-BENCHES-HUBRIS.md`, `WEBFOLD-FINDINGS.md`)

- `NEXT-BENCHES-HUBRIS.md`: planning doc of 12 unrun lanes A-L (Jina Reader, Docling, Marker, Unstructured.io, MarkItDown, MinerU, Surya + olmOCR, T4 LLM-extract baseline vs GPT-4o-mini/Claude Haiku/Ollama, Common Crawl ingest, Wayback replay, arXiv T6, Lean-proof T8 evidence) with sequencing waves W2-W9 (about 9 wave-days). Each lists a hoped-for headline ("N x faster, M x less RSS"); all are placeholders with no numbers. Its Lane B text re-uses the 33.69x Firecrawl figure as if settled. Status of every lane: NOT RUN.
- `WEBFOLD-FINDINGS.md`: migrated notes from `Ptyktos/research`: persona-8b-matraix claims "accepted-result rate 1.0, p95 wall 2.939 ms, baseline raw HTML marker rate 0.0" on n=6 (different harness, not comparable to CLI wall-clock, flagged open); a PMF gap: Webfold price records (currency + stale `as_of` validation) `UNVERIFIED - Webfold was not invoked`; value-proof status: speed measured, accepted-result rate and operator minutes saved still open. No peer run.

## 24. bench/governance/ (`README.md`, `STANDARD.md`, `FIRST-RUN.md`, `bin/ptyktos-governance-check`)

- **Does:** repo-agnostic Definition-of-Done standard (five pillars, evidence grades, Arc Block) extracted from `webfold-ai/webfold` PR #3, with a 7-check script (a AGENTS.md DoD, b proof/lakefile 0 axioms/sorries + `lake build`, c `check.sh` gate, d `controls.sh` BASELINE-MUTANT-RESTORE, e perimeter file length <=1500 and fan-out <=12, f performance claims need evidence pointer, g Arc Block in commits).
- **Shows (`FIRST-RUN.md`, 2026-09-29):** exit 1 on all three repos: webfold (a FAIL, b FAIL timeout, c FAIL, d FAIL, e FAIL, f WARN 12, g WARN 15/15), superdocuments (all FAIL, f WARN 1, g WARN 15/15), webfold (a-d FAIL, e N/A, f WARN 7, g N/A).
- **Peers:** none. This is an internal conformance lane, not a competitive benchmark. Not covered: any peer comparison; claims check is warn-only by default.

---

## 25. Features of Webfold exercised across these benchmarks (coverage map)

| Webfold feature | Where exercised against a peer | Where exercised Webfold-only | Not exercised |
|---|---|---|---|
| `scrape` main-content to Markdown (static HTML) | Firecrawl converter T1 (1 page); Crawl4AI T2 (250 docs); external-eval vs 9 extractors (about 8,000+ pages across benchmarks) | Crawl4AI T1 component | independent-gold T1 gate (0.98 F1) unmet/untested |
| Concurrent local HTTP fetch | Crawl4AI T2 at 4 in flight | | 8 concurrent, whole-stack RSS, batch CLI (none exists) |
| SERP parse (`serp`, six engines) | OpenSERP 19 fixtures exact + in-process perf | | live queries (T6), `search` live providers (w4 only classified outcomes) |
| Dynamic workflow (`workflow`, goto/click/wait/eval/extract) | Maxun core, Steel (different scopes) | contract_checks (no evidence) | hover/other actions, Maxun reverse-rule semantics, record-ID extraction |
| Headless CDP server | Steel (as comparator for session API), stealth probes (Chromium, Lightpanda) | robustness k6 | screenshot, print-to-PDF (unsupported), Lightpanda/Playwright T3 |
| Structured extraction (T4) | none (Maxun T4 stub) | | `extract_structured` MCP tool not exposed |
| Crawl/sitemap/recrawl (T7) | none | news-crawl 20 pages 3.91 s (2026-10-02, BBC RSS) | sitemap_map, crawl_start not exposed; Scrapy/Crawlee/Colly not run |
| WARC read/write/Common Crawl | none (planned vs warcio/pywb/Heritrix) | w5 3 records; `warc_bench` | A-1/A-2/A-3 lanes |
| Stealth/TLS impersonation | Chromium 149 reference, Lightpanda, curl baselines (surface probes) | engine isolation | anti-bot vendors, other stealth browsers, HTTP/2 order |
| IOC/CTI extraction | voidaccess regex downstream (8 fixtures) | | CTI-1..7, dedicated IOC extractor (open gap) |
| Port scanning / DNS / fingerprinting | none (classification only) | 13 unit tests, loopback only | all IS lanes |
| MCP / CLI surface | capability probe | contract_checks (no evidence) | MCP protocol stress (R10) |

## 26. Not-run / blocked summary (reasons, with evidence)

- Firecrawl full stack: restricted eval + no creds (`RESULTS.json`).
- Maxun full app: never started (`firecrawl_maxun/README.md`: "a full application run still needs the documented service stack").
- Crawl4AI upstream quick profile: prepared, not used (`crawl4ai/REPORT.md`).
- DevDex: no Anthropic API key (`devdex_voidaccess/README.md`).
- NEEDLE: no run, no pin, no keys (`needle/REPORT.md` all `tbd`).
- Managed APIs incl. Browserbase: no authorized account, no budget cap, no ToS review (`LANES-EXTENSION.md` D).
- Camoufox/Patchright: heavy browser download not authorized (`LANES-EXTENSION.md` B).
- Nutch/StormCrawler: no Maven on host (`LANES-EXTENSION.md` C).
- WeasyPrint: ENOSPC building Bedrock htmlfold (`FAILURE-LEDGER.json`).
- Wayback: HTTP 429 (`FAILURE-LEDGER.json`).
- Heritrix: disk/inotify limits then loopback only (`FAILURE-LEDGER.json`).
- Scanners (zmap/masscan/nmap/etc.): authorization gate + no peer execution designed beyond fixtures (`INTERNET-SCAN-LANE.md` section 0).
- Lean proof check: no Lean/Aeneas toolchain (`SCANNER-TEST-HARNESS.md`).
- WebMainBench full set: disk (`bench/external-eval/README.md`).
- Standalone Webfold build: missing ruler modules (`FAILURE-LEDGER.json`).

## 27. Internal inconsistencies to be aware of

1. `bench/competitive/RESULTS.md` T5 row says "PERFORMANCE UNMEASURED" and the summary paragraph says "OpenSERP exposes a real Webfold parser gap", yet the same file and later files say 19/19 exact and `openserp/REPORT.md` has measured perf (dated by `bench/results/serp-vs-openserp-2026-09-25.json`). RESULTS.json `openserp_t5.status` still `FIELD_PARITY_PERFORMANCE_UNMEASURED`.
2. OpenSERP aggregate throughput: REPORT 5.45 MiB/s vs `bench/results/serp-vs-openserp-2026-09-25.json` 49.30 MiB/s; Webfold perf jsonl 17 rows vs OpenSERP 19.
3. `FAILURE-LEDGER.json` entry `k6-load-not-run` and VALIDATION-BACKLOG R11 vs `robustness/RESULT-20260915.md` (k6 runs). Also the first-batch recovery (225/117 dropped) and spike (303/76) numbers were superseded by the rerun (249/93, 314/66).
4. `firecrawl_maxun/summary.json` `webfold_same_job: IMPLEMENTATION_UNDER_REVIEW` vs RESULTS.json `MEASURED_WORKFLOW_CONTRACT`.
5. `TECHNOLOGIES.md`/`PARITY-MATRIX.md` "trafilatura/Lightpanda not run" vs `bench/external-eval/` and `bench/stealth/` runs.
6. Firecrawl pin: `firecrawl/firecrawl@51bdd34f...` (T1) vs `firecrawl/html-extractor@0a2b7432...` (Track A); and T1 33.69x vs F.9 19.3x with the doc attributing the former to warmer caches.
7. Stealth curl-rejection claim (README/LANES-EXTENSION) vs RESULTS.md + raw JSON.
8. `RESULTS.md` capability baseline says seven MCP tools; probe JSON checks eight names (5 EXPOSED, 3 NOT_EXPOSED); `bench/competitive/README.md` says "four upstream peers", upstreams.json has five.
9. `RECORDING-STATUS.md`/FAILURE-LEDGER evidence paths point at `.agent-work/...` sibling checkouts and `benchmarks/competitive/...` (old location); those raw artifacts (demo results, `verification/build.log`, `robustness/results/`) are not present here.

---

## 28. Peer summary table

| Peer | Status | Headline | Source file |
|---|---|---|---|
| Crawl4AI 0.9.3 (T2) | RUN, DIRECTIONAL | 250/250 both arms; Webfold 90.55 vs 8.19 bench/docs/s (11.74x median paired); RSS 27,284 vs 120,124 KiB | `bench/competitive/crawl4ai/REPORT.md` |
| Crawl4AI upstream quick profile | NOT RUN | prepared only; no raw output | `bench/competitive/crawl4ai/REPORT.md` |
| Firecrawl converter (T1 component) | RUN (component, 1 page) | 521,299 ns vs 15,475 ns (33.69x); Firecrawl leaks nav text, Webfold table less complete | `bench/competitive/firecrawl_maxun/REPORT.md` |
| Firecrawl full stack / scrape-evals | BLOCKED | restricted eval surface, no credentials | `bench/competitive/RESULTS.json` |
| Firecrawl LLM extract (T4) | NOT RUN (credentials) | planned alt vs GPT-4o-mini etc. | `bench/research/NEXT-BENCHES-HUBRIS.md` |
| Maxun core (T3) | RUN, core only | 5/5 "Page 2"; median 6.08 s; RSS 214,120 KiB vs Webfold workflow 7.92 ms (different scope) | `bench/competitive/firecrawl_maxun/REPORT.md` |
| Maxun full app / T4 | NOT RUN (T4 stub) | fixtures exist, no runner output | `bench/competitive/firecrawl_maxun/fixtures/maxun_t4_schema.json` |
| Steel (T3/T8) | RUN | cold 5/5 median 1,542.52 ms; warm 5/5 median 204.65 ms; scrape/screenshot/PDF HTTP 200 | `bench/competitive/steel/REPORT.md` |
| kernel.sh | NOT RUN, not mentioned | no grep hits | n/a |
| browser-use | NOT RUN, not mentioned (cdp-use only in out-of-scope lexbench) | no hits in scope | `bench/tests/lexbench/README.md` (out of scope) |
| Browserbase (+ Browserless, Zyte, Bright Data, Oxylabs, ZenRows, ScrapingBee, ScrapFly, Jina Reader) | BLOCKED, no account | design stops at "what would be needed" | `bench/peer-lanes/LANES-EXTENSION.md` |
| Lightpanda | probed live (stealth surface only); T3 NOT RUN | webdriver false, window.chrome false, plugins 0, UA `Lightpanda/1.0` | `bench/stealth/RESULTS.md` |
| Playwright / Puppeteer / Selenium (drivers) | NOT RUN as peers | no driver-vs-Webfold lane | `bench/competitive/TECHNOLOGIES.md`, `bench/parity-harness/PARITY-MATRIX.md` |
| OpenSERP (T5 parity) | RUN | 19/19 exact, six engines; six upstream parser packages pass | `bench/competitive/openserp/REPORT.md` |
| OpenSERP (in-process perf) | RUN | median 4.7x faster; 1.31 ms vs 5.64 ms geomean (aggregate MiB/s inconsistent: 5.45 vs 49.30) | `bench/competitive/openserp/REPORT.md`, `bench/results/serp-vs-openserp-2026-09-25.json` |
| NEEDLE | NOT RUN (stub) | all 15 table cells `tbd` | `bench/competitive/needle/REPORT.md` |
| DevDex | BLOCKED (no Anthropic key) | arm defined only | `bench/competitive/devdex_voidaccess/README.md` |
| voidaccess (offline arm) | RUN (regex only, 8 fixtures) | both arms 0.688 recall / 0.0 noise | `bench/competitive/devdex_voidaccess/results_h2h.json` |
| commoncrawl/news-crawl (StormCrawler) | peer NOT RUN; Webfold-only | Webfold 20 pages/3.91 s, 5.1 pages/s at 100 ms politeness (2026-10-02) | `bench/competitive/devdex_voidaccess/README.md` |
| Scrapy / Crawlee / Colly | NOT RUN | listed UNMEASURED, no adapters | `bench/competitive/VALIDATION-BACKLOG.md` |
| Nutch / StormCrawler | BLOCKED (no Maven) | design only | `bench/peer-lanes/LANES-EXTENSION.md` |
| trafilatura (+ readability, justext, boilerpy3, newspaper4k, goose3, resiliparse, html_text) | RUN (external benchmarks) | WCXB test F1 Webfold 0.8126 vs trafilatura 0.8632; ScrapingHub F1 0.7957 vs 0.9598; Webfold 3-4x faster | `bench/external-eval/results/summary.md` |
| selectolax | NOT RUN | listed UNMEASURED | `bench/competitive/TECHNOLOGIES.md` |
| Heritrix 3.17.1 | measured capture-only loopback (4/4); no comparison | JVM startup included, no throughput claim | `bench/competitive/FAILURE-LEDGER.json` |
| Wayback Machine | BLOCKED (HTTP 429) | availability 429 before Webfold; no replay | `bench/competitive/FAILURE-LEDGER.json` |
| Common Crawl | Webfold-only wiring check (3 records) | 2 MiB prefix HTTP 206; 3 responses converted | `bench/peer-lanes/ARCHIVE-LANE.md` |
| warcio / pywb / browsertrix-crawler (planned archive lanes) | NOT RUN | A-1 INSTALLABLE, A-2 FEASIBLE-BLOCKED-ON-PULL, A-3 INSTALLABLE | `bench/peer-lanes/ARCHIVE-LANE.md` |
| WeasyPrint | BLOCKED (ENOSPC on Bedrock htmlfold) | no PDF result | `bench/competitive/FAILURE-LEDGER.json` |
| zmap / masscan / naabu / zgrab2 / lzr / zdns / dnsx / nmap / recog / jarm / JA4 / certstream / amass / GeoIP2 / IVRE / spiderfoot / httpx / tlsx / nuclei (scanner/Shodan-like peers) | classified only, none executed | 19 repos classified; Webfold scanner about 50% parity (7 DONE, 8 PARTIAL, 7 MISSING) | `bench/peer-lanes/results/internet-scan-2026-09-30.txt`, `bench/peer-lanes/SCANNER-PARITY.md` |
| MISP / OpenCTI / ransomware.live / darc / VigilantOnion / TorBot / OnionIngestor / TorCrawl / XposedOrNot (CTI peers) | classified only (12 repos), lanes CTI-1..7 not run | none ship converter/diff/redaction/history | `bench/peer-lanes/results/cti-scan-2026-09-30.txt`, `bench/peer-lanes/CTI-LANE.md` |
| Chromium 149 / curl / Obscura (stealth references) | Chromium and curl captured; Obscura UNMEASURED | JA3 comparison; Webfold engine BLOCKED on `Object.defineProperty` (historical, fix tested at unit level 2026-09-30) | `bench/stealth/RESULTS.md` |
| Docling, Marker, Unstructured, MarkItDown, MinerU, Surya, olmOCR, Jina Reader | NOT RUN (plans) | placeholder headlines only | `bench/research/NEXT-BENCHES-HUBRIS.md` |
