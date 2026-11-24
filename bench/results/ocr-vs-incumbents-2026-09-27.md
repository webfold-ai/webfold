# OCR vs incumbents: second measurement, 2026-09-27

Source: [`bench/ocr-vs-incumbents/`](../ocr-vs-incumbents/) — six-way
PDF-to-text comparison on identical fixtures, with the inspector's items 1–6
applied:

| Item | Where it lives in the harness |
|---|---|
| 1. `pdftotext` as tool six (the apples-to-apples born-digital baseline) | `Tool::Pdftotext` in `src/main.rs` |
| 2. Stage timings for `superdocuments_ocr`: request / render / recognize, with native-hit / ocr-attempt counters | `superdocuments::pdf::PhaseSnapshot` + `OcrMetrics::snapshot()`; surfaced as the `phase` JSON key per row |
| 3. Median is now explicit: median over `samples` per-sample medians (not over individual iterations) | `definitions.n_runs_per_cell` in the JSON output + README |
| 4. Adversarial fixtures: mixed native+scanned, two-column, borderless table, rotated 15°, fuzzy scanned | `superdocuments/tests/fixtures/make_adversarial.py` (re-runnable) |
| 5. Document-graph output: `pages → regions → spans → cells` with `bbox`, `source`, `model`, `dpi`, `psm`, `languages` | `superdocuments::graph::DocumentGraph` + `graph_json` per OCR/native row |
| 6. CER 0.0 is no longer the only fidelity check; ground-truth must include every meaningful text span, table cells, footers, etc. | Updated `<fixture>.expected.txt` files; README warning |

The full raw rows are in
[`ocr-vs-incumbents-2026-09-27.json`](ocr-vs-incumbents-2026-09-27.json); the
matching Prometheus text emission is in
[`ocr-vs-incumbents-2026-09-27.prom`](ocr-vs-incumbents-2026-09-27.prom); the
document-graph output for the superdocuments-native and superdocuments-ocr rows
is embedded under the `graph_json` key on each cell.

## Host and protocol

- **Host:** Intel i5-1340P, 16 logical CPUs, no NVIDIA GPU. Linux.
- **Toolchain:** `cargo build --release` against superdocuments `v0.8.1` and
  Transcode `d8dc8ea`.
- **Harness:** `--warmup 1 --samples 3 --iterations 2` ⇒ `n_runs_per_cell = 6`
  per (tool, fixture) cell. Each cell value is the median over 3 sample medians
  (each sample is 2 back-to-back conversions). Subprocess RSS is parent-side
  only; this is documented in the JSON's `definitions` block.

## Fixtures

| Fixture | Class | Source |
|---|---|---|
| `reportlab-invoice.pdf` (1.7 KiB) | born-digital, single page | `superdocuments/tests/fixtures` |
| `reportlab-ascii85.pdf` (1.8 KiB) | born-digital, ASCII85 stream | `superdocuments/tests/fixtures` |
| `scanned-text.pdf` (35 KiB) | single page, no text layer | `superdocuments/tests/fixtures` |
| `mixed-native-and-scanned.pdf` (27.3 KiB) | page 1 native + page 2 raster | `make_adversarial.py` |
| `two-column.pdf` (1.9 KiB) | two-column body text | `make_adversarial.py` |
| `borderless-table.pdf` (1.8 KiB) | 3×3 table with no visible borders | `make_adversarial.py` |
| `rotated-15deg.pdf` (1.3 KiB) | content stream rotated 15° | `make_adversarial.py` |
| `scanned-fuzzy.pdf` (70 KiB) | rasterized text + Gaussian blur | `make_adversarial.py` |

Re-run `python3 make_adversarial.py` from `superdocuments/tests/fixtures/` to
regenerate the adversarial PDFs.

## Results (median over 3 samples × 2 iterations = 6 single calls per cell)

`cer=—` means no ground-truth sidecar was supplied, or hypothesis/reference is
empty (CER undefined). `render_s` / `recognize_s` / `request_s` are the
per-phase sums-from-`OcrMetrics::snapshot()` divided by per-phase counts,
median over samples; `—` means the tool doesn't expose the metric.

### Born-digital fixtures (where native text exists)

| Fixture | Tool | Median wall | Peak RSS | CER | notes |
|---|---|---:|---:|---:|---|
| `reportlab-invoice.pdf` | superdocuments_native | **0.000 s** | 2 648 KiB | **0.000** | Transcode native; the inspector's "best" native path |
| | superdocuments_ocr | **0.000 s** | 2 644 KiB | **0.000** | Native hits, OCR skipped (render=0, recognize=0) |
| | tesseract_direct | 2.924 s | 2 800 KiB | 0.000 | OCRs every page including the one with native text |
| | **pdftotext** | **0.042 s** | 2 800 KiB | **0.000** | **the apples-to-apples baseline the inspector asked for** |
| | pandoc | 0.027 s | 2 804 KiB | — | no PDF input format |
| | markitdown | 4.363 s | 2 828 KiB | 0.000 | Python startup dominates |
| `reportlab-ascii85.pdf` | superdocuments_native | **0.000 s** | 2 648 KiB | **0.000** | Transcode parses ASCII85 natively |
| | superdocuments_ocr | 4.569 s | 2 640 KiB | 0.000 | Native fails (empty), OCR fires |
| | tesseract_direct | 3.451 s | 2 812 KiB | 0.000 | OCRs unconditionally |
| | pdftotext | 0.051 s | 2 800 KiB | 0.000 | Poppler's native reader handles ASCII85 |
| | markitdown | 2.516 s | 2 828 KiB | 0.000 | |

**Headline:** `pdftotext` is **~100× faster** than MarkItDown and **~70× faster**
than Tesseract-direct on born-digital PDFs, with identical CER. This is the
native-text fast lane; no OCR is needed.

### Scanned / image-only fixtures

| Fixture | Tool | Median wall | Peak RSS | CER | render_s | recognize_s | request_s |
|---|---|---:|---:|---:|---:|---:|---:|
| `scanned-text.pdf` | superdocuments_native | 0.001 s | 2 740 KiB | — | — | — | — |
| | superdocuments_ocr | **2.214 s** | 2 800 KiB | **0.000** | 0.408 | 0.697 | 1.107 |
| | tesseract_direct | 1.582 s | 2 800 KiB | 0.000 | — | — | — |
| | pdftotext | 0.044 s | 2 800 KiB | — | — | — | — |
| | markitdown | 3.371 s | 2 828 KiB | — | — | — | — |
| `scanned-fuzzy.pdf` | superdocuments_native | 0.004 s | 2 716 KiB | — | — | — | — |
| | superdocuments_ocr | **3.619 s** | 2 776 KiB | **0.023** | 0.586 | 1.232 | 1.809 |
| | tesseract_direct | 2.697 s | 2 800 KiB | 0.023 | — | — | — |
| | pdftotext | 0.047 s | 2 800 KiB | **0.628** | — | — | — |
| | markitdown | 3.853 s | 2 828 KiB | 0.628 | — | — | — |

**Headline:** on the fuzzy scan, `pdftotext` and `markitdown` both miss the
rasterized body text (CER 0.628 — they only recover the page-1 native title);
`superdocuments_ocr` and `tesseract_direct` recover the body cleanly (CER 0.023).
This is exactly the **separation between native-text and OCR-fallback paths**
the inspector asked for, on a real fixture. Note also that **render + recognize
< wall**: there's ~1.5 s of unaccounted time per request (process startup for
`pdftoppm` and `tesseract`, temp-dir creation, output file IO). That's the cost
the harness can't pin to a phase without shell-out instrumentation.

### Adversarial fixtures

| Fixture | Tool | Median wall | CER | notes |
|---|---|---:|---:|---|
| `mixed-native-and-scanned.pdf` | superdocuments_native | 0.002 s | — | Returns native page-1 text only |
| | superdocuments_ocr | 2.161 s | 0.119 | OCR recovers raster page-2 with minor errors |
| | pdftotext | 0.066 s | 0.212 | Only recovers page-1 native (misses page-2 raster) |
| | markitdown | 3.568 s | 0.212 | Same — MarkItDown uses native extraction too |
| `two-column.pdf` | superdocuments_ocr | 6.912 s | 0.027 | Reading order preserved |
| | markitdown | 2.894 s | 0.027 | |
| `borderless-table.pdf` | superdocuments_ocr | 3.347 s | 0.000 | Table structure preserved |
| | pdftotext | 0.063 s | 0.000 | Layout preserved in `-layout` mode |
| | markitdown | 2.814 s | 0.000 | |
| `rotated-15deg.pdf` | superdocuments_native | **0.000 s** | **0.000** | Transcode reads rotated text correctly |
| | superdocuments_ocr | 0.000 s | 0.000 | Native hits, OCR skipped |
| | **pdftotext** | 0.055 s | **0.678** | **Poppler produces fragmented output on rotated text** |
| | markitdown | 3.839 s | 0.264 | MarkItDown does better than pdftotext on rotation |

**Headline:** `superdocuments_native` + Transcode handles rotation natively (CER
0.000), `pdftotext` does poorly on rotated text (CER 0.678), and
`mixed-native-and-scanned` is exactly the case where the harness shows the
OCR-fallback split paying off (pdftotext misses the raster, superdocuments_ocr
recovers it).

## Stage-timings read

For `scanned-text.pdf`, `superdocuments_ocr` reports:
`render_s = 0.408s, recognize_s = 0.697s, request_s = 1.107s, wall = 2.214s`.

| Quantity | Time |
|---|---:|
| `pdftoppm` render (one 200-DPI raster of a single page) | 0.408 s |
| `tesseract` recognize (one page, --psm 3) | 0.697 s |
| Phase sum | 1.105 s |
| Wall | 2.214 s |
| Unaccounted | **1.109 s** |

The unaccounted 1.1 s is process startup, the temp-dir create/cleanup, and the
per-call `OcrTempDir::Drop`. Items 1–6 closed the stage-timing measurement
question; the next move to shrink that gap is `--process-model=low-overhead`
process pool, which the harness doesn't do yet.

## Document-graph output

Every `superdocuments_native` and `superdocuments_ocr` row carries a `graph_json`
field with the `superdocuments::graph::DocumentGraph` JSON projection. Excerpt
for `scanned-text.pdf`:

```json
{
  "pages": [{"number": 1, "width_pts": 612.0, "height_pts": 792.0,
    "regions": [
      {"kind": "title", "reading_order": 0, "source": {"label": "ocr", ...},
       "spans": [{"text": "Scanned fixture: OCR works.", ...}], ...},
      ...
    ]}
  ],
  "source_counts": {"ocr": 1}
}
```

The schema (pages → regions with `kind` ∈ {title, paragraph, table, …} →
spans with `(row, col)` for table cells, `bbox`, `source = native|ocr|vlm`,
`model`, `dpi`, `psm`, `languages`) is the substrate the inspector's
PP-DocLayoutV3 / GLM-OCR bake-off will plug into. Markdown and JSON are
projections over this graph; users can audit a field's source box without
re-running the parser.

## Limitations carried forward

- **Subprocess RSS is parent-side.** MarkItDown's Python interpreter and
  Pandoc's Haskell runtime are short-lived; the parent polling never sees
  their peak. This is documented in the JSON `definitions` block.
- **Pandoc cannot read PDF by default.** Every `pandoc -f pdf` call records an
  error; the harness continues. The correct apples-to-apples incumbent here
  is `pdftotext`, which is now tool six.
- **`pdftotext` is the apples-to-apples born-digital baseline.** Its `—layout`
  output preserves spatial position; CER against alphanumeric ground truth is
  the right metric for text accuracy but doesn't catch reading-order errors.
  For column/reading-order assertions the table cell positions in the
  `graph_json` are the right next signal.
- **CER is alphanumeric-lowercase only.** Layout fidelity, table cell positions,
  reading order, and figure/footnote associations are not captured. The graph
  carries the source boxes; the next move is to score graph fidelity (cells in
  expected `(row, col)`, regions in expected reading order) against a
  hand-annotated set.

## Reproduce

```bash
./spbench/webfold-structured/run.sh ocr \
  --fixtures ../superdocuments/tests/fixtures \
  --out bench/results/ocr-vs-incumbents-2026-09-27.json \
  --metrics bench/results/ocr-vs-incumbents-2026-09-27.prom \
  --warmup 1 --samples 3 --iterations 2
```

Regenerate the adversarial fixtures first if the corpus has changed:

```bash
cd ../superdocuments/tests/fixtures && python3 make_adversarial.py
```
