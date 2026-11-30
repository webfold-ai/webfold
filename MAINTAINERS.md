# Maintainers

## Current Ownership

`webfold` is maintained by twn.systems & tasmanian.cloud .

## Governance & Working Agreement

`AGENTS.md` and `ARCHITECTURE.md` were deleted from this repository (commits `acbc9d19` and `ffd41d8a`). The working agreement below is what remains in force, enforced by `tools/webfold/check.sh`, `tools/webfold/controls.sh` and the pull request template:
- **Engineering Lifecycle:** `intent -> spec -> plan -> implementation -> verification`.
- **Arc Block:** Required in the commit body and PR description for any code or proof modification.
- **Evidence Grading:** Results must be explicitly graded as `proved`, `tested`, `measured`, or `anchor`.
- **Five-Pillar Definition of Done (DoD):** Non-negotiable completion standard (the checklist in `.github/pull_request_template.md`).

## Review Checklist

Before merging any non-trivial change, verify that every row of the **Five-Pillar Definition of Done** is satisfied:

```bash
# 1. Run the authoritative five-pillar gate harness
./tools/webfold/check.sh

# 2. Run the negative mutation control suite (falsifiability)
./tools/webfold/controls.sh
```

The review checklist verifies:
1. **Primary Artifact Grounding:** Real implementation on active build/run paths; no disconnected code or mocks.
2. **Non-Vacuous Contracts & Complexity Bounds:** Required spatial and temporal bounds to establish ($\mathcal{O}(N)$ lexer, $\mathcal{O}(D)$ stack, $\mathcal{O}(1)$ coordinate hash, $\mathcal{O}(1)$ monoid lookup, $\mathcal{O}(1)$ 64KB arena reduction) per https://github.com/webfold-ai/webfold-research/blob/main/research/webfold-engine/SPEC-ALGEBRAIC-EXTRACTION.md.
3. **Formal Verification via Aeneas / Lean 4:** Run `proof/regen.sh --check` and `python3 proof/audit.py`; a successful `lake build` alone does not establish zero axioms. Preserve the model/runtime boundary in `proof/README.md`.
4. **Falsifiable Verification Gates & Negative Controls:** Positive tests pass nominal and edge cases; negative mutation controls turn RED on injected faults and restore GREEN.
5. **Clean System Pass & Perimeter Bounds:** Zero clippy warnings with `-D warnings`, zero format diffs, all workspace tests pass, and structural bounds ($\le 1,500$ lines/file, $\le 12$ files/dir) hold against `exempt.txt`.

For extraction or performance changes, also run at least one smoke command:

```bash
webfold md <sample.html>
webfold chunk <sample.html> --size 4096 --jsonl
```

For benchmark claims, run the benchmark command from a release build:

```bash
cargo build --release
target/release/webfold warc <corpus.warc> --threads 16
```

A green harness establishes its executed checks. It does not close open SSRF,
complexity or model-to-runtime obligations. The crate currently suppresses
several lint categories, including `clippy::all`; strict command flags alone
do not establish that the code is warning-free without those allowances.
See [the audit](docs/ADVERSARIAL-REVIEW.md) for reproducibility and gate gaps.

## Release Checklist

1. Confirm `Cargo.toml` version and changelog/release notes are ready.
2. Run `./tools/webfold/check.sh` and `./tools/webfold/controls.sh`.
3. Confirm zero unacknowledged entries in `exempt.txt`.
4. Run relevant smoke commands for changed surfaces.
5. Re-run benchmark commands if README numbers changed; record scope and machine.
6. Confirm `SECURITY.md` and `README.md` still match the code.
7. Tag and publish.

## Maintainer Handoff

A handoff must include:

- Current commit SHA.
- Verification commands run and observed exit codes.
- Arc Block for current frontier.
- Open correctness, security, or structural boundary risks.
- Benchmark corpus path, hardware profile, and command used for published numbers.
