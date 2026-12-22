<!--

Adapted from everyinfra/seo-skills (https://github.com/everyinfra/seo-skills) at commit c8395223017149886d3af1f6855005745abe1882,
Apache-2.0, Copyright 2026 EveryInfra. Lifted into the webfold skills package
(item 782); carried as the upstream's own text with the upstream NOTICE's
linked-only third-party policy preserved. See skills/seo-suite/NOTICE and
webfold THIRD-PARTY-NOTICES.md.

-->
# 全平台搜索优化(Search Everywhere Optimization)

> 建立于 2026-10-12(R6 新方法论入库),2026-10-21 逐条重读来源。三方指南口径:Semrush《6 Ways to Build a Search
> Everywhere Optimization Strategy for 2026》([原文](https://www.semrush.com/blog/search-everywhere-optimization/),2026-03-19,
> 文中写明 Ashley Liddell 于 2023 年注册 "Search Everywhere" 商标)【厂商指南】;Search Engine Land《7 focus areas as AI
> transforms search》([原文](https://searchengineland.com/7-focus-areas-as-ai-transforms-search-and-the-customer-journey-in-2026-464068),2025-11-03)
> 【行业媒体】;Adobe Express 消费者调查(2026,[Adobe 博客](https://www.adobe.com/express/learn/blog/using-tiktok-as-a-search-engine))【机构调查】。
> 原稿提到的「Search Engine Land 的 SEvO 指南(2026-09 更新)」本次没有找到对应页面,未核。**断言半衰期 3–6 个月**
> (平台行为数字 3 个月/方法论框架 6 个月),引用数字前按半衰期复查,随 intel-update 搭车核对。
> 关联方法论:[brand-serp-methodology.md](../technical/brand-serp-methodology.md)(品牌词侧诊断)、
> [community-seo-playbook.md](../content/community-seo-playbook.md)(社区平台执行层)。

## 一、为什么"只优化 Google"不再够:研究行为的多平台化

- **时间分配已经反转【厂商研究 2026-03】**:Semrush 文中图表的美区日均时长——TikTok 52 分钟(来源 eMarketer)、
  YouTube 46 分钟,Google 搜索约 30 分钟。**Google 的 30 分钟不是实测值**:Semrush 用「单次会话 13 分钟 × 每天约 2 次访问」估算,
  方法说明里写明「Direct "daily time spent" data not publicly reported」。文中称用户日常接触 7+ 平台、合计 4+ 小时(趋势级,不是精确值;原稿「Google 列第八」的排名在方法说明里看不出来,已删)。
- **TikTok 正在被当搜索引擎用【机构调查 2026】**:Adobe Express 调查(转引报道称样本 800+ 位美国消费者)——49% 在 2026 年
  用 TikTok 做过搜索(2024 年为 41%,见 [Global Dating Insights 转述](https://www.globaldatinginsights.com/featured/almost-50-of-us-consumers-use-tiktok-as-a-search-engine/));Adobe 博客原文:Gen Z 中 25% 认为它"找信息有效"(千禧一代 17%、X 世代 12%、
  婴儿潮 5%)。"用了"不等于"有效",两口径都要记。
- **高风险决策跨平台研究【厂商研究转引 Datos/SparkToro,原始报告未核】**:Semrush 文中称评估 $10K 级软件的买家
  会在 25 个地方搜索(Google、YouTube、Facebook 等);$5 的竹牙刷「快速搜一下,五分钟内搞定」,$150 的电动牙刷才跨平台研究数日。
- **SEL 定性口径【行业媒体 2025-11】**:原文「the goal is no longer to be a single destination. It's to be present wherever your audience is」;
  「AI systems prioritize clarity, consistency, and patterns」,渠道竖井须让位于整合的全渠道做法(行业评论,不是实验结论)。

诊断含义:用户在平台上"研究你"而不只是"搜你"。SERP 功能只是意图旁证
(见 [serp-feature-taxonomy.md](serp-feature-taxonomy.md)),研究行为的平台分布要另查。

常见错误(Semrush 点名的第一失误):**先选平台再做受众研究**——"听说 Gen Z 在 TikTok 搜"
就先开号,内容为平台服务而不是为受众服务。顺序必须反转:先弄清理想客户把好奇心投向哪里,
再在那里建存在。工具数据(竞品社媒流量、搜索量)只能生成问题,不能替你做平台决策。

## 二、分配框架:感知风险 × 研究投入

Semrush 口径:研究投入与感知承诺成正比;感知风险在五个维度放大——
**性能(买到不好用的)、财务(买贵/损失)、心理(选错显得蠢)、时间(调研耗时)、社交(被同伴否定)**。
框架用法:

| 感知风险 ↓ / 研究投入 → | 低投入(秒级决策) | 高投入(多日多平台) |
|---|---|---|
| **低风险**(快消、冲动购买) | 只做 Google+AI 引擎基础面;社媒按转化逻辑投,不为搜索铺 | 不存在此格——低风险不会触发高投入 |
| **高风险**(高客单、B2B、健康/金融) | 少见;常见于强品牌垄断心智 | **全平台主线**:7+ 平台按受众地图分配(下表) |

落地入口(Semrush 口径,零工具可用;原文写「Interview five recent customers」,即 5 位,原稿的 5–10 位不是原文):访谈近期成交客户,只问一句
"讲讲你从发现我们到下单之间都怎么研究的"——回答就是平台地图(如"Reddit 帖→YouTube 对比→搜品牌名看评论")。
工具数据(竞品引荐流量等)只用来**生成问题,不直接生成决策**。

## 三、7+ 平台清单与各自优化要点

| 平台 | 承担的研究行为 | 优化要点 | 不承诺 |
|---|---|---|---|
| Google 搜索 | 收口与验证(几乎全类目) | 既有 SEO 全套:意图对齐、E-E-A-T、结构化数据 | 见 [geo-evidence.md](../content/geo-evidence.md) |
| Bing | Copilot/部分 LLM 的索引底座 | IndexNow 提交、Bing WMT 收录面 | 引用结果不可控 |
| AI 引擎(ChatGPT/Perplexity/Gemini 等) | 直接问"X 值不值得买" | 可抓取可摘要、事实可核、跨平台被印证;采样观测见 citation_panel | 不承诺引用;mention≠cited |
| TikTok | 视觉类、体验类首查(Gen Z) | 搜索式选题(标题带查询词)、口播先给结论;Semrush 称搜索优化的社媒内容在平台内可被发现数月(厂商口径) | 病毒式内容≠搜索可见性 |
| YouTube | 对比评测、教程、开箱 | 独立可索引观看页+VideoObject;章节能被直接引用 | 平台内结果占多数 |
| Reddit | 真实口碑、"避坑"验证 | 只能参与不能发布;纪律见 [community-seo-playbook.md](../content/community-seo-playbook.md) | 营销号被识别即反噬 |
| 社区/评论(G2、Quora、垂直论坛) | B2B 决策链、专业验证 | 真实档案、持续答疑、与官网事实一致 | 不自建评分 |
| 品牌自有面(SERP 品牌词+KG) | 最后一步验证与收口 | 走 Brand SERP 诊断,见 [brand-serp-methodology.md](../technical/brand-serp-methodology.md) | 知识面板不可申请 |

意图柱(intent pillar)口径:关键词只是入口,要扩成它背后的"真实想弄清的问题",再按平台分形态作答
——同一意图柱,Google 得长文、TikTok 得 30 秒口播、Reddit 得一条具体经验的回答。
意图柱示例:关键词"GEO"背后的柱是"怎么让品牌出现在 AI 答案里"——展开后每问都是一篇/一条的选题。

复利口径(Semrush):搜索式社媒内容在平台搜索里停留数月(shelf life),与追求首波病毒推送的内容
生命周期完全不同;SEO 的价值是把社媒团队的内容寿命拉长。评论与提问反哺选题(受众原话),
高表现有机内容成为付费创意的测试池——四个收益互相强化成飞轮,但每一环都要单独验收,飞轮不是承诺。

## 四、与本套件工具的接线

| 套件能力 | 覆盖框架的哪一块 | 用法 |
|---|---|---|
| `scripts/serp_occupancy.py` | **平台分布证据**:目标市场 SERP 上 UGC/比价/投诉/Q&A/目录平台占了多少位 | `--market tr "域名列表"` → 输出占位类别计数,反推受众在该市场的平台倾向(markets.json 内置 tr/th/in/kr/jp/vn/ru 共 7 个市场的占位表) |
| `scripts/market_lint.py` + markets.json **18 门户** | **多市场落地**:全平台内容在 18 个语言市场的本地合规与写法 | 内容出海到哪个平台/市场,先过 `--market XX` 的 special_checks |
| `scripts/citation_panel.py` | **AI 引擎面**:六引擎(默认 chatgpt/perplexity/gemini/copilot/claude/grok)采样、mention coverage 与 citation share、SoV | 全平台优化的 AI 侧验收唯一口径;`--stage-mix` 配 awareness/consideration/decision 题 |
| `scripts/trend_watch.py`(reddit_subs) | **社区面**:Reddit 各版块热点雷达与选题闸门 | `--config trend_watch.json` 配垂直版块;GO 信号进选题 |
| [brand-records.md](../content/brand-records.md) + grounding_page | **跨平台一致性底座**:所有平台说的必须是同一份品牌事实 | 任何平台开号/答问前先核六记录 |

接线注意:套件没有、也不需要"每个平台一个工具"——平台行为各异,但**事实层与观测层是共用的**:
事实层统一走 brand.yaml(六个平台说同一套话),观测层统一走 citation_panel(AI 面)+
GSC/SERP 人工检查(搜索面)。工具按层分工,不按平台分工。

## 五、分配示例(B2B SaaS,$10K 客单,受众=技术决策者)

访谈得到的平台地图假设:Reddit 技术版块 → YouTube 对比评测 → Google 品牌词验证 → ChatGPT 直接问。
按"感知风险×研究投入"的分配:

- **主投入**(决策链必经):Reddit 技术版块参与(走 community-seo-playbook 的 crawl–walk–run)、
  YouTube 对比视频(自有+争取第三方评测)、Google 品牌词 SERP 收口(Brand SERP 诊断)。
- **次投入**(AI 时代新增必查):AI 六引擎采样(citation_panel init 起 panel,品牌词+品类词两组题)。
- **观察投入**(有余力再做):TikTok/短视频——B2B 技术受众在场密度低,先访谈确认再投,不默认铺。
- **验收**:每平台一个可观测指标(Reddit=真实答疑帖数;YouTube=搜索式选题的持续展示;
  Google=品牌词 CTR;AI=mention coverage/citation share),拒绝"发了几条"这类过程指标。

验收指标对照(可观测者才进报表):

| 平台 | 验收指标 | 套件来源 |
|---|---|---|
| AI 引擎 | mention coverage / citation share / SoV(≥10 prompts,≥3 次采样) | citation_panel report |
| Google | 品牌词与品类词展示/CTR 趋势 | GSC(接入后自动) |
| 社区 | 真实答疑帖数、被引用进 AI 回答的社区帖数 | 手工登记+citation_panel 引用源分类 |
| 视频平台 | 平台内搜索的持续展示(非首波播放量) | 平台后台 |

## 六、反指标:什么站不值得做全平台

- **感知风险与客单双低**(冲动消费、一次性工具查询):研究投入趋近于零,多平台只有成本没有回报——
  Google+AI 基础面即止。
- **品牌词月展示≈0 且无社媒引荐流量**:用户没有在别处研究你,先做品牌地基
  ([brand-serp-methodology.md](../technical/brand-serp-methodology.md)),铺平台是后置动作。
- **本地单点服务**:研究行为集中在地图与点评平台,泛平台(TikTok/Reddit)讨论密度低,投入错配。
- **资源约束下"7+ 平台每个都薄"**:薄存在比集中 2–3 平台更差(平台算法与社区都会压制低质账号)。
  站型×资源判定走 [strategy-fit.md](../overview/strategy-fit.md)。
- **UGC 站自建论坛幻想替代 Reddit**:四层机制差距见 [ugc-site-search.md](../content/ugc-site-search.md),
  没有质量过滤层的自建社区不产生平台级引用。
- **一次性意图的工具/查询站**(计算器、模板下载):用户研究投入趋零,全平台只有获客逻辑没有
  研究逻辑——按 pSEO/长尾逻辑走,不进本框架。
- **复核方式**:反指标不是静态判断——每季用 GSC(品牌词展示趋势)、社媒引荐流量占比、
  citation_panel 首测三源复核一次;受众行为变了(如品类进入口碑敏感期)分配表要重画。

## 检查清单

| 检查什么 | 怎么查 | 通过 / 失败 |
|---|---|---|
| 平台选择来自受众研究 | 访谈 5 位近期成交客户，问「从发现我们到下单，你怎么研究的」，记录平台顺序 | 每个入选平台至少 2 位客户提到：通过。「听说某群体在那」：失败 |
| 市场内的平台占位已量化 | `python3 scripts/serp_occupancy.py --market <tr/th/in/kr/jp/vn/ru> "<目标查询前 10 条域名，逗号分隔>"` | 输出 UGC / 比价 / 投诉站占位数并写进报告 |
| 品牌词基线存在 | GSC「查询」报告筛品牌词，记近 3 个月展示（先确认两期对比不跨[GSC 数据异常期](../overview/facts.md#gsc-anomaly)） | 品牌词展示 ≈0 且无社媒引荐：先做品牌地基，不铺平台 |
| AI 面有可复测的基线 | `python3 scripts/citation_panel.py init --brand <品牌> --prompts-file <题库> --stage-mix`，每题 ≥3 次采样后 `report` | 有 mention coverage 与 citation share 基线 |
| 各平台说同一套品牌事实 | 对照 [brand-records.md](../content/brand-records.md) 的六记录逐平台抽查 | 抽查平台的名称、定位、关键事实无冲突 |
| 每个平台有可观测验收指标 | 对照下文验收表 | 无「发了几条」类过程指标 |
| 多市场落地 | `python3 scripts/market_lint.py --market <市场码> <文案文件>`（也可用 `--url <页面>`）对该平台文案跑市场规则 | 无 [CRITICAL] 输出 |

## 七、证据边界

- 三方口径均为厂商/媒体级(证据分级 B/C/D,见 [geo-evidence-bank.md](../content/geo-evidence-bank.md)),
  无同行评议支持;平台时长与占比数字是观察不是因果。
- "多平台一致出现→更可能被 AI 引用"是 Semrush 的定性推断,本套件按可观测口径处理:
  用 citation_panel 采样前后对照,不写进任何收益承诺。
- 商标提示:"Search Everywhere" 为 Ashley Liddell 注册商标(2023),对外材料引用该提法时注明出处。
