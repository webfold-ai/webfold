# webfold

Testing, benchmarking, chaos-engineering, and capacity-planning infrastructure for
[`webfold`](https://github.com/webfold-ai/webfold). Product code (the fleet pool/autoscaler/
geo-router) lives in `webfold` itself — this repo is everything that *exercises* it: load,
fault injection, tuning, and the research trail behind the numbers.

**Real deployment target** (see `bench/docs/DISTRIBUTED-HOSTING-REQUIREMENTS.md`): Tasmania
Proxmox (primary, sovereign, the 500/200 Mbps home line) + BinaryLane (Australian-owned
overflow/edge) behind a self-operated Pingora edge, with Iroh as the private worker mesh.
Cloudflare/AWS/GCP/Wasabi are **excluded on sovereignty grounds**, not deprioritized —
`bench/docs/PERFORMANCE-SWOT-CLOUDFLARE.md`'s Kitesurf comparison is an external performance
reference only, never a live option. Artifact delivery (screenshots, once built) reuses the
existing `tas-media-proxy` (imgproxy-API-compatible) rather than serving raw bytes — see
`bench/docs/MEDIA-PROXY-INTEGRATION.md`.

## Third-party data is fetched, not stored

This repo keeps the harness, scripts, adapters, small fixtures, reports and receipts. It does not keep other people's datasets or tools. Those are pinned in [`SOURCES.toml`](SOURCES.toml): where the original lives, which version, its licence, its size and its sha256. A small Rust tool, `bench-fetch`, gets them back.

```
cd bench
cargo run -p bench-fetch -- list                  # every pinned source and whether it is on disk
cargo run -p bench-fetch -- check                 # compare what is on disk with the pins (no network)
cargo run -p bench-fetch -- check --remote        # also ask the original: does it still serve the same bytes?
cargo run -p bench-fetch -- fetch lexbench        # download, verify sha256, put it back where the harness expects it
cargo run -p bench-fetch -- inventory             # every file under bench/ by class (rules in CLASSES.toml)
```

What the tool does and does not do:

- Downloads go to `bench/.cache/fetch` (set `BENCH_FETCH_CACHE` to move it). A half-finished download resumes where it stopped.
- It checks the sha256 of every file before it installs anything. If the original has moved or changed, it says so, names the entry, and installs nothing.
- It never overwrites a file you have changed. Fetched files are ignored by git.
- It never touches the network unless you run `fetch` or `check --remote`. Tests and benchmarks do not.

Files fall into classes (see `CLASSES.toml`). Only classes a and b are removed from the tree.

| Class | What | Action |
|---|---|---|
| a | Third-party data or source with a public original (Common Crawl sample, Lexbench, olmOCR scorer) | pinned in `SOURCES.toml`, removed from the tree |
| b | Binary we built from tracked source (`firecrawl-current-adapter`) | build recipe in `SOURCES.toml`, removed from the tree |
| c | Our own run outputs, reports and review bundles | kept; the review bundles are frozen evidence |
| d | Fixtures and corpora our harnesses read (ours or generated) | kept |
| e | No recoverable byte-identical original, or still frozen by a manifest | kept and listed in `SOURCES.toml` so nothing is hidden |
| h | Harness code, scripts and docs | kept |

Several suites already fetched their data on their own (`formats-fidelity-v1`, `pdf-extractors-v1`, `firecrawl-scrape-v1`, `public-benchmarks-v1`, `memory-h2h`). `SOURCES.toml` lists them as `external` entries so there is one place to look. Their own scripts and checksum files still do the work.

Git history keeps every removed file, so a clone is still large. Shrinking `.git` would mean rewriting history. That is a separate decision for the owner and this change does not do it.

## Layout

The [structured conversion harness](bench/STRUCTURED-CONVERSION.md) compares
Webfold and Firecrawl's HTML extractor on shared offline fixtures and tracks
the separate search, funding and document benchmark contracts.

Peer / competitive benchmarks (Firecrawl, Maxun, Crawl4AI, OpenSERP, Steel,
NEEDLE) live in [`bench/competitive/`](bench/competitive/) — moved here from
`webfold-ai/webfold`'s `benchmarks/competitive/` directory in 2026-09.

- `bench/docs/` — requirements, performance comparisons, SRE runbook, chaos catalogue, tuning notes.
- `bench/scripts/` — repository-level checks (`check-links.py`, see [How to check](#how-to-check)).
- `bench/` — measurement scripts and dated result logs (spbench-format where applicable).
  - `bench/competitive/` — peer benchmarks + parity contracts (see [README](bench/competitive/README.md))
- `bench/parity-harness/` — inventory of every parity/regression harness, the per-peer parity matrix,
  and the regression plan.
- `bench/peer-lanes/` — lanes designed but not yet run: TLS impersonation and stealth browsers
  ([LANES-EXTENSION](bench/peer-lanes/LANES-EXTENSION.md)), WARC/archive tools
  ([ARCHIVE-LANE](bench/peer-lanes/ARCHIVE-LANE.md)), and security-observation / CTI peers such as
  MISP, OpenCTI, ransomware.live and the onion crawlers ([CTI-LANE](bench/peer-lanes/CTI-LANE.md)),
  and internet-scale scan/grab/enrichment engines such as ZMap, ZGrab2, ZDNS, masscan, nmap,
  recog, JARM/JA4, MaxMind GeoIP and IVRE ([INTERNET-SCAN-LANE](bench/peer-lanes/INTERNET-SCAN-LANE.md)) —
  each with a `webfold-scanner` fingerprint pack in `bench/peer-lanes/packs/`.
- `bench/stealth/` — stealth surface probes, results and the stealth parity plan.
- `bench/research/` — webfold-specific findings migrated from `webfold-ai/research` (copied, not moved —
  see `bench/research/WEBFOLD-FINDINGS.md` for provenance).
- `docker-compose.yml` — the chaos stack: webfold + `rustfs` (S3 chaos target) + `toxiproxy`
  (network chaos, no host `sudo`/`NET_ADMIN` required — see `bench/docs/BREAKING-IT.md`).
  [`caretaker-chaos`](https://github.com/webfold-ai/caretaker/tree/main/caretaker-chaos) (the `faultbox` binary, merged from `webfold-ai/faultbox`) is the Webfold-native replacement for the
  toxiproxy container: same `8474` REST shape, so the `BREAKING-IT.md` recipes drop in, plus
  process/container/VM chaos beyond TCP.
- `Dockerfile` — runtime image; copies in a host-built release binary (see below for why).
- `Dockerfile.source` — from-source multi-stage build using BuildKit secret-mounted GitHub (and,
  until transport is switched, GitLab) credentials. **Untested end-to-end** — confirm before
  relying on it in CI.

## Why two Dockerfiles

webfold's Cargo dependencies are Webfold GitHub repos pinned by revision (superdocuments, apeiron,
calamine, transcode, ruler, transport, wirefold, `iotadb-bm25`, `kleis`), all public. An in-container
`cargo build` fetches them over HTTPS; `Dockerfile.source` additionally mounts a GitHub token for a
build that substitutes a private fork. (`transport`
still names hashtrinity by the internal gitlab URL; webfold's `[patch]` redirects it, but fresh
resolution contacts that host until transport is switched.) For everyday local iteration,
`Dockerfile` copies in a binary you already built on the host — zero build-time credential
problem, and it's what `docker-compose.yml` uses by default.

## Quickstart

```sh
# 1. Build the binary on the host (needs read access to the private `webfold-ai/wirefold` repo; see bench/docs/REPRODUCIBILITY.md)
cd ../webfold && CARGO_INCREMENTAL=0 cargo build --release --bin webfold -j 6

# 2. Bring up the chaos stack (webfold + rustfs + toxiproxy)
cd ../webfold-bench && docker compose up -d

# 3. Run the microbenchmarks
./bench/run-microbench.sh
```

## How to check

Run from the repository root; nothing needs a build, a private repository or a network connection.

```sh
python3 bench/scripts/check-links.py        # every relative link, anchor and file:// URL in the tracked *.md and *.json; exit 1 if any is broken
python3 bench/scripts/check-links.py --list-skipped   # also list the links it does not check, grouped by the reason it prints
```

The script checks link targets against `git ls-files` (so a file that exists only in your working tree counts as missing),
checks `file.md#heading` anchors with GitHub's slug rules, reports every `file://` target, and fails on any mention of the
internal marketing repository (this repository is meant to go public). Targets with a scheme (`http`, `https`) are not
fetched. Captured converter output and byte-pinned historical snapshots are listed under `SKIPPED` with the reason, and
links to raw review artifacts that live only inside the byte-pinned `bench/webfold/benchmarks/review-bundle` are counted
as `BUNDLED` once the manifest pins their path. The [`Evidence self-check`](.github/workflows/evidence.yml) workflow runs it
on every push and pull request, together with the JSON and harness-script checks it already had. The demo has its own
Playwright test: see [`bench/demo/au-public-docs/README.md`](bench/demo/au-public-docs/README.md).

## Where things live

webfold is one of the evidence repos in a small set. Each kind of content has exactly one home.

**Code**

| Repo | Owns | Put here |
|---|---|---|
| [`webfold`](https://github.com/webfold-ai/webfold) | Web acquisition: fetch, crawl, WARC, headless browser + CDP server, SERP/search, proxy, `webfold` CLI and `webfold-mcp` | Anything that touches the network, a browser or an archive |
| [`superdocuments`](https://github.com/webfold-ai/superdocuments) | Conversion: HTML → Markdown (`to_blocks`/`render`/`Template`), DOCX/PPTX/XLSX/XLSB/ODF/EPUB/RTF/CSV, PDF parsing + OCR fallback, `DocumentGraph` | Any bytes → Markdown/structure code. Webfold re-exports it; only legacy XLS stays in webfold |
| [`calamine-apeiron`](https://github.com/webfold-ai/calamine-apeiron) | Our calamine fork (Apeiron-backed workbook maps) | Spreadsheet-reader changes; used by webfold's XLS adapter |
| [`hashtrinity`](https://github.com/webfold-ai/hashtrinity), [`apeiron`](https://github.com/webfold-ai/apeiron) | Base data structures | One pinned revision shared by every crate above |
| [`arxiv-search`](https://github.com/webfold-ai/arxiv-search), [`youtube-transcript-mcp`](https://github.com/webfold-ai/youtube-transcript-mcp) | Public MIT MCP servers for arXiv and YouTube sources | Source-specific retrieval; webfold may consume their `-core` crates, never the reverse |

**Evidence (benchmarks, evals, chaos).** [`evaluations-documentation`](https://github.com/webfold-ai/evaluations-documentation) is the index: its `registry.toml` maps every stack layer to the bench that covers it, the command, the baseline and the pass/fail thresholds. Each bench repo keeps its raw results next to its harness:

- [`webfold`](https://github.com/webfold-ai/webfold/tree/main/bench) — web acquisition: competitive runs (Firecrawl, Crawl4AI, OpenSERP, Steel, Maxun), SERP, chaos/load, capacity; also the published conversion write-up (`bench/STRUCTURED-CONVERSION.md`, Tracks A–F)
- [`superdocuments-bench`](https://github.com/webfold-ai/superdocuments-bench) — conversion and OCR quality/latency (new conversion benchmarks go here)
- [`caretaker-spbench`](https://github.com/webfold-ai/caretaker/tree/main/caretaker-spbench) (the `spbench` binary, merged from `webfold-ai/spbench`) — the runner behind the conversion tracks (`caretaker-spbench/lanes/webfold-structured/run.sh`) and persona-driven CDP task benchmarks
- [`caretaker-chaos`](https://github.com/webfold-ai/caretaker/tree/main/caretaker-chaos) (`faultbox`) — fault injection: toxiproxy-compatible TCP chaos proxy plus process/container/VM chaos, used for the failure mode of every layer
- [`hashtrinity-bench`](https://github.com/webfold-ai/hashtrinity-bench) — base data structures (tables, maps, signature hashing)
- [`iotadb-bench`](https://github.com/webfold-ai/iotadb-bench) — iotadb store, ontology CRDT, replication, ClickBench-style analytics
- [`relayfold-bench`](https://github.com/webfold-ai/relayfold-bench) — proxy load and latency vs nginx and others
- [`memorybench`](https://github.com/webfold-ai/memorybench) — memory, retrieval, long-context
- [`web-search-bench`](https://github.com/webfold-ai/web-search-bench) — web search and deep-research federation (WANDR, WideSearch, DeepSearchQA, Find-All Company, webarena, …)
- [`agent-evals`](https://github.com/webfold-ai/agent-evals) — model evals (code, reasoning, safety, vision, …)

**Claims.** Positioning, pitch and investor material is kept outside these repositories; every number it quotes links to a result file in one of the repos above.

Rule of thumb: code lives where its dependencies are lightest, numbers live in a bench repo next to the raw results (indexed by evaluations-documentation), and claims live in that material, pointing at those numbers.

The HTML and document conversion tracks in [`bench/STRUCTURED-CONVERSION.md`](bench/STRUCTURED-CONVERSION.md)
(Tracks A–D) measure code that now lives in superdocuments (webfold re-exports it); new conversion
benchmarks go to [`superdocuments-bench`](https://github.com/webfold-ai/superdocuments-bench). Each bench
crate pins webfold by revision, so a result names the exact code it measured.

## Measured baseline (2026-09-20, this repo's first commit)

Real numbers, this machine (16-core / 15GB RAM Linux, not a standardized cloud instance —
treat as directional, re-measure on the target deployment host before quoting externally):

| Path | Peak RSS | Wall time | CPU time |
|---|---|---|---|
| `webfold scrape` (byte-scan extraction) | 14.9 MB | 90ms | ~20ms |
| `webfold headless run` (DOM+JS engine, one-shot) | 7.1 MB | 90ms | <10ms |
| `webfold headless serve` (warm, idle, per instance) | 5.4–5.5 MB | — | — (17 threads) |

Full log: `bench/measured-2026-09-20.md`.
