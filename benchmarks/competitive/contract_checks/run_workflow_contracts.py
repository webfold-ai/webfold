#!/usr/bin/env python3
"""Functional workflow contract checks for built Webfold CLI and stdio MCP binaries.

The driver is intentionally orchestration glue: it starts only an in-process local fixture
server, invokes supplied binaries, and records raw JSON evidence for every case.  It does not
build Webfold, install dependencies, or treat an `ok` status as evidence of dynamic parity.
"""

from __future__ import annotations

import argparse
import json
import queue
import subprocess
import sys
import tempfile
import threading
import time
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path
from typing import Any


T3_DYNAMIC = """<!doctype html>
<html lang="en"><head><meta charset="utf-8"><title>Dynamic catalogue</title></head>
<body><main><h1>Dynamic catalogue</h1><div id="status">Page 1</div>
<section id="records">
<article class="record" data-id="one"><h2>One</h2></article>
<article class="record" data-id="two"><h2>Two</h2></article>
</section><button id="next" type="button">Next</button></main>
<script>
document.getElementById('next').addEventListener('click', () => {
  document.getElementById('status').textContent = 'Page 2';
  document.getElementById('records').innerHTML =
    '<article class="record" data-id="three"><h2>Three</h2></article>' +
    '<article class="record" data-id="four"><h2>Four</h2></article>';
  document.getElementById('next').disabled = true;
});
</script></body></html>"""

ATTRIBUTE_FIXTURE = """<!doctype html><html><body><main>
<p class="row" data-id="first">A</p><p class="row">B</p>
<p class="row" data-id="third">C</p></main></body></html>"""


class FixtureServer:
    def __init__(self) -> None:
        fixtures = {
            "/t3_dynamic.html": T3_DYNAMIC.encode(),
            "/attributes.html": ATTRIBUTE_FIXTURE.encode(),
        }

        class Handler(BaseHTTPRequestHandler):
            def do_GET(self) -> None:  # noqa: N802 - required stdlib callback name
                body = fixtures.get(self.path)
                if body is None:
                    self.send_error(404, "fixture not found")
                    return
                self.send_response(200)
                self.send_header("Content-Type", "text/html; charset=utf-8")
                self.send_header("Content-Length", str(len(body)))
                self.end_headers()
                self.wfile.write(body)

            def log_message(self, _format: str, *_args: object) -> None:
                return

        self.server = ThreadingHTTPServer(("127.0.0.1", 0), Handler)
        self.thread = threading.Thread(target=self.server.serve_forever, daemon=True)

    def __enter__(self) -> "FixtureServer":
        self.thread.start()
        return self

    def __exit__(self, *_exc: object) -> None:
        self.server.shutdown()
        self.server.server_close()
        self.thread.join(timeout=2)

    def url(self, path: str) -> str:
        return f"http://127.0.0.1:{self.server.server_port}{path}"


class McpClient:
    """Newline-delimited JSON-RPC client for src/bin/webfold_mcp.rs."""

    def __init__(self, binary: Path, deadline_seconds: float) -> None:
        self.deadline_seconds = deadline_seconds
        self.proc = subprocess.Popen(
            [str(binary)],
            stdin=subprocess.PIPE,
            stdout=subprocess.PIPE,
            stderr=subprocess.PIPE,
            text=True,
            bufsize=1,
        )
        self.responses: queue.Queue[tuple[str, dict[str, Any] | None]] = queue.Queue()
        self.stderr: list[str] = []
        self.pending: list[tuple[str, dict[str, Any] | None]] = []
        self.next_id = 1
        threading.Thread(target=self._read_stdout, daemon=True).start()
        threading.Thread(target=self._read_stderr, daemon=True).start()

    def _read_stdout(self) -> None:
        assert self.proc.stdout is not None
        for line in self.proc.stdout:
            raw = line.rstrip("\n")
            try:
                self.responses.put((raw, json.loads(raw)))
            except json.JSONDecodeError:
                self.responses.put((raw, None))

    def _read_stderr(self) -> None:
        assert self.proc.stderr is not None
        self.stderr.extend(line.rstrip("\n") for line in self.proc.stderr)

    def request(self, method: str, params: dict[str, Any] | None = None) -> dict[str, Any]:
        request_id = self.next_id
        self.next_id += 1
        message: dict[str, Any] = {"jsonrpc": "2.0", "id": request_id, "method": method}
        if params is not None:
            message["params"] = params
        if self.proc.stdin is None:
            raise RuntimeError("MCP stdin is unavailable")
        self.proc.stdin.write(json.dumps(message, separators=(",", ":")) + "\n")
        self.proc.stdin.flush()

        deadline = time.monotonic() + self.deadline_seconds
        while time.monotonic() < deadline:
            for index, (_raw, response) in enumerate(self.pending):
                if response is not None and response.get("id") == request_id:
                    self.pending.pop(index)
                    return response
            try:
                received = self.responses.get(timeout=max(0.001, deadline - time.monotonic()))
            except queue.Empty:
                break
            raw, response = received
            if response is not None and response.get("id") == request_id:
                return response
            self.pending.append((raw, response))
        raise TimeoutError(f"MCP {method} exceeded {self.deadline_seconds}s")

    def close(self) -> None:
        if self.proc.poll() is None:
            self.proc.terminate()
            try:
                self.proc.wait(timeout=2)
            except subprocess.TimeoutExpired:
                self.proc.kill()
                self.proc.wait(timeout=2)


def parse_json_output(stdout: str) -> Any:
    nonempty = [line for line in stdout.splitlines() if line.strip()]
    if len(nonempty) != 1:
        raise AssertionError(f"expected one JSON stdout line, got {len(nonempty)}")
    return json.loads(nonempty[0])


def check(condition: bool, name: str, detail: str) -> dict[str, Any]:
    return {"name": name, "passed": condition, "detail": detail}


def named_capture(result: dict[str, Any], name: str) -> Any:
    for capture in result.get("captures", []):
        if isinstance(capture, dict) and name in capture:
            return capture[name]
    raise AssertionError(f"capture {name!r} was not emitted")


def workflow_assertions(result: dict[str, Any], expected_url: str) -> list[dict[str, Any]]:
    after = named_capture(result, "after")
    return [
        check(result.get("status") == "ok", "status_ok", repr(result.get("status"))),
        check(result.get("url") == expected_url, "final_url", repr(result.get("url"))),
        check(after.get("status") == "Page 2", "page_2", repr(after.get("status"))),
        check(after.get("ids") == ["three", "four"], "records_after_click", repr(after.get("ids"))),
    ]


def compact_workflow(url: str) -> dict[str, Any]:
    return {
        "url": url,
        "steps": [
            {"action": "click", "selector": "#next"},
            {"action": "wait_for_selector", "selector": "#status", "timeout_ms": 100},
            {
                "action": "extract",
                "name": "after",
                "fields": {
                    "status": {"selector": "#status", "attribute": "innerText"},
                    "ids": {"selector": ".record", "attribute": "data-id", "all": True},
                },
            },
        ],
    }


def sequential_where_what(url: str) -> dict[str, Any]:
    return {
        "params": {"targetUrl": url},
        "workflow": [
            {
                "where": {"selectors": ["#status"]},
                "what": [{"action": "scrapeSchema", "name": "before", "args": [{
                    "status": {"selector": "#status", "attribute": "innerText"}
                }]}],
            },
            {
                "where": {"selectors": ["#next"]},
                "what": [{"action": "click", "args": ["#next"]}],
            },
            {
                "where": {"url": {"$regex": r"^http://127\.0\.0\.1:"}},
                "what": [{"action": "scrapeSchema", "name": "after", "args": [{
                    "status": {"selector": "#status", "attribute": "innerText"},
                    "ids": {"selector": ".record", "attribute": "data-id", "all": True},
                }]}],
            },
        ],
    }


def original_reverse_rules(url: str) -> dict[str, Any]:
    """The authored Maxun rule order is evidence, not supported sequential parity."""
    return {
        "params": {"targetUrl": url},
        "workflow": [
            {"where": {"selectors": ["#status"]}, "what": [{"action": "scrapeSchema", "name": "status", "args": [{
                "status": {"selector": "#status", "attribute": "innerText"}
            }]}]},
            {"where": {"selectors": ["#next"]}, "what": [{"action": "click", "args": ["#next"]}]},
            {"where": {"url": {"$regex": ".*"}}, "what": [{"action": "goto", "args": [{"$param": "targetUrl"}]}]},
        ],
    }


def run_cli(binary: Path, spec: dict[str, Any], deadline_seconds: float) -> tuple[dict[str, Any], Any | None]:
    with tempfile.TemporaryDirectory(prefix="webfold-workflow-contract-") as temp:
        spec_path = Path(temp) / "workflow.json"
        spec_path.write_text(json.dumps(spec), encoding="utf-8")
        started = time.monotonic()
        try:
            completed = subprocess.run(
                [str(binary), "workflow", str(spec_path)],
                capture_output=True,
                text=True,
                timeout=deadline_seconds,
                check=False,
            )
            observed: dict[str, Any] = {
                "elapsed_ms": round((time.monotonic() - started) * 1000, 3),
                "returncode": completed.returncode,
                "stdout_raw": completed.stdout,
                "stderr_raw": completed.stderr,
            }
            parsed = parse_json_output(completed.stdout) if completed.returncode == 0 else None
            observed["stdout_json"] = parsed
            return observed, parsed
        except subprocess.TimeoutExpired as error:
            return {
                "elapsed_ms": round((time.monotonic() - started) * 1000, 3),
                "timed_out": True,
                "stdout_raw": (error.stdout or "") if isinstance(error.stdout, str) else "",
                "stderr_raw": (error.stderr or "") if isinstance(error.stderr, str) else "",
            }, None


def run_mcp(client: McpClient, arguments: dict[str, Any]) -> tuple[dict[str, Any], Any | None]:
    started = time.monotonic()
    try:
        response = client.request("tools/call", {"name": "webfold_workflow", "arguments": arguments})
        observed: dict[str, Any] = {
            "elapsed_ms": round((time.monotonic() - started) * 1000, 3),
            "response": response,
            "stderr_so_far": list(client.stderr),
        }
        if "error" in response:
            return observed, None
        content = response.get("result", {}).get("content", [])
        if len(content) != 1 or content[0].get("type") != "text":
            raise AssertionError(f"unexpected MCP content envelope: {content!r}")
        parsed = json.loads(content[0]["text"])
        observed["tool_text_json"] = parsed
        return observed, parsed
    except (TimeoutError, AssertionError, json.JSONDecodeError) as error:
        return {
            "elapsed_ms": round((time.monotonic() - started) * 1000, 3),
            "exception": f"{type(error).__name__}: {error}",
            "stderr_so_far": list(client.stderr),
        }, None


def add_case(
    rows: list[dict[str, Any]],
    name: str,
    channel: str,
    input_value: dict[str, Any],
    observed: dict[str, Any],
    assertions: list[dict[str, Any]],
    verdict: str | None = None,
) -> None:
    passed = all(assertion["passed"] for assertion in assertions)
    rows.append({
        "schema": 1,
        "case": name,
        "channel": channel,
        "input": input_value,
        "observed": observed,
        "assertions": assertions,
        "verdict": verdict or ("pass" if passed else "fail"),
        "passed": passed,
    })


def positive_cli_case(rows: list[dict[str, Any]], binary: Path, name: str, spec: dict[str, Any], url: str, deadline: float) -> None:
    observed, result = run_cli(binary, spec, deadline)
    assertions = [] if result is None else workflow_assertions(result, url)
    if result is None:
        assertions.append(check(False, "workflow_json", "CLI did not produce successful JSON workflow output"))
    add_case(rows, name, "cli", spec, observed, assertions)


def negative_cli_case(rows: list[dict[str, Any]], binary: Path, name: str, spec: dict[str, Any], expected_text: str, deadline: float) -> None:
    observed, result = run_cli(binary, spec, deadline)
    stderr = observed.get("stderr_raw", "")
    assertions = [
        check(result is None, "no_success_json", repr(result)),
        check(observed.get("returncode", 0) != 0, "nonzero_exit", repr(observed.get("returncode"))),
        check(expected_text in stderr, "error_reason", stderr),
        check(not observed.get("timed_out", False), "request_deadline", repr(observed.get("timed_out", False))),
    ]
    add_case(rows, name, "cli", spec, observed, assertions)


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--webfold-bin", required=True, type=Path, help="Built webfold CLI binary")
    parser.add_argument("--mcp-bin", required=True, type=Path, help="Built webfold-mcp stdio binary")
    parser.add_argument("--out", type=Path, default=Path(__file__).with_name("workflow-contract-evidence.jsonl"))
    parser.add_argument("--deadline-seconds", type=float, default=5.0)
    args = parser.parse_args()
    if args.deadline_seconds <= 0:
        parser.error("--deadline-seconds must be positive")
    for binary in (args.webfold_bin, args.mcp_bin):
        if not binary.is_file():
            parser.error(f"binary does not exist: {binary}")

    rows: list[dict[str, Any]] = []
    with FixtureServer() as fixtures:
        t3_url = fixtures.url("/t3_dynamic.html")
        attributes_url = fixtures.url("/attributes.html")
        positive_cli_case(rows, args.webfold_bin, "compact_t3_full_result", compact_workflow(t3_url), t3_url, args.deadline_seconds)
        positive_cli_case(rows, args.webfold_bin, "sequential_where_what_full_result", sequential_where_what(t3_url), t3_url, args.deadline_seconds)

        observed, result = run_cli(args.webfold_bin, original_reverse_rules(t3_url), args.deadline_seconds)
        reverse_assertions = [
            check(result is not None, "workflow_completed", repr(result)),
            check(result is not None and named_capture(result, "status").get("status") == "Page 1", "reload_erases_page_2", repr(result)),
            check(result is not None and not any("after" in capture for capture in result.get("captures", [])), "no_implicit_after_capture", repr(result)),
        ]
        add_case(rows, "maxun_original_reverse_rules", "cli", original_reverse_rules(t3_url), observed, reverse_assertions, verdict="unsupported_reverse_rule_parity")

        negative_cli_case(rows, args.webfold_bin, "missing_click", {"url": t3_url, "steps": [{"action": "click", "selector": "#missing"}]}, "click selector not found", args.deadline_seconds)
        negative_cli_case(rows, args.webfold_bin, "wait_timeout", {"url": t3_url, "steps": [{"action": "wait_for_selector", "selector": "#missing", "timeout_ms": 20}]}, "timed out", args.deadline_seconds)
        negative_cli_case(rows, args.webfold_bin, "invalid_regex", {"url": t3_url, "workflow": [{"where": {"url": {"$regex": "["}}, "what": [{"action": "content"}]}]}, "invalid workflow where.url $regex", args.deadline_seconds)
        negative_cli_case(rows, args.webfold_bin, "unsupported_action", {"url": t3_url, "steps": [{"action": "hover", "selector": "#next"}]}, "unsupported workflow action", args.deadline_seconds)

        extraction_spec = {"url": attributes_url, "steps": [{"action": "extract", "name": "rows", "fields": {"ids": {"selector": ".row", "attribute": "data-id", "all": True}}}]}
        observed, result = run_cli(args.webfold_bin, extraction_spec, args.deadline_seconds)
        assertions = [] if result is None else [check(named_capture(result, "rows").get("ids") == ["first", None, "third"], "missing_attribute_null_and_order", repr(named_capture(result, "rows")))]
        if result is None:
            assertions.append(check(False, "workflow_json", "CLI did not produce extraction JSON"))
        add_case(rows, "extraction_null_and_order", "cli", extraction_spec, observed, assertions)

        reset_spec = {"url": t3_url, "steps": [{"action": "click", "selector": "#next"}, {"action": "goto", "url": t3_url}, {"action": "extract", "name": "after_reload", "fields": {"status": {"selector": "#status", "attribute": "innerText"}, "ids": {"selector": ".record", "attribute": "data-id", "all": True}}}]}
        observed, result = run_cli(args.webfold_bin, reset_spec, args.deadline_seconds)
        assertions = [] if result is None else [
            check(named_capture(result, "after_reload").get("status") == "Page 1", "same_url_reloads_document", repr(named_capture(result, "after_reload"))),
            check(named_capture(result, "after_reload").get("ids") == ["one", "two"], "same_url_restores_original_records", repr(named_capture(result, "after_reload"))),
        ]
        if result is None:
            assertions.append(check(False, "workflow_json", "CLI did not produce reload JSON"))
        add_case(rows, "same_url_goto_reset", "cli", reset_spec, observed, assertions)

        ordering_spec = {"url": t3_url, "steps": [{"action": "extract", "name": "before", "fields": {"status": {"selector": "#status", "attribute": "innerText"}}}, {"action": "click", "selector": "#next"}, {"action": "extract", "name": "after", "fields": {"status": {"selector": "#status", "attribute": "innerText"}}}]}
        observed, result = run_cli(args.webfold_bin, ordering_spec, args.deadline_seconds)
        assertions = [] if result is None else [
            check([next(iter(capture)) for capture in result.get("captures", [])] == ["before", "after"], "explicit_capture_order", repr(result.get("captures"))),
            check(named_capture(result, "before").get("status") == "Page 1" and named_capture(result, "after").get("status") == "Page 2", "captures_read_requested_states", repr(result.get("captures"))),
            check(result.get("final") == result.get("captures", [])[-1], "final_is_last_explicit_capture", repr(result.get("final"))),
        ]
        if result is None:
            assertions.append(check(False, "workflow_json", "CLI did not produce ordering JSON"))
        add_case(rows, "explicit_capture_order", "cli", ordering_spec, observed, assertions)

        client = McpClient(args.mcp_bin, args.deadline_seconds)
        try:
            initialize = client.request("initialize", {"protocolVersion": "2025-03-26", "capabilities": {}, "clientInfo": {"name": "contract-check", "version": "1"}})
            listed = client.request("tools/list")
            tool_names = {tool.get("name") for tool in listed.get("result", {}).get("tools", [])}
            add_case(rows, "mcp_initialize_and_tools_list", "mcp", {"methods": ["initialize", "tools/list"]}, {"initialize": initialize, "tools_list": listed, "stderr": list(client.stderr)}, [
                check("result" in initialize and initialize.get("result", {}).get("serverInfo", {}).get("name") == "webfold-mcp", "initialize_response", repr(initialize)),
                check("webfold_workflow" in tool_names, "workflow_tool_listed", repr(sorted(tool_names))),
            ])

            top_level = sequential_where_what(t3_url)
            observed, result = run_mcp(client, top_level)
            assertions = [] if result is None else workflow_assertions(result, t3_url)
            if result is None:
                assertions.append(check(False, "workflow_json", "MCP top-level workflow array did not return JSON"))
            add_case(rows, "mcp_top_level_workflow_array_retains_params", "mcp", top_level, observed, assertions)

            envelope = {"workflow": compact_workflow(t3_url)}
            observed, result = run_mcp(client, envelope)
            assertions = [] if result is None else workflow_assertions(result, t3_url)
            if result is None:
                assertions.append(check(False, "workflow_json", "MCP legacy object envelope did not return JSON"))
            add_case(rows, "mcp_legacy_object_envelope", "mcp", envelope, observed, assertions)
        except (TimeoutError, BrokenPipeError) as error:
            add_case(rows, "mcp_transport", "mcp", {}, {"exception": f"{type(error).__name__}: {error}", "stderr": list(client.stderr)}, [check(False, "request_deadline", "MCP transport failed")])
        finally:
            client.close()

    args.out.parent.mkdir(parents=True, exist_ok=True)
    args.out.write_text("".join(json.dumps(row, sort_keys=True) + "\n" for row in rows), encoding="utf-8")
    failures = [row for row in rows if row["verdict"] == "fail"]
    unsupported = [row for row in rows if row["verdict"].startswith("unsupported_")]
    print(json.dumps({"evidence": str(args.out), "cases": len(rows), "failures": len(failures), "unsupported": [row["case"] for row in unsupported]}, sort_keys=True))
    return 1 if failures else 0


if __name__ == "__main__":
    raise SystemExit(main())
