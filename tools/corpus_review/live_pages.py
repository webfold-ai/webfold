#!/usr/bin/env python3
"""Capture static public pages and paired converter bytes from a pinned CSV.

Historical truth/lie labels are retained as source material, not current gold.
HTTP workers use validated, pinned public addresses and no environment proxies.
Each worker has an external wall-clock deadline, including DNS and redirects.
"""

from __future__ import annotations

import argparse
from collections import Counter
from concurrent.futures import ThreadPoolExecutor, as_completed
import csv
from datetime import datetime, timezone
import difflib
import hashlib
import http.client
import io
import ipaddress
import json
import os
from pathlib import Path, PurePosixPath
import re
import shutil
import socket
import ssl
import subprocess
import sys
import tempfile
import time
from urllib.parse import quote, urljoin, urlsplit, urlunsplit


SCHEMA = 1
FIELDS = ("id", "url", "truth_text", "lie_text", "error")
ARMS = ("webfold", "html-extractor")
OUTPUT_LIMIT = 64 * 1024 * 1024
STDERR_LIMIT = 8 * 1024 * 1024
HTML_TYPES = {"text/html", "application/xhtml+xml"}
PAGE_STATUSES = {"converted", "conversion_error", "blocked", "http_error",
                 "unsupported_static_track", "fetch_error", "timeout", "limit",
                 "decode_error", "runner_error", "pending"}
DEFAULT_ADAPTER = Path("/tmp/webfold-corpus-final-adapter")
ROOT = Path(__file__).resolve().parents[2]


class CaptureError(RuntimeError):
    pass


class Blocked(CaptureError):
    pass


def utc() -> str:
    return datetime.now(timezone.utc).isoformat()


def digest(data: bytes) -> str:
    return hashlib.sha256(data).hexdigest()


def json_bytes(value: object) -> bytes:
    return (json.dumps(value, ensure_ascii=False, sort_keys=True, indent=2) + "\n").encode("utf-8")


def save_json(path: Path, value: object) -> None:
    temporary = path.with_name(path.name + ".tmp")
    temporary.write_bytes(json_bytes(value))
    temporary.replace(path)


def artifact(root: Path, path: Path) -> dict:
    data = path.read_bytes()
    return {"path": path.relative_to(root).as_posix(), "bytes": len(data), "sha256": digest(data)}


def read_artifact(root: Path, value: dict) -> bytes:
    if not isinstance(value, dict):
        raise CaptureError("missing artifact descriptor")
    relative = value.get("path")
    if not isinstance(relative, str) or not relative or "\\" in relative:
        raise CaptureError("invalid relative artifact path")
    pure = PurePosixPath(relative)
    if pure.is_absolute() or any(part in {".", ".."} for part in pure.parts):
        raise CaptureError("artifact path escapes snapshot")
    path = (root / relative).resolve()
    if not path.is_relative_to(root.resolve()) or not path.is_file():
        raise CaptureError("missing or escaping artifact")
    data = path.read_bytes()
    if type(value.get("bytes")) is not int or value["bytes"] != len(data) or value.get("sha256") != digest(data):
        raise CaptureError(f"artifact integrity failure: {relative}")
    return data


def csv_rows(data: bytes) -> list[dict]:
    reader = csv.DictReader(io.StringIO(data.decode("utf-8-sig"), newline=""))
    if reader.fieldnames != list(FIELDS):
        raise CaptureError(f"CSV fields must be {','.join(FIELDS)}")
    rows = list(reader)
    ids = set()
    for row in rows:
        if set(row) != set(FIELDS) or any(not isinstance(row[key], str) for key in FIELDS):
            raise CaptureError("CSV row has missing or extra fields")
        identity = row["id"]
        if not re.fullmatch(r"[A-Za-z0-9][A-Za-z0-9._-]{0,79}", identity) or identity in ids:
            raise CaptureError(f"unsafe or duplicate CSV id: {identity!r}")
        ids.add(identity)
    if not rows:
        raise CaptureError("CSV contains no rows")
    return rows


def checked_url(url: str) -> tuple[str, str, int]:
    if not isinstance(url, str) or any(ord(c) <= 32 or ord(c) == 127 for c in url):
        raise Blocked("URL contains whitespace or control bytes")
    try:
        parsed = urlsplit(url)
        host = parsed.hostname
        port = parsed.port or (443 if parsed.scheme == "https" else 80)
    except ValueError as error:
        raise Blocked(f"invalid URL: {error}") from error
    if parsed.scheme not in {"http", "https"} or not host or parsed.username is not None or parsed.password is not None:
        raise Blocked("only credential-free HTTP(S) URLs are accepted")
    host = host.rstrip(".").encode("idna").decode("ascii").lower()
    if not 1 <= port <= 65535 or host == "localhost" or host.endswith((".localhost", ".local", ".internal")):
        raise Blocked("non-public host or invalid port")
    if host == "api.firecrawl.dev":
        raise Blocked("external extraction API is outside this capture track")
    try:
        address = ipaddress.ip_address(host)
    except ValueError:
        if "." not in host:
            raise Blocked("single-label hosts are outside public capture")
    else:
        public_address(str(address))
    return parsed.scheme, host, port


def public_address(address: str) -> None:
    ip = ipaddress.ip_address(address)
    mapped = getattr(ip, "ipv4_mapped", None)
    if not ip.is_global or (mapped is not None and not mapped.is_global):
        raise Blocked(f"non-public resolved address: {address}")


def resolved_addresses(host: str, port: int, resolver=socket.getaddrinfo) -> list[tuple]:
    answers = resolver(host, port, type=socket.SOCK_STREAM)
    if not answers:
        raise CaptureError("DNS returned no addresses")
    for family, _, _, _, endpoint in answers:
        if family not in {socket.AF_INET, socket.AF_INET6}:
            raise Blocked("unsupported address family")
        public_address(endpoint[0])
    return answers


def remaining(deadline: float) -> float:
    value = deadline - time.monotonic()
    if value <= 0:
        raise TimeoutError("HTTP acquisition deadline")
    return value


def html_media(content_type: str, encoding: str, body: bytes) -> bool:
    binary = body.startswith((b"%PDF-", b"\x89PNG\r\n", b"\xff\xd8\xff", b"GIF87a", b"GIF89a", b"PK\x03\x04"))
    binary = binary or (body.startswith(b"RIFF") and body[8:12] == b"WEBP")
    return content_type.split(";", 1)[0].strip().lower() in HTML_TYPES and encoding in {"", "identity"} and not binary


def fetch_worker(url: str, folder: Path, seconds: float, byte_limit: int, redirects: int) -> None:
    """Real HTTP implementation; the parent process enforces its hard deadline."""
    deadline = time.monotonic() + seconds
    receipt = {"status": "fetch_error", "requested_url": url, "final_url": url,
               "started_utc": utc(), "ended_utc": None, "hops": [], "body_complete": False}
    body_path = folder / "source.body"
    body_path.write_bytes(b"")
    current = url
    connection = None
    try:
        for hop in range(redirects + 1):
            receipt["attempted_url"] = current
            scheme, host, port = checked_url(current)
            answers = resolved_addresses(host, port)
            chosen = next((answer for answer in answers if answer[0] == socket.AF_INET), answers[0])
            family, _, _, _, endpoint = chosen
            timeout = remaining(deadline)
            sock = socket.socket(family, socket.SOCK_STREAM)
            try:
                sock.settimeout(timeout)
                sock.connect(endpoint)
                if scheme == "https":
                    sock = ssl.create_default_context().wrap_socket(sock, server_hostname=host)
                connection = http.client.HTTPConnection(host, port, timeout=remaining(deadline))
                # Assign the connected socket so http.client cannot resolve the
                # host again. TLS keeps the original host for certificate checks.
                connection.sock = sock
            except BaseException:
                sock.close()
                raise
            parsed = urlsplit(current)
            target = urlunsplit(("", "", quote(parsed.path or "/", safe="/%:@!$&'()*+,;=-._~"),
                                quote(parsed.query, safe="/%?:@!$&'()*+,;=-._~"), ""))
            connection.request("GET", target, headers={
                "User-Agent": "webfold-public-dataset-capture/1",
                "Accept": "text/html,application/xhtml+xml",
                "Accept-Encoding": "identity", "Connection": "close",
            })
            response = connection.getresponse()
            content_type = response.getheader("Content-Type", "")
            encoding = response.getheader("Content-Encoding", "identity").lower()
            receipt.update(final_url=current, http_status=response.status,
                           content_type=content_type, content_encoding=encoding)
            receipt["hops"].append({"url": current, "status": response.status,
                                    "resolved_addresses": [a[4][0] for a in answers],
                                    "connected_address": endpoint[0],
                                    "request_target": target,
                                    "location": response.getheader("Location")})
            save_json(folder / "http.json", receipt)
            location = response.getheader("Location")
            if response.status in {301, 302, 303, 307, 308} and location:
                if hop == redirects:
                    raise CaptureError("redirect limit reached")
                current = urljoin(current, location)
                checked_url(current)
                connection.close()
                connection = None
                continue
            size = 0
            with body_path.open("wb") as output:
                while True:
                    remaining(deadline)
                    chunk = response.read1(min(65536, byte_limit + 1 - size))
                    if not chunk:
                        if response.length is not None and response.length > 0:
                            raise http.client.IncompleteRead(b"", response.length)
                        break
                    allowed = min(len(chunk), byte_limit - size)
                    output.write(chunk[:allowed])
                    size += len(chunk)
                    if size > byte_limit:
                        raise OverflowError("response body byte limit")
            receipt["body_complete"] = True
            if not 200 <= response.status < 300:
                receipt["status"] = "http_error"
            elif not html_media(content_type, encoding, body_path.read_bytes()[:32]):
                receipt["status"] = "unsupported_static_track"
            else:
                receipt["status"] = "ok"
            break
    except Blocked as error:
        receipt.update(status="blocked", error=str(error))
    except (TimeoutError, socket.timeout) as error:
        receipt.update(status="timeout", error=str(error))
    except OverflowError as error:
        receipt.update(status="limit", error=str(error))
    except Exception as error:
        receipt.update(status="fetch_error", error=f"{type(error).__name__}: {error}")
    finally:
        if connection is not None:
            connection.close()
        receipt["ended_utc"] = utc()
        save_json(folder / "http.json", receipt)


def decode_html(body: bytes, content_type: str) -> tuple[bytes, dict]:
    encoding = "utf-8"
    authority = "default-utf8"
    if body.startswith(b"\xef\xbb\xbf"):
        encoding, authority = "utf-8-sig", "bom"
    elif body.startswith((b"\xff\xfe", b"\xfe\xff")):
        encoding, authority = "utf-16", "bom"
    else:
        match = re.search(r"charset\s*=\s*[\"']?([^\s;\"']+)", content_type, re.I)
        if match:
            encoding, authority = match[1], "http-charset"
        else:
            match = re.search(br"<meta\b[^>]*charset\s*=\s*[\"']?([^\s;\"'>/]+)", body[:4096], re.I)
            if match:
                encoding, authority = match[1].decode("ascii"), "bounded-meta-charset"
    had_errors = False
    try:
        text = body.decode(encoding)
    except UnicodeDecodeError:
        had_errors = True
        text = body.decode(encoding, errors="replace")
    return text.encode("utf-8"), {"encoding": encoding, "authority": authority,
                                 "decode_errors_replaced": had_errors,
                                 "replacement_character_count": text.count("\ufffd")}


def run_arm(adapter: Path, tool: str, html: Path, base: str, folder: Path, root: Path, seconds: float) -> dict:
    stdout, stderr = folder / f"{tool}.md", folder / f"{tool}.stderr"
    started = utc()
    limited, timed_out = False, False
    with stdout.open("wb") as output, stderr.open("wb") as errors:
        try:
            process = subprocess.Popen([str(adapter), tool, str(html), base], stdout=output, stderr=errors)
            deadline = time.monotonic() + seconds
            while process.poll() is None:
                limited = stdout.stat().st_size > OUTPUT_LIMIT or stderr.stat().st_size > STDERR_LIMIT
                timed_out = time.monotonic() >= deadline
                if limited or timed_out:
                    process.kill()
                    break
                time.sleep(0.02)
            code = process.wait()
            state = "timeout" if timed_out else "output_limit" if limited else "ok" if code == 0 else "error"
        except OSError as error:
            errors.write(str(error).encode("utf-8"))
            code, state = None, "launch_error"
    for path, cap in ((stdout, OUTPUT_LIMIT), (stderr, STDERR_LIMIT)):
        if path.stat().st_size > cap:
            with path.open("r+b") as stream:
                stream.truncate(cap)
            limited, state = True, "output_limit"
    data = stdout.read_bytes()
    return {"status": state, "exit_code": code, "complete": state == "ok",
            "timed_out": timed_out, "output_limited": limited,
            "started_utc": started, "ended_utc": utc(), "base_url": base,
            "output": artifact(root, stdout), "stderr": artifact(root, stderr),
            "successful_empty_unscored": state == "ok" and not data}


def full_diff(left: bytes, right: bytes) -> bytes:
    chunks = []
    for line in difflib.diff_bytes(difflib.unified_diff,
                   left.splitlines(keepends=True), right.splitlines(keepends=True),
                   fromfile=b"webfold.md", tofile=b"html-extractor.md"):
        chunks.append(line)
        if not line.endswith(b"\n"):
            chunks.append(b"\n\\ No newline at end of file\n")
    return b"".join(chunks)


def acquire_page(row: dict, root: Path, adapter: Path, options: dict) -> dict:
    folder = root / f"page-{row['id']}"
    receipt = {"id": row["id"], "url": row["url"], "status": "runner_error",
               "labels": artifact(root, folder / "labels.json"), "started_utc": utc()}
    try:
        command = [sys.executable, str(root / "capture-script.py"), "_fetch", row["url"], str(folder),
                   str(options["request_seconds"]), str(options["byte_limit"]), str(options["redirect_limit"])]
        worker_stderr = folder / "fetch.stderr"
        with worker_stderr.open("wb") as errors:
            try:
                worker = subprocess.run(command, stdout=subprocess.DEVNULL, stderr=errors,
                                        timeout=options["request_seconds"], check=False)
                timed_out = False
            except subprocess.TimeoutExpired:
                worker, timed_out = None, True
        http_path = folder / "http.json"
        http = json.loads(http_path.read_text()) if http_path.exists() else {
            "requested_url": row["url"], "final_url": row["url"], "hops": [],
            "started_utc": receipt["started_utc"], "body_complete": False}
        if timed_out:
            http.update(status="timeout", error="external HTTP worker deadline", ended_utc=utc())
        elif worker.returncode != 0:
            http.update(status="fetch_error", error=f"HTTP worker exit {worker.returncode}", ended_utc=utc())
        save_json(http_path, http)
        receipt.update(status=http["status"], http=http, http_receipt=artifact(root, http_path),
                       fetch_stderr=artifact(root, worker_stderr))
        body_path = folder / "source.body"
        if body_path.exists():
            receipt["body"] = artifact(root, body_path)
        if http["status"] == "ok":
            try:
                decoded, encoding = decode_html(body_path.read_bytes(), http["content_type"])
            except (LookupError, UnicodeError) as error:
                receipt.update(status="decode_error", error=str(error))
            else:
                html = folder / "input.html"
                html.write_bytes(decoded)
                receipt.update(input=artifact(root, html), decoding=encoding)
                receipt["arms"] = {tool: run_arm(adapter, tool, html, http["final_url"], folder,
                                                root, options["conversion_seconds"]) for tool in ARMS}
                outputs = [read_artifact(root, receipt["arms"][tool]["output"]) for tool in ARMS]
                difference = folder / "outputs.diff"
                difference.write_bytes(full_diff(*outputs))
                receipt.update(diff=artifact(root, difference),
                               status="converted" if all(a["status"] == "ok" for a in receipt["arms"].values()) else "conversion_error")
    except Exception as error:
        receipt.update(status="runner_error", error=f"{type(error).__name__}: {error}")
    receipt["ended_utc"] = utc()
    return receipt


def summary(cases: list[dict]) -> dict:
    return {"denominator": len(cases), "statuses": dict(sorted(Counter(c["status"] for c in cases).items()))}


def capture(args) -> dict:
    source = args.csv.resolve()
    data = source.read_bytes()
    rows = csv_rows(data)
    metadata_path = source.with_name("metadata.json")
    metadata = json.loads(metadata_path.read_text()) if metadata_path.is_file() else {}
    pin = args.pin or metadata.get("sha")
    if not isinstance(pin, str) or not re.fullmatch(r"[0-9a-f]{40}", pin):
        raise CaptureError("a 40-character source revision pin is required")
    if metadata.get("sha") and metadata["sha"] != pin:
        raise CaptureError("source pin conflicts with metadata")
    if args.ids is not None:
        chosen = args.ids.split(",")
        if len(set(chosen)) != len(chosen) or not set(chosen).issubset({row["id"] for row in rows}):
            raise CaptureError("ids must be unique existing CSV ids")
        selected = [row for row in rows if row["id"] in set(chosen)]
        selection = {"kind": "ids", "value": chosen}
    elif args.first is not None:
        if not 1 <= args.first <= len(rows):
            raise CaptureError("first must be within CSV row count")
        selected, selection = rows[:args.first], {"kind": "first", "value": args.first}
    else:
        selected, selection = rows, {"kind": "all"}
    output = args.output.resolve()
    if output.exists() and (not output.is_dir() or any(output.iterdir())):
        raise CaptureError("output must be absent or an empty directory")
    if not args.adapter.is_file():
        raise CaptureError("adapter binary is missing")
    if not 1 <= args.workers <= 8:
        raise CaptureError("workers must be between 1 and 8")
    output.mkdir(parents=True, exist_ok=True)
    (output / "source.csv").write_bytes(data)
    (output / "upstream-metadata.json").write_bytes(json_bytes(metadata))
    (output / "capture-script.py").write_bytes(Path(__file__).read_bytes())
    adapter = output / "adapter.bin"
    shutil.copyfile(args.adapter, adapter)
    adapter.chmod(0o755)
    options = {"workers": args.workers, "request_seconds": 30, "byte_limit": 8 * 1024 * 1024,
               "redirect_limit": 5, "conversion_seconds": 15,
               "output_byte_limit": OUTPUT_LIMIT, "stderr_byte_limit": STDERR_LIMIT,
               "static_only": True, "accept_encoding": "identity", "retries": 0,
               "address_selection": "first IPv4 if present, otherwise first IPv6; no failover",
               "html_types": sorted(HTML_TYPES), "adapter_options": "url=final_url;include_metadata=false;remaining defaults"}
    cases = []
    for row in selected:
        folder = output / f"page-{row['id']}"
        folder.mkdir()
        (folder / "labels.json").write_bytes(json_bytes(row))
        cases.append({"id": row["id"], "url": row["url"], "status": "pending",
                      "labels": artifact(output, folder / "labels.json")})
    manifest = {"schema": SCHEMA, "track": "static-http-html", "complete": False,
                "started_utc": utc(), "ended_utc": None, "selection": selection,
                "source_rows": len(rows), "selected_ids": [row["id"] for row in selected],
                "source_pin": pin, "source": artifact(output, output / "source.csv"),
                "upstream_metadata": artifact(output, output / "upstream-metadata.json"),
                "script": artifact(output, output / "capture-script.py"),
                "adapter": artifact(output, adapter), "options": options,
                "historical_labels": "dated upstream truth_text/lie_text/error; not current gold",
                "quality_scoring": "unscored; acquisition/conversion status is not extraction quality",
                "cases": cases, "summary": summary(cases)}
    identity = ROOT / "benchmarks/review/corpus/final/manifest.json"
    if identity.is_file():
        frozen = json.loads(identity.read_text())
        if frozen.get("adapter", {}).get("sha256") == manifest["adapter"]["sha256"]:
            (output / "converter-identity.json").write_bytes(json_bytes({key: frozen.get(key) for key in ("adapter", "identities")}))
            manifest["converter_identity"] = artifact(output, output / "converter-identity.json")
    save_json(output / "manifest.json", manifest)
    index = {row["id"]: i for i, row in enumerate(selected)}
    with ThreadPoolExecutor(max_workers=args.workers) as pool:
        futures = {pool.submit(acquire_page, row, output, adapter, options): row for row in selected}
        for future in as_completed(futures):
            result = future.result()
            cases[index[result["id"]]] = result
            manifest["summary"] = summary(cases)
            save_json(output / "manifest.json", manifest)
            print(json.dumps({"id": result["id"], "status": result["status"]}), flush=True)
    manifest.update(complete=True, ended_utc=utc())
    save_json(output / "manifest.json", manifest)
    verify(output)
    return manifest["summary"]


def resume(args) -> dict:
    root = args.output.resolve()
    manifest = json.loads((root / "manifest.json").read_text())
    if manifest.get("complete") is not False:
        raise CaptureError("resume requires an incomplete snapshot")
    verify(root, allow_incomplete=True)
    options = manifest["options"]
    for key in ("workers", "redirect_limit", "conversion_seconds"):
        if key not in options:
            raise CaptureError("frozen capture options missing")
    if not 1 <= options["workers"] <= 8:
        raise CaptureError("invalid frozen worker count")
    rows = {row["id"]: row for row in csv_rows(read_artifact(root, manifest["source"]))}
    pending = [case["id"] for case in manifest["cases"] if case["status"] == "pending"]
    if not pending:
        raise CaptureError("incomplete snapshot has no pending rows")
    history = manifest.setdefault("continuations", [])
    number = len(history) + 1
    while (root / "interrupted" / f"phase-{number}").exists() or (root / "continuations" / f"phase-{number}.py").exists():
        number += 1
    script = root / "continuations" / f"phase-{number}.py"
    script.parent.mkdir(exist_ok=True)
    script.write_bytes(Path(__file__).read_bytes())
    phase = {"phase": number, "started_utc": utc(), "ended_utc": None,
             "pending_ids": pending, "script": artifact(root, script),
             "worker_script": manifest["script"], "adapter": manifest["adapter"],
             "options_sha256": digest(json_bytes(options)), "archived": [],
             "completed_cases_sha256": {case["id"]: digest(json_bytes(case))
                                        for case in manifest["cases"] if case["status"] != "pending"}}
    # Every interrupted file is moved before the original worker can overwrite it.
    for identity in pending:
        folder = root / f"page-{identity}"
        for path in sorted(folder.iterdir()):
            if path.name == "labels.json":
                continue
            if path.is_symlink() or not path.is_file():
                raise CaptureError("pending artifacts must be regular files")
            target = root / "interrupted" / f"phase-{number}" / identity / path.name
            target.parent.mkdir(parents=True, exist_ok=True)
            if target.exists():
                raise CaptureError("interrupted archive would overwrite an artifact")
            path.rename(target)
            phase["archived"].append(artifact(root, target))
    history.append(phase)
    save_json(root / "manifest.json", manifest)
    indices = {case["id"]: i for i, case in enumerate(manifest["cases"])}
    adapter = root / manifest["adapter"]["path"]
    with ThreadPoolExecutor(max_workers=options["workers"]) as pool:
        futures = [pool.submit(acquire_page, rows[identity], root, adapter, options) for identity in pending]
        for future in as_completed(futures):
            result = future.result()
            manifest["cases"][indices[result["id"]]] = result
            manifest["summary"] = summary(manifest["cases"])
            save_json(root / "manifest.json", manifest)
            print(json.dumps({"id": result["id"], "status": result["status"]}), flush=True)
    phase["ended_utc"] = utc()
    manifest.update(complete=True, ended_utc=phase["ended_utc"])
    save_json(root / "manifest.json", manifest)
    verify(root)
    return manifest["summary"]


def verify(root: Path, allow_incomplete: bool = False) -> dict:
    manifest = json.loads((root / "manifest.json").read_text())
    if manifest.get("schema") != SCHEMA or manifest.get("track") != "static-http-html" or (manifest.get("complete") is not True and not (allow_incomplete and manifest.get("complete") is False)):
        raise CaptureError("snapshot must be a complete schema-1 static capture")
    rows = csv_rows(read_artifact(root, manifest["source"]))
    if not isinstance(manifest.get("source_pin"), str) or not re.fullmatch(r"[0-9a-f]{40}", manifest["source_pin"]):
        raise CaptureError("invalid source revision pin")
    options = manifest["options"]
    if options.get("request_seconds") != 30 or options.get("byte_limit") != 8 * 1024 * 1024 or options.get("retries") != 0:
        raise CaptureError("capture bounds changed")
    labels = {row["id"]: row for row in rows}
    if len(rows) != manifest["source_rows"]:
        raise CaptureError("CSV denominator mismatch")
    ids = manifest["selected_ids"]
    if not ids or len(ids) != len(set(ids)) or [case["id"] for case in manifest["cases"]] != ids:
        raise CaptureError("selected id coverage mismatch")
    selection = manifest["selection"]
    if selection["kind"] == "all":
        expected = list(labels)
    elif selection["kind"] == "first":
        expected = list(labels)[:selection["value"]]
    elif selection["kind"] == "ids":
        expected = [identity for identity in labels if identity in selection["value"]]
    else:
        raise CaptureError("unknown selection")
    if ids != expected:
        raise CaptureError("selection changed or failed rows excluded")
    upstream = json.loads(read_artifact(root, manifest["upstream_metadata"]))
    if upstream.get("sha") and upstream["sha"] != manifest["source_pin"]:
        raise CaptureError("upstream revision mismatch")
    for name in ("script", "adapter", "converter_identity"):
        if name in manifest:
            read_artifact(root, manifest[name])
    if manifest["summary"] != summary(manifest["cases"]):
        raise CaptureError("status denominator mismatch")
    case_map = {case["id"]: case for case in manifest["cases"]}
    previous_phase = 0
    for phase in manifest.get("continuations", []):
        if type(phase["phase"]) is not int or phase["phase"] <= previous_phase:
            raise CaptureError("continuation phase order changed")
        previous_phase = phase["phase"]
        if phase["worker_script"] != manifest["script"] or phase["adapter"] != manifest["adapter"] or phase["options_sha256"] != digest(json_bytes(options)):
            raise CaptureError("continuation replaced frozen worker, adapter or options")
        read_artifact(root, phase["script"])
        for value in phase["archived"]:
            read_artifact(root, value)
        retained = phase["completed_cases_sha256"]
        phase_ids = phase["pending_ids"]
        if len(phase_ids) != len(set(phase_ids)) or set(phase_ids) & set(retained) or set(phase_ids) | set(retained) != set(ids):
            raise CaptureError("continuation denominator changed")
        for identity, expected_hash in retained.items():
            if case_map[identity]["status"] == "pending" or digest(json_bytes(case_map[identity])) != expected_hash:
                raise CaptureError("completed case changed during continuation")
    for case in manifest["cases"]:
        allowed = PAGE_STATUSES if allow_incomplete and manifest["complete"] is False else PAGE_STATUSES - {"pending"}
        if case["status"] not in allowed or case["id"] not in labels:
            raise CaptureError("invalid page outcome")
        if case["url"] != labels[case["id"]]["url"] or json.loads(read_artifact(root, case["labels"])) != labels[case["id"]]:
            raise CaptureError("historical CSV row changed")
        if case["status"] == "pending":
            continue
        for name in ("body", "http_receipt", "fetch_stderr"):
            if name in case:
                read_artifact(root, case[name])
        if "http_receipt" in case and json.loads(read_artifact(root, case["http_receipt"])) != case["http"]:
            raise CaptureError("HTTP receipt mismatch")
        if "http" in case:
            http = case["http"]
            for hop in http.get("hops", []):
                checked_url(hop["url"])
                for address in hop["resolved_addresses"]:
                    public_address(address)
                if hop["connected_address"] not in hop["resolved_addresses"]:
                    raise CaptureError("connected peer was not in validated DNS answers")
            if case["status"] not in {"converted", "conversion_error", "decode_error", "runner_error"} and case["status"] != http["status"]:
                raise CaptureError("HTTP failure masked")
        if "arms" in case:
            http = case["http"]
            if http["status"] != "ok" or not http["body_complete"] or not http.get("hops") or not 200 <= http["http_status"] < 300:
                raise CaptureError("conversion requires a complete successful HTML response")
            if not html_media(http["content_type"], http.get("content_encoding"), read_artifact(root, case["body"])[:32]):
                raise CaptureError("non-HTML was converted")
            decoded, encoding = decode_html(read_artifact(root, case["body"]), http["content_type"])
            if read_artifact(root, case["input"]) != decoded or case["decoding"] != encoding:
                raise CaptureError("decoded input mismatch")
            if set(case["arms"]) != set(ARMS):
                raise CaptureError("paired arm missing")
            outputs = []
            for tool in ARMS:
                arm = case["arms"][tool]
                data = read_artifact(root, arm["output"])
                read_artifact(root, arm["stderr"])
                if arm["status"] not in {"ok", "error", "timeout", "launch_error", "output_limit"}:
                    raise CaptureError("unknown converter outcome")
                expected_ok = type(arm["exit_code"]) is int and arm["exit_code"] == 0 and not arm["output_limited"] and not arm["timed_out"]
                if (arm["status"] == "ok") != expected_ok or arm["complete"] != expected_ok:
                    raise CaptureError("converter failure masked")
                if arm["successful_empty_unscored"] != (expected_ok and not data) or arm["base_url"] != http["final_url"]:
                    raise CaptureError("converter options or empty-output status mismatch")
                outputs.append(data)
            expected_status = "converted" if all(a["status"] == "ok" for a in case["arms"].values()) else "conversion_error"
            if case["status"] != expected_status or read_artifact(root, case["diff"]) != full_diff(*outputs):
                raise CaptureError("paired status or complete output diff mismatch")
        elif case["status"] in {"converted", "conversion_error"}:
            raise CaptureError("converted page has no paired outputs")
        elif case["status"] == "decode_error":
            try:
                decode_html(read_artifact(root, case["body"]), case["http"]["content_type"])
            except (LookupError, UnicodeError):
                pass
            else:
                raise CaptureError("decode failure masked")
    return {"verified": True, **manifest["summary"]}


def self_test_http(root: Path) -> int:
    """Unit transport fixtures exercise the real acquisition state machine."""
    requests = []
    responses = []
    unsafe_dns = False
    original_socket = socket.socket
    original_connection = http.client.HTTPConnection
    original_addresses = resolved_addresses

    class UnitSocket:
        def __init__(self, *args):
            pass

        def settimeout(self, value):
            assert value > 0

        def connect(self, endpoint):
            assert endpoint[0] == "93.184.216.34"

        def close(self):
            pass

    class UnitResponse:
        def __init__(self, status=200, body=b"<p>Unit</p>", headers=None, incomplete=False):
            self.status, self.body = status, body
            self.headers = headers or {"Content-Type": "text/html"}
            self.length = len(body) + int(incomplete)

        def getheader(self, key, default=None):
            return self.headers.get(key, default)

        def read1(self, count):
            data, self.body = self.body[:count], self.body[count:]
            self.length -= len(data)
            return data

    class UnitConnection:
        def __init__(self, *args, **kwargs):
            self.sock = None

        def request(self, method, target, headers):
            assert method == "GET" and "Authorization" not in headers
            requests.append(target)

        def getresponse(self):
            self.sock = None  # HTTPConnection can close its socket here.
            return responses.pop(0)

        def close(self):
            self.sock = None

    def resolver(host, port, **kwargs):
        address = "127.0.0.1" if unsafe_dns else "93.184.216.34"
        return [(socket.AF_INET, socket.SOCK_STREAM, 6, "", (address, port))]

    controls = 0
    try:
        socket.socket = UnitSocket
        http.client.HTTPConnection = UnitConnection
        globals()["resolved_addresses"] = lambda host, port: original_addresses(host, port, resolver)
        fixtures = [
            ("ok", UnitResponse(), 1024, "http://example.com/café"),
            ("http_error", UnitResponse(status=403), 1024, "http://example.com/"),
            ("unsupported_static_track", UnitResponse(headers={"Content-Type": "application/pdf"}), 1024, "http://example.com/"),
            ("unsupported_static_track", UnitResponse(body=b"%PDF-1.7", headers={"Content-Type": "text/html"}), 1024, "http://example.com/"),
            ("limit", UnitResponse(body=b"12345"), 4, "http://example.com/"),
            ("fetch_error", UnitResponse(body=b"short", incomplete=True), 1024, "http://example.com/"),
            ("blocked", UnitResponse(status=302, headers={"Location": "http://127.0.0.1/"}), 1024, "http://example.com/"),
        ]
        for i, (state, response, limit, url) in enumerate(fixtures):
            folder = root / f"http-unit-{i}"
            folder.mkdir()
            responses[:] = [response]
            fetch_worker(url, folder, 1, limit, 2)
            receipt = json.loads((folder / "http.json").read_text())
            assert receipt["status"] == state, receipt
            assert (folder / "source.body").stat().st_size <= limit
            controls += 1
        assert requests[0] == "/caf%C3%A9"
        unsafe_dns = True
        folder = root / "http-unit-private-dns"
        folder.mkdir()
        count = len(requests)
        fetch_worker("http://example.com/", folder, 1, 1024, 2)
        assert json.loads((folder / "http.json").read_text())["status"] == "blocked"
        assert len(requests) == count
        controls += 1
    finally:
        socket.socket = original_socket
        http.client.HTTPConnection = original_connection
        globals()["resolved_addresses"] = original_addresses
    return controls


def self_test_snapshot(root: Path) -> int:
    """Synthetic offline receipt, real converters, finite verifier mutations."""
    rows = [{"id": "1", "url": "https://example.com/", "truth_text": "historical unit",
             "lie_text": "old navigation", "error": ""},
            {"id": "2", "url": "http://127.0.0.1/", "truth_text": "dated label",
             "lie_text": "", "error": "historical error"}]
    csv_text = io.StringIO(newline="")
    writer = csv.DictWriter(csv_text, fieldnames=FIELDS)
    writer.writeheader()
    writer.writerows(rows)
    (root / "source.csv").write_bytes(csv_text.getvalue().encode())
    (root / "metadata.json").write_bytes(json_bytes({"sha": "0" * 40}))
    (root / "script.py").write_bytes(Path(__file__).read_bytes())
    shutil.copyfile(DEFAULT_ADAPTER, root / "adapter.bin")
    cases = []
    for row in rows:
        folder = root / f"page-{row['id']}"
        folder.mkdir()
        (folder / "labels.json").write_bytes(json_bytes(row))
        cases.append({"id": row["id"], "url": row["url"], "status": "blocked",
                      "labels": artifact(root, folder / "labels.json")})
    folder = root / "page-1"
    body = b"<h1>Unit</h1><p><a href='/path'>Link</a></p>"
    (folder / "source.body").write_bytes(body)
    decoded, encoding = decode_html(body, "text/html")
    (folder / "input.html").write_bytes(decoded)
    http = {"status": "ok", "body_complete": True, "http_status": 200,
            "content_type": "text/html", "content_encoding": "identity",
            "final_url": rows[0]["url"], "hops": [{"url": rows[0]["url"],
            "resolved_addresses": ["93.184.216.34"], "connected_address": "93.184.216.34"}]}
    save_json(folder / "http.json", http)
    arms = {tool: run_arm(DEFAULT_ADAPTER, tool, folder / "input.html", rows[0]["url"], folder, root, 10) for tool in ARMS}
    (folder / "outputs.diff").write_bytes(full_diff(*(read_artifact(root, arms[t]["output"]) for t in ARMS)))
    cases[0].update(status="converted", http=http, http_receipt=artifact(root, folder / "http.json"),
                    body=artifact(root, folder / "source.body"), input=artifact(root, folder / "input.html"),
                    decoding=encoding, arms=arms, diff=artifact(root, folder / "outputs.diff"))
    manifest = {"schema": SCHEMA, "track": "static-http-html", "complete": True,
                "source_rows": 2, "selected_ids": ["1", "2"], "selection": {"kind": "all"},
                "source_pin": "0" * 40, "source": artifact(root, root / "source.csv"),
                "upstream_metadata": artifact(root, root / "metadata.json"),
                "script": artifact(root, root / "script.py"), "adapter": artifact(root, root / "adapter.bin"),
                "options": {"request_seconds": 30, "byte_limit": 8 * 1024 * 1024, "retries": 0},
                "cases": cases, "summary": summary(cases)}
    save_json(root / "manifest.json", manifest)
    assert verify(root)["denominator"] == 2
    faults = 0

    def clone():
        return json.loads(json.dumps(manifest))

    def reject(value, label):
        nonlocal faults
        save_json(root / "manifest.json", value)
        try:
            verify(root)
        except CaptureError:
            faults += 1
        else:
            raise AssertionError(f"snapshot mutant survived: {label}")
        finally:
            save_json(root / "manifest.json", manifest)

    value = clone()
    value["cases"][0]["arms"]["webfold"]["exit_code"] = 17
    reject(value, "masked converter exit")
    value = clone()
    value["cases"].pop()
    value["selected_ids"].pop()
    value["summary"] = summary(value["cases"])
    reject(value, "failed row removed")
    value = clone()
    value["cases"][0]["input"]["sha256"] = "0" * 64
    reject(value, "input hash")
    for name in ("input", "diff"):
        value = clone()
        path = root / value["cases"][0][name]["path"]
        original = path.read_bytes()
        path.write_bytes(b"changed complete bytes\n")
        value["cases"][0][name] = artifact(root, path)
        try:
            reject(value, f"rehash changed {name}")
        finally:
            path.write_bytes(original)
    value = clone()
    value["cases"][0]["http"]["content_type"] = "application/pdf"
    path = root / value["cases"][0]["http_receipt"]["path"]
    original = path.read_bytes()
    save_json(path, value["cases"][0]["http"])
    value["cases"][0]["http_receipt"] = artifact(root, path)
    try:
        reject(value, "non-HTML conversion")
    finally:
        path.write_bytes(original)
    assert verify(root)["verified"]
    return faults


def self_test() -> dict:
    """Finite offline unit fixtures; no fixture is added to a live corpus."""
    checks = 0
    for url in ("file:///tmp/x", "http://localhost/", "http://127.0.0.1/", "http://[::1]/",
                "http://169.254.169.254/", "https://user:secret@example.com/", "http://10.0.0.1/",
                "http://[::ffff:127.0.0.1]/", "http://example.com\n/x"):
        try:
            checked_url(url)
        except Blocked:
            checks += 1
        else:
            raise AssertionError(f"blocked URL accepted: {url}")
    def answers(host, port, **kwargs):
        return [(socket.AF_INET, socket.SOCK_STREAM, 6, "", ("93.184.216.34", port)),
                (socket.AF_INET, socket.SOCK_STREAM, 6, "", ("127.0.0.1", port))]
    try:
        resolved_addresses("example.com", 443, answers)
    except Blocked:
        checks += 1
    else:
        raise AssertionError("mixed public/private DNS accepted")
    assert decode_html(b"caf\xe9", "text/html; charset=windows-1252")[0] == "café".encode()
    assert decode_html(b"\xff", "text/html")[1]["decode_errors_replaced"]
    checks += 2
    with tempfile.TemporaryDirectory(prefix="webfold-live-unit-") as directory:
        root = Path(directory)
        checks += self_test_http(root)
        path = root / "value"
        path.write_bytes(b"complete\nbytes\n")
        value = artifact(root, path)
        assert read_artifact(root, value) == b"complete\nbytes\n"
        checks += 1
        faults = 0
        for mutation in ({**value, "sha256": "0" * 64}, {**value, "bytes": 0},
                         {**value, "path": "../value"}):
            try:
                read_artifact(root, mutation)
            except CaptureError:
                faults += 1
            else:
                raise AssertionError("integrity mutant survived")
        if DEFAULT_ADAPTER.is_file():
            html = root / "input.html"
            html.write_text("<h1>Unit</h1><p><a href='/path'>Link</a></p>")
            for tool in ARMS:
                arm = run_arm(DEFAULT_ADAPTER, tool, html, "https://example.com/", root, root, 10)
                assert arm["status"] == "ok" and b"Unit" in read_artifact(root, arm["output"])
                expected_link = b"https://example.com/path" if tool == "webfold" else b"[Link](/path)"
                assert expected_link in read_artifact(root, arm["output"])
                checks += 1
            failed = run_arm(DEFAULT_ADAPTER, "unsupported-tool", html, "https://example.com/", root, root, 10)
            assert failed["status"] == "error" and failed["exit_code"] != 0
            checks += 1
            snapshot = root / "snapshot-unit"
            snapshot.mkdir()
            faults += self_test_snapshot(snapshot)
            resume_checks, resume_faults = self_test_resume(snapshot)
            checks += resume_checks
            faults += resume_faults
    return {"self_test": "pass", "offline_checks": checks, "integrity_faults_rejected": faults,
            "real_adapter_tested": DEFAULT_ADAPTER.is_file()}


def self_test_resume(root: Path) -> tuple[int, int]:
    """Resume a private-address unit row without making a network request."""
    manifest = json.loads((root / "manifest.json").read_text())
    (root / "capture-script.py").write_bytes(read_artifact(root, manifest["script"]))
    manifest["script"] = artifact(root, root / "capture-script.py")
    manifest["options"].update(workers=1, redirect_limit=5, conversion_seconds=15)
    manifest["cases"][1]["status"] = "pending"
    manifest.update(complete=False, summary=summary(manifest["cases"]))
    save_json(root / "manifest.json", manifest)
    original_case = json_bytes(manifest["cases"][0])
    frozen = {key: read_artifact(root, manifest[key]) for key in ("source", "script", "adapter")}
    partial = root / "page-2" / "source.body"
    partial.write_bytes(b"interrupted source bytes")
    args = argparse.Namespace(output=root)
    faults = 0
    completed_output = root / manifest["cases"][0]["arms"]["webfold"]["output"]["path"]
    original_output = completed_output.read_bytes()
    completed_output.write_bytes(b"corrupt completed output")
    try:
        resume(args)
    except CaptureError:
        faults += 1
    else:
        raise AssertionError("resume accepted corrupt completed output")
    finally:
        completed_output.write_bytes(original_output)
    assert partial.read_bytes() == b"interrupted source bytes" and not (root / "continuations").exists()
    result = resume(args)
    final = json.loads((root / "manifest.json").read_text())
    assert result["denominator"] == 2 and final["cases"][1]["status"] == "blocked"
    assert json_bytes(final["cases"][0]) == original_case
    assert all(read_artifact(root, final[key]) == value for key, value in frozen.items())
    phase = final["continuations"][0]
    assert phase["pending_ids"] == ["2"] and phase["ended_utc"]
    assert read_artifact(root, phase["archived"][0]) == b"interrupted source bytes"
    assert verify(root)["verified"]
    try:
        resume(args)
    except CaptureError:
        faults += 1
    else:
        raise AssertionError("resume accepted a complete snapshot")
    for value in (phase["archived"][0], phase["script"]):
        path = root / value["path"]
        original = path.read_bytes()
        path.write_bytes(b"corrupt continuation artifact")
        try:
            verify(root)
        except CaptureError:
            faults += 1
        else:
            raise AssertionError("continuation hash mutant survived")
        finally:
            path.write_bytes(original)
    altered = json.loads(json.dumps(final))
    altered["cases"][0]["ended_utc"] = "changed"
    save_json(root / "manifest.json", altered)
    try:
        verify(root)
    except CaptureError:
        faults += 1
    else:
        raise AssertionError("completed case overwrite mutant survived")
    finally:
        save_json(root / "manifest.json", final)
    assert verify(root)["verified"]
    return 7, faults


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--self-test", action="store_true")
    parser.add_argument("--verify", type=Path, metavar="OUTPUT")
    sub = parser.add_subparsers(dest="mode")
    cap = sub.add_parser("capture")
    cap.add_argument("--csv", type=Path, required=True)
    cap.add_argument("--output", type=Path, required=True)
    cap.add_argument("--adapter", type=Path, default=DEFAULT_ADAPTER)
    cap.add_argument("--pin")
    cap.add_argument("--workers", type=int, default=4)
    selection = cap.add_mutually_exclusive_group(required=True)
    selection.add_argument("--all", action="store_true")
    selection.add_argument("--first", type=int)
    selection.add_argument("--ids")
    ver = sub.add_parser("verify")
    ver.add_argument("--output", type=Path, required=True)
    continuation = sub.add_parser("resume")
    continuation.add_argument("--output", type=Path, required=True)
    worker = sub.add_parser("_fetch", help=argparse.SUPPRESS)
    worker.add_argument("url")
    worker.add_argument("folder", type=Path)
    worker.add_argument("seconds", type=float)
    worker.add_argument("bytes", type=int)
    worker.add_argument("redirects", type=int)
    args = parser.parse_args()
    try:
        if args.self_test:
            result = self_test()
        elif args.verify:
            result = verify(args.verify.resolve())
        elif args.mode == "capture":
            result = capture(args)
        elif args.mode == "verify":
            result = verify(args.output.resolve())
        elif args.mode == "resume":
            result = resume(args)
        elif args.mode == "_fetch":
            fetch_worker(args.url, args.folder, args.seconds, args.bytes, args.redirects)
            return 0
        else:
            parser.error("select capture, verify, or --self-test")
        print(json.dumps(result, sort_keys=True))
        return 0
    except (CaptureError, OSError, ValueError, KeyError, AssertionError) as error:
        print(f"live-pages: {error}", file=sys.stderr)
        return 1


if __name__ == "__main__":
    raise SystemExit(main())
