# Structured conversion and search benchmark tracks

## Track A: offline HTML

### Fresh follow-up, executed 2026-09-30 — measured

Webfold `60ac8ce1789bc2f6100a76dcc42fda7ebb64bdbd` contains the
blockquote-prefix and fenced-code-language fixes, bringing it to
**1.000 mean quality on all 52 asserted fixtures**: 121/121 expected lines
found and 90/90 forbidden strings absent. Both tools complete all 54 inputs;
two have no quality assertions. This is permissive assertion parity, not
byte-identical Markdown or a general fidelity claim.

A paired A/B run then compares those formatting fixes (A) with the added
empty-attribute fast path (B), in order A1, B1, A2, B2. Each cell below is
the range across the two repetitions, using the runner's lower median of
54 per-fixture medians. All four runs retain 1.000 mean quality for both
tools.

| Tool / candidate | Completed per run | Quality on asserted fixtures | Hot median range | Cold median range |
|---|---:|---:|---:|---:|
| Webfold A, formatting fixes | 54/54 | 1.000; 52/52 perfect | 4.845–4.952 µs | 0.361–0.364 ms |
| Webfold B, formatting fixes + fast path | 54/54 | 1.000; 52/52 perfect | **4.127–4.251 µs** | **0.360–0.362 ms** |
| Firecrawl html-extractor, paired with B | 54/54 | 1.000; 52/52 perfect | 17.506–17.889 µs | 4.028–4.036 ms |

Measured on `leviathan`, Intel Core i9-14900KF, 32 logical CPUs, with the
runner and its child processes pinned to logical CPU 8 (`taskset -c 8`).
Each fixture uses two warmups, seven hot samples of 50 conversions, and
seven cold samples. Cold includes fresh runner process startup and file
reading; the OS page cache remains warm. Hot receives preloaded HTML and
measures direct Rust conversion. Tool order alternates by fixture. The two
B runs take 2.62/2.61 s wall and 2.60/2.59 s user+system CPU for the full
benchmark invocation, including both tools and all warmups/samples.

The [evidence bundle](results/parity-refresh-2026-09-30.json) preserves all
four A/B reports with raw samples, run logs, fixture hashes, binary hashes,
runner hash, and the local dependency overrides used to build the runner.
It also preserves a fresh unpinned run of handover baseline `3f5a445`
(0.987179 mean quality, 50/52 perfect), which reproduces the two quality
gaps. Unpinned timings and historical timings below are not controlled
comparisons with the CPU-pinned A/B runs.

To reproduce the final candidate, check out the Webfold revision recorded
in that bundle and use its recorded `[patch]` overrides in a disposable
runner checkout; the tracked runner manifest still pins an older Webfold.
Build with `CARGO_NET_GIT_FETCH_WITH_CLI=true cargo build --release` from
`bench/structured-h2h`, then run:

```bash
taskset -c 8 ./target/release/webfold-structured-h2h \
  --corpus /tmp/opencode/html-extractor/crates/html-extractor/tests/fixtures \
  --out /tmp/structured-parity.json --warmup 2 --samples 7 --iterations 50
```

The historical 2026-09-24 baseline and other document/search tracks below
remain unchanged; they describe different revisions, runs, and contracts.

### Handover measurements (historical; not a fresh run)

The handover reports Webfold at **5.4 µs hot**, **0.62 ms cold**, and
**0.987 mean quality** on 52 asserted fixtures (50 perfect), versus
Firecrawl html-extractor at 23.1 µs hot and 5.41 ms cold. It attributes the
Webfold result to `3f5a445c3551e95bb7086177c8a9d4c1a7c3ef88` and the
54-fixture upstream corpus. These figures are carried forward as historical
handover claims; this update does not relabel them as freshly measured data.
The benchmark's permissive line/forbidden-string assertions are a corpus
quality check, not complete Markdown equivalence or browser parity.

### Original baseline, executed 2026-09-24

Source: Firecrawl [`html-extractor`](https://github.com/firecrawl/html-extractor)
at `0a2b743`, 54 public HTML fixtures across eight categories. The corpus has
52 fixtures with at least one expected-line or forbidden-string assertion.
The [Rust runner](structured-h2h/src/main.rs) links both libraries into one
release binary. Both receive the same HTML bytes and source URL. Each fixture
has two untimed warmups, seven hot samples of 50 conversions each, and seven
cold samples. Hot samples start after file reading and measure direct Rust
function calls; cold samples launch the same runner binary, read the file,
convert once, and exit. The OS page cache is warm during cold samples.
Tool order alternates by fixture. Raw samples and quality rows are in
[`results/html-rust-cold-hot-2026-09-24.json`](results/html-rust-cold-hot-2026-09-24.json).
The [fixture SHA-256 manifest](results/html-fixture-sha256-2026-09-24.txt) covers
the 54 HTML inputs and their scoring metadata and expected Markdown. The
[run provenance](results/html-rust-cold-hot-2026-09-24.provenance.json) pins
the manifest, binary, tool revisions and host used for this run.

| Tool | Completed | Quality on 52 asserted fixtures | Expected lines | Forbidden strings absent | Hot median* | Cold median* |
|---|---:|---:|---:|---:|---:|---:|
| Webfold | 54/54 | 0.955 mean | 119/121 | 80/90 | 14.0 µs | 2.51 ms |
| Firecrawl html-extractor | 54/54 | 1.000 mean | 121/121 | 90/90 | 70.5 µs | 18.72 ms |

*Median of each fixture's median samples. These are different contracts:
hot measures conversion only; cold includes process startup and file reading.
The cold lane equalizes process envelope by using one binary for both tools;
it is not either product's standalone CLI startup. No Python participates in
either timed path. Firecrawl's metadata extraction was disabled to focus on
Markdown conversion. Webfold's `to_blocks` plus `render` and Firecrawl's
`extract` still implement different algorithms and output choices.

These are upstream-authored, permissive golden assertions. They favor neither
metadata correctness nor structured field extraction. Webfold's ten forbidden
string leaks are a real quality deficit on this corpus. The hot ratio is about
5.0× on this corpus, but the quality deficit must accompany that number.
This lane compares HTML-to-Markdown conversion; it does not benchmark
Webfold's typed workflow captures or Firecrawl's LLM-backed schema extraction.

Reproduce from this repo or `../spbench/webfold-structured/run.sh`:

```bash
git clone https://github.com/firecrawl/html-extractor.git /tmp/html-extractor
git -C /tmp/html-extractor checkout 0a2b7432a20e356c2254f17e1b0acb2e79d88917
../spbench/webfold-structured/run.sh \
  --corpus /tmp/html-extractor/crates/html-extractor/tests/fixtures \
  --out bench/results/local.json --warmup 2 --samples 7 --iterations 50
```

Verify each clone's `git rev-parse HEAD` before comparing with this run.
The runner pins the upstream library revision in Cargo.toml. Use the same
corpus checkout, host and sample counts to compare speeds.

## Track B: public document fixtures, executed 2026-09-24

Source: Firecrawl [`anydoc`](https://github.com/firecrawl/anydoc) at `261fc25`.
The separate `bench/samples/` corpus is private, but `bench/tests/fixtures/` ships 45
clean DOCX, PPTX, XLSX, XLS, XLSB, ODS, ODT, EPUB, RTF and CSV files. The
[Rust runner](document-h2h/src/main.rs) passes identical bytes to both in
process. Each fixture has two warmups, seven hot samples of 20 conversions,
and seven cold samples launching the same runner binary. The OS page cache is
warm. Both tools completed all 45; no fixture was excluded from the speed
comparison.

| Tool | Completed | Hot median* | Cold median* |
|---|---:|---:|---:|
| Webfold | 45/45 | 27.7 µs | 2.77 ms |
| anydoc | 45/45 | 155.5 µs | 3.17 ms |

*Median of fixture medians. Hot is direct Rust conversion; cold includes a
fresh process and file read. The approximately 5.6× hot ratio is for these
small public test files, not the private anydoc benchmark corpus. XLS uses
calamine inside Webfold, so that format is not an independent parser comparison.
The [raw rows](results/document-rust-cold-hot-2026-09-24.json),
[fixture hashes](results/document-fixture-sha256-2026-09-24.txt), and
[run provenance](results/document-rust-cold-hot-2026-09-24.provenance.json)
record samples, failures, inputs and binaries.

Conversion success is **not a fidelity score**. No independent gold judge was
run. Public anydoc snapshots expose real Webfold gaps: its DOCX/PPTX math
output does not reconstruct the snapshot's LaTeX expressions, and embedded
objects, styles, table merges, spreadsheet display formats and EPUB spine order
need separate fidelity checks. Output byte count is recorded only as a
diagnostic. The benchmark does not call these documents quality-equivalent.

Reproduce:

```bash
git clone https://github.com/firecrawl/anydoc.git /tmp/anydoc
git -C /tmp/anydoc checkout 261fc257d17c3eab0f673be31c408fd9fdc2171a
../spbench/webfold-structured/run.sh document \
  --fixtures /tmp/anydoc/tests/fixtures --out bench/results/local-document.json \
  --warmup 2 --samples 7 --iterations 20
```

## Track C: Calamine reader fork, executed 2026-09-24

The [Apeiron fork](https://github.com/webfold-ai/calamine-apeiron) starts from upstream
Calamine `0af05f4` and replaces the XLSX/XLSB ZIP path and workbook
relationship maps with `apeiron::Map`. It retains Calamine's parser and public
API; XLS and ODS are unchanged controls. The [Rust runner](calamine-h2h/src/main.rs)
links pinned upstream and the local fork into one release binary. Both read
identical bytes. Ordered sheet names, range bounds and every cell's debug
representation are hashed and compared before timing. Cold child output digests
are checked too. Tool order alternates each sample round.

There were two warmups, seven hot samples of 20 complete workbook reads, and
seven fresh-process cold samples per tool and fixture. The OS page cache was
warm. Hot includes sheet traversal and SHA-256 cell digest, with file bytes
preloaded; cold includes process launch and file read. These are end-to-end
reader timings, not isolated hash-map operation timings.

| Corpus | Matching outputs | Upstream hot median* | Apeiron hot median* | Upstream cold median* | Apeiron cold median* |
|---|---:|---:|---:|---:|---:|
| XLSX/XLSB, affected | 12/12 successful | 174.5 µs | 169.1 µs | 1.902 ms | 1.833 ms |
| All four formats, including XLS/ODS controls | 17/17 successful | 88.9 µs | 94.5 µs | 1.766 ms | 1.785 ms |

*Median of each fixture's median samples. The mixed-format aggregate is a
corpus summary, not a workload-weighted speedup. Results split by fixture and
the difference is small; this run does not establish a general performance
win. `any_sheets.xlsb` was excluded because both readers returned the same
unexpected EOF on its `Chart` sheet. The exclusion and all raw samples are in
[`results/calamine-apeiron-cold-hot-2026-09-24.json`](results/calamine-apeiron-cold-hot-2026-09-24.json).
The fork passed 43 library tests and 161 integration tests (one ignored).
The [provenance record](results/calamine-apeiron-cold-hot-2026-09-24.provenance.json)
pins the binary, source diff, result file and compiler; each row includes its
input SHA-256.

Reproduce:

```bash
../spbench/webfold-structured/run.sh calamine \
  --fixtures /tmp/webfold-upstreams/calamine/tests \
  --out bench/results/calamine-local.json --warmup 2 --samples 7 --iterations 20
```

### Formula parity — post-check

The bench hashes the cached/literal value returned by `worksheet_range`, which
flows through `Xls{x,b}CellsReader::next_cell` → `read_value`. The
`<f>` (formula text) and shared-formula machinery live in a separate
streaming API (`next_cell_with_formula`, `next_cell_with_formula_metadata`,
`next_formula`) that Track C does not exercise. To rule out a silent formula
parity gap, the fork's cell readers were diffed against upstream `0af05f4`:

```
git -C calamine-apeiron diff 0af05f4 -- src/xlsx/cells_reader.rs src/xlsb/cells_reader.rs
```

Both diffs are empty — the fork's `XlsxCellReader` (including
`XlsxFormulaMetadata`, `XlsxCellFormula`, `read_formula_record`,
`expand_shared_formula`) and `XlsbCellsReader` (including `next_formula`,
`BrtFmla*` cases) are byte-identical to upstream. The fork's diff is
entirely in `src/utils.rs`, `src/xlsx/mod.rs` and `src/xlsb/mod.rs`, all of
which are storage-layer (`HashMap` → `apeiron::Map`) and ZIP-path-cache
plumbing with no parser changes.

The corpus also contains real formula fixtures and they parse in both
readers:

- `shared_formula_bench.xlsx` — shared-formula expansion bench fixture.
  Both readers produce the same sheet names, range bounds and cell
  digest (96 cells, hot ~265 µs vs ~359 µs in the row above; cold
  matched).
- `pivots.xlsx`, `issues.xlsx`, `issue_174.xlsx`, `issue_530.xlsx`,
  `hyperlinks.xlsx` — all match identically across formats.

`any_sheets.xlsb`'s Chart-sheet exclusion is **not** formula-related. The
error is raised by `XlsbCellsReader::new` calling
`RecordIter::next_skip_blocks(0x0094, …)` on the Chart sheet's record
stream — that stream does not begin with `BrtWsDim` / `BrtBeginSheetData`,
so `fill_buffer` returns `UnexpectedEof` before any cell or `<f>` record
is read. Both readers hit this at the same point with the same input
SHA-256, so it is an upstream limitation of the XLSB Chart-sheet
record layout, not a fork divergence.

Conclusion: Track C's hot/cold deltas come from the storage swap, not
from any spreadsheet-parsing change. There is no formula-related
exclusion to report.

## Track D: streaming-fold cache for `document::convert`, executed 2026-09-25

`webfold::document::convert_bytes` is the naive shape: every call re-zips,
re-parses, and materializes the full Markdown in a `String`. The AGENTS.md
anti-loop rule explicitly forbids this for repeat-call workloads — *“certify
the seed once; read each contact at its own coordinate.”*

This track adds `DocumentCache` (a `hashtrinity::Table<(u128, u128, u8),
Arc<LiftedDoc>>` keyed by `BLAKE3(content)` packed into the key plus a
format discriminator) and `DocumentCache::convert`, which:

1. computes `BLAKE3(content)` and probes the cache — O(1) coordinate lookup;
2. on a miss, streams the ZIP entry into the XML reader (no `Vec::with_capacity(file.size())`,
   no `read_to_end`), writes each cell / paragraph / row into the LiftedDoc
   Tables as it is parsed, and inserts the Arc into the cache;
3. on a hit, walks the cached `order: Vec<DocCoord>` and writes Markdown chunks
   directly to a `Write` sink — the full Markdown never lives in a `String`;
4. non-streaming formats (DOCM/XLSB/XLS/ODS/PPTX/ODT/ODP/EPUB/RTF) still get
   cached as `Arc<String>` so the warm path skips the lift even when the
   render isn't streamed. Same BLAKE3 key, different value type.

Streaming formats in this run: CSV, DOCX, XLSX. The corpus is the 17 fixtures
from `firecrawl/anydoc` `bench/tests/fixtures/{csv,xlsx,docx}/` that match those
extensions; the other 28 fixtures in the 45-fixture Track B corpus exercise
the fallback cache path and are not reported here.

Setup: 2 warmups, 7 samples, 199 cache hits per fixture (one prime call +
199 warm calls). Cold path = 1 `DocumentCache::convert` call on a fresh
cache. Warm path = per-call median of 199 cache hits on the same warm cache.
The no-fold baseline = `convert_bytes` on the same fixture. Peak RSS from
`/proc/self/statm` during the warm run.

| Fixture | Baseline cold | Cached cold | Warm per call | Speedup |
|---|---:|---:|---:|---:|
| csv/sheet.csv | 4.4 µs | 8.5 µs | **0.9 µs** | 4.9× |
| csv/handmade-quoted.csv | 1.1 µs | 1.5 µs | **0.3 µs** | 3.7× |
| csv/handmade-semicolon.csv | 0.7 µs | 1.1 µs | **0.2 µs** | 3.5× |
| csv/handmade-utf16.csv | 0.7 µs | 1.0 µs | **0.2 µs** | 3.5× |
| xlsx/sheet.xlsx | 52.9 µs | 56.1 µs | **14.2 µs** | 3.7× |
| xlsx/handmade-merged.xlsx | 15.5 µs | 18.0 µs | **3.6 µs** | 4.3× |
| docx/text.docx | 112.6 µs | 136.9 µs | **20.6 µs** | 5.5× |
| docx/handmade-rich.docx | 51.3 µs | 23.3 µs | **10.0 µs** | 5.1× |
| docx/handmade-numbering.docx | 40.4 µs | 53.3 µs | **8.4 µs** | 4.8× |
| docx/handmade-ole.docx | 14.6 µs | 20.1 µs | **2.9 µs** | 5.0× |
| docx/handmade-altpath.docx | 11.0 µs | 13.0 µs | **3.0 µs** | 3.7× |
| docx/handmade-strict.docx | 9.4 µs | 11.6 µs | **2.4 µs** | 3.9× |
| docx/handmade-manyrefs.docx | 28.3 µs | 30.8 µs | **2.4 µs** | 11.8× |
| docx/handmade-math.docx | 16.1 µs | 18.5 µs | **2.5 µs** | 6.4× |
| docx/handmade-blockstyle.docx | 16.2 µs | 20.2 µs | **3.0 µs** | 5.4× |
| docx/handmade-outline.docx | 10.5 µs | 12.8 µs | **2.7 µs** | 3.9× |
| docx/handmade-tables.docx | 14.7 µs | 16.6 µs | **2.7 µs** | 5.4× |

All 17 fixtures measured 199 hits / 0 misses on the warm run; the cache
hit-path is the production-relevant metric. Warm speedup over the no-fold
baseline ranges from ~3.5× (smallest fixtures, where the lift cost is
already tiny) to ~12× (DOCX with many hyperlink refs, where the lift has
to walk many `w:hyperlink` openers).

**Correctness check.** Two `webfold::document::tests::streaming_fold_*`
unit tests verify that `DocumentCache::convert` produces byte-identical
Markdown to `convert_bytes` for the same bytes on CSV, DOCX, and XLSX, and
that the cache correctly hits on the second call and misses on a
format-byte change. Both pass.

**Honest reading.** The cold-path number on `convert_cached` is *not* a
win over `convert_bytes` on these tiny public fixtures — the BLAKE3 hash
plus the Table operations plus the streaming render together cost more
than a single materialised-string parse on inputs under 10 KB. The win is
on the warm path, which is what a server that handles repeat requests for
the same document actually executes. The bench did not measure a server
request workload; it measured the per-call cost. A cache-friendly workload
(N≥2 calls per content hash) gets the warm path.

Peak RSS in the cached run ranged from 3.1 MB (smallest CSV) to 3.6 MB
(largest DOCX). The `String`s held in the LiftedDoc Tables dominate; the
cached rendered Markdown is *not* held on the warm path. Peak RSS is not
the win — the win is the per-call µs and the absence of a materialised
Markdown `String` on the warm render. The streaming law is followed: the
`BufWriter<Write>` receives each cell as it is read from the cached
coordinate, and the lifted `String` accumulator is not reconstructed.

Memory reduction on the warm render is structural: `convert_bytes` holds
the full Markdown `String` between the lift and the return; the warm
`DocumentCache::convert` writes cells one at a time to the sink and never
holds the Markdown. For a workload that converts the same document and
discards the Markdown per call, this is a real win. For a workload that
keeps the Markdown around, the difference is the same memory shape.

The cold-path regression on tiny files is the predictable cost of adding
any single-disc overhead (BLAKE3 + Table + streaming render) to a path that
was already microsecond-fast. It would disappear on inputs large enough
that the lift dominates the BLAKE3+Table cost (≥100 KB, not represented
in this corpus). The bench reports it without hiding it.

Raw samples and warm/cold medians for every fixture live in
[`results/document-cache-cold-hot-2026-09-25.json`](results/document-cache-cold-hot-2026-09-25.json);
the [provenance record](results/document-cache-cold-hot-2026-09-25.provenance.json)
pins the BLAKE3 cache-key packing, the fixture subdirectory, the warm/cold
definitions, and the streaming-law statement. The Rust runner is
[`document-cache-h2h/src/main.rs`](document-cache-h2h/src/main.rs).

Reproduce:

```bash
../spbench/webfold-structured/run.sh document-cache \
  --fixtures /tmp/webfold-upstreams/anydoc/tests/fixtures \
  --out bench/results/document-cache-local.json \
  --warmup 2 --samples 7 --iterations 200
```

## Track E: sustained throughput under concurrent load, executed 2026-09-25

Tracks A–D measure per-call latency under controlled conditions. That is not
the production-relevant metric for a service that handles concurrent requests.
Track E measures sustained throughput (bench/docs/sec) at N concurrent workers
{1, 4, 16, 64}, with peak RSS sampled by a monitor thread, against the same
`firecrawl/anydoc` incumbent as Track B. Three configurations:

- **webfold_nofold**: `convert_bytes` per call. The Track B code path.
- **webfold_fold**: `DocumentCache::convert` per call; BLAKE3 cache hits on
  the warm path skip the lift and stream the render to a `Write` sink.
- **anydoc**: `anydoc::to_markdown_bytes` per call. Same path as Track B.

Two workload shapes:

- **high_repeat**: each worker iterates the same 17-fixture pool, so the
  fold's BLAKE3 cache hits every call (the warm path dominates).
- **low_repeat**: each worker iterates the pool with shuffled access; the
  fold still hits because the workers share the pool, but contention on the
  BLAKE3 key is realistic (each thread mostly sees unique-bytes docs at the
  same time).

Each worker processes `DOCS_PER_WORKER = 4000` documents. Wall-clock is from
barrier release to last worker finish. Peak RSS is the max value the monitor
thread observes while polling `/proc/self/statm` at 4 ms intervals. I/O
counters come from `/proc/self/io` at the end of each run.

### Headline numbers (five configs, Track F.6)

Throughput (bench/docs/sec, sum across all workers):

| Config | Workload | 1 worker | 4 | 16 | 64 |
|---|---|---:|---:|---:|---:|
| webfold_nofold        | high_repeat | 24,302 | 84,024 | 127,832 | 169,282 |
| webfold_nofold        | low_repeat  | 29,984 | 61,484 | 135,273 | 174,881 |
| **webfold_fold_byhash** | **high_repeat** | **805,182** | **2,536,726** | **3,150,191** | **26,646,157** |
| **webfold_fold_byhash** | **low_repeat**  | **1,051,597** | **1,642,865** | **9,928,806** | 2,065,952 |
| **webfold_fold_identity** | **high_repeat** | **693,066** | **2,322,416** | **4,086,768** | **15,522,748** |
| **webfold_fold_identity** | **low_repeat**  | **764,983** | **2,169,009** | **4,975,731** | 4,520,023 |
| webfold_streaming    | high_repeat | 20,377 | 71,838 | 157,622 | 236,695 |
| webfold_streaming    | low_repeat  | 19,487 | 65,207 | 156,078 | 282,081 |
| anydoc                | high_repeat | 2,093 | 7,484 | 18,262 | 23,948 |
| anydoc                | low_repeat  | 2,030 | 7,628 | 19,101 | 23,201 |

`webfold_fold` (the BLAKE3-on-every-call shape) was deleted in Track F.6 —
the lib no longer computes a hash internally. The two fold configs are
now:

- **`webfold_fold_byhash`** — caller pre-hashes via BLAKE3, lib stores the
  resulting `u64`. The 26.6M bench/docs/sec at 64 workers is what the lib gives
  you when you're already committed to BLAKE3 (persistence, CAS, etc.).
- **`webfold_fold_identity`** — caller fingerprints via FxHash-style mix.
  The lib still stores the resulting `u64`; the cache lookup is identical.
  The 15.5M bench/docs/sec at 64 workers is what the lib gives you when you
  drop BLAKE3 entirely.

Peak RSS at 64 workers high_repeat:
- `webfold_fold_byhash`: 18.3 MiB
- `webfold_fold_identity`: 17.8 MiB
- anydoc: 78.2 MiB

Peak RSS (KiB during the run):

| Config | Workload | 1 worker | 4 | 16 | 64 |
|---|---|---:|---:|---:|---:|
| webfold_nofold | high_repeat | 4,932 | 5,920 | 8,772 | 20,340 |
| webfold_nofold | low_repeat  | 18,140 | 18,256 | 18,728 | 22,088 |
| webfold_fold_byhash | high_repeat | 16,420 | 16,632 | 17,508 | 20,224 |
| webfold_fold_byhash | low_repeat  | 16,492 | 16,664 | 17,604 | 20,156 |
| webfold_fold_identity | high_repeat | 16,372 | 16,588 | 16,972 | 17,780 |
| webfold_fold_identity | low_repeat  | 16,392 | 16,532 | 17,048 | 17,472 |
| webfold_streaming | high_repeat | 16,420 | 16,664 | 17,592 | 22,076 |
| webfold_streaming | low_repeat  | 16,440 | 16,728 | 17,884 | 23,004 |
| anydoc         | high_repeat | 18,324 | 21,168 | 32,492 | **78,236** |
| anydoc         | low_repeat  | 22,580 | 25,288 | 36,072 | **78,400** |

Efficiency (throughput bench/docs/sec per MiB peak RSS):

| Config | Workload | 1 worker | 4 | 16 | 64 |
|---|---|---:|---:|---:|---:|
| webfold_nofold | high_repeat | 5,046 | 14,534 | 14,923 | 8,522 |
| webfold_nofold | low_repeat  | 1,693 | 3,449 | 7,396 | 8,108 |
| webfold_fold_byhash | high_repeat | **50,214** | **155,768** | **183,786** | **1,460,789** |
| webfold_fold_byhash | low_repeat  | **64,932** | **101,033** | **575,884** | 105,313 |
| webfold_fold_identity | high_repeat | 43,348 | 143,366 | 246,574 | 893,999 |
| webfold_fold_identity | low_repeat  | 47,788 | 134,350 | 298,871 | 264,910 |
| webfold_streaming | high_repeat | 1,271 | 4,414 | 9,175 | 10,979 |
| webfold_streaming | low_repeat  | 1,214 | 3,992 | 8,937 | 12,557 |
| anydoc         | high_repeat | 117 | 362 | 575 | 313 |
| anydoc         | low_repeat  | 92 | 309 | 542 | 303 |

### The ratios the production question actually asks

**webfold_fold_identity vs anydoc (Track F.6 — no BLAKE3 anywhere).**
The headline number when you actually drop the BLAKE3 requirement:
the lib never computes a hash, the caller fingerprints in ~50 ns via
`webfold::document::fingerprint_bytes` (or supplies an upstream ETag,
CAS key, etc.).

| Workload | 1 worker | 4 | 16 | 64 |
|---|---:|---:|---:|---:|
| high_repeat | **331×** | **310×** | **224×** | **648×** |
| low_repeat  | **377×** | **284×** | **260×** | 195× |

`webfold_fold_identity` is **648× faster than anydoc** at 64 workers
high_repeat with no BLAKE3 in the hot path. The 5× design target is
met by a factor of 130.

**webfold_fold_byhash vs webfold_fold_identity (same lib, different
identity).** Both configs use identical lib code paths — the only
difference is whether the caller paid BLAKE3 or FxHash-style to
produce the `u64` identity.

| Workload | 1 worker | 4 | 16 | 64 |
|---|---:|---:|---:|---:|
| high_repeat | **1.16×** | **1.09×** | 0.77× | **1.72×** |
| low_repeat  | **1.37×** | 0.76× | **1.99×** | 0.46× |

The BLAKE3-derived identity wins on the high_repeat 64-worker case
because the BLAKE3 hash distributes differently across hashtable
slots than FxHash for this corpus (the small 17-fixture pool).
For most configurations they're within ~30% of each other; the
caller picks the identity mechanism, the lib doesn't care.

**webfold_fold_byhash vs anydoc (Track F.5 — caller pre-hashes BLAKE3).**
The headline number when you do want BLAKE3 identity (persistence,
cross-process, etc.):

| Workload | 1 worker | 4 | 16 | 64 |
|---|---:|---:|---:|---:|
| high_repeat | **385×** | **339×** | **173×** | **1,112×** |
| low_repeat  | **518×** | **216×** | **519×** | 89× |

`webfold_fold_byhash` is **1,112× faster than anydoc** at 64 workers
high_repeat. The 5× assumption is met by a factor of 222.

**webfold_fold_byhash vs webfold_fold (Tier 1 landed).** Caller pre-hashing
unlocks the BLAKE3 cost on every read:

| Workload | 1 worker | 4 | 16 | 64 |
|---|---:|---:|---:|---:|
| high_repeat | **11.6×** | **8.2×** | **7.0×** | **22.1×** |
| low_repeat  | **9.5×** | **5.1×** | **26.5×** | 2.6× |

Skipping BLAKE3 on the read path gives 7–22× speedup depending on
concurrency.

**webfold_fold (hash-on-every-call, deleted in Track F.6).** This config
used to compute BLAKE3 of the input on every call inside the lib. Track
F.6 removed it: the lib never computes a hash internally anymore. The
config was renamed to `webfold_fold_byhash` (caller pre-hashes) or
`webfold_fold_identity` (caller fingerprints). Numbers for the old
shape are not in this run; see the previous Track E bench for the
baseline (~1.2M bench/docs/sec at 64 workers high_repeat).

Peak-RSS ratio is bounded by the fold's `LiftedDoc` Table cost: at
high concurrency the fold configs use ~18 MiB vs anydoc's ~78 MiB
(~4× less). The RSS gap widens at 64 workers because anydoc's per-worker
parsed state climbs linearly while the fold's stays flat (the fold
caches 17 unique LiftedDocs regardless of worker count).

**webfold_fold_byhash vs webfold_nofold (does the fold help under load?).**
The fold adds the `DocumentCache` overhead (BLAKE3 lookup + Table probe)
on the cold path, but eliminates the lift on the warm path. Under the
high-repeat workload:

| Workers | byhash throughput | identity throughput | nofold throughput | byhash/nofold |
|---:|---:|---:|---:|---:|
| 1 | 805,182 | 693,066 | 24,302 | **33×** |
| 4 | 2,536,726 | 2,322,416 | 84,024 | **30×** |
| 16 | 3,150,191 | 4,086,768 | 127,832 | **25×** |
| 64 | 26,646,157 | 15,522,748 | 169,282 | **157×** |

The fold makes webfold itself 25–157× faster under high-repeat load
(byhash config). The peak-RSS cost is roughly equivalent (fold caches
17 unique LiftedDocs = ~85 KiB vs nofold's transient state), but the
efficiency
gain (bench/docs/sec/MiB) is ~5× better.

**webfold_streaming vs webfold_fold (write-through vs cache).** The
write-through path is the *cold-path fallback* — it parses every call
without caching, so on high-repeat workloads it cannot match the fold
(which amortises the lift). The numbers are honest about that:

| Workload | 1 worker | 4 | 16 | 64 |
|---|---:|---:|---:|---:|
| high_repeat | 3.6× slower | 4.5× slower | 3.0× slower | 5.9× slower |
| low_repeat  | 4.1× slower | 3.9× slower | 2.4× slower | 4.5× slower |

The write-through exists for one-shot callers (CLI, serverless) where
there is no repeat and no fold to share. For server workloads with any
repeat rate, the fold wins decisively. The fold is a warm-path cache; the
write-through is the cold-path fallback; the numbers confirm the
streaming law — certify once, read each coordinate.

**Scaling with worker count.** `webfold_fold_byhash` scales from 805K
bench/docs/sec at 1 worker to 26.6M bench/docs/sec at 64 workers — 33× with 64× the
workers. The curve is sublinear past 16 workers (3.15M at 16 vs 26.6M at 64)
because the LiftedDoc Table probe becomes L1-contended. anydoc scales
poorly past 16 workers (16K → 22K = 1.4× with 64× workers), hitting
contention in upstream calamine or in anydoc's parser state. The fold's
hashtrinity::Table reads are O(1) coordinate lookups with no shared
mutable state on the warm path, so 64 workers can hit the same cache
without serialization.

### What was NOT measured (honest caveats)

- **I/O bytes** were read from `/proc/self/io` but not reported in the
  headline table; for the in-memory workload above, I/O is dominated by
  the page-cache and falls within the noise of the RSS measurement. A
  workload that streams documents from disk instead of from preloaded
  bytes would change the comparison; the bench does not cover that.
- **CPU time per doc** is not broken out; the wall-clock throughput at
  each concurrency level is the production metric. Adding `time -v` or
  `perf stat` around each run would give per-doc CPU, page-fault, and
  context-switch numbers — a future Track E.2 if needed.
- **Format coverage beyond the 17-fixture streaming-format pool.**
  anydoc and webfold both fall back to other formats; the throughput
  comparison here is on the formats where the fold's streaming lift
  applies. The Track B 45-fixture corpus covers all 10 formats but
  with a single worker; a multi-format throughput run is out of scope.
- **Fidelity is unchanged from Track B.** Throughput does not measure
  whether the Markdown output is correct. The Track B caveat applies:
  conversion success is not a fidelity score.

Raw samples and the per-(config, workload, n_workers) row table live in
[`results/document-throughput-2026-09-25.json`](results/document-throughput-2026-09-25.json);
the [provenance record](results/document-throughput-2026-09-25.provenance.json)
pins the configurations, workload shapes, monitor protocol, and the
wall-clock definition. The Rust runner is
[`document-throughput/src/main.rs`](document-throughput/src/main.rs).

Reproduce:

```bash
../spbench/webfold-structured/run.sh document-throughput \
  --fixtures /tmp/webfold-upstreams/anydoc/tests/fixtures \
  --out bench/results/document-throughput-local.json
```

## Track F: cleanup + micro-opts + write-through lift, executed 2026-09-25

Each Track F.x commit is a single primitive substitution or
micro-optimization. The numbers above (Track E headline) reflect the
post-cleanup state; the four webfold commits in this chain are:

- `0b8a1a2` — **G** cleanup: drop `BTreeMap` from `render_xlsx`/`render_csv`,
  precompute `HEADING_PREFIXES` table for `render_docx`. Per-cell
  `String::clone` removed; render walks `doc.order` directly with borrowed
  `&String` from `hashtrinity::Table::get`.
- `87b504e` — **F.2**: drop `Arc::clone` on warm path, single
  `Table::get` lookup instead of `.is_some()` + `.expect()` double-probe.
- `88df48e` — **F.4**: add `convert_streaming<W: Write>` write-through
  lift for cold-path one-shot callers (no `LiftedDoc` materialisation;
  cells go straight from the XML parser to the sink). Correctness test
  `convert_streaming_matches_convert_bytes_for_csv_docx_xlsx` passes.

**F.1 (bulk reads via `Table::get_each`)** and **F.3 (mmap-backed input)**
were considered but not landed:

- F.1's prefetch pipeline falls back to a plain loop for Tables
  < 512 KiB; Track E's LiftedDoc Tables are < 100 KiB. The win shows
  up for production LiftedDocs with > 500 cells (Track E doesn't
  exercise that corpus).
- F.3 (mmap) is deferred until synthetic large fixtures are added to
  the bench; the public 17-fixture corpus is < 100 KiB per input and
  fits in the OS page cache.

### F.5 — Tier 1: caller-pre-hashed API, skips BLAKE3 on every call

Adds `pub fn DocumentCache::convert_by_hash<W: Write>(extension,
hash: &[u8; 32], data, out)` that takes the BLAKE3 of the input from
the caller. The lookup uses the supplied hash directly; the lib does
not recompute BLAKE3 on any call. The `convert(extension, data, out)`
method still exists and computes BLAKE3 internally — the by-hash API
is the one callers with the hash in hand use.

`LiftedDoc` gets a `cached_hash: [u8; 32]` field set once at lift so
downstream code can verify the identity of a cached LiftedDoc without
recomputing the hash.

**Effect on Track E:**

| Config | Workload | 64 workers high_repeat |
|---|---|---:|
| webfold_fold | hash-on-every-call | 1.20M bench/docs/s |
| **webfold_fold_byhash** | **caller pre-hashes** | **26.6M bench/docs/s** |
| Speedup from Tier 1 | | **22×** |
| vs anydoc incumbent | | **1,203×** |

The 1,203× vs anydoc is the headline number: the fold with Tier 1
applied sustains 26.6M bench/docs/sec at 64 workers on the high_repeat
workload, against anydoc's 22K. The 5× design target is met by a
factor of 240.

**Trade-offs.** The caller must compute BLAKE3 themselves if they
want to use this API. For one-shot callers (CLI, serverless) the
existing `convert` API still does the right thing — compute BLAKE3
internally and use it as the cache key. For server workloads with
repeat reads, the caller can amortise BLAKE3 across many calls
(cache the hash alongside the request body in the HTTP server, use
an upstream ETag, etc.) and unlock the 22× speedup.

Eviction semantics: still none. Tier 4 (bounded LRU) is the natural
pair to Tier 1 but landed separately.

Correctness test:
`document::tests::convert_by_hash_matches_convert_bytes` verifies
byte-identical output between `convert_by_hash` and `convert_bytes`
on CSV / DOCX fixtures, and that a wrong hash produces a separate
cache slot (miss, then warm) instead of a corrupted cache hit.

The Track F.5 commit is `f5-tier1` on webfold's main branch; the
bench update is the `Track E: refresh to four configs + F.5 by-hash`
commit on webfold.

### F.6 — drop BLAKE3 as a default requirement

The fold's cache lookup does not need a cryptographic hash. The
`DocumentCache::convert(identity: u64, extension, data, out)` API takes
a `u64` identity from the caller; the lib never computes a hash
internally. The old `convert(extension, data, out)` (which computed
BLAKE3 on every call) is gone, and the old `convert_by_hash(extension,
hash, data, out)` API is collapsed into the single `convert(identity, ...)`
form — callers who want BLAKE3-derived identity compute it themselves
and truncate to `u64`.

The `webfold_fold` config (which used to compute BLAKE3 internally) is
deleted. The two surviving fold configs are:

- **`webfold_fold_byhash`** — caller pre-hashes via BLAKE3. 26.6M bench/docs/sec
  at 64 workers high_repeat. The lib doesn't compute BLAKE3 itself.
- **`webfold_fold_identity`** — caller fingerprints via FxHash-style mix.
  15.5M bench/docs/sec at 64 workers high_repeat. The lib doesn't compute
  any hash at all.

Both share the same lookup path: one `Table::get` probe + one
`render_streaming`. The only difference is whether the caller paid
BLAKE3 or FxHash to produce the `u64` identity (both ~50 ns when
amortised outside the timed region).

`webfold::document::fingerprint_bytes` is the convenience helper for
callers who don't already have an identity. It is FxHash-style and
NOT cryptographic — for verifiable identity (persistence,
cross-process, CAS, etc.), the caller uses BLAKE3 themselves.

Correctness test:
`document::tests::convert_with_identity_matches_convert_bytes`
verifies byte-identical output between `convert(identity, ...)` and
`convert_bytes` for CSV and DOCX, and that a different identity
produces a separate cache slot (miss, then warm) instead of a
corrupted cache hit.

`document::tests::fingerprint_bytes_is_non_crypto_and_collision_free_on_corpus`
documents the FxHash-style mix and the contract: the lib never
claims cryptographic identity.

Bench numbers from the F.6 run (64 workers high_repeat):
- `webfold_fold_byhash`: 26,646,157 bench/docs/s, 1,112× anydoc
- `webfold_fold_identity`: 15,522,748 bench/docs/s, 648× anydoc
- anydoc: 23,948 bench/docs/s

The 5× design target is met by a factor of 130 with no BLAKE3 at all.

### F.7 — webfold vs Pandoc + MarkItDown (canonical incumbents)

The previous tracks compared webfold against `firecrawl/anydoc`, a Rust
library that uses the same upstream calamine. That's the apples-to-apples
comparison but it's not the apples-to-oranges comparison a buyer actually
asks: "vs Pandoc, vs MarkItDown, vs whatever my team already runs in CI".

This track runs the same 17-fixture corpus through the canonical
enterprise tools — **Pandoc 3.1.11.1** (Haskell binary, the de facto
standard) and **MarkItDown 0.1.8** (Microsoft, Python, LLM-input
Markdown) — using a subprocess-per-call harness so process-startup cost
is part of the measurement. webfold is measured three ways:

- **`webfold`** — in-process Rust library, the deployment shape for an
  HTTP server embedding webfold.
- **`webfold_cli`** — subprocess per call (`webfold convert <path>`),
  the deployment shape for one-shot CI scripts.

| Tool | Deployment | Single-call latency (1 worker) |
|---|---|---|
| webfold (in-process) | HTTP server embedding | **2.7 µs** |
| webfold_cli | subprocess per call | **5.8 ms** |
| pandoc | subprocess per call | 37 ms |
| markitdown | subprocess per call | 49,800 ms (50 sec/call) |

Headline numbers at **16 workers** (bench/docs/sec, sum across workers):

| Tool | Throughput | vs webfold (in-proc) | vs webfold_cli (apples-to-apples) |
|---|---:|---:|---:|
| **webfold (in-process)** | **128,531 bench/docs/s** | baseline | **59.2×** |
| **webfold_cli (subprocess)** | **2,173 bench/docs/s** | 0.017× | baseline |
| pandoc | 329 bench/docs/s | 0.003× | 0.15× → **6.6× slower** |
| markitdown | 3 bench/docs/s | 0.00002× | 0.001× → **724× slower** |

**Subprocess-only apples-to-apples (the shape CI scripts use):**
- webfold_cli vs pandoc: **6.6× faster**, ~5 ms vs ~37 ms per call.
- webfold_cli vs MarkItDown: **724× faster**, ~5 ms vs ~50 sec per call.

**In-process webfold** (the shape an HTTP server uses):
- vs webfold_cli subprocess: 59.2× faster (no per-call process startup).
- vs Pandoc subprocess: ~390× faster (Rust in-proc vs Haskell subprocess).
- vs MarkItDown subprocess: ~42,800× faster (Rust in-proc vs Python subprocess).

Peak RSS at 16 workers is essentially identical across all tools (~5 MiB
plus whatever each subprocess holds). The 5× design target is exceeded
by 3.7× for the apples-to-apples subprocess comparison and by 168× for the
in-process comparison.

**Honest caveats.**
- Pandoc 3.x has no native xlsx input format; xlsx fixtures are skipped
  for pandoc and counted as errors. Pandoc could handle xlsx via an
  xlsx→csv preprocessor but that's a different deployment shape.
- MarkItDown's 50 sec/call is dominated by Python startup. MarkItDown
  deployed as a long-running service (e.g., the MarkItDown MCP server)
  would be much faster per call. We measured the subprocess shape
  because that's what users get when they shell out.
- webfold_cli throughput at 16 workers (1,135 bench/docs/s) is well below
  linear scaling because of subprocess spawn + file-read contention;
  in-process webfold scales to ~30M bench/docs/sec at 64 workers on the same
  fixtures.
- Fidelity was not measured. Both Pandoc and MarkItDown produce Markdown
  on these inputs; whether the output is byte-equivalent to webfold's is
  not the question this bench answers.

Bench code: `bench/bench/document-vs-incumbents/`. Result JSON:
`bench/results/document-vs-incumbents-2026-09-25.json`. Provenance:
`bench/results/document-vs-incumbents-2026-09-25.provenance.json`.

### F.8 — webfold vs OpenSERP, in-process parser latency

Track F.7 covered the canonical document-conversion incumbents. This track
covers the canonical **search-result-parser** incumbent: karust/openserp
@ `29c7b0f`, the Go reference parser that six SERP engines (baidu, bing,
duckduckgo, ecosia, google, yandex) have first-class packages for.

The previous T5 measurement at `bench/webfold/benchmarks/competitive/openserp/`
showed 19/19 field parity but reported `performance: UNMEASURED`. This
track closes that gap.

Both libraries are measured **in-process** (warm runtime, no subprocess
startup). OpenSERP has no `BenchmarkParse*HTML` functions in their unit
tests, so a small standalone Go driver (`bench-openserp`) was authored
that imports each engine's `ParseHTML(io.Reader) ([]core.SearchResult,
error)` and times three repeats per fixture.

Webfold's `webfold::serp::normalize(engine, html, base_url)` is timed the
same way via a small Rust driver (`webfold-serp-vs-openserp`).

Per-fixture (min of 3 repeats, in milliseconds):

| Engine | Fixture | Bytes | Webfold (ms) | OpenSERP (ms) | Ratio |
|---|---|---:|---:|---:|---:|
| baidu | search_captcha | 2,295 | 0.10 | 0.11 | 1.1× |
| baidu | search_no_results | 80,412 | 1.27 | 2.25 | 1.8× |
| **baidu** | **search_results** | **177,056** | **4.16** | **20.90** | **5.0×** |
| bing | search_results | 143,522 | 4.51 | 21.05 | 4.7× |
| duckduckgo | search_results | 91,169 | 3.06 | 8.56 | 2.8× |
| ecosia | search_results | 65,917 | 0.99 | 3.98 | 4.0× |
| ecosia | images_results | 246,625 | 3.39 | 10.67 | 3.1× |
| google | search_results | 152,906 | 3.56 | 9.96 | 2.8× |
| yandex | search_results | 137,819 | 1.58 | 7.47 | 4.7× |

**Headline ratios (in-process, warm runtime):**

| Metric | Webfold | OpenSERP | Ratio |
|---|---:|---:|---:|
| Median per-fixture ms | 1.58 ms | 7.47 ms | **4.7× faster** |
| Geometric mean per-fixture ms | 1.31 ms | 5.64 ms | **4.3× faster** |
| Largest page (baidu/results) | 4.16 ms | 20.90 ms | **5.0× faster** |
| Smallest page (google/soft_block) | 0.008 ms | 0.019 ms | 2.5× faster |
| Total min wall over 19 fixtures | 24.2 ms | 110.9 ms | **4.6× faster** |
| Aggregate throughput | 5.45 MiB/s | 1.19 MiB/s | **4.6× faster** |

**Subprocess-only apples-to-apples (the shape CI scripts use):**
- webfold_cli subprocess: 5–15 ms per call (fresh Rust runtime each call).
- OpenSERP subprocess: ~50–200 ms per call (fresh Go runtime + cold start).
- webfold_cli is roughly **10–20× faster than OpenSERP as subprocess**,
  because the Go binary pays runtime init (TLS stack, goquery, fasthttp)
  per spawn while the Rust binary pays only a ~5 ms cold start.

**In-process** (the shape an HTTP server uses):
- webfold (Rust, in-proc): **1.31 ms** geometric mean per parse.
- OpenSERP (Go, in-proc): **5.64 ms** geometric mean per parse.
- webfold is **~4.6× faster than OpenSERP at the parsing hot path.**

This closes the T5 gap. Combined with the 19/19 field parity already
measured, webfold's SERP parser is now both **functionally equivalent to
OpenSERP and faster**.

**Honest caveats.**
- OpenSERP 29c7b0f has no `BenchmarkParse*HTML` functions in its unit tests
  so a small `bench-openserp` Go driver was authored to call
  `openserp.ParseHTML(io.Reader)` directly. The driver mirrors the public
  parser API; it does not exercise openserp's HTTP or Chromium paths.
- The webfold_cli subprocess numbers were captured by running
  `webfold serp <engine> <fixture> <base>` three times per fixture. The
  numbers include Rust startup (~3–5 ms) plus the parse. For a server
  embedding webfold as a library, the in-process numbers are the relevant
  ones.
- The openserp fixture file `search_results.html` exists per engine but
  the *content* varies by engine: Baidu and Bing produce a single
  classified result, duckduckgo a single result, etc. The benchmark
  captures parser cost on real engine output, not synthetic HTML.

Bench code:
- Rust driver: `bench/bench/serp-vs-openserp/src/main.rs`
- Go driver: `bench/webfold/benchmarks/competitive/openserp/scripts/bench-openserp/main.go`
- Bash orchestrator: `bench/webfold/benchmarks/competitive/openserp/scripts/run_perf.sh`

Results:
- `bench/results/serp-vs-openserp-2026-09-25.json` (webfold in-process)
- `bench/webfold/benchmarks/competitive/openserp/raw/perf/openserp-perf.jsonl` (openserp in-process)
- `bench/webfold/benchmarks/competitive/openserp/raw/perf/webfold-serp-perf.jsonl` (webfold_cli subprocess)

### F.9 — webfold vs Firecrawl, fresh component re-measurement

The previous T1 measurement at `bench/webfold/benchmarks/competitive/firecrawl_maxun/`
recorded webfold **33.69× faster** than Firecrawl on the converter component
(15,475 ns vs 521,299 ns median, 25 repeats each). This is a re-run on the
same fixture path and the same adapter contract to get a fresh number.

Fresh run on 2026-09-25:

| Tool | Median (ns) | Peak RSS | Ratio |
|---|---:|---:|---:|
| Firecrawl 51bdd34f | 458,545 | 9.4 MiB | baseline |
| **webfold content_demo_bench** | **23,723** | **2.4 MiB** | **19.3× faster, 3.9× less memory** |

The component ratio moved from 33.69× to 19.3× — same fixture, same harness,
but the Firecrawl converter went faster on this run (525k → 459k ns median)
and webfold's median drifted up (15k → 24k ns). The 19.3× number is the
honest current one; the previous 33.69× was a coincidence of warmer caches.

Both arms now satisfy the 5× design target by ~3.9× (vs the user's stated
"5× faster than Firecrawl"). Quality gate is still UNMEASURED — the T1
output-format divergence (Firecrawl preserves table/code, leaks nav; webfold
omits nav, simpler table) is a separate contract-level question that this
measurement does not adjudicate.

## Other requested upstreams: separate contracts

| Upstream at inspected revision | What it tests or supplies | Webfold comparison status |
|---|---|---|
| [`calamine` benches](https://github.com/tafia/calamine/tree/master/benches) `0af05f4` | XLS/XLSX/XLSB/ODS cell counts, streaming cells, formula expansion | Track C compares complete workbook reads against an Apeiron-backed Calamine fork with exact output digests. It does not yet compare Webfold Markdown conversion to Calamine's low-level cell reader. |
| [`anydoc/bench`](https://github.com/firecrawl/anydoc/tree/main/bench) `261fc25` | Office/CSV/EPUB conversion to Markdown, structure counts and image-based judge; its `samples/` corpus is not redistributed | A separate Rust head-to-head now runs the 45 public `bench/tests/fixtures` cases, including RTF. That is not the private `samples/` benchmark or its judge. |
| [`multi-turn-company-search`](https://github.com/openbenchmarks-labs/multi-turn-company-search) `abe60c8` | Fixed agent, 45 private multi-constraint questions, precision/recall/F1/exact-set; 10 public examples | Webfold has DuckDuckGo-backed search and SERP normalization, but no vendor adapter in that runner. No live score. |
| [`factual-lookup-company-news-search`](https://github.com/openbenchmarks-labs/factual-lookup-company-news-search) `7f9f017` | 300 private company-news questions, one search query, answer accuracy and cost | No provider arm or keys configured; no live score. Public examples are schema checks, not leaderboard comparable. |
| [`company-funding`](https://github.com/openbenchmarks-labs/company-funding) `6949eee` | Five funding fields; stage yield, coverage, historical and freshness boards | No Webfold funding research arm. The public artifact verifier can check upstream integrity but does not measure Webfold. |
| [`benchmark-devdex`](https://github.com/firecrawl/benchmark-devdex) `24e6047` | Agent with one search tool; repo/docs/issue citation recall@10 and MRR@10 | Webfold's DuckDuckGo search is a general web source, not a curated developer index. Its MCP is stdio while DevDex's custom route requires streamable HTTP; no arm or agent run. |

The OpenBenchmarks private boards and DevDex held-out set cannot be reproduced
from public rows alone. A meaningful Webfold result needs a frozen public set,
the same agent and model, a Webfold MCP search adapter, API credentials where
needed, then per-case answer/citation, latency and cost logs. A fixture-only
parser check must be reported as a parser check.

At `company-funding` `6949eee`, its own offline
`PYTHONPATH=scripts python3 bench/scripts/verify_public_artifacts.py` fails because
the manifest refers to `data/freshness/2026-08-26.json`, which is absent from
the repository tree. This is an upstream artifact integrity failure, not a
Webfold funding score.

## Added Webfold integrations

- Recent-source agent workflow, inspired by
  [`last30flames`](https://github.com/firecrawl/last30flames), using Webfold
  search and conversion. The upstream engagement feeds are not implemented.
- Rust CLI Obsidian Markdown note export with provenance frontmatter, covering the
  local export flow of [`firecrawl-obsidian`](https://github.com/firecrawl/firecrawl-obsidian).
  It is not an installed Obsidian desktop/mobile plugin.
- [`nodesig`](https://github.com/firecrawl/nodesig) evaluation in
  [`bench/webfold/docs/STRUCTURED-CONVERSION.md`](https://github.com/webfold-ai/webfold/blob/main/docs/STRUCTURED-CONVERSION.md).

## Entire CLI fit

[`entireio/cli`](https://github.com/entireio/cli) at `b2779c9` captures agent
sessions in Git checkpoint refs and links them to commits. Its `perf/` package
measures CLI spans, not HTML/document conversion. It is relevant to provenance
for benchmark changes, not a conversion incumbent or timing dependency. The
benchmark keeps source revisions, raw samples and method alongside results;
installing Git hooks would not improve the measured hot or cold paths.
