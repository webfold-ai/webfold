<!--

Adapted from everyinfra/seo-skills (https://github.com/everyinfra/seo-skills) at commit c8395223017149886d3af1f6855005745abe1882,
Apache-2.0, Copyright 2026 EveryInfra. Lifted into the webfold skills package
(item 782); carried as the upstream's own text with the upstream NOTICE's
linked-only third-party policy preserved. See skills/seo-suite/NOTICE and
webfold THIRD-PARTY-NOTICES.md.

-->
# 深度研究写作协议(deep-research writing protocol)

> 建立于 2026-10-11;复核于 2026-10-21(首轮 2026-10-18):逐条打开来源核对,没有一手来源的数字已删除或改标「本套件口径」;脚本参数对照 `--help` 和源码。
> 定位:把"多轮检索+深度思考 → 别处没有、可以核对的内容"写成 **agent 可执行的写作协议**——检索轮次、信息增益自检、引用纪律、反例与不确定性标注、答案前置,每条都可机检或可人工核验。
> 证据约束:本文件的数字与收益说法受 [geo-evidence.md](geo-evidence.md) 约束(冲突时以它为准)。**本文所有阈值都是本套件口径,没有用站点数据校准过**;校准方法见文末。
> 与既有文件的去重边界:单段可引性形态与 E-E-A-T 构件=[quotable-content-examples.md](quotable-content-examples.md);信息增益门槛的一句话版=[content-strategy-framework.md](../research/content-strategy-framework.md);施工简报=[content-brief.md](../../templates/content/content-brief.md);时效热点路线=[trend-jack-playbook.md](../../templates/content/trend-jack-playbook.md)(本协议做深度层,趋势协议做时效层);句子怎么写=[asd-ste100-web-writing.md](asd-ste100-web-writing.md)。本文件只写"研究过程怎么跑"。

## The answer

本协议要写出**别处没有、读者可以核对**的内容。依据是 Google 的公开建议:生成式 AI 功能指南建议提供独特视角和「非同质化内容」(non-commodity content),不要只复述别人已经说过、或生成式 AI 很容易写出的东西([AI 功能优化指南](https://developers.google.com/search/docs/fundamentals/ai-optimization-guide));有用内容自查问内容是否提供原创信息、报道、研究或分析,借用他人来源时是否增加实质价值([有用内容](https://developers.google.com/search/docs/fundamentals/creating-helpful-content))。过程固定五轮检索(本套件设计,总计 8–10 次检索封顶):R1 共识层测绘 → R2 缺口与信源溯源 → R3 数据与引语核实 → R4 反例与边界 → R5 交付前自检。写前先列共识层,只写缺口;每个断言带具名来源和日期;核心结论配反例或不确定性标注;答案放在首段。本协议不承诺 AI 引用:GEO 论文报告的写法增益没有在 C-SEO Bench 的更广设置里重现(见第四节)。

## 一、适用范围与触发条件

- **走本协议**:原创数据首发、行业分析、术语与定义页、建造记录等深度页;问题答案在现有来源里不完整或互相矛盾;竞品页大多复述同一套说法。
- **不走本协议**:有现成施工图的常规页(走 content-brief);热点时效页(走 trend-jack-playbook,其 Analysis 型的写后自检借用本协议第三、四节);纯翻译或本地化变体(走 multilingual-workflow.md 第六节,独家层不能靠翻译得到)。
- **触发门槛**(本套件口径):预计投入 ≥1 个完整写作单元;能拿到 ≥3 个竞品页面正文(信息增益自检的分母,也是 `content_score.py` 评分的下限);目标查询集 ≥5 条(从 prompt-bank 取)。

## 二、检索轮次设计(本套件设计;每轮"输入→动作→产出→停轮条件")

### R1 共识层测绘(2–3 次检索)

- 输入:目标查询集(prompt-bank 按漏斗阶段取 5 条以上)+ 市场语言。
- 动作:①SERP 前 10 逐页抽取断言;②在几个 AI 引擎上对同一查询采样回答(citation_panel 的 prompt 库口径),记谁被引用、引了什么;③两边都出现的说法归入共识层。
- 产出:**共识清单** + **共识信源表**(被引域名 → 被引内容类型:数据、定义、引语)。
- 停轮:共识清单连续 1 轮无新增;或第 3 次检索仍只有共识、没有新角度。

### R2 缺口与信源溯源(2–3 次检索)

- 输入:R1 共识清单。
- 动作:①逐条找原始出处——被反复转述的数字和原话,引用时写一手来源;②找共识没覆盖的子问题(用户真问、没人答好的);③标出数据已过时的共识。
- 产出:**缺口清单**(共识没答、答错、过时的点)+ **一手源清单**(每个缺口对应的原始出处)。
- 停轮:连续 1 轮无新缺口。缺口少于 3 个时降级:没有缺口就没有信息增益,退回选题重议。

### R3 数据与引语核实(1–2 次检索)

- 输入:缺口清单 + 一手源清单。
- 动作:①每个要用的数字溯源到一手,备齐来源、时间、样本、方法,缺一项就不用,或降级为估算值并标注;②引语找原始出处与日期;③公开来源没有缺口数据时,决定是否自算;自算数据写清"由什么数据、用什么方法、截至哪天"。
- 产出:**事实卡**(每个断言:值 + 口径 + 一手 URL + 取数日期)+ 待自算数据清单。
- 停轮:事实卡覆盖全部缺口断言;核实不了的断言移入"不确定性标注"池,不留悬空断言。

### R4 反例与边界(1–2 次检索)

- 输入:草稿断言列表(先写 The answer 骨架与断言,再检索反例)。
- 动作:①搜反例、批评、失败案例和适用边界(主题 + "不适用""失败""批评");②对每条核心断言问"什么条件下不成立";③找不到反例时,记下检索了什么。
- 产出:**反例清单**(每 3–5 个断言至少配 1 条)+ 置信度标尺行(高/中/低 + 一句依据)。
- 停轮:每条核心断言都有反例检查记录。

### R5 交付前自检(0 次检索)

- 动作:跑第三节信息增益自检、第四节引用纪律、第七节代理指标清单;人工逐条打勾。
- 通过线(本套件口径):IGS 近似值 ≥0.5;断言型净新句段 ≥5 条;每个断言都有具名来源和日期;首段三查通过。

**总检索次数 8–10 次封顶**:深度思考发生在轮间(写共识清单、缺口清单时),不在无限检索里。到上限仍有关键缺口,把该缺口标 [要追加: 数据源] 后发布,或缩小范围;不带悬空断言上线。

## 三、信息增益自检

**概念出处**:Google 专利 [US11354342B2](https://patents.google.com/patent/US11354342B2/en)「Contextual estimation of link information gain」(2018-10-18 申请,2022-06-07 授权)描述了一种信息增益分数:对用户已经看过的文档,估计一篇新文档还能多提供多少信息;做法是把文档内容或其向量表示输入机器学习模型打分。**这是专利描述,不代表 Google 搜索在用。** 专利的分数相对于"这个用户已经看过的文档";本节按前 10 名竞品文集算的近似值是另一回事,只借用了思路。

**IGS 近似(本套件口径,embedding 不可用时的 stdlib 算法)**

- **净新句段**:草稿按段落、列表项、定义块切分;每段与前 10 名竞品文集做 n-gram 重叠(拉丁字母 3-gram;中日泰等无空格文字先分词再取 bigram);重叠率 <50% 的句段计为净新句段。
- **IGS 近似值** = 净新句段字数 / 全文字数。起步阈值 0.5,没有外部研究支持;低于阈值说明本页大多在复述共识,回到 R2 补缺口或放弃发布。
- **独家观点**:净新句段里的**断言型**句段(有主体,并有可核对的锚点:数字、日期、具名引语、可复算的方法)。起步要求 ≥5 条;不为凑数把定义改写成"观点"。
- **四源对照**(每条独家观点标一个来源类型):反共识(要有证据)/ 时效(比竞品和模型训练截止更新的数据)/ 一线从业者原话 / 专有数据(自有调查、内部基准)。
- **机检路径**:`python3 scripts/content_score.py --draft draft.md --competitors c1.md,c2.md,c3.md --facts facts.txt --json` 看术语和事实覆盖:竞品都有、草稿没有的是缺口;草稿有、竞品都没有的是净新候选,人工确认不是注水。分词沿用 `text_metrics.py`、`keyword_variants.py` 的口径。embedding 可用时替换重叠算法,阈值重新校准。
- **诚实边界**:词重叠是召回优先的近似。净新不等于有价值(可能只是换了说法的旧共识),所以独家观点必须再过断言型锚点检查。

## 四、引用纪律

1. **引语格式**:[姓名]([职务],[机构])在 [日期] 的 [出处] 指出……;引语必须能点开原始出处,不能编造(与 quotable-content-examples.md 引语规则一致)。
2. **具名引语和带口径的数字是写法要求,不是收益承诺。** GEO 论文(Aggarwal 等,KDD 2024)在 GEO-bench 上用 gpt-3.5-turbo 生成答案(全部实验只用这一个模型),"引用来源""加引语""加统计数字"三种改写让位置加权词数相对提升 30–40%,主观印象指标提升 15–30%([arXiv 2311.09735](https://arxiv.org/abs/2311.09735))。C-SEO Bench(Puerto 等)在问答和商品推荐两类任务、各三个领域、多方同时采用的设置里发现,多数对话式 SEO 方法基本无效,还常常有负作用;提升来源在模型上下文里排序的传统 SEO 更有效;采用者越多,收益越小([arXiv 2506.11097](https://arxiv.org/abs/2506.11097))。两说并记,以 geo-evidence.md 第三节为准。
3. **不只复述来源。** 有用内容自查问:借用他人来源时,有没有增加实质价值和原创性(见 The answer 的链接)。写法(本套件口径):先给对方的数字和出处,再给我们的口径修正、基准对照或更新数据。
4. **外链指向一手来源**,方便读者核对。有用内容文档把清楚的来源列为让人信任的表现之一。不为多一条外链而稀释正文。
5. **数字四件套**:每个数字同句或紧邻处给出来源、时间、样本、方法;测量值和估算值分开标;自算数据写"由 {数据} 自算,截至 {日期}"。
6. **引用 ≥5 条时文末列 References**;正文内联优先(quotable-content-examples.md 的 E-E-A-T 构件口径)。

## 五、反例与不确定性标注(本套件口径)

- **反例块**:每 3–5 个断言至少配 1 条,格式:"例外:{在什么条件下,上述不成立},证据:{出处}"。
- **找不到反例时**:写"未找到反例(检索了 {查询 × N},截至 {日期})——这是证据边界,不是确定性证明"。不写就等于假装确定。
- **不确定性标尺**:核心结论逐条标 高/中/低 + 一句依据(高=多个一手来源且可复算;中=单个一手来源或多个二手来源;低=推断或样本小)。
- **翻案信号段(What could change this conclusion)**:至少 3 条,每条写"出现什么信号时本结论失效";由 R4 的反例检索直接生成,不是发布前补写的装饰。

## 六、答案前置

- **The answer 块**(50–100 词,本套件口径)放在导语后:结论 + 核心数字 + 一句话方法。
- 首段先给答案,是为了读者:Google 要求内容写得好、容易读;同时说明不需要为生成式 AI 搜索专门改写(AI 功能优化指南)。有第三方观察称 AI 引用偏向页面前部,数字和局限见 [geo-evidence-bank.md](geo-evidence-bank.md);这些是相关性观察,不是引擎规则。
- **直答句自足**:单独摘出后仍成立(主体 + 数字 + 截至日期都在句内),不写"上文提到的数字"这类依赖上下文的句子。
- **首段三查**(前 100 词):首句点名主题;含事实锚点;先答案后展开——与 content-brief.md 4.3 节同口径。

## 七、可测的代理指标(本套件口径)

深度本身不可测。下表列的是能检查的代理指标,不是引擎的评分项:

| 维度 | 代理指标 | 怎么查 |
|---|---|---|
| 信息增益 | IGS 近似 ≥0.5、断言型净新句段 ≥5 | `content_score.py --draft --competitors --facts` 的覆盖补集 + 人工计数(第三节) |
| 证据密度 | 数字同句带来源 | `market_lint.py --market XX page.txt` 的「有源数字密度」:数字 ≥5 处且有源 <30% 判 FAIL |
| 数字质量 | 每个数字有四件套 | 人工逐条核对事实卡 |
| 具名引语 | 姓名 + 职务 + 日期 + 出处 | 人工点开出处核对 |
| 问答结构 | H2 用问句,紧邻直答 | `market_lint.py` 的「H2 疑问式占比」(需要 HTML 输入):H2 ≥4 个且没有问句判 FAIL |
| 反例与不确定性 | 反例块 + 置信度标尺 + 翻案信号段 | 对照 R4 产出,人工核对 |
| 答案前置 | The answer 块 + 首段三查 | `content_score.py` 的 `upfront_intent` 维度 |

## 八、写作与质量门(draft → 自检 → 人审 → 发布闸)

1. **Draft**:按 R1–R4 产出直写(共识清单是对照层素材,缺口清单是正文骨架);先写 The answer 再写正文。句子写法按 asd-ste100-web-writing.md。
2. **自检(R5)**:第三节 IGS 与观点计数;第四节引用纪律;第七节代理指标;`python3 scripts/content_score.py --draft draft.md --competitors c1.md,c2.md,c3.md --keyword 主词`:脚本把建议目标定为 min(max(竞品均值 + 15, 70), 85),竞品少于 3 个不评分;`python3 scripts/market_lint.py --market XX draft.md`(市场单位与语域)。
3. **人审**(本套件口径):机检达标后,由不参与写作的人审;人审重点是独家观点是否真的独家(机检判断不了价值)、引语是否断章取义、反例是否被弱化。
4. **发布闸**:[pre-publish-checklist.md](../../templates/content/pre-publish-checklist.md) 全过;YMYL 话题必须人审,作者资历可见。

## 九、发布后运营

- **引用会很快衰减(两个第三方数字,定义不同,并记)**:
  - Profound 厂商研究:2025-09-08 至 2026-09-08,88.3 万个页面、7 个 AI 引擎;页面达到引用份额峰值后,中位 11 天跌到峰值一半;从首次被引到跌到峰值一半,中位 42 天;78% 的页面在峰值后两周内减半。该研究的结论是 AI 搜索里的权威会过期,而不是累积([Profound](https://www.tryprofound.com/blog/the-half-life-of-an-ai-citation-is-11-days))。
  - SSRN 预印本(Sangra,2026-08-20,汇总多家厂商数据集):中位半衰期 4.5 周;ChatGPT 3.4 周,Perplexity 5.8 周([SSRN 7344201](https://papers.ssrn.com/sol3/papers.cfm?abstract_id=7344201))。
- **节奏(本套件口径)**:发布时记基线(目标问题 5–10 条进 citation_panel 采样)→ 14 天复测(四行报告:Baseline / Change / Re-measure / Result)→ 之后按衰退信号刷新,判据用 [content-decay-signals.md](content-decay-signals.md) 的公式(上期点击 ≥10 且降幅 ≤ −25%),执行接 [content-refresh-playbook.md](content-refresh-playbook.md)。
- **日期**:`dateModified` 和 `lastmod` 只在内容实质修改时更新;Google 的相关说法见 content-decay-signals.md「更新之后」一节。

## 十、与套件接线

| 环节 | 用什么 |
|---|---|
| R1 引擎采样提示词 | [prompt-bank.md](../../templates/research/prompt-bank.md) + `citation_panel.py record --engine E --file run.csv --answer-file answers.csv` |
| R1–R2 SERP 与竞品 | 现场检索 + `content_score.py --facts` |
| R5 机检 | `content_score.py`、`text_metrics.py`、`keyword_variants.py`、`market_lint.py`、`quality_rater.py`、`ste_lint.py` |
| 发布闸 | pre-publish-checklist.md |
| 发布后运营 | `citation_panel.py diff`、`citation_panel.py decay`、`citation_panel.py score` + `monitor.py` 基线复测 |
| 证据约束 | geo-evidence.md(冲突时优先)+ [brand-records.md](brand-records.md)(品牌数字要能在 brand.yaml 找到) |
| 时效互补 | trend-jack-playbook.md(热点决策与 48h 管线;其 Analysis 型复用本协议第三、四节) |

## 检查清单

1. **共识清单已存档** → 查 evidence/ 目录下的共识清单文件 → 通过:有清单、日期和检索记录;失败:没有存档(下次刷新无法判断共识是否变了)。
2. **缺口 ≥3 个** → 数 R2 缺口清单 → 通过:≥3;失败:不足 3 个仍按本协议写。
3. **每个数字有四件套** → 逐条核对事实卡 → 通过:来源、时间、样本、方法齐全,或已标估算;失败:有悬空数字。
4. **IGS 与独家观点** → 第三节算法 + `content_score.py` 覆盖补集 → 通过:IGS 近似 ≥0.5 且断言型净新句段 ≥5(本套件口径);失败:任一项不达标仍发布。
5. **专利措辞** → 搜全文"信息增益" → 通过:涉及 Google 专利处都写成"专利描述";失败:写成"Google 在用"或"排名因素"。
6. **收益措辞** → 搜全文 30–40%、提升、引用率 → 通过:GEO 论文的数字与 C-SEO Bench 并记,且不写成收益承诺;失败:只引增益一方。
7. **反例检查** → 对照 R4 反例清单 → 通过:每条核心断言有反例或"未找到反例"记录;失败:没有。
8. **首段三查** → 读前 100 词;`content_score.py` 的 `upfront_intent` → 通过:点名主题、有事实锚点、先给答案;失败:任一项缺。
9. **14 天复测已排期** → 查 citation_panel 采样记录 → 通过:基线和复测日期都在;失败:只有发布,没有基线。

## What could change this conclusion

- IGS ≥0.5 和独家观点 ≥5 是起步阈值,还没有在任何站点上验证。校准方法:每页 28 天被引情况(citation_panel 的 O/X)对 IGS 分档;被引率不随 IGS 分档上升,就修正或放弃这个阈值。
- 词重叠在分词质量差的语言上偏差大:中、日、泰先验证分词,再谈重叠;embedding 可用后替换算法并重新校准。
- 写法增益两说:若后续复现研究支持 GEO 论文的增益,第四节第 2 条可升级;若更多研究支持 C-SEO Bench,继续只把它当写法要求。
- 引用衰减的两个数字来自厂商研究和二手汇总;若出现可复现的同行评议研究,以它为准更新第九节。
- 8–10 次检索上限是产能与深度的折中:高价值选题可放宽到 15 次,但要写明理由。

## Method Notes

- 证据分级:**官方**=Google 文档(AI 功能优化指南、有用内容);**专利**=US11354342B2,只作专利描述;**论文**=GEO(arXiv 2311.09735)与 C-SEO Bench(arXiv 2506.11097);**第三方研究**=Profound 厂商研究、SSRN 7344201 预印本;其余阈值和流程都是**本套件口径**。核对日期均为 2026-10-21。
- 旧版标「【调研 2026-10】」的几项没有找到一手来源,已删除:IGS >0.5 与 5–7 个观点作为"已验证结论"、"内联具名引用 +30–40%"的出处归属、"出站链接不是引用凭证"、"38–40% 的 AI 引用来自前 100 词"、"被引历史是权威信号"(Profound 的研究结论正相反)。
- 本文件是 references/ 文档:受 freshness.py 头部日期扫描;不受 self_check 七段式强制(只查 templates/),但保留 The answer / What could change this conclusion / Method Notes 结构。
- 实施依赖:全部机检用现有脚本;若以后实现独立的 `igs_check.py`(草稿 × 竞品文集的重叠计算),按能力矩阵登记流程入仓,并只改第三节"机检路径"一行。
- 已知坑:IGS 高不等于质量高(注水风险靠断言型锚点和人审兜底);共识清单要存档;非英文引语在英文页用原文加括注翻译,反向同理(见 multilingual-workflow.md 第九节坑 1)。
