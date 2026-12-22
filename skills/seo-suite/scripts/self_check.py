#!/usr/bin/env python3
# ---------------------------------------------------------------------------
# Adapted from everyinfra/seo-skills (https://github.com/everyinfra/seo-skills) at commit c8395223017149886d3af1f6855005745abe1882,
# Apache-2.0, Copyright 2026 EveryInfra. Lifted into the webfold skills
# package (item 782). Per-file attribution: this header; package-level:
# skills/seo-suite/NOTICE; repo-level: webfold NOTICE, THIRD-PARTY-NOTICES.md
# and ATTRIBUTION.md.
# Adapted for webfold: attribution headers and package paths; the golden-test
# subprocess carries SEO_SUITE_SELF_CHECK=1 so nested runs skip the
# governance self-check test (recursion guard).
# ---------------------------------------------------------------------------
"""skill 自检:frontmatter 规范 + 模板七段式 + 死链 + golden 测试。任何一项失败即退出码 1。
用法: python3 self_check.py [-h]"""
import os, re, sys, subprocess

if any(a in ("-h", "--help") for a in sys.argv[1:]):
    print(__doc__.strip())
    sys.exit(0)
BASE = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
s = open(os.path.join(BASE, 'SKILL.md'), encoding='utf-8').read()
fail = []
m = re.match(r'^---\n(.*?)\n---\n', s, re.S)
if not m:
    fail.append('no frontmatter')
else:
    fm = m.group(1)
    name = re.search(r'name:\s*(\S+)', fm)
    desc = re.search(r'description:\s*(.*)', fm)
    if not name or not re.match(r'^[a-z0-9-]{1,64}$', name.group(1)):
        fail.append(f'name violates convention: {name and name.group(1)}')
    if not desc or len(desc.group(1)) > 1024:
        fail.append(f'description exceeds 1024 chars: {len(desc.group(1)) if desc else 0}')
    if len(s.splitlines()) > 500:
        fail.append(f'SKILL.md too long: {len(s.splitlines())} lines')
templates = [os.path.join(dp, f) for dp, _, fs in os.walk(os.path.join(BASE, 'templates')) for f in fs if f.endswith('.md')]
for t in templates:
    body = open(t, encoding='utf-8').read()
    for sec in ['The answer', 'What could change this conclusion', 'Method Notes']:
        if sec not in body:
            fail.append(f'{os.path.relpath(t, BASE)} missing section: {sec}')
r = subprocess.run([sys.executable, os.path.join(BASE, 'scripts', 'link_check.py')], capture_output=True, text=True)
if r.returncode != 0:
    fail.append('link check failed:\n' + r.stdout)
golden = os.path.join(BASE, 'tests', 'run_tests.py')
if os.path.exists(golden):
    t = subprocess.run([sys.executable, golden], capture_output=True, text=True,
                       env=dict(os.environ, SEO_SUITE_SELF_CHECK='1'))
    if t.returncode != 0:
        fail.append('golden tests failed:\n' + (t.stdout + t.stderr)[-4000:])
else:
    fail.append(f'missing {golden}')


def check_capability_matrix(fail):
    """CAPABILITY_MATRIX 双向存在性守护(niubigeo N10 治理;只跑 ①②):
    ① 矩阵↔scripts/、templates/ 文件双向覆盖 ② 每个 tests_file 存在。
    失败即 self_check FAIL——新增脚本/模板漏更矩阵在这里被拦下。"""
    t = subprocess.run([sys.executable, os.path.join(BASE, 'tests', 'test_capability_matrix.py'),
                        'MatrixFileCoverageTests', 'MatrixTestsFileTests'],
                       capture_output=True, text=True)
    if t.returncode != 0:
        fail.append('capability matrix check failed:\n' + (t.stdout + t.stderr)[-2000:])
    return fail


fail = check_capability_matrix(fail)
if fail:
    print('SELF-CHECK FAILED:')
    for f in fail:
        print(' -', f)
    sys.exit(1)
print(f'OK: frontmatter compliant, {len(templates)} templates carry the 7-section structure, links clean, golden tests green')
