# bench/governance/ — the GOVERNANCE CONFORMANCE lane

This directory extracts the engineering standard from `webfold-ai/webfold` PR #3
(`feat/dod-acceptance-criteria-governance`, open as of 2026-09-29) into a repo-agnostic
form, and enforces it mechanically.

- **`STANDARD.md`** — the normative standard: five DoD pillars, evidence grades, the Arc
  Block, and task/PR/release acceptance criteria. Every rule cites its source section in
  PR #3's `AGENTS.md`, and known defects in that source text are documented rather than
  silently corrected.
- **`bin/webfold-governance-check`** — the enforcement. Runnable from any repo root, or
  against any repo via `--repo <path>`. Seven independently skippable checks, `--json` for
  machine-readable output, exit 0/1. See `STANDARD.md` §5 for what each check maps to.
- **`FIRST-RUN.md`** — honest, unedited output from running the checker against `webfold`,
  `superdocuments`, and `webfold`. All three currently fail — that is the correct,
  expected result, not a bug.

## Usage

```sh
# Against the repo you're standing in:
./governance/bin/webfold-governance-check

# Against another repo, human-readable:
./governance/bin/webfold-governance-check --repo /path/to/repo

# Machine-readable, for CI:
./governance/bin/webfold-governance-check --repo /path/to/repo --json

# Skip a check (e.g. no Lean proof pipeline in this repo yet):
./governance/bin/webfold-governance-check --skip-proof

# Escalate the warn-only checks (claims discipline, Arc Block) to hard failures:
./governance/bin/webfold-governance-check --strict
```

## NOTE for webfold maintainers

This lane lives in a separate worktree (`yokoszn/governance-enforcement`) per the task that
produced it, and does not touch `webfold` itself — no `webfold` file was
edited to build or run this. If `webfold`'s own `bench/docs/` index or root `README.md`
should point at this lane once it lands in its permanent home, add one line under
`bench/README.md`'s `## Layout` section, alongside the existing `bench/`,
`bench/docs/`, `bench/research/` bullets:

```markdown
- `bench/governance/` — the DoD conformance checker (`webfold-governance-check`), enforcing the
  standard from `webfold-ai/webfold` PR #3 across any Webfold repo. See `bench/governance/README.md`.
```

That edit is deliberately not made here — it belongs to whoever merges this lane into
`webfold` proper, at which point the path in that bullet should be corrected to
wherever `bench/governance/` actually lands.
