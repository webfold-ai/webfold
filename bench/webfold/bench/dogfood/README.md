# webfold dogfood

User-experience records of running `webfold` against real-world fetch
workloads. Each dated subdirectory is one dogfood session: the record
itself, the integrity / review notes, and any fetch scripts that came
out of it.

**Why this lives here.** A dogfood record is a *behaviour* finding
about `webfold` (per-command bytes, ms, gap, fallback), not about the
caller's product. It belongs in the tool repo, alongside the
benchmarks. The originating research (regulatory knowledge base,
competitor analysis, customer fact-finding) keeps its own copy of the
*content* it pulled with webfold — the dogfood *record* is the tool
team's evidence.

**Structure per session.**

```text
<date>-<slug>/
  dogfood-webfold.md            # cleaned-up dogfood record (entry point)
  dogfood-raw-part{1,2}.md      # raw, unedited record from the session
  integrity-notes.md            # per-URL integrity check (body hash vs
                                # server, quote fidelity, license)
  codex-review.md, responses.md # adversarial review + responses
  review-independent.md         # independent reviewer
  codex-failure.txt             # failure log (if any)
  bench/scripts/                      # the wf-fetch*.sh that drove webfold
```

**Sessions.**

- `2026-10-07-voip-regulatory/` — TasCloud VoIP regulatory research.
  91 sources, 5.4 MB. Ranked gap list drove the webfold issues logged
  in `bench/docs/ACQUISITION-ISSUES.md`.
