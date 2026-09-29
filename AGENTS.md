# webfold: working agreement

Web extraction, document conversion, and crawling substrate. Rust, Lean 4 formal proofs via Aeneas, and Apeiron algebraic core. This file governs the engineering work; source files and verification gates are the binding record.

`ARCHITECTURE.md` governs system topology and execution boundaries; `MAINTAINERS.md` governs review and release policy; this document governs development lifecycle, verification standards, and quality gates.

**Reply with concise, factual sentences. State the decision, numbers, and primary evidence; do not narrate tool calls.**

---

## 1 · Orientation & Programme Authority

### 1.0 Programme Authority and Sovereign Ownership

The cross-repository programme authority is [Apeiron programme direction](../apeiron/docs/direction.md). It establishes the shared algebraic thesis, cross-repository primitive correspondence, and execution order. This document establishes local repository authority for `webfold`:

- **Apeiron** owns the canonical Lean mathematics, the two-slot algebra $R[x]/(x^2 - \sigma)$, and the reusable Rust coordinate fold (`apeiron::fold::mix2`). `webfold` consumes Apeiron as an algebraic substrate for block signatures and content deduplication; it does not fork or alter primitive definitions.
- **Song** is an independent, adjacent assembly-up implementation with sovereign contracts and local gates. There is zero runtime linkage between Song and `webfold`; the required outcome is checked algebraic correspondence.
- **Penglai** is the sovereign playable simulation engine, utilizing the Apeiron substrate for world coordinate tables and physics.
- **Webfold** owns web extraction, HTML/DOM normalization, multi-format document conversion (PDF, DOCX, XLSX, CSV), browser automation (CDP/headless), and anti-bot stealth runtime.

### 1.1 Canonical Reading Sequence

Before designing or modifying features in `webfold`, an engineer or agent MUST traverse the technical context in this order:

| Stage | Document | Purpose & Scope | Exit Condition |
|---|---|---|---|
| **1** | `proof/WebfoldProofs.lean` | Formal Lean 4 corpus; verified algebraic and security theorems. | Axiom audit passes with 0 sorries and closed axiom cone. |
| **2** | `ARCHITECTURE.md` | System topology, execution layers, and memory boundaries. | Full comprehension of layer boundaries and dataflow. |
| **3** | `docs/EXTRACTION-PIPELINE.md` | Core HTML-to-markdown extraction and boilerplate separation. | Understand template baseline and DropTag containment. |
| **4** | `docs/INVESTOR_TECHNICAL_PRIMER.md` | First-principles architectural comparison vs Firecrawl/Crawl4AI. | Master performance guarantees and competitive defensibility. |
| **5** | `MAINTAINERS.md` | Review checklist, release process, and governance standards. | Knowledge of merge requirements and gate commands. |
| **6** | Exact Source & Proofs | `src/`, `proof/`, `tests/` | Relevant code read directly from disk; no memory citations. |

### 1.2 Architectural Traversal Order (Codebase Track)

When reading, modifying, or auditing code, traverse downward layers strictly in execution order:

1. **L0 Formal Core & Extraction Primitives (`proof/`, `src/html_extract.rs`, `src/fold.rs`):** Apeiron `mix2` coordinate fold, block signature hashing, template frequency monoid, and Aeneas Lean 4 proofs (`proof/WebfoldProofs.lean`).
2. **L1 DOM & Parsing Arena (`src/dom.rs`, `src/css.rs`, `src/htmlfold/`, `src/node_signature.rs`):** Arena allocation, tag tokenizer, CSS specificity cascade, and structural node fingerprints.
3. **L2 Execution Runtime & Sandboxing (`src/engine.rs`, `src/syscall.rs`, `src/lift.rs`, `src/headless.rs`, `src/stealth.rs`):** JavaScript AST lifting, DOM mutation dispatch, origin-isolated browser contexts, and stealth navigator patches.
4. **L3 Application Protocols & Crawling (`src/streaming_crawl.rs`, `src/crawl_index.rs`, `src/mcp.rs`, `src/cdp.rs`, `src/serp.rs`, `src/jobs.rs`):** Multi-origin crawl frontier, JSON-RPC MCP server, Chrome DevTools Protocol server, SERP parsing, and compliance checks (SEO, PII, A11y).
5. **L4 CLI & Test Suites (`src/main.rs`, `src/bin/`, `tests/`):** Public CLI binary, Firecrawl parity test suite (`tests/firecrawl_compat.rs`), and multi-website real-world stress test suite (`tests/real_world_stress.rs`).

---

## 2 · The Engineering Lifecycle

Every nontrivial engineering change (affecting parsing, security, crawling, proof, or performance) MUST proceed through five discrete phases:

$$\text{Intent} \longrightarrow \text{Spec} \longrightarrow \text{Plan} \longrightarrow \text{Implementation} \longrightarrow \text{Verification}$$

1. **Intent:** Define the user-visible or engine-visible outcome, the exact call path it lands on, and the falsifying condition.
2. **Spec:** Specify the contract before writing code: authority boundaries, error semantics, memory bounds, SSRF invariants, and evidence targets.
3. **Plan:** Bounded slices, explicit file ownership, one gate command per task, and an accompanying negative mutation control.
4. **Implementation:** The minimal change that satisfies the spec on the real path. Mocks, stubs, and dead code are forbidden.
5. **Verification:** Run the focused gate and its negative mutation control, measure performance if claimed, verify Lean 4 proofs, and record evidence.

### Planning Hierarchy & Collision Discipline

- **Project:** `WEBFOLD`
- **Epic:** Bounded subsystem milestone delivering an architectural capability (e.g. `WEBFOLD-CRAWL-V2`).
- **Wave:** Synchronized batch of non-conflicting tasks executed concurrently across agent worktrees.
- **Task:** Atomic unit of work executed in a dedicated worktree (`worktree-agent-<id>`) under the Arc Block. Deterministic ID: `WEBFOLD-<EPIC>-W<WAVE>-T<TASK>`. Touches at most 3 files. Closed by one command's exit code, never by assertion.
- **Spike:** Time-boxed probe triggered mid-epic to investigate blockers or emergent insights (`WEBFOLD-<EPIC>-SPIKE-<slug>`). Ends in evidence or a blocker, not epic closure.
- **Single-Writer Rule:** Each file has exactly one owner per wave. If two tasks require the same file, they are sequenced, never executed in parallel.

### Arc Block

Emitted before the first edit, retained in the task plan, and included in the commit message body for any change touching `src/`, `proof/`, or `Cargo.toml`:

```text
SCOPE:      owned files, change and completion condition — one line
REGISTER:   local obligation (algebra/refinement/security/crawl/parser/perf); exclusions
CORPUS:     exact module and quoted theorem with native grade, or files read/no match
REFERENCE:  absolute path read, derived from <theorem>, or NONE - inventing
GATE:       command, cwd, observed red output, numeric wall-clock budget
GRADE:      evidence grade and before/after result; unmeasured or not applicable with reason
```

---

## 3 · Evidence Grades

Every stated result, metric, or correctness claim carries an explicit evidence grade:

| Grade | Meaning | Example in `webfold` |
|---|---|---|
| `proved` | Formal proof built by Lean 4 (`lake build`) with fail-closed axiom cone. | SSRF loopback rejection in `WebfoldProofs.lean` |
| `tested` | An automated test executed on the real build path; pass output read. | 31 Firecrawl parity tests in `tests/firecrawl_compat.rs` |
| `measured` | A benchmark or timing command ran on a named machine, metric, and scope. | 5MB HTML extraction in 30ms (release) / 240ms (debug) |
| `anchor` / `model` | A domain mapping or structural assumption. True as a design mapping, not a correctness proof. | "Template frequency $>0.70$ designates boilerplate chrome" |

**Rules of Evidence:**
- A citation to a paper, theorem, or documentation is a pointer, NOT evidence.
- A number from documentation is a hypothesis until re-measured.
- A test that cannot fail has zero evidentiary weight.

---

## 4 · The Five-Pillar Definition of Done (DoD) Standard

No task, wave, PR, or milestone SHALL be closed or merged without satisfying all applicable pillars:

### Pillar 1: Primary Artifact Grounding (Executable Code)
- Real, functional implementation in `src/`, `proof/`, or `tools/` that is actively wired into the build, runtime, or test pipeline.
- Disconnected files, uncalled functions, stubs, and mock paths are strictly prohibited.
- Adherence to layer stratification ($L_0 \to L_4$) with downward-only invocation authority.

### Pillar 2: Non-Vacuous Verified Contracts
- Explicit admissible domain and partiality (`Option`, `Result`, checked bounds).
- Preconditions independently verified as satisfiable (non-vacuous).
- **Security & Correctness Invariants:**
  - *DropTag Stack Containment:* Mismatched closing tags must never prematurely decrement the containment counter or leak boilerplate/scripts into output markdown.
  - *SSRF Defense Invariant:* All URL resolution and network fetches must reject loopback (`127.0.0.0/8`, `::1`), cloud metadata (`169.254.169.254`), and private networks (`10.0.0.0/8`, `172.16.0.0/12`, `192.168.0.0/16`) unless explicitly overridden by loopback-testing flags.
  - *Scheme Invariance:* Non-HTTP schemes (`data:`, `blob:`, `file:`, `javascript:`) must not be mangled by relative path resolvers.

### Pillar 3: Rigorous Mathematical Attribution & Formal Proof
- Core algebraic operations (e.g. Apeiron `mix2` guarded coordinate fold, template monoids, hyperbolic content/chrome separation) must resolve to Lean 4 formal proofs in `proof/WebfoldProofs.lean`.
- Proofs must build cleanly (`lake build`) under a strict fail-closed axiom cone (`{propext, Classical.choice, Quot.sound}`) with **0 axioms** and **0 sorries**.
- Bridges between mathematical theorems and Rust implementations must be documented with explicit type correspondences.

### Pillar 4: Falsifiable Verification Gates & Negative Mutation Controls
- Positive tests verifying nominal and boundary cases across real-world workloads.
- **Negative Mutation Control Protocol:** For every critical invariant, an injected fault or mutant (e.g. disabling the DropTag stack or disabling SSRF checks) MUST turn the verification gate RED. Restoring the clean source returns the gate to GREEN.
- Tests that pass regardless of mutant injection are rejected.

### Pillar 5: System Pass & Bounded Trusted Perimeter
- Clean pass across all standard checks:
  - `cargo fmt --all -- --check`
  - `cargo clippy --workspace --all-targets --locked -- -D warnings` (zero warnings; `|| true` is forbidden)
  - `cargo test --workspace --locked` (all 330+ unit, integration, and stress tests pass)
  - `(cd proof && lake build)` (proof builds with 0 errors)
- **Structural Code & Perimeter Bounds:**
  - Local trusted checking code $\le 5,000$ physical lines.
  - Owned source files $\le 1,500$ physical lines per file.
  - Directory fanout $\le 12$ immediate source files per directory (or documented in the exemption registry).

### Pillar 6: Measured Efficiency / Performance Acceptance (When Claiming Speed)
- Milestones claiming throughput, latency, or memory improvements must provide reproducible numbers:
  - 5MB document throughput within bounded time ($< 100\text{ms}$ in release mode).
  - Memory RSS bounded; preallocated buffers with zero heap fragmentation on streaming paths.
  - Report workload, hardware, repetitions, wall time, and CPU time.

---

## 5 · Acceptance Criteria (AC)

### 5.1 Task Acceptance Criteria
A task is accepted if and only if:
1. It touches $\le 3$ files.
2. It includes an Arc Block in the commit message.
3. The focused gate command passes with exit code 0.
4. An accompanying negative mutation control demonstrates falsifiability (RED on mutation, GREEN on clean).
5. All 5 DoD pillars hold.

### 5.2 Wave Acceptance Criteria
A wave is accepted if and only if:
1. Every child task has been accepted under §5.1.
2. The aggregate repository gates (`tools/webfold/check.sh`) exit 0.
3. No concurrent tasks in the wave edited overlapping files.

### 5.3 Epic Acceptance Criteria
An epic is accepted if and only if:
1. All waves are completed and merged to the base branch.
2. All rows of the epic exit table are GREEN on the same toolchain and commit digest.
3. Documentation (`ARCHITECTURE.md`, `README.md`, `MAINTAINERS.md`) reflects current truth.
4. Zero unaddressed security or correctness risks remain open.

---

## 6 · Verification Commands

Run the automated five-pillar verification harness from repository root:

```bash
# 1. Single source of truth verification harness
./tools/webfold/check.sh

# 2. Negative mutation control suite
./tools/webfold/controls.sh

# 3. Individual verification commands
cargo fmt --all -- --check
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo test --workspace --locked
(cd proof && lake build)
```
