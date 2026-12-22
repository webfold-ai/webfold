<!--

Adapted from everyinfra/seo-skills (https://github.com/everyinfra/seo-skills) at commit c8395223017149886d3af1f6855005745abe1882,
Apache-2.0, Copyright 2026 EveryInfra. Lifted into the webfold skills package
(item 782); carried as the upstream's own text with the upstream NOTICE's
linked-only third-party policy preserved. See skills/seo-suite/NOTICE and
webfold THIRD-PARTY-NOTICES.md.

-->
# {答案式标题,例:"10-11 noindex_added 风暴复盘:模板发布漏测 robots 指令,MTTD 6min / MTTR 47min"}

_For: {复盘主持(incident commander)} · Date: {YYYY-MM-DD} · Incident: {编号/别名} · Severity: {critical/warn/误报风暴} · Owner team: {config owner_teams 映射出的归属团队,未映射写 "-"} · Review type: {算法更新事后 / 重大宕机 / 误报风暴}_

> **Blameless 措辞纪律(对事不对人)**:本文件只描述系统行为、时间线与贡献条件,不出现"某人失误/某组失职/谁批准的"类措辞。依据:Google SRE 书「Postmortem Culture」写明,无责复盘要找出事故的贡献原因,不指责任何个人或团队,并假设所有相关的人当时都有好意、用手头信息做了正确的事([SRE 书](https://sre.google/sre-book/postmortem-culture/),核对 2026-10-21)——复盘要回答的是"系统为什么让合理决定导向了事故",不是审判决定本身。人名只允许出现在行动项表的 owner 列(含义是"跟进人",不是"过错人");引用对话写"当时的判断是 X",不写"X 错了"。

## The answer

{一段独立成立:什么事故(哪条告警 code / 哪个市场)+ 影响面一句话 + MTTD/MTTR 各多少分钟 + 根因一句话 + 当前状态(已恢复/部分恢复/监测中)+ 最重要的一条行动项。只读这段的人不会错。}

## Timeline(时间线:检测 → 响应 → 恢复)

按时刻升序;T0=触发(变更上线/外部事件发生,事故起点**不等于**检测点),T1=检测(首条告警),T2=响应(人工 ack/介入),Tn=恢复。

| 时刻(注明时区) | 事件 | 证据来源 |
|---|---|---|
| {T0} | {触发:发布/配置变更/算法更新确认/外部事件} | {deploy 记录/算法雷达/变更单} |
| {T1} | {首条告警:monitor code+level;**哪条先醒**} | monitor.py diff run #{id} / alerts.json |
| {T2} | {响应:ack、拉群、开始排查;是否赶在 ack_deadline 前} | notify.py ack/incidents 记录 |
| {…} | {关键定位动作与中间结论(含走错的分支——走错也是数据)} | {} |
| {Tn} | {恢复:回滚/修复生效,告警 resolved(自愈/人工修)} | monitor diff 自愈记录 |

**MTTD / MTTR 计算位**(锚点取上表,禁凭印象;缺锚点写 [要追加: 数据源]):

- **MTTD** = T1 − T0 = {} 分钟(检测时延;>30 要追问:缺口在覆盖面还是阈值)
- **MTTR** = Tn − T1 = {} 分钟(检测→恢复,含定位+修复+验证)
- 总时长 TTR = Tn − T0 = {} 分钟;**ack 用时** = T2 − T1 = {} 分钟(超 ack_deadline 说明升级链已触发,复核 notify 升级记录与只升一次的行为是否符合预期)

## Impact(影响面)

| 维度 | 数值 | 口径/备注 |
|---|---|---|
| 流量 | {} | GSC clicks 前后 7 天对比;近几天的 GSC 数据是临时的,注明取数日期 |
| 可见性 | {} | site: 抽查 / 本地排名网格(local-grid-ranking 口径) |
| 索引 | {} 页 | noindex/robots/收录数变化;单模板回归另看 site_crawl |
| 收入/转化 | {} | 仅可归因时填,不强行 |
| 持续时长 | {} | T0→Tn |

{一句话判定:是否消耗 SLO 错误预算、slo_budget_low 是否触发——触发则说明当时已建议冻结发布,冻结协议(Freeze→Pause→Review,行业从业者做法,本套件口径,见 [seo-drift-monitoring.md](../../references/monitoring/seo-drift-monitoring.md) 第 0 步)实际执行了没有。}

## Alert Quality Review(告警质量自评)

| 问题 | 本次答案 | 改进信号 |
|---|---|---|
| 响了多少条 | {} 条(critical {}/warn {}/info {}) | 值日风暴?抑制树/flapping 有没有兜住 |
| 几条误报 | {} 条(列 code) | 误报=阈值贴边或检查口径错 → 进行动项 |
| **哪条先醒** | {code+时刻} | 首响应是根因侧告警;派生信号先醒=抑制树漏配 |
| 漏报了吗 | {有/无;同类事故未触发任何告警则列覆盖缺口} | 覆盖面缺口 → 进行动项 |
| cooldown/升级链表现 | {} | 反复响=flapping(修阈值);该升没升=ack 超时配置复核 |

## Root Cause(根因:5 Whys)

在"贡献条件"意义上连问 5 层,每层答案必须有证据(日志/diff/记录);止于**可修复的系统性原因**(流程/工具/防护缺环),不允许停在"人错了/没注意":

1. 为什么 {现象}?→ {直接技术原因}(证据:{})
2. 为什么 {直接原因} 上线/生效时没被拦住?→ {}(证据:{})
3. 为什么 {} 没被测出?→ {}(证据:{})
4. 为什么 {} 没有更早被发现?→ {}(证据:{})
5. 为什么系统设计允许 {} 合法发生?→ **{系统性根因}**(证据:{})

根因判定:直接原因 ≠ 根因;写明停在第 {} 层及为什么不再往下问。算法更新场景(Review type=算法更新事后)允许第 5 层答案是"外部算法变更"——但行动项仍须回答"我方可控面是什么(内容质量/技术债/流量多样化)"。

## Action Items(行动项表)

每条必须有 owner+期限+验证方式;**验证方式写可观测判据**(再次发生时系统能自动拦住/自动叫醒人),不写"以后注意/加强意识":

| # | 行动项 | 类型 | Owner | 期限(YYYY-MM-DD) | 验证方式 |
|---|---|---|---|---|---|
| A1 | {} | 防再发(修根因) | {人/团队} | {} | {如:发布流水线加 robots/noindex 断言,红则阻断;用本次事故数据回放变红} |
| A2 | {} | 早检测(补监控) | {} | {} | {如:monitor 新增 code,合成快照回放变红;MTTD 目标 {}→{} 分钟} |
| A3 | {} | 降损失(预案/演练) | {} | {} | {如:回滚 runbook 演练一次,计时 <15 分钟} |
| A4 | {} | 降误报(校准阈值) | {} | {} | {如:阈值改后 2 周该 code 零 flapping} |

## Lessons Learned(经验沉淀位)

- {可复用判断:下次见到 {code} 先查 {X}——若通用,回写 templates/monitor/alert-playbook.md 对应行}
- {本次实际改动清单:监控配置/阈值/文档/runbook 改了什么(已执行的写"已改",附 commit/PR;未执行的必须出现在上方行动项表,不许只在叙述里)}
- {本次复盘否定/修正了哪些旧假设(如有;无则删本行)}

## 检查清单(定稿前逐项:检查什么 → 怎么查 → 通过/失败)

| # | 检查什么 | 怎么查 | 通过 / 失败 |
|---|---|---|---|
| 1 | 时间线锚点来自记录 | T0 取 deploy 记录或变更单;T1 取 `python3 scripts/monitor.py diff --run-id N --format json --out alerts.json` 里首条告警的时刻;T2 取 `notify-incidents.json`(notify.py 的告警生命周期记录)里的 ack 时刻;Tn 取 monitor 的 `*_resolved` 自愈告警或回滚时刻 | 通过:每个时刻都有记录出处。失败:凭印象填 → 写 [要追加: 数据源] |
| 2 | MTTD / MTTR 算对 | MTTD=T1−T0,MTTR=Tn−T1,TTR=Tn−T0,ack 用时=T2−T1 | 通过:四个数用同一时区。失败:T0 错用成检测点 |
| 3 | 哪条告警先醒 | `alerts.json` 按时刻排序,看首条 code | 通过:首响应是根因侧告警。派生信号先醒 → 抑制树(`INHIBITS`)漏配,进行动项 |
| 4 | 影响面有数 | GSC 前后 7 天点击;`python3 scripts/site_crawl.py 站点 --max 500 --json` 数 noindex 页;`python3 scripts/log_session.py --log access.log --ua Googlebot --json`(会话级取证) | 通过:流量、索引、持续时长至少两项有数。失败:只有叙述 |
| 5 | 5 Whys 止于系统性原因 | 逐层读证据 | 通过:每层有日志、diff 或记录;最后一层是流程/工具/防护缺环。失败:停在「人没注意」 |
| 6 | 行动项可验证 | 每条有 owner、期限、可观测的验证方式 | 通过:验证方式是「再发生时系统自动拦住/叫醒人」。失败:写「加强意识」 |
| 7 | 无责措辞 | 全文搜「失误」「失职」「应该注意」 | 通过:零命中,人名只在 owner 列。失败:任一命中 |
| 8 | 误报与漏报已自评 | 对照 Alert Quality Review 表 | 通过:5 行都有答案。失败:缺行 |

## What could change this conclusion

- {数据缺口:GSC 近几天的数据是临时的,影响面数字可能仍在变化;窗口含[GSC 数据异常期](../../references/overview/facts.md#gsc-anomaly)时,展示、CTR、平均排名不可信,点击可用;访问日志采样率}
- {归因局限:同日 deploy 与下跌是强相关非证明;算法更新期归因噪声大}
- {幸存者偏差:没响的告警不代表没出事,只代表没被看见;漏报检查只覆盖已知形态}

## Method Notes

- 复盘时机(本套件口径,不是 SRE 书的规定):恢复后 48 小时内出初稿,重大事故 5 个工作日内定稿。SRE 书的原则是无责、事先定好触发复盘的客观条件、任何相关方都可以要求复盘、行动项评审满意后归档进可检索的事故库。
- 适用触发:①算法更新事后——seo-drift 归因五层(L1-L5)走完收尾时**强制**套用本模板(归因协议见 references/monitoring/seo-drift-monitoring.md);②重大宕机——任何 critical(homepage_down/robots_sitewide_block/SSL 等);③误报风暴——单日告警量异常、flapping 密集。
- 数据源:monitor.py 的 diff/alerts JSON(run id)、notify incidents(ack/升级记录)、deploy/发布日历、GSC/服务器日志(会话级取证用 scripts/log_session.py)。数字缺失写 [要追加: 数据源],禁编造。
- 关联:告警分级与升级链见 [alert-playbook.md](alert-playbook.md);运营节奏与冻结协议见 [continuous-operations.md](../../references/monitoring/continuous-operations.md);本模板对应监控对标⑤的 owner_team 字段与对标②(模板本体)。
