# PDF to text vs incumbents: re-run on the shipped superdocuments pin, 2026-10-14

Re-run of the [2026-09-27 six-way harness](ocr-vs-incumbents-2026-09-27.md)
([`bench/ocr-vs-incumbents/`](../ocr-vs-incumbents/)) against the superdocuments
revision webfold ships today. Raw rows: [`ocr-vs-incumbents-2026-10-14.json`](ocr-vs-incumbents-2026-10-14.json).

This replaces the `bench/pdf-vs-poppler` harness and result added in PR 22. That
harness called `superdocuments::pdf::extract_file` directly, which is not webfold's
PDF route (no object-stream expansion, no OCR fallback), and it scored agreement with
poppler. Poppler is not ground truth: on rotated and scanned input it is the one that
is wrong. Its failure counts for superdocuments were therefore wrong and are withdrawn.

## Conditions

- superdocuments `786e8bd30a94e31c31867ff158249e68c69f8505` (webfold's pin), apeiron `a2b5093`.
- tesseract 5.3.4, poppler `pdftotext` 24.02.0, 4 logical CPUs, Linux container.
- `--warmup 1 --samples 3 --iterations 2` (6 calls per cell), as in the 09-27 run.
- Fixtures: the 8 PDFs in `superdocuments/tests/fixtures` with ground-truth `.expected.txt`.
- Build: the repo harness needs sibling checkouts and developer-machine patch paths that do not
  resolve in a clean checkout, so this run used a scratch copy with the same `src/` and this
  `Cargo.toml` dependency block:

```toml
superdocuments = { git = "https://github.com/webfold-ai/superdocuments", rev = "786e8bd30a94e31c31867ff158249e68c69f8505" }
[patch."https://github.com/webfold-ai/superdocuments"]
apeiron = { git = "https://github.com/webfold-ai/apeiron", rev = "a2b50938679888cba22e5174e8dce92dfb6414cc" }
```

## Result: median wall time and character error rate (CER, lower is better)

`superdocuments` is the shipped route: native parser first, OCR fallback when native finds nothing.
`native` is the native parser alone. `—` means no CER (empty output, or no reference).

| Fixture | superdocuments | native only | pdftotext | markitdown | tesseract |
|---|---|---|---|---|---|
| reportlab-invoice | 0.1 ms, 0.000 | 0.1 ms, 0.000 | 15.4 ms, 0.000 | 1548 ms, 0.000 | 1086 ms, 0.000 |
| rotated-15deg | 0.1 ms, **0.000** | 0.1 ms, 0.000 | 15.9 ms, 0.678 | 1473 ms, 0.264 | 1018 ms, — |
| scanned-text | 1014 ms, **0.000** | empty | 16.2 ms, — | 1478 ms, — | 967 ms, 0.000 |
| scanned-fuzzy | 1264 ms, **0.023** | empty | 16.7 ms, 0.628 | 1479 ms, 0.628 | 1121 ms, 0.023 |
| mixed-native-and-scanned | 2606 ms, **0.119** | empty | 18.2 ms, 0.212 | 1481 ms, 0.212 | 2164 ms, 0.098 |
| two-column | 2311 ms, **0.027** | empty | 16.4 ms, 0.240 | 1781 ms, 0.027 | 2166 ms, 0.027 |
| borderless-table | 1378 ms, 0.000 | empty | 18.2 ms, 0.000 | 1497 ms, 0.000 | 1201 ms, 0.000 |
| reportlab-ascii85 | 1275 ms, 0.000 | empty | 19.1 ms, 0.000 | 1450 ms, 0.000 | 1203 ms, 0.000 |

## What this establishes

- Accuracy: the shipped route recovers all 8 fixtures. `pdftotext` is worse on 4
  (rotated, fuzzy scan, mixed, two-column) and returns no text for the image-only scan.
- Speed: when the native parser reads the file it takes about 0.1 ms, against 15 to 19 ms
  for a `pdftotext` subprocess (which includes process start-up).
- Cost: the native parser reads 2 of the 8 files here. For the other 6, the OCR fallback
  runs at 1.0 to 2.6 s, about the cost of raw tesseract. Three of those six
  (ASCII85, borderless table, two-column) are born-digital text files that a native
  parser should read, and `pdftotext` reads them in about 18 ms.

## Not established

- The 09-27 report is internally inconsistent on `reportlab-ascii85.pdf`: its native row says
  the native path read it at CER 0.000, and its OCR row says native failed and OCR fired. In
  this run native is empty. The two runs used different superdocuments and transcode
  revisions. Whether this is a regression has not been bisected.
- CER here is alphanumeric-lowercase only. It does not score reading order or table structure.
- Eight small fixtures. This says nothing about large real-world PDFs.
- Peak RSS is parent-side only for subprocess tools.

## Correction, 2026-11-13

- The `cer()` in `bench/ocr-vs-incumbents/src/main.rs` initialised row 0 of its edit-distance table to zeros, so extra text at the start of the
  hypothesis cost nothing (`cer("abc", "xxabc")` returned 0.0). The CER columns above are therefore understated wherever the output carries extra
  leading text. Fixed, with a test. Re-measured with a standard Levenshtein on the 8 fixtures: the two-column reference omits the sentence
  "Both columns must appear in their natural reading order..." that the PDF contains, so every extractor that reads the PDF correctly scores
  at least 0.141 on it; the published 0.027 is not reproducible. The published two-column figure was also an OCR result (native returned nothing).
- Why native returned nothing for two-column, borderless-table and reportlab-ascii85: all three use `[/ASCII85Decode /FlateDecode]` content streams and
  superdocuments 786e8bd applied only FlateDecode. The decode landed in 0ac4ca9, before the pin webfold ships (2aaec13). With that arm disabled the three
  regression tests in superdocuments `bench/tests/pdf_native_born_digital.rs` fail and the invoice passes, which is the 2026-10-14 pattern. The pre-pin parser
  could not be rebuilt for a direct before/after (its `hashtrinity` git dependency now answers 401).
- Re-run: [`bench/tests/pdf-extractors-v1/results/SUMMARY.md`](../../tests/pdf-extractors-v1/results/SUMMARY.md).
