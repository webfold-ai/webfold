<!--

Adapted from everyinfra/seo-skills (https://github.com/everyinfra/seo-skills) at commit c8395223017149886d3af1f6855005745abe1882,
Apache-2.0, Copyright 2026 EveryInfra. Lifted into the webfold skills package
(item 782); carried as the upstream's own text with the upstream NOTICE's
linked-only third-party policy preserved. See skills/seo-suite/NOTICE and
webfold THIRD-PARTY-NOTICES.md.

-->
# 竞品对照卡（SEO 视角）

## 用途与何时读

做竞品分析、准备对比页和替代方案页、或者要给内容团队一份统一的竞品事实时读。对照卡是**分析视图**：一张卡对应一个竞品，汇总对方怎么定位、在搜索里占了什么位置、强弱项和我们的差异点。

页面上实际展示的价格和功能，应来自竞品数据的单一事实源，见 [competitor-content-architecture.md](competitor-content-architecture.md)；对照卡里的结论再落到页面，见 [competitor-section-templates.md](competitor-section-templates.md) 和 [competitor-page-patterns.md](competitor-page-patterns.md)。

## 诚实原则

这些是硬要求，不满足的条目不能用于对外页面：

1. **每条事实有来源和核对日期。** 来源写到具体 URL（定价页、文档、更新日志、公开评价），日期写到天。
2. **标明证据类型**：对方自述、第三方评价、我们实测、推断。推断不能写成事实。
3. **价格和功能写清套餐、地区和版本**，对方没公开的写「未公开」，拿不准的写「待核实」，不要猜。
4. **承认对方的强项和它更适合的人群。** 只写对手缺点的对照卡，团队不会信，读者也不会信。
5. **弱项必须可核查**：来自公开评价、对方文档或可复现的实测；不引用截断或来源不明的评论。
6. **不贬损、不暗示。** 对外发布的比较性说法要真实、可证实；各地对比较广告有不同规定，对外使用前按所在市场的要求确认。

## 栏目

| 栏目 | 写什么 | 常见来源 |
|---|---|---|
| 基本信息 | 名称、官网、主要客户类型、定价模式 | 对方官网 |
| 自述定位 | 对方怎么介绍自己、反复强调哪几点 | 首页、定价页、广告落地页 |
| 搜索足迹 | 对方在哪些主题和查询上排在前列，主力页面类型，品牌词 SERP 上出现了哪些评价站和对比页 | Search Console 看不到对手数据，需用你自有或自选的工具（商业 SEO 工具需要你自己的账号），估算值要标注 |
| 强项 | 对方做得确实好的地方和证据 | 实测、公开评价、文档 |
| 弱项 | 有证据的限制和常见抱怨 | 公开评价、文档里的限制说明、实测 |
| 我们的差异点 | 我们更好的地方，以及能展示的证据（演示、数据、案例） | 我们的产品和客户资料 |
| 功能与价格对照 | 逐项对照，每格附来源和日期 | 双方官网、文档 |
| 用户常见顾虑 | 用户在两者之间犹豫时问什么，我们怎么如实回答 | 销售和客服记录、社区提问 |
| 适合谁 / 不适合谁 | 双方各自适合的场景 | 综合以上内容 |
| 内容机会 | 可以做的对比页、替代方案页，需要补的主题 | 搜索足迹和缺口分析 |

「用户常见顾虑」和「适合谁」两栏，是对比页 FAQ 和结论段最直接的素材。缺口怎么找见 [gap-analysis-frameworks.md](gap-analysis-frameworks.md)，定位怎么选见 [positioning-frameworks.md](positioning-frameworks.md)。

## 空白骨架

```markdown
## 竞品对照卡：竞品 A
核对日期：YYYY-MM-DD ｜ 维护人： ｜ 整体可信度：高 / 中 / 低

| 栏目 | 要点 | 来源 URL | 证据类型 | 核对日期 |
|---|---|---|---|---|
| 自述定位 |  |  |  |  |
| 搜索足迹 |  |  |  |  |
| 强项 |  |  |  |  |
| 弱项 |  |  |  |  |
| 我们的差异点 |  |  |  |  |
| 功能与价格 |  |  |  |  |
| 适合谁 / 不适合谁 |  |  |  |  |
| 内容机会 |  |  |  |  |
```

## 更新

- **触发更新**：对方改价、发布或下线功能、改定位；我们上线相关能力；对比页收到事实纠错。
- **定期复核**：周期由团队按竞品变化速度决定，复核时逐条更新核对日期。
- 过期或无法再核实的条目标记出来，移到历史记录，不直接删除。
- 对照卡更新后，同步检查引用这些事实的对外页面。

## 检查清单

| 检查什么 | 怎么查 | 通过/失败 |
|---|---|---|
| 每条事实有来源和日期 | 对照卡表格的"来源 URL""核对日期"两列 | 任一格空＝该条不得用于对外页面 |
| 价格和功能能重现 | 打开来源 URL；403 的页面用 search MCP 的 `read` | 读到对应文字＝保留；读不到＝写"待核实" |
| 历史价位 | 上面的 Wayback CDX 命令 | 快照月份能对上对方改价时间；对不上＝不写"多年没改价" |
| 弱项可核查 | 每条弱项附评价页 URL、对方文档或我们的实测步骤 | 无来源＝删 |
| 更新触发 | 对方改价、发布或下线功能、改定位 | 当天更新核对日期；引用这些事实的页面同步改 |
| 对外页措辞 | 读 [competitor-section-templates](competitor-section-templates.md) 发布前检查 | 无"完胜""唯一"等无法证实的说法 |

## 交付物

1. 每个主要竞品一张对照卡（按上面的骨架）。
2. 一张汇总表：各竞品的主要强项、弱项、我们的差异点和建议优先做的页面，格式可用 [competitor-analysis-output.md](../../templates/research/competitor-analysis-output.md)。
3. 待核实清单：还缺证据、不能对外使用的条目。

## 常见误区

- 把对方营销话术当成事实写进对照表。
- 价格截图没有日期，几个月后还在页面上用。
- 用「更强」「更好」这类结论，却没有对应的证据。
- 按销售话术写对照卡，把挖坑式提问、夸大对手缺点带进对外内容。

## 来源

本文由 EveryInfra 自行编写，只保留要点，未复制原文。

- 思路参考：[aaron-he-zhu/seo-geo-claude-skills · research/competitor-analysis/references/battlecard-template.md](https://github.com/aaron-he-zhu/seo-geo-claude-skills/blob/v9.9.12/research/competitor-analysis/references/battlecard-template.md)（Apache-2.0）
- 一手资料：[撰写高质量评测](https://developers.google.com/search/docs/specialty/ecommerce/write-high-quality-reviews)、[有用、可靠、以人为本的内容](https://developers.google.com/search/docs/fundamentals/creating-helpful-content)

## 竞品情报：五路采集、场景定价与变化检测（goose-skills 深读 2026-10-09b）

来源仓库 competitive-intel 与 research 两类共 10 余个技能，套路是「多路采集 → 归一化矩阵 → 分级变化检测 → 周期监控」，可整体移植到对照卡维护。

**五路采集面**（battlecard-generator）：① 站点与信息（首页 / 定价 / 关于；搜 `"we help" OR "the only" OR "unlike"` 抓自述定位）；② 评价挖掘（G2/Capterra；搜 `"switched from"` 找流失原因）；③ 广告与内容——对方的 vs / alternative 页就是它竞品词布局的直接证据，同时记录它对比页里**漏掉了哪些竞品**；④ 社区信号（Reddit / X 的抱怨与功能请求）；⑤ 定价深挖（模型 / 套餐 / 免费额 / 隐性成本）。landing-page-intel 补第六路：直接解析对方 HTML——title / meta / OG / canonical / JSON-LD / hreflang、CMS 与 A/B 测试栈、`display:none` 和注释里的未发布功能（选题信号）。company-current-gtm-analysis 的内容类型清单可直接当对照表的「内容形态」枚举：产品更新 / 对比页 / 教程 / 案例 / 思想领导 / 行业报告 / SEO 清单文，另记发布频率、作者多样性、漏斗覆盖（顶部 / 中部 / 底部）。

**卡片速览区**：先给 30 秒版（对方说什么 / 我们说什么 / 什么局面我们赢 / 什么局面我们输 / 开场一问），再进逐项对照；卡头标「最后更新日期 + 按数据新鲜度定的置信度」，与上文「整体可信度」一致。

**场景定价而非牌面价**（competitive-pricing-intel）：按典型 ICP 用量算各家月成本（如「10 人团队、5000 联系人」），比列表价诚实。包装策略六分类：好中差三档 / 用量计费 / 按席位 / 免费增值 / 反向试用 / 平台+增购。**变化检测分级**：价格升降=高、套餐增删与功能门档移动=中、计费模型切换=关键；历史价位可用 Wayback 快照核对：`curl -s "http://web.archive.org/cdx/search/cdx?url=对方域名/pricing&output=json&fl=timestamp,statuscode&collapse=timestamp:6&limit=100"` 列出每月快照（2026-10-21 实测可用；请求频率限制未核，批量前先小批试）。

**监控节奏**（competitor-monitoring-system）：每竞品一页 watchlist（博客 URL、G2/Capterra 主页、广告库页、创始人社媒）；周=内容+社区，双周=广告，月=评价与定价，季度=全量基线重跑。周报三段：关键变化 → 建议动作 → 逐竞品明细；「对方新发内容命中我方关键词」单列为 SEO 攻击警报。情报条目按九类归档（竞品动态 / 行业事件 / 趋势 / 监管 / 人事 / 技术 / 融资 / 痛点 / 内容机会）并标高 / 中 / 低相关，低相关默认丢弃——要信号不要音量；跨源去重时保留最丰富版本并注明「多源出现」（更高置信）。

**评价挖掘五透镜**（review-intelligence-digest）：带数字的证明点 > 过程性好评；痛点原话按出现次数列表，直接进文案与选题；异议按频次成表（异议 / 频次 / 原话 / 应对）；竞品评价里的「我们换成了 X」= 替代词内容素材；用户自发的品类词与对比词（"compared to X"）= 关键词素材。月更即可，评价变化慢。VoC 合成（voice-of-customer-synthesizer）：主题按频次 × 严重度排序，每主题带代表性原话、受影响客群、根因假设与环比趋势。

**边界**：定位陷阱、挖坑式提问、逐异议销售话术属内部工具，不进对外页面（同上文常见误区）；similarweb 级别的流量估算与职位信号只能标「估算 / 推断」，落卡时注明口径。
