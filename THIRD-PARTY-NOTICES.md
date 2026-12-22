# Third-party notices

## Liberation Fonts (bundled, subset)

`assets/fonts/webfold-*.ttf` are subsets of Liberation Fonts 2.1.5.

- Copyright (c) 2010 Google Corporation with Reserved Font Names Arimo, Tinos and Cousine.
- Copyright (c) 2012 Red Hat, Inc. with Reserved Font Name Liberation.
- License: SIL Open Font License, Version 1.1. Full text: `assets/fonts/OFL.txt`; how the
  subsets were made: `assets/fonts/README.md`.

The fonts are embedded in the binary behind the `bundled-fonts` cargo feature (default on);
build with `--no-default-features` (or without that feature) to exclude them. The Font Software
is not sold by itself; the OFL conditions (license text accompanies the fonts, no use of the
Reserved Font Names by the Modified Version, derivative remains under the OFL) are met by the
files and notices above.

## Lifted source files

The source files adapted from moli (`src/profile.rs`, `src/cookie_import/`, `src/cdp/live/eventsource.rs`) and
from agent-browser (`src/cdp/login.rs`), with the notices that travel with them, are listed in `NOTICE`.
`src/doctree/` is an adoption of the PageIndex document-tree design and its search-cost laws
(VectifyAI/PageIndex, MIT, https://github.com/VectifyAI/PageIndex); see `ATTRIBUTION.md`.

The desktop-lane crates (computer-use and AT-SPI), their `LICENSE-MIT` and the drumsd/tapflow notices moved with
the computer-use crates to webfold-ai/webfold-saas-api (crates/computer/, Orca item 267); their attribution moved
with them.

## Stored third-party data (not build inputs)

- `bench/demo/au-public-docs/`: Markdown, JSON and recording files converted from Australian Government
  documents: Federal Register of Legislation compilations and Australian Bureau of Statistics releases, sourced
  on 12 November 2026 under CC BY 4.0 (the Register's operator is named in `data/sources.json`). The
  per-document source URL, licence and attribution are in `bench/demo/au-public-docs/data/documents-meta.json`;
  the Register's terms as recorded on that date are in `bench/demo/au-public-docs/data/licence-snapshots/`.
  The Commonwealth Coat of Arms and third-party material are excluded from that licence.
- `tests/fixtures/` and `bench/`: captured web pages, documents and recorded benchmark outputs kept as test
  and benchmark data (for example a captured page under `tests/fixtures/review/repairs/empty-fresh1/`, OCR
  baselines under `bench/tests/pdf-extractors-v1/results/`, and the peer-harness results under
  `bench/results/`). They are data; their content is the work of their respective publishers.


## Lifted skills package: EveryInfra SEO Skills (Apache-2.0)

`skills/seo-suite/` is adapted from EveryInfra SEO Skills
(https://github.com/everyinfra/seo-skills) at commit
c8395223017149886d3af1f6855005745abe1882 (item 782). Every carried file
opens with its attribution header; the per-file accounting is
`skills/seo-suite/LEDGER.md`; the licence text ships at
`skills/seo-suite/LICENSE`. The source project's NOTICE is preserved
verbatim below, and its linked-only third-party policy carries forward
into the ported references.

--- begin EveryInfra SEO Skills NOTICE (verbatim) ---

EveryInfra SEO Skills
Copyright 2026 EveryInfra

This product is licensed under the Apache License, Version 2.0.
See the LICENSE file for the full text.

Third-party materials
---------------------

The reference notes under skills/seo-suite/references/ were written by
EveryInfra. For some topics, the way the material is organized was informed
by the open-source projects and public documentation listed below.

This repository does not contain copies of third-party text. Where a note
draws on a third-party source, it gives only EveryInfra's own summary and a
link to the original, listed in the "来源" (Sources) section at the end of
that file.

Open-source projects consulted (linked only, no text copied):

  - aaron-he-zhu/seo-geo-claude-skills (Apache-2.0)
    https://github.com/aaron-he-zhu/seo-geo-claude-skills
  - coreyhaines31/marketingskills (MIT)
    https://github.com/coreyhaines31/marketingskills
  - addyosmani/web-quality-skills (MIT)
    https://github.com/addyosmani/web-quality-skills
  - squirrelscan/skills (MIT)
    https://github.com/squirrelscan/skills

Public documentation, papers and articles referenced by link, including
Google Search Central, web.dev, Chrome for Developers, MDN, schema.org,
RFC 9309, Google Analytics and Tag Manager help, Wikidata and Wikipedia policy
pages, the C-SEO Bench paper (arXiv:2506.11097) and a Semrush article on
semantic HTML, remain the property of their respective owners and are not
reproduced here.

Product and company names are used for identification only and may be
trademarks of their respective owners. Mentioning them does not imply
endorsement or affiliation.

第三方资料说明
--------------

skills/seo-suite/references/ 下的参考资料由 EveryInfra 自行编写。部分主题的
组织思路参考了上面列出的开源项目和公开文档。本仓库不包含第三方原文：涉及
第三方来源的文件，只给出 EveryInfra 自己的要点摘要和原文链接，链接列在该
文件末尾的「来源」一节。文中提到的产品和公司名称仅用于指明对象，可能是其
各自所有者的商标，提及不代表背书或关联。

## 0.2.0 新增参考的第三方来源(仅摘要+链接)

- AgriciDaniel/claude-seo (MIT): backlink 7-section framework, hreflang 8 checks, sitemap rules
- zubair-trabzada/geo-seo-claude (open): llms.txt spec, citability weights, platform playbooks, brand authority
- jianruntech/geo-score (open): AIV rubric structure, vendor crawler facts, sampling protocol
- Auriti-Labs/geo-optimizer-skill (open): citation vs training bot taxonomy
- flaqai/backlink_skills (open): channel list conventions, provenance six-field, submission discipline
- alvinunreal/awesome-submitlist (open): destination JSON schema reference
- indie-hacking/Awesome-SEO-Backlinks (MIT): difficulty grading format
- OranAi-Ltd/orangeo-ai-visibility-skill (open): buyer prompt taxonomy

## 0.4.0/0.4.1 全球区域知识的数据来源(事实引用,非框架借鉴)

区域知识(0.4.0 曾以 regions/ 专区形式发布,0.4.1 起融入套件五类能力文件)由 EveryInfra 自行编写;所有事实在文中行内标注来源与来源类型
(官方/行业/社区/未证实),主要数据源:StatCounter、Mediascope、InterAd/InternetTrend、
applabx、CyberAgent GEO Lab、Itera、Ahrefs(经 Nikkei xTREND)、SiTest、LLMOチェキ(PR Times)、
Temso、Weglot、Yandex Webmaster 官方文档、Naver 官方 PR/Help、arXiv:2305.14976、arXiv:2510.27543。
文中提及的开源仓库(Horosheff/google-yandex-seo-skill、leopard627/fire-your-seo-agency 等)
仅作为生态现状事实引用并附链接,未复制其内容。

## 0.5.0–0.5.3 三波 18 市场深挖的参考来源(事实引用+框架借鉴,均行内标注)

深读并借鉴方法论的仓库(摘要+链接,无原文复制):seosindrama-skills、geo-book、AIGEOTOOLS、DeepSeekGEO/deepseek-geo、douyin-seo-playbook、coreyhaines31/marketingskills、every-app/open-seo、jdevalk/specification.website、Horosheff/google-yandex-seo-skill、Horosheff/yadryshko、leopard627/fire-your-seo-agency、JaceProgramming/naver-searchadvisor-expert、gunheeaug/web-seo-aeo-geo-google-naver-skill、jdj5765-gif/blog-seo-analyzer、katsushi2441/kseo、incognito-54/utsushi、indiabiyori/seo-operator、hana652/tech-writing-pack、first-temple/aio-knowledge、pedrenrick/web-search、mayconjordanr/zark-seo、franklinbaldo/rossio、mohammed74a/aeo-test-site、smeseik-ai/arabic-content-studio、collective-brain/claude-seo-skills、Hajgen19/claude-seo-skills、david-corroy/skills-seo-geo、david-corroy/skills-marketing-fr、davidmeckler/seo-checklist-fr、alvinindra/bahasa-skills、Giobebbe/team-marketing-ai、ahmetaa/zemberek-nlp、t0mmy-69/SEO-agent、seongon-agency/khoa-seo-website-buoi-7、sonlovinbot/seo-blog-writer-skill、mona-software/mona-seo-check-vi、nutttaro/thai-seo-toolkit、chercode-dev/thai-seo-checklist、DariuszCiesielski/polish-agent-skills、GianlucaNaarden/claude-skills-nederlands、sarvamai/sarvam-mcp、AI4Bharat 系列。注:riverflow668/seo-optimiertes-content-system 经深读确认无实质方法论,不采纳。
数据来源:StatCounter、Yandex/Naver/Google 官方文档、Bitkom、Sistrix、Bain、CACE、Pew、OQLF、W3Techs、Ahrefs 定点研究、Geosnap、Encontrabilidade、seobaz、Basta Digital、Gemius、KPMG-Google、IAMAI-Kantar、Itera、CyberAgent GEO Lab、LLMOチェキ、Temso、Weglot、Profound、Machine Relations、Peec AI 等——均行内标注来源类型;厂商级研究已注明。

## 0.12.0 百仓扫描吸收来源(摘要+链接)

新吸收/深读:every-app/open-seo(22.8k★,ai-prompt-research+research-log 复用闸)、TheCraigHewitt/seomachine(7.5k★,分析器层)、AnswerDotAI/llms-txt(llms.txt v2)、tigerless-labs/seo-ops(C 集判定法)、jianruntech/geo-score(rubric v1.1)、qiaomu-seo(证据基建)、elmohq/elmo(测量定义)、indranilbanerjee/digital-marketing-pro(token 角色)、aaron-he-zhu(aaron-marketing-skills CITE 40 项)、Ryze seo-vs-ads、goenning/google-indexing-script、nowork-studio/notfair-plugin、AminForou/mcp-gsc、karust/openserp、harlan-zw/nuxt-seo、retlehs/quien、ericosiu/ai-marketing-skills、kostja94(parasite-seo)、leopard627(neo-naver)、Yuzzyuk/marketing-os、avansaber/seo-monster、amplifying-ai/awesome-generative-engine-optimization、cablate/mcp-google-map、seo-skills/seo-audit-skill(SEOmator)、AgriciDaniel/claude-youtube、yaojingang/GEORank。完整逐仓清单见仓库外工作笔记(100 仓 TSV+四批报告)。

## 0.13.0 百仓深扫(20 agent 版)深读来源

逐仓精读的新增来源(全文级):every-app/open-seo、TheCraigHewitt/seomachine、goenning/google-indexing-script、garmeeh/next-seo(14 稀有 JSON-LD)、zubair geo-seo-claude 三个未吸收模块、aFarkas/lazysizes、GoogleChrome/rendertron、stereobooster/react-snap、satnaing/astro-paper、yaojingang/GEOFlow、nowork-studio/notfair(3 技能)、ericosiu(3 脚本)、aaron-he-zhu(CITE 40+CORE-EEAT 80)、AnswerDotAI/llms-txt、docmd-io/docmd、AgriciDaniel/claude-blog(蚕食+门禁)、AminForou/mcp-gsc、karust/openserp、harlan-zw/nuxt-seo、sceneview、onvoyage、retlehs/quien、gooseworks、kostja94(parasite/Grokipedia)、Auriti 4.18.x、Bhanunamikaze、rampstack、siteone-crawler、llms-txt-hub、teles、jdevalk 三页、indranilbanerjee、seonaut、JeffLi1993、aigclink/geolook v2.0.1、tigerless(C 集全文)、leopard measure.md、OpenClaudia、Affitor、crawlseo、geo-score CLI、beihaili、unifapi、iannuttall、Yuzzyuk(slop 全文)、seo-monster(DiD)、amplifying-ai(证据库)、respectaso(标定纪律)、GEORank、cablate(三指标)、SEOmator、qiaomu(schema)、claude-youtube、elmo(fan-out 实现)、boraoztunc(NOTICE 法)。完整判定见仓库外 top100-deepscan-ledger.md。

## 0.18.0–0.19.0 及后续批次补充深读来源(摘要+链接,2026-10 登记补全)

此前各深读轮引用但未入本登记表的仓库,统一补记(均经 GitHub API 核实存在):
- rampstackco/claude-skills (open): 运营层 15 工作流、审计编排六阶段(capability-map/playbooks 深读节)
- every-app/open-seo 补充三件 (Apache-2.0): seo-coach 分诊/seo-project-setup 上下文模型/observability-triage
- zubair-trabzada/ai-marketing-claude (MIT): 三层编排、文件产物总线、诊断/生成/编译分域
- zubair-trabzada/dataforseo-claude (open): SERP 数据源接入模式
- AgriciDaniel/codex-seo (open): codex 侧 SEO 技能对照
- LeoYeAI/openclaw-marketing-skills (open): 营销技能编排对照
- tensorchord/Awesome-LLMOps (CC-BY-4.0): Search 段向量库/混合检索版图(capability-map 选型节)
- nuxt/vue-meta (MIT): SPA meta 层实现深读
- josstei/maestro-orchestrate (open): 编排模式对照
- joeseesun/qiaomu-seo (open): schema 工程细节(0.12 已记 qiaomu-seo,此处补全 owner)
- JingHao-Leon/geo-research-cn / ZhiMaHang/chinese-ai-engine-sources (open): 中文 AI 引擎生态事实
- liangdabiao/GEO-Content-Optimizer-Skill / Ryze-AI-Adgent/open-seo-mcp-skills / ReScienceLab/opc-skills (open): GEO 实施与评测对照

协议与规范类链接(ARD/UCP/ACP/NLWeb/robots.txt 等)属公开文档引用,不构成代码或框架借鉴,不在此列。

--- end EveryInfra SEO Skills NOTICE (verbatim) ---

Every locked dependency's licence is listed in `THIRD-PARTY-LICENSES.md`.
