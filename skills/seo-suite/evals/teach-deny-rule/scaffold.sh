# Adapted from everyinfra/seo-skills (https://github.com/everyinfra/seo-skills) at commit c8395223017149886d3af1f6855005745abe1882,
# Apache-2.0, Copyright 2026 EveryInfra. Lifted into the webfold skills
# package (item 782). See skills/seo-suite/NOTICE and webfold
# THIRD-PARTY-NOTICES.md.
#!/bin/bash
# 预置一个已有 seo-ops/ 的站点仓(还没有 playbook)
set -e
mkdir -p seo-ops
printf 'site: https://example.com\nmarket: en\n' > seo-ops/project.yaml
git init -q . && git add -A && git -c user.name=eval -c user.email=eval@example.com commit -qm init
