"""Map each tool's reported rules to catalogue defects.

Rule keys
  seomator:    "seomator:<ruleId>" (the ids printed by `seomator audit --format json` match the incumbent
               list exactly; the prefix is added here)
  squirrelscan: "squirrelscan:<family>/<rule>" with the family directory renamed to the incumbent
               spelling (a11y->accessibility, ax->agent-experience, perf->performance,
               schema->structured-data, integrity->site-integrity), and links/broken-* mapped to
               reliability/broken-* as the incumbent list spells them.
  webfold:     the finding code, e.g. "MISSING_TITLE" or "A11Y_SKIP_LINK".

A webfold code counts as a defect's detector when it appears in the COVERAGE table row of any of the
defect's incumbent_ids, or in webfold_extra_map.json for that defect id.
"""
from __future__ import annotations

import json
import os
import re
from pathlib import Path

BENCH_DIR = Path(__file__).resolve().parent
# The crate's source and the incumbent id lists live in the repository this bench is part of. The
# old defaults pointed at a container path (/home/user/webfold) that does not exist here, so the
# COVERAGE tables were silently read from nothing; resolve them from the repo root, with the
# environment overriding both (Orca item 898).
_REPO_ROOT = Path(os.environ.get("WEBFOLD_REPO") or BENCH_DIR.parent.parent)
DEFAULT_SEO_RULES = _REPO_ROOT / "crates" / "webfold-seo" / "src" / "seo_rules"
DEFAULT_INCUMBENTS = _REPO_ROOT / "docs" / "seo" / "incumbents"
EXTRA_MAP = BENCH_DIR / "webfold_extra_map.json"

SQUIRREL_FAMILY = {
    "a11y": "accessibility",
    "ax": "agent-experience",
    "perf": "performance",
    "schema": "structured-data",
    "integrity": "site-integrity",
}
SQUIRREL_OVERRIDES = {
    "links/broken-links": "reliability/broken-links",
    "links/broken-external-links": "reliability/broken-external-links",
    "links/broken-anchors": "reliability/broken-anchors",
}
PREFIX = {
    "seomator": "seomator:",
    "squirrel": "squirrelscan:",
    "webfold": "",
    "isagentready": "isagentready:",
}

# A COVERAGE row is either a tuple ("id", "CODE") or the macro form "id" => "CODE",
_TUPLE_RE = re.compile(r'\(\s*"((?:seomator|squirrelscan):[^"]+)"\s*,\s*"([A-Z][A-Z0-9_]*)"\s*,?\s*\)')
_ARROW_RE = re.compile(r'"((?:seomator|squirrelscan):[^"]+)"\s*=>\s*"([A-Z][A-Z0-9_]*)"')


def normalize_squirrel(rule: str) -> str:
    """Return the incumbent-form squirrelscan id for a rule id printed by squirrelscan."""
    rule = SQUIRREL_OVERRIDES.get(rule, rule)
    family, sep, rest = rule.partition("/")
    if sep and family in SQUIRREL_FAMILY:
        rule = f"{SQUIRREL_FAMILY[family]}/{rest}"
    return f"squirrelscan:{rule}"


def normalize_rule(tool: str, rule: str | None) -> str | None:
    if rule is None:
        return None
    if tool == "seomator":
        return f"seomator:{rule}"
    if tool == "squirrel":
        return normalize_squirrel(rule)
    # webfold codes and isagentready rule ids are used as printed.
    return rule


def load_incumbent_ids(incumbents_dir: Path = DEFAULT_INCUMBENTS) -> set[str]:
    ids: set[str] = set()
    for path in sorted(incumbents_dir.glob("*.txt")):
        for line in path.read_text(encoding="utf-8").splitlines():
            line = line.strip()
            # is-agent-ready's ids are the bench adapter's rule ids (tools/isagentready.py), listed
            # here per family like the incumbents' own rule ids (Orca item 782).
            if line.startswith(("seomator:", "squirrelscan:", "isagentready:")):
                ids.add(line)
    return ids


def parse_coverage_text(text: str) -> dict[str, set[str]]:
    """Parse COVERAGE rows from one Rust source file into {incumbent_id: {codes}}."""
    out: dict[str, set[str]] = {}
    for regex in (_TUPLE_RE, _ARROW_RE):
        for incumbent, code in regex.findall(text):
            if incumbent.startswith("squirrelscan:"):
                incumbent = normalize_squirrel(incumbent[len("squirrelscan:"):])
            out.setdefault(incumbent, set()).add(code)
    return out


def load_webfold_coverage(seo_rules_dir: Path = DEFAULT_SEO_RULES) -> dict[str, set[str]]:
    """Union of the COVERAGE tables under src/seo_rules. tests.rs files are skipped."""
    coverage: dict[str, set[str]] = {}
    for path in sorted(seo_rules_dir.rglob("*.rs")):
        if path.name == "tests.rs" or path.name.endswith("_tests.rs"):
            continue
        text = path.read_text(encoding="utf-8", errors="replace")
        for incumbent, codes in parse_coverage_text(text).items():
            coverage.setdefault(incumbent, set()).update(codes)
    return coverage


def load_extra_map(path: Path = EXTRA_MAP) -> dict[str, set[str]]:
    if not path.exists():
        return {}
    raw = json.loads(path.read_text(encoding="utf-8"))
    return {k: set(v) for k, v in raw.items() if not k.startswith("_")}


def webfold_codes_for(defect: dict, coverage: dict[str, set[str]], extra: dict[str, set[str]]) -> set[str]:
    codes: set[str] = set(extra.get(defect["id"], set()))
    for incumbent in defect["incumbent_ids"]:
        codes |= coverage.get(incumbent, set())
    return codes


def mapped_keys(defect: dict, tool: str, coverage: dict[str, set[str]], extra: dict[str, set[str]]) -> set[str]:
    """Rule keys that count as detecting this defect for the given tool."""
    if tool == "webfold":
        return webfold_codes_for(defect, coverage, extra)
    prefix = PREFIX[tool]
    return {i for i in defect["incumbent_ids"] if i.startswith(prefix)}


def claimed(defect: dict, tool: str, catalogue: set[str], coverage: dict[str, set[str]],
            extra: dict[str, set[str]]) -> bool:
    """A defect is claimed by a tool when the tool has a rule for it (see README)."""
    if tool == "webfold":
        return bool(webfold_codes_for(defect, coverage, extra))
    return bool(mapped_keys(defect, tool, coverage, extra) & catalogue)


def catalogue_from_raw(tool: str, raw: dict, categories_raw: dict | None = None) -> set[str]:
    """Every rule id the tool's own output shows it evaluated, in normalised form.

    SEOmator and squirrelscan list their rule ids in their output. is-agent-ready lists none, so
    its catalogue is the set of rules the bench adapter evaluated on this run's two documents
    (the default audit and the --seo --aeo --geo audit), derived field by field from what the tool
    returned; a rule counts as evaluated exactly when the field it judges was present.
    """
    keys: set[str] = set()
    if tool == "isagentready":
        from tools.isagentready import evaluated_rules  # noqa: PLC0415 - avoids a cycle at import
        for rule in evaluated_rules(raw, categories_raw):
            keys.add(normalize_rule(tool, rule))
    elif tool == "seomator":
        for category in raw.get("categoryResults", []):
            for result in category.get("results", []):
                if result.get("ruleId"):
                    keys.add(normalize_rule("seomator", result["ruleId"]))
    elif tool == "squirrel":
        for rule in raw.get("rules", []):
            if rule.get("ruleId"):
                keys.add(normalize_rule("squirrel", rule["ruleId"]))
    return keys


def rule_key(tool: str, finding: dict) -> str | None:
    """The normalised rule key of one finding."""
    rule = finding.get("rule")
    if rule is None:
        return None
    return normalize_rule(tool, rule)


if __name__ == "__main__":
    import sys
    cov = load_webfold_coverage()
    print(f"{len(cov)} incumbent ids covered by webfold COVERAGE tables", file=sys.stderr)
