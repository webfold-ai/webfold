# Definition-of-Done register

Every gap that is open on the moli-migration branch (`claude/moli-next`), with its definition of done
(DoD), the harness that proves it, the performance gate it must not break, the formal artifact it owes,
and the repository that owns the fix. Each DoD is quoted from the register as it stood at `b48e025`
(PR #89), so that no requirement is dropped by rewording. A gap is CLOSED only when every DoD line is
backed by a command with a recorded exit code, a theorem name, or a test name. "Half-baked",
"unsupported" and "partial" are not closed states.

Status key: OPEN (no DoD line is met at the evidence head), IN PROGRESS (some DoD lines are evidenced,
the rest are named with what remains), CLOSED (every DoD line is evidenced at the evidence head). The DoD
record of a gap is every line of its `b48e025` entry that states a requirement: the numbered DoD list, the
Performance gate line, the Formal line, and a condition written into the Owner line (for example "needs an
owner decision before merge"). A gap whose numbered list is evidenced stays IN PROGRESS while any of those
other lines is unmet, and the entry names which one.

**Evidence head.** Section 0 was run in this round (2026-10-18) on `2c6e211`, the branch head before
this commit. `git diff --stat b33ab3a 2c6e211` changes only this file, so the code tree is the one at
`b33ab3a`. The commit that carries this revision changes only `docs/DOD-REGISTER.md`. A result that was
not re-run in this round is labelled `carried from <commit>`. Results taken from other repositories or
commits are labelled with that commit: the webfold-bench round 5 at `a4de2c2`, the CDP batteries at
`bbc2d3a`, and the main-versus-head record at `9ec4259`.

Formal artifacts follow apeiron's pipeline: Charon extracts Rust to LLBC, Aeneas translates LLBC to
Lean, and a Lake package proves refinement. In this repository the pipeline runs through
`proof/regen.sh` with the toolchain at `/home/user/tools/webfold-toolchain` (see G15).

---

## Summary

No gap is CLOSED at this head.

| Gap | Status | What is not met, in one line |
|---|---|---|
| G1 Layout: flex, grid, float | IN PROGRESS | three fixtures outside the gate deviate (inline); no layout-time baseline; flex line-breaking (9.3) not extracted |
| G2 Shaping, bidi, complex scripts | IN PROGRESS | no Arabic or Devanagari comparison with Chromium |
| G3 Kerning | IN PROGRESS | To and Wa are not asserted as rendered advances; no font-load time |
| G4 PDF output | IN PROGRESS | gradients, shadows, bitmap text and mixed rounded borders are raster (not only images); preferCSSPageSize refused; no pdftoppm or pdftotext comparison |
| G5 CDP held methods | IN PROGRESS | batteries last run at `bbc2d3a`; no CDP latency figure |
| G6 Playwright exposeFunction | IN PROGRESS | Playwright battery not re-run at head |
| G7 Moli comparison | OPEN | nothing regenerated; needs the merged branch binary |
| G8 HTTP cache | IN PROGRESS | item 1 names a function the cache is not in (behaviour is present) |
| G9 Cookie import | IN PROGRESS | no macOS or Windows runner; no DPAPI; v20 only with a caller key |
| G10 `<script>` elements | IN PROGRESS | only JSON-LD scripts become DOM elements |
| G11 Robots policy | IN PROGRESS | three numbered lines evidenced; the Owner-line condition (owner decision before merge) is not recorded |
| G12 superdocuments path dependency | OPEN | webfold still pins `786e8bd` and carries the `[patch]` |
| G13 CI supply-chain checks | OPEN | `cargo deny` exits 5, `cargo audit` exits 1; all five PR #63 checks failed; secret not evidenced |
| G14 Arc Block and conformance docs | IN PROGRESS | 176 commits before `2492ebe` lack Arc Blocks; conformance doc not regenerated |
| G15 Formal artifacts | IN PROGRESS | apeiron-side `regen.sh --check` exits 2; kerning scaling proved, the kerning pen sum not extracted; flex line-breaking not extracted; no PDF object-layout kernel |
| G16 Performance gates, PDF baseline | IN PROGRESS | seven layout commits unmeasured; no PDF comparison; harness not portable |
| G17 Toolchain and dependency gaps | (list) | see entry; several items open |
| G18 Native PDF parser and OCR | OPEN | born-digital fixture goes to OCR; missing-binary error names the PDF; 5 MB pillar-5 gate fails at head |
| G19 WCXB extraction precision | OPEN | dev F1 0.7794 and test F1 0.8126 are below the bars; 5 MB pillar-5 gate fails at head |

### Corrections made in this round (review of `2c6e211`)

- G3 and G15 said no Lean theorem covers kerning and that a search for `kern` matches only `kernel`. Both
  were false. Every kerning value goes through the extracted `font_scale` kernel (`src/render/shape.rs:219`,
  `:226`, `:399`), proved by `font_scale_refines` (`proof/MoliProofs.lean:9519`) against
  `MoliSpec.Shaping.scaleN`. What is not extracted is the pen sum at `src/render/shape.rs:188-189`. G3 had
  no Formal line at `b48e025`; the requirement is G15 item 2, and it is recorded there.
- G4 said no test names rules as vector output. `rounded_boxes_and_uniform_rings_are_vector_paths` and
  `text_is_embedded_vector_with_a_tounicode_map` do. The real shortfall of item 1 is that gradients,
  shadows, bitmap text and mixed rounded borders are rasterised, not only images.
- G1 now quotes its `b48e025` Formal line and gives its status: grid track sizing and flex sizing within
  a line are proved; flex line-breaking is not extracted.
- G19's performance gate is now quoted in full, and G18 and G19 give the status of the 5 MB pillar-5
  clause. The 5 MB test was run in this round and fails at head (217.7 to 273.6 ms against 100 ms;
  section 0).
- Section 2 now lists all eight pages-per-second columns, including trafeval, and the WebMainBench rate.
- G13 item 2: the PR #63 check runs were read; the earlier reason (GraphQL refused) was wrong.
- The status key now says that a condition in an entry's Owner line is part of its DoD record, which is
  why G11 stays IN PROGRESS.
- The commits `687d7bb` and `2c6e211` ended with a `Co-Authored-By: Claude Haiku 5.5` trailer
  instead of the required `Claude Opus 5.5` trailer. History is not rewritten; the commit carrying this
  revision records the deviation in its REGISTER line and carries the required trailer.

### Corrections made in the previous round (`2c6e211`)

- Section 2 listed webfold at or above trafilatura on "every" metric that matters, but omitted metrics.
  It now lists every quality metric in the round-5 summary where webfold is at or above trafilatura,
  and states the speed result separately (section 2).
- G4 item 3 was counted as evidenced, but `preferCSSPageSize` is refused. It is now marked partly met.
- G3 said "To and Wa are not asserted". A test asserts their font-table adjustments. What is missing is
  a rendered advance for To and Wa. Corrected.
- G8 item 2 now cites both `If-None-Match` and `If-Modified-Since`.
- G8 item 1 now says the cache lookup is in `CachingFetcher::fetch_cached`, not `NativeFetcher::fetch_inner`.
- DoD lines that were shortened in earlier rewrites are restored verbatim from `b48e025`.
- The `/gate-log` directory named in the previous round is no longer referenced. Gate logs are kept out
  of the repository; the commands and exit codes below are the record.
- Stale statements corrected: qpdf and pdfinfo are installed (`/usr/bin`); cargo-deny and cargo-audit are
  installed and run; the layout-fixture theorem counts are now counted by theorem-name prefix.

---

## 0. Gate results at head `2c6e211` (2026-10-18)

Each row is a command run in this round, with its exit code. Cwd `/home/user/wfx/next`,
`CARGO_TARGET_DIR=/home/user/wf-build/target`, toolchain `PATH` and `WEBFOLD_CHARON`, `WEBFOLD_AENEAS`
as set in the working agreement. Gate logs were kept in the session scratch area, outside the repository.
Measured figures are one run each on a shared 4-vCPU container (load average about 2 during the runs),
so they are indicative, not baselines.

| Command | Exit | Result |
|---|---|---|
| `bash proof/regen.sh --check` | 0 | PASS: WebfoldMath.lean and ScanMath.lean match extraction |
| `cd proof && lake build` | 0 | Build completed successfully (12 jobs); ACQUISITION AXIOM AUDIT PASS: 62 |
| `python3 proof/audit.py` | 0 | AXIOM AUDIT PASS: 3173 source declarations; ACQUISITION AXIOM AUDIT PASS: 62; empty transitive axiom sets (including `sorryAx`) |
| `cargo fmt --all -- --check` | 0 | no diff |
| `cargo clippy --workspace --all-targets -- -D warnings` | 0 | `Finished`, no warnings |
| `cargo test --release --lib` | 0 | 1167 passed, 0 failed, 3 ignored, finished in 5.36 s |
| `cargo test --release --lib -- --ignored cdp_print_to_pdf` | 0 | 2 passed: `cdp_print_to_pdf_round_trip_through_pdfinfo_pdftotext_and_qpdf`, `cdp_print_to_pdf_throughput` |
| `cargo test --release --lib -- --ignored cdp_print_to_pdf_throughput --nocapture` | 0 | `printToPDF throughput: 11 pages, median 108.3 pages/s` (webfold alone; no comparison). The previous round recorded 80.8 pages/s on the same code, so run-to-run spread on this machine is large |
| `cargo test --release --lib -- --ignored shaping_throughput --nocapture` | 0 | `shaping: 100000 bytes corpus, 97930 glyphs/pass, 50 passes, 2.961 s, 1653641 glyphs/s` |
| `cargo test --release --test http_cache_fetch` | 0 | 3 passed: `fresh_entry_is_served_without_a_request_reaching_the_origin`, `stale_entry_revalidates_and_a_304_serves_the_cached_body`, `warm_hit_latency_versus_cold_fetch` |
| `cargo test --release --test http_cache_fetch warm_hit_latency_versus_cold_fetch -- --nocapture` | 0 | `G8 perf (loopback, N=25 each, median): cold direct 393.49µs, cold through cache 551.499µs, warm hit 348.124µs` |
| `cargo test --release --test cdp_lifecycle` | 0 | 20 passed |
| `cargo test --release --test firecrawl_compat` | 0 | 34 passed |
| `cargo test --release --test real_world_stress test_massive_document_throughput_and_scaling -- --nocapture` | 101 | **fails**, four runs: 5 MB (5,000,054 bytes) extraction 270.4, 273.6, 217.7 and 234.8 ms against the 100 ms bound (`tests/real_world_stress.rs:879`); 1 MB 43.2 to 52.7 ms. This is the `AGENTS.md` pillar-5 5 MB gate (G18, G19). `main` was not run with the same command, so whether this is a regression is not established |
| `cargo run --release --example layout_reference` | 0 | "GATE PASSED: every gated fixture is within 0.5px"; 126/129 fixtures within 0.5px; 694 Chromium boxes, 694 matched, 0 missing, 0 tag mismatches |
| `cargo run --release --example layout_reference -- --all` | 1 | "GATE FAILED: 3 fixture(s) off by more than 0.5px": `inline_block_row` (4.00 px), `inline_span_flow` (1.00 px), `text_align_center` (1.00 px); mean 0.01 px over 2776 box/component pairs |
| `cargo build --release --bin webfold` | 0 | builds the CLI |
| `cargo check --release --bins` | 0 | all binaries, with the superdocuments `[patch]` in place |
| `webfold pdf /home/user/superdocuments/tests/fixtures/reportlab-ascii85.pdf` | 1 | `pdf error reading "…/reportlab-ascii85.pdf": No such file or directory (os error 2)`. The file exists; `tesseract` is absent (`command -v tesseract` finds nothing), so the OS error is the failed start of the OCR binary (G18). `borderless-table.pdf` and `two-column.pdf`: same, exit 1 |
| `webfold pdf …/superdocuments/tests/fixtures/reportlab-invoice.pdf` (native route) | 0 | returns the text ("# Invoice Fixture 2025 …") (G18) |
| `cargo deny --offline --all-features check` | 5 | `advisories FAILED, bans ok, licenses FAILED, sources ok`; `transcode 0.2.0` unlicensed; advisories for rustls and zip |
| `cargo audit --deny warnings --no-fetch` | 1 | RUSTSEC-2026-0346, -0347, -0348, -0349 (rustls); RUSTSEC-2026-0367, -0368, -0369 (zip); RUSTSEC-2024-0449 (`unsafe-libyaml`, denied by `--deny warnings`) |
| `git status --short` after the gates | 0 | only `docs/DOD-REGISTER.md` modified (this revision); no code change |

**Proof-layer mutation control (run in this round).** In `proof/extract_algebra_parts/font.rs:86`,
`font_scale` was changed from `(2 * mag * size64 + upem) / (2 * upem)` to `(2 * mag * size64 + upem + 1) / (2 * upem)`.

| Step | Exit | Result |
|---|---|---|
| `bash proof/regen.sh --check` (mutant) | 1 | WebfoldMath.lean no longer matches extraction |
| `bash proof/regen.sh` then `cd proof && lake build MoliProofs` (mutant) | 1 | `MoliProofs.lean:9542:36: Tactic rewrite failed`, inside `font_scale_refines` (`:9519`) |
| `git checkout` of `font.rs` and `WebfoldMath.lean`, then `regen.sh --check`, `lake build`, `audit.py` | 0, 0, 0 | restored: AXIOM AUDIT PASS 3173, ACQUISITION 62 |

Carried from `b33ab3a` (not re-run in this round):

| Command | Exit | Result at `b33ab3a` |
|---|---|---|
| `bash proof/regen.sh --check` in `/home/user/apeiron` | 2 | `missing executable tool: /home/user/apeiron/target/aeneas/charon` (G15 item 1) |

Not run in this round, and why: `tools/webfold/check.sh` and `tools/webfold/controls.sh` (the AGENTS.md
aggregate gates; not attempted: this round re-ran the individual gates above instead),
`cargo test --workspace --locked`, the rest of `real_world_stress` (only the 5 MB test above was run), and
the Playwright and Puppeteer batteries (`compat/parity.mjs`, `compat/puppeteer_parity.mjs`,
`compat/gen_matrix.mjs`). `compat/` has no `node_modules`, and installing npm packages is a download, which
this round does not do. The last battery run on record is the 2026-10-14 run at `bbc2d3a` (see G5, G6, G7).
The `cargo check` without the superdocuments patch (G12 item 4) is not run: it needs the git dependency
fetched from GitHub. The CI check runs of PR #63 were read in this round through the GitHub MCP connector (G13).

### Arc Block coverage (AGENTS.md section 2)

- Commits since `2492ebe` that touch `src/` or `Cargo.toml`: 20. Each carries a SCOPE line and the other
  four lines (checked by script, `git log 2492ebe..HEAD -- src Cargo.toml`).
- All commits on the branch that touch `src/` or `Cargo.toml`: 326. Counted per commit (not per line),
  150 carry a line starting with `SCOPE:` and 176 do not; all 176 are before `2492ebe`. The history is not
  rewritten; see G14.

---

## 1. Relationship to `main`

`origin/main` is `be372c3` and carries four of this register's gaps:

| Commit on `main` | PR | Gap |
|---|---|---|
| `1e359bb` | #92 | G6, G7 (Playwright exposeFunction through proved kernels) |
| `4d3a051` | #93 | G5 (held CDP methods implemented through proved kernels) |
| `007f9ac` | #94 | G5 (restored HeldCdp refinement proofs lost in the #93 merge) |
| `be372c3` | #95 | G2 (GSUB ligatures and GPOS mark attachment) |

`claude/moli-next` is not a descendant of `main` (`git merge-base --is-ancestor origin/main HEAD` exits 1).
The branch carries its own commits for the same work: G5 at `a5350d5`, `cb70b63`, `3cb751d`, `707d84b`,
`a635526`; G2 at `97761f5`, `77d8271`, `f7a9341`, `0096da2`; the G6 bindings path (Runtime.addBinding,
lifecycle, dialogs, init scripts) at `4182154` and `802cd22`. Those commits are the evidence below. Nothing
in this register is evidence for `main` at `be372c3`. A close of this branch needs a merge with `main`
(or a rebase in a new PR), and the merged head must be re-run through section 0. Nothing in this register
claims the merged head has been tested.

G16 has a main-versus-head performance record at `9ec4259` (`docs/PERFORMANCE.md`, 2026-10-17): see G16.

---

## 2. External evaluation (webfold-bench PR #26)

- **PR:** `webfold-ai/webfold-bench#26`, "bench: external evaluation of webfold main-content extraction
  against trafilatura and published baselines". Open, not merged (checked through the GitHub REST API in
  this round). Head `a4de2c2275a6994abff744d8c5d155f346997b75` ("external evaluation round 5"). Summary:
  `external-eval/results/summary.md` at `a4de2c2` (read with `git show a4de2c2:…`).
- **Binary measured:** `webfold v0.1.0` built from `origin/main` `2492ebe` (before #92 to #95), sha256
  `966fe7f72e9b5c9351876c56b800436a49750fe0d021b34756083e946ac9b652`. It is not `2c6e211`, not `b33ab3a`
  and not `be372c3`. The README states the build identity and that the source tree's dirty state is
  unverified.
- **Earlier claim withdrawn.** The earlier text said webfold is below trafilatura on every main-content
  text metric. That is false at round 5.

**Quality metrics at or above trafilatura (every such row in the round-5 summary).** Webfold, then
trafilatura (unpinned 2.3.1; pinned 2.0.0 where given):

| Benchmark, metric | webfold | trafilatura |
|---|---|---|
| WCEB cleaneval ROUGE-LSum F (n 738) | 0.864 | 0.857 (pinned 0.856) |
| ScrapingHub recall (181 pages) | 0.9790 | 0.9783 (near tie) |
| PL news recall (20 pages) | 0.9663 | 0.9663 (tie) |
| PL forums recall (15 pages) | 0.7432 | 0.5811 |
| WCXB test recall (511 pages) | 0.9669 | 0.8726 |
| WCXB dev recall (1,497 pages) | 0.9268 | 0.8429 |
| WCXB test with-rate (511 pages) | 0.8770 | 0.8009 |
| WCXB dev with-rate (1,497 pages) | 0.7961 | 0.7374 |
| WebMainBench 545 code_edit (official toolkit, no LLM) | 0.7902 (n 89) | 0.1801 (n 88) |
| WebMainBench 545 formula_edit (no LLM) | 0.3128 (n 280) | 0.2910 (n 278) |
| WebMainBench 545 table_edit | 0.3493 (n 163) | 0.1694 (n 105) |

The per-type n differ between tools, as the official aggregation requires. formula_edit is computed
without the LLM-enhanced splitting that the published leaderboard used, so it is not comparable with
that leaderboard.

**Rows where webfold is higher and the direction is unfavourable.** WCXB without-rate is higher for
webfold: 0.3307 against 0.0824 on test, 0.3475 against 0.0698 on dev. The summary does not label the
direction. The without-rate measures boilerplate that must be absent (the G19 entry in `b48e025` says
about a third leaks through), so a higher value is worse. It is not counted as a win.

**Where trafilatura is ahead.** Trafilatura is ahead on every F1 and ROUGE metric in the round-5
summary except WCEB cleaneval. That covers the ScrapingHub F1, the trafilatura evaluation F (990 docs),
the DANIEL CLEANEVAL F, every WCXB F1, both PL F values, every WCEB ROUGE-LSum subset other than cleaneval
(and the WCEB macro and micro means), and WebMainBench ROUGE-5 against both golds. It is also ahead on
WebMainBench text_edit (0.6877 against 0.7868). The trafilatura evaluation set (990 docs) is one that
trafilatura is tuned on, so it favours trafilatura, as the summary notes. Trafilatura's trafeval recall
(0.9465) is higher than webfold's (0.9444): a near tie, not a win for webfold.

**Speed (not a quality result).** Webfold's pages per second is higher than trafilatura's in all eight
columns of the round-5 "Pages per second by benchmark" table (2 workers, wall time): ScrapingHub 184.69
against 54.68; trafeval 173.99 against 59.60; WCXB test 120.23 against 38.05; WCXB dev 133.30 against
29.57; DANIEL 133.62 against 51.86; PL news 66.67 against 25.64; PL forums 45.45 against 14.42; WCEB
(8 runs pooled) 158.89 against 67.38. WebMainBench 545 has no per-tool wall time; its single-thread
extraction rate is 63.12 pages/s for webfold against 13.81 for trafilatura (md). The single-thread
ScrapingHub run gives 137.48 against 37.43 pages/s. Resiliparse, html_text and the baseline are faster
than webfold in most columns; this register compares webfold with trafilatura only. The summary notes that machine load moved these rates
by up to a third between runs, so they are indicative only.

**Rejected input.** Given the file exactly as delivered, the webfold CLI rejects 27 of 990 trafeval
pages, 3 of 20 PL news pages and 6 of 15 PL forums pages (exit != 0). Every other benchmark has 0
rejections. A quality figure for those files is therefore not the CLI's output on delivered bytes.

- **The blanket claim is not adopted.** Neither "below on every main-content text metric" nor "below on
  every F1 except cleaneval" is used. The lists above are the complete round-5 position on quality rows.
- **WCXB dev per-type forum F1.** The round-5 summary has no per-type WCXB table. The forum figure (0.473
  against 0.585) is round-1 evidence and was not re-measured in round 5. It is not used as round-5 evidence.
- **PR #26 is not a measurement at `2c6e211`.** Its numbers describe the `2492ebe` binary. Any claim about
  the current branch needs a run of the harness against this branch's binary (G19 and G16 list it).

---

## G1. Layout: flex, grid and float

- **Status: IN PROGRESS.**
- **DoD (verbatim, from `b48e025`):**
  1. Flex (row, column, wrap, justify, align, grow, shrink, basis) matches Chromium within 0.5px on every flex fixture.
  2. Grid (fixed tracks, fr units, gap, auto placement) matches Chromium within 0.5px on every grid fixture.
  3. Float (left, right, clear, text wrap around floats) matches Chromium within 0.5px.
  4. Fixture count is at least 60, covering each feature in isolation and in combination.
  5. The harness exits nonzero on any deviation above threshold.
- **Harness:** `cargo run --example layout_reference` (extend the fixture set).
- **Performance gate (verbatim):** layout time per fixture is recorded before and after; no regression beyond the threshold in `docs/PERFORMANCE.md`.
- **Formal (verbatim, from `b48e025`):** the flex line-breaking and track-sizing arithmetic is extracted through Charon and Aeneas and proved against a reference model. Until the pipeline runs here, this line is OPEN.
- **Evidence (head `2c6e211`, section 0):**
  - Item 1: the 46 fixtures named `flex_*` are in the gate (`examples/layout_reference.rs:235-237`), and the
    default gate exits 0 with all of them within 0.5px. **Met for the gated set.**
  - Item 2: the 33 fixtures named `grid_*` are in the same gate, all within 0.5px. **Met for the gated set.**
  - Item 3: the 35 fixtures named `float_*` are in the same gate, all within 0.5px. **Met for the gated set.**
  - Item 4: 129 fixtures (`--all`), against a minimum of 60. Isolation and combination are covered by
    fixture name, not by a coverage tool: for example `flex_row` and `flex_wrap_grow`, `grid_fixed_tracks`
    and `grid_mixed_fixed_fr`, `float_left_text` and `float_in_flex_item`. **Met by name inspection.**
  - Item 5: `-- --all` exits 1 on the three deviations. The default gate exits 0 although three fixtures
    deviate by more than 0.5px, because they are outside the flex, grid and float gate. They are not
    classified. **Partly met.**
- **Performance gate: NOT MET.** No before-and-after layout time. The only figure is one after-timing of
  5854.7 µs from an earlier round, not re-measured. The G16 hot-track record measured `3a9d4d2`, not
  `b33ab3a`: on the hot conversion track `3a9d4d2` ran about 4% slower than `be372c3`. The seven layout
  commits after `3a9d4d2` have not been measured.
- **Formal: partly met.** The pipeline runs here (`proof/regen.sh --check` exit 0, `lake build` exit 0,
  `python3 proof/audit.py` exit 0 in this round), so the "until the pipeline runs here" clause no longer
  holds. Theorem counts by name prefix in `proof/*.lean`: 49 `flex_*`, 25 `grid_*`, 20 `float_*`.
  - Grid track sizing: **met.** The kernels in `proof/extract_algebra_parts/grid.rs` (`grid_track_init`,
    `grid_track_contribute`, `grid_track_limit`, `grid_fr_leftover`, `grid_fr_total`, `grid_fr_violates`,
    `grid_fr_size`, `grid_fr_apply`) are extracted, and each has a refinement against the reference model
    `MoliSpec.Grid`: `grid_track_init_refines`, `grid_track_contribute_refines` (`MoliProofs.lean:8426`),
    `grid_track_limit_refines` (`:7491`), `grid_fr_leftover_refines` (`:7498`), `grid_fr_total_refines`,
    `grid_fr_violates_refines`, `grid_fr_size_refines`, `grid_fr_apply_refines`, all registered in
    `proof/audit.py`.
  - Flex sizing within a line (CSS Flexbox 9.7, resolving flexible lengths): **met.** The kernels in
    `proof/extract_algebra_parts/core.rs:775-950` are refined against `MoliSpec.Flex` (`flex_clamp_refines`,
    `flex_free_refines`, `flex_share_refines`, `flex_target_refines`, `flex_freeze_refines` and others), and
    `FlexLine.flex_line_binding` (`MoliProofs.lean:5136`) proves the whole-line model `mResolveLine` equal
    to `Flex.resolveLine`.
  - Flex line-breaking (CSS Flexbox 9.3, collecting items into lines): **not met.** The loop in
    `src/layout/flex.rs:1084-1104` sums outer hypothetical sizes and gaps in `f64` and compares them with
    the available main size. It calls no extracted kernel, and no Lean theorem covers it.
- **Production wiring:** the float kernels are called from `src/layout/float.rs:167,172,217` (`float_max`).
- **Remaining:** (a) classify `inline_block_row`, `inline_span_flow`, `text_align_center` as in or out of
  G1, and fix or record them; (b) a before-and-after layout-time comparison against a named baseline
  (`be372c3` or `2492ebe`) with the same commands; (c) a mutation control on a layout fixture; (d) move the
  flex line-breaking sums (`src/layout/flex.rs:1084-1104`) into integer units through an extracted kernel
  with a refinement against a `MoliSpec.Flex` line-collection model.
- **Owner:** webfold (`src/layout*`). The basis question (own engine or Taffy) is decided by the
  measurement in this DoD, not by argument.

## G2. Text shaping, bidi and complex scripts

- **Status: IN PROGRESS.** Items 1, 2 and 4 are evidenced. Item 3 has no test and no harness.
- **DoD (verbatim, from `b48e025`):**
  1. GSUB ligatures (`liga`) and mark positioning (GPOS mark-to-base) are applied.
  2. Bidi reordering follows the Unicode Bidirectional Algorithm (UAX #9) for mixed LTR and RTL text.
  3. Arabic joining, and Devanagari reordering, render the same glyph sequence as Chromium over a fixture set of at least 20 strings.
  4. Line breaking follows UAX #14 for CJK and Latin mixed text.
- **Harness (verbatim):** `tests/text_shaping/` with Chromium reference output, same method as G1.
- **Performance gate (verbatim):** shaping throughput (glyphs per second) on a 100 KB text corpus recorded.
- **Formal (verbatim):** the bidi level resolution is a Lean model checked against UAX #9 test vectors.
- **Evidence (head `2c6e211`, `cargo test --release --lib` exit 0):**
  - Item 1: `liga` and `ccmp` are applied (`src/render/shape.rs`, feature tags at lines 524 to 534). Tests:
    `render::shape::tests::tone_letters_form_one_ccmp_ligature_in_sans_and_serif`,
    `render::shape::tests::ccmp_ligature_survives_letter_spacing_but_optional_ones_do_not`,
    `render::shape::tests::combining_acute_attaches_its_anchor_to_the_base_anchor_in_sans`,
    `render::shape::tests::marks_of_every_script_continue_the_cluster_of_their_base`,
    `layout::tests::rich::the_tone_letter_ligature_is_one_glyph_in_the_painted_page`,
    `layout::tests::rich::a_combining_mark_is_painted_over_its_base_from_html`. **Met.**
  - Item 2: `layout::bidi::tests::bidi_character_test_vectors_all_pass` runs every vector of the Unicode
    16.0.0 `BidiCharacterTest.txt`; reordering tests `rtl_words_around_ltr_word_each_reverse_in_place` and
    `override_control_splits_word_into_display_order_runs`. **Met for the Unicode vectors.**
  - Item 3: no test, no fixture, and no `tests/text_shaping/` directory exists. **OPEN.**
  - Item 4: `layout::linebreak::tests::line_break_test_vectors_all_pass` and
    `layout::linebreak::tests::latin_and_cjk_mixed_break_at_uax14_opportunities`. **Met.**
- **Performance gate: recorded, no threshold in the DoD.** At `2c6e211`, one run on this machine: 97,930
  glyphs per pass, 50 passes, 2.961 s, 1,653,641 glyphs/s (`shaping_throughput_on_100kb_corpus`, run with
  `--nocapture`; the previous round's run on the same code gave 1,784,413 glyphs/s). The DoD asks for the figure to be recorded, so no pass or fail is claimed.
- **Formal: partly met.** Nine Lean `bidi_*` refinements exist (`bidi_level_max_refines`,
  `bidi_level_min_refines`, `bidi_lowest_odd_refines`, and others), and `shapeLigs_perm` and
  `shaping_keeps_every_character` cover the shaping proof. The check against UAX #9 vectors is in Rust
  (`BidiCharacterTest`), not in Lean; the DoD asks for the Lean model to be checked against the vectors.
- **Main:** #95 carries the ligature and mark work. The same work is on this branch at `97761f5`,
  `77d8271`, `f7a9341` and `0096da2`. Not redone.
- **Owner:** webfold `render/` and `layout/`.

## G3. Kerning tables absent from bundled fonts

- **Status: IN PROGRESS.** Item 1 and item 3 are evidenced. Item 2 is partly evidenced: To and Wa are not
  asserted as rendered advances.
- **DoD (verbatim, from `b48e025`):**
  1. Each bundled font contains a GPOS `kern` feature or a legacy `kern` table.
  2. A test renders "AV", "To", "Wa" and asserts a nonzero advance adjustment.
  3. Font licence (OFL) is recorded in `assets/fonts/OFL.txt`.
- **Harness (verbatim):** `cargo test --lib render::`.
- **Performance gate (verbatim):** font load time with the larger tables recorded.
- **Evidence (head `2c6e211`, lib tests exit 0):**
  - Item 1: the subsets keep Liberation's GPOS `kern` lookups (`ade7c5d`).
    `render::font::tests::bundled_sans_kerns_from_its_gpos_table`,
    `render::font::tests::gpos_pair_pos_format1_is_read`,
    `render::font::tests::gpos_pair_pos_format2_class_pairs_are_read`,
    `render::font::tests::legacy_kern_format0_pairs_are_read_and_others_are_zero`, and
    `render::fontbook::tests::bundled_faces_carry_liberation_kerning` (`src/render/fontbook.rs:402-430`),
    which asserts nonzero pair adjustments for (A,V), (T,o), (W,a), (V,A) and (A,A) on each of the 12
    bundled faces. **Met.**
  - Item 2: `render::fontbook::tests::kerned_pair_shrinks_advance_and_unkerned_pair_does_not` asserts the
    shaped advance of AV only (shrinks by the -152/2048 em value). The To and Wa adjustments are asserted
    at the font-table level only (`bundled_faces_carry_liberation_kerning`). No rendered advance is
    asserted for To or Wa. **Partly met.**
  - Item 3: `assets/fonts/OFL.txt` exists (99 lines); `assets/fonts/README.md` states the OFL and the subset
    method. **Met.**
  - Robustness: `render::font::tests::corrupt_kerning_data_is_ignored_never_a_panic`.
- **Performance gate: NOT MET.** Font load time with the larger tables is not recorded.
- **Formal:** G3's entry at `b48e025` has no Formal line. The kerning-advance requirement is G15 item 2,
  and its status is recorded there: every kerning value is scaled by the extracted kernel `font_scale`,
  proved by `font_scale_refines`; the pen sum that adds kerning to the advance is not extracted.
- **Remaining:** assert the rendered advance of To and Wa; record font load time before and after. The
  formal remainder belongs to G15 item 2.
- **Owner:** webfold `assets/fonts/`.

## G4. PDF output: vector, text layer, print options

- **Status: IN PROGRESS.**
- **DoD (verbatim, from `b48e025`):**
  1. Vector output for text and rules, plus raster only for images.
  2. A text layer: `pdftotext` on the output returns the rendered strings.
  3. Print options from `Page.printToPDF` (paper width and height, margins, scale, landscape, pageRanges, preferCSSPageSize) are honored and asserted in tests.
  4. `pdfinfo` reports the expected page count, MediaBox and PDF version.
  5. `qpdf --check` passes (qpdf must be installed in CI; it is not installed here today).
- **Harness (verbatim):** `cargo test --lib pdf_out` plus a `pdfinfo`, `pdftotext` and `qpdf` round-trip script.
- **Performance gate (verbatim):** PDF write throughput in pages per second, versus poppler's `pdftoppm` and `pdftotext` on the same pages (see G16).
- **Evidence (head `2c6e211`; the ignored round-trip and throughput tests run in this round, exit 0):**
  - Item 1: **partly met.**
    - Text is vector: `pdf_out::tests::text_is_embedded_vector_with_a_tounicode_map`
      (`src/pdf_out/tests.rs:160`) asserts a Type0/CIDFontType2 font with `FontFile2`, a `TJ` text object and
      no `/Subtype /Image`. Also `long_runs_place_every_glyph_at_its_shaped_pen_in_tj` (`:501`) and
      `tone_letter_ligature_is_one_glyph_whose_tounicode_keeps_all_three_characters` (`:192`).
    - Rules are vector: `pdf_out::tests::rounded_boxes_and_uniform_rings_are_vector_paths` (`:241`) draws a
      `FillRect`, a `StrokeRect` and a `Border` and asserts no `/Subtype /Image`, Bezier curves for the
      rounded corners and even-odd ring fills.
    - "Raster only for images" is **not met.** Non-image ops are rasterised too: gradients, shadows and
      bitmap text (`PaintOp::Text`), and rounded borders whose sides differ in colour or are not all solid
      (`raster_only`, `src/pdf_out.rs:867-887`; the module header at `src/pdf_out.rs:14-16` says "Images,
      gradients, shadows and bitmap text are rasterised"). `non_uniform_rounded_border_and_gradients_are_rasterised_per_op`
      (`src/pdf_out/tests.rs:279`) asserts that a gradient becomes an image with an `SMask`. Its count of
      two `/Subtype /Image` objects is one RGB image plus its `SMask` (both are written with
      `/Subtype /Image`, `src/pdf_out.rs:991` and `:1000`), so it shows one rasterised op, the gradient. The
      test's border has four equal colours and solid styles, which `raster_only` keeps vector, although the
      assertion message says "gradient and border". The message is corrected in a code package, not here.
  - Item 2: `cdp::tests::transcript::cdp_print_to_pdf_round_trip_through_pdfinfo_pdftotext_and_qpdf` passes
    (exit 0 in this round); `pdftotext` returns the rendered strings. **Met.**
  - Item 3: asserted in `cdp::dispatch::print_to_pdf_tests::defaults_are_letter_with_one_centimetre_margins`,
    `playwright_defaults_are_accepted_and_landscape_a4_is_honoured`, `page_ranges_follow_chromium_grammar`,
    `scale_is_bounded_by_the_proven_range`, `wrong_typed_parameters_are_refused_not_ignored`, and
    `cdp::tests::transcript::cdp_print_to_pdf_selects_pages_as_the_proven_kernels_do`. The paper size, margins,
    scale, landscape and pageRanges options are honoured. **preferCSSPageSize is not honoured:** a request
    with `preferCSSPageSize: true` is refused with -32602 (`src/cdp/dispatch.rs:358-367`), and
    `unsupported_options_and_bad_ranges_are_refused` (`dispatch.rs:576`) asserts that refusal. **Partly met.**
  - Item 4: the round-trip test asserts `Pages: 3`, `PDF version: 1.7` and `/MediaBox [0 0 612 792]`
    (`src/cdp/tests/transcript.rs:552`, `:554`, `:469`). **Met.**
  - Item 5: the round-trip test runs `qpdf --check` (exit 0). qpdf is installed at `/usr/bin/qpdf`. **Met.**
- **Performance gate: NOT MET.** `cdp_print_to_pdf_throughput` is 11 pages, median 108.3 pages/s in this round (80.8 in the previous round, same code), measured
  for webfold alone. No `pdftoppm` or `pdftotext` comparison on the same pages has been run.
- **Formal:** 21 `pdf_*` refinements (for example `pdf_range_ok_refines`, `pdf_range_step_refines`,
  `pdf_select_outcome_refines`), checked by `lake build` in this round. Not checked: the PDF object layout.
- **Owner:** webfold for printing; superdocuments for the PDF reader used in round-trip tests (the current
  round-trip test uses the system tools, not superdocuments).

## G5. CDP: held no-op methods

- **Status: IN PROGRESS.** The held methods are implemented and each has a named test at head. The batteries
  the DoD requires were last run at `bbc2d3a`, not at head.
- **DoD (verbatim, from `b48e025`):**
  - each held method has a real implementation with an observable effect:
    - `Page.enable` emits lifecycle events; `Log.enable` streams console entries.
    - `Runtime.runIfWaitingForDebugger` resumes a paused target.
    - `Emulation.setFocusEmulationEnabled` changes focus-related event behaviour.
    - `Browser.setDownloadBehavior` routes downloads to a configured directory.
    - `Network.setCacheDisabled` bypasses the HTTP cache (depends on G8).
  - The Playwright battery (40/40) and Puppeteer battery (18/18) pass with no no-ops among them.
- **Harness (verbatim):** `compat/parity.mjs` and `compat/puppeteer_parity.mjs` against `webfold headless serve`.
- **Performance gate (verbatim):** CDP round-trip latency (p50, p99) recorded for `Runtime.evaluate`.
- **Evidence (head `2c6e211`, lib and integration tests exit 0):**
  - `cdp::tests::transcript::cdp_held_methods_are_implemented_not_acknowledged` (`src/cdp/tests/transcript.rs:316`)
    asserts eight methods are in `caps::IMPLEMENTED` and absent from `caps::NOOP` and `caps::UNSUPPORTED`:
    `Page.enable`, `Log.enable`, `Performance.enable`, `Audits.enable`,
    `Emulation.setFocusEmulationEnabled`, `Browser.setDownloadBehavior`, `Network.setCacheDisabled`,
    `Runtime.runIfWaitingForDebugger`. The test is wider than the six methods the DoD names.
  - Observable effects, one test each:
    - `Page.enable`: `page_events_need_page_enable_and_lifecycle_needs_its_own_switch`,
      `lifecycle_events_only_when_enabled_but_load_events_always`.
    - `Log.enable`: `log_streams_engine_entries_and_replays_once_per_enabled_period`,
      `console_calls_and_uncaught_script_errors_become_runtime_events`.
    - `Performance.enable` and `Performance.getMetrics`: `performance_counts_only_while_enabled` and
      `performance_documents_is_the_live_count_not_a_navigation_tally` (`src/cdp/tests/held_domains.rs:173`, `:211`),
      routed by `src/cdp/dispatch.rs:105-108`.
    - `Audits.enable`: routed by `src/cdp/dispatch.rs:108`; exercised in `src/cdp/tests/held_domains.rs:953` and `:984`.
    - `Runtime.runIfWaitingForDebugger`: `run_if_waiting_for_debugger_releases_a_held_target_once`.
    - `Emulation.setFocusEmulationEnabled`: `focus_emulation_gives_document_focus_and_one_front_page`,
      `document_has_focus_follows_focus_emulation_on_the_evaluate_path`,
      `window_focus_listeners_run_on_emulation_and_front_changes`.
    - `Browser.setDownloadBehavior`: `allowed_download_is_written_and_commits_no_document`,
      `download_behavior_refusals_follow_the_kernel_order`, `download_events_follow_events_enabled`.
    - `Network.setCacheDisabled`: `http_cache::fetcher::tests::cache_disabled_bypasses_the_stored_response_and_still_stores`,
      `cache_disabled_header_tests::no_cache_headers_are_added_when_absent_and_only_once`.
  - Stale comment: `src/cdp/caps.rs:190-193` says `Performance` and `Audits` are refused. They are in
    `caps::IMPLEMENTED` and dispatched (above). The comment is corrected in a code package, not here.
  - `WebMCP` moved to `IMPLEMENTED` (`src/cdp/caps.rs:192`); the `WebMCP.enable` refusal named in the
    earlier register is no longer current.
- **Batteries, last recorded at `bbc2d3a` (not head):** Playwright 40/40 and Puppeteer 18/18, recorded in
  `docs/MOLI-COMPARISON.md` and `docs/CDP-CONFORMANCE.md` (header: date 2026-10-14, binary sha256
  `18c6e5b0…2706`). Not re-run at head: `compat/node_modules` is absent.
- **Performance gate: NOT MET.** CDP round-trip latency (p50, p99) for `Runtime.evaluate` is not recorded.
- **Owner:** webfold `src/cdp/`.
- **Main:** #93 and #94 carry the same method implementations and the restored proofs.

## G6. Playwright exposeFunction

- **Status: IN PROGRESS.** The protocol-level behaviour is evidenced at head. The Playwright operation itself
  was last run at `bbc2d3a`.
- **DoD (verbatim, from `b48e025`):** the Playwright operation passes, and the result is `function`-typed per the protocol.
- **Harness (verbatim):** `compat/parity.mjs`.
- **Evidence (head `2c6e211`, `cargo test --release --test cdp_lifecycle`, 20 passed):**
  `binding_is_a_function_and_exposed_calls_reach_the_client_in_wire_format` (asserts `typeof` is `function`),
  `binding_names_resolve_the_same_through_every_path_and_removal_keeps_the_function`,
  `exposed_calls_are_outstanding_until_one_delivery`, `playwright_delivery_settles_the_outstanding_call_once`,
  `a_new_document_keeps_persisted_bindings_and_drops_exposed_functions`, `bindings_report_calls_made_by_page_code`.
- **Battery evidence, at `bbc2d3a`:** `docs/CDP-CONFORMANCE.md` row `exposeFunction (Runtime.addBinding)`: PASS,
  "function; client got ["x","y"]". The page-side promise of a binding call never settles (the engine has no
  promises); this is recorded there as a remaining gap, and it is not closed by the test above.
- **Remaining:** re-run `compat/parity.mjs` against the head binary and record the exit code; resolve or
  record the unsettled page-side promise.
- **Main:** #92 carries this work (`1e359bb`).
- **Owner:** webfold `src/cdp/runtime.rs`.

## G7. Moli comparison: stale webfold column

- **Status: OPEN.** No DoD line is evidenced at head.
- **DoD (verbatim, from `b48e025`):** the webfold column is re-run against the merged branch binary and the table regenerated.
- **Harness (verbatim):** `compat/gen_matrix.mjs --bin target/release/webfold`.
- **Evidence:** `docs/MOLI-COMPARISON.md` records the 2026-10-14 run (binary sha256 `18c6e5b0…2706`, source
  `bbc2d3a`). The matrix is `docs/CDP-CONFORMANCE.md`, generated by `compat/gen_matrix.mjs`, same header.
- **Stale rows (for the regeneration to fix):** `Log.enable` is still shown as NO-OP-ACKNOWLEDGED, and the
  head implements it (G5). The held-method list has changed since `bbc2d3a`.
- **Not done:** the webfold column is not re-run; `compat/node_modules` is absent; the merged branch
  binary does not exist until the merge in section 1 is made.
- **Owner:** webfold `compat/`.

## G8. HTTP cache not wired into fetch

- **Status: IN PROGRESS.** Items 2, 3 and 4 are evidenced. Item 1 is in place but its wording names a
  function the cache is not in.
- **DoD (verbatim, from `b48e025`):**
  1. `NativeFetcher::fetch_inner` looks up the cache before the hop loop and stores cacheable responses after.
  2. Conditional requests (If-None-Match, If-Modified-Since) are sent for stale entries.
  3. A local HTTP server test asserts a 304 yields the cached body with no body transfer.
  4. Cache keys are validated against path traversal (existing tests).
- **Harness (verbatim):** `cargo test --lib fetch` plus a local server integration test.
- **Performance gate (verbatim):** warm-hit latency versus cold fetch, recorded.
- **Owner (verbatim):** webfold `src/fetch.rs`; the header-level change may belong in `transport` (`src/http_client.rs`, `send_with_redirects`).
- **Evidence (head `2c6e211`, `cargo test --release --test http_cache_fetch`, 3 passed; lib tests exit 0):**
  - Item 1: **not met as worded.** The cache is wired as a decorator, `crate::http_cache::with_http_cache`
    (`src/http_cache/fetcher.rs:34`), applied in `src/engine.rs:232`, `src/mcp.rs:2506`, `src/main.rs:717`,
    `src/cli/index.rs:30` and `src/bin/webfold_mcp.rs:62`. The lookup is in `CachingFetcher::fetch_cached`, not
    in `NativeFetcher::fetch_inner` (`src/fetch.rs:498`). The behaviour is present; the DoD names a different
    function. Owner decision: amend the wording, or move the call.
  - Item 2: met. `http_cache::tests::stale_entry_with_etag_produces_conditional_revalidation_headers`
    (`src/http_cache/tests.rs:325`) asserts both `If-None-Match` (line 363) and `If-Modified-Since` (line 365).
    The header is built in `src/http_cache/revalidation.rs:25`. Also
    `http_cache::fetcher::tests::stale_entries_revalidate_and_a_304_serves_the_cached_body`.
  - Item 3: met. `tests/http_cache_fetch.rs:176`, `stale_entry_revalidates_and_a_304_serves_the_cached_body`,
    asserts that the 304 writes zero body bytes (line 202) and that the caller gets the cached body (line 206).
  - Item 4: met. `http_cache::tests::path_safety_rejects_parent_directory_components`,
    `path_traversal_in_body_file_metadata_is_rejected_and_removed`, `public_cache_key_must_not_escape_root`.
  - Also: `vary_on_user_agent_uses_the_configured_agent`, `credentialed_requests_bypass_the_cache`,
    `a_proxied_request_never_reuses_a_stored_direct_response`.
- **Performance gate: recorded.** `warm_hit_latency_versus_cold_fetch` at `2c6e211`, run with `--nocapture`,
  loopback, median of N=25: cold direct 393.49 µs, cold through the cache 551.499 µs, warm hit 348.124 µs
  (the previous round's run on the same code gave 364.9, 541.665 and 231.285 µs). One run; the DoD names no threshold, so no pass or fail is claimed. The figures are not yet in
  `docs/PERFORMANCE.md`.
- **Owner:** webfold `src/fetch.rs` and `src/http_cache/`.

## G9. Cookie import: platform decryption

- **Status: IN PROGRESS.**
- **DoD (verbatim, from `b48e025`):**
  1. Linux: peanuts key derivation and keyring lookup decrypt a fixture cookie store.
  2. macOS: Keychain lookup is tested on a macOS runner. Not testable in this container.
  3. Windows: DPAPI decrypt is tested on a Windows runner. Not testable in this container.
  4. AES-128-CBC and v20 are implemented with test vectors.
- **Harness (verbatim):** `cargo test --lib cookie_import`, with per-platform CI jobs for items 2 and 3.
- **Evidence (head `2c6e211`, lib tests exit 0):**
  - Item 1: **met.** `cookie_import::tests::linux_v10_fixture_decrypts_end_to_end_with_peanuts_and_no_keyring`,
    `cookie_import::tests::linux_v11_fixture_decrypts_with_the_keyring_password_from_secret_tool`,
    `cookie_import::crypto::tests::linux_v10_key_is_derived_from_peanuts`,
    `cookie_import::tests::missing_secret_tool_binary_is_reported_by_name`.
  - Item 2: **not met.** `src/cookie_import/chrome.rs` reads the Safe Storage password with `security`
    (`MacKeychain`). `cookie_import::tests::macos_v10_key_derivation_uses_1003_rounds_and_decrypts_a_fixture`
    runs on Linux and checks derivation only. No macOS runner exists.
  - Item 3: **not met.** DPAPI is not implemented: `chrome.rs:66` returns an error on other platforms. No
    Windows runner exists.
  - Item 4: **partly met.** AES-128-CBC matches NIST SP 800-38A F.2.2
    (`cookie_import::crypto::tests::aes128_cbc_matches_nist_sp800_38a_f22`). v20 decrypts with a
    caller-supplied GCM key (`cookie_import::tests::v20_gcm_layout_decrypts_with_a_caller_supplied_key_test_vector`).
    The platform path refuses v20 (`cookie_import::tests::v20_without_a_gcm_key_is_refused_on_the_platform_path`),
    so v20 is implemented only with a caller key.
- **Owner:** webfold `src/cookie_import/`. Items 2 and 3 need runners that do not exist yet; item 3 also
  needs an implementation that does not exist yet. Item 4 needs the platform v20 path.

## G10. Parser drops `<script>` elements

- **Status: IN PROGRESS.** Item 2 is met. Item 1 is met for `application/ld+json` only.
- **DoD (verbatim, from `b48e025`):** script elements are retained in the DOM, and `navigation_result` returns the JSON-LD entries on parser output.
- **Harness (verbatim):** `cargo test --lib webmcp` with an end-to-end parser test (added, not hand-built).
- **Evidence (head `2c6e211`, `cargo test --release --lib`, exit 0):**
  - `src/headless.rs` `build_dom_tree`: the raw-content branch that skips script and style bodies starts at
    line 1059. Inside it, only `application/ld+json` scripts are materialized as `script` elements (the
    `json_ld` flag at line 1072, the `create_element` call at line 1079). Every other script's text is
    appended to the parent's `inner_html` (line 1094) and no element is created. Line 1126 stops a `script`
    or `template` from becoming the document root.
  - `webmcp::result::tests::parsed_documents_expose_json_ld` (`src/webmcp/result.rs:36`) builds the DOM with
    `headless::build_dom_tree` (the parser path, not a hand-built tree) and asserts `navigation_result`
    returns the JSON-LD entries. Its assertion at line 47, `assert_eq!(scripts, 1, "only the JSON-LD script is materialized")`,
    is the proof that executable scripts are not materialized.
  - `webmcp::result::tests::json_ld_scripts_are_collected_in_document_order` (hand-built, kept as the
    ordering check).
- **DoD items:**
  1. Script elements are retained in the DOM. **Not met as worded.** Only `application/ld+json` scripts are
     materialized; executable scripts are not created as DOM elements.
  2. `navigation_result` returns the JSON-LD entries on parser output. **Met:** `parsed_documents_expose_json_ld`.
- **Remaining:** either materialize every script element, with a parser test that counts them, or the owner
  amends the DoD to the JSON-LD case. Do not close until one of the two is done.
- **Owner:** webfold `src/headless.rs`. The owner decision on the DoD wording is needed.

## G11. Robots policy

- **Status: IN PROGRESS.** All three numbered DoD lines are evidenced at head. The `b48e025` Owner line
  makes an owner decision a condition of merge ("Item 1 changes crawl behaviour, so it needs an owner
  decision before merge"). That condition is part of the DoD record under the status key, and no decision
  is recorded, so the gap is not closed.
- **Owner (verbatim, from `b48e025`):** webfold `src/fetch.rs`. Item 1 changes crawl behaviour, so it needs an owner decision before merge; it is not made silently.
- **DoD (verbatim, from `b48e025`):**
  1. 5xx and unreachable robots.txt means disallow all, per RFC 9309.
  2. Non-200 responses are cached for the RFC-specified duration.
  3. Robots conformance suite (35 cases) passes.
- **Harness (verbatim):** `cargo test --lib robots_conformance`.
- **Evidence (head `2c6e211`, lib tests exit 0):**
  - Item 1: met. `fetch::native::robots_policy::robots_policy_tests::server_error_disallows_every_url`,
    `native_fetcher_refuses_every_path_when_robots_txt_is_a_server_error`, `unreachable_host_disallows_every_url`,
    `connection_refused_disallows_every_url`, `a_proxied_robots_txt_server_error_disallows_through_the_proxy`.
    Formal: `robots_kernel_server_error_disallows`, `robots_kernel_unreachable_disallows`,
    `robots_kernel_proxy_407_disallows`.
  - Item 2: met. `ROBOTS_TTL` is 24 hours (RFC 9309 section 2.4; `src/fetch/native/robots_policy.rs:40`), and
    every outcome, not only 200, is kept for that long. `failures_are_cached_for_the_same_ttl`,
    `second_lookup_within_the_ttl_does_not_refetch_and_expiry_does`. Formal: `robots_kernel_never_reused_past_ttl`.
  - Item 3: met. `fetch::native::robots_conformance_tests` has 35 tests, all pass.
- **Condition not yet met:** the owner decision on item 1 (Owner line above). None is recorded in the
  repository or in a PR. When it is recorded, G11 can be marked CLOSED.
- **Code location now:** `src/fetch/native/` (the `b48e025` Owner line names `src/fetch.rs`).

## G12. superdocuments upstream path dependency

- **Status: OPEN.** Items 3 and 4 are not met at head. Items 1 and 2 are met only on an unmerged upstream branch.
- **Reverted attempts (history):** `b18db40` pinned superdocuments to `main` and dropped the apeiron patch.
  `7555d21` reverted that pin. The pin move to `superdocuments@38ff1be` was also reverted in the earlier
  round: that commit deletes `src/epub.rs` (536 lines) and the `epub` export, and `src/main.rs` calls
  `superdocuments::epub::read` in three places.
- **DoD (verbatim, from `b48e025`):**
  1. Superdocuments declares apeiron as a git dependency at a pinned revision.
  2. `src/epub.rs` is present, with its manifest backed by a Table from hashtrinity or apeiron. This change is formally verified in Lean and Aeneas before it lands.
  3. Webfold pins the new superdocuments commit and its `[patch]` is removed.
  4. `cargo check --bins`, `cargo check --lib` and `cargo test --lib` all exit 0 without the patch.
- **Evidence (head `2c6e211`):**
  - `Cargo.toml:114` pins `superdocuments` at `rev = "786e8bd"`. The `[patch."https://github.com/Ptyktos/superdocuments"]`
    section is at line 249 with the local `apeiron` workaround at line 250, explained at lines 246 to 248
    (`superdocuments@786e8bd` declares `apeiron = { path = "/home/ctown/orca/apeiron" }`).
  - `src/epub.rs` does not exist in this tree.
  - Upstream, `/home/user/superdocuments`, branch `origin/claude/pdf-correctness` at `b613435` (a merge
    commit). `origin/main` there is `38ff1be`, and `b613435` is **not** an ancestor of it. The branch is unmerged.
    - `8e9241a` "G12 EPUB: apeiron pinned by git". Its `Cargo.toml:28` reads
      `apeiron = { git = "https://github.com/Ptyktos/apeiron.git", rev = "a2b50938679888cba22e5174e8dce92dfb6414cc" }`.
    - `src/epub.rs` exists on that branch. Its manifest id index is an `apeiron::Map<String, (u32, bool)>`
      (`src/epub.rs:111` and `:147`). `manifest_get` (line 268) checks the table's answer and refuses a wrong one.
      Proofs: `proof/EpubSpec.lean`, `proof/EpubProofs.lean`, `proof/EpubTables.lean`, `proof/EpubMath.lean`.
      A search for `sorry` and `axiom ` in these files finds nothing.
- **Item status:**
  1. **Met upstream, on the unmerged branch only** (`8e9241a`, at `a2b5093…`). Not on `origin/main`. Webfold does not pin it.
  2. **Partly.** The file exists on the branch, the manifest index is an `apeiron::Map` with a checked lookup
     (`manifest_get`), and the Lean proofs above exist. Whether `apeiron::Map` is the "Table" the DoD means
     is not settled; the owner must confirm the reading. The change has not landed.
  3. **Not met.** The pin is `786e8bd` (`Cargo.toml:114`) and the patch is at `Cargo.toml:249`.
  4. **Not met and not run.** `cargo check --release --bins` (exit 0) and `cargo test --release --lib` (exit 0)
     pass **with** the patch. Running without it needs the git dependency fetched.
- **Owner:** `Ptyktos/superdocuments` (upstream; the EPUB branch `claude/pdf-correctness` needs review and merge),
  then webfold (pin and patch). The gate must include `cargo check --bins` (`docs/BUILD-PATCH-GATE.md`).

## G13. CI supply-chain checks

- **Status: OPEN.** The local supply-chain runs fail at head, and the five CI checks of PR #63 failed.
- **DoD (verbatim, from `b48e025`):**
  1. The secret is configured (repository owner action).
  2. All five checks pass on the PR head.
  3. `cargo deny --all-features check` and `cargo audit --deny warnings` run locally with exit 0.
- **Evidence (head `2c6e211`):**
  - Item 1: **not evidenced.** Owner action.
  - Item 2: **not met.** Read in this round (2026-10-18) through the GitHub MCP connector
    (`pull_request_read`, `get_check_runs`, owner `Ptyktos`, repo `webfold`, PR 63; the repository now
    resolves to `webfold-ai/webfold`). PR #63 is **closed, not merged** (closed 2026-10-13), head `7555d21`
    on `claude/webfold-moli-migration-4oiogw`. All five check runs completed with conclusion `failure`
    (2026-10-12): "Emit supply-chain evidence (for caretakers)", "cargo deny (licenses, sources, yanked)",
    "SBOM + Provenance", "Five-Pillar DoD Verification", "cargo audit (rustsec)". No pull request exists
    for `claude/moli-next` (`list_pull_requests` with head `webfold-ai:claude/moli-next`, state all,
    returned none), so there is no current PR head to evidence. Why the earlier rounds could not read
    this: `gh api repos/Ptyktos/webfold/...` is redirected to a numeric repository path that the proxy
    refuses (HTTP 403), and `gh api repos/webfold-ai/webfold/...` answers that the repository is not
    enabled for this session; `add_repo` for `webfold-ai/webfold` is refused because `ptyktos/webfold`
    is already attached under the same checkout name. The earlier statement that GraphQL was the blocker
    was wrong. The check-run logs were not read, so the cause of each failure (missing secret or the
    advisory and licence failures of item 3) is not established.
  - Item 3: **not met.** `cargo deny --all-features check` exits 5 (`advisories FAILED, bans ok, licenses FAILED,
    sources ok`; `transcode 0.2.0` unlicensed; advisories for rustls and zip). `cargo audit --deny warnings`
    exits 1 with eight advisory IDs: RUSTSEC-2026-0346, -0347, -0348, -0349 (rustls); RUSTSEC-2026-0367, -0368,
    -0369 (zip, each for two zip versions); RUSTSEC-2024-0449 (`unsafe-libyaml`, unmaintained, denied by
    `--deny warnings`). Both tools are installed (`/root/.cargo/bin`).
- **Owner:** repository owner for the secret; webfold for the advisory and licence work (the `transcode`
  licence and the rustls and zip versions; `cargo deny` suggests upgrading zip to at least 9.0.0 through `calamine`).

## G14. Traceability: Arc Block and conformance docs

- **Status: IN PROGRESS.** Item 1 is partly met; item 2 is not met.
- **DoD (verbatim, from `b48e025`):** every commit touching `src/` or `Cargo.toml` on the branch has an Arc Block; the conformance document is regenerated from `compat/gen_matrix.mjs`.
- **Evidence (head `2c6e211`):**
  - Item 1: every one of the 20 commits since `2492ebe` that touches `src/` or `Cargo.toml` carries the Arc
    Block. Of the 326 commits on the branch that touch those paths, 150 carry it and 176 do not, all 176 before
    `2492ebe`. **Not met as worded** (every commit). The history is not rewritten, so this line can close only
    by owner waiver recorded in the PR.
  - Item 2: `docs/CDP-CONFORMANCE.md` is generated at `bbc2d3a` and is not regenerated. It lists `Log.enable`
    as a no-op, which head contradicts (G5). **Not met.** It must be regenerated (G7).
- **Owner:** webfold. The history is not rewritten; the gap is recorded in the PR.

## G15. Formal artifacts for new code

- **Status: IN PROGRESS.**
- **DoD (verbatim, from `b48e025`):**
  1. The toolchain builds here from the pinned commits, and `apeiron/proof/regen.sh --check` exits 0.
  2. Each new kernel (layout arithmetic, HTTP cache freshness, PDF object layout, kerning advance) is extracted and has a Lean refinement theorem.
  3. Proofs build with `lake build` exit 0.
- **Owner (verbatim):** apeiron (pipeline) and webfold (kernels). Blocked on toolchain install (see G17).
- **Evidence (head `2c6e211`):**
  - Item 1: **not met.** Running `apeiron/proof/regen.sh --check` in `/home/user/apeiron` exits 2 (carried from
    `b33ab3a`): `missing executable tool: /home/user/apeiron/target/aeneas/charon`. The webfold pipeline is
    different: `proof/regen.sh --check` exits 0 at `2c6e211`, with `WEBFOLD_CHARON` and `WEBFOLD_AENEAS` pointing
    at `/home/user/tools/webfold-toolchain/{charon,aeneas}` and Lean `leanprover/lean4:v4.31.0` through elan.
    The pinned-commit build of the apeiron tools (`apeiron/proof/patches/PINS`) is not verified here.
  - Item 2: **partly met.** Extracted and refined: layout (flex sizing, grid track sizing, float; G1; flex
    line-breaking is not extracted, see G1), HTTP cache freshness
    (`cache_expires_at_refines`, `cache_sat_sub_refines`, `cache_max_u64_refines`, `cache_apparent_age_refines`,
    `cache_expires_at_max_age`), robots (`robots_verdict_refines`, `robots_entry_reusable_refines`), HTTP
    dates, WebMCP (`webmcp_kernel_*`), cookie import (`cookie_kernel_*`, `cookie_kernel_pkcs7_*`), PDF ranges
    and selection (21 `pdf_*` theorems), and text shaping and bidi (G2).
    - Kerning advance: **partly met.** `MoliSpec.Shaping` specifies kerning (section at `MoliSpec.lean:14758`; line 14830:
      "Every font-unit value (advance, kerning, anchor coordinate) is scaled on its own to 1/64 px ...
      (`scaleN`, `scaleS`)"; line 14834: a shaped glyph `SG` carries "kerning before the glyph"; and `SG.step`,
      `width`, `paint` and `paint_end` define the pen). In production every kerning value is scaled by the
      extracted kernel: the legacy `kern` path (`legacy_kern`, `src/render/shape.rs:219`) and the GPOS
      PairPos path (`src/render/shape.rs:399`) both call `Cx::scale` (`:225-232`), which calls
      `kernels::font_scale` (`:226`). `font_scale_refines` (`proof/MoliProofs.lean:9519`) proves that kernel
      equal to `MoliSpec.Shaping.scaleN` under the stated bounds, and it is registered in `proof/audit.py`
      (`MOLI_CONTRACTS`). A mutation control run in this round (section 0: adding 1 before the division by
      `2 * upem` in `proof/extract_algebra_parts/font.rs:86`) turned `regen.sh --check` red (exit 1) and,
      after regeneration, broke `font_scale_refines` (`lake build MoliProofs` exit 1 at
      `MoliProofs.lean:9542`); restoring it returned all three proof gates to exit 0. What is not extracted:
      the pen sum that turns a kerning value into a glyph position and a run advance,
      `x[i] = pen + kern[i]; pen += kern[i] + adv[i] + sp` (`src/render/shape.rs:188-189`). It is plain `i64`
      addition in Rust, not a kernel, so no theorem ties it to `MoliSpec.Shaping.paint` and `width`. Also
      outside the extraction: the sign handling in `Cx::scale` (negation applied outside the kernel) and the
      GPOS accumulation `kern[i + 1] += self.scale(..)` (`src/render/shape.rs:399`).
    - PDF object layout: **not met.** The extracted PDF kernels cover page ranges and selection, scale,
      orientation, content extent and point conversion (`pdf_range_ok`, `pdf_range_step`,
      `pdf_select_outcome`, `pdf_scale_ok`, `pdf_orient`, `pdf_content_extent`, `pdf_points`). No kernel
      covers the object numbering, xref offsets or stream lengths written by `src/pdf_out.rs`.
  - Item 3: **met.** `cd proof && lake build` exit 0 and `python3 proof/audit.py` exit 0 at `2c6e211`.

## G16. Performance gates and the PDF baseline

- **Status: IN PROGRESS.**
- **DoD (verbatim, from `b48e025`):**
  1. The gates in `docs/PERFORMANCE.md` pass on the branch, measured with the same commands before and after.
  2. Throughput, latency and memory are reported for PDF text extraction against `pdftotext` on a corpus that includes large real-world PDFs, not only the 8 small fixtures. Following the publication protocol in `docs/PERFORMANCE.md` (check output quality before reporting speed), a timing comparison against `pdftotext` covers only files where both tools meet a recorded CER threshold (0.05 is the cut used for the page figures, stated and adjustable). Files where `pdftotext` is wrong or empty (rotated, scanned) are excluded from the speed ratio and reported separately. For scanned files the OCR path is compared against an equivalent OCR incumbent (tesseract), not against `pdftotext`.
  3. The harness runs from a clean checkout. Today it needs sibling checkouts and a developer-path patch, so the 2026-10-14 run used a scratch `Cargo.toml`.
- **Harness:** `webfold-bench/bench/ocr-vs-incumbents`, run with `spbench/webfold-structured/run.sh ocr`. The
  2026-10-14 result (8 fixtures, CER 0.000 to 0.119) is unchanged. The earlier `pdf-vs-poppler` harness (PR 22)
  is withdrawn: it called a bare library function instead of webfold's PDF route, and it scored agreement
  with poppler, which is wrong on rotated and scanned input.
- **Evidence:**
  - **Main-versus-head record at `9ec4259`** (`docs/PERFORMANCE.md`, "G16 main-versus-head record (2026-10-17)";
    raw output in `docs/perf/g16-2026-10-17-*.json`). Arms: `main` at `be372c3` and `claude/moli-next` at
    `3a9d4d2`. This record measured `3a9d4d2`. Seven commits after `3a9d4d2` change files under `src/` or `proof/`
    and are **not** covered: `644be2f`, `0e33986`, `e53a98c`, `92c8b34`, `dccdd76`, `7d519e7`, `b33ab3a`
    (`git log 3a9d4d2..b33ab3a -- src proof`). Results at `3a9d4d2`:
    - Fresh-process `webfold md`, 54 fixtures: no difference between main and `3a9d4d2` (ranges overlap, order flips between invocations).
    - Hot conversion (`examples/g16_hot.rs`): per-fixture `3a9d4d2`/main ratio 1.038 (1.030 to 1.054) and 1.037 (1.035 to 1.081). `3a9d4d2` is about 4% slower than main on this track; the cause is not established.
    - Output: 53 of 54 fixtures byte-identical; the exception is the intended CORE-06 backtick escape.
  - The `2c6e211` head (and `b33ab3a`, which has the same code) has not had this record taken.
  - The 2026-10-14 PDF harness run (`webfold-bench`, `ocr-vs-incumbents`) is grade `measured` and was not re-run in this round.
- **Item status:**
  1. **Partly.** The main-versus-`3a9d4d2` record exists; the seven layout commits after `3a9d4d2` (G1) are not measured.
  2. **Not met.** No timing comparison against `pdftotext` on a corpus with large real-world PDFs.
  3. **Not met.** The harness still needs sibling checkouts; the 2026-10-14 run used a scratch `Cargo.toml`.
- **Owner:** webfold-bench (harness), spbench (runner), superdocuments (system under test).

## G17. Toolchain and dependency gaps

Named so they can be closed. The state at head `2c6e211` is below. Entries that are still open say so.

- **Lean, Aeneas, Charon:** present and used. `/home/user/tools/webfold-toolchain` provides `charon` and
  `aeneas`; Lean v4.31.0 through elan. `proof/regen.sh --check` and `lake build` run. The apeiron-side tools
  at `/home/user/apeiron/target/aeneas/` are **missing** (G15). **Open for apeiron.**
- **cargo-deny, cargo-audit:** installed (`/root/.cargo/bin`). They fail at head (G13). **Open.**
- **qpdf, pdfinfo, pdftotext:** installed (`/usr/bin`). The round-trip test runs and passes (G4).
- **tesseract:** **not installed** (`command -v tesseract` finds nothing). Its absence is what exposes the G18 error-message defect.
- **ruler:** `Cargo.toml:112` depends on `ruler` from GitHub, and `Cargo.toml:243` still carries a `[patch]`
  for `gitlab.tas.twn.network/twn/ptyktos/ruler.git`, a private mirror. **Open.**
- **calamine-apeiron:** pinned fork; `apeiron` is a transitive git dependency of both calamine and hashtrinity. **Open.**
- **servelet:** private; used by `relayfold-control`, not by webfold's build. No action.
- **transport:** webfold's network layer. The HTTP cache is a decorator (G8), not inside transport.
- **AT-SPI2-cua:** the live suite needs a GNOME session; not run.
- **webfold-view:** referenced in `src/workflow_intent.rs:23-24` (the `webfold_view::workflow` module in the
  webfold-view repository), absent from this checkout. **Open.**
- **caretaker:** no caretaker tool or skill is available in this session. **Open.**

## G18. Native PDF parser hands born-digital files to OCR

- **Status: OPEN.** Item 4 is reproduced at head. Item 5 has its decoders on an unmerged upstream branch but
  not in webfold. No item is met.
- **DoD (verbatim, from `b48e025`):**
  1. The native parser reads every born-digital fixture in the harness (ASCII85 chain, borderless table, two-column), so none of them reach OCR.
  2. Accuracy does not regress: for every harness fixture, CER is no worse than the value recorded on 2026-10-14, and for born-digital fixtures it is at most 0.05 (a cut we chose, stated here so it can be argued with). The mixed fixture has its own bound, at most 0.098.
  3. The harness reports a native-hit count per run, and a drop in it fails the gate.
  4. A missing OCR binary produces an error that names the binary, not the PDF.
  5. ASCII85 and ASCIIHex decoders exist in the codec crate (transcode) and are wired into the PDF parser. A native-path test, with OCR disabled, reads `reportlab-ascii85.pdf` and goes red if the filter is removed. The existing OCR-routed test does not count.
  6. The original `d8dc8ea` decoder is recovered from the internal history if it is available, and the new decoder is checked against it on the fixture.
- **Harness (verbatim):** `spbench/webfold-structured/run.sh ocr --fixtures <superdocuments>/tests/fixtures --warmup 1 --samples 3 --iterations 2`; the native-hit count and per-fixture CER are in its JSON.
- **Performance gate (verbatim):** median wall for a native hit stays at or under 1 ms (currently about 0.1 ms), and the 5 MB document throughput gate in `AGENTS.md` pillar 5 still holds.
- **Performance gate status: NOT MET.** Native-hit median wall: not measured at head (the harness was not
  run, and item 1 is not met, so the born-digital fixtures do not take the native route). 5 MB clause:
  **fails at head** (section 0; 217.7 to 273.6 ms against 100 ms). That test measures HTML extraction, which
  is what pillar 5 names; it says nothing about the PDF route. Whether the failure is new on this branch is
  not established: `main` was not run with the same command.
- **Formal (verbatim, with status):** the ASCII85 and ASCIIHex decoders are pure bounded byte transforms. Owed: Charon and Aeneas extraction with a Lean theorem that decoding inverts encoding and that output length is bounded by input length. Blocked on the apeiron extraction building (G15). **Not met.** The upstream PDF proof files (`proof/PdfSpec.lean`, `PdfProofs.lean`, `PdfMath.lean`) on that branch do not cover the ASCII85 or ASCIIHex stages by name; this was not checked further.
- **Evidence (head `2c6e211`, measured at this head):**
  - Item 1: **not met.** `webfold pdf …/reportlab-ascii85.pdf` exits 1 (section 0). The native route does not read the file.
  - Item 2: **not measured at head.**
  - Item 3: **not done.** No native-hit count exists in the harness.
  - Item 4: **not met, reproduced.** With `tesseract` absent, `webfold pdf reportlab-ascii85.pdf` exits 1 with
    `pdf error reading "/home/user/superdocuments/tests/fixtures/reportlab-ascii85.pdf": No such file or directory (os error 2) — check the file exists and is a valid PDF …`.
    The file exists; the OS error is the failed start of `tesseract`, and the message blames the PDF. The same
    happens for `borderless-table.pdf` and `two-column.pdf`. `webfold pdf reportlab-invoice.pdf` (native) exits 0 (carried from `b33ab3a`).
  - Item 5: **not met in webfold.** No ASCII85 or ASCIIHex decoder exists in webfold's `src/` (checked at
    `2c6e211`). The pinned superdocuments (`786e8bd`) has only the test `src/pdf/mod.rs:1301`, which calls
    `extract_file_with_ocr`. Upstream, on `origin/claude/pdf-correctness` (`b613435`, unmerged), the decoders
    exist: `src/pdf/parser/decode.rs` has `ascii_hex` (line 167), `ascii85` (line 194) and `a85_value` (line 233),
    dispatched in `decode_within` (line 270) for `ASCIIHexDecode`/`AHx` and `ASCII85Decode`/`A85`. `decode_within`
    is called from `src/pdf/parser/parse.rs:1349` and `src/pdf/parser/xref.rs:337`. A unit test,
    `ascii85_and_asciihex_stages_decode_before_flate` (`src/pdf/parser/xref_tests.rs:434`), exercises the stages.
    The decoders are in superdocuments, not in `transcode`, and the `transcode` head checked at `b33ab3a` has none.
    Whether the native-path test fails when the filter is removed is **not run** (no mutation control).
  - Item 6: **not met.** `d8dc8ea` is not in the local superdocuments clone and not in the GitHub mirror
    (`git cat-file -t d8dc8ea` fails).
- **Withdrawn claim:** the earlier "superdocuments failed on 5 PDFs with no readable catalog" came from calling
  `superdocuments::pdf::extract_file` directly, which skips object-stream expansion. That claim stays withdrawn.
- **Owner:** `Ptyktos/superdocuments` (`src/pdf/`, branch `claude/pdf-correctness` to be reviewed and merged),
  then the pin in webfold. The error-message fix (item 4) is a webfold change in the `webfold pdf` path and can
  be made here.

## G19. Single-page extraction precision (WCXB)

- **Status: OPEN.** Two F1 bars are missed at round 5 and the head is not measured. Recall meets its bar.
- **DoD (verbatim, from `b48e025`):**
  1. Development F1 is at least 0.791 and test F1 at least 0.833, the published Trafilatura figures. That is a bar we picked, stated so it can be argued with.
  2. Forum development F1 is at least 0.585.
  3. No regression on the 52 asserted Firecrawl html-extractor fixtures or `tests/firecrawl_compat.rs`.
  4. Recall does not fall below 0.90 on either split, so precision is not bought with lost content.
- **Harness (verbatim):** the commands in `webfold-bench/bench/wcxb/README.md`.
- **Performance gate (verbatim, from `b48e025`):** median per-page `md` time stays at or under 10 ms in that harness (currently 5.9 ms), and the 5 MB document gate in `AGENTS.md` pillar 5 still holds.
- **Evidence, grade `measured`, round 5 (`webfold-bench` PR #26, head `a4de2c2`, binary from `2492ebe`, not from `2c6e211`):**
  - WCXB test (511 pages): webfold F1 **0.8126**, 95% CI [0.7945, 0.8312], precision 0.7409, recall **0.9669**,
    mean 14.5 ms per page. Trafilatura (unpinned 2.3.1) F1 0.8632, recall 0.8726.
  - WCXB dev (1,497 pages): webfold F1 **0.7794**, precision 0.7211, recall **0.9268**, mean 12.8 ms per page.
  - Forum-type F1: not restated in round 5 (see section 2).
- **DoD items:**
  1. **Not met.** Dev F1 is 0.7794, below 0.791. Test F1 is 0.8126, below 0.833; the upper end of the CI is 0.8312, still under 0.833.
  2. **Not evidenced at round 5.** The forum figure in the earlier text (0.473 against 0.585) is round-1 evidence.
  3. **Partly.** `cargo test --release --test firecrawl_compat` exits 0 at `2c6e211` (34 passed). The "52 asserted
     fixtures" count is not re-derived in this round.
  4. **Met on the `2492ebe` binary, round 5** (test 0.9669, dev 0.9268). Not measured at head.
- **Performance gate: NOT MET.**
  - Median per-page `md` time: not evidenced. Round 5 reports a mean (14.5 ms test, 12.8 ms dev) with its own
    runner, not the median in the DoD. The "currently 5.9 ms" in the DoD text is from the 2026-10 harness. Not
    re-measured at head.
  - 5 MB pillar-5 clause: **fails at head.** See section 0: `test_massive_document_throughput_and_scaling`
    (`tests/real_world_stress.rs:820`) exits 101 at `2c6e211`, with 5 MB extraction at 217.7 to 273.6 ms over
    four release runs against the 100 ms bound (`tests/real_world_stress.rs:879`).
- **Formal (verbatim, with status):** any new block-classification predicate is extracted through Charon and Aeneas with a Lean theorem. Blocked on G15, so this line is OPEN. None added.
- **Owner:** webfold (`src/html_extract/`).

---

- **Update (selection cost, measured on this branch, release, shared 4-core box, 5 MB rendered page,
  eight runs each):** plain `md --all-blocks` median about 80 ms; with selection before the fixes
  below median about 132 ms (+50 ms). Fixes: nearest-long-block distance in two linear passes
  (was a scan of every long block per block), per-block shapes, feature rows and tree predictions
  on the hashtrinity worker pool, the repeat-block count on a hashtrinity `Table` keyed by its
  proven fold instead of a std map with FNV, no per-character `String` in the lexical bins; those
  took the selection stages from about 55 ms to about 30 ms. A page whose blocks total more than
  1 MB of Markdown (about 4 MB of HTML) is now returned whole, which keeps the 5 MB page at a median
  of about 87 ms. WCXB held-out output is byte-identical after all of it (511 pages, F1 0.8608); the
  development split has three pages over that size. The pillar-5 gate
  (`real_world_stress::test_massive_document_throughput_and_scaling`, a repetitive-table page) failed
  on `main` and here at 126 to 268 ms; the cost was the scanner, not selection. Table cells became
  byte ranges of a per-table arena (74k allocations per MB of rows gone), tag classification (void,
  depth-optional, drop tags) a single match instead of 14-25 case-insensitive compares per tag, and
  the depth gate decides once per element: 1 MB of rows 359M to 222M instructions (callgrind), gate
  test 5 MB at 91 to 97 ms in 7 of 8 runs and 112 ms in the eighth, on a noisy shared 4-core box.
  That margin was too thin (an independent run of 8 failed 3). Second round: the slot-projection
  pre-check (a case-insensitive scan of the whole page, 25M instructions per MB) became a SIMD search
  for `<template` plus a look at each template's attributes, and a plain `<td>text</td>` /
  `<th>text</th>` cell inside a table is handled in one step by `table::fast_cell`, making the same
  calls the general path makes and skipping tag parsing, the depth gate and the containment frame.
  A differential test compares both paths on 3,000 random tables (nesting, attributes, entities,
  unclosed cells, pre, nav, case variants; a mutation of the fast path fails it at case 1). 1 MB of
  rows is now 133M instructions (359M at the start). Gate test, 20 consecutive runs of the compiled
  test binary: sorted 54.4, 55.4, 55.4, 56.0, 56.5, 57.0, 57.2, 58.3, 58.5, 58.8, 59.9, 60.2, 61.1,
  66.0, 67.4, 69.2, 70.0, 75.1, 82.3, 95.3 ms; median 60.1 ms, every run under 100 ms. WCXB held-out
  output stays byte-identical (511 pages).

## G20. Search: consensus, engine verdicts, reading, cited answers

- **Evidence, grade `tested`, with `measured` where stated (one network, one day):**
  - `webfold search --consensus [--profile web|tech|academic|all | --engines a,b]` queries engines at
    once and ranks pages by how many independent index families return them (DuckDuckGo and Yahoo serve
    Bing's index, so they count once). Eight engines: DuckDuckGo, Bing, Ecosia (HTML) and Wikipedia,
    OpenAlex, arXiv, Hacker News, Crossref (JSON/Atom). Live fixtures are saved for arXiv, Hacker
    News, Crossref and Wikipedia; OpenAlex is written against its documented schema and was
    rate-limited from the development network, so it is not live-verified.
  - Each engine reports a verdict (healthy, blocked, soft_blocked, selector_rot, empty, unreachable);
    only healthy engines vote. `soft_blocked` flags fluent results that mostly ignore the query (a
    row must contain at least half of the query's content words; stop words do not count).
    Hand-judged on 24 Bing queries: of 15 flagged, 11 were clearly unrelated (Wells Fargo for a TLS
    question, Māori deities for Pride and Prejudice), 4 were on the right topic but too generic;
    the 10 pages it let through were all on target. A third request is made when an answer is
    soft-blocked; on the 3 queries retried it did not recover two of them, and one "recovered" into a
    forum thread that is not an answer, so the screen has false negatives too.
  - `webfold ask <query>` reads the top pages through the policy router (G23: webfold's own async
    fetcher, per-host queues, no curl), selects main content with the trained model, and ranks
    passages with the PageIndex-shaped heading tree ported from memoryfold (`src/doctree/`): a
    vectorless BM25 beam walk over each page's sections using the tree-optimisation cost laws, then
    BM25 over query-term postings (`Postings`, `bm25_term`), agreement weighting, maximal marginal
    relevance with near-duplicate removal. Per-source walks run on the hashtrinity worker pool; sets
    and tables are hashtrinity `Table`s. Each passage carries its heading path and byte range. The
    best declarative sentence is quoted verbatim (hatnotes skipped); with `--llm` an
    OpenAI-compatible model writes a cited answer and each `[n]` is checked against passage n: tested
    against a mock model, a supported claim scored 0.75 and an invented one 0.17 and was flagged. No
    real model was called (no key in the development environment).
  - `webfold search-eval --queries tests/data/search-eval-queries.json` reports nDCG@10, MRR, recall@20
    and hit@10 for the consensus and each engine on 41 authored queries (tech 10, Australia 10,
    facts 6, academic 6, health 3, science 3, general 3). Labels are URL substrings I wrote; they show
    movement, not absolute truth. Run on 2026-10-22 from the development network (DuckDuckGo and
    Ecosia never answered; Bing answered 16 of 41): **consensus nDCG@10 0.277, MRR 0.482, hit@10
    0.61, recall@20 0.31**; best single engines Wikipedia (0.225, 0.47, 0.54, 0.18) and Bing (0.195,
    0.243, 0.29, 0.21). Australian-government queries scored 0.0 because the web engines that serve
    them were blocked or soft-blocked; this is a statement about that network, not the code.
- **Defects found and fixed on the way:** Bing `/ck/a` tracking links could never match another
  engine's URL (now unwrapped); the pinned transport cannot set a custom User-Agent, so Wikimedia's
  requested agent is not sent; passage text leaked link URLs and footnote numbers (now parsed
  properly, tested); MMR alone picked an exact duplicate over a weakly relevant passage (near
  duplicates now excluded).
- **DoD:**
  1. Consensus ranking, verdicts, eight engines, reading, passage ranking, verbatim answer, citation
     check, retrieval harness: MET (tested).
  2. Retrieval quality on a network where the web engines answer: OPEN. The number above comes from
     a blocked network and should be rerun from an ordinary connection.
  3. HTML parsers for Brave, Mojeek, Yahoo and Startpage: OPEN. From the development network Brave
     returned 429, Mojeek 403, Yahoo reset the connection and Startpage redirected, so no real
     response could be saved to write and test selectors against; unverified selectors were not written.
  4. Cited answers with a real model, and a faithfulness measure beyond the lexical check: OPEN.
  5. Soft-block screen tuned on a labelled set of blocked and healthy pages: OPEN (hand-judged sample only).
- **Formal:** none; fusion and ranking are deterministic pure functions and a Lean model is owed
  (blocked on G15).
- **Owner:** webfold (`src/serp.rs`, `src/search/`, `src/doctree/`).

## G21. Username account-existence checks

- **Evidence, grade `tested` and `measured`:** `webfold username <name> --db <data.json>[,<more.json>]`
  checks which sites in a Maigret-format database (MIT; supplied by the operator, not bundled) have a
  profile page, through webfold's fetcher (destination guard, politeness). The username is
  percent-encoded into its slot; disabled, non-GET and bot-protected entries are reported unknown, not
  bypassed. A hit is re-probed with a control username and demoted if the site reports a profile there
  too (6 false positives of 231 probed sites became 0 over 400 entries).
- **Measured over the whole database** (`--self-check`, 2026-10-23, 10 s timeout, one cloud network;
  summary in `data/username-selfcheck-2026-10-23.json`): 8,147 entries, 7,212 testable, 935 skipped
  (698 disabled in the database, the rest bot-protected or unsupported). For the username each entry
  says exists: found 5,861 (81.3%), reported not found 730 (**10.1% false negatives**), unknown 621
  (8.6%). For the username each entry says cannot exist: reported found 66 (**0.9% false positives**),
  not found 6,518, unknown 628. **5,778 of 7,212 testable entries (80.1%) get both right.** Some false
  negatives are stale claimed usernames in the database, not wrong decisions. `--quarantine
  data/username-selfcheck-2026-10-23.json` excludes the 1,434 entries that failed either probe, trading
  coverage for fewer errors; because it is chosen on the same pairs it tests, the remaining error
  rate is optimistic.
- **Added:** `--extract` (public page metadata: name, description, image, title, declared links),
  `--recursive [--depth n] [--max-names n]` (follows only links a profile declares for itself,
  `rel="me"` and JSON-LD `sameAs`, and matches them against the other sites' URL templates; an earlier
  version followed every outbound link and produced edges to a site owner's footer accounts), `--report
  out.html|csv|json` (HTML escaped, CSV cells that start with a formula character prefixed),
  `--proxy URL | --tor`. Live: extraction returned names and links on 17 of 17 found profiles in a
  300-site run; recursion followed a Gist's declared link to a Mastodon account; with `--proxy` the
  proxy log showed every probe arriving as a CONNECT, and a redirecting profile came back unknown.
  The proxy route was tested through a local HTTP CONNECT proxy; SOCKS5 and a real Tor daemon were not.
- **Sites:** `data/username-sites-extra.json` adds seven verified entries (OzBargain, aus.social,
  mastodon.au, theblower.au, bne.social, melb.social, mastodon.nz), each passing `--self-check` twice a
  minute apart, and TryHackMe as a bot-protected entry: every `/p/*` and `/api/*` request returns HTTP
  429 with `x-vercel-mitigated: challenge`, so it reports unknown and is not bypassed. Twenty-five other
  Australian and New Zealand candidates (Whirlpool, HotCopper, Gumtree, Seek, Trade Me, Airtasker and
  others) were rejected with reasons in `data/username-sites-extra.md`.
- **Limits, stated:** a hit is a page that looks like a profile, not proof of identity. Use needs a
  lawful basis (the Maigret disclaimer applies in spirit).
- **DoD:**
  1. Account-existence check with control probe, self-check, quarantine: MET.
  2. Profile-data extraction, recursive search, reports, proxy routing: MET (tested; Tor not exercised).
  3. False-negative rate below 5% on the entries that are testable: NOT MET (10.1%; quarantine reduces it
     only by dropping entries).
  4. POST-based and bot-protected entries, including TryHackMe: OPEN, by decision (reported unknown).
  5. A maintained database and refresh path: OPEN (the operator brings the file).
- **Formal:** the decision function is pure over (site, probe); a Lean model is owed (blocked on G15).
- **Owner:** webfold (`src/username.rs`, `data/`).

## G22. superdocuments' HTML path trails webfold's

- **Evidence, grade `measured`:** `superdocuments::document::convert_bytes("html", ..)` (revision
  `786e8bd`, identical on main `c1cac3f`) scored through WCXB with the benchmark's `evaluate.py`:
  development F1 0.7625 (precision 0.7085, recall 0.9085), held-out test F1 **0.797** (0.734 / 0.943),
  median 0.5 ms per page. For comparison, test F1: webfold `md` before selection 0.815, webfold `md`
  with selection 0.861, Trafilatura (published) 0.833. Its `html` module is a diverged fork of the same
  extractor lineage as webfold's `html_extract` (1,174 against 1,500 lines) with no main-content
  selection, so "superdocuments beats Trafilatura" holds for webfold's path, not for this one.
- **DoD:** superdocuments' HTML path reaches webfold's pre-selection score (test F1 at least 0.815) by
  taking webfold's repaired extractor rather than maintaining a second copy; and exposes the
  selection (or webfold stops presenting superdocuments' HTML conversion as equivalent): OPEN.
- **Owner:** superdocuments (`src/html/`), webfold (`src/html_extract/`).

## G23. Policy-driven fetching, URL de-duplication and the answer-block router

- **Evidence, grade `tested`, with `measured` where stated (one network, one day):**
  - `webfold route <blocks>` extracts links from answer blocks in parallel on the hashtrinity pool,
    folds spellings of one page to one key (`utm_` tails, `arxiv.org/pdf/ID` against `/abs/ID`,
    versions, `doi.org` against `dx.doi.org`, arXiv's own DOIs, PubMed and PMC forms), and keeps one
    entry per page with every block that mentioned it. Membership is one exact hashtrinity `Table<String,u32>` keyed by the canonical
    string. A Bloom filter in front was built first and removed after measurement (hashtrinity-bench
    protocol, 4M stream, 1M distinct, release, shared 4-core box, single runs): Bloom plus table 366
    ns/item against 279 for the bare table; the final `Table<String,u32>` 222, borrowed-key
    `Table<&str,u32>` 158, std `HashSet<String>` 457; canonicalising one URL costs 553 ns, so
    membership is not the cost. That matches hashtrinity's own finding (Bloom 4.5x slower than the
    table for dedup; its advantage is RAM, irrelevant at this size). The run prints the reconciliation (mentions per block, unique, duplicates) so a
    total such as 1,051 mentions against 1,129 unique cannot be asserted without the arithmetic.
  - Fetching is three separate things: a **resolver** (Crossref and Unpaywall for DOIs and
    Nature/Springer, arXiv PDF, PubMed to PMC through the id converter, GitHub README and raw files,
    ACL PDFs), an **execution** (HTTP through `NativeFetcher`, FlareSolverr worker over its
    `POST /v1` contract with a named session) and an **egress** (direct, datacentre, residential,
    Tor, each only when a proxy is configured). A per-host policy lists which executions and egresses
    are allowed; the default is HTTP from the direct egress only, so browser, residential and Tor are
    opt-in per host.
  - Every attempt is classified into one of twelve outcomes (resolved full text, resolved metadata,
    paywalled, login required, challenge, rate limited, forbidden, not found, transient, timeout,
    extraction invalid, unsupported). A 200 is not a success until extraction verifies (150 words
    minimum). Escalation follows the outcome: a challenge goes to a stronger execution on the same
    egress before it changes egress; a 403 with no challenge, a 404, a paywall or a login wall never
    escalates even when a proxy is available (tested); a 429 waits for `Retry-After` on the same
    route and gives up past the host's cap; transient failures retry twice.
  - Each host has a concurrency semaphore, a minimum interval, a pause after 429 and a retry
    budget; a slow host does not occupy the global slots of the others (tested: 8 requests to one
    host at 2 concurrent took at least 230 ms, 8 hosts finished in parallel). Entries that resolve
    to the same copy share one fetch. A JSONL manifest records, per URL, every attempt as
    `route:outcome@resolver`, wall time and cost; metrics report metadata and full-text coverage,
    extraction validity, failure reason by host, escalation and proxy success counts, cost per
    usable document, and p50/p95.
  - **Measured, 8 URLs, 2026-10-23, release build, direct egress:** 7 full text, 1 invalid (the
    example.com page is 20 words); the Nature URL and its DOI both resolved to the open arXiv copy
    through Crossref and Unpaywall without touching the publisher; PubMed 31451110 resolved to PMC
    full text; ACL and arXiv PDFs extracted. One 6.1 s outlier was a large arXiv PDF in
    superdocuments (extraction runs off the async workers, so other hosts were not held up).
- **Not shown:** the FlareSolverr executor and every non-direct egress are tested against local
  mocks only; no residential proxy, Tor circuit or running FlareSolverr worker was available. There
  is no separate browser executor because rendering does not need one: the extractor reads SPA
  hydration payloads and declarative shadow DOM from the fetched bytes without running scripts. A
  page whose data is fetched client-side after load, with nothing in the HTML, is reported as
  `extraction_invalid`; how often that happens on the target corpus is unmeasured. The reconciliation of any particular 1,051/1,129 corpus needs that corpus.
- **DoD:**
  1. Taxonomy, policy, classifier, limiter, resolvers, dedup, manifest, metrics: MET (tested).
  2. A live run through a real FlareSolverr worker and a real proxy, with the incremental-success
     figures filled in: OPEN.
  3. Measure `extraction_invalid` on SPA-heavy hosts against a real corpus and, where the payload is
     genuinely absent from the HTML, decide whether a headless worker is warranted: OPEN.
  4. Manifest-driven resume (skip entries already resolved): OPEN; the manifest is written and read
     back, the router does not yet consume it.
- **Formal:** none; classification and `next_route` are pure total functions and a Lean model is
  owed (blocked on G15).
- **Owner:** webfold (`src/search/{urlset,fetch_policy,resolve,route,exec}`, `src/cli/route.rs`).

## G24. Rendering client-side pages without running JavaScript

- **Evidence, grade `tested`:** `tests/spa_nojs_review.rs` runs 34 fixture pages (Next, Nuxt 2 and 3,
  Remix, Angular, Vue/Redux/Apollo state, Astro islands, Lit and nested declarative shadow DOM,
  slots, noscript, JSON-LD, already-rendered pages) and asserts which must yield content and which
  must not, with forbidden strings for config and sibling state. Two mutation controls were run: the
  strict reader replaced by the loose one leaked `SECRET_FLAG_DESCRIPTION` and a user name from a
  Nuxt 2 state tree; removing the in-loop sparse check let a noscript copy be appended after state
  had filled the page. Both turned the suite red and were restored. Regression: WCXB held-out test output is byte-identical to before on all 511 pages (F1 0.8608), so the fallbacks changed nothing on that corpus. A declarative shadow root
  (`<template shadowrootmode>`) was previously dropped; fixed. Design and compatibility matrix:
  `docs/NO-JS-RENDERING.md`.
- **Not shown:** recovered-versus-shell rates on live pages by host (fixtures are hand-built in each
  framework's shape); Qwik, Solid and Marko; production Nuxt 2 (IIFE); Next payloads nested below
  `pageProps` (refused by an existing policy test). Synthetic 4-7 MB shells recover in 0.33-0.62 s (release), slower per byte than rendered HTML.
- **DoD:**
  1. Fixture suite, strict reader, shadow DOM, refusals documented: MET (tested).
  2. A live-corpus run reporting recovered, shell and wrong-content counts by framework: PARTLY MET. 110 real pages (`tests/spa_live_corpus.rs`, `data/spa-live-2026-10-25.jsonl`, audit in `data/spa-live-2026-10-25-audit.json`): 83 rendered, 1 recovered (vercel.com/templates, from the Next payload), 9 genuine shells, 10 flagged by the wrong-content heuristics and all 10 audited correct, 7 blocked or failed after the policy's retries (429 x3 on two hosts, four 403s, one transport error). The recovery sources other than the Next payload never fired on a live page, so their live rates remain unmeasured; a larger sample is OPEN.
  3. Slot projection order (named and default slots, fallback, nested hosts): MET (tested, mutation-checked); unassigned light content is kept, not dropped.
  4. Qwik 1.x and SolidStart payloads: MET (tested, shapes verified on live pages). Marko 6 is unreadable by construction (minified keys); Marko 5 `$MC` and Qwik 2 unverified: OPEN. A reviewed decision on nested Next props: OPEN.
- **Formal:** none; the reader is a pure function of the bytes and a Lean model is owed (G15).
- **Owner:** webfold (`src/html_extract/`, `tests/spa_nojs_review.rs`).

## Order of work

1. G18 item 4, G13 item 3 and the 5 MB pillar-5 gate (G18, G19) first: all three are concrete failures at
   head. For the 5 MB gate, first run the same test on `main` to learn whether the failure is new. The OCR error message is a small
   webfold change; the advisory and licence failures need upgrades or exemptions decided by the owner.
2. G15 item 1: build or locate the apeiron-side Charon and Aeneas at the `PINS` commits, so each formal line can be discharged.
3. Merge `claude/moli-next` with `origin/main` (section 1), then re-run section 0 on the merged head. This is a
   precondition for G5, G6, G7 and G2, which `main` already carries, and for the G7 merged-binary column.
4. G12 and G14: mechanical, once superdocuments has the apeiron git dependency merged (upstream: review and merge
   `origin/claude/pdf-correctness`). G14 needs the PR to state that pre-`2492ebe` commits lack Arc Blocks.
5. G5, G6, G7 and G8: re-run the Playwright and Puppeteer batteries and `compat/gen_matrix.mjs` at the merged head;
   record the G8 figures in `docs/PERFORMANCE.md`; correct the stale `caps.rs` comment.
6. G1, G2, G3, G4 and G10: classify the three `--all` fixtures; extract the flex line-breaking sums; add the
   rendered To and Wa advance assertions; extract the shaping pen sum (`src/render/shape.rs:188-189`) for G15
   item 2; decide G4's raster scope (gradients, shadows, bitmap text, mixed rounded borders); add the Arabic
   and Devanagari harness; add performance baselines for each; decide G10's DoD wording
   (JSON-LD only, or every script element); decide G8's item 1 wording.
7. G9, G11, G16 and G19: owner decisions (G11 item 1, the G19 bars, the G10 wording), a macOS and Windows runner for G9
   items 2 and 3, a DPAPI implementation for G9 item 3, and the clean-checkout harness for G16.
