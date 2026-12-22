# seo-suite (webfold skills package)

The SEO/GEO workbench skill for webfold sites, adapted from EveryInfra SEO
Skills (https://github.com/everyinfra/seo-skills, commit c8395223,
Apache-2.0, Copyright 2026 EveryInfra) as part of item 782. Read
[SKILL.md](SKILL.md) for the workflow; this README covers the package
itself.

## What ships here

- **Workflow scripts** (`scripts/`): onboarding (6 rings), the project
  workspace, the weekly ops agenda, the user playbook and teach flow, the
  environment doctor, the evidence-freshness sweep, the ASD-STE100 lint,
  text metrics, the main-branch guard hook, the self-check, the link check,
  and the intel-source monitor - stdlib Python, zero network by default.
- **Library scripts**: `lifecycle.py`, `loops.py`, `notify.py`,
  `gsc_api.py`, `site_crawl.py`, `sitemap_audit.py`,
  `hreflang_cluster.py` - the layer the workflow scripts import.
- **Routing registry** (`scripts/tooling.py`): maps every capability row to
  its landing target (in-package script, `webfold` CLI, or a named pending
  lane).
- **Data** (`data/`): the capability matrix (141 rows, statuses carried),
  playbooks, lifecycle rules, the launch checklist, loop definitions,
  onboarding rings, and the 18-market rule data.
- **References** (`references/`): the trunk manuals, the 18 market portals,
  and the topical notes, carried with per-file attribution headers.
- **Templates** (`templates/`): the 25 deliverable templates.
- **Evals** (`evals/`): 5 scenario suites with graders plus the harness.
- **Golden tests** (`tests/`): the port's own suite - parity, data
  contracts, script contracts, governance (self-check, link check, voice
  gate, freshness) - stdlib, zero network.

## Install

- Claude Code: run `install.sh` (copies the package into `~/.claude/skills/`
  or `.claude/skills/`), or point your host at the repo path directly.
- AGENTS.md-standard hosts: the scripts are plain stdlib Python; invoke them
  as printed. See [HOSTS.md](HOSTS.md).

## Checks

```
python3 tests/run_tests.py        # the golden suite
python3 scripts/self_check.py     # frontmatter + templates + links + tests + parity
python3 scripts/link_check.py     # internal markdown links
python3 scripts/freshness.py . --fail-stale   # evidence dates
```

CI runs all four plus the house voice gate
(`work/bin/copy_voice_gate.py`) - see `.github/workflows/skills-governance.yml`.

## Governance

[GOVERNANCE.md](GOVERNANCE.md): where skills live, the update loop, how a
version bumps. [LEDGER.md](LEDGER.md): the per-file accounting of the lift.

## Licence

Apache-2.0 - see [LICENSE](LICENSE) and [NOTICE](NOTICE).
