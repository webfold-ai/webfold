---
description: Weekly or monthly client report from the ops agenda and audit artifacts, into the house report template. Report entry.
argument-hint: "[--ws seo-ops] [--monthly]"
---

# /seo-suite:report - the stakeholder report

Arguments: $ARGUMENTS.

1. Read the mode template:
   `skills/seo-suite/templates/audit/report-modes.md`; pick weekly or
   monthly form (`--monthly` switches the data window).
2. Sources: the agenda at `seo-ops/runs/<date>/agenda.md`, the audit JSONs
   (`webfold seo-audit --json --out ...`), the change ledger
   (`ops.py change list`), and the profile's metrics with their sources.
3. Fill the template's seven-section form; every number names its source
   and window; the coverage statement carries the agenda's skipped-lane
   list unchanged.
4. Run the red-team pass (the `red-team` subagent) on the draft before
   delivery; the house voice gate
   (`work/bin/copy_voice_gate.py`) applies to the report's selling sections.
5. Deliverable lands in the workspace (`seo-ops/reports/<date>/`) and is
   presented, never sent, by the agent.
