# Benchmarks

Every benchmark number in the README, where it comes from, and how to run it again.

Three rules decide what is on this page:

1. A number is listed only when its raw output is committed in this repository (or was produced by a
   run recorded on this page). A number with no receipt does not appear in the README either.
2. Every row names the command, the fixtures, the machine, the date and the raw output. When a
   historical run did not record something (often the machine's RAM), the row says so instead of
   filling it in.
3. Timings move between runs - the verification pass of 2026-11-03 measured 15 to 100% drift on
   harnesses that could be repeated - so read ratios, not digits, and compare rows produced on the
   same machine in the same session.

The detailed per-harness inventory (what each one does, covers, leaves out and whether it is
repeatable) is [`bench/docs/BENCHMARK-CATALOG.md`](../bench/docs/BENCHMARK-CATALOG.md) with its four
reference files under [`bench/docs/catalog/`](../bench/docs/catalog/). This page is the index of
numbers, not a second copy of that catalog.

## Re-run for this README (2026-12-14)

| # | Measurement | Command | Fixtures | Machine | Raw output |
|---|---|---|---|---|---|
| R1 | Extraction throughput **601.7 docs/s** (median of 3 rounds: 536.3 / 607.8 / 601.7; 44 HTML fixtures, one process per document; earlier runs of the same harness: 584.5 and 593.5); `md` on one fixture 0.73 ms median; `webfold --version` cold start 0.60 ms median; 5/5 offline CLI examples exit 0 | `python3 benchmarks/rerun/extract.py --bin target/release/webfold` | `examples/fixtures/**/*.html` (44) and `examples/fixtures/cli-examples/` | container (LXC), Debian 13, **4 cores**, **6,144 MB RAM**, rustc 1.97.0 | [`rerun/out-2026-12-14.txt`](rerun/out-2026-12-14.txt) |
| R2 | **1,158 of 1,158** incumbent rule entries mapped across eight families; **105 of 105** axe-core 4.14.0 rules implemented (66 with a Lighthouse audit, 39 axe-only) | `python3 tools/seo_coverage.py --require-full` | `docs/seo/incumbents/*` (eight families), `crates/webfold-seo/src/lighthouse/axe/rule_ids.json` | workstation (host), 16 cores, 15,722 MB, Debian 13, python 3.13.7 | [`receipts/2026-12-14-seo-coverage.txt`](receipts/2026-12-14-seo-coverage.txt); the regenerated [`docs/SEO-COVERAGE.md`](../docs/SEO-COVERAGE.md) |
| R3 | engine-h2h re-run: webfold cold start **7 ms** vs Chrome **102 ms**; warm median **65.5** vs **92.6 ms**; **116.4** vs **14.1 concurrent tasks/s** (**8.3x**); RSS **28** vs **1,057 MB** (**37.8x**); CPU **0.5** vs **6.9 s** (**13.8x**); 0 of 363 tasks failed on both | `WEBFOLD_BIN=… CHROME_BIN=… webfold-engine-h2h --repeats 3 --warm 40 --workers 8 --per-worker 10 --engines webfold,chrome --json …` | the harness's own local fixture page, 363 tasks per engine | container (LXC), Debian 13, 4 cores, 6,144 MB, Chromium 156.0.8078.149, rustc 1.97.0 | [`2026-12-14/engine-h2h.json`](rerun/2026-12-14/engine-h2h.json), [`engine-h2h-a11y-lexbench.log`](rerun/2026-12-14/engine-h2h-a11y-lexbench.log) |
| R4 | a11y-live re-run: **8 of 8** seeded defects found by Chrome and **8 of 8** by webfold; the engines agree on **6 of 6** fixtures; the static audit finds 4 of 8 | `CHROME_BIN=… WEBFOLD_BIN=… a11y-live --json …` | 6 fixture pages, `fixtures/expected.json` (8 seeded defects) | same container, Chromium 156.0.8078.149 | [`2026-12-14/a11y.json`](rerun/2026-12-14/a11y.json) |
| R5 | Crawl4AI 0.9.3, first attempt: Crawl4AI **250/250 documents** at ~18 docs/s; the webfold arm returned **0/250** because it refuses the loopback fixture server | `run_crawl4ai_job.py --urls-json … --concurrency 4 --out …` and `run_webfold_job.py … --binary …` | the frozen hermetic T2 corpus, block-00 warmup plus blocks 01-05 | container (LXC), Debian 13, 4 cores, 6,144 MB, Chromium 156.0.8078.149, Crawl4AI 0.9.3 | [`2026-12-14/crawl4ai-out/`](rerun/2026-12-14/crawl4ai-out/), [`crawl4ai.log`](rerun/2026-12-14/crawl4ai.log) |
| R5b | Crawl4AI T2 re-run after the bench fix (`86ca9bc4`): **both arms 250/250 documents**; whole-job wall ratio **31.17x** median (five paired blocks 31.17 / 28.85 / 31.17 / 31.25 / 30.83); the in-harness elapsed ratio is 90.36x | `r3.sh` (the round-3 container script, recorded in [`crawl4ai-r3.log`](rerun/2026-12-14/crawl4ai-r3/crawl4ai-r3.log)): `run_t2_block.sh webfold <block> 18080 <out>` and `run_crawl4ai_job.py --urls-json <urls> --concurrency 4 --out <out>` | the frozen hermetic T2 corpus, block-00 warmup plus blocks 01-05 | container (LXC), Debian 13, 4 cores, 6,144 MB, Chromium 156.0.8078.149, rustc 1.97.0, Crawl4AI 0.9.3 | [`2026-12-14/crawl4ai-r3/`](rerun/2026-12-14/crawl4ai-r3/) |
| R6 | Lexbench full pass over the **1,928 tasks** (k=1, 18 subsets, `--jobs 4`): **Chrome for Testing 151.0.7922.47 passes 1,928** (1,928/1,928 rows, 5:13); **webfold v0.2.0 built from main `26a71a91` passes 1,681** with the default features (1,681/1,928 rows: 246 `fail`, 1 `unsupported`; 10:05) and **1,925 with `--features js-coroutines`** (3 `fail`; 4:09). Before that, `bench-fetch fetch lexbench` **2,403 files verified**, `runner.run validate` passes, and `doctor` verifies every harness pin, chromedriver 150.0.7871.49 included | `cd bench && cargo run -p bench-fetch -- fetch lexbench`; `cd bench/tests/lexbench && python3 -m runner.run validate`; `python3 -m runner.run run --engines chrome --score-mode independent --chrome-baseline best_effort --seed official20260709 --k 1 --jobs 4 --host-telemetry on --run-id item540-chrome-full --provenance-level minimal`; the same with `--engines webfold --run-id item540-webfold-full` after `cargo build --release --bin webfold` and placing the binary at `bench/tests/lexbench/build_artifacts/webfold/bin/webfold` (declared in `build_artifacts/active-set.json`); then the same again with `--run-id item540-webfold-jscoro` after `cargo build --release --bin webfold --features js-coroutines` | the pinned Lexbench source (`bench/SOURCES.toml`); Chrome for Testing 151.0.7922.47 and chromedriver 150.0.7871.49 from Google's Chrome for Testing endpoints, sha256 equal to the runner's pins | container (LXC), Debian 13, 4 cores, 6,144 MB, rustc 1.97.0 | [`2026-12-14/lexbench-fetch-validate.log`](rerun/2026-12-14/lexbench-fetch-validate.log), [`2026-12-14/lexbench/`](rerun/2026-12-14/lexbench/README.md) (`round4-setup.log`, `round4-run.log`, `round4-ablation.log`, `chrome/`, `webfold/` and `webfold-jscoroutines/` with the per-task outcomes, summaries and run manifests) |

R1's empty results: 11 distinct fixtures return an empty document with exit 0 (pages with no
extractable main content). They are counted, not hidden, and no fixture exits non-zero.
R2 before the repair: `tools/seo_coverage.py` crashed with `FileNotFoundError: src/seo.rs` because
the SEO code moved to `crates/webfold-seo/`; the paths are corrected in the same commit.

R3: Chrome is Chromium 156 from the distribution package, not the chromium-1194 build the
2026-10-29 table used, so the digits differ from that table by more than noise; the ratios are
the same order (8.3x against 8.8x throughput, 37.8x against 24x memory, 13.8x against 15x CPU).
R5: the webfold arm runs `webfold scrape` against `http://127.0.0.1:18080`, and the destination
policy refuses loopback. The product has `--allow-loopback` / `WEBFOLD_ALLOW_LOOPBACK=1` (Orca
item 260); the committed adapter did not pass it. R5b is the same comparison after
`run_t2_block.sh` sets that switch for the webfold arm only. The 2026-09-15 figure (11.74x) does
**not** stand within tolerance: the README now says the new measured number, **31.2x**.
R6: the first attempts that day (`lexbench/setup.log`, `lexbench/run.log`) were refused by the
runner's pins: a symlinked chromedriver (`executable escapes the repository`), then the
distribution Chromium 156 with chromedriver 156 (`sha256 mismatch: expected 3969c40b8e13`). The
pass needed the pinned pair as real files - Chrome for Testing 151.0.7922.47 (sha256
`3b0be9872ea9…`, the `ENGINE_DEFS` pin) and chromedriver 150.0.7871.49 (sha256 `3969c40b8e13…`,
the `harness_pins.json` pin) - each downloaded by its version's JSON manifest and installed with
`install -m 0755`; the pins were met, not edited. The counts are k=1 per-task passes read from
`results.jsonl` (the harness's k=3 score is not applied to a single-engine run). webfold's 246
failures concentrate in `l1.chrome_devtools_mcp` (0 of 90 passed), `l1.puppeteer` (81 of 143),
`l1.playwright` (90 of 142), `l1.chromiumoxide` (70 of 92) and `l2.web_platform` (170 of 182),
237 of the 246; the other 9 are in `l1.agent_browser_tool` (1), `l1.rod` (2), `l2.playwright` (3)
and `l2.puppeteer` (3); it passes every
`l1.raw_cdp`, `l1.selenium`, `l1.chromedp`, `l1.ferrum`, `l1.cdp_use`, `l1.pydoll`,
`l1.stagehand`, `l1.chrome_remote_interface` and `l1.agent_browser_scenarios` task.
R6, the two webfold builds: the 244-task gap between the default build and `--features
js-coroutines` is the feature itself. The failing tasks' driver transcripts carry the engine's
own refusal, `webfold cannot run this in-page function natively: suspending generators and async
functions require the js-coroutines feature` (`lexbench/failure-samples.txt`); the feature is not part
of `default` (Orca item 422), and the README's build line is `cargo build --release`. The three
failures left with the feature are two `l1.rod` scenario tasks (an 8 s `wait_for_function` timeout)
and `l2.web_platform/r3_fv_computedstylemap` (an empty inline `computedStyleMap`).

## Every number in the README

Machine "not recorded" means the result file does not carry it; the harness's own README is the
authority for what it does.

| # | Number | Face | Harness | Command | Fixtures | Machine | Date | Raw output |
|---|---|---|---|---|---|---|---|---|
| E1 | WCXB held-out test **F1 0.8608** | Engine | `bench/wcxb` | `python3 verify.py` (re-scores the committed predictions); `python3 run_webfold.py` for a fresh run | WCXB public corpus (2,008 pages, 511 held-out) and the committed prediction files | not recorded in the harness README; verification run 2026-11-03 | 2026-11-03 | `bench/wcxb/predictions/webfold-selection-test.text.json.gz`, `expected.json` |
| E2 | Document conversion **5.95x** anydoc (hot median per fixture, min 2.16x, max 97.6x, webfold faster on 45/45) | Engine | `bench/document-h2h` | `taskset -c 8 ./target/release/webfold-document-h2h --corpus <anydoc fixtures> --out <json> --warmup 2 --samples 7 --iterations 20` | 45 public office/ebook fixtures from `firecrawl/anydoc` rev `261fc257` | Intel i5-1340P, rustc 1.96.1; RAM not recorded | 2026-09-24 | `bench/results/document-rust-cold-hot-2026-09-24.json` + `.provenance.json` |
| E3 | CDP server cold start **7 ms** vs headless Chrome **102 ms**; **8.3x** concurrent tasks/s (116.4 vs 14.1), **37.8x** less RSS (28 vs 1,057 MB), **13.8x** less CPU (0.5 vs 6.9 s); warm median 65.5 vs 92.6 ms (re-run 2026-12-14, R3; the 2026-10-29 run had 8 vs 240 ms, 8.8x, 24x and 15x) | Engine | `bench/engine-h2h` (Rust client `bench/tests/harness/engine-h2h`) | `WEBFOLD_BIN=… CHROME_BIN=… cargo run --release -p webfold-engine-h2h -- --repeats 3 --warm 40 --workers 8 --per-worker 10 --engines webfold,chrome` | one local fixture page (`/app` + `/api/data`), 363 tasks per engine | R3: container (LXC), 4 cores, 6,144 MB, Chromium 156; 2026-10-29: 4-core shared VM, Chrome chromium-1194 | 2026-12-14 (R3), 2026-10-29 (original) | `benchmarks/rerun/2026-12-14/engine-h2h.json`; `bench/engine-h2h/README.md` table (no JSON committed for the original) |
| E4 | Lexbench: webfold passes **1,681 of 1,928** tasks with the default build and **1,925 of 1,928** with the `js-coroutines` feature (k=1, 18 subsets); Chrome for Testing 151.0.7922.47 passes **1,928 of 1,928** on the same host | Engine | `bench/tests/lexbench` | the three run commands in R6 | `tasks/L1` 1,740 + `tasks/L2` 188, `manifest.json` (dataset 0.4.2) | container (LXC), 4 cores, 6,144 MB, rustc 1.97.0 | 2026-12-14 (R6) | `benchmarks/rerun/2026-12-14/lexbench/{chrome,webfold,webfold-jscoroutines}/` (per-task outcomes, summary, run manifest); the earlier report `bench/tests/lexbench/docs/reports/webfold-2026-10-26.md` (278/1,928 at k=1 on an older build) |
| C1 | Crawl4AI **31.17x** (median whole-job wall ratio over five paired blocks, 250/250 documents on both arms) | Crawl | `bench/competitive/crawl4ai` | `run_t2_block.sh webfold <block> 18080 <out>` and `run_crawl4ai_job.py --urls-json <urls> --concurrency 4 --out <out>` | T2 local HTTP site, 5x50 pages | container (LXC), 4 cores, 6,144 MB, Chromium 156.0.8078.149, Crawl4AI 0.9.3 | 2026-12-14 (R5b); the 2026-09-15 run said 11.74x | `benchmarks/rerun/2026-12-14/crawl4ai-r3/`; the original is `bench/competitive/crawl4ai/REPORT.md` |
| C2 | **5.1 pages/s** with per-host politeness enforced at 100 ms (20 pages in 3.91 s) | Crawl | crawl against BBC News RSS seed | see `bench/competitive/` | live BBC News RSS seed | not recorded | 2026-10-02 | `bench/docs/catalog/competitive-peers.md` (cites `bench/competitive/`) |
| A1 | **105 of 105** axe-core 4.14.0 rules implemented | Audit | `tools/seo_coverage.py` | `python3 tools/seo_coverage.py --require-full` | `crates/webfold-seo/src/lighthouse/axe/rule_ids.json` (generated by `tools/axe_rule_list.py` from axe-core 4.14.0) | see R2 | 2026-12-14 (R2) | `docs/SEO-COVERAGE.md` |
| A2 | **1,158 of 1,158** incumbent entries across eight families | Audit | `tools/seo_coverage.py` | `python3 tools/seo_coverage.py --require-full` | `docs/seo/incumbents/*` | see R2 | 2026-12-14 (R2) | `docs/SEO-COVERAGE.md` |
| A3 | **8 of 8** seeded accessibility defects found live; Chrome and webfold agree on 6 of 6 fixtures | Audit | `bench/tests/a11y-live` | `CHROME_BIN=… WEBFOLD_BIN=… python3 bench/tests/a11y-live/run.py --json out.json` | 6 fixture pages with `fixtures/expected.json` (8 seeded defects) | Chrome chromium-1194 + webfold binary; RAM not recorded | 2026-10-29 (re-run 2026-11-03: same); re-run 2026-12-14 (R4): 8 of 8 both, 6 of 6 agreement | `bench/tests/a11y-live/recorded/out-2026-10-29.json`; `benchmarks/rerun/2026-12-14/a11y.json` |

## Other committed evidence in `bench/`

These harnesses have results committed but no number in the README today. Same rules apply.

| Result | Harness | Machine (as recorded) | Date | Raw output |
|---|---|---|---|---|
| Document cache warm speedup 4.4x median (17 fixtures, 199 hits / 0 misses) | `bench/document-cache-h2h` | rustc 1.96.1; CPU not recorded | 2026-09-25 | `bench/results/document-cache-cold-hot-2026-09-25.json` |
| Sustained conversion throughput at 1/4/16/64 workers | `bench/document-throughput` | not recorded | 2026-09-25 | `bench/results/document-throughput-2026-09-25.json` |
| webfold in-process 128,531 docs/s at 16 workers vs Pandoc 329, MarkItDown 2.8 | `bench/document-vs-incumbents` | not recorded | 2026-09-25 | `bench/results/document-vs-incumbents-2026-09-25.json` |
| Calamine fork digest parity 17/17; hot ratio median 0.99 | `bench/calamine-h2h` | not recorded | 2026-09-24 | `bench/results/calamine-apeiron-cold-hot-2026-09-24.json` |
| CDP per-command latency: navigate 0.64 ms (0 rows) to 4.8 ms (78 KB) | `bench/cdp-latency` | not recorded | 2026-11-04 | `bench/results/cdp-latency-2026-11-04.json` |
| Scrapling 0.5 h2h: parse 8.4 vs 7.2 ms, static fetch 9.3 vs 12.0 ms | `bench/scrapling-h2h` | not recorded | 2026-11-04 | `bench/results/scrapling-h2h-2026-11-04.json` |
| xerj h2h: hit@1 0.846 vs 0.783 on 240 queries | `bench/xerj-h2h` | not recorded | 2026-11-04, 2026-11-13 | `bench/results/xerj-h2h-2026-11-{04,13}.json` |
| PDF-to-text CER/latency vs pdftotext, tesseract, markitdown | `bench/ocr-vs-incumbents` | 4 logical CPUs, tesseract 5.3.4 | 2026-10-14 | `bench/results/ocr-vs-incumbents-2026-10-14.{json,md,prom}` |
| SERP parser 49.30 MiB/s over 19 saved SERPs | `bench/serp-vs-openserp` | not recorded | 2026-09-25 | `bench/results/serp-vs-openserp-2026-09-25.json` |
| SEO audit bench vs SEOmator 8.0.1 and squirrelscan 0.0.190 | `bench/seo-audit-bench` | not recorded | 2026-11-23 (wave 2) | `bench/seo-audit-bench/results/2026-11-23-wave2/report.md` |

## Not reproducible from a clean checkout today

Recorded by the 2026-11-03 verification pass over the absorbed `webfold-bench` tree
([`bench/docs/verification-2026-11-03/README.md`](../bench/docs/verification-2026-11-03/README.md)).
The fix is named for each; none is done in this lane unless stated.

| Harness | Why it does not build/run clean | Fix |
|---|---|---|
| `document-h2h`, `document-vs-incumbents`, `document-throughput`, `document-cache-h2h`, `structured-h2h`, `serp-vs-openserp` | Each pins webfold rev `391c3e29`, whose `transport` dependency pulls `hashtrinity` from a private GitLab host; the `[patch]` to a public GitHub rev was still unreachable in the verification run | Re-pin the harness to current `webfold` and fetch its data through `bench-fetch` / `SOURCES.toml` |
| `ocr-vs-incumbents` | `path =` dependencies on sibling checkouts under a developer home directory | Use git dependencies at pinned revs, and the committed fixtures |
| `bench/benches/warc_bench` | `webfold = { path = "../../webfold" }`, and that directory is empty in this layout | Make it a workspace member dependency on the in-repo crate |
| `engine-h2h`, `a11y-live`, `js-expr-parity`, `kernel-contract`, `login-mfa`, `net-chaos`, `cdp-coverage` | Need engine/browser binaries and Node/Python packages that are built or fetched separately (`build_artifacts/`, `node_modules/`, `npm ci`) | One documented setup script plus `bench-fetch` entries for the pinned binaries |

The Rust harnesses that build from the committed tree (`calamine-h2h`, and `bench-fetch` itself)
build with plain `cargo` in `bench/`.
