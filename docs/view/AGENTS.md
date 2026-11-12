# webfold-view: working agreement

Embedded, in-application browser-like render engine. Rust, built on Ptyktos
primitives (apeiron, hashtrinity, transport, superdocuments, webfold). Not a
standalone browser. Not a Chromium embed.

This file governs engineering workflow, quality standards, definition of
done, and acceptance criteria for `webfold-view`; source code and automated
verification gates are the binding record once implementation begins. Implementation
began at M0 and `src/`, `proof/`, `bench/` and `tools/` now exist (status as of
2026-10-09 is in `PLAN.md` and `CLAIMS.md`); `SPEC.md` remains the normative requirement
text, and where it disagrees with a passing gate the disagreement is a finding to record,
not a reason to edit the gate.

---

## 1 · Purpose & Scope

### 1.0 Scope and Sovereignty

`webfold-view` is a sovereign project inside the Ptyktos ecosystem. It owns:

- **Host-Embedding Surface:** the API a host application uses to embed a
  browser-like render/interaction surface — not a standalone browser
  product, not a window manager, not a tab strip.
- **Render/Interaction Core:** parse, layout, and structured DOM
  representation of acquired documents, modelled first in Lean 4 and then
  implemented in Rust.
- **Cleanroom Semantics:** render/interaction behavior re-derived from public
  specifications and measured behavior, never from reading Lightpanda or
  Obscura source.

`webfold-view` does not own, and MUST NOT duplicate:

- Web acquisition (fetch, crawl, WARC, CDP-to-Chromium browser automation) —
  owned by `webfold`.
- Document/HTML conversion (`DocumentGraph`, HTML→Markdown, PDF/DOCX/XLSX
  parsing) — owned by `superdocuments`.
- Base data structures (hashing, content-addressed storage, arena/monoid
  primitives) — owned by `apeiron` and `hashtrinity`.
- A general-purpose JavaScript engine — the UT-seam (see `SPEC.md` §5)
  provides script execution; `webfold-view` does not implement its own JS engine.
- WCAG audit computed from render (`webfold::a11y`) — owned by
  ptyktos-qa, out of scope here.

### 1.1 Canonical Reading Sequence

Before designing or modifying features in `webfold-view`, an engineer or agent MUST
review the relevant context in this sequence:

| Stage | Document | Purpose & Scope |
|---|---|---|
| **1** | `SPEC.md` | Normative product definition, architecture layers, cleanroom rule, non-goals. |
| **2** | `PLAN.md` | Milestone profiles, task-level gates, single-writer wave discipline. |
| **3** | `CLAIMS.md` | The claims ledger — what `webfold-view` may and may not say about itself, and the evidence each claim requires. |
| **4** | `TEST-PLAN.md` | The four-layer test pyramid and named oracles. |
| **5** | Source & Tests (once M2 begins) | `src/`, `proof/`, `tests/` read directly from disk. |

### 1.2 Architectural Layers

When reading, modifying, or auditing `webfold-view`, traverse downward layers strictly
in execution order (mirrors `webfold`'s L0–L4 stratification; see `SPEC.md`
§3 for the normative definition):

1. **L0 Core Primitives:** raw bytes, hashing, and content-addressed storage
   on `apeiron`/`hashtrinity`. No parsing, no layout.
2. **L1 Parse/Layout Arena:** tokenizer, DOM arena, structural node
   fingerprints, layout computation. Bounded-memory, no network, no script
   execution.
3. **L2 Runtime + JS Seam:** script execution and DOM mutation dispatch via
   the UT-seam (external, owned by Lucas's universal-translation layer — see
   `SPEC.md` §5). `webfold-view` calls through the seam; it does not implement the
   interpreter behind it.
4. **L3 Acquisition + Conversion:** document acquisition and structural
   conversion via `webfold` and `superdocuments` APIs, consumed, not
   reimplemented.
5. **L4 Host-Embedding API:** the public surface a host application links
   against to embed the render/interaction surface.

Downward-only invocation authority: a layer calls only layers at or below its
own number. L1 MUST NOT call L2; L4 MAY call L0–L3.

---

## 2 · The Engineering Lifecycle

Every nontrivial engineering change (affecting parsing, layout, the UT-seam
boundary, or the host-embedding API) MUST proceed through five discrete
phases:

$$\text{Intent} \longrightarrow \text{Spec} \longrightarrow \text{Plan} \longrightarrow \text{Implementation} \longrightarrow \text{Verification}$$

1. **Intent:** Define the user-visible or engine-visible outcome, the exact
   call path it lands on, and the falsifying condition.
2. **Spec:** Specify the contract before writing code: authority boundaries,
   error semantics, memory bounds, cleanroom-sourcing constraints, and
   evidence targets.
3. **Plan:** Bounded slices, explicit file ownership, one gate command per
   task, and an accompanying negative mutation control.
4. **Implementation:** The minimal change that satisfies the spec on the
   real path. Mocks, stubs, and dead code are forbidden.
5. **Verification:** Run the focused gate and its negative mutation control,
   measure performance if claimed, and record evidence.

### Planning Hierarchy & Collision Discipline

- **Task:** Atomic unit of work touching at most 3 files. Closed strictly by
  command exit codes, never by assertion.
- **Wave:** Synchronized batch of non-conflicting tasks executed
  concurrently across agent worktrees.
- **Single-Writer Rule:** Each file has exactly one owner per wave. If two
  tasks require the same file, they are sequenced, never executed in
  parallel.

### Arc Block

Emitted before the first edit, retained in the task plan, and included in
the commit message body for any change touching `src/`, `proof/`, or
`Cargo.toml`:

```text
SCOPE:      owned files, change and completion condition — one line
REGISTER:   local obligation (render / layout / seam / perf / host-api); exclusions
REFERENCE:  absolute path read, or NONE - inventing
GATE:       command, cwd, observed red output, numeric wall-clock budget
GRADE:      evidence grade (tested | measured | anchor) and before/after result
```

---

## 3 · Evidence Grades

Every stated result, metric, or correctness claim carries an explicit
evidence grade:

| Grade | Meaning | Example in `webfold-view` |
|---|---|---|
| `tested` | An automated test executed on the real build path; pass output read. | A layout-arena bounds test in `tests/` exercising a real input |
| `measured` | A benchmark or timing command ran on a named machine, metric, and scope. | Cold-start latency of the embedded surface on named hardware |
| `anchor` / `model` | A domain mapping or structural assumption. True as a design mapping, not a correctness proof. | "A `DocumentGraph` node maps 1:1 to a layout-arena node" |

**Rules of Evidence:**

- A citation to documentation or an external repo is a pointer, NOT evidence.
- A number from documentation is a hypothesis until re-measured.
- A test that cannot fail has zero evidentiary weight.
- A number copied from `webfold-bench`/`stealth/SURFACES.md` or the GAPS.md
  E2 track proposal is a **cited prior measurement**, not a fresh `measured`
  grade for `webfold-view` — re-cite it as `anchor` with its source, and re-measure on
  `webfold-view`'s own build before ever calling it `measured` for `webfold-view`.

---

## 4 · The Definition of Done (DoD) Standard

No task, wave, PR, or milestone SHALL be closed or merged without satisfying
all applicable pillars:

### Pillar 1: Primary Artifact Grounding (Executable Code)

- Real, functional implementation in `src/` or `tools/` that is actively
  wired into the build, runtime, or test pipeline.
- Disconnected files, uncalled functions, stubs, and mock paths are strictly
  prohibited.
- Adherence to layer stratification ($L_0 \to L_4$, §1.2) with downward-only
  invocation authority.

### Pillar 2: Non-Vacuous Verified Contracts & Algorithmic Bounds

- Explicit admissible domain and partiality (`Option`, `Result`, checked
  bounds).
- Preconditions independently verified as satisfiable (non-vacuous).
- Deterministic complexity/memory guarantees for L0/L1 primitives are stated
  in `SPEC.md` and re-verified against the Rust implementation at M2; no
  guarantee ships without a bound.

### Pillar 3: Formal Verification via Aeneas / Lean 4

- Core render/layout invariants (arena bounds, layout-fold determinism, DOM
  structural invariants) must resolve to formal Lean 4 theorems in
  `proof/WebfoldViewProofs.lean`, modelled at M1 before any Rust implementation
  begins at M2.
- Proofs must build cleanly (`lake build`) with **0 axioms** and **0
  sorries**.
- Rust implementations (M2+) must be translated via Charon and Aeneas into
  pure Lean mathematical models, the same pipeline `webfold` uses
  (`proof/extract_algebra.rs` → `*Math.lean`).

### Pillar 4: Falsifiable Verification Gates & Negative Mutation Controls

- Positive tests verifying nominal and boundary cases across real-world
  workloads.
- **Negative Mutation Control Protocol:** for every critical invariant, an
  injected fault or mutant MUST turn the verification gate RED. Restoring
  the clean source returns the gate to GREEN. Same protocol as
  `webfold`'s `tools/webfold/controls.sh`; see `TEST-PLAN.md` §UNIT.
- Tests that pass regardless of mutant injection are rejected.

### Pillar 5: Clean System Pass & Bounded Trusted Perimeter

- Clean pass across all standard checks once `src/` exists:
  - `cargo fmt --all -- --check`
  - `cargo clippy --workspace --all-targets --locked -- -D warnings` (zero
    warnings; `|| true` is forbidden)
  - `cargo test --workspace --locked`
- **Structural Code & Perimeter Bounds:**
  - Owned source files $\le 1,500$ physical lines per file (unless listed in
    `exempt.txt`).
  - Directory fanout $\le 12$ immediate source files per directory (unless
    listed in `exempt.txt`).

### Pillar 5b: Measured Efficiency / Performance Acceptance (When Claiming Speed)

- Milestones claiming latency, footprint, or throughput improvements must
  provide reproducible numbers: workload, named hardware, repetitions, wall
  time, CPU time, RSS — the three-column discipline (quality / speed /
  baseline) from `TEST-PLAN.md` §PARITY, REG-1.
- No number is stated without a baseline on the same held-out data. A number
  without a baseline is a wish.

---

## 5 · Acceptance Criteria (AC)

### 5.1 Task Acceptance Criteria

A task is accepted if and only if:

1. It touches $\le 3$ files.
2. It includes an Arc Block in the commit message.
3. The focused gate command passes with exit code 0.
4. An accompanying negative mutation control demonstrates falsifiability
   (RED on mutation, GREEN on clean) — for tasks implementing a critical
   invariant.
5. All applicable DoD pillars hold.

### 5.2 Pull Request Acceptance Criteria

A pull request is accepted if and only if:

1. The aggregate repository gates (`tools/webfold-view/check.sh`, once `src/` exists)
   exit 0.
2. The negative mutation control suite (`tools/webfold-view/controls.sh`) exits 0.
3. All unit, integration, and parity tests pass per `TEST-PLAN.md`.
4. No new unacknowledged exemptions are added to `exempt.txt`.
5. PR description includes the Arc Block and DoD checklist.
6. `ptyktos-governance-check` (§7) exits 0 on the blocking checks.

### 5.3 Release Acceptance Criteria

A release is accepted if and only if:

1. All PR acceptance criteria pass on the release commit.
2. Documentation (`SPEC.md`, `PLAN.md`, `README.md`) reflects current truth.
3. Claims in `CLAIMS.md` are verified and reproducible, or withdrawn.
4. Zero unaddressed security or correctness risks remain open.

---

## 6 · The Cleanroom Rule

`webfold-view` MUST NOT read or copy source from Lightpanda (AGPL-3.0) or Obscura.
Both are studied at arm's length as reference specifications only: public
documentation and measured behavior, recorded in
`webfold-bench/stealth/SURFACES.md` and the E2 track proposal in
`web-agents-marketing/.../webfold-vs-crawler-incumbents/GAPS.md`. This rule
is normative; see `SPEC.md` §4 for the full requirement and its rationale.

---

## 7 · Verification Commands

Once `src/` and `proof/` exist, run the automated verification harness from
repository root:

```bash
# 1. Single source of truth verification harness
./tools/webfold-view/check.sh

# 2. Negative mutation control suite
./tools/webfold-view/controls.sh

# 3. Individual verification commands
cargo fmt --all -- --check
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo test --workspace --locked

# 4. Formal verification
cd proof && lake build

# 5. Standing definition-of-done gate
ptyktos-governance-check --repo .
```

`ptyktos-governance-check` (from `webfold-bench`, branch
`governance/dod-conformance-lane`,
`governance/bin/ptyktos-governance-check`) is the repo's standing definition
of done. Its checks **a–g** are binding once `src/`/`proof/`/`tools/` exist:

| Check | What it verifies |
|---|---|
| **(a)** | `AGENTS.md` has a Definition of Done section covering all five DoD pillar categories. |
| **(b)** | `proof/` + `lakefile.lean` exist; 0 axioms, 0 sorries; `lake build` passes where `lake` is installed. |
| **(c)** | `tools/webfold-view/check.sh` references `cargo fmt`, `clippy -D warnings`, `cargo test`, and the proof gate. |
| **(d)** | `tools/webfold-view/controls.sh` implements BASELINE GREEN → MUTANT RED → RESTORE GREEN. |
| **(e)** | File-length ($\le$ 1,500 lines) and directory-fanout ($\le$ 12 files) perimeter, `exempt.txt`-aware. |
| **(f)** | Claims discipline: no performance-claim-shaped line in `README.md`/`docs/` without a nearby evidence pointer. |
| **(g)** | Arc Block (`SCOPE:`/`REGISTER:`/`GATE:`) present on commits touching `src/`/`Cargo.toml`. |

Checks (a), (f), and (g) are meaningfully checkable today, against this
spec-before-code repository (`AGENTS.md` exists; `README.md`/`CLAIMS.md`
carry no unevidenced performance claims; there is no `src/`/`Cargo.toml`
history yet to scan). Checks (b), (c), (d), and (e) are N/A until `proof/`,
`tools/webfold-view/`, and `src/` exist at M1/M2 — their absence is not a passing
result, it is a deferred obligation, recorded here so it is not
forgotten. Do not run `ptyktos-governance-check --skip-*` to manufacture a
green result before those directories exist; let the check report FAIL and
treat FAIL as accurate until the milestone that closes it lands.

---

## 8 · Dependency Pins Discipline

`webfold-view`'s `Cargo.toml` (once it exists, at M0) resolves Ptyktos dependencies
the way `webfold`'s does:

- Every Ptyktos crate resolves from its GitHub URL at a pinned revision or
  tag: `{ git = "https://github.com/Ptyktos/<crate>", rev = "<sha>" }` or
  `tag = "vX.Y.Z"`.
- `hashtrinity` and `apeiron` MUST resolve to the exact same Cargo `SourceId`
  as every other consumer in the dependency graph (`webfold`, `superdocuments`,
  `transport` all share one pinned revision) — a divergent `SourceId` for the
  same crate produces two incompatible Rust types from one logical crate.
- Never depend on a sibling checkout path (`../webfold`, `../apeiron`),
  **except** as an explicit, clearly labelled local worktree dev override
  (`[patch]` section, commented as temporary, never committed as the
  default resolution for a release branch).
- A GitLab-mirror `[patch]` section (as `webfold`'s own `Cargo.toml` carries
  for `hashtrinity`) is permitted when the Ptyktos internal GitLab and
  GitHub both host the same crate; the GitHub URL is canonical.

---

## 9 · Incoming Dependency: the UT-seam

The universal-translation layer for SPA rendering is `webfold`'s
`Engine::evaluate` (`webfold-ai/webfold`, maintained by Lucas 'Paperboy'
Rose-Winters, shipped in `webfold` main). `webfold-view`'s L2 reaches it
through the UT-seam — an interface boundary (`src/l2_ut_seam.rs`'s
`trait UtSeam`), not an internal API. `webfold-view` MUST NOT depend on
`webfold`'s runtime internals (`engine`, `lift`, `substrate`, `dom`) from
L0–L1; only the documented seam contract is allowed. See `SPEC.md` §5.
