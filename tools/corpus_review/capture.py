#!/usr/bin/env python3
"""Capture paired extractor outputs and hash-addressed corpus receipts."""

from __future__ import annotations

import argparse
from collections import Counter
from datetime import datetime, timezone
import difflib
import gzip
import hashlib
import json
import math
import os
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile
from urllib.parse import urlparse


ROOT = Path(__file__).resolve().parents[2]
DEFAULT_CORPUS = Path("/tmp/webfold-review-html-extractor/crates/html-extractor/tests/fixtures")
DEFAULT_OUT = ROOT / "benchmarks/review/corpus/baseline"
FALLBACK_URL = "https://example.test/"
SCHEMA = 1
NORMALISER = "whitespace-collapse-lowercase-v1"
EXPECTED_POSITIVE_CHECKS = 121
EXPECTED_FORBIDDEN_CHECKS = 90


class CaptureError(RuntimeError):
    pass


def sha256(data: bytes) -> str:
    return hashlib.sha256(data).hexdigest()


def canonical_json(value: object) -> bytes:
    return json.dumps(value, sort_keys=True, separators=(",", ":"), ensure_ascii=False).encode("utf-8")


def run_git(path: Path, *args: str) -> str | None:
    try:
        result = subprocess.run(
            ["git", "-C", str(path), *args], capture_output=True, text=True,
            timeout=5, check=False,
        )
    except (OSError, subprocess.TimeoutExpired):
        return None
    return result.stdout.strip() if result.returncode == 0 else None


def source_files(project: Path) -> list[Path]:
    found: set[Path] = set()
    for folder in (project / "src", project / "crates"):
        if folder.is_dir():
            found.update(p for p in folder.rglob("*.rs") if p.is_file())
    for path in project.rglob("Cargo.toml"):
        if not {"target", ".git", ".lake", "benchmarks"}.intersection(path.relative_to(project).parts):
            found.add(path)
    for path in project.rglob("Cargo.lock"):
        if not {"target", ".git", ".lake", "benchmarks"}.intersection(path.relative_to(project).parts):
            found.add(path)
    for name in ("Cargo.toml", "Cargo.lock", "build.rs"):
        if (project / name).is_file():
            found.add(project / name)
    if project.resolve() == ROOT.resolve():
        for name in (
            "proof/extract_algebra.rs",
            "proof/extract_algebra_parts/core.rs",
            "proof/extract_algebra_parts/cdp.rs",
            "proof/extract_algebra_parts/grid.rs",
            "proof/extract_algebra_parts/font.rs",
            ".cargo/config.toml",
            "tools/corpus_review/main.rs",
            "tools/corpus_review/capture.py",
        ):
            path = project / name
            if path.is_file():
                found.add(path)
    return sorted(found)


def project_identity(project: Path) -> dict:
    project = project.resolve()
    files = source_files(project)
    hashes = {p.relative_to(project).as_posix(): sha256(p.read_bytes()) for p in files}
    locks = {name: digest for name, digest in hashes.items() if Path(name).name == "Cargo.lock"}
    return {
        # The checkout-relative root: "." for this repository, so a capture is
        # not tied to the directory it ran in (Orca item 543). An external
        # checkout keeps its path.
        "root": "." if project == ROOT.resolve() else str(project),
        "git_revision": run_git(project, "rev-parse", "HEAD"),
        "git_dirty": bool(run_git(project, "status", "--porcelain")),
        "source_hashes": hashes,
        "source_set_sha256": sha256(canonical_json(hashes)),
        "cargo_locks": locks,
    }


def identity_matches(saved: dict, current: dict, repin: dict | None = None) -> bool:
    """Compare two project identities by content, never by where they were checked out.

    The recorded root is a location, not evidence: it is not compared at all.
    Member relative paths and their SHA-256 are compared exactly. A re-pin
    records, for every reviewed member, its reviewed hash and its current
    path/hash; it must restate the saved side exactly and match the current
    file exactly, and it lists what the tree has beyond the reviewed set. A
    re-pin can never invent either side (Orca item 543).
    """
    saved_hashes = saved.get("source_hashes") or {}
    current_hashes = current.get("source_hashes") or {}
    if repin is None:
        return saved_hashes == current_hashes
    by_captured = {}
    for row in repin.get("members") or []:
        captured = row.get("captured_path")
        if not isinstance(captured, str) or captured in by_captured:
            return False
        by_captured[captured] = row
    if set(by_captured) != set(saved_hashes):
        return False
    claimed = set()
    for relative, reviewed in saved_hashes.items():
        row = by_captured[relative]
        if row.get("reviewed_sha256") != reviewed:
            return False
        target = row.get("current_path")
        if target is None:
            continue
        if target in claimed or current_hashes.get(target) != row.get("current_sha256"):
            return False
        claimed.add(target)
    additions = {row.get("path") for row in (repin.get("additions") or {}).get("paths") or []}
    uncaptured = {row.get("path") for row in (repin.get("uncaptured_at_cut") or {}).get("paths") or []}
    return claimed | additions | uncaptured == set(current_hashes)


def resolve_file_argument(value: str) -> Path:
    candidate = Path(value).expanduser()
    if candidate.is_file():
        return candidate.resolve()
    found = shutil.which(value)
    return Path(found).resolve() if found else candidate.resolve()


def binary_identity(path: Path) -> dict:
    if not path.is_file():
        return {"path": str(path), "exists": False, "sha256": None, "bytes": None}
    data = path.read_bytes()
    return {"path": str(path.resolve()), "exists": True, "sha256": sha256(data), "bytes": len(data)}


def artifact(root: Path, relative: str, data: bytes) -> dict:
    path = root / relative
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_bytes(data)
    return {"path": relative, "sha256": sha256(data), "bytes": len(data)}


def artifact_data(root: Path, descriptor: dict) -> bytes:
    if not isinstance(descriptor, dict):
        raise CaptureError("artifact descriptor must be an object")
    relative = descriptor.get("path")
    if not isinstance(relative, str) or not relative:
        raise CaptureError("artifact path must be a non-empty relative path")
    path = (root / relative).resolve()
    if not path.is_relative_to(root.resolve()):
        raise CaptureError(f"artifact escapes capture root: {relative}")
    try:
        data = path.read_bytes()
    except OSError as error:
        raise CaptureError(f"missing artifact {relative}: {error}") from error
    require_digest(descriptor.get("sha256"), f"artifact hash for {relative}")
    if type(descriptor.get("bytes")) is not int or descriptor["bytes"] != len(data) or descriptor["sha256"] != sha256(data):
        raise CaptureError(f"artifact hash or byte count mismatch: {relative}")
    return data


def require_digest(value: object, label: str) -> str:
    if not isinstance(value, str) or len(value) != 64 or any(c not in "0123456789abcdef" for c in value):
        raise CaptureError(f"{label} must be a lowercase SHA-256 digest")
    return value


def validate_project_identity(identity: object, label: str) -> None:
    if not isinstance(identity, dict):
        raise CaptureError(f"{label} project identity missing")
    if not isinstance(identity.get("root"), str) or not identity["root"]:
        raise CaptureError(f"{label} identity root must be a non-empty string")
    revision = identity.get("git_revision")
    if revision is not None and not isinstance(revision, str):
        raise CaptureError(f"{label} git revision must be a string or null")
    if type(identity.get("git_dirty")) is not bool:
        raise CaptureError(f"{label} git_dirty must be boolean")
    hashes = identity.get("source_hashes")
    if not isinstance(hashes, dict) or not hashes:
        raise CaptureError(f"{label} source hashes must be a non-empty object")
    for relative, digest in hashes.items():
        if (not isinstance(relative, str) or not relative or Path(relative).is_absolute()
                or ".." in Path(relative).parts):
            raise CaptureError(f"{label} source path must be relative and contained")
        require_digest(digest, f"{label} source hash for {relative}")
    digest = require_digest(identity.get("source_set_sha256"), f"{label} source-set hash")
    if digest != sha256(canonical_json(hashes)):
        raise CaptureError(f"{label} source-set hash does not match saved source hashes")
    locks = {name: value for name, value in hashes.items() if Path(name).name == "Cargo.lock"}
    if identity.get("cargo_locks") != locks:
        raise CaptureError(f"{label} Cargo.lock identities do not match source hashes")


def adapter_core(identity: object) -> dict:
    if not isinstance(identity, dict):
        raise CaptureError("adapter identity missing")
    path = identity.get("path")
    exists = identity.get("exists")
    digest = identity.get("sha256")
    size = identity.get("bytes")
    if not isinstance(path, str) or not path:
        raise CaptureError("adapter path must be a non-empty string")
    if type(exists) is not bool:
        raise CaptureError("adapter exists must be boolean")
    if exists:
        require_digest(digest, "adapter SHA-256")
        if type(size) is not int or size <= 0:
            raise CaptureError("adapter byte count must be a positive integer")
    elif digest is not None or size is not None:
        raise CaptureError("absent adapter must not carry a hash or byte count")
    return {"path": path, "exists": exists, "sha256": digest, "bytes": size}


def validate_adapter_archive(root: Path, identity: dict, descriptor: object) -> None:
    if not isinstance(descriptor, dict) or descriptor.get("encoding") != "gzip":
        raise CaptureError("adapter binary_artifact must use gzip encoding")
    compressed = artifact_data(root, descriptor)
    try:
        data = gzip.decompress(compressed)
    except (OSError, EOFError) as error:
        raise CaptureError(f"invalid gzip adapter artifact: {error}") from error
    if not identity["exists"] or sha256(data) != identity["sha256"] or len(data) != identity["bytes"]:
        raise CaptureError("decompressed adapter artifact does not match adapter identity")


def fixture_paths(corpus: Path) -> tuple[list[Path], list[str]]:
    paired: list[Path] = []
    stray: list[str] = []
    for html in sorted(corpus.rglob("*.html")):
        meta = html.with_name(html.stem + ".meta.json")
        if meta.is_file():
            paired.append(html)
        else:
            stray.append(html.relative_to(corpus).as_posix())
    return paired, stray


def load_fixture(html: Path) -> tuple[bytes, bytes, bytes, dict, str, list[str], list[str], str]:
    meta_path = html.with_name(html.stem + ".meta.json")
    expected_path = html.with_name(html.stem + ".expected.md")
    if not expected_path.is_file():
        raise CaptureError(f"missing expected Markdown for {html}")
    try:
        input_data = html.read_bytes()
        input_text = input_data.decode("utf-8", errors="strict")
        meta_data = meta_path.read_bytes()
        meta_text = meta_data.decode("utf-8", errors="strict")
        expected_data = expected_path.read_bytes()
        expected_text = expected_data.decode("utf-8", errors="strict")
        meta = json.loads(meta_text)
    except (OSError, UnicodeDecodeError, json.JSONDecodeError) as error:
        raise CaptureError(f"invalid fixture {html}: {error}") from error
    if not input_text:
        raise CaptureError(f"empty HTML fixture: {html}")
    if not isinstance(meta, dict):
        raise CaptureError(f"metadata must be an object: {meta_path}")
    string_fields = ("url", "page_type", "title", "author", "language")
    for field in string_fields:
        if field in meta and not (field == "page_type" and meta[field] is None) and (
            not isinstance(meta[field], str) or not meta[field]
        ):
            raise CaptureError(f"metadata {field} must be a non-empty string: {meta_path}")
    if "min_quality" in meta:
        value = meta["min_quality"]
        if type(value) not in (int, float) or not math.isfinite(value) or not 0 <= value <= 1:
            raise CaptureError(f"metadata min_quality must be finite in [0, 1]: {meta_path}")
    forbidden = meta.get("must_not_contain", [])
    if not isinstance(forbidden, list) or any(not isinstance(item, str) or not item for item in forbidden):
        raise CaptureError(f"metadata must_not_contain must be a list of non-empty strings: {meta_path}")
    url = meta.get("url", FALLBACK_URL)
    parsed = urlparse(url)
    if parsed.scheme not in {"http", "https"} or not parsed.hostname:
        raise CaptureError(f"metadata URL must be absolute HTTP(S): {meta_path}")
    expected_lines = [line.strip() for line in expected_text.splitlines() if line.strip()]
    if expected_lines:
        basis = "positive+forbidden" if forbidden else "positive"
    elif forbidden:
        basis = "forbidden-only"
    else:
        basis = "unscored"
    return input_data, meta_data, expected_data, meta, url, expected_lines, forbidden, basis


def normalise_assertion(text: str) -> str:
    return " ".join(text.split()).lower()


def assertion_result(markdown: str, expected_lines: list[str], forbidden: list[str]) -> dict:
    normalized_markdown = normalise_assertion(markdown)
    missing = [line for line in expected_lines if normalise_assertion(line) not in normalized_markdown]
    present = [line for line in forbidden if normalise_assertion(line) in normalized_markdown]
    positive_passed = len(expected_lines) - len(missing)
    forbidden_passed = len(forbidden) - len(present)
    if expected_lines:
        outcome = "pass" if not missing and not present else "fail"
    elif forbidden:
        outcome = "pass" if not present else "fail"
    else:
        outcome = "unscored"
    return {
        "outcome": outcome,
        "positive_total": len(expected_lines),
        "positive_passed": positive_passed,
        "positive_failed": len(missing),
        "positive_not_run": 0,
        "forbidden_total": len(forbidden),
        "forbidden_passed": forbidden_passed,
        "forbidden_failed": len(present),
        "forbidden_not_run": 0,
        "missing_expected": missing,
        "present_forbidden": present,
    }


def assertions_not_run(expected_lines: list[str], forbidden: list[str]) -> dict:
    return {
        "outcome": "not-run",
        "positive_total": len(expected_lines), "positive_passed": 0,
        "positive_failed": 0, "positive_not_run": len(expected_lines),
        "forbidden_total": len(forbidden), "forbidden_passed": 0,
        "forbidden_failed": 0, "forbidden_not_run": len(forbidden),
        "missing_expected": [], "present_forbidden": [],
    }


def classify(first: str, second: str) -> str:
    if first == second:
        return "exact"
    if " ".join(first.split()) == " ".join(second.split()):
        return "whitespace-only"
    return "content-or-structure-difference"


def make_diff(first: str, second: str, first_name: str, second_name: str) -> bytes:
    lines = difflib.unified_diff(
        first.splitlines(keepends=True), second.splitlines(keepends=True),
        fromfile=first_name, tofile=second_name,
    )
    return "".join(lines).encode("utf-8")


def invoke(adapter: Path, tool: str, html_path: Path, base_url: str, timeout: float) -> dict:
    prefix = [sys.executable, str(adapter)] if adapter.suffix == ".py" else [str(adapter)]
    command = [*prefix, tool, str(html_path), base_url]
    try:
        result = subprocess.run(command, capture_output=True, timeout=timeout, check=False)
        stdout, stderr, exit_code = result.stdout, result.stderr, result.returncode
        timed_out = False
        launch_error = None
    except subprocess.TimeoutExpired as error:
        stdout = error.stdout or b""
        stderr = error.stderr or b""
        if isinstance(stdout, str):
            stdout = stdout.encode()
        if isinstance(stderr, str):
            stderr = stderr.encode()
        exit_code = None
        timed_out = True
        launch_error = None
    except OSError as error:
        stdout, stderr, exit_code = b"", str(error).encode("utf-8"), None
        timed_out = False
        launch_error = str(error)
    utf8_valid = True
    try:
        markdown = stdout.decode("utf-8", errors="strict")
    except UnicodeDecodeError:
        markdown = stdout.decode("utf-8", errors="replace")
        utf8_valid = False
    if timed_out:
        status = "timeout"
    elif launch_error is not None:
        status = "launch-error"
    elif exit_code != 0:
        status = "nonzero-exit"
    elif not utf8_valid:
        status = "invalid-utf8"
    else:
        status = "ok"
    return {
        "command": command,
        "exit_code": exit_code,
        "timed_out": timed_out,
        "launch_error": launch_error,
        "status": status,
        "stdout": stdout,
        "stderr": stderr,
        "markdown": markdown,
        "utf8_valid": utf8_valid,
    }


def capture_case(corpus: Path, out: Path, html: Path, adapter: Path, arms: dict, timeout: float) -> dict:
    fixture = html.relative_to(corpus).as_posix()
    case_id = html.relative_to(corpus).with_suffix("").as_posix()
    input_data, meta_data, expected_data, meta, base_url, expected_lines, forbidden, basis = load_fixture(html)
    case_dir = out / case_id
    case_dir.mkdir(parents=True, exist_ok=True)
    paths = {
        "input": artifact(out, f"{case_id}/input.html", input_data),
        "metadata": artifact(out, f"{case_id}/meta.json", meta_data),
        "expected": artifact(out, f"{case_id}/expected.md", expected_data),
    }
    arm_records = {}
    arm_text = {}
    for name, spec in arms.items():
        frozen_input = out / paths["input"]["path"]
        result = invoke(adapter, spec["tool"], frozen_input, base_url, timeout)
        output_ref = artifact(out, f"{case_id}/{name}.md", result["stdout"])
        stderr_ref = artifact(out, f"{case_id}/{name}.stderr", result["stderr"])
        assertions = assertion_result(result["markdown"], expected_lines, forbidden) if result["status"] == "ok" else assertions_not_run(expected_lines, forbidden)
        arm_records[name] = {
            "tool": spec["tool"],
            "command": result["command"],
            "output": output_ref,
            "stderr": stderr_ref,
            "exit_code": result["exit_code"],
            "timed_out": result["timed_out"],
            "status": result["status"],
            "utf8_valid": result["utf8_valid"],
            "assertions": assertions,
        }
        arm_text[name] = result["markdown"]
    names = list(arms)
    valid_pair = all(arm_records[name]["status"] == "ok" and arm_records[name]["utf8_valid"] for name in names)
    comparison_class = classify(arm_text[names[0]], arm_text[names[1]]) if valid_pair else "comparison-unavailable"
    diff = make_diff(arm_text[names[0]], arm_text[names[1]], names[0], names[1])
    diff_ref = artifact(out, f"{case_id}/diff.patch", diff)
    case = {
        "id": case_id,
        "fixture": fixture,
        "base_url": base_url,
        "input": paths["input"],
        "metadata": paths["metadata"],
        "expected": {
            **paths["expected"],
            "positive_lines": expected_lines,
            "forbidden_strings": forbidden,
            "basis": basis,
        },
        "arms": arm_records,
        "comparison": {"class": comparison_class, "normaliser": "case-sensitive-output-whitespace-v1", "diff": diff_ref},
    }
    status_ref = artifact(out, f"{case_id}/status.json", canonical_json(case) + b"\n")
    case["status_receipt"] = status_ref
    return case


def summary(cases: list[dict], arm_names: list[str]) -> dict:
    arm_statuses = {name: Counter() for name in arm_names}
    arm_assertions = {
        name: Counter() for name in arm_names
    }
    comparisons = Counter()
    assertion_bases = Counter()
    positive_checks = 0
    forbidden_checks = 0
    failed_cases = 0
    for case in cases:
        failed = False
        comparisons[case["comparison"]["class"]] += 1
        assertion_bases[case["expected"]["basis"]] += 1
        positive_checks += len(case["expected"]["positive_lines"])
        forbidden_checks += len(case["expected"]["forbidden_strings"])
        for name in arm_names:
            arm = case["arms"][name]
            arm_statuses[name][arm["status"]] += 1
            for field in (
                "positive_total", "positive_passed", "positive_failed", "positive_not_run",
                "forbidden_total", "forbidden_passed", "forbidden_failed", "forbidden_not_run",
            ):
                arm_assertions[name][field] += arm["assertions"].get(field, 0)
            if arm["status"] != "ok" or arm["assertions"]["outcome"] == "fail":
                failed = True
        failed_cases += int(failed)
    return {
        "cases": len(cases),
        "failed_cases": failed_cases,
        "arm_statuses": {name: dict(sorted(counts.items())) for name, counts in arm_statuses.items()},
        "arm_assertions": {name: dict(sorted(counts.items())) for name, counts in arm_assertions.items()},
        "comparisons": dict(sorted(comparisons.items())),
        "assertion_bases": dict(sorted(assertion_bases.items())),
        "positive_checks": positive_checks,
        "forbidden_checks": forbidden_checks,
        "assertion_checks": positive_checks + forbidden_checks,
        "scored_cases": len(cases) - assertion_bases.get("unscored", 0),
    }


def capture(args: argparse.Namespace) -> int:
    corpus = args.corpus.resolve()
    out = args.out.resolve()
    if not corpus.is_dir():
        raise CaptureError(f"corpus directory missing: {corpus}")
    if out == corpus or corpus in out.parents:
        raise CaptureError("output directory must be outside the upstream corpus")
    html_files, stray = fixture_paths(corpus)
    if not html_files:
        raise CaptureError("corpus has no HTML files paired with metadata")
    if len(html_files) != args.expected_count:
        raise CaptureError(f"expected {args.expected_count} paired fixtures, found {len(html_files)}")
    for html in html_files:
        load_fixture(html)
    adapter = resolve_file_argument(str(args.adapter))
    arms = {
        "webfold": {"tool": args.webfold_tool},
        "html-extractor": {"tool": args.html_extractor_tool},
    }
    if out.exists() and any(out.iterdir()):
        raise CaptureError(f"output directory is non-empty: {out}")
    out.mkdir(parents=True, exist_ok=True)
    upstream_root = args.upstream_project.resolve()
    comparator = project_identity(ROOT)
    upstream_identity = project_identity(upstream_root)
    manifest = {
        "schema": SCHEMA,
        "created_utc": datetime.now(timezone.utc).isoformat(),
        "capture_root": str(out),
        "corpus_root": str(corpus),
        "expected_case_count": args.expected_count,
        "ignored_html_without_metadata": stray,
        "adapter": binary_identity(adapter),
        "timeout_seconds": args.timeout,
        "base_url_fallback": FALLBACK_URL,
        "comparison": {"normaliser": "case-sensitive-output-whitespace-v1", "meaning": "output difference classification only; not correctness"},
        "identities": {
            "webfold": comparator,
            "html_extractor": upstream_identity,
            "adapter": binary_identity(adapter),
            "comparator_git_revision": comparator["git_revision"],
            "options": {
                "adapter_cli": "ADAPTER TOOL HTML_PATH BASE_URL",
                "webfold_tool": args.webfold_tool,
                "html_extractor_tool": args.html_extractor_tool,
                "timeout_seconds": args.timeout,
                "difference_normaliser": "case-sensitive-output-whitespace-v1",
                "assertion_normaliser": NORMALISER,
                "expected_assertions": "121 case-insensitive whitespace-normalised substring checks; 90 case-insensitive whitespace-normalised forbidden substring checks",
                "not_evaluated_upstream_fields": ["min_quality", "page_type", "title", "author", "language"],
            },
        },
        "cases": [],
    }
    for index, html in enumerate(html_files, 1):
        case = capture_case(corpus, out, html, adapter, arms, args.timeout)
        manifest["cases"].append(case)
        print(f"CAPTURE {index}/{len(html_files)} {case['id']}: {case['comparison']['class']}", flush=True)
    manifest["summary"] = summary(manifest["cases"], list(arms))
    if (manifest["summary"]["assertion_bases"].get("unscored", 0) != 2
            or manifest["summary"]["positive_checks"] != EXPECTED_POSITIVE_CHECKS
            or manifest["summary"]["forbidden_checks"] != EXPECTED_FORBIDDEN_CHECKS
            or manifest["summary"]["scored_cases"] != 52):
        raise CaptureError(f"upstream assertion inventory changed: {manifest['summary']}")
    manifest_path = out / "manifest.json"
    manifest_path.write_bytes(canonical_json(manifest) + b"\n")
    print(json.dumps(manifest["summary"], indent=2, sort_keys=True))
    return 1 if manifest["summary"]["failed_cases"] else 0


def check_assertions(markdown: str, expected: dict) -> dict:
    return assertion_result(markdown, expected["positive_lines"], expected["forbidden_strings"])


def verify(manifest_path: Path, check_current: bool = False, check_source: bool = False,
           source_repin: dict | None = None) -> dict:
    root = manifest_path.resolve().parent
    try:
        manifest = json.loads(manifest_path.read_text(encoding="utf-8"))
    except (OSError, UnicodeDecodeError, json.JSONDecodeError) as error:
        raise CaptureError(f"cannot read manifest: {error}") from error
    if not isinstance(manifest, dict) or manifest.get("schema") != SCHEMA:
        raise CaptureError("unsupported capture manifest schema")
    cases = manifest.get("cases")
    expected_count = manifest.get("expected_case_count")
    if not isinstance(cases, list) or type(expected_count) is not int or len(cases) != expected_count or expected_count <= 0:
        raise CaptureError("case count does not match declared denominator")
    identities = manifest.get("identities")
    if not isinstance(identities, dict):
        raise CaptureError("project identities missing")
    for key in ("webfold", "html_extractor"):
        validate_project_identity(identities.get(key), key)
    adapter_saved = identities.get("adapter")
    adapter = adapter_core(adapter_saved)
    top_adapter_saved = manifest.get("adapter")
    top_adapter = adapter_core(top_adapter_saved)
    if adapter != top_adapter:
        raise CaptureError("top-level and identities adapter fields disagree")
    artifact_descriptors = [
        item for item in (
            identities.get("adapter", {}).get("binary_artifact") if isinstance(identities.get("adapter"), dict) else None,
            top_adapter_saved.get("binary_artifact") if isinstance(top_adapter_saved, dict) else None,
            manifest.get("binary_artifact"),
        ) if item is not None
    ]
    if artifact_descriptors and any(item != artifact_descriptors[0] for item in artifact_descriptors[1:]):
        raise CaptureError("adapter binary artifact descriptors disagree")
    if artifact_descriptors:
        validate_adapter_archive(root, adapter, artifact_descriptors[0])
    options = identities.get("options")
    if not isinstance(options, dict):
        raise CaptureError("capture options missing")
    if options.get("adapter_cli") != "ADAPTER TOOL HTML_PATH BASE_URL":
        raise CaptureError("unsupported adapter command contract")
    timeout = manifest.get("timeout_seconds")
    if type(timeout) not in (int, float) or not math.isfinite(timeout) or timeout <= 0 or options.get("timeout_seconds") != timeout:
        raise CaptureError("capture timeout identity mismatch")
    if type(identities.get("comparator_git_revision")) not in (str, type(None)):
        raise CaptureError("comparator revision must be a string or null")
    if check_current:
        for key in ("webfold", "html_extractor"):
            saved = identities.get(key)
            saved_root = Path(saved["root"])
            if saved_root.is_absolute() and saved_root.is_dir():
                project = saved_root
            elif key == "webfold":
                # A relative root (new captures) or a capture made elsewhere:
                # compare the checkout we are running in.
                project = ROOT
            else:
                # The external comparator checkout is not present; its archived
                # evidence is still verified below.
                continue
            current = project_identity(project)
            # The root is a location: identity_matches ignores it. A re-pin is
            # accepted only for the repository's own identity.
            if not identity_matches(saved, current, source_repin if key == "webfold" else None):
                raise CaptureError(f"{key} project sources or revision changed since capture")
        current_adapter = binary_identity(Path(adapter["path"]))
        # A checkout without the built adapter has nothing to compare: the
        # archived adapter is still verified against this identity above.
        if current_adapter["exists"] and current_adapter != adapter:
            raise CaptureError("adapter changed since capture")
    if check_source:
        current = project_identity(ROOT)
        saved = identities["webfold"]
        if not identity_matches(saved, current, source_repin):
            raise CaptureError("current webfold source hashes differ from archived capture")
    arm_names = ["webfold", "html-extractor"]
    expected_tools = {"webfold": options.get("webfold_tool"), "html-extractor": options.get("html_extractor_tool")}
    if any(not isinstance(tool, str) or not tool for tool in expected_tools.values()):
        raise CaptureError("tool names must be non-empty strings")
    ids: set[str] = set()
    for case in cases:
        if not isinstance(case, dict) or not isinstance(case.get("id"), str) or case["id"] in ids:
            raise CaptureError("case IDs must be unique strings")
        ids.add(case["id"])
        for key in ("input", "metadata", "expected"):
            artifact_data(root, case[key])
        meta_bytes = artifact_data(root, case["metadata"])
        try:
            meta = json.loads(meta_bytes.decode("utf-8"))
        except (UnicodeDecodeError, json.JSONDecodeError) as error:
            raise CaptureError(f"bad retained metadata for {case['id']}: {error}") from error
        expected_bytes = artifact_data(root, case["expected"])
        expected_text = expected_bytes.decode("utf-8", errors="strict")
        expected_lines = [line.strip() for line in expected_text.splitlines() if line.strip()]
        forbidden = meta.get("must_not_contain", [])
        if not isinstance(forbidden, list) or any(not isinstance(item, str) or not item for item in forbidden):
            raise CaptureError(f"invalid forbidden assertions in retained metadata: {case['id']}")
        basis = "positive+forbidden" if expected_lines and forbidden else "positive" if expected_lines else "forbidden-only" if forbidden else "unscored"
        if case["expected"].get("positive_lines") != expected_lines or case["expected"].get("forbidden_strings") != forbidden:
            raise CaptureError(f"expected assertion metadata mismatch: {case['id']}")
        if case["expected"].get("basis") != basis:
            raise CaptureError(f"assertion basis mismatch: {case['id']}")
        outputs: dict[str, str] = {}
        comparable = True
        if set(case.get("arms", {})) != set(arm_names):
            raise CaptureError(f"arm set mismatch: {case['id']}")
        for name in arm_names:
            arm = case["arms"][name]
            command = arm.get("command")
            tool = expected_tools[name]
            if arm.get("tool") != tool:
                raise CaptureError(f"arm tool differs from capture options: {case['id']} {name}")
            script_adapter = Path(adapter["path"]).suffix == ".py"
            prefix_len = 2 if script_adapter else 1
            if (not isinstance(command, list) or any(not isinstance(part, str) for part in command)
                    or len(command) != prefix_len + 3):
                raise CaptureError(f"adapter command shape mismatch: {case['id']} {name}")
            if script_adapter:
                if command[1] != adapter["path"]:
                    raise CaptureError(f"adapter script path mismatch: {case['id']} {name}")
            elif command[0] != adapter["path"]:
                raise CaptureError(f"adapter executable path mismatch: {case['id']} {name}")
            tool_index = prefix_len
            input_index = prefix_len + 1
            url_index = prefix_len + 2
            input_path = command[input_index].replace("\\", "/")
            if (command[tool_index] != tool
                    or not input_path.endswith("/" + case["input"].get("path", ""))
                    or command[url_index] != case.get("base_url")):
                raise CaptureError(f"adapter command arguments differ from case and options: {case['id']} {name}")
            stdout = artifact_data(root, arm["output"])
            artifact_data(root, arm["stderr"])
            if arm.get("status") not in {"ok", "timeout", "launch-error", "nonzero-exit", "invalid-utf8"}:
                raise CaptureError(f"unknown arm status: {case['id']} {name}")
            try:
                text = stdout.decode("utf-8", errors="strict")
                output_utf8 = True
            except UnicodeDecodeError:
                text = stdout.decode("utf-8", errors="replace")
                output_utf8 = False
            outputs[name] = text
            if arm.get("utf8_valid") is not output_utf8:
                raise CaptureError(f"UTF-8 status mismatch: {case['id']} {name}")
            if arm["status"] == "timeout" and (not arm.get("timed_out") or arm.get("exit_code") is not None):
                raise CaptureError(f"timeout status mismatch: {case['id']} {name}")
            if arm["status"] == "ok" and (arm.get("exit_code") != 0 or not output_utf8 or arm.get("timed_out")):
                raise CaptureError(f"successful arm status mismatch: {case['id']} {name}")
            if arm["status"] == "nonzero-exit" and (arm.get("exit_code") in (None, 0) or arm.get("timed_out")):
                raise CaptureError(f"nonzero arm status mismatch: {case['id']} {name}")
            if arm["status"] == "invalid-utf8" and (arm.get("exit_code") != 0 or output_utf8 or arm.get("timed_out")):
                raise CaptureError(f"invalid UTF-8 arm status mismatch: {case['id']} {name}")
            if arm["status"] == "launch-error" and arm.get("exit_code") is not None:
                raise CaptureError(f"launch error status mismatch: {case['id']} {name}")
            comparable = comparable and arm["status"] == "ok" and output_utf8
            if arm["status"] == "ok":
                if not arm.get("utf8_valid"):
                    raise CaptureError(f"invalid UTF-8 marked successful: {case['id']} {name}")
                actual = check_assertions(text, case["expected"])
            else:
                actual = assertions_not_run(case["expected"]["positive_lines"], case["expected"]["forbidden_strings"])
            if arm.get("assertions") != actual:
                raise CaptureError(f"upstream assertions mismatch: {case['id']} {name}")
        expected_class = classify(outputs[arm_names[0]], outputs[arm_names[1]]) if comparable else "comparison-unavailable"
        if case.get("comparison", {}).get("class") != expected_class:
            raise CaptureError(f"comparison class mismatch: {case['id']}")
        diff = artifact_data(root, case["comparison"]["diff"])
        wanted_diff = make_diff(outputs[arm_names[0]], outputs[arm_names[1]], *arm_names)
        if diff != wanted_diff:
            raise CaptureError(f"unified diff mismatch: {case['id']}")
        if "status_receipt" in case:
            receipt_bytes = artifact_data(root, case["status_receipt"])
            try:
                receipt = json.loads(receipt_bytes.decode("utf-8"))
            except (UnicodeDecodeError, json.JSONDecodeError) as error:
                raise CaptureError(f"invalid status receipt: {case['id']}: {error}") from error
            expected_receipt = {key: value for key, value in case.items() if key != "status_receipt"}
            if receipt != expected_receipt:
                raise CaptureError(f"status receipt differs from manifest: {case['id']}")
    computed = summary(cases, arm_names)
    if manifest.get("summary") != computed:
        raise CaptureError("summary counts do not match case and arm records")
    computed["identity_verification"] = {
        "saved_source_hash_maps": "self-consistent",
        "adapter_binary": "archive-verified" if artifact_descriptors else "metadata-only; no binary artifact",
        "authenticity": "not provided by this manifest",
    }
    return computed


def synthetic_case(root: Path, case_id: str, html: bytes, meta: bytes, expected: bytes, outputs: dict[str, bytes], exit_codes: dict[str, int]) -> dict:
    expected_text = expected.decode("utf-8")
    expected_lines = [line.strip() for line in expected_text.splitlines() if line.strip()]
    metadata = json.loads(meta.decode("utf-8"))
    forbidden = metadata.get("must_not_contain", [])
    basis = "positive+forbidden" if expected_lines and forbidden else "positive" if expected_lines else "forbidden-only" if forbidden else "unscored"
    folder = Path(case_id)
    refs = {
        "input": artifact(root, (folder / "input.html").as_posix(), html),
        "metadata": artifact(root, (folder / "meta.json").as_posix(), meta),
        "expected": artifact(root, (folder / "expected.md").as_posix(), expected),
    }
    arms = {}
    texts = {}
    for name in ("webfold", "html-extractor"):
        data = outputs[name]
        text = data.decode("utf-8", errors="strict")
        texts[name] = text
        code = exit_codes[name]
        status = "ok" if code == 0 else "nonzero-exit"
        assertions = assertion_result(text, expected_lines, forbidden) if status == "ok" else {
            **assertions_not_run(expected_lines, forbidden)
        }
        arms[name] = {
            "tool": name,
            "command": [name],
            "output": artifact(root, (folder / f"{name}.md").as_posix(), data),
            "stderr": artifact(root, (folder / f"{name}.stderr").as_posix(), b""),
            "exit_code": code, "timed_out": False, "status": status, "utf8_valid": True,
            "assertions": assertions,
        }
    diff = make_diff(texts["webfold"], texts["html-extractor"], "webfold", "html-extractor")
    case = {
        "id": case_id, "fixture": case_id + ".html", "base_url": FALLBACK_URL,
        "input": refs["input"], "metadata": refs["metadata"],
        "expected": {**refs["expected"], "positive_lines": expected_lines, "forbidden_strings": forbidden, "basis": basis},
        "arms": arms,
        "comparison": {"class": classify(texts["webfold"], texts["html-extractor"]) if all(exit_codes[n] == 0 for n in texts) else "comparison-unavailable", "normaliser": "case-sensitive-output-whitespace-v1",
                       "diff": artifact(root, (folder / "diff.patch").as_posix(), diff)},
    }
    case["status_receipt"] = artifact(root, (folder / "status.json").as_posix(), canonical_json(case) + b"\n")
    return case


def self_test() -> None:
    with tempfile.TemporaryDirectory(prefix="webfold-capture-self-test-") as temp:
        root = Path(temp)
        adapter = root / "adapter.py"
        adapter.write_text(
            "import pathlib, sys, time\n"
            "if len(sys.argv) != 4: raise SystemExit(61)\n"
            "tool, html, base = sys.argv[1:]\n"
            "if pathlib.Path(html).read_text() != '<p>Frozen</p>' or base != 'https://example.test/base': raise SystemExit(62)\n"
            "if tool == 'timeout': time.sleep(1)\n"
            "if tool == 'error': print('adapter error', file=sys.stderr); raise SystemExit(7)\n"
            "print('Frozen')\n",
            encoding="utf-8",
        )
        frozen = root / "frozen.html"
        frozen.write_text("<p>Frozen</p>", encoding="utf-8")
        cli_ok = invoke(adapter, "webfold", frozen, "https://example.test/base", 1)
        cli_error = invoke(adapter, "error", frozen, "https://example.test/base", 1)
        cli_timeout = invoke(adapter, "timeout", frozen, "https://example.test/base", 0.02)
        assert cli_ok["status"] == "ok" and cli_ok["stdout"] == b"Frozen\n"
        assert cli_error["status"] == "nonzero-exit" and b"adapter error" in cli_error["stderr"]
        assert cli_timeout["status"] == "timeout" and cli_timeout["exit_code"] is None
        cases = [
            synthetic_case(root, "case/a", b"<p>Alpha</p>", b"{}", b"Alpha\n", {"webfold": b"Alpha beta\n", "html-extractor": b"Alpha beta\n"}, {"webfold": 0, "html-extractor": 0}),
            synthetic_case(root, "case/b", b"<p>Beta</p>", b'{"must_not_contain":["noise"]}', b"Beta\n", {"webfold": b"Beta\n", "html-extractor": b""}, {"webfold": 0, "html-extractor": 2}),
        ]
        for case in cases:
            for name in ("webfold", "html-extractor"):
                case["arms"][name]["command"] = [
                    "/tmp/synthetic-adapter", name,
                    str((root / case["input"]["path"]).resolve()), case["base_url"],
                ]
            case["status_receipt"] = artifact(
                root, case["status_receipt"]["path"],
                canonical_json({key: value for key, value in case.items() if key != "status_receipt"}) + b"\n",
            )
        webfold_hashes = {"Cargo.lock": sha256(b"lock"), "src/lib.rs": sha256(b"source")}
        upstream_hashes = {"Cargo.lock": sha256(b"upstream lock")}
        webfold_identity = {
            "root": "/archived/webfold", "git_revision": "abc", "git_dirty": False,
            "source_hashes": webfold_hashes, "source_set_sha256": sha256(canonical_json(webfold_hashes)),
            "cargo_locks": {"Cargo.lock": webfold_hashes["Cargo.lock"]},
        }
        upstream_identity = {
            "root": "/archived/upstream", "git_revision": None, "git_dirty": False,
            "source_hashes": upstream_hashes, "source_set_sha256": sha256(canonical_json(upstream_hashes)),
            "cargo_locks": upstream_hashes,
        }
        executable = b"synthetic adapter binary"
        compressed_ref = artifact(root, "adapter.bin.gz", gzip.compress(executable, mtime=0))
        compressed_ref["encoding"] = "gzip"
        adapter_identity = {
            "path": "/tmp/synthetic-adapter", "exists": True,
            "sha256": sha256(executable), "bytes": len(executable),
            "binary_artifact": compressed_ref,
        }
        manifest = {
            "schema": SCHEMA, "expected_case_count": 2,
            "timeout_seconds": 2.0,
            "adapter": {key: value for key, value in adapter_identity.items() if key != "binary_artifact"},
            "identities": {
                "webfold": webfold_identity, "html_extractor": upstream_identity,
                "adapter": adapter_identity, "comparator_git_revision": "abc",
                "options": {
                    "adapter_cli": "ADAPTER TOOL HTML_PATH BASE_URL",
                    "webfold_tool": "webfold", "html_extractor_tool": "html-extractor",
                    "timeout_seconds": 2.0,
                },
            },
            "cases": cases, "summary": summary(cases, ["webfold", "html-extractor"]),
        }
        path = root / "manifest.json"
        path.write_bytes(canonical_json(manifest))
        snapshot = {p.relative_to(root): p.read_bytes() for p in root.rglob("*") if p.is_file()}
        assert verify(path)["cases"] == 2
        assert manifest["summary"]["failed_cases"] == 1
        assert manifest["summary"]["arm_statuses"]["html-extractor"]["nonzero-exit"] == 1
        blank = assertion_result("", ["must remain"], [])
        assert blank["outcome"] == "fail" and blank["missing_expected"] == ["must remain"]
        assert assertion_result("MUST   REMAIN", ["must remain"], [])["outcome"] == "pass"
        assert classify("alpha beta", "alpha\nbeta") == "whitespace-only"
        assert classify("alpha beta", "alpha") == "content-or-structure-difference"
        appended = make_diff("alpha\n", "alpha\nJUNK\n", "left", "right").decode()
        assert "+JUNK" in appended and classify("alpha\n", "alpha\nJUNK\n") == "content-or-structure-difference"
        identity_mutants = (
            "source-set", "source-entry", "adapter-hash", "adapter-bytes", "adapter-agreement",
            "tool-option", "command-tool", "command-executable", "command-input", "command-url",
            "gzip-hash", "gzip-inflated",
        )
        for change in ("output", "input", "hash", "count", "comparison", *identity_mutants):
            changed = json.loads(path.read_text())
            if change == "output":
                ref = changed["cases"][0]["arms"]["webfold"]["output"]
                (root / ref["path"]).write_bytes(b"tampered\n")
            elif change == "input":
                ref = changed["cases"][0]["input"]
                (root / ref["path"]).write_bytes(b"<p>tampered</p>")
            elif change == "hash":
                changed["cases"][0]["input"]["sha256"] = "0" * 64
                path.write_bytes(canonical_json(changed))
            elif change == "count":
                changed["expected_case_count"] = 3
                path.write_bytes(canonical_json(changed))
            elif change == "comparison":
                changed["cases"][0]["comparison"]["class"] = "content-or-structure-difference"
                path.write_bytes(canonical_json(changed))
            elif change == "source-set":
                changed["identities"]["webfold"]["source_set_sha256"] = "0" * 64
                path.write_bytes(canonical_json(changed))
            elif change == "source-entry":
                changed["identities"]["webfold"]["source_hashes"]["src/lib.rs"] = "0" * 64
                path.write_bytes(canonical_json(changed))
            elif change == "adapter-hash":
                changed["identities"]["adapter"]["sha256"] = "0" * 64
                path.write_bytes(canonical_json(changed))
            elif change == "adapter-bytes":
                changed["identities"]["adapter"]["bytes"] += 1
                path.write_bytes(canonical_json(changed))
            elif change == "adapter-agreement":
                changed["adapter"]["sha256"] = "0" * 64
                path.write_bytes(canonical_json(changed))
            elif change == "tool-option":
                changed["identities"]["options"]["webfold_tool"] = "other-tool"
                path.write_bytes(canonical_json(changed))
            elif change == "command-tool":
                changed["cases"][0]["arms"]["webfold"]["command"][1] = "other-tool"
                path.write_bytes(canonical_json(changed))
            elif change == "command-executable":
                changed["cases"][0]["arms"]["webfold"]["command"][0] = "/tmp/other-adapter"
                path.write_bytes(canonical_json(changed))
            elif change == "command-input":
                changed["cases"][0]["arms"]["webfold"]["command"][2] = "/tmp/other/input.html"
                path.write_bytes(canonical_json(changed))
            elif change == "command-url":
                changed["cases"][0]["arms"]["webfold"]["command"][3] = "https://other.example/"
                path.write_bytes(canonical_json(changed))
            elif change == "gzip-hash":
                changed["identities"]["adapter"]["binary_artifact"]["sha256"] = "0" * 64
                path.write_bytes(canonical_json(changed))
            elif change == "gzip-inflated":
                changed["identities"]["adapter"]["sha256"] = "0" * 64
                changed["adapter"]["sha256"] = "0" * 64
                path.write_bytes(canonical_json(changed))
            if change in {"output", "input"}:
                path.write_bytes(canonical_json(manifest))
            try:
                verify(path)
            except CaptureError:
                pass
            else:
                raise AssertionError(f"self-test failed to reject tampered {change}")
            for relative, data in snapshot.items():
                target = root / relative
                target.parent.mkdir(parents=True, exist_ok=True)
                target.write_bytes(data)
        assert verify(path)["cases"] == 2
        print(f"PASS: adapter argv/error/timeout controls; {5 + len(identity_mutants)} artifact and identity mutants; gzip archive binding; blank expectations fail; failures remain counted; assertion case-folding and output-difference controls")


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--self-test", action="store_true")
    parser.add_argument("--verify", nargs="?", const="", help="verify snapshot artifacts; defaults to --out/manifest.json")
    parser.add_argument("--verify-current", nargs="?", const="", help="also recheck current source and adapter identity")
    parser.add_argument("--verify-source", nargs="?", const="", help="verify snapshot and current webfold source hashes only")
    parser.add_argument("--repin", type=Path, default=None, help="reason-bearing re-pin sidecar for --verify-source/--verify-current")
    parser.add_argument("--corpus", type=Path, default=DEFAULT_CORPUS)
    parser.add_argument("--out", type=Path, default=DEFAULT_OUT)
    parser.add_argument("--adapter", type=Path, default=Path("/tmp/webfold-corpus-baseline-adapter"))
    parser.add_argument("--webfold-tool", default="webfold")
    parser.add_argument("--html-extractor-tool", default="html-extractor")
    parser.add_argument("--upstream-project", type=Path)
    parser.add_argument("--expected-count", type=int, default=54)
    parser.add_argument("--timeout", type=float, default=60.0)
    args = parser.parse_args()
    try:
        if args.self_test:
            self_test()
            return 0
        modes = (args.verify, args.verify_current, args.verify_source)
        if any(value is not None for value in modes):
            if sum(value is not None for value in modes) > 1:
                raise CaptureError("choose one verification mode")
            selected = args.verify_current if args.verify_current is not None else args.verify_source if args.verify_source is not None else args.verify
            manifest = Path(selected) if selected else args.out / "manifest.json"
            repin = json.loads(args.repin.read_text()) if args.repin is not None else None
            print(json.dumps(verify(manifest, check_current=args.verify_current is not None,
                                    check_source=args.verify_source is not None,
                                    source_repin=repin), indent=2, sort_keys=True))
            return 0
        if not math.isfinite(args.timeout) or args.timeout <= 0:
            raise CaptureError("timeout must be positive and finite")
        if args.upstream_project is None:
            args.upstream_project = args.corpus.resolve().parents[3]
        return capture(args)
    except (CaptureError, OSError, KeyError, TypeError, ValueError, AssertionError) as error:
        print(f"CAPTURE FAIL: {error}", file=sys.stderr)
        return 1


if __name__ == "__main__":
    raise SystemExit(main())
