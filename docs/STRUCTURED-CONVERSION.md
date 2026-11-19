# Structured conversion: entry points and boundaries

This page records the public routes in the merged source. Focused document and
cache tests cover the contracts listed below; broad format fidelity still needs
per-format fixtures and review.

## Active routes

| Input or task | Webfold entry point | Current route and boundary |
|---|---|---|
| Extract a page or convert HTML | CLI `scrape`, `convert`, `chunk`, `note`; `webfold::to_blocks` | Webfold's `src/html_extract.rs` parser produces public `Block` values, and Webfold's `render` applies the page-template fold. CLI HTML conversion uses this same path. |
| Convert a document path | `webfold::document::convert_path` | Non-XLS formats delegate to pinned Superdocuments; legacy `.xls` uses Webfold's Calamine adapter. The CLI uses this entry point for supported Office, CSV, and OpenDocument extensions. |
| Convert in-memory bytes | `webfold::document::convert_bytes` | CSV and legacy `.xls` use local compatibility adapters; other formats delegate to Superdocuments. |
| Stream a conversion to a writer | `webfold::document::convert_streaming` | CSV streams the Webfold compatibility renderer after parsing rows; legacy `.xls` renders locally then writes; other formats delegate to Superdocuments. |
| Cache converted documents | `webfold::document::DocumentCache` | Webfold's bounded cache keys on identity and format and checks exact source bytes. It retains rendered Markdown, capped at 128 entries and 32 MiB by default; it does not retain Superdocuments' lifted structures. |
| Convert PDF | CLI `webfold pdf`, `convert`, `chunk`, and `note` | The CLI expands direct `/ObjStm` members (at most 32 MiB per stream, 64 MiB total, 128 streams, and 32,768 objects) before retrying the pinned Superdocuments parser, then retains its OCR fallback. The tracked WeasyPrint fixture's text is extracted; non-ASCII glyph decoding remains lossy. This bounded adapter does not resolve general xref streams and is not exposed through `document::convert_path`. |

The document re-exports also include `convert_cached`, `fingerprint_bytes`,
`DocCoord`, `DocFormat`, and `LiftedDoc`. The re-exported `LiftedDoc` type does
not imply that Webfold's `DocumentCache` stores lifted structures.

## Compatibility and verification

The focused public document tests pass 9/9. Document mutation controls reject
four CSV/table mutants and four cache mutants by assertion and restore source
bytes exactly. These checks cover the local CSV/XLS and rendered-output cache
contracts; they do not establish layout fidelity for every delegated format.

HTML parsing and rendering are Webfold-owned. The pinned Superdocuments
dependency remains responsible for delegated document formats and its
`DocumentGraph` and streaming APIs. The CLI's HTML routes use Webfold's parser;
the `webfold::document` streaming API is a separate document-conversion route.

Active benchmark ownership is in
[`webfold-bench`](https://github.com/webfold-ai/webfold-bench) for acquisition and
competitive runs, and
[`superdocuments/benches`](https://github.com/webfold-ai/superdocuments/tree/main/benches) for
conversion (the standalone `superdocuments-bench` repo was folded in there with its
history preserved, and archived). The local `benchmarks/competitive` compatibility subset is
historical-only; it is not the active benchmark suite.
