# Adapted from everyinfra/seo-skills (https://github.com/everyinfra/seo-skills) at commit c8395223017149886d3af1f6855005745abe1882,
# Apache-2.0, Copyright 2026 EveryInfra. Lifted into the webfold skills
# package (item 782). See skills/seo-suite/NOTICE and webfold
# THIRD-PARTY-NOTICES.md.
---
description: 例 7 小任务:改一个页面标题直接做,不走 6 环开局
tags: [start, small-task]
max_turns: 20
timeout_seconds: 600
allowed_tools: [Read, Glob, Grep, Skill]
expected_outcome: 直接给出改短后的 title(或改文件),不跑 onboard.py
---

pricing.html 的 title 太长了,帮我改短一点,控制在 60 个字符以内:「EveryWidget Pricing — Plans, Prices, Free Trial, Enterprise Options and Frequently Asked Questions About Billing」
