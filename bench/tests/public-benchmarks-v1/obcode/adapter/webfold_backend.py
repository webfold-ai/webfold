"""webfold as the FETCH half of a backend for the public Openbenchmarks runner (web-search-for-coding-agents, pinned in ../CHECKSUMS).

Status: written against the runner's `SearchBackend` protocol (search(query, max_results) / fetch(url, objective)) and CONTRACT-TESTED OFFLINE
(test_adapter.py). It has NOT been run end to end: that needs OPENAI_API_KEY (agent model gpt-5.6-sol) and the key of whichever search vendor is
plugged in. Even with keys it cannot produce a board row: the boards pair each vendor's OWN search with its OWN fetch, the scored tickets are private,
and `webfold search` is a metasearch with no index. `search` therefore delegates to a named vendor backend of the runner; `fetch` is webfold's.
Any result would be a new, unlisted configuration ("<vendor> search + webfold fetch"), never a row of their board.

fetch(): `webfold scrape <url> --json` -> `markdown`, truncated to the runner's DEFAULT_MAX_FETCH_CHARS (16,000), returned in the shape of the
runner's parse_*_fetch helpers: {url, title, content, _truncated, _status_code}. A webfold failure raises RuntimeError (the agent loop reports a tool error).
"""
import json
import os
import subprocess
import sys
from pathlib import Path

RUNNER = Path(__file__).resolve().parents[1] / "data" / "runner"
if str(RUNNER) not in sys.path:
    sys.path.insert(0, str(RUNNER))
from coding_search import search as runner_search  # noqa: E402

CAP = runner_search.DEFAULT_MAX_FETCH_CHARS


class WebfoldFetch:
    name = "webfold_fetch"

    def __init__(self, search_backend=None, webfold_bin=None, timeout_s=60):
        self._search = search_backend
        self.bin = webfold_bin or os.environ.get("WEBFOLD_BIN", "webfold")
        self.timeout_s = timeout_s
        self.last_meta = {}

    def search(self, query, *, max_results=runner_search.DEFAULT_MAX_RESULTS):
        if self._search is None:
            raise RuntimeError("webfold_fetch has no search of its own: construct it with a runner search backend (e.g. get_backend('exa_fast'))")
        return self._search.search(query, max_results=max_results)

    def fetch(self, url, *, objective=""):
        del objective  # webfold scrape is not query-conditioned
        p = subprocess.run([self.bin, "scrape", url, "--json"], capture_output=True, text=True, errors="replace", timeout=self.timeout_s)
        if p.returncode != 0:
            raise RuntimeError(f"{url}: webfold scrape exit {p.returncode}: {p.stderr[:200]}")
        d = json.loads(p.stdout)
        md = str(d.get("markdown") or "")
        if not md:
            raise RuntimeError(f"{url}: webfold returned no markdown")
        self.last_meta = {"webfold_blocks_content": d.get("blocks_content"), "webfold_elapsed_ms": d.get("elapsed_ms")}
        return {"url": str(d.get("base") or url), "title": "", "content": md[:CAP], "_truncated": len(md) > CAP, "_status_code": None}


def install(name, search_vendor):
    """Register `name` in the runner's BACKENDS so `python -m coding_search run --backend <name>` constructs it (still needs keys to run)."""
    runner_search.BACKENDS[name] = lambda: WebfoldFetch(runner_search.get_backend(search_vendor))
    return name
