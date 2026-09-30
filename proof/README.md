# Constructive extraction proofs

Run from the repository root:

```sh
./proof/regen.sh --check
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

Charon extracts the Rust file and Aeneas emits the nine kernel definitions.
`regen.sh` preserves their bodies byte-for-byte, substituting only the support
imports/open declarations and removing backend-specific linter options.
`--check` regenerates in a temporary directory and compares the entire adapted
file, including source locations, against `WebfoldMath.lean`.

The support prelude is **not** Aeneas's interaction-tree `Result`. That type
depends on `propext` and `Quot.sound`, including in theorem statements proved
by reflexivity. Its scalar literal construction also introduces
`Classical.choice`. For this finite, loop-free extraction, `Constructive.lean`
instead supplies:

- `BitVec 8`, `BitVec 32` and `BitVec 64` words;
- explicit success/error results with error propagation;
- modular wrapping addition and checked addition/subtraction;
- fixed-width literals and the generated Rust operations' expected names.

This is an explicit change of model carrier, not an equivalence theorem about
upstream interaction trees. The original fourteen logical contracts are
preserved over this carrier, without extra hypotheses. Five additional proofs
cover counter rollover, checked overflow/underflow, retry at one, and absence
of overflow for every ASCII normalization input. Future loops, effects or
unsupported operations require a reviewed extension; this is not a general
replacement for the Aeneas runtime.

The trust boundary includes Rust/Charon/Aeneas translation, this small prelude,
the deterministic import adapter, and Lean's kernel. The adapter checks the
nine-function surface and body identity; Lean checks the resulting definitions
and proofs. This is not a proof of the translator or of machine-code execution.

## What zero axioms means here

`audit.py` enumerates explicit mathematical declarations in `Constructive`,
`WebfoldMath`, `WebfoldProofs` and `WebExtractionFlow`, including private lemmas.
It checks every root's **transitive** dependencies using `Lean.collectAxioms`,
with no allowlist: `propext`, `Quot.sound`, `Classical.choice`, custom axioms and
`sorryAx` all fail. The current 78 roots have empty dependency sets.

Lean-generated convenience declarations, such as constructor `injEq` lemmas,
are not additional audit roots. If any audited declaration uses them, their
dependencies are still traversed. The claim concerns these explicit roots and
their dependencies, not every declaration distributed with Lean.

Four permanent negative controls check regenerated-source drift, the shared
runtime assertion, a newly added `Classical.choice` theorem, and deletion of a
required contract. Every mutation is restored before the clean gate is rerun.
The controls first build and audit a copy containing only the checked-in proof
sources and configuration, ensuring that missing module roots cannot be hidden
by pre-existing compiled files.

## Coverage and remaining work

The frequency/threshold kernel is shared with the real `Template` call path.
The IPv4, tag-ID, guard, retry and escalation predicates remain reference
models; their theorems do not prove that every network/parser/runtime path
uses those predicates. In particular, the guard's inequality theorem does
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
