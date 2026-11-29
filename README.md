# webfold

Webfold is a Rust library, command-line tool, MCP server and HTTP API that searches the web, sites, folders and documents, and turns web pages into Markdown.

## Status

Preview. The crate is not published on crates.io. Release packaging is configured but has not been run. The commands in this README exist in the source. The README was rewritten without building them (not verified). Test and proof results are listed under Evidence below. Some of them predate the latest merges.

## What it does

Webfold fetches a page, removes the parts that repeat across a site (menus, footers), and keeps the main content as Markdown. It converts documents (PDF, Word, EPUB and others) to Markdown. It runs web search and, with `ask`, reads the top pages and answers with quoted sources. An LLM is optional for that.

It can also search a single site after crawling it, search a folder on disk with a local index, search arXiv papers, and read some social platforms. It can write and replay WARC web archives. It can render a page through a Chromium that you run and connect to over CDP. Webfold never starts a browser itself.

`webfold-api` is a self-hosted HTTP server with authenticated `/v1/search` and `/v1/crawl`. `webfold-mcp` exposes the same functions as MCP tools. See [docs/SELF-HOSTING.md](docs/SELF-HOSTING.md).

## Quick start

```sh
cargo build --release
./target/release/webfold --help
./target/release/webfold md saved-page.html            # HTML file to Markdown
./target/release/webfold convert report.docx           # document to Markdown
./target/release/webfold search "your query"           # web search
./target/release/webfold ask "your question"           # answer with cited sources
./target/release/webfold folder-search . "rotate wal segment" -n 5
```

Use `--help` for the full list of commands. More examples: [docs/cli-examples.md](docs/cli-examples.md), [docs/INSTALL.md](docs/INSTALL.md). As a library:

```rust
let blocks = webfold::to_blocks("<h1>Hello</h1><p>World</p>", "https://example.com/");
let (markdown, kept, dropped) = webfold::render(&blocks, None, 1);
```

## Evidence

This README states no speed or accuracy numbers. The measurements and their limits are here:

- Benchmarks and results: [docs/BENCHMARKS.md](docs/BENCHMARKS.md), [RESULTS.md](RESULTS.md), [bench-results/](bench-results/) and [proof/verification.json](proof/verification.json). Earlier READMEs cited review folders under `benchmarks/review/`. Those folders are not in this checkout, so their numbers are not repeated here.
- Counterexamples and open problems: [docs/ADVERSARIAL-REVIEW.md](docs/ADVERSARIAL-REVIEW.md).
- Lean proofs of selected parts: [proof/BIGINT-PROOF-STATUS.md](proof/BIGINT-PROOF-STATUS.md) and the `.lean` files in [proof/](proof/). They cover extracted models, not the whole program.
- Check commands: `./tools/webfold/check.sh` and `./tools/webfold/controls.sh`. They were not re-run on the current `main`.

## Scope and non-goals

- In scope: fetching, extraction, conversion, crawling, search, WARC capture and replay, and the CLI, MCP and API wrappers.
- Document conversion calls the superdocuments crate. Benchmarks for web acquisition live in webfold-bench.
- Not built yet: search over screenshot history, `ask` over a local folder, a reranker, an Elasticsearch-compatible API, code go-to-definition. See [docs/SEARCH-ROADMAP.md](docs/SEARCH-ROADMAP.md) and [docs/ENGINE-RECONCILE.md](docs/ENGINE-RECONCILE.md).
- The in-process DOM and CDP engine implements a subset of CDP. `Page.printToPDF` is not supported.
- The Tor adapter under `integrations/` is not part of the build and is untested.

More reading: [ARCHITECTURE.md](ARCHITECTURE.md), [docs/EXTRACTION-PIPELINE.md](docs/EXTRACTION-PIPELINE.md), [docs/BROWSER.md](docs/BROWSER.md), [docs/PERFORMANCE.md](docs/PERFORMANCE.md).

## Licence

Apache-2.0. See [LICENSE](LICENSE) and [NOTICE](NOTICE). Third-party licences are in [THIRD-PARTY-NOTICES.md](THIRD-PARTY-NOTICES.md).

## Attribution

There is no ATTRIBUTION.md. Credit is in [NOTICE](NOTICE) and [LICENSE](LICENSE):

- Lucas "Paperboy" Rose-Winters created the framework that the algebra and kernels here come from.
- Clay Townsend and Liam Lloyd wrote the pre-print and the benchmark narrative.
- Webfold AI (Launceston, Tasmania, Australia) did integration, services and release work.

Third-party data, models and upstream code keep their own terms.

## Security contact

See [SECURITY.md](SECURITY.md). Report vulnerabilities privately; do not open a public issue.
