# Changelog - seo-suite (webfold skills package)

All notable changes to this package are listed here, newest first. Version
rules: see [GOVERNANCE.md](GOVERNANCE.md).

## 0.48.5 (baseline port, item 782)

- Baseline: the package is lifted from everyinfra/seo-skills@main at commit
  c8395223017149886d3af1f6855005745abe1882 (upstream VERSION 0.48.5,
  Apache-2.0), as recorded in the item 782 coverage record (private port
  record, branch Clay/seo-skills-coverage-782,
  commit 2b59b64).
- Lands the record's T1 rows: the workflow scripts and their library layer,
  the six Tier-B data files, the 25 templates, the 13 trunk references, the
  18 market portals, the topical reference notes, the agents, commands,
  SessionStart hook, eval suites and harness, and the packaging surfaces.
- Adds the webfold routing layer: `scripts/tooling.py` maps every
  capability row to its landing target; audit-chain rows route to the
  `webfold` CLI (crates/webfold-seo) or name their pending lane (S2/S3/S4)
  through plain status lines.
- Adds the golden test suite (tests/) - parity, data contracts, script
  contracts, governance checks (self-check, link check, voice gate,
  freshness) - and CI wiring in `.github/workflows/skills-governance.yml`.
- Attribution: Apache-2.0 license text ships with the package; the upstream
  NOTICE is preserved verbatim in `NOTICE` and in webfold
  `THIRD-PARTY-NOTICES.md`; per-file headers and the ledger account the
  lift.
- Carried-text adaptation: one voice-gate rephrasing in
  `references/markets/vi.md` (quoted phrase restated as the linked fact).
