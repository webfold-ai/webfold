---
description: Pre-launch checklist - auto-check what a script can, name an owner and deadline for what it cannot. Pre-launch entry.
argument-hint: "[--site URL] [--market en]"
---

# /seo-suite:launch - the pre-launch checklist

Arguments: $ARGUMENTS.

1. Read `skills/seo-suite/references/lifecycle/stage-1-prelaunch.md` and the
   checklist data: `skills/seo-suite/data/launch-checklist.json` (25 items).
2. Auto-check what the tooling can today: `webfold seo-audit <url> --json`
   per page (reachable, https, robots, noindex, titles, h1, viewport,
   structured data, CWV field data through the audit), plus
   `skills/seo-suite/scripts/sitemap_audit.py <url>`.
3. The checklist runner itself lands with lane S2 (see
   `skills/seo-suite/data/capability-matrix.json` row 30); until then, work
   the 25 items by hand from the audit JSON and mark each item's owner and
   deadline in the report.
4. Every unchecked item names its owner (a person) and a deadline; an item
   with neither is a finding, and the launch gate stays open.
