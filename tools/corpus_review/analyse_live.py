#!/usr/bin/env python3
"""Offline full-output comparison for retained static and rendered page captures.

Token overlap and output differences are triage signals only. Historical upstream
snippets are never used as full-output correctness labels.

`--replay-adapter PATH` adds the adapter-replay mode. It binds `PATH` by digest
against the capture's own recorded adapter identity, re-hashes every frozen
artifact the analysis will read, and re-runs the bound adapter over each frozen
`input.html` to require the frozen `<arm>.md` bytes back. A byte that the recorded
binary no longer produces from the recorded input is a named refusal, not a
re-scored difference. Replay covers the static track only: the rendered arm
retains no frozen converter outputs, so replaying it would convert rather than
replay. Acquisition is never re-performed, so the receipt binds the retained
responses and outputs, never the network.
"""

from __future__ import annotations

import argparse
from collections import Counter
import difflib
import hashlib
import importlib.util
import json
import os
from pathlib import Path, PurePosixPath
import re
import shutil
import subprocess
import sys
import tempfile
import time
from urllib.parse import urlsplit


ROOT = Path(__file__).resolve().parents[2]
DEFAULT_STATIC = ROOT / "benchmarks/review/live-pages/static"
DEFAULT_VISUAL = ROOT / "benchmarks/review/live-pages/visual-v4"
DEFAULT_ADAPTER = Path("/tmp/webfold-corpus-final-adapter")
DEFAULT_OUTPUT = ROOT / "benchmarks/review/live-pages/analysis"
REPLAY_OUTPUT = ROOT / "target/review-gate/live-replay"
CONVERTER_ARMS = ("webfold", "html-extractor")
OUTPUT_LIMIT = 64 * 1024 * 1024
TIMEOUT_SECONDS = 60
REPLAY_BUDGET_SECONDS = 420
TOKEN = re.compile(r"[^\W_]+", re.UNICODE)


class AnalysisError(RuntimeError):
    pass


def sha256(data: bytes) -> str:
    return hashlib.sha256(data).hexdigest()


def json_bytes(value: object) -> bytes:
    return (json.dumps(value, ensure_ascii=False, sort_keys=True, indent=2) + "\n").encode("utf-8")


def save_json(path: Path, value: object) -> dict:
    path.parent.mkdir(parents=True, exist_ok=True)
    data = json_bytes(value)
    path.write_bytes(data)
    return {"path": path.name, "bytes": len(data), "sha256": sha256(data)}


def output_artifact(root: Path, path: Path) -> dict:
    data = path.read_bytes()
    return {"path": path.relative_to(root).as_posix(), "bytes": len(data), "sha256": sha256(data)}


def read_receipt_artifact(folder: Path, descriptor: object, label: str) -> bytes:
    if not isinstance(descriptor, dict):
        raise AnalysisError(f"{label}: missing artifact descriptor")
    relative = descriptor.get("path")
    if not isinstance(relative, str) or not relative or "\\" in relative:
        raise AnalysisError(f"{label}: invalid artifact path")
    pure = PurePosixPath(relative)
    if pure.is_absolute() or any(part in {".", ".."} for part in pure.parts):
        raise AnalysisError(f"{label}: artifact path escapes receipt directory")
    path = (folder / relative).resolve()
    if not path.is_relative_to(folder.resolve()) or not path.is_file():
        raise AnalysisError(f"{label}: missing or escaping artifact")
    data = path.read_bytes()
    digest = descriptor.get("sha256")
    size = descriptor.get("bytes")
    if (type(size) is not int or size != len(data) or not isinstance(digest, str)
            or not re.fullmatch(r"[0-9a-f]{64}", digest) or digest != sha256(data)):
        raise AnalysisError(f"{label}: artifact hash or byte count mismatch")
    return data


def metric_pair(left: bytes, right: bytes) -> dict:
    left_text = left.decode("utf-8", errors="replace")
    right_text = right.decode("utf-8", errors="replace")
    left_tokens = {token.casefold() for token in TOKEN.findall(left_text)}
    right_tokens = {token.casefold() for token in TOKEN.findall(right_text)}
    union = left_tokens | right_tokens
    intersection = left_tokens & right_tokens
    jaccard = len(intersection) / len(union) if union else None
    if left == right:
        difference = "exact"
    elif " ".join(left_text.split()).encode("utf-8") == " ".join(right_text.split()).encode("utf-8"):
        difference = "whitespace-only"
    else:
        difference = "content-or-structure-difference"
    return {
        "difference_class": difference,
        "webfold_bytes": len(left),
        "html_extractor_bytes": len(right),
        "max_output_bytes": max(len(left), len(right)),
        "token_set_jaccard_triage_only": jaccard,
        "token_set_intersection": len(intersection),
        "token_set_union": len(union),
        "token_set_symmetric_difference": len(left_tokens ^ right_tokens),
        "tokenizer": "Unicode word runs, case-folded; set overlap; no order or structure",
        "quality_score": None,
    }


def complete_diff(left: bytes, right: bytes) -> bytes:
    lines = difflib.diff_bytes(
        difflib.unified_diff,
        left.splitlines(keepends=True),
        right.splitlines(keepends=True),
        fromfile=b"webfold.md", tofile=b"html-extractor.md",
    )
    result = []
    for line in lines:
        result.append(line)
        if not line.endswith(b"\n"):
            result.append(b"\n\\ No newline at end of file\n")
    return b"".join(result)


def validate_adapter(path: Path) -> tuple[Path, dict]:
    if not path.is_file():
        raise AnalysisError(f"adapter binary missing: {path}")
    resolved = path.resolve()
    data = resolved.read_bytes()
    if not data:
        raise AnalysisError("adapter binary is empty")
    return resolved, {"path": str(resolved), "bytes": len(data), "sha256": sha256(data)}


def require_executable_adapter(path: Path) -> None:
    """Refuse an adapter that will be executed but cannot be, before a single arm is recorded.

    A retained adapter ships mode 0644 beside its capture. Executing it anyway yields
    `launch-error` on every arm, which the rendered track records as a converter failure while
    the run still exits 0. Replay avoids the question: it writes its own executable copy.
    """
    if not os.access(path, os.X_OK):
        raise AnalysisError(f"adapter binary is not executable: {path}; install -m 755 it, or pass "
                            "--replay-adapter to write an executable copy from the bound bytes")


def replay_adapter_copy(adapter: Path, destination: Path) -> Path:
    """Write the digest-bound adapter to the report's build product with the executable bit set.

    The documented route copies the retained adapter to /tmp with `install -m 755`, which is a
    step outside the tree that a re-runnable gate must not depend on. The copy is byte-identical
    by construction and is re-hashed here before anything executes it.
    """
    data = adapter.read_bytes()
    destination.parent.mkdir(parents=True, exist_ok=True)
    destination.write_bytes(data)
    destination.chmod(0o755)
    if sha256(destination.read_bytes()) != sha256(data):
        raise AnalysisError(f"executable adapter copy does not match {adapter}")
    return destination


def first_difference(left: bytes, right: bytes) -> int:
    for index in range(min(len(left), len(right))):
        if left[index] != right[index]:
            return index
    return min(len(left), len(right))


def replay_frozen_digests(static_root: Path, manifest: dict) -> dict:
    """Re-hash every frozen artifact this capture carries, naming the case id and the file.

    `live_pages.verify` checks the same digests and its refusal carries only the
    relative path, so a moved byte is reported here as an id first. The structural
    contract that follows is unchanged and still has to pass.
    """
    artifacts = 0
    total = 0
    for case in manifest["cases"]:
        case_id = str(case["id"])
        targets: list[tuple[str, object]] = []
        for name in ("body", "http_receipt", "fetch_stderr", "labels", "input", "diff"):
            if isinstance(case.get(name), dict):
                targets.append((name, case[name]))
        arms = case.get("arms")
        if isinstance(arms, dict):
            for tool in CONVERTER_ARMS:
                arm = arms.get(tool)
                if isinstance(arm, dict):
                    for name in ("output", "stderr"):
                        if isinstance(arm.get(name), dict):
                            targets.append((f"{tool} {name}", arm[name]))
        for label, descriptor in targets:
            try:
                data = read_receipt_artifact(static_root, descriptor, f"frozen {case_id} {label}")
            except AnalysisError as error:
                relative = descriptor.get("path")
                raise AnalysisError(f"frozen artifact changed: id {case_id} {label} {relative}: {error}") from error
            artifacts += 1
            total += len(data)
    if artifacts == 0:
        raise AnalysisError("replay found no frozen artifacts to bind")
    return {"frozen_artifacts_rehashed": artifacts, "frozen_artifact_bytes": total}


def replay_adapter_arms(static_root: Path, manifest: dict, adapter: Path) -> dict:
    """Re-run the bound adapter over each frozen input and require the frozen arm bytes back.

    A replayed arm is one the recorded binary still produces from the recorded input, so
    the paired set is re-earnable offline rather than merely replayed as a number. The
    budget bounds the whole campaign, not one invocation, so a single pathological page
    cannot spend the gate's wall clock.
    """
    started = time.monotonic()
    deadline = started + REPLAY_BUDGET_SECONDS
    executed = 0
    identical = 0
    expected = 0
    with tempfile.TemporaryDirectory(prefix="webfold-live-replay-") as temp:
        html_path = Path(temp) / "input.html"
        for case in manifest["cases"]:
            arms = case.get("arms")
            if not isinstance(arms, dict):
                continue
            case_id = str(case["id"])
            base = case["http"]["final_url"]
            html_path.write_bytes(read_receipt_artifact(static_root, case["input"], f"replay {case_id} input"))
            for tool in CONVERTER_ARMS:
                frozen = read_receipt_artifact(static_root, arms[tool]["output"], f"replay {case_id} {tool} frozen")
                expected += 1
                if time.monotonic() > deadline:
                    raise AnalysisError(f"adapter replay exceeded its {REPLAY_BUDGET_SECONDS}s budget at id "
                                        f"{case_id} {tool} after {executed} arms")
                try:
                    result = subprocess.run([str(adapter), tool, str(html_path), base],
                                            capture_output=True, timeout=TIMEOUT_SECONDS, check=False)
                except (OSError, subprocess.TimeoutExpired) as error:
                    raise AnalysisError(f"adapter replay could not run id {case_id} {tool}: {error}") from error
                executed += 1
                if len(result.stdout) > OUTPUT_LIMIT:
                    raise AnalysisError(f"adapter replay output exceeds {OUTPUT_LIMIT} bytes at id {case_id} {tool}")
                if result.stdout != frozen:
                    raise AnalysisError(
                        f"adapter replay drifted: id {case_id} {tool} produced {len(result.stdout)} bytes against "
                        f"frozen {len(frozen)}, first difference at byte {first_difference(frozen, result.stdout)}")
                identical += 1
    if executed != expected or executed == 0:
        raise AnalysisError(f"adapter replay executed {executed} of {expected} paired arms")
    return {"arms_expected": expected, "arms_executed": executed, "arms_byte_identical": identical,
            "wall_clock_seconds": round(time.monotonic() - started, 3),
            "budget_seconds": REPLAY_BUDGET_SECONDS}


def invoke_adapter(adapter: Path, tool: str, html: Path, base_url: str, folder: Path, analysis_root: Path) -> dict:
    if tool not in {"webfold", "html-extractor"}:
        raise AnalysisError(f"unsupported analysis tool name: {tool}")
    parsed = urlsplit(base_url)
    if parsed.scheme not in {"http", "https"} or not parsed.hostname:
        raise AnalysisError(f"invalid adapter base URL: {base_url}")
    folder.mkdir(parents=True, exist_ok=True)
    stdout_path = folder / f"{tool}.md"
    stderr_path = folder / f"{tool}.stderr"
    command = [str(adapter), tool, str(html), base_url]
    try:
        result = subprocess.run(command, capture_output=True, timeout=TIMEOUT_SECONDS, check=False)
        stdout, stderr, code, timed_out = result.stdout, result.stderr, result.returncode, False
    except subprocess.TimeoutExpired as error:
        stdout = error.stdout or b""
        stderr = error.stderr or b""
        if isinstance(stdout, str):
            stdout = stdout.encode("utf-8", errors="replace")
        if isinstance(stderr, str):
            stderr = stderr.encode("utf-8", errors="replace")
        code, timed_out = None, True
    except OSError as error:
        stdout, stderr, code, timed_out = b"", str(error).encode(), None, False
    if len(stdout) > OUTPUT_LIMIT or len(stderr) > OUTPUT_LIMIT:
        raise AnalysisError(f"adapter output exceeds {OUTPUT_LIMIT} byte receipt limit: {tool}")
    stdout_path.write_bytes(stdout)
    stderr_path.write_bytes(stderr)
    try:
        stdout.decode("utf-8", errors="strict")
        utf8 = True
    except UnicodeDecodeError:
        utf8 = False
    status = "timeout" if timed_out else "launch-error" if code is None else "nonzero-exit" if code else "invalid-utf8" if not utf8 else "ok"
    return {
        "tool": tool,
        "command": command,
        "base_url": base_url,
        "exit_code": code,
        "timed_out": timed_out,
        "status": status,
        "utf8_valid": utf8,
        "successful_empty_unscored": status == "ok" and not stdout,
        "output": output_artifact(analysis_root, stdout_path),
        "stderr": output_artifact(analysis_root, stderr_path),
    }


def source_side_disposition(capture_status: str, complete: bool, artifact_present: bool) -> str:
    if capture_status != "observed":
        return "capture-failure-excluded"
    if not complete:
        return "incomplete-source-excluded"
    if not artifact_present:
        raise AnalysisError("capture marks DOM complete but the source artifact is absent")
    return "eligible"


def load_static_manifest(static_root: Path) -> dict:
    manifest = json.loads((static_root / "manifest.json").read_text(encoding="utf-8"))
    if manifest.get("selection", {}).get("kind") != "all" or manifest.get("source_rows") != 1000:
        raise AnalysisError("static analysis requires the complete 1,000-row source selection")
    if len(manifest.get("cases", [])) != 1000 or len(manifest.get("selected_ids", [])) != 1000:
        raise AnalysisError("static capture denominator must retain all 1,000 source rows")
    return manifest


def verify_static_capture(static_root: Path) -> dict:
    module_path = ROOT / "tools/corpus_review/live_pages.py"
    spec = importlib.util.spec_from_file_location("webfold_live_pages_verifier", module_path)
    if spec is None or spec.loader is None:
        raise AnalysisError("cannot load static capture verifier")
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    try:
        return module.verify(static_root)
    except Exception as error:
        raise AnalysisError(f"static capture failed verification: {error}") from error


def static_records(static_root: Path, output: Path, manifest: dict, cases: list[dict], adapter_identity: dict) -> tuple[list[dict], dict, list[dict]]:
    source_adapter = read_receipt_artifact(static_root, manifest.get("adapter"), "static adapter")
    if sha256(source_adapter) != adapter_identity["sha256"] or len(source_adapter) != adapter_identity["bytes"]:
        raise AnalysisError("static capture adapter identity differs from requested immutable adapter")
    statuses = Counter()
    records = []
    rankings = []
    for case in cases:
        case_id = str(case["id"])
        statuses[case["status"]] += 1
        record = {
            "id": case_id,
            "track": "static-http-html",
            "requested_url": case["url"],
            "status": case["status"],
            "source_capture_root": str(static_root.resolve()),
            "historical_labels_used_for_scoring": False,
            "pair_status": "unavailable",
            "outputs": {},
            "metrics": None,
        }
        if "arms" in case:
            input_data = read_receipt_artifact(static_root, case["input"], f"static {case_id} input")
            base = case["http"]["final_url"]
            page_dir = output / "static" / case_id
            input_path = page_dir / "input.html"
            input_path.parent.mkdir(parents=True, exist_ok=True)
            input_path.write_bytes(input_data)
            record["input"] = output_artifact(output, input_path)
            record["base_url"] = base
            arm_outputs = {}
            for tool in ("webfold", "html-extractor"):
                arm = case["arms"][tool]
                data = read_receipt_artifact(static_root, arm["output"], f"static {case_id} {tool} output")
                stderr = read_receipt_artifact(static_root, arm["stderr"], f"static {case_id} {tool} stderr")
                out_path = page_dir / f"captured-{tool}.md"
                err_path = page_dir / f"captured-{tool}.stderr"
                out_path.write_bytes(data)
                err_path.write_bytes(stderr)
                arm_outputs[tool] = data
                record["outputs"][tool] = {
                    "source_status": arm["status"],
                    "exit_code": arm["exit_code"],
                    "base_url": arm["base_url"],
                    "command": arm.get("command"),
                    "timed_out": arm.get("timed_out"),
                    "output": output_artifact(output, out_path),
                    "stderr": output_artifact(output, err_path),
                    "successful_empty_unscored": arm["successful_empty_unscored"],
                }
            diff = read_receipt_artifact(static_root, case["diff"], f"static {case_id} diff")
            diff_path = page_dir / "captured.diff"
            diff_path.write_bytes(diff)
            record["captured_diff"] = output_artifact(output, diff_path)
            if all(case["arms"][tool]["status"] == "ok" for tool in ("webfold", "html-extractor")):
                record["pair_status"] = "available-from-capture"
                record["metrics"] = metric_pair(arm_outputs["webfold"], arm_outputs["html-extractor"])
                if record["metrics"]["max_output_bytes"] >= 500:
                    rankings.append({"track": "static-http-html", "id": case_id, **record["metrics"]})
            else:
                record["pair_status"] = "converter-failure-retained"
        records.append(record)
        save_json(output / "static" / case_id / "analysis.json", record)
    return records, {"denominator": len(cases), "statuses": dict(sorted(statuses.items())),
                     "paired_receipts": sum("arms" in c for c in cases),
                     "analysis_pairs": sum(r["pair_status"] == "available-from-capture" for r in records),
                     "failed_or_unavailable_pairs": sum(r["pair_status"] != "available-from-capture" for r in records)}, rankings


def visual_expected_ids(visual_root: Path, selection_path: Path | None) -> tuple[list[str] | None, dict | None]:
    selection = selection_path or visual_root.parent / "visual-selection.json"
    if not selection.is_file():
        if selection_path is not None:
            raise AnalysisError(f"explicit visual selection file is missing: {selection}")
        return None, None
    data_bytes = selection.read_bytes()
    try:
        data = json.loads(data_bytes.decode("utf-8"))
    except (UnicodeDecodeError, json.JSONDecodeError) as error:
        raise AnalysisError(f"invalid visual selection manifest: {error}") from error
    ids = data.get("selection", {}).get("selected_ids") if isinstance(data.get("selection"), dict) else None
    if ids is None and selection_path is not None:
        ids = data.get("ids")
    if not isinstance(ids, list) or not ids or any(not isinstance(i, (str, int)) for i in ids):
        raise AnalysisError("visual selection manifest has invalid IDs")
    normalized = [str(i) for i in ids]
    if len(normalized) != len(set(normalized)):
        raise AnalysisError("visual selection manifest has duplicate IDs")
    return normalized, {"path": str(selection.resolve()), "bytes": len(data_bytes), "sha256": sha256(data_bytes)}


def visual_records(visual_root: Path, output: Path, adapter: Path, adapter_identity: dict,
                   selection_path: Path | None = None) -> tuple[list[dict], dict, list[dict], dict | None]:
    receipt_paths = sorted(visual_root.glob("*/receipt.json"))
    if not receipt_paths:
        raise AnalysisError(f"no visual receipts found: {visual_root}")
    ids = [receipt_path.parent.name.lstrip("0") or "0" for receipt_path in receipt_paths]
    if len(ids) != len(set(ids)):
        raise AnalysisError("duplicate visual receipt IDs")
    expected, selection_identity = visual_expected_ids(visual_root, selection_path)
    if expected is not None and set(ids) != set(expected):
        raise AnalysisError(f"visual receipt IDs differ from fixed selection: have {len(ids)}, expected {len(expected)}")
    records = []
    statuses = Counter()
    html_completeness = Counter()
    pair_counts = Counter()
    rankings = []
    for receipt_path in receipt_paths:
        folder = receipt_path.parent
        try:
            receipt = json.loads(receipt_path.read_text(encoding="utf-8"))
        except (OSError, UnicodeDecodeError, json.JSONDecodeError) as error:
            raise AnalysisError(f"invalid visual receipt {receipt_path}: {error}") from error
        case_id = str(receipt.get("id", ""))
        if not case_id or case_id.lstrip("0") != (folder.name.lstrip("0") or "0"):
            raise AnalysisError(f"visual receipt ID/path mismatch: {receipt_path}")
        status = receipt.get("status")
        if not isinstance(status, str) or not status:
            raise AnalysisError(f"visual status missing: {case_id}")
        statuses[status] += 1
        artifacts = receipt.get("artifacts", {})
        if not isinstance(artifacts, dict):
            raise AnalysisError(f"visual artifacts must be an object: {case_id}")
        verified_sources = {}
        for name, descriptor in artifacts.items():
            verified_sources[name] = read_receipt_artifact(folder, descriptor, f"visual {case_id} {name}")
        completeness = receipt.get("completeness", {})
        before_complete = completeness.get("before", {}).get("html") is True
        after_complete = completeness.get("after", {}).get("html") is True
        html_completeness[(before_complete, after_complete)] += 1
        record = {
            "id": case_id,
            "track": "rendered-dom",
            "status": status,
            "receipt_sha256": sha256(receipt_path.read_bytes()),
            "requested_url": receipt.get("requested_url"),
            "final_url": receipt.get("final_url"),
            "source_capture_root": str(visual_root.resolve()),
            "before_html_complete": before_complete,
            "after_html_complete": after_complete,
            "before_source_artifact": artifacts.get("rendered.html"),
            "after_source_artifact": artifacts.get("after.html"),
            "dom_stable": receipt.get("dom_stable"),
            "visible_text_stable": receipt.get("visible_text_stable"),
            "screenshot_alignment": "uncertain" if receipt.get("dom_stable") is not True or receipt.get("visible_text_stable") is not True else "stable-by-receipt-checks-only",
            "historical_labels_used_for_scoring": False,
            "pair_status": "unavailable",
            "outputs": {},
            "metrics": None,
        }
        eligible_status = status == "observed"
        sources = (("before", "rendered.html", before_complete), ("after", "after.html", after_complete))
        output_bytes = {}
        for side, name, complete in sources:
            disposition = source_side_disposition(status, complete, name in verified_sources)
            if disposition != "eligible":
                record["outputs"][side] = {"status": disposition, "output": None, "stderr": None}
                continue
            base = receipt.get("final_url")
            if not isinstance(base, str) or not base:
                raise AnalysisError(f"visual {case_id} missing final URL")
            page_dir = output / "visual" / folder.name
            side_dir = page_dir / side
            input_path = side_dir / "input.html"
            input_path.parent.mkdir(parents=True, exist_ok=True)
            input_path.write_bytes(verified_sources[name])
            result = invoke_adapter(adapter, "webfold", input_path, base, side_dir, output)
            webfold_data = (side_dir / "webfold.md").read_bytes()
            result["input"] = output_artifact(output, input_path)
            result["adapter_sha256"] = adapter_identity["sha256"]
            result["adapter_bytes"] = adapter_identity["bytes"]
            output_bytes[side] = webfold_data
            record["outputs"][side] = {"status": result["status"], "webfold": result}
        # One converter binary accepts tool selection; preserve both tool outputs for complete sources.
        # Run the comparison arm only for sides whose DOM source passed its capture completeness check.
        if eligible_status:
            for side, name, complete in sources:
                if not complete or name not in verified_sources:
                    continue
                page_dir = output / "visual" / folder.name
                side_dir = page_dir / side
                input_path = side_dir / "input.html"
                result = invoke_adapter(adapter, "html-extractor", input_path, receipt["final_url"], side_dir, output)
                data = (side_dir / "html-extractor.md").read_bytes()
                output_bytes[f"{side}-html-extractor"] = data
                result["input"] = output_artifact(output, input_path)
                result["adapter_sha256"] = adapter_identity["sha256"]
                result["adapter_bytes"] = adapter_identity["bytes"]
                record["outputs"][side]["html-extractor"] = result
                if result["status"] != "ok":
                    record["outputs"][side]["status"] = "converter-failure"
        if before_complete and after_complete and eligible_status:
            if all(record["outputs"][side].get("status") == "ok"
                   and record["outputs"][side].get("html-extractor", {}).get("status") == "ok"
                   for side in ("before", "after")):
                pair_counts["complete_and_converted_pairs"] += 1
                before_pair = metric_pair(output_bytes["before"], output_bytes["before-html-extractor"])
                after_pair = metric_pair(output_bytes["after"], output_bytes["after-html-extractor"])
                record["pair_status"] = "complete-dom-pair-converted"
                record["metrics"] = {"before": before_pair, "after": after_pair,
                                      "adjudicable_dom_capture_comparison": True,
                                      "screenshot_alignment": record["screenshot_alignment"],
                                      "quality_score": None}
                for stage, metrics in (("before", before_pair), ("after", after_pair)):
                    if metrics["max_output_bytes"] >= 500:
                        rankings.append({"track": "rendered-dom", "id": case_id, "stage": stage, **metrics,
                                         "screenshot_alignment": record["screenshot_alignment"]})
                diff_path = output / "visual" / folder.name / "paired-full-diff.patch"
                diff_data = complete_diff(output_bytes["before"], output_bytes["after"])
                diff_path.write_bytes(diff_data)
                record["before_after_webfold_diff"] = output_artifact(output, diff_path)
                arm_diff_path = output / "visual" / folder.name / "converter-diff-before.patch"
                arm_diff_path.write_bytes(complete_diff(output_bytes["before"], output_bytes["before-html-extractor"]))
                record["before_converter_diff"] = output_artifact(output, arm_diff_path)
                after_diff_path = output / "visual" / folder.name / "converter-diff-after.patch"
                after_diff_path.write_bytes(complete_diff(output_bytes["after"], output_bytes["after-html-extractor"]))
                record["after_converter_diff"] = output_artifact(output, after_diff_path)
            else:
                pair_counts["converter_failure"] += 1
                record["pair_status"] = "converter-failure"
        else:
            pair_counts["incomplete_or_failed_pair_excluded"] += 1
            record["pair_status"] = "incomplete-or-failed-source-excluded"
        records.append(record)
        save_json(output / "visual" / folder.name / "analysis.json", record)
    return records, {"denominator": len(receipt_paths), "statuses": dict(sorted(statuses.items())),
                     "html_completeness": {f"before={a},after={b}": n for (a, b), n in sorted(html_completeness.items())},
                     "pair_outcomes": dict(sorted(pair_counts.items())),
                     "screenshot_uncertain": sum(r["screenshot_alignment"] == "uncertain" for r in records)}, rankings, selection_identity


def analyse(args: argparse.Namespace) -> dict:
    replay = args.replay_adapter is not None
    static_arg = args.static
    visual_arg = args.visual
    if replay and static_arg is None:
        raise AnalysisError("adapter replay needs a static capture root; pass --input")
    if replay and visual_arg is not None:
        raise AnalysisError("adapter replay covers the static track only: the rendered arm retains no frozen "
                            "converter outputs, so replaying it would convert rather than replay")
    if visual_arg is None and not replay:
        visual_arg = DEFAULT_VISUAL
    if args.output is not None:
        output_arg = args.output
    elif replay:
        # The gate owns this receipt and `target/` is a build product, so a repeat run replaces it.
        # The published `analysis/` and `analysis-all/` reports are the evidence being checked.
        output_arg = REPLAY_OUTPUT
    else:
        output_arg = DEFAULT_OUTPUT
    output = output_arg.resolve()
    if output.exists() and (not output.is_dir() or any(output.iterdir())):
        if args.output is not None or not replay:
            raise AnalysisError("output must be absent or an empty directory")
        shutil.rmtree(output)
    adapter, adapter_identity = validate_adapter(args.replay_adapter if replay else args.adapter)
    roots = [path.resolve() for path in (static_arg, visual_arg) if path is not None]
    for root in roots:
        if output == root or output in root.parents or root in output.parents:
            raise AnalysisError("output directory must not overlap a source capture")
    output.mkdir(parents=True, exist_ok=True)
    executed_adapter = replay_adapter_copy(adapter, output / "adapter") if replay else adapter
    static_summary = None
    visual_summary = None
    visual_selection_identity = None
    replay_identity = None
    all_records = []
    rankings = []
    if static_arg is not None:
        static_root = static_arg.resolve()
        manifest = load_static_manifest(static_root)
        replay_identity = None
        if replay:
            # Bind the frozen digests by id before anything structural, then execute only a
            # capture that has already passed the full structural contract.
            frozen = replay_frozen_digests(static_root, manifest)
        verify_static_capture(static_root)
        if replay:
            replay_identity = {
                "mode": "adapter-replay",
                "bound_to": "the capture's per-artifact digests and the adapter digest; not to the bundle index",
                "acquisition_reperformed": False,
                "network_reperformed": False,
                **frozen,
                "adapter_sha256": adapter_identity["sha256"],
                "executed_from": str(executed_adapter),
                "arms": replay_adapter_arms(static_root, manifest, executed_adapter),
            }
        static_cases, static_summary, static_rank = static_records(static_root, output, manifest, manifest["cases"], adapter_identity)
        all_records.extend(static_cases)
        rankings.extend(static_rank)
    if visual_arg is not None:
        require_executable_adapter(adapter)
        visual_root = visual_arg.resolve()
        visual_cases, visual_summary, visual_rank, visual_selection_identity = visual_records(
            visual_root, output, adapter, adapter_identity, args.visual_selection)
        all_records.extend(visual_cases)
        rankings.extend(visual_rank)
    rankings.sort(key=lambda row: (
        row["token_set_jaccard_triage_only"] is None,
        row["token_set_jaccard_triage_only"] if row["token_set_jaccard_triage_only"] is not None else 1.0,
        row["track"], row["id"], row.get("stage", ""),
    ))
    report = {
        "schema": 1,
        "purpose": "Offline full-output comparison and triage. No quality or accuracy score is computed.",
        "adapter": adapter_identity,
        "replay": replay_identity,
        "sources": {"static": str(static_arg.resolve()) if static_arg else None,
                    "visual": str(visual_arg.resolve()) if visual_arg else None,
                    "visual_selection": visual_selection_identity},
        "static": static_summary,
        "visual": visual_summary,
        "record_count": len(all_records),
        "divergence_rank_definition": "All successful paired outputs with max arm output >=500 bytes, ascending token-set Jaccard; retained as triage only.",
        "ranked_divergences": rankings,
        "quality_or_accuracy_score": None,
        "records": all_records,
    }
    save_json(output / "analysis.json", report)
    return report


def self_test(adapter_path: Path) -> None:
    adapter, identity = validate_adapter(adapter_path)
    with tempfile.TemporaryDirectory(prefix="webfold-live-analysis-test-") as temp:
        root = Path(temp)
        case = root / "visual" / "0001"
        case.mkdir(parents=True)
        input_data = b"<h1>Stable</h1><p>same text</p>"
        input_path = case / "rendered.html"
        input_path.write_bytes(input_data)
        descriptor = {"path": input_path.name, "bytes": len(input_data), "sha256": sha256(input_data)}
        assert read_receipt_artifact(case, descriptor, "self-test") == input_data
        try:
            read_receipt_artifact(case, {**descriptor, "sha256": "0" * 64}, "mutant")
        except AnalysisError:
            pass
        else:
            raise AssertionError("corrupt source hash mutant survived")
        assert source_side_disposition("observed", False, True) == "incomplete-source-excluded"
        assert source_side_disposition("failed", True, True) == "capture-failure-excluded"
        assert source_side_disposition("observed", True, True) == "eligible"
        try:
            source_side_disposition("observed", True, False)
        except AnalysisError:
            pass
        else:
            raise AssertionError("missing complete-side artifact mutant survived")
        assert metric_pair(b"", b"")["token_set_jaccard_triage_only"] is None
        assert metric_pair(b"text", b"")["token_set_jaccard_triage_only"] == 0.0
        assert metric_pair(b"same", b"same")["difference_class"] == "exact"
        base = "https://example.test/page"
        result = invoke_adapter(adapter, "webfold", input_path, base, root / "run" / "0001", root)
        assert result["status"] == "ok" and result["base_url"] == base
        output = (root / "run" / "0001" / "webfold.md").read_bytes()
        assert b"Stable" in output and result["successful_empty_unscored"] is False
        failed = invoke_adapter(adapter, "html-extractor", root / "missing.html", base, root / "run" / "failure", root)
        assert failed["status"] in {"launch-error", "nonzero-exit"}
        visual_root = root / "visual-control"
        visual_case = visual_root / "0001"
        visual_case.mkdir(parents=True)
        after = b"<main><h1>After</h1><p>Complete source</p></main>"
        (visual_case / "after.html").write_bytes(after)
        receipt = {
            "id": "1", "status": "observed", "requested_url": base, "final_url": base,
            "completeness": {"before": {"html": False}, "after": {"html": True}},
            "dom_stable": False, "visible_text_stable": False,
            "artifacts": {"after.html": {"path": "after.html", "bytes": len(after), "sha256": sha256(after)}},
        }
        (visual_case / "receipt.json").write_bytes(json_bytes(receipt))
        visual_output = root / "visual-control-output"
        visual_output.mkdir()
        records, summary, _, _ = visual_records(visual_root, visual_output, adapter, identity)
        control = records[0]
        assert summary["denominator"] == 1
        assert control["pair_status"] == "incomplete-or-failed-source-excluded"
        assert control["outputs"]["before"]["status"] == "incomplete-source-excluded"
        assert control["outputs"]["before"].get("webfold") is None
        assert control["screenshot_alignment"] == "uncertain"
        for tool in ("webfold", "html-extractor"):
            arm = control["outputs"]["after"][tool]
            assert arm["status"] == "ok" and arm["input"]["sha256"] == sha256(after)
            assert arm["adapter_sha256"] == identity["sha256"]
        print("PASS: source hash mutant rejected; incomplete DOM excluded by policy; unstable screenshot alignment remains uncertain; empty-success differs from failure; real adapter conversion/failure controls passed")


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--static", "--input", dest="static", type=Path, help="complete all-1,000 static capture root")
    parser.add_argument("--visual", type=Path, help="visual receipt root; defaults to visual-v4 outside replay")
    parser.add_argument("--visual-selection", type=Path, help="explicit visual selection manifest (also accepts top-level ids)")
    parser.add_argument("--output", type=Path, help=f"report root; defaults to {DEFAULT_OUTPUT.relative_to(ROOT)} "
                                                   f"outside replay and {REPLAY_OUTPUT.relative_to(ROOT)} in replay")
    parser.add_argument("--adapter", type=Path, default=DEFAULT_ADAPTER)
    parser.add_argument("--replay-adapter", type=Path,
                        help="bind this adapter by digest and re-earn every paired arm from the frozen inputs; "
                             "static track only, no acquisition and no network")
    parser.add_argument("--self-test", action="store_true")
    args = parser.parse_args()
    try:
        if args.self_test:
            self_test(args.adapter)
            return 0
        if args.static is None and args.visual is None and args.replay_adapter is None:
            raise AnalysisError("at least one static or visual source is required")
        report = analyse(args)
        print(json.dumps({"static": report["static"], "visual": report["visual"],
                          "replay": report["replay"],
                          "record_count": report["record_count"],
                          "ranked_divergences": len(report["ranked_divergences"]),
                          "quality_or_accuracy_score": None}, sort_keys=True))
        return 0
    except (AnalysisError, OSError, KeyError, TypeError, ValueError, json.JSONDecodeError, AssertionError) as error:
        print(f"ANALYSIS FAIL: {error}", file=sys.stderr)
        return 1


if __name__ == "__main__":
    raise SystemExit(main())
