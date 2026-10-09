#!/usr/bin/env python3
"""Validate requested-content recovery against the immutable 47-case census."""

from __future__ import annotations

import argparse
import html
import hashlib
import json
import re
import sys
import zipfile
from pathlib import Path
from typing import Any
from urllib.parse import urljoin, urlsplit


def _read_json(path: Path) -> Any:
    return json.loads(path.read_text(encoding="utf-8"))


def _sha(data: bytes) -> str:
    return hashlib.sha256(data).hexdigest()


def _descriptor_bytes(root: Path, descriptor: dict[str, Any]) -> bytes:
    if "inline" in descriptor:
        data = descriptor["inline"].encode("utf-8")
    elif "path" in descriptor:
        path = (root / descriptor["path"]).resolve()
        if not path.is_relative_to(root.resolve()):
            raise ValueError("artifact path escapes repository root")
        data = path.read_bytes()
    else:
        raise ValueError("artifact descriptor needs path or inline")
    if descriptor.get("bytes") != len(data) or descriptor.get("sha256") != _sha(data):
        raise ValueError("artifact byte count or SHA-256 mismatch")
    return data


def _validate_runtime_pin(root: Path, pin: dict[str, Any]) -> dict[str, str]:
    """Bind one runtime row to a byte-checked build receipt and source archive."""
    build_raw = _descriptor_bytes(root, pin["build_json"])
    archive_raw = _descriptor_bytes(root, pin["source_archive"])
    build = json.loads(build_raw.decode("utf-8", errors="strict"))
    if build.get("exit_code") != 0:
        raise ValueError("runtime build receipt is not successful")
    binary = build.get("binary", {})
    source = build.get("source", {})
    if not isinstance(binary, dict) or not isinstance(source, dict):
        raise ValueError("runtime build receipt lacks binary/source identity")
    binary_sha = binary.get("sha256")
    if binary.get("bytes", 0) <= 0 or not re.fullmatch(r"[0-9a-f]{64}", str(binary_sha or "")):
        raise ValueError("runtime build receipt has invalid binary identity")
    hashes = source.get("source_hashes")
    if not isinstance(hashes, dict) or not hashes:
        raise ValueError("runtime build receipt has no source hash inventory")
    if any(not isinstance(name, str) or not isinstance(value, str) or not re.fullmatch(r"[0-9a-f]{64}", value) for name, value in hashes.items()):
        raise ValueError("runtime source inventory contains an invalid path/hash")
    canonical_source_hash = _sha(json.dumps(hashes, sort_keys=True, separators=(",", ":")).encode("utf-8"))
    source_set_sha = source.get("source_set_sha256")
    if source_set_sha != canonical_source_hash:
        raise ValueError("runtime source-set hash does not bind its canonical inventory")
    archive_sha = _sha(archive_raw)
    if build.get("source_archive_sha256") != archive_sha:
        raise ValueError("runtime source archive differs from build receipt")
    try:
        import io

        with zipfile.ZipFile(io.BytesIO(archive_raw)) as archive:
            names = archive.namelist()
            if len(names) != len(set(names)) or set(names) != set(hashes):
                raise ValueError("runtime archive names differ from source inventory")
            for name, expected in hashes.items():
                if _sha(archive.read(name)) != expected:
                    raise ValueError(f"runtime source archive content mismatch: {name}")
    except (zipfile.BadZipFile, KeyError, OSError) as exc:
        raise ValueError(f"runtime source archive cannot be verified: {exc}") from exc
    if pin.get("binary_sha256") not in (None, binary_sha) or pin.get("source_set_sha256") not in (None, source_set_sha) or pin.get("source_archive_sha256") not in (None, archive_sha):
        raise ValueError("runtime pin summary differs from checked build receipt")
    return {"binary_sha256": binary_sha, "source_set_sha256": source_set_sha, "source_archive_sha256": archive_sha}


def _normal(text: str) -> str:
    # HTML/Markdown punctuation and tags are ignored for matching; token order
    # and the fact's distinctive words remain required.
    text = html.unescape(re.sub(r"<[^>]*>", " ", text))
    text = re.sub(r"\[([^\]]+)\]\([^)]*\)", r"\1", text)
    text = re.sub(r"[`*_#]", " ", text)
    return " ".join(re.findall(r"\w+", text.lower(), flags=re.UNICODE))


def _has_fact(surface: str, value: str) -> bool:
    wanted = _normal(value)
    actual = _normal(surface)
    return bool(wanted) and wanted in actual


def validate_contract_document(root: Path, document: dict[str, Any]) -> None:
    tracker_path = root / document["frozen_tracker"]["path"]
    census_path = root / document["frozen_census"]["path"]
    tracker_bytes = tracker_path.read_bytes()
    census_bytes = census_path.read_bytes()
    for name, raw in (("frozen_tracker", tracker_bytes), ("frozen_census", census_bytes)):
        descriptor = document[name]
        if descriptor.get("bytes") != len(raw) or descriptor.get("sha256") != _sha(raw):
            raise ValueError(f"{name} source hash mismatch")
    tracker = json.loads(tracker_bytes)
    census = json.loads(census_bytes)
    originals = tracker.get("original_cases", tracker.get("cases", tracker.get("rows", [])))
    original_by_id = {str(row.get("id")): row for row in originals}
    remaining = tracker.get("frozen_empty_ids") or tracker.get("remaining_empty_ids")
    if remaining is None:
        # The original58 file records the frozen set in its top-level census.
        remaining = tracker.get("original_remaining_ids")
    ids = [str(i) for i in document.get("original_remaining_ids", [])]
    if len(ids) != 47 or len(set(ids)) != 47 or set(ids) != set(map(str, remaining or [])):
        raise ValueError("contract membership must equal the exact frozen remaining47")
    if document.get("original_count") != 58 or document.get("original_remaining_count") != 47:
        raise ValueError("frozen denominator must remain 58 original / 47 remaining")
    rows = document.get("cases", [])
    if len(rows) != 47 or {str(row.get("id")) for row in rows} != set(ids):
        raise ValueError("case rows must cover the exact frozen remaining47")
    census_rows = census.get("cases", [])
    census_by_id = {str(row.get("id")): row for row in census_rows}
    if set(census_by_id) != set(ids):
        raise ValueError("frozen census membership differs from original remaining47")
    for case in rows:
        cid = str(case["id"])
        required = case.get("required", [])
        if case.get("contract_status") == "established":
            values = [fact.get("value", "") for fact in required]
            if len(values) < 2 or sum(bool(_normal(value)) for value in values) < 2:
                raise ValueError(f"case {cid}: established contract needs substantive required facts")
            for variant in case.get("required_variants", []):
                variant_values = [fact.get("value", "") for fact in variant.get("required", [])]
                if len(variant_values) < 2 or sum(bool(_normal(value)) for value in variant_values) < 2:
                    raise ValueError(f"case {cid}: each required-content variant needs substantive facts")
            if not case.get("evidence_mode"):
                raise ValueError(f"case {cid}: established contract lacks evidence mode")
            if cid == "155" and not case.get("short_body_exception"):
                raise ValueError("case 155: short-body exception must be explicit")
        elif case.get("contract_status") == "unestablished":
            if required or not case.get("unestablished_reason"):
                raise ValueError(f"case {cid}: unestablished contract must have no facts and an explicit reason")
        else:
            raise ValueError(f"case {cid}: invalid contract status")
        observations = case.get("observation_evidence")
        if observations is not None:
            observed_surfaces: dict[str, str] = {}
            for surface, descriptor in observations.items():
                if surface in {"opened_panels", "screenshot"}:
                    try:
                        _descriptor_bytes(root, descriptor)
                    except (OSError, ValueError) as exc:
                        raise ValueError(f"case {cid}: invalid {surface} observation evidence: {exc}") from exc
                    continue
                try:
                    observed_surfaces[surface] = _descriptor_bytes(root, descriptor).decode("utf-8", errors="strict")
                except (OSError, UnicodeError, ValueError) as exc:
                    raise ValueError(f"case {cid}: invalid {surface} observation evidence: {exc}") from exc
            observation_kind = case.get("observation_kind", "webfold_rendered_markdown")
            if observation_kind == "webfold_rendered_markdown":
                if not {"rendered_html", "visible_text", "markdown"}.issubset(observed_surfaces):
                    raise ValueError(f"case {cid}: Webfold observation needs rendered HTML, visible text, and Markdown")
                evidence_case = dict(case)
                evidence_case["forbidden"] = []
                assessment = assess_content(evidence_case, observed_surfaces)
                if not assessment["satisfied"]:
                    raise ValueError(f"case {cid}: saved rendered capture/Markdown do not satisfy contract: {assessment['failures']}")
            elif observation_kind == "independent_browser_capture":
                if not {"rendered_html", "visible_text", "screenshot"}.issubset(observations):
                    raise ValueError(f"case {cid}: independent browser evidence needs DOM, visible text and screenshot")
                failures = _assess_independent_capture(case, observed_surfaces)
                if failures:
                    raise ValueError(f"case {cid}: independent capture does not establish contract: {failures}")
            elif observation_kind == "independent_disclosure_capture":
                descriptor = observations.get("opened_panels")
                if not descriptor:
                    raise ValueError(f"case {cid}: independent disclosure evidence is missing")
                opened = json.loads(_descriptor_bytes(root, descriptor).decode("utf-8", errors="strict"))
                failures = _assess_opened_panels(case, opened)
                if failures:
                    raise ValueError(f"case {cid}: opened FAQ evidence does not establish contract: {failures}")
            else:
                raise ValueError(f"case {cid}: unknown observation kind")
        capture_limits = case.get("capture_limitations")
        if capture_limits is not None:
            try:
                raw = _descriptor_bytes(root, capture_limits["receipt"])
                receipt = json.loads(raw.decode("utf-8", errors="strict"))
            except (KeyError, OSError, UnicodeError, ValueError, json.JSONDecodeError) as exc:
                raise ValueError(f"case {cid}: invalid capture-limit receipt: {exc}") from exc
            actual = receipt.get("visible_gate_assessment", {})
            for name, expected in capture_limits.get("expected", {}).items():
                if actual.get(name) != expected:
                    raise ValueError(f"case {cid}: capture limitation {name} differs from reviewed receipt")
        original = original_by_id.get(cid)
        if original is None:
            raise ValueError(f"case {cid}: missing from original tracker")
        url = original.get("url", original.get("requested_url"))
        if case.get("requested_url") != url:
            raise ValueError(f"case {cid}: requested URL differs from original")
        source = case.get("frozen_source", {})
        frozen = original.get("source", original.get("frozen_source", original.get("input", {})))
        if isinstance(frozen, str):
            frozen = {"path": frozen}
        expected = {k: frozen.get(k) for k in ("path", "bytes", "sha256") if k in frozen}
        if any(source.get(k) != v for k, v in expected.items()):
            raise ValueError(f"case {cid}: frozen source identity differs from original")
        frozen_path = root / source.get("path", "")
        raw = frozen_path.read_bytes()
        if source.get("bytes") != len(raw) or source.get("sha256") != _sha(raw):
            raise ValueError(f"case {cid}: frozen source hash mismatch")
        if cid not in census_by_id:
            raise ValueError(f"case {cid}: missing from frozen census")


def assess_content(case: dict[str, Any], surfaces: dict[str, str]) -> dict[str, Any]:
    failures: list[str] = []
    mode = case.get("evidence_mode")
    variants = case.get("required_variants")
    if variants:
        variant_failures = []
        for variant in variants:
            candidate = dict(case)
            candidate.pop("required_variants", None)
            candidate["required"] = variant.get("required", [])
            result = assess_content(candidate, surfaces)
            if result["satisfied"]:
                return {"satisfied": True, "failures": []}
            variant_failures.extend(f"{variant.get('name', 'variant')}: {failure}" for failure in result["failures"])
        return {"satisfied": False, "failures": variant_failures or ["no content variant matched"]}
    for fact in case.get("required", []):
        allowed = fact.get("surfaces", ["markdown"])
        value = fact.get("value", "")
        markdown_ok = "markdown" not in allowed or _has_fact(surfaces.get("markdown", ""), value)
        if mode == "rendered_snapshot":
            dom_ok = any(_has_fact(surfaces.get(name, ""), value) for name in ("visible_text", "rendered_html") if name in allowed)
            satisfied = markdown_ok and dom_ok
        elif mode in ("http_native", "http_native_trace"):
            spec_ok = "source:openapi_json" not in allowed or _has_fact(surfaces.get("source:openapi_json", ""), value)
            satisfied = markdown_ok and spec_ok
        else:
            satisfied = any(_has_fact(surfaces.get(name, ""), value) for name in allowed)
        if not satisfied:
            failures.append(f"missing required fact: {fact.get('name', fact.get('value'))}")
    for fact in case.get("forbidden", []):
        allowed = fact.get("surfaces", ["markdown"])
        if any(_has_fact(surfaces.get(name, ""), fact.get("value", "")) for name in allowed):
            failures.append(f"forbidden content present: {fact.get('name', fact.get('value'))}")
    return {"satisfied": not failures, "failures": failures}


def _assess_independent_capture(case: dict[str, Any], surfaces: dict[str, str]) -> list[str]:
    failures = []
    for fact in case.get("required", []):
        value = fact.get("value", "")
        evidence_surfaces = fact.get("observation_surfaces", ["visible_text", "rendered_html"])
        for surface in evidence_surfaces:
            if not _has_fact(surfaces.get(surface, ""), value):
                failures.append(f"independent {surface} lacks {fact.get('name', value)}")
    return failures


def _assess_opened_panels(case: dict[str, Any], opened: dict[str, Any]) -> list[str]:
    failures = []
    expected = case.get("disclosure_contract", [])
    actual = opened.get("opened") if isinstance(opened, dict) else None
    if not isinstance(actual, list) or len(actual) != len(expected):
        return ["opened disclosure count differs from the ten-panel contract"]
    for index, (want, got) in enumerate(zip(expected, actual)):
        if not isinstance(got, dict):
            failures.append(f"disclosure {index} is not an object")
            continue
        for key in ("header_id", "panel_id", "heading"):
            if got.get(key) != want.get(key):
                failures.append(f"disclosure {index} {key} differs from contract")
        if got.get("visibility") != "visible" or got.get("expanded") != "true" or got.get("hidden") != "false":
            failures.append(f"disclosure {index} was not visibly open")
        for surface in (got.get("text", ""), got.get("html", "")):
            if not _has_fact(surface, want.get("body_fact", "")):
                failures.append(f"disclosure {index} body fact is absent")
    return failures


def _assess_native_openapi(case: dict[str, Any], source: dict[str, Any]) -> list[str]:
    """Check the selected operation and schema chain in the captured OpenAPI JSON."""
    checks = case.get("native_openapi_check")
    if not checks:
        return []
    try:
        document = json.loads(source.get("openapi_json", ""))
    except json.JSONDecodeError:
        return ["native OpenAPI source is not valid JSON"]
    if not isinstance(document, dict):
        return ["native OpenAPI source root is not an object"]
    failures = []
    operation_spec = checks["operation"]
    path = operation_spec["path"]
    method = operation_spec["method"].lower()
    operation = document.get("paths", {}).get(path, {}).get(method)
    if not isinstance(operation, dict):
        return ["selected OpenAPI path/method is absent"]
    if operation.get("operationId") != operation_spec["operation_id"]:
        failures.append("selected OpenAPI operationId differs")
    expected_tag = operation_spec.get("tag")
    if expected_tag is not None:
        actual_tags = operation.get("tags")
        if not isinstance(actual_tags, list) or any(not isinstance(tag, str) for tag in actual_tags) or expected_tag not in actual_tags:
            failures.append("selected OpenAPI operation tag differs")
    parameters = document.get("paths", {}).get(path, {}).get("parameters", []) + operation.get("parameters", [])
    for expected in checks.get("parameters", []):
        if not any(item.get("name") == expected["name"] and item.get("in") == expected["in"]
                   for item in parameters if isinstance(item, dict)):
            failures.append(f"selected OpenAPI parameter is absent: {expected['in']} {expected['name']}")
    response = operation.get("responses", {}).get("200", {})
    schema = response.get("content", {}).get("application/json", {}).get("schema", {})
    if schema.get("$ref") != checks.get("response_schema_ref"):
        failures.append("selected OpenAPI response schema reference differs")
    schemas = document.get("components", {}).get("schemas", {})
    retrieved = schemas.get(checks.get("retrieved_schema", ""), {})
    inherited = {item.get("$ref") for item in retrieved.get("allOf", []) if isinstance(item, dict)}
    transport_ref = checks.get("transport_schema_ref")
    if transport_ref not in inherited:
        failures.append("selected response schema does not inherit the expected Transport schema")
    transport_name = transport_ref.rsplit("/", 1)[-1] if isinstance(transport_ref, str) else ""
    messages = schemas.get(transport_name, {}).get("properties", {}).get("messages", {})
    if messages.get("type") != "array" or messages.get("items", {}).get("$ref") != checks.get("message_schema_ref"):
        failures.append("Transport messages array does not reference the expected message schema")
    return failures


def _validate_native_receipt(root: Path, row: dict[str, Any], case: dict[str, Any]) -> list[str]:
    failures = []
    if row.get("full_cli_json") is not None:
        failures.append("native mode must not use a rendered full-CLI JSON artifact")
    receipt_text = _artifact_surface(root, row, "runtime_receipt")
    if receipt_text is None:
        return failures + ["native runtime receipt missing"]
    try:
        receipt = json.loads(receipt_text)
    except json.JSONDecodeError:
        return failures + ["native runtime receipt is invalid JSON"]
    for key in ("requested_url", "final_url", "command", "exit_code"):
        if receipt.get(key) != row.get("final_url" if key == "final_url" else key):
            failures.append(f"native runtime receipt {key} differs from result row")
    if receipt.get("requested_url") != case.get("requested_url"):
        failures.append("native runtime receipt requested URL differs from frozen target")
    binary = receipt.get("binary", {})
    for key in ("sha256", "source_set_sha256", "source_archive_sha256"):
        if binary.get(key) != row.get({"sha256": "binary_sha256"}.get(key, key)):
            failures.append(f"native runtime receipt {key} differs from pinned result row")
    receipt_stdout = receipt.get("stdout")
    row_stdout = row.get("stdout")
    if not isinstance(receipt_stdout, dict) or not isinstance(row_stdout, dict):
        failures.append("native stdout artifact is missing from receipt or result row")
    else:
        try:
            if _descriptor_bytes(root, receipt_stdout) != _descriptor_bytes(root, row_stdout):
                failures.append("native stdout bytes differ from runtime receipt")
        except (OSError, ValueError) as exc:
            failures.append(f"native stdout descriptor is invalid: {exc}")
    policy = case.get("native_source_capture", {})
    capture = row.get("source_capture", {})
    source_bodies = row.get("source_bodies", {})
    page = capture.get("page_html", {})
    spec = capture.get("openapi_json", {})
    if page.get("url") != policy.get("page_url") or spec.get("url") != policy.get("openapi_url"):
        failures.append("independent native source capture URLs differ from contract")
    if page.get("status") != 200 or spec.get("status") != 200:
        failures.append("independent native page/spec source capture was not HTTP 200")
    if not isinstance(source_bodies.get("page_html"), dict) or not isinstance(source_bodies.get("openapi_json"), dict):
        failures.append("independent native page/spec source body is missing")
    else:
        try:
            page_html = _descriptor_bytes(root, source_bodies["page_html"]).decode("utf-8", errors="strict")
            spec_url_match = re.search(r"\bspec-url\s*=\s*['\"]([^'\"]+)['\"]", page_html, flags=re.IGNORECASE)
            if spec_url_match is None or urljoin(page.get("url", ""), html.unescape(spec_url_match.group(1))) != spec.get("url"):
                failures.append("captured OpenAPI URL is not the page HTML spec-url target")
            _descriptor_bytes(root, source_bodies["openapi_json"])
            for descriptor in (page.get("headers"), spec.get("headers")):
                if not isinstance(descriptor, dict):
                    failures.append("native source capture response headers are missing")
                else:
                    _descriptor_bytes(root, descriptor)
        except (OSError, UnicodeError, ValueError) as exc:
            failures.append(f"native source capture artifact is invalid: {exc}")
    provenance = row.get("source_body_provenance", "")
    if "Independent captures" not in provenance or "not response artifacts harvested inside Webfold transport" not in provenance:
        failures.append("native source snapshots are not explicitly identified as independent evidence")
    return failures


def _native_trace_expected_url(observed: Any, expected: Any, label: str, failures: list[str]) -> None:
    if isinstance(expected, str):
        if observed != expected:
            failures.append(f"native trace {label} differs from contract")
    elif isinstance(expected, dict):
        kind = expected.get("kind")
        values = expected.get("values")
        if kind == "allow_exact_urls" and isinstance(values, list) and observed not in values:
            failures.append(f"native trace {label} is not in the contract allowlist")
        elif kind != "allow_exact_urls" or not isinstance(values, list):
            failures.append(f"native trace contract has invalid {label} policy")
    else:
        failures.append(f"native trace contract lacks {label} policy")


def _trace_body(observation: Any, label: str, failures: list[str]) -> bytes | None:
    if not isinstance(observation, dict):
        failures.append(f"native trace {label} observation is missing")
        return None
    if observation.get("body_encoding") != "hex":
        failures.append(f"native trace {label} body encoding is not hex")
        return None
    body_hex = observation.get("body_hex")
    body_bytes = observation.get("body_bytes")
    if not isinstance(body_hex, str) or len(body_hex) % 2 or not re.fullmatch(r"(?:[0-9a-f]{2})*", body_hex):
        failures.append(f"native trace {label} body hex is not canonical lowercase hex")
        return None
    try:
        body = bytes.fromhex(body_hex)
    except ValueError:
        failures.append(f"native trace {label} body hex is invalid")
        return None
    if not isinstance(body_bytes, int) or isinstance(body_bytes, bool) or body_bytes != len(body):
        failures.append(f"native trace {label} body byte count differs from its hex bytes")
    headers = observation.get("headers")
    if not isinstance(headers, list) or any(not isinstance(pair, list) or len(pair) != 2 or not all(isinstance(part, str) for part in pair) for pair in headers):
        failures.append(f"native trace {label} ordered headers are invalid")
    return body


def _header_media_type(observation: dict[str, Any]) -> str | None:
    headers = observation.get("headers")
    if not isinstance(headers, list):
        return None
    for pair in headers:
        if isinstance(pair, list) and len(pair) == 2 and isinstance(pair[0], str) and pair[0].lower() == "content-type" and isinstance(pair[1], str):
            return pair[1].split(";", 1)[0].strip().lower()
    return None


def _validate_native_trace(root: Path, row: dict[str, Any], case: dict[str, Any]) -> tuple[dict[str, str], list[str]]:
    """Validate actual fetch-backend response observations; no independent refetches."""
    failures: list[str] = []
    surfaces: dict[str, str] = {}
    if row.get("full_cli_json") is not None or row.get("source_capture") is not None:
        failures.append("native trace must not use rendered JSON or independent source captures")
    payload_text = _artifact_surface(root, row, "native_cli_json")
    stdout = row.get("stdout")
    if payload_text is None:
        return surfaces, failures + ["native trace CLI JSON artifact missing"]
    try:
        payload = json.loads(payload_text)
    except json.JSONDecodeError:
        return surfaces, failures + ["native trace CLI JSON is invalid"]
    if not isinstance(payload, dict) or payload.get("schema") != "webfold.native-acquisition-trace.v1":
        failures.append("native trace schema identifier differs")
        payload = payload if isinstance(payload, dict) else {}
    try:
        payload_bytes = _descriptor_bytes(root, row["native_cli_json"])
        stdout_bytes = _descriptor_bytes(root, stdout) if isinstance(stdout, dict) else None
        if stdout_bytes is None or payload_bytes != stdout_bytes:
            failures.append("native trace stdout is not the exact CLI JSON byte stream")
    except (KeyError, OSError, ValueError) as exc:
        failures.append(f"native trace stdout descriptor is invalid: {exc}")

    markdown = payload.get("outcome", {}).get("markdown") if isinstance(payload.get("outcome"), dict) else None
    try:
        markdown_bytes = _descriptor_bytes(root, row["markdown"]) if isinstance(row.get("markdown"), dict) else None
        if not isinstance(markdown, str) or markdown_bytes != markdown.encode("utf-8"):
            failures.append("native trace Markdown artifact differs from outcome.markdown")
        elif markdown_bytes is not None:
            surfaces["markdown"] = markdown
    except (KeyError, OSError, ValueError) as exc:
        failures.append(f"native trace Markdown descriptor is invalid: {exc}")

    spec = case.get("native_trace_contract")
    if not isinstance(spec, dict):
        failures.append("native trace contract policy is missing")
        spec = {}
    original_url = case.get("requested_url")
    requested_url = payload.get("requested_url")
    if requested_url != original_url:
        failures.append("native trace requested URL differs from frozen target")
    from urllib.parse import urldefrag
    fragment = urlsplit(original_url or "").fragment or None
    if payload.get("selector_fragment") != fragment or spec.get("selector_fragment") != fragment:
        failures.append("native trace selector fragment differs from the original URL fragment")
    expected_initial = spec.get("initial_request_url")
    if not isinstance(expected_initial, str) or payload.get("initial_request_url") != expected_initial:
        failures.append("native trace initial fragmentless request URL differs from contract")
    if expected_initial and urldefrag(original_url or "")[0] != expected_initial:
        failures.append("native trace initial request URL is not the original URL with only its fragment removed")

    observations = payload.get("observations")
    observations = observations if isinstance(observations, dict) else {}
    page = observations.get("page")
    openapi = observations.get("openapi")
    expected_obs = (("page", page, spec.get("page")), ("openapi", openapi, spec.get("openapi")))
    source_bodies = row.get("source_bodies")
    source_bodies = source_bodies if isinstance(source_bodies, dict) else {}
    if set(source_bodies) != {"page_html", "openapi_json"}:
        failures.append("native trace source_bodies must contain only actual page_html and openapi_json bodies")
    for label, observation, policy in expected_obs:
        if policy is None:
            if observation is not None:
                failures.append(f"native trace unexpected {label} observation")
            continue
        if not isinstance(policy, dict) or not isinstance(observation, dict):
            failures.append(f"native trace required {label} observation or policy is missing")
            continue
        _native_trace_expected_url(observation.get("request_url"), policy.get("request_url"), f"{label} request URL", failures)
        _native_trace_expected_url(observation.get("effective_url"), policy.get("effective_url"), f"{label} effective URL", failures)
        expected_status = policy.get("status", 200)
        if observation.get("status") != expected_status or expected_status != 200:
            failures.append(f"native trace {label} HTTP status is not the contracted 200")
        expected_type = policy.get("media_type")
        actual_type = _header_media_type(observation)
        if not expected_type or actual_type != str(expected_type).lower():
            failures.append(f"native trace {label} Content-Type differs from contract")
        body = _trace_body(observation, label, failures)
        if body is not None:
            descriptor_name = "page_html" if label == "page" else "openapi_json"
            descriptor = source_bodies.get(descriptor_name)
            try:
                if not isinstance(descriptor, dict) or _descriptor_bytes(root, descriptor) != body:
                    failures.append(f"native trace {label} body artifact differs from observed response bytes")
                elif body:
                    surfaces[f"source:{'openapi_json' if label == 'openapi' else 'page_html'}"] = body.decode("utf-8", errors="strict")
            except (OSError, UnicodeError, ValueError) as exc:
                failures.append(f"native trace {label} body artifact is invalid: {exc}")
    if spec.get("openapi") is None and openapi is not None:
        failures.append("native trace has an uncontracted OpenAPI observation")

    # `headless` is Option<NativeTraceResponse> and serializes as null when the
    # trace does not observe that backend. Null is not evidence that headless
    # was unused. Closure instead requires the contracted OpenAPI strategy and
    # a concrete selected operation, which the source sets only on recovery.
    headless = observations.get("headless")
    if headless is not None:
        failures.append("native trace contains an uncontracted headless observation")
    outcome = payload.get("outcome")
    actual_strategy = outcome.get("strategy") if isinstance(outcome, dict) else None
    expected_strategy = spec.get("outcome_strategy")
    if expected_strategy != "openapi_then_dom_navigation" or actual_strategy != expected_strategy:
        failures.append("native trace strategy is not the contracted OpenAPI-then-DOM strategy")

    budget = payload.get("action_budget")
    remaining = payload.get("actions_remaining")
    if not isinstance(budget, int) or isinstance(budget, bool) or budget <= 0 or not isinstance(remaining, int) or isinstance(remaining, bool) or not 0 <= remaining <= budget:
        failures.append("native trace action budget/remaining count is invalid")
    if not isinstance(spec.get("action_budget"), int) or isinstance(spec.get("action_budget"), bool) or budget != spec.get("action_budget"):
        failures.append("native trace action budget differs from explicit contract")
    expected_remaining = spec.get("actions_remaining")
    if not isinstance(expected_remaining, int) or isinstance(expected_remaining, bool) or remaining != expected_remaining:
        failures.append("native trace actions_remaining differs from explicit contract")

    expected_selected = spec.get("selected_operation")
    selected = payload.get("selected_operation")
    if expected_selected is None or selected != expected_selected:
        failures.append("native trace selected operation differs from contract")
    if not isinstance(selected, dict):
        failures.append("native trace selected operation is missing")
    if row.get("final_url") != payload.get("final_url"):
        failures.append("native result final_url differs from trace envelope")
    page_effective = page.get("effective_url") if isinstance(page, dict) else None
    if payload.get("final_url") != page_effective:
        failures.append("native trace final_url differs from observed page effective URL")
    if page_effective is None:
        failures.append("native trace observed effective final URL is missing")

    receipt_text = _artifact_surface(root, row, "runtime_receipt")
    if receipt_text is None:
        failures.append("native trace runtime receipt missing")
    else:
        try:
            receipt = json.loads(receipt_text)
        except json.JSONDecodeError:
            receipt = {}
            failures.append("native trace runtime receipt is invalid JSON")
        if isinstance(receipt, dict):
            for key in ("requested_url", "command", "exit_code"):
                if receipt.get(key) != row.get(key):
                    failures.append(f"native trace runtime receipt {key} differs from result row")
            if receipt.get("requested_url") != original_url:
                failures.append("native trace runtime receipt requested URL differs from frozen target")
            binary = receipt.get("binary", {})
            for key, row_key in (("sha256", "binary_sha256"), ("source_set_sha256", "source_set_sha256"), ("source_archive_sha256", "source_archive_sha256")):
                if binary.get(key) != row.get(row_key):
                    failures.append(f"native trace runtime receipt {key} differs from result row")
            receipt_stdout = receipt.get("stdout")
            try:
                if not isinstance(receipt_stdout, dict) or _descriptor_bytes(root, receipt_stdout) != _descriptor_bytes(root, stdout):
                    failures.append("native trace receipt stdout differs from CLI JSON stdout")
            except (OSError, ValueError, TypeError):
                failures.append("native trace receipt stdout descriptor is invalid")
    if not isinstance(surfaces.get("source:openapi_json"), str) or not surfaces.get("source:openapi_json", "").strip():
        failures.append("native trace OpenAPI response body missing")
    page_text = surfaces.get("source:page_html", "")
    page_observation = observations.get("page")
    openapi_observation = observations.get("openapi")
    if isinstance(page_observation, dict) and isinstance(openapi_observation, dict):
        spec_pointer = re.search(r"\bspec-url\s*=\s*['\"]([^'\"]+)['\"]", page_text, flags=re.IGNORECASE)
        if spec_pointer is None or urljoin(str(page_observation.get("request_url") or ""), html.unescape(spec_pointer.group(1))) != openapi_observation.get("request_url"):
            failures.append("native trace OpenAPI request URL is not the page HTML spec-url target")
    failures.extend(_assess_native_openapi(case, {"openapi_json": surfaces.get("source:openapi_json", "")}))
    return surfaces, failures

def classify_contract(case: dict[str, Any], surfaces: dict[str, str]) -> str:
    if case.get("contract_status") != "established":
        return "unestablished_contract"
    return "verified_requested_content" if assess_content(case, surfaces)["satisfied"] else "rejected"


def _artifact_surface(root: Path, row: dict[str, Any], name: str) -> str | None:
    descriptor = row.get(name)
    if not isinstance(descriptor, dict):
        return None
    return _descriptor_bytes(root, descriptor).decode("utf-8", errors="strict")


def _case_surfaces(root: Path, row: dict[str, Any], case: dict[str, Any]) -> tuple[dict[str, str], list[str]]:
    surfaces: dict[str, str] = {}
    missing: list[str] = []
    for name in ("stdout", "full_cli_json", "rendered_source", "observed_dom"):
        text = _artifact_surface(root, row, name)
        if text is not None:
            surfaces[{"stdout": "markdown"}.get(name, name)] = text
    cli_json = _artifact_surface(root, row, "full_cli_json")
    if cli_json:
        try:
            payload = json.loads(cli_json)
        except json.JSONDecodeError as exc:
            missing.append(f"full CLI JSON is invalid: {exc}")
            payload = {}
        snapshot = payload.get("snapshot", {}) if isinstance(payload, dict) else {}
        if isinstance(snapshot, dict):
            surfaces["visible_text"] = str(snapshot.get("text") or "")
            if snapshot.get("state") != "Rendered":
                missing.append("snapshot state is not Rendered")
            if snapshot.get("requested_url") != case.get("requested_url"):
                missing.append("snapshot requested URL does not match frozen target")
            observed_final = snapshot.get("final_url")
            if observed_final != row.get("final_url"):
                missing.append("snapshot final URL differs from runtime receipt")
            policy = case.get("final_url_policy", {"kind": "exact_requested_url"})
            if policy.get("kind") == "exact_requested_url" and observed_final != case.get("requested_url"):
                missing.append("final URL violates exact-requested-URL policy")
            elif policy.get("kind") == "allow_exact_urls" and observed_final not in policy.get("values", []):
                missing.append("final URL is not in the contract allowlist")
            if payload.get("markdown") != surfaces.get("markdown", ""):
                missing.append("full CLI JSON Markdown differs from stdout artifact")
            if case.get("evidence_mode") == "rendered_snapshot":
                main_html = snapshot.get("html")
                frames = snapshot.get("frames")
                if not isinstance(main_html, str) or not isinstance(frames, list):
                    missing.append("snapshot lacks main HTML or frame inventory")
                else:
                    documents = [(str(snapshot.get("final_url") or ""), main_html)]
                    for frame in frames:
                        if not isinstance(frame, dict) or not isinstance(frame.get("html"), str) or not isinstance(frame.get("url"), str):
                            missing.append("snapshot contains an invalid frame document")
                            continue
                        documents.append((frame["url"], frame["html"]))
                    disclosure_contract = case.get("disclosure_contract")
                    if disclosure_contract is not None:
                        disclosures = snapshot.get("disclosures")
                        if not isinstance(disclosures, list) or len(disclosures) != len(disclosure_contract):
                            missing.append("snapshot disclosure inventory does not match the panel contract")
                        elif snapshot.get("disclosures_clicked") != len(disclosure_contract):
                            missing.append("snapshot disclosure click count differs from contract")
                        elif payload.get("action_budget") != 11 or payload.get("actions_remaining") != 0:
                            missing.append("case 350 must use exactly eleven acquisition actions")
                        else:
                            markdown = surfaces.get("markdown", "")
                            normalized_markdown = _normal(markdown)
                            previous = -1
                            for index, (want, disclosure) in enumerate(zip(disclosure_contract, disclosures)):
                                if not isinstance(disclosure, dict):
                                    missing.append(f"disclosure {index} is invalid")
                                    continue
                                for key in ("header_id", "panel_id", "heading", "url"):
                                    expected = case.get("requested_url") if key == "url" else want.get(key)
                                    if disclosure.get(key) != expected:
                                        missing.append(f"disclosure {index} {key} differs from contract")
                                for surface in (str(disclosure.get("html") or ""), str(disclosure.get("text") or "")):
                                    if not _has_fact(surface, want.get("body_fact", "")):
                                        missing.append(f"disclosure {index} body fact is absent")
                                heading_fact = _normal(want.get("heading", ""))
                                body_fact = _normal(want.get("body_fact", ""))
                                heading_offset = normalized_markdown.find(heading_fact, previous + 1)
                                body_offset = normalized_markdown.find(body_fact, heading_offset + len(heading_fact)) if heading_offset >= 0 else -1
                                if heading_offset < 0 or body_offset < heading_offset:
                                    missing.append(f"Markdown does not preserve disclosure {index} heading/body order")
                                previous = body_offset + len(body_fact) if body_offset >= 0 else max(previous, heading_offset)
                                html_value = disclosure.get("html")
                                url_value = disclosure.get("url")
                                if isinstance(html_value, str) and isinstance(url_value, str):
                                    documents.append((url_value, html_value))
                    elif snapshot.get("disclosures") not in (None, []):
                        for disclosure in snapshot.get("disclosures", []):
                            if isinstance(disclosure, dict) and isinstance(disclosure.get("html"), str) and isinstance(disclosure.get("url"), str):
                                documents.append((disclosure["url"], disclosure["html"]))
                    expected_bundle = "".join(
                        f"=== document {index} url={url} ===\n{body}\n"
                        for index, (url, body) in enumerate(documents)
                    )
                    # The render-v3 sweep stores the same snapshot bundle
                    # with typed document markers. Reconstruct that exact
                    # representation from the full CLI JSON before accepting
                    # the external bundle artifact.
                    typed_documents = [("main", documents[0])]
                    typed_documents.extend(("frame", item) for item in documents[1:1 + len(frames)])
                    typed_bundle = "".join(
                        f"=== {kind} document url={url} ===\n{body}\n"
                        for kind, (url, body) in typed_documents
                    )
                    if disclosure_contract is not None and isinstance(snapshot.get("disclosures"), list):
                        for index, disclosure in enumerate(snapshot["disclosures"]):
                            if not isinstance(disclosure, dict):
                                continue
                            typed_bundle += (
                                f"=== disclosure {index} url={disclosure.get('url', '')} "
                                f"header_id={disclosure.get('header_id', '')} "
                                f"panel_id={disclosure.get('panel_id', '')} "
                                f"heading={disclosure.get('heading', '')} "
                                "(html field is ordered header then open-panel fragments) ===\n"
                                f"{disclosure.get('html', '')}\n"
                            )
                    single_document_one_bundle = None
                    if not frames and not disclosure_contract:
                        single_document_one_bundle = f"=== document 1 url={documents[0][0]} ===\n{documents[0][1]}\n"
                    for artifact_name in ("rendered_source", "observed_dom"):
                        actual = surfaces.get(artifact_name)
                        accepted_bundles = (expected_bundle, typed_bundle)
                        if single_document_one_bundle is not None:
                            accepted_bundles += (single_document_one_bundle,)
                        if actual is None or actual not in accepted_bundles:
                            missing.append(f"{artifact_name} does not match snapshot HTML/frame/disclosure bundle")
                    surfaces["rendered_html"] = expected_bundle
    if case.get("evidence_mode") == "rendered_snapshot":
        if "rendered_source" not in surfaces or "observed_dom" not in surfaces:
            missing.append("rendered_source/observed_dom provenance")
    elif case.get("evidence_mode") == "http_native_trace":
        trace_surfaces, trace_missing = _validate_native_trace(root, row, case)
        surfaces.update(trace_surfaces)
        missing.extend(trace_missing)
    elif case.get("evidence_mode") == "http_native":
        surfaces["source:openapi_json"] = ""
        source_bodies = row.get("source_bodies", {})
        for key, surface in (("openapi_json", "source:openapi_json"), ("page_html", "source:page_html")):
            value = source_bodies.get(key)
            if isinstance(value, dict):
                try:
                    body = _descriptor_bytes(root, value).decode("utf-8", errors="strict")
                    if not body.strip():
                        missing.append(f"{key} source artifact is empty")
                    surfaces[surface] = body
                except (OSError, UnicodeError, ValueError) as exc:
                    missing.append(f"invalid {key} source artifact: {exc}")
            else:
                missing.append(f"{key} source artifact")
        missing.extend(_validate_native_receipt(root, row, case))
        missing.extend(_assess_native_openapi(case, {"openapi_json": surfaces.get("source:openapi_json", "")}))
    return surfaces, missing


def _validate_results_document(root: Path, contracts: dict[str, Any], results: dict[str, Any]) -> dict[str, Any]:
    result_rows = results.get("cases", {})
    if isinstance(result_rows, list):
        result_rows = {str(row.get("id")): row for row in result_rows}
    contract_by_id = {str(row["id"]): row for row in contracts["cases"]}
    pin = results.get("pin", {})
    if set(result_rows) != set(contract_by_id):
        raise ValueError("actual results must contain exactly the frozen remaining47 IDs")
    statuses: dict[str, int] = {}
    output = []
    runtime_pins: dict[str, dict[str, str]] = {}
    raw_pins = results.get("runtime_pins")
    if raw_pins is not None:
        if isinstance(raw_pins, list):
            pin_items = [(str(item.get("id", "")), item) for item in raw_pins]
        elif isinstance(raw_pins, dict):
            pin_items = [(str(key), value) for key, value in raw_pins.items()]
        else:
            raise ValueError("runtime_pins must be a list or object")
        for pin_id, item in pin_items:
            if not pin_id or pin_id in runtime_pins or not isinstance(item, dict):
                raise ValueError("runtime pin ids must be unique nonempty strings")
            runtime_pins[pin_id] = _validate_runtime_pin(root, item)
    for cid in contracts["original_remaining_ids"]:
        case = contract_by_id[str(cid)]
        row = result_rows[str(cid)]
        status = "unestablished_contract" if case["contract_status"] != "established" else "unavailable"
        reasons: list[str] = []
        content_assessment = "not_assessed"
        if row.get("requested_url") != case["requested_url"]:
            status, reasons = "rejected", ["requested URL differs from frozen target"]
        elif case["contract_status"] == "established":
            if row.get("exit_code") != 0 or row.get("process_timeout"):
                reasons.append("acquisition did not exit successfully")
            if not re.fullmatch(r"[0-9a-f]{64}", str(row.get("binary_sha256", ""))) or not re.fullmatch(r"[0-9a-f]{64}", str(row.get("source_set_sha256", ""))) or not row.get("command"):
                reasons.append("runtime command/binary/source-set provenance missing")
            elif pin and (row.get("binary_sha256") != pin.get("binary_sha256") or row.get("source_set_sha256") != pin.get("source_set_sha256")):
                reasons.append("runtime binary/source-set hashes differ from result pin")
            if runtime_pins:
                row_pin_id = row.get("runtime_pin_id")
                matched = runtime_pins.get(str(row_pin_id)) if row_pin_id is not None else None
                if matched is None:
                    candidates = [item for item in runtime_pins.values()
                                  if item["binary_sha256"] == row.get("binary_sha256")
                                  and item["source_set_sha256"] == row.get("source_set_sha256")]
                    matched = candidates[0] if len(candidates) == 1 else None
                if matched is None or row.get("binary_sha256") != matched["binary_sha256"] or row.get("source_set_sha256") != matched["source_set_sha256"] or row.get("source_archive_sha256") != matched["source_archive_sha256"]:
                    reasons.append("runtime row does not match one byte-verified build/source pin")
            if case.get("evidence_mode") == "rendered_snapshot" and not row.get("full_cli_json"):
                reasons.append("full CLI JSON artifact missing")
            surfaces, artifact_missing = _case_surfaces(root, row, case)
            reasons.extend(artifact_missing)
            if reasons:
                status = "unavailable"
            else:
                status = classify_contract(case, surfaces)
                content_result = assess_content(case, surfaces)
                content_assessment = "satisfied" if content_result["satisfied"] else "failed"
                reasons = content_result["failures"]
                if not content_result["satisfied"]:
                    status = "rejected"
                policy = case.get("final_url_policy", {"kind": "exact_requested_url"})
                final_url = row.get("final_url")
                if final_url is None:
                    status, reasons = "unavailable", reasons + ["observed final URL missing"]
                elif case.get("evidence_mode") != "http_native_trace" and policy.get("kind") == "exact_requested_url" and final_url != case.get("requested_url"):
                    status, reasons = "unavailable", reasons + ["final URL violates exact-requested-URL policy"]
                elif case.get("evidence_mode") != "http_native_trace" and policy.get("kind") == "allow_exact_urls" and final_url not in policy.get("values", []):
                    status, reasons = "unavailable", reasons + ["final URL is not in the contract allowlist"]
        statuses[status] = statuses.get(status, 0) + 1
        output.append({"id": str(cid), "status": status, "reasons": reasons,
                       "content_assessment": content_assessment if case["contract_status"] == "established" else "not_assessed"})
    verified = statuses.get("verified_requested_content", 0)
    return {
        "original_count": contracts["original_count"],
        "original_remaining_count": contracts["original_remaining_count"],
        "cases": output,
        "verified_requested_content": verified,
        "unestablished_contract": statuses.get("unestablished_contract", 0),
        "unavailable": statuses.get("unavailable", 0),
        "rejected": statuses.get("rejected", 0),
        "zero_unresolved_target_met": verified == 47,
    }


def validate(root: Path, contracts_path: Path, results_path: Path) -> dict[str, Any]:
    contracts = _read_json(contracts_path)
    validate_contract_document(root, contracts)
    return _validate_results_document(root, contracts, _read_json(results_path))


def _inline_descriptor(value: str) -> dict[str, Any]:
    raw = value.encode("utf-8")
    return {"inline": value, "bytes": len(raw), "sha256": _sha(raw)}


def _run_controls(root: Path, contracts_path: Path, results_path: Path) -> None:
    contracts = _read_json(contracts_path)
    mutations = []
    missing = json.loads(json.dumps(contracts)); missing["cases"].pop(); mutations.append(("missing ID", missing))
    changed = json.loads(json.dumps(contracts)); changed["cases"][0]["requested_url"] += "/changed"; mutations.append(("URL change", changed))
    corrupt = json.loads(json.dumps(contracts)); corrupt["cases"][0]["frozen_source"]["sha256"] = "0" * 64; mutations.append(("source hash corruption", corrupt))
    corrupt_observation = json.loads(json.dumps(contracts)); next(c for c in corrupt_observation["cases"] if c["id"] == "107")["observation_evidence"]["markdown"]["sha256"] = "0" * 64; mutations.append(("observation hash corruption", corrupt_observation))
    empty = json.loads(json.dumps(contracts)); empty["cases"][0]["contract_status"] = "established"; empty["cases"][0]["required"] = []; mutations.append(("empty contract", empty))
    weakened = json.loads(json.dumps(contracts)); next(c for c in weakened["cases"] if c["id"] == "39")["required"] = []; mutations.append(("unestablished false positive", weakened))
    for label, mutant in mutations:
        try:
            validate_contract_document(root, mutant)
        except (KeyError, ValueError):
            continue
        raise AssertionError(f"control failed to reject {label}")
    case39 = next(c for c in contracts["cases"] if c["id"] == "39")
    title_only = {"markdown": "Timepicker"}
    if classify_contract(case39, title_only) != "rejected":
        raise AssertionError("control failed to reject title/header-only output")
    empty_surface = {"markdown": ""}
    if classify_contract(case39, empty_surface) != "rejected":
        raise AssertionError("control failed to reject empty output")
    base = _read_json(results_path)
    if isinstance(base.get("cases"), list):
        base["cases"] = {str(row["id"]): row for row in base["cases"]}
    absent = json.loads(json.dumps(base))
    absent["cases"].pop("39")
    try:
        _validate_results_document(root, contracts, absent)
    except ValueError:
        pass
    else:
        raise AssertionError("control failed to reject missing actual result ID")
    changed_url = json.loads(json.dumps(base))
    changed_url["cases"]["39"]["requested_url"] += "/wrong"
    report = _validate_results_document(root, contracts, changed_url)
    if next(c for c in report["cases"] if c["id"] == "39")["status"] != "rejected":
        raise AssertionError("control failed to reject changed actual requested URL")

    # Keep the previous independent-snapshot native contract as a regression:
    # it may report selected content, but absent transport final-route evidence
    # must remain unavailable. The trace contract below is independently
    # permitted to close only with the actual fetch observations.
    trace_case = next(c for c in contracts["cases"] if c["id"] == "977")
    if trace_case.get("evidence_mode") == "http_native_trace":
        legacy_contract_path = root / "benchmarks/review/repairs/recovery-wave1/cumulative-render-v3-native/contracts.json"
        legacy_results_path = root / "benchmarks/review/repairs/recovery-wave1/cumulative-render-v3-native/results.json"
        legacy_contracts = _read_json(legacy_contract_path)
        legacy_results = _read_json(legacy_results_path)
        legacy_report = _validate_results_document(root, legacy_contracts, legacy_results)
        legacy_result = next(c for c in legacy_report["cases"] if c["id"] == "977")
        if legacy_result.get("content_assessment") != "satisfied" or legacy_result["status"] != "unavailable" or not any("final URL" in reason for reason in legacy_result["reasons"]):
            raise AssertionError("legacy native-977 missing-final-URL regression was not preserved")

        native = base["cases"].get("977")
        if not isinstance(native, dict) or not native.get("native_cli_json") or not native.get("runtime_receipt"):
            raise AssertionError("native trace 977 control requires its actual CLI JSON and runtime receipt")
        native_report = _validate_results_document(root, contracts, base)
        native_result = next(c for c in native_report["cases"] if c["id"] == "977")
        if native_result.get("content_assessment") != "satisfied" or native_result["status"] != "verified_requested_content":
            raise AssertionError("native trace 977 actual response baseline did not verify requested content")

        def replace_trace_json(row: dict[str, Any], transform) -> None:
            payload_text = _artifact_surface(root, row, "native_cli_json")
            if payload_text is None:
                raise AssertionError("native trace JSON missing in mutation control")
            payload = json.loads(payload_text)
            transform(payload)
            new_stdout = _inline_descriptor(json.dumps(payload, separators=(",", ":")))
            row["native_cli_json"] = new_stdout
            row["stdout"] = new_stdout
            receipt_text = _artifact_surface(root, row, "runtime_receipt")
            if receipt_text is None:
                raise AssertionError("native trace runtime receipt missing in mutation control")
            receipt = json.loads(receipt_text)
            receipt["stdout"] = new_stdout
            row["runtime_receipt"] = _inline_descriptor(json.dumps(receipt, separators=(",", ":")))

        mutants = []
        forged_route = json.loads(json.dumps(base))
        route_row = forged_route["cases"]["977"]
        def mutate_route(payload):
            payload["observations"]["page"]["effective_url"] = "https://evil.example/forged"
            payload["final_url"] = "https://evil.example/forged"
        replace_trace_json(route_row, mutate_route)
        route_row["final_url"] = "https://evil.example/forged"
        mutants.append(("forged observed route", forged_route))

        wrong_selector = json.loads(json.dumps(base))
        selector_row = wrong_selector["cases"]["977"]
        replace_trace_json(selector_row, lambda payload: payload.__setitem__("selector_fragment", "tag/Other/operation/otherOperation"))
        mutants.append(("forged selector fragment", wrong_selector))

        wrong_source = json.loads(json.dumps(base))
        source_row = wrong_source["cases"]["977"]
        replace_trace_json(source_row, lambda payload: payload["observations"]["openapi"].update(body_hex="00", body_bytes=1))
        mutants.append(("response source body mismatch", wrong_source))

        for label, mutant in mutants:
            report = _validate_results_document(root, contracts, mutant)
            result = next(c for c in report["cases"] if c["id"] == "977")
            if result["status"] == "verified_requested_content":
                raise AssertionError(f"native trace control failed to reject {label}")
    else:
        # Legacy http_native results cannot become verified from independent
        # page/spec snapshots alone; effective final-route evidence is absent.
        native = base["cases"].get("977")
        if not isinstance(native, dict) or not native.get("runtime_receipt"):
            raise AssertionError("legacy native 977 control requires the actual native receipt row")
        native_report = _validate_results_document(root, contracts, base)
        native_result = next(c for c in native_report["cases"] if c["id"] == "977")
        if native_result.get("content_assessment") != "satisfied" or native_result["status"] != "unavailable":
            raise AssertionError("native selected-operation content/final-route boundary was not preserved")
        if not any("final URL" in reason for reason in native_result["reasons"]):
            raise AssertionError("native row closed without observed final URL")

        forged_native_url = json.loads(json.dumps(base))
        target_977 = trace_case["requested_url"]
        forged_native_url["cases"]["977"]["final_url"] = target_977
        forged_report = _validate_results_document(root, contracts, forged_native_url)
        forged_result = next(c for c in forged_report["cases"] if c["id"] == "977")
        if forged_result["status"] == "verified_requested_content":
            raise AssertionError("control failed to reject a fabricated native final URL")

        missing_native_source = json.loads(json.dumps(base))
        missing_native_source["cases"]["977"]["source_bodies"].pop("openapi_json")
        source_report = _validate_results_document(root, contracts, missing_native_source)
        source_result = next(c for c in source_report["cases"] if c["id"] == "977")
        if source_result["status"] != "unavailable":
            raise AssertionError("control failed to reject native output missing its OpenAPI source body")

        unrelated_native = json.loads(json.dumps(base))
        row = unrelated_native["cases"]["977"]
        stdout = _artifact_surface(root, row, "stdout") or ""
        changed_stdout = _inline_descriptor(stdout + "\notherOperation")
        row["stdout"] = changed_stdout
        receipt = json.loads(_artifact_surface(root, row, "runtime_receipt") or "{}")
        receipt["stdout"] = changed_stdout
        row["runtime_receipt"] = _inline_descriptor(json.dumps(receipt, separators=(",", ":")))
        unrelated_report = _validate_results_document(root, contracts, unrelated_native)
        unrelated_result = next(c for c in unrelated_report["cases"] if c["id"] == "977")
        if unrelated_result.get("content_assessment") != "failed" or unrelated_result["status"] == "verified_requested_content":
            raise AssertionError("control failed to reject unrelated operation text in native Markdown")

    hud = base["cases"].get("742")
    if not isinstance(hud, dict) or hud.get("runtime_pin_id") != "render-v5":
        raise AssertionError("HUD control requires the pinned render-v5 case742 row")
    hud_mutation = json.loads(json.dumps(base))
    hud = hud_mutation["cases"]["742"]
    payload_text = _artifact_surface(root, hud, "full_cli_json") or ""
    payload = json.loads(payload_text)
    label = "Click Here for FY 2026 IL Documentation"
    if label not in payload.get("markdown", ""):
        raise AssertionError("render-v5 HUD baseline no longer contains the exact label")
    payload["markdown"] = payload["markdown"].replace(label, "", 1)
    hud["stdout"] = _inline_descriptor(payload["markdown"])
    hud["full_cli_json"] = _inline_descriptor(json.dumps(payload, separators=(",", ":")))
    hud_report = _validate_results_document(root, contracts, hud_mutation)
    hud_result = next(c for c in hud_report["cases"] if c["id"] == "742")
    if hud_result.get("content_assessment") != "failed" or hud_result["status"] != "rejected":
        raise AssertionError("control failed to reject render output missing the exact FY2026 action label")

    # Give a title-only candidate complete-shaped provenance. The content
    # checker must reject it on the actual result path, not on parse failure.
    candidate = json.loads(json.dumps(base))
    row = candidate["cases"]["39"]
    target = case39["requested_url"]
    row.update({"requested_url": target, "exit_code": 0, "process_timeout": False,
                "command": ["pinned-webfold", "scrape", target], "final_url": target})
    if base.get("runtime_pins"):
        pin_id, pin = next(iter(base["runtime_pins"].items()))
        checked = _validate_runtime_pin(root, pin)
        row.update({"runtime_pin_id": pin_id, **checked})
    else:
        row.update({"binary_sha256": "a" * 64, "source_set_sha256": "b" * 64})
    markdown, html_doc = "# Timepicker", "<h1>Timepicker</h1>"
    snapshot = {"requested_url": target, "final_url": target, "state": "Rendered", "html": html_doc,
                "text": "Timepicker", "frames": []}
    row["stdout"] = _inline_descriptor(markdown)
    row["full_cli_json"] = _inline_descriptor(json.dumps({"snapshot": snapshot, "markdown": markdown}, separators=(",", ":")))
    bundle = f"=== document 0 url={target} ===\n{html_doc}\n"
    row["rendered_source"] = _inline_descriptor(bundle)
    row["observed_dom"] = _inline_descriptor(bundle)
    report = _validate_results_document(root, contracts, candidate)
    if next(c for c in report["cases"] if c["id"] == "39")["status"] != "rejected":
        raise AssertionError("control failed to reject title-only actual candidate")
    empty_candidate = json.loads(json.dumps(candidate))
    row = empty_candidate["cases"]["39"]
    row["stdout"] = _inline_descriptor("")
    row["full_cli_json"] = _inline_descriptor(json.dumps({"snapshot": {**snapshot, "html": "", "text": ""}, "markdown": ""}, separators=(",", ":")))
    row["rendered_source"] = _inline_descriptor(f"=== document 0 url={target} ===\n\n")
    row["observed_dom"] = _inline_descriptor(f"=== document 0 url={target} ===\n\n")
    report = _validate_results_document(root, contracts, empty_candidate)
    if next(c for c in report["cases"] if c["id"] == "39")["status"] != "rejected":
        raise AssertionError("control failed to reject empty actual candidate output")
    corrupt_artifact = json.loads(json.dumps(candidate))
    corrupt_artifact["cases"]["39"]["stdout"]["sha256"] = "0" * 64
    try:
        _validate_results_document(root, contracts, corrupt_artifact)
    except ValueError:
        pass
    else:
        raise AssertionError("control failed to reject corrupted stdout artifact hash")
    forged = json.loads(json.dumps(candidate))
    forged["cases"]["39"]["rendered_source"] = _inline_descriptor("forged capture")
    report = _validate_results_document(root, contracts, forged)
    if next(c for c in report["cases"] if c["id"] == "39")["status"] != "unavailable":
        raise AssertionError("control failed to reject forged capture bundle")
    blocked = json.loads(json.dumps(candidate))
    blocked["cases"]["39"]["full_cli_json"] = _inline_descriptor(json.dumps(
        {"snapshot": {**snapshot, "state": "Blocked"}, "markdown": markdown}, separators=(",", ":")))
    report = _validate_results_document(root, contracts, blocked)
    if next(c for c in report["cases"] if c["id"] == "39")["status"] != "unavailable":
        raise AssertionError("control failed to reject non-Rendered state")
    print("recovery contract controls: all mutations rejected")


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--contracts", type=Path, required=True)
    parser.add_argument("--results", type=Path, required=True)
    parser.add_argument("--require-zero-unresolved", action="store_true")
    parser.add_argument("--controls", action="store_true")
    args = parser.parse_args(argv)
    root = Path(__file__).resolve().parents[2]
    if args.controls:
        _run_controls(root, args.contracts, args.results)
        return 0
    report = validate(root, args.contracts, args.results)
    print(json.dumps(report, indent=2, sort_keys=True))
    return 1 if args.require_zero_unresolved and not report["zero_unresolved_target_met"] else 0


if __name__ == "__main__":
    try:
        raise SystemExit(main())
    except (OSError, ValueError, KeyError) as exc:
        print(f"recovery validation rejected: {exc}", file=sys.stderr)
        raise SystemExit(2)
