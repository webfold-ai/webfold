# webfold

Webfold is a Rust library and CLI for converting HTML and documents to Markdown,
removing repeated blocks across pages, and running selected crawl and browser
workflows.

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
keeps every originally empty static result. The current frozen replay leaves
**47/58 empty outputs**, with no newly empty case. The eleven nonempty results
include booking catalogue text (97), a video description (455), and photo-story
text (710). Login text (11) does not recover the requested press release; 849 is
a parked-domain response, and 455 does not contain the requested comment.
The [current source review](benchmarks/review/repairs/empty-wave6/README.md)
retains all remaining shells, challenges, redirects and the zero-byte input.
The explicit zero-empty gate remains red.

The [fresh requested-content report](benchmarks/review/repairs/recovery-native-trace/cumulative-native-final/report.json)
verifies **15 of those 47 original URLs**, leaving **32 unresolved**, through
actual Webfold acquisition. Each accepted case satisfies a finite, source-backed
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
```

Native `--render` uses an installed Chromium executable and a fresh isolated
session. Repeatable `--wait-for` and `--wait-selector` set content readiness.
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

The crate has Rust dependencies, including HashTrinity. Native features add
networking and document libraries. A reproducible build also needs a resolved
Cargo lockfile, now included here. The
[review](docs/ADVERSARIAL-REVIEW.md) records clean-copy validation and the
unverified hosted CI setup.

## Implemented surfaces

- HTML scanning, Markdown blocks, link resolution and per-page signature counting.
- Embedded hydration-data extraction on thin pages.
- DOCX, spreadsheet, presentation and other [document conversions](docs/STRUCTURED-CONVERSION.md).
- Native fetching, crawl/index operations, SERP normalisation and MCP tools.
- An in-process DOM/JavaScript engine and a **CDP subset**. Some CDP methods are
  no-ops, and `Page.printToPDF` is unsupported. Screenshots use Webfold's own
  renderer. Connecting a CDP client does not establish full browser compatibility.

## Formal results and verification

The [Lean suite](proof/README.md) checks finite extracted kernels and bounded
flow/acquisition models. The current audit covers **149 authored declarations
with zero transitive axiom dependencies**, including zero `sorryAx` dependencies.
Thirteen executing Rust roots share their source with generated models. The
contracts include template/threshold and ARIA decisions, checked action
reservation and total capability-safe strategy selection. The
[current acceptance cut](benchmarks/review/repairs/recovery-native-trace/cut/verification.json)
records 842 Rust test executions and all 138 inherited repair plus 12 acquisition fault
controls, together with browser, native-response and CLI controls. Chromium effects and content admission have separate runtime tests;
their correspondence to Lean remains outside the current formal scope.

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

## Documentation

- [Architecture](ARCHITECTURE.md) and [extraction path](docs/EXTRACTION-PIPELINE.md)
- [Technical brief](docs/INVESTOR_TECHNICAL_PRIMER.md)
- [Performance contracts](docs/PERFORMANCE.md) and [historical competitive results](benchmarks/competitive/RESULTS.md)
- [Adversarial review](docs/ADVERSARIAL-REVIEW.md) and [paper draft](paper/webfold.md)
- [Security boundaries](SECURITY.md) and [maintainer gates](MAINTAINERS.md)

## License

[Functional Source License 1.1 with Apache 2.0 Future License](LICENSE).
The license text governs use and its transition terms.
