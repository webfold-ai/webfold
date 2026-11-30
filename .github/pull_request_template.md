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

Governed by `MAINTAINERS.md` (the former `AGENTS.md` was deleted; its standards are enforced by `tools/webfold/check.sh` and `controls.sh`):

- [ ] **Pillar 1: Primary Artifact Grounding (Executable Code)**
  - Real, functional implementation on the active build/run path.
  - Zero mocks, stubs, or uncalled dead code.
- [ ] **Pillar 2: Non-Vacuous Verified Contracts**
  - Admissible domains, total/partial error semantics explicitly declared.
  - Invariants verified: DropTag stack containment, SSRF loopback/cloud metadata rejection, scheme preservation.
- [ ] **Pillar 3: Rigorous Mathematical Attribution & Formal Proof**
  - `proof/regen.sh --check` and `python3 proof/audit.py` pass; scope and runtime correspondence are stated explicitly.
  - Block signatures use odd-pair coordinate fold (`mix2`).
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
| `./tools/webfold/check.sh` | <observed> | <source identity and retained log> |
| `./tools/webfold/controls.sh` | <observed> | <mutants caught and restored> |
| `python3 proof/audit.py` | <observed> | <audited declarations and dependencies> |
| Benchmark command, if applicable | <observed> | <corpus, quality, timings and provenance> |

Do not pre-fill a passing result. Record missing tools, timeouts and unclosed
runtime obligations explicitly; a model proof is not a whole-engine guarantee.
