# Australian public documents with an inspectable evidence trail (demo data package)

A bounded, permission-checked collection and a standalone static demo page. Recorded 12 November 2026.

**Scope.** Every Federal Register of Legislation title whose name contains "Census and Statistics" (46 titles, the API's own
count) plus two ABS Consumer Price Index releases. It is not a collection of Australian law and makes no claim about any
other source. Excluded sources and the reason for each are in `data/sources.json`.

## Layout

| Path | What |
|---|---|
| `site/` | the demo: `index.html`, `app.js`, `style.css`, `data/*.json`. No framework. Serve with `cd site && python3 -m http.server` (the page `fetch()`es JSON, so `file://` does not work). |
| `data/sources.json` | one record per source: URL, licence and terms link, robots status, API vs scrape, date checked, who granted permission (or `unknown`), why excluded |
| `data/acquisition-log.jsonl` | every HTTP request made through `pipeline/acquire.py` (time, URL, status, bytes, SHA-256, retry, duration), including probes that returned 403/404/no response; view A replays this file. Not in it: the headless-browser page loads of the Register's terms and two earlier curl probes (listed in `sources.json`), and the article fetch. Request spacing is in `data/rate-spacing.json`. |
| `data/inventory-raw.json`, `inventory-recheck.json`, `monitor-pass.json` | expected vs found (46/46) and the second, no-change monitoring pass |
| `data/process-results.json` | baseline: prebuilt webfold 0.1.0 release binary, every document: route, attempts, warnings, wall time, SHA-256 |
| `data/process-results-after.json` | after the superdocuments fix (PDF native route) and the labelled workarounds |
| `data/documents-meta.json` | per-document provenance (source URL, acquisition time, version start, compilation number, licence, attribution) |
| `data/fix-measurement.json` | before/after native-route recall on all 60 PDFs |
| `data/evidence/` | gdb stack, test logs |
| `data/changes.json` (in `site/data`) | change monitoring: difffold diff, reuse counts |
| `pipeline/` | the scripts (acquire, discover, download, process, structure, changes, tasks, history, build_site_data, rewrite_file_urls) |
| `test/demo.test.mjs`, `screens/` | Playwright test (Chromium, deviceScaleFactor 2) and its screenshots |

## What "structured JSON" means here

webfold 0.1.0 emits Markdown only. The blocks, hierarchy, table cells with row/column coordinates and PDF page numbers in
`site/data/docs/*.json` are **derived by `pipeline/structure.py` from that Markdown** (rule-based; the script's SHA-256 is in
every JSON header), and the Markdown view is rendered back from the JSON and checked for an identical round trip. For XLSX the
cell grid (A1 coordinates, raw value, number format) is read from the XLSX XML with openpyxl and compared cell by cell with the
Markdown webfold wrote. Nothing in the demo calls the derived structure "superdocuments output".

## Reproduce

`pipeline/discover.py` -> `download.py` -> `process.py` (needs the webfold release binary; set `WEBFOLD_BIN`) -> `structure.py` ->
`changes.py`, `make_tasks.py`, `history.py` -> `build_site_data.py` -> `rewrite_file_urls.py` (the two ABS HTML pages; see below). Raw downloads (`raw/`) are not committed (they are
re-fetchable from the URLs and hashes in `data/documents-meta.json`).

## Attribution

Sourced from the Federal Register of Legislation at 12 November 2026 (unchanged downloads). The JSON/Markdown derived from them
are "Based on content from the Federal Register of Legislation at 12 November 2026. For the latest information on Australian
Government law please go to https://www.legislation.gov.au." ABS material: Source: Australian Bureau of Statistics, accessed
12 November 2026, CC BY 4.0, changes indicated. The Commonwealth Coat of Arms and third-party material are excluded from both licences.

## Defect fixes (2026-11-13)

The defects this demo found (history items 2 to 6) are fixed and merged: webfold-ai/superdocuments#37 and
webfold-ai/webfold#144 (both 2026-11-13; item 1 was merged earlier as superdocuments#32). No webfold release contains the fixes
yet (the latest is v0.1.0), and the binary this demo ran is the unfixed 0.1.0 (`data/webfold-binary.sha256`).
`data/defect-fix-measurement.json` holds the before/after numbers, `data/evidence/defect-fixes/` the raw measurements, test
logs and the page-rule dry run over the 60 PDFs; `pipeline/measure_defects.py` re-measures (needs the fixture files
re-downloaded with `pipeline/fetch_defect_fixtures.py`).

**What is and is not the 0.1.0 binary's output.** The processed outputs in `out/` and the per-document JSON on the site come
from the unfixed 0.1.0 binary, with one exception: the two saved ABS HTML pages (`cpi-latest-release.html`,
`cpi-aug-2026-release.html`). 0.1.0 wrote their root-relative links as `file:///statistics/...` (history item 6). Their Markdown
in `out/md` and `out/md-after`, and everything derived from it, was rewritten to `https://www.abs.gov.au/statistics/...` by
`pipeline/rewrite_file_urls.py` (rule: `file:///` becomes the scheme and host of the document's `source_url`). The script
updates `md_sha256`/`md_chars` in `out/rec*` and `data/process-results*.json` (the hash before the rewrite stays in
`md_links_rewritten`), re-derives `out/json` and the site's document JSON, and notes the rewrite in the document's `parser`
field. It could not simply re-run webfold: the downloaded bytes of the August page were not kept, and a fresh download has a
different SHA-256. For the latest-release page the original bytes survive, and webfold built from the merged #144 head writes
byte-for-byte the rewritten Markdown (`data/evidence/defect-fixes/file-url-rewrite-check.txt`).

**`--no-ocr` in 0.1.0.** webfold 0.1.0 has no `--no-ocr` option: its source at ede592c, its usage text and the binary
do not contain it (`data/evidence/webfold-0.1.0-no-ocr-check.txt`). Placed after the file it is silently ignored, so the
baseline run of the 60 PDFs (`webfold pdf <file> --no-ocr`) ran with the OCR fallback enabled; placed before the file it is
read as the file name.

## Check

`python3 bench/scripts/check-links.py` from the repository root checks every link in the repository's Markdown and JSON (see the
root README).
