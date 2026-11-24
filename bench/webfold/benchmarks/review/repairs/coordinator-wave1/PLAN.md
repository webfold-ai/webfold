# Source-connected typed acquisition dispatch

2026-10-01. Current wave is accepted with grade **tested**; [verification](cut/verification.json).

Intent: route actual classified responses through a closed typed strategy table,
without changing selected-operation content, action placement or conversion.
Falsifier: an Empty response with DOM navigation capability skips explicit
specification recovery or an unsupported capability selects a navigation action.
The fallback capability means DOM navigation, not JavaScript execution.

Contract: Clean -> ReturnMarkdown for either capability; Blocked -> DomNavigation
when available, otherwise RefuseBlocked; Empty -> OpenApiThenDomNavigation when
available, otherwise PreserveEmpty. Budgets remain mandatory at each effect.
All original frozen inputs and prior accepted archives remain untouched.

Task ownership:
- B1 Luna runtime: src/acquisition/coordinator.rs, src/lib.rs,
  bench/tests/redoc_acquisition_review.rs. Focused gate 180 seconds; missing-interface
  red, exhaustive 3x2 table, actual selected-operation path, compiling bypass
  fault and exact restoration.
- B1a Luna probe: /tmp-only enum extraction feasibility, before expanding the
  existing adapter's admitted syntax. No shared source mutations.
- B1b Luna extraction (after B1 release): proof/extract_acquisition.rs,
  proof/regen_acquisition.sh, proof/AcquisitionMath.lean. Preserve emitted bodies.
- B1c Luna constructive proofs: proof/AcquisitionProofs.lean,
  proof/AcquisitionAudit.lean (and lakefile only if required). Check all new
  source-range declarations; no axiom allowlist, including sorryAx.
- Root integration tasks: <=3 paths each, serialized controls and capture.

SCOPE: typed runtime selector, real library dispatch and focused ReDoc tests.
REGISTER: acquisition dispatch; no new IO, parser, JS, transport or speed claim.
REFERENCE: /home/socol/Workspace/webfold/docs/VERIFIED-RECOVERY-ENGINE.md.
GATE: cargo test --locked --test redoc_acquisition_review --test
acquisition_core_review, 180-second whole limit; observed red retained by B1.
GRADE: pending source test, extraction, proof, fault and aggregate receipts.

Source mutations wait for extraction readers to release their source paths.
All aggregate acceptance must use a fresh coordinator source cut; the prior
pilot gates remain historical. Existing finding IDs and cohort denominators
are preserved; no frozen-case closure or speedup is assumed.

## Reviewed enum adapter extension

The real enum probe emits three `@[discriminant isize]` annotations. Upstream
Aeneas/Data/Discriminant.lean generates integer-discriminant readers and
instances from this attribute. The existing Constructive prelude does not
provide that support. The admitted selector matches named variants only; it
does not read, cast or compare their numeric representation.

The adapter may remove exactly these three annotation lines while preserving
the three emitted inductives, constructor names/order and every function body
byte-for-byte. This explicitly extends the trusted adapter perimeter. Numeric
discriminant operations, alternative representations, extra variants/functions
or unsupported effects must fail closed. Separate regeneration/compile and
changed-branch controls verify the admitted extension; no general enum numeric
semantics or translator correctness is claimed.

Integration acceptance also requires a dispatcher-bypass mutant on the real
`src/lib.rs` call site, forcing direct Markdown for the recorded ReDoc shell.
The selected-operation test must fail an assertion with the selector itself
unchanged. A separate conversion-only capability mutation must fail the
exhaustive table. Runtime guard-placement and existing pilot controls remain
registered. Proof controls regenerate an altered selector body and require the
corresponding Lean contract to fail, then restore exactly.

Permanent dispatcher controls task Arc:
SCOPE: tools/webfold/acquisition_controls.py, bench/tests/redoc_acquisition_review.rs
and this plan; register wrong recovery selection, unsupported capability and
real dispatcher bypass as compiling assertion faults.
REGISTER: dispatch and prior nine pilot invariants; no production changes.
REFERENCE: executing coordinator.rs and selected-operation integration test.
GATE: acquisition_controls.py, 600-second whole limit, named assertion failures
with exit 101 and final exact source restoration; pending released proof lane.
GRADE: runtime selector fault already red/restored-green; permanent trio pending.

Formal control integration Arc:
SCOPE: proof/controls.py and this plan; register selector source refinement,
numeric-discriminant rejection and required selector-contract deletion.
REGISTER: extraction admission and constructive contract completeness.
REFERENCE: executing coordinator.rs, regen_acquisition.sh and AcquisitionAudit.lean.
GATE: proof/controls.py, 600-second whole limit; changed generated selector must
fail its Lean contract, unsupported numeric use must fail admission, renamed
required witness must fail audit; restoration returns each gate green.
GRADE: pending full source/formal controls after all proof writers release.

Evidence-cut harness task Arc:
SCOPE: tools/webfold/check.sh, tools/webfold/controls.sh and
tools/corpus_review/check_empty_cases.py; bind current coordinator capture while
preserving all prior pilot receipts.
REGISTER: source/corpus/repair integrity; no scoring or denominator changes.
REFERENCE: coordinator-wave1/cut/provenance.json, source97 and prior-output parity.
GATE: aggregate check and controls, each whole invocation ceiling 2100 seconds;
fault gates require assertion red and restored green, timeout is inconclusive.
GRADE: pending exact current-cut aggregate exit receipts.


Acceptance: both complete repository gates exit 0 on the 97-file source capture. The check runs
796 Rust test executions and audits 149 source declarations, 64 required public
contracts and 13 extracted roots with zero transitive axioms. All 138 inherited
repair faults and 12 acquisition faults pass with exact restoration. Five new
formal controls catch changed selector semantics, numeric enum reads, trailing
commands, an unregistered abbreviation and deletion of a required witness.
The initial debug stress timing failure is retained; the unchanged timing gate
and full check pass on retry. No speed improvement is claimed.

Current CLI case977 retrieves the requested operation with four finite checks;
all 1,388 saved-input calls remain byte-identical. The original 58 remain 47 empty
and 11 nonempty. Earlier pending-grade Arc lines above are retained as pre-edit plans;
this acceptance paragraph and the immutable verification record supply results.
