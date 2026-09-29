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

`cargo add`/`cargo build` require access to internal `gitlab.tas.twn.network` dependencies
(`transcode`, `ruler`, `hashtrinity`, `bedrock`). If you don't have that access, grab a
prebuilt binary instead — no toolchain, no internal repos needed:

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

- **Zero system dependencies for core extraction** — HTML → markdown is pure string ops. No browser, no DOM, no crate deps for the library path. `curl`/`gunzip`/`pdffold` are optional process boundaries for specific input formats.

- **111× faster than Obscura** on the same workload (see Benchmarks).

---

## Benchmarks

For a current, fixture-level comparison of structured HTML conversion and a
capability inventory, see [Structured conversion](docs/STRUCTURED-CONVERSION.md)
and the [Webfold benchmark harness](../webfold-bench/bench/STRUCTURED-CONVERSION.md).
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
  ├── crawl(urls)                 # multi-page with shared boilerplate removal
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
├── lib.rs        — Webfold struct, to_blocks, render, Template, ChunkSeed
├── fetch.rs      — FetchBackend trait + NativeFetcher (tokio+rustls)
├── headless.rs   — Headless browser (page goto, DOM, query, click)
├── engine.rs     — Browser engine (substrate + lift + fold + syscall)
├── cdp.rs        — CDP WebSocket server (Puppeteer/Playwright compatible)
├── proxy.rs      — Intercepting HTTP/HTTPS forward proxy
├── dom.rs        — DOM tree construction
├── lift.rs       — JS expression AST lifting
├── fold.rs       — Constant folding and structural analysis
├── stealth.rs    — Browser fingerprint spoofing (canvas, webgl, webrtc, …)
├── substrate.rs  — Term substrate value types
├── syscall.rs    — Engine syscall table
└── main.rs       — CLI: scrape, crawl, headless, proxy, warc, batch, …
```

---

## Related Projects

The fold-family from [Ptyktos](https://github.com/Ptyktos):

- **[chunkfold](https://github.com/Ptyktos/chunkfold)** — zero-dependency semantic chunking for RAG pipelines. Indexes markdown seams once, then each chunk read is O(1).
- **[pdffold](https://github.com/Ptyktos/pdffold)** — PDF to clean markdown. No system deps, no server, single binary.
- **[sdirstat](https://github.com/Ptyktos/sdirstat)** — disk usage with scatter plots. TUI, CSV export, no ncurses.
- **[termfold](https://github.com/Ptyktos/termfold)** — Unicode text segmentation (UAX #14) with zero dependencies. Used by webfold's chunking.

---

## License

MIT. See [LICENSE-MIT](LICENSE-MIT).
