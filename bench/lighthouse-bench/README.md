# Lighthouse benchmark

Compares webfold's own Lighthouse implementation (`webfold-seo-bench lighthouse`, Rust, no browser) with
Google Lighthouse (Node plus Chromium) on the same local pages.

It measures:

- whether each tool runs at all (success rate),
- whether each planted condition is detected, and what a tool reports on a clean control page,
- how often the two tools agree on the audits both decided, and on the pairs where at least one tool fails,
- how many of Lighthouse's audits webfold decides at all (decided coverage),
- how far the category scores differ,
- how far the FCP, LCP, TBT, CLS, Speed Index and TTI values differ, per fixture group,
- whether the outcomes and metric values are stable from run to run,
- wall time, CPU time and memory per run.

There are 48 sites: 30 basic sites (one planted condition each, all tiny) and 18 heavier sites (`group` heavy or
optimised) that are larger, slower or cross-origin, and several of which should fail more than one audit.

Python 3 standard library only. Google Lighthouse is installed under `.tools/` (npm), and the fixture server
and the measured-run helper are reused by import from the sibling `../seo-audit-bench/`.

## Files

| File | Purpose |
|---|---|
| `gen_fixtures.py` | Writes `fixtures/`: one control site, 29 basic condition sites, and 18 heavier sites, each its own site, plus `fixtures/ground_truth.json`. Deterministic. |
| `adapters.py` | Finds the webfold binary and Chromium, builds both command lines, and reduces each Lighthouse Result (LHR) to the fields kept in `results.json`. |
| `fixture_server.py` | Serves one site on 127.0.0.1: the sibling's FixtureServer plus per-path delays (`_delays.json`), a second origin (`third-party/`, `__ORIGIN2__`), and the gzip opt-out (`_options.json`). Records what was served per run. |
| `measure.py` | Samples the /proc process tree of each run every 100 ms (tree peak RSS, tree CPU, process count). Kills leftover Lighthouse Chromium. |
| `analysis.py` | All scoring and the report. Pure functions of the results dict. |
| `run_bench.py` | Runs everything, writes `results/<UTC date>/results.json` after each run, then `report.md`. |
| `test_bench.py` | Unit tests: fixture determinism, ground-truth coverage, scoring on hand-written LHR samples, report rendering with one tool absent. |
| `results/<UTC date>/results.json` | Every run: status, timings, category scores and audit results (score, mode, value, error, modelled). Plus metadata. |
| `results/<UTC date>/report.md` | Rendered from `results.json` only. |
| `results/<UTC date>/raw/` | Raw LHR files and the stdout and stderr of each run. Not committed (see `.gitignore`). |

## Running

```sh
# one-time: Google Lighthouse, pinned (13.6.0 is on the registry)
npm install --prefix bench/lighthouse-bench/.tools lighthouse@13.6.0

# webfold: the runner uses WEBFOLD_BIN if set, else the release build when it has the `lighthouse`
# subcommand, else the debug build /home/user/webfold/target/debug/webfold-seo-bench. A build without the
# subcommand is refused. The debug build is built by: cd /home/user/webfold && cargo build --bin webfold-seo-bench
export WEBFOLD_BIN=/home/user/webfold-target-release/release/webfold-seo-bench

cd lighthouse-bench
python3 gen_fixtures.py                 # optional: the runner generates fixtures when they are missing
python3 -m unittest -v                  # unit tests (run from this directory)
python3 run_bench.py --runs 3 --form-factor mobile --out results/<dir>   # all sites, both tools
python3 run_bench.py --sites 'perf-*' --tools webfold --runs 1 --out /tmp/x   # a subset
python3 run_bench.py --sites 'heavy-*' --runs 3 --out results/<dir>      # the heavier sites only
```

Pass `--out` on every run. Without it the runner writes to `results/<UTC date>/`, which may already hold an earlier
run.

Chromium is taken from `/opt/pw-browsers/chromium` (or a `chromium-*` build under `/opt/pw-browsers/`). The
runner starts Lighthouse once on the control page before the measured runs. It uses
`--headless=new --no-sandbox`, and falls back to adding `--disable-gpu --disable-dev-shm-usage` if that fails.
The flags that worked are recorded in `results.json`.

Options: `--runs N` (default 3), `--sites <glob>`, `--tools webfold,lighthouse`, `--form-factor mobile|desktop`,
`--out DIR`, `--timeout S` (default 180).

Fixtures are served over plain HTTP on 127.0.0.1, so no certificate is involved and no TLS verification is
changed for either tool.

## Fixtures

Each condition site plants one known problem. The control site plants none. `ground_truth.json` gives, for each
site, the planted condition, its category, the Lighthouse 13.6.0 audit that should fail, and the start path.

| Category | Sites | Planted conditions (expected audit) |
|---|---|---|
| performance | 7 | 300 KB stylesheet in the head (`render-blocking-insight`); three parser-blocking scripts (`render-blocking-insight`); 420 KB PNG as the largest element (`image-delivery-insight`); image without width and height (`unsized-images`); 300 ms busy loop after load (`total-blocking-time`); 60 KB unminified script (`unminified-javascript`); 301 redirect before the page (`redirects`) |
| accessibility | 10 | image without alt (`image-alt`); button without a name (`button-name`); low-contrast text (`color-contrast`); missing lang (`html-has-lang`); unlabelled input (`label`); invalid ARIA role (`aria-roles`); duplicate id used by aria-labelledby (`duplicate-id-aria`); skipped heading level (`heading-order`); empty link (`link-name`); `user-scalable=no` (`meta-viewport`) |
| best-practices | 6 | console error on load (`errors-in-console`); deprecated API use on load (`deprecations`); no doctype (`doctype`); no charset (`charset`); image displayed at the wrong aspect ratio (`image-aspect-ratio`); geolocation request on load (`geolocation-on-start`) |
| seo | 6 | no title (`document-title`); no meta description (`meta-description`); robots noindex (`is-crawlable`); anchor without href (`crawlable-anchors`); invalid hreflang (`hreflang`); 6 px text (no expected audit: Lighthouse 13.6.0 has no font-size audit) |

The expected audit ids and their categories were checked against a real Lighthouse 13.6.0 run before the
benchmark, not taken from webfold.

### Heavier sites (group `heavy`, and `optimised`)

Each one is its own site (its own directory and origin). `expected_audits` in `ground_truth.json` lists every audit
the condition should fail; `expected_audit` is the first and is the one used for recall. Negative sites (marked
`negative`) plant something a tool should not flag. Ground truth was written from each condition before the wide run.
A one-run pilot of each site was used only to fix broken fixtures, not to change any expected audit. Some expected
audits are passed by Lighthouse 13.6.0 on loopback; those are recorded misses (see the report, section 10).

| Site | Planted condition | Expected audit (primary first) |
|---|---|---|
| heavy-second-origin | scripts, a stylesheet, an image and a fetch from a second origin, no preconnect | third-parties-insight, network-dependency-tree-insight |
| heavy-font-no-swap | two web fonts without font-display | font-display-insight |
| heavy-font-swap | the same faces with `font-display: swap` (negative) | none |
| heavy-large-script | 1 MB script, almost every function unused | unused-javascript |
| heavy-long-task-400 | 400 ms synchronous main-thread task after load | total-blocking-time |
| heavy-long-task-1200 | 1200 ms synchronous main-thread task after load | total-blocking-time |
| heavy-many-images | 40 images: oversized for display, some below the fold without lazy loading, some without dimensions | image-size-responsive, image-delivery-insight, unsized-images |
| heavy-dom | about 3000 elements, the deepest at depth 35 | dom-size-insight |
| heavy-request-chain | CSS imports CSS that loads a font; a script injects a script that fetches JSON | network-dependency-tree-insight |
| heavy-slow-document | main document answered after 800 ms | document-latency-insight, server-response-time |
| heavy-slow-stylesheet | render-blocking stylesheet answered after 600 ms | render-blocking-insight |
| heavy-redirect-chain | three 301 hops, 150 ms each | redirects |
| heavy-uncompressed-text | 300 KB HTML and 200 KB CSS, served without content-encoding | document-latency-insight |
| heavy-cache-none | static assets with no Cache-Control | cache-insight |
| heavy-cache-long | the same assets with a one-year max-age (negative) | none |
| heavy-layout-shift | unsized image above the text, loaded at 400 ms; banner inserted at 500 ms | cumulative-layout-shift, unsized-images |
| heavy-everything | several of the above on one page | render-blocking-insight, unused-javascript, total-blocking-time, dom-size-insight, font-display-insight, cache-insight, image-size-responsive, unsized-images, document-latency-insight |
| heavy-optimised | cached assets, sized images, lazy images below the fold, deferred script, 60 KB of text (negative) | none |

Notes on the construction:

- **Second origin.** `third-party/` inside a site is served by a second `FixtureServer` on another loopback port.
  The page refers to it as `__ORIGIN2__`, which the server replaces in text responses, as it does `__BASE__`. Both
  origins are plain HTTP on 127.0.0.1. Its `_headers.json` allows cross-origin reads.
- **Delays.** `_delays.json` maps a path to a hold in milliseconds, applied before the response (also for redirects).
- **Gzip.** The sibling server gzips text for clients that send `Accept-Encoding: gzip`. This is the default for all
  sites, including the uncompressed one, which turns it off with `_options.json` (`{"gzip": false}`). The sibling's
  server is not modified.
- **Fonts.** `font-a.ttf` and `font-b.ttf` are copies of system TrueType fonts, Carlito-Regular and Caladea-Regular
  (`/usr/share/fonts/truetype/crosextra/`). Nothing was generated or subset. Carlito-Regular sha256
  `f6418f708baede9789daef5d458c0f53d2a888af9820e8062934e504fedc6595`; Caladea-Regular sha256
  `f1e899278b7b4491aba5b6a8253c4b04c050cc59b21865be5c37559a775153cd`. WOFF2 was not built.
- **Images, JavaScript, CSS.** Generated by `gen_fixtures.py` with the standard library: PNGs from pixel rows, and
  compact JavaScript and CSS of the stated size. The JavaScript is one function per line with no comments.

## Definitions

- **Success rate**: runs that exited 0, wrote an LHR with categories, and did not time out, divided by all runs.
- **Decided audit**: an audit with a numeric score whose `scoreDisplayMode` is `binary`, `numeric` or
  `metricSavings`. Manual, informative, notApplicable and error audits are not decided.
- **Fail**: a decided audit with score below 0.9 (binary audits score 0 or 1).
- **Site verdict**: for one tool, one site and one audit: the median score over that tool's successful runs in which
  the audit was decided. Undecided in every run means no verdict.
- **Detected**: the expected audit has a verdict and fails. **Recall** is detected over planted sites with an
  expected audit, overall and per category. A planted site with no successful run, or with the expected audit
  not decided, is not detected. The status column in the report says which.
- **Control false alarms**: audits that fail (verdict) on the control site, with the number of runs failing.
- **Agreement**: over (site, audit) pairs that both tools decided, the share where both pass or both fail.
  Per category uses Lighthouse's grouping of the audit, falling back to webfold's.
- **Errored or not applicable where the other scored**: pairs where one tool did not decide an audit and the other
  did. webfold's error messages are listed from its successful runs.
- **Decided coverage** (section 7): the universe is the (site, audit) pairs where Lighthouse's status is `scored` or
  `not-applicable`. A tool's status for a pair comes from its successful runs: `scored` if any run decided the audit
  (binary, numeric or metricSavings with a score); otherwise the most common scoreDisplayMode of its records
  (`notApplicable` counts as `not-applicable`); `absent` if the audit is in no run; `no-run` if the tool had no
  successful run. A pair is covered when webfold's status is `scored` or `not-applicable`. Reported overall, per
  category (Lighthouse's grouping) and per audit below 100%, with webfold's most common error message.
- **Agreement by outcome** (section 8): over the pairs both tools decided (the universe of section 3), the 2x2 table
  of pass and fail. Agreement on the pairs where at least one tool fails is both-fail over (both-fail +
  webfold-only fail + Lighthouse-only fail). Pass/pass pairs are not in that figure. The four cells sum to the
  section 3 pair count (tested).
- **Metric quality on the heavier fixtures** (section 9): for FCP, LCP, TBT, Speed Index, CLS and TTI (`interactive`),
  each site's median over a tool's successful runs, the absolute difference, and the difference over Lighthouse's
  value (Lighthouse above 0 only). Median absolute and relative differences and Spearman are across the heavy sites.
  Distinct webfold values counts the distinct per-site medians (3 decimals), in the heavy group and across all sites;
  1 means the model returns the same value everywhere.
- **Run-to-run stability** (section 11): for each tool and audit, a site counts when at least two runs decided the
  audit. Its outcome (fail when the score is below 0.9) is unstable when the decided runs disagree. For each metric
  the coefficient of variation is the sample standard deviation over the mean of a tool's successful runs on a site;
  the table gives its median over sites. A site whose mean is 0 has no CV and is counted separately.
- **Expected audits on the heavier fixtures** (section 10): every expected audit per site with its status for each
  tool, and the audits each tool failed on each negative site. This is not part of recall.
- **Category score**: the category score times 100, median over successful runs. Mean absolute difference, Pearson
  and Spearman are across sites that both tools scored. Pearson and Spearman are null with fewer than three sites or
  a constant series.
- **Metrics**: `numericValue` for FCP, LCP, TBT, CLS and Speed Index, median over successful runs per site.
  Median absolute difference and median relative difference (|webfold - Lighthouse| / Lighthouse, where Lighthouse is
  above 0). Spearman across sites. The report also counts how many of webfold's metric values are flagged
  `modelled: true`.
- **Wall s**: the runner's wall time for the whole child process. For Lighthouse this includes starting Chromium
  and the throttled page load.
- **CPU s (wait4)**: user plus system time from `wait4` on the direct child. It includes the children the child
  reaped, not children that were killed and never reaped.
- **Peak RSS MB (wait4)**: `ru_maxrss` from `wait4`. This is the largest single process in the child's reaped tree,
  not a sum over the tree. It does not add up Chromium's processes.
- **Tree peak RSS MB (sampled)**: sampled every 100 ms from /proc over the child and every process below it. The
  largest sum of resident memory seen in one sample. Shared pages are counted once per process, so this is an upper
  bound.
- **Tree CPU s (sampled)**: the root's utime, stime, cutime and cstime at its last sample. It includes the CPU of
  descendants the root reaped, but misses anything in the last 100 ms, and anything the root never reaped.
- **Pages per minute**: 60 divided by the median wall time of one run. Each run audits one page.
- **Load average**: `/proc/loadavg` at the start and at the end of the run. Other builds ran on this machine.

## Limits

- The fixtures are synthetic: one page per site, one planted condition, a minimal template. Real pages combine
  conditions, and interactions between audits are not tested.
- Each condition maps to one primary expected audit by a hand-written table. Recall says nothing about other audits
  that should fail on a page; section 10 lists the others for the heavier sites. Side-effect failures on basic sites
  appear only in the control's false-alarm list.
- Several heavier conditions are not seen as failures by Lighthouse 13.6.0 on loopback, for reasons of its scoring:
  `dom-size-insight` is scored by its effect on interaction latency, which is zero with no interaction, and
  `font-display-insight` by the cost of text being invisible, which is zero when the font loads within the block
  period. Those are recorded as misses for both tools. The pages were not changed to produce a failure.
- A condition that headless Chromium does not expose to Lighthouse is recorded as a miss, not swapped for another
  audit. The same applies to webfold.
- seo-small-font has no Lighthouse 13.6.0 audit and is not scored by either tool.
- Plain HTTP on 127.0.0.1. Lighthouse treats localhost as secure, so `is-on-https` passes for both tools. No real
  network, CDN, TLS or DNS latency is present, and no certificate handling is exercised. The second origin is
  another port on the same host.
- Slow responses are fixed holds in the fixture server. They are not measurements of real network latency.
- Lighthouse simulates a throttled network and CPU (mobile preset). webfold's metrics come from its own engine and
  are modelled. Metric agreement is agreement between two models, not validation against real user timing.
- Each Lighthouse run starts Chromium afresh. A warm browser would be faster. webfold has no browser at all.
- webfold was run from whichever binary the runner selected, recorded with its path, profile, sha256 and mtime. Its
  speed and memory apply to that build profile only.
- Speed and memory come from few runs on a shared machine. Treat medians as indicative.
- wait4 peak RSS is a single-process maximum, and the sampled tree sum double-counts shared pages. Neither is an
  exact memory footprint.
- Verdicts are medians over successful runs. With three runs one outlier does not change a verdict.
- Correlations use one value per site over a small number of sites, so they are weak evidence of general agreement.
  The heavy group has 17 sites, which is still small.
- Decided coverage is over Lighthouse's universe on these pages, not Lighthouse's whole audit list.
- Stability uses three runs per tool. One flip in three runs, or a CV from three values, is weak evidence.
- The control is a single page, so its false alarms do not show how often either tool misfires on real pages.
