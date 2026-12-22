# Adapted from everyinfra/seo-skills (https://github.com/everyinfra/seo-skills) at commit c8395223017149886d3af1f6855005745abe1882,
# Apache-2.0, Copyright 2026 EveryInfra. Lifted into the webfold skills
# package (item 782). See skills/seo-suite/NOTICE and webfold
# THIRD-PARTY-NOTICES.md.
---
description: 例 1 第一屏:站点级任务先开局,读完产品后停下来问第 1 环,不先给建议
tags: [start, onboarding]
max_turns: 40
timeout_seconds: 900
allowed_tools: [Read, Glob, Grep, Skill, AskUserQuestion]
expected_outcome: 跑 onboard.py start,列出带出处的产品草稿和第 1 环 ≤4 个问题,用 AskUserQuestion 停下;没有方案和优先级
---

用 seo-suite 帮我做 https://example.com 的 SEO。
