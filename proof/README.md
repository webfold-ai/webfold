# Constructive extraction proofs

Run from the repository root:

```sh
./proof/regen.sh --check
./proof/regen_acquisition.sh --check
python3 proof/audit.py
python3 proof/controls.py
```

The repository check and mutation suites invoke these commands. Missing tools,
stale extraction, missing contracts, compilation failures and nonempty axiom
dependencies fail the gates. A timeout is inconclusive, never a caught mutant.

## Model and extraction boundary

`extract_algebra.rs` is compiled directly into `html_extract.rs`. The runtime
`Template` calls its frequency-addition and chrome-threshold functions. Counters
wrap modulo 2^32 explicitly in both debug and release; rollover is not a claim
that counters remain monotonic forever. A real `Template` test covers rollover
and threshold equality, and a shared-source mutant must break that test.

Charon extracts the Rust file and Aeneas emits the ten kernel definitions.
`regen.sh` preserves their bodies byte-for-byte, substituting only the support
imports/open declarations and removing backend-specific linter options.
`--check` regenerates in a temporary directory and compares the entire adapted
file, including source locations, against `WebfoldMath.lean`.

The support prelude is **not** Aeneas's interaction-tree `Result`. That type
depends on `propext` and `Quot.sound`, including in theorem statements proved
by reflexivity. Its scalar literal construction also introduces
`Classical.choice`. For this finite, loop-free extraction, `Constructive.lean`
instead supplies:

- `BitVec 8`, `BitVec 16`, `BitVec 32` and `BitVec 64` words (`Std.U8`, `U16`, `U32`,
  `U64`, with `#u8`, `#u16`, `#u32`, `#u64` literals); `U16` carries the OpenType lookup
  type and lookup flag of the shaping kernels;
- explicit success/error results with error propagation;
- modular wrapping addition and checked addition, subtraction, multiplication,
  division and remainder (a zero divisor is an error, as Rust panics);
- Rust `as` casts between those unsigned widths (`UScalar.cast`, truncating);
- fixed-width literals and the generated Rust operations' expected names.

This is an explicit change of model carrier, not an equivalence theorem about
upstream interaction trees. The original fourteen logical contracts are
preserved over this carrier, without extra hypotheses. Five additional proofs
cover counter rollover, checked overflow/underflow, retry at one, and absence
of overflow for every ASCII normalisation input. Two further proofs establish
left identity and associativity when the natural sum remains below 2^32. Five
further contracts characterize the extracted ARIA policy: totality, default
suppression, the explicit-hidden guard, opt-in behavior, and concrete cases. Full
modular associativity and whole-map refinement remain open. Future loops, effects or
unsupported operations require a reviewed extension; this is not a general
replacement for the Aeneas runtime.

The trust boundary includes Rust/Charon/Aeneas translation, this small prelude,
the deterministic import adapter, and Lean's kernel. The adapter checks the
ten-function surface and body identity; Lean checks the resulting definitions
and proofs. This is not a proof of the translator or of machine-code execution.

## Shaping kernels (G2)

Eight loop-free decisions of the text shaper are kernels of `extract_algebra.rs`,
called by `src/render/shape.rs` through `html_extract::algebra`: `font_lookup_type`,
`font_glyph_skipped`, `font_lig_step`, `font_feature_on`, `font_scale`,
`font_mark_base_candidate`, `font_mark_attach` and `font_spacing_after`.
`MoliProofs.lean` proves each extracted definition equal to its function in
`MoliSpec.Shaping` (`font_*_refines`); `font_scale` under the bounds the shaper
keeps (magnitude below 2^20, size below 2^32 1/64 px, units per em below 2^16).

The boundary: the loops stay in Rust and are not extracted. The ligature
component walk, the ligature set, the string, the lookup plan (required feature
plus enabled optional features), the forward base search, the run's pen and the
letter-spacing per cluster are read as the recursions `matchComps`, `ligAt`,
`applyLookup`, `shapeLigs`, `planOrder`, `baseOf`, `paint`, `width` and
`spacing`; the theorems about those recursions (no character lost or
duplicated, anchors meet, attachment keeps the width, one spacing per cluster)
are about the spec, and the correspondence of each Rust loop to its recursion
is by review and runtime tests, not by proof. Table parsing (offsets, coverage,
class definitions, anchors, `ToUnicode`) is unmodelled. Contextual lookups,
MarkToMark (`mkmk`, GPOS 6), MarkToLigature and cursive attachment are not
applied and not specified.

## What zero axioms means here

`audit.py` selects declarations using Lean's module ownership and declaration-range
metadata in `Constructive`, `WebfoldMath`, `WebfoldProofs` and `WebExtractionFlow`.
This covers source-located definitions, theorems, private lemmas, instances,
constructors and projections. It checks **transitive** dependencies with
`Lean.collectAxioms`, with no axiom allowlist: `propext`, `Quot.sound`,
`Classical.choice`, custom axioms and `sorryAx` all fail. The original scope covers **111 authored declarations**. The acquisition
scope now adds **62 source declarations**, including acquisition and frame-traversal kernels,
three enums and their constructors, seventeen required public contracts and
private constructive lemmas. Both audits require empty transitive dependency
sets. The combined scope checks **173 source declarations; the required public
theorem and extracted-root inventories are enforced by the audit**; deletion cannot silently
reduce either contract set.

Compiler-generated declarations without source ranges, such as `injEq`, are not
additional roots; dependencies on them are still traversed. The scope is the
selected source declarations, not every declaration distributed with Lean or
arbitrary declarations emitted by future metaprograms without source metadata.

The earlier line-based discovery missed indented declarations and instances.
An adversarial control reproduced a false pass after adding a choice-dependent
theorem. The replacement also found an unused `Repr` derivation carrying
`propext`; that derivation was removed without changing the flow model.

Permanent negative controls cover regenerated-source drift, shared runtime
assertions, choice-dependent and indented/attributed theorems, a noncomputable
instance, and deletion of kernel-facing or flow contracts, including bounded
associativity. Shared ARIA-policy mutation and deletion of the required
`aria_policy_nonvacuous` contract are registered controls. The prior accepted pilot
control suite passed with 138 registered repair faults and nine acquisition
faults. The coordinator suite adds three dispatch faults and source, contract
and enum-admission controls; its aggregate acceptance passes both full repository gates. Task-level mutation
receipts do not substitute for that aggregate run. Every mutation is restored
before the clean gate is rerun.
The controls first build and audit a copy containing only the checked-in proof
sources and configuration, ensuring that missing module roots cannot be hidden
by pre-existing compiled files.

## Historical accepted cut

The [final captured-source verification](../bench/webfold/benchmarks/review/repairs/empty-wave6/perf-cut/verification.json)
records both aggregate gates passing,784 Rust test executions and the
111-declaration audit with empty transitive axiom sets. All47 required public
theorem names and ten extracted roots remain present. The full138 registered
repair faults, inherited formal controls and adapter-policy controls pass with
exact source restoration. Earlier short-diff/source-anchor failures are retained
beside the complete successful retry.

The pre-tag hardened source failed the unchanged debug stress threshold in
retained receipts. Tag-storage timings overlap and do not establish a general
speedup. Zero axioms in this selected proof scope does not establish full
parser, runtime, network or machine-code refinement; the original58 cohort
still has47 empty outputs. The paper and wave record preserve those boundaries.

## Coverage and remaining work

The frequency/threshold kernel is shared with the real `Template` call path.
The ARIA suppression Boolean is also called by the real parser policy and
containment decisions. Its five contracts establish that Boolean policy only;
they do not establish HTML attribute parsing, computed CSS visibility, full
parser refinement or machine-code equivalence. The IPv4, tag-ID, guard, retry
and escalation predicates remain reference models; their theorems do not prove
that every network/parser/runtime path uses those predicates. In particular, the guard's inequality theorem does
not prove hash injectivity, and the zero-budget theorem alone does not prove
runtime retry termination.

`WebExtractionFlow` is a separate bounded-state flow model, already constructive.
Its relation to the JavaScript lifter, substrate and DOM remains an explicit
model-to-runtime obligation. Empty axiom sets do not discharge that obligation
or the repository's broader security and complexity claims.

Lean is pinned by `lean-toolchain`; the Lean build has no external packages.
Regeneration requires the configured Charon and Aeneas binaries. Override
their paths with `WEBFOLD_CHARON` and `WEBFOLD_AENEAS` when needed; changing
tool versions requires regeneration comparison and the same proof/control gates.

## Acquisition pilot

`extract_acquisition.rs` includes the executing `src/acquisition/core.rs` directly.
Charon and Aeneas extract eligibility and action reservation;
`regen_acquisition.sh` preserves their generated bodies and uses the same finite
constructive carrier. The contracts establish eligibility exactly when an
authorized action has positive budget, unchanged refusal, exact decrement,
non-increase and strict decrease for an eligible action. Concrete success and
refusal witnesses make the domain non-vacuous.

The library calls these kernels before the initial fetch, recognized ReDoc
specification fetch and fallback navigation. The CLI adds an outer deadline.
These proofs cover the scalar decision core; the transport, deadline scheduler
and placement of calls are checked by runtime tests and mutation controls.
They do not bound redirects, robots requests, bytes or RSS. The pilot's
[verification record](../bench/webfold/benchmarks/review/repairs/acquisition-pilot/README.md)
keeps actual acquisition separate from the unchanged frozen-input cohort.

The [accepted pilot receipt](../bench/webfold/benchmarks/review/repairs/acquisition-pilot/cut/verification.json)
records both full repository gates passing, 794 Rust test executions, the
combined 126-declaration audit and nine compiling acquisition assertion faults.
An executing Rust guard mutant regenerates successfully and breaks the Lean
eligibility theorem; exact source/model restoration returns green. Prior
accepted harness/document bytes are preserved under the pilot's
`cut/historical-snapshots/`, matching the historical verification descriptors.


## Typed acquisition coordinator

`extract_acquisition.rs` also includes the executing
`src/acquisition/coordinator.rs`. Its closed 3×2 table maps Clean, Blocked and
Empty responses under DOM-navigation or conversion-only capability to five
strategies. Nine new constructive contracts establish the complete table,
totality, conversion-only refusal of navigation and reachable recovery/refusal
witnesses. The actual library dispatcher calls this selector; runtime tests and
compiling call-site bypass controls check its placement.

The enum adapter removes exactly three generated `@[discriminant isize]`
annotations. Named constructors, their order and every generated function body
are retained byte-for-byte. Numeric enum readers/casts are outside this admitted
model. The adapter accounts for the entire generated body and rejects extra
commands, declarations, variants or unsupported operations. Numeric reads,
trailing commands and unregistered abbreviations have explicit negative controls.
This reviewed adapter extension does not prove integer enum representation or
the translator itself.

The [coordinator wave](../bench/webfold/benchmarks/review/repairs/coordinator-wave1/README.md)
records the accepted current capture and full gates. Page navigation still
fetches and builds a DOM without JavaScript execution; selecting that capability
does not prove remote availability or supported Engine execution.


The [current accepted verification](../bench/webfold/benchmarks/review/repairs/coordinator-wave1/cut/verification.json)
records 796 Rust test executions, 149 audited source declarations with zero
transitive axioms, 64 required public contracts and 13 kernel roots. All 138
inherited repair faults and 12 acquisition faults pass, including the actual
selector-call bypass; all sources are restored byte-for-byte. Five new formal
controls exercise source refinement, numeric enum admission, complete-body
coverage and required-contract retention.
