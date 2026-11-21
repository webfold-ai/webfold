# webfold: working agreement

Web extraction, document conversion, and crawling engine. Rust with zero-dependency core extraction, multi-format document conversion (PDF, DOCX, XLSX, CSV), browser automation (CDP/headless), and high-throughput streaming crawler.

This file governs engineering workflow, quality standards, definition of done, and acceptance criteria; source code and automated verification gates are the binding record.

---

## 1 · Purpose & Scope

### 1.0 Scope and Sovereignty

`webfold` is an independent, sovereign standalone project. It owns:
- **Web Extraction:** Native HTML tokenizer, DOM arena, and Markdown rendering with boilerplate and chrome filtering.
- **Structured Document Conversion:** Direct parsing and streaming conversion of Office documents (PDF, DOCX, XLSX, CSV) to clean Markdown.
- **Browser Automation:** Headless browser runtime, Chrome DevTools Protocol (CDP) server, and Model Context Protocol (MCP) server.
- **Anti-Bot & Stealth Engine:** Navigator fingerprint protection and challenge resolution.
- **Crawling & Indexing:** High-concurrency streaming crawler and deduplication index.

### 1.1 Canonical Reading Sequence

Before designing or modifying features in `webfold`, an engineer or agent MUST review the relevant context in this sequence:

| Stage | Document | Purpose & Scope |
|---|---|---|
| **1** | `ARCHITECTURE.md` | System topology, execution layers, and memory boundaries. |
| **2** | `docs/EXTRACTION-PIPELINE.md` | Core HTML-to-markdown extraction and boilerplate separation. |
| **3** | `docs/INVESTOR_TECHNICAL_PRIMER.md` | Performance guarantees, architecture, and competitive benchmarks. |
| **4** | `MAINTAINERS.md` | Review checklist, release process, and governance standards. |
| **5** | Source & Tests | `src/`, `tests/` | Relevant code and test suites read directly from disk. |

### 1.2 Architectural Layers

When reading, modifying, or auditing code, traverse downward layers strictly in execution order:

1. **L0 Core Extraction Primitives (`src/html_extract.rs`, `src/fold.rs`):** Block signature hashing, template frequency counting, and string extraction.
2. **L1 DOM & Parsing Arena (`src/dom.rs`, `src/css.rs`, `src/htmlfold/`, `src/node_signature.rs`):** Arena allocation, tag tokenizer, CSS specificity cascade, and structural node fingerprints.
3. **L2 Execution Runtime & Sandboxing (`src/engine.rs`, `src/syscall.rs`, `src/lift.rs`, `src/headless.rs`, `src/stealth.rs`):** JavaScript AST lifting, DOM mutation dispatch, origin-isolated browser contexts, and stealth navigator patches.
4. **L3 Application Protocols & Crawling (`src/streaming_crawl.rs`, `src/crawl_index.rs`, `src/mcp.rs`, `src/cdp.rs`, `src/serp.rs`, `src/jobs.rs`):** Multi-origin crawl frontier, JSON-RPC MCP server, Chrome DevTools Protocol server, SERP parsing, and compliance checks (SEO, PII, A11y).
5. **L4 CLI & Test Suites (`src/main.rs`, `src/bin/`, `tests/`):** Public CLI binary, Firecrawl parity test suite (`tests/firecrawl_compat.rs`), and multi-website real-world stress test suite (`tests/real_world_stress.rs`).

---

## 2 · The Engineering Lifecycle

Every nontrivial engineering change (affecting parsing, security, crawling, or performance) MUST proceed through five discrete phases:

$$\text{Intent} \longrightarrow \text{Spec} \longrightarrow \text{Plan} \longrightarrow \text{Implementation} \longrightarrow \text{Verification}$$

1. **Intent:** Define the user-visible or engine-visible outcome, the exact call path it lands on, and the falsifying condition.
2. **Spec:** Specify the contract before writing code: authority boundaries, error semantics, memory bounds, SSRF invariants, and evidence targets.
3. **Plan:** Bounded slices, explicit file ownership, one gate command per task, and an accompanying negative mutation control.
4. **Implementation:** The minimal change that satisfies the spec on the real path. Mocks, stubs, and dead code are forbidden.
5. **Verification:** Run the focused gate and its negative mutation control, measure performance if claimed, and record evidence.

### Planning Hierarchy & Collision Discipline

- **Task:** Atomic unit of work touching at most 3 files. Closed strictly by command exit codes, never by assertion.
- **Wave:** Synchronized batch of non-conflicting tasks executed concurrently across agent worktrees.
- **Single-Writer Rule:** Each file has exactly one owner per wave. If two tasks require the same file, they are sequenced, never executed in parallel.

### Arc Block

Emitted before the first edit, retained in the task plan, and included in the commit message body for any change touching `src/` or `Cargo.toml`:

```text
SCOPE:      owned files, change and completion condition — one line
REGISTER:   local obligation (security / crawl / parser / perf / cli); exclusions
REFERENCE:  absolute path read, or NONE - inventing
GATE:       command, cwd, observed red output, numeric wall-clock budget
GRADE:      evidence grade (tested | measured | anchor) and before/after result
```

---

## 3 · Evidence Grades

Every stated result, metric, or correctness claim carries an explicit evidence grade:

| Grade | Meaning | Example in `webfold` |
|---|---|---|
| `tested` | An automated test executed on the real build path; pass output read. | 31 Firecrawl parity tests in `tests/firecrawl_compat.rs` |
| `measured` | A benchmark or timing command ran on a named machine, metric, and scope. | 5MB HTML extraction in 30ms (release) / 240ms (debug) |
| `anchor` / `model` | A domain mapping or structural assumption. True as a design mapping, not a correctness proof. | "Template frequency $>0.70$ designates boilerplate chrome" |

**Rules of Evidence:**
- A citation to documentation or an external repo is a pointer, NOT evidence.
- A number from documentation is a hypothesis until re-measured.
- A test that cannot fail has zero evidentiary weight.

---

## 4 · The Definition of Done (DoD) Standard

No task, wave, PR, or milestone SHALL be closed or merged without satisfying all applicable pillars:

### Pillar 1: Primary Artifact Grounding (Executable Code)
- Real, functional implementation in `src/` or `tools/` that is actively wired into the build, runtime, or test pipeline.
- Disconnected files, uncalled functions, stubs, and mock paths are strictly prohibited.
- Adherence to layer stratification ($L_0 \to L_4$) with downward-only invocation authority.

### Pillar 2: Non-Vacuous Verified Contracts & Algorithmic Bounds
- Explicit admissible domain and partiality (`Option`, `Result`, checked bounds).
- Preconditions independently verified as satisfiable (non-vacuous).
- **Deterministic Complexity Guarantees:**
  - *Streaming Byte Lexer:* $\mathcal{O}(N)$ time, $\mathcal{O}(D)$ space ($D \le 64$ stack depth) with zero dynamic DOM allocations.
  - *Guarded Coordinate Fold (`mix2`):* $\mathcal{O}(B)$ time, $\mathcal{O}(1)$ space (two 64-bit words). Odd-pair guard $(a - b)$ guarantees non-zero address injectivity.
  - *Template Monoid Accumulation:* $\mathcal{O}(1)$ lookup/insert time, $\mathcal{O}(U)$ space for $U$ unique signatures. Commutative monoid (`Species::Free`) merges across parallel threads with zero locking.
  - *Environment Addressing:* $\mathcal{O}(1)$ time, $\mathcal{O}(1)$ space via elliptic coordinate packing (`Packed (i32, i32)`) with bounded `i21` slots ($\pm 2^{20}$).
  - *Combinator Reduction:* $\mathcal{O}(1)$ time per reduction step, bounded step budget $K \le 256$ guaranteeing termination, strictly confined to a fixed 64KB linear arena (`System`).
  - *SSRF Defense Invariant:* $\mathcal{O}(1)$ time and space, unconditionally rejecting loopback (`127.0.0.0/8`, `::1`), cloud metadata (`169.254.169.254`), and private networks (`10.0.0.0/8`, `172.16.0.0/12`, `192.168.0.0/16`).
  - *Scheme Invariance:* Non-HTTP schemes (`data:`, `blob:`, `file:`, `javascript:`) preserved without HTTP path traversal.

### Pillar 3: Formal Verification via Aeneas / Lean 4
- Core algebraic kernels (template frequency monoid, content/chrome hyperbolic separation, SSRF predicates, tag containment) must resolve to formal Lean 4 theorems in `proof/WebfoldProofs.lean`.
- Proofs must build cleanly (`lake build`) with **0 axioms** and **0 sorries**.
- Rust implementations must be translated via Charon and Aeneas into pure Lean mathematical models (`proof/extract_algebra.rs` $\to$ `WebfoldMath.lean`).

### Pillar 4: Falsifiable Verification Gates & Negative Mutation Controls
- Positive tests verifying nominal and boundary cases across real-world workloads.
- **Negative Mutation Control Protocol:** For every critical invariant, an injected fault or mutant (e.g. disabling the DropTag stack, setting the odd-pair guard to 0, or disabling scheme checks) MUST turn the verification gate RED. Restoring the clean source returns the gate to GREEN.
- Tests that pass regardless of mutant injection are rejected.

### Pillar 5: Clean System Pass & Bounded Trusted Perimeter
- Clean pass across all standard checks:
  - `cargo fmt --all -- --check`
  - `cargo clippy --workspace --all-targets --locked -- -D warnings` (zero warnings; `|| true` is forbidden)
  - `cargo test --workspace --locked` (all unit, integration, and stress tests pass)
- **Structural Code & Perimeter Bounds:**
  - Owned source files $\le 1,500$ physical lines per file (unless listed in `exempt.txt`).
  - Directory fanout $\le 12$ immediate source files per directory (unless listed in `exempt.txt`).

### Pillar 5: Measured Efficiency / Performance Acceptance (When Claiming Speed)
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
5. All applicable DoD pillars hold.

### 5.2 Pull Request Acceptance Criteria
A pull request is accepted if and only if:
1. The aggregate repository gates (`tools/webfold/check.sh`) exit 0.
2. The negative mutation control suite (`tools/webfold/controls.sh`) exits 0.
3. All unit, integration (`firecrawl_compat`), and stress tests (`real_world_stress`) pass.
4. No new unacknowledged exemptions are added to `exempt.txt`.
5. PR description includes the Arc Block and DoD checklist.

### 5.3 Release Acceptance Criteria
A release is accepted if and only if:
1. All PR acceptance criteria pass on the release commit.
2. Documentation (`ARCHITECTURE.md`, `README.md`, `MAINTAINERS.md`) reflects current truth.
3. Benchmark claims in README are verified and reproducible.
4. Zero unaddressed security or correctness risks remain open.

---

## 6 · Verification Commands

Run the automated verification harness from repository root:

```bash
# 1. Single source of truth verification harness
./tools/webfold/check.sh

# 2. Negative mutation control suite
./tools/webfold/controls.sh

# 3. Individual verification commands
cargo fmt --all -- --check
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo test --workspace --locked
```

---

## 7 · Where the working knowledge lives

- `docs/ENGINE-DIRECTION.md`: owner decisions that bind engine work (native engine, the headless and CDP server stay,
  anti-bot is two problems, wire modules in) and the release history.
- Deploying and testing the API and GUI guests, and the shared gates and box rules: `AGENTS.md` and `docs/deployment.md`
  in the `webfold-saas-api` repository; the GUI's rules in `webfold-webgui/AGENTS.md`; the durable store's rules in
  `iotadb/AGENTS.md`; the LAN topology in `docs/sre/webfold-lan-topology.md` of the SRE documentation repository.
- Gates run through the repositories' Nix flakes on the build box at head and base (`docs/NIX.md`); a result from a stale
  binary is discarded, and every test report records the source sha and the binary sha256.

