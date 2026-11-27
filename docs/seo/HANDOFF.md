# SEO audit and Lighthouse work: handoff

State on 2026-11-23. Everything below is committed and pushed. The work is on branch
`claude/charming-bell-llvlqb` in three repositories.

| Repository | Pull request | What it holds |
|---|---|---|
| `webfold-ai/webfold` | #191 | The SEO audit (`seo-audit` and its companion commands) and the Lighthouse rebuild (`lighthouse`). |
| `webfold-ai/webfold-bench` | #47 | `seo-audit-bench/` and `lighthouse-bench/`, with every committed result set. |
| `webfold-ai/transport` | #25 | Response timing (`Response::timing()`). webfold pins rev `da83e13b408629393bd38e467fd49dba11da037d`. |

CI on webfold and webfold-bench does not run: every job ends in about two seconds with no runner
assigned (`runner_id: 0`). Both pull requests carry a comment saying so. The local gate below stands
in for it. transport's CI works and is green.

## What exists

- **SEO audit.** Crawl, collectors (`src/seo_probe/`: render, layout, network, sitemaps, link scan,
  vitals), eight rule families (`src/seo_rules/`), duplicate folding (`src/seo_rules/fold.rs`), scoring
  (`src/seo_score.rs`), reports (`src/seo_report/`). Commands: `seo-audit`, `seo-rules`, `seo-diff`,
  `seo-logs`, `seo-urls`, `seo-gsc`. Every page is rendered and laid out by webfold's own engine; no
  Chromium and no Node.
- **Lighthouse rebuild** (`src/lighthouse/`): artifacts gathered from the collectors, a port of the
  Lantern simulator, 66 axe rules, 162 audits, category scoring, a Lighthouse-shaped JSON result, and
  multi-page runs. Command: `webfold lighthouse <url> [--site ...]`.
- **Coverage table.** `python3 scripts/seo_coverage.py --require-full` maps 1158 of 1158 incumbent
  entries (SEOmator, squirrelscan, RustySEO, seosmith, Lighthouse, ansvisor, oneglanse, canonry) to a
  rule that the source emits or an audit that is registered. This says a rule exists. It does not say
  the rule is right; the benchmarks below are the evidence for that.
- **Finding catalogue** (`src/seo_report/catalogue.rs`, `docs/seo/RULES.md`, version 1.3.0, 739 codes).

## Measured results

Both suites were run three times on a quiet machine against webfold `aca50e5`. The fixes committed
after that (`ea7769d`, `9212dd7`) are not in these numbers; see "Next steps", item 1.

**SEO audit** (`webfold-bench/seo-audit-bench/results/2026-11-23-final3/report.md`; 16 fixture sites,
104 planted defects, three tools):

| | webfold | SEOmator 8.0.1 | squirrelscan 0.0.190 |
|---|---|---|---|
| Runs that succeeded | 100% | 100% | 100% |
| Planted defects found | 100.0% | 83.0% | 70.3% |
| Precision on defect pages | 78.7% | 92.9% | 67.7% |
| Clean pages with a finding outside the baseline | 11.7% | 60.8% | 9.2% |
| Median wall time per site | 0.87 s | 2.44 s | 3.45 s |
| Peak memory, largest process | 39.5 MB | 227.3 MB | 228.2 MB |
| Median CPU time | 0.45 s | 1.89 s | 2.54 s |

SEOmator ran without `--render` and squirrelscan with `--offline`, so neither ran a browser. webfold's
precision loss is mostly two link rules that are true of the fixture (`LINK_EQUITY_LOW` on 78 pages,
`LINK_WEAK_INBOUND` on 24) and side effects of the planted defect (a thin page is also short).

**Lighthouse** — measured twice, and the two runs disagree enough that both are kept. The first
(`2026-11-23-final`, at `aca50e5`) is the run this handoff was written from; the second
(`bench/lighthouse-bench/results/2026-11-27/report.md`) is the same bench at `origin/main`
`df666f2c` plus the `td-has-header` fix, 48 fixtures, mobile, three runs per site, Google
Lighthouse 13.6.0 with Chrome for Testing 139.0.7258.66:

| | webfold 2026-11-27 | Lighthouse 2026-11-27 | webfold 2026-11-23 | Lighthouse 2026-11-23 |
|---|---|---|---|---|
| Runs that succeeded | 144 of 144 | 144 of 144 | 144 of 144 | 144 of 144 |
| Planted conditions detected | **35 of 43 (81.4%)** | 37 of 43 (86.1%) | 36 of 43 | 35 of 43 |
| Median wall time per page | 1.48 s | 10.57 s | 0.98 s | 10.4 s |
| Peak memory, whole process tree | 44.1 MB | 1427.5 MB | 45.8 MB | 1431.5 MB |

- webfold decides **6301 of 6359** audit results Lighthouse decides (99.1%; 133 audits in the
  universe; the first run was 6243 of 6309, 99.0%).
- Agreement over all decided pairs: **2817 of 2865 (98.3%)** — performance 97.0%, best-practices
  99.4%, **accessibility 412 of 412 (100.0%)**, seo 100.0%, agentic-browsing 100.0%. On 2026-11-23
  it was 98.8% overall and accessibility 411 of 411.
- **Where exactly one tool fails** (the number to read twice): both fail 112, **webfold-only 18,
  Lighthouse-only 30** — against 117 / 18 / **17** on 2026-11-23. "Lighthouse-only" is the false
  pass: webfold reports the page clean where Lighthouse fails it. It grew from 17 to 30 while the
  port also decided 56 more pairs; all 30 are outside accessibility (27 performance, 3
  best-practices) and are named per audit in §3 of the report — `largest-contentful-paint` 5,
  `network-dependency-tree-insight` 4, `interactive` 3, `unsized-images` 3, `unused-css-rules` 3,
  `image-size-responsive` 3, `document-latency-insight` 2, `cache-insight` 2, `speed-index` 2,
  `first-contentful-paint` 2. Agreement on the pairs where at least one tool fails fell from 77.0%
  to 70.0% for the same reason.
- **Accessibility is 0 and 0 in that table** (402 both pass, 10 both fail, nothing one-sided), and
  category scores match exactly: mean absolute difference 0.00, Pearson 1.00, mean 97.23 both.
- **That 100% is real and it is narrow.** It is 66 audits over 48 fixtures: a rule no fixture trips
  cannot appear in it. The direct axe-core comparison (105 rules × 210 pages) is what covers the
  rest, and at the pre-P7 head it found **eight pairs where webfold said `pass`** — plus four where
  it said `not-applicable` — while axe-core said `violation` or "needs review"; a false pass of
  exactly the kind this line would have hidden,
  on rules Lighthouse's accessibility category reads. The axe P7 work closed them; the bench at
  this head reports **0 disagreements on all 105 rules' own pages** and **no pair in 22,050 where
  webfold passes and axe fails** (`bench/axe-bench/results/2026-11-27/`). The false passes that
  remain are the 30 performance and best-practices pairs above, and they are named.
- Metrics on the 17 heavier pages: FCP median relative difference 6%, LCP 30%, Speed Index 22%, TTI
  33%. Total blocking time matches on time-bound work (1551 vs 1536 ms, 4752 vs 4750 ms) and is
  overstated on a 1 MB script (919 vs 37.5 ms) because webfold's parser is slower than Chrome's.

## Next steps, in order

1. **Rerun both benchmarks at the current head.** The commits after `aca50e5` change results:
   forced reflows are observed, only content inserted after load counts as layout shift, the link
   score is RustySEO's, the accessibility fold is narrower, images past the element cap are listed.
   Build from a clean checkout of the committed head so the report's revision stamp is true:
   ```sh
   CARGO_TARGET_DIR=/home/user/webfold-target-release cargo build --release --bin webfold-seo-bench
   export WEBFOLD_BIN=/home/user/webfold-target-release/release/webfold-seo-bench
   cd webfold-bench/seo-audit-bench && python3 gen_fixtures.py && python3 run_bench.py --runs 3 --out results/<name>
   cd ../lighthouse-bench && python3 run_bench.py --runs 3 --form-factor mobile --out results/<name>
   ```
   Run nothing else on the machine meanwhile. Commit `report.md` and a gzipped `results.json`.

   **The Lighthouse half is done** (`bench/lighthouse-bench/results/2026-11-27/`, at `df666f2c` plus
   the `td-has-header` fix, see the numbers above). Two things it needed that this file did not say:
   the bench takes its browser from `CHROME_PATH` now (it read only `/opt/pw-browsers`, so on any
   machine without the Playwright image it could not run at all), and Lighthouse 13.6.0 needs Node
   ≥ 20.10 for its JSON import attributes. **The SEO-audit half still has to be re-run** — its
   numbers above are still `aca50e5`'s.
2. **Decide whether the script-cost calibration stays** (`src/lighthouse/artifacts/scripts.rs`,
   `REFERENCE_INDEX`). It scales script execution by webfold's benchmark index over 1750, a factor
   near 0.001 to 0.01, so compute-bound script cost is close to zero. On the fixtures agreement
   improved (74.3% to 77.0%) and no audit got worse, but the fixtures hold only two kinds of script:
   deadline loops and a file of empty functions. Add a fixture with real compute (a few million
   loop iterations, measured by Lighthouse) before trusting it. If webfold under-reports there, fall
   back to measured durations with a warning. Do not choose a different reference index to fit.
3. **Parse time.** webfold's parser takes about 230 ms on a 1 MB script; Chrome takes about 10 ms.
   Parse time is not scaled, so `total-blocking-time`, `bootup-time` and `interactive` are overstated
   on large bundles. Either make the parser faster (`src/cdp/pw/parse.rs`) or model lazy parsing.
4. **Four slow pages.** `heavy-uncompressed-text` takes 24 s, `heavy-everything` 17 s,
   `heavy-slow-document` 14 s and `heavy-redirect-chain` 7.5 s in webfold, against about 10 s for
   Lighthouse. The fixture server delays those documents; webfold appears to fetch the slow
   resource several times across collectors. Find the repeated fetches and share one response.
5. **Regenerate `docs/seo/LIGHTHOUSE-DIFFERENCES.md`** from the new run's disagreement list (report
   section 8). The file in the tree was written from an older run with a debug build, and 15 of its
   36 rows are untraced. Remaining disagreements to trace: `document-latency-insight` (3 and 2),
   `network-dependency-tree-insight` (4), `largest-contentful-paint` (3), `unused-css-rules` (3),
   `interactive` (3), `cache-insight` (2), `first-contentful-paint` (2), `speed-index` (2),
   `unused-javascript` (2).
6. **Accessibility duplicates.** `ButtonName`, `FrameTitle`, `AriaRole` and `AriaHiddenFocus` are
   now mapped to the engine's check (`engine_check_for` in `src/seo_rules/a11y/wcag.rs`). Confirm in
   the rerun that `A11Y_WCAG_NAME_ROLE_VALUE` no longer stands alone on the eight pages where it did.
7. **Catalogue rows not yet checked by execution.** About 30 codes are built outside
   `seo_rules::finding` (signals from `src/seo.rs`) and did not fire in the benchmark, so their
   category, severity and scoring flag are as first written: mostly `CORE_CANONICAL_*`, `HREFLANG_*`,
   `HTMLVAL_*`, `MOBILE_PARITY_*`, `JS_CANONICAL_*`. Route those constructors through the recorder or
   read them by hand. To recheck everything:
   ```sh
   WEBFOLD_SEO_CATALOGUE_DUMP=/tmp/seo-codes.tsv cargo test --lib -p webfold
   python3 scripts/seo_catalogue.py /tmp/seo-codes.tsv            # exit 1 when a row is wrong
   cargo run --bin webfold -- seo-rules --format md > docs/seo/RULES.md
   ```
8. **A fair browser row in the SEO benchmark.** Add SEOmator with `--render` as a fourth tool so the
   script-dependent defects and the memory comparison include a tool that runs a browser.
9. **Runtime gaps the render collector recorded:** `let`/`const` leaking onto `window`,
   `document.currentScript`, `readyState` `interactive`, `sendBeacon`, bare `location =` and
   `window.open` recording, listener `passive`.
10. **Engine follow-ups:** `<img>` ignores `max-width:100%` in layout; `grid-template-areas` and
    `auto-fit`; transport speaks HTTP/1.x only, so HTTP/2 audits rest on the ALPN probe.
11. **Not built:** XLSX export, Search Console OAuth, a durable audit queue or HTTP API, and
    answer-engine visibility checks that need an LLM or search provider. No decision was made on
    where the queue would live or which providers to use.

## Known limits to state when quoting the numbers

- The fixtures are synthetic, served from loopback, one template per site. They say nothing about
  real sites, CDNs, rate limits or bot walls.
- Lighthouse's timings include starting Chromium; webfold's are one process.
- webfold's metrics are modelled from its own engine (Lantern simulation over its own network and
  main-thread observations), not a Chrome trace. Each modelled result is marked `modelled`.
- `forced-reflow-insight` times forced layouts on webfold's layout engine, which lays the whole
  document out each time. A task near the 30 ms line can be judged differently from Chrome.
- Layout shift counts content inserted after load, attributed to the inserted element above the
  moved content. Shifts within 500 ms of input are not excluded (no input is dispatched during load).

## Local gate

```sh
cargo check --lib --bins -p webfold
cargo test -p webfold --lib --bins --no-fail-fast      # 3612 library tests pass at 9212dd7
python3 scripts/seo_coverage.py --require-full          # exit 0
python3 -m unittest test_bench                          # in each benchmark directory
```

`cargo test -p webfold` over every target has 24 failures that also fail on unmodified `main` and are
in files this branch does not touch (22 in `browser_acquisition_review` need `WEBFOLD_BROWSER_CDP_URL`;
`saas_boundary::the_engine_does_not_depend_on_the_control_plane`;
`search_platform::the_one_bm25_formula_stays_in_iotadb`). `main` has rustfmt differences in 92 files;
format only the files a change touches. Files over 1500 lines that were already over on `main`:
`pw/eval.rs`, `pw/mod.rs`, `pw/host.rs`, `builtins.rs`, `engine.rs`, `main.rs`, `mcp.rs`.

## Rules this work has followed

- Everything that "needs a browser" is built in Rust on webfold's own engine, layout, CSS, script
  runtime and transport. No Chromium, no Node, in the product.
- Dependencies come by git revision. No vendored or copied third-party code, no `path =`, no `[patch]`.
- Any socket not opened through the audit's fetch backend first passes
  `crate::fetch::hop_guard::check_url`. With `live_network` off nothing opens a socket. The audit sends
  no state-changing request; a page script's POST runs only with `--allow-script-post`.
- No secrets or cookie values are stored in facts. Benchmarks contact loopback only.
- A rule is never tuned to make a fixture pass; the incumbent's threshold is used and the fixture is
  fixed instead.
- Two shortcuts are off limits in the Lighthouse code: turning an Error into a pass or
  not-applicable, and skipping errored audits in category scoring.
- Commits that touch `src/` carry an `Arc Block:` line.
