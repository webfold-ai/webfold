# CLAIMS.md: claims ledger for webfold-qa

Every externally observable claim about `webfold-qa` (README, docs, PR descriptions, pitches)
must appear here first, with the evidence grade it needs and the harness that produces it. A
claim not in this ledger is not authorised. Grades follow the repository standard:

* **tested**: a test in this repository passes (`cargo test`) and pins the behaviour.
* **measured**: a number produced by a named command, on a named machine, on a named date, with
  a baseline measured the same way. A number without a measured baseline is a wish.
* **anchor**: a citation of someone else's published result. Never presented as our own.

Status words: `tested`, `measured`, `asserted` (typed by hand, no evidence), `unchecked`
(implemented but not exercised against the real thing), `not implemented`.

## 1. Ledger

| # | Claim | Required grade | Harness | Current status |
|---|---|---|---|---|
| C1 | The visual differ produces byte-identical diff images and results (apart from the duration) across runs | tested | `tests/visual_diff_tests.rs::diff_image_is_byte_identical_across_runs_and_leaves_no_temp_files` | tested |
| C2 | Ignore rectangles and mask images exclude pixels from the comparison; wrong-size masks are a typed error | tested | `visual_diff_tests::ignore_*` | tested |
| C3 | The size-mismatch policies `Fail`, `PadToLargest`, `CropToSmallest`, `ResizeCurrent` behave as documented, `Fail` returns `DiffError::SizeMismatch` | tested | `visual_diff_tests::size_policy_*` | tested |
| C4 | Changed regions are connected components merged by a tunable distance | tested | `visual_diff_tests::regions_*`, `visual::regions` unit tests | tested |
| C5 | CIEDE2000 matches the published Sharma, Wu and Dalal test pairs (six pairs, tolerance 1e-3) | tested | `visual::color::tests::matches_sharma_published_test_data` | tested (six pairs, not all 34) |
| C6 | SSIM equals scikit-image 0.26.0 on one 64x64 pair, globally and over one region (tolerance 1e-9) | tested | `visual_diff_tests::ssim_matches_scikit_image_reference_values`, `bench/reference/ssim_reference.py` | tested on one pair; other image classes unchecked |
| C7 | `DiffConfig::threshold` is not pixelmatch's scale; pixelmatch 0.1 is about 0.0054 | tested | `visual_diff_tests::pixelmatch_threshold_*`, `raw_threshold_is_far_more_lenient_*` | tested (analytic formula, plus one pixel pair) |
| C8 | Baselines are content-addressed, per branch, keyed by name, viewport, theme and locale, with accept/reject/pending, default-branch fallback, hash verification and atomic writes | tested | `tests/baseline_store_tests.rs` | tested; no cross-process locking (one writer per branch) |
| C9 | The webfold backend renders a local file or an http(s) page with `webfold::render::render_page` to a PNG at the requested viewport, honouring `full_page` (content height, capped), device pixel ratio, and `light`/`dark` `prefers-color-scheme` and `@media` width/height rules (the a11y audit reads the same resolved markup), and warns about the options and resources it knows it cannot honour (JavaScript, external stylesheets and images, locale, unknown themes). Claim scope: stable webfold-rendered regression | tested | `tests/capture_tests.rs::webfold_*`, `capture::inprocess::tests` | tested; the scope is webfold's renderer, **not** Chrome. CSS outside webfold's subset (flexbox, grid, floats, `calc()`, pseudo-elements) is laid out differently without any warning |
| C10 | The CDP backend implements navigate / emulate / screenshot / full-page / console+network capture over WebSocket | tested against a scripted endpoint and webfold's own CDP server (viewport, DPR and dark scheme reach webfold's renderer) | `tests/capture_tests.rs::cdp_*` | tested against those two; **unchecked against a real Chromium** (none in the sandbox) |
| C11 | `visual run` compares against baselines, writes diff images, JUnit, JSON and HTML, and exits 0 / 1 / 2 as documented | tested | `tests/visual_run_tests.rs`, `tests/cli_tests.rs` | tested with the webfold backend |
| C12 | The HTML report is self-contained (no external fetches) and passes this repository's own accessibility audit | tested | `visual_run_tests::html_report_is_self_contained_*`, `html_report_passes_the_repos_own_accessibility_audit` | tested by string checks and `audit_html` / `audit_rendered`; **not opened in a real browser, not checked with axe** |
| C13 | The evidence manifest (BLAKE3 per file, root hash) detects modified, missing and unlisted files | tested | `cert::tests::verify_detects_*`, `visual_run_tests::evidence_manifest_*`, `cli_tests::visual_verify_*` | tested |
| C14 | JUnit XML is correctly escaped | tested | `cert::tests::junit_escapes_names_and_messages` | tested (was broken before this change) |
| C15 | `compare_images` is faster than pixelmatch on the 800x600 benchmark pair | measured | `spbench-qa --baselines-dir bench/baselines` | **measured: false** (about 1.7x slower); the claim is forbidden, see section 2 |
| C16 | `webfold-qa visual` CLI wall time vs odiff on the same pair | measured | `bench/baselines/cli_wall.sh` | **measured: odiff is faster** (section 2) |
| C17 | The anti-aliasing filter reduces false positives | measured on a corpus with ground truth | none | **asserted**: no corpus, no measurement. The filter exists; its effect is unquantified |
| C18 | The HTML audit covers WCAG 2.x conformance | measured against a shared corpus (axe-core, Hercules) | none | **not claimed**. It is a rule subset; coverage versus any other tool is unmeasured |
| C19 | Speed ratios versus Hercules, Unleash, Keploy, Postgres-backed stacks, LiteLLM, Portkey, Bifrost | measured (incumbent run on the same machine) | none | **asserted and withdrawn**: those tools could not be run; their figures are labelled ASSERTED and carry no ratio |
| C20 | Memory footprint, allocation counts, dollar savings, uptime | measured | none | **asserted**: figures that sat in table cells with ratios were withdrawn; the rest of the dollar and footprint prose in `docs/` is covered by each file's ASSERTED banner, not individually removed. `webfold-qa gate` now records the real VmRSS instead of constants |
| C21 | Native AXIS arithmetic (composite, goal, category, repeat aggregate, baseline band) matches fixtures derived from `netlify/axis` at `04d79d72` | tested | `cargo test -p webfold-qa --lib axis::tests` | tested: 19 tests; per-capability truth table in `AXIS.md` |
| C22 | Explicit local Cubicle receipt import verifies exact media SHA-256 and PNG decode / WebM header, preserves original bytes, rejects mismatched region on comparison, and produces a private manifest without choosing a baseline | tested | `evidence::cubicle::tests`, `tests/review_cli_tests.rs` | native isolated exact module and review handler tested; full crate execution tracked separately. Unsigned receipt, no actor/PR/build attestation or playback certification |
| C23 | Local manifest verifies canonical unique relative regular-file paths, refuses symlinks and streams file hashes | tested | `evidence::cert::tests::rejects_*` | tested on Unix; non-Unix fallback has no race-free openat proof |

## 2. Measured results

All runs: Linux x86_64, Intel Xeon @ 2.80 GHz, 4 logical CPUs, a **shared** cloud sandbox
(load average 4 to 6 from other processes during the runs, so absolute numbers are noisy), release
build, 2026-10-09. Incumbents run from `bench/baselines` (pixelmatch 8.0.0 on Node 22.22.0,
odiff-bin 4.5.0).

**C15, in-process, same invocation** (`target/release/spbench-qa --iterations 1000 --baselines-dir bench/baselines`;
800x600 pair with one faint and one clear 100x100 change; both tools report 10,000 differing
pixels):

| Tool | Mean per compare | Notes |
|---|---|---|
| pixelmatch 8.0.0 | 2.50 ms (100 runs, PNG decode excluded, no diff image, threshold 0.1) | |
| `compare_images` | 4.32 ms (p50 4.02 ms, p99 8.64 ms, 100 runs) | threshold = `pixelmatch_threshold(0.1)`; also BLAKE3-hashes both inputs and clusters regions |

Result: **webfold-qa is about 1.7x slower than pixelmatch here (ratio 0.58)**. Three repeated
runs gave ratios 0.50 to 0.73. The old documents claimed "7.0x faster than pixelmatch" from an
asserted 42 ms; the measurement points the other way. (Before the identical-pixel and
identical-row shortcuts added in this change the same measurement was ratio 0.22.) There is
headroom: the BLAKE3 fingerprints and region clustering are extra work pixelmatch does not do.

**C16, end-to-end CLI** (`bench/baselines/cli_wall.sh target/release/webfold-qa 40`, two repeats;
process start + PNG decode + compare + exit):

| Command | Mean wall time per run |
|---|---|
| odiff 4.5.0, native binary | 10.9 to 11.4 ms |
| `webfold-qa visual -b -c` (no diff image) | 12.3 to 13.8 ms |
| `webfold-qa visual -b -c --diff-out` | 17.7 to 21.7 ms |
| odiff 4.5.0 via its Node wrapper | 54.5 to 57.2 ms |

Result: odiff is faster than `webfold-qa` end to end on this pair (about 1.1x without a diff image,
about 1.6x to 2x with one). Not measured: larger images, many pairs per process, memory.

**Not measured** (tool could not be run here): Hercules, Unleash, Keploy, Argos/Lost Pixel hosted
services, Postgres-backed stacks, LiteLLM/Portkey/Bifrost. Their previous figures remain in the
code and reports labelled ASSERTED, without ratios.

## 3. Forbidden claims

Until the evidence in section 1 exists, none of these may appear in the README, docs, a PR or a
pitch:

1. "Subsumes", "replaces", "drop-in alternative to" or "equivalent to" Hercules, Argos, Lost
   Pixel, Keploy or Unleash. Say "overlaps with" and point to the README feature-parity table.
2. "Faster than pixelmatch" (C15 measured the opposite) or any "N x faster" / "N x smaller" figure whose baseline is not **MEASURED** by running the
   incumbent on the same machine in the same invocation.
3. "Zero false positives", "eliminates font jitter", or any false-positive rate (C17).
4. "WCAG AAA compliant", "full WCAG coverage", "100+ invariants", or parity with axe-core or
   Hercules (C18).
5. "Pixel-identical to Chrome", or any claim that the webfold backend matches a real browser's
   rendering. It is webfold's own layout and rasteriser with bundled fonts (it does paint gradients and rounded corners, but has no flexbox, grid or floats).
6. "Supports Storybook" without saying a JavaScript-capable CDP endpoint is required; "works with
   Chromium" before C10 is verified against one.
7. "Full CDP compatibility". The client uses a fixed list of methods (see `src/capture/cdp.rs`).
8. Dollar savings, memory footprints, allocation counts ("0 bytes per eval"), or cost
   eliminations (C20).
9. "Traffic capture", "eBPF", "record/replay" for the mock replayer: it replays a JSON session
   only.
10. "Multi-step E2E testing" or "natural-language tests": there is no E2E runner. The report
    format has a `steps` list, but `visual run` produces one `load` step per screenshot.
11. Any claim about the apeiron GPL-3.0-or-later dependency's licensing consequences: it is an
    open question flagged in `deny.toml`.

## 4. AXIS (netlify/axis port)

Native now: the deterministic arithmetic of AXIS scoring over already judged observations --
composite weighting, goal-achievement criterion weighting, category dimension aggregation with
the default log-normal calibration, one pair's repeat median/spread/representative/reliability,
odd run-count validation 1..19, and the composite baseline noise band with its reliability
override. Not ported: scenario/config loading and validation, the agent runner and lifecycle,
adapters, transcript normalization and classification, judge prompting/parsing and deep
evaluation, multi-pair grouping and report projection, and baseline storage, per-metric
significance or report formats. `AXIS.md` carries the full truth table and the pinned upstream
revision; the module is `webfold_qa::axis`.
