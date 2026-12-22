<!--

Adapted from everyinfra/seo-skills (https://github.com/everyinfra/seo-skills) at commit c8395223017149886d3af1f6855005745abe1882,
Apache-2.0, Copyright 2026 EveryInfra. Lifted into the webfold skills package
(item 782); carried as the upstream's own text with the upstream NOTICE's
linked-only third-party policy preserved. See skills/seo-suite/NOTICE and
webfold THIRD-PARTY-NOTICES.md.

-->
# السوق العربي(阿拉伯语市场)

> 建立于 2026-10-09;2026-10-21 逐条核对一手来源(StatCounter、Google 官方博客与 Search Central、W3C、Microsoft、阿联酋媒体委员会、沙特商务部、SDAIA、Cloudflare 官方博客)。二手研究标「第三方研究」。断言半衰期 6–12 个月。配套:总纲见 [multilingual-workflow](../overview/multilingual-workflow.md) 第四节与区域段,AI 平台差异见 [geo-platform-differences](../content/geo-platform-differences.md),链接市场见 [backlink-directory](../research/backlink-directory.md),电商面见 [ecommerce-geo-ladder](../content/ecommerce-geo-ladder.md),阈值口径见 `scripts/markets.json` 的 `ar` 条目。写法约定见 [asd-ste100-web-writing](../content/asd-ste100-web-writing.md)。标题与首段怎么对齐买家提问见 [question-alignment](../content/question-alignment.md)。

## 一、格局(السوق:一个 Google、内容缺口大)

### 1.1 引擎

StatCounter 搜索引擎份额,2026-09 月值,取数 2026-10-21(页面:[沙特](https://gs.statcounter.com/search-engine-market-share/all/saudi-arabia)、[阿联酋](https://gs.statcounter.com/search-engine-market-share/all/united-arab-emirates)、[埃及](https://gs.statcounter.com/search-engine-market-share/all/egypt),切换桌面/移动):

| 国家 | 全设备 Google | 桌面 Google / Bing | 移动 Google | 第二名 |
|---|---|---|---|---|
| 沙特 | 94.55%(12 月区间 94.55–96.05) | 88.72% / 9.51% | 97.73% | 全设备 Bing 3.69%,Yandex 1.05% |
| 阿联酋 | 93.51%(93.51–96.50) | 86.49% / 10.98% | 97.10% | 全设备 Bing 3.94%,Yandex 1.79% |
| 埃及 | 96.42%(95.30–98.22) | 90.77% / 7.62% | 98.50% | 全设备 Bing 2.51% |

- 无本地通用搜索引擎。Google 在全设备口径占 93.5–96.4%。旧稿「93–99%」把移动与全设备混写,已拆开。
- Bing 的份额主要在桌面(7.6–11.0%)。是否投入 Bing Webmaster 看自己的桌面流量占比。
- Yandex 在阿联酋移动端有 2.13%,量级小;不作为必做引擎(本套件口径)。
- 竞争面在语言与渠道,不在引擎分配。

### 1.2 内容缺口

- 阿拉伯语占「已知内容语言」网站的 **0.6%**([W3Techs](https://w3techs.com/technologies/details/cl-ar-),页面标 2026-10,取数 2026-10-21)。
- 阿拉伯语网民约占全球网民 5.2%:Internet World Stats 的 2020 年估计(237M 人;经 web-translations.com 转引,原页面本次打不开)。这是 2020 年数,只作量级参考。
- 两者之比约 9 倍,但分子是网站数、分母是网民数,口径不同。当作方向性信号,不当作精确缺口倍数。
- 「阿语占 web 3%」无出处,不用。
- 战术含义(本套件口径):结构化的阿语内容在搜索与 AI 引用里竞争者较少。

### 1.3 AI 采用

- 阿联酋工龄人口(15–64 岁)生成式 AI 使用率 **70.1%**(2026 Q1),全球 17.8%;沙特 29.4%、埃及 14.8%([Microsoft Global AI Diffusion Report 2026 Q1,2026-05-07](https://blogs.microsoft.com/on-the-issues/2026/05/07/the-state-of-global-ai-diffusion-in-2026/),国家表见报告 PDF 第 17–18 页)。口径:Microsoft 遥测按 OS、设备份额、网民渗透和人口校正,是 Microsoft 自己的估计,不是委托调研。
- 旧稿「沙特 45.2% 网民用 AI 工具」出自从业者指南,与 Microsoft 的 29.4% 差距大,口径不同,无一手来源,已删。
- 「4 亿+ 阿语人口、25 国」来自 G42 宣传,本次未核,不使用。

### 1.4 商业平台

- 沙特电商常用 Salla 与 Zid 两个建站平台。Salla 帮助中心有分类页 SEO 设置入口:商品页 → 服务 → 商店分类 → 逐个分类的「تحسينات SEO」([Salla 帮助中心](https://help.salla.sa/article/-%D8%AA%D8%AD%D8%B3%D9%8A%D9%86-%D8%B8%D9%87%D9%88%D8%B1-%D9%85%D8%AA%D8%AC%D8%B1%D9%83-%D8%B9%D9%84%D9%89-%D9%85%D8%AD%D8%B1%D9%83%D8%A7%D8%AA-%D8%A7%D9%84%D8%A8%D8%AD%D8%AB-seo/gmzx0xblr3ajerkciyoxke1e))。
- haraj.sa 等分类信息站是二手和本地服务入口,可作实体来源(本套件口径)。
- 货到付款(COD)是否影响转化,取决于品类;本套件口径是「结账页、物流页、FAQ 写清楚」。

### 1.5 就绪闸门

- `dir="rtl"` 全链检查通过,并有「MSA 骨架/方言层」决策记录(品类×语域矩阵)。两项未过,不做增量投入。
- 英文版和阿语版分开评分。英文版 90 分会掩盖阿语版 40 分。

## 二、渠道

### 2.1 Salla(سلة)

- 平台提供分类页 SEO 字段,需要逐个手动填写(见 1.4)。sitemap、robots、收录要自己查。
- 旧稿的年费区间(SAR 990–2,990)、RankX 应用、代理商案例(「3 个月 +140% 销售」)只有第三方页面,价格会变,单案例不是基准,已删。
- 「سيو سلة」是沙特代理商常见的服务名(搜索词存在性,可用 GSC 或 Google KW Planner 自查量)。

### 2.2 Zid(زد)

- 同类手动面:GSC 需自己验证站点;产品 feed 走 Merchant Center。Google 官方说明 Search Console 可与 Merchant Center 关联([Search Central 博客,2023-09-11](https://developers.google.com/search/blog/2023/09/search-console-merchant-center-association))。Zid 平台的具体操作步骤本次未在其官方帮助中读到,按其后台为准。

### 2.3 付费链接与付费稿件

- 旧稿列了 Khamsat、Backlinkat 的买链价带,并称「买链是本圈常态」「Youm7/Al-Ahram 卖 dofollow 无禁忌」。价格和「无禁忌」没有一手来源,已删。
- Google 的立场(垃圾政策,「Link spam」节):以排名为目的的买卖链接违反政策;付费文章若含获批链接,同样列为链接垃圾([Spam policies](https://developers.google.com/search/docs/essentials/spam-policies),更新 2026-09-16)。链接标 `rel="sponsored"` 或 `nofollow` 时不违规([qualify outbound links](https://developers.google.com/search/docs/crawling-indexing/qualify-outbound-links),更新 2026-03-08)。
- 审计做法:把「دوفولو عالي الجودة」(高质量 dofollow)这类话术当风险信号。付费位置要求供应商标 `rel="sponsored"`,并留下付费记录。
- 本地新闻稿可作品牌曝光渠道,但不要按「买权重」入账。

### 2.4 本地实体层

- haraj.sa、Wikipedia(ar)、Google Business Profile。
- 实体名、别名(含音译)、阿英双写要统一。

## 三、语言机制(RTL 是硬检查)

### 3.1 RTL 全链

W3C 国际化文档([Structural markup and right-to-left text in HTML](https://www.w3.org/International/questions/qa-html-dir),读取 2026-10-21)的要点:
- 整页是 RTL 时,在 `<html>` 加 `dir="rtl"`。
- 不要用 CSS 设置基础方向。边距、内边距、对齐用逻辑属性(`margin-inline-start`、`padding-inline-end`、`text-align: start`)。
- 避免写死 `left`、`right` 的 HTML 属性值。
- 表单和运行时插入的文本用 `dir="auto"`。

本套件在此之上加两条:图标、箭头、进度条、面包屑分隔符要镜像;三者缺一就会出现「半翻转」页面。
- hreflang:`ar` 是合法语言码。内容按国家区分时再加 `ar-SA`、`ar-AE`、`ar-EG`(ISO 639-1 + ISO 3166-1 Alpha-2,[Google 文档](https://developers.google.com/search/docs/specialty/international/localized-versions))。旧稿「只挂 ar 不挂国码=自弃分层」说重了:只有各国版本内容不同时才需要国码。

### 3.2 双向文本隔离

- 裸 LTR 的标点、数字、品牌名放在 RTL 句子里会乱序。
- W3C 的建议顺序:先用**标记**。已知方向的短语用 `<span dir="ltr">`;不知方向的用 `dir="auto"` 或 `<bdi>`([Inline markup and bidirectional text in HTML](https://www.w3.org/International/articles/inline-bidi-markup/))。
- 只有无法用标记的地方(例如 `<title>` 文本)才用 Unicode 隔离字符:U+2066 LRI 或 U+2067 RLI 开头,U+2069 PDI 结尾。W3C 说明优先用标记,因为更易管理。
- 常出错的内容:英文括号、价格(混合币种符号)、SKU、电话(+966)。

### 3.3 MSA 与方言矩阵

| 品类/场景 | 语域 | 备注 |
|---|---|---|
| 金融/法律/B2B/健康权威内容 | MSA | 本套件口径;LLM 在 MSA 上表现更好(见 4.4) |
| 电商/娱乐/社交内容 | 方言(海湾/埃及) | 本套件口径 |
| 兜底 | 简化 MSA,FAQ 与 H3 放方言问法 | voctos 同类建议,第三方 |

- 每个核心词收 MSA 与方言(埃及、沙特、黎凡特)两轨,排名当独立词跟踪(本套件口径)。
- 「打字用 MSA、语音用方言」是从业者说法,无一手研究,当假设用 GSC 的查询语言验证。

### 3.4 正字归一

- أ/إ/ا、ي/ى、ة/ه、tatweel(ـ)在关键词研究里归组。`tnkeeh` 是 PyPI 上的阿语预处理库(版本 0.0.9,取数 2026-10-21)。
- 归一只用于关键词研究。正文保留正确正字。

### 3.5 数字与日期

- 数字系统有两种:阿拉伯-印度数字 ٠-٩ 和西文数字 0-9。Unicode CLDR 的默认值不同:`ar` 与 `ar-AE` 默认 0-9(latn);`ar-SA`、`ar-EG` 默认 ٠-٩(arab)([cldr-json](https://github.com/unicode-org/cldr-json),取数 2026-10-21)。CLDR 是区域库默认值,不代表本国网站习惯。
- 本套件口径:全页统一一种,不混用。`local_format.py --market ar` 检查混用。
- 日期例:٩ أكتوبر ٢٠٢٦。电话前缀:沙特 +966、阿联酋 +971、埃及 +20(`markets.json` 目前只配 +966)。

### 3.6 文案长度

- 旧稿称阿文文案比英文长约 20%。没有一手来源,按本套件口径保留余量:title 60 字符、description 155 字符、句长 15–20 词。Google 没有 title/description 固定字符上限,按显示宽度截断。
- 实测方法:把英文版与阿文版同一页放进 `parity_check.py`,用实际比值定本站的带宽(见检查清单)。

### 3.7 3arabizi

- 罗马化阿文(3arabizi)按音译规范化聚类,与原书写体当变体归组研究(本套件口径)。

## 四、AI-GEO

### 4.1 官方时间线

| 事件 | 日期 | 来源 |
|---|---|---|
| AI Overviews 扩到 200+ 国家与地区、40+ 语言,新增阿拉伯语 | **2025-05-20**(Google I/O) | [Google 官方博客](https://blog.google/products-and-platforms/products/search/ai-overview-expansion-may-2025-update/) |
| AI Mode 以英语扩到 180+ 国家与地区 | 2025-08-21 | 第三方报道([SEJ](https://www.searchenginejournal.com/google-ai-mode-adds-agentic-booking-expands-to-more-countries/554345/));具体国家以 Google 可用地区页为准 |
| AI Mode 新增 35+ 语言、40+ 国家与地区,总计 200+ | **2025-10-07** | [Google 官方博客](https://blog.google/products-and-platforms/products/search/ai-mode-expands-languages-locations/);阿拉伯语在新增语言内([Arab News](https://www.arabnews.com/media/google-expands-ai-mode-to-arabic-and-35-other-languages-2618104),称 Modern Standard Arabic) |
| Search Console 生成式 AI 表现报告 | [日期见事实表](../overview/facts.md#gsc-genai) | 先给部分站点,后对全球开放;2026-12-01 起给点击、展示、CTR,按页面、国家、设备、日期 |

- 旧稿写 AI Mode 阿语上线为 2025-10-08。官方博客页是 2025-10-07;CNET 等按时区报 10-08。
- AIO 触发率:Ahrefs 研究称 AIO 出现在 20.5% 的 SERP(29,991,998 / 146,122,391),数据为 **2025-09 桌面端**,页面未写国家与语言([Ahrefs,2025-11-10](https://ahrefs.com/blog/ai-overview-triggers/))。旧稿写「全球口径」,页面无此说明,改为「桌面、2025-09、地区未注明」。这个数字不能代表阿语 SERP。

### 4.2 阿英引用池差异(第三方研究,厂商自测)

- VOCTOS(一家提供 GEO 服务的机构)的沙特医疗问题研究:40 组配对问题,同时用海湾口语阿语和英语提问 Google **AI Mode**(未登录),收集于 2026-09-09/10,共 753 条引用,配对答案的平均域名重叠 **0.149**,14/40 组零重叠。这是中期发布,面板仍在收集,作者自己写区间应当宽([研究页](https://www.voctos.com/research/arabic-vs-english-ai-citations/))。
- VOCTOS 另一项:8 组配对(共 16 个提示词),埃及住宅 IP,桌面,AI Overviews,2026-08-17。阿语 AIO 引用 44 条、无一条来自目录站或第三方榜单;英语 AIO 引用 43 条、其中 8 条来自目录站和榜单([研究页](https://www.voctos.com/blog/arabic-vs-english-ai-overview-citations/))。旧稿写「16 组」,实为 8 组配对。
- 样本小、单一机构、单次采集。结论按方向性使用:英文版被引不能推出阿语版被引,阿语 GEO 要用阿语提示单独测。

### 4.3 引用经济学

- Seer Interactive 2026-04 研究:53 个品牌、547 万追踪查询、24.3 亿自然展示,数据期 2025-01 至 2026-02。被 AIO 引用的品牌,每展示的自然点击比未被引用的高 **120%**,但仍比无 AIO 的结果低 **38%**([Seer](https://www.seerinteractive.com/insights/aio-impact-on-google-ctr-2026-update))。样本不是阿语站点。把数字当英语主导市场的参考。

### 4.4 MSA 与方言

- GPTAraEval(arXiv:2305.14976,2023-05)在 44 个任务、60+ 数据集上评估 ChatGPT 的阿语表现,含方言。DialectalArabicMMLU(arXiv:2510.27543,2025-10)提供 5 种方言(叙利亚、埃及、阿联酋、沙特、摩洛哥)的 1.5 万对问答基准。两篇论文用于「方言评测弱于 MSA」的方向判断;具体差距以论文表格为准,本文件不引用单个数字。
- 方言页的 AI 引用预期单独校准,不与 MSA 页混算。

### 4.5 主权助手(观察项)

| 模型 | 主体 | 已核事实 |
|---|---|---|
| Fanar | 卡塔尔 QCRI/HBKU | Fanar-2-27B-Instruct 在 Hugging Face 创建于 2026-03-16,许可证 Apache-2.0(HF API 取数 2026-10-21);论文 arXiv:2603.16397 |
| ALLaM | 沙特 HUMAIN | HUMAIN Chat 由 ALLaM 34B 驱动,2025-08-25 上线([HUMAIN 公告](https://www.humain.com/en/news/humain-chat-launch)) |
| Jais | G42/Core42 | Jais-30B 使用 1,260 亿阿语 token 训练([G42,2023-11](https://www.g42.ai/resources/publications/Jais-30B)) |

- 旧稿「Jais 2026 最强阿语本地模型」和 Mistral Saba 一行无一手来源,已删。
- 本土助手是观察项,不是必做项。

### 4.6 测量与技术红旗

- 测量协议(本套件口径):50 个查询 × 预期标注 × 14 天重测;三源:GSC 生成式 AI 表现报告、GA4 AI 来源正则、服务器日志。App 内打开无 referrer,所以测得值是下界。
- **Cloudflare 2026-09-15 新默认**([Cloudflare 官方博客,2026-07-01](https://blog.cloudflare.com/content-independence-day-ai-options)):新接入的域名,训练类与代理类爬虫在**有广告的页面**默认封禁,搜索类默认放行。同时,多用途爬虫(Googlebot、Applebot、Bingbot)按其**全部用途**判定,**已选择封禁「训练」的客户**会连带封到这些爬虫。客户可在 2026-09-15 前在安全设置里选择「训练爬虫不变」。做法:在 Cloudflare 后台查「AI 流量」设置,再用 `robots_posture.py` 看实际 robots 与 Cloudflare 注入。

## 五、文化日历

### 5.1 Ramadan

- 乌姆库拉历换算(`hijridate` 库,取数 2026-10-21):1 Ramadan 1447 = 2026-02-18;**1 Ramadan 1448 = 2027-02-08**;1 Shawwal 1448(开斋节) = 2027-03-09。实际日期按月亮观测官方公布为准,可能差一天。旧稿「Eid ≈ 2027-03-10」与此差一天,以官方公告为准。
- 内容弧的发布窗口(Iftar 后、Taraweeh 后、Suhoor)和提前 4–6 周上线是本套件口径。

### 5.2 官方折扣季

- 沙特商务部「تخفيضات رمضان」2026 年:2026-02-01(13 Sha'ban 1447)至 2026-03-26(7 Shawwal 1447),共 54 天,线上店也适用([商务部公告,2026-01-28](https://mc.gov.sa/ar/mediacenter/News/Pages/28-01-26-01.aspx);折扣需持牌,见[电子折扣系统](https://sales.mc.gov.sa/home))。
- 2027 年的季节日期尚未公布。按 13 Sha'ban 1448 = 2027-01-21 估算起点,按 7 Shawwal 1448 = 2027-03-15 估算终点,公告后以商务部为准(本套件估算)。

### 5.3 年度主轴

- 旅游季、White Friday(11 月)、国庆(沙特 09-23、阿联酋 12-02)、返校(8 月末)是本套件排期假设,用自家 GSC 的月度曲线确认。

## 六、红旗与法规

- **Arabizi**:既有阿语用拉丁字母音译,也有英文品牌名打成阿文字母。当变体聚类处理,不当独立意图建页,也不当噪音丢弃(本套件口径)。
- **阿联酋广告主许可证**(UAE Media Council):依据 Federal Decree-Law 55/2023 与 Council 主席 2025 年第 3 号决定。个人在社交媒体上做广告内容,无论是否收费,都须持证;为自己或自己拥有的公司的产品在个人账号上做广告是豁免项([官方页](https://uaemc.gov.ae/en/%D8%AA%D8%B5%D8%B1%D9%8A%D8%AD-%D9%85%D8%B9%D9%84%D9%86/)、[官方指南 PDF](https://uaemc.gov.ae/wp-content/uploads/2025/08/Advertiser-Guide.pdf))。生效日:律所资料写 2026-02-01(截止日 2026-01-31);罚款「AED 10,000」只在媒体报道里见到,官方页未读到,先写「未核」。旧稿「含个人账号」说得过宽,以豁免项为准。
- **沙特 GAMR**:旧稿称上线前要过 GAMR「广告词表」。本次没找到官方词表,先写「内容标准以 GAMR 官网为准」。
- **沙特 PDPL**:Royal Decree M/19(2021-09-16),经 M/148(2023-03-27)修订,2023-09-14 生效,多数控制者有至 2024-09-14 的过渡期;监管机构是 SDAIA;境内适用,部分情形域外适用([DLA Piper 汇总](https://www.dlapiperdataprotection.com/?c=SA))。要判断是否适用,看你是否处理沙特境内个人数据。
- **阿联酋 PDPL**:Federal Decree-Law 45/2021,2022-01-02 生效;适用于全部或部分通过电子系统处理个人数据,境内外均可([u.ae 官方页](https://u.ae/en/about-the-uae/digital-uae/data/data-protection-laws))。自贸区(如 DIFC)另有法律。
- 以上是适用范围提示,不是法律意见;上线前请本地法务确认。
- **机翻镜像**:机器翻译镜像页不会因翻译而自动获得引用;VOCTOS 等从业者把它列为反模式(第三方,无对照实验)。做法:原生阿语写作,逐页比较。
- **单一「阿语市场」思维**:沙特、阿联酋、埃及用词与语域不同。内容分国时再分 hreflang(见 3.1)。
- **平台误区**:Salla、Zid 需要手动补技术 SEO 面(见二)。

## 七、工具

| 功能 | 工具 | 注 |
|---|---|---|
| 关键词 | Google Keyword Planner | 阿语数据覆盖以实际账号导出为准;Ahrefs/Semrush 阿语数据厚度未核 |
| 关键词扩展 | Google/YouTube 阿语 suggest | 免费的方言语料源 |
| 正字归一 | `tnkeeh`(PyPI) | 见 3.4 |
| 电商 SEO | Salla 后台「تحسينات SEO」 | 平台不代做技术 SEO |
| AI 测量 | GSC 生成式 AI 表现报告 + GA4 AI 来源正则 | 50 查询 × 14 天协议 |

(旧稿的 Ajebhom、TenKeyword、Khamsat、Backlinkat、RankX 条目无一手来源或属买链价带,已删。)

## 上线检查清单

| # | 检查什么 | 怎么查 | 通过/失败判据 |
|---|---|---|---|
| 1 | `dir="rtl"` 与双向隔离 | `python3 scripts/market_lint.py --market ar <html文件> --url <URL> --report` | `ar_rtl` ✓;`ar_bidi` 无裸 LTR 标点 WARN。`site_audit.py` 不查 RTL,不能单独使用 |
| 2 | 数字系统统一 | `python3 scripts/local_format.py --market ar "<页面样本文本>"` | 无「数字混用」✗ |
| 3 | 逻辑 CSS | 先 `curl -sO <CSS URL>`,再 `rg -c -e margin-left -e margin-right -e padding-left -e padding-right <CSS文件>` | 命中数为 0,或逐条人工确认是有意的 |
| 4 | hreflang 互指 | `python3 scripts/hreflang_cluster.py <ar URL> <ar-SA URL> <ar-AE URL> <en URL>` | 互指完整;码为 ar、ar-SA、ar-AE、ar-EG 等合法码 |
| 5 | 头部元素 | `python3 scripts/head_check.py <URL> --market ar` | 无 ERROR;viewport 与 charset 在前 |
| 6 | title/description | `python3 scripts/site_audit.py <URL> --market ar --json` | 本套件口径:title ≤60、description 77–155 字符 |
| 7 | 中英长度比 | `python3 scripts/parity_check.py --source en.html --target ar.html --market ar` | 比值落在带内;带宽以本站实测为准 |
| 8 | AI 爬虫放行与 Cloudflare | `python3 scripts/robots_posture.py https://<域名>/robots.txt --signal visibility`;再看 Cloudflare 后台 AI 流量设置 | 搜索类与用户类爬虫 allowed;Googlebot 与 Bingbot 未被「训练封禁」连带封 |
| 9 | llms.txt(可选) | `python3 scripts/llmstxt.py check https://<域名>` | 存在时 `validate` 通过(注意 UTF-8 BOM 会让校验器误报,见下) |
| 10 | 阿语 GEO 测试 | 用阿语提示在 AI Mode/ChatGPT 各跑 50 个查询,14 天后重跑 | 记录被引域名;与英文提示结果分开存档 |
| 11 | GSC 生成式 AI 报告 | Search Console → 生成式 AI 表现报告(若已开放) | 记录阿语页展示;未开放则用 GA4 AI 来源正则 |
| 12 | 合规预审 | 阿联酋:红人/联盟是否持 Advertiser Permit;沙特:对照 GAMR 官网内容标准 | 红人合同附证号;预审在内容生产之前 |

## 本地实测(2026-10-09)

> 脚本口径 2026-10-21 已改:twitter:* 与 OG 重复只记 INFO;缺 H1/描述为 WARN。下面的 ERROR 数是旧口径结果,复测会不同。

### 真实站验证(youm7.com / aljazeera.net × site_audit + llmstxt check + head_check)

- `site_audit --market ar`:youm7 — title 12/60 字符(纯品牌名)、desc 120/155 ✓、1 H1、440+ 链接、跳级 h2→h4、robots.txt 四个 AI 检索爬虫全放行;aljazeera — title 38/60 ✓、desc 143/155 ✓、robots.txt 禁 ChatGPT-User 与 PerplexityBot(2/4;OAI-SearchBot、Claude-SearchBot 放行)。
- `llmstxt check`:youm7 `/llms.txt` 返回 200,阿语 llms.txt(H1 + 引文摘要 + 10 个阿语 H2 节 + 11 链接);aljazeera 无。
- `head_check`(旧口径):youm7 — 5 ERROR(fb:app_id、twitter:* 三条、mask-icon)且 viewport 在 title 后;aljazeera — 8 ERROR(x-ua-compatible、twitter:* 七条)。charset 均在前 65 字节 ✓。
- **RTL 检查(market_lint.py)**:`--market ar --url` 直跑 youm7 — `ar_rtl` ✓(dir="rtl"、阿文占比 99%),`ar_bidi` WARN(裸 LTR 标点 4 处),数字检查 ✓(全站西文 0-9)。`site_audit.py` 不含 RTL、双向隔离、数字混用检查。
- **llmstxt.py validate 的 BOM 误报**:youm7 的 llms.txt 带 UTF-8 BOM,`validate` 同时误报「缺 H1」和「含 Unicode 水印字符」。引用该站状态时记「在场但校验器误报」。
- 单次观察:海湾头部(aljazeera)封 2/4 AI 检索爬虫,埃及头部(youm7)全放行并有 llms.txt。两站不能代表各国头部。
- 两站对非浏览器 UA 均放行;`sitemap.xml` 均不可达(INFO)。

## 维护

- 复审周期 **90 天**,下一次 **2027-01-09**(以 `scripts/markets.json` 的 `markets.ar.review_cycle` 为准)。
- 触发即复审:GAMR、TDRA、UAE Media Council 公告;StatCounter SA 月度份额;Google 官方 AIO/AI Mode 语言扩展公告;Cloudflare AI 爬虫策略变更;沙特商务部折扣季日历(2027 年季节公告后核对)。
- 监管与罚则、文化日历先于份额类数字过期。
- 头部站点姿态是当日快照,复审时重跑 `robots_posture.py`。

## 建议(需要别处配合,本文件不改)

| 键路径 | 现值 | 应改值 | 来源 |
|---|---|---|---|
| `scripts/markets.json` → `markets.ar.hreflang_codes` | `["ar","ar-SA","ar-EG","ar-AE"]` | 保留;文档说明「ar 为兜底,国码在内容分国时才加」 | Google 多语言文档 |
| `markets.ar.formats.phone_prefix` | `+966` | 若多国共用,补 `+971`、`+20` 或在 notes 说明 | 国家区号 |
| `markets.ar.formats.number` | 「٠١٢٣٤٥٦٧٨٩ 或 0-9,全页统一不混用」 | 保留,notes 补「CLDR 默认:ar/ar-AE=0-9;ar-SA/ar-EG=٠-٩」 | cldr-json |
| `markets.ar.special_checks[6]` | 「阿英引用池近不相交(0.149)——GEO 必须阿语提示单独跑」 | 加口径「VOCTOS,沙特医疗,AI Mode,40 组,2026-09,中期结果」 | VOCTOS 研究页 |
| `markets.ar.special_checks[7]` | 「Cloudflare 2026-09 默认封训练可连带封 Googlebot」 | 改「选择封训练的客户会连带封多用途爬虫;2026-09-15 起新域名在广告页默认封训练与代理类」 | Cloudflare 官方博客 |
| `markets.ar.special_checks[8]` | 「Ramadan 2027≈02-08~03-08 对齐 54 天官方折扣季」 | 改「Ramadan 2027 ≈ 02-08 起;54 天是 2026 年季节长度,2027 年待公告」 | 商务部 2026-01-28 公告 |
| `markets.ar.special_checks[9]` | 「UAE 广告主许可证 2026-01 强制(罚 AED 10,000)」 | 改「UAE Advertiser Permit:2026-02-01 起(截止 01-31);豁免:个人账号推广自有产品;罚款数额未核」 | uaemc.gov.ae、Lexology |
| `markets.ar.review_cycle.signals[1]` | 「StatCounter SA 月度份额(连续 2 月 >1pp 漂移触发)」 | 保留(SA 12 月区间 94.55–96.05) | StatCounter |
| `markets.ar.title_limit.note` / `desc_limit.note` | 「阿文文案比英文膨胀 ~20%」 | 改「本套件口径,未核;以 parity_check 实测为准」 | 无一手来源 |
