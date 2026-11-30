# Adversarial evidence review 2026-09-30

Baseline: `23e727347950138aa9fefd36d6fee89689990465` on
`feat/tiered-algebraic-extraction`. This review separates executable failures,
source findings, mathematical counterexamples and documentation corrections.
Raw review results are in [evidence.json](../benchmarks/review/evidence.json);
[file inventory](../benchmarks/review/inventory.json) records coverage and hashes.

## Findings

| Priority | Finding and evidence | Status |
|---|---|---|
| P1 | The old proof audit passed an indented `Classical.choice` theorem. Declaration regexes missed instances and attributes. | Fixed: Lean metadata selects 105 source declarations; nine formal/source controls reject drift, axiom use and deleted contracts. An unused axiom-dependent `Repr` derivation was removed. |
| P1 | HTML runner exited 0 with both quality scores at 0 on an impossible expected string. | A fail-closed receipt gate is wired into repository checks. The external runner still reports observations without enforcing a quality threshold; invoke the gate explicitly for new receipts. |
| P1 | Reversed expected lines plus 2,000 unrelated tokens pass 52/52 fixture oracles. | Open oracle weakness. “All assertions passed” is accurate; complete Markdown fidelity and independent quality are unmeasured. |
| P1 | Nested hidden div leaks outer hidden text after the inner close. | Fixed on release CLI; focused tests and hidden-descendant mutation pass. |
| P1 | `</scripture>` ends script suppression early and exposes following script text. | Fixed on release CLI; delimiter test and injected prefix-search fault distinguish the cases. |
| P1 | No source-connected proof of runtime SSRF policy. Native/proxy/redirect routes are outside the IPv4 model. | Unsupported safety claims removed. Network enforcement remains open. |
| P1 | Fresh copy without Cargo.lock fails `cargo metadata --locked --offline`, exit 101. GitHub CI does not install Charon/Aeneas; GitLab does not provision the formal toolchain. | Cargo.lock is now included in the working tree. Clean-copy locked metadata passes; deleting the lock fails. GitHub CI provisions pinned tools and fails closed; hosted execution and GitLab repair remain open. |
| P2 | Quoted `>` corrupts output; uppercase tags lose structure; figure pruning removes useful captions. | Quoted delimiters and tag case repaired with tests and mutations. Figure-caption retention and the independent structure oracle remain open. |
| P2 | `cargo check --no-default-features --locked` fails with 19 errors. | Broad portability/no-default-feature promises removed; build repair open. |
| P2 | OpenSERP headline 4.7× and throughput figures do not reproduce from the retained 19 paired timing rows. | Report corrected to median paired ratio 2.607205× and 49.296414/13.586114 MiB/s. Historical minimum-of-three data, not a new run. |
| P2 | `mix2` was described as injective; both `(0,3)` and `(1,2)` produce `2^64−3`. | Mathematical counterexample checked; public injectivity claim removed. The public `mix2` comment is corrected too. |
| P2 | Depth-64, constant-step and 64 KiB whole-engine bounds are asserted without runtime evidence. Stacks/DOM/strings/terms allocate and steps recurse. | Public architecture/spec now distinguishes requirements from established bounds. Runtime bounds remain open. |
| P2 | Document cache keys omit content and format; reuse can return old content. Fingerprinting scans all bytes and is FNV-1a-style, not the advertised FxHash constant-time lookup. | Contract documented. Collision/identity discipline and cache eviction remain caller obligations. |
| P2 | Crate-level allowances include `clippy::all`, unused and unreachable warnings. | Maintainer guidance corrected: `-D warnings` under those allowances is not an unrestricted clean lint result. |
| P2 | Direct fetch clamps request timeout to at least 30s; proxy path supplied a synthetic 200 and empty headers on curl success. | Status fixed: the proxy path reports curl's `%{http_code}` (`tests/fetch_metadata_review.rs`). Headers are still empty and the timeout clamp remains open. |
| P2 | Primer and README had incorrect license, full-browser/CDP, dependency, TLS, economic and universal speed claims. | Rewritten against current source and receipts; historical numbers retained only under their own contracts. |
| P2 | Public Rust comments overstated hash and cache properties and platform support. | Comments corrected in `src/lib.rs`, `src/html_extract.rs` and `src/document.rs`. The parser changes listed above also change executable behaviour. |
| P3 | PR template prefilled successful gates and obsolete counts; missing THREATMODEL, seed manifests and scratch profiler paths were presented as evidence. | Template made blank; missing artifacts and historical scope stated explicitly. |

## Concrete parser counterexamples

The four syntax/containment failures have a reusable real-CLI gate:

```sh
python3 tools/webfold/review_parser.py --binary target/release/webfold
```

The baseline exited 1 with 0/4 exact outputs. The repaired release CLI exits 0
with 4/4. Six injected parser faults fail their regression assertions. The figure-caption example is a separate policy/retention
issue, not included in those four syntax expectations.

Run a saved HTML file through `target/release/webfold md <file>`:

```html
<div hidden><div>hidden inner</div>SECRET</div><p>visible</p>
```

Baseline Markdown contained `SECRET` and `visible`. The repaired stack tracks
descendant openings while hidden and returns only `visible`.

```html
<script>hidden</scripture>SECRET</script><p>visible</p>
```

Baseline Markdown contained `SECRET`. The repaired raw-text search requires a
tag-name delimiter and returns only `visible`.

The retained receipt also includes `<p title="a > b">visible</p>`, uppercase
`H1`/`P`, and an informative `figcaption` inside `figure`. These are development
counterexamples now; they cannot later be called unseen test data.

A second parser slice repairs origin-root joining, query-only references and
explicit scheme preservation. Eight focused tests pass. Nine disposable
mutants across both slices fail assertions and restored clean tests pass.
The root-relative link/image CLI check is retained with the review receipt.
These tests do not establish full HTML5 or URL-standard conformance.

## What the formal result establishes

Twenty-one kernel-facing and 21 flow-model theorems build. The revised audit checks
105 source-located declarations and all their transitive dependencies, with no
axiom allowlist. Nine controls include an actual runtime Template mutation.
This is a stronger gate than the earlier 78-name regex audit.

It still does not establish parser correctness, hash injectivity, table-fold
refinement, runtime script semantics, network policy, allocator bounds or
end-to-end machine-code correctness. Those are specific outstanding proof
obligations, not qualifications on the checked mathematical statements.
The prelude replaces upstream interaction-tree support explicitly; no carrier
equivalence theorem is claimed.

## Benchmark integrity

Each of five fresh HTML runs has 54 timed fixtures, 52 scored fixtures, 121 expected
lines and 90 forbidden phrases. Both tools pass all 211 assertions. The new
`tools/webfold/check_evidence.py` checks unique paired coverage, the pinned
fixture/size/denominator signature, counters, sampling settings and raw-sample
medians. Eight subprocess mutations must fail and clean input must pass.
This is a consistency gate, not an independent oracle or signed provenance.

Use it after any new H2H run with the same pinned contract:

```sh
python3 tools/webfold/check_evidence.py --receipt /path/to/h2h.json
python3 tools/webfold/check_evidence.py --controls
```

The aggregate repository gate validates the retained receipt by default; it
does **not** execute a fresh benchmark or prove that current converter output
matches it. Source changes require regeneration of the benchmark artifact.

A paper-quality comparison still needs complete outputs, independent labels,
structural assertions, clean pinned builds and independent paired repeats.
Do not replace a missing whole-stack result with a converter microbenchmark.
The original benchmark-repository working tree has unrelated manifest/lockfile
changes; this review leaves them intact.

## Coverage

All **655 baseline-tracked files** were inventoried. Every file's bytes were
read and hashed, decodable text was scanned for claim/risk markers, and tracked
JSON parsed successfully. Full manual source review now covers every current
`src/**/*.rs` file, plus integration tests, examples and the selected executable
benchmark/protocol scripts. Public Markdown and build/proof configuration were
read against the source and retained evidence.

| Receipt | Manual source scope | Evidence grade |
|---|---|---|
| [Core](../benchmarks/review/core-audit.json) | 18 files: extraction, DOM, CSS, documents and detached htmlfold/pdfcn source | Static review plus 15 bounded release-CLI probes |
| [Runtime](../benchmarks/review/runtime-audit.json) | 11 files: lifting, execution, headless, WASM, layout/rendering, workflows and HTTP router | Static review plus bounded probes and parser repair tests |
| [Application](../benchmarks/review/application-audit.json) | 40 files: acquisition, crawling, metadata, protocols, scanner and two service binaries | Static source/caller review |
| [Harness](../benchmarks/review/harness-audit.json) | 48 files: integration tests, examples, benchmark/protocol scripts and packs | Static review plus four bounded reporting/control probes |
| [CLI and configuration](../benchmarks/review/cli-harness-audit.json) | Library orchestration, main CLI, benchmark/scanner binaries and public configuration | Static review plus real CLI fetch tests and finite control |

The receipts identify exact hashes and read ranges. Later repairs have their own
source/control records; a pre-repair read hash is not silently relabelled as the
repaired version. Build reachability is explicit: most `htmlfold` files and
`pdfcn` are detached; the node-signature path privately includes `htmlfold/dom`.

Both public PNG assets, the retained Steel screenshot and the rendered one-page
Steel PDF were inspected visually. Go binaries received ELF/build-metadata
inspection; both identify dirty builds. Their internals were not disassembled,
and metadata alone does not establish source correspondence. Fixtures and raw
receipts have byte/structured-scan coverage, not independent semantic gold
validation. External dependencies, ignored build outputs and unavailable
historical workspaces remain outside the manual source audit. Reading coverage
is not correctness or proof coverage.

## Findings from the complete source pass

| Boundary | Located failures or source findings | Status |
|---|---|---|
| HTML selection | Literal less-than text is lost; self-closing script can expose raw text; nav-contained hydration can re-enter output; JSON-LD can inherit a heading prefix | Reproduced on release CLI; open |
| Document fidelity | Multiline CSV corrupts Markdown rows; a 512-byte ragged CSV expands to 50,821 bytes; namespace-equivalent DOCX loses text; ODS duplicates values/loses repetition; RTF loses Unicode/fallback fidelity | Reproduced on release CLI; open |
| Parser termination | Unterminated JavaScript array loops before reduction fuel applies | Fixed with Result-based parse errors, four live caller adapters and a finite acceptance mutant |
| Execution and isolation | Navigation retains state across changed origins; WASM has no instruction fuel or origin-bound handles; recursive reductions and MIN/-1 arithmetic can escape the outer budget | Source findings and bounded probes; open |
| Allocation | HTTP headers/bodies, render queues/dimensions and several document expansions lack complete bounds | Static source findings; open |
| Acquisition/services | Native/sitemap fetch routes lack a shared SSRF policy; cyclic sitemap recursion is unbounded; proxy CONNECT bypasses rule checks; FlareSolverr-compatible listener defaults to unauthenticated all-interface access | Static source/caller findings; open |
| Public CLI | Failed curl transport returned successful empty output; RSS and recurrence logs overstated what was measured | Transport error and reporting repaired; HTTP status/final URL, WARC lifecycle, default crawl bounds and argument handling remain open |
| Diagnostic benchmark | Quoted CSV delimiters/UTF8/malformed fields, failure denominator and estimated latency reporting were unsound | Bounded repair and controls recorded separately; no restricted-evaluation reproduction claim |
| Historical harnesses | SERP throughput was overstated 1,000 times and failures masked; process monitor labels RSS pages as KiB; workflow/registration helpers can return false success | SERP units/status repaired with three assertion-failing mutants; remaining controls/resource issues open |
| Protocol/metadata | CDP argument and unknown-method handling, legacy JSON escaping, watch intervals/timestamps, diff fields, DNS/TLS metadata and subprocess lifecycle have defects | Static source findings; open |

These findings prevent a whole-engine safety, full-browser compatibility or
complete document-fidelity claim. The current formal result and HTML assertion
score remain scoped as stated above.

## Research and paper foundation

The [GitHub research repository](https://github.com/Ptyktos/research) contains
the draft
[Twenty-Four Architectures, One Primitive](https://github.com/Ptyktos/research/blob/8a141a90f21ce5a54e10b078744827d62fa6bac6/drafts/fold-architectures/paper.md),
plus other research drafts. This is adjacent accumulator research, not a
Webfold correctness or benchmark authority. No Webfold paper was found in the
inspected research/default tree or benchmark main/paper branch trees.

The [public paper catalogue](https://research.ptyktos.com/papers/) currently
says “Coming soon.” Anonymous GitLab research-project discovery returned no
visible projects and the configured authenticated API returned 401. GitLab
coverage is incomplete. No external publication was modified.

The [working manuscript](https://github.com/webfold-ai/webfold-research/blob/main/paper/webfold.md) now states the implemented model,
checked results, experimental method, counterexamples and submission obligations.

The [dataset and research tasks](https://github.com/webfold-ai/webfold-research/blob/main/paper/DATASET-TASKS.md) define a 1,200-page
collection target, domain-separated splits and role-based deliverables. The
manifest currently contains zero collected pages.

## Verified implementation slices

| Owned paths | Contract and gate | Evidence |
|---|---|---|
| `src/html_extract.rs`, `src/html_extract/scan.rs`, `tests/parser_review.rs` | Hidden containment, quoted delimiters, ASCII tag case and raw-text closing boundaries. `cargo test --locked --test parser_review`, 180 s. | Baseline CLI 0/4, repaired CLI 4/4. Six injected faults fail assertions. |
| `src/html_extract.rs`, `tests/parser_review.rs` | Root-relative path joining, query references and explicit schemes. Same focused gate, 180 s. | Baseline three failures, repaired eight tests pass. Three injected faults fail assertions. |
| `.gitignore`, `Cargo.lock`, `.github/workflows/ci.yml` | Locked build metadata and formal-tool provisioning. | Clean-copy offline metadata passes; deleting lockfile fails. CI syntax checked; hosted provisioning unverified. |
| `proof/WebfoldProofs.lean`, `proof/audit.py`, `proof/controls.py` | Left identity and bounded associativity required by the audit. | Audit finds 105 declarations with empty axiom sets. Deleting bounded associativity fails the gate. Full modular/map proof open. |
| `src/lift.rs`, `src/engine.rs`, `tests/runtime_parser_review.rs` | Explicit malformed-delimiter errors before evaluation; four public engine callers adapted. | Four focused regressions plus lift/engine tests pass; finite acceptance mutant fails assertions. |
| `src/main.rs`, `tests/cli_review.rs`, `tools/webfold/cli_controls.py` | Real curl failures return CLI errors; reporting states observed work/RSS. | Three focused tests pass; ignored-status mutant fails assertions. |
| `src/bin/bench.rs`, `tools/webfold/bench_controls.py` | Strict UTF8 CSV, non-vacuous recall, failure-inclusive denominator and actual batch metrics. | Four baseline failures repaired; ten tests pass; three finite mutants fail assertions. |
| `benchmarks/competitive/openserp/scripts/run_perf.sh`, `verify_perf_units.py` | Time/KiB arithmetic and CLI/Go error propagation. | Synthetic reporting gate passes; four finite mutants fail assertions. No peer remeasurement. |

The aggregate gate passes 396 tests, regeneration, the axiom audit and perimeter
checks. Mutation controls reject 53 injected faults: seven established Rust
controls, nine formal/source controls, eight receipt controls, nine HTML parser
controls, eleven dataset controls, one runtime-parser control, one CLI control,
three diagnostic-benchmark controls and four SERP-reporting controls. Dataset release controls use disposable
synthetic inputs. The collection manifest still contains zero pages.

## Remaining review tasks

Continue in execution-layer order with bounded ownership. The next runtime
slices are figure-caption retention, non-native feature compilation, fetch
status/timeout semantics and cache identity/eviction. Each needs a real-path
contract and an assertion-failing mutation. Whole-parser and runtime proof
correspondence need separate models derived from those structures. All first-party Rust paths now have manual read coverage. External dependency
audit and independent fixture-label validation remain open.

Disposable Cargo controls use a separate `target/review-controls` directory and
run restored clean gates. An aggregate attempt exposed reuse of the last CSV
mutant executable despite clean source. The failed log is retained; clearing
normal package artifacts and separating control builds returned the full gate
to green. Restored source bytes alone are insufficient artifact evidence.

A final rebuilt H2H executable is byte-identical to the earlier one and again
passes every declared assertion. Its five later timing repeats varied strongly;
post-run host inspection identified heavy competing CPU work. Both cohorts are
retained. Neither an exclusive CPU reservation nor a per-run load trace was
recorded, so quiet performance acceptance remains open.
