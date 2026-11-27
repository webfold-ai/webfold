# webfold

Webfold is a search engine for everything you need to find, not only the web. One Rust
library, CLI, MCP server and self-hostable API search the open web, a site, a folder on
disk, documents, papers, social platforms, public records and archives, and answer with
citations. Underneath is the content extraction it started with: converting HTML and
documents to Markdown and removing repeated blocks across pages.

## What it searches

Status is what exists in this repository today. "Partial" says what is missing.

| You want to search | Command or surface | Status |
|---|---|---|
| The open web | `webfold search`, `webfold serp`, `/v1/search` in `webfold-api`, the `webfold-mcp` tools | shipped |
| The web, with an answer and citations | `webfold ask <query>`: several engines, reads the top pages, ranks passages, quotes sources (an LLM is optional) | shipped |
| One site | `webfold index crawl\|search\|map\|resolve`, `webfold crawl`, `webfold bulk` | shipped |
| A folder on your disk (what Elasticsearch-style autoindexers are used for) | `webfold folder-search <dir> <query>`: BM25 passages, `--regex` for exact matching, `--semantic` to fuse embedding similarity (needs an embedding endpoint), `serve` for a resident index | shipped; no code-aware `def` search, no non-text sources yet |
| Documents | `webfold convert`, `pdf`, `chunk`, EPUB walk, OCR | shipped |
| Papers | `webfold arxiv search\|get` | shipped |
| Social platforms | `webfold social read\|search\|crawl` | shipped |
| People, networks, public records | `webfold osint ip\|phone\|username`, `webfold username` | shipped |
| Archives | `webfold warc`, `capture`, `replay` | shipped |
| Datasets | `webfold dataset-extract`, `dataset-url` | shipped |
| What is on a rendered page | `webfold scrape --render --screenshot`, `webfold view <url> --kind ...` | shipped for one page at a time |
| Search quality | `webfold search-eval` against a labelled query set | shipped |

Not built yet, so do not assume it: a searchable memory of past screenshots, `ask` over a
local folder or corpus (the corpus types exist, the handlers do not), a reranker, an
Elasticsearch-compatible HTTP API, and code go-to-definition over a folder. The plan and the
gaps are in [ENGINE-RECONCILE.md](docs/ENGINE-RECONCILE.md) and
[SEARCH-ROADMAP.md](docs/SEARCH-ROADMAP.md).

## Self-hosted search and crawl

The `webfold-api` binary serves authenticated `/v1/search` and `/v1/crawl` with
scope-private durable storage in [iotaDB](https://github.com/webfold-ai/iotadb).
It runs without the SaaS platform, billing, identity services, or a SearXNG sidecar.
See [self-hosting](docs/SELF-HOSTING.md) for builds, startup, security, persistence,
and the core/hosted ownership boundary.

## Measured HTML conversion

On the 54 public fixtures from Firecrawl's **Rust `html-extractor`** at
`0a2b7432a20e356c2254f17e1b0acb2e79d88917`, both implementations pass all
211 expected-line/forbidden-phrase assertions across the **52 asserted fixtures**.
Two fixtures have no quality assertions. These are development/regression
fixtures; fixes were made against them.

A [complete-output review](benchmarks/review/corpus/README.md) subsequently
found six malformed tables and one extra code blank line that those assertions
missed. The [repair-wave capture](benchmarks/review/repairs/README.md) passes all
785 declared source checkpoints on all 54 fixtures. The comparator passes
738/785 on 40/54 complete fixtures; both converters pass the original 211
assertions. These are AI-authored development checks, with policy-dependent
byline retention.

A broader [live-page review](benchmarks/review/live-pages/README.md) retains all
1,000 outcomes from Firecrawl's published URL dataset, paired conversion on
646 current static HTML responses, and 24 browser captures with screenshots.
The frozen baseline exposes useful content loss, shared highlighted-code
corruption and excess chrome. A historical first repair replay preserves all 1,000 static
outcomes and runs both converters on the same 646 saved static HTML inputs and
48 browser DOM snapshots: 1,388 calls, with no failed invocation. Webfold changes
215 static outputs and reduces successful empty outputs from 58 to 53, recovering
nonempty output for IDs 158, 208, 258, 511 and 849 without a newly empty case.
Nonempty output does not establish correctness. Screenshots are snapshots, not
golden labels; these exploratory results do not establish overall accuracy,
hosted-service parity or a timing improvement.

The [original 58-case tracker](benchmarks/review/repairs/empty-wave6/perf-cut/original58.json)
keeps every originally empty static result. The frozen replay leaves
**47/58 empty outputs**, with no newly empty case. The eleven nonempty results
include booking catalogue text (97), a video description (455), and photo-story
text (710). Login text (11) does not recover the requested press release; 849 is
a parked-domain response, and 455 does not contain the requested comment.
The [pre-merge source review](benchmarks/review/repairs/empty-wave6/README.md)
retains all remaining shells, challenges, redirects and the zero-byte input.
The explicit zero-empty gate remains red.

The pre-merge [fresh requested-content report](benchmarks/review/repairs/recovery-native-trace/cumulative-native-final/report.json)
verifies **15 of those 47 original URLs**, leaving **32 unresolved**, through
actual Webfold acquisition. This is a historical result for the accepted pre-merge
source cut; the merged source still needs its fresh gates and report. Each accepted case satisfies a finite, source-backed
content contract and retains its output, source, route and runtime identity.
Explicit Chromium capture supports same-origin frames, bounded scrolling and
ordinary disclosure panels. These observations do not replace frozen inputs or
establish whole-page completeness. Native JSON acquisition retains the observed terminal
URL, original operation selector and exact page/specification bytes from the same
execution; case977 passes the selected-operation contract. The fresh
zero-unresolved gate remains red.

The preceding fresh-page track retains 70 captured observations, including repeat
captures and a linked frame. All 350 converter calls exit zero. Explicit library
options retain literal ARIA-hidden text or non-control form text when requested;
they recover a Terraform article (295) and product price/pickup text (651) from
later DOM captures. A live native `scrape_tiered` test also acquires the selected
API operation for case977 from its public OpenAPI specification. These additional
inputs do not replace the frozen sources or reduce the original47 count.
Nonempty text and source retention do not establish independent webpage accuracy.
The wave adds no hosted-service parity or current speed claim.

| Measurement | Webfold | Rust html-extractor |
|---|---:|---:|
| Hot conversion, lower median of 54 fixture medians | 4.601 µs | 17.829 µs |
| Fresh-process conversion, same aggregation | 0.371781 ms | 4.021488 ms |
| Perfect asserted fixtures | 52/52 | 52/52 |

**Historical measured scope:** five separate runs on `leviathan`, Intel Core i9-14900KF,
CPU 8 affinity; two warmups, seven samples, 50 conversions per hot sample.
Hot timing excludes input loading. Fresh-process timing includes startup and
input reading with a warm OS cache. The table takes the median of five per-run aggregates. Hot aggregate ranges are
4.580–4.627 µs and 17.772–17.914 µs. Source hashes, commands and raw samples are
in the [measurement manifest](benchmarks/review/h2h/manifest.json). The earlier
receipt remains in [`proof/verification.json`](proof/verification.json). These measurements cover
HTML conversion, not the hosted Firecrawl service, networking or browser rendering.
Later byte-identical repeats varied with observed heavy host load; both cohorts
are retained in the manifest. CPU affinity was not exclusive, and no confidence
interval is claimed. The assertion score is not a measure of complete Markdown fidelity; the
[adversarial review](docs/ADVERSARIAL-REVIEW.md) records counterexamples.
All timing results above predate the current repair source. The repair wave has
not been timed under this protocol. A separate [five-round 5 MB table measurement](benchmarks/review/repairs/README.md#scoped-performance-repair) records the scoped performance repair.

## Use

Build the CLI from this checkout:

```sh
cargo build --release
./target/release/webfold md saved-page.html
./target/release/webfold scrape https://example.com
./target/release/webfold scrape https://example.com --render --recovery-json --screenshot
./target/release/webfold convert report.docx
./target/release/webfold headless serve 9222 --stealth
./target/release/webfold view https://example.com --kind title
./target/release/webfold osint ip 1.1.1.1
./target/release/webfold folder-search . "rotate wal segment" -n 5
WEBFOLD_EMBED_BASE_URL=http://127.0.0.1:8082/v1 ./target/release/webfold folder-search . "how are logs rotated" --semantic
./target/release/webfold dataset-url "sea level rise"          # Google Dataset Search URL to open yourself (no API)
./target/release/webfold dataset-extract saved-page.html --url https://example.org/d/1   # schema.org Dataset records
# MCP dataset_crawl / dataset_search / dataset_show: docs/DATASETS.md
```

Native `--render` connects to a Chromium you run, over CDP (`WEBFOLD_BROWSER_CDP_URL`
or `--browser <endpoint>`); webfold never launches a browser and does not need one for
anything else ([docs/BROWSER.md](docs/BROWSER.md)). Each request gets a fresh isolated
browser context. Repeatable `--wait-for` and `--wait-selector` set content readiness.
`--scroll-document` and `--expand-disclosures` spend the same action budget as
navigation; `--document-selector` selects observed article regions.
`--include-link-labels` opts into public HTTP(S) link-button labels outside forms.
The [pipeline](docs/EXTRACTION-PIPELINE.md#explicit-chromium-acquisition) records
bounds and policies. Captures retain actual output, status, final URL and viewport
screenshots; requested-content contracts decide recovery separately.

Library conversion requires no browser process:

```rust
let blocks = webfold::to_blocks("<h1>Hello</h1><p>World</p>", "https://example.com/");
let (markdown, kept, dropped) = webfold::render(&blocks, None, 1);
```

The crate has Rust dependencies, including the apeiron and wirefold substrate crates. Native features add
networking and document libraries. A reproducible build also needs a resolved
Cargo lockfile, now included here. The
[review](docs/ADVERSARIAL-REVIEW.md) records clean-copy validation and the
unverified hosted CI setup.

## Implemented surfaces

- HTML scanning, Markdown blocks, link resolution and per-page signature counting.
- Embedded hydration-data extraction on thin pages.
- Webfold-owned HTML extraction and Markdown rendering; structured document conversion delegates to [superdocuments](https://github.com/webfold-ai/superdocuments), with a local legacy XLS adapter. See [document routes and limits](docs/STRUCTURED-CONVERSION.md).
- Native fetching, crawl/index operations, SERP normalisation, MCP tools, WARC capture/replay and JSONL/Parquet/Iceberg sinks. Landlock sandboxing is available as an opt-in. The Tor/Arti adapter is isolated in the standalone optional `integrations/` package; it is outside the root workspace and remains unvalidated because its pinned source is inaccessible here.
- The embedded view engine (`webfold::view`, `webfold view <url>`): acquisition, conversion and a structured-surface query API over the converted document, with its benches in `view-bench/` (specs in [docs/view](docs/view/SPEC.md)). Default feature `view`.
- The OSINT faces (`webfold osint ip|phone|username|sites|calibrate`, `webfold::osint`) behind the collection policy in [docs/ee/EE-SCOPE.md](docs/ee/EE-SCOPE.md). Default feature `osint`. These were the separate `webfold-ee` and `webfold-view` crates; they are now ordinary features of this crate, with their history kept in `git log -- src/osint src/view`.
- Folder search (`webfold folder-search`, #147): a memory-mapped positional index on disk, BM25 ranking with a phrase and proximity boost, and `folder-search serve`, which keeps the index mapped and answers one JSON line per query on stdin or a 0600 Unix socket. Unit and integration tests cover it. A comparison with xerj is in [webfold-bench](https://github.com/webfold-ai/webfold-bench) (`bench/results/xerj-h2h-2026-11-13.json`): two corpora, lexical ranking only, one machine and one run per cell, with queries cut from the corpus, which favours exact-match engines.
- An in-process DOM/JavaScript engine and a **CDP subset**. Some CDP methods are
  no-ops, and `Page.printToPDF` is unsupported. Screenshots use Webfold's own
  renderer. Connecting a CDP client does not establish full browser compatibility.

## Agent memory infrastructure

Webfold is not only a crawler and search tool. The same content-addressed store that holds pages
also holds what AI coding agents produce while they work — this is the iotadb memory layer
(`iotadb::memory`), the peregrine agent runtime, and the same faces the page pipeline uses.

- **Capture AI agent sessions as you work.** Transcripts, tool calls and file edits are recorded
  as they happen, with session identity and provider inventory attached as evidence.
- **Link code changes to prompts, transcripts and checkpoints.** Checkpoints are git commits under
  `refs/memoryfold/checkpoints/*` with git notes; the link between a change and the prompt that
  produced it is queryable.
- **Rewind to known-good states.** Every checkpoint is a content-addressed version with parents;
  diffs between versions are exact (the differ carries an admissible-bound optimality certificate
  and round-trips `git apply`).
- **Preserve context without polluting your active branch.** Agent context lives under its own
  refs, never `main`; push rules refuse non-fast-forwards.
- **Support multi-agent workflows.** The policy gate (telos), the scoped and metered tool catalog
  (conduit) and the agent runtime (peregrine) read the same store.

Retrieval over the store is measured: on the lane corpus the hybrid lane reaches recall@10
0.9995 at 36.9 bytes per document, and the lexical index is 0.43 GB at the 25.2 million-document
Australian crawl scale (`docs/measurements/retrieval-lanes.md`).

## Formal results and verification

The [Lean suite](proof/README.md) checks finite extracted kernels and bounded
flow/acquisition models. Its recorded result is from the accepted pre-merge cut. It
predates the merges of #147 (folder search), #148 (BigInt proofs) and #150, and the
gates (`./tools/webfold/check.sh`, `./tools/webfold/controls.sh`, `proof/regen.sh --check`)
have not been re-run on the merged `main`. That audit covers **149 authored declarations
with zero transitive axiom dependencies**, including zero `sorryAx` dependencies.
The existing source-linked kernel set covers six production-connected roots,
including template frequency/threshold and ARIA decisions plus three acquisition
kernels. Seven other extracted roots remain reference models, not runtime proofs.
The separate scanner model has 21 public Lean theorems with no custom, native
evaluation, or sorry axioms; its target-plan runtime linkage and caller premises
remain open. The existing 149-declaration audit and scanner inventory are separate.
[pre-merge acceptance cut](benchmarks/review/repairs/recovery-native-trace/cut/verification.json)
records 842 Rust test executions and all 138 inherited repair plus 12 acquisition fault
controls, together with browser, native-response and CLI controls. Chromium effects and content admission have separate runtime tests;
their correspondence to Lean remains outside the current formal scope.

The [BigInt proofs](proof/BIGINT-PROOF-STATUS.md) (#148) are a separate suite. They check
Lean 4.31.0 theorems about the real Rust in `src/cdp/pw/bigint.rs`, extracted with Charon
and Aeneas. They depend on the three Lean core axioms `propext`, `Classical.choice` and
`Quot.sound`, so the zero-axiom statement above does not apply to them. The audit
(`proof/bigint/audit.py`) covers 2,184 constants and finds no `sorryAx`. Several theorems
carry size hypotheses, such as `a.len + b.len <= 2^30` limbs, listed in the status file.

| BigInt area | Status | Where |
|---|---|---|
| Limb kernels: trim, compare, add, subtract, schoolbook and Karatsuba multiply, shifts | Proved | `proof/bigint/BigIntBasic.lean`, `BigIntAddSub.lean`, `BigIntMul.lean`, `BigIntKaratsuba.lean`, `BigIntShift.lean` |
| Division: small divisor, Knuth D (estimate, multiply-subtract, add-back, loop), `divrem_mag`, signed `div` and `rem` | Proved | `BigIntDivSmall.lean`, `BigIntQhat.lean`, `BigIntKnuth.lean`, `BigIntDivrem.lean`, `BigIntDivMag.lean` |
| Signed add, multiply and compare | Proved | `BigIntSign.lean`, `BigIntSignCmp.lean` |
| Digit parse and format kernels (`digit_value`, `digit_char`, `group_value`, `parse_mag`, `to_groups`, `format_digits` and their helpers) | Proved | `BigIntParse.lean`, `BigIntParseMag.lean`, `BigIntFormat.lean` |
| `BigInt::parse`, `parse_js_literal`, `to_string_radix` wrappers | Not proved: not extracted | Unit tests and the 42,141-vector oracle |
| Bitwise operators, two's complement, `as_int_n`, `pow`, `BigInt`-level shifts, `f64` conversion, `MAX_BITS` guards | Not proved: not extracted | Unit tests, the oracle and the JS parity set |

The extraction-drift check `proof/bigint/regen.sh --check` was not run for the merged
revision, because the pinned Charon toolchain was not installed. A source-line cross-check
of all 48 extracted definitions against `bigint.rs` found no mismatch. That is evidence, not
the check. Of the mutation controls in `proof/bigint/CONTROLS-RESULT.md`, the Rust mutants were
re-extracted in an earlier run. The parse and format mutants were applied by hand to a copy of
the generated Lean file, which is weaker evidence.

```sh
./tools/webfold/check.sh
./tools/webfold/controls.sh
```

The historical [final wave6 verification](benchmarks/review/repairs/empty-wave6/perf-cut/verification.json)
records both aggregate gates passing with CPU affinity8 and
`RUST_TEST_THREADS=1`:562 native tests,5 adapter tests,172 fallback library
tests and45 fallback focused tests (784 test executions). All138 registered
repair faults fail by assertion, with exact source restoration; inherited,
formal and adapter controls also pass. The check took44.396s and
controls took1416.875s on the recorded host. These are verification
run durations, not extraction-throughput measurements.

The [wave4 receipts](benchmarks/review/repairs/empty-wave4/verification.json)
remain historical. Earlier source cuts failed the unchanged debug stress
limit, and two early final-source control runs failed harness marker/anchor checks; their
receipts are retained. Common short tag names now use inline stack storage with
owned long-name fallback. Repeated timings overlap and do not establish a
stable speedup or latency bound.
These gates do not establish every architectural requirement in
`AGENTS.md`. Zero axioms in the
audited model roots is not a proof of the complete Rust implementation. The
independent 1,200-page evaluation has collected zero pages under its protocol.

## Project boundaries

Webfold owns HTML extraction and rendering, URL acquisition, crawling,
browser/CDP workflows, SERP and search interfaces, WARC capture/replay, and the
CLI/MCP integration. Structured document conversion delegates to the pinned
[superdocuments](https://github.com/webfold-ai/superdocuments) dependency, except
legacy XLS which uses Webfold's Calamine adapter. The PDF CLI uses the pinned
in-process Superdocuments parser and OCR fallback. Before parsing, the CLI
expands bounded direct `/ObjStm` members using the existing Flate decoder; this
handles the tracked WeasyPrint fixture, but is not general cross-reference-stream
resolution. The fixture's text content is extracted while some non-ASCII glyphs
remain misdecoded. This adapter is used by the CLI PDF routes and is not a PDF
guarantee of the public `document::convert_path` API. The optional Tor adapter is
isolated under `integrations/`; it is not part of the root workspace and has not
been validated because its pinned source is inaccessible in this environment.

Benchmark ownership is separate: web acquisition and competitive runs are in
[webfold-bench](https://github.com/webfold-ai/webfold-bench), while conversion
quality/latency belongs in
[`superdocuments/benches`](https://github.com/webfold-ai/superdocuments/tree/main/benches)
(the standalone `superdocuments-bench` repo was folded in there, with its history
preserved, and archived). The
local competitive directory at benchmarks/competitive/ is a historical-only
compatibility subset, not the active benchmark suite. Pre-merge receipts and
metrics remain tied to their original source pins.

## Documentation

- [Architecture](ARCHITECTURE.md) and [extraction path](docs/EXTRACTION-PIPELINE.md)
- [Technical brief](docs/INVESTOR_TECHNICAL_PRIMER.md)
- [Performance contracts](docs/PERFORMANCE.md) and [benchmark ownership](https://github.com/webfold-ai/webfold-bench) (the local competitive directory at benchmarks/competitive/ retains historical compatibility inputs only)
- [Adversarial review](docs/ADVERSARIAL-REVIEW.md) and [paper draft](paper/webfold.md)
- [Security boundaries](SECURITY.md) and [maintainer gates](MAINTAINERS.md)
- [Desktop and mobile computer use](docs/desktop/README.md) (the `crates/` workspace) and the [browser tier](docs/BROWSER.md)

## Where the rest of the stack lives

This repository is one part of the Webfold stack. The parts you need are **not** here:

| what | where |
|---|---|
| **the evals** — one binary, 101 benchmarks, closed-form scoring, zero model calls in the judging path | [`webfold-ai/agent-evals`](https://github.com/webfold-ai/agent-evals) |
| **the gates** — the caretakers that refuse work (policy, provenance, scope) | [`webfold-ai/caretaker`](https://github.com/webfold-ai/caretaker) |
| **the store** — the substrate; new storage code belongs here | [`webfold-ai/iotadb`](https://github.com/webfold-ai/iotadb) |
| **the training** — the distributed fleet and the Gram/RidgeFold shards | [`webfold-ai/webtrainer`](https://github.com/webfold-ai/webtrainer) |
| **the models** — the model crates and the checkpoint format | [`webfold-ai/modelfold`](https://github.com/webfold-ai/modelfold), [`webfold-ai/seed-format`](https://github.com/webfold-ai/seed-format) |
| **the serving** — the engine, the gateway and the admission guard | [`webfold-ai/peregrine-ng`](https://github.com/webfold-ai/peregrine-ng), [`webfold-ai/ai-gateway`](https://github.com/webfold-ai/ai-gateway), [`webfold-ai/guardfold`](https://github.com/webfold-ai/guardfold) |
| **the statistics** — the monoid, the Gram, the significance tests | [`webfold-ai/statfold`](https://github.com/webfold-ai/statfold) |
| **the product** — the engine | [`webfold-ai/webfold`](https://github.com/webfold-ai/webfold) |
| **the agent** — the coding agent the harness adapters are written for | [`webfold-ai/webfold-coding-agent`](https://github.com/webfold-ai/webfold-coding-agent) |

**The evals are the gate.** A change is measured by `agent-evals` (or by the benchmark
harness in this repository), never by a private script:

```sh
git clone https://github.com/webfold-ai/agent-evals && cd agent-evals
cargo build --release
./target/release/agent_evals list                    # every benchmark it knows
./target/release/agent_evals run <bench> --dataset=<file>.jsonl
```

If a benchmark you need does not exist there, add it there — not in a scratch
directory next to the code.

## License

Licensed under [Apache-2.0](LICENSE).

<!-- webfold-release:start -->
## What this is

**webfold** is the Rust library and CLI that converts HTML and documents to
Markdown, removes repeated blocks across pages, and runs the selected crawl and
browser workflows — the engine the product's retrieval path is built on.

## Quick start

```sh
cargo build --release
```

```sh
cargo run --release --bin webfold -- --help
```

## Status

Merged on `main`: the extraction, the crawl and browser workflows, the self-host/SaaS
boundary and its tests, the search roadmap and the capture lane.

## Upstream and attribution

Extracted from the **fold monorepo** (Apache-2.0) — the upstream authors are
credited in `LICENSE`/`NOTICE`.

## Authors and attribution

- **Lucas 'Paperboy' Rose-Winters** — creator of the fold/machine-proof framework this
  repository's algebra and kernels are derived from; his work inspired and underpins it.
- **Clay Townsend** and **Liam Lloyd** — core of the pre-print and of the benchmark narrative.
- **Webfold AI** (Launceston, Tasmania, Australia) — platform integration, production
  services, release engineering, and the business framing.

## License

See `LICENSE` in this repository. Third-party datasets, models and upstreams keep their own
terms; the licence and the attribution for each are named above and in `NOTICE`.

## Part of

**Webfold AI** — an Australian AI lab based in Tasmania, Australia. <https://webfold.ai>
<!-- webfold-release:end -->
