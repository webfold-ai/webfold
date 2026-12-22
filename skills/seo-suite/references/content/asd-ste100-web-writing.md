<!--

Adapted from everyinfra/seo-skills (https://github.com/everyinfra/seo-skills) at commit c8395223017149886d3af1f6855005745abe1882,
Apache-2.0, Copyright 2026 EveryInfra. Lifted into the webfold skills package
(item 782); carried as the upstream's own text with the upstream NOTICE's
linked-only third-party policy preserved. See skills/seo-suite/NOTICE and
webfold THIRD-PARTY-NOTICES.md.

-->
# ASD-STE100 网页写法：短句、一句一事、主动语态、术语一致

> 建立于 2026-10-18；一手来源复核于 2026-10-21（官网 About／FAQ、TechScribe 规则表与分析页、SKYbrary、Wikipedia 重新打开读过）。
> 规范版本：**ASD-STE100 Issue 9**，2025-01-15 发布。官方说明这一版从 specification 改为 international standard，
> 副标题为 "Standard for Technical Documentation"；下一版 Issue 10 计划 2028-01 发布（[官网 About](https://asd-ste100.org/about_STE.html)、[官网 FAQ](https://asd-ste100.org/STE_faq.html)）。
> 规范免费，但要在官网填表申请 PDF。本文没有取得规范全文。规则编号和数字用官网公开页与可信二手资料交叉核：
> [TechScribe 术语检查器的 Issue 9 规则表](https://simplified-english.co.uk/rules-ste9.html)与[分析页](https://simplified-english.co.uk/analysis.html)（STE 检查工具厂商）、
> [SKYbrary](https://skybrary.aero/articles/simplified-technical-english-ste)、[Wikipedia](https://en.wikipedia.org/wiki/Simplified_Technical_English)。每条规则的出处见第二节。
> 本文只管「怎么写」。GEO 证据边界以 [geo-evidence.md](geo-evidence.md) 为准；空话和套话见 [ai-writing-detection.md](ai-writing-detection.md)。

## 一、STE 是什么，网页能借用什么

- STE 是受控自然语言，最早用于航空维修手册。它由两部分组成：53 条写作规则（9 节）和受控词典。词典约 900 个批准词，每个词一个意思、一个词性；另列约 1,200 个不批准词及替代词（官网 About）。
- 规则把文本分成两类：**程序**（procedure，让读者做事）和**描述**（description，告诉读者是什么）。两类的句长上限不同。
- 官网 FAQ 说：STE 不是为通用写作设计的；但短句、一句一个主题、主动语态这些原则可以用在其他写作场景，任何人都可以在一般文档里用 STE 的原则。网页文案按这个口径**借用原则**，不宣称「符合 STE」。
- 官网 FAQ 还说：任何工具都不能替代规范本身；ASD 和 STEMG 不认可、不认证任何自称「完全合规」的工具。所以本套件的机检只叫「STE 近似检查」。
- STE 只针对英语，批准词的意思和拼写以美式英语和 Merriam-Webster 词典为准（官网 FAQ；规则 1.14）。中文、西语等语言只借用原则，本文对它们的要求都是**本套件口径，非 STE 规范**。面向英国等市场的英文页按当地拼写，这是对 1.14 的有意偏离（本套件口径）。

## 二、与网页相关的规则（Issue 9）

「状态」列：**官方**＝官网公开页读到；**二手交叉**＝两个以上可信二手来源一致；**二手单源**＝只有一个可信二手来源。

| 规则 | 内容（转述） | 状态与出处 |
|---|---|---|
| 5.1 | 程序句短：每句最多 **20 词** | 二手交叉：TechScribe 分析页（标 5.1）、SKYbrary、Wikipedia |
| 6.3 | 描述句短：每句最多 **25 词** | 二手交叉：TechScribe 分析页（标 6.3）、SKYbrary、Wikipedia |
| 段落规则 | 一段只写一个主题；每段最多 **6 句** | 二手交叉：SKYbrary、Wikipedia；**所在节和规则编号未核** |
| 5.2 | 一句只写一个指令，除非几个动作同时发生 | 二手交叉：TechScribe 规则表、SKYbrary、Wikipedia |
| 5.3 | 指令用祈使句 | 官方：官网 FAQ（程序用祈使形式）；规则号见 TechScribe 规则表 |
| 3.6 | 用主动语态；描述中只有动作者未知时才可用被动 | 二手单源：TechScribe 规则表；官网 FAQ 有同义说明 |
| 4.2 | 不为缩短句子而省略词，不用缩写形式（don't、isn't） | 省略词：二手交叉（TechScribe、SKYbrary、Wikipedia）；缩写形式：二手单源（TechScribe） |
| 4.3 | 复杂内容用竖排列表 | 二手交叉：TechScribe 规则表、Wikipedia |
| 2.1 | 多词名词最多 3 个名词 | 二手交叉：TechScribe 规则表（Issue 9 措辞）、Wikipedia（写作「3 个词」） |
| 1.11 | 同一事物不用不同的技术名词 | 二手单源：TechScribe 规则表 |
| 9.4 | 选择术语和措辞时保持一致 | 二手单源：TechScribe 规则表 |
| 7.2 | 安全说明以清楚的命令或条件开头 | 二手交叉：TechScribe 规则表、SKYbrary |
| 8.1 | 不用分号 | 二手单源：TechScribe 规则表 |
| 8.4–8.7 | 计词：竖排列表前的冒号算句号；括号内文本算 1 词；8.6 所列元素各算 1 词；连字符词算 1 词 | 二手单源：TechScribe 规则表；8.6 的完整清单未核，TechScribe 举例有引号内文本、带单位的数字 |
| —— | 工作步骤里读者必须先知道的条件，放在句首 | 官方：官网 FAQ（未给规则号） |
| —— | 一个词一个意思一个词性；同义词只选一个（例：用 start，不用 begin） | 官方：官网 FAQ |

## 三、网页元素怎么用（本套件口径）

| 网页元素 | 按哪类写 | 借用的规则 | 写法要点 |
|---|---|---|---|
| 产品页首段 | 描述 | 6.3、段落规则、3.6、1.11 | 第一句写「它是什么、给谁用」；第二句写一个可核对的事实；需要时写「它不做什么」 |
| 接口文档：参数说明 | 描述 | 6.3、1.11、9.4 | 参数名、界面标签、错误码与代码里一字不差；一个参数一句定义 |
| 接口文档：调用步骤 | 程序 | 5.1、5.2、5.3、4.3 | 编号列表；每步一个祈使句；条件放句首 |
| title、H1、H2 | 不是句子，STE 无直接规则 | 一个主题 | 写成页面内容的描述性摘要，不夸张（[Google 有用内容自查](https://developers.google.com/search/docs/fundamentals/creating-helpful-content)） |
| 错误信息 | 先描述，后程序 | 6.3、5.1、5.2、条件句首 | 第一句说发生了什么；然后给步骤；不用 "Oops" 一类不带信息的词 |
| FAQ | 问题一句；答案先描述，有步骤时用程序 | 6.3、5.1、4.3 | 答案第一句直接回答；操作写成编号步骤 |
| 中文、西语等 | 借用原则 | 短句、一句一事、主动、术语一致、不用模糊词 | 句长阈值沿用 `scripts/markets.json` 的 `sentence_ideal`（market_lint 同源），不自造第二套数字 |

## 四、和 SEO/GEO 的关系：只写有依据的部分

- Google 有用内容自查列出的问题包括：内容有没有拼写或文体问题；是不是写得草率；标题是否给出描述性摘要、是否夸张。质量评估员看主要内容时，「技能」一项举的例子包括清楚的写作（[有用内容文档](https://developers.google.com/search/docs/fundamentals/creating-helpful-content)，核对 2026-10-21）。
- Google 生成式 AI 功能指南要求内容写得好、容易读，用段落、小节和标题组织。同一份指南也说：**不需要为生成式 AI 搜索用特定写法改写内容**，也没有理想页长（[AI 功能优化指南](https://developers.google.com/search/docs/fundamentals/ai-optimization-guide)，2026-07-10 更新，核对 2026-10-21）。
- STE 官方说受控文本更容易翻译，包括机器翻译和大模型翻译（官网 FAQ）。这是翻译上的收益，不是搜索上的收益。
- **没有实证**：截至 2026-10-21，没有找到 STE 或其他受控语言提升 Google 排名或 AI 引用的对照研究。不要写「用 STE 能提升排名或 AI 引用」。STE 的价值是读者更快、更准确地理解，这是工程价值，与 geo-evidence.md 第三节的口径一致。

## 五、检查清单

每条写「检查什么 → 怎么查 → 通过／失败」。能机检的项统一跑 `python3 scripts/ste_lint.py page.html --lang en --json`（口径见第六节），按下面各项列出的 `rule` 看结果；输入也可以是纯文本或 Markdown。`rg` 命令用于快速抽查。

1. **英文句长** → `python3 scripts/ste_lint.py page.html --lang en --json` 的 STE-LEN-P、STE-LEN-D。自动分类判不准时，用 `--kind procedure` 或 `--kind description` 指定。不要用 `market_lint.py --market en` 代替：它对超过 20 词的句子一律告警，不区分程序和描述。→ 通过：程序句 ≤20 词，描述句 ≤25 词（计词按 8.4–8.7）；失败：任一句超限。
2. **段落句数** → `ste_lint.py` 的 STE-PARA 数句数；「一个主题」要人工判。→ 通过：描述段 ≤6 句且只有一个主题；失败：超过 6 句，或一段讲两件事。
3. **一句一个指令** → `ste_lint.py` 的 STE-ONE（启发式）列出候选；人工读每个编号步骤，找 "and then"、", then" 和「然后」「再」连起来的两个动作。→ 通过：每步一个动作，同时发生的动作除外；失败：一步里有两个先后动作。
4. **主动语态** → `ste_lint.py` 的 STE-PASSIVE（程序句 WARN，描述句 INFO）。快速抽查：英文 `rg -nP "\b(am|is|are|was|were|be|been|being)\s+(\w+ly\s+)?\w+(ed|en)\b" page.txt`（只抓规则变化的过去分词；sent、made、built 这类不规则形式漏报）；中文：`rg -n "被" page.txt`。→ 通过：程序句没有被动；描述句的被动只用于动作者未知的情况；失败：程序句用了被动。命中只是候选，"The wires are disconnected." 这类句子里的过去分词可能是形容词（STE 3.3 的例子；TechScribe 说明它的检查器不区分这两种用法），要人工判。
5. **术语一致** → 先写术语表（首选写法和禁用变体），跑 `python3 scripts/ste_lint.py page.html --lang en --glossary terms.csv --json`（STE-TERM）；没有术语表时看 STE-TERM-VAR（范围窄，见第六节「实现口径」）。快速抽查： `rg -oi "api[ -]?key" page.txt | sort | uniq -c`。→ 通过：每个概念只有一种写法，和界面、代码一致；失败：同一概念出现两种以上写法。
6. **营销词和空话** → `ste_lint.py` 的 STE-MKT，或 `python3 scripts/market_lint.py --market en page.txt`（同一份 `markets.json` 营销词表，>3 处告警）；`python3 scripts/text_metrics.py --market en < page.txt`（slop 词表）。→ 通过：每个形容词都有可核对的事实支撑；失败：营销词超过 3 处，或有无法核对的夸张说法（本套件口径）。
7. **缩写形式** → `ste_lint.py` 的 STE-CONTR；快速抽查 `rg -nP "\b\w+(n't|'re|'ve|'ll|'m|'d)\b|\b(it|that|there|what|here|let)'s\b" page.txt`。→ 通过：接口文档和错误信息里没有缩写形式；失败：有。营销页可以按品牌语气保留（本套件口径）。
8. **分号** → `ste_lint.py` 的 STE-SEMI；快速抽查 `rg -n ";" page.txt`（中文查「；」）。→ 通过：正文没有分号，拆成两句；失败：有分号。代码示例不算：`<pre>`、HTML 行内 `<code>` 和 Markdown 代码块已跳过；Markdown 反引号行内代码里的分号仍会被报，人工排除。
9. **条件放句首** → `ste_lint.py` 的 STE-COND 列出候选；人工读每个步骤，找写在动作后面的 if、when、unless 和「如果」「当」。→ 通过：条件在前，动作在后；失败：读者做完动作才读到条件。
10. **竖排列表** → 人工检查含三个以上并列项或三个以上步骤的句子。→ 通过：写成列表；失败：挤在一个长句里。
11. **批准词** → 不机检。STE 词典受 ASD 版权保护，本套件不内置。需要严格合规时用商业检查器（ASD 不认证任何工具），并请受过 STE 培训的人审。→ 只做原则借用的页面，此项记 N/A。

## 六、脚本：`scripts/ste_lint.py`

已实现：`scripts/ste_lint.py`，测试 `tests/test_ste_lint.py`（期望值按下文「测试期望值的来源」构造），已登记能力矩阵。参数以 `python3 scripts/ste_lint.py --help` 为准；本节与 `--help` 不一致时，以 `--help` 为准。

**输入**

- `python3 scripts/ste_lint.py FILE [--lang en|zh|es|…] [--kind auto|procedure|description] [--glossary terms.csv] [--json] [--fail-on fail|warn]`
- `FILE`：纯文本、Markdown 或 HTML，`-` 读标准输入。HTML 跳过 head（含 title）、script、style、pre、code、template、svg、noscript，按块级标签分块，每个列表项单独成块，h1–h6 不查。Markdown 跳过 ``` 代码块和 4 空格缩进代码，`#` 开头的标题不查；反引号行内代码不跳过（2026-10-18 按当前版本实测）。
- `--kind auto`：有序列表项判为程序；英文句子去掉句首条件从句后，第一个词在内置祈使动词表里，也判为程序；其余判为描述。
- `--glossary`：CSV，列为 `concept,preferred,forbidden`，`forbidden` 用 `|` 分隔。

**输出**

- `--json`：`{schema_version:1, tool:"ste_lint", standard:"ASD-STE100 Issue 9 (approximate checks)", file, lang, stats:{sentences, paragraphs, procedure, description, skipped_non_prose_blocks}, findings:[{rule, ref, severity, line, excerpt, measured, limit, kind}], summary:{fail, warn, info, manual:[…]}}`。
- 默认输出 markdown 报告，每条 finding 一行，末行打印汇总。报告和 JSON 都**不得**出现 "STE compliant" 一类结论，只写「近似检查」。
- 退出码：0＝无 FAIL；1＝有 FAIL（`--fail-on warn` 时 WARN 也算）；2＝输入或参数错误（与 market_lint 的 CRITICAL→1 同风格）。

**判定口径**

| rule | 检查 | 判定 | 严重度 | 出处 |
|---|---|---|---|---|
| STE-LEN-P | 程序句长 | 英文计词 >20 | FAIL | STE 5.1 |
| STE-LEN-D | 描述句长 | 英文计词 >25 | FAIL | STE 6.3 |
| STE-LEN-X | 非英语句长 | 超过 `markets.json` 该市场 `sentence_ideal.max`，单位同该字段 | WARN | 本套件口径（沿用 market_lint） |
| STE-PARA | 段落句数 | 描述段 >6 句（程序按列表逐句查） | 英文 FAIL；其他语言 WARN | STE 段落规则（编号未核） |
| STE-ONE | 一句多指令 | 程序句里两个祈使动词由 and、then、逗号或「然后」「再」连接 | WARN | STE 5.2（启发式） |
| STE-PASSIVE | 被动语态 | 英文：be 动词形式 +（可选 -ly 副词）+ 过去分词（-ed/-en 或内置不规则表）；中文：「被」+ 动词 | 程序句 WARN；描述句 INFO | STE 3.6；3.3 的形容词用法会误报 |
| STE-CONTR | 缩写形式 | n't、're、'm、'll、'd、've；'s 只查 it、that、there、what、here、let | WARN | STE 4.2 |
| STE-SEMI | 分号 | 正文出现 `;`（中文「；」）；HTML 实体和代码块不算 | WARN | STE 8.1；中文为本套件口径 |
| STE-COND | 条件后置 | 程序句中 if、when、unless（「如果」「当」）出现在第一个动词之后 | WARN | 官网 FAQ（条件放句首） |
| STE-TERM | 术语表违规 | 出现 `forbidden` 变体 | FAIL | STE 1.11、9.4 |
| STE-TERM-VAR | 未登记的写法变体 | 无术语表时，同一词组的连字符、空格、连写三种结构出现两种以上，且至少一种带连字符（范围见下文「实现口径」） | WARN | STE 9.4（启发式） |
| STE-MKT | 营销词 | 计数调用 `markets.json` 的 `marketing_words`，>3 处 | WARN | 本套件口径；Google 有用内容（标题不夸张） |
| STE-NOUN | 多词名词超过 3 个名词 | 需要词性标注，不机检 | MANUAL | STE 2.1 |
| STE-DICT | 批准词 | 词典受版权保护，不机检 | MANUAL | STE 1.1–1.3 |

**计词（英文）**：按空白切词；连字符词算 1 词（8.7）；括号内文本算 1 词（8.5）；引号内文本、带单位的数字（如 10 MB）算 1 词（8.6，按 TechScribe 的举例）；竖排列表前的冒号当句末（8.4）。小数点和常见缩写（e.g.、i.e.、vs.）不切句。中文按汉字计数，与 market_lint 的 zh 单位一致。

**实现口径**（对照 `scripts/ste_lint.py` 源码核对，2026-10-18）：

- **非文本块跳过**：一块里有 3 个以上 ISO 日期（`YYYY-MM-DD`，例如状态时间线、更新日志），或字母词不到全部词的一半（例如表格里的数字、代码片段），整块不查。中文块：汉字少于 4 个或不到全块 30% 时不查。跳过的块数记在 JSON 的 `stats.skipped_non_prose_blocks`。HTML 表格的每个单元格各算一块。
- **STE-TERM-VAR 的范围**：只看「词 + 连字符或空格 + 词」的两部分词组和它的连写形式（例：api-key、api key、apikey）。两部分都至少 3 个字符、以字母开头，且都不是 a、an、the、of、to、in、on、at、by、or、and、is、it、as 这类虚词。两部分都大写开头的连字符写法（Retry-After、X-Foo 这类 HTTP 头名）不算。只差大小写不算变体。变体组里至少一种写法带连字符才报。这是启发式，会漏报；没有连字符的同义写法（例如 sign in 与 log in）查不到，用 `--glossary` 管。

**不重复实现**：句长节奏（CV）和 slop 词留给 `text_metrics.py` 与 `market_lint.py`；不可见字符清理留给 `text_metrics.py --scrub`。

**测试期望值的来源**：只用规则原文给出的条件构造用例，不按实现反推。至少包括：20 词程序句不报、21 词报 FAIL（5.1）；25 词描述句不报、26 词报 FAIL（6.3）；括号内多词算 1 词（8.5）；"built-in" 算 1 词（8.7）；"The wires are disconnected." 只报 WARN（3.3 歧义例）；术语表禁用变体报 FAIL。

## 七、改前改后（虚构产品）

**例 1：英文产品页首段（描述）**

- 改前（1 句，32 词）：Acme Invoices is a revolutionary, cutting-edge invoicing platform that seamlessly empowers growing businesses to effortlessly streamline their entire billing workflow, so that invoices can be created, sent and tracked in no time.
- 改后（3 句，14／8／6 词）：Acme Invoices creates, sends, and tracks invoices for teams of 1 to 50 people. You can send an invoice in 3 steps. Acme Invoices does not process payroll.
- 改了什么：超过 25 词的描述句拆成三句（6.3）；删掉 4 个营销词（market_lint 实测命中 revolutionary、cutting-edge、seamless、effortless）；被动 "can be created, sent and tracked" 改成主动（3.6）；补一个可核对的数字和一条「不做什么」。

**例 2：英文错误信息与步骤（描述＋程序）**

- 改前：Oops! Something went wrong while your file was being uploaded. Please make sure that the file isn't larger than 10 MB and that it's saved as a CSV, and then try uploading it again or contact support if the problem persists.
- 改后：

  ```text
  Upload failed: the file is larger than 10 MB.
  1. Reduce the file to 10 MB or less.
  2. Save the file in CSV format.
  3. Upload the file again.
  If the upload fails again, send error code E-413 to support.
  ```

- 改了什么：30 词的指令句拆成 3 个编号步骤，每步 4–7 词（5.1、5.2）；去掉被动 "was being uploaded"（3.6）和缩写形式 isn't、it's（4.2）；条件 "if the problem persists" 移到句首（官网 FAQ）；"Oops" 换成具体原因。

**例 3：中文 FAQ 答案（本套件口径，非 STE 规范）**

- 改前（1 句，84 字；`ste_lint.py --lang zh` 实测报 STE-LEN-X：84 > 25）：如果您想要对账单进行导出的话，可以通过点击右上角的设置按钮，然后在弹出的菜单中选择导出功能，系统将会自动为您生成一份包含所有历史记录的 Excel 文件，非常方便快捷。
- 改后：

  ```text
  问：怎样导出账单？
  答：在「设置」里导出。
  1. 点击右上角的「设置」。
  2. 选择「导出」。
  系统生成一个 Excel 文件，包含全部历史账单。
  ```

- 改了什么：一句四件事拆成一问、一答、两步、一句结果，5 句，汉字数 7／7／8／4／16，`ste_lint.py --lang zh` 实测无命中；「然后」连接的两个动作拆开；界面标签加引号，与界面一字不差；删掉「非常方便快捷」这类无法核对的评价。

## 八、常见误区

- 把 STE 写成排名因素或 AI 引用手段。没有证据，见第四节。
- 机检全过就说「符合 STE」。STE 的词典和语法要求机器查不全，官方也不认证任何工具。
- 只看句长。把一句拆成三句，每句仍讲两件事，等于没改。
- 把论证段落拆碎。描述性内容可以用 25 词以内的句子把因果写完整，不必压到最短。
- 中文照搬英文词数。中文按字数计，阈值用 `markets.json` 的市场口径。

## 来源

核对日期均为 2026-10-21。

- 官方：[ASD-STE100 官网首页](https://www.asd-ste100.org/)、[About STE](https://asd-ste100.org/about_STE.html)（Issue 9、53 条规则、约 900 个批准词）、[FAQ](https://asd-ste100.org/STE_faq.html)（适用范围、被动语态、条件句首、工具不认证、翻译收益、Issue 10 计划）、[Downloads](https://asd-ste100.org/STE_downloads.html)（申请方式）。
- 二手（STE 工具厂商与行业资料）：[TechScribe Issue 9 规则表](https://simplified-english.co.uk/rules-ste9.html)、[TechScribe 分析页](https://simplified-english.co.uk/analysis.html)（5.1 的 20 词、6.3 的 25 词、计词规则、被动语态歧义）、[TechScribe Issue 8 规则表（存档）](https://simplified-english.co.uk/rules-ste8.html)、[SKYbrary](https://skybrary.aero/articles/simplified-technical-english-ste)、[Wikipedia](https://en.wikipedia.org/wiki/Simplified_Technical_English)、[tcworld：Issue 9 变化](https://www.tcworld.info/e-magazine/column/asd-ste100-issue-9-setting-a-standard-for-technical-documentation)。
- Google：[有用、可靠、以人为本的内容](https://developers.google.com/search/docs/fundamentals/creating-helpful-content)、[生成式 AI 功能优化指南](https://developers.google.com/search/docs/fundamentals/ai-optimization-guide)。
