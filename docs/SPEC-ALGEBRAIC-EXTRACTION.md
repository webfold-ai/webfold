# Extraction contracts and formal obligations

This specification distinguishes checked results from requirements. The
repository working agreement in `AGENTS.md` remains binding; the implemented
gates do not establish every requirement listed there.

## Concrete state and arithmetic

`Block` contains Markdown, a 64-bit signature and links. For a page `P`, let
`S(P)` be the set of signatures in its blocks. `Template::fold` increments its
page count and each entry in `S(P)` once, using addition modulo 2^32. Rendering
keeps an input block when its signature is absent or its stored count is below
`min_pages`. Threshold zero therefore differs for absent and present entries.

The shared Rust functions `template_freq_add` and `is_chrome` in
`proof/extract_algebra.rs` are called from `src/html_extract.rs`. Charon/Aeneas
regeneration preserves the generated kernel bodies while the explicit
constructive prelude supplies finite-word/error semantics.

## Checked formal surface

See [proof/README.md](../proof/README.md) for the trusted translation boundary
and [WebfoldProofs.lean](../proof/WebfoldProofs.lean) for exact statements.

| Result | Exact scope |
|---|---|
| Frequency commutativity, both identities and bounded associativity | U32 modular addition; associativity requires the natural three-word sum below 2^32; no map-fold correspondence theorem |
| Complementary chrome/content predicates | Boolean threshold decisions; no semantic boilerplate oracle |
| IPv4 rejection facts | Selected first-two-octet inputs to a reference predicate |
| Tag sentinel | Numeric tag ID zero is not dropped; no parser stack theorem |
| Guard facts | Equal/distinct coordinate predicate; no hash injectivity |
| Retry boundaries | Budget zero stays zero and one becomes zero; no runtime termination theorem |
| Escalation facts | Reference blocked/thin/dense Boolean cases |
| Arithmetic boundaries | Counter rollover, checked byte overflow/underflow, total ASCII normalization |
| Flow model | Structurally recursive evaluation, bounded list footprints, frame/congruence results under stated hypotheses |

The flow model has no application/redex constructor. Its total evaluation does
not imply total faithful JavaScript evaluation. Runtime lift/op correspondence
is a separate obligation.

## Open requirements and falsifying cases

| Requirement | Current evidence or gap | Completion evidence |
|---|---|---|
| HTML containment and attribute correctness | Nested hidden and raw-text delimiter regressions repaired; literal less-than text, self-closing script and hydration re-entry counterexamples remain | Shared Rust state model, loop invariants and adversarial tests |
| Linear scanner cost and depth ≤64 | Growable stacks and stack searches; no enforced 64-depth cap | Defined input/output cost model, depth handling, size-series measurements and proof |
| Signature properties | 128-to-64 compression permits collisions | State only properties actually proved; evaluate collision behavior separately |
| Template merge law | Shared scalar operation; per-page uniqueness and table behavior remain outside proof | Associativity, pointwise merge and runtime fold refinement, including rollover |
| Worst-case constant table operations | Not established by expected/amortized hash lookup | Bound collision/probe behavior or use a structure with the required worst-case contract |
| 64 KiB total runtime bound | Linear-memory allocation excludes DOM, strings and boxed terms | Whole-state resource accounting and explicit refusal on every allocation path |
| Bounded runtime reduction | Outer fuel loop exists; steps recurse and clone | Decreasing operational measure and error semantics for the actual evaluator |
| SSRF prevention | Reference predicate is not connected to every fetch/redirect/proxy route | Destination resolution/redirect policy and adversarial real-path tests, including IPv6 |
| Dynamic escalation success | Selected implementation and fixture paths | Declared supported fragment, final-state contracts and failure propagation |

“Zero-fiber cancellation” and “injectivity” are not interchangeable. For the
actual formula, `mix2(0, 3) = mix2(1, 2) = 2^64−3`; both pairs have
distinct coordinates. Collision-free pair encoding is impossible over the
full 128-bit input domain into 64 bits.

## Acceptance procedure

1. Run `proof/regen.sh --check` to detect source/model drift.
2. Run `python3 proof/audit.py`; Lean builds and traverses transitive axiom
   dependencies of source-located declarations in the four audited modules.
3. Run `python3 proof/controls.py` for source, runtime, axiom-discovery and
   required-contract mutations. Compilation alone does not establish zero axioms.
4. Run the aggregate Rust/perimeter and mutation gates from `AGENTS.md`.
5. For a new runtime or complexity claim, add a real-path gate and a negative
   control specific to that obligation. Do not substitute an existing model lemma.

Missing tools, failed commands and timeouts leave acceptance incomplete.
