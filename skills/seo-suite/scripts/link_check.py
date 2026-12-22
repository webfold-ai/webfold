#!/usr/bin/env python3
# ---------------------------------------------------------------------------
# Adapted from everyinfra/seo-skills (https://github.com/everyinfra/seo-skills) at commit c8395223017149886d3af1f6855005745abe1882,
# Apache-2.0, Copyright 2026 EveryInfra. Lifted into the webfold skills
# package (item 782). Per-file attribution: this header; package-level:
# skills/seo-suite/NOTICE; repo-level: webfold NOTICE, THIRD-PARTY-NOTICES.md
# and ATTRIBUTION.md.
# Adapted for webfold: attribution headers and package paths.
# ---------------------------------------------------------------------------
"""校验 skill 内部 markdown 链接全部可达(SKILL.md 的 references/ 风格 + 参考文件间的相对链接)。"""
import os, re, sys, glob

USAGE = """usage: link_check.py [-h]
校验 skill 内部 markdown 链接全部可达(SKILL.md 的 references/ 风格 + 参考文件间的相对链接);
断链退出码 1。"""
if any(a in ("-h", "--help") for a in sys.argv[1:]):
    print(USAGE)
    sys.exit(0)

BASE = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
broken = []
for f in glob.glob(os.path.join(BASE, '**', '*.md'), recursive=True):
    t = open(f, encoding='utf-8').read()
    rel = os.path.relpath(f, BASE)
    for m in re.finditer(r'\]\(([^)http][^)]*?\.md)(#[^)]*)?\)', t):
        target = os.path.normpath(os.path.join(os.path.dirname(f), m.group(1)))
        if not os.path.exists(target):
            broken.append((rel, m.group(1)))
if broken:
    for b in broken:
        print('BROKEN:', b)
    sys.exit(1)
print('OK: all internal markdown links resolve')
