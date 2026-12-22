---
description: Teach the suite the user's rules - verbatim quotes, structured deny lists, custom checks with a three-page try before enable. Teach entry.
argument-hint: "<rule|check> ..."
---

# /seo-suite:teach - teach the suite

Arguments: $ARGUMENTS.

1. Read `skills/seo-suite/references/overview/playbook.md` and
   `skills/seo-suite/SKILL.md` start protocol item 4.
2. Rules: `python3 skills/seo-suite/scripts/teach.py rule add "<rule>" --quote "<the user's words>"`.
   A negative rule ("stop suggesting X", "never do X") takes structured
   `--deny <keywords>`; with neither `--deny` nor `--no-deny` the command
   exits 3 and asks - never guess the deny list.
3. Custom checks:
   `teach.py check new <name> --desc "..."` (the agent shapes the script),
   `teach.py check try <name> --url U1 --url U2 --url U3` (three pages,
   results shown to the user), `teach.py check enable <name> --quote "..."`.
   A check whose script changes after enable auto-disables until the user
   re-confirms.
4. Removal goes through `teach.py rule remove <id> --quote "..."`; rules.md
   keeps the trace.
5. The user's playbook applies to every downstream recommendation
   (briefs, plans, agendas, outreach) through `playbook.py context`.
