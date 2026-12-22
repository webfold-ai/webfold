---
description: This week's ops agenda - one thing to do, changes, expiries, coverage statement. Weekly ops entry.
argument-hint: "[--ws seo-ops] [--site URL] [--no-net]"
---

# /seo-suite:weekly - the weekly ops agenda

Arguments: $ARGUMENTS.

1. Read `skills/seo-suite/SKILL.md` (start protocol) - a completed
   onboarding runs exactly one command; otherwise resume onboarding first.
2. Run: `python3 skills/seo-suite/scripts/project.py ops weekly --ws <ws>`
   (`--no-net` for an offline pass; `--site URL` to point the light checks).
3. Paste the agenda's headline block unchanged: the one thing to do this
   week, with its evidence. Work the item it names; answer loop questions
   through the printed `loops.py resolve` command with the user's words as
   `--quote`.
4. The coverage section names every skipped capability and its lane - carry
   it into the user report as written.
5. When the user asks for the monthly form: `ops.py monthly` (the same
   workspace conventions).
