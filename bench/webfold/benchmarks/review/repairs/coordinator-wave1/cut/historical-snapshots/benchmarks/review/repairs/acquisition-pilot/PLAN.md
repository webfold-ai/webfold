# Acquisition pilot: selected API operation through the CLI

2026-10-01. Scoped pilot accepted; original frozen-case dispositions unchanged.

First vertical slice: executing scalar action budget -> source inclusion and
constructive Aeneas/Lean refinement -> actual CLI acquisition of case977.
Default budget3 counts top-level acquisition actions. It does not count transport
redirects/retries/robots requests and is not a byte, RSS or network SSRF guarantee.
The original frozen58 inputs and47 empty outcomes remain a separate cohort.

Ownership wave1:
- Luna core: src/acquisition/core.rs; src/lib.rs; bench/tests/acquisition_core_review.rs.
- Luna extraction: proof/extract_acquisition.rs; proof/regen_acquisition.sh;
  proof/AcquisitionMath.lean. Wait for runtime core release before regeneration.
- Root ReDoc integration: src/acquisition/redoc.rs; this PLAN.md.
- Root CLI task follows source integration, with at most three owned files per task.

SCOPE: src/acquisition/redoc.rs and this plan; validate pointer/selector before
reserving a specification-fetch action; absent pointers do not consume budget.
REGISTER: acquisition action count only; transport/memory/identity boundaries
remain explicit; no default content-policy or corpus changes.
REFERENCE: /home/socol/Workspace/webfold/src/acquisition/redoc.rs and
/home/socol/Workspace/webfold/tests/redoc_acquisition_review.rs.
GATE: focused acquisition_core_review and redoc_acquisition_review; initial
missing action-budget interface is red; whole-invocation ceiling180s.
GRADE: pending clean/assertion-mutant/restored-green evidence.

Shared-source mutations and full gates wait until all writers release. Old
source/corpus archives remain historical; new captures bind the final pilot source.

CLI delivery task Arc:
SCOPE: src/main.rs, src/acquisition/cli.rs, bench/tests/cli_acquisition_review.rs;
route URL scraping through the budgeted library and enforce one outer timeout.
REGISTER: CLI acquisition; offline conversion unchanged; no finalURL/DNS claim.
REFERENCE: /home/socol/Workspace/webfold/src/main.rs and src/lib.rs.
GATE: cargo test --locked --test cli_acquisition_review; baseline101 on actual
exit-status assertions; local HTTPS bind requires network-enabled tool execution;
ceiling180s. Authority policy rejects localhost/non-default-port ReDoc sources,
so selected-operation success additionally runs against the real public page.
GRADE: focused3tests pass; publicCLIcase977 finitefieldchecksexit0. Fault controls pending.

CLI compatibility task: bench/tests/cli_review.rs only. Expected transportfailures
retain exit1/empty stdout; scrape native errors carry fetch error context, other
commands retain curl. Observed oldmessageassertion101; revised3testgate0.

Formal integration task Arc:
SCOPE: proof/audit.py, proof/controls.py, tools/webfold/check.sh;
require acquisition regeneration, all authored declarations, and source mutant.
REGISTER: source/model proof boundary, no IO or global termination claim.
REFERENCE: /home/socol/Workspace/webfold/proof/regen_acquisition.sh.
GATE: proof/audit.py and proof/controls.py under540/600s; pendingreleasedA3proofs.
GRADE: pending freshbuild/emptyaxiom/mutation evidence.

Evidence-cut harness task Arc:
SCOPE: tools/webfold/check.sh, tools/webfold/controls.sh,
tools/corpus_review/check_empty_cases.py; bindnewcaptureandpreserveoldreceipts.
REGISTER: integrity, fixedcohort and permanentpilotfaults.
REFERENCE: current acquisition-pilot/cut corpus/replay capture.
GATE: aggregatecheck andcontrols; eachwholeinvocationceiling2100s.
GRADE: pendingcurrentcapture, exactrestoration and observedaggregateexits.

A3 handback: fresh extraction, lake build and source-metadata audit exit 0.
All 15 new authored declarations have empty transitive axiom sets. An isolated
copy of the executing Rust guard changed from > 0 to > 1 regenerates successfully
and fails the eligibility theorem; exact source/model restoration returns green.
All implementation writers have released their paths for aggregate acceptance.

Guard-placement acceptance extension (Luna adversarial handback):
SCOPE: bench/tests/acquisition_core_review.rs, tools/webfold/acquisition_controls.py,
this plan; exercise initial, Empty fallback and Blocked fallback refusal.
REGISTER: top-level action placement; runtime source remains under the existing
serialized mutation lane. Test/control files have one root writer and are not
owned by the running inherited controls.
REFERENCE: clean archived src/lib.rs and Luna candidate patches.
GATE: full acquisition runner, nine compiling assertion mutants, 600-second
whole limit; focused clean gate seven tests; no earlier failing fallback test
existed, so the injected guard-removal controls supply the red evidence.
GRADE: pending executing controls; source archive remains unchanged.

## Final acceptance

The full mutation suite exits 0 in 775.53 seconds. It includes all 138 inherited
repair faults, nine compiling acquisition faults, source/formal controls and
artifact-integrity controls. All original source bytes are restored. The final
post-control repository check exits 0 in 32.76 seconds, with 794 Rust test
executions and 126 source declarations carrying empty transitive axiom sets.
These times describe gate execution, not product performance.

`cut/verification.json` binds the complete logs, source archive, proof sources,
pilot controls, 1,388-call parity and real case977 CLI output. The source cut
still has 96 members under its original pilot hash. The strict zero-empty target
correctly exits 1: all original 58 stay present, 47 empty and 11 nonempty.

Next bounded runtime slice: typed strategy selection in coordinator.rs, actual
library dispatch and a focused selected-operation test. Name the fallback
capability for DOM navigation, since that Page path does not execute JavaScript.
Probe enum extraction, then add generated model/proofs in separate <=3-file
slices. A compiling dispatch fault must bypass specification acquisition and
fail the selector/selected-operation gate. Broader readiness, identity and
transport bounds remain subsequent obligations in the engine plan.
