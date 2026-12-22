#!/usr/bin/env python3
"""webfold tooling registry for the ported seo-suite scripts (item 782).

Single source of truth: data/capability-matrix.json. Every script capability
row names its landing target: an in-package script, the webfold / webfold-seo
CLI (crates/webfold-seo), a pending lane, or a recorded deferred decision.

- lane S1: this package (skills/seo-suite/)
- lane S2: crates/webfold-seo audit-parity wave
- lane S3: crates/webfold-seo measurement & content waves
- lane S4: the audit-product repository's product modules (lane S4)

Orchestrating scripts route capability calls through this module. A capability
that has not landed yet is reported as a plain status (with the command that
runs its landed equivalent, when one exists) instead of a missing-file error.
No capability is claimed that the registry does not confirm.
"""
import json
import os
import shutil

HERE = os.path.dirname(os.path.abspath(__file__))
MATRIX_PATH = os.path.join(HERE, os.pardir, "data", "capability-matrix.json")

_cache = {}


def matrix():
    """The ported capability matrix (parsed once per process)."""
    if "matrix" not in _cache:
        with open(MATRIX_PATH, encoding="utf-8") as f:
            _cache["matrix"] = json.load(f)
    return _cache["matrix"]


def _norm(name):
    return name[:-3] if name.endswith(".py") else name


def row_for(name):
    """The matrix row for a script capability, by script name with or without .py."""
    want = _norm(name)
    for entry in matrix().get("entries", []):
        script = entry.get("script") or ""
        if script[:-3] == want:
            return entry
    return None


def is_in_package(name):
    """True when the capability's script ships in this package."""
    return os.path.isfile(os.path.join(HERE, _norm(name) + ".py"))


def webfold_cli():
    """The webfold CLI binary name, or None. The webfold binary dispatches the
    seo subcommands (`webfold seo-audit`, ...); the webfold-seo binary in
    crates/webfold-seo dispatches the same set."""
    for name in ("webfold", "webfold-seo"):
        if shutil.which(name):
            return name
    return None


def _row_field(name, field):
    row = row_for(name)
    return row.get(field) if row else None


def lane_of(name):
    return _row_field(name, "lane")


def target_of(name):
    return _row_field(name, "target")


def status_of(name):
    return _row_field(name, "status")


def ours_command(name):
    return _row_field(name, "ours_command")


def pending_message(name):
    """The plain status for a capability that has not landed in this package."""
    row = row_for(name) or {}
    target = row.get("target") or "see the capability matrix"
    lane = row.get("lane") or "a later slice"
    cmd = row.get("ours_command")
    parts = ["%s: lands with %s (%s)" % (name, lane, target)]
    if cmd:
        parts.append("run the landed equivalent meanwhile: %s" % cmd)
    parts.append("see skills/seo-suite/data/capability-matrix.json")
    return " - ".join(parts)


def step_argv(name, extra=()):
    """An argv for an in-package capability step, or None when it has not landed
    here (the caller then reports pending_message(name))."""
    if is_in_package(name):
        import sys
        return [sys.executable, os.path.join(HERE, _norm(name) + ".py"), *extra]
    return None


def audit_chain_snippet(site, local, scripts_line):
    """The printed audit-chain block for ops agendas (item 782 adaptation).

    The audit-chain engines live in crates/webfold-seo (lanes S2-S3); the
    webfold CLI runs the crawl+audit today. The in-package sitemap_audit.py
    ships with this package and stays usable standalone.
    """
    binary = webfold_cli()
    lines = ["  ```sh", "  " + scripts_line]
    if binary:
        lines.append('  %s seo-audit %s --json --out "$C/audit.json"%s' % (
            binary, site, "  # local dev site" if local else ""))
    else:
        lines.append("  # webfold CLI not on PATH: build it (cargo build -p webfold-seo) or install webfold")
    lines.append("  # site_crawl / sitemap_audit / health_score / link_graph engine parity lands with"
                 " lanes S2-S3 (crates/webfold-seo); see skills/seo-suite/data/capability-matrix.json")
    lines.append("  ```")
    return lines
