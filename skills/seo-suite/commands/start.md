---
description: Onboard a product into seo-suite - six rings, ring by ring, each stopping for the user; ring 1 requires their confirmation. Start SEO/GEO onboarding for a product.
argument-hint: "[site URL] [--repo .]"
---

# /seo-suite:start - the 6-ring onboarding

Arguments: $ARGUMENTS (site URL, optional `--repo <product repo>`; ask when absent).

## Read first

1. `skills/seo-suite/SKILL.md`, the start protocol and the principles.
2. `skills/seo-suite/references/overview/onboarding.md` - the rings, the
   agent-first actions, the question templates, the advance conditions and
   the skip rules.
3. `skills/seo-suite/scripts/playbook.py context` when the repo carries
   `seo-ops/playbook/` rules or a deny list; denied items stay denied.
4. `.agents/product-marketing.md` in the repo, when present, drafts ring 1
   (`pm_context.py read`).

## Run

- Workspace present (`seo-ops/context/profile.json`): resume instead of
  restarting - `python3 skills/seo-suite/scripts/onboard.py status`, then
  `onboard.py show` per unfinished ring; a finished onboarding goes to
  `/seo-suite:weekly`.
- Workspace absent: `python3 skills/seo-suite/scripts/onboard.py start --site <URL> [--repo .]`,
  then work the printed agent-first actions.
- Per ring, after the user answers:
  `python3 skills/seo-suite/scripts/onboard.py answer --ring N --set key=value ... --quote "<the user's words>" --confirm`
  (`--correct key=value` when they corrected a drafted fact).
- Ring 6 hands the plan draft to the user for approval. The plan builder
  lands with the audit-product repo (lane S4, see
  `skills/seo-suite/data/capability-matrix.json` row 71); until then, draft
  the plan from `data/playbooks.json` and the profile, and label the draft
  as agent-drafted.

## Stop and ask

- **Every ring stops**: draft facts with sources, at most four questions,
  then wait. Ring 1 requires the user's confirmation; when the user says
  stop asking, ring 1 still compresses to two or three required questions
  before `onboard.py skip --quote ...` becomes available.
- Quote the user's words verbatim in `--quote`; a paraphrase is a finding
  for the red-team pass.
