<!--

Adapted from everyinfra/seo-skills (https://github.com/everyinfra/seo-skills) at commit c8395223017149886d3af1f6855005745abe1882,
Apache-2.0, Copyright 2026 EveryInfra. Lifted into the webfold skills package
(item 782); carried as the upstream's own text with the upstream NOTICE's
linked-only third-party policy preserved. See skills/seo-suite/NOTICE and
webfold THIRD-PARTY-NOTICES.md.

-->
# {答案式标题,例:"top3 份额 18%→24%:全部增量来自移动端商业调研词;桌面停滞,3 个词被 AIO 挤出首屏需改标题策略"}

_For: {决策人} · Date: {YYYY-MM-DD} · Market: {目标市场/语言} · Tracked keywords: {N} · Period: {本期 vs 上期} · Data pulled: {排名工具+日期}_

> 多市场站点:逐市场各出一份本报告,不合并。排名按市场×引擎分列:俄/土含 Yandex、韩含 Naver、日含 Bing。市场差异规则见 references/overview/multilingual-workflow.md。

## The answer

{一段独立成立:整体怎么动(桶分布)+ 增量/损失集中在哪个切面(设备/市场/词组)+ 对应动作 + 置信度。只读这段的人不会错。}

## Key numbers

| 指标 | 数值 | 对比/阈值 |
|---|---|---|
| 追踪词数 | {} | |
| 进入 top10 / top3 | {} / {} | 上期 {} / {} |
| 桶分布变化 | {top3 +n,11-20 -n} | 见下表 |
| 首页词中 SERP 有 AI 概览的 | {} | 点击可能被分流的面(时点观测,不等于点击损失) |
| Winners / Losers(阈值内) | {} / {} | Δ≥{} 位 |

## Rank Distribution(排名分布桶)

| 桶 | 本期 | 上期 | Δ | 携带流量估算 | 说明 |
|---|---|---|---|---|---|
| Top 1–3 |  |  |  |  | CTR 主力 |
| 4–10 |  |  |  |  | 次级 CTR |
| 11–20 |  |  |  |  | quick-win 池 |
| 21–50 |  |  |  |  | 观察池 |
| 51+ / 掉出 |  |  |  |  | 不计入主动优化 |

## Device Split(移动/桌面分列)

| 桶 | 移动 | 桌面 | 差异注记 |
|---|---|---|---|
| Top 1–3 |  |  | {差异>{} 位的词单列} |
| 4–10 |  |  |  |
| 11–20 |  |  |  |

移动桌面差异大的词(≥{} 位):{词+两位排名}——移动可用性/页面体验优先复查。

## Market / Engine Split(市场分列)

| 市场×引擎 | 追踪词 | top10 占比 | Δ | 注记 |
|---|---|---|---|---|
| {市场}×Google |  |  |  |  |
| {市场}×{Yandex/Naver/Bing} |  |  |  | {引擎特有因素一行} |

## Movements(词级 movements)

只列 |Δ|≥{} 位或商业价值高的词;Note 一栏写归因候选(相关非因果,标注待验证)。

| Keyword | 引擎/设备 | Previous | Current | Change | 量级 | Note |
|---|---|---|---|---|---|---|
|  |  |  |  | {+n/-n} | {} | {AIO 出现/竞品位移/改版对应/decay} |
|  |  |  |  |  |  |  |

**Winners**:{} {词+升幅+归因候选}
**Losers**:{} {词+降幅+按 alert-playbook L3 起查的入口}

## Recommended Actions

1. {quick-win 批次:11-20 且量级≥{} 的 {} 词,对应页面组}
2. {losers 止血:先查 {},复查日 {YYYY-MM-DD}}
3.

## 检查清单(出报告前逐项:检查什么 → 怎么查 → 通过/失败)

| # | 检查什么 | 怎么查 | 通过 / 失败 |
|---|---|---|---|
| 1 | 两期排名来自同一工具、同一设置 | 记录工具、地域、语言、设备、抓取时点 | 通过:两期设置相同。失败:换了设置 → 不比较 |
| 2 | 排名与 GSC 同向 | `python3 scripts/gsc_api.py query` 拉规范化 CSV(`--help` 看参数),或网页导出;`python3 scripts/gsc_mining.py cur.csv prev.csv --decay --json` 看衰退词 | 通过:Winners 的点击同向上升、Losers 的点击同向下降。失败:排名升而点击不动 → 查 SERP 特性与 CTR |
| 3 | quick-win 池 | `python3 scripts/gsc_mining.py queries.csv --json` 的 striking distance 节(排名 5–20、展示 ≥20,本套件口径) | 通过:清单里的词能对应到页面组。失败:对不上页面 |
| 4 | 桶数相加等于追踪词数 | 数五个桶 | 通过:总和=追踪词数。失败:有词漏桶或重复 |
| 5 | 单周抖动不当信号 | 只列 |Δ|≥{} 位且连续两期同向的词,或商业价值高的词 | 通过:Movements 表符合规则。失败:单周尖峰入选 |
| 6 | 本地业务另行处理 | 本地网格排名用 `python3 scripts/grid_rank.py --help` 看参数,口径见 local-grid-ranking.md | 通过:不混入本表。失败:混入 |

## What could change this conclusion

- {数据缺口:排名工具为采样(地域/个性化/时点),与真实用户位置可差 ±;不同工具不可比}
- {仅相关非因果:升幅与 {} 同期发生非证明;定案:GSC 同词 CTR/点击同向确认(窗口含[GSC 数据异常期](../../references/overview/facts.md#gsc-anomaly)时 CTR 不可信,只看点击)}
- {样本局限:追踪集 {} 词,长尾未覆盖;AIO 出现为时点观测}
- {继承假设:桶界与 winner/loser 阈值沿用 {日期} 校准}

## Method Notes

- 数据源与抓取时间:{排名工具+抓取时点+地域/设备设置}。已知坑:{GSC 平均排名是站点最靠前那条结果的平均位置([官方定义](https://support.google.com/webmasters/answer/7576553)),新增靠后的展示会让数字变大,不等于排名下降;位置随个性化波动,单周抖动不作信号(本套件口径)}。数字缺失写 [要追加: 数据源],禁编造。
- 符号:Change 正=上升;量级=工具估算月搜索;AIO=AI 概览。本地业务另用 local-grid-ranking.md 的网格口径,不入本表。
