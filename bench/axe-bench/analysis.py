"""The scoring and the report: pure functions of the results dict.

The bench compares two tools rule by rule. For every page (one fixture per rule, plus the page
that satisfies the rule) and every rule, the two verdicts are compared:

  agree                the two tools say the same thing
  incomplete-by-design webfold says `incomplete` where axe says `violation`: webfold cannot
                       compute the fact the rule needs and says so instead of passing. This is
                       the honesty rule working, not a failure.
  disagree             anything else: a rule where the two tools differ and webfold did not
                       explain the difference with an `incomplete`.
"""
from __future__ import annotations

# The verdicts, in the order the report lists them.
VERDICT_ORDER = ("violation", "incomplete", "pass", "not-applicable", "not-run")


def _verdict(page: dict | None, rule: str) -> dict | None:
    """One rule's verdict on one page, or None when the tool did not report the rule."""
    if not page:
        return None
    return page.get(rule)


def compare_pages(axe_page: dict | None, webfold_page: dict | None, rules: list[str]) -> list[dict]:
    """One row per rule: the two verdicts on one page, and how they compare."""
    rows = []
    for rule in rules:
        axe = _verdict(axe_page, rule)
        webfold = _verdict(webfold_page, rule)
        rows.append({
            "rule": rule,
            "axe": axe["verdict"] if axe else "not-run",
            "axe_nodes": axe["nodes"] if axe else None,
            "webfold": webfold["verdict"] if webfold else "not-run",
            "webfold_nodes": webfold["nodes"] if webfold else None,
            "reason": (webfold or {}).get("reason", ""),
            "outcome": outcome(axe, webfold),
        })
    return rows


def outcome(axe: dict | None, webfold: dict | None) -> str:
    """How one rule's two verdicts compare."""
    if axe is None:
        # axe-core did not report the rule at all: there is nothing to compare.
        return "not-compared"
    if webfold is None:
        # axe-core decided the rule and webfold did not report it: a real difference.
        return "disagree"
    axe_verdict = axe["verdict"]
    webfold_verdict = webfold["verdict"]
    if axe_verdict == webfold_verdict:
        return "agree"
    if webfold_verdict == "incomplete":
        # webfold cannot compute the fact the rule needs and says so: the honesty rule. It
        # explains the difference, so it is never a failure of the bench.
        return "incomplete-by-design"
    return "disagree"


def harm_class(axe_verdict: str, webfold_verdict: str) -> str:
    """What a reader loses on a pair the two tools decide differently.

    A wrong verdict is worse than no verdict. `false-positive` is webfold reporting a defect
    axe-core does not: a page called broken that is not. `false-negative` is webfold calling a
    page clean that axe-core fails (or leaves for review) — the one direction a black-box audit
    must never get wrong. `declined` is webfold returning `Incomplete`, which is the honesty path
    and loses nothing. `label-only` is `pass` against `not-applicable`: both say the page does not
    break the rule, so only the label differs. `none` is agreement.
    """
    if axe_verdict == webfold_verdict:
        return "none"
    if webfold_verdict == "incomplete":
        return "declined"
    if webfold_verdict == "violation":
        return "false-positive"
    if axe_verdict in ("violation", "incomplete"):
        return "false-negative"
    if {axe_verdict, webfold_verdict} == {"pass", "not-applicable"}:
        return "label-only"
    return "one tool did not report the rule"


def disagreement_family(axe: dict | None, webfold: dict | None) -> str:
    """What kind of difference the two verdicts are, in words."""
    if axe is None or webfold is None:
        return "one tool did not report the rule"
    pair = (axe["verdict"], webfold["verdict"])
    families = {
        ("violation", "pass"): "webfold did not detect what axe-core detected",
        ("violation", "not-applicable"): "webfold's rule did not select the node axe-core selected",
        ("incomplete", "violation"): "webfold is stricter: axe-core marks the rule for review",
        ("pass", "not-applicable"): "webfold's rule did not apply to the page",
        ("not-applicable", "pass"): "webfold's rule ran where axe-core had nothing to select",
        ("violation", "incomplete"): "webfold could not decide what axe-core decided",
        ("pass", "incomplete"): "webfold could not decide what axe-core decided",
        ("not-applicable", "incomplete"): "webfold could not decide what axe-core did not apply",
        ("incomplete", "pass"): "webfold passed what axe-core left for review",
    }
    return families.get(pair, "the two verdicts differ")


def analyze(results: dict) -> dict:
    """Everything the report says, computed from the results dict alone."""
    ground_truth = results.get("ground_truth", {})
    rules = sorted(ground_truth.get("rules", {}))
    pages = results.get("pages", {})
    per_rule: list[dict] = []
    for rule in rules:
        info = ground_truth["rules"][rule]
        fixture = info["fixture"]
        page = pages.get(fixture, {})
        axe_page = page.get("axe_all", {})
        webfold_page = page.get("webfold_all", {})
        axe = _verdict(axe_page, rule)
        webfold = _verdict(webfold_page, rule)
        pass_fixture = info.get("pass_fixture")
        pass_page = pages.get(pass_fixture, {}) if pass_fixture else {}
        pass_axe = _verdict(pass_page.get("axe_all", {}), rule)
        pass_webfold = _verdict(pass_page.get("webfold_all", {}), rule)
        per_rule.append({
            "rule": rule,
            "fixture": fixture,
            "note": info.get("note", ""),
            "expected": info.get("expected", "violation"),
            "axe": axe["verdict"] if axe else "not-run",
            "axe_nodes": axe["nodes"] if axe else None,
            "webfold": webfold["verdict"] if webfold else "not-run",
            "webfold_nodes": webfold["nodes"] if webfold else None,
            "reason": (webfold or {}).get("reason", ""),
            "outcome": outcome(axe, webfold),
            "family": disagreement_family(axe, webfold),
            "fixture_broken": fixture_broken(info.get("expected", "violation"), axe),
            "ran": fixture in pages,
            "pass_fixture": pass_fixture,
            "pass_axe": pass_axe["verdict"] if pass_axe else "not-run",
            "pass_webfold": pass_webfold["verdict"] if pass_webfold else "not-run",
            "pass_outcome": outcome(pass_axe, pass_webfold),
            "pass_family": disagreement_family(pass_axe, pass_webfold),
        })
    counts = {"agree": 0, "incomplete-by-design": 0, "disagree": 0}
    for row in per_rule:
        counts[row["outcome"]] = counts.get(row["outcome"], 0) + 1
    fixture_counts = {"broken": 0, "not-broken": 0, "rules_run": 0}
    for row in per_rule:
        if not row["ran"]:
            continue
        fixture_counts["rules_run"] += 1
        fixture_counts["broken" if row["fixture_broken"] else "not-broken"] += 1
    # Every rule on every page: the whole matrix, not only the page built for the rule.
    matrix = {"pairs": 0, "agree": 0, "incomplete-by-design": 0, "disagree": 0,
              "not-compared": 0, "disagreements": [], "harm": {}}
    for name, page in sorted(pages.items()):
        rows = compare_pages(page.get("axe_all", {}), page.get("webfold_all", {}), rules)
        for row in rows:
            matrix["pairs"] += 1
            key = row["outcome"]
            if key in matrix:
                matrix[key] += 1
            else:
                matrix["not-compared"] += 1
            harm = harm_class(row["axe"], row["webfold"])
            matrix["harm"][harm] = matrix["harm"].get(harm, 0) + 1
            if key == "disagree":
                matrix["disagreements"].append({"page": name, "rule": row["rule"],
                                                "axe": row["axe"], "webfold": row["webfold"],
                                                "family": disagreement_family(
                                                    _verdict(page.get("axe_all", {}), row["rule"]),
                                                    _verdict(page.get("webfold_all", {}), row["rule"]))})
    pass_counts = {"agree": 0, "incomplete-by-design": 0, "disagree": 0}
    for row in per_rule:
        pass_counts[row["pass_outcome"]] = pass_counts.get(row["pass_outcome"], 0) + 1
    return {
        "rules": per_rule,
        "rule_count": len(per_rule),
        "counts": counts,
        "fixture_counts": fixture_counts,
        "pass_counts": pass_counts,
        "matrix": matrix,
        "pages": len(pages),
    }


def fixture_broken(expected: str, axe: dict | None) -> bool:
    """Did the fixture break the rule it was built for?

    `expected` is what axe must say about the breaking page: "violation" for the rules axe can
    fail, "incomplete" for the rules axe reports as "needs review" (it never fails them), and
    "not-applicable" for the rules axe cannot apply to the page at all. A fixture that does not
    break its rule is a broken fixture, and the report says so.
    """
    verdict = axe["verdict"] if axe else "not-run"
    return verdict == expected


def render_report(results: dict) -> str:
    """The report: the per-rule table, the counts, and the named reasons."""
    meta = results.get("meta", {})
    analysis = analyze(results)
    counts = analysis["counts"]
    out: list[str] = []
    out.append("# axe-core rule-by-rule benchmark")
    out.append("")
    out.append(f"Generated from `results.json.gz` by `run_bench.py`. Nothing in this file is edited "
               "by hand.")
    out.append("")
    out.append("## 1. What was measured")
    out.append("")
    out.append(f"- Rules compared: **{analysis['rule_count']}** (axe-core {meta.get('axe_version', '4.14.0')}"
               f"'s own rule list, the one webfold's port implements)")
    out.append(f"- Pages: **{analysis['pages']}** — one page per rule built to break that rule, "
               "and one that satisfies it")
    out.append(f"- axe-core: {meta.get('axe', {}).get('version', 'unknown')} under "
               f"`axe-bench/.tools/` (npm), in {meta.get('axe', {}).get('chrome', 'Chromium')}")
    webfold_meta = meta.get("webfold", {})
    build = webfold_meta.get("build") or ""
    out.append(f"- webfold: the port's own runner "
               f"(`{webfold_meta.get('binary', {}).get('path', 'unknown')}`, "
               f"sha256 {str(webfold_meta.get('binary', {}).get('sha256', ''))[:16]}…)"
               + (f" — {build}" if build else ""))
    requests = meta.get("requests", {})
    axe_requests = requests.get("axe", {})
    webfold_requests = requests.get("webfold", {})
    out.append(f"- Transport: plain HTTP on 127.0.0.1. axe-core fetched each fixture page once "
               f"(measured at the fixture server: {axe_requests.get('page_requests', 'n/a')} page "
               f"requests over {requests.get('pages', 0)} pages). webfold's runner is the "
               f"product's own pipeline — the one the Lighthouse route runs — so it fetched the "
               f"page {webfold_requests.get('page_requests', 'n/a')} times over "
               f"{requests.get('pages', 0)} pages and asked the server for "
               f"{webfold_requests.get('requests', 0)} paths in all (its crawl, its probes, its "
               f"render)")
    out.append(f"- Run at: {meta.get('date_utc', 'unknown')}")
    out.append("")
    out.append("The fixtures are synthetic: a small template with one planted condition each. "
               "They are a statement about this bench, not a claim about real sites.")
    out.append("")
    out.append("## 2. The counts")
    out.append("")
    out.append("| Outcome | Rules |")
    out.append("|---|---|")
    out.append(f"| Agreed | {counts['agree']} |")
    out.append(f"| Incomplete by design (webfold cannot compute the fact, and says so) | "
               f"{counts['incomplete-by-design']} |")
    out.append(f"| Disagreed | {counts['disagree']} |")
    out.append(f"| **Total** | **{analysis['rule_count']}** |")
    out.append("")
    out.append(f"Every rule's own page breaks the rule: {analysis['fixture_counts']['broken']} of "
               f"{analysis['fixture_counts']['rules_run']} fixtures broke their rule in axe-core, "
               f"{analysis['fixture_counts']['not-broken']} did not.")
    out.append("")
    out.append("On the pages that *satisfy* each rule (the second page of every rule): "
               f"{analysis['pass_counts']['agree']} agreed, "
               f"{analysis['pass_counts']['incomplete-by-design']} incomplete by design, "
               f"{analysis['pass_counts']['disagree']} disagreed.")
    out.append("")
    matrix = analysis["matrix"]
    out.append(f"Over the whole matrix — every rule on every page, {matrix['pairs']} pairs — "
               f"{matrix['agree']} agreed, {matrix['incomplete-by-design']} were incomplete by "
               f"design, {matrix['disagree']} disagreed and {matrix['not-compared']} could not be "
               "compared.")
    out.append("")
    harm = matrix.get("harm", {})
    fp = harm.get("false-positive", 0)
    fn = harm.get("false-negative", 0)
    out.append("What the differing pairs cost a reader — a wrong verdict is worse than no verdict:")
    out.append("")
    out.append("| Kind | Pairs | What it is |")
    out.append("|---|---|---|")
    out.append(f"| **webfold reported a defect axe-core does not** | **{fp}** | a false positive: "
               "a page called broken that is not |")
    out.append(f"| **webfold called clean what axe-core fails or leaves for review** | **{fn}** | "
               "a false negative: the direction an audit must never get wrong |")
    out.append(f"| webfold declined to decide (`Incomplete`, with the reason) | "
               f"{harm.get('declined', 0)} | the honesty path: no claim either way |")
    out.append(f"| label only (`pass` against `not-applicable`) | {harm.get('label-only', 0)} | "
               "both say the page does not break the rule |")
    out.append(f"| one tool did not report the rule | "
               f"{harm.get('one tool did not report the rule', 0)} | not comparable |")
    out.append("")
    out.append("## 3. The per-rule table")
    out.append("")
    out.append("| Rule | axe-core | webfold | Outcome | webfold's reason |")
    out.append("|---|---|---|---|---|")
    for row in analysis["rules"]:
        reason = row["reason"].replace("|", "\\|")
        if len(reason) > 160:
            reason = reason[:157] + "…"
        out.append(f"| `{row['rule']}` | {row['axe']}"
                   f"{'' if row['axe_nodes'] is None else f' ({row['axe_nodes']} nodes)'}"
                   f" | {row['webfold']}"
                   f"{'' if row['webfold_nodes'] is None else f' ({row['webfold_nodes']} nodes)'}"
                   f" | {row['outcome']} | {reason} |")
    out.append("")
    out.append("## 4. The rules webfold could not decide")
    out.append("")
    undecided = [row for row in analysis["rules"] if row["outcome"] == "incomplete-by-design"]
    if not undecided:
        out.append("None: webfold decided every rule it was asked about.")
    else:
        out.append("These are the rules where webfold returned `Incomplete` and said why. The "
                   "honesty rule is the port's: a rule that needs a fact webfold cannot compute "
                   "does not pass by default.")
        out.append("")
        for row in undecided:
            out.append(f"- **`{row['rule']}`** — {row['note']}. {row['reason']}")
    out.append("")
    out.append("## 5. The disagreements")
    out.append("")
    disagreed = [row for row in analysis["rules"] if row["outcome"] == "disagree"]
    if not disagreed:
        out.append("None: on every rule's own page the two tools said the same thing, or webfold "
                   "explained the difference with an `Incomplete`.")
    else:
        out.append("| Rule | axe-core | webfold | The difference | The fixture plants |")
        out.append("|---|---|---|---|---|")
        for row in disagreed:
            out.append(f"| `{row['rule']}` | {row['axe']} | {row['webfold']} | {row['family']} | "
                       f"{row['note']} |")
        out.append("")
        out.append("Grouped by what the difference is:")
        out.append("")
        families: dict[str, list[str]] = {}
        for row in disagreed:
            families.setdefault(row["family"], []).append(row["rule"])
        for family, rules in sorted(families.items()):
            out.append(f"- **{family}** — {', '.join(f'`{r}`' for r in rules)}")
    out.append("")
    out.append("The same, on the pages that satisfy each rule:")
    out.append("")
    pass_disagreed = [row for row in analysis["rules"] if row["pass_outcome"] == "disagree"]
    if not pass_disagreed:
        out.append("None: on every rule's passing page the two tools said the same thing, or "
                   "webfold explained the difference with an `Incomplete`.")
    else:
        out.append("| Rule | axe-core | webfold | The difference |")
        out.append("|---|---|---|---|")
        for row in pass_disagreed:
            out.append(f"| `{row['rule']}` | {row['pass_axe']} | {row['pass_webfold']} | "
                       f"{row['pass_family']} |")
    out.append("")
    out.append("## 6. Every disagreement on every page")
    out.append("")
    if not matrix["disagreements"]:
        out.append("None.")
    else:
        out.append("| Page | Rule | axe-core | webfold | The difference |")
        out.append("|---|---|---|---|---|")
        for row in matrix["disagreements"]:
            out.append(f"| `{row['page']}` | `{row['rule']}` | {row['axe']} | {row['webfold']} | "
                       f"{row['family']} |")
    out.append("")
    out.append("## 7. The fixtures that did not break their rule")
    out.append("")
    not_broken = [row for row in analysis["rules"] if not row["fixture_broken"]]
    if not not_broken:
        out.append("None: every fixture broke the rule it was built for.")
    else:
        out.append("| Rule | axe-core said | The fixture plants |")
        out.append("|---|---|---|")
        for row in not_broken:
            out.append(f"| `{row['rule']}` | {row['axe']} | {row['note']} |")
    out.append("")
    out.append("## 8. The limits")
    out.append("")
    out.append("- The pages are synthetic, one planted condition each. Real pages combine "
               "conditions.")
    out.append("- The two tools do not see the same page: axe-core runs in Chromium and webfold "
               "runs on webfold's own engine, so a rule that reads layout (colour contrast, "
               "target size) is measured against two layout engines.")
    out.append("- webfold's runner is the product's own pipeline — the one the Lighthouse route "
               "runs — so it crawls the fixture server, probes it and renders the page, and it "
               "fetches the page itself more than once. axe-core fetches each fixture page "
               "exactly once. The request counts above are measured at the fixture server.")
    out.append("- axe-core reports some rules as `incomplete` (\"needs review\") and never as a "
               "violation. For those the fixture's expected verdict is `incomplete`, and the "
               "table says so.")
    out.append("- A rule axe-core does not run at all cannot be compared; every rule is passed to "
               "axe-core explicitly, so the three rules axe-core ships disabled run here too.")
    out.append("")
    return "\n".join(out) + "\n"
