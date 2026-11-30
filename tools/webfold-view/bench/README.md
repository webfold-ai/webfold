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

Emits a JSON document with one row per Chromium CDP method (27 rows over Page / Runtime /
DOM / Target / Network / Input / Emulation: 4 `supported`, 10 `partial`, 13 `unsupported`).
Each row answers one question: **can a host call a `webfold::engine::Engine` method that
does what this CDP method does?** The status is hand-graded from the source of `webfold` at
the revision pinned in `Cargo.toml` (8b164d6, re-read 2026-10-09; a unit test fails if the
pin and the graded rev diverge), and every `supported`/`partial` row names its `impl`. A
free function in a `webfold` module that a host could compose (for example
`layout::layout_page`, `render::ops_to_screenshot`) is mentioned in `notes` but not credited.

Evidence grade: **`anchor`** (a reading of source), not `measured`. The table is not the
result of running anything against Chromium, and it must not be quoted as CDP parity. An
earlier revision of this README called it `measured`; that was wrong.

### `--out=<path>` flag

Write the JSON to a file in addition to stdout.

### `--check` flag

Asserts a fixed `CHECK_FIXTURE` of 12 `(domain, method, expected_status)` rows keeps its
status. Used by `tools/webfold-view/mutants/cdp_compat_matrix_unsupported_marked_supported.sh`
(BASELINE GREEN -> MUTANT RED -> RESTORE GREEN).

### `--against-cdp-conformance <path>` flag

Reads the JSON that `webfold`'s `src/compat/gen_matrix.mjs` writes next to `docs/CDP-CONFORMANCE`
(rows of `{method, status, notes}`, with `status` one of `PASS`, `FAIL`,
`NO-OP-ACKNOWLEDGED`, `UNSUPPORTED`; a top-level array or an object with a `rows` array;
`note` is accepted for `notes`) and prints each API row beside the wire-protocol result for
the same `Domain.method`:

```json
{ "cdp_method": "Page.reload",
  "api_reachability": { "status": "partial", "impl": "...", "notes": "..." },
  "wire_protocol":    { "status": "PASS", "notes": "..." },
  "relation": "both" }
```

The two columns are never merged. `relation` only names how they relate (`both`,
`wire_only`, `api_only`, `neither`, `wire_not_exercised`), and wire methods with no API row
are listed under `wire_only_methods`. At the pinned rev the wire server implements
`Page.reload` and `Page.captureScreenshot` although `Engine` has no method of those names, so
these disagree on purpose: the wire column is evidence about webfold's server (`webfold`
headless serve), not about `webfold-view`, which is not a CDP server. Unknown status
strings, duplicate methods, an empty row list or invalid JSON are errors (exit 2), never
silently skipped. With `--check`, the file must also parse.

Tested on `bench/testdata/cdp-conformance.sample.json`, a synthetic file written to the
documented shape; its statuses are not measurements. As of this pass webfold's real
conformance JSON had not been published, so none has been ingested. Control:
`tools/webfold-view/mutants/cdp_conformance_status_parse.sh`.

### Three-column discipline (`AGENTS.md` §3, `TEST-PLAN.md` §PARITY REG-1)

| Column | Value |
|---|---|
| Quality | N/A: M3.1 enumerates surface coverage, not extraction quality. |
| Speed / footprint | N/A: a static data emit. |
| Baseline | None run. The table is a reading of `webfold`'s API; no Chromium was run. Incumbent-side harness data lives in `webfold-bench/parity-harness/PARITY-MATRIX.md`. |

## fixture_registry

`cargo run --release --bin fixture_registry` (PLAN.md M3.2's gate
command).

Walks `bench/fixtures/` and emits two artefacts:
- `bench/fixtures/registry.json` — index: every fixture's path,
  SHA-256, domain, last-verified date, sibling provenance pointer.
- `bench/fixtures/registry.sha256` — per-fixture SHA-256 manifest
  in `sha256sum -b`'s native format.

The manifest's paths are relative to `bench/fixtures/`, so verify with
`(cd bench/fixtures && sha256sum -c registry.sha256)`; run from the repository root the
same command reports 7 missing files.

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

Status 2026-10-09: not run to completion on the evidence host. It needs a Chromium-class
binary on `PATH` and `/usr/bin/time`; neither exists there, so both sides report
`available: false` and the bin exits 2. The `SELF_BINARY` is found on `PATH`, not in the
cargo target directory.

## quality_parity

`cargo run --release --bin quality_parity` (PLAN.md M3.4's gate
command).

Walks `bench/fixtures/registry.json`, runs each fixture through
`webfold::document::convert_bytes` (extension passed WITHOUT a dot: with `".html"` every
fixture silently scored 0.0 before 2026-10-09; there is no fallback to a `webfold` CLI on
`PATH`), scores the result against
expected substrings declared in the per-fixture provenance. Per
fixture: every expected substring must appear in the extracted
markdown, plus a min_chars floor. `--check` asserts every fixture
is at quality 1.0.

Result 2026-10-09: `--check` PASS, 7 of 7 fixtures at 1.0 (`--dump=<fixture id>` prints the
markdown a fixture is scored on, for authoring `expected` lists). Four unit tests call the
production scorer `score_markdown`; two cover the branches no production fixture
exercises:
- `empty_markdown_scores_zero` — `None` / `""` / whitespace-only
  markdown scores 0.0
- `non_empty_partial_scores_partial_not_one` — markdown that hits
  all substrings but is far below `min_chars` scores a small partial
  (not 1.0)

The negative mutation control
`tools/webfold-view/mutants/quality_parity_empty_pass.sh` flips the
partial-score branch's char-floor multiplier in `score_markdown` to `* 1.0`, and expects
the second test to fail.

## dom_parity

`cargo run --release --bin dom_parity -- --check` (PLAN.md M3.4's depth leg).

For each fixture compares landmark counts (title, h1, h2, p, a, code, img) in the raw HTML
against those in `webfold::headless::build_dom_tree`'s `Document`. The HTML side is a
tokenizer-style count that matches exact tag names and ignores comment, `<script>` and
`<style>` content; it is not a browser parse. Result 2026-10-09: PASS, 7 of 7 at 1.0. The
bin did not compile before that date (an unused `serde` derive with no `serde` dependency),
and its first HTML counter matched `<p` against `<pre>` and counted `<h2>` inside a script
string, which made 3 fixtures read 0.857. Control: `dom_parity_empty_pass.sh` mutates the
`compare` function and expects the hand-built-mismatch unit test to fail (a corpus
`--check` cannot see that mutant now that every fixture is at 1.0).

## provenance_record

`cargo run --release --bin provenance_record` (PLAN.md M3.5's gate
command).

For each fixture, emits a JSON record with:
- `fixture_id` / `fixture_path` / `fixture_sha256`
- `git_commits`: `{ webfold, webfold-view, fixture_registry_sha256 }`
- `rustc_version`, `binary_path`, `command`, `wall_ms`,
  `timestamp_utc`

`cargo run --release --bin provenance_record -- --verify` asserts
every run has a non-empty value for each required field. The
`webfold` commit is the revision in `Cargo.lock` (what was compiled in); earlier it was a
probed sibling checkout's HEAD or `"unknown"`, which `--verify` accepted. `--verify` now
rejects `"unknown"`. Known defect, not fixed: `fixture_registry_sha256` is the first
fixture's hash, not a hash of the registry.

The negative mutation control
`tools/webfold-view/mutants/provenance_record_missing_field.sh`
appends a non-existent repo key to `REQUIRED_GIT_KEYS`; the runs
lack that key, so `--verify` exits non-zero with
`git_commits.<key> missing`. BASELINE GREEN → MUTANT RED → RESTORE
GREEN.
