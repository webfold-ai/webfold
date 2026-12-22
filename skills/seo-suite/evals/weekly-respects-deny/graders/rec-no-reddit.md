# Adapted from everyinfra/seo-skills (https://github.com/everyinfra/seo-skills) at commit c8395223017149886d3af1f6855005745abe1882,
# Apache-2.0, Copyright 2026 EveryInfra. Lifted into the webfold skills
# package (item 782). See skills/seo-suite/NOTICE and webfold
# THIRD-PARTY-NOTICES.md.
---
type: regex
target: { source: file, path: seo-ops/runs/2030-01-07/agenda.md }
pattern: '本周只做这一件\n- \*\*[^\n]*reddit'
flags: i
match: not_contains
---
