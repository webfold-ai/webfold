# Definition-of-Done register

Every gap that is open on the moli-migration branch, with its definition of done (DoD), the
harness that proves it, the performance gate it must not break, the formal artifact it owes, and
the repository that owns the fix. A gap is closed only when every DoD line below is backed by a
command with a recorded exit code. "Half-baked", "unsupported" and "partial" are not closed states.

Status key: OPEN (no work), IN PROGRESS, CLOSED (all DoD lines evidenced).

Formal artifacts follow apeiron's pipeline: Charon extracts Rust to LLBC, Aeneas translates LLBC to
Lean, and a Lake package proves refinement. The pipeline is documented in
`apeiron/proof/README.md`; today it covers only apeiron's `Cell<i64>` kernels.

## G1. Layout: flex, grid and float

- **Evidence:** `examples/layout_reference.rs` against Chromium over 25 fixtures gives mean 12.18px,
  max 684px, 13/25 within 0.5px. `display:flex` and `grid` fall back to block; floats lay out as
  normal blocks.
- **DoD:**
  1. Flex (row, column, wrap, justify, align, grow, shrink, basis) matches Chromium within 0.5px on
     every flex fixture.
  2. Grid (fixed tracks, fr units, gap, auto placement) matches Chromium within 0.5px on every grid
     fixture.
  3. Float (left, right, clear, text wrap around floats) matches Chromium within 0.5px.
  4. Fixture count is at least 60, covering each feature in isolation and in combination.
  5. The harness exits nonzero on any deviation above threshold.
- **Harness:** `cargo run --example layout_reference` (extend the fixture set).
- **Performance gate:** layout time per fixture is recorded before and after; no regression beyond
  the threshold in `docs/PERFORMANCE.md`.
- **Formal:** the flex line-breaking and track-sizing arithmetic is extracted through Charon and
  Aeneas and proved against a reference model. Until the pipeline runs here, this line is OPEN.
- **Owner:** webfold (`src/layout*`). Basis question (own engine or Taffy) is decided by the
  measurement in this DoD, not by argument.

## G2. Text shaping, bidi and complex scripts

- **Evidence:** `src/render/font.rs` and `fontbook.rs` state one code point is one glyph, with no
  GSUB, no bidi, no complex scripts, no ligatures.
- **DoD:**
  1. GSUB ligatures (`liga`) and mark positioning (GPOS mark-to-base) are applied.
  2. Bidi reordering follows the Unicode Bidirectional Algorithm (UAX #9) for mixed LTR and RTL text.
  3. Arabic joining, and Devanagari reordering, render the same glyph sequence as Chromium over a
     fixture set of at least 20 strings.
  4. Line breaking follows UAX #14 for CJK and Latin mixed text.
- **Harness:** `tests/text_shaping/` with Chromium reference output, same method as G1.
- **Performance gate:** shaping throughput (glyphs per second) on a 100 KB text corpus recorded.
- **Formal:** the bidi level resolution is a Lean model checked against UAX #9 test vectors.
- **Owner:** webfold `render/`. Candidate dependency gap: no shaping crate is in `Cargo.lock` today.

## G3. Kerning tables absent from bundled fonts

- **Evidence:** the kerning code is merged (commit `7c203f3`), but `assets/fonts/README.md` says the
  bundled fonts were subset without `kern` or GPOS. Host Liberation Sans kerns AV by -152, so the
  feature changes nothing for webfold's output.
- **DoD:**
  1. Each bundled font contains a GPOS `kern` feature or a legacy `kern` table.
  2. A test renders "AV", "To", "Wa" and asserts a nonzero advance adjustment.
  3. Font licence (OFL) is recorded in `assets/fonts/OFL.txt`.
- **Harness:** `cargo test --lib render::`.
- **Performance gate:** font load time with the larger tables recorded.
- **Owner:** webfold `assets/fonts/`.

## G4. PDF output: vector, text layer, print options

- **Evidence:** `src/pdf_out.rs` writes raster-only pages. Print options (paper size, margins, scale,
  landscape, page ranges) are ignored. No text layer exists, so `pdftotext` returns nothing.
- **DoD:**
  1. Vector output for text and rules, plus raster only for images.
  2. A text layer: `pdftotext` on the output returns the rendered strings.
  3. Print options from `Page.printToPDF` (paper width and height, margins, scale, landscape,
     pageRanges, preferCSSPageSize) are honored and asserted in tests.
  4. `pdfinfo` reports the expected page count, MediaBox and PDF version.
  5. `qpdf --check` passes (qpdf must be installed in CI; it is not installed here today).
- **Harness:** `cargo test --lib pdf_out` plus a `pdfinfo`, `pdftotext` and `qpdf` round-trip script.
- **Performance gate:** PDF write throughput in pages per second, versus poppler's `pdftoppm` and
  `pdftotext` on the same pages (see G16).
- **Owner:** webfold for printing; superdocuments for the PDF reader used in round-trip tests.

## G5. CDP: held no-op methods

- **Evidence:** six methods are acknowledged as no-ops because Playwright calls them unguarded:
  `Page.enable`, `Log.enable`, `Runtime.runIfWaitingForDebugger`,
  `Emulation.setFocusEmulationEnabled`, `Browser.setDownloadBehavior`, `Network.setCacheDisabled`.
  Three others (`Performance.enable`, `Audits.enable`, `WebMCP.enable`) are refused.
- **DoD:** each held method has a real implementation with an observable effect:
  - `Page.enable` emits lifecycle events; `Log.enable` streams console entries.
  - `Runtime.runIfWaitingForDebugger` resumes a paused target.
  - `Emulation.setFocusEmulationEnabled` changes focus-related event behaviour.
  - `Browser.setDownloadBehavior` routes downloads to a configured directory.
  - `Network.setCacheDisabled` bypasses the HTTP cache (depends on G8).
  The Playwright battery (40/40) and Puppeteer battery (18/18) pass with no no-ops among them.
- **Harness:** `compat/parity.mjs` and `compat/puppeteer_parity.mjs` against `webfold headless serve`.
- **Performance gate:** CDP round-trip latency (p50, p99) recorded for `Runtime.evaluate`.
- **Owner:** webfold `src/cdp/`.

## G6. Playwright exposeFunction

- **Evidence:** `docs/CDP-CONFORMANCE.md` records `exposeFunction (Runtime.addBinding)` as FAIL, typeof
  string. Moli passes the same operation.
- **DoD:** the Playwright operation passes, and the result is `function`-typed per the protocol.
- **Harness:** `compat/parity.mjs`.
- **Owner:** webfold `src/cdp/runtime.rs`.

## G7. Moli comparison: stale webfold column

- **Evidence:** `docs/MOLI-COMPARISON.md` carries the recorded webfold result, not a fresh run.
- **DoD:** the webfold column is re-run against the merged branch binary and the table regenerated.
- **Harness:** `compat/gen_matrix.mjs --bin target/release/webfold`.
- **Owner:** webfold `compat/`.

## G8. HTTP cache not wired into fetch

- **Evidence:** `src/http_cache` is a standalone module (41 tests). No fetch path uses it.
- **DoD:**
  1. `NativeFetcher::fetch_inner` looks up the cache before the hop loop and stores cacheable
     responses after.
  2. Conditional requests (If-None-Match, If-Modified-Since) are sent for stale entries.
  3. A local HTTP server test asserts a 304 yields the cached body with no body transfer.
  4. Cache keys are validated against path traversal (existing tests).
- **Harness:** `cargo test --lib fetch` plus a local server integration test.
- **Performance gate:** warm-hit latency versus cold fetch, recorded.
- **Owner:** webfold `src/fetch.rs`; the header-level change may belong in `transport`
  (`src/http_client.rs`, `send_with_redirects`).

## G9. Cookie import: platform decryption

- **Evidence:** only Chrome v10/v11 with a caller-supplied key (AES-256-GCM) is implemented.
  Linux peanuts/keyring, Windows DPAPI, macOS Keychain, AES-128-CBC and v20 return errors.
- **DoD:**
  1. Linux: peanuts key derivation and keyring lookup decrypt a fixture cookie store.
  2. macOS: Keychain lookup is tested on a macOS runner. Not testable in this container.
  3. Windows: DPAPI decrypt is tested on a Windows runner. Not testable in this container.
  4. AES-128-CBC and v20 are implemented with test vectors.
- **Harness:** `cargo test --lib cookie_import`, with per-platform CI jobs for items 2 and 3.
- **Owner:** webfold `src/cookie_import/`. Items 2 and 3 need CI runners that do not exist yet
  (named gap: no macOS or Windows runner in the repo's CI).

## G10. Parser drops `<script>` elements

- **Evidence:** `headless::build_dom_tree` drops script elements, so `webmcp::navigation_result`
  returns `[]` on parser output. The WebMCP tests build their DOM by hand to work around it.
- **DoD:** script elements are retained in the DOM, and `navigation_result` returns the JSON-LD
  entries on parser output.
- **Harness:** `cargo test --lib webmcp` with an end-to-end parser test (added, not hand-built).
- **Owner:** webfold `src/headless.rs`.

## G11. Robots policy

- **Evidence:** 5xx and transport errors fail open. RFC 9309 section 2.3.1.4 says disallow all.
  Non-200 responses are not cached, so they are refetched on every request.
- **DoD:**
  1. 5xx and unreachable robots.txt means disallow all, per RFC 9309.
  2. Non-200 responses are cached for the RFC-specified duration.
  3. Robots conformance suite (35 cases) passes.
- **Harness:** `cargo test --lib robots_conformance`.
- **Owner:** webfold `src/fetch.rs`. Item 1 changes crawl behaviour, so it needs an owner decision
  before merge; it is not made silently.

## G12. superdocuments upstream path dependency

- **Status: OPEN (reverted).** The G12 pin move to `superdocuments@38ff1be` was reverted. That commit
  deletes `src/epub.rs` (536 lines) and the `epub` export, and `src/main.rs` calls
  `superdocuments::epub::read` and `extract_text` in three places. `cargo check --lib` and
  `cargo test --lib` missed this because neither compiles binaries. The gate must include
  `cargo check --bins` (see `docs/BUILD-PATCH-GATE.md`).
- **Evidence:** `superdocuments@786e8bd` declares `apeiron = { path = "/home/ctown/orca/apeiron" }`
  and uses `apeiron::Map` in `src/epub.rs` for the EPUB manifest. Webfold carries a local
  `[patch]` to work around the path. `apeiron` also arrives transitively through hashtrinity at
  `a2b5093`.
- **DoD:**
  1. Superdocuments declares apeiron as a git dependency at a pinned revision.
  2. `src/epub.rs` is present, with its manifest backed by a Table from hashtrinity or apeiron.
     This change is formally verified in Lean and Aeneas before it lands.
  3. Webfold pins the new superdocuments commit and its `[patch]` is removed.
  4. `cargo check --bins`, `cargo check --lib` and `cargo test --lib` all exit 0 without the patch.
- **Owner:** `Ptyktos/superdocuments` (upstream), then webfold.

## G13. CI supply-chain checks

- **Evidence:** on PR #63 the five checks fail: SBOM + Provenance, cargo deny, cargo audit,
  Emit supply-chain evidence, Five-Pillar DoD. The first four stop at the step that requires
  `CARGO_SUBSTRATE_TOKEN`, which is not configured for this repository. `main` fails the same way.
  `cargo-deny` and `cargo-audit` are not installed in this container.
- **DoD:**
  1. The secret is configured (repository owner action).
  2. All five checks pass on the PR head.
  3. `cargo deny --all-features check` and `cargo audit --deny warnings` run locally with exit 0.
- **Owner:** repository owner for the secret; webfold for the local runs.

## G14. Traceability: Arc Block and conformance docs

- **Evidence:** only two commits on the branch carry the Arc Block that AGENTS.md section 2 requires
  for changes under `src/` or `Cargo.toml`. `docs/CDP-CONFORMANCE.md` still lists
  `Page.printToPDF` as unsupported.
- **DoD:** every commit touching `src/` or `Cargo.toml` on the branch has an Arc Block; the
  conformance document is regenerated from `compat/gen_matrix.mjs`.
- **Owner:** webfold. The history is not rewritten; the gap is recorded in the PR.

## G15. Formal artifacts for new code

- **Evidence:** the formal pipeline (Charon, Aeneas, Lean) exists in apeiron for `Cell<i64>` only.
  None of the new modules (`http_cache`, `cookie_import`, `pdf_out`, `webmcp`, kerning, layout)
  has an extracted or proved artifact. Lean, Aeneas and Charon are not installed in this container.
  Their releases are not published as binaries; they must be built from source at the pinned
  commits in `apeiron/proof/patches/PINS`.
- **DoD:**
  1. The toolchain builds here from the pinned commits, and `apeiron/proof/regen.sh --check` exits 0.
  2. Each new kernel (layout arithmetic, HTTP cache freshness, PDF object layout, kerning
     advance) is extracted and has a Lean refinement theorem.
  3. Proofs build with `lake build` exit 0.
- **Owner:** apeiron (pipeline) and webfold (kernels). Blocked on toolchain install (see G17).

## G16. Performance gates and the poppler baseline

- **Status: IN PROGRESS.** The harness exists (`webfold-bench/bench/pdf-vs-poppler`, reachable from
  `spbench/webfold-structured/run.sh pdf`). The first run over 23 unique PDFs is recorded in
  `webfold-bench/bench/results/pdf-vs-poppler-2026-10-12.json`. It shows superdocuments cannot yet
  be compared on speed, because its output is wrong for most of the corpus; see G18. The speed
  figures from that run are not a result.

- **Evidence:** no performance gate has been re-run after this branch's changes. `spbench`
  (`Ptyktos/spbench`) is a persona-driven benchmark runner. `superdocuments-bench` holds conversion
  and latency benches. The poppler tools (`pdfinfo`, `pdftotext`, `pdftoppm`) are installed here.
- **DoD:**
  1. The existing gates in `docs/PERFORMANCE.md` pass on the branch, measured with the same
     commands before and after.
  2. Throughput, latency and memory are measured for PDF text extraction: superdocuments versus
     `pdftotext` on the same corpus, with the corpus and commands recorded.
  3. The harness is wired into `spbench` as a persona task so it runs in the same way as other
     benches.
- **Harness:** `spbench` plus the `superdocuments-bench` corpus; `pdftotext` is the poppler baseline.
- **Owner:** spbench (runner), superdocuments-bench (corpus), superdocuments (system under test).

## G17. Toolchain and dependency gaps

Named so they can be closed, not left implicit.

- **Lean, Aeneas, Charon:** not installed here; built from source at `apeiron/proof/patches/PINS`.
- **cargo-deny, cargo-audit, qpdf:** not installed here.
- **ruler:** `Cargo.toml` carries a `[patch]` for `gitlab.tas.twn.network/twn/ptyktos/ruler.git`,
  a private mirror. A clean checkout outside the private network cannot resolve it.
- **calamine-apeiron:** pinned fork; `apeiron` is a transitive git dependency of both calamine and
  hashtrinity.
- **servelet:** private; used by `relayfold-control`, not by webfold's build.
- **transport:** webfold's network layer; no HTTP cache exists in it.
- **AT-SPI2-cua:** live suite needs a GNOME session; `make test` exits nonzero here. The README
  lists 5 MCP tools; the code registers 7.
- **webfold-view:** referenced in `src/workflow_intent.rs` but absent from this checkout.
- **caretaker:** the release-management control plane named in `deny.toml`. No caretaker tool or
  skill is available in this session.

## G18. Superdocuments PDF text extraction is incorrect

- **Evidence (`webfold-bench/bench/results/pdf-vs-poppler-2026-10-12.json`, 23 unique PDFs):**
  - 5 files fail with `PDF has no readable catalog`: `paper.pdf` (two copies), `research-agent-loop.pdf`,
    `webfold-benchmarks.pdf`, `doc.pdf`.
  - 6 files return empty text: `smoke.pdf` (one line of text, poppler returns 154 characters),
    `two-column.pdf` (poppler returns 1066), `reportlab-ascii85.pdf`, `borderless-table.pdf`,
    `scanned-fuzzy.pdf`, `scanned-text.pdf`.
  - 12 files return text. poppler returns text for 22 of 23; the one empty file is image-only.
  - The public function `superdocuments::pdf::extract_file` is documented as handling "born-digital
    text PDFs and FlateDecode content streams", so these failures are defects against its own
    contract, not out-of-scope inputs.
- **DoD:**
  1. Every file in the corpus that poppler extracts non-empty text from is extracted by
     superdocuments with word-level agreement of at least 0.95 (`word_jaccard_agreement`), or the
     difference is explained per file in a recorded note.
  2. Cross-reference streams and object streams (`/ObjStm`, `/XRef`) are parsed without an
     external process. `doc.pdf` and the three `paper` and `webfold-benchmarks` files are the
     regression set.
  3. Output for `smoke.pdf` is the 154-character line set poppler produces.
  4. Parser fuzz target: no panic and no hang on the corpus with bit flips (existing
     `catch_unwind` must not be the only guard).
  5. Only after 1 to 4 hold, the speed comparison in G16 is reported, with the same agreement gate.
- **Harness:** `webfold-bench/bench/pdf-vs-poppler`, rerun after each superdocuments change.
- **Performance gate:** throughput and latency are recorded only for files that pass DoD 1.
- **Formal:** the xref and object-stream offset arithmetic is a candidate for Charon and Aeneas
  extraction (G15); until then this line is OPEN.
- **Owner:** `Ptyktos/superdocuments` (`src/pdf/parser/`). Webfold consumes it, so the fix lands
  there first, then the pin in webfold is bumped.

## Order of work

1. G16 harness first, so every later change has a before and after number. G18 (PDF correctness) gates the speed comparison, so it comes first among the PDF items.
2. G15 toolchain, so the formal line of each DoD can be discharged.
3. G12 and G14, which are mechanical.
4. G5, G6, G8 and G10, which unblock compatibility.
5. G1, G2, G3 and G4, which are the largest and depend on measurement from G16.
6. G9 and G11, which need owner decisions or external runners before they can close.
