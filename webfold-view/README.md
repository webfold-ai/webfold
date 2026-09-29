# ego

An embedded, in-application browser-like render engine. Rust, built on
Ptyktos primitives (`apeiron`, `hashtrinity`, `transport`, `superdocuments`,
`webfold`). Not a standalone browser. Not a Chromium embed — no CEF, no
Electron.

A host application links `ego`'s host-embedding API to open a document,
read its structure, interact with it, and navigate — without shipping a
full browser.

## Status

Spec-before-code. This repository currently holds the SPEC/PLAN/TEST-PLAN
package only. No `src/`, no `proof/`, no implementation.

## The cleanroom rule

`ego`'s render/interaction semantics are re-derived, not copied. Lightpanda
(AGPL-3.0) and Obscura are studied at arm's length as reference
specifications only — public documentation and independently measured
behavior (`webfold-bench/stealth/SURFACES.md`, the E2 track proposal in
`web-agents-marketing/.../webfold-vs-crawler-incumbents/GAPS.md`) — never
their source code. Phase 1 re-derives the required semantics in Lean 4;
Phase 2 implements Rust on Ptyktos primitives against that model. See
`SPEC.md` §4 for the full normative rule.

## Documents

| Document | What it defines |
|---|---|
| [`AGENTS.md`](./AGENTS.md) | Working agreement: architecture layers, engineering lifecycle, Definition of Done, evidence grades, governance gate. |
| [`SPEC.md`](./SPEC.md) | Normative product definition, architecture layers L0–L4, the cleanroom rule, non-goals, the UT-seam. |
| [`PLAN.md`](./PLAN.md) | Milestones M0–M3, task-level gates, single-writer wave discipline. |
| [`CLAIMS.md`](./CLAIMS.md) | The claims ledger — what `ego` may and may not say about itself, and what evidence each claim needs. |
| [`TEST-PLAN.md`](./TEST-PLAN.md) | The four-layer test pyramid: UNIT, INTEGRATION, E2E, PARITY — named oracles and negative controls. |

## Not yet decided

See the open scope questions logged in the authoring commit for this
package. This README does not answer them; `SPEC.md` states the current
requirement, and `CLAIMS.md` states what is unmeasured.
