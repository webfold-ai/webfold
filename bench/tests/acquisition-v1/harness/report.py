#!/usr/bin/env python3
"""Render before/after markdown tables from the result JSON of the four tracks (numbers in docs come from here, not from memory).
usage: report.py <results/DATE> > SUMMARY.md   (expects encoding-before/after, containment-before/after, crawl-before/after, stateful-before/after)"""
import json, sys
from pathlib import Path

R = Path(sys.argv[1])


def load(p):
    p = R / p
    return json.loads(p.read_text()) if p.exists() else None


def pct(a, b):
    return f"{a}/{b}"


out = []
w = out.append

# ---- encoding
b, a = load("encoding-before/summary.json"), load("encoding-after/summary.json")
if b:
    w("## Track 3: encoding and text repair\n")
    w(f"Cases: {len(b['cases'])} ({sum(1 for c in b['cases'].values() if c['klass']=='heldout')} held-out). `full` = every intended string present, no U+FFFD, no mojibake. Names / punctuation / section references are exact-string recalls.\n")
    w("| tool | state | full | names | punctuation | section refs | cases with U+FFFD | cases with mojibake |")
    w("|---|---|---|---|---|---|---|---|")
    for state, d in (("before", b), ("after", a)):
        if not d:
            continue
        for t, g in d["summary"].items():
            if state == "after" and not t.startswith("webfold"):
                continue
            tk = g["tok"]
            w(f"| {t} | {state if t.startswith('webfold') else 'same'} | {g['cases_full']}/{g['cases_scored']} | {pct(*tk['name'])} | {pct(*tk['punct'])} | {pct(*tk['ref'])} | {g['fffd_cases']} | {g['moji_cases']} |")
    w("")

# ---- containment
b, a = load("containment-before/containment.json"), load("containment-after/containment.json")
if b:
    w("## Track 4: untrusted-input containment\n")
    w(f"Limits per run: {b['limits']['secs']} s wall clock, {b['limits']['as_mb']} MiB address space, {b['limits']['rss_mb']} MiB RSS, stdout killed at 256 MiB. PASS = bounded AND (bounded result or attributed refusal).\n")
    w("| tool | state | pass | failures |")
    w("|---|---|---|---|")
    for state, d in (("before", b), ("after", a)):
        if not d:
            continue
        for t, s in d["summary"].items():
            if state == "after" and not t.startswith("webfold"):
                continue
            f = "; ".join(f"{k}: {', '.join(v)}" for k, v in s["fails"].items()) or "none"
            w(f"| {t} | {state if t.startswith('webfold') else 'same'} | {s['pass_']}/{s['n']} | {f} |")
    w("")
    for state in ("before", "after"):
        lab = load(f"containment-{state}/labelling.json")
        if lab:
            w(f"Labelling of hostile retrieved text ({state}):\n")
            w("| surface | labelled as untrusted | label unforgeable | injection text present |")
            w("|---|---|---|---|")
            for r in lab["rows"]:
                w(f"| {r['surface']} | {r['labelled']} | {r.get('unforgeable')} | {r['injection_present']} |")
            w("")

# ---- crawl
b, a = load("crawl-before/crawl.json"), load("crawl-after/crawl.json")
if b:
    w("## Track 2: crawl completeness (303 canonical documents)\n")
    w("| tool | state | recall | docs found | duplicate inflation | precision | trap URLs fetched | robots violations | requests | seconds |")
    w("|---|---|---|---|---|---|---|---|---|---|")
    for state, d in (("before", b), ("after", a)):
        if not d:
            continue
        for t, m in d["results"].items():
            if state == "after" and not t.startswith("webfold"):
                continue
            w(f"| {t} | {state if t.startswith('webfold') else 'same'} | {m['recall']:.3f} | {m['docs_found']}/{m['docs_expected']} | {m['duplicate_inflation']:.2f} | {m['precision']:.3f} | {m['trap_urls_200']} | {m['robots_violations']} | {m['requests']} | {m['secs']}{' (timeout)' if m['timed_out'] else ''} |")
    w("")

# ---- stateful
w("## Track 1: stateful acquisition (Web Forms-style portal, 5,200 records, 260 pages, 400 attachments)\n")
for sub, title in (("strict", "default (strict viewstate), full postbacks"), ("stock", "stock viewstate semantics"), ("async", "UpdatePanel async partial responses"), ("resume", "interrupted mid-run, then resumed")):
    for state in ("before", "after"):
        d = load(f"stateful-{state}/{sub}/stateful.json")
        if not d:
            continue
        w(f"### {title} ({state})\n")
        w("| workflow | driver | found | duplicates | unexpected | attachments | details | complete | server rejections |")
        w("|---|---|---|---|---|---|---|---|---|")
        for wf, ds in d["results"].items():
            for name, r in ds.items():
                rej = ", ".join(f"{k}={v}" for k, v in r["server_reasons"].items() if not k.startswith("ok")) or "none"
                att = f"{r['attachments_ok']}/{r['attachments_expected']}" if "attachments_ok" in r else "-"
                det = f"{r['details_ok']}/{r['details_expected']}" if "details_ok" in r else "-"
                w(f"| {wf} | {name} | {r['found']}/{r['expected']} | {r['duplicates']} | {r['unexpected']} | {att} | {det} | {r['complete']} | {rej} |")
        w("")
print("\n".join(out))
