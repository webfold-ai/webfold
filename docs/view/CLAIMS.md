# CLAIMS.md — Claims Ledger for Project webfold-view

Every externally observable claim `webfold-view` makes — in `README.md`, in a paper,
in a pitch, in a pull request description — MUST appear in this ledger
before it is made, with a required evidence grade and the harness that
would produce it. A claim not in this ledger is not authorized. This ledger
follows `AGENTS.md` §3's evidence-grade discipline (tested / measured /
anchor) and the three-column rule: quality, speed, baseline, together.

**Status (updated 2026-10-09):** implementation exists (`src/`, `proof/`, `bench/`,
`tools/`). This pass ran every harness that can run on one host and moved a claim to
`tested`/`measured` only where its harness ran green here and its output was read.
Evidence host for every entry: 4 vCPU Intel Xeon 2.80 GHz VM, Linux 6.18.44-fc-v80,
rustc 1.97.0, `webfold` pinned at 8b164d6, run 2026-10-09 on main 9378e30 plus the fixes in
the PR that introduced this status. Per-task evidence is in `PLAN.md`. A claim whose
harness did not run here keeps the status it can honestly bear and says why. The ledger
rows below carry their own state-change record in the "Current status" column
(from -> to, date, command).

---

## 1. Claims ledger

| # | Claim | Required grade | Harness that would produce it | Current status |
|---|---|---|---|---|
| C1 | `webfold-view` embeds into a host application process. | `tested` | M0.1 `host_api::` test suite. | `tested` (narrow) — 2026-10-09, `cargo test --locked --workspace`: 5 `host_api::` tests pass (open/close lifecycle, invalid-handle refusal, double-close refusal, leak counter); mutation control `m0_1` GREEN/RED/GREEN. Scope limit: this proves a handle lifecycle for a library linked in-process. `HostApi::open` takes bytes and does not hold the converted document, and no reference host application (`TEST-PLAN.md` E2E) exists. (from `unmeasured`) |
| C2 | `webfold-view` opens a document acquired via `webfold` and converted via `superdocuments`, without reimplementing either. | `tested` | M0.2, M0.3 test suites. | `tested` per leg, not end to end — 2026-10-09, `cargo test --locked --workspace`: 6 `acquire::` tests (a real `webfold` fetch against a loopback HTTP server; revision pin vs `Cargo.lock`) and 3 `convert::` tests (HTML to `DocumentGraph`, provenance labels survive); controls `m0_2`, `m0_3` PASS. No test composes acquire then convert then query, and nothing was fetched from the public internet. (from `unmeasured`) |
| C3 | `webfold-view`'s L1 tokenizer runs in bounded stack depth. | `tested` + `measured` (the specific bound) | M1.2 Lean proof + M2.2 Rust test/benchmark. | `tested` for the Rust bound; Lean leg not re-checked — 2026-10-09: 5 `l1_tokenizer::` tests pass (depth limit 64 enforced, push refused at the bound); `proof/WebfoldViewArena.lean` elaborates with plain `lean` 4.31.0 (exit 0). The Aeneas-extracted proof (`WebfoldViewTokenizerProofs.lean`) was not built, `lake build` was not run, and no `measured` number for the bound exists. The 64 is still `anchor` for any measured claim. (from `anchor` only) |
| C4 | `webfold-view`'s core render/layout invariants are formally verified in Lean 4 with 0 axioms, 0 sorries. | `tested` (build result) | M1 `lake build` across `proof/*.lean`. | `not run` as stated — 2026-10-09: `grep` finds 0 `sorry` and 0 `axiom` in `proof/*.lean`; `WebfoldViewArena`, `WebfoldViewLayout`, `WebfoldViewDom` elaborate with plain `lean` 4.31.0 (exit 0, no output). `lake build` was NOT run (the lakefile requires Aeneas at an absolute local path absent here, and Aeneas needs Mathlib), so the four Aeneas-dependent files are unchecked and the claim is not `tested`. `traceability_check.sh` passes (26 theorems, 26 rows). (from `unmeasured`) |
| C5 | `webfold-view`'s cold-start latency to first usable embedded page is `<N>` ms on `<named hardware>`. | `measured` | M0.5 footprint harness. | `measured`, self-only, narrow scope — 2026-10-09, `target/release/m0_footprint --report`, 10 separate processes: cold start mean 18.8 ms, median 16.8 ms, sd 4.6 ms (range 14.9-26.5 ms) on the host above. Scope: the in-process path convert + structured query + `HostApi` open over a generated 4000-paragraph HTML string, with acquisition excluded. It is not time to a first usable page from a URL. No baseline column (no Chromium here), so it supports no comparison. (from `unmeasured`) |
| C6 | `webfold-view`'s resident RSS at steady state is `<N>` MB on `<named hardware>`. | `measured` | M0.5 / M3.3 footprint harness. | `measured`, self-only, narrow scope — same 10 runs and host as C5: RSS delta 4847 kB mean (sd 69, range 4788-4956) across the same path; total process RSS after the run about 7.4 MB. This is growth over one load, not steady-state RSS across navigations, and has no baseline column. (from `unmeasured`) |
| C7 | `webfold-view` supports CDP method `<X>` at parity with Chromium `<version>` on fixture `<Y>`. | `measured`, per-method | M3.1 compat matrix. | `unmeasured` for Chromium parity; API reachability tabulated at `anchor` grade — 2026-10-09: `cdp_compat_matrix -- --check` passes (12 rows) and the table was re-graded by reading `webfold` at the pinned rev (not HEAD), but that is a hand-graded reading of source, not a run against Chromium. The optional wire-protocol column (`--against-cdp-conformance`) has only been tested on a synthetic fixture; webfold's real conformance JSON has not been ingested. No method is claimed at parity. |
| C8 | `webfold-view` was built cleanroom: no Lightpanda or Obscura source was read or copied. | `tested` (process claim, verified by review/audit trail, not a runtime test) | Arc Block `REFERENCE:` field audit across all commits; `SPEC.md` §4 compliance review at each milestone gate. | Process claim, not machine-verifiable — not re-audited in this pass (no commit-by-commit `REFERENCE:` review was run). Nothing in this pass read Lightpanda or Obscura source. Re-verify at each milestone close; do not read this row as an audit result. |
| C9 | `webfold-view`'s structured DOM surface supports node query and event dispatch. | `tested` | M0.4 `structured_surface::` test suite. | Partly `tested` — 2026-10-09: 4 `structured_surface::` tests pass (query by `RegionKind` and text-contains; selector narrows results); control `m0_4` PASS. **Event dispatch is not implemented on the structured surface**: the only dispatch path is `l2_ut_seam::UtSeamClient::dispatch(script, snapshot)`, which returns a mutation list from `webfold`'s `Engine::evaluate` and is not connected to nodes of the surface. The claim as worded (query and event dispatch) is therefore only half supported. (from `unmeasured`) |
| C10 | `webfold-view` measures quality parity against Chromium on the same `webfold-bench` fixtures used for `stealth/SURFACES.md`. | `measured`, three-column (quality/latency/baseline) | M3.2, M3.4 fixture registry + quality harness. | `unmeasured` against Chromium — 2026-10-09: no Chromium on the host, so no baseline column exists and the three-column rule is not met. What did run: `quality_parity -- --check` 7 of 7 fixtures at 1.0 (string presence plus a character floor) and `dom_parity -- --check` 7 of 7 at 1.0; neither compares to Chromium. Both were red or uncompiled before harness bugs were fixed in this pass (see C12 and the PR). |
| C11 | `webfold-view` reproduces the ego-lite experience target: a single embedded browser surface a host application can drive, with the human view and any agent orchestration kept on opposite sides of the host boundary (per `SPEC.md` §4.6 + the user's separation rule). | `measured` (design reference + mapped surface), three-column | SPEC.md §4.6 mapping table; `bench/cdp_compat_matrix.rs` for the surface; `bench/footprint_compare.rs` for the embedded-vs-standalone footprint column. | `anchor` — unchanged. Not reproduced or benchmarked in this pass; ego-lite's published numbers are task-completion speed, not RSS / cold-start. ego-lite ships only for macOS today; running it as a PARITY comparator on Linux is not authorized (`CLAIMS.md` §2.5). |
| C12 | `webfold-view` preserves the structural landmarks of an extracted fixture: title / h1 / h2 / p / a / code / img counts in `webfold::dom::Document` match the raw HTML's counts (per fixture, all 7 at match=1). | `measured` per fixture | `bench/dom_parity.rs` (PLAN.md M3.4 depth leg) walking `webfold::headless::build_dom_tree`'s Document vs regex-landmark counts on the raw HTML. | `measured` per fixture — 2026-10-09, `target/release/dom_parity --check`: PASS, 7 of 7 fixtures at structural quality 1.0 (title, h1, h2, p, a, code, img counts equal between the raw HTML and `webfold::headless::build_dom_tree`'s `Document`). The harness had never compiled (missing `serde` derive) and, once compiled, its HTML counter over-counted (`<p` matched `<pre>`; `<h2>` inside a script string counted), making 3 fixtures read 0.857; the counter now matches exact tag names and ignores comment/script/style content. Limits: the oracle is a tokenizer-style tag count, not a browser parse; the 7 fixtures are small. (from `unmeasured`, previously described as 'committed but never compiled') |
| C13 | `webfold-view` reports a CDP method's API reachability (can a host call a `webfold::engine::Engine` method) and webfold's wire-protocol conformance result (PASS/FAIL/NO-OP-ACKNOWLEDGED/UNSUPPORTED) as two separate columns and never as one combined "supported" verdict. | `tested` | `bench/cdp_compat_matrix.rs --against-cdp-conformance`; `tools/webfold-view/mutants/cdp_conformance_status_parse.sh`. | `tested` on a synthetic fixture only — 2026-10-09, `cargo test --locked --bin cdp_compat_matrix`: 14 tests pass, control PASS. The wire results themselves are webfold's server's, not `webfold-view`'s (which is not a CDP server); no real conformance file has been read yet. |

---

## 2. Forbidden claims

`webfold-view` MUST NOT make the following claims, under any evidence grade, without
a `SPEC.md` revision that explicitly changes scope:

2.1 **No stealth-efficacy guarantee.** `webfold-view` MUST NOT claim it evades
bot-detection, fingerprinting, or anti-automation systems. `webfold-view` has no
stealth posture requirement (`SPEC.md` §2.7). Any stealth claim belongs to
`webfold`'s stealth layer, and even there, `webfold-bench/stealth/SURFACES.md`
records that layer's actual measured state (multiple non-functional spoof
paths) rather than an aspirational one — `webfold-view` MUST NOT borrow a
stealth-adjacent claim from a sibling project's aspiration instead of its
measurement.

2.2 **No full-Chrome-compatibility claim.** `webfold-view` MUST NOT claim it is a
drop-in Chromium replacement, a full CDP implementation, or JS-engine-complete
against V8. Only named, per-method, measured parity (C7, C10) is
permitted. "Full compatibility" and "Chrome-equivalent" are banned phrases
in `README.md`, `PLAN.md`, and any external-facing document.

2.3 **No number not measured on named hardware.** Any latency, throughput,
memory, or footprint number MUST cite the machine it ran on, the command,
and the date. A number copied from `webfold-bench`, `SURFACES.md`, or
GAPS.md's E2 proposal, and presented as `webfold-view`'s own result, is a forbidden
claim — those are sibling-project or proposal-stage numbers, not `webfold-view`
measurements (see `AGENTS.md` §3's rule on re-citing prior measurements as
`anchor`, not `measured`).

2.4 **No claim that `webfold-view` implements its own JavaScript engine.** Script
execution runs through the UT-seam (`SPEC.md` §5). `webfold-view` MUST NOT claim
JS-engine authorship or JS-engine performance characteristics as its own.

2.5 **No AGPL-derivative claim or implication.** `webfold-view` MUST NOT describe
itself as "based on," "inspired by the codebase of," or "a Rust port of"
Lightpanda or Obscura. The cleanroom rule (`SPEC.md` §4) exists precisely so
this claim is never true and never made.

2.6 **No claim of WCAG audit capability.** That surface is
`webfold::a11y`, owned by webfold-qa, out of scope for `webfold-view` (`SPEC.md`
§2.5). `webfold-view` MUST NOT claim accessibility-audit features it does not
implement.

2.7 **No claim gated on UT internals.** `webfold-view` MUST NOT claim a
capability that depends on knowledge of `webfold`'s runtime internals
(`engine`, `lift`, `substrate`, `dom`) beyond the documented seam
contract (`SPEC.md` §5.5). The seam contract — given a script and a DOM
snapshot, return a mutation list or an error — is the only allowed
dependency; the underlying UT is `webfold::engine::Engine::evaluate`,
reachable through the pinned `webfold` git revision in `Cargo.toml`.

---

## 3. Ledger maintenance rule

A claim's status column MUST change from `unmeasured`/`anchor` to
`tested`/`measured` only when the cited harness has actually run and its
output has been read, per `AGENTS.md` §3's "a citation is a pointer, not
evidence" rule. Adding a row to this ledger does not authorize the claim
until its status is upgraded with a dated evidence pointer (command, output,
commit).
