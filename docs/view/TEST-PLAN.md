# TEST-PLAN.md — Project webfold-view

Four-layer test pyramid: UNIT, INTEGRATION, E2E, PARITY. Every layer names
its oracle — the thing that decides pass or fail — and its negative-control
protocol. Status (verified 2026-10-09): the harnesses below are partly implemented. Each layer
has a "Current status" block stating what ran, on which host, and what did not. Host: 4 vCPU
Intel Xeon 2.80 GHz VM, Linux 6.18.44-fc-v80, rustc 1.97.0, `webfold` pinned at 8b164d6.
Where this plan says a test "MUST" exist and none does, the block says so rather than
treating the plan as done.

---

## UNIT

**Scope:** `apeiron`/`hashtrinity` invariants as consumed by `webfold-view`'s L0;
lexer/arena bounds in L1; monoid folds in L1's layout accumulation.

**Oracle:** the invariant's own formal statement (post-M1, the Lean proof in
`proof/*.lean`) cross-checked against the Rust implementation's test
assertions. Pre-M1, the oracle is the stated bound in `SPEC.md` §6.

**Negative mutation control protocol** — identical to `webfold`'s
`tools/webfold/controls.sh` (BASELINE GREEN → MUTANT RED → RESTORE GREEN),
adapted into `tools/webfold-view/controls.sh` at M0:

1. **BASELINE GREEN:** run the focused gate on clean source. Record exit 0.
2. **MUTANT RED:** apply a named, single, critical-invariant-breaking
   mutation (e.g. disable the arena stack-depth guard, set the fold's
   odd-pair guard to 0, disable a bounds check). Run the same gate. Record
   exit nonzero.
3. **RESTORE GREEN:** revert the mutation via `git checkout` or `cp` from a
   saved clean copy — not by hand-editing back. Run the gate a third time.
   Record exit 0.

A control that stays green through step 2 is rejected: it proves the gate
cannot detect the fault it claims to guard.

**Critical invariants requiring a named control (per `PLAN.md` milestone):**

| Invariant | Milestone | Mutation |
|---|---|---|
| L1 tokenizer stack depth bound | M2.2 | Set bound from 64 to unbounded. |
| L1 arena allocation bound | M2.3 | Allow allocation past declared bound. |
| L1 layout fold commutativity | M2.4 | Make fold order-dependent. |
| L0 hash-table key-collision handling | M2.1 | Ignore key collisions on insert. |
| L2 UT-seam error propagation | M2.5 | Swallow UT-seam errors silently. |

**Current status (2026-10-09):** 44 unit tests in `src/` pass (`cargo test --locked
--workspace`, 0 failed), plus 31 in the bench bins (matrix 14, `dom_parity` 6,
`quality_parity` 4, `fixture_registry` 3, `provenance_record` 3, `m0_footprint` 1, shown by
the same command). Mutation controls: 14 of the 20 scripts under
`tools/webfold-view/mutants/` ran BASELINE GREEN, MUTANT RED, RESTORE GREEN here (cdp matrix,
cdp conformance parser, dom_parity, quality_parity, m0_1 to m0_5, m1_5, m2_1, m2_3, m2_5,
provenance_record). The other 6 could not run here: m1_1 to m1_4 and the Lean leg of m2_2
need `lake`, and `footprint_compare_self_baseline` needs Chromium. Gaps against the
table above: **no control exists for L1 layout fold commutativity (M2.4)**; the Lean oracle
(`proof/*.lean`) was only partly checked (three Aeneas-free files elaborated with plain `lean`;
`lake build` not run), so "post-M1 the oracle is the Lean proof" is not yet established on
this host. Two controls were found to be vacuous and were re-pointed at production code in
this pass (`quality_parity`, `dom_parity`).

**Reporting:** every UNIT result reports quality (pass/fail against the
invariant) and, where a bound is timing- or memory-sensitive, latency and
RSS against a baseline — the three-column discipline from `TEST-PLAN.md`
§PARITY, REG-1, applied at the unit level wherever a number is claimed.

---

## INTEGRATION

**Scope:** `webfold` fetch + `superdocuments` conversion, exercised through
`webfold-view`'s embedded surface (L3 wiring, `PLAN.md` M0.2/M0.3).

**Oracle:** `superdocuments`'s `DocumentGraph` is the provenance oracle.
Every converted document passing through `webfold-view`'s L3 MUST preserve
`DocumentGraph`'s per-region provenance, source labels, and reading order
unmodified. A test compares the `DocumentGraph` `webfold-view` receives from
`superdocuments` against the `DocumentGraph` `webfold-view`'s structured surface
(L4, M0.4) exposes to the host application — they MUST match on provenance
fields; `webfold-view` MAY add presentation-layer fields but MUST NOT drop or mutate
provenance fields.

**Negative control:** a known-bad-input fixture (malformed HTML, from the
same pathological-fixture family `webfold`'s `real_world_stress.rs` and
`REGRESSION-PLAN.md` §7 describe) that `superdocuments` is expected to
reject or degrade on. `webfold-view`'s L3 wiring MUST surface the same
rejection/degradation, not silently produce an empty or fabricated
`DocumentGraph`. A control whose known-bad fixture "passes" cleanly through
`webfold-view` is broken — it means the fixture stopped being bad, or `webfold-view` is
silently discarding the failure.

**Fixture provenance:** every INTEGRATION fixture MUST carry a
`.provenance.json` per `REGRESSION-PLAN.md` §2's registry schema (source,
license, date collected, SHA-256) before it enters the suite. No fixture
without provenance.


**Current status (2026-10-09):** partly implemented. The provenance oracle exists for the
conversion leg: `convert::tests::provenance_labels_survive_conversion_of_a_small_fixture`
passes. `acquire::` tests run a real `webfold` fetch against a loopback HTTP server only. Not
implemented: a test that composes acquire then convert then the structured surface, the
known-bad-input fixture that must surface the same rejection through `webfold-view`, and the
requirement that every INTEGRATION fixture carry a `.provenance.json` with a SHA-256 (all seven
fixtures' provenance files have `"sha256": ""` and `"size_bytes": 0`; the pins live in
`bench/fixtures/registry.sha256` instead).

---

## E2E

**Scope:** host-application embedding flows — open a page, perform a
structured interaction, extract structured content, navigate to a new
document.

**Test harness seam:** `webfold-view` defines a minimal reference host application
(`tests/e2e/reference_host/`) that links `webfold-view`'s L4 API exactly as a real
host application would, with no privileged access to L0–L3 internals. This
reference host is the seam: any host application integration test targets
this harness's API surface, not `webfold-view`'s internal crate.

**Flows covered:**

| Flow | Oracle |
|---|---|
| Open a page | The structured surface (M0.4) exposes a non-empty, valid DOM tree matching the acquired document's `DocumentGraph`. |
| Structured interaction (query + dispatch) | The dispatched event produces the mutation the UT-seam contract (`SPEC.md` §5.5) specifies; a mock UT-seam implementation in the test harness returns a known mutation list for a known script, and the test asserts the structured surface reflects it. |
| Extract | Extracted content round-trips against the `DocumentGraph` provenance oracle from §INTEGRATION. |
| Navigate | The old document's resources are released (no leak — verified via the M0.5 RSS harness before/after navigation) and the new document's structured surface matches its own `DocumentGraph`. |

**Negative control:** a host-application-shaped fault injection — e.g. the
reference host drops its handle without calling `close()` — MUST be
detected by a leak-check gate (M0.1's negative mutation control extended to
the E2E level), not silently ignored.


**Current status (2026-10-09):** not implemented. There is no `tests/` directory and no
`tests/e2e/reference_host/`. `bench/m0_footprint.rs` drives convert, structured query and
`HostApi` open/close in one process, but it is a measurement binary, not an E2E test with
these oracles. The "open a page", "structured interaction", "extract" and "navigate" flows
and the leak-check negative control (beyond `host_api` unit tests) have not run.

---

## PARITY

**Scope:** `webfold-view` vs. a real Chromium-via-CDP baseline, on the shared
`webfold-bench` fixtures, following `webfold-bench`'s conventions in
`parity-harness/REGRESSION-PLAN.md`.

### Fixture and provenance conventions

- **SHA-256 fixture registry**, extending the pattern in
  `REGRESSION-PLAN.md` §2: `bench/fixtures/registry.json` indexes fixture
  path → SHA-256 → domain → which PARITY tasks consume it → last-verified
  date. No fixture enters without a `.provenance.json`.
- **Per-run `.provenance.json`**, matching the best existing example
  (`document-vs-incumbents-2026-09-25.provenance.json`'s schema, per
  `REGRESSION-PLAN.md` §3): git commit for every repo involved (`webfold-view`,
  `webfold`, `superdocuments`, `hashtrinity`, `apeiron`), `dirty_entries`
  count disclosed honestly, rustc/tool version, CPU model, exact command,
  Chromium version resolved to an exact binary path, SHA-256 of fixture
  manifest and built binary.
- **Cold/hot median-of-N sampling**: 2 warmups, 7 hot samples, 7 cold
  samples minimum, matching `REGRESSION-PLAN.md` §1's kept discipline — no
  single-run number.
- **Oracle policy**: default oracle is the saved, pinned fixture set (same
  as `REGRESSION-PLAN.md` §4). Live-query/live-render comparisons against a
  moving target are out of the regression gate; a monthly live-fixture
  refresh job diffs new bytes against pinned SHA-256 and opens a tracked
  item on drift, it does not fail CI.

### The three-column discipline (REG-1)

Every PARITY result reports all three columns — quality, latency (or
footprint), baseline — or explicitly states in its provenance why one is
out of scope, per `REGRESSION-PLAN.md` §5's REG-1 rule. No PARITY number
ships alone.

| Column | What it measures for `webfold-view` |
|---|---|
| Quality | Content/structure match against Chromium's rendered DOM/`DocumentGraph`, on the same fixture. |
| Speed | Cold start to first usable page; steady-state interaction latency. |
| Baseline | Chromium version, resolved binary path, same fixture, same hardware, same run. |
| (Footprint, where claimed) | Resident RSS, whole-process-tree scoped (cgroup-scoped accounting, per `REGRESSION-PLAN.md` §5's rule for multi-process incumbents — `webfold-view`'s own process tree, not just its main thread). |

### JS/CDP-surface compat matrix

`bench/cdp_compat_matrix.rs` (`PLAN.md` M3.1) enumerates, per CDP method
`webfold-view` claims to support:

| CDP method | Supported | Parity grade | Fixture | Notes |
|---|---|---|---|---|
| *(see `bench/cdp_compat_matrix.rs`: 27 rows graded by API reachability; none has a measured Chromium parity grade and no fixture, so none is a PARITY result yet)* | | | | |

Every row MUST cite a fixture and a measured result before it is marked
supported. An unmeasured method is listed as `unmeasured`, never omitted —
omission reads as "not applicable," which is a different, false claim.

`cdp_compat_matrix` answers a different question than this section's table: whether a
`webfold::engine::Engine` method exists for the CDP method (hand-graded from the source at the
pinned rev). `--against-cdp-conformance <path>` adds webfold's wire-protocol result
(PASS / FAIL / NO-OP-ACKNOWLEDGED / UNSUPPORTED) beside it as a separate column. Neither is a
Chromium parity result.

### Footprint columns (cold start, RSS)

Per the E2 track definition in
`web-agents-marketing/.../webfold-vs-crawler-incumbents/GAPS.md`: "cold
start to first usable page, resident RSS of the embedded surface" are the
two footprint numbers this tier is defined on, and GAPS.md records that
"the footprint/fidelity half has no run" as of the evidence cut this
program is built from. `PLAN.md` M0.5 and M3.3 are the tasks that close
this gap — until they run, `CLAIMS.md` C5/C6 stay `unmeasured`.

### Negative controls for PARITY

- **Known-bad-input control**: at least one fixture in the quality-scored
  corpus that `webfold-view` is expected to fail or degrade on (ported from the same
  pathological-fixture family `REGRESSION-PLAN.md` §7 names). A control
  that "passes" is broken.
- **Null-comparator run**: `webfold-view` vs. `webfold-view` on an unchanged binary,
  establishing the harness's own measurement noise floor before trusting
  any `webfold-view`-vs-Chromium delta — same rationale as `REGRESSION-PLAN.md` §7's
  argument from Track E's config discrepancy.
- **Single-seed ban**: no latency/throughput/footprint number from a single
  run. Minimum 5 independent samples, mean ± sd reported, matching the
  cold/hot 7-sample discipline above.

**Current status (2026-10-09):** fixture registry: 7 fixtures, `fixture_registry --check
--strict` and `(cd bench/fixtures && sha256sum -c registry.sha256)` pass. Quality columns:
`quality_parity --check` 7 of 7 at 1.0, `dom_parity --check` 7 of 7 at 1.0 (neither compares to
Chromium). Footprint: `m0_footprint` has 10 recorded runs on this host with no baseline.
**Not met:** the Chromium baseline for every PARITY result (no Chromium on the host, so
`footprint_compare` exits 2 and measures nothing), the null-comparator run, the 7 hot / 7 cold
sampling discipline (10 single-path runs only), and the monthly live-fixture refresh job. No
number in this layer supports a Chromium parity claim.

### License-boundary note

`SPEC.md` §4 and `CLAIMS.md` §2.5 govern what `webfold-view` may say about its
relationship to Lightpanda/Obscura. PARITY tasks MUST NOT compare `webfold-view`
against Lightpanda or Obscura binaries by running them as a peer — that
would put a cleanroom project's PARITY harness in direct byte-for-byte
output comparison against AGPL-licensed output, an unnecessary and
unrequested legal-adjacent risk. Chromium-via-CDP is the only PARITY
baseline this test plan authorizes; the AGPL-embedding-license boundary
GAPS.md records for Lightpanda is a recorded constraint for `webfold-view`'s
motivation, not a PARITY comparator.
