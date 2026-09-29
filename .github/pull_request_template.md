## Arc Block

```text
SCOPE:      <owned files, change and completion condition — one line>
REGISTER:   <local obligation: algebra / refinement / security / crawl / parser / perf>
CORPUS:     <exact module and quoted theorem with native grade, or files read/no match>
REFERENCE:  <absolute path read, derived from <theorem>, or NONE - inventing>
GATE:       <command, cwd, observed red output, numeric wall-clock budget>
GRADE:      <evidence grade: proved | tested | measured | anchor>
```

---

## Five-Pillar Definition of Done (DoD) Checklist

Governed by `AGENTS.md` §4:

- [ ] **Pillar 1: Primary Artifact Grounding (Executable Code)**
  - Real, functional implementation on the active build/run path.
  - Zero mocks, stubs, or uncalled dead code.
- [ ] **Pillar 2: Non-Vacuous Verified Contracts**
  - Admissible domains, total/partial error semantics explicitly declared.
  - Invariants verified: DropTag stack containment, SSRF loopback/cloud metadata rejection, scheme preservation.
- [ ] **Pillar 3: Rigorous Mathematical Attribution & Formal Proof**
  - Formal Lean 4 proofs in `proof/` pass `lake build` with 0 axioms and 0 sorries.
  - Canonical correspondences mapped directly to Apeiron algebra (`apeiron::fold::mix2`).
- [ ] **Pillar 4: Falsifiable Verification Gates & Negative Mutation Controls**
  - Passing positive test suites covering nominal and boundary paths.
  - Negative mutation control executed (`./tools/webfold/controls.sh`) turning RED on injected fault and GREEN on restore.
- [ ] **Pillar 5: System Pass & Bounded Trusted Perimeter**
  - `./tools/webfold/check.sh` exits 0 (clean format, clippy -D warnings, workspace tests, proof build).
  - Structural limits hold against `exempt.txt` ($\le 1,500$ lines/file, $\le 12$ files/dir).
- [ ] **Pillar 6: Measured Efficiency / Performance Acceptance (If claiming speed)**
  - Reproducible benchmark evidence naming machine, workload, and metric.

---

## Verification Evidence

| Command | Exit Code | Result Summary |
|---|---|---|
| `./tools/webfold/check.sh` | 0 | Format, Clippy, Tests, Proofs, Perimeter passed |
| `./tools/webfold/controls.sh` | 0 | 3/3 negative mutation controls passed (RED -> GREEN) |
| `cd proof && lake build` | 0 | 1707 jobs built, 0 axioms, 0 sorries |
| `cargo test --workspace --locked` | 0 | 345 passed; 0 failed |
