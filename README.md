# webfold

Websites bury useful information in clutter and teams waste time copying it by hand. Webfold turns pages into clean text that people and AI can use.

The measured speedups below apply to specific conversion and archive workloads. They are not a claim about every website, the full Firecrawl service, or electricity and hosting costs.

![webfold social preview](assets/social-card.png)

> Platform-agnostic web extraction. URL to clean markdown in one streaming pass. CDP server. Zero-dep core.

---

## Quick Start

```rust
use webfold::fetch::native::NativeFetcher;
use webfold::Webfold;

let w = Webfold::new(NativeFetcher::new());
let md = w.scrape("https://example.com/").await.unwrap();
```

```bash
cargo add webfold
```

Or use the binary:

```bash
webfold scrape https://example.com        # one page → markdown
webfold crawl https://site.com --max 50   # crawl + delta chrome removal
webfold headless serve                    # CDP WebSocket server
webfold proxy                             # intercepting HTTP proxy
```

---

## Prebuilt Binaries

`cargo build` needs read access to the private Ptyktos GitHub repositories this crate depends on
(`superdocuments`, `hashtrinity`, `apeiron`, `calamine-apeiron`, `transcode`, `ruler`,
`transport`), each pinned to a revision in `Cargo.toml`. `transport` still names hashtrinity by
the internal `gitlab.tas.twn.network` URL; the `[patch]` in `Cargo.toml` redirects it to the same
GitHub revision, but fresh dependency resolution still contacts that host until `transport` (and
`relayfold` under it) are switched to the GitHub URL. Without that access, grab a prebuilt binary
instead — no toolchain, no internal repos needed:

**[Releases →](https://github.com/Ptyktos/webfold/releases)**

```bash
# Linux, dynamically linked (glibc)
curl -LO https://github.com/Ptyktos/webfold/releases/download/v0.1.0/webfold-v0.1.0-x86_64-unknown-linux-gnu.tar.gz
tar xzf webfold-v0.1.0-x86_64-unknown-linux-gnu.tar.gz

# Linux, static (musl) — no glibc version dependency, works on any distro
curl -LO https://github.com/Ptyktos/webfold/releases/download/v0.1.0/webfold-v0.1.0-x86_64-unknown-linux-musl.tar.gz
tar xzf webfold-v0.1.0-x86_64-unknown-linux-musl.tar.gz
```

Each archive contains `webfold` (CLI), `webfold-mcp` (MCP server), and `flaresolverr`
(Cloudflare challenge solver). Windows builds are currently blocked — `modelfold`
(pulled in transitively via `bedrock` -> `memoryfold` -> `sangsec`) uses
`std::os::unix::io::AsRawFd` unconditionally in `src/medical/knee.rs`, with no
`cfg(unix)` gate. Two earlier Windows blockers in this same chain (`hashtrinity`'s
`sync/tls.rs`, `sangsec`'s ungated `indymilter`/talon-milter deps) are already fixed.
macOS builds haven't been attempted (no macOS SDK/toolchain in the build environment).

---

## Features

- **Platform-agnostic** — works on any platform via the `FetchBackend` trait. Native (tokio+rustls) is default; build with `--no-default-features` for WASM/Workers with a custom backend.

- **One streaming pass** — `to_blocks` walks the HTML bytes once, slices tag names and attributes (no allocation, no token stream), emits markdown blocks. URL → clean markdown in ~150ms (measured against twn.systems).

- **CDP WebSocket server** — `webfold headless serve` starts a full Playwright/Puppeteer-compatible CDP endpoint. Supports 20+ domains (Page, DOM, Runtime, Network, Input, etc.), event streaming, and `Runtime.evaluate`.

- **BrowserContext isolation** — proven by 89 tests across the engine, CDP, headless, proxy, lift, fold, syscall, and substrate modules.

- **Intercepting HTTP/HTTPS proxy** — Caido-shaped forward proxy with request/response interception, block/pause rules, and traffic logging.

- **Threat/friction model** — from `UniversalThreat` proofs, codified in `THREATMODEL.md`. Every feature has an explicit trust boundary.

- **No browser for core extraction** — HTML → markdown (`to_blocks`/`render`, re-exported from [`superdocuments`](https://github.com/Ptyktos/superdocuments)) is a single pass of string scanning: no browser, no DOM. Office/ebook/PDF conversion also comes from superdocuments. `curl`/`gunzip` are optional process boundaries for specific inputs.

- **111× faster than Obscura** on the same workload (see Benchmarks).

---

## Benchmarks

Benchmarks and their raw results live outside this repo: web acquisition and competitive runs in
[`webfold-bench`](https://github.com/Ptyktos/webfold-bench) (the `benchmarks/competitive/` tree that
used to live here moved there), conversion quality in
[`superdocuments-bench`](https://github.com/Ptyktos/superdocuments-bench). For a current,
fixture-level comparison of structured HTML conversion and a capability inventory, see
[Structured conversion](docs/STRUCTURED-CONVERSION.md) and the
[benchmark write-up](https://github.com/Ptyktos/webfold-bench/blob/main/bench/STRUCTURED-CONVERSION.md):
on Firecrawl's 54 `html-extractor` fixtures, conversion is about 5× faster hot (14.0 µs vs
70.5 µs median) with a quality deficit (0.955 vs 1.000; the remaining leaks are class-named ad
banners).
The figures below are historical measurements on different workloads and are
not the Firecrawl `html-extractor` comparison.

Single-page extraction (twn.systems):

| Tool | Time | Output quality |
|---|---|---|
| **webfold** (native) | **154 ms** | clean markdown, no chrome |
| curl \| html2text | 150 ms | raw text, no structure |
| Obscura | 16.7 s | full browser render |

Crawl throughput (Common Crawl WARC, 30,084 pages):

| Tool | pages/s |
|---|---|
| **webfold** raw WARC, 16 threads | **10,597** |
| **webfold** raw WARC, 1 thread | 1,443 |
| **webfold** warmed 2,000-file batch | 3,056 |
| Firecrawl `html-to-markdown` | 229 |
| trafilatura | 64 |
| html2text | 63 |

Webfold is **46× Firecrawl**, **166× trafilatura**, **168× html2text** on the same corpus.

---

## Playwright / Puppeteer

Start the CDP server:

```bash
webfold headless serve --stealth
```

Then connect from any CDP client:

```js
// Puppeteer
const browser = await puppeteer.connect({
  browserWSEndpoint: 'ws://127.0.0.1:9222'
});

// Playwright
const browser = await playwright.chromium.connectOverCDP(
  'ws://127.0.0.1:9222'
);
```

The server supports Page.navigate, Runtime.evaluate, DOM.getDocument, Input.dispatchMouseEvent, and 20+ other domains. Events (load, console, network) stream over the WebSocket.

---

## Architecture

```
Webfold<B: FetchBackend>          # generic over any fetch backend
  ├── scrape(url)                 # one page → markdown
  ├── crawl(urls)                 # multi-page with template fold
  └── backend()                   # access the fetch impl

FetchBackend trait                # one operation: fetch(url, options) → Response
  ├── NativeFetcher               # tokio + rustls (default, feature = "native")
  └── YourCustomBackend           # WASM, Workers, test mock, …
```

Feature gates:

| Feature | Enabled by default | Provides |
|---|---|---|
| `native` | yes | `NativeFetcher`, CDP server, headless browser, proxy, tokio runtime |
| *(none)* | — | Core extraction (`to_blocks`/`render`/`chunk`), `FetchBackend` trait |

Module layout:

```
src/
├── lib.rs        — Webfold struct; re-exports to_blocks/render/Template/ChunkSeed from superdocuments::html
├── document.rs   — superdocuments::document re-export + the legacy XLS adapter (calamine-apeiron)
├── fetch.rs      — FetchBackend trait + NativeFetcher (tokio+rustls)
├── headless.rs   — Headless browser (page goto, DOM, query, click)
├── engine.rs     — HashTrinity browser engine (substrate + lift + fold + syscall)
├── cdp.rs        — CDP WebSocket server (Puppeteer/Playwright compatible)
├── proxy.rs      — Intercepting HTTP/HTTPS forward proxy
├── dom.rs        — DOM tree construction
├── lift.rs       — HashTrinity term lifting
├── fold.rs       — Signature folding (content/chrome split)
├── stealth.rs    — Browser fingerprint spoofing (canvas, webgl, webrtc, …)
├── substrate.rs  — Term substrate value types
├── syscall.rs    — Engine syscall table
└── main.rs       — CLI: scrape, crawl, headless, proxy, warc, batch, …
```

---

## Related Projects

The fold-family from [Ptyktos](https://github.com/Ptyktos):

- **[chunkfold](https://github.com/Ptyktos/chunkfold)** — zero-dependency semantic chunking for RAG pipelines. Certifies markdown seams once, then each chunk read is O(1).
- **[superdocuments](https://github.com/Ptyktos/superdocuments)** — the HTML, document and PDF conversion webfold uses (see "Where things live").
- **[pdffold](https://github.com/Ptyktos/pdffold)** — PDF to clean markdown. No system deps, no server, single binary.
- **[sdirstat](https://github.com/Ptyktos/sdirstat)** — disk usage with scatter plots. TUI, CSV export, no ncurses.
- **[termfold](https://github.com/Ptyktos/termfold)** — Unicode text segmentation (UAX #14) with zero dependencies. Used by webfold's chunking.

---

## Where things live

Webfold is one repo in a small set. Each kind of content has exactly one home.

**Code**

| Repo | Owns | Put here |
|---|---|---|
| [`webfold`](https://github.com/Ptyktos/webfold) | Web acquisition: fetch, crawl, WARC, headless browser + CDP server, SERP/search, proxy, `webfold` CLI and `webfold-mcp` | Anything that touches the network, a browser or an archive |
| [`superdocuments`](https://github.com/Ptyktos/superdocuments) | Conversion: HTML → Markdown (`to_blocks`/`render`/`Template`), DOCX/PPTX/XLSX/XLSB/ODF/EPUB/RTF/CSV, PDF parsing + OCR fallback, `DocumentGraph` | Any bytes → Markdown/structure code. Webfold re-exports it; only legacy XLS stays in webfold |
| [`calamine-apeiron`](https://github.com/Ptyktos/calamine-apeiron) | Our calamine fork (Apeiron-backed workbook maps) | Spreadsheet-reader changes; used by webfold's XLS adapter |
| [`hashtrinity`](https://github.com/Ptyktos/hashtrinity), [`apeiron`](https://github.com/Ptyktos/apeiron) | Base data structures | One pinned revision shared by every crate above |
| [`arxiv-search`](https://github.com/Ptyktos/arxiv-search), [`youtube-transcript-mcp`](https://github.com/Ptyktos/youtube-transcript-mcp) | Public MIT MCP servers for arXiv and YouTube sources | Source-specific retrieval; webfold may consume their `-core` crates, never the reverse |

**Evidence (benchmarks, evals, chaos).** [`ptyktos-evals`](https://github.com/Ptyktos/ptyktos-evals) is the index: its `registry.toml` maps every stack layer to the bench that covers it, the command, the baseline and the pass/fail thresholds. Each bench repo keeps its raw results next to its harness:

- [`webfold-bench`](https://github.com/Ptyktos/webfold-bench) — web acquisition: competitive runs (Firecrawl, Crawl4AI, OpenSERP, Steel, Maxun), SERP, chaos/load, capacity; also the published conversion write-up (`bench/STRUCTURED-CONVERSION.md`, Tracks A–F)
- [`superdocuments-bench`](https://github.com/Ptyktos/superdocuments-bench) — conversion and OCR quality/latency (new conversion benchmarks go here)
- [`spbench`](https://github.com/Ptyktos/spbench) — the runner behind the conversion tracks (`webfold-structured/run.sh`) and persona-driven CDP task benchmarks
- [`faultbox`](https://github.com/Ptyktos/faultbox) — fault injection: toxiproxy-compatible TCP chaos proxy plus process/container/VM chaos, used for the failure mode of every layer
- [`hashtrinity-bench`](https://github.com/Ptyktos/hashtrinity-bench) — base data structures (tables, maps, signature hashing)
- [`sangdb-bench`](https://github.com/Ptyktos/sangdb-bench) — sangdb store, ontology CRDT, replication, ClickBench-style analytics
- [`relayfold-bench`](https://github.com/Ptyktos/relayfold-bench) — proxy load and latency vs nginx and others
- [`memorybench`](https://github.com/Ptyktos/memorybench) — memory, retrieval, long-context
- [`web-search-bench`](https://github.com/Ptyktos/web-search-bench) — web search and deep-research federation (WANDR, WideSearch, DeepSearchQA, Find-All Company, webarena, …)
- [`agent-evals`](https://github.com/Ptyktos/agent-evals) — model evals (code, reasoning, safety, vision, …)

**Claims.** [`web-agents-marketing`](https://github.com/Ptyktos/web-agents-marketing) holds positioning, pitch and investor material; every number it quotes links to a result file in one of the repos above.

Rule of thumb: code lives where its dependencies are lightest, numbers live in a bench repo next to the raw results (indexed by ptyktos-evals), and claims live in `web-agents-marketing` pointing at those numbers.

Examples that tie webfold to other Ptyktos crates (verdict, tcofold) live in
[`integrations/`](integrations/), a separate workspace, so their dependency trees never resolve
on a plain webfold build.

---

## License

Functional Source License 1.1 with Apache 2.0 future license (FSL-1.1-ALv2). See [LICENSE](LICENSE).
