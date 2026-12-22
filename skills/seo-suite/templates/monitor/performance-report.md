<!--

Adapted from everyinfra/seo-skills (https://github.com/everyinfra/seo-skills) at commit c8395223017149886d3af1f6855005745abe1882,
Apache-2.0, Copyright 2026 EveryInfra. Lifted into the webfold skills package
(item 782); carried as the upstream's own text with the upstream NOTICE's
linked-only third-party policy preserved. See skills/seo-suite/NOTICE and
webfold THIRD-PARTY-NOTICES.md.

-->
# {答案式标题,例:"自然点击 +9% 但全靠品牌词:非品牌 -4%,两篇改版页贡献了全部非品牌增量——扩大改版批次前先看 AI 引荐是否在补量"}

_For: {决策人} · Date: {YYYY-MM-DD} · Market: {目标市场/语言} · Period: {本期起止 vs 上期} · Data pulled: {GSC/GA4+导出日期}_

> 多市场站点:逐市场各出一份本报告,不合并。逐市场各一组指标;AI 引用按引擎分列。市场差异规则见 references/overview/multilingual-workflow.md。

## The answer

{一段独立成立:三指标怎么动+Δ 归因到哪个切面(渠道/页面组/词组)+ 一个最值得做的动作 + 置信度。只读这段的人不会错。}

## Key numbers:Traffic Card(三指标+Δ)

| 指标 | 本期 | 上期 | Δ | Δ% | 口径 |
|---|---|---|---|---|---|
| 点击(GSC,非品牌) |  |  |  |  | 品牌正则入附录;点击不受[GSC 数据异常期](../../references/overview/facts.md#gsc-anomaly)的记录错误影响 |
| 点击(GSC,品牌) |  |  |  |  | 同上 |
| 自然会话(GA4) |  |  |  |  | 默认渠道组 |
| 展示(GSC) |  |  |  |  | 窗口含[GSC 数据异常期](../../references/overview/facts.md#gsc-anomaly)时不可比 |
| CTR |  |  |  |  | 点击÷展示(官方定义);同上受展示记录错误影响 |
| 平均排名 |  |  |  |  | 官方定义:站点最靠前那条结果的平均位置;新增靠后展示会让数字变大,变大≠变差,看分布;同上受记录错误影响 |
| 关键事件(organic) |  |  |  |  | 归因口径写明 |

YoY 对照:{本期 vs 去年同期,一句话——季节性判断}。

## Channel Breakdown(渠道分解)

| 渠道/切面 | 会话 | Δ% | 说明 |
|---|---|---|---|
| 自然搜索(全部引擎) |  |  | GA4 口径含非 Google |
| — 其中 Google(GSC 点击代理) |  |  | 与上行趋势应同向 |
| AI 助手引荐 |  |  | {自定义渠道组,来源正则入附录} |
| 引荐/直接 |  |  | 仅作对照,不归功 SEO |

## AI Referral Trend(AI 引荐趋势)

| 来源 | 本期会话 | 上期 | Δ% | 备注 |
|---|---|---|---|---|
| {ChatGPT/Claude/Perplexity/Gemini…} |  |  |  | {无 referrer 记直接,样本低估} |

口径注记:AI 概览和 AI 模式的点击计入 Search Console 效果报告的「网页」搜索类型,拆不出来([AI 功能文档](https://developers.google.com/search/docs/appearance/ai-features))。Google 另有「生成式 AI 效果报告」(已全球开放,[日期与帮助页](../../references/overview/facts.md#gsc-genai)),报点击、展示、CTR(点击 2026-12-01 起),维度是页面、国家、日期、设备,没有查询和排名;这些数同时计入总体效果报告,不能相加。效果报告的搜索类型筛选还区分文字网页搜索与多模态网页搜索(图片搜索、Google 镜头等,[帮助页](https://support.google.com/webmasters/answer/7576553);筛选上线日 2026-09-24 取自总控核对记录)。GA4 侧建自定义渠道组观测 AI 引荐。趋势同向即有效,数字绝对值只作内部跨期比较。

## Winners / Losers

| 类型 | 名称/页面组 | 指标变化 | 归因候选(仅相关) |
|---|---|---|---|
| Winner | {改版页/新页/词组} | {点击 +N} | {对应 {日期} 的改版/发布/内链动作} |
| Winner |  |  |  |
| Loser | {掉量页组} | {点击 -N} | {SERP 特性变化/decay/deploy?按 alert-playbook L3 起查} |
| Loser |  |  |  |

入选标准:|Δ| ≥ {} 会话且非单日抖动;归因候选一律标注"待验证",能定案的走 A/B 或前后对照。

## Key Explanations(归因注记)

- {GSC 点击 ≠ GA4 会话:定义差异,看同向不看相等(kpi-definitions.md)}
- {展示暴涨拉低 CTR ≠ 标题变差;新增长尾展示会稀释}
- {改版/发布与变化的对应是相关非因果,附验证计划}
- {数据窗口:{GSC 延迟/时区};展示、CTR、平均排名在[GSC 数据异常期](../../references/overview/facts.md#gsc-anomaly)里记录有误,点击不受影响,含这段时间的两期对比只比点击}

## Recommended Actions

1. {放大赢家:什么动作值得扩到 {} 页}
2. {止血输家:先查哪个,责任人与复查日}
3.

## 检查清单(出报告前逐项:检查什么 → 怎么查 → 通过/失败)

| # | 检查什么 | 怎么查 | 通过 / 失败 |
|---|---|---|---|
| 1 | 本期与上期窗口不含 GSC 异常期,或只比点击 | 对照[GSC 数据异常期](../../references/overview/facts.md#gsc-anomaly) | 通过:不含,或展示、CTR、排名类指标未跨期比较。失败:跨期比较了这三项 |
| 2 | 品牌/非品牌拆分可复现 | `python3 scripts/gsc_mining.py 本期.csv --brand '品牌正则' --json`(命中的查询不参与挖掘);品牌正则写进附录 | 通过:正则与上期相同。失败:正则变了未说明 |
| 3 | GSC 导出可程序化复核 | `python3 scripts/gsc_api.py query` 拉规范化 CSV(`gsc_api.py --help` 看参数) | 通过:CSV 数字与后台一致。失败:不一致 → 查聚合方式(按网站/按网页) |
| 4 | Winners/Losers 有门槛 | 数每行的 |Δ| 是否 ≥ 报告里写的会话阈值,且不是单日抖动 | 通过:都达标。失败:有单日尖峰入选 |
| 5 | AI 引荐口径 | GA4 自定义渠道组(正则入附录);有访问日志时 `python3 scripts/ai_referral_log.py access.log --bot-ua --classify`;`--attribution` 打印 GA4 渠道正则 | 通过:按引擎分列,无 referrer 的记「直接」并标低估。失败:合并成一个总数 |
| 6 | 归因候选标「待验证」 | 搜 Winners/Losers 表的归因列 | 通过:都有「待验证」或前后对照结果。失败:写成定论 |
| 7 | YoY 对照 | 本期 vs 去年同期,一句话 | 通过:有。失败:只比环比 |

## What could change this conclusion

- {数据缺口:GSC 近几天的数据是临时的,且匿名查询被省略;AI 引荐无 referrer 部分记直接}
- {仅相关非因果:winners 的归因候选未验证;定案方式:{前后对照窗口}}
- {样本局限:报告口径未覆盖 Discover/新闻(如有单独报告)}
- {继承假设:品牌/非品牌正则与上期一致(附录可查)}

## Method Notes

- 数据源与抓取时间:{GSC 导出+GA4+日期+时区}。每个指标写明:公式、筛选条件(国家/设备/搜索类型/品牌)、聚合方式、延迟。已知坑:{按网站与按网页聚合不同(平均排名按最靠前结果算);罕见查询被省略}。数字缺失写 [要追加: 数据源],禁编造。
- 符号:Δ% =(本期-上期)/上期;基准用本站历史与同期,不用行业平均(kpi-definitions.md 纪律)。
