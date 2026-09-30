# bench/ — M0 footprint measurement + M3.1 CDP compat matrix

## m0_footprint

`cargo run --release --bin m0_footprint -- --report` (PLAN.md M0.5's gate command).

Drives the real M0 L3(convert)->L4(structured_surface, host_api) path once over a
generated ~4000-paragraph HTML fixture, sampling `/proc/self/status` `VmRSS`
immediately before generating the fixture and again immediately after conversion +
query + open complete. Linux-only. Acquisition (M0.2) is intentionally excluded
from this cold path — see `bench/m0_footprint.rs`'s module doc for why.

### Three-column discipline (`AGENTS.md` §3, `TEST-PLAN.md` §PARITY REG-1)

| Column | Value |
|---|---|
| Quality | N/A for this task — M0.5 measures footprint only, not extraction quality. Quality parity is M3.4's job. |
| Speed / footprint | cold_start: 17.6-30.6 ms (4 single-process runs, release build, see raw runs below); RSS delta: 4860-4920 kB (~4.8 MB), stable across runs |
| Baseline | **None yet.** This is `webfold-view`'s first self-measurement (`SPEC.md` §6.3, `CLAIMS.md` C5/C6: "the footprint/fidelity half has no run" before this task closed it). A Chromium-via-CDP baseline is `PLAN.md` M3.3's job, not M0's — do not read the numbers below as a comparison against anything. |

## cdp_compat_matrix

`cargo run --release --bin cdp_compat_matrix` (PLAN.md M3.1's gate command).

Emits a JSON document enumerating Chromium CDP method coverage by
`webfold-view` (via its `webfold` dependency). 23 rows covering the
Page / Runtime / DOM / Target / Network / Input / Emulation domains;
6 `supported`, 3 `partial`, 14 `unsupported`/`not_in_scope`. The matrix
is a static curated list — every row's status cites the exact
`webfold` API path it maps to (`Engine::goto` for `Page.navigate`, etc.)
and is meant to be edited by hand when the underlying `webfold` API
moves, not the other way around.

### `--out=<path>` flag

Write the JSON to a file in addition to stdout. Useful for `bench/`
artefacts that other tools consume.

### `--check` flag

Asserts a fixed `CHECK_FIXTURE` of 12 `(domain, method, expected_status)`
rows is preserved. Used by `tools/webfold-view/mutants/cdp_compat_matrix_unsupported_marked_supported.sh`
(BASELINE GREEN -> MUTANT RED -> RESTORE GREEN). Same protocol as
`tools/webfold-view/mutants/m0_*` and `m2_*`.

### Three-column discipline (`AGENTS.md` §3, `TEST-PLAN.md` §PARITY REG-1)

| Column | Value |
|---|---|
| Quality | N/A — M3.1 enumerates surface coverage, not extraction quality. Quality parity is M3.4's job. |
| Speed / footprint | N/A — generation is a static data emit, sub-millisecond per run. |
| Baseline | Chromium CDP (the reference surface). The matrix's `supported`/`partial` columns are the delta against that baseline; incumbent-side harness data lives in `webfold-bench/parity-harness/PARITY-MATRIX.md`. |

### Evidence grade

`measured` (`AGENTS.md` §3) — an automated command ran on the named hardware below
and its output was read, not copied from another project.

### Raw runs

Hardware: 13th Gen Intel(R) Core(TM) i5-1340P, 16 logical CPUs, Linux
6.12.90+deb13.1-amd64 x86_64, Kali GNU/Linux Rolling, rustc 1.96.1
(31fca3adb 2026-06-26), `cargo run --release --bin m0_footprint -- --report`,
2026-09-29. Single-process-per-run numbers (not median-of-N; M0.5's gate is a
single `--report` invocation, not a PARITY-grade sampled benchmark — see
`TEST-PLAN.md` §PARITY for the cold/hot 7-sample discipline that applies at M3):

| Run | cold_start_us | rss_before_kb | rss_after_kb | rss_delta_kb |
|---|---|---|---|---|
| 1 | 17581 | 2440 | 7360 | 4920 |
| 2 | 30602 | (not printed by `--report`'s grep filter; delta only) | | 4860 |
| 3 | 28303 | | | 4860 |
| 4 | 26759 | | | 4860 |

### Mutation control

`tools/webfold-view/mutants/m0_5_rss_sampled_after_load.sh` demonstrates RED on
freezing the after-load RSS sample to the before-load value (the named fault:
"read `/proc/self/status` once at process start instead of after load"), GREEN on
restore — see `tools/webfold-view/controls.sh`.
