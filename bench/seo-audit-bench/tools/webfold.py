"""webfold adapter: `$WEBFOLD_BIN seo-audit <url> --json --max-pages N`.

WEBFOLD_BIN must point at the `webfold` binary (cargo build --release --bin webfold). The audit
reaches loopback when WEBFOLD_ALLOW_LOOPBACK=1 is in the environment, which the bench sets for
every child; the adapter passes no loopback flag, because the flag was removed in favour of the
environment variable.
"""
from __future__ import annotations

import json
import os
from pathlib import Path

from pathlib import Path

from tools.common import BENCH_DIR, CERT_PATH, child_env, result_template, run_measured, tail

NAME = "webfold"
SEVERITY = {"error": "error", "critical": "error", "high": "error", "fail": "error",
            "warning": "warning", "warn": "warning", "medium": "warning",
            "info": "info", "notice": "info", "low": "info", "advisory": "info"}


def build_command(binary: str, url: str, max_pages: int) -> list[str]:
    # The webfold-seo-bench binary takes the URL as its first positional argument (its usage is
    # `webfold-seo-bench <url> [--max-pages N] [--json] ...`); the `seo-audit` subcommand token
    # belongs to the shipped `webfold` CLI only, and passing it here made the bench refuse every
    # run (Orca item 898).
    return [binary, url, "--json", "--max-pages", str(max_pages)]


def trust_bundle() -> str:
    """CA bundle for the webfold child: the system roots plus the benchmark's self-signed certificate.

    webfold loads its roots with rustls-native-certs, which reads SSL_CERT_FILE. Verification stays on.
    """
    system = None
    for candidate in ("/etc/ssl/certs/ca-certificates.crt", "/etc/pki/tls/certs/ca-bundle.crt"):
        if os.path.isfile(candidate):
            system = Path(candidate)
            break
    bundle = BENCH_DIR / ".certs" / "webfold-ca-bundle.pem"
    parts = [system.read_text(encoding="utf-8", errors="replace")] if system else []
    parts.append(CERT_PATH.read_text(encoding="utf-8"))
    bundle.write_text("\n".join(parts), encoding="utf-8")
    return str(bundle)


def parse(doc: dict) -> tuple[list[dict], int | None]:
    findings: list[dict] = []
    for f in doc.get("findings", []):
        findings.append({
            "rule": f.get("code"),
            "url": f.get("url"),
            "severity": SEVERITY.get(str(f.get("severity", "")).lower(), "info"),
            "message": f.get("message", ""),
            "category": f.get("category"),
            "penalized": f.get("penalized"),
            # webfold folds several rule codes that report the same problem into one finding; the
            # folded codes still count as reported for detection, never as extra findings.
            "also": [c for c in f.get("also", []) if isinstance(c, str)],
        })
    pages = doc.get("pages")
    return findings, (len(pages) if isinstance(pages, list) else None)


def run(url: str, max_pages: int, out_dir: Path, timeout: int = 600) -> dict:
    out_dir = Path(out_dir).resolve()
    res = result_template()
    raw_path = out_dir / "webfold-raw.json"
    res["raw_path"] = str(raw_path)
    binary = os.environ.get("WEBFOLD_BIN", "")
    if not binary:
        res["error"] = ("WEBFOLD_BIN is not set; point it at the webfold-seo-bench binary "
                        "(cargo build --release --bin webfold-seo-bench in /home/user/webfold)")
        return res
    if not (os.path.isfile(binary) and os.access(binary, os.X_OK)):
        res["error"] = (f"WEBFOLD_BIN={binary} is not an executable file; build it with "
                        "cargo build --release --bin webfold-seo-bench in /home/user/webfold")
        return res
    stdout = out_dir / "webfold-stdout.json"
    stderr = out_dir / "webfold-stderr.txt"
    cmd = build_command(binary, url, max_pages)
    env = child_env({"SSL_CERT_FILE": trust_bundle()})
    measured = run_measured(cmd, out_dir, stdout, stderr, env=env, timeout=timeout)
    res.update({k: measured[k] for k in ("exit_code", "wall_s", "cpu_s", "peak_rss_mb", "tree_peak_rss_mb", "tree_max_procs",
                                       "timed_out")})
    if measured.get("spawn_error"):
        res["error"] = measured["spawn_error"]
        return res
    if measured["timed_out"]:
        res["error"] = f"timed out after {timeout} s"
        return res
    if measured["exit_code"] != 0:
        res["error"] = f"exit {measured['exit_code']}: {tail(stderr, 800) or tail(stdout, 800)}"
        return res
    try:
        raw = stdout.read_bytes()
        doc = json.loads(raw.decode("utf-8"))
    except (OSError, json.JSONDecodeError, UnicodeDecodeError) as exc:
        res["error"] = f"unparseable JSON on stdout: {exc}"
        return res
    raw_path.write_bytes(raw)
    findings, pages = parse(doc)
    res["findings"] = findings
    res["pages_audited"] = pages
    res["ok"] = True
    return res
