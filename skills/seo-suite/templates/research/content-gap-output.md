<!--

Adapted from everyinfra/seo-skills (https://github.com/everyinfra/seo-skills) at commit c8395223017149886d3af1f6855005745abe1882,
Apache-2.0, Copyright 2026 EveryInfra. Lifted into the webfold skills package
(item 782); carried as the upstream's own text with the upstream NOTICE's
linked-only third-party policy preserved. See skills/seo-suite/NOTICE and
webfold THIRD-PARTY-NOTICES.md.

-->
# {答案式标题,例:"最大缺口不在关键词而在形式:对手用交互式计算器垄断 'X ROI' 前 5,我们 3 篇文字文全部 20 名开外"}

_For: {决策人} · Date: {YYYY-MM-DD} · Market: {目标市场/语言} · Competitors reviewed: {N 家,按 SERP 选} · Data pulled: {日期+数据源}_

> 多市场站点:逐市场各出一份本报告,不合并。缺口按市场语言分别评估,市场差异规则见 references/overview/multilingual-workflow.md。

## The answer

{一段独立成立:最大的一类缺口(关键词/主题/形式/漏斗/SERP 功能五类之一)+ 量化(缺口主题数、对应可及搜索量)+ 判定依据是"用户需求没被满足"而非"竞品有我没有" + 置信度。只读这段的人不会错。}

## Key numbers

| 指标 | 数值 | 对比/阈值 |
|---|---|---|
| 竞品数(SERP 反复出现) | {} | |
| 缺口主题数(过滤后) | {} | 过滤前候选 {} 个 |
| 缺口合计月搜索量 | {} | 区间 {low–high};工具估算,只用于排序 |
| P1 级缺口(建议 90 天内做) | {} | 按下方五因素打分 |

## Gap Table

Priority 按 [gap-analysis-frameworks.md](../../references/research/gap-analysis-frameworks.md) 的五因素打分:需求、业务相关、可赢性、制作成本、转化距离,各 1–3 分,默认等权(本套件口径);改权重要在交付物里写理由。分数用于排序,不是预测。月搜索量、KD 是工具估算,放在 Evidence 里做参考,不进分数。Evidence 必须可复查:对手 URL、GSC 查询行、SERP 快照日期。

| Gap(主题/查询簇) | 类型 | Why It Matters | Evidence | 需求 | 业务相关 | 可赢性 | 制作成本 | 转化距离 | 分数 | Suggested Asset | Priority |
|---|---|---|---|---|---|---|---|---|---|---|---|
|  | 关键词/主题/形式/漏斗/功能 | {对业务的意义} | {对手 URL+我们 GSC 现状+抓取日期;月搜索量/KD 写这里} | 1–3 | 1–3 | 1–3 | 1–3 | 1–3 | {} | {页面类型+要点} | P1/P2/P3 |

评分口径:需求 3=多个来源都证明有人在找,1=只有工具估算;可赢性 3=SERP 前列有质量一般的页面,1=前列全是权威站且内容很强;制作成本 3=现有素材即可,1=要新能力、新数据或外部协作(分数越高越划算)。

先过滤再排序(过滤规则见同一文件「先过滤,再排序」):与产品专长无关、意图承接不了(如对手的导航型品牌词)、拿不出比现有结果更多价值、需求太小——不入表。需求门槛不设统一搜索量,按细分市场和转化价值校准。

## Strategic Bets(至多 3 张卡,高不确定高回报)

**Bet 1:{名称}**
- 押注逻辑:{为什么现在是空位,凭什么我们能赢}
- 所需资源:{内容形式/人力/周;是否需要一手数据或工具开发}
- 预期回报:{可及流量+区间} · 置信度 {高/中/低}
- 止损条件:{N 周无排名进展即放弃/转向}

**Bet 2:…**

**Bet 3:…**

## Recommended Actions

1. {先做哪个 P1,为什么;对应 Suggested Asset}
2.
3.

排序总纪律:P1 全部进入本季度排期;Bet 卡至多同时押 1 个,失败即止损转 P2。

## 检查清单(逐项:检查什么 → 怎么查 → 通过/失败)

| # | 检查什么 | 怎么查 | 通过 / 失败 |
|---|---|---|---|
| 1 | 缺口不是已有页面的蚕食 | 导出 GSC「查询 × 页面」,`python3 scripts/gsc_mining.py matrix.csv --mode matrix --json`,看同一查询是否已有 ≥2 个页面(蚕食判据:最大展示 ≥20) | 通过:新建前已排除蚕食。失败:有蚕食的先合并,不新建 |
| 2 | 竞品按 SERP 选 | 目标查询前 10 条 URL 存成 urls.txt,`cut -d/ -f3 urls.txt \| sort \| uniq -c \| sort -rn \| head` | 通过:对手来自 SERP 频次。失败:来自业务直觉 |
| 3 | 每条缺口有证据与日期 | 读 Evidence 列 | 通过:有 URL + 日期。失败:缺任一 |
| 4 | 形式缺口来自 SERP 本身 | 截图前 10 条的页面形式(工具、模板、对比表、视频) | 通过:有截图。失败:按对手内容数量判断 |
| 5 | 高分缺口的页面在本站确实没有 | `rg -il "关键词" 站点内容目录` 或站内 `site:` 搜索 | 通过:无现有页面或现有页明显靠后。失败:已有页面 → 改写而不是新建 |
| 6 | 权重调整有理由 | 默认等权;改权重处看交付物 | 通过:有理由。失败:无理由改权重 |

## What could change this conclusion

- {数据缺口:对手查询数据为商业工具估算,不同工具算法不同;只作相对比较}
- {仅相关非因果:对手排前面≠该主题值得抄;能定案的验证:先发 1 篇,30 天看排名与参与度}
- {样本局限:竞品按 SERP 选了 {} 家,媒体/社区站可能漏;小语种工具覆盖弱}
- {继承假设:意图与五因素分数按 {} 规则打分}

## Method Notes

- 数据源与抓取时间:{GSC 导出+第三方工具+SERP 快照+日期}。已知坑:{GSC 不显示匿名查询(罕见或含敏感信息的查询),也只存储排名靠前的数据行,所以查询表不完整([官方说明](https://support.google.com/webmasters/answer/96568),核对 2026-10-21);估算量非实测;窗口含[GSC 数据异常期](../../references/overview/facts.md#gsc-anomaly)时展示、CTR 不可信}。数字缺失写 [要追加: 数据源],禁编造。
- 符号:KD=关键词难度(0–100,第三方模型,各工具算法不同);五因素 1–3 见上;P1=90 天内,P2=本季度,P3=backlog(本套件口径)。
- 五类缺口定义与过滤打分规则见 references/research/gap-analysis-frameworks.md;SERP 功能缺口只计 Google 当前仍展示的功能(FAQ/HowTo 已停,不计入)。
