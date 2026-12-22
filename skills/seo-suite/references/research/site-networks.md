<!--

Adapted from everyinfra/seo-skills (https://github.com/everyinfra/seo-skills) at commit c8395223017149886d3af1f6855005745abe1882,
Apache-2.0, Copyright 2026 EveryInfra. Lifted into the webfold skills package
(item 782); carried as the upstream's own text with the upstream NOTICE's
linked-only third-party policy preserved. See skills/seo-suite/NOTICE and
webfold THIRD-PARTY-NOTICES.md.

-->
# 站群与多站点策略（光谱·架构决策·风险·白帽替代·存量审计）

> 建立于 2026-10-09，2026-10-21 全文复核。本文件是**教育性、防御性参考**：讲清多站策略从合法到黑帽的光谱、风险、白帽等效路径，服务两个场景——①新项目"要不要多站"的架构决策；②接手存量站群时的诊断与处置。**不提供规避检测的操作指南**。凡"怎么隐藏足迹""怎么绕过 SpamBrain""怎么让网络看起来不相关"类请求一律拒绝，转向第五节替代方案与第六节审计清理。
> 分工：外链渠道与买链政策见 [backlink-directory](backlink-directory.md)；换城页和位置页规模闸门见 [programmatic-seo-gates](../technical/programmatic-seo-gates.md) 与 [site-type-templates](../technical/site-type-templates.md)；Scaled Content Abuse 与 Site Reputation 政策时间线见 [agent-readiness](../technical/agent-readiness.md) 第 8 节；域名与迁移见 [domain-strategy](domain-strategy.md)。本文件管"多个站点之间怎么组织"。
> **口径**：光谱分级、红旗阈值、处置分级是本套件的**审计约定**（K）。Google 没有公布站群的检测信号和恢复时长；凡出现数字而未注出处的，都是本套件经验值。

## 一、定义与光谱：同一手法，五种颜色

判定黄金律（本套件口径）：**"去掉 SEO 收益后，这个站还有存在理由吗？"** 有＝合法多站；没有＝站群，无论话术包装成"品牌矩阵"还是"内容中台"。

| 级别 | 形态 | 特征 | Google 政策落点 |
|---|---|---|---|
| 白帽 | 国际 ccTLD 网络、多市场子目录、加盟商多地点、品牌矩阵 | 每站有独立价值：本地团队、独立编辑方针、真实业务与营收 | 无冲突。配好 hreflang 与本地化 URL |
| 浅灰 | 卫星站（自养小站互链） | 免费博客或小站为主，内容为发链而存在 | Link spam：为排名建立的链接；"为隐藏内容规模而建多个站"列入 scaled content abuse 示例 |
| 灰 | 寄生（barnacle SEO） | 借第三方高权重平台或他人权威域发内容带链 | 若在他人站点发第三方内容以利用其排名信号，属 site reputation policy 针对对象 |
| 深灰 | PBN（私有博客网络） | 买或抢注过期域建站，批量售链或自用 | Link spam 与 expired domain abuse；Bing 准则也明列 private networks |
| 黑帽 | 泛站群（泛解析批量站）、doorway 农场、链接轮 | 域名泛解析加程序批量生成单页；换变量不换内容 | Doorway abuse、scaled content abuse |

Google 原文要点（[垃圾内容政策](https://developers.google.com/search/docs/essentials/spam-policies)，核对 2026-10-21，页面更新日 2026-08-28）：

- 违反政策的站点"可能排名更低或完全不出现"；检测靠自动系统和必要时的人工审核，人工审核可产生 manual action。
- Doorway abuse 示例包括：用细微差异的 URL 和首页的多个网站覆盖某个查询；为特定地区或城市买多个域名或页面再导向同一页面。
- Expired domain abuse：买过期域名并转作"几乎没有用户价值"的内容以操纵排名。例子：把曾属政府机构的站改成联盟内容。
- Scaled content abuse 示例包括"为隐藏内容规模而建多个站"。
- Link spam 包含：为排名买卖链接、过度互换链接、自动程序造链、低质量目录或书签站链接、页脚或模板里广泛分发的链接。
- 2022-12 的 [link spam update](https://developers.google.com/search/blog/2022/12/december-22-link-spam-update)：SpamBrain 可识别买链的站点和为传链而建的站点；"我们的算法和人工处理旨在大规模抵消这些非自然链接"。

**Google 对 PBN 一词没有定义**。上一版"PBN 以算法降值为主，整网检出可升级人工处置"来自"泄漏文档"和 2026-06 spam update 的二手报道；Google 是否确认该 update 不涉及链接垃圾，各转述不一致，没有一手来源，已删。实务上：PBN 的链接要么被抵消（无收益），要么触发人工处置（有风险）。

**三层检测"链接模式×内容相似度×IP/WHOIS"是本套件的审计框架**，不是 Google 公布的检测机制。上一版说"SpamBrain 三层检测、恢复 3 个月–1 年"，Google 没有公布过这类细节，已改为审计框架。

- **光谱的连续性**：同一批域名可从白帽滑到黑帽——品牌矩阵、板块闲置、偷偷卖链、沦为 PBN 节点。审计存量时按**当前实际用途**定级，不按站方自称。
- **多站与站群的分界**：多站是组织结构（每站有独立存在理由）；站群是链接结构（站因彼此的链接而存在）。

### 1.1 各市场叫法对照

| 市场 | 从业者叫法 | 说明 |
|---|---|---|
| 中文 | 泛站群、站群、泛目录、蜘蛛池 | 百度侧口径见 [markets/zh](../markets/zh.md)，本文件不重复 |
| 日语 | サテライトサイト、自作自演リンク | 对应 Google 链接垃圾政策 |
| 俄语 | сателлиты、ссылочные сети | Yandex 官方帮助是否单列相关滤镜未核；从业者称 Минусинск 针对购买的 SEO 链接（第三方口径，见三·俄） |
| 英文 | PBN、satellite sites、link networks、link schemes | Google link spam 政策 |

同一现象四种方言——跨国客户合同里写 "satellite sites" 的，同样按光谱定级。

### 1.2 常见伪装话术（识别，不合作）

- "品牌矩阵、内容中台、媒体资产组合"：回问黄金律——每个域有独立团队、独立读者、独立营收吗？三者皆无即站群。
- "白帽 PBN、高质量链接网络、authority links"：PBN 的包装；"真实网站、带流量"只是定价分层话术。
- "抗更新、tahan update、安全外链"：承诺"抗更新"是把处罚风险从卖家转给买家。
- 处置原则：话术不改变光谱定级，审计只按指纹和实际用途。

## 二、合法多站架构决策树

### 2.1 决策树（新项目默认走法，本套件口径）

```
需求是"覆盖更多市场/人群/地域"?
├─ 只是新语言/新国家，同一品牌同一业务
│   ├─ 默认：单域子目录 /de/ + hreflang
│   └─ 升级 ccTLD 的三个正当理由（满足其一）：
│       ① 目标市场引擎/法规独立（中国 ICP、俄语区 Yandex 主战场、韩国 Naver）
│       ② 本土信任/支付/物流要求本地域名
│       ③ 已有独立本地团队与 P&L
├─ 加盟/连锁/多门店（同一品牌）
│   └─ 单站子目录 /locations/city/，每页唯一本地证据
├─ 子品牌：独立 P&L、独立编辑方针、可独立被出售
│   └─ 独立域名（合法品牌矩阵），互链按编辑理由给，不做全站页脚互链
└─ 高风险板块（UGC/论坛/商城）
    └─ 子域或独立域（风险隔离），接受权威拆分的代价
```

### 2.2 权重聚合 vs 风险隔离

| 维度 | 单站（子目录聚合） | 多站/子域（隔离） |
|---|---|---|
| 链接与主题 | 全部聚合到一个域，内链自由流动 | 每站从头积累；互链要经得起"独立站"审查 |
| 算法风险 | 整站手动处置会波及全部板块 | 一站被罚不自动波及他站，前提是没有站群指纹（见六） |
| AI 引用（GEO） | 品牌与实体集中 | 每站独立积累，摊薄 |
| 运维成本 | 一套技术栈 | ×N：域名、监控、内容团队、迁移协调 |
| 何时选 | 同主题、同品牌（绝大多数场景） | 法务或品牌必须分离、板块风险确实高、收购遗留 |

Google 在 [SEO 入门指南](https://developers.google.com/search/docs/fundamentals/seo-starter-guide)里对子域与子目录的态度是"按对你业务合理的方式做"（核对 2026-10-21），没有说哪种排名更好。上一版"子目录权重集中、子域拆分权重"没有 Google 依据，已改写为运维与风险权衡。默认答案：**先问"有什么理由必须拆"**，说不出理由就用子目录；多站是组织与合规结构，不是增长策略。

### 2.3 ccTLD、子域、子目录对照

下表按 Google [多地区站点文档](https://developers.google.com/search/docs/specialty/international/managing-multi-regional-sites)（更新日 2025-12-10，核对 2026-10-21）的优缺点表整理：

| 形态 | Google 列的优点 | Google 列的缺点 |
|---|---|---|
| ccTLD（example.de） | 地理定位清晰；服务器位置无关；站点易分离 | 贵且可能无法注册；需要更多基础设施；有的 ccTLD 要求严格；只能定位单个国家 |
| 子域（de.example.com） | 易设置；允许不同服务器位置；站点易分离 | 用户可能无法从 URL 判断 "de" 是语言还是国家 |
| 子目录（example.com/de/） | 易设置；同主机，维护成本低 | 用户可能无法从 URL 判断地理定位；单一服务器位置；站点更难分离 |

- Google 把 ccTLD 列为判断目标地区的信号之一，与 hreflang、服务器位置和其他信号（本地地址电话、语言货币、本地链接等）并列；`.tv`、`.me`、`.co`、`.io`、`.ai` 等一批 ccTLD 被按 gTLD 处理（名单见该页）。
- **Search Console 的"国际定位"（International Targeting）报告已弃用**：2022-08-24 的 [文档更新日志](https://developers.google.com/search/updates) 写明已移除对该报告的引用，并说多地区站点文档的建议依然适用。给 gTLD 站点定位国家，靠本地化 URL、hreflang 和本地信号，没有单一开关。
- hreflang 的规则见 [hreflang-validation](../technical/hreflang-validation.md)；本套件不把"Search Console 里设国家"写进方案。
- **混合形态是大厂常态**（本套件观察）：子目录铺面，少数重点市场用 ccTLD。纪律只有一条：每个独立域都要能独立通过黄金律。

### 2.4 已拆站的收编路径（迁移方向）

- **子域→子目录**：逐 URL 301，内链改写；窗口按 4–8 周预期（本套件经验值，不是 Google 数字）。Google 的[迁移文档](https://developers.google.com/search/docs/crawling-indexing/site-move-with-url-changes)要求保持重定向"尽可能长，一般至少 1 年"（核对 2026-10-21）。
- **收购或遗留多域收编**：目标域先按第六节审计。**受罚域不直接 301 进主站**（本套件的保守约定：把污染带进主站的风险大于权重收益）；干净域逐板块收编。
- **反向拆分（单站→多站）仅三种正当情形**：①法务强制（数据主权）；②品牌或板块要出售；③板块风险已引爆需隔离止损。每次拆分都要有补偿计划（内容重建预算＋独立外链启动）。

### 2.5 常见误判

| 客户说 | 实际该做 |
|---|---|
| "每个产品线要独立站做精" | 同域各产品线开主题集群，见 [topic-cluster-templates](topic-cluster-templates.md) |
| "竞品有 5 个站占满 SERP" | 先查竞品是不是站群（第六节指纹）；是则不模仿 |
| "子域被算法连坐过一次，怕了" | 先审计：病灶更可能在链接与账号关联，而不是子域本身 |
| "想给新业务隔离试错" | `/beta/` 子目录加 noindex 即可 |

判别式：说不出"法务、品牌或风险引爆"级理由，一律回子目录。

## 三、各市场站群实况

跨市场共律：**主流搜索引擎的政策里没有一家欢迎"为排名而组织的站间链接网络"**；差别在处置风格。以下仅写能核对的内容。

### 3.1 中文（百度）

- 常见形态：泛站群（域名泛解析加程序批量生成二级域名页）、泛目录、蜘蛛池。蜘蛛池在 [markets/zh](../markets/zh.md) 里定性为黑产，一律不用。
- 上一版"搜索资源平台按月批量屏蔽低质站点（具体数值待复核）""2025 年起 AI 低质内容专项治理""空壳备案清理常态化""5118 提供站群权重监控"均无一手来源，已删。需要时回 [markets/zh](../markets/zh.md) 与百度搜索资源平台官方公告。
- 接手中文客户审计重点：备案主体是否一致；`dig +short randomstring123.example.com` 看泛解析是否还开着（返回 IP＝通配符解析残留）。

### 3.2 俄语区（Yandex）

- 从业者说法：Minusinsk 滤镜针对购买的 SEO 链接，另有"链接爆炸"类滤镜盯短期增速。Yandex 官方帮助未单列这些名目（第三方整理见 [seointellect](https://seointellect.ru/media/yandex-filtri/)，写明 Minusinsk "没有单独的违规条目"）。上一版"降 15–20 位""社区阈值 <500 条""накрутка ПФ 6–12 个月""流量损失 90%"均无官方来源，已删。
- 审计重点：Яндекс Вебмастер 里看站点状态与警告；外链档案里租链来源占比。个人数据本地化（152-ФЗ）是否构成拆站的正当理由，需法务确认（未核）。

### 3.3 日语区

- 廉价代行常用免费博客（はてなブログ、Ameba 等）做サテライトサイト发自作自演リンク，属 Google link spam。上一版"はてなブログ自身 SEO 势力七年连弱"无出处，已删。
- 审计重点：廉价代行留下的遗留卫星站（客户常不知情）；代行合同里的"サテライト作成"字样即历史证据。
- 正经做法：自有域名内博客。免费博客卫星站方案不接。

### 3.4 英文／全球（Google）

- PBN 已被商品化出售，印尼、土耳其等市场有同类服务。上一版列的中介平台名和"78% 的 PBN 18 个月内被罚、建网成本 $20–30K"是卖方口径，已删。
- 审计重点：外链档案里的 PBN 指纹（本套件口径）——单链密集的中低权威域、锚文本单一、同 IP 段。确认后进 disavow 台账，注意 disavow 的使用条件见 [backlink-profile-analysis](backlink-profile-analysis.md) 第四节。

## 四、风险与诊断

### 4.1 代价

| 代价 | 说明 |
|---|---|
| Google | 政策原文：违规站点"可能排名更低或完全不出现"。具体恢复时长 Google 未公布。人工处置需在 Search Console 提交重新审核请求 |
| Bing | 准则写明违规可能导致"排名降低、grounding 可见度受抑制、结构化数据被忽略，或从索引中移除" |
| Yandex、百度 | 见三；官方恢复时长未核 |
| 业务 | 恢复期等于获客渠道冻结期。用客户自己的搜索流量占比估算损失，不套用外部"3–12 个月" |

### 4.2 站间关联（审计假设，K）

Google 没有公布站间关联方式。审计时按最保守假设处理：站间若共享链接、模板、基础设施或账号，一站出问题就复查全网。同一 Google Search Console 或 Analytics 账号下的多个资产，当成同一主体审视。以上是本套件的审计假设，不是 Google 的声明。

### 4.3 Site reputation policy 对"借权威域发内容"的定性

- **政策对象**：第三方内容主要因宿主站既有排名信号而发布，目的是让它排得比自己单独发布更好。有第三方内容本身不违规。
- **时间线**：2024-03-05 宣布，2024-05-05 起执行（[公告](https://developers.google.com/search/blog/2024/03/core-update-spam-policies)）；2024-11-19 澄清：不论有无宿主站参与或监督，只要目的是借宿主排名信号就违规（[公告](https://developers.google.com/search/blog/2024/11/site-reputation-abuse)）；2026-08-28 公告：自 8 月 30 日起，EEA 之外人工处置仍直接影响受影响板块；EEA 之内人工处置的影响不适用，受影响板块"可能被在系统中分离，随时间独立排序"，其余部分不受影响（[公告](https://developers.google.com/search/blog/2026/08/update-site-reputation-policy)）。EEA 内外结论分开写。
- 政策页列出不违规的例子：通讯社或新闻稿服务站、转载新闻的出版物、论坛评论等 UGC 站、社论专栏、直接面向读者的 advertorial（目的不是借排名）、正确标注的联盟链接。
- 对多站策略的含义：在别人权威域上开板块与自建站群互链，是同一目标的两条灰路。

### 4.4 处罚形态速查（诊断，K）

| 手法 | 站长可见信号 | 怎么查 |
|---|---|---|
| PBN 购链 | 排名整体下滑，或 GSC 人工处置页有"非自然入站链接" | GSC → 安全和人工处置 → 人工处置；对齐 Google 公告时间线 |
| 卫星站网络 | 主站和卫星站同步下滑 | 各站 GSC 曲线叠图 |
| doorway 农场 | `site:` 查询页数骤降 | `site:domain` 对比 sitemap 提交数 |
| 泛站群（百度） | 收录归零 | 百度搜索资源平台收录量 |
| Site reputation | 第三方板块流量归零、编辑部板块正常 | GSC 按目录分组看；EEA 内外分开 |

诊断入口成对使用：人工处置和滤镜状态 × 流量时间线对齐算法公告（方法见 [seo-drift-monitoring](../monitoring/seo-drift-monitoring.md)）。单一证据不下结论。

## 五、白帽替代方案

灰帽站群的真实目标有两个：**权威**与**覆盖面**。两个目标都有不欠风险债的等效路径：

| 目标 | 灰帽做法 | 白帽等效 |
|---|---|---|
| 给主站输权重 | PBN、卫星站互链 | 支柱—集群内链结构（[topic-cluster-templates](topic-cluster-templates.md)、[link-architecture-patterns](../technical/link-architecture-patterns.md)）加子目录扩容 |
| 快速借权威 | 寄生平台发链 | 数字 PR（可引用的数据、专家回应记者）、有编辑监督的真客座；平台入驻见 [backlink-directory](backlink-directory.md) |
| 多市场覆盖 | 每国克隆模板站 | 单域子目录加 hreflang；重点市场才用 ccTLD 并配本土团队 |
| 地域长尾流量 | doorway 城市页 | `/locations/` 子目录，每页唯一本地证据（[site-type-templates](../technical/site-type-templates.md)） |
| SERP 榜单占位 | 站群互撑"评测页" | 独立第三方真实评测；对比页按 [competitor-page-patterns](competitor-page-patterns.md) |
| 量级内容产出 | AI 批量建站群 | 带闸门的程序化 SEO（[agent-readiness](../technical/agent-readiness.md) 第 8 节） |

白帽等效不是道德安慰，是同一目标换信号源：把"站间伪造链接"换成"站内架构聚合加真实第三方提及"。

**时间维度（本套件判断，K）**：灰帽路径见效快但风险随时到期；白帽路径慢，但不欠风险债。给客户的话术：客户点名要 PBN 或站群时，交付动作＝用本表"白帽等效"列做同目标替换，并出示第四节代价；不代运营、不转包灰链。

## 六、存量站群审计清单（接手诊断）

> 场景：客户带着既有 N 个站点来。目标不是宣判，是**分级处置**。

### 6.0 审计前置三问

1. 有几站？怎么来的？（自建、收购、前任代行遗留——遗留最常见，客户常不知情）
2. 站间现在有链接或账号关联吗？（说不清就按"有"处理，逐项验证）
3. 有站收到过人工处置吗？（决定从 4.4 哪一行开始查）

### 6.1 四层指纹检查（诊断知识，红旗阈值为本套件经验值）

| 层 | 检查什么 | 怎么查（真实命令） | 红旗 |
|---|---|---|---|
| 身份 | WHOIS 注册人、邮箱、注册商、注册时间 | `whois example.com`；批量对比注册日期分布 | 过半同一注册人，或集中在同一 30 天窗口注册 |
| 基础设施 | 同 IP/同 C 段、同 NS | `dig +short A example.com`、`dig +short NS example.com`，汇总比对 | 网内一半以上共享 IP 或 NS |
| 统计与账号 | 同一统计或标签 ID | `curl -sL https://example.com \| grep -oE 'G-[A-Z0-9]{6,}\|GTM-[A-Z0-9]+\|UA-[0-9]+-[0-9]+'` | 多站同 ID（强关联） |
| 内容与模板 | 模板、主题名、generator meta、正文相似度 | `curl -sL <url> \| grep -io '<meta name="generator"[^>]*>'`；抽样比对正文 | 同模板占比过高（>70% 是本套件经验值）；换变量不换文 |
| 链接 | 网内互链占比与方向、锚文本、出链目的地重叠 | `python3 scripts/site_crawl.py <站> --out crawl.json` 后 `python3 scripts/link_graph.py --crawl crawl.json`；外链用 `scripts/backlink_import.py` 导入 | 互链占外链大头、锚文本单一、外链来源互相重叠 |
| 泛解析 | 通配符 DNS 是否开启 | `dig +short zz9-nonexistent.example.com` | 返回 IP＝泛解析开着 |

### 6.2 处罚与流量诊断

- GSC 逐站查人工处置（链接类、site reputation 类、scaled content 类各记一类）；EEA 业务分区域表述。
- 流量时间线对齐 Google 公告（[Search Status Dashboard](https://status.search.google.com/)）。
- 每站独立过黄金律；答不出"独立存在理由"的站进处置队列。

### 6.3 分级处置

| 分级 | 判定 | 处置 |
|---|---|---|
| A 保留 | 独立价值成立、指纹弱 | 原样保留；撤除全站页脚互链，互链降为编辑理由级 |
| B 改造 | 有真实业务，但内容或链接污染 | 内容重建；disavow 只在符合 Google 两条件时用（见 [backlink-profile-analysis](backlink-profile-analysis.md) 第四节） |
| C 剥离 | 无独立价值，有局部资产 | 有价值内容迁移后弃域；受罚域不 301 进主站 |
| D 放弃 | 纯链接节点或被黑改造站 | 断开一切关联（链接、账号、模板、统计代码），任其失效；被黑站按安全事件处理 |

处置顺序：先止血（撤网内互链、解除账号与统计关联）→再重建→最后收编。最常见的善终路径是收编进单域。**本清单用于诊断与清理，不用于反向操作**（让网络"看起来不相关"以逃避检测）。

### 6.4 交付物

1. 站点清单加四层指纹矩阵；2. 每站黄金律裁定（A/B/C/D 加一句理由）；3. 处罚状态与流量时间线图；4. 止血动作清单；5. disavow 台账（仅在符合条件时）；6. 收编路线图。报告挂 [full-seo-audit](../../templates/audit/full-seo-audit.md) 外链节下，链接明细用 [backlink-report](../../templates/monitor/backlink-report.md)。

## 附：核验记录

- 2026-10-21 重读 Google 垃圾内容政策、link spam update 公告、site reputation 三篇公告、多地区站点文档、新 TLD 官方博客、更新日志。
- 本次删除的无来源断言：百度月屏蔽数量、Yandex 滤镜名次与时长、卫星站恢复期、PBN 被罚比例与建网成本、"泄漏文档"口径、2026-06 spam update 范围。
- 断言半衰期：政策类 6–12 个月，引用前复查。
