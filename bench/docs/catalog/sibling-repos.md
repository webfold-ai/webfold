# Sibling repos: test / benchmark / comparison catalog

Research date: 2026-11-03. Read-only. Nothing was built or run. Counts of tests are `#[test]`/`#[tokio::test]` attribute greps unless stated, so treat them as approximate. All repos are under `/home/user`.

"Repeatable here?" means in this sandbox: no network, no `target/` directory in any of these repos, a partly populated `~/.cargo/git/checkouts` (superdocuments, hashtrinity, apeiron, framefold, calamine and others are cached; webfold, glossa, telos, transport, iotadb-log not verified). Tools present: `cargo`, `pdftoppm`, `tesseract`, `python3`, `node` (/opt/node22), `Xvfb`, `dbus-daemon`. Not present: `lean`/`lake`, `lit`, `parse-bench`, `marker_single`, `docling`, `surya_ocr`, `guidellm`, Chromium. Where a build needs git deps I have not confirmed resolve offline, I say "build not attempted".

---

## superdocuments

Path `/home/user/superdocuments`. Crate `superdocuments` 0.8.1 (`Cargo.toml`); workspace member `calamine/` (a calamine fork). Relation to webfold: shared library. webfold re-exports it (`README.md`, "Migration boundary"); only legacy XLS stays in webfold. superdocuments does NOT depend on webfold. Its benchmarks live in `webfold` and `superdocuments-bench`.

### Unit tests in `src/**` (inline `#[cfg(test)]`)
- Does: regression-tests the converters and the in-process PDF parser. 142 `#[test]` in `src/`.
- Is: plain `cargo test` on inline modules; oracle is hand-written assertions. Per file: `markdown.rs` 35, `pdf/mod.rs` 25, `html/extract.rs` 16, `pdf/geometry.rs` 12, `document.rs` 10, `pdf/page_walker.rs` 9, `epub.rs` 7, `pdf/acroform.rs` 6, `graph.rs` 5, `pdf/transcode_populator.rs` 4, `pdf/parser/ascii_filters.rs` 4, `html/mod.rs` 4, `xlsx.rs` 2, `pdf/parser/mod.rs` 2, `pdf/parser/inflate.rs` 1.
- Shows: no result file. Pass/fail only. I did not run it.
- Covers (by test names): CSV quoting; sparse spreadsheet cells; DOCX/XLSX/PPTX through public API; explicit failure for binary formats; RTF groups; streaming fold equals `convert_bytes`; fingerprint collision-free on a corpus (`document.rs`). Markdown parser: ATX headings, fenced code, emphasis, links, lists, blockquotes, GFM tables, frontmatter, HTML escaping. HTML extractor: hidden-subtree dropping (`display:none`, `visibility:hidden`, `hidden` attr, aria-hidden kept), unclosed void tags, RSC streaming reveal, chunking on UTF-8 boundaries, "wvr regression". PDF: in-process parser, Flate inflate, ASCII85 filters, OCR window maths and render budget, page cap with native text kept, OCR deadline, malformed input fails closed, OCR metrics (Prometheus text, JSONL log, peak RSS), page-block classification. AcroForm orphaned widget repair. EPUB manifest/spine order, broken idref skipped, href join. `DocumentGraph` from OCR markdown, table-region recovery, JSON projection, mixed native+scanned fixture.
- Not covered: Mixed PDFs beyond the 1 fixture, unusual PDF filters, encrypted/object-stream PDFs (README says "need broader parity coverage"). Legacy XLS (explicitly refused). No accuracy scoring versus ground truth for HTML (that is in webfold). No fuzzing in the main crate.
- Repeatable here?: Probably: `cargo test` should work if git deps (hashtrinity, apeiron, lopdf from registry) resolve from the cargo cache; not attempted. One test is `#[ignore]` (needs `pdftoppm` + `tesseract`, both present here).

### OCR fallback integration test (`pdf::tests::tesseract_fallback_handles_raster_and_unsupported_filter_pdfs`, `--ignored`)
- Does: runs Poppler `pdftoppm` + Tesseract fallback on the raster scan and the ASCII85 fixture.
- Is: ignored test, fixtures in `bench/tests/fixtures/` (`README.md` there documents 3 PDFs, but the directory actually holds 8 PDFs with `.expected.txt`: borderless-table, mixed-native-and-scanned, reportlab-ascii85, reportlab-invoice, rotated-15deg, scanned-fuzzy, scanned-text, two-column, plus `make_adversarial.py`). Scorer: normalised alphanumeric match.
- Shows: `bench/tests/fixtures/README.md`: on one local scan Tesseract matched all 22 normalised chars (CER 0), `pdftotext` returned nothing, end to end 3.13 s ("a smoke measurement rather than a corpus benchmark"). No date given in the file.
- Covers: OCR fallback on image-only PDF, fallback on unsupported filter chain.
- Not covered: multi-page scans, non-English OCR, layout. Note the README's claim that ASCII85 forces OCR is stale: `ascii85_fixture_is_read_natively_without_ocr` in `pdf/mod.rs` now asserts native reading.
- Repeatable here?: Yes in principle (`pdftoppm`, `tesseract` installed); build not attempted.

### `examples/` (`ocr_file.rs`, `check_transcode/`, `transcode_geometry/`)
- Does: manual drivers (run OCR on a file; check the Transcode dependency; dump geometry). Not benchmarks. Shows nothing recorded. Unclear whether `check_transcode`/`transcode_geometry` build without the `images` feature.

### `calamine/` fork tests, benches, fuzz
- Does: the upstream calamine suites carried in the fork. `calamine/tests/test.rs` 154 `#[test]`; 44 more in `calamine/src`; `calamine/tests/` holds ~137 sample spreadsheets (xls, xlsx, xlsb, ods, OOM cases); `calamine/benches/basic.rs`; `calamine/fuzz/` (cargo-fuzz, separate crate, excluded from workspace); `APEIRON-FORK.md` describes the Apeiron-backed map swap.
- Shows: no result file in this dir. The fork-vs-upstream timing is in `bench/bench/STRUCTURED-CONVERSION.md` Track C and `bench/results/calamine-apeiron-cold-hot-2026-09-24.json`.
- Not covered: superdocuments does not use calamine for its own XLSX path (README: "deliberately does not introduce Calamine"); the fork serves webfold's XLS adapter.
- Repeatable here?: `cargo test -p calamine` plausible; fuzz needs nightly + cargo-fuzz (unclear).

### docs
- `bench/docs/EVAL.md` and `bench/docs/RUN.md` and `bench/docs/REPORT.md` describe the "adapter pattern" for `agent-evals`, `memorybench`, `decision-bench` (three-column JSON, BLAKE3 locks, NDJSON sidecars). They are generic suite docs, not superdocuments tests. They do not describe any superdocuments-specific benchmark.

### Bench results about superdocuments that live elsewhere (pointers)
- `bench/bench/results/ocr-vs-incumbents-2026-10-14.md`: 8 PDF fixtures, shipped superdocuments pin `786e8bd`. superdocuments recovers all 8 (CER 0.000 to 0.119); `pdftotext` worse on 4 (rotated 0.678, fuzzy scan 0.628, mixed 0.212, two-column 0.240) and empty on the scan. Native parser 0.1 ms vs 15-19 ms for `pdftotext`. Native parser alone reads only 2 of 8 (the other 6 fall back to OCR at 1.0-2.6 s). Report states 09-27 run is inconsistent on ASCII85. Mixed fixture: tesseract 0.098 beats superdocuments 0.119.
- `bench/bench/STRUCTURED-CONVERSION.md` Tracks A-F (HTML, public documents 45 fixtures, calamine fork, document cache, throughput, cleanup).
- Marketing CSV rows F0346-F0371 (26 rows) cite these.

---

## superdocuments-bench

Path `/home/user/superdocuments-bench`. Git history: 3 commits, latest "marathondocbench: the truncation note is there". Relation to webfold: bench target. `ocr/Cargo.toml` pins `superdocuments` at rev `7fa4cdf4`; marathondocbench shells out to the `webfold pdf` binary (`WEBFOLD_BIN`). It is the declared home for new conversion benchmarks (`README.md`). It has no `ocr/results/` directory and no results committed for the `ocr` harness.

### ocr/ — OCR inference-stack benchmark (`superdocuments-bench-ocr`, `ocr/src/main.rs`, 81 KB)
- Does: runs the same fixtures through many OCR/doc-AI targets and scores quality, latency and cost.
- Is: Rust bin (`clap`, `reqwest` blocking). Fixtures `ocr/fixtures/`: 9 PDFs (smoke, reportlab-invoice, reportlab-ascii85, scanned-text, mixed-native-and-scanned, two-column, borderless-table, rotated-15deg, scanned-fuzzy), each with `.expected.txt` (alphanumeric CER reference) and `.expected.json` (DocumentGraph ground truth, projected through `superdocuments::graph::from_ocr_markdown`). Generators: `make_smoke.py`, `make_adversarial.py`, `make_expected_json.py`, `make_parsebench_graph_json.py`. `fetch_public_benchmarks.sh` downloads OmniDocBench (30 PNG pages), ParseBench (5 PDFs + rules), getomni-ai/ocr-benchmark into `fetched/` (not committed; OmniDocBench is images and the bench consumes PDFs only, so "for inspection only"). Scorers: CER; graph fidelity (`median_reading_order_agreement`, `median_table_cell_agreement`, `median_native_preservation`); wall time, bytes/sec, peak RSS (parent only); optional TTFT/ITL via `guidellm` (`--ttft-requests N`).
- Shows: nothing. No result JSON in the repo; README quickstart writes to `ocr/results/ocr-inference-2026-09-27.json` which is not present. Marketing CSV rows F0372-F0391 are all UNMEASURED except F0390 CLAIM-ONLY.
- Covers (targets). Enum in `main.rs` has 18 variants; README table lists 17 (omits `tesseract-direct`, README intro says "seven targets", status row says "12 targets": internally inconsistent):
  - HTTP OpenAI-compat (need a server running): `ai-gateway` :3100, `litellm` :4000, `bifrost` :8080, `portkey` :8787, `sglang-ocr` :30001 (PaddleOCR-VL-1.6), `vllm-ocr` :30000, `candle-qwen-serve` :38080, `llama-cpp-server` :8081, `peregrine-ng` :38100, `modelfold-serve` :38200. `target_available` probes `/v1/models`.
  - Subprocess (need CLI on PATH): `liteparse` (`lit`), `parse-bench`, `marker` (`marker_single`), `docling`, `surya_ocr`.
  - In-process: `candle-qwen2.5-vl` (feature `candle`; text-completion stub reading extracted PDF text, "not visual OCR"; every row tagged `target_kind = candle-text-completion`).
  - `tesseract-direct` (`tesseract` on PATH): the only target runnable without GPU/Python/servers.
- Not covered: README "What this is NOT": not a Tesseract/Poppler/pdftotext CPU benchmark (that is webfold `ocr-vs-incumbents`), not a model leaderboard, no Rust PaddleOCR-VL. Deferred or blocked per README status: Qwen2.5-VL vision tower, GPU SGLang/vLLM serving (no NVIDIA host), full ParseBench rule scoring, nougat/olmocr, "adversarial fixture corpus: pending" (stale, the 9 fixtures are present). OmniDocBench/ParseBench not wired as scored lanes.
- Repeatable here?: Runnable here: `tesseract-direct` only (tesseract present), after `cargo build` (superdocuments git pin must resolve; not attempted). Not runnable: all HTTP targets (no servers, no GPU), `liteparse`, `parse-bench`, `marker`, `docling`, `surya_ocr`, TTFT lane (no `guidellm`), `candle` (feature; model download needs network).
- Packaging: `Dockerfile.alpine` + `docker-compose.alpine.yml` (mock upstream only), `Dockerfile.cuda-slim` + `docker-compose.gpu.yml`, `contrib/install-native.sh`, systemd unit. Not checked here.

### services/candle-serve
- Does: stub OpenAI-compat server (`/v1/models`, `/v1/chat/completions`) returning a deterministic markdown echo. Not a model. Backs the `candle-qwen-serve` target. Shows nothing. Marketing row F0390 CLAIM-ONLY. Repeatable: build and curl locally, yes in principle.

### marathondocbench/ — hundred-page document parsing lane (Baidu MarathonDocBench)
- Does: puts webfold's OCR fallback (`webfold pdf`) and bare Tesseract on MarathonDocBench (100 docs, 100-300 pages, ~18,000 page images, zh+en).
- Is: Python scripts. `fetch.py` downloads ground truth + images from Hugging Face (`--shortest N`, `--ids`, `--all`; nothing committed). `run.py` builds image-only PDFs, runs systems `webfold` (40-page chunks, all languages, `--ocr-*` flags), `webfold_default` (`webfold pdf` as shipped) and `tesseract` (per page, `OMP_THREAD_LIMIT=1`, 2 jobs). `score_provisional.py`: text-only character Levenshtein similarity (rapidfuzz); declared "NOT an MPDocBench metric". `make_subset_gt.py` + `score_official.md`: steps for the official MPDocBench-Parse toolkit (Qwen-Doc repo + HF patch; FormulaCDM needs Node, ImageMagick, TeX Live). Needs `WEBFOLD_BIN`, tesseract with chi_sim/chi_tra/eng packs, `pdftoppm`, Pillow.
- Shows: 2026-10-30, 2 docs (`mp3lan_0105` 103 pp zh book, `mp3lan_0299` 103 pp en thesis), one shared 4-core VM, one run, Tesseract 5.3.4. Files: `results/provisional-2026-10-30.json`, `results/timings-2026-10-30.json`, `README.md`. Similarity (JSON confirmed): tesseract 0.7497 / 0.7792 (298 s / 92 s); webfold chunked 0.7127 / 0.7844 (362 s / 119 s); webfold as shipped 0.0584 / 0.1965 (49 s / 25 s). Reading: chunked webfold is about Tesseract level on text; as shipped it returns about a fifth because of the 20-page default.
- Covers: OCR fallback on long scanned documents, CLI limits (20-page default, 100-page and 600 s hard caps, pixel budget 512 MiB), concurrency behaviour (OpenMP oversubscription).
- Not covered: the official scorer was NOT run (the build environment refused to run unreviewed external code), so no leaderboard-comparable number; only 2 of 100 docs; no layout (headings, tables, formulas, figures), so 5 of the 8 official metrics would be near zero; no VLM baseline; not registered in `evaluations-documentation` `registry.toml`; no spbench entry point. Marathon lane is absent from the marketing CSV (CSV generated 2026-10-24, lane dated 10-30).
- Repeatable here?: No for the fetch (no network) and not without a built `webfold` binary. `score_provisional.py` could be rerun on existing predictions only if the dataset and predictions exist locally; they do not (nothing committed). The committed result JSON are the only artifacts.

### Runnable summary for this repo
| target | runnable here |
|---|---|
| ocr/ `tesseract-direct` | likely (build not attempted) |
| ocr/ HTTP targets (10), subprocess targets (5), candle | no |
| ocr/ TTFT lane | no |
| marathondocbench fetch/run/score | no (network, webfold binary, official scorer not run) |
| services/candle-serve | stub only |

---

## webfold-view

Path `/home/user/webfold-view`. Embeddable viewer crate. Relation to webfold: dependency (git rev `8b164d6` in `Cargo.toml`) plus superdocuments through webfold; bench target for webfold's CDP and DOM API. Not a browser, not a CDP server, not a renderer. It names accessibility as out of scope ("WCAG audit belongs to `webfold::a11y`, owned by webfold-qa").

### Unit tests (`cargo test --locked --workspace`)
- Does: 44 tests in `src/` plus 31 in bench bins (matrix 14, `dom_parity` 6, `quality_parity` 4, `fixture_registry` 3, `provenance_record` 3, `m0_footprint` 1), per `TEST-PLAN.md`.
- Is: Rust; layers `host_api`, `structured_surface`, `acquire`, `convert`, `l2_ut_seam`, `l1_tokenizer` (depth bound 64), `l1_arena`, `l1_layout`, `l0_primitives`.
- Shows: 2026-10-09 (`CLAIMS.md`, `TEST-PLAN.md`): all pass on a 4 vCPU Xeon 2.8 GHz VM, webfold at 8b164d6. 6 `acquire::` tests do a real webfold fetch against a loopback server.
- Not covered: no test composes acquire, convert and query; no public-internet fetch; event dispatch is not implemented on the structured surface (C9 half supported).
- Repeatable here?: unclear; needs webfold git dep (not verified in cache).

### Mutation controls (`tools/webfold-view/controls.sh`, 20 mutant scripts in `tools/webfold-view/mutants/`)
- Does: BASELINE GREEN, MUTANT RED, RESTORE GREEN protocol for named invariants (handle validation, pin check, provenance labels, CDP matrix, dom_parity, footprint compare, etc.). Needs a clean git tree. Some need `lake` or a Chromium binary: those could not run on the evidence host. Repeatable here: no for the lake/Chromium ones; the rest unclear.

### `bench/m0_footprint`
- Does: cold start and RSS delta of convert + structured query + HostApi open over a generated 4000-paragraph HTML string, no acquisition. Is: bin; samples `/proc/self/status`.
- Shows: 2026-10-09, 10 processes: cold start mean 18.8 ms, median 16.8 ms, sd 4.6 (14.9-26.5); RSS delta about 4.8 MB, total ~7.4 MB. Source `CLAIMS.md` C5/C6, `bench/README.md` (earlier 4-run range 17.6-30.6 ms).
- Not covered: no baseline column (no Chromium), so no comparison; not time to a page from a URL; not steady-state across navigations.
- Repeatable here?: unclear (build needs git deps); Linux-only harness.

### `bench/cdp_compat_matrix`
- Does: per CDP method, can a host call a `webfold::engine::Engine` method that does it. 27 rows over Page/Runtime/DOM/Target/Network/Input/Emulation: 4 supported, 10 partial, 13 unsupported. `--check` asserts 12 fixed rows; `--against-cdp-conformance` lines it up with webfold's wire-protocol result as a separate column.
- Is: hand-graded reading of webfold source at the pinned rev; evidence grade `anchor`, explicitly not measured. 14 unit tests.
- Shows: 2026-10-09 (`CLAIMS.md` C7, C13): no method claimed at Chromium parity; the real conformance JSON has not been ingested (synthetic `bench/testdata/cdp-conformance.sample.json` only).
- Repeatable here?: yes in principle; build not attempted.

### `bench/quality_parity` and `bench/dom_parity`
- Does: `quality_parity`: string presence plus a character floor on 7 fixtures (`bench/fixtures/{html,web/bench,document}`: minimal, structured_article, page_8, page_37, t1_article, t3_dynamic, simple.csv). `dom_parity`: title/h1/h2/p/a/code/img counts in `webfold::headless::build_dom_tree` Document vs regex counts on the raw HTML.
- Shows: 2026-10-09: both 7 of 7 at 1.0 (C10, C12). Neither compares to Chromium.
- Not covered: Chromium baseline; only 7 small fixtures; the oracle is a tag-count tokenizer, not a browser parse; `quality_parity` is a weak oracle.
- Repeatable here?: unclear.

### `bench/fixture_registry`, `bench/provenance_record`, `bench/footprint_compare.rs`
- `fixture_registry --check --strict` verifies the registry and sha256 (`bench/fixtures/registry.json`, `registry.sha256`). `provenance_record --verify` checks `*.provenance.json`. `footprint_compare.rs` (embedded vs Chromium footprint, M3.3) has not run: no Chromium. Registered as a bin in `Cargo.toml` but its result does not exist.

### Lean proofs (`proof/*.lean`, `tools/webfold-view/traceability_check.sh`)
- Does: 7 Lean files (arena, layout extent fold commutative/associative, DOM, tokenizer). `TRACEABILITY.md`: 26 theorems, 26 rows.
- Shows: 3 of 7 files elaborated with plain `lean` 4.31.0 (exit 0); `grep` found 0 `sorry`/0 `axiom`. `lake build` NOT run (needs Aeneas at an absolute local path and Mathlib), so the 4 Aeneas-dependent files are unchecked and C4 "formally verified" is `not run` as stated.
- Repeatable here?: no (no `lean`/`lake`).

Fused/fusable with webfold: it already consumes webfold fetch + engine + `headless::build_dom_tree` and superdocuments convert. Not fused with webfold-qa (accessibility is explicitly delegated to `webfold::a11y`). Gap: no Chromium baseline anywhere, so every parity claim is open.

---

## webfold-fleet

Path `/home/user/webfold-fleet`. Warm pool, autoscaler, geo-router, Telos policy gate for `webfold headless serve` workers. Relation to webfold: spawns webfold worker binary (`$PATH`), "release in lockstep"; no cargo dependency on webfold. A CDP address from this pool is accepted by webfold-qa's `cdp` backend. Local crate `fleet-admit` (pure integer admit/park core) has Lean proofs in `fleet-admit/proofs/`.

### Root crate tests (`cargo test --locked`)
- Does: 142 tests per `REPORT-g8d-telos-grow-gate.md` (after G8d; 124 with `--no-default-features`; baseline was 96 pre-G8c). Per binary at G8d: unit 16, `admit_gate_check` 16, `admit_policy` 23, `autoscale_characterization` 28, `cli_gate` 3, `grow_gate` 19, `grow_path_check` 17, `pool_park` 12, `window_rule` 8. Attribute greps of the current files differ (e.g. `admit_policy` 30, `grow_path_check` 53 matches on `fn` lines), so use the report numbers as the last recorded counts.
- Is: tests drive the real `Pool` with real stand-in worker processes and a sequential runner (`bench/tests/support`); `admit_gate_check`, `window_rule`, `grow_path_check` are property/parity checkers over the implementation, each with mutation controls (a "mutant" is the real code with one edit run through the same checker). `grow_path_check` is a static source scan proving no capacity-creating call exists outside the gate. `cli_gate` runs the real binary (`demo` provisions only through the gate; no `--policy` means DenyAll). The policy engine is the real `telos_policy::PolicyEngine` at `webfold-ai/telos@e2aed4ba` over Cedar; decisions are fsynced to a `iotadb-log`.
- Shows: `REPORT-g8c-telos-fleet-admit.md`, `REPORT-g8d-telos-grow-gate.md` (dates not in the excerpt I read; unclear). G8d: negative controls table: each mutant rejected by at least one checker (e.g. `GrowGateSkipped`, `FailOpenOnTimeout`, `DecisionNotLogged`, `DeadlineUnbounded`); `fleet-admit` diff empty.
- Covers: admission at entry, parked-request recheck rule, growth gating, bounded deadline (30 s clamp), timeout recorded as `TimedOut`, wedged real engine thread, CLI gating, autoscaler loop characterization, pool parking.
- Not covered: PVE (`pve.rs`, 3 inline tests) and BinaryLane (`binarylane.rs`, 8) are tested without a real cluster/API; geo-routing (`georoute.rs`) has no test file; scale/load is not measured ("unmeasured at scale" in marketing CSV). The shipped operator Cedar bundle permits every ask as written (a proposal).
- Repeatable here?: unclear; needs `servelet-client` (cached), `telos`, `iotadb-log` git deps (not verified), plus build.

### `fleet-admit/tests` (property + parity)
- Does: `decide_properties` (17), `park_properties` (20), `parity_table` (16) at G2 (53 total pass per `REPORT-g2-autoscale-admit-core.md`; later added `backoff_equivalence`, `sorted_map`). Is: property tests with 8 mutants (4 for `decide`, 4 for `ParkLot`), all caught; parity table `agree=7 / diverge=3` against the old f64 `Autoscaler::run` rule. Not covered / could not test: reference docs from webfold-ai/intent and agent-substrate were unreachable (404) at the time; semantics reconstructed from a brief. Repeatable: pure Rust, no I/O, so the most likely suite here to run offline; build not attempted. `proofs/lean` not runnable here.

### examples `decide_speed.rs`, `gate_speed.rs`
- Does: SYNTHETIC micro-benchmarks. `decide_speed`: frozen f64 rule vs rewired path on 4096 pseudo-random windows (3 raw runs). `gate_speed`: cost of one fsynced policy decision vs the same gate over an in-memory sink, with allow-all closure and real Telos+Cedar engine (2000 calls per row). Numbers are in `REPORT-g8c-telos-fleet-admit.md` "Cost" section and the g2 report; I did not extract them. Explicitly not production numbers; baseline is not an ungated `Pool::acquire()`. Repeatable: `cargo run --release --example ...`.

Fused/fusable with webfold: runtime lockstep only. The gap is any end-to-end fleet benchmark (warm acquire latency, autoscale under load, geo placement); the README refers to `webfold` docs for the measurements it is "closing gaps measured against Cloudflare Browser Run", but those are not in this repo.

---

## webfold-webgui

Path `/home/user/webfold-webgui`. Package `webfold-webgui`; Rust BFF + static SvelteKit SPA in `web/`. Relation to webfold: product UI for the API (`WEBFOLD_*` env vars); calls `webfold-api`/webfold-saas-api upstream. Needs sibling checkouts (`../biota`, `../transport`) per `BUILDING.md`.

### Rust integration tests (`bench/tests/*.rs`)
- Does: `provisioning_routes.rs` (14; throwaway loopback responder, tests tenant provisioning / API-key / ZDR wiring), `session_identity.rs` (4; per-session cookie key reaches the API, server-wide key never substituted), `config_env.rs` (2; `WEBFOLD_*` beats legacy `WEBFOLD_*`, no baked-in billing portal default), `honest_figures.rs` (3; source-level regression: banned literals such as "$0.0031", "812 ms", "0.0023" fabricated figures and unimplemented pricing promises must not reappear in `src/app.rs`). Unit tests in `src/`: `tenants.rs` 16, `spa.rs` 8, `brand.rs` 6.
- Shows: no result file. Marketing CSV: 12 rows, 7 CONFORMANCE, 5 UNMEASURED; verdict "depends on undeployed upstream routes".
- Not covered: no browser/E2E test of the running UI; no accessibility or visual testing; upstream is mocked.
- Repeatable here?: unclear; sibling path deps `../biota`, `../transport` exist under `/home/user` only if present (biota is in the cargo git cache, not confirmed as sibling checkout).

### Web SPA tests (`web/`, `vitest run`)
- Does: 5 test files: `tool-calls-group.ssr.test.ts`, `markdown/marked.test.ts`, `markdown/citations.test.ts`, `utils/citations.test.ts`, `utils/tool-call-display.test.ts`. Repeatable: needs `bun install` (network); not run.

### `bench/scripts/test-scripts.sh`
- Does: offline self-test of `org-migrate.sh`, `render-deploy.sh`, `hygiene-guard.sh` against a throwaway copy of tracked files. Pass/fail only. Repeatable here: yes (bash, git; no network per its header).

Fused/fusable: no fusion with webfold-qa or glossa found in this repo (not grepped exhaustively).

---

## webfold-ee

Path `/home/user/webfold-ee`. Enterprise Edition crate for webfold: OSINT face, policy doctrine, optional Tor. Relation to webfold: depends on webfold (git rev `0dabf3766ed8`, feature `native`); webfold must never depend back (cycle + GPL).

### `bench/tests/ee_boundary.rs` (11 tests)
- Does: mirror of webfold's own `bench/tests/ee_boundary.rs` boundary test: the policy gate is compiled in and reachable when `osint` is on; every OSINT entry point declares a scope inside the doctrine (copy of the declared scope duplicated on purpose to make drift visible). Pass/fail only.

### `bench/tests/osint_faces.rs` (38 tests)
- Does: phone parsing and classification, numbering table consistency, username validation, probe classifier, site table, error taxonomy, calibration, regions. A port of the upstream GhostTrack Python tool; three tests exist because upstream gets it wrong.
- Not covered: all network paths (ipwho.is, ipify, 23 site probes) are not exercised by design; Tor (`tor` feature) has no test in these files.
- Shows: no result files. Marketing CSV: 11 rows (4 CONFORMANCE, 6 UNMEASURED, 1 BLOCKED).
- Repeatable here?: unclear; needs webfold git dep. Lints: `unwrap_used`/`expect_used` denied in library code.

Fused/fusable: `bench/docs/EE-SCOPE.md` makes the doctrine code (`src/policy.rs`); similar to the Telos gate pattern in webfold-fleet but not shared code.

---

## webfold-saas-api

Path `/home/user/webfold-saas-api`. README titled "webfold-api" (headless research API: arXiv, YouTube, web scrape/crawl/search via webfold, bookmarks). Marketing CSV notes "possibly overlaps webfold-ai/webfold-saas-api". Relation to webfold: consumer (crawl uses webfold's browser). Also holds `mcp-server/`, `sdks/` (python, typescript), `integrations/` (11 platforms), `worker/`, `skill/`.

### `benchmarks/bench.py` + `COMPARISON.md` + `benchmark_results.json`
- Does: latency (p50/p95/p99), throughput (rps, MB/s), server CPU and RSS, and coarse accuracy sanity (counts of papers, chars, headings) for `/health`, arXiv search, arXiv retrieve, YouTube transcript, web scrape.
- Is: Python, `requests` + `psutil`; starts or attaches to the server; default key `dev-key`.
- Shows: sample run 2026-07-12, local DEBUG build, `--serial 5 --throughput 10 --concurrency 2`: health p50 1.3 ms (701 rps), arxiv_search p50 24.3 ms (p95 785 ms, 71.9 rps), arxiv_retrieve p50 172 ms (8.7 rps, 37,949 chars), youtube_transcript p50 591 ms (2.9 rps), web_scrape p50 120 ms (16.4 rps, example.com, 175 chars); max CPU 39.7 %, peak RSS 14.2 MB. Source: `benchmarks/README.md`, `benchmarks/benchmark_results.json`. Latencies are dominated by upstream network.
- Covers: 5 endpoints.
- Not covered: all competitor columns are literally "to be measured" (Firecrawl, Presidio, arxiv-mcp, youtube-transcript-mcp, WARC tools); PII redaction and WARC endpoints do not exist in this API; crawl, map, search, bookmarks, collections, answer not benchmarked; n=5 serial/10 throughput is tiny; ESG claims are qualitative.
- Repeatable here?: no (needs network for upstreams and a built server; paths in README point at `/home/user/...`).

### Inline tests
- `src/compliance.rs` 6, `src/arxiv_s3.rs` 2 `#[test]`. No other test dirs found in this repo. Repeatable: unclear.

Fused/fusable: SDK/integration directories have no tests I found; no relation to webfold-qa/glossa/caretaker.

---

## faultbox

Path `/home/user/faultbox`. Toxiproxy-compatible TCP chaos proxy plus process/container/VM chaos. Relation to webfold: bench target tool. The README example proxies `webfold:9222` (CDP) and `faultbox chaos webfold-cdp`; recipes come from `bench/docs/BREAKING-IT.md`. No cargo dependency on webfold (grep found none). Depends on `transport`, `hashtrinity`, `relayfold` (git).

### `faultbox-core/tests/integration.rs`
- Does: 6 integration tests listed in README: `latency_toxic_slows_echo` (200 ms toxic, at least 180 ms RTT), `bandwidth_toxic_throttles_throughput` (1 KB/s, at least 2 s for 16 KB), `reset_peer_toxic_closes_connection` (drop within 3 s), `timeout_toxic_closes_idle_connection`, `no_toxics_means_zero_overhead` (control, under 50 ms), `rest_api_adds_and_lists_toxics`. A 7th, `bytes_are_forwarded_to_the_upstream...`, is also present by attribute grep. Is: real loopback echo server and real sockets. Shows: README claims "all 6 pass" (no date, no result file). Covers: 5 TCP toxics + REST CRUD. Not covered: `slow_close` toxic has no test I found; toxicity probability (`--stream`) not asserted; no test of the non-TCP chaos kinds. Repeatable here: yes in principle (`cargo test --release -p faultbox-core --test integration`; `transport` git pin needs network on first build; not attempted).

### `faultbox-auth` (9 tests, `bench/tests/integration.rs` + inline)
- Does: NIST/RFC HMAC vectors, seal/open round trip, tamper/wrong-seed/wrong-path failures, `faultbox-seal-token` CLI JSON load. Covers bearer-token auth only.

### `faultbox-overwatch` (9 tests)
- Does: peer-mesh daemon over `transport::native::NativeEndpoint`: bind, bastion mint/enroll pins peer, unknown token fails, topic determinism, one inbound peer accept, authenticated HTTP GET over dialkey. Local only.

### `faultbox-targets` (1 test)
- `round_robin_walks_the_pool` only; the other 4 `LoadBalance` algorithms untested.

### Untested crates
- `faultbox-chaosmonkey`, `-docker`, `-pve`, `-lxc`, `-k8s`, `-spin`, `-wasm`, `-arcbox`, `-microsandboxes`, `-cli`: 0 tests each. Marketing CSV: 14 rows, 3 CONFORMANCE, 2 CLAIM-ONLY, 9 UNMEASURED.
- No benchmark. The root `README.md` "failure mode of every layer" claim (from superdocuments-bench README) is not backed by tests in this repo.

Fused/fusable: it is the failure-injection lane for webfold CDP; no recorded run of faultbox against webfold in this repo (unclear whether one exists in webfold, not checked).

---

## AT-SPI2-cua

Path `/home/user/AT-SPI2-cua` (README title "AT-SPI2-kbm-agents"). Structural (accessibility-tree) computer use for Linux/GNOME agents; three faces (MCP server, CUA adapter, ego-lite socket) over one backend; plus "Computers" (sandboxed desktops with human takeover, RFB, gateway, audit, micro-VM, OCI). Relation to webfold: none by dependency (grep of md/toml/rs found no "webfold" in this repo). Conceptually the desktop counterpart to webfold's browser CDP; the Computers' noVNC viewer concerns are separate. Its accessibility is for native apps (GTK 3) via AT-SPI, not web content.

Test counts by crate (attribute grep): atspi-perception 107, computer-oci 137, computer-session 155, computer-microvm 119, computer-audit 109, computer-gateway 63, computer-takeover 44, computer-rfb 39, mcp-server 27, computer-a11y 17, computer-x11 15, uinput-action 12, wayland-action 4, x11-action 4, atspi-controls 0 (it is a tool).

### Unit layer (`cargo test --lib --bins`)
- Does: pure-Rust tests of the guard chain (identity, offer, scope, live re-identification, disabled check, safety gate, verification, audit), verify levels, key-name table, wire parsers, budgets. No bus, no display, no uinput. Runs in any CI. Not run here.

### Live layer (`ATSPI_LIVE_FIXTURE=1`, `crates/atspi-perception/tests/live_desktop.rs`, `fixture/fixture_window.py`)
- Does: drives the real accessibility bus against one disposable fixture window; MCP live tests likewise. Refuses to run without the env var; README warns uinput injects real input, run in a container/VM.
- Shows: README Status: "The live suite has not been run in the environment that produced this revision". So no recorded green result for this layer.
- Repeatable here?: possible in principle (Xvfb and dbus-daemon present; GTK/python3-gi/at-spi2 availability unchecked; `/dev/uinput` unknown).

### `atspi-controls` mutation-control gate
- Does: breaks each critical guard in turn (allowlist scope, non-empty fill, safety gate pieces, etc.) and requires the live+lib gate to turn red, then restores and verifies restoration. `cargo run -p atspi-controls --release`. Needs the live gate, so same limits. No recorded run seen.

### Containerized smoke (`make smoke-alpine` / `smoke-debian`, `docker/smoke.sh`)
- Does: Xvfb + session D-Bus + `gtk4-demo` fixture, launches MCP server, pipes `initialize` and `tools/list`. Idle RSS: alpine ~150 MB, debian-slim ~600 MB (README, no date). uinput stubbed. Not repeatable here (docker unconfirmed, no network).

### Computers suites (`computer-*`)
- `bench/docs/computers/README.md` labels each threat-model control enforced+tested / enforced-untested / documented-only.
- `computer-a11y` (17 tests; `bench/tests/bus.rs faults.rs gate.rs isolation.rs latency.rs mcp.rs stack.rs teardown.rs`): real Xvfb + real dbus + at-spi2 + a real GTK 3.24 app. Covers private bus per Computer, another uid cannot connect (needs root), dead bus is an error not "empty desktop" (fails 37 ms after kill), actions obey the takeover arbiter, MCP binding, teardown. `latency.rs` prints a table: a tree costs about 3 ms per node (sequential walk), a single AT-SPI call about 6 ms, takeover gate adds below 0.01 ms (`bench/docs/computers/a11y.md`, `bench/tests/latency.rs`; fails only on a 30 s bound). Not covered: Qt, Electron/Chromium, Firefox, GTK 4, LibreOffice, Java, terminals, GNOME Shell/real WM, Wayland, a gateway endpoint for the tree, same-uid connect to another Computer's socket. Repeatable here: possible (Xvfb, dbus present; at-spi2 and GTK not confirmed).
- `computer-takeover` 44, `computer-rfb` 39 (`bench/tests/serve.rs`), `computer-x11` 15 (`bench/tests/real_xvfb.rs`), `computer-session` 155 (arbitration, agent gate, audit hook, local backend; `landlock_ladder`, `seccomp_real`, `cgroup_real` tests that need kernel features), `computer-gateway` 63 (api, e2e, hostile, tokens, fd leak, audit e2e), `computer-audit` 109 (tamper, crash, recovery, shipping, cli, pipeline), `computer-oci` 137 (container, image, cgroups v1/v2, egress, rootless, runtime conformance, landlock), `computer-microvm` 119 (cloud_hypervisor, vsock, hostile guest, real_vmm). README: micro-VM tested "without a booted guest" (no `/dev/kvm`; the booting test is gated and not run); `cargo deny` not run; gateway wiring of hardening metrics incomplete; remote agent injection not built; TLS, recording, persistence, clipboard not built.
- Marketing CSV: 32 rows, 23 CONFORMANCE (some annotated "CI had no runner; no result file", "local only"), 5 UNMEASURED, 2 DIRECTIONAL, 2 CLAIM-ONLY.
- Repeatable here?: the pure and Xvfb-only parts maybe (README: `cargo test -p computer-takeover -p computer-rfb -p computer-x11 -p computer-session -p computer-gateway --features computer-session/x11-action-gate`, "needs Xvfb on PATH; no AT-SPI bus, no /dev/uinput"); kernel-hardening, KVM, uinput ones no.

Not covered by the whole repo: vision/OCR element location ("No pixel path exists here"), planner/operator/checker loops, history compression, benchmark against any computer-use incumbent (no comparison suite exists).

Fused/fusable with webfold: no code dependency. Webfold has a CDP surface for web; this repo has an AT-SPI surface for desktop apps. A fusion would need a Chromium/Electron run with accessibility enabled, which `a11y.md` lists as "none was run".

---

## webfold-qa

Path `/home/user/webfold-qa`. Rust QA toolkit: visual regression, rendered accessibility audit, feature flags, mock replay, fraud/AML/gateway micro-benchmarks. Relation to webfold: DEPENDENCY. `Cargo.toml` pins webfold rev `f064039e` (`webfold::render::render_page`, `webfold::a11y`) and glossa rev `7c24c921`. CDP backend can target webfold's CDP server or a webfold-fleet pool address. Consumed by caretaker only as JSON.

### Test suites (`cargo test`)
- Files: `bench/tests/baseline_store_tests.rs` (12), `visual_diff_tests.rs` (24), `integration_tests.rs` (9), `claims_hygiene.rs` (7), `cli_tests.rs` (4), `capture_tests.rs` and `visual_run_tests.rs` (async/tokio tests, 28 and unknown by my grep; count unclear), plus inline tests in `src/` (about 60: `agent/rendered.rs` 17, `capture/*` 20, `visual/*` 16, others).
- Does / Covers (per `CLAIMS.md` C1-C14, status `tested`): byte-identical diffs; ignore rects/masks; size policies; changed-region components; CIEDE2000 vs Sharma six pairs; SSIM equals scikit-image 0.26.0 on one 64x64 pair (`bench/reference/ssim_reference.py`); pixelmatch threshold scale; content-addressed per-branch baselines with accept/reject/pending; webfold backend renders to PNG honouring DPR, `prefers-color-scheme`, full-page; CDP backend against a scripted endpoint and webfold's CDP server; `visual run` writes HTML/JSON/JUnit/manifest and exit codes 0/1/2; evidence manifest BLAKE3 detects tampering; JUnit escaping. `claims_hygiene.rs` guards the ledger (forbidden claims).
- Not covered: Chrome rendering parity (webfold has no flexbox, grid, floats, calc, pseudo-elements and says so only in docs, not per page); CDP not run against a real Chromium (C10); no cross-process locking; anti-aliasing false-positive rate unmeasured (C17 asserted); WCAG coverage vs axe or Hercules unmeasured (C18 not claimed); Storybook needs a JS-capable CDP endpoint; JS not executed in the webfold backend.
- Shows: `CLAIMS.md` dated 2026-10-09 (status table); no test-count result file. Marketing CSV: 14 rows, 8 CONFORMANCE, 2 MEASURED, 4 UNMEASURED.
- Repeatable here?: unclear; needs webfold and glossa git deps (webfold's tree is heavy: stylo, blitz, parley etc. are in cargo cache, which suggests webfold-family builds have been done on this host). Build not attempted.

### `spbench-qa` micro-benchmarks (`src/bin/spbench_qa.rs`, `spbench-results.json`, `spbench-gate.json`, `POV_BENCHMARK_REPORT.md`)
- Does: times in-process calls: visual diff (800x600 AA-filtered), DOM a11y and security invariant audit, feature-flag eval, API mock replay, fraud/KYC/AML/SAR pipeline, LLM gateway exact BLAKE3 cache, streaming SSE TTFT, upstream routing (1,000 models), fault-injection circuit breaker.
- Is: Rust bin emitting spbench JSON; one real incumbent baseline (`bench/baselines`: pixelmatch 8.0.0 on Node 22.22.0, `odiff-bin` 4.5.0, `cli_wall.sh`, `make_pair.mjs`).
- Shows: 2026-10-09 (`spbench-results.json` timestamp 2026-10-09T02:12:10Z; Xeon 2.8 GHz, 4 CPUs, shared sandbox). Visual diff: webfold-qa mean 4.32 ms (p50 4.02, p99 8.64) vs pixelmatch 2.50 ms = ratio 0.58, i.e. webfold-qa is about 1.7x SLOWER (earlier doc claim of "7.0x faster" withdrawn). CLI wall: odiff 10.9-11.4 ms vs webfold-qa 12.3-13.8 ms (no diff image) and 17.7-21.7 ms (with); odiff Node wrapper 54.5-57.2 ms. Others: a11y audit 481/s (p50 1.99 ms), flag eval 5.76M/s, mock replay 2.74M/s, fraud 117.6k/s, gateway cache 2.22M/s, SSE 393.5k/s, routing 182.3k/s, chaos 710k/s. Source: `POV_BENCHMARK_REPORT.md` section 1-2, `CLAIMS.md` section 2.
- Not covered: every other incumbent (Hercules, Unleash, Keploy, Postgres stacks, LiteLLM/Portkey/Bifrost, Envoy) is ASSERTED hand-typed literal, shown without ratios; `spbench-gate.json` rows carry `baseline_wall_time_ns: null` and an `asserted_baseline_wall_time_ns`. No memory, allocation, or dollar claims (C20 withdrawn). Larger images not measured.
- Repeatable here?: the pixelmatch baseline needs `npm install` (network; node present); `spbench-qa` build as above. Not attempted.

### Accessibility relevance (what exists; relation to webfold / glossa)
- `webfold-qa audit` and `agent/rendered.rs`: regex checks (alt text, labels, duplicate ids, heading order, `rel`, inline handlers, `lang`) plus webfold-layout checks (contrast, target size, focus-obscured, ARIA, language). Language check uses glossa's `dominant_locale` and `parts_needing_lang_attr` when the caller supplies `LocaleRegion` data (`use glossa::{dominant_locale, parts_needing_lang_attr, LocaleRegion}` in `src/agent/rendered.rs`). This is the one place where an accessibility test and a locale library are already fused. Tests: 17 inline in `agent/rendered.rs`.
- Limits (CLAIMS.md C18, forbidden claims 4): rule subset, not WCAG conformance, no axe/Hercules corpus comparison.
- It is not the same thing as AT-SPI2-cua: webfold-qa audits rendered HTML; AT-SPI2-cua drives native desktop accessibility trees. No shared code.

---

## caretaker

Path `/home/user/caretaker`. Forge-native code review and maintenance agent (daemon `caretakerd`, CLI `caretakerctl`, 25 crates). Relation to webfold: none by dependency. `bench/docs/qa-checks.md` says it does NOT link `webfold-qa`, `webfold` or `sangsec`; it reads their versioned JSON (keeps webfold-qa's transitive GPL out). `webfold_a11y_lines` is one accepted input format (webfold `A11yFinding::summary_line`; no JSON form yet, webfold-ai/webfold#35). `webfold-qa` README calls caretaker the consumer of its JUnit/certificate.

### QA gate (`caretaker.qa-report`, `caretaker-verification/src/qa/`, `caretaker-domain/src/qa.rs`, `caretaker-forge/src/qa.rs`, `caretakerctl/src/qa_cmd.rs`)
- Does: runs or ingests a producer report for three check kinds, gates the change by policy, records it, publishes a required forge status (`caretaker/qa/visual-regression`, `.../accessibility`, `.../web-security`), keeps baseline decisions with humans (DB refuses non-`human_*` deciders; triggers make decisions final).
- Is: parsers `webfold_qa` (`report.json` v1 + `manifest.json`), `sangsec_json` (`sangsec.web.report/1`), `sarif` 2.1.0, `webfold_a11y_lines`, and native envelope `caretaker.qa-report` schema 1.x (fields: producer, branch, targets, visual, a11y, security, report_url). Policy `[visual] [a11y] [security]` with `fail_at`/`fail_on`; suppressions require `expires` and `reason`. Producer run via operator allowlist (no shell, cleared env, 1 MiB output cap, timeout max 3600 s). Verdicts: passed->success, failed->failure, awaiting_review->pending, errored->error; empty visual run is errored. Report over 32 MiB refused.
- Tests: `caretaker-verification/tests/qa_real_producer_output.rs` parses a real `webfold-qa` report and manifest committed under `bench/tests/fixtures/webfold-qa/` (a real producer output, not hand-made); `qa_persist_flow.rs`; inline tests in `qa/`. Workspace total about 423 test attributes across all crates.
- Shows: no benchmark result for the QA gate. Marketing CSV: 16 caretaker rows, 12 CONFORMANCE.
- Not covered: no end-to-end run with a live forge and a live webfold-qa; a11y level comes from a WCAG 2.2 table with unknown SC treated as level A; webfold a11y has no JSON form yet.
- Repeatable here?: the parser tests do not need the network except for dependency resolution (build not attempted).

### `caretaker-bench` (criterion; `bench/benches/`: automerge, candidate, inventory, manifest, planner, redact, threats, webhook)
- Does: micro-benchmarks of webhook signature verify and normalise, merge-candidate state machine, planner `choose_target`, inventory classification, Cargo manifest parse/edit round trip, redaction, threats, automerge.
- Shows: `benchmarks/README.md` lists TARGET floors only (e.g. `candidate_state_machine/allocate_only` under 500 ns, `webhook_receive/verify_signed_valid` under 50 µs, `manifest_parse_edit_reserialise/workspace_200_deps` under 1 ms) "not gating yet". No result file found (searched `*.ndjson`, `results*`). Unclear whether it has ever been run.
- Not covered: `forgemark` (external Go bench against a forge) needs a forge you own and authorization; "Future benchmarks" (cargo-deny cost, end-to-end daemon, iotadb write throughput, forge capability matrix, stack traversal) are not written.
- Repeatable here?: `cargo bench --workspace --bench bench_*` plausible; not attempted.

### Evidence / SLO scripts (`benchmarks/*.sh`, `codspeed.yml`)
- `collect_evidence.sh` (rank-0 gates + cargo audit + cargo deny to signed JSONL), `record_bench_evidence.sh` (parses criterion estimates), `spbench_evidence.sh`, `spbench_slo_gate.sh` (fails if any bench drifts more than 10 % by default, `CARETAKER_SLO_DRIFT_PCT`; needs `spbench` on PATH), `compliance_report.sh`, `replication_drift_check.sh` (AWS S3 cross-region, needs awscli). Integration test `caretaker-evidence/tests/scripts_emit_compatible_jsonl.rs` runs `collect_evidence.sh`. Not repeatable here without cargo-audit, cargo-deny, awscli (not checked).

Fused/fusable: the QA gate is already a loose fusion with webfold-qa (by JSON schema, deliberately unlinked). A direct link is deliberately avoided for GPL reasons (`bench/docs/qa-checks.md`).

---

## glossa

Path `/home/user/glossa`. Localization engine / CI verification tool (drop-in for Lingo.dev). Relation to webfold: shares the single hashtrinity SourceId with bench/webfold/transport/superdocuments (`Cargo.toml` comment). No webfold dependency. Consumed by webfold-qa (dependency, rev `7c24c921`).

### `src/engine/locale_map.rs` and its tests
- Does: "Locale Cross-Reference API" for accessibility. `primary_locale(config)`, `locale_map(...)`, `dominant_locale(regions)`, `parts_needing_lang_attr(regions)` give WCAG SC 3.1.1 (Language of Page) and SC 3.1.2 (Language of Parts) ground truth to a consumer such as webfold-qa.
- Is: 5 inline unit tests: `translated_fragment_reports_target_locale`, `untranslated_fragment_falls_back_to_source_locale`, `parts_needing_lang_attr_finds_only_mismatches`, `dominant_locale_reflects_low_translation_coverage`, `primary_locale_reads_config_source_locale`. Data model per the module doc: `ApeironCatalog` is source-locale only; per-fragment locales live in `LingoLock.entries[].locales`.
- Shows: no result file; pass/fail only.
- Not covered: glossa tracks only source file position (`file_path:line:column`), never DOM selectors, so a consumer must bridge to rendered HTML by text matching (imprecise for short repeated strings) or source maps; `data-glossa-coord` injection is described as a future enhancement and not implemented. No test uses real rendered HTML. The integration with webfold-qa is tested on the webfold-qa side (`agent/rendered.rs`), not here.
- Repeatable here?: unclear (build needs hashtrinity git pin; cached).

### Other test suites
- `bench/tests/regression_suite.rs` (17), `bench/tests/zero_regression_proof.rs` (6: zero false positives in code/markup, clean text for `t('Order')` calls, roundtrip across catalog formats, lockfile merge-order invariance, adversarial IntegrityGate catch rate, zero-dependency codegen), `bench/tests/ci_runner_test.rs` (3: missing translations fail, complete pass, diff inspection); about 85 inline unit tests in `src/`. README claims "61 test suites" and "0.0% regression"; I count 3 integration files, so the 61 figure is unclear. Repeatable: unclear.

### SPBench (`glossa bench --spbench`, `bench/scripts/spbench-baselines/*.mjs`)
- Does: extraction, lockfile merge, null-gate, emitters, RSS vs real Node incumbents (`@babel/parser` + `@vue/compiler-sfc`, object-merge, regex validator, `npx lingo.dev@latest --version`).
- Shows (README, 5,000 synthetic components, GitHub Actions ubuntu-latest, date not given; README says `spbench-results.json` regenerated each CI run, but no such file exists in the repo): extraction 17.58 µs/file vs 84.42 (4.8x); lockfile merge 0.307 vs 3.057 µs (10.0x); integrity gate 2.36 vs 4.242 µs (1.8x); emission 0.349 vs 4.385 µs (12.6x); RSS 8.3 MB vs 375 MB (about 45x, measured on `lingo.dev --version`, not on a real extraction run). Earlier "2,300x" claim is retracted in the README. "Git conflicts 0.0 %" is a design property, not a measured benchmark.
- Not covered: synthetic components only; no real corpus; no Crowdin, Tolgee or Inlang comparison despite the headline; translation quality not measured.
- Repeatable here?: Node scripts need `npm install` (network); `glossa bench --spbench` needs a build.

Fused: glossa locale data to webfold-qa language checks (exists). Could be fused: glossa to webfold directly (locale of fetched pages against `lang`), and superdocuments (DOCX/EPUB language metadata); nothing does this today.

---

## spbench

Path `/home/user/spbench`. Crate `spbench` ("forgefold"): CodSpeed-subsumption benchmark runner on Webfold primitives (`hashtrinity` codec, sang, hexis). README is boilerplate ("Binary (if any)"); real behaviour is in `src/main.rs` (1,996 lines) plus `criterion.rs`, `agent_trial.rs`, `experiment.rs`, `impurity.rs`, `property.rs`. Cargo dependency on `guardfold` is a hard path (`/home/user/projects/guardfold`), so it cannot build from this checkout as is. Relation to webfold: runner behind the webfold conversion and engine lanes; `webfold` provides CDP tasks, `modelfold` is the model under test (`README.md`).

### CLI entry points (`main.rs` dispatch)
- `run`, `test` (loom/turmoil/unit; `_subsume/loom`, `_subsume/turmoil`), `test-list`/`tests`, `list`, `compare <base> <head>`, `query`, `report`, `serve`/`server`, `kiosk`/`dashboard`, `config`, `ping`, `ci-run <command>` (CI provider detection GitHub/GitLab/local). Also `s/*-invariants.s` (codspeed, criterion, dashboard, hyperfine invariant files) and `skills/codspeed-optimize`, `skills/codspeed-setup-harness`.
- Is / Shows: a runner and storage layer, not a benchmark with results. No result files in this repo. Marketing CSV has zero rows for spbench.
- Repeatable here?: no (path dependency to `/home/user/...`, sang binary needed).

### `webfold-structured/run.sh` (structured conversion lane)
- Does: forwards to harnesses in `bench/bench/`: default to `structured-h2h` (HTML; webfold vs Firecrawl `html-extractor` vs anydoc on frozen corpora; hot in-process and cold subprocess samples), `document` to `document-h2h`, `calamine` to `calamine-h2h`; `doctor` reports the status and checkout revision of 7 upstream sources. Status per `run.sh`: html-extractor, anydoc, calamine = measured; the other four (multi-turn-company-search, factual-lookup-company-news-search, company-funding, benchmark-devdex) = "adapter-or-public-corpus-needed". Funding upstream artifact verifier fails on a missing snapshot (README).
- Needs `/tmp/webfold-upstreams/<repo>` checkouts and the corpora; those are not present here (not checked beyond `/tmp` convention). Repeatable here: `doctor` yes (reports missing-checkout); the lanes no.

### `engine-h2h/run.sh`
- Does: model-free engine head-to-head: webfold vs Chrome vs Moli vs Lightpanda over CDP on identical local fixtures: cold start to CDP ready, first task, warm task latency, concurrent session throughput, process-tree memory and CPU, with each task asserting rendered content. Forwards to `bench/bench/engine-h2h/run.py` with `WEBFOLD_BIN`, `CHROME_BIN`, `MOLI_BIN`, `LIGHTPANDA_BIN`; engines with unset variables are skipped. Not repeatable here without those binaries (Chromium absent).

### Not an entry point for superdocuments-bench
- `superdocuments-bench/marathondocbench/README.md` states "no spbench entry point" exists for the Marathon lane. The `ocr/` bench also has none. superdocuments-bench `README.md` calls spbench "the runner behind the conversion tracks".

---

## Marketing repository: `bench/docs/FEATURE-SCOPE-INDEX.csv`

Path `bench/docs/FEATURE-SCOPE-INDEX.csv` in the internal marketing repository (not published); `bench/docs/FEATURE-SCOPE-INDEX.md` is the human version. Generated 2026-10-24 (per the .md). Columns: ID, Cluster, Repo, Feature, What it does, Why it matters, Niche UX / value, Who it is for, Incumbents, Our edge or gap, Evidence, Liveness, Source path. There is no column literally named "status": the two status-like columns are Evidence and Liveness. Total: 1,852 rows (1,853 lines incl. header), 172 distinct Repo values in the .md (my count of distinct Repo cells is about 160 because some cells hold document paths).

Totals by Evidence (CSV, with annotated variants folded in; .md totals differ by 10-15 because of the annotated cells): UNMEASURED 750, CONFORMANCE 582 (572 plain plus 10 annotated), CLAIM-ONLY 217, MEASURED 169 (167 plain plus 2 annotated), DIRECTIONAL 87, BLOCKED 45, other 2.
Totals by Liveness: ACTIVE 1,670 (.md), STALE 122, DEAD 57, UNKNOWN 3. In the CSV the 15 repos below are all ACTIVE except AT-SPI2-cua (2 UNKNOWN).
Totals by Cluster: c1 Webfold core 451, c5 Infra/fleet/security/hosting 419, c2 Memory/DB/retrieval 303, c4 Agents/CUA/devux 280, c6 Marketing-repo claims 209, c3 ML/evals/guards 158, c7 Other cloud sessions 32.

### Rows per product/area for the repos in this catalog
| Repo | Rows | Cluster | MEASURED | CONFORMANCE | DIRECTIONAL | UNMEASURED | CLAIM-ONLY | BLOCKED |
|---|---:|---|---:|---:|---:|---:|---:|---:|
| webfold | 240 | c1 234, c7 6 | 14 | 79 | 8 | 118 | 1 | 20 |
| marketing repository | 122 | c6 | 9 | 2 | 12 | 46 | 51 | 2 |
| webfold | 38 | c1 37, c7 1 | 17 | 4 | 6 | 7 | 4 | 0 |
| AT-SPI2-cua | 32 | c4 23, c7 9 | 0 | 23 | 2 | 5 | 2 | 0 |
| superdocuments | 26 | c1 | 16 | 5 | 0 | 5 | 0 | 0 |
| webfold-saas-api | 23 | c1 | 1 | 0 | 5 | 15 | 2 | 0 |
| glossa | 22 | c2 | 0 | 11 | 0 | 8 | 3 | 0 |
| superdocuments-bench | 20 | c1 | 0 | 0 | 0 | 19 | 1 | 0 |
| caretaker | 16 | c4 | 0 | 12 | 1 | 3 | 0 | 0 |
| webfold-fleet | 15 | c1 | 0 | 10 | 1 | 3 | 1 | 0 |
| webfold-qa | 14 | c4 | 2 | 8 | 0 | 4 | 0 | 0 |
| faultbox | 14 | c5 | 0 | 3 | 0 | 9 | 2 | 0 |
| webfold-webgui | 12 | c1 | 0 | 7 | 0 | 5 | 0 | 0 |
| webfold-ee | 11 | c1 10, c7 1 | 0 | 4 | 0 | 6 | 0 | 1 |
| webfold-view | 10 | c1 | 0 | 8 | 1 | 0 | 1 | 0 |
| spbench | 0 | none | | | | | | |

Notes: the Evidence value is normalised to the first word; webfold has one extra "MEASURED (session-reported, result file not seen)"; AT-SPI2-cua CONFORMANCE includes 6 annotated variants. Rows for `webfold-webgui` (1, UNMEASURED) refer to a differently named copy of the webgui; there is no row for `spbench` at all (a gap: the runner behind the conversion tracks is not in the index).

### Rows that relate to webfold or superdocuments benches
- `superdocuments` (26 rows, F0346-F0371): 16 MEASURED, 11 of them converter-format rows (DOCX/DOCM, PPTX, XLSX/XLSM, XLSB, ODT/ODP, ODS, EPUB, RTF, CSV, HTML, TXT/MD) all citing `webfold:bench/results/document-rust-cold-hot-20...`; also streaming conversion (document-throughput-2026-09-25), document fold cache (document-cache-cold-hot-2026-09-25), HTML extractor (external-eval summary), PDF native extraction and OCR fallback (ocr-vs-incumbents-2026-10-...). CONFORMANCE: legacy XLS refusal, unsupported-extension refusal, EPUB reader, DocumentGraph, 8 PDF fixtures (F0371). UNMEASURED: AcroForm repair (F0365), page complexity heuristic (F0366), PDF metadata/outline/images (F0367), features framefold and media-codecs (F0369-F0370).
- `superdocuments-bench` (20 rows, F0372-F0391): 19 UNMEASURED (harness F0372, 16 OCR targets F0373-F0388, TTFT lane F0389, deployment F0391), 1 CLAIM-ONLY (candle-serve stub F0390). The CSV does not mention marathondocbench (zero hits for "marathon"), and lists no row for the `tesseract-direct` target.
- `webfold` (38 rows, F0235 onward): 17 MEASURED, 6 DIRECTIONAL, 4 CONFORMANCE, 7 UNMEASURED, 4 CLAIM-ONLY, among them `document-vs-incumbents` (1), `ocr-vs-incumbents` (1), `structured-h2h` (1). Keyword hits across all 1,852 rows: "STRUCTURED-CONVERSION" 6 rows (webfold 2, marketing repository 2, superdocuments 1, web-search-bench 1); "ocr-vs-incumbents" 6 rows (superdocuments 2, marketing repository 2, webfold 1, webfold 1; 5 MEASURED, 1 DIRECTIONAL); "calamine" 4 rows (marketing repository 2, webfold 1, superdocuments 1); "engine-h2h" 0 rows even though `bench/bench/engine-h2h` exists; "superdocuments-bench" 24 rows (20 own plus 2 superdocuments plus 2 marketing repository).
- `webfold` (240 rows) includes the headline CLI row F0001 ("scrape/md"): MEASURED, with a recorded loss: ScrapingHub F1 0.7957 vs trafilatura 0.9598 and WCXB test F1 0.8126, speed 14.0 µs vs 70.5 µs hot median vs Firecrawl html-extractor on 54 fixtures (dirty build), 10 forbidden-string leaks.

### Conclusions on the CSV
- Evidence MEASURED is only about 9 % of rows (169 of 1,852); UNMEASURED plus CLAIM-ONLY plus BLOCKED are 1,012 rows (about 55 %).
- Within the 15 repos here, only superdocuments (16/26), webfold (17/38), webfold (14/240), webfold-qa (2/14), webfold-saas-api (1/23) have any MEASURED rows. glossa, caretaker, faultbox, webfold-fleet, webfold-view, webfold-webgui, webfold-ee, AT-SPI2-cua, superdocuments-bench have zero.
- The CSV predates the marathondocbench lane (2026-10-30), the webfold-view 2026-10-09 measurements are not reflected as MEASURED (C5/C6 are measured self-only), and spbench has no rows.

---

## Cross-repo relations to webfold and what is fused or could be

| Repo | Relation to webfold | Fused today? | Could be fused |
|---|---|---|---|
| superdocuments | shared library; webfold re-exports it | yes (core of webfold's document path) | none needed |
| superdocuments-bench | bench target; shells out to `webfold pdf`; pins superdocuments | partly (marathon lane uses webfold binary) | register in evaluations-documentation and give it an spbench entry point (stated as not done) |
| webfold-view | cargo dependency on webfold (+ superdocuments via webfold) | yes (acquire+convert) | a single `open(url)` composition; Chromium baseline |
| webfold-fleet | spawns webfold workers; lockstep release | runtime only | feed webfold-qa `cdp` backend (documented); fleet-level benchmark |
| webfold-webgui | UI for the API | no | none found |
| webfold-ee | depends on webfold (one way) | yes | none (one-way boundary is a rule) |
| webfold-saas-api | consumer of webfold crawl | partly | competitor numbers not yet measured |
| faultbox | chaos proxy in front of webfold CDP (README recipe) | no code link | a recorded webfold chaos run (none found here) |
| AT-SPI2-cua | no dependency | no | accessibility of web content in a real browser via AT-SPI (Chromium/Electron not run yet) |
| webfold-qa | dependency on webfold (render, a11y) and glossa | yes, strongly | add accessibility results from AT-SPI2-cua; fix JSON form for webfold a11y (webfold#35) |
| caretaker | reads webfold-qa/webfold a11y via JSON, no link | loosely (by schema) | live run of the QA gate against a real forge |
| glossa | shares hashtrinity pin; dependency of webfold-qa | yes via webfold-qa language check | direct locale check in webfold or superdocuments |
| spbench | runner behind webfold conversion/engine lanes | yes (scripts forward to webfold) | add Marathon/OCR lanes; is not buildable from this checkout (hard-coded `/home/user` path) |

---

## Summary table

| repo | suites | what is measured | gap |
|---|---|---|---|
| superdocuments | 142 inline unit tests; 1 ignored OCR integration test; 8 PDF fixtures; calamine fork (154+44 tests, bench, fuzz) | parser/converter correctness (pass/fail); one-scan OCR smoke (CER 0, 3.13 s) | no numbers in-repo; mixed/encrypted/odd-filter PDFs thin; real accuracy and speed live in webfold |
| superdocuments-bench | `ocr/` harness (18 target variants, 9 fixtures, CER + graph fidelity + TTFT); `services/candle-serve` stub; `marathondocbench` lane | only Marathon: 2 docs, 2026-10-30, similarity 0.71-0.78 chunked vs Tesseract 0.75-0.78; as shipped 0.06-0.20 | ocr/ has zero result files; Marathon official scorer not run; only tesseract-direct is runnable here; stale README counts (7/12/17/18 targets) |
| webfold-view | 75 unit tests (44 src + 31 bench bins); 20 mutation controls; 4 parity/footprint bins; 7 Lean files | 2026-10-09: cold start 18.8 ms mean, RSS delta 4.8 MB, dom_parity 7/7, quality_parity 7/7, CDP matrix 27 rows (hand-graded) | no Chromium baseline; Lean `lake build` not run; no e2e host; event dispatch missing |
| webfold-fleet | 142 root tests; fleet-admit property/parity tests; 2 synthetic speed examples; static grow-path check | admission gate correctness with real worker processes and real Telos; synthetic decision cost | no scale/latency benchmark, geo-router untested, PVE/BinaryLane untested against real backends |
| webfold-webgui | 4 Rust integration files (23 tests) + 30 unit; 5 vitest files; script self-test | route/identity/config behaviour; no fabricated figures in console | no E2E UI, visual or a11y tests; upstream mocked; sibling path deps |
| webfold-ee | 2 test files (11 + 38) | boundary + OSINT parsing/classification decisions | no network paths, no Tor test, no results |
| webfold-saas-api | `benchmarks/bench.py` + COMPARISON.md; 8 inline tests | 2026-07-12 debug build: 5 endpoints, p50 1.3 ms to 591 ms, RSS 14.2 MB | competitors all "to be measured"; n=5; no crawl/search/bookmark benches |
| faultbox | 26 tests across core/auth/overwatch/targets; 10 crates with none | 5 TCP toxics behave (latency, bandwidth, reset, timeout, control) | no `slow_close`, no non-TCP chaos tests, no recorded chaos-on-webfold result |
| AT-SPI2-cua | about 850 tests over 14 crates; live suite; mutation gate; container smoke; a11y latency table | GTK 3 AT-SPI latency (about 3 ms/node, about 6 ms/call); containment/hardening tests | live suite not run in the source environment; no Qt/Electron/Chromium/GTK4; no micro-VM boot; no incumbent comparison |
| webfold-qa | about 120 attribute tests + async suites; `spbench-qa`; pixelmatch/odiff baselines | 2026-10-09: visual diff 4.32 ms vs pixelmatch 2.50 ms (ratio 0.58, slower), CLI 12-22 ms vs odiff 11 ms | other incumbents asserted only; no Chrome parity; WCAG coverage unmeasured; anti-aliasing FP rate unmeasured |
| caretaker | QA gate parsers + real webfold-qa fixture test; `caretaker-bench` criterion (8 benches); evidence/SLO scripts | nothing recorded; only target floors in README | no bench results; no e2e QA gate with a live forge; forgemark needs an owned forge |
| glossa | 85 unit (5 for locale_map) + 26 integration; SPBench vs Node incumbents | README: 4.8x extraction, 10x merge, 12.6x emission, RSS 8.3 vs 375 MB (CI, date not given) | no `spbench-results.json` in repo; synthetic corpus; no Crowdin/Tolgee/Inlang baseline; locale_map not tested against real rendered HTML |
| spbench | CLI runner; scripts forward to webfold lanes (structured, document, calamine, engine-h2h) | nothing itself | hard-coded `/home/user` dep; no Marathon/OCR entry; 0 marketing CSV rows |
| marketing repository CSV | 1,852 rows | evidence mix: 169 MEASURED, 582 CONFORMANCE, 87 DIRECTIONAL, 750 UNMEASURED, 217 CLAIM-ONLY, 45 BLOCKED | only about 9 % measured; predates Marathon lane; no spbench, engine-h2h rows |
