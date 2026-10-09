#!/usr/bin/env python3
"""Regression smoke for the Webfold stdio MCP server."""

from __future__ import annotations

import argparse
import json
import os
import select
import socket
import subprocess
import sys
import time
from pathlib import Path
from typing import Any


DEFAULT_MCP = "/home/ctown/.local/bin/webfold-mcp"
DEFAULT_URL = "https://example.com/"
DEFAULT_QUERY = "example domain"
DEFAULT_INDEX_DIR = "/home/ctown/projects/.agent-work/webfold-index"

REQUIRED_TOOLS = {
    "webfold_fetch_json",
    "webfold_harness_fetch",
    "webfold_search_json",
    "webfold_index_update",
    "webfold_index_file_search",
    "webfold_index_stats",
    "webfold_index_prune",
    "webfold_proxy_start",
    "webfold_service_status",
    "webfold_service_stop",
}

RESULT_KEYS = {
    "rank",
    "kind",
    "title",
    "url",
    "snippet",
    "source",
    "community",
    "author",
    "timestamp",
    "score",
    "stance",
    "matches",
}


class Mcp:
    def __init__(self, bin_path: str, timeout: float) -> None:
        self.timeout = timeout
        self.next_id = 1
        self.proc = subprocess.Popen(
            [bin_path],
            stdin=subprocess.PIPE,
            stdout=subprocess.PIPE,
            stderr=subprocess.PIPE,
            text=True,
            bufsize=1,
        )

    def close(self) -> None:
        if self.proc.poll() is None:
            self.proc.terminate()
            try:
                self.proc.wait(timeout=3)
            except subprocess.TimeoutExpired:
                self.proc.kill()
                self.proc.wait(timeout=3)

    def request(self, method: str, params: dict[str, Any] | None = None) -> Any:
        if self.proc.stdin is None or self.proc.stdout is None:
            raise RuntimeError("MCP process pipes are closed")
        request_id = self.next_id
        self.next_id += 1
        msg: dict[str, Any] = {"jsonrpc": "2.0", "id": request_id, "method": method}
        if params is not None:
            msg["params"] = params
        self.proc.stdin.write(json.dumps(msg, separators=(",", ":")) + "\n")
        self.proc.stdin.flush()

        deadline = time.monotonic() + self.timeout
        while time.monotonic() < deadline:
            ready, _, _ = select.select([self.proc.stdout], [], [], 0.1)
            if not ready:
                if self.proc.poll() is not None:
                    stderr = self.proc.stderr.read() if self.proc.stderr else ""
                    raise RuntimeError(f"MCP exited {self.proc.returncode}: {stderr.strip()}")
                continue
            line = self.proc.stdout.readline()
            if not line:
                if self.proc.poll() is not None:
                    stderr = self.proc.stderr.read() if self.proc.stderr else ""
                    raise RuntimeError(f"MCP exited {self.proc.returncode}: {stderr.strip()}")
                time.sleep(0.05)
                continue
            response = json.loads(line)
            if response.get("id") != request_id:
                continue
            if "error" in response:
                raise RuntimeError(f"{method} failed: {response['error']}")
            return response["result"]
        raise TimeoutError(f"timed out waiting for {method}")

    def notify(self, method: str) -> None:
        if self.proc.stdin is None:
            raise RuntimeError("MCP process stdin is closed")
        msg = {"jsonrpc": "2.0", "method": method}
        self.proc.stdin.write(json.dumps(msg, separators=(",", ":")) + "\n")
        self.proc.stdin.flush()

    def call(self, name: str, arguments: dict[str, Any]) -> Any:
        result = self.request(
            "tools/call",
            {"name": name, "arguments": arguments},
        )
        content = result.get("content", [])
        if not content:
            raise RuntimeError(f"{name} returned no content")
        text = content[0].get("text", "")
        try:
            return json.loads(text)
        except json.JSONDecodeError:
            return text


def free_port() -> int:
    with socket.socket(socket.AF_INET, socket.SOCK_STREAM) as sock:
        sock.bind(("127.0.0.1", 0))
        return int(sock.getsockname()[1])


def assert_true(condition: bool, message: str) -> None:
    if not condition:
        raise AssertionError(message)


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--bin", default=os.environ.get("WEBFOLD_MCP_BIN", DEFAULT_MCP))
    parser.add_argument("--url", default=os.environ.get("WEBFOLD_SMOKE_URL", DEFAULT_URL))
    parser.add_argument("--query", default=os.environ.get("WEBFOLD_SMOKE_QUERY", DEFAULT_QUERY))
    parser.add_argument("--timeout", type=float, default=float(os.environ.get("WEBFOLD_SMOKE_TIMEOUT", "90")))
    parser.add_argument(
        "--index",
        default=os.environ.get(
            "WEBFOLD_SMOKE_INDEX",
            str(Path(DEFAULT_INDEX_DIR) / f"mcp-smoke-{os.getpid()}.jsonl"),
        ),
    )
    args = parser.parse_args()

    bin_path = Path(args.bin)
    assert_true(bin_path.exists(), f"missing MCP binary: {bin_path}")
    assert_true(os.access(bin_path, os.X_OK), f"MCP binary is not executable: {bin_path}")

    Path(args.index).parent.mkdir(parents=True, exist_ok=True)
    if Path(args.index).exists():
        Path(args.index).unlink()

    mcp = Mcp(str(bin_path), args.timeout)
    service_id = ""
    try:
        init = mcp.request(
            "initialize",
            {
                "protocolVersion": "2025-03-26",
                "capabilities": {},
                "clientInfo": {"name": "webfold-mcp-smoke", "version": "1"},
            },
        )
        assert_true(init["serverInfo"]["name"] == "webfold-mcp", "unexpected server name")
        mcp.notify("notifications/initialized")

        tools = mcp.request("tools/list")["tools"]
        names = {tool["name"] for tool in tools}
        missing = sorted(REQUIRED_TOOLS - names)
        assert_true(not missing, f"missing tools: {missing}")

        fetched = mcp.call("webfold_fetch_json", {"url": args.url, "timeout_seconds": 30})
        assert_true(int(fetched.get("status", 0)) < 400, f"fetch status failed: {fetched.get('status')}")
        assert_true("markdown" in fetched, "fetch_json returned no markdown")

        harness = mcp.call(
            "webfold_harness_fetch",
            {
                "url": args.url,
                "timeout_seconds": 30,
                "retries": 1,
                "cache": True,
                "cache_ttl_seconds": 3600,
                "respect_robots": False,
                "rate_limit_ms": 0,
                "fallback_headless": False,
            },
        )
        assert_true("policy" in harness, "harness_fetch returned no policy")
        assert_true("result" in harness or "cached" in harness, "harness_fetch returned no result")

        search = mcp.call(
            "webfold_search_json",
            {"platform": "web", "query": args.query, "timeout_seconds": 45},
        )
        results = search.get("results", [])
        assert_true(isinstance(results, list), "search_json returned no results list")
        if os.environ.get("WEBFOLD_SMOKE_REQUIRE_SEARCH_RESULTS") == "1":
            assert_true(results, "search_json returned no results")
        if results:
            assert_true(RESULT_KEYS <= set(results[0]), "search result row schema is incomplete")

        update = mcp.call(
            "webfold_index_update",
            {
                "path": args.index,
                "seed_url": args.url,
                "max_pages": 1,
                "depth": 0,
                "timeout_seconds": 60,
            },
        )
        assert_true(Path(args.index).exists(), "index_update did not create index file")
        assert_true(int(update.get("records_after", 0)) >= 1, "index_update wrote no records")
        assert_true(update.get("deduped") is True, "index_update did not report dedupe")
        first_record = json.loads(Path(args.index).read_text().splitlines()[0])
        assert_true("term_freq" in first_record, "index record has no term_freq")
        assert_true("outlinks" in first_record, "index record has no outlinks")

        index_search = mcp.call(
            "webfold_index_file_search",
            {"path": args.index, "query": "Example Domain", "top": 3},
        )
        assert_true(index_search.get("results"), "index_file_search returned no results")
        assert_true(
            RESULT_KEYS <= set(index_search["results"][0]),
            "index_file_search result row schema is incomplete",
        )

        stats = mcp.call("webfold_index_stats", {"path": args.index})
        assert_true(int(stats.get("records", 0)) >= 1, "index_stats saw no records")
        assert_true(int(stats.get("duplicates", 0)) == 0, "index_stats saw duplicate URLs")

        pruned = mcp.call("webfold_index_prune", {"path": args.index})
        assert_true(int(pruned.get("records_after", 0)) >= 1, "index_prune dropped all records")

        port = free_port()
        start = mcp.call("webfold_proxy_start", {"port": port})
        service_id = start["id"]
        status = mcp.call("webfold_service_status", {})
        services = status.get("services", [])
        assert_true(any(s.get("id") == service_id for s in services), "started service not in status")

        stopped = mcp.call("webfold_service_stop", {"id": service_id})
        service_id = ""
        assert_true(stopped.get("stopped") is True, "service_stop did not stop service")
        status_after = mcp.call("webfold_service_status", {})
        assert_true(
            all(s.get("id") != stopped.get("id") for s in status_after.get("services", [])),
            "stopped service still listed",
        )

        print(
            json.dumps(
                {
                    "ok": True,
                    "tools": len(names),
                    "fetch_status": fetched.get("status"),
                    "search_results": len(results),
                    "index": args.index,
                },
                sort_keys=True,
            )
        )
        return 0
    finally:
        if service_id:
            try:
                mcp.call("webfold_service_stop", {"id": service_id})
            except Exception:
                pass
        mcp.close()


if __name__ == "__main__":
    try:
        raise SystemExit(main())
    except Exception as exc:
        print(f"webfold MCP smoke failed: {exc}", file=sys.stderr)
        raise SystemExit(1)
