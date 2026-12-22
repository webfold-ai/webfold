<!--

Adapted from everyinfra/seo-skills (https://github.com/everyinfra/seo-skills) at commit c8395223017149886d3af1f6855005745abe1882,
Apache-2.0, Copyright 2026 EveryInfra. Lifted into the webfold skills package
(item 782); carried as the upstream's own text with the upstream NOTICE's
linked-only third-party policy preserved. See skills/seo-suite/NOTICE and
webfold THIRD-PARTY-NOTICES.md.

-->
# {答案式标题,例:"竞品 A 靠 3 倍内容量压制,但其流量 70% 集中在信息型长尾——对位切入商业调研簇可避开正面战"}

_For: {决策人} · Date: {YYYY-MM-DD} · Market: {目标市场/语言} · Competitors: {N 家,按 SERP 反复出现选} · Data pulled: {日期+数据源}_

> 多市场站点:逐市场各出一份本报告,不合并。竞品按同市场同语言取,市场差异规则见 references/overview/multilingual-workflow.md。

## The answer

{一段独立成立:竞争格局一句话(谁主导、靠什么)+ 我们最强优势与最大弱项 + 建议的主攻位 + 置信度。只读这段的人不会错。}

## Key numbers

| 指标 | 我们 | 竞品 A | 竞品 B | 竞品 C | 判定 |
|---|---|---|---|---|---|
| 估算自然流量/月 | {} | {} | {} | {} | 第三方估算,仅同工具同日期比较;自己的站用 GSC 第一方数据,不用估算值 |
| 排名前 10 的关键词数 | {} | {} | {} | {} | |
| 引荐域数 | {} | {} | {} | {} | |
| 索引页数量级 | {} | {} | {} | {} | |
| 品牌词月搜索量 | {} | {} | {} | {} | 品牌强度代理指标 |

## Competitor Cards(每家一张)

**{竞品 A}** — 类型:{直接竞品/媒体/社区/工具站}
- 流量结构:信息型 {}% / 商业调研 {}% / 交易 {}% / 品牌 {}%;主力页面类型 {博客/对比页/工具页}
- 内容策略:{更新频率、集群打法、主打形式、权威信号(作者/一手数据)}
- 强项:{有证据的优势,注明证据类型:实测/公开评价/文档}
- 弱项:{可核查的限制与常见抱怨,附来源}
- 对我们的威胁度:{高/中/低+一句话}

**{竞品 B}** — …(同结构)

**{竞品 C}** — …(同结构)

诚实原则:每条事实有来源 URL 与核对日期;标明证据类型(对方自述/第三方评价/我们实测/推断);推断不写成事实。

## Head-to-Head(对位表)

| Area | You | Competitor A | Competitor B | Gap(对我们) | Priority |
|---|---|---|---|---|---|
| {内容覆盖广度} |  |  |  | {领先/持平/落后+幅度} |  |
| {内容深度/形式} |  |  |  |  |  |
| {外链权威} |  |  |  |  |  |
| {技术健康(CWV/索引)} |  |  |  |  |  |
| {品牌与实体信号} |  |  |  |  |  |
| {价格/产品定位} |  |  |  |  |  |

## Battlecard 雏形

汇总到一张可交给内容/销售团队的卡,完整栏目见 references/research/battlecard-template.md。

| 栏目 | 竞品 A | 竞品 B |
|---|---|---|
| 自述定位(来源+日期) |  |  |
| 最适合谁(承认的强项) |  |  |
| 我们更好的地方+可展示证据 |  |  |
| 价格对照(套餐/地区/版本,未公开写"未公开") |  |  |

## Recommended Actions

1. {主攻位:哪个簇/哪种形式,为什么避开了对方强项}
2.
3.

## 检查清单(逐项:检查什么 → 怎么查 → 通过/失败)

| # | 检查什么 | 怎么查 | 通过 / 失败 |
|---|---|---|---|
| 1 | 竞品来自 SERP 频次 | 目标查询前 10 条 URL 存成 urls.txt,`cut -d/ -f3 urls.txt \| sort \| uniq -c \| sort -rn \| head`;拿不准是否真搜索对手时 `python3 scripts/serp_overlap.py input.csv` | 通过:名单按出现次数排序。失败:按业务直觉选 |
| 2 | 同源同日数据 | 看 Data pulled | 通过:同工具同日期。失败:混用 → 只写方向 |
| 3 | 每条事实有来源与核对日期 | 读 Competitor Cards 每行 | 通过:有 URL + 日期 + 证据类型(对方自述/第三方评价/我们实测/推断)。失败:缺任一,或推断写成事实 |
| 4 | 技术健康对比用字段数据 | `python3 scripts/field_data.py --url 竞品URL --strategy both --json`(CrUX 公开数据;需 key) | 通过:LCP/INP/CLS 的 p75 来自 CrUX。失败:只有 Lighthouse 分数 |
| 5 | 价格有核对日期 | 打开竞品定价页,记套餐、地区、日期 | 通过:有日期,未公开写「未公开」。失败:凭记忆 |
| 6 | 威胁度判定写依据 | 读 Cards 的「威胁度」行 | 通过:每个判定带一句依据。失败:只有「高/中/低」 |

## What could change this conclusion

- {数据缺口:对手流量/关键词数为第三方估算,Search Console 只含自己的站,同工具同日期内才可比;Google 说第三方工具拿不到其内部排名数据,用工具不保证排名([官方](https://developers.google.com/search/docs/fundamentals/third-party-seo),核对 2026-10-21)}
- {仅相关非因果:对手内容多≠内容量是胜负手;能定案的验证:按 content-gap-output 选 1 簇对位实测 60 天}
- {样本局限:按 SERP 选 {} 家,漏掉新兴对手/付费墙后的玩家}
- {继承假设:威胁度与 Gap 判定基于 {} 规则}

## Method Notes

- 数据源与抓取时间:{商业 SEO 工具+官网+公开评价+日期}。已知坑:{不同工具的估算不可互比;对手定价页随时会改,注明核对日期}。数字缺失写 [要追加: 数据源],禁编造。
- 符号:Gap 判定"领先/持平/落后"需附幅度或来源;证据类型四分法见 battlecard-template.md。
- 对外使用对照内容前按所在市场的比较广告法规确认(法律事项由法务判断,本模板不给结论)。
