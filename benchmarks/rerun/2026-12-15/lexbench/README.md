# Lexbench receipts, 2026-12-15: the full pass with `js-coroutines` on by default

Orca item 544. The owner's answer (e14283) put `js-coroutines` in the package default so the four
CLI binaries build with it, while the library never requires it. This is the full Lexbench pass at
that default, in the round-4 shape (pinned Chrome for Testing, the same runner, k=1). Every row is
one task attempt over the 1,928-task set (dataset 0.4.2, `manifest.json` sha256 `0a0274af9cd8…`),
and a task passes when its attempt passes.

## Result

| Engine | Build | Passed | Failed | Unsupported | Rows | Wall | Started (UTC) |
|:--|:--|--:|--:|--:|--:|:--|:--|
| Chrome for Testing | 151.0.7922.47, sha256 `3b0be9872ea9…` (the runner's `ENGINE_DEFS` pin) | **1,928 / 1,928** | 0 | 0 | 1,928 | 5:55 | 2026-12-15 06:09:00 |
| webfold | v0.2.0, default features (now including `js-coroutines`), sha256 `7b8757a560f6…` | **1,925 / 1,928** | 3 | 0 | 1,928 | 4:22 | 2026-12-15 06:15:07 |

The three webfold failures:

| Subset | Task | Status |
|:--|:--|:--|
| l1.rod | `sc_app_cart_persists_reload__rod` | fail, `cdp_semantic` (an 8 s `wait_for_function` timeout) |
| l1.rod | `sc_app_locked_without_login__rod` | fail, `cdp_semantic` (an 8 s `wait_for_function` timeout) |
| l2.web_platform | `r3_fv_computedstylemap` | fail, `cdp_semantic` (an empty inline `computedStyleMap`) |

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
| l1.agent_browser_tool | 78 | 78 | pass=78 |
| l1.rod | 92 | 90 | pass=90, fail=2 |
| l1.chromiumoxide | 92 | 92 | pass=92 |
| l1.playwright | 142 | 142 | pass=142 |
| l1.puppeteer | 143 | 143 | pass=143 |
| l1.chrome_devtools_mcp | 90 | 90 | pass=90 |
| l2.web_platform | 182 | 181 | pass=181, fail=1 |
| l2.playwright | 3 | 3 | pass=3 |
| l2.puppeteer | 3 | 3 | pass=3 |

The 2026-12-14 pass measured the same three failures with `--features js-coroutines` (1,925) and
246 failures plus 1 unsupported without it (1,681); the ablation showed the gap was the feature.
This pass is that behaviour under the shipped default, so the README and the feature table carry
**1,925**.

## What was run

Both runs in one container (LXC, Debian 13, 4 cores, 6,144 MB, rustc 1.97.0), from
`bench/tests/lexbench`, after `setup.sh`:

```sh
python3 -m runner.run run --engines chrome --score-mode independent --chrome-baseline best_effort \
  --seed official20260709 --k 1 --jobs 4 --host-telemetry on --run-id item544-chrome-full --provenance-level minimal
WEBFOLD_ALLOW_LOOPBACK=1 python3 -m runner.run run --engines webfold --score-mode independent \
  --chrome-baseline best_effort --seed official20260709 --k 1 --jobs 4 --host-telemetry on \
  --run-id item544-webfold-full --provenance-level minimal
```

(both with `--no-progress --color never`). `setup.sh` is the full environment recipe and
`setup.log` is its console: the machine line, the toolchain versions, the pin checks, the
four-binary release build, and the no-default proof. The pins were met, not edited:

- Chrome for Testing 151.0.7922.47, archive sha256 `14ac03a67e15…`, binary sha256
  `3b0be9872ea9…` (the `ENGINE_DEFS` pin).
- ChromeDriver 150.0.7871.49, archive sha256 `e0c00050b3cf…`, binary sha256 `3969c40b8e13…`
  (the `harness_pins.json` pin).
- webfold, sha256 `7b8757a560f6…`, built by `cargo build --release --bin webfold --bin webfold-mcp
  --bin webfold-api --bin flaresolverr` with the default features and declared in
  `build_artifacts/active-set.json`.

The library proof, from `setup.log`: `cargo check -p webfold --no-default-features` finishes
green, and `cargo tree -p webfold --no-default-features -e normal | grep -c corosensei` is **0**
(the same tree with default features shows `corosensei v0.3.4`).

## Files

| Path | Contents |
|:--|:--|
| `setup.sh` | The environment recipe: packages, Rust 1.97.0, Lexbench fetch, driver installs, pinned Chrome/ChromeDriver, the four-binary build, the no-default proof and the two run commands. |
| `setup.log` | The console of the machine/toolchain/pin checks, the release build, and the no-default proof. |
| `make-receipt.py` | Derives `per-task.tsv`, `summary.txt`, `results.jsonl.gz` and the trimmed manifest from a run directory; it does not re-score anything. |
| `chrome/`, `webfold/` | `results.jsonl.gz`: the runner's raw per-task rows (status, failure class, duration, engine provenance); `per-task.tsv`: one line per task; `summary.txt`: the counts; `run.log`: the runner's console; `run_manifest.json`: the runner's manifest with the `resolved_tasks` digest array removed for size; `scorecard.md`, `scores.json`; `host_summary.json`. |

## Limits

- k=1: one attempt per task, so the harness's k=3 "all attempts pass" rule is not applied and its
  formal score is not produced for a single-engine run (`partial engine set`). The numbers are
  per-task pass counts read from `results.jsonl`.
- Host telemetry flagged `cpu_pressure`, `swap_activity` and `swap_in_use` (Chrome run) and
  `swap_activity`, `swap_in_use` (webfold run) on the 4-core, 6,144 MB container with four
  workers (`host_summary.json`); that affects time, not the functional status of a task.
- `WEBFOLD_ALLOW_LOOPBACK=1` was exported for the webfold run because the fixtures are served on
  loopback; the round-4 receipt recorded a check that the engine reaches a loopback fixture with
  and without the switch, so it did not decide a row.
- The fetch, validate and doctor console was not preserved in this receipt; only the two run consoles (and the setup checks in `setup.log`) are committed, so this receipt makes no claim about their output.
- The 1,928/1,928 webfold runs from 2026-11-03 have no committed rows and no recorded build; the
  closest receipted figures are this pass and the round-4 one.
