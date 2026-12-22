<!--

Adapted from everyinfra/seo-skills (https://github.com/everyinfra/seo-skills) at commit c8395223017149886d3af1f6855005745abe1882,
Apache-2.0, Copyright 2026 EveryInfra. Lifted into the webfold skills package
(item 782); carried as the upstream's own text with the upstream NOTICE's
linked-only third-party policy preserved. See skills/seo-suite/NOTICE and
webfold THIRD-PARTY-NOTICES.md.

-->
# 判定 GO(News 型):trend-2323bbc8cb(Is AI Erasing Your Brand? The 2026 GEO & AEO Survival Guide)

> trend_watch.py 预填决策件(模板:templates/content/trend-jack-playbook.md);
> 四问的 Q2/Q4 人工半边由选题人补;数字缺失处标 [要追加: 数据源],不许编。
> For: {{选题人 · SME 复核人}} · Date: 2026-10-11 · Market: en · Signal: 2323bbc8cb · 判定: GO · Data pulled: 2026-10-11T08:30:12.721430+00:00

## The answer

{{一段独立成立:信号与来源、四问逐问结果(过/不过+一句依据)、判定(GO=型+发布截止 / PIVOT=转什么分析角度 / WATCH=何时重看 / DROP=为何放弃)、独家视角一句话、红线自查两条、置信度}}
机检速览:Q1 75 分 / Q2 PASS(7≥5) / Q3 NEWS(0.0h) / Q4 data(自有数据) / wire 0/2 条 wire 域名(≥3 且 <24h=硬新闻否决) / 判定 GO(News 型)(四问全过(0.0h);24h 内发,news sitemap 48h 窗口)

## 1. 信号登记表(固定第一节,脚本落盘)

| 信号项 | 数值 | 口径/阈值 |
|---|---|---|
| signal_id | 2323bbc8cb | 源-主题词哈希;跨次运行幂等 |
| 信号源与链接 | google-news: Is AI Erasing Your Brand? The 2026 GEO & AEO Survival Guide — https://news.google.com/rss/articles/CBMinwFBVV95cUxPeWc3b0x2UWx6M1AzbmNuMXJneVhVTk9aUWlQLWJOTE1aZHhGZlFwbk5wY1dCd1FXVmJqYU1aekh2MzlTRF9KaTBjUjUzTjlaQzEwRE9wSGxZZExNTXFCemItQXVGZ2tPU25HQkRCUjQzZ0FaR295aGlXbW1uRmw3TTRGV0VWQjc5NnBweFVwTmlJbzd0cG15blRWbDBGeXc?oc=5 | ≥2 个独立源才算事件(当前 1 源(单源=传闻,只 WATCH)) |
| first_seen / 采样时刻 | 2026-10-11T08:30:12.721430+00:00 / 2026-10-11 16:31 | UTC+本地双记;窗口(Q3)从 first_seen 起算 |
| velocity | 不可判(样本不足,退化只看 first_seen) | ≥30min 二次采样;rising/peaked/fading |
| 垂直相关性分 | 75(HIGH) | trend_scout 同口径:HIGH 整词 +25/MED +10;≥25 过 Q1 |
| 同事件 wire 占位 | 0/2 | Google News RSS top 结果 wire 域名条数;≥3 且 <24h=硬新闻否决 |
| 我们既有覆盖 | [要追加: GSC/内链检索] | 站内已有相关页=优先刷新既有页而非新开 |
| 数据源与抓取时间 | trend_watch watch@2026-10-11T08:30:12.721430+00:00 | 单源失败明说,不猜 |

## 2. 四问闸门(一票否决制;机检行=脚本,人工行=选题人)

- **Q1 相关性**: 机检 PASS(75,HIGH;≥25)——人工: {{品牌错位一票否决?对照 brand-records.md 受众/"不服务谁"}}
- **Q2 信息增益**: 机检 PASS(7≥5)——人工: {{净新观点清单 ≥5 条(反共识/时效新鲜度/SME 引语/专有数据),写不满=不过}}
- **Q3 时效窗口**: 机检 NEWS(0.0h)——发布后按 4-5 周仍有引用价值设计(写分析/数据层,不写转述层)
- **Q4 独家视角**: 机检 data(自有数据)——人工: {{一句话独家视角,写不出=不过}};wire 否决: 0/2 条 wire 域名(≥3 且 <24h=硬新闻否决)
- 角度文件: /tmp/angle-geo-survey.md

## 判定:GO(News 型)(四问全过(0.0h);24h 内发,news sitemap 48h 窗口;deadline=2026-10-12T08:30:12.721430+00:00)

## 5. 合规红线自查(起草前必读)
1. 量产蹭热点=scaled content abuse:同一事件 >2 篇/日、模板化改写——本信号只允许一个活跃 GO 决策件(trend_watch 重复否决)。{{自查}}
2. 真实性与署名:每个数字有来源、引语可归属一手;拿不准写 [要追加: 待核] 阻塞发布。{{自查}}
