# Structured conversion: implemented surface and boundaries

This inventory is tied to the current source tree. A source is an input; a
record is a structured output. The benchmark protocol and measured numbers are
in [the benchmark protocol](https://github.com/Ptyktos/webfold-bench/blob/main/bench/STRUCTURED-CONVERSION.md).

| Buyer task | Current entry point | Output and boundary |
|---|---|---|
| Convert one HTML page | `webfold scrape <url-or-file>`; `to_blocks` + `render` in `src/lib.rs` | Markdown. Local file timing excludes fetch; live URL timing includes it. |
| Remove shared site chrome | `webfold crawl <dir-or-url>`; `Template::fold` and `render` | Markdown deltas across pages. Needs multiple pages from the same template. |
| Select and normalize a SERP | `webfold serp <engine> <html-file>`; `src/serp.rs` | JSON with result rank, URL, title, snippet, ad flag and explicit empty/blocked/captcha classification. Six engines are named in `benchmarks/competitive/CONTRACTS.md`. |
| Extract a known field after interaction | `webfold workflow <workflow.json>`; `src/workflow.rs` | JSON captures from selectors, attributes, `all` fields, click/wait/evaluate steps. This is deterministic schema extraction, not a general agent research answer. |
| Get site signals | `webfold job run <url> --checks seo,brand,tech_stack,...`; `src/jobs.rs` | One fetch, typed check results for SEO, brand, PII, security headers, technology, DNS, WHOIS and TLS chain. `job watch` repeats. |
| Extract metadata | `src/seo.rs`, `src/brand.rs` | JSON-LD, OpenGraph, social, heading, link, contact and brand signals via library/job surfaces. Presence of a signal is not proof the source's claim is true. |
| Retrieve within a site | `webfold index crawl/search/map`; `src/crawl_index.rs` | Bounded crawl index and keyword search. No global developer index comparable to Firecrawl Developer Index. |
| Search the public web | `webfold search <query> --count 10`; MCP `web_search`; `src/serp.rs` | DuckDuckGo HTML results normalized to rank, title, URL and snippet. Search blocks/captchas remain explicit. It is not an independent global index. |
| Make a JSON record | `src/record.rs`, `src/diff.rs`, `src/watch.rs` | Source URL, content, change data and optional PII redaction. |
| Convert PDF | `webfold pdf <file>` delegates to `pdffold` (`PDFFOLD_BIN` or sibling manifest) | Markdown; external binary/build needed. |
| Convert Office and ebook documents | `webfold convert <path>`; `src/document.rs` | Native Rust DOCX, PPTX, XLSX, XLSB, ODT, ODS, ODP, EPUB, RTF and CSV paths. Legacy XLS uses the Calamine dependency selected by the resolved Cargo graph. Binary DOC/PPT remain unsupported. Complex layout, formulas, styles and EPUB spine order are not yet fidelity claims. |
| Identify stable DOM subtrees | `webfold nodesig <html-file-or-url>`; `src/node_signature.rs` | Versioned BLAKE3 digest over tag, stable attributes, text and child digests. Unrelated sibling insertion preserves the node signature. The HTML parser is best effort, not a full HTML5 tree builder. |
| Export to Obsidian | `webfold note <url> --vault <dir>` | New Markdown note with source, capture time and converter frontmatter; Rust CLI export, not an Obsidian plugin. |

## Example

```bash
webfold scrape https://example.com/article
webfold search 'Rust browser engines' --count 10
webfold serp google saved-serp.html https://www.google.com/
webfold workflow extraction.json
webfold convert report.docx
webfold convert workbook.xlsb
webfold nodesig saved-page.html
webfold note https://example.com/article --vault ~/Notes
```

## `nodesig` decision

Webfold's `src/node_signature.rs` provides a BLAKE3 subtree-signature path.
It is separate from `html_extract::Template` block-frequency filtering and
from semantic selector repair. No selector-healing improvement is measured in
the current HTML conversion receipt.

## Dependency path

`Cargo.toml` declares Git dependencies including HashTrinity, transcode and
ruler, plus native networking/document dependencies. Local overrides and changes to the
tracked lockfile can change the resolved graph. A paper artifact must pin
that graph explicitly; a dependency name alone does not identify the code run.

## Evidence limits

The HTML fixture comparison uses Firecrawl's own permissive gold assertions.
Its expected lines and forbidden phrases test content retention and chrome
leakage, not factual correctness, metadata fidelity or document rendering.
Search benchmarks use a fixed agent and external provider APIs; an HTML
conversion result cannot be used as their score. See the benchmark repo's
separate track status before quoting any cross-product result.

Per-call cost structure and bottlenecks of `document::convert` and the
streaming fold are in [`PERFORMANCE.md`](PERFORMANCE.md).

The source review reproduced format-specific failures outside the HTML corpus:
multiline CSV table corruption, namespace-equivalent DOCX text loss, ODS value
duplication/repetition loss and RTF Unicode/fallback loss. Those remain open in
[the core receipt](../benchmarks/review/core-audit.json). HTML fixture parity
cannot supply a document-conversion fidelity score.
