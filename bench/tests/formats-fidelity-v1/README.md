# formats-fidelity-v1: fidelity and speed of document-format readers

Does webfold (the `superdocuments` crate) read RTF, DOCX, PPTX, XLSX/XLS/ODS/CSV, ODT/ODP and EPUB as
faithfully as the tools people use today, and how fast does it do it **at that fidelity**?

Fidelity is the headline. Speed is only ever reported next to the success rate and the fidelity of the same
tool on the same files.

This README defines the metrics, the corpora and the rules **before** any result. Results are in `RESULTS.md`
(generated), per-file data in `results/`, every file where webfold and another tool disagree in
`results/disagreements.<format>.md`, the data entries for the website in `entries/`, and the supersession of the
2026-09 speed numbers in `SUPERSEDED.md`.

## Rules

1. **A tool is scored only on formats it claims to read.** Claims come from the tool's own documentation
   (table in `harness/adapters.py`, `SUPPORT`). A format the tool does not claim is `unsupported`: it is reported
   separately and is never a failure, a zero or a fast call.
2. **Failures are shown.** Every (file, tool) result is `ok`, `error`, `timeout` or `crash`. Every table has a
   `claimed`, `converted` and `success` column. Speed is the median over *successful* calls only and is always printed
   with the success count of the same sample, so a tool that fails fast cannot look fast. (The 2026-09 document
   benchmark counted 80 of 288 failed Pandoc XLSX calls as timings; nothing here does.)
3. **No pooling across kinds of expectation.** A file is scored against exactly one of four expectations
   and the four are reported in separate tables:

   | kind | expectation | meaning of a high score |
   |---|---|---|
   | `generated-truth` | truth written together with the file by `harness/gen_corpus.py` | the tool reproduced what we know is in the document |
   | `pandoc-golden` | `.native` golden from Pandoc's own `test/` directory, parsed with Pandoc | agreement with Pandoc's reader: Pandoc is self-referential here |
   | `docling-golden` | `groundtruth/*.md` from Docling's `bench/tests/data` | agreement with Docling's output (Docling is not run: see "Tools not run") |
   | `libreoffice-agreement` | LibreOffice's HTML export (EPUB: the package's own spine; CSV: the file) | agreement with LibreOffice, **not** truth; LibreOffice is not scored on these files |

   Scores of a tool on its own suite are flagged (`*`) in the cross-run matrix and never used to rank.
4. **Every tool is run on every tool's suite** (cross-run matrix, one row per suite), not only on its own.
5. **No tool is helped by its own Markdown flavour.** Each tool's output (Markdown, or HTML for LibreOffice and
   Tika) goes through the same parser (`harness/fmtlib.py`) which reduces it to text, headings, list items,
   tables, links, notes, comments, image references. Library tools (python-docx, python-pptx, openpyxl,
   pandas/calamine, xlrd, odfpy, ebooklib, striprtf) are libraries, not converters: the extraction code in
   `harness/adapters.py` is the plain documented recipe a developer would write; it is short and published so the
   reader can judge it. Converters run with default options.

## Metrics

Per file, every metric is in [0, 1]; a metric is `-` (not applicable) when the expected document has nothing of
that kind.

| metric | definition |
|---|---|
| `token_f1` | F1 of the multiset of tokens of the output text against the expected text. Tokens: NFKC, case-folded, runs of Unicode word characters; each CJK character is its own token. Markup is removed first. Review comments the source carries are neither rewarded nor penalised. |
| `order` | share of the expected text's unique 4-grams that occur once in the output and appear in the expected order (longest increasing subsequence). Reading order of running text. |
| `headings` | multiset F1 of heading texts (levels are reported separately as `heading_levels`). |
| `items` | multiset F1 of list-item texts, all nesting levels. |
| `cells` | multiset F1 of normalised table cells (numbers: thousands separators and trailing zeros removed). Cell-level match: a cell counts only if its whole text matches. |
| `tables_exact` | share of expected tables whose grid (rows x cells, empty rows dropped) the output reproduces exactly. |
| `links` | multiset F1 of link targets. |
| `notes` | recall of footnote/endnote bodies: the body, token-normalised, occurs anywhere in the output text, in any form (inline, list, end of document). |
| `speaker_notes` | same recall, for PPTX/ODP speaker notes. |
| `comments` | same recall, for review comments (DOCX, XLSX). |
| `formula_values` | recall of the cached results of formula cells among the output's cells/text. A Markdown reader cannot show the formula; the value is what survives. |
| `spine_cov`, `spine_order` | EPUB reading order. Each spine item is identified by its first 8 tokens. `spine_cov`: share of items found in the output; `spine_order`: longest increasing subsequence of the found positions / items found (1.0 = spine order preserved). |
| `images` | min(count, expected) / max(count, expected) of image references (images are listed, not compared pixel by pixel). |
| `structure` | mean of the applicable ones among headings, items, cells, links, notes, speaker_notes, comments, formula_values, images. |
| `overall` | mean of `token_f1` and `structure` (just `token_f1` when there is no structure to score). |

Statistics. Per tool and group: mean, median, interquartile range and a bootstrap 95% confidence interval of
the mean over **files** (1000 resamples, seed 7), with `n` the files converted. Files are the unit; the many
small tests of one suite are not weighted by size. `overall_failures_as_zero` in the JSON scores failed files as 0,
so a tool cannot raise its mean by failing on hard files.

Speed (`harness/speed.py`): one process per call (interpreter or JVM start-up, imports and reading the file
included) for every tool, and in-process "hot" time for webfold and the Python libraries. Wall seconds, CPU
seconds (user+system of the child: it does not grow when other jobs share the machine; the benchmark machine
was shared, so **CPU seconds are the figure to read**), peak RSS, and the success count of the sample. A sample
is up to 20 files spread evenly over the size range of **all** corpus files of the format, whether or not any
tool converts them.

## Corpora

`SOURCES.md` lists every suite with repository, pinned commit, licence and counts per format;
`corpus/manifest.json` has the SHA-256, size and expected-output path of every file. Nothing is redistributed:
`harness/fetch_corpus.py` downloads exactly those files at those commits and verifies the hashes.

* Incumbents' own suites and fixtures: Pandoc `test/` (with goldens), Docling `bench/tests/data` (with goldens),
  MarkItDown `bench/tests/test_files`, Unstructured `example-docs`, anydoc `bench/tests/fixtures`, python-docx,
  python-pptx, calamine, pandas `io/data`, xlrd, odfpy, Apache ODF Toolkit, Apache Tika `test-documents`,
  Apache POI `test-data`, LibreOffice core `sw/qa`, `sd/qa`, `sc/qa`.
* Project Gutenberg EPUBs (public domain, 40 books).
* Generated files with truth by construction (adversarial cases: nested lists, merged cells, comments and
  tracked changes, footnotes, speaker notes, RTL and CJK text, formulas with cached values, spine order).
* File selection per suite and format is deterministic: files between 300 B and 3 MB, names that signal
  corruption/fuzzing/encryption dropped (unless the suite ships a golden), ordered by SHA-256 of the repository path,
  first `quota` kept. The rule and the quotas are in `harness/sources.py`.

## Tools, versions

Recorded in each `results/<format>.speed.*.json` (`machine.versions`) and in `entries/`. webfold =
`superdocuments` `formats_bench` example (`md` command = `convert_bytes`), commit hashes in the entries.
Competitors: Pandoc, LibreOffice (headless HTML export), Apache Tika (tika-app 3.3.3, XHTML), anydoc
(firecrawl, rev `261fc257`), MarkItDown 0.1.7, python-docx, python-pptx, openpyxl, pandas with the calamine
engine, xlrd, odfpy, ebooklib, striprtf.

### Tools not run

* Docling and Unstructured: their install pulls PyTorch/spaCy/numba stacks of several GB, over the disk budget of
  the benchmark machine (2.6 GB free). Their test-suite files and goldens are used as corpora. A reader with a
  larger machine can add an adapter in `harness/adapters.py`.
* Mammoth is installed only because MarkItDown's DOCX converter needs it.

## Reproduce

```
cd bench/tests/formats-fidelity-v1
./reproduce.sh            # venv, downloads, builds webfold, runs fidelity then speed, writes RESULTS.md
```

`reproduce.sh` needs git, Python 3.11+, Rust (for `superdocuments`), Java (Tika), Pandoc and LibreOffice; it
prints what is missing. It was verified from a fresh clone in a temporary directory (see `PROGRESS.md`).

## What this does not show

* LibreOffice-agreement scores are agreement, not accuracy. Where LibreOffice is wrong or empty (some files
  yield an empty reference and are skipped; the count is in each table) a tool can be penalised for being right.
  The `generated-truth` tables are the only ones with true expectations and they are small (n is printed).
* Golden-based scores favour the tool that wrote the golden.
* Visual fidelity (fonts, colours, page layout, pixel position) is not measured: the output is Markdown.
* Images are counted, not compared. Embedded objects, charts, equations (as math) and drawings are not scored.
* Per-format limits are listed in each entry under `limits` and in `RESULTS.md`.
* Corpora not used: Govdocs1, Enron/FUSE spreadsheets and Standard Ebooks were considered (`SOURCES.md`); the
  DocBank/DocLayNet/PubTables-1M/FinTabNet corpora are PDF/image layout and table-structure sets and cannot score
  OOXML/ODF/RTF/EPUB readers.
* Timings are from one shared 4-core virtual machine, not a quiet bench; compare tools within one table.
* Docling and Unstructured are not run.
