---
description: Migration protection - capture the baseline before the move, diff per item after. Site-move entry.
argument-hint: "[--site URL] [--ws seo-ops]"
---

# /seo-suite:site-move - migration protection

Arguments: $ARGUMENTS.

1. Read `skills/seo-suite/references/lifecycle/loops-and-site-move.md` and
   [redirects-canonical](../references/technical/redirects-canonical.md).
2. **Before the move** (stage-5 workspaces): capture the baseline into
   `seo-ops/baselines/` - the audit JSON (`webfold seo-audit <url> --json
   --out seo-ops/baselines/<date>-audit.json`), the sitemap snapshot and the
   URL list (`skills/seo-suite/scripts/site_crawl.py <url> --out ...`).
3. **After the move**: `webfold seo-diff` the new audit against the
   baseline; `sitemap_audit.py` the new sitemap; classify per item
   (unchanged / better / worse / new).
4. The dedicated baseline/compare runner lands with lane S2 (see
   `skills/seo-suite/data/capability-matrix.json` row 31); until then this
   command's capture-then-diff sequence covers the contract.
5. Redirects, canonicals and robots changes belong on a branch and a draft
   PR; `guard_hook.py` blocks direct main edits.
