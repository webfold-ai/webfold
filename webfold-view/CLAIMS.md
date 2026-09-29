# CLAIMS.md — Claims Ledger for Project ego

Every externally observable claim `ego` makes — in `README.md`, in a paper,
in a pitch, in a pull request description — MUST appear in this ledger
before it is made, with a required evidence grade and the harness that
would produce it. A claim not in this ledger is not authorized. This ledger
follows `AGENTS.md` §3's evidence-grade discipline (tested / measured /
anchor) and the three-column rule: quality, speed, baseline, together.

Status: spec-before-code. No claim below is currently backed by a
`measured` or `tested` grade for `ego` itself. Every row states its
**current** grade honestly; most are `unmeasured` or `anchor` (a cited
prior measurement from a sibling project, not `ego`'s own number).

---

## 1. Claims ledger

| # | Claim | Required grade | Harness that would produce it | Current status |
|---|---|---|---|---|
| C1 | `ego` embeds into a host application process. | `tested` | M0.1 `host_api::` test suite. | `unmeasured` — M0 not started. |
| C2 | `ego` opens a document acquired via `webfold` and converted via `superdocuments`, without reimplementing either. | `tested` | M0.2, M0.3 test suites. | `unmeasured` — M0 not started. |
| C3 | `ego`'s L1 tokenizer runs in bounded stack depth. | `tested` + `measured` (the specific bound) | M1.2 Lean proof + M2.2 Rust test/benchmark. | `anchor` only — `webfold`'s $D \le 64$ bound is cited as a design mapping, not yet proven or measured for `ego`. |
| C4 | `ego`'s core render/layout invariants are formally verified in Lean 4 with 0 axioms, 0 sorries. | `tested` (build result) | M1 `lake build` across `proof/*.lean`. | `unmeasured` — M1 not started. |
| C5 | `ego`'s cold-start latency to first usable embedded page is `<N>` ms on `<named hardware>`. | `measured` | M0.5 footprint harness. | `unmeasured` — no number exists. N is unset; do not fill it before M0.5 runs. |
| C6 | `ego`'s resident RSS at steady state is `<N>` MB on `<named hardware>`. | `measured` | M0.5 / M3.3 footprint harness. | `unmeasured` — no number exists. |
| C7 | `ego` supports CDP method `<X>` at parity with Chromium `<version>` on fixture `<Y>`. | `measured`, per-method | M3.1 compat matrix. | `unmeasured` — M3 not started; no method is claimed supported or unsupported yet. |
| C8 | `ego` was built cleanroom: no Lightpanda or Obscura source was read or copied. | `tested` (process claim, verified by review/audit trail, not a runtime test) | Arc Block `REFERENCE:` field audit across all commits; `SPEC.md` §4 compliance review at each milestone gate. | Currently true by construction — no implementation exists yet to have violated it. Re-verify at every milestone close, not assumed permanently true. |
| C9 | `ego`'s structured DOM surface supports node query and event dispatch. | `tested` | M0.4 `structured_surface::` test suite. | `unmeasured` — M0 not started. |
| C10 | `ego` measures quality parity against Chromium on the same `webfold-bench` fixtures used for `stealth/SURFACES.md`. | `measured`, three-column (quality/latency/baseline) | M3.2, M3.4 fixture registry + quality harness. | `unmeasured` — M3 not started. |

---

## 2. Forbidden claims

`ego` MUST NOT make the following claims, under any evidence grade, without
a `SPEC.md` revision that explicitly changes scope:

2.1 **No stealth-efficacy guarantee.** `ego` MUST NOT claim it evades
bot-detection, fingerprinting, or anti-automation systems. `ego` has no
stealth posture requirement (`SPEC.md` §2.7). Any stealth claim belongs to
`webfold`'s stealth layer, and even there, `webfold-bench/stealth/SURFACES.md`
records that layer's actual measured state (multiple non-functional spoof
paths) rather than an aspirational one — `ego` MUST NOT borrow a
stealth-adjacent claim from a sibling project's aspiration instead of its
measurement.

2.2 **No full-Chrome-compatibility claim.** `ego` MUST NOT claim it is a
drop-in Chromium replacement, a full CDP implementation, or JS-engine-complete
against V8. Only named, per-method, measured parity (C7, C10) is
permitted. "Full compatibility" and "Chrome-equivalent" are banned phrases
in `README.md`, `PLAN.md`, and any external-facing document.

2.3 **No number not measured on named hardware.** Any latency, throughput,
memory, or footprint number MUST cite the machine it ran on, the command,
and the date. A number copied from `webfold-bench`, `SURFACES.md`, or
GAPS.md's E2 proposal, and presented as `ego`'s own result, is a forbidden
claim — those are sibling-project or proposal-stage numbers, not `ego`
measurements (see `AGENTS.md` §3's rule on re-citing prior measurements as
`anchor`, not `measured`).

2.4 **No claim that `ego` implements its own JavaScript engine.** Script
execution runs through the UT-seam (`SPEC.md` §5). `ego` MUST NOT claim
JS-engine authorship or JS-engine performance characteristics as its own.

2.5 **No AGPL-derivative claim or implication.** `ego` MUST NOT describe
itself as "based on," "inspired by the codebase of," or "a Rust port of"
Lightpanda or Obscura. The cleanroom rule (`SPEC.md` §4) exists precisely so
this claim is never true and never made.

2.6 **No claim of WCAG audit capability.** That surface is
`webfold::a11y`, owned by ptyktos-qa, out of scope for `ego` (`SPEC.md`
§2.5). `ego` MUST NOT claim accessibility-audit features it does not
implement.

2.7 **No claim gated on the UT-seam's unshipped internals.** `ego` MUST NOT
claim a capability that depends on knowledge of Lucas's unpushed
universal-translation layer beyond the documented seam contract (`SPEC.md`
§5.5).

---

## 3. Ledger maintenance rule

A claim's status column MUST change from `unmeasured`/`anchor` to
`tested`/`measured` only when the cited harness has actually run and its
output has been read, per `AGENTS.md` §3's "a citation is a pointer, not
evidence" rule. Adding a row to this ledger does not authorize the claim
until its status is upgraded with a dated evidence pointer (command, output,
commit).
