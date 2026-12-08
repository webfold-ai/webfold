# webfold

Webfold is a Rust library, command-line tool, MCP server and HTTP API that searches the web, sites, folders and documents, and turns web pages into Markdown.

## Status

Preview. The crate is not published on crates.io; build it from source. Release packaging is configured (`deploy/packaging/`) but has not been run.

The quick-start commands below were run from a clean checkout on Linux x86_64 with the pinned Rust 1.97.0: `cargo build --release` (12 minutes on a shared 8-core build machine, 4 parallel jobs), then `--help`, `md`, `convert`, `search`, `ask` and `folder-search`, all exit 0 (`search` and `ask` need network access). The test suite is `cargo test -p webfold`; its browser-tier tests (`tests/browser_acquisition_review.rs`) connect to a Chromium you run over CDP (`WEBFOLD_BROWSER_CDP_URL`, see [docs/BROWSER.md](docs/BROWSER.md)) and fail when none is configured. Results are listed under Evidence below; some predate the latest merges.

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

No Webfold SaaS account is needed for local use. Platform `auth`, `sync` and `push`
are optional: build with `--features platform-auth` to enable the existing device-login
integration. Local credentials and Kleis secrets remain separate from platform login.
The source's git dependencies are public repositories under [github.com/webfold-ai](https://github.com/webfold-ai)
(`iotadb-bm25` and `kleis` come from `webfold-ai/iotadb`); nothing needs credentials to build.

Use `--help` for the full list of commands. More examples: [docs/cli-examples.md](docs/cli-examples.md), [docs/INSTALL.md](docs/INSTALL.md). As a library:

```rust
let blocks = webfold::to_blocks("<h1>Hello</h1><p>World</p>", "https://example.com/");
let (markdown, kept, dropped) = webfold::render(&blocks, None, 1);
```

- Benchmarks and results: [docs/BENCHMARKS.md](docs/BENCHMARKS.md), [RESULTS.md](docs/archive/RESULTS.md), [docs/bench-results/](docs/bench-results/) and [proof/verification.json](proof/verification.json). Earlier READMEs cited review folders under `benchmarks/review/`. Those folders are not in this checkout, so their numbers are not repeated here.
- Counterexamples and open problems: [docs/ADVERSARIAL-REVIEW.md](docs/ADVERSARIAL-REVIEW.md).
- Lean proofs of selected parts: [proof/BIGINT-PROOF-STATUS.md](proof/BIGINT-PROOF-STATUS.md) and the `.lean` files in [proof/](proof/). They cover extracted models, not the whole program.
- Check commands: `./tools/webfold/check.sh` and `./tools/webfold/controls.sh`. `check.sh` runs; on 2026-12-08 it was red at several steps that predate the publication (structural file-size ceilings, the frozen repair ledger's `CORE-01`, the Lean builds' timeouts, the corpus-review gates). The publication PR records each step.

## Scope and non-goals

- In scope: fetching, extraction, conversion, crawling, search, WARC capture and replay, and the CLI, MCP and API wrappers.
- Document conversion calls the superdocuments crate. Benchmarks for web acquisition live in webfold-bench.
- Not built yet: search over screenshot history, `ask` over a local folder, a reranker, an Elasticsearch-compatible API, code go-to-definition. See [docs/SEARCH-ROADMAP.md](docs/SEARCH-ROADMAP.md) and [docs/ENGINE-RECONCILE.md](docs/ENGINE-RECONCILE.md).
- The in-process DOM and CDP engine implements a subset of CDP. `Page.printToPDF` is not supported.
- The Tor adapter under `integrations/` is not part of the build and is untested.

## Licence

Apache-2.0. See [LICENSE](LICENSE) and [NOTICE](NOTICE). Dependencies and their licences are listed in [THIRD-PARTY-LICENSES.md](THIRD-PARTY-LICENSES.md), bundled fonts, lifted source files and stored third-party data in [THIRD-PARTY-NOTICES.md](THIRD-PARTY-NOTICES.md), and provenance in [ATTRIBUTION.md](ATTRIBUTION.md).


## Security contact

See [SECURITY.md](SECURITY.md). Report vulnerabilities privately; do not open a public issue.
