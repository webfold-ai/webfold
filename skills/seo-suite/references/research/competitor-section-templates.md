<!--

Adapted from everyinfra/seo-skills (https://github.com/everyinfra/seo-skills) at commit c8395223017149886d3af1f6855005745abe1882,
Apache-2.0, Copyright 2026 EveryInfra. Lifted into the webfold skills package
(item 782); carried as the upstream's own text with the upstream NOTICE's
linked-only third-party policy preserved. See skills/seo-suite/NOTICE and
webfold THIRD-PARTY-NOTICES.md.

-->
# 对比页区块写作要求

## 用途与何时读

已经确定要做哪类竞品页（替代方案、盘点、我们 vs 竞品、竞品 vs 竞品），开始写具体区块时读。页面类型、整体结构和 hub 规划见 [competitor-page-patterns.md](competitor-page-patterns.md)；价格、功能等事实从哪里取见 [competitor-content-architecture.md](competitor-content-architecture.md)。本文只讲每个区块要写到什么程度。

## 所有区块的共同要求

- **事实取自数据源**：价格、功能状态、核对日期从竞品数据渲染，不在正文里手写。
- **可追溯**：关于对方的每个说法都能指向来源页；拿不准的写「待核实」，不上线。
- **先结论后理由**：每个区块开头一句话给判断，后面展开依据。
- **承认取舍**：写我们的优势时，同时写代价或不适合的场景。
- **标题用读者的问题**：例如「价格差在哪里」「迁移要多久」，不用营销口号。
- **措辞克制**：不写「完胜」「唯一」这类无法证实的比较性说法。

## 各区块

### 开头结论（TL;DR）

- 两三句话讲清：双方各自最强在哪，什么情况选对方，什么情况选我们。
- 必须包含「选对方更合适」的情形，否则读者不会信后面的内容。
- 只放后文有依据的结论，不在这里首次抛出新说法。

### 分维度比较

- 按读者决策时真正在意的维度分节，例如核心功能、协作、集成、安全合规、支持。
- 每节写清：对方怎么做、在什么场景好用、有什么限制；我们怎么做、代价是什么；最后一句给出选择建议。
- 用段落解释差异为什么重要，表格只负责汇总。

### 对比表

- 单元格写程度和条件（例如「支持，仅限付费档」），不只打勾打叉。
- 按类别分组，行数控制在读者能扫完的范围，细节放到正文。
- 对方没公开的写「未公开」，不要空着或写「无」。
- 使用评分或星级时，必须说明评分方法和评测人；说不清就不用评分。
- 表格下方写明核对日期和主要来源；用真正的表格元素，表头清楚，窄屏可横向滚动。

### 价格

- 同币种、同计费周期、同层级对齐比较，写清每档包含什么。
- 需要算总成本时，写明假设（人数、年付或月付、需要的附加项）和计算日期。
- 提到对方的额外收费，要链接到对方公开的价格说明。

### 服务与支持

- 列渠道、公开的响应承诺、文档和上手帮助；对方没公开的服务承诺不要推测。
- 对方支持质量的评价必须注明来源，最好链接到可公开访问的评价页。

### 谁适合谁

- 双方都写，写成具体场景（团队规模、工作方式、必须满足的要求），不写空泛的人群标签。
- 我们这一侧也要写「不适合」的情况。

### 迁移

- 写清哪些数据能直接迁、哪些需要重新配置、我们提供什么帮助。
- 工作量估计要写条件（数据量、团队规模），依据实测，不写没有依据的时长。

### 证据与用户评价

- 只用真实、已获客户同意公开的评价，写明身份和使用场景。
- 结果数字要有来源、时间范围和对比基线；没有就只描述变化，不给百分比。
- 不给自家产品添加自评性质的评分结构化数据，结构化数据只描述页面上可见且真实的内容。Google 的[评论摘要文档](https://developers.google.com/search/docs/appearance/structured-data/review-snippet)对 LocalBusiness 和 Organization 类型限定"只适用于收集他人评论的站点"，并另有"自我服务式评论"准则（核对 2026-10-21）。

### 常见问题（可选）

- 只收真实被问到的问题，答案与正文一致。
- 如需标记，FAQPage 只描述页面上可见的问答。Google 已不再展示 FAQ 富结果（[日期与来源](../overview/facts.md#rich-results)），不把它当作获取展示的手段，见 [geo-evidence.md](../content/geo-evidence.md)。

### 行动引导

- 与读者所处阶段匹配：对比阶段给试用或迁移咨询，不直接推购买。

## 发布前检查

- [ ] 每条关于对方的说法都有来源和核对日期
- [ ] 开头结论里写了「选对方更合适」的情形
- [ ] 表格没有空白格，未知写「未公开」
- [ ] 价格比较口径一致，假设已写明
- [ ] 评价真实、已获客户同意，数字有来源
- [ ] 结构化数据与可见内容一致

## 检查清单

| 检查什么 | 怎么查 | 通过/失败 |
|---|---|---|
| 开头结论含"选对方更合适"的情形 | 读 TL;DR | 有＝通过；无＝补 |
| 首段回答买家的真实提问 | `python3 scripts/question_align.py --gsc <GSC导出.csv> --page <页面URL> --fetch`（方法见 [question-alignment](../content/question-alignment.md)） | 页面标题与首段对上高展示查询的问法 |
| 句子短、术语一致 | `python3 scripts/ste_lint.py <正文.txt> --lang en` | 无 FAIL 项（规则见 [asd-ste100-web-writing](../content/asd-ste100-web-writing.md)） |
| 对比表无空格、价格口径一致 | 人工逐格读；每格有核对日期 | 空格为零；假设已写明 |
| 对方事实可追溯 | 抽 5 条关于对方的说法，打开来源 URL | 5 条都读到对应文字 |
| 评价真实、已获同意 | 查客户同意记录 | 无记录的评价不上线 |
| 结构化数据与可见内容一致 | `python3 scripts/schema_lint.py <页面URL>` | 无悬空引用、无占位符 |

## 来源

本文由 EveryInfra 自行编写，只保留要点，未复制原文。

- 思路参考：[coreyhaines31/marketingskills · skills/competitor-alternatives/references/templates.md](https://github.com/coreyhaines31/marketingskills/blob/v1.10.0/skills/competitor-alternatives/references/templates.md)（MIT）
- 一手资料：[撰写高质量评测](https://developers.google.com/search/docs/specialty/ecommerce/write-high-quality-reviews)、[结构化数据通用指南](https://developers.google.com/search/docs/appearance/structured-data/sd-policies)、[有用、可靠、以人为本的内容](https://developers.google.com/search/docs/fundamentals/creating-helpful-content)
