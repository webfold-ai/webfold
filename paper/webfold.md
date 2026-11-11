# Webfold: Direct HTML Extraction with Source-Shared Constructive Verification

**Working manuscript · updated 2026-10-01.** This working copy credits the
Webfold project and linked source/artifact records; individual authorship and
submission venue remain to be agreed before submission. This draft reports
formal results, conversion measurements and
an adversarial review. Artifact baseline:
`23e727347950138aa9fefd36d6fee89689990465`, with the audit/documentation changes
recorded in this checkout and `benchmarks/review/`.

## Abstract

Web extraction needs to preserve document structure while avoiding unnecessary
parsing and rendering work. We present Webfold, a Rust engine that converts HTML
directly into Markdown blocks and uses cross-page signature frequencies to
filter repeated page content. Its scanner handles headings, links, tables and
code without constructing a complete DOM, with explicit policies for hidden
content, forms and supported hydration payloads. A source-sharing pipeline
translates thirteen Rust kernels through Charon and Aeneas into constructive Lean
models; the audit covers 149 authored declarations with zero transitive
axiom dependencies. A separately tested, bounded Chromium acquisition path
recovers fifteen finite document contracts among forty-seven original
empty-output URLs, with complete acquisition receipts. On 54 public development fixtures from Firecrawl's Rust
html-extractor, Webfold satisfies all 785 declared content and structure checks,
compared with 738 for the pinned comparator. Complete-output captures and
compiling fault controls make these results reproducible and falsifiable.
The evaluation is scoped to development fixtures; independent webpage accuracy
and the performance of the final repaired implementation remain future work.

## 1. Problem and contribution

Markdown is a useful interface between web documents and downstream search,
indexing and language-model systems. Extraction must retain the structure that
makes a document usable: headings, links, code, table rows and the order of its
content. A direct scanner can perform this conversion without building a full
DOM. The engineering question is how to combine that design with explicit
filtering policies, practical regression coverage and formal guarantees for its
reusable kernels.

Webfold combines direct HTML scanning with a cross-page frequency filter.
The scanner emits ordered Markdown blocks and resolved links; the filter uses
recurring block signatures to identify candidate page chrome. Supported
hydration adapters supplement thin pages with source-backed content. Acquisition
is a separate layer, allowing conversion, process startup, fetching and browser
execution to be evaluated with their own timer boundaries.

The paper develops three contributions:

1. A direct HTML-to-Markdown architecture that preserves document structure and
   makes content-admission and recurrence-filtering policies explicit.
2. A source-sharing pipeline for Rust kernels and constructive Lean models,
   including modular frequency arithmetic, threshold decisions and the runtime
   ARIA-suppression Boolean, finite acquisition budgets and typed strategy
   selection. Regeneration and axiom-dependency audits check the
   implemented proof boundary.
3. A reproducible evaluation method combining pinned inputs, complete outputs,
   structural checks and compiling fault controls. It distinguishes content
   retention from formatting correctness and separates conversion from acquisition.

The formal results concern the extracted kernels and stated models. The
regression results concern the declared development corpus. Later sections
report acquisition failures and define the independent evaluation needed to
extend those results to broader webpage accuracy and current performance.

## 2. System and admissible domain

The conversion entry point is `to_blocks(html: &str, base: &str) -> Vec<Block>`.
Input strings are UTF-8. Each block stores Markdown, a 64-bit signature and
resolved links. The scanner maintains growable stacks and buffers. It reads a
complete input string; it is not an incremental bounded-buffer stream API.

`norm_sig` collapses whitespace, lowercases text and folds encoded bytes into
a 64-bit signature. Signatures can collide. In particular, the pair-combining
function `mix2` maps 128 input bits to 64 output bits. For its implemented
formula, `mix2(0,3) = mix2(1,2) = 2^64−3`, although both input pairs have unequal
coordinates. Inequality of coordinates cannot establish injectivity.

For a page P, let S(P) be its set of signatures. Let M = 2^32 and let F(s)
be the stored frequency of signature s. Folding P performs

    pages' = (pages + 1) mod M
    F'(s) = (F(s) + 1) mod M  when s ∈ S(P)
    F'(s) = F(s)              otherwise.

A per-page presence table prevents repeated occurrences within P from causing
multiple increments. With a fixed template T and threshold m, rendering
preserves the order of blocks whose signatures are absent from T or have
stored frequency below m. A present zero-frequency entry and an absent
entry differ when m = 0. The model must preserve this distinction.

Frequency is a heuristic for recurrence, not a semantic label. Identical
article text on two pages can be removed at threshold two. Modular counters
also cease to represent monotonically increasing occurrence counts after
rollover. A non-cryptographic signature and caller-selected threshold are
part of the admissible policy, not correctness evidence for that policy.

## 3. Formal results

### 3.1 Extracted finite kernels

`proof/extract_algebra.rs` is compiled into the HTML module. The runtime
Template calls its `template_freq_add` and `is_chrome` functions. Charon and
Aeneas translate ten finite kernels, including the shared ARIA suppression
Boolean described below. A deterministic adapter substitutes the
support prelude and removes backend linter options while requiring generated
function bodies to remain byte-identical. Regeneration comparison detects
changes in the source extraction.

The prelude represents words by Lean `BitVec` and uses an inductive
success/error result. Wrapping addition is modular; checked arithmetic returns
an explicit overflow error. This is a deliberate alternative to Aeneas's
interaction-tree carrier. No equivalence theorem between the two carriers has
been established. The translation tools, adapter, prelude and Lean kernel are
part of the trusted perimeter.

For a,b ∈ BitVec 32, the checked statements include

    template_freq_add(a,b) = template_freq_add(b,a)
    template_freq_add(a,0) = ok(a)
    template_freq_add(0,a) = ok(a).

For a,b,c with toNat(a)+toNat(b)+toNat(c) < 2^32, both sequential groupings
of `template_freq_add` return the same word. The proof removes the two inner
remainders using their range bounds, then applies natural-number associativity.
Its audited dependency set is empty. This establishes associativity for counts
that do not roll over.

The proof of commutativity maps natural-number addition commutativity through
fixed-width construction. Identity uses the range bound on a word's natural
representation. Rollover is separately checked at 2^32−1 + 1 = 0.

For frequency f and threshold m, the suite proves

    is_chrome(f,m) = ok(true) ↔ keep_content(f,m) = ok(false).

This establishes complementary decisions for the two scalar predicates. It
does not prove that a selected block is semantically boilerplate or that the
Rust table fold refines a pointwise map monoid. Full modular associativity and whole-fold
refinement remain publication obligations.

Other checked kernels cover selected IPv4 rejection cases, a numeric tag
sentinel, equal/distinct guard inputs, retry boundaries, escalation predicates,
and byte arithmetic/ASCII totality. These are reference predicates. Their
current theorems do not establish network, parser or evaluator enforcement.

### 3.2 Bounded-state flow model

`WebExtractionFlow.lean` defines a separate structurally recursive term algebra
with a configuration containing arena and DOM lists and a text value. It has
no application constructor or reduction redex. Store operations replace list
entries; the proofs show preservation of list lengths and lift preservation
through sequencing and evaluation under explicit leaf hypotheses. Frame and
observational-congruence theorems restrict which flows may affect text.

These are useful composition results for the model. A list of natural numbers
is not a byte-accurate representation of all runtime allocations. Moreover,
`eval_total` is an existence statement about an already structurally recursive
Lean definition; it is not a runtime cost bound. A source-connected lifting
and per-operation simulation relation remains to be supplied.

### 3.3 Axiom auditing and falsification

The initial audit enumerated declarations by line-based regular expressions.
An unused indented theorem depending on `Classical.choice` compiled while the
audit still reported success. The revised audit uses Lean module ownership and
declaration-range metadata. The earlier audit selected 105 source-located
declarations, including private lemmas, instances, constructors and
projections, and traversed their dependencies with `Lean.collectAxioms`; those
selected roots had empty dependency sets.
An unused derived `Repr` instance exposed by the stronger audit carried
`propext`; removing it left the mathematical model unchanged.

Generated declarations lacking source ranges are outside the root selection,
but their dependencies are checked whenever a selected root uses them. Future
metaprograms without source metadata need a separate review. That 105-declaration
receipt is an earlier proof cut. The original extraction/flow scope now selects
111 authored declarations with 47 required public theorem names and ten kernel
roots. The acquisition scope adds 38 source declarations, seventeen required
public contracts and three executing Rust kernels. The combined audit selects
149 declarations, requires 64 public theorem names and thirteen extracted roots,
and rejects every nonempty transitive axiom set, without an allowlist. The scope
and regeneration boundary are recorded in [`proof/README.md`](../proof/README.md).
Required names prevent silent contract loss.

The mutation suite checks source drift, runtime kernel use, ordinary/indented/
attributed choice-dependent theorems, a noncomputable instance, and deletion
of kernel-facing and flow-model contracts. The prior accepted acquisition pilot
passed 138 repair faults and nine acquisition faults. The typed coordinator adds
three compiling dispatch faults and source-regeneration, contract-deletion and
enum-admission controls. Its full aggregate acceptance passes both repository gates in the
[coordinator wave record](../benchmarks/review/repairs/coordinator-wave1/README.md).
Task-level RED receipts do not replace the aggregate gate.
Timeouts are failures to establish
a result, not successful detection.

### 3.4 Source-connected acquisition decisions

The acquisition core separates pure decisions from fetching and rendering.
`proof/extract_acquisition.rs` includes the executing Rust budget and coordinator
modules directly. Eligibility requires authorization and a positive action
budget. Reservation returns the unchanged budget on refusal and decrements it
exactly once on acceptance. Eight constructive contracts establish these
properties, strict progress for an eligible action and concrete success/refusal
witnesses.

**Proposition 1 (reservation progress).** For every 32-bit budget b and Boolean
authorization a, eligibility returns `ok true` exactly when `toNat(b) > 0` and
a is true. Reservation always returns `ok b′` with `toNat(b′) ≤ toNat(b)`;
when eligible, `toNat(b′) + 1 = toNat(b)`. Refusal preserves b. The proof
rewrites the checked subtraction under the positive-budget premise and uses
the word's range bound to eliminate modular wraparound. Concrete budget-one
and zero-budget witnesses establish satisfiable acceptance and refusal domains.

The library reserves actions before its initial fetch, eligible ReDoc
specification fetch and fallback navigation; the URL CLI adds an outer deadline.

The typed selector implements the following complete decision table:

| Response | DOM navigation available | Conversion only |
|---|---|---|
| Clean | Return Markdown | Return Markdown |
| Blocked | DOM navigation | Refuse blocked response |
| Empty | Eligible OpenAPI recovery, with DOM fallback | Preserve empty output |

This cell names the `OpenApiThenDomNavigation` strategy. A recognized
specification returns the selected operation or a validation error; an
unrecognized shell continues to the DOM fallback. Successful specification
recovery does not also navigate.

Nine additional contracts prove this table, totality, conversion-only exclusion
of navigation and reachable recovery/refusal witnesses.

**Proposition 2 (total capability-safe selection).** For every response kind k
and capability c, there exists a strategy s with `select_strategy(k,c) = ok s`,
and s is given by the table above. With conversion-only capability, s is neither
`DomNavigation` nor `OpenApiThenDomNavigation`. Exhaustive constructor cases
reduce the emitted selector to reflexive equalities; constructor discrimination
establishes the exclusions. Empty with DOM navigation witnesses recovery, and
Blocked with conversion-only capability witnesses refusal. The
[checked Lean contracts](../proof/AcquisitionProofs.lean) state these propositions
over the adapted emitted definitions.

Charon/Aeneas translate
the selector body used by the real dispatcher. An altered Empty branch generates
successfully and fails its Lean contract. Compiling runtime faults cover incorrect
strategy choice, unsupported-capability navigation and bypassing the selector at
the actual library call site. The selected-operation test requires the requested
OpenAPI method and operation while excluding unrelated operations.

The enum adapter removes exactly three generated numeric-discriminant metadata
annotations; named constructors, constructor order and generated function bodies
are retained. This is a reviewed extension of the finite constructive adapter.
Numeric enum reads/casts and unaccounted generated text are rejected; extra
commands and abbreviations have separate negative controls. The formal result
concerns named-variant decisions, without an integer-representation theorem.

The [accepted coordinator record](../benchmarks/review/repairs/coordinator-wave1/cut/verification.json)
binds 796 Rust test executions, the 149-declaration zero-axiom audit and all 138
repair plus 12 acquisition fault controls. These source-connected results
establish a usable acquisition decision core.
Runtime tests and mutation controls check effect placement and CLI delivery;
they do not derive a transport, scheduler or machine-code theorem. The action
count excludes redirects, retries and robots requests. DOM navigation here uses
Page's fetch-and-DOM path; supported JavaScript execution is a separate Engine
integration. The frozen original58 inputs and their 47 empty outputs remain
unchanged in this coordinator wave.

## 4. Experimental method

The corpus is the 54 HTML fixtures from
[Firecrawl html-extractor at 0a2b743](https://github.com/firecrawl/html-extractor/tree/0a2b7432a20e356c2254f17e1b0acb2e79d88917/crates/html-extractor/tests/fixtures).
Webfold was improved against these fixtures, including quotation and code-fence
cases. This is a development/regression evaluation, not a held-out test.

The [structured-h2h runner](https://github.com/webfold-ai/webfold-bench/blob/3022c2510fba743360c057e5feda717f5c755182/bench/structured-h2h/src/main.rs)
invokes Webfold `to_blocks` plus `render(None)` and Rust
`html_extractor::extract`, with metadata disabled and the same fixture URL.
It alternates tool order by fixture. Each arm uses two warmups, seven hot
samples with 50 conversions per sample, and seven fresh child processes after
two warmups. Output is consumed by `black_box` on the hot path. The child path
reads the file, converts it, prints the output byte count and exits.

The recorded host is `leviathan`, Intel Core i9-14900KF, with CPU 8 affinity.
Five separate runner invocations retain raw samples, fixture hashes, source
hashes and commands in the [measurement manifest](../benchmarks/review/h2h/manifest.json).
The table reports the median of each arm's five per-run aggregates. The fixture
order is fixed across runs and arm order alternates by fixture. Observed ranges
are reported; no confidence interval is estimated. The earlier source state
and receipt remain in [`proof/verification.json`](../proof/verification.json).

The quality oracle lowercases and collapses whitespace. It counts each
nonempty expected line as a substring-presence assertion and each forbidden
phrase as an absence assertion. The 52 scored fixtures contain 121 expected
lines and 90 forbidden phrases. Two fixtures have no assertions and receive
no quality score. Per-fixture scores are averaged without weighting by the
number of assertions. At the reported perfect score, all 211 assertions pass.

The aggregation sorts the 54 per-fixture medians and selects index 26,
the lower of the middle pair. A ratio of these two aggregate statistics is
not the median of the 54 paired ratios. “Fresh process” retains a warm OS cache.
Neither timer includes a network fetch or browser service.

## 5. Results

| Quantity | Webfold | Rust html-extractor |
|---|---:|---:|
| Timed fixtures | 54 | 54 |
| Perfect asserted fixtures | 52/52 | 52/52 |
| Assertions passed | 211/211 | 211/211 |
| Median of five hot per-run aggregates | 4.601 µs | 17.829 µs |
| Median of five fresh-process per-run aggregates | 0.371781 ms | 4.021488 ms |

The hot aggregate ratio is approximately 3.88; the fresh-process ratio is
approximately 10.82. Hot aggregate ranges across five runs are 4.580–4.627 µs
for Webfold and 17.772–17.914 µs for the comparator. Fresh-process ranges are
0.367573–0.377414 ms and 4.009701–4.052492 ms. These describe the retained runs. The combined runner's
resource log cannot establish per-arm RSS or production operating cost.
The competitive evaluation protocol also requires independent quality labels
and paired intervals before accepting a performance result.

A later rebuilt executable has the same SHA-256 as the first measurement
cohort. Five further repeats still pass all 211 assertions, but their median hot
aggregates are 5.411/51.784 µs and fresh-process aggregates 2.028474/14.599184 ms.
Post-run host inspection observed load averages above 40 and two unrelated
processes using 817% and 484% CPU. No per-run load trace was collected; contention
is a supported explanation for the timing variation, not an isolated causal
result. Both cohorts are retained in the
[measurement manifests](../benchmarks/review/h2h/manifest.json). The first cohort
also lacks an exclusive CPU reservation/load trace. These are descriptive
observations; they do not establish a source speedup or satisfy quiet-run
performance acceptance. Controlled paired timing remains a submission gate.

## 6. Adversarial results and validity threats

### 6.1 Complete-output development review

The [corpus archive](../benchmarks/review/corpus/README.md) retains all 108
complete outputs, frozen inputs, commands, diagnostics, hashes and binary/source
archives for a baseline and repaired capture. A source-first AI reviewer read
all 54 HTML files before inspecting outputs, then reviewed every anonymous pair.
The review found six malformed Webfold tables and one extra code blank line,
four comparator homepage omissions, and ten policy-dependent byline differences.
Converter identity was disclosed after the review. AI judgement is not independent
human gold. Agent histories and tool access were not sealed; shared project
context can correlate judgements, so this is not a formally blinded experiment.

The initial source checkpoints missed the extra code blank line. Adversarial
probes also showed that the checker accepted reordered headings and source rows
split across separate tables. Version 2 preserves version 1 and strengthens
heading order, table grouping and literal code whitespace. On this revised
785-check development contract, Webfold improves from 778/785 on 47/54 complete
fixtures to 785/785 on 54/54; the comparator remains 738/785 on 40/54. Both still
satisfy all original 211 assertions. The comparator's fourteen checkpoint-failing
fixtures comprise ten byline-policy differences and four homepage omissions;
the score cannot establish universal superiority. An exploratory source-token
multiset check detects missing/excess words but ignores punctuation and order.
The empty-body fixture is checked for emptiness and supplies no text accuracy.

Tables now form one extraction/signature block. All-`th` first rows supply
headers; mixed/headerless rows remain body rows beneath empty headers. Generated
rectangular cell slots are checked against `2 * source_cells + maximum_width`;
excessive padding falls back to unpadded row lines. Fourteen public-path table
tests and nine finite mutants cover this change, including heading/list markers
within layout-table cells after an aggregate-suite counterexample. Code closing fences preserve
literal source blank lines and indentation, with two whitespace mutants.
Nested grids flatten, spans are not expanded, and cell Markdown semantics and
nested copying retain open fidelity/cost obligations. No new parser theorem or
quiet timing measurement accompanies these repairs. The timings in Section 5
describe the earlier source receipts.

The sources themselves limit the experiment: fifteen article fixtures reuse
two prose pools, forum fixtures repeat the same replies, and five documentation
fixtures label non-Rust code as Rust. No figures/images are covered. These are
synthetic public development fixtures, not 54 independent live captures.

### 6.2 Earlier counterexamples and system perimeter

The baseline release CLI reproduced the following counterexamples, retained
with inputs and output in [`benchmarks/review/evidence.json`](../benchmarks/review/evidence.json):

| Input feature | Baseline failure |
|---|---|
| Nested same-name element inside a hidden div | Outer hidden text leaks after the inner close |
| `>` inside a quoted attribute | Remaining attribute bytes appear as content |
| Uppercase H1/P tags | Heading structure and paragraph separation are lost |
| `</scripture>` inside a script body | Script suppression ends before a valid closing tag |
| Informative figure caption | Blanket figure exclusion removes useful content |

The first four failures are repaired. The release CLI passes all four cases;
six injected faults fail regression assertions. Hidden hydration and hidden
form bypasses are included in those controls. The later repair wave also retains
figure captions under its tested content policy. The scalar tag-ID theorem does
not prove these parser contracts.

A later layer-by-layer source pass covers every first-party Rust path. Its
[core receipt](../benchmarks/review/core-audit.json) reproduces additional
selection and format failures: literal less-than text loss, self-closing script
leakage, hydration re-entry, multiline CSV corruption, namespace-equivalent
DOCX text loss and ODS/RTF fidelity errors. The parser repair above therefore
establishes its tested regressions, not complete extraction correctness.

The [runtime receipt](../benchmarks/review/runtime-audit.json) locates a
non-progressing unterminated-array parse before evaluation fuel. Parsing now
returns an explicit error through the four engine callers. A finite mutant
accepting the malformed parse fails assertions after the loop is bounded;
a timeout alone is not counted as a detected mutant. Cross-origin retained
state, unfuelled WebAssembly, recursive reduction/allocation bounds and network
policy remain open. The separate bounded-flow model cannot prove these absent
runtime mechanisms.

Benchmark infrastructure also has adversarial failure modes. The CLI formerly
returned success on a failed curl transport; that path now returns a nonzero
exit. An older SERP script overstated a throughput field 1,000 times and masked
failed commands; units and status propagation are repaired with finite controls.
Historical raw receipts are retained. These failures motivate independent
validation of the runner and reporting layer as well as the extraction oracle.

Two oracle controls expose a separate measurement boundary. First, reversing
all expected lines and appending 2,000 irrelevant tokens still satisfies every
assertion on all 52 scored fixtures. The oracle does not constrain global
order, duplication, case, output precision or most Markdown structure. Second,
a run with an impossible expected string scores both arms at zero but returns
exit status zero. A new repository gate validates full receipt coverage,
assertion counters and sample-derived medians, with eight negative mutations.
It checks recorded consistency; it cannot recover absent converter outputs or
replace a stronger oracle.

Cargo.lock is now included. Locked metadata passes in a clean copy and fails
after deleting the lockfile. GitHub CI now provisions pinned Lean, Charon and
Aeneas and fails when formal tools are absent. Hosted provisioning is unverified
locally; GitLab setup remains open. Manifest Git references are not all pinned.
Raw historical reports reference some unavailable scratch files.

### 6.3 Actual upstream URL corpus and current-page inspection

We next pinned Firecrawl's public
[scrape-content-dataset-v1](https://huggingface.co/datasets/firecrawl/scrape-content-dataset-v1)
at revision `aad2b002cd74147236ee6fb4fd7e2bcf28955c3c`. It contains 1,000 URLs
with human-curated core and boilerplate snippets dated 2025-10-21, without
frozen HTML or screenshots. These snippets are historical partial references,
not full current-page gold. Of the rows, 150 have blank core text, 163 blank
boilerplate text and 133 record a historical error. One reference passage of
3,438 characters is labelled both core and boilerplate.

A bounded public HTTP acquisition on 2026-09-30 retained all 1,000 outcomes:
646 successful HTML pairs, 237 HTTP errors, 65 fetch errors, 25 timeouts,
22 unsupported static responses, four policy refusals and one size-limit
outcome. These are harness execution counts, not product coverage or extraction
accuracy. Each arm received identical frozen HTML and final URL. The frozen acquisition
adapter contains the preceding 54-fixture Webfold build and Rust html-extractor at
`0a2b7432a20e356c2254f17e1b0acb2e79d88917`; the hosted Firecrawl service was not
run. All successful pairs retain complete bytes, diagnostics, hashes and
differences. Of those pairs, 54 are byte-identical and 592 differ; 49 are empty
in both arms. Such identity or emptiness is not a correctness score.

We separately captured 20 manually selected current pages in a browser before
inspecting their converter outputs, then added four cases chosen from early
static disagreements. Every before/after DOM snapshot is complete and retained;
all 48 snapshots were processed by both converters. Screenshots and source-first
AI review expose useful content missing despite successful invocation, source
changes, login/challenge barriers, hidden UI and expired pages. The 20-page
selection is exploratory rather than random or sealed, and the four additional
cases are explicitly post-hoc. Screenshot alignment is uncertain on 20 of the
24 because DOM state changes around capture; retained body text is not a pixel
visibility oracle.

On a services page, Webfold emits no content and the comparator emits cookie
settings instead of the three visible services. On an AI-solutions page,
Webfold is empty while the comparator retains useful headings and workflow
content. Conversely, the comparator is empty on a public-information page
with useful resource links that Webfold retains. Both corrupt highlighted
OAuth code by dropping critical identifiers. The SQL lesson exposes a tradeoff:
Webfold retains ordered SQL but substantial chrome, while the comparator selects
less content and reorders inline code words. Further counterexamples concern
omitted forum replies, useful landing-page links and declared HTML base authority.

The [full review](../benchmarks/review/live-pages/README.md),
[paired evidence](../benchmarks/review/live-pages/analysis-all/analysis.json) and
[visual viewer](../benchmarks/review/live-pages/index.html) record exact identities,
counts, source/output hashes and uncertainty. Execution/integrity checks are
**tested** evidence; AI content/visibility judgements are **anchor** evidence.
There is no human-gold accuracy score, independent holdout result, hosted-service
parity result or new throughput claim. These counterexamples motivate structured
parser, code and link contracts; axiom-free finite-kernel theorems do not imply
whole-parser or content-selection correctness.


### 6.4 First frozen-input repair wave

The [repair archive](../benchmarks/review/repairs/README.md) retains a separate
source-identified capture after repairs to lexical containment, highlighted-code
whitespace, figure captions, HTML base resolution and parser formatting. The
original inputs, comparator pin, acquisition failures, outputs and screenshots
remain intact. Earlier review findings describe that frozen baseline.

On the [new 54-fixture capture](../benchmarks/review/repairs/corpus-verified/manifest.json),
both arms pass the original 211 assertions. The unchanged
[source checkpoints](../benchmarks/review/repairs/corpus-checkpoints.json) report
Webfold at 785/785 on 54/54 complete fixtures and the comparator at 738/785 on
40/54. Their development status and byline-policy limits still apply.

The [broad replay](../benchmarks/review/repairs/live-replay-verified/manifest.json) retains
all 1,000 original static acquisition outcomes and adds the 48 saved browser DOM
snapshots. Its 1,048 records contain 694 conversion inputs: 646 static HTML
responses and 48 browser snapshots. Both real converters complete all 1,388
calls without failed invocations. Webfold changes 215 static outputs; successful
empty outputs decrease from 58 to 53. IDs 158, 208, 258, 511 and 849 become
nonempty, with no newly empty static case. No fresh acquisition or replacement
of failed URLs is involved. Nonempty output is not a correctness criterion; the saved response for ID 849
is a parked-domain auction page rather than the historical article.
Screenshot snapshots remain subject to the recorded DOM alignment uncertainty
and do not supply golden content labels.

Focused tests and finite mutation controls also cover arithmetic/reporting,
CSV record boundaries and cell newlines, cache identity and payload limits,
no-default library compilation, and FlareSolverr listener/reporting behaviour.
These are local contracts. They do not close the recorded document fidelity,
authentication, session, network, runtime or whole-parser proof obligations.
At that historical wave-4 repair cut, both aggregate verification commands passed with
CPU affinity 8 and serial test scheduling (`RUST_TEST_THREADS=1`): 465 default
Rust tests, 170 fallback library tests and nine fallback integration
executions, regeneration, and the audit of 105 Lean source declarations. The
full mutation suite also passed at that cut, including
38 registered repair faults and exact source restoration. An unpinned serial
run failed the 500 ms debug stress limit at 548 ms. The
[verification receipt](../benchmarks/review/repairs/verification.json) preserves
that failed run and the successful scheduling conditions; this is not a
universal latency guarantee. The historical
timings in Section 5 predate this source; no new accuracy or 54-fixture latency result
is claimed. A separate five-round repetitive-table experiment on the Intel
Core i9-14900KF reports a 5 MB release retry median of 56.834 ms before and
50.254 ms after the conservative base-prefix and equivalent ASCII-signature
repairs. The [receipt](../benchmarks/review/repairs/performance/webfold-frame-matched.json)
retains observed load, affinity and raw samples; affinity was not exclusive.
This synthetic workload does not establish overall extraction speed. The audited model roots have zero axiom dependencies, without a
proof that the complete Rust implementation refines those models.

### 6.5 Original empty-output cohort

The original 58 successful empty conversions form a fixed diagnostic cohort.
The first repair leaves 53; a complete source review of those 53 is retained in
two [triage reports](../benchmarks/review/repairs/empty-wave3/README.md). These
source classifications are anchor evidence, with no independent visibility or
gold annotation. Footer text, builder badges and social metadata are kept
distinct from requested content.

Three additional real-path contracts recover the captured login page text
(11), a published version-1 CMS article tree (16), and marked JSON HTML page
content (187). Native JSON recovery uses the existing scanner with nested
hydration disabled and the outer document's resolved base URL. The CMS subset
refuses unknown components and visibility-bearing style properties, caps the
script at 4 MiB, child depth at 32, visited tree values at 10,000, and generated
HTML length at 8 MiB. These are local admission limits, not process RSS or a
formal refinement result. The decoder executes no JavaScript. Its tested
authority excludes any external-script attribute, non-JavaScript MIME types,
quoted/commented assignments and template literals before the assignment.

Independent source review found empty/boolean external-script attributes and
nested template literals were initially admitted. The
[candidate archive](../benchmarks/review/repairs/empty-wave1/provenance.json)
is preserved; counterexample regressions fail on that source and pass after
repair. A [second candidate review](../benchmarks/review/repairs/empty-wave2/cms-readonly-review.json)
identified classic-script HTML line comments that could admit a commented
assignment. The final source conservatively refuses unquoted legacy comment
markers; separate regressions distinguish both marker forms and ordinary
quoted-marker text.

The next three native adapters recover an ordered public appointment catalogue
(97), the complete declared video description (455), and a public photo-story
message (710). Catalogue fields include 34 services in nine categories, full
literal descriptions, and permitted duration/price fields. They exclude private,
inactive, admin-only and duplicate records; descriptions may be collapsed in the
initial UI. Video admission requires the original requested video ID, playable,
public and crawlable flags; titles, comments and captions are not recovered.
Photo admission joins the original numeric media ID, paired body text and story
IDs, published metadata and public privacy flags. Its incomplete Relay envelope
contains a complete literal message field, not a complete stream or image result.
Only the bounded non-body save-flow errors are admitted. A forged HTML base cannot
supply any of these identities. The [adapter review](../benchmarks/review/repairs/empty-wave4/final-source-readonly-review.json)
and [final script review](../benchmarks/review/repairs/empty-wave4/final-prefix-readonly-review.json)
record independent source inspection and retained counterexamples.

The photo decoder rejects duplicate JSON keys during bounded deserialisation:
1 MiB input, depth 32, 50,000 values, 32 KiB text and 256 KiB generated HTML.
Booking admits at most 4 MiB, 128 category groups, 10,000 services and 8 MiB HTML;
video limits are 1 MiB input, 32 KiB description and 128 KiB HTML. These are local
admission limits rather than allocator or process RSS guarantees. A separate JSON
photo channel cannot fall through to generic framework decoding after rejection.
Native script regressions exposed quoted-data, Unicode receiver and unrelated-call
false authority, followed by an inner-string prefix bug. The repaired Remix
subset binds a standalone assignment; the RSC subset requires supported literal
global calls and a bounded hex record ID followed directly by a JSON object or
array. These are supported source subsets, not a JavaScript interpreter or complete
Flight implementation. The no-default Remix delimiter matcher does not validate
full JSON grammar. The new adapters are unsupported in the no-default build.

The [historical wave-4 replay](../benchmarks/review/repairs/empty-wave4/live-replay/manifest.json)
retains the same inputs and acquisition failures. Its
[wave-4 58-case tracker](../benchmarks/review/repairs/empty-wave4/original58.json)
leaves 47 empty results and 11 nonempty results, with no newly empty case.
[Complete byte comparison](../benchmarks/review/repairs/empty-wave4/candidate-output-parity.json)
against the 50-empty predecessor changes only outputs 97, 455 and 710; all comparator
outputs and all 1,388 stderr files remain identical. The 54-fixture 211 original
assertions and 785 source checkpoints retain their inputs and pass. This is
historical regression and output-integrity evidence, not an independent
extraction score or the current wave-6 replay. The hardened-cut original58
counter remains 47 empty and 11 nonempty.

A nonempty login page is not recovery of the requested press release; case 849
remains a parked response and 455 lacks its requested comment thread. The
[48-case source audit](../benchmarks/review/repairs/empty-wave4/remaining-source-audit.json)
found 710 as the sole additional requested-body candidate; four public answer
bodies in 8 belong to other question IDs and are excluded. The zero-empty target
fails explicitly: shells, challenges, redirects and the zero-byte 391 remain in
the denominator. The initial browser connection failure is retained as a historical
zero-navigation receipt. A subsequent root connection permits a separate fresh-page
acquisition track. Fresh captures do not replace frozen inputs or change this
cohort counter. No independent accuracy, formal Rust refinement or extraction-speed
claim follows from this wave.

### 6.6 Explicit source-text policies and bounded specification acquisition

The current API adds typed, opt-in policies on the public
`html_extract::to_blocks_with_options` path. `AriaHiddenPolicy::IncludeSubtree`
admits literal text under `aria-hidden="true"`; the default remains
`ExcludeSubtree`. `FormContentPolicy::IncludeNonControlText` admits literal
non-control text in ordinary forms, while its default remains
`ExcludeOrdinaryFormText`. The policies are independent. Form control elements
and their values stay excluded, ordinary-form ancestry continues to block
hydration data under either option, and the recognized legacy ASP.NET form
exception preserves prior behavior. The native and no-default focused gates
pass six ARIA and seven form tests each, including saved late captures for
Terraform article text (case 295) and product title/price/pickup text (case
651). An effective policy mutant makes five form assertions fail while all six
ARIA tests pass; exact source restoration and clean reruns are recorded in the
[form-policy receipt](../benchmarks/review/repairs/empty-wave6/forms/runtime/form-content-policy-gate.json).

A separate review of captured case 399 found that recursive `__NEXT_DATA__`
walking admitted a theme headline and localization/configuration strings as
article content. Native extraction now admits only direct page fields and the
declared section heading/text fields; the repeated JSON-LD heading is suppressed
only when the same heading is already visible. This does not change the frozen
input or original58 count. The no-default fallback admits only a bounded flat
lexical subset and does not claim native JSON parity. The
[hydration-scope receipt](../benchmarks/review/repairs/empty-wave6/hydration-scope/receipt.md)
records the focused source and negative-control evidence.

These options describe admission of source text, not full visibility. The ARIA
policy does not compute layout or pixel visibility; explicit `hidden`, tested
inline `display:none` and `visibility:hidden` guards, hard chrome and script
guards remain active. Hydration ancestry is tracked separately and remains
strict. The shared suppression Boolean has a real parser caller and five
constructive policy contracts. The wave-6 extraction/regeneration and audit
receipts report ten translated kernel roots and 111 source declarations with
empty transitive axiom dependencies. This proves the Boolean policy only: HTML
attribute parsing, the full containment stack, computed CSS, full parser
refinement and machine-code behavior remain outside the theorem. Wave-6
aggregate control verification passes on that captured source; Section 3.4
reports the subsequent acquisition scope and current accepted cut.

The frozen [remaining-47 census](../benchmarks/review/repairs/empty-wave6/visibility/frozen47-census.json)
rehashes the original source archive and every saved fresh-capture identity.
It classifies zero of the 47 remaining frozen inputs as containing the
requested literal body or an exact encoded payload. The original 58-case
counter remains 47 empty and 11 nonempty; later DOM captures and separately
fetched documents are new inputs, not frozen-source recoveries. The census
keeps quality and independent gold null and separates titles, related bodies,
challenges, login shells, parked pages and external resources from requested
content. This is source-review anchor evidence, not a universal claim about
unobserved executable behavior.

For case 977, the frozen Redoc shell points to an external OpenAPI document. A
saved public HTTPS acquisition returned HTTP 200 with 540,743 bytes. A separate
tested call through `NativeFetcher` and the public library `scrape_tiered` path
selected and rendered the named operation on the final source (3.002seconds for
the command including setup;2.66seconds reported by the test).
The renderer returns a bounded, source-backed partial operation/schema excerpt;
it does not execute Redoc JavaScript, resolve external references, or reproduce
complete OpenAPI fidelity. The exact URL, response and test log are pinned in
the [live acquisition receipt](../benchmarks/review/repairs/empty-wave6/perf-cut/redoc-live-execution.json)
and [body receipt](../benchmarks/review/repairs/empty-wave6/acquisition/dashdoc-v4-acquisition.json).
That library test did not establish the separate CLI path. The later coordinator
record in Section 3.4 tests CLI delivery of the selected operation. Neither result
establishes hosted Firecrawl parity, browser rendering, DNS/private-address
enforcement or complete network policy.

The final wave-6 source capture and complete corpus replay pass. Its
[verification receipt](../benchmarks/review/repairs/empty-wave6/perf-cut/verification.json)
records both aggregate gates: the check took44.396seconds and the full
control suite took1416.875seconds. These are command wall times with
CPU affinity8 and `RUST_TEST_THREADS=1`, not extraction-performance results.
The check executes562 native tests,5 adapter tests,172 fallback library tests
and45 fallback focused tests (784 executions). All138 registered repair mutants
compile and fail runtime assertions; clean/restored groups pass with byte-exact
restoration. Inherited proof, parser and two adapter-policy controls also pass.
That wave-6 audit covers 111 authored declarations, 47 required public theorem
names and ten extracted roots with no transitive axiom dependencies.

The first wave-6 final-cut aggregate pass is historical and predates hydration
hardening. The prior pre-tag hardened cut failed the unchanged debug5MB500ms
stress threshold at511.905ms,593.189ms in a focused retry and524.108ms in a
second aggregate run. Those [failed receipts](../benchmarks/review/repairs/empty-wave6/hardened-cut/README.md)
remain retained. The final source stores common short tag names inline and
retains complete owned longer names. Repeated same-workload timings overlap
(inline468.9–637.9ms;Vec543.8–561.9ms), so no general speedup follows.
All1,388 stdout/stderr pairs and108 fixture outputs are byte-identical
to the pre-tag source. Two earlier final-source control runs failed short-diff/source-anchor checks;
the corrected controls pass in a separately recorded complete retry. Both
failed runs are retained.

The original58 tracker still has47 empty and11 nonempty results. Fresh inputs,
API acquisition and policy options remain separate tracks. These results do not
establish independent webpage accuracy, full source refinement, complete
network enforcement or release acceptance.

### 6.7 Requested-content acquisition at the original URLs

The [fresh recovery report](../benchmarks/review/repairs/recovery-native-trace/cumulative-native-final/report.json)
retains all 47 original identifiers and requested URLs. Fifteen cases satisfy
their [finite content contracts](../benchmarks/review/repairs/recovery-native-trace/contracts.json)
through actual Webfold entry points; 32 remain unresolved. The report contains
26 unestablished contracts, five unavailable cases and one rejected case. An
unestablished contract is an unresolved observation, not evidence that the
requested document is absent. No case is removed from the denominator.

The explicit Chromium backend captures computed visible content and bounded
same-origin frames. Navigation, viewport scrolling and eligible disclosure
activations share finite action fuel. Optional document scoping and public
linked-button labels preserve existing form and ARIA policies. Disclosure
captures retain panels before exclusive widgets close them; viewport movement
can reveal author-controlled content without rewriting author CSS. Local
fixtures and compiling source faults test these behaviors. Chromium execution
and its effects have no claimed Lean refinement.

Accepted obligations cover specific requested facts, structure and forbidden
content. Case350 retains ten question/answer pairs in order; case742 retains the
requested housing-dataset links and explanatory facts. Case341 exhausts its
scroll budget before the page bottom, so its accepted facts do not establish
whole-page completeness. Case197 covers track-page metadata, not audio or a
transcript. Case865 covers three product name/price pairs and the observed
catalogue count, not every product in that count. Screenshots capture individual
viewports and are supporting observations, not independently annotated gold.

Case977 passes a separate native selector-identity contract. Its typed trace
retains the actual fragmentless terminal page URL, caller's original operation
fragment, and exact page and OpenAPI response bytes from one CLI execution. The
checker binds the HTML specification pointer, operation tag/identifier, HTTP
method/path, response schema and Markdown to those responses. The observed
terminal URL never gains a manufactured fragment. Missing transport metadata
and unobserved headless terminal routes remain unknown. The trace path is
tested separately from the constructive finite-kernel proofs. Case345's earlier
capture contains unrelated material and remains rejected; further live review
was blocked by the browser's site-safety policy. Authentication, challenges,
parked pages, wrong documents and restricted previews remain unresolved.

Each result binds the actual command output, source capture and immutable
runtime build; rows truthfully retain different runtime versions. Separately,
1,388 saved-input conversion calls remain byte-identical to the preceding cut,
and the frozen original58 counter remains 47 empty/11 nonempty. Both explicit
zero-target gates remain red. This is a finite development recovery result,
without a current speed claim, hosted-service comparison or independent
webpage-accuracy score.

## 7. Independent evaluation protocol

The next experiment targets 1,200 pages across six page-purpose strata and at
least 120 registrable domains. It reserves 300 pages for development and 900
for a sealed test. Domains and publisher/template groups cannot cross splits.
Two independent annotations and adjudication supply gold ordered blocks.
Static and rendered captures form separate tracks with identical frozen inputs
for both conversion arms. These are planned targets; collected count is zero.
The [collection and research tasks](DATASET-TASKS.md) define ownership,
deliverables, acceptance gates and contribution records.

Primary quality measures are token precision/recall/F1 and separate structure
measures for order, headings, links, tables and code. Domain bootstrap intervals
and per-stratum failures accompany aggregate results. Complete converter outputs
must be retained. The manifest gate checks hashes, split separation and receipt
fields; label semantics and the structural scorer require separate review.

## 8. Experiments and proofs required before submission

1. Freeze a new independent test set after fixing the counterexamples. Include
   static/hydrated pages, malformed HTML, language/script diversity, table/code/
   link structure, and explicit retention/precision labels. Development fixtures
   remain regression data once inspected.
2. Predeclare independent paired runs, randomization, primary metrics, refusal
   rules and confidence intervals. Report per-stratum quality, failures and
   size distributions before aggregating latency.
3. Retain complete outputs and a structural Markdown oracle. Mutations must
   detect reordered sections, duplicated text, wrong links, missing headings,
   malformed tables and excess content.
4. Pin the full build graph, translator versions/binaries, runner and input
   hashes in a relocatable artifact. Run clean-checkout gates in CI.
5. Prove full modular associativity and pointwise template-fold refinement; model
   absent entries, per-page deduplication, collisions and rollover explicitly.
6. Derive a parser transition model from the real Rust structures. Establish
   containment and delimiter handling before claiming parsing correctness.
7. Connect bounded-flow operations to the actual lifter/runtime, with allocation
   and recursive-step accounting. Network enforcement needs its own real-path
   contract and tests.

## 9. Related work and research artifacts

The [Ptyktos research repository](https://github.com/Ptyktos/research) contains
the draft
[Twenty-Four Architectures, One Primitive](https://github.com/Ptyktos/research/blob/8a141a90f21ce5a54e10b078744827d62fa6bac6/drafts/fold-architectures/paper.md).
It concerns machine-learning accumulator/readout experiments. It is contextual
prior work on fold-oriented systems, not evidence for Webfold's extraction,
security or performance claims. Its publication and review status has not been
established by this audit.

The [research site's paper catalogue](https://research.ptyktos.com/papers/)
and [benchmark catalogue](https://research.ptyktos.com/benchmarks/) displayed
“Coming soon” when inspected. No Webfold-specific manuscript was found in the
inspected GitHub research tree or the benchmark repository's main and
`paper/parity-harness-audit` trees. The configured GitLab API returned 401 for
authenticated discovery; anonymous research-project search returned no visible
projects. This is an access-limited search, not evidence that no draft exists.

[CleanEval](https://sigwac.org.uk/cleaneval/lrec08-cleaneval.pdf) (LREC 2008)
evaluates web-page cleaning. [Trafilatura](https://aclanthology.org/2021.acl-demo.15/)
(ACL system demonstrations 2021, DOI 10.18653/v1/2021.acl-demo.15) presents
an extraction system and evaluation baseline. [An Empirical Comparison of Web
Content Extraction Algorithms](https://downloads.webis.de/publications/papers/bevendorff_2023c.pdf)
(SIGIR 2023) studies main-content extraction with existing annotated datasets.
These works address text selection; the proposed dataset adds explicit Markdown
structure labels. Its labels and measurements have not yet been collected.

[Aeneas: Rust Verification by Functional Translation](https://arxiv.org/abs/2206.07185)
(ICFP 2022, DOI 10.1145/3547647) supplies the functional-translation approach
used by the extraction toolchain. Webfold's replacement prelude is an additional
trusted component; upstream translation results do not establish its carrier
equivalence. [Charon](https://github.com/AeneasVerif/charon) supplies LLBC extraction
and [Lean 4](https://github.com/leanprover/lean4) checks the resulting proof terms.
A submission needs a fuller literature comparison and confirmed novelty scope.
