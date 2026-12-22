<!--

Adapted from everyinfra/seo-skills (https://github.com/everyinfra/seo-skills) at commit c8395223017149886d3af1f6855005745abe1882,
Apache-2.0, Copyright 2026 EveryInfra. Lifted into the webfold skills package
(item 782); carried as the upstream's own text with the upstream NOTICE's
linked-only third-party policy preserved. See skills/seo-suite/NOTICE and
webfold THIRD-PARTY-NOTICES.md.

-->
# findings: indexability

2 项发现;文末 envelope-category-v1 注释行为机器回读数据(--resume 依赖,勿删)

| rule_id | severity | affected | title |
|---|---|---|---|
| canonical | WARN | 1/1 | canonical 缺失/异常 |
| robots | INFO | 1/1 | noindex/robots 屏蔽 |

## 明细

### canonical [WARN] 1/1 URL
- description: 命中 1/1 URL(100%);最常见表现: 缺失
- recommendation: canonical 改绝对 URL 并自指(指他页需先对比权重)
- affected_urls(1):
  - https://example.com

### robots [INFO] 1/1 URL
- description: 命中 1/1 URL(100%);最常见表现: //robots.txt 不可达
- recommendation: 检查 noindex/nosnippet 是否误设;按页面意图决定保留或移除
- affected_urls(1):
  - https://example.com

<!-- envelope-category-v1 {"name":"indexability","findings":[{"rule_id":"canonical","title":"canonical 缺失/异常","severity":"WARN","description":"命中 1/1 URL(100%);最常见表现: 缺失","recommendation":"canonical 改绝对 URL 并自指(指他页需先对比权重)","affected_urls":["https://example.com"],"affected":1},{"rule_id":"robots","title":"noindex/robots 屏蔽","severity":"INFO","description":"命中 1/1 URL(100%);最常见表现: //robots.txt 不可达","recommendation":"检查 noindex/nosnippet 是否误设;按页面意图决定保留或移除","affected_urls":["https://example.com"],"affected":1}]} -->
