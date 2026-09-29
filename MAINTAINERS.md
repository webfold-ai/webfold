# Maintainers

## Current Ownership

`webfold` is maintained by the twn/RnD fold-family maintainers.

## Governance & Working Agreement

All contributions, reviews, and pull requests are strictly governed by **`AGENTS.md`**:
- **Engineering Lifecycle:** `intent -> spec -> plan -> implementation -> verification`.
- **Arc Block:** Required in the commit body and PR description for any code or proof modification.
- **Evidence Grading:** Results must be explicitly graded as `proved`, `tested`, `measured`, or `anchor`.
- **Five-Pillar Definition of Done (DoD):** Non-negotiable completion standard (§4 of `AGENTS.md`).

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
2. **Non-Vacuous Contracts & Complexity Bounds:** Strict spatial and temporal bounds enforced ($\mathcal{O}(N)$ lexer, $\mathcal{O}(D)$ stack, $\mathcal{O}(1)$ coordinate hash, $\mathcal{O}(1)$ monoid lookup, $\mathcal{O}(1)$ 64KB arena reduction) per `docs/SPEC-ALGEBRAIC-EXTRACTION.md`.
3. **Formal Verification via Aeneas / Lean 4:** Formal Lean 4 proofs in `proof/` pass `lake build` with 0 axioms and 0 sorries.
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

## Release Checklist

1. Confirm `Cargo.toml` version and changelog/release notes are ready.
2. Run `./tools/webfold/check.sh` and `./tools/webfold/controls.sh`.
3. Confirm zero unacknowledged entries in `exempt.txt`.
4. Run relevant smoke commands for changed surfaces.
5. Re-run benchmark commands if README numbers changed; record scope and machine.
6. Confirm `ARCHITECTURE.md`, `THREATMODEL.md`, `SECURITY.md`, and `AGENTS.md` still match the code.
7. Tag and publish.

## Maintainer Handoff

A handoff must include:

- Current commit SHA.
- Verification commands run and observed exit codes.
- Arc Block for current frontier.
- Open correctness, security, or structural boundary risks.
- Benchmark corpus path, hardware profile, and command used for published numbers.
