#!/usr/bin/env python3
"""Score Webfold Audit against the SEO audit bench's ground truth.

The bench plants defects in generated fixture sites (gen_fixtures.py) and
records them in fixtures/ground_truth.json. This script reads a directory of
Webfold Audit page-set runs (one findings.json per fixture site, from
server/src/bin/audit-pages.js) and reports:

- which planted defects the audit claims (a signal maps to the defect),
- which claimed ones it detects (the mapped signal fires on the defect page),
  raw and with the clean-page baseline removed,
- the clean-page false positives, per signal, with the audit's own baseline,
- the signals the audit raises that the bench does not cover at all - its
  AEO/GEO value proposition, measured.

The mapping is a judgement written here, one line per defect, and every
unmapped defect is reported as not claimed rather than guessed. A signal that
fires on every clean fixture page is a baseline item, not a detection: the
fixture is a plain article and the signal asks for something it cannot have.

Usage:
  python3 audit_h2h.py --runs DIR [--fixtures DIR] [--out DIR]
"""

from __future__ import annotations

import argparse
import collections
import json
from pathlib import Path
from urllib.parse import urlparse

HERE = Path(__file__).resolve().parent

# defect id -> Webfold Audit signal keys that could see it. Only a semantic
# match is listed; a defect the audit has no signal for is absent on purpose.
MAPPING = {
    "description-missing": ["meta-description"],
    "multiple-descriptions": ["meta-description"],
    "h1-missing": ["h1-quality"],
    "h1-duplicate": ["h1-quality"],
    "heading-level-skip": ["h2-coverage"],
    "empty-heading": ["h2-coverage"],
    "viewport-missing": ["viewport"],
    "zoom-disabled": ["viewport"],
    "og-title-missing": ["open-graph"],
    "og-description-missing": ["open-graph"],
    "og-image-missing": ["open-graph"],
    "twitter-card-missing": ["twitter-card"],
    "thin-content": ["length"],
    "keyword-stuffing": ["info-density"],
    "author-byline-missing": ["author-byline", "byline-depth"],
    "content-dates-missing": ["date-markup"],
    "privacy-link-missing": ["privacy-terms"],
    "json-ld-invalid": ["json-ld-validity"],
    "jsonld-missing-type": ["json-ld-validity"],
    "breadcrumb-malformed": ["json-ld-validity"],
    "article-headline-missing": ["json-ld-relevance"],
    "product-no-offers": ["json-ld-relevance"],
    "local-business-no-address": ["json-ld-relevance"],
    "llms-txt-missing": ["llms-txt-presence"],
    "image-alt-missing": ["alt-text"],
    "broken-internal-link": ["internal-linking"],
    "excessive-links": ["internal-linking"],
    "robots-blocks-ai-crawlers": ["ai-bot-access"],
    "canonical-missing": ["canonical"],
    "canonical-other-host": ["canonical"],
    "canonical-fragment": ["canonical"],
    "canonical-multiple": ["canonical"],
    "canonical-redirect-target": ["canonical"],
    "table-no-headers": ["tables"],
}

# A plain-HTTP fixture cannot be HTTPS, so the https signal is a fixture limit,
# never a finding about a page.
FIXTURE_LIMIT = {"https"}

# Signals that fire on clean pages for a reason the fixture owns, not the page:
# the fixture is one article with no video, no FAQ, no social proof, and the
# bot probe has no network in an offline run.
BASELINE_CLASS = {
    "faq-schema": "fixture-limit: a plain article has no FAQ",
    "youtube-embed": "fixture-limit: no video on a static article",
    "outbound-authority-links": "fixture-limit: loopback origin, no authoritative external domain",
    "citation-density": "judgment: a short synthetic article cites little",
    "quotations": "judgment: no quoted source in the template",
    "readability": "heuristic: the audit's reading-level band on the template prose",
    "https": "fixture-limit: served over plain HTTP",
    "ai-bot-access": "fixture-limit: offline run, no live bot probe",
}


def load_runs(runs_dir: Path) -> dict:
    runs = {}
    for findings in sorted(runs_dir.glob("*/findings.json")):
        runs[findings.parent.name] = json.loads(findings.read_text())
    return runs


def fired(run: dict, page=None) -> dict:
    """signal key -> the pages it warned or failed on, optionally one page."""
    out = collections.defaultdict(set)
    for p in run["pages"]:
        if page is not None and p["url"].rstrip("/") != page.rstrip("/"):
            continue
        for f in p["findings"]:
            out[f["key"]].add(p["url"])
    return out


def clean_baseline(clean_run: dict) -> dict:
    pages = len(clean_run["pages"])
    fired_on = fired(clean_run)
    return {key: len(urls) / pages for key, urls in fired_on.items() if key not in FIXTURE_LIMIT and pages}


def page_path(url: str) -> str:
    path = urlparse(url).path
    return path.rstrip("/") or "/"


def score(gt: dict, runs: dict) -> dict:
    clean = runs.get("clean-site")
    baseline = clean_baseline(clean) if clean else {}
    planted = collections.Counter()
    raw = collections.Counter()
    adjusted = collections.Counter()
    rows = []
    for site, info in gt.items():
        run = runs.get(site)
        if not run:
            continue
        fire = fired(run)
        for page, defect in info["planted"]:
            planted[defect] += 1
            keys = MAPPING.get(defect, [])
            if page == "(site)":
                hit = {k for k in keys if fire.get(k)}
                adj = {k for k in hit if baseline.get(k, 0) == 0}
            else:
                hit, adj = set(), set()
                for p in run["pages"]:
                    if p["url"].rstrip("/").endswith(page.rstrip("/")):
                        for f in p["findings"]:
                            if f["key"] in keys:
                                hit.add(f["key"])
                                if baseline.get(f["key"], 0) == 0:
                                    adj.add(f["key"])
            raw[defect] += 1 if hit else 0
            adjusted[defect] += 1 if adj else 0
            rows.append({
                "site": site, "page": page, "defect": defect,
                "claimed": bool(keys), "signals": sorted(hit), "detected": bool(adj),
            })
    claimed_defects = sorted(d for d in planted if d in MAPPING)
    # Signals that fired anywhere on a defect site but map to no defect: the
    # audit's own vocabulary, measured against the bench's catalogue.
    mapped_keys = {k for keys in MAPPING.values() for k in keys}
    uncovered = collections.Counter()
    for site, info in gt.items():
        if info["kind"] == "clean" or site not in runs:
            continue
        for key, urls in fired(runs[site]).items():
            if key not in mapped_keys and key not in FIXTURE_LIMIT:
                uncovered[key] += len(urls)
    # False positives: a warning or failure on a clean page whose signal is not
    # in the clean baseline. A signal in the baseline is the fixture's, not the
    # page's, and is reported separately.
    fp_signals = collections.Counter()
    clean_visits = 0
    clean_visits_with_fp = 0
    for site, info in gt.items():
        run = runs.get(site)
        if not run:
            continue
        wanted = {page_path(p) for p in info.get("clean_pages", [])}
        for page in run["pages"]:
            if page_path(page["url"]) not in wanted:
                continue
            clean_visits += 1
            hits = [
                f["key"]
                for f in page["findings"]
                if f["key"] not in baseline and f["key"] not in FIXTURE_LIMIT
            ]
            if hits:
                clean_visits_with_fp += 1
                for key in hits:
                    fp_signals[key] += 1
    return {
        "planted_total": sum(planted.values()),
        "claimed_defects": len(claimed_defects),
        "claimed_planted": sum(planted[d] for d in claimed_defects),
        "detected_raw": sum(raw.values()),
        "detected": sum(adjusted.values()),
        "by_defect": [
            {"defect": d, "planted": planted[d], "mapped_signals": MAPPING.get(d, []),
             "detected_raw": raw[d], "detected": adjusted[d]}
            for d in sorted(planted)
        ],
        "baseline": baseline,
        "baseline_class": {k: BASELINE_CLASS.get(k, "unclassified") for k in baseline},
        "uncovered_signals": dict(uncovered.most_common()),
        "clean_visits": clean_visits,
        "clean_visits_with_fp": clean_visits_with_fp,
        "false_positive_signals": dict(fp_signals.most_common()),
        "rows": rows,
    }


def render(result: dict) -> str:
    lines = ["# Webfold Audit vs the SEO audit bench", ""]
    lines.append(f"- Planted defects: **{result['planted_total']}** across 17 fixture sites")
    lines.append(f"- Defects the audit claims (a signal maps): **{result['claimed_planted']}** in {result['claimed_defects']} defect kinds")
    lines.append(f"- Claimed defects detected: **{result['detected']}** with the clean baseline removed ({result['detected_raw']} raw)")
    lines.append("")
    lines.append("## Per claimed defect")
    lines.append("")
    lines.append("| defect | planted | mapped signals | detected (raw) | detected (baseline removed) |")
    lines.append("|---|---:|---|---:|---:|")
    for row in result["by_defect"]:
        if not row["mapped_signals"]:
            continue
        mapped = ", ".join(f"`{s}`" for s in row["mapped_signals"])
        lines.append(f"| `{row['defect']}` | {row['planted']} | {mapped} | {row['detected_raw']} | {row['detected']} |")
    lines.append("")
    lines.append("## Clean-page baseline (signals that fire on the clean fixture)")
    lines.append("")
    lines.append("| signal | clean pages | class |")
    lines.append("|---|---:|---|")
    for key, share in sorted(result["baseline"].items(), key=lambda kv: -kv[1]):
        lines.append(f"| `{key}` | {share:.0%} | {result['baseline_class'][key]} |")
    lines.append("")
    lines.append("## Clean-page false positives (outside the baseline)")
    lines.append("")
    lines.append(
        f"{result['clean_visits_with_fp']} of {result['clean_visits']} clean-page visits carry one "
        "(a warning or failure whose signal is not in the baseline above)."
    )
    lines.append("")
    lines.append("| signal | clean-page visits |")
    lines.append("|---|---:|")
    for key, count in result["false_positive_signals"].items():
        lines.append(f"| `{key}` | {count} |")
    lines.append("")
    lines.append("## Findings the bench does not cover (the audit's own vocabulary)")
    lines.append("")
    lines.append("Novel: a signal that never fires on the clean fixture, so it is evidence of a change.")
    lines.append("")
    lines.append("| signal | page-visits across the defect sites |")
    lines.append("|---|---:|")
    for key, count in result["uncovered_signals"].items():
        if result["baseline"].get(key, 0) == 0:
            lines.append(f"| `{key}` | {count} |")
    lines.append("")
    lines.append("Also fires on the clean fixture (baseline, not evidence):")
    lines.append("")
    lines.append("| signal | page-visits | clean pages |")
    lines.append("|---|---:|---:|")
    for key, count in result["uncovered_signals"].items():
        if result["baseline"].get(key, 0) > 0:
            lines.append(f"| `{key}` | {count} | {result['baseline'][key]:.0%} |")
    lines.append("")
    return "\n".join(lines) + "\n"


def main(argv=None) -> int:
    ap = argparse.ArgumentParser()
    ap.add_argument("--runs", required=True, help="directory of <site>/findings.json")
    ap.add_argument("--fixtures", default=str(HERE / "fixtures"))
    ap.add_argument("--out", default=str(HERE / "audit-h2h"))
    args = ap.parse_args(argv)

    runs = load_runs(Path(args.runs))
    if not runs:
        raise SystemExit(f"no runs under {args.runs}")
    gt = json.loads((Path(args.fixtures) / "ground_truth.json").read_text())["sites"]
    result = score(gt, runs)
    out = Path(args.out)
    out.mkdir(parents=True, exist_ok=True)
    (out / "audit-h2h.json").write_text(json.dumps(result, indent=2) + "\n")
    report = render(result)
    (out / "audit-h2h.md").write_text(report)
    print(report)
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
