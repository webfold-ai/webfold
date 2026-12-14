# webfold

Webfold is one Rust binary that fetches a page, keeps the content and drops the chrome, converts documents to Markdown, and searches the web, a site or a folder - as a library, a CLI, an MCP server and an HTTP API.

```sh
cargo build --release
./target/release/webfold md saved-page.html
./target/release/webfold search "your query"
```

- **The article, with the chrome gone.** `webfold md https://example.com/post` fetches the page and returns its main content as Markdown: menus, footers and boilerplate that repeat across a site are detected by template frequency and removed, so you get the post rather than the site wrapped around it.
- **One binary, four ways in.** The same engine is the `webfold` CLI, a Rust library, an MCP server (`webfold-mcp`) and an HTTP API (`webfold-api` with `/v1/search` and `/v1/crawl`), so a shell script, an agent and a service all call the same code.
- **Every document lands as the same Markdown.** `webfold convert report.docx` reads PDF, Word, PowerPoint, Excel, OpenDocument, EPUB, RTF and CSV, so the chunker or index downstream sees one format whatever the input was.

## What it does

### Fetch and extract

`webfold md <url-or-file>` turns a URL or a saved HTML file into Markdown, and `webfold fetch <url> --dump text|html|links` exposes the stages if you want to build your own pipeline. Extraction is a native Rust tokenizer, DOM arena and CSS cascade, so it runs on a plain server or inside a function with no browser in the loop.

### Convert documents

`webfold convert <path>` handles PDF, DOCX, DOC, ODT, RTF, PPTX, XLSX, XLS, ODS, EPUB and CSV, and `webfold pdf report.pdf --chunk 800` gives the PDF path its own OCR and chunking options. Every input becomes the same Markdown blocks, so one chunker, one index and one prompt format cover web pages and office documents alike.

### Search the web, a site or a folder

```sh
webfold search "your query"                     # web search across engines
webfold search "your query" --corpus saved/      # offline index over saved HTML
webfold folder-search . "rotate wal segment" -n 5   # local index over a folder
```

`webfold crawl <url>` crawls a site, `arxiv` searches arXiv papers, `social` reads some social platforms, and `folder-search --semantic` ranks a disk folder by meaning as well as by terms.

### Answers with sources

`webfold ask "your question"` searches several engines, reads the top pages, ranks the passages and answers with citations. Without `--llm` the answer is the best sentence quoted verbatim from a source; with `--llm` a model writes it and the sources stay attached.

### Four surfaces, one engine

`webfold-mcp` exposes the engine as MCP tools for any MCP client, and `webfold-api` is a self-hosted HTTP server with authenticated `/v1/search` and `/v1/crawl` routes ([docs/SELF-HOSTING.md](docs/SELF-HOSTING.md)). As a library the core is two calls:

```rust
let blocks = webfold::to_blocks("<h1>Hello</h1><p>World</p>", "https://example.com/");
let (markdown, kept, dropped) = webfold::render(&blocks, None, 1);
```

### Capture, replay and render

`webfold capture <url> -o page.warc.gz` writes a WARC archive, `webfold replay page.warc.gz --out audit.html` joins it with the canonical extraction into one audit file, and `webfold dump page.warc.gz out/` pulls the records back out. When a page needs JavaScript, point webfold at a Chromium you run over CDP (`WEBFOLD_BROWSER_CDP_URL`, [docs/BROWSER.md](docs/BROWSER.md)); webfold never starts a browser itself, so the browser stays your choice and your sandbox.

## Cargo features

Default features are `native`, `bundled-fonts`, `osint`, `view`, and `secrets`. Heavy sink, cookie-store, coroutine, and platform surfaces are opt-in and stay out of `native` (and out of a `--no-default-features` core library build).

| Feature | Default | What it enables |
|---|---:|---|
| `native` | yes | Async runtime (`tokio`), native HTTP/TLS (`transport`, `rustls`), `webfold-core/native`, native API binaries. Does **not** pull lakehouse sinks, SQLite, `corosensei`, or `webfold-view`. |
| `bundled-fonts` | yes | Twelve subset Liberation Fonts faces compiled into `webfold-view` for `render::render_page`. |
| `osint` | yes | OSINT faces and collection doctrine (`policy`, `corpus::source`). |
| `view` | yes | Pulls the standalone `webfold-view` crate (`a11y`, `cdp`, `css`, `engine`, `layout`, `pdf_out`, `profile`, `render`, `syscall`, `view`, `webmcp`, with its own `src/crates/webfold-view/THREAT-MODEL.md`) plus `mcp`, `workflow`, and the `webfold` / `webfold-mcp` / `flaresolverr` / `view_*` binaries. |
| `secrets` | yes | Sealed secrets (`kleis`) and TOTP (`webfold::secrets`, `webfold::totp`, `webfold totp`, `webfold secret-put`; implies `view` via `webfold-view/secrets`). |
| `sink` | no | Lakehouse writers (`jsonl`, `parquet`, `iceberg`, `iceberg-catalog-rest`, `arrow-*`) and `webfold sink`. |
| `cookie-import` | no | Read-only Chrome/Firefox cookie import via `iotadb::sqlite` (zero C SQLite build) and cookie decryptors. |
| `js-coroutines` | no | Stackful coroutines (`corosensei` in `webfold-view`) for suspending JavaScript generators (`yield`) and `await` inside the page-script interpreter. |
| `platform-auth` | no | Optional platform device login and session sync (`webfold-auth`). |
| `scan` / `scan-raw` | no | Internet-scan target planning (`scan`) and raw-socket send/recv (`scan-raw`). |
| `scanner` | no | The scanner family's extraction modules: brand-asset extraction (`brand`) and tech-stack fingerprinting (`tech_stack`); implies `scan`. Not enabled by `native`, `view`, `osint` or the defaults. |
| `sandbox` | no | Optional Linux 5.13+ Landlock filesystem sandbox (`webfold sandbox`). |

A library consumer that only needs HTML/DOM extraction, `fetch` traits, local search (`crawl_index`, `folder`, `folder_ix`, `postings`, `rrf`), and `warc` / `citation` can disable defaults (`--no-default-features`): that build depends on `webfold-core` only, with **zero** `webfold-view` in the dependency graph, zero `tokio`/`rustls`/`transport`, zero lakehouse/SQLite crates, and zero `corosensei`.

## Status

Status: preview - the crate is not published on crates.io, so build it from source, and the receipts for everything below are linked at the end of this section.

- Build: `cargo build --release`, 12 minutes on a shared 8-core build machine with 4 parallel jobs, on the pinned Rust 1.97.0; from a clean checkout on Linux x86_64, `--help`, `md`, `convert`, `search`, `ask` and `folder-search` all exit 0 (`search` and `ask` need network access)
- Packaging: `deploy/packaging/` is configured and has not been run
- Tests: `cargo test -p webfold`; the browser-tier tests in `tests/browser_acquisition_review.rs` connect to a Chromium you run over CDP (`WEBFOLD_BROWSER_CDP_URL`, [docs/BROWSER.md](docs/BROWSER.md)) and fail when none is configured
- Gates: `./tools/webfold/check.sh` and `./tools/webfold/controls.sh`; on 2026-12-08 `check.sh` was red at several steps that predate the publication (structural file-size ceilings, the frozen repair ledger's `CORE-01`, the Lean builds' timeouts, the corpus-review gates), and the publication PR records each step
- Browser engine: the in-process DOM and CDP engine implements a subset of CDP, and `Page.printToPDF` is unsupported
- Tor adapter: the adapter under `integrations/` is outside the build and untested
- Accounts: no Webfold SaaS account is needed for local use - platform `auth`, `sync` and `push` are optional (`--features platform-auth`), local credentials and Kleis secrets stay separate from platform login, and the git dependencies are public repositories under [github.com/webfold-ai](https://github.com/webfold-ai) (`iotadb-bm25` and `kleis` come from `webfold-ai/iotadb`), so nothing needs credentials to build
- In scope: fetching, extraction, conversion, crawling, search, WARC capture and replay, and the CLI, MCP and API wrappers; document conversion calls the superdocuments crate, and web-acquisition benchmarks live in webfold-bench
- Not built yet: search over screenshot history, `ask` over a local folder, a reranker, an Elasticsearch-compatible API, code go-to-definition - see [docs/SEARCH-ROADMAP.md](docs/SEARCH-ROADMAP.md) and [docs/ENGINE-RECONCILE.md](docs/ENGINE-RECONCILE.md)
- Benchmarks and results: [docs/BENCHMARKS.md](docs/BENCHMARKS.md), [RESULTS.md](docs/archive/RESULTS.md), [docs/bench-results/](docs/bench-results/) and [proof/verification.json](proof/verification.json); earlier READMEs cited review folders under `benchmarks/review/`, which are not in this checkout, so their numbers are not repeated here
- Counterexamples and open problems: [docs/ADVERSARIAL-REVIEW.md](docs/ADVERSARIAL-REVIEW.md)
- Lean proofs of selected parts: [proof/BIGINT-PROOF-STATUS.md](proof/BIGINT-PROOF-STATUS.md) and the `.lean` files in [proof/](proof/), covering extracted models rather than the whole program
- More: [docs/cli-examples.md](docs/cli-examples.md) for CLI examples, [docs/INSTALL.md](docs/INSTALL.md) for install, [docs/SELF-HOSTING.md](docs/SELF-HOSTING.md) for the API and MCP servers

## Licence

Apache-2.0. See [LICENSE](LICENSE) and [NOTICE](NOTICE). Dependencies and their licences are listed in [THIRD-PARTY-LICENSES.md](THIRD-PARTY-LICENSES.md), bundled fonts, lifted source files and stored third-party data in [THIRD-PARTY-NOTICES.md](THIRD-PARTY-NOTICES.md), and provenance in [ATTRIBUTION.md](ATTRIBUTION.md).

## Security contact

See [SECURITY.md](SECURITY.md). Report vulnerabilities privately; do not open a public issue.
