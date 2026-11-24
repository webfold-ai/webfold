# Requested-content acquisition wave

Intent: recover the requested documents at the same 47 original URLs through
real Webfold entry points. Frozen HTML and the offline conversion denominator
remain immutable. Fresh acquisition records preserve original ID and URL,
observed final URL, rendered content, output, and runtime identity. Empty,
login, challenge, parked, and unrelated bodies do not close a content case.

Spec: explicit Chromium capability with a fresh isolated session, one finite
navigation action, a deadline, output/frame/network bounds, and public address
checks on upstream connections. Visible DOM and same-origin frames are captured;
ARIA and form policies remain independent. The effectful browser boundary is
covered by executed tests, not a claimed Lean refinement of Chromium.

Ownership:
- Browser: src/acquisition/browser.rs, bench/tests/browser_acquisition_review.rs,
  browser/PLAN.md (Sol).
- Contracts: tools/corpus_review/check_recovery_cases.py,
  bench/tests/test_recovery_cases.py, contracts.json (Luna).
- Baseline sweep: sweep/ artifacts only (Luna), using a preserved binary.
- Integration: src/lib.rs, src/acquisition/cli.rs, this plan (root).
- CLI verification: bench/tests/rendered_cli_review.rs, a focused control runner,
  and a task receipt (root, sequential after integration).

SCOPE: src/lib.rs, src/acquisition/cli.rs, this plan; expose browser acquisition
and explicit --render plus snapshot JSON, with finite action and text policies.
REGISTER: acquisition / CLI; excludes full JavaScript formal refinement and
performance or benchmark accuracy claims.
REFERENCE: /home/socol/Workspace/webfold/ARCHITECTURE.md, current library/CLI,
and the canonical pipeline, primer, and maintainer documents read this turn.
GATE: cargo test --locked --test browser_acquisition_review --test
rendered_cli_review; cwd=/home/socol/Workspace/webfold; 240-second budget.
GRADE: implementation pending final tests and compiling negative controls.
The exported backend and library integration passed cargo check --locked --lib
(exit 0); this is compile evidence only. No pre-implementation failing gate was
executed for this integration slice; the missing-test red and fault controls
are recorded separately and must not be misrepresented as an earlier red.

All Cargo invocations serialize on /tmp/webfold-repair-cargo.lock. Mutations
wait for a source-reader/writer barrier. Previous verification documents are
preserved by historical-preservation.json; the prior ledger JSON is additionally
copied to historical-snapshots/REPAIR-LEDGER.before.json. Prior source archives
remain immutable. Aggregate controls and source/corpus capture follow release
of all source writers.

Harness task (three owned files: tools/webfold/check.sh, tools/webfold/controls.sh, this plan).
SCOPE: retarget current acceptance to the new immutable source/corpus cut and add real rendered acquisition checks.
REGISTER: verification harness; frozen input denominator and require-zero gates remain intact.
REFERENCE: /home/socol/Workspace/webfold/tools/webfold/check.sh and controls.sh read directly.
GATE: ./tools/webfold/check.sh and ./tools/webfold/controls.sh; 1800 seconds each, cwd repository; current capture gate is expected to reject changed runtime source before replacement cut.
GRADE: tested pending aggregate runs; source mutants compile and fail assertions before exact restoration.

Disclosure integration task: src/lib.rs, src/acquisition/cli.rs, this plan.
SCOPE: expose explicit bounded FAQ disclosure capture, consume an action for navigation and each observed activation, and convert captured visible panels.
REGISTER: acquisition / CLI; excludes arbitrary clicks, forms, consent, authentication and unobserved hidden answers.
REFERENCE: /home/socol/Workspace/webfold/src/lib.rs, src/acquisition/cli.rs, browser/next-targets/350/source-plan.json plus actual ordinary UI activation observed in the in-app Browser.
GATE: cargo test --locked --test browser_acquisition_review --test rendered_cli_review; cwd repository,240seconds; exclusive FAQ answers previously absent in actual acquisition. Source fault disabling activation must compile then fail the visible-answer assertion.
GRADE: tested pending released browser implementation and gate; pure reserve_action reused without changing formal premises.

Scroll integration task (src/lib.rs, src/acquisition/cli.rs, this plan).
SCOPE: expose explicit --scroll-document; navigation, actual viewport moves and ordinary disclosure clicks share finite acquisition fuel.
REGISTER: acquisition / CLI; no CSS rewrites, arbitrary scripts, forms, legal/auth/challenge activation.
REFERENCE: /home/socol/Workspace/webfold/benchmarks/review/repairs/recovery-wave1/reference/341-opacity-before-scroll.json plus current browser API/real fixture.
GATE: cargo test --locked --test browser_acquisition_review --test rendered_cli_review;240seconds; current actual341 serialisedHTML omits opacity-zero API cards despite diagnostic innerText. Scroll mutant must compile then fail a visible-body assertion.
GRADE: tested pending actual observer fixture and public replay; pure reserve_action unchanged.


Final harness integration retains three owned paths: check.sh, controls.sh, this
plan. Both harnesses target cut-accepted and the immutable cumulative-render-final
report. The ordinary harness validates all47 rows and mutation controls; the
separate require-zero-unresolved gate stays RED with33 unresolved cases. Full
gates run with RUST_TEST_THREADS=1 and LEAN_NUM_THREADS=1 to serialize fixtures;
no performance threshold, formal premise, input or denominator is changed.
Candidate cut/ and cut-final/ receipts remain unaccepted historical attempts.

Documentation slice: README.md, paper/webfold.md, this plan.
SCOPE: report finite requested-content recovery separately from frozen conversion.
REGISTER: research / documentation; no independent accuracy or current speed claim.
REFERENCE: cumulative-render-final/report.json and contracts.json, cut-accepted/aggregate-check.execution.json.
GATE: check_recovery_cases.py on the retained results; require-zero-unresolved must exit 1 while any original case remains unresolved. Full controls are pending at this edit.
GRADE: tested; fourteen finite content contracts pass, thirty-three remain unresolved; the original frozen conversion cohort remains 47 empty/11 nonempty.
