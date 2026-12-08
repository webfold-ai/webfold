#!/usr/bin/env python3
"""Check that the repair ledger covers its frozen source receipts."""

from __future__ import annotations

import argparse
import copy
import hashlib
import json
from pathlib import Path
import sys
import tempfile


ROOT = Path(__file__).resolve().parents[2]
LEDGER = ROOT / "docs/REPAIR-LEDGER.json"
RELOCATED = ROOT / "docs/REPAIR-LEDGER-RELOCATED.json"
SOURCE_RECEIPTS = (
    "benchmarks/review/core-audit.json",
    "benchmarks/review/runtime-audit.json",
    "benchmarks/review/application-audit.json",
    "benchmarks/review/harness-audit.json",
    "benchmarks/review/cli-harness-audit.json",
)
REQUIRED_SOURCES = set(SOURCE_RECEIPTS) | {
    "docs/ADVERSARIAL-REVIEW.md",
    "benchmarks/review/evidence.json",
    "benchmarks/review/live-pages/visual-source-review.json",
    "benchmarks/review/live-pages/visual-output-review.json",
    "benchmarks/review/live-pages/harsh-review.json",
    "benchmarks/review/live-pages/README.md",
    "benchmarks/review/live-pages/analysis-all/analysis.json",
    "benchmarks/review/live-pages/verification.json",
    "paper/webfold.md",
    "paper/DATASET-TASKS.md",
    "proof/README.md",
    "SECURITY.md",
    "docs/ACQUISITION-ISSUES.md",
    "benchmarks/competitive/VALIDATION-BACKLOG.md",
    "benchmarks/competitive/FAILURE-LEDGER.json",
    "benchmarks/dataset/manifest.json",
    "tools/webfold/check_dataset.py",
    "exempt.txt",
    ".github/workflows/ci.yml",
    ".gitlab-ci.yml",
    "Cargo.lock",
    "Cargo.toml",
    "benchmarks/review/corpus/contracts.json",
    "benchmarks/review/corpus/contracts-v2.json",
}
ALLOWED_STATUS = {
    "open_current", "open_static", "recheck_required", "fixed_verified",
    "detached_boundary", "evidence_boundary", "policy_or_external",
    "historical_unconfirmed", "unmeasured",
}


def digest(path: Path) -> str:
    return hashlib.sha256(path.read_bytes()).hexdigest()


def load_relocated(path: Path) -> tuple[dict, dict]:
    """Rows for sources moved out of the repository or edited after the ledger froze them.

    The ledger itself is frozen evidence and is never rewritten; this sidecar keeps the ledger's
    digest beside the digest of the moved or edited bytes, so a move cannot change a source silently.
    """
    if not path.is_file():
        return {}, {}
    data = json.loads(path.read_text(encoding="utf-8"))
    moved, edited = {}, {}
    for row in data.get("relocated_sources", []):
        for key in ("path", "ledger_sha256", "moved_sha256", "moved_bytes", "destination"):
            if not row.get(key):
                raise ValueError(f"relocated source row lacks {key}: {row.get('path')}")
        moved[row["path"]] = row
    for row in data.get("edited_sources", []):
        for key in ("path", "ledger_sha256", "edited_sha256", "edited_bytes", "reason"):
            if not row.get(key):
                raise ValueError(f"edited source row lacks {key}: {row.get('path')}")
        edited[row["path"]] = row
    return moved, edited


def check(path: Path, relocated: Path = RELOCATED) -> dict:
    data = json.loads(path.read_text(encoding="utf-8"))
    moved, edited = load_relocated(relocated)
    findings = data.get("source_findings")
    if not isinstance(findings, list):
        raise ValueError("source_findings must be a list")
    ids = [row.get("id") for row in findings if isinstance(row, dict)]
    if len(ids) != len(findings) or any(not isinstance(value, str) or not value for value in ids):
        raise ValueError("every source finding needs a string ID")
    if len(ids) != len(set(ids)):
        raise ValueError("duplicate ledger finding ID")
    unknown = sorted({row.get("status") for row in findings} - ALLOWED_STATUS)
    if unknown:
        raise ValueError(f"unknown status values: {unknown}")
    for row in findings:
        rel = row.get("path")
        if rel and row.get("current_source_sha256") and rel not in moved and rel not in edited:
            source = ROOT / rel
            if not source.is_file() or digest(source) != row["current_source_sha256"]:
                raise ValueError(f"finding source changed; re-review required: {row.get('id')} {rel}")
            if row.get("source_hash_matches") is not None:
                expected_match = row.get("reviewed_source_sha256") == row.get("current_source_sha256")
                if row["source_hash_matches"] is not expected_match:
                    raise ValueError(f"finding source-hash status mismatch: {row.get('id')}")

    source_rows = data.get("source_files")
    if not isinstance(source_rows, list):
        raise ValueError("source_files must be a list")
    source_map = {row.get("path"): row for row in source_rows if isinstance(row, dict)}
    if len(source_map) != len(source_rows):
        raise ValueError("duplicate source path")
    if not REQUIRED_SOURCES.issubset(source_map):
        raise ValueError(
            f"source coverage differs: missing={sorted(REQUIRED_SOURCES - set(source_map))}"
        )
    for rel, row in source_map.items():
        if not isinstance(rel, str) or not rel:
            raise ValueError("invalid source path")
        source = ROOT / rel
        if rel in moved:
            # Moved out of this repository: the ledger's digest must be the one the sidecar recorded.
            if moved[rel]["ledger_sha256"] != row.get("sha256"):
                raise ValueError(f"relocated source does not match the ledger row: {rel}")
            if source.is_file() and digest(source) != moved[rel]["moved_sha256"]:
                raise ValueError(f"relocated source reappeared with different bytes: {rel}")
            continue
        if rel in edited:
            if edited[rel]["ledger_sha256"] != row.get("sha256"):
                raise ValueError(f"edited source does not match the ledger row: {rel}")
            if not source.is_file() or digest(source) != edited[rel]["edited_sha256"] \
                    or source.stat().st_size != edited[rel]["edited_bytes"]:
                raise ValueError(f"edited source changed beyond its recorded edit: {rel}")
            continue
        if not source.is_file():
            raise ValueError(f"source file missing: {rel}")
        if source.stat().st_size != row.get("bytes"):
            raise ValueError(f"source byte count changed: {rel}")
        if digest(source) != row.get("sha256"):
            raise ValueError(f"source hash changed; refresh ledger: {rel}")

    expected = set()
    for rel in SOURCE_RECEIPTS:
        receipt = json.loads((ROOT / rel).read_text(encoding="utf-8"))
        for row in receipt.get("findings", []):
            if not isinstance(row, dict) or not isinstance(row.get("id"), str):
                raise ValueError(f"malformed source finding in {rel}")
            expected.add(row["id"])
    found = set(ids)
    if expected != found:
        raise ValueError(
            f"source-finding coverage differs: missing={sorted(expected - found)}, "
            f"extra={sorted(found - expected)}"
        )
    extras = data.get("cross_cutting", [])
    cross_ids = [row.get("id") for row in extras if isinstance(row, dict)]
    if len(cross_ids) != len(extras) or any(not isinstance(value, str) or not value for value in cross_ids):
        raise ValueError("every cross-cutting item needs a string ID")
    all_ids = ids + cross_ids
    if len(all_ids) != len(set(all_ids)):
        raise ValueError("duplicate ID across ledger sections")
    for row in extras:
        if row.get("status") not in ALLOWED_STATUS:
            raise ValueError(f"unknown cross-cutting status: {row.get('status')}")
        if not isinstance(row.get("closure_gate"), str) or not row["closure_gate"]:
            raise ValueError(f"missing cross-cutting closure gate: {row.get('id')}")
    unavailable = {row.get("reference") for row in data.get("unavailable_references", [])}
    referenced = {ref for row in extras for ref in row.get("sources", [])}
    for ref in referenced:
        if ref in moved:
            continue
        if (ROOT / ref).is_file() and ref not in source_map:
            raise ValueError(f"referenced source is not covered: {ref}")
        if not (ROOT / ref).is_file() and ref not in unavailable:
            raise ValueError(f"unavailable reference lacks disposition: {ref}")
    counts = data.get("counts", {})
    if counts.get("source_findings") != len(ids) or counts.get("cross_cutting") != len(cross_ids):
        raise ValueError("ledger summary counts do not match rows")
    if counts.get("source_files") != len(source_rows):
        raise ValueError("source file count does not match inventory")
    if data.get("historical_data_boundary", {}).get("independent") != "Target 1,200 pages, 120 domains, 6 strata, 300 dev/900 sealed; current count 0.":
        raise ValueError("independent dataset denominator statement changed")
    return {"source_findings": len(ids), "cross_cutting": len(cross_ids),
            "source_files": len(source_rows), "source_receipts": len(SOURCE_RECEIPTS)}


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--ledger", type=Path, default=LEDGER)
    parser.add_argument("--relocated", type=Path, default=RELOCATED)
    parser.add_argument("--controls", action="store_true", help="reject dropped IDs, duplicate IDs and changed source hashes")
    args = parser.parse_args()
    try:
        result = check(args.ledger, args.relocated)
        if args.controls:
            clean = json.loads(args.ledger.read_text(encoding="utf-8"))
            cases = []
            dropped = copy.deepcopy(clean)
            dropped["source_findings"].pop()
            cases.append(("dropped-finding", dropped, "source-finding coverage differs"))
            duplicate = copy.deepcopy(clean)
            duplicate["source_findings"].append(copy.deepcopy(duplicate["source_findings"][0]))
            cases.append(("duplicate-finding", duplicate, "duplicate ledger finding ID"))
            stale = copy.deepcopy(clean)
            stale["source_files"][0]["sha256"] = "0" * 64
            cases.append(("changed-source-hash", stale, "source hash changed"))
            uncovered = copy.deepcopy(clean)
            uncovered["source_files"] = [row for row in uncovered["source_files"]
                                         if row["path"] != "docs/ADVERSARIAL-REVIEW.md"]
            uncovered["counts"]["source_files"] = len(uncovered["source_files"])
            cases.append(("missing-source", uncovered, "source coverage differs"))
            uncited = copy.deepcopy(clean)
            uncited["unavailable_references"] = []
            cases.append(("undisposed-reference", uncited, "unavailable reference lacks disposition"))
            sidecar = json.loads(args.relocated.read_text(encoding="utf-8")) if args.relocated.is_file() else {}
            relocated_cases = []
            if sidecar.get("relocated_sources"):
                bad = copy.deepcopy(sidecar)
                bad["relocated_sources"][0]["ledger_sha256"] = "0" * 64
                relocated_cases.append(("relocated-ledger-digest", bad, "relocated source does not match the ledger row"))
            if sidecar.get("edited_sources"):
                bad = copy.deepcopy(sidecar)
                bad["edited_sources"][0]["edited_sha256"] = "0" * 64
                relocated_cases.append(("edited-beyond-record", bad, "edited source changed beyond its recorded edit"))
            with tempfile.TemporaryDirectory(prefix="webfold-repair-ledger-") as temp:
                for name, mutant, expected in relocated_cases:
                    path = Path(temp) / f"{name}.json"
                    path.write_text(json.dumps(mutant), encoding="utf-8")
                    try:
                        check(args.ledger, path)
                    except ValueError as error:
                        if expected not in str(error):
                            raise ValueError(f"{name}: unexpected rejection: {error}") from error
                    else:
                        raise ValueError(f"{name}: mutation passed")
                for name, mutant, expected in cases:
                    path = Path(temp) / f"{name}.json"
                    path.write_text(json.dumps(mutant), encoding="utf-8")
                    try:
                        check(path, args.relocated)
                    except ValueError as error:
                        if expected not in str(error):
                            raise ValueError(f"{name}: unexpected rejection: {error}") from error
                    else:
                        raise ValueError(f"{name}: mutation passed")
            print("PASS: dropped ID, duplicate ID, source-hash, source-coverage, unavailable-reference and relocated-source mutants rejected")
    except (OSError, ValueError, TypeError, json.JSONDecodeError) as error:
        print(f"REPAIR LEDGER FAIL: {error}", file=sys.stderr)
        return 1
    print("REPAIR LEDGER PASS: " + json.dumps(result, sort_keys=True))
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
