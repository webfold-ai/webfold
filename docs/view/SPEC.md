# SPEC.md — Project webfold-view

Status (2026-10-09): this document is normative. An implementation of L0-L4 exists in
`src/` (see `PLAN.md` for per-task status and `CLAIMS.md` for what is evidenced); sections
below that say "future" or "no implementation" describe the original spec-before-code stage
and are kept as the requirement text, not as a description of the current tree.

The key words "MUST", "MUST NOT", "SHOULD", "SHOULD NOT", and "MAY" in this
document are to be interpreted as described in RFC 2119.

This document uses simplified English (ASD-STE100 style): short sentences,
active voice, one requirement per sentence, approved-verb discipline. A
sentence states one fact or one rule. A sentence does not exceed about 20
words where possible.

---

## 1. Product Definition

`webfold-view` is a render/interaction engine. It runs inside a host application. It
is not a standalone browser. A user does not launch `webfold-view` directly.

1.1 `webfold-view` MUST provide a host-embedding API. A host application links this
API into its own process.

1.2 `webfold-view` MUST render acquired documents into a structured DOM
representation. The representation MUST support structured interaction: read
a node, query a node, dispatch an event to a node.

1.3 `webfold-view` MUST NOT present itself as a general-purpose consumer browser. It
has no address bar. It has no tab strip. It has no bookmark manager.

1.4 `webfold-view` MUST expose a host-embedding surface that a host application uses
to open a document, read its structure, interact with it, and navigate away
from it.

1.5 `webfold-view` is one component in the Ptyktos ecosystem. `webfold-view` acquires
documents through `webfold`. `webfold-view` converts documents through
`superdocuments`. `webfold-view` stores and hashes bytes through `apeiron` and
`hashtrinity`.

---

## 2. Non-Goals

2.1 `webfold-view` MUST NOT implement a general-purpose JavaScript engine. Script
execution MUST route through the UT-seam (§5).

2.2 `webfold-view` MUST NOT bundle Chromium. `webfold-view` MUST NOT embed CEF. `webfold-view` MUST NOT
embed Electron.

2.3 `webfold-view` MUST NOT reimplement web acquisition. `webfold` owns fetch, crawl,
and WARC capture. `webfold-view` calls `webfold`; `webfold-view` does not fork it.

2.4 `webfold-view` MUST NOT reimplement document conversion. `superdocuments` owns
HTML-to-structure conversion and the `DocumentGraph` provenance model. `webfold-view`
calls `superdocuments`; `webfold-view` does not fork it.

2.5 `webfold-view` MUST NOT implement its own WCAG audit engine. `webfold::a11y` owns
WCAG audit computed from render. That surface belongs to ptyktos-qa. It is
out of scope for `webfold-view`.

2.6 `webfold-view` MUST NOT claim full Chromium compatibility. Partial, measured
parity on named surfaces is the only compatibility claim `webfold-view` may make (see
`CLAIMS.md`).

2.7 `webfold-view` MUST NOT claim stealth or anti-detection efficacy. `webfold-view` has no
anti-bot posture requirement. A host application that needs stealth uses
`webfold`'s stealth layer, not `webfold-view`.

---

## 3. Architecture Layers

`webfold-view` is stratified into five layers, L0 through L4. A layer MUST call only
layers at or below its own number. A lower layer MUST NOT call a higher
layer.

### 3.1 L0 — Core Primitives

L0 MUST sit on `apeiron` for raw-byte and hash operations. L0 MUST sit on
`hashtrinity::Table` for content-addressed storage. L0 MUST NOT parse HTML.
L0 MUST NOT execute script. L0 MUST NOT perform layout.

### 3.2 L1 — Parse/Layout Arena

L1 MUST tokenize acquired markup into a bounded-memory arena. L1 MUST
compute layout from the arena. L1 MUST NOT open a network connection. L1
MUST NOT execute script. L1's memory bound MUST be stated as a requirement
(§6) before any implementation starts.

### 3.3 L2 — Runtime + JS Seam

L2 MUST dispatch DOM mutation from script execution results. L2 MUST call
the UT-seam (§5) for script execution. L2 MUST NOT implement its own JS
interpreter. L2 MUST treat every UT-seam call as fallible; a UT-seam error
MUST NOT crash L1 or L0.

### 3.4 L3 — Acquisition + Conversion

L3 MUST acquire documents through `webfold`'s public API. L3 MUST convert
documents through `superdocuments`'s public API. L3 MUST NOT read
`webfold` or `superdocuments` internal, non-public items. L3 MUST treat both
as external crates at a pinned revision (see `AGENTS.md` §8).

### 3.5 L4 — Host-Embedding API

L4 MUST expose the only public surface a host application links against. L4
MUST NOT expose L0, L1, L2, or L3 internal types directly; L4 MUST wrap them.
L4 MUST provide: open a document, read structure, interact with a node,
navigate.

---

## 4. The Cleanroom Rule

This is the most important rule in this document. It governs how `webfold-view` is
built, not just what it does.

4.1 `webfold-view` MUST NOT read Lightpanda source code. Lightpanda is AGPL-3.0
licensed. Reading its source and then writing similar code creates a
derivative-work risk `webfold-view` MUST NOT accept.

4.2 `webfold-view` MUST NOT read Obscura source code. The same rule applies. Obscura's
license terms do not change this rule.

4.3 `webfold-view` MUST NOT fork Lightpanda. `webfold-view` MUST NOT fork Obscura. `webfold-view` MUST
NOT copy a function, a data structure, or an algorithm from either project.

4.4 Lightpanda and Obscura MAY be studied as reference specifications. A
reference specification is public documentation and independently measured
behavior. A reference specification is not source code.

4.5 The reference-specification record for Lightpanda and Obscura MUST be
`webfold-bench/stealth/SURFACES.md` and the E2 track proposal in
`web-agents-marketing/.../webfold-vs-crawler-incumbents/GAPS.md`. These
documents record measured navigator/CDP surfaces, header behavior, and
JS-engine capability — not source code.

4.6 ego-lite (citrolabs, MIT) is the experience reference. Its source and
public documentation MAY be studied under this rule; MIT permits it. The
product requirement it contributes is the shared human+agent model: the host
application keeps its own surface while agents work in isolated workspaces.
ego-lite's implementation choices (its browser, its macOS packaging) are not
requirements of this project.

4.6 Phase 1 of `webfold-view` MUST re-derive required render/interaction semantics in
Lean 4. This re-derivation MUST start from public specifications (HTML
Living Standard, CSS specifications, ECMAScript specification) and measured
black-box behavior. This re-derivation MUST NOT start from Lightpanda or
Obscura source.

4.7 This method MUST follow the pattern `webfold` already uses in `proof/`
for Charon+Aeneas-derived Lean models: model the invariant, prove it, then
implement the Rust that satisfies the proof.

4.7 An engineer or agent who has read Lightpanda or Obscura source for any
reason MUST NOT write `webfold-view` implementation code in the area they read, per
the anti-loop and contamination-avoidance discipline in `AGENTS.md`.

---

## 5. The UT-Seam (Reachable Dependency)

5.1 The universal-translation layer for SPA rendering is `webfold`'s
`Engine::evaluate` (`webfold/src/engine.rs`, `Engine::evaluate(page_id, js) -> Result<Value, String>`),
maintained by Lucas 'Paperboy' Rose-Winters and shipped in
`webfold-ai/webfold` main. `webfold-view`'s L2 reaches it through the
UT-seam (`src/l2_ut_seam.rs`); it does not reimplement the interpreter
behind the seam.

5.2 `webfold-view` MUST treat the UT-seam as a single interface boundary
it owns — `trait UtSeam { fn execute(&self, script: &str, snapshot: &DomSnapshot) -> Result<Vec<Mutation>, UtSeamError> }`.
The webfold-backed implementation is `WebfoldEngineSeam` in
`src/l2_ut_seam.rs`, which wraps `webfold::engine::Engine::evaluate`.
`webfold-view` MUST NOT expose `Engine`, the substrate, `lift::*`, `dom::*`,
or any other webfold runtime type through the host-embedding API.

5.3 `webfold-view` MUST NOT design any L0–L1 component against webfold's
runtime internals. L0–L1 may depend on `webfold`'s L0 primitives (BLAKE3,
content addressing, structural fingerprints) only through `apeiron`/`hashtrinity`,
not via the `engine`/`lift`/`substrate`/`dom` modules.

5.4 `webfold-view` MUST NOT gate any milestone (`PLAN.md` M0–M3) on a future
push of UT. UT is reachable today at the revision pinned in
`Cargo.toml`; if that pin is bumped, `webfold-view` MUST re-verify the
seam contract still holds on the new pin before relying on it.

5.5 The UT-seam contract MUST be a narrow interface: given a script and a
DOM snapshot, return a mutation list or an error. `webfold-view` MUST NOT depend on
any UT capability beyond this contract without a `SPEC.md` revision. The
current `WebfoldEngineSeam` reports the script's evaluated value plus a
post-eval DOM read via `Engine::page_document`; richer before/after diffing
is an M2.5.x follow-up.

5.6 UT integration is the M2.5 task (`PLAN.md` M2.5). It is not exempt from
Arc Block, gate, or negative-mutation-control discipline.

---

## 6. Memory and Performance Bounds

6.1 Every memory or performance bound stated in this section MUST carry an
evidence grade (`AGENTS.md` §3: tested, measured, or anchor).

6.2 L1's tokenizer MUST run in bounded stack depth. `webfold`'s own L0
lexer is bounded at $D \le 64$ (evidence: `AGENTS.md`, `webfold` repo,
grade: anchor — a design mapping from a sibling project, not yet measured
for `webfold-view`). `webfold-view`'s own bound MUST be re-measured at M2 and MUST NOT
inherit `webfold`'s number as a `measured` grade for `webfold-view`.

6.3 `webfold-view`'s embedded-surface cold-start latency and resident RSS are
unmeasured today. GAPS.md's E2 track proposal names this gap explicitly:
"the footprint/fidelity half has no run" (source:
`web-agents-marketing/.../webfold-vs-crawler-incumbents/GAPS.md`, grade:
anchor — a proposal, not a measurement). `webfold-view`'s M0 milestone MUST produce
the first `measured`-grade cold-start and RSS numbers for the host-embedded
shell, on named hardware, per `TEST-PLAN.md` §PARITY.

6.4 A memory or performance requirement in this document without a citation
MUST be treated as unset, not zero. An implementer MUST NOT invent a number
to fill a gap; an implementer MUST measure it and record the grade.

6.5 `webfold-view` MUST report footprint claims on the same three-column discipline
`webfold-bench`'s `REGRESSION-PLAN.md` REG-1 requires: quality, latency
(or footprint), and baseline, together, never one column alone.

---

## 7. Terminology

| Term | Definition |
|---|---|
| Host application | The application embedding `webfold-view`. Owns the process `webfold-view` runs inside. |
| Host-embedding API | `webfold-view`'s L4 public surface. |
| UT-seam | The interface boundary to `webfold`'s `Engine::evaluate` (the universal-translation layer for SPA rendering, `webfold-ai/webfold` main, maintained by Lucas 'Paperboy' Rose-Winters). `webfold-view` owns the trait (`src/l2_ut_seam.rs`); the webfold-backed implementation wraps `Engine::evaluate` and reads back via `Engine::page_document`. Not an internal API. |
| Cleanroom | Built from public specifications and measured behavior, never from a competitor's source. |
| Reference specification | Public documentation plus independently measured black-box behavior. Not source code. |
| `DocumentGraph` | `superdocuments`'s provenance model: per-region provenance, source labels, reading order. `webfold-view` consumes it; `webfold-view` does not redefine it. |
