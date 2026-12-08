# What every benchmark, test and comparison does, shows and leaves out

Written 2026-11-03 from the files in each repository, not from names. The four reference files below are the detail (each item has *Does / Is / Shows / Covers / Not covered / Repeatable*, with the source file beside every number); this page is the map and the corrections to earlier claims. The reference files were assembled by read-only passes over the repositories and were spot-checked, not re-derived line by line: where a number matters, follow its cited path.

| file | covers |
|---|---|
| [catalog/competitive-peers.md](catalog/competitive-peers.md) | every peer comparison (`bench/competitive`, `peer-lanes`, `stealth`, `parity-harness`, `external-eval`): what was run, blocked or only planned |
| [catalog/bench-harnesses.md](catalog/bench-harnesses.md) | the rest of `bench/`, `bench/tests/` (Lexbench, a11y-live, cdp-coverage, js-expr-parity, kernel-contract, login-mfa, net-chaos) and repeatability per harness |
| [catalog/webfold-tests.md](catalog/webfold-tests.md) | the webfold repository's own 82 integration test files, 1,637 in-source tests, benches, `compat/` batteries and a feature-area coverage matrix with the gaps |
| [catalog/sibling-repos.md](catalog/sibling-repos.md) | superdocuments, superdocuments-bench (incl. MarathonDocBench), webfold-view/fleet/webgui/ee/saas-api, faultbox, AT-SPI2-cua, webfold-qa, caretaker, glossa, spbench, the marketing feature index |

## Peers: what was actually compared

An earlier summary said Crawl4AI, Maxun, Steel and Firecrawl were "not run". That was wrong: they were run on 2026-09-15 (`bench/competitive/RESULTS.md`) on a "supplied dirty Fold build" of webfold, because the standalone build was blocked then.

| peer | status | result and boundary | source |
|---|---|---|---|
| Crawl4AI 0.9.3 | run (T2 local HTTP, 5×50 pages) | 250/250 both; 90.55 vs 8.19 bench/docs/s (11.74×). Quality check is a marker smoke test only; browser process-tree memory and cost open | `competitive/crawl4ai/REPORT.md` |
| Firecrawl | converter component run; **full stack blocked** (restricted eval, credentials) | 15,475 ns vs 521,299 ns on one 920-byte fixture (33.69×; re-measured at 19.3× in `bench/`) | `competitive/firecrawl_maxun/REPORT.md` |
| Maxun | core library run (T3), app stack not | 5/5 reached "Page 2"; median 6.08 s vs webfold's workflow contract 7.92 ms; different scopes | same |
| Steel | run (T3/T8) | cold 5/5, median 1,542 ms; warm 204.65 ms; quick actions HTTP 200 | `competitive/steel/REPORT.md` |
| OpenSERP | run (T5, saved SERP parser, 19 cases, six engines) | 19/19 exact; in-process parsing 2.6× faster (the earlier 4.7× was withdrawn) | `competitive/openserp/REPORT.md` |
| external extractors (trafilatura, readability, justext, boilerpy3, newspaper4k, goose3, resiliparse, html_text) | run on public benchmarks | webfold is faster but less accurate than trafilatura (WCXB test F1 0.8126 vs 0.8632 in that run; current build 0.8608) | `bench/external-eval/` |
| webfold CDP per-command latency | **new 2026-11-04**, Rust (`bench/cdp-latency`): navigate 0.64 ms (0 rows) to 4.8 ms (78 KB); found the 40 ms request-write stall in the pinned transport | `bench/cdp-latency` |
| Chrome, Moli, Lightpanda | run, 2026-10-29 and again 2026-11-03 (`bench/engine-h2h`) | 0 of 363 failed for each; webfold 70.7 ms warm vs 164.7 / 137.9 / 113.9 | `bench/engine-h2h/README.md` |
| kernel.sh | run as a **contract port** (`bench/tests/kernel-contract`): Kernel's CDP discovery, reconnect and agent-browser attach checks, 14/14 on webfold and Chrome. The Kernel cloud product itself was not run; the string "kernel.sh" appears nowhere in the repository | `bench/tests/kernel-contract` |
| browser-use | **not run.** Only the CDP library it is built on, `cdp-use`, is exercised as a Lexbench driver (92 tasks); the agent framework and its LLM loop are not | `bench/tests/lexbench/tasks/L1/cdp_use` |
| Scrapling 0.5 | **run 2026-11-04** (new; Rust harness, Python only for the Scrapling arm) | parse 8.4 vs 7.2 ms, static fetch 9.3 vs 12.0 ms, JS page 908 vs 3.3 ms (Scrapling vs webfold); 0 failed tasks | `bench/scrapling-h2h` |
| xerj v1.0.0-rc.100 | **run 2026-11-04** (new; Rust harness), on the one job it shares with webfold, local folder search | hit@1 0.846 (webfold) vs 0.783 (xerj) on 240 corpus-derived queries; xerj about 4× faster per query, caused by a webfold cache-parse defect this run found; xerj indexes in 16.3 s vs 0.37 s | `bench/xerj-h2h` |
| voidaccess (offline arm) | run | both 0.688 recall, 0.0 noise on 8 synthetic fixtures | `competitive/devdex_voidaccess` |
| NEEDLE | stub, all 15 cells `tbd` | | `competitive/needle` |
| DevDex | blocked: no Anthropic API key | | |
| Browserbase and other managed APIs | blocked: no authorized account | | |
| Camoufox, Patchright | blocked: heavy browser download (Patchright is installed now as a Scrapling dependency, but is not an arm) | | |
| Nutch, StormCrawler | blocked: no Maven | | |
| WeasyPrint | blocked: the Bedrock build hit ENOSPC | | |
| Wayback | blocked: HTTP 429 | | |
| Scrapy, Crawlee, Colly, selectolax, Playwright/Puppeteer/Selenium as peer arms | no run exists (Playwright, Puppeteer and Selenium are exercised as *clients* of webfold in Lexbench, not compared as peers) | | |
| Heritrix, Common Crawl | loopback capture / 3-record wiring check only; no comparison | | |
| scanner peers (zmap, masscan, nmap, IVRE, 19 repos) and CTI peers (12) | classified with a fingerprint pack only; no lane executed; `SCANNER-PARITY.md` self-reports about 50% (7 done, 8 partial, 7 missing) | | `bench/peer-lanes/` |

Contradictions the files contain about themselves (full list in `catalog/competitive-peers.md`, section 27): `RESULTS.md` calls OpenSERP a "parser gap" while reporting 19/19; OpenSERP throughput is 5.45 MiB/s in one file and 49.30 in another; `TECHNOLOGIES.md` says Lightpanda was "not run" although the stealth probes ran it; k6 is "never run" in the ledger and "run" in the robustness report.

## What the failing-test numbers mean

On 2026-11-03 the full suite ran 2,288 passed and 85 failed. They were, precisely:

* **26**: tests needing a Chromium at a fixed path (22) or an IPv6 loopback (4). Environmental; fixed by making the browser path discoverable (`WEBFOLD_BROWSER`, `CHROME_BIN`, `PATH`, Playwright cache; `--no-sandbox` as root) and the IPv6 listener optional.
* **about 33** replayed the recorded Playwright/Puppeteer wire exchanges. The recording predated the doctype node and the omission of `exceptionDetails` on success, and kept a retired stub handle for Puppeteer's bundle. It was re-recorded with the real clients (31 operations); doing so exposed a real bug: Puppeteer's `::-p-text()` threw because `Document.parentNode` was `undefined` (Chrome: `null`).
* **about 26** others were a mix of stale expectations (ids shifted by the doctype node, the browser's initial page listed by `Target.getTargets`, frame id equals target id, `DOMSnapshot` colours as `rgb()`, hidden nodes absent from the AX tree, dialog evaluations that block until handled, features now supported: classes, timers, `:has`) and regressions after the interpreter rewrite (bindings did not reach interpreted code; `navigator.language`, geolocation and script-disable ignored the emulation; a held object of another page was routed to that page). Each was checked against Chrome 141 where behaviour was in doubt, and fixed or the test corrected with the reason in the commit.

One gate remains failing and was already recorded as open in `bench/docs/DOD-REGISTER.md` before this session: `real_world_stress::test_massive_document_throughput_and_scaling` (5 MB extraction takes 217 to 314 ms against a 100 ms bound; not established whether it is a regression).

## Public benchmarks registered 2026-11-12 (Firecrawl benchmarks page, Openbenchmarks, third-party studies)

See [`bench/tests/public-benchmarks-v1/REGISTRY.md`](../tests/public-benchmarks-v1/REGISTRY.md): 13 entries with licence, what is public, status and caveats; Firecrawl's quoted figures are labelled "quoted, not re-run by us". Page-reading work: the OB-Code proxy (`bench/tests/public-benchmarks-v1/obcode/`, run on the 30 public tickets: 0 pages scorable) and the DevDex docs-survival metric (`bench/tests/public-benchmarks-v1/devdex-docs/`, ours, not DevDex's). The 1,000-URL scrape benchmark is registered only and links to [`bench/tests/firecrawl-scrape-v1/`](../tests/firecrawl-scrape-v1/).
