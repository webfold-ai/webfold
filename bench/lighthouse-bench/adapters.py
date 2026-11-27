"""Adapters for the two tools: binary and Chromium discovery, command lines, and LHR summaries.

Both tools write a Lighthouse Result (LHR) JSON. `lhr_summary` reduces one to the fields the benchmark
keeps, so results.json never holds whole LHRs.
"""
from __future__ import annotations

import glob
import hashlib
import os
import subprocess
from pathlib import Path

BENCH_DIR = Path(__file__).resolve().parent
TOOLS_DIR = BENCH_DIR / ".tools"
LH_CLI = TOOLS_DIR / "node_modules" / "lighthouse" / "cli" / "index.js"
LH_PACKAGE = TOOLS_DIR / "node_modules" / "lighthouse" / "package.json"
RELEASE_BIN = "/home/user/webfold-target-release/release/webfold-seo-bench"
DEBUG_BIN = "/home/user/webfold/target/debug/webfold-seo-bench"
LH_CHROME_FLAGS = "--headless=new --no-sandbox"
LH_CHROME_FLAGS_FALLBACK = "--headless=new --no-sandbox --disable-gpu --disable-dev-shm-usage"


def _has_lighthouse_route(binary: str) -> bool:
    """True when the binary has the `lighthouse` subcommand (its usage line names it)."""
    try:
        proc = subprocess.run([binary, "lighthouse", "--help"], capture_output=True, text=True, timeout=30)
    except (OSError, subprocess.TimeoutExpired):
        return False
    return proc.returncode == 0 and "webfold-seo-bench lighthouse" in (proc.stdout + proc.stderr)


def select_webfold_binary(requested: str | None = None) -> dict:
    """WEBFOLD_BIN if set, else the release build when it has the route, else the debug build.

    Returns the path plus provenance (profile, size, mtime, sha256). The debug fallback is the expected
    case: the release build in use here predates the `lighthouse` subcommand.
    """
    candidates = [requested] if requested else [os.environ.get("WEBFOLD_BIN") or RELEASE_BIN, DEBUG_BIN]
    checked: list[str] = []
    for path in candidates:
        if not path or not os.path.isfile(path) or not os.access(path, os.X_OK):
            checked.append(f"{path}: missing")
            continue
        if _has_lighthouse_route(path):
            return binary_provenance(path)
        checked.append(f"{path}: no lighthouse subcommand")
    raise RuntimeError("no webfold binary with a lighthouse subcommand: " + "; ".join(checked))


def binary_provenance(path: str) -> dict:
    st = os.stat(path)
    digest = hashlib.sha256()
    with open(path, "rb") as fh:
        for block in iter(lambda: fh.read(1 << 20), b""):
            digest.update(block)
    profile = "debug" if "/debug/" in path else "release" if "/release/" in path else "unknown"
    return {"path": path, "profile": profile, "size_bytes": st.st_size,
            "mtime_utc": _iso(st.st_mtime), "sha256": digest.hexdigest()}


def _iso(ts: float) -> str:
    from datetime import datetime, timezone
    return datetime.fromtimestamp(ts, timezone.utc).isoformat(timespec="seconds")


def chrome_path() -> str:
    """`CHROME_PATH` when executable, else `/opt/pw-browsers/chromium`, else a `chromium-*` chrome.

    `CHROME_PATH` is read because `/opt/pw-browsers` is the Playwright image's layout: on any other
    machine the bench could not find a browser at all and the accessibility columns above (and every
    other Lighthouse number) could not be regenerated without root. The sibling axe bench already
    takes its browser from `AXE_BENCH_CHROME`, for the same reason.
    """
    for candidate in (os.environ.get("CHROME_PATH", ""), "/opt/pw-browsers/chromium"):
        if candidate and os.path.isfile(candidate) and os.access(candidate, os.X_OK):
            return candidate
    for found in sorted(glob.glob("/opt/pw-browsers/chromium-*/*/chrome")):
        if os.access(found, os.X_OK):
            return found
    raise RuntimeError("no Chromium executable found: set CHROME_PATH, or install one under /opt/pw-browsers")


def chrome_version(path: str) -> str:
    try:
        proc = subprocess.run([path, "--version"], capture_output=True, text=True, timeout=30)
        return (proc.stdout or proc.stderr).strip() or f"exit {proc.returncode}"
    except (OSError, subprocess.TimeoutExpired) as exc:
        return f"unavailable: {type(exc).__name__}: {exc}"


def lighthouse_version() -> str:
    import json
    return json.loads(LH_PACKAGE.read_text(encoding="utf-8"))["version"]


def webfold_command(binary: str, url: str, form_factor: str, out_path: Path) -> list[str]:
    return [binary, "lighthouse", url, "--output", "json", "--quiet",
            "--form-factor", form_factor, "--output-path", str(out_path)]


def lighthouse_command(node: str, url: str, form_factor: str, out_path: Path, chrome_flags: str) -> list[str]:
    cmd = [node, str(LH_CLI), url, "--output=json", f"--output-path={out_path}", "--quiet",
           f"--chrome-flags={chrome_flags}", f"--form-factor={form_factor}", "--no-enable-error-reporting"]
    if form_factor == "desktop":
        cmd.append("--preset=desktop")
    return cmd


def lhr_summary(lhr: dict) -> dict:
    """Reduce an LHR to: categories (id -> score or None), audits (id -> compact record), audit_refs
    (category -> audit ids) and the Lighthouse and user-agent strings.

    Audit records use short keys: mode (scoreDisplayMode), score, value (numericValue), error
    (errorMessage, truncated), modelled (true when the tool marked the figure as modelled).
    """
    categories = {cid: (cat.get("score")) for cid, cat in (lhr.get("categories") or {}).items()}
    audit_refs = {cid: [ref["id"] for ref in (cat.get("auditRefs") or [])]
                  for cid, cat in (lhr.get("categories") or {}).items()}
    audits: dict[str, dict] = {}
    for aid, audit in (lhr.get("audits") or {}).items():
        err = audit.get("errorMessage")
        rec = {"mode": audit.get("scoreDisplayMode"), "score": audit.get("score"),
               "value": audit.get("numericValue")}
        if err:
            rec["error"] = str(err)[:300]
        if audit.get("modelled"):
            rec["modelled"] = True
        audits[aid] = rec
    return {"categories": categories, "audits": audits, "audit_refs": audit_refs,
            "lighthouse_version": lhr.get("lighthouseVersion"),
            "user_agent": lhr.get("userAgent"),
            "fetch_time": lhr.get("fetchTime"),
            "form_factor": (lhr.get("configSettings") or {}).get("formFactor")}
