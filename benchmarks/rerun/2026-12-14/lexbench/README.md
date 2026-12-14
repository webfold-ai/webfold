# Lexbench receipts, 2026-12-14: the full pass for webfold and Chrome

Orca item 540, round 4. Two files record the attempts the runner refused (`setup.log`, `run.log`);
the rest record the completed pass. The numbers in the README come from `chrome/` and `webfold/`
here: every row is one task attempt at k=1 over the 1,928-task set (dataset 0.4.2, `manifest.json`
sha256 `0a0274af9cd8…`), and a task passes when its attempt passes.

## Result

| Engine | Build | Passed | Failed | Unsupported | Rows | Wall | Started (UTC) |
|:--|:--|--:|--:|--:|--:|:--|:--|
| Chrome for Testing | 151.0.7922.47, sha256 `3b0be9872ea9…` (the runner's `ENGINE_DEFS` pin) | **1,928 / 1,928** | 0 | 0 | 1,928 | 5:13 | 2026-12-14 18:50:41 |
| webfold | v0.2.0 built from main `26a71a91` (`cargo build --release --bin webfold`, default features), sha256 `c23d390e36be…` | **1,681 / 1,928** | 246 | 1 | 1,928 | 10:05 | 2026-12-14 18:56:11 |
| webfold, `js-coroutines` | v0.2.0 from the same commit with `--features js-coroutines`, sha256 `851c753c6c4a…` (ablation, below) | **1,925 / 1,928** | 3 | 0 | 1,928 | 4:09 | 2026-12-14 19:39:29 |

Every webfold failure is `cdp_semantic`; the one unsupported task is `engine_unsupported`.
By subset (`webfold/summary.txt`; Chrome passes every task of every subset):

| Subset | Tasks | webfold passed | webfold rows by status |
|:--|--:|--:|:--|
| l1.raw_cdp | 375 | 375 | pass=375 |
| l1.selenium | 87 | 87 | pass=87 |
| l1.chromedp | 92 | 92 | pass=92 |
| l1.ferrum | 92 | 92 | pass=92 |
| l1.cdp_use | 92 | 92 | pass=92 |
| l1.pydoll | 92 | 92 | pass=92 |
| l1.stagehand | 92 | 92 | pass=92 |
| l1.chrome_remote_interface | 92 | 92 | pass=92 |
| l1.agent_browser_scenarios | 89 | 89 | pass=89 |
| l1.agent_browser_tool | 78 | 77 | pass=77, fail=1 |
| l1.rod | 92 | 90 | pass=90, fail=2 |
| l1.chromiumoxide | 92 | 70 | pass=70, fail=22 |
| l1.playwright | 142 | 90 | pass=90, fail=52 |
| l1.puppeteer | 143 | 81 | pass=81, fail=62 |
| l1.chrome_devtools_mcp | 90 | 0 | fail=90 |
| l2.web_platform | 182 | 170 | pass=170, fail=11, unsupported=1 |
| l2.playwright | 3 | 0 | fail=3 |
| l2.puppeteer | 3 | 0 | fail=3 |

## Ablation: the `js-coroutines` feature

A third container (same line, same setup, `round4-ablation.log`) built webfold twice from the same
commit and ran the webfold pass after each build, `--jobs 4` as above:

| Build | Passed | Failed | Rows | Wall | Remaining failures |
|:--|--:|--:|--:|:--|:--|
| default features (a repeat of the receipted run: same counts in every subset) | 1,681 / 1,928 | 246 + 1 unsupported | 1,928 | 10:17 | as above |
| `--features js-coroutines` | **1,925 / 1,928** | 3 | 1,928 | 4:09 | `l1.rod`: `sc_app_cart_persists_reload__rod`, `sc_app_locked_without_login__rod` (an 8 s `wait_for_function` timeout each); `l2.web_platform`: `r3_fv_computedstylemap` (an empty inline `computedStyleMap`) |

The 244-task gap is the feature. The per-task CDP transcripts of the default build's failing tasks
carry the engine's own refusal - `webfold cannot run this in-page function natively: suspending
generators and async functions require the js-coroutines feature` - on the `click`, `fill` and
`Runtime.callFunctionOn` steps the drivers wait on (`failure-samples.txt`). `js-coroutines` is not
part of `default` (Orca item 422), and the README's build line is `cargo build --release`, so the
Engine face carries 1,681 first and 1,925 beside it. The receipts for the feature build are in
`webfold-jscoroutines/` (`run_manifest.json` records the binary's own sha256).

## What was run

Both runs, in one container (LXC, Debian 13, 4 cores, 6,144 MB, rustc 1.97.0), from
`bench/tests/lexbench` after the steps in `round4-setup.log`:

```sh
python3 -m runner.run run --engines chrome --score-mode independent --chrome-baseline best_effort \
  --seed official20260709 --k 1 --jobs 4 --host-telemetry on --run-id item540-chrome-full --provenance-level minimal
python3 -m runner.run run --engines webfold --score-mode independent --chrome-baseline best_effort \
  --seed official20260709 --k 1 --jobs 4 --host-telemetry on --run-id item540-webfold-full --provenance-level minimal
```

(the runner writes the run ids as `item540_chrome_full` and `item540_webfold_full`; both were
also given `--no-progress --color never`). The environment, in order, every step with its exit
line in `round4-setup.log`:

1. `cargo run -p bench-fetch -- fetch lexbench` in `bench/`: 2,403 files verified.
2. `npm ci`; a Python 3.13 venv with `pip install -e '.[drivers,dev]'` and `pip install
   cdp-use==1.4.5`; `gem install ferrum -v 0.17.2`; `go build` for the chromedp and rod adapters;
   `cargo build` for the chromiumoxide adapter (its manifest gets its own `[workspace]` table).
3. The pinned browser and bridge, **met, not edited**: Chrome for Testing 151.0.7922.47 (the
   `ENGINE_DEFS` pin) and chromedriver 150.0.7871.49 (the `harness_pins.json` pin, sha256 prefix
   `3969c40b8e13`), each taken from the URL in that version's own JSON manifest at
   `googlechromelabs.github.io/chrome-for-testing/<version>.json` (`linux64`), unzipped, and
   placed as real files: the whole `chrome-linux64` tree under
   `build_artifacts/chrome-for-testing/bin/` and the binary itself with `install -m 0755`; the
   chromedriver with `install -m 0755 build_artifacts/chromedriver/bin/chromedriver`. A symlink is
   refused by the runner (`executable escapes the repository`, `run.log`), and a non-pinned binary
   by the sha256 check (`sha256 mismatch`, `run.log`); `doctor` then reports both pins `ok`.
   Downloaded archives: `chrome-linux64.zip` 193,274,825 bytes, sha256
   `14ac03a67e154e3f8bbc57e03ef03315fda8fedff8e045eee8b31500283a33f4`; `chromedriver-linux64.zip`
   11,039,657 bytes, sha256 `e0c00050b3cf48c359517bbbd060839099720049f628142caa6d3a079c165977`.
   Chrome's shared libraries come from Debian (`libnss3`, `libatk-bridge2.0-0t64`, `libcups2t64`,
   `libgbm1`, `libgtk-3-0t64`, `libasound2t64`, fonts, ...); `ldd` reports nothing missing.
4. webfold from main `26a71a91f459711103184b0a17f06549fc602cd2`: `cargo build --release --bin
   webfold`, the binary installed at `build_artifacts/webfold/bin/webfold` and declared in
   `build_artifacts/active-set.json` (webfold is the harness's local engine: "unpinned; set by
   build_artifacts/active-set.json"). Chrome gets no entry there, so the committed pin stayed in
   force.
5. `python3 -m runner.run doctor` (every harness pin `ok`, both engines `ready`) and
   `python3 -m runner.run validate` (1,928 tasks, 18 subsets).

## Files

| Path | Contents |
|:--|:--|
| `setup.log`, `run.log` | The earlier attempts the same day: the environment with the distribution Chromium 156, and the two refusals (`executable escapes the repository`, then `sha256 mismatch: expected 3969c40b8e13, got dfe7d7828117`). |
| `round4-setup.log` | The environment above, step by step, with the pin checks (`pin_match=yes`, `pin12_match=yes`, `symlink=no`). |
| `round4-run.log` | Both runs: the command lines, the runner's own digest and completion lines, the status and per-subset summaries, the artifact sizes. |
| `round4-ablation.log` | The ablation container: the same setup, the default build and its repeat run, the `js-coroutines` build and its run, the summaries. |
| `chrome/`, `webfold/`, `webfold-jscoroutines/` | `results.jsonl.gz`: the runner's raw per-task rows (status, failure class and origin, duration, engine provenance); `per-task.tsv`: one line per task (task, subset, layer, driver, status, failure class and origin, duration in ms); `summary.txt`: the counts; `run.log`: the runner's console output; `run_manifest.json`: the runner's manifest with the `resolved_tasks` digest array (1,928 entries) removed for size, everything else as written (engine identities, harness pins, runner and fixture digests, host telemetry); `scorecard.md`, `scores.json` (the first two): generated by the runner, `score_eligible: false` because a single-engine run is not the harness's k=3 score. |
| `failure-samples.txt` | A digest of the per-task CDP transcripts of up to two failing tasks per subset (both builds): the result row, the distinct driver error strings, the grader's evidence. The transcripts themselves are not committed. |

## Limits

- k=1: one attempt per task and engine, so no k=3 "all attempts pass" rule is applied, and the
  harness's formal score is not produced for a single-engine run (`partial engine set`). The
  numbers are per-task pass counts read from `results.jsonl`.
- Host telemetry in both runs flagged `cpu_pressure`, `swap_activity` and `swap_in_use` on the
  4-core, 6,144 MB container with four workers (`run_manifest.json`, `host_telemetry.summary`);
  that affects time, not the functional status of a task.
- `WEBFOLD_ALLOW_LOOPBACK=1` was exported for the webfold run (the fixtures are served on
  loopback). The check recorded in `round4-setup.log` shows the headless engine reaching a
  loopback fixture with and without it (`loopback-without-switch-exit=0`,
  `loopback-with-switch-exit=0`), so the switch did not decide any row.
- A first container ran the same procedure from 18:09:43 UTC and measured the same totals
  (Chrome 1,928 in 5:17; webfold 1,681 with 246 failures and 1 unsupported in 10:04), but its
  per-task rows were lost with the container when the artifact transfer was cut short. The rows
  committed here are from the second container, which started at 18:43:20 UTC; the ablation
  container's default-build repeat (19:28 UTC) measured the same counts a third time.
- The catalogue's 1,928/1,928 for webfold (2026-11-03, runs 17-19) has no committed rows and no
  recorded build; the closest receipted figure is 1,925/1,928 with `js-coroutines` here. Which
  commit or build produced the earlier figure is not measured.
