# Structured conversion: implemented surface and boundaries

This inventory is tied to the current source tree. A source is an input; a
record is a structured output. The benchmark protocol and measured numbers are
in [`webfold-bench/bench/STRUCTURED-CONVERSION.md`](https://github.com/webfold-ai/webfold-bench/blob/main/bench/STRUCTURED-CONVERSION.md).
Conversion code (HTML, documents, PDF) lives in [`superdocuments`](https://github.com/Ptyktos/superdocuments);
this table lists the webfold entry points that call it.

| Buyer task | Current entry point | Output and boundary |
|---|---|---|
| Convert one HTML page | `webfold scrape <url-or-file>`; `to_blocks` + `render` (from `superdocuments::html`, re-exported in `src/lib.rs`) | Markdown. Local file timing excludes fetch; live URL timing includes it. |
| Remove shared site chrome | `webfold crawl <dir-or-url>`; `Template::fold` and `render` | Markdown deltas across pages. Needs multiple pages from the same template. |
| Select and normalize a SERP | `webfold serp <engine> <html-file>`; `src/serp.rs` | JSON with result rank, URL, title, snippet, ad flag and explicit empty/blocked/captcha classification. Six engines are named in [`webfold-bench/bench/competitive/CONTRACTS.md`](https://github.com/webfold-ai/webfold-bench/blob/main/bench/competitive/CONTRACTS.md). |
| Extract a known field after interaction | `webfold workflow <workflow.json>`; `src/workflow.rs` | JSON captures from selectors, attributes, `all` fields, click/wait/evaluate steps. This is deterministic schema extraction, not a general agent research answer. |
| Get site signals | `webfold job run <url> --checks seo,brand,tech_stack,...`; `src/jobs.rs` | One fetch, typed check results for SEO, brand, PII, security headers, technology, DNS, WHOIS and TLS chain. `job watch` repeats. |
| Extract metadata | `src/seo.rs`, `src/brand.rs` | JSON-LD, OpenGraph, social, heading, link, contact and brand signals via library/job surfaces. Presence of a signal is not proof the source's claim is true. |
| Retrieve within a site | `webfold index crawl/search/map`; `src/crawl_index.rs` | Bounded crawl index and keyword search. No global developer index comparable to Firecrawl Developer Index. |
| Search the public web | `webfold search <query> --count 10`; MCP `web_search`; `src/serp.rs` | DuckDuckGo HTML results normalized to rank, title, URL and snippet. Search blocks/captchas remain explicit. It is not an independent global index. |
| Make a JSON record | `src/record.rs`, `src/diff.rs`, `src/watch.rs` | Source URL, content, change data and optional PII redaction. |
| Convert PDF | `webfold pdf <file>` delegates to `pdffold` (`PDFFOLD_BIN` or sibling manifest); the in-process parser is `superdocuments::pdf` | Markdown; the CLI path still needs the external binary. |
| Convert Office and ebook documents | `webfold convert <path>`; `src/document.rs` wraps `superdocuments::document` | Native Rust DOCX, PPTX, XLSX, XLSB, ODT, ODS, ODP, EPUB, RTF and CSV paths, implemented in superdocuments. Legacy XLS stays in webfold and uses the Apeiron-backed [calamine fork](https://github.com/Ptyktos/calamine-apeiron). Binary DOC/PPT remain unsupported. Complex layout, formulas, styles and EPUB spine order are not yet fidelity claims. |
| Identify stable DOM subtrees | `webfold nodesig <html-file-or-url>`; `src/node_signature.rs` | Versioned BLAKE3 digest over tag, stable attributes, text and child digests. Unrelated sibling insertion preserves the node signature. The HTML parser is best effort, not a full HTML5 tree builder. |
| Export to Obsidian | `webfold note <url> --vault <dir>` | New Markdown note with source, capture time and converter frontmatter; Rust CLI export, not an Obsidian plugin. |
| Research recent sources | `skills/recent-source-brief/SKILL.md`, `webfold search`, `webfold scrape` | Search and convert sources in Rust; the agent checks publication dates and synthesizes. No engagement aggregation or upstream skill parity claim. |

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

Firecrawl's [`nodesig`](https://github.com/firecrawl/nodesig) recursively hashes
HTML subtrees with configurable class, id and text fields, a six-character text
threshold and a version prefix (`src/lib.rs`). Webfold already has block content
signatures and cross-page template frequency through `transcode::Template`
(`src/lib.rs:387`, `src/main.rs:649-670`), plus a DOM and CSS selectors
(`src/dom.rs`, `src/css.rs`). That makes `nodesig` redundant for shared-chrome
elimination. It is **not fully redundant** for stable DOM-subtree identity or
selector repair across revisions, Webfold now exposes a versioned per-node
signature API and CLI. It is a separate BLAKE3 contract, not byte-compatible
with nodesig's SHA-256 scheme. No selector-healing win has been measured.
`nodesig` is AGPL-3.0; no code was copied into Webfold's FSL-licensed core.

## Dependency path

The local development graph resolves `Webfold → HashTrinity → Apeiron` through
`Cargo.toml` patches. Webfold's DOM signatures call
`hashtrinity::crypto::blake3::blake3`, and HashTrinity's coordinate store uses
Apeiron. `cargo tree -i apeiron --depth 3` now shows one HashTrinity instance;
the previous branch-qualified and unqualified Git sources produced two.

## Evidence limits

The HTML fixture comparison uses Firecrawl's own permissive gold assertions.
Its expected lines and forbidden phrases test content retention and chrome
leakage, not factual correctness, metadata fidelity or document rendering.
Search benchmarks use a fixed agent and external provider APIs; an HTML
conversion result cannot be used as their score. See the benchmark repo's
separate track status before quoting any cross-product result.

Per-call cost structure and bottlenecks of `document::convert` and the
streaming fold are in [`PERFORMANCE.md`](PERFORMANCE.md).
