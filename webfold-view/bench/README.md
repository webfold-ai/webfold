# bench/ — M0 footprint + M3 parity harness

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

## fixture_registry

`cargo run --release --bin fixture_registry` (PLAN.md M3.2's gate
command).

Walks `bench/fixtures/` and emits two artefacts:
- `bench/fixtures/registry.json` — index: every fixture's path,
  SHA-256, domain, last-verified date, sibling provenance pointer.
- `bench/fixtures/registry.sha256` — per-fixture SHA-256 manifest
  in `sha256sum -b`'s native format.

`cargo run --release --bin fixture_registry -- --check [--strict]`
verifies every fixture's bytes hash to its pin; `--strict` additionally
requires every fixture to have a sibling `.provenance.json`.

The negative mutation control
`bench/fixtures/fixture_registry_pin_mismatch.sh` appends a byte to
`html/minimal.html`, asserts `--check --strict` flips RED, then
restores. BASELINE GREEN → MUTANT RED → RESTORE GREEN.

## footprint_compare

`cargo run --release --bin footprint_compare` (PLAN.md M3.3's gate
command).

Spawns `m0_footprint` and a Chromium-class browser (`chromium`,
`chromium-browser`, or `google-chrome` on `PATH`) under
`/usr/bin/time -v`, parses `Maximum resident set size` from each
child's stderr, and emits a JSON report with cold_start_ms,
rss_peak_kb, wall_ms for both sides plus rss_ratio / cold_start_ratio
/ deltas.

Self-comparison guard: if the resolved baseline path equals the
resolved self path, the gate exits RED with a 'self-comparison'
message before any spawn — the negative mutation control
`tools/webfold-view/mutants/footprint_compare_self_baseline.sh`
forces `BASELINE_BINARY = "m0_footprint"` and expects the guard to
fire.

## quality_parity

`cargo run --release --bin quality_parity` (PLAN.md M3.4's gate
command).

Walks `bench/fixtures/registry.json`, runs each fixture through
`webfold::document::convert_bytes`, scores the result against
expected substrings declared in the per-fixture provenance. Per
fixture: every expected substring must appear in the extracted
markdown, plus a min_chars floor. `--check` asserts every fixture
is at quality 1.0.

Two unit tests in the bin cover the branches no production fixture
exercises:
- `empty_markdown_scores_zero` — `None` / `""` / whitespace-only
  markdown scores 0.0
- `non_empty_partial_scores_partial_not_one` — markdown that hits
  all substrings but is far below `min_chars` scores a small partial
  (not 1.0)

The negative mutation control
`tools/webfold-view/mutants/quality_parity_empty_pass.sh` flips the
partial-score branch's char-floor multiplier to `* 1.0`, and expects
the second test to fail.

## provenance_record

`cargo run --release --bin provenance_record` (PLAN.md M3.5's gate
command).

For each fixture, emits a JSON record with:
- `fixture_id` / `fixture_path` / `fixture_sha256`
- `git_commits`: `{ webfold, webfold-view, fixture_registry_sha256 }`
- `rustc_version`, `binary_path`, `command`, `wall_ms`,
  `timestamp_utc`

`cargo run --release --bin provenance_record -- --verify` asserts
every run has a non-empty value for each required field. `webfold`'s
HEAD is resolved by probing `WEBFOLD_DIR` (env var), then
`/home/ctown/projects/webfold`, then `../webfold` (cwd-walk does not
work from the orca worktree).

The negative mutation control
`tools/webfold-view/mutants/provenance_record_missing_field.sh`
appends a non-existent repo key to `REQUIRED_GIT_KEYS`; the runs
lack that key, so `--verify` exits non-zero with
`git_commits.<key> missing`. BASELINE GREEN → MUTANT RED → RESTORE
GREEN.
