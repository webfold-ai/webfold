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

# defect id -> Webfold Audit signal keys that evaluate that defect: the same
# input the defect would have to break, checked so that the check fails when
# the defect is present. A signal that merely touches the same HTML (counts a
# tag, reads presence) is not a mapping; those are in DROPPED_MAPPING, with why
# they cannot fail on the defect. byline-depth and info-density are named
# nowhere because they are not in the signal registry.
MAPPING = {
    "description-missing": ["meta-description"],
    "h1-missing": ["h1-quality"],
    "h1-duplicate": ["h1-quality"],
    "viewport-missing": ["viewport"],
    "og-title-missing": ["open-graph"],
    "og-description-missing": ["open-graph"],
    "og-image-missing": ["open-graph"],
    "twitter-card-missing": ["twitter-card"],
    "thin-content": ["length"],
    "author-byline-missing": ["author-byline"],
    "content-dates-missing": ["date-markup"],
    "privacy-link-missing": ["privacy-terms"],
    "json-ld-invalid": ["json-ld-validity"],
    "llms-txt-missing": ["llms-txt-presence"],
    "image-alt-missing": ["alt-text"],
    "robots-blocks-ai-crawlers": ["ai-bot-access"],
    "canonical-missing": ["canonical"],
    "table-no-headers": ["tables"],
}

# The claimed mappings this bench originally recorded that cannot evaluate
# their own defect, and so cannot fail when it is present. Each is reported as
# not claimed rather than kept as a mapping that proves nothing.
DROPPED_MAPPING = {
    "canonical-fragment": ("canonical", "the signal checks only that a canonical tag is present; the target, host, fragment and multiplicity are Action Center evidence, not this signal"),
    "canonical-multiple": ("canonical", "the signal reads the first canonical tag's presence, not how many there are"),
    "canonical-other-host": ("canonical", "the signal does not resolve the canonical target's host"),
    "canonical-redirect-target": ("canonical", "the signal does not follow or compare the canonical target"),
    "zoom-disabled": ("viewport", "the signal checks that the viewport meta tag is present, not what it contains"),
    "multiple-descriptions": ("meta-description", "the signal reads the first description tag's length only"),
    "broken-internal-link": ("internal-linking", "the signal counts internal links; it never resolves them"),
    "excessive-links": ("internal-linking", "the signal counts internal links but has no upper bound to exceed"),
    "empty-heading": ("h2-coverage", "the signal counts h2 elements; an empty h2 still counts"),
    "heading-level-skip": ("h2-coverage", "the signal counts h2 elements; it does not read the heading level sequence"),
    "breadcrumb-malformed": ("json-ld-validity", "the planted BreadcrumbList is valid JSON-LD with a schema.org context and an @type; missing position/item is not what this signal checks"),
    "jsonld-missing-type": ("json-ld-validity", "the planted block without an @type is still valid JSON-LD with a schema.org context; the signal checks parse validity and context, and the recorded run raised no finding on the @type-less node"),
    "article-headline-missing": ("json-ld-relevance", "the signal checks whether any high-value @type is present, not whether an Article has a headline"),
    "product-no-offers": ("json-ld-relevance", "the signal checks @type presence, not a Product's offers"),
    "local-business-no-address": ("json-ld-relevance", "the signal checks @type presence, not a LocalBusiness's address"),
    "keyword-stuffing": ("info-density", "info-density is not a registered signal"),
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
    baseline_lost = [
        {
            "defect": d,
            "signals": [k for k in MAPPING[d] if k in baseline],
            "baseline": {k: baseline[k] for k in MAPPING[d] if k in baseline},
        }
        for d in claimed_defects
        if raw[d] and not adjusted[d]
    ]
    not_detected = [d for d in claimed_defects if not raw[d]]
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
    fp_sites = collections.Counter()
    fp_site_signals = collections.defaultdict(set)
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
                fp_sites[site] += 1
                fp_site_signals[site].update(hits)
                for key in hits:
                    fp_signals[key] += 1
    fp_attribution = []
    for site, visits in fp_sites.most_common():
        info = gt[site]
        site_defects = [d for p, d in info["planted"] if p == "(site)"]
        fp_attribution.append({
            "site": site,
            "clean_visits": visits,
            "clean_pages": len(info.get("clean_pages", [])),
            "signals": sorted(fp_site_signals[site]),
            "site_scope_defects": site_defects,
            "site_scope_signals": sorted({k for d in site_defects for k in MAPPING.get(d, [])}),
        })
    return {
        "fixture_sites": len(gt),
        "planted_total": sum(planted.values()),
        "claimed_defects": len(claimed_defects),
        "claimed_planted": sum(planted[d] for d in claimed_defects),
        "semantic_measurable": len(claimed_defects) - len(baseline_lost),
        "baseline_shadowed": [d for d in claimed_defects if any(k in baseline for k in MAPPING[d])],
        "baseline_lost": baseline_lost,
        "not_detected": not_detected,
        "mapping_dropped": [
            {"defect": d, "signal": signal, "reason": reason}
            for d, (signal, reason) in DROPPED_MAPPING.items()
        ],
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
        "false_positive_attribution": fp_attribution,
        "rows": rows,
    }


def render(result: dict) -> str:
    lines = ["# Webfold Audit vs the SEO audit bench", ""]
    lost = result["baseline_lost"]
    lost_text = "; ".join(
        f"`{item['defect']}` (`{', '.join(item['signals'])}` fires on "
        + ", ".join(f"{share:.0%}" for share in item["baseline"].values())
        + " of clean pages)"
        for item in lost
    ) or "none"
    not_detected = result["not_detected"]
    lines.append(f"- Fixture sites scored: **{result['fixture_sites']}**")
    lines.append(f"- Planted defects: **{result['planted_total']}**")
    lines.append(
        "- Claimed by a signal that evaluates the defect: "
        f"**{result['claimed_defects']} defect kinds**"
    )
    lines.append(
        f"- Detected: **{result['detected']} of {result['claimed_defects']}**, "
        f"**{result['detected']} of {result['semantic_measurable']} measurable** "
        f"({result['detected_raw']} raw before baseline removal)"
    )
    lines.append(f"- Lost to the clean-page baseline: **{len(lost)}** - {lost_text}")
    lines.append(
        f"- Not detected among the measurable: **{len(not_detected)}**"
        + (": " + ", ".join(f"`{d}`" for d in not_detected) if not_detected else "")
    )
    shadowed = result["baseline_shadowed"]
    lines.append(
        f"- Claimed mappings whose signal is itself in the baseline: **{len(shadowed)}**"
        + (": " + ", ".join(f"`{d}`" for d in shadowed) if shadowed else "")
        + " - a raw hit on these would be removed; only the two that did fire count as losses above."
    )
    lines.append("")
    lines.append("## Per claimed defect")
    lines.append("")
    lines.append("| defect | planted | mapped signals | signal in baseline | detected (raw) | detected (baseline removed) |")
    lines.append("|---|---:|---|---:|---:|---:|")
    for row in result["by_defect"]:
        if not row["mapped_signals"]:
            continue
        mapped = ", ".join(f"`{s}`" for s in row["mapped_signals"])
        shadowed = "yes" if any(result["baseline"].get(s) for s in row["mapped_signals"]) else "no"
        lines.append(
            f"| `{row['defect']}` | {row['planted']} | {mapped} | {shadowed} | "
            f"{row['detected_raw']} | {row['detected']} |"
        )
    lines.append("")
    lines.append("## Mappings dropped (the signal cannot fail on the defect)")
    lines.append("")
    lines.append(
        f"{len(result['mapping_dropped'])} claimed mappings are not in the table above: "
        "the signal does not evaluate the defect, so it cannot fail when the defect is present. "
        "A mapping that cannot fail is not a detection claim."
    )
    lines.append("")
    lines.append("| defect | signal it was mapped to | why it cannot evaluate the defect |")
    lines.append("|---|---|---|")
    for item in result["mapping_dropped"]:
        lines.append(f"| `{item['defect']}` | `{item['signal']}` | {item['reason']} |")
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
    attributed = sum(
        a["clean_visits"]
        for a in result["false_positive_attribution"]
        if a["site_scope_defects"] and set(a["signals"]) <= set(a["site_scope_signals"])
    )
    for a in result["false_positive_attribution"]:
        scope = ", ".join(f"`{d}`" for d in a["site_scope_defects"]) or "none"
        signals = ", ".join(f"`{s}`" for s in a["signals"])
        lines.append(
            f"- `{a['site']}`: {a['clean_visits']} visits on {a['clean_pages']} clean pages, "
            f"signal(s) {signals}; its planted site-scoped defect is {scope}."
        )
    lines.append(
        "- A site-scoped defect is planted once for its site, and the scorer calls a page clean "
        "when it ignores site-scope defects, so the visits above are one defect counted on each "
        "of its own site's clean pages - not independent false positives."
    )
    lines.append(
        f"- Other false positives, not attributable to a site-scoped defect: "
        f"**{result['clean_visits_with_fp'] - attributed}**"
    )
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
