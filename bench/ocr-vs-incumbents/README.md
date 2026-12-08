# OCR vs incumbents testbench

Five-way quality / latency / RSS comparison for PDF-to-text paths, on identical
fixtures with the same harness. Reports three columns side by side, as
`ocr-quality-latency-scope.md` calls for:

| Column | Where it comes from |
|---|---|
| Quality (CER against `<fixture>.expected.txt`) | alphanumeric-lowercase Levenshtein / reference length; normalized the same way the existing `tesseract_fallback_handles_raster_and_unsupported_filter_pdfs` test in `superdocuments` normalizes |
| Latency (wall-clock seconds per call) | `Instant::now()` around each conversion; median over `samples` runs, each run doing `iterations` back-to-back calls |
| RSS (KiB) | 4 ms `/proc/self/status` poll loop, max-seen |

Tools compared:

| Tool | Subprocess? | Purpose |
|---|---|---|
| `superdocuments_native` | no | in-process native PDF text only (no OCR) |
| `superdocuments_ocr` | no | in-process native + Poppler + Tesseract fallback (`extract_file_with_ocr_options`) |
| `tesseract_direct` | yes | `pdftoppm` + `tesseract` per page, isolated from the lib |
| `pandoc` | yes | `pandoc -f pdf -t markdown` (Pandoc cannot read PDF; recorded as error_count, see [LIMITATIONS](#limitations)) |
| `markitdown` | yes | `markitdown <pdf>` (Microsoft's LLM-input Markdown tool) |

## Layout

```
bench/ocr-vs-incumbents/
├── Cargo.toml
├── README.md           ← this file
└── src/main.rs

superdocuments/src/graph.rs  ← DocumentGraph schema + JSON projection (the
                                substrate for the inspector's per-region
                                provenance ask; consumed via `graph_json` on
                                every superdocuments-native / superdocuments-ocr
                                row)
superdocuments/tests/fixtures/make_adversarial.py  ← regen the adversarial set
```

## What this measures

Three columns per (tool, fixture), as the OCR Quality–Latency Frontier calls for:

| Column | Source |
|---|---|
| Quality (CER against `<fixture>.expected.txt`) | alphanumeric-lowercase Levenshtein / reference length |
| Latency (wall-clock seconds per call) | median over `samples` sample medians, each running `iterations` conversions back-to-back |
| RSS (KiB) | 4 ms `/proc/self/status` poll, max-seen |

Plus, for `superdocuments_ocr`:

| Stage | Source |
|---|---|
| `render_seconds` | `pdftoppm` wall time, summed across pages |
| `recognize_seconds` | per-page `tesseract` wall time, summed |
| `request_seconds` | total observer-reported request time |

And for `superdocuments_native` and `superdocuments_ocr`:

| Output | Source |
|---|---|
| `graph_json` | `superdocuments::graph::DocumentGraph` JSON — `pages → regions → spans` with `bbox`, `source`, `model`, `dpi`, `psm`, `languages` |

Tools compared:

| Tool | Subprocess? | What |
|---|---|---|
| `superdocuments_native` | no | in-process native PDF text only (no OCR) |
| `superdocuments_ocr` | no | in-process native + Poppler + Tesseract fallback |
| `tesseract_direct` | yes | `pdftoppm` + `tesseract` per page, isolated from the lib |
| `pdftotext` | yes | Poppler's native text extractor; the apples-to-apples born-digital baseline |
| `pandoc` | yes | `pandoc -f pdf -t markdown` (Pandoc cannot read PDF by default; recorded as error_count) |
| `markitdown` | yes | `markitdown <pdf>` |

## Quickstart

```sh
# 1. Build (needs the retired internal GitLab; not reproducible from public sources)
cargo build --release --manifest-path bench/ocr-vs-incumbents/Cargo.toml

# 2. Run on the existing superdocuments fixtures
./target/release/webfold-ocr-vs-incumbents \
  --fixtures ../superdocuments/tests/fixtures \
  --out bench/results/ocr-vs-incumbents-2026-09-27.json \
  --metrics bench/results/ocr-vs-incumbents-2026-09-27.prom \
  --warmup 1 --samples 5 --iterations 5
```

`--metrics` writes the same Prometheus text `superdocuments::pdf::OcrMetrics::render`
emits, taken from a final pass over all fixtures with metrics attached. The output
also embeds the metrics text under the `prometheus_metrics_text` key so a single JSON
file is self-contained.

## Fixtures

Any PDF anywhere under `--fixtures`. An optional `<fixture>.expected.txt` next to a
PDF is the alphanumeric ground truth; without it the harness reports quality as
`null` for that fixture.

**Ground-truth must include every meaningful text span a healthy extraction should
recover** — table cells, line items, footer text, etc. CER measures the edit
distance ratio, so a GT that omits the table while the hypothesis includes it
inflates the score with phantom insertions. A `CER 0.0` is meaningful only if the
GT is complete; a `CER 0.3` may simply mean "the GT missed a paragraph". This is
the inspector's "CER 0.0 on an invoice does not establish table fidelity" warning
in harness form.

The shipped superdocuments fixtures used to smoke-test this harness:

| Fixture | Expected ground truth | Notes |
|---|---|---|
| `reportlab-invoice.pdf` | `reportlab-invoice.expected.txt` | Born-digital; native hits CER 0.000 |
| `reportlab-ascii85.pdf` | `reportlab-ascii85.expected.txt` | Born-digital, ASCII85-encoded content stream; native fails, OCR fallback reaches CER 0.000 |
| `scanned-text.pdf` | `scanned-text.expected.txt` | One page, no text layer; OCR fallback reaches CER 0.000 |

## Output

JSON, one row per (tool × fixture). Plus an embedded Prometheus block and an
optional `--metrics` write of the same text.

## Spbench entry point

`../spbench/webfold-structured/run.sh ocr` (planned, see
`spbench/webfold-structured/README.md`) wraps this harness so the same corpus
contract applies as the structured-conversion lane.

## Limitations

- **Pandoc cannot read PDF by default.** Its `-f pdf` reader is not built into
  Pandoc 3.x. This harness records the failure cleanly and continues; replacing
  Pandoc with `pdftotext` or another read-PDF tool is a one-line change to
  `run_pandoc`.
- **Subprocess RSS understates peak.** `/proc/self/status` only sees the parent.
  For Pandoc / MarkItDown the working set is the Python or Haskell runtime, which
  is short-lived; the harness documents this rather than guessing.
- **CER is alphanumeric-lowercase only.** Both reference and hypothesis are
  collapsed to `[a-z0-9]` before edit-distance. This mirrors the existing
  superdocuments test helper so numbers are directly comparable. Word-level CER,
  layout fidelity, and table/formula accuracy are out of scope for this lane —
  OmniDocBench or olmOCR-Bench are the right benchmarks for those.
- **Single-host, sequential.** The harness runs fixtures sequentially within a
  tool; concurrent workers would need a per-tool concurrency layer, which the
  structured-conversion lane (`bench/document-vs-incumbents`) already does for
  Webfold / Pandoc / MarkItDown. Adding it here is straightforward but not in
  scope for the first cut.
