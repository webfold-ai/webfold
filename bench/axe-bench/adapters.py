"""The two adapters: axe-core 4.14.0 under `.tools/`, and webfold's own port.

Both tools answer the same question for one page: what did each rule decide, and how many nodes
did it report? The adapters reduce each tool's output to that shape, so `results.json` holds
verdicts and node counts rather than whole axe results.

The verdict vocabulary is the same for both tools:

  violation       the rule found nodes that break it
  incomplete      the rule could not decide (axe: "needs review"; webfold: the honesty path)
  pass            the rule ran and found nothing wrong
  not-applicable  the page had nothing for the rule to select
  not-run         the rule is not in the tool's output at all
"""
from __future__ import annotations

import hashlib
import json
import os
import shutil
import subprocess
from pathlib import Path

BENCH_DIR = Path(__file__).resolve().parent
TOOLS_DIR = BENCH_DIR / ".tools"
RUNNER = BENCH_DIR / "axe_runner.js"
# The axe-core version the bench measures: the one Lighthouse 13.6.0 depends on.
AXE_VERSION = "4.14.0"
# The npm packages the axe side needs, pinned. `puppeteer` brings a Chrome with it; with
# `puppeteer-core` the machine must have a Chromium of its own.
NPM_PACKAGES = ["axe-core@4.14.0", "puppeteer@24.16.0"]
# The webfold binary: the port's own runner (webfold's `examples/axe_dump.rs`).
RELEASE_BIN = "/home/ctown-admin/factory/.target/axe-100/release/examples/axe_dump"
DEBUG_BIN = "/home/ctown-admin/factory/.target/axe-100/debug/examples/axe_dump"
# The bench's own tools directory: the runner copied there, next to the npm packages.
LOCAL_BIN = TOOLS_DIR / "bin" / "axe_dump"

VERDICTS = ("violation", "incomplete", "pass", "not-applicable", "not-run")


def _iso(ts: float) -> str:
    from datetime import datetime, timezone
    return datetime.fromtimestamp(ts, timezone.utc).isoformat(timespec="seconds")


def binary_provenance(path: str) -> dict:
    """The binary's path, size, mtime and sha256: what the report names as the tool under test."""
    st = os.stat(path)
    digest = hashlib.sha256()
    with open(path, "rb") as handle:
        for block in iter(lambda: handle.read(1 << 20), b""):
            digest.update(block)
    profile = "debug" if "/debug/" in path else "release" if "/release/" in path else "unknown"
    return {"path": path, "profile": profile, "size_bytes": st.st_size,
            "mtime_utc": _iso(st.st_mtime), "sha256": digest.hexdigest()}


def select_webfold_binary(requested: str | None = None) -> dict:
    """The webfold runner: WEBFOLD_AXE_BIN if set, else the release build, else the debug build.

    The binary is webfold's own: the port's rules run over webfold's document, cascade,
    accessible-name computation and layout, exactly as the Lighthouse route runs them.
    """
    candidates = [requested] if requested else [os.environ.get("WEBFOLD_AXE_BIN"),
                                                str(LOCAL_BIN), RELEASE_BIN, DEBUG_BIN]
    checked: list[str] = []
    for path in candidates:
        if not path or not os.path.isfile(path) or not os.access(path, os.X_OK):
            checked.append(f"{path}: missing")
            continue
        return binary_provenance(path)
    raise RuntimeError("no webfold axe runner found: " + "; ".join(checked))


def node_path() -> str | None:
    """The node binary, or None when there is none."""
    return shutil.which("node")


def tools_present() -> dict:
    """What the bench needs from `.tools/`: the axe-core package and a browser driver."""
    axe_pkg = TOOLS_DIR / "node_modules" / "axe-core" / "package.json"
    puppeteer = TOOLS_DIR / "node_modules" / "puppeteer" / "package.json"
    puppeteer_core = TOOLS_DIR / "node_modules" / "puppeteer-core" / "package.json"
    out = {"axe_core": axe_pkg.exists(), "node": node_path()}
    if axe_pkg.exists():
        out["axe_core_version"] = json.loads(axe_pkg.read_text(encoding="utf-8"))["version"]
    if puppeteer.exists():
        out["browser_driver"] = "puppeteer"
        out["browser_driver_version"] = json.loads(puppeteer.read_text(encoding="utf-8"))["version"]
    elif puppeteer_core.exists():
        out["browser_driver"] = "puppeteer-core"
        out["browser_driver_version"] = json.loads(
            puppeteer_core.read_text(encoding="utf-8"))["version"]
    else:
        out["browser_driver"] = None
    return out


def axe_command(jobs_file: Path, out_file: Path) -> list[str]:
    """The axe-core command: the node runner with the jobs file and the output file."""
    node = node_path() or "node"
    return [node, str(RUNNER), str(jobs_file), str(out_file)]


def webfold_command(binary: str, url: str, out_path: Path) -> list[str]:
    """The webfold command: the port's runner over one URL."""
    return [binary, url, "--output", str(out_path)]


def _verdict_map(rules: list[dict]) -> dict[str, dict]:
    """One rule list (violations, incomplete, passes, inapplicable) as {rule id: record}."""
    out: dict[str, dict] = {}
    for rule in rules:
        out[rule["id"]] = {"nodes": rule.get("nodes", 0)}
    return out


# axe-core puts a rule in every result group where it has nodes: a rule with one failing and
# one passing node is in both `violations` and `passes`. The bench wants one verdict per rule,
# so the groups are read in this order and the first one a rule appears in wins.
AXE_GROUP_ORDER = (
    ("violation", "violations"),
    ("incomplete", "incomplete"),
    ("pass", "passes"),
    ("not-applicable", "inapplicable"),
)


def axe_summary(payload: dict) -> dict[str, dict]:
    """The axe-core result of every page: {page name: {rule id: {verdict, nodes}}}."""
    out: dict[str, dict] = {}
    for record in payload.get("results", []):
        page: dict[str, dict] = {}
        for verdict, key in AXE_GROUP_ORDER:
            for rule_id, info in _verdict_map(record.get(key, [])).items():
                page.setdefault(rule_id, {"verdict": verdict, "nodes": info["nodes"]})
        out[record["name"]] = page
    return out


def webfold_summary(payload: dict) -> dict[str, dict]:
    """The webfold result of one page: {rule id: {verdict, nodes, reason}}."""
    page: dict[str, dict] = {}
    for rule in payload.get("violations", []):
        page[rule["id"]] = {"verdict": "violation", "nodes": len(rule.get("nodes", []))}
    for rule in payload.get("incomplete", []):
        page[rule["id"]] = {"verdict": "incomplete", "nodes": len(rule.get("nodes", [])),
                            "reason": _reason(rule)}
    for rule_id in payload.get("passes", []):
        page.setdefault(rule_id, {"verdict": "pass", "nodes": 0})
    for rule_id in payload.get("not_applicable", []):
        page.setdefault(rule_id, {"verdict": "not-applicable", "nodes": 0})
    return page


def _reason(rule: dict) -> str:
    """Why a rule could not decide: the explanation of its first node."""
    nodes = rule.get("nodes") or []
    if not nodes:
        return ""
    return (nodes[0].get("explanation") or "").strip()
