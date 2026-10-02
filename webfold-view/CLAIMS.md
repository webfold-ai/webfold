# CLAIMS.md — Claims Ledger for Project webfold-view

Every externally observable claim `webfold-view` makes — in `README.md`, in a paper,
in a pitch, in a pull request description — MUST appear in this ledger
before it is made, with a required evidence grade and the harness that
would produce it. A claim not in this ledger is not authorized. This ledger
follows `AGENTS.md` §3's evidence-grade discipline (tested / measured /
anchor) and the three-column rule: quality, speed, baseline, together.

Status: spec-before-code. No claim below is currently backed by a
`measured` or `tested` grade for `webfold-view` itself. Every row states its
**current** grade honestly; most are `unmeasured` or `anchor` (a cited
prior measurement from a sibling project, not `webfold-view`'s own number).

---

## 1. Claims ledger

| # | Claim | Required grade | Harness that would produce it | Current status |
|---|---|---|---|---|
| C1 | `webfold-view` embeds into a host application process. | `tested` | M0.1 `host_api::` test suite. | `unmeasured` — M0 not started. |
| C2 | `webfold-view` opens a document acquired via `webfold` and converted via `superdocuments`, without reimplementing either. | `tested` | M0.2, M0.3 test suites. | `unmeasured` — M0 not started. |
| C3 | `webfold-view`'s L1 tokenizer runs in bounded stack depth. | `tested` + `measured` (the specific bound) | M1.2 Lean proof + M2.2 Rust test/benchmark. | `anchor` only — `webfold`'s $D \le 64$ bound is cited as a design mapping, not yet proven or measured for `webfold-view`. |
| C4 | `webfold-view`'s core render/layout invariants are formally verified in Lean 4 with 0 axioms, 0 sorries. | `tested` (build result) | M1 `lake build` across `proof/*.lean`. | `unmeasured` — M1 not started. |
| C5 | `webfold-view`'s cold-start latency to first usable embedded page is `<N>` ms on `<named hardware>`. | `measured` | M0.5 footprint harness. | `unmeasured` — no number exists. N is unset; do not fill it before M0.5 runs. |
| C6 | `webfold-view`'s resident RSS at steady state is `<N>` MB on `<named hardware>`. | `measured` | M0.5 / M3.3 footprint harness. | `unmeasured` — no number exists. |
| C7 | `webfold-view` supports CDP method `<X>` at parity with Chromium `<version>` on fixture `<Y>`. | `measured`, per-method | M3.1 compat matrix. | `unmeasured` — M3 not started; no method is claimed supported or unsupported yet. |
| C8 | `webfold-view` was built cleanroom: no Lightpanda or Obscura source was read or copied. | `tested` (process claim, verified by review/audit trail, not a runtime test) | Arc Block `REFERENCE:` field audit across all commits; `SPEC.md` §4 compliance review at each milestone gate. | Currently true by construction — no implementation exists yet to have violated it. Re-verify at every milestone close, not assumed permanently true. |
| C9 | `webfold-view`'s structured DOM surface supports node query and event dispatch. | `tested` | M0.4 `structured_surface::` test suite. | `unmeasured` — M0 not started. |
| C10 | `webfold-view` measures quality parity against Chromium on the same `webfold-bench` fixtures used for `stealth/SURFACES.md`. | `measured`, three-column (quality/latency/baseline) | M3.2, M3.4 fixture registry + quality harness. | `unmeasured` — M3 not started. |
| C11 | `webfold-view` reproduces the ego-lite experience target: a single embedded browser surface a host application can drive, with the human view and any agent orchestration kept on opposite sides of the host boundary (per `SPEC.md` §4.6 + the user's separation rule). | `measured` (design reference + mapped surface), three-column | SPEC.md §4.6 mapping table; `bench/cdp_compat_matrix.rs` for the surface; `bench/footprint_compare.rs` for the embedded-vs-standalone footprint column. | `anchor` — ego-lite's published numbers are task-completion speed (`up to 2.5× faster` than Vercel agent-browser on 4 tasks, ego-lite README §Quick Start), not RSS / cold-start. ego-lite ships only for macOS today; running it as a PARITY comparator on Linux is not authorized (`CLAIMS.md` §2.5). The mapping is the design argument, not a benchmark. |
| C12 | `webfold-view` preserves the structural landmarks of an extracted fixture: title / h1 / h2 / p / a / code / img counts in `webfold::dom::Document` match the raw HTML's counts (per fixture, all 7 at match=1). | `measured` per fixture | `bench/dom_parity.rs` (PLAN.md M3.4 depth leg) walking `webfold::headless::build_dom_tree`'s Document vs regex-landmark counts on the raw HTML. | `unmeasured` on this host — `dom_parity` was committed but not compiled/run: `aws-lc-sys` (transitive of `webfold`'s `native` feature) needs GB of intermediate headroom this host does not have (96% disk). Verify on a host with headroom. |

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
`webfold::a11y`, owned by ptyktos-qa, out of scope for `webfold-view` (`SPEC.md`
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
