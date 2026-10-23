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

## G16. Performance gates and the PDF baseline

- **Status: IN PROGRESS.** The harness is `webfold-bench/bench/ocr-vs-incumbents` (run it with
  `spbench/webfold-structured/run.sh ocr`). It scores each tool against ground-truth text (CER).
  The earlier `pdf-vs-poppler` harness (PR 22) is withdrawn: it called a bare library function
  instead of webfold's PDF route and scored agreement with poppler, which is wrong on rotated and
  scanned input.
- **Evidence, grade `measured`:** 8 fixtures from `superdocuments/tests/fixtures`, shipped route
  (native parser, then OCR fallback). CER is 0.000 to 0.119. `pdftotext` is worse on rotated
  (0.678), fuzzy scan (0.628), mixed (0.212) and two-column (0.240), and returns no text for the
  image-only scan.
  - Machine: 4-logical-CPU Linux container, otherwise unloaded.
  - Versions: superdocuments `786e8bd` (apeiron `a2b5093`), tesseract 5.3.4, poppler 24.02.0.
  - Command: the harness binary with `--warmup 1 --samples 3 --iterations 2` on the fixture
    directory, giving 6 calls per tool and fixture. Cell values are the median of 3 sample medians.
  - Scope and limits: 8 small fixtures, one run, CER over alphanumeric lowercase text only,
    subprocess RSS is parent-side. The scratch `Cargo.toml` used is in
    `webfold-bench/bench/results/ocr-vs-incumbents-2026-10-14.md`, which records the same
    conditions.
- **DoD:**
  1. The gates in `docs/PERFORMANCE.md` pass on the branch, measured with the same commands before
     and after.
  2. Throughput, latency and memory are reported for PDF text extraction against `pdftotext` on a
     corpus that includes large real-world PDFs, not only the 8 small fixtures. Following the
     publication protocol in `docs/PERFORMANCE.md` (check output quality before reporting speed),
     a timing comparison against `pdftotext` covers only files where both tools meet a recorded CER
     threshold (0.05 is the cut used for the page figures, stated and adjustable). Files where
     `pdftotext` is wrong or empty (rotated, scanned) are excluded from the speed ratio and
     reported separately. For scanned files the OCR path is compared against an equivalent OCR
     incumbent (tesseract), not against `pdftotext`.
  3. The harness runs from a clean checkout. Today it needs sibling checkouts and a developer-path
     patch, so the 2026-10-14 run used a scratch `Cargo.toml`.
- **Owner:** webfold-bench (harness), spbench (runner), superdocuments (system under test).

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

## G18. Native PDF parser hands born-digital files to OCR

- **Evidence, grade `measured`** (same run, machine, versions, command and limits as G16):
  the native parser reads 2 of 8 fixtures (invoice, rotated text) in about 0.1 ms. The other 6 fall
  to the OCR fallback at 1.0 to 2.6 s. Three of those are born-digital text that `pdftotext` reads in
  about 18 ms: `reportlab-ascii85.pdf` (an `[/ASCII85Decode /FlateDecode]` filter chain),
  `borderless-table.pdf` and `two-column.pdf`.
- **Residual accuracy gap, still open:** the OCR result for those three is CER 0.000, 0.000 and
  0.027, and for the mixed native-and-scanned fixture 0.119 (tesseract alone 0.098). So output is
  mostly right but not exact, and moving to the native parser must not make it worse. This entry
  is a latency gap and an accuracy requirement, not latency alone.
- **Withdrawn claim:** an earlier version of this entry said superdocuments failed on 5 PDFs with
  "no readable catalog" and returned empty text on 6. That came from calling
  `superdocuments::pdf::extract_file` directly, which skips the object-stream expansion webfold's CLI
  applies, and from scoring against poppler. A separate single-pass run of `webfold pdf` over a wider
  23-file corpus returned text for all 23 with tesseract installed (grade `measured`, one pass,
  text-returned only, not scored for accuracy).
- **Regression, confirmed from the code:** no ASCII85 decoder exists anywhere in the pinned tree.
  `git grep` finds none in transcode `f855e42` (whole tree) or in superdocuments `786e8bd` (`src/`).
  The 2026-09-27 report credited Transcode `d8dc8ea` with parsing ASCII85 natively, and that commit
  is not in the GitHub mirror (it cannot be fetched), so the earlier decoder is gone from what we
  pin. The only superdocuments reference to the fixture is a test that calls
  `extract_file_with_ocr`, so it passes through OCR and cannot fail on the native path. Whether the
  decoder was dropped in the mirror move or never reached the mirror cannot be settled without that
  commit.
- **Defect found on the way:** with tesseract missing, `webfold pdf` reports
  `pdf error reading "<file>": No such file or directory` for a file that exists. The OS error is
  the OCR fallback failing to start `tesseract`; the message blames the PDF.
- **DoD:**
  1. The native parser reads every born-digital fixture in the harness (ASCII85 chain, borderless
     table, two-column), so none of them reach OCR.
  2. Accuracy does not regress: for every harness fixture, CER is no worse than the value recorded
     on 2026-10-14, and for born-digital fixtures it is at most 0.05 (a cut we chose, stated here
     so it can be argued with). The mixed fixture has its own bound, at most 0.098.
  3. The harness reports a native-hit count per run, and a drop in it fails the gate.
  4. A missing OCR binary produces an error that names the binary, not the PDF.
  5. ASCII85 and ASCIIHex decoders exist in the codec crate (transcode) and are wired into the PDF
     parser. A native-path test, with OCR disabled, reads `reportlab-ascii85.pdf` and goes red if the
     filter is removed. The existing OCR-routed test does not count.
  6. The original `d8dc8ea` decoder is recovered from the internal history if it is available, and
     the new decoder is checked against it on the fixture.
- **Harness:** `spbench/webfold-structured/run.sh ocr --fixtures <superdocuments>/tests/fixtures
  --warmup 1 --samples 3 --iterations 2`; the native-hit count and per-fixture CER are in its JSON.
- **Performance gate:** median wall for a native hit stays at or under 1 ms (currently about
  0.1 ms), and the 5 MB document throughput gate in `AGENTS.md` pillar 5 still holds.
- **Formal:** the ASCII85 and ASCIIHex decoders are pure bounded byte transforms. Owed: Charon and
  Aeneas extraction with a Lean theorem that decoding inverts encoding and that output length is
  bounded by input length. Blocked on the apeiron extraction building (G15), so this line is OPEN.
- **Owner:** `Ptyktos/superdocuments` (`src/pdf/`), then the pin in webfold.

## G19. Single-page extraction precision (WCXB)

- **Evidence, grade `measured`:** webfold `md` on the Web Content eXtraction Benchmark (WCXB), scored
  with the benchmark's own `evaluate.py`. Before: development F1 0.779 (precision 0.721, recall
  0.927), held-out test F1 0.815 (0.743 / 0.968). After the trained block selection
  (`docs/WCXB-MAIN-SELECT.md`): held-out test F1 **0.861** (precision 0.834, recall 0.931); development
  5-fold cross-validated F1 0.812 (the in-sample dev figure, 0.835, is not evidence). Forum, product
  and collection pages remain the weak types (held-out F1 0.76, 0.75, 0.73). Conditions and the
  per-type table are in `webfold-bench/bench/wcxb/README.md`.
- **Error rates on the held-out test split** (block-level labels: a block is content when at least half
  its words are in the reference; word-weighted; default threshold 0.35): chrome words kept (false
  positive rate) 42.1%, content words dropped (false negative rate) 3.4%, word precision 90.5%, word
  recall 96.6%. The threshold trades them: 0.2 gives 57.2% / 1.1%, 0.5 gives 28.9% / 6.0%, 0.65 gives
  19.6% / 9.4%. By type, false negatives are highest on forums (14.3%) and collections (8.4%), false
  positives highest on services (63%) and documentation (61%). The default was fixed from
  development cross-validation before these were computed.
- **Scope limit:** WCXB has about one page per domain, so the cross-page template fold cannot engage.
  This is the single-page configuration, not the crawl configuration.
- **DoD:**
  1. Test F1 at least 0.833 (published Trafilatura): MET, 0.861. Not met: rs-trafilatura 0.893.
  2. Forum development F1 at least 0.585: not met on the cross-validated figure (0.55); held-out forum F1 is 0.764.
  3. No regression on the Firecrawl html-extractor fixtures, `tests/firecrawl_compat.rs`,
     `corpus_review`, `extraction_review`: MET (the default `to_blocks` path is unchanged).
  4. Recall at least 0.90: MET on test (0.931); dev cross-validated recall is 0.883, below the bar.
     The 0.35 default threshold was chosen for F1; `--precision` and `--all-blocks` exist.
  5. Test F1 at least 0.893 (rs-trafilatura): OPEN.
- **Harness:** `webfold-bench/bench/wcxb/`; training and export in `tools/main_select/`.
- **Performance:** selection costs about 1.7 ms/page over 1.9 ms/page in-process on the 1,497 dev
  pages (416 MB; 3.6 vs 1.9 ms), and removes 37% of output bytes. Process-level median `md` time on the
  harness is 6.1 ms (test) / 6.9 ms (dev), under the 10 ms gate. The 5 MB single-document gate has not
  been re-measured for this path: OPEN.
- **Formal:** the model is a bounded-depth tree walk over constant arrays. Rust and scikit-learn
  probabilities are bit-identical on 12,268 blocks. No Lean theorem yet (termination and bounded
  indexing are the obligations); blocked on G15.
- **Owner:** webfold (`src/html_extract/`).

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
    entry per page with every block that mentioned it. Membership is a Bloom filter in front of an
    exact hashtrinity `Table` confirmed by string, so a false positive never merges two URLs
    (tested with a deliberately saturated filter; the production filter measured below 2% against a
    1% target). The run prints the reconciliation (mentions per block, unique, duplicates) so a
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

- **Evidence, grade `tested`:** `tests/spa_nojs_review.rs` runs 28 fixture pages (Next, Nuxt 2 and 3,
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
  2. A live-corpus run reporting recovered, shell and wrong-content counts by framework: OPEN.
  3. Qwik/Solid/Marko payloads, and a reviewed decision on nested Next props: OPEN.
- **Formal:** none; the reader is a pure function of the bytes and a Lean model is owed (G15).
- **Owner:** webfold (`src/html_extract/`, `tests/spa_nojs_review.rs`).

## Order of work

1. G16 harness first, so every later change has a before and after number. G18 (PDF correctness) gates the speed comparison, so it comes first among the PDF items.
2. G15 toolchain, so the formal line of each DoD can be discharged.
3. G12 and G14, which are mechanical.
4. G5, G6, G8 and G10, which unblock compatibility.
5. G1, G2, G3 and G4, which are the largest and depend on measurement from G16.
6. G9 and G11, which need owner decisions or external runners before they can close.
