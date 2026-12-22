---
description: Diagnose the product's stage and weakest dimensions from the profile and metrics; print the focus list for the stage. Stage x maturity diagnosis entry.
argument-hint: "[--ws seo-ops]"
---

# /seo-suite:lifecycle - stage x maturity diagnosis

Arguments: $ARGUMENTS (workspace, default `seo-ops`).

1. Read `skills/seo-suite/SKILL.md` (start protocol, principles).
2. Run: `python3 skills/seo-suite/scripts/lifecycle.py diagnose --ws <ws>`
   (add `--json` for the machine form). The two-axis diagnosis reads
   `data/lifecycle.json`; the product-side consumption for the audit product
   lands with lane S4 - the diagnosis itself runs here.
3. Report: the stage, its test, the weakest dimensions in priority order,
   and the stage focus list; every claim cites the evidence it used.
4. Route the next action through `skills/seo-suite/data/capability-matrix.json`
   rows for the weakest dimension, preferring landed rows and naming lanes
   for pending ones.
