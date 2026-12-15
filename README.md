# webfold

Webfold is one Rust engine for the web, in three faces - **Engine**, **Crawl** and **Audit** - shipped as a CLI, a library, an MCP server and an HTTP API.

## The three faces

### Engine - read any page or document as clean Markdown

The engine fetches a page, keeps the content and drops the chrome, and converts office documents to the same Markdown blocks so one chunker and one index cover everything. It also answers search over the web, a site or a saved folder, and the same core backs the `webfold` CLI, the Rust library, `webfold-mcp` and `webfold-api`.

```sh
cargo build --release
./target/release/webfold md https://example.com/post
./target/release/webfold folder-search . "rotate wal segment" -n 5
```

Measured: main-content extraction scores **F1 0.8608** on WCXB's held-out test split; document conversion is **5.95x** faster than anydoc on the public fixture set (hot median, 45 fixtures); extracting the committed example corpus runs at about **600 docs/s** on four cores, one process per document (three-round medians 536-612 across re-runs); the CDP server starts in **7 ms** against headless Chrome's **102 ms**, and serves **8.3x** the concurrent tasks with **37.8x** less memory and **13.8x** less CPU (re-run 2026-12-14 on Chromium 156). On the Lexbench Headless Browser suite it runs - **1,928 tasks** in 18 subsets, k=1 - it passes **1,925**, where Chrome for Testing 151.0.7922.47 passes **1,928** (2026-12-15; [receipts](benchmarks/rerun/2026-12-15/lexbench/README.md)).

### Crawl - follow a site politely and keep what you read

The crawler follows robots.txt and the destination policy, identifies itself honestly, and writes every page it reads to WARC so a capture can be replayed. It also maps sitemaps, fetches in bulk, and archives a page's full HTTP exchange with one command.

```sh
./target/release/webfold crawl https://example.com
./target/release/webfold capture https://example.com -o page.warc.gz
./target/release/webfold replay page.warc.gz --out audit.html
```

Measured: **11.74x** Crawl4AI's throughput on the T2 local-HTTP lane (**90.55** against **8.19 docs/s**, 250/250 pages on both; 2026-09-15 run - the 2026-12-14 re-run is recorded in [benchmarks/](benchmarks/README.md)); **5.1 pages/s** with per-host politeness enforced at 100 ms.

### Audit - check what came back, and prove it

The audit face runs SEO and accessibility rules over the same engine and reports each finding against the page it came from. Capture and replay join the archived HTTP exchange with the canonical extraction, so a finding can be re-read from the bytes that produced it.

```sh
cargo build --release -p webfold-seo
./target/release/webfold-seo seo-audit https://example.com
./target/release/webfold verify https://example.com
```

Measured: **105 of 105** axe-core 4.14.0 accessibility rules implemented by the Rust port; **1,158 of 1,158** incumbent rule entries mapped across eight families; **8 of 8** seeded accessibility defects found live, agreeing with Chrome on 6 of 6 fixtures.

Every number above, with its command, fixtures, machine, date and committed raw output: [benchmarks/](benchmarks/README.md).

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

`webfold capture <url> -o page.warc.gz` writes a WARC archive, `webfold replay page.warc.gz --out audit.html` joins it with the canonical extraction into one audit file, and `webfold dump page.warc.gz out/` pulls the records back out. When a page needs JavaScript, point webfold at a Chromium you run over CDP (`WEBFOLD_BROWSER_CDP_URL`, [docs/BROWSER.md](docs/BROWSER.md)); the browser stays your choice and your sandbox.

## Cargo features

Default features are `native`, `bundled-fonts`, `osint`, `view`, `secrets`, and `js-coroutines`. Heavy sink, cookie-store, and platform surfaces are opt-in and stay out of `native` (and out of a `--no-default-features` core library build).

| Feature | Default | What it enables |
|---|---:|---|
| `native` | yes | Async runtime (`tokio`), native HTTP/TLS (`transport`, `rustls`), `webfold-core/native`, native API binaries. Does **not** pull lakehouse sinks, SQLite, `corosensei`, or `webfold-view`. |
| `bundled-fonts` | yes | Twelve subset Liberation Fonts faces compiled into `webfold-view` for `render::render_page`. |
| `osint` | yes | OSINT faces and collection doctrine (`policy`, `corpus::source`). |
| `view` | yes | Pulls the standalone `webfold-view` crate (`a11y`, `cdp`, `css`, `engine`, `layout`, `pdf_out`, `profile`, `render`, `syscall`, `view`, `webmcp`, with its own `src/crates/webfold-view/THREAT-MODEL.md`) plus `mcp`, `workflow`, and the `webfold` / `webfold-mcp` / `flaresolverr` / `view_*` binaries. |
| `secrets` | yes | Sealed secrets (`kleis`) and TOTP (`webfold::secrets`, `webfold::totp`, `webfold totp`, `webfold secret-put`; implies `view` via `webfold-view/secrets`). |
| `sink` | no | Lakehouse writers (`jsonl`, `parquet`, `iceberg`, `iceberg-catalog-rest`, `arrow-*`) and `webfold sink`. |
| `cookie-import` | no | Read-only Chrome/Firefox cookie import via `iotadb::sqlite` (zero C SQLite build) and cookie decryptors. |
| `js-coroutines` | yes | Stackful coroutines (`corosensei` in `webfold-view`) for suspending JavaScript generators (`yield`) and `await` inside the page-script interpreter. On in the CLI binaries by default; the library never requires it (`--no-default-features` builds without it). |
| `platform-auth` | no | Optional platform device login and session sync (`webfold-auth`). |
| `scan` / `scan-raw` | no | Internet-scan target planning (`scan`) and raw-socket send/recv (`scan-raw`). |
| `scanner` | no | The scanner family's extraction modules: brand-asset extraction (`brand`) and tech-stack fingerprinting (`tech_stack`); implies `scan`. Not enabled by `native`, `view`, `osint` or the defaults. |
| `sandbox` | no | Optional Linux 5.13+ Landlock filesystem sandbox (`webfold sandbox`). |

A library consumer that only needs HTML/DOM extraction, `fetch` traits, local search (`crawl_index`, `folder`, `folder_ix`, `postings`, `rrf`), and `warc` / `citation` can disable defaults (`--no-default-features`): that build depends on `webfold-core` only, with **zero** `webfold-view` in the dependency graph, zero `tokio`/`rustls`/`transport`, zero lakehouse/SQLite crates, and zero `corosensei`.

## Status

Webfold is Apache-2.0 source that you build yourself; the crate is not published on crates.io.

- Build: `cargo build --release`, 12 minutes on a shared 8-core build machine with 4 parallel jobs, on the pinned Rust 1.97.0; from a clean checkout on Linux x86_64, `--help`, `md`, `convert`, `search`, `ask` and `folder-search` all exit 0 (`search` and `ask` need network access)
- Packaging: `deploy/packaging/` is configured and has not been run
- Tests: `cargo test -p webfold`; the browser-tier tests in `tests/browser_acquisition_review.rs` connect to a Chromium you run over CDP (`WEBFOLD_BROWSER_CDP_URL`, [docs/BROWSER.md](docs/BROWSER.md)) and fail when none is configured
- Gates: `./tools/webfold/check.sh` and `./tools/webfold/controls.sh`; on 2026-12-08 `check.sh` was red at several steps that predate the publication (structural file-size ceilings, the frozen repair ledger's `CORE-01`, the Lean builds' timeouts, the corpus-review gates), and the publication PR records each step
- Browser engine: the in-process DOM and CDP engine implements a subset of CDP, and `Page.printToPDF` is unsupported
- Tor adapter: the adapter under `integrations/` is outside the build and untested
- Accounts: no Webfold SaaS account is needed for local use - platform `auth`, `sync` and `push` are optional (`--features platform-auth`), local credentials and Kleis secrets stay separate from platform login, and the git dependencies are public repositories under [github.com/webfold-ai](https://github.com/webfold-ai) (`iotadb-bm25` and `kleis` come from `webfold-ai/iotadb`), so nothing needs credentials to build
- Scope: fetching, extraction, conversion, crawling, search, WARC capture and replay, and the CLI, MCP and API wrappers; document conversion calls the superdocuments crate
- Open problems and counterexamples: [docs/ADVERSARIAL-REVIEW.md](docs/ADVERSARIAL-REVIEW.md), [docs/SEARCH-ROADMAP.md](docs/SEARCH-ROADMAP.md) and [docs/ENGINE-RECONCILE.md](docs/ENGINE-RECONCILE.md)
- Lean proofs of selected parts: [proof/BIGINT-PROOF-STATUS.md](proof/BIGINT-PROOF-STATUS.md) and the `.lean` files in [proof/](proof/), covering extracted models rather than the whole program
- Benchmarks: [benchmarks/](benchmarks/README.md) - every number with its command, fixtures, machine, date and raw output
- More: [docs/cli-examples.md](docs/cli-examples.md) for CLI examples, [docs/INSTALL.md](docs/INSTALL.md) for install, [docs/SELF-HOSTING.md](docs/SELF-HOSTING.md) for the API and MCP servers

## Licence

Apache-2.0. See [LICENSE](LICENSE) and [NOTICE](NOTICE). Dependencies and their licences are listed in [THIRD-PARTY-LICENSES.md](THIRD-PARTY-LICENSES.md), bundled fonts, lifted source files and stored third-party data in [THIRD-PARTY-NOTICES.md](THIRD-PARTY-NOTICES.md), and provenance in [ATTRIBUTION.md](ATTRIBUTION.md).

## Security contact

See [SECURITY.md](SECURITY.md). Report vulnerabilities privately; do not open a public issue.
