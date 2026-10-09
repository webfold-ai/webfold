# Verified acquisition pilot

The URL `scrape` CLI can retrieve the requested operation from case977's public
ReDoc page. It shares the library's finite action budget and enforces an outer
deadline. The [actual CLI output](case977-cli.md) contains the requested
`GET /transports/{uid}/` operation, `readTransport`, `lookup_field` and
`RetrievedTransport`; its [execution receipt](case977-cli.json) records exit 0.

The two executing Rust budget kernels are included directly in Charon/Aeneas
extraction. Eight Lean contracts establish eligibility, refusal, exact charging,
non-increase and strict decrease, with concrete witnesses. The new audit checks
15 source declarations including private helpers and finds zero transitive
axioms. Combined scope: 126 declarations, twelve kernels, 55 required public
contracts. Translation, the constructive carrier and Lean remain in the trusted
perimeter; IO placement and deadlines are tested separately.

The [source archive](cut/provenance.json) pins 96 runtime/adapter source members.
All 1,388 saved-input calls match the preceding perf-cut byte-for-byte in
[pilot parity](cut/pilot-output-parity.json). The original 58 frozen cases remain
47 empty and 11 nonempty. Live selected-operation acquisition and frozen-input
conversion are separate results.

The [sealed verification receipt](cut/verification.json) records both full
repository gates passing. The final check runs 794 Rust test executions and both
zero-axiom audits. The mutation suite rejects 138 inherited repair faults and
nine pilot faults, including removal of the initial, specification and both
fallback guards, plus charging, fragment, routing and deadline faults. Every
mutant reaches its named failing assertion; all source bytes restore exactly.
Historical receipt bytes remain available in `cut/historical-snapshots/`.
See the [task plan](PLAN.md).

This slice establishes the decision core and one actual acquisition route.
Typed strategy selection, script readiness and the broader recovery matrix
remain subsequent bounded tasks. Action count does not bound transport
redirects, retries, robots requests, bytes or RSS. No speedup is claimed.
