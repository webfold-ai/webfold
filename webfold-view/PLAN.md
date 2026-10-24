# PLAN.md — Project webfold-view

This plan defines milestone profiles M0 through M3. Each milestone lists
tasks. Each task touches at most 3 files, per `AGENTS.md` §2 (Planning
Hierarchy). Each task names one gate command and one negative mutation
control. Waves within a milestone follow the single-writer rule: two tasks
never write the same file in the same wave.

**Status (verified 2026-10-09):** M0, M2 and M3 tasks have been implemented and merged
(branches `m0-shell`, `m1-lean`, `m2-core`, `m3-quality-and-provenance`, PRs up to #4).
This pass ran every harness that can run on one host and recorded the result per task in the
"Task status" tables below. Host for all runs: 4 vCPU Intel Xeon 2.80 GHz VM, Linux
6.18.44-fc-v80, rustc/cargo 1.97.0, `webfold` pinned at 8b164d6, run on top of main 9378e30
plus the fixes in the PR that introduced these tables. Evidence words: **done** (gate ran
green here), **partial** (some legs ran, the rest did not), **not done**, **not runnable
here** (named missing prerequisite). Nothing below is marked done on the strength of a
commit message alone.

What could NOT run on this host, and why:

- `lake build` and every Lean-gated control (m1_1-m1_4, the Lean leg of m2_2): the
  proof lakefile requires Aeneas from the absolute local path
  `/home/ctown/Workspace/aeneas/backends/lean`, which does not exist here, and Aeneas
  depends on Mathlib. A scratch attempt to fetch Mathlib's cache filled the sandbox disk
  and was aborted and deleted. The three Lean files with no Aeneas import
  (`WebfoldViewArena`, `WebfoldViewLayout`, `WebfoldViewDom`) were elaborated with plain
  `lean` 4.31.0 (exit 0, no output); the four Aeneas-dependent files were not.
- `footprint_compare` and its control: needs a Chromium binary and `/usr/bin/time`; the
  host has neither.

---

## Milestone M0 — Host-embeddable shell + structured surface

**Goal:** a host application can link `webfold-view`, open a document acquired via
existing `webfold`/`superdocuments` code paths, and read a structured,
a11y-relevant DOM surface. No new render/layout engine yet — M0 wires
existing acquisition and conversion into an embeddable shell and measures
its footprint.

| Task | Files (≤3) | Gate command | Negative mutation control |
|---|---|---|---|
| M0.1 Host-embedding API skeleton (L4 open/close) | `src/lib.rs`, `src/host_api.rs`, `Cargo.toml` | `cargo test -p webfold-view host_api::` | Mutate `open()` to skip validating the acquired-document handle; test asserting handle-validity MUST go RED. |
| M0.2 Acquisition wiring (L3 → `webfold`) | `src/acquire.rs`, `Cargo.toml` | `cargo test -p webfold-view acquire::` | Mutate the pinned `webfold` revision check to accept any revision; a test pinning a known-bad revision MUST go RED. |
| M0.3 Conversion wiring (L3 → `superdocuments`) | `src/convert.rs`, `Cargo.toml` | `cargo test -p webfold-view convert::` | Mutate the `DocumentGraph` provenance passthrough to drop source labels; a provenance-preservation test MUST go RED. |
| M0.4 Structured DOM surface (read/query) | `src/structured_surface.rs` | `cargo test -p webfold-view structured_surface::` | Mutate node-query to ignore the requested selector and return the root; a selector-specificity test MUST go RED. |
| M0.5 Cold-start + RSS measurement harness | `bench/m0_footprint.rs`, `bench/README.md` | `cargo run --release --bin m0_footprint -- --report` | Mutate the RSS sampler to read `/proc/self/status` once at process start instead of after load; a before/after-load delta test MUST go RED. |

**Task status (2026-10-09):**

| Task | Status | Evidence (command, result) |
|---|---|---|
| M0.1 | done | `cargo test --locked --workspace`: 5 `host_api::` tests pass. Control `m0_1_open_validates_handle.sh`: BASELINE GREEN, MUTANT RED, RESTORE GREEN. `open()` takes bytes and only registers a handle (non-empty check); it is not wired to `convert`/`structured_surface`. |
| M0.2 | done | 6 `acquire::` tests pass, including a real `webfold` fetch against a loopback HTTP server and the pin check against this repo's own `Cargo.lock`. Control `m0_2` PASS. No test reaches the public internet. |
| M0.3 | done | 3 `convert::` tests pass (HTML fixture to non-empty `DocumentGraph`, unsupported extension rejected, provenance labels survive). Control `m0_3` PASS. |
| M0.4 | done | 4 `structured_surface::` tests pass. Control `m0_4` PASS. The surface is a `Selector` over `DocumentGraph` regions, not CSS selectors. |
| M0.5 | done | `m0_footprint --report` (release), 10 separate runs: cold start mean 18.8 ms (median 16.8, sd 4.6, range 14.9-26.5); RSS delta 4847 kB (sd 69). Control `m0_5` PASS. Self-measurement only, no baseline column; see `bench/README.md`. |

**Arc Block template for this milestone:**

```text
SCOPE:      src/host_api.rs — open()/close() lifecycle, completes when a
            host process can open and close a document without a leak
REGISTER:   host-api; excludes render, excludes layout
REFERENCE:  /home/ctown/projects/webfold/src/headless.rs (public API only)
GATE:       cargo test -p webfold-view host_api:: (cwd repo root), observed RED:
            "assertion failed: handle.is_valid()", budget 30s
GRADE:      tested — 4/4 pass after fix, 0/4 before
```

**OPERATELY note:** mirror M0's five tasks as work items at
`projects.tas.twn.network` (Webfold or Ptyktos space) once the MCP surface
for that instance is available. Do not block M0 start on this mirroring.

---

## Milestone M1 — Lean 4 model of the core invariants

**Goal:** the cleanroom re-derivation (`SPEC.md` §4.6–4.7). Model L0/L1
invariants in Lean 4, following `webfold`'s Charon+Aeneas pattern. Zero
axioms, zero sorries, before any M2 Rust work begins on the modelled
components.

| Task | Files (≤3) | Gate command | Negative mutation control |
|---|---|---|---|
| M1.1 `proof/` scaffold + `lakefile.lean` | `proof/lakefile.lean`, `proof/lean-toolchain` | `cd proof && lake build` | Mutate `lakefile.lean` to point at a nonexistent target; `lake build` MUST go RED. |
| M1.2 Arena-bounds model (L1 tokenizer stack depth) | `proof/EgoArena.lean` | `cd proof && lake build EgoArena` | Introduce an unbounded-recursion lemma with `sorry`; the 0-sorry grep gate in `ptyktos-governance-check` check (b) MUST go RED. |
| M1.3 Layout-fold determinism model | `proof/EgoLayout.lean` | `cd proof && lake build EgoLayout` | Weaken the fold's commutativity lemma to an `axiom`; check (b)'s 0-axiom grep MUST go RED. |
| M1.4 DOM structural-invariant model (tag containment) | `proof/EgoDom.lean` | `cd proof && lake build EgoDom` | Remove the tag-stack containment hypothesis from the containment theorem; a downstream proof consuming it MUST fail to build. |
| M1.5 Proof-to-spec traceability table | `proof/TRACEABILITY.md` | `grep -c "^|" proof/TRACEABILITY.md` (nonzero) | Delete one row while its theorem still exists; a row-count-vs-theorem-count check script MUST go RED. |

**Task status (2026-10-09):**

| Task | Status | Evidence (command, result) |
|---|---|---|
| M1.1 | partial | `proof/lakefile.lean` and `lean-toolchain` (v4.31.0) exist. `lake build` not run (see top of file). Control `m1_1` not runnable here. Defect found: the `require aeneas` line is an absolute local path. |
| M1.2 | partial | `proof/WebfoldViewArena.lean` (plan says `EgoArena.lean`) elaborates with `lean -DautoImplicit=false -DwarningAsError=true` 4.31.0: exit 0, no output; grep finds 0 `sorry`/`axiom` in `proof/*.lean`. The gate `lake build` was not run. Control `m1_2` not runnable here. |
| M1.3 | partial | `proof/WebfoldViewLayout.lean`: same evidence as M1.2. Control `m1_3` not runnable here. |
| M1.4 | partial | `proof/WebfoldViewDom.lean`: same evidence as M1.2. Control `m1_4` not runnable here. |
| M1.5 | done | `tools/webfold-view/traceability_check.sh`: 26 theorems, 26 rows, PASS. Before this pass it reported 27 vs 16 (a comment line starting "theorems" was counted and the 10 `*Proofs.lean` theorems had no rows); both fixed. Control `m1_5` PASS (its hard-coded 16 to 15 row counts made relative). |

**Arc Block template for this milestone:**

```text
SCOPE:      proof/EgoArena.lean — arena stack-depth bound, completes when
            lake build proves the D<=64 bound with 0 axioms 0 sorries
REGISTER:   formal-verification; excludes Rust implementation (M2)
REFERENCE:  /home/ctown/projects/webfold/proof/WebfoldProofs.lean (pattern only)
GATE:       cd proof && lake build EgoArena, observed RED: "sorry" warning
            at line 40, budget 300s
GRADE:      tested — lake build exit 0, 0 axioms 0 sorries after fix
```

**OPERATELY note:** mirror M1's five tasks at `projects.tas.twn.network`
once available.

---

## Milestone M2 — Rust implementation of the modelled core

**Goal:** implement L0/L1 in Rust on `apeiron`/`hashtrinity`, satisfying the
M1 Lean models via Charon+Aeneas extraction. No component in this milestone
starts implementation before its M1 model has 0 axioms and 0 sorries.

| Task | Files (≤3) | Gate command | Negative mutation control |
|---|---|---|---|
| M2.1 L0 primitives on `apeiron`/`hashtrinity` | `src/l0_primitives.rs`, `Cargo.toml` | `cargo test -p webfold-view l0_primitives::` | Mutate the hash-table lookup to ignore key collisions; a collision test MUST go RED. |
| M2.2 L1 tokenizer (Charon+Aeneas-verified) | `src/l1_tokenizer.rs`, `proof/extract_tokenizer.rs` | `cargo test -p webfold-view l1_tokenizer:: && (cd proof && lake build)` | Mutate the stack-depth guard from 64 to unbounded; both the Rust bounds test and the Lean-extracted proof obligation MUST go RED. |
| M2.3 L1 arena allocator | `src/l1_arena.rs` | `cargo test -p webfold-view l1_arena::` | Mutate the arena to allow allocation past its declared bound; a bounds-overflow test MUST go RED. |
| M2.4 L1 layout fold (Charon+Aeneas-verified) | `src/l1_layout.rs`, `proof/extract_layout.rs` | `cargo test -p webfold-view l1_layout:: && (cd proof && lake build)` | Mutate the fold to be order-dependent; a commutativity test MUST go RED. |
| M2.5 L2 UT-seam client (contract-only, no UT internals) | `src/l2_ut_seam.rs` | `cargo test -p webfold-view l2_ut_seam::` | Mutate the seam client to swallow UT-seam errors instead of propagating them; an error-propagation test MUST go RED. |

**Task status (2026-10-09):**

| Task | Status | Evidence (command, result) |
|---|---|---|
| M2.1 | done | 4 `l0_primitives::` tests pass. Control `m2_1` PASS. |
| M2.2 | partial | 5 `l1_tokenizer::` tests pass (depth bound 64, including `stack_depth_arithmetic_matches_the_proved_functions`). The Lean leg (`WebfoldViewTokenizerMath/Proofs.lean` from `proof/extract_tokenizer.rs`) was not built. Control `m2_2`: Rust leg green, then `lake: command not found`. |
| M2.3 | done | 5 `l1_arena::` tests pass. Control `m2_3` PASS. |
| M2.4 | partial | 5 `l1_layout::` tests pass. The Lean leg (`WebfoldViewLayoutMath/Proofs.lean`) was not built. **No mutation control exists for M2.4** (`tools/webfold-view/mutants/` has m2_1, m2_2, m2_3, m2_5 only), although the task requires one. |
| M2.5 | done | 7 `l2_ut_seam::` tests pass (3 against a real `webfold::engine::Engine`). Control `m2_5` PASS. The seam reports the evaluated value plus a post-eval DOM read, not a before/after diff (`SPEC.md` 5.5). |

**Arc Block template for this milestone:**

```text
SCOPE:      src/l1_tokenizer.rs — streaming tokenizer, completes when it
            matches proof/EgoArena.lean's D<=64 bound on the real build path
REGISTER:   parser; excludes layout, excludes L2
REFERENCE:  proof/EgoArena.lean (this repo, M1)
GATE:       cargo test -p webfold-view l1_tokenizer:: (cwd repo root), observed RED:
            "stack depth 65 exceeds bound 64", budget 60s
GRADE:      tested — 12/12 pass; measured — 5MB fixture in 28ms release,
            named hardware TBD at M2 kickoff
```

**OPERATELY note:** mirror M2's five tasks at `projects.tas.twn.network`
once available.

---

## Milestone M3 — Parity + integration surface vs Chromium CDP

**Goal:** measure `webfold-view` against a real Chromium-via-CDP baseline on the
shared `webfold-bench` fixtures. Produce the compat matrix and footprint
columns. No parity claim ships without the three-column discipline (quality,
latency, baseline) from `TEST-PLAN.md` §PARITY.

| Task | Files (≤3) | Gate command | Negative mutation control |
|---|---|---|---|
| M3.1 CDP-surface compat matrix generator | `bench/cdp_compat_matrix.rs`, `bench/README.md` | `cargo run --release --bin cdp_compat_matrix -- --check` | Mutate the matrix generator to mark an unsupported CDP method as supported; a known-unsupported-method fixture MUST flip the check to RED. |
| M3.2 Fixture-registry wiring (SHA-256 + provenance) | `bench/fixtures/registry.json`, `bench/fixtures/README.md` | `(cd bench/fixtures && sha256sum -c registry.sha256)` | Mutate one fixture byte after pinning; the SHA-256 check MUST go RED. |
| M3.3 Footprint comparison (cold start, RSS) vs Chromium | `bench/footprint_compare.rs` | `cargo run --release --bin footprint_compare -- --baseline chromium` | Mutate the RSS baseline to read `webfold-view`'s own number as the Chromium baseline (self-comparison bug); a distinct-process-tree check MUST go RED. |
| M3.4 Quality parity on shared fixtures | `bench/quality_parity.rs` (breadth — string-presence); `bench/dom_parity.rs` (depth — structural landmark parity vs `webfold::dom::Document`) | `cargo run --release --bin quality_parity -- --check`; `cargo run --release --bin dom_parity -- --check` | quality_parity: mutate the empty-markdown branch's char-floor multiplier to `* 1.0`; the bin's unit test must fail. dom_parity: mutate the per-fixture quality numerator so every fixture reports 1.0 by construction; --check must flip RED. |
| M3.5 Provenance JSON per fixture run | `bench/provenance_record.rs` | `cargo run --release --bin provenance_record -- --verify` | Remove the git-commit field for one consumed repo from the provenance schema; a required-field check MUST go RED. |

**Task status (2026-10-09):**

| Task | Status | Evidence (command, result) |
|---|---|---|
| M3.1 | done | `cdp_compat_matrix -- --check`: PASS (12 fixture rows). 14 unit tests. Rows re-graded against `webfold` at the pinned rev (not HEAD); `--against-cdp-conformance <path>` added and tested on a synthetic fixture. Controls `cdp_compat_matrix_unsupported_marked_supported.sh` and the new `cdp_conformance_status_parse.sh` PASS. The real `docs/CDP-CONFORMANCE` JSON from webfold was not available and has not been ingested. |
| M3.2 | done | `fixture_registry -- --check --strict`: PASS, 7 fixtures. `sha256sum -c` succeeds only when run from `bench/fixtures/` (the manifest paths are relative to it); the gate below is corrected accordingly. Control `bench/fixtures/fixture_registry_pin_mismatch.sh` PASS (not part of `controls.sh`). |
| M3.3 | not done | `footprint_compare` exits 2 here: no Chromium and no `/usr/bin/time`, so neither side is measured. Control `footprint_compare_self_baseline.sh` cannot establish BASELINE GREEN. No Chromium footprint number exists. |
| M3.4 | done | `quality_parity -- --check`: PASS, 7 of 7 fixtures at 1.0. `dom_parity -- --check`: PASS, 7 of 7 at structural quality 1.0. Both were red or uncompiled before this pass for harness bugs (see the PR description). Controls `quality_parity_empty_pass.sh` and `dom_parity_empty_pass.sh` PASS after being re-pointed at production code. |
| M3.5 | done | `provenance_record -- --verify`: PASS, 7 runs. The webfold commit is now the rev in `Cargo.lock` and `--verify` rejects `unknown`. Known defect left open: `git_commits.fixture_registry_sha256` is the first fixture's hash, not a hash of the registry. Control `provenance_record_missing_field.sh` PASS. |

**Arc Block template for this milestone:**

```text
SCOPE:      bench/cdp_compat_matrix.rs — CDP-surface compat matrix,
            completes when it enumerates supported/unsupported per method
            against the Chromium baseline
REGISTER:   perf/parity; excludes any stealth-efficacy claim
REFERENCE:  webfold-bench/peer-lane-extension/parity-harness/REGRESSION-PLAN.md
GATE:       cargo run --release --bin cdp_compat_matrix -- --check (cwd
            bench/), observed RED: unsupported method Page.captureScreenshot
            marked supported, budget 120s
GRADE:      measured — CDP method coverage N/M on named hardware, baseline
            Chromium 149.0.7827.102, same fixtures as stealth/SURFACES.md
```

**OPERATELY note:** mirror M3's five tasks at `projects.tas.twn.network`
once available.

---

## Cross-milestone rules

- A milestone does not start its Rust implementation tasks before its
  prerequisite Lean model (if any) has 0 axioms and 0 sorries.
- M2 does not start before M1 closes for the component it implements.
  M2.1/M2.3/M2.5 have no M1 dependency and MAY start once M0 closes; M2.2 and
  M2.4 wait on M1.2/M1.4 respectively.
- M3 does not start before M0 and M2 close: it needs both the embeddable
  shell (M0) and the implemented core (M2) to measure.
- Every task's negative mutation control MUST follow the same BASELINE
  GREEN → MUTANT RED → RESTORE GREEN protocol as `webfold`'s
  `tools/webfold/controls.sh`, adapted into `tools/webfold-view/controls.sh` once M0
  lands.
