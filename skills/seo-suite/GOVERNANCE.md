# Governance - skills in webfold (item 782)

This document is the S7 governance record for the webfold skills tree. It
names where skills live, the update loop that keeps them true, and how a
skill version bumps.

## Where skills live

- **Skill packages** live under `skills/<package>/` in this repository
  (`skills/seo-suite/` is the first; `skills/recent-source-brief/` predates
  it). A package is self-contained: `SKILL.md`, its scripts, data,
  references, tests, and its `VERSION`.
- **Capability rows** live in the package's data layer
  (`skills/seo-suite/data/capability-matrix.json`). A new capability is a
  new row plus its file plus its test - the parity test
  (`tests/test_capability_matrix.py`, classes `MatrixFileCoverageTests` and
  `MatrixTestsFileTests`) blocks a row without a file and a file without a
  row, for scripts, templates and trunk references alike.
- **Engine capabilities** that belong in Rust land in `crates/webfold-seo`
  (lanes S2/S3); product capabilities land in `the audit-product repository`
  (lane S4). A row names its lane; the package routes to the landed
  equivalent through `scripts/tooling.py`.
- **The `seo-ops/` workspace convention** (rules, profile, runs, baselines)
  belongs to the user's site repository, created by the package's scripts;
  it is data, not code, and never ships inside this repo.

## The update loop

1. **Weekly**: the ops agenda (`project.py ops weekly`) is the operating
   loop for users of the skill; its coverage section names capabilities
   that are pending or degraded, and that list is the backlog signal.
2. **Upstream watch**: `scripts/intel_check.py` monitors the registered
   intel sources against the `.intel-state.json` baseline (the scheduled
   refresh is `.github/workflows/intel-update.yml`). Upstream
   `everyinfra/seo-skills` updates enter through a port PR: the ledger
   (`LEDGER.md`) gains the delta rows, the parity test stays green, and the
   voice gate applies to the incoming copy.
3. **Freshness**: `scripts/freshness.py --fail-stale` polices the evidence
   dates in the reference notes; CI runs it (skills-governance workflow).
4. **Self-check**: `scripts/self_check.py` (frontmatter, template form,
   dead links, golden tests, parity) plus `scripts/link_check.py` run in
   CI on every push and pull request. A red check blocks merge.

## How a skill version bumps

- The package version lives in `skills/seo-suite/VERSION` (semver), seeded
  at the upstream baseline `0.48.5`.
- **Patch** (x.y.z+1): script or reference fixes with unchanged contracts;
  CHANGELOG entry required.
- **Minor** (x.y+1): a new capability row lands, a new data file, or a new
  command; CHANGELOG entry plus the parity test naming the new row.
- **Major** (x+1): a workspace-convention change (`seo-ops/`), a contract
  change in a script's output schema, or a licence change. A major bump
  states the migration path (`project.py migrate` covers the workspace).
- Every bump: update `VERSION`, add the `CHANGELOG.md` entry (newest
  first), keep the parity test, self-check, link check, freshness sweep and
  the voice gate green, and reference the Operately task in the PR.

## The voice law

Agent-facing copy in this package obeys the house copy-voice gate
(`work/bin/copy_voice_gate.py` at repo main): selling sections carry no
inline hedges, evidence sentences live in evidence-marked sections. The
golden suite runs the gate over the package (tests/test_voice_gate.py).
