#!/usr/bin/env python3
"""Run one tool over (a subset of) firecrawl/scrape-content-dataset-v1.

    python3 run.py --tool curl      --out RESULTS_DIR
    python3 run.py --tool playwright --out RESULTS_DIR
    python3 run.py --tool webfold   --bin /path/to/webfold --out RESULTS_DIR   # one process per URL
    python3 run.py --tool webfold-native --bin ...                              # per-process, `scrape --recovery-json`
    python3 run.py --tool webfold-bulk   --bin ...                              # single process, `webfold bulk`
    python3 run.py --tool trafilatura --html-from RESULTS_DIR                    # offline on the curl run's HTML
    python3 run.py --tool readability --html-from RESULTS_DIR

Writes RESULTS_DIR/<tool>.jsonl (one record per URL, includes the output text)
and, for `curl`, RESULTS_DIR/raw/<id>.html.gz (the raw HTML: it is the shared
token-efficiency reference). Resumable: ids already in the jsonl are skipped.
Score with score.py. See METHOD.md for every choice made here.

Dependencies: stdlib, requests, beautifulsoup4, lxml; playwright (playwright
tool); trafilatura, readability-lxml (extractor tools).
"""
from __future__ import annotations

import argparse
import asyncio
import concurrent.futures as cf
import csv
import gzip
import json
import os
import random
import re
import shutil
import subprocess
import sys
import tempfile
import threading
import time
from pathlib import Path
from urllib.parse import urlsplit
from urllib.robotparser import RobotFileParser

sys.path.insert(0, str(Path(__file__).resolve().parent))
from common import BASELINE_UA, DEFAULT_DATASET, load_dataset  # noqa: E402

CHROMIUM = "/opt/pw-browsers/chromium-1243/chrome-linux64/chrome"
TIMEOUT_S = 30
BLOCK_STATUS = {401, 403, 407, 429, 451}

_write_lock = threading.Lock()

# Retry rule (same for EVERY tool): ONE retry, and only for transient transport failures.
# Never for blocked / http_error / empty / robots (re-asking a site that said no, or that returned
# a page, is not a retry of a transient fault and would be bot-check circumvention).
TRANSIENT = ("timeout", "network_error", "crash")


def sandbox_egress_error(r: dict) -> bool:
    """The sandbox's egress proxy, not the site, refused or dropped the request."""
    e = (r.get("error") or "")
    return bool(re.search(r"CONNECT tunnel failed, response 502|blocked by egress policy|"
                          r"github access to this repository is not enabled", e + (r.get("text") or "")[:300], re.I))


def with_retry(fn, row, retries: int, prior: dict | None = None):
    """Run fn(row); retry transient failures up to `retries` times. `prior` = a previous
    attempt-1 record (from --retry-failed) so that the retry is attempt 2."""
    first = None
    attempts = 1
    if prior is not None:
        first = {"outcome": prior["outcome"], "error": prior.get("error"), "latency_ms": prior.get("latency_ms")}
        attempts = 2
    r = fn(row)
    n = 0 if prior is not None else 0
    while r["outcome"] in TRANSIENT and n < (retries if prior is None else 0):
        n += 1
        if first is None:
            first = {"outcome": r["outcome"], "error": r.get("error"), "latency_ms": r.get("latency_ms")}
        time.sleep(1.0)
        r = fn(row)
        attempts += 1
    r["attempts"] = attempts
    r["first_attempt"] = first
    return r


def now_ms() -> float:
    return time.perf_counter() * 1000


def rec(row, tool, version, **kw) -> dict:
    base = {
        "id": row["id"],
        "url": row["url"],
        "tool": tool,
        "tool_version": version,
        "category": None,  # the dataset has no category column (METHOD.md)
        "tld_group": row["tld_group"],
        "status": None,
        "outcome": None,  # ok|timeout|http_error|blocked|empty|network_error|robots|crash
        "error": None,
        "latency_ms": None,
        "latency_inner_ms": None,
        "bytes_in": None,
        "attempts": 1,
        "first_attempt": None,  # {outcome, error, latency_ms} of attempt 1 when a retry happened
        "text": "",
        "ts": time.strftime("%Y-%m-%dT%H:%M:%SZ", time.gmtime()),
    }
    base.update(kw)
    base["text_chars"] = len(base["text"])
    return base


def sh_version(cmd) -> str:
    try:
        return subprocess.run(cmd, capture_output=True, text=True, timeout=20).stdout.strip().splitlines()[0]
    except Exception as e:  # noqa: BLE001
        return f"unknown ({e})"


# ---------------------------------------------------------------- html -> text


def html_to_text(raw: bytes) -> str:
    """'standard HTML-to-text step': BeautifulSoup/lxml, drop script/style/
    noscript/template/head, newline-joined visible strings."""
    from bs4 import BeautifulSoup

    # NB: (1) do NOT decompose <head> wholesale: on malformed markup lxml can nest
    # the body under <head>. (2) lxml sometimes yields NO text at all for malformed
    # documents (found during validation, page id 841: 434 KB page, 0 chars), so
    # fall back to html.parser when the lxml pass is empty.
    for parser in ("lxml", "html.parser"):
        soup = BeautifulSoup(raw, parser)
        for t in soup(["script", "style", "noscript", "template", "svg", "title", "meta", "link", "base"]):
            t.decompose()
        text = soup.get_text("\n")
        if text.strip():
            return text
    return ""


# ---------------------------------------------------------------- tool: curl


def make_curl(args):
    version = sh_version(["curl", "--version"])
    raw_dir = Path(args.out) / "raw"
    raw_dir.mkdir(parents=True, exist_ok=True)

    def run(row):
        t0 = now_ms()
        fd, tmp = tempfile.mkstemp(prefix="wfb-curl-")
        os.close(fd)
        try:
            cmd = [
                "curl", "-sS", "-g", "-L", "--max-redirs", "10", "--max-time", str(TIMEOUT_S),
                "--max-filesize", str(30_000_000), "--compressed", "-A", BASELINE_UA,
                "-H", "Accept: text/html,application/xhtml+xml,application/xml;q=0.9,*/*;q=0.8",
                "-H", "Accept-Language: en-US,en;q=0.9",
                "-o", tmp, "-w", "%{http_code}|%{content_type}|%{size_download}", row["url"],
            ]
            try:
                p = subprocess.run(cmd, capture_output=True, text=True, timeout=TIMEOUT_S + 5)
            except subprocess.TimeoutExpired:
                return rec(row, "curl", version, outcome="timeout", error="hard timeout", latency_ms=now_ms() - t0)
            if p.returncode != 0:
                oc = "timeout" if p.returncode == 28 else "network_error"
                return rec(row, "curl", version, outcome=oc, error=f"curl exit {p.returncode}: {p.stderr.strip()[:200]}",
                           latency_ms=now_ms() - t0)
            code_s, ctype, size_s = (p.stdout.strip().split("|") + ["", "", "0"])[:3]
            code = int(code_s or 0)
            raw = Path(tmp).read_bytes()
            with gzip.open(raw_dir / f"{row['id']}.html.gz", "wb", compresslevel=6) as g:
                g.write(raw)
            if code >= 400:
                oc = "blocked" if code in BLOCK_STATUS else "http_error"
                return rec(row, "curl", version, status=code, outcome=oc, error=f"HTTP {code}", bytes_in=len(raw),
                           latency_ms=now_ms() - t0)
            text = ""
            if "pdf" not in ctype.lower() and "image/" not in ctype.lower():
                text = html_to_text(raw)
            lat = now_ms() - t0
            oc = "ok" if text.strip() else "empty"
            return rec(row, "curl", version, status=code, outcome=oc, bytes_in=len(raw), text=text, latency_ms=lat,
                       error=None if oc == "ok" else f"content-type {ctype}")
        finally:
            Path(tmp).unlink(missing_ok=True)

    return run, version


# ---------------------------------------------------------------- tool: webfold (per process)

_robots_cache: dict[str, RobotFileParser | str] = {}
_robots_lock = threading.Lock()


def robots_allows(url: str, agent: str = "webfold") -> tuple[bool, str]:
    """Runner-side robots gate for the per-process modes (`webfold scrape` does
    NOT check robots.txt itself; `webfold bulk` does). RFC 9309 handling as in
    Webfold's own feature matrix: 4xx -> allow, 5xx -> disallow; network error
    -> allow (the scrape itself then reports the failure). Time not counted."""
    import requests

    sp = urlsplit(url)
    origin = f"{sp.scheme}://{sp.netloc}"
    with _robots_lock:
        cached = _robots_cache.get(origin)
    if cached is None:
        try:
            r = requests.get(origin + "/robots.txt", timeout=10, headers={"User-Agent": "bench/1.0"})
            if r.status_code >= 500:
                cached = "disallow"
            elif r.status_code >= 400:
                cached = "allow"
            else:
                rp = RobotFileParser()
                rp.parse(r.text.splitlines())
                cached = rp
        except Exception:  # noqa: BLE001
            cached = "allow"
        with _robots_lock:
            _robots_cache[origin] = cached
    if cached == "allow":
        return True, ""
    if cached == "disallow":
        return False, "robots.txt 5xx -> disallow (RFC 9309)"
    ok = cached.can_fetch(agent, url)  # type: ignore[union-attr]
    return ok, "" if ok else "disallowed by robots.txt"


def webfold_version(binpath: str) -> str:
    v = sh_version([binpath, "--version"])
    try:
        d = json.loads(subprocess.run([binpath, "doctor", "--json"], capture_output=True, text=True, timeout=20).stdout)
        return f"{v} build={d.get('build_profile')} git={str(d.get('git_head'))[:10]}"
    except Exception:  # noqa: BLE001
        return v


def classify_webfold_err(stderr: str) -> tuple[str, str]:
    s = stderr.strip()
    m = re.search(r"\[webfold: ([a-z_]+)\]", s)
    first = s.splitlines()[0][:240] if s else ""
    if m:
        cls = m.group(1)
        if cls == "blocked":
            return "blocked", first
        if cls == "empty_content":
            return "empty", first
        return "other", first
    if re.search(r"exit 28\b|deadline|timed out|timeout", s, re.I):
        return "timeout", first
    return "network_error", first


def make_webfold(args, native: bool):
    headless = args.tool == "webfold-headless"
    tool = "webfold-headless" if headless else ("webfold-native" if native else "webfold")
    binp = args.bin
    version = webfold_version(binp)

    def run(row):
        if args.robots:
            ok, why = robots_allows(row["url"])
            if not ok:
                return rec(row, tool, version, outcome="robots", error=why)
        if headless:
            # page scripts run: webfold's own in-process DOM/JS engine (`webfold headless run URL`, no Chromium,
            # no CDP). Prints Markdown; no HTTP status or timeout flag, so the hard timeout is the runner's.
            cmd = [binp, "headless", "run", row["url"]]
        else:
            cmd = [binp, "scrape", row["url"], "--recovery-json" if native else "--json", "--timeout", str(TIMEOUT_S)]
        t0 = now_ms()
        try:
            p = subprocess.run(cmd, capture_output=True, timeout=TIMEOUT_S)
        except subprocess.TimeoutExpired:
            return rec(row, tool, version, outcome="timeout", error="hard timeout", latency_ms=now_ms() - t0)
        lat = now_ms() - t0
        stderr = p.stderr.decode("utf-8", "replace")
        if p.returncode != 0:
            oc, err = classify_webfold_err(stderr)
            return rec(row, tool, version, outcome=oc, error=err, latency_ms=lat)
        if headless:
            text = p.stdout.decode("utf-8", "replace").strip()
            return rec(row, tool, version, outcome="ok" if text else "empty", text=text, latency_ms=lat,
                       bytes_in=None, error=None if text else "empty markdown")
        try:
            d = json.loads(p.stdout.decode("utf-8", "replace"))
        except Exception as e:  # noqa: BLE001
            return rec(row, tool, version, outcome="crash", error=f"unparsable output: {e}", latency_ms=lat)
        if native:
            o = d.get("outcome", {})
            text = o.get("markdown", "") or ""
            page = (d.get("observations") or {}).get("page") or {}
            status, bytes_in = page.get("status"), page.get("body_bytes")
            inner = None
            if status and status >= 400:
                oc = "blocked" if status in BLOCK_STATUS else "http_error"
                return rec(row, tool, version, status=status, outcome=oc, error=f"HTTP {status}", bytes_in=bytes_in,
                           latency_ms=lat)
        else:
            text = d.get("markdown", "") or ""
            # `status` is reported by builds that fetch with the native fetcher (PR "scrape --json": native fetch);
            # older builds shell out to `curl -sL` and do not expose it.
            status, bytes_in, inner = d.get("status"), d.get("bytes_html"), d.get("elapsed_ms")
            if status and status >= 400:
                oc = "blocked" if status in BLOCK_STATUS else "http_error"
                return rec(row, tool, version, status=status, outcome=oc, error=f"HTTP {status}", bytes_in=bytes_in,
                           latency_ms=lat, latency_inner_ms=inner)
            if not bytes_in:
                # plain `scrape` returns rc 0 + empty body for HTTP >= 400 (status not exposed)
                return rec(row, tool, version, outcome="http_error", error="empty body (HTTP>=400 or non-HTML); " + stderr[:120],
                           bytes_in=0, latency_ms=lat, latency_inner_ms=inner)
        oc = "ok" if text.strip() else "empty"
        return rec(row, tool, version, status=status, outcome=oc, bytes_in=bytes_in, text=text, latency_ms=lat,
                   latency_inner_ms=inner)

    return run, version, tool


# ---------------------------------------------------------------- tool: webfold-bulk (single process)


def run_bulk(args, rows, out_path: Path):
    binp = args.bin
    version = webfold_version(binp)
    work = Path(args.out) / "webfold-bulk-work"
    if work.exists():
        shutil.rmtree(work)
    work.mkdir(parents=True)
    urls_file = work / "input-urls.txt"
    urls_file.write_text("\n".join(r["url"] for r in rows) + "\n")
    bdir = work / "out"
    cmd = [binp, "bulk", str(urls_file), "--out", str(bdir), "--concurrency", str(args.concurrency), "--no-shuffle",
           "--timeout-ms", str(TIMEOUT_S * 1000), "--limit", str(len(rows))]
    t0 = time.time()
    p = subprocess.run(cmd, capture_output=True, text=True, timeout=args.bulk_wall_limit)
    wall = time.time() - t0
    (work / "stderr.txt").write_text(p.stderr)
    # bulk's urls.txt is the authoritative index -> URL mapping
    order = (bdir / "urls.txt").read_text().splitlines()
    by_idx = {i: u for i, u in enumerate(order)}
    row_by_url = {r["url"]: r for r in rows}
    done = {}
    with open(bdir / "manifest.csv", newline="") as f:
        for m in csv.DictReader(f):
            r = row_by_url[by_idx[int(m["index"])]]
            md = (bdir / m["file"]).read_text(encoding="utf-8", errors="replace")
            status = int(m["status"]) if m["status"].isdigit() else None
            oc = "ok" if md.strip() else "empty"
            done[r["id"]] = rec(r, "webfold-bulk", version, status=status, outcome=oc, bytes_in=int(m["html_bytes"] or 0),
                                text=md, latency_ms=float(m["fetch_ms"]), error=None)
    with open(bdir / "failures.csv", newline="") as f:
        for m in csv.DictReader(f):
            r = row_by_url[by_idx[int(m["index"])]]
            e = m["error"]
            mm = re.match(r"http (\d+)", e)
            if "no content extracted" in e:
                oc, st = "empty", (int(mm.group(1)) if mm else None)
            elif "robots" in e:
                oc, st = "robots", None  # NB: bulk also labels unreachable hosts this way (METHOD.md)
            elif mm:
                st = int(mm.group(1))
                oc = "blocked" if st in BLOCK_STATUS else "http_error"
            elif re.search(r"timed? ?out|deadline", e, re.I):
                oc, st = "timeout", None
            else:
                oc, st = "network_error", None
            done[r["id"]] = rec(r, "webfold-bulk", version, status=st, outcome=oc, error=e[:240])
    with open(out_path, "a", encoding="utf-8") as f:
        for r in rows:
            f.write(json.dumps(done.get(r["id"]) or rec(r, "webfold-bulk", version, outcome="crash", error="missing from bulk output")) + "\n")
    summ = json.loads((bdir / "summary.json").read_text())
    side = {"wall_clock_s": wall, "urls": len(rows), "concurrency": args.concurrency, "bulk_summary": summ,
            "pages_per_s_wall": len(rows) / wall, "cmd": cmd, "version": version}
    (Path(args.out) / "webfold-bulk.run.json").write_text(json.dumps(side, indent=1))
    print(f"bulk done in {wall:.1f}s: {summ}", file=sys.stderr)


# ---------------------------------------------------------------- tool: playwright


async def run_playwright(args, rows, write, prior_by_id=None):
    prior_by_id = prior_by_id or {}
    from playwright.async_api import async_playwright

    sem = asyncio.Semaphore(args.concurrency)
    async with async_playwright() as pw:
        state = {"browser": None}
        lock = asyncio.Lock()

        async def get_browser():
            async with lock:
                b = state["browser"]
                if b is None or not b.is_connected():
                    state["browser"] = await pw.chromium.launch(executable_path=CHROMIUM, args=["--no-sandbox"])
                return state["browser"]

        b0 = await get_browser()
        version = f"playwright {sys.modules['playwright'].__version__ if hasattr(sys.modules['playwright'], '__version__') else ''} chromium {b0.version}"
        try:
            from importlib.metadata import version as _v
            version = f"playwright {_v('playwright')} chromium {b0.version}"
        except Exception:  # noqa: BLE001
            pass

        async def attempt(row):
            if True:
                t0 = now_ms()
                ctx = None
                try:
                    async def work():
                        nonlocal ctx
                        br = await get_browser()
                        ctx = await br.new_context(user_agent=BASELINE_UA, viewport={"width": 1280, "height": 800},
                                                   locale="en-US")
                        page = await ctx.new_page()
                        resp = await page.goto(row["url"], wait_until="load", timeout=TIMEOUT_S * 1000)
                        status = resp.status if resp else None
                        # a client-side redirect right after `load` destroys the execution context:
                        # wait for the new document to load and read again (bounded)
                        for k in range(3):
                            try:
                                text = await page.evaluate("() => document.body ? document.body.innerText : ''")
                                html_len = len(await page.content())
                                break
                            except Exception as ee:  # noqa: BLE001
                                if k == 2 or not re.search(r"Execution context was destroyed|Unable to retrieve content", str(ee)):
                                    raise
                                await page.wait_for_load_state("load", timeout=10000)
                        return status, text, html_len

                    status, text, html_len = await asyncio.wait_for(work(), TIMEOUT_S)
                    lat = now_ms() - t0
                    if status and status >= 400:
                        oc = "blocked" if status in BLOCK_STATUS else "http_error"
                        r = rec(row, "playwright", version, status=status, outcome=oc, error=f"HTTP {status}", latency_ms=lat,
                                bytes_in=html_len)
                    else:
                        r = rec(row, "playwright", version, status=status, outcome="ok" if text.strip() else "empty",
                                text=text, latency_ms=lat, bytes_in=html_len)
                except (asyncio.TimeoutError, Exception) as e:  # noqa: BLE001
                    msg = str(e)
                    lat = now_ms() - t0
                    if isinstance(e, asyncio.TimeoutError) or "Timeout" in msg:
                        r = rec(row, "playwright", version, outcome="timeout", error=msg[:200] or "timeout", latency_ms=lat)
                    elif "net::ERR" in msg or "NS_ERROR" in msg:
                        r = rec(row, "playwright", version, outcome="network_error", error=msg.splitlines()[0][:200], latency_ms=lat)
                    else:
                        r = rec(row, "playwright", version, outcome="crash", error=msg.splitlines()[0][:200] if msg else repr(e), latency_ms=lat)
                finally:
                    if ctx is not None:
                        try:
                            await asyncio.wait_for(ctx.close(), 10)
                        except Exception:  # noqa: BLE001
                            pass
                return r

        async def one(row):
            async with sem:
                prior = prior_by_id.get(row["id"])
                r = await attempt(row)
                first, attempts = None, 1
                if prior is not None:
                    first, attempts = {"outcome": prior["outcome"], "error": prior.get("error"),
                                       "latency_ms": prior.get("latency_ms")}, 2
                elif r["outcome"] in TRANSIENT and args.retries > 0:
                    first = {"outcome": r["outcome"], "error": r.get("error"), "latency_ms": r.get("latency_ms")}
                    await asyncio.sleep(1.0)
                    r = await attempt(row)
                    attempts = 2
                r["attempts"], r["first_attempt"] = attempts, first
                write(r)

        await asyncio.gather(*(one(r) for r in rows))
        if state["browser"]:
            await state["browser"].close()



# ---------------------------------------------------------------- tool: webfold-engine (page scripts run)


async def run_webfold_engine(args, rows, write, prior_by_id=None):
    """Webfold WITH page-script execution = webfold's own in-process DOM/JS engine
    (`webfold headless serve`: Engine::goto_async fetches the page, builds the DOM and runs
    the page's supported inline scripts), driven over CDP by a Playwright client. The post-script
    DOM (`page.content()`) is converted to Markdown by `webfold md` (the same extractor the
    plain modes use), so the ONLY difference to plain `scrape` is that scripts ran.
    `webfold scrape --render` cannot be pointed at this server ("proxyServer is not supported by
    webfold's CDP subset"), hence the Playwright client. One server process per worker (the
    engine is behind a mutex: one process would serialise all pages); a worker restarts its
    server if the connection dies."""
    from playwright.async_api import async_playwright

    prior_by_id = prior_by_id or {}
    binp = args.bin
    version = webfold_version(binp) + " + headless serve (Engine::goto_async) via Playwright CDP client + `webfold md`"
    base_port = args.engine_port
    q: asyncio.Queue = asyncio.Queue()
    for r in rows:
        q.put_nowait(r)

    async def start_server(port):
        proc = await asyncio.create_subprocess_exec(binp, "headless", "serve", str(port), stdout=asyncio.subprocess.DEVNULL,
                                                    stderr=asyncio.subprocess.DEVNULL)
        for _ in range(100):
            try:
                _, w = await asyncio.open_connection("127.0.0.1", port)
                w.close()
                return proc
            except OSError:
                await asyncio.sleep(0.1)
        raise RuntimeError("headless serve did not start")

    async def to_md(html: str, url: str) -> str:
        fd, tmp = tempfile.mkstemp(prefix="wfb-eng-", suffix=".html")
        os.close(fd)
        try:
            Path(tmp).write_text(html, encoding="utf-8", errors="replace")
            p = await asyncio.create_subprocess_exec(binp, "md", tmp, url, "--json", stdout=asyncio.subprocess.PIPE,
                                                     stderr=asyncio.subprocess.DEVNULL)
            out, _ = await asyncio.wait_for(p.communicate(), 60)
            return json.loads(out.decode("utf-8", "replace")).get("markdown", "") or ""
        finally:
            Path(tmp).unlink(missing_ok=True)

    async def worker(i, pw):
        port = base_port + i
        proc = await start_server(port)
        browser = None
        try:
            while True:
                try:
                    row = q.get_nowait()
                except asyncio.QueueEmpty:
                    return

                async def attempt():
                    nonlocal proc, browser
                    if args.robots:
                        ok, why = await asyncio.get_running_loop().run_in_executor(None, robots_allows, row["url"])
                        if not ok:
                            return rec(row, "webfold-engine", version, outcome="robots", error=why)
                    t0 = now_ms()
                    try:
                        async def work():
                            nonlocal browser
                            if browser is None or not browser.is_connected():
                                browser = await pw.chromium.connect_over_cdp(f"ws://127.0.0.1:{port}", timeout=10000)
                            ctx = await browser.new_context()
                            try:
                                page = await ctx.new_page()
                                resp = await page.goto(row["url"], wait_until="load", timeout=TIMEOUT_S * 1000)
                                status = resp.status if resp else None
                                html = await page.content()
                                return status, html
                            finally:
                                try:
                                    await asyncio.wait_for(ctx.close(), 5)
                                except Exception:  # noqa: BLE001
                                    pass

                        status, html = await asyncio.wait_for(work(), TIMEOUT_S)
                        if status and status >= 400:
                            oc = "blocked" if status in BLOCK_STATUS else "http_error"
                            return rec(row, "webfold-engine", version, status=status, outcome=oc, error=f"HTTP {status}",
                                       bytes_in=len(html), latency_ms=now_ms() - t0)
                        md = await to_md(html, row["url"])
                        lat = now_ms() - t0
                        return rec(row, "webfold-engine", version, status=status, outcome="ok" if md.strip() else "empty",
                                   text=md, bytes_in=len(html), latency_ms=lat)
                    except (asyncio.TimeoutError, Exception) as e:  # noqa: BLE001
                        msg = str(e)
                        lat = now_ms() - t0
                        # server dead/hung -> restart it for the next URL
                        dead = proc.returncode is not None or isinstance(e, asyncio.TimeoutError) or "closed" in msg.lower()
                        if dead:
                            try:
                                proc.kill()
                                await proc.wait()
                            except Exception:  # noqa: BLE001
                                pass
                            browser = None
                            proc = await start_server(port)
                        if isinstance(e, asyncio.TimeoutError) or "Timeout" in msg:
                            return rec(row, "webfold-engine", version, outcome="timeout", error=msg[:200] or "timeout", latency_ms=lat)
                        if "net::ERR" in msg or "resolve" in msg.lower() or "connect" in msg.lower():
                            return rec(row, "webfold-engine", version, outcome="network_error", error=msg.splitlines()[0][:200] if msg else repr(e), latency_ms=lat)
                        return rec(row, "webfold-engine", version, outcome="crash", error=(msg.splitlines()[0][:200] if msg else repr(e)), latency_ms=lat)

                r = await attempt()
                first, attempts = None, 1
                prior = prior_by_id.get(row["id"])
                if prior is not None:
                    first, attempts = {"outcome": prior["outcome"], "error": prior.get("error"), "latency_ms": prior.get("latency_ms")}, 2
                elif r["outcome"] in TRANSIENT and args.retries > 0:
                    first = {"outcome": r["outcome"], "error": r.get("error"), "latency_ms": r.get("latency_ms")}
                    await asyncio.sleep(1.0)
                    r = await attempt()
                    attempts = 2
                r["attempts"], r["first_attempt"] = attempts, first
                write(r)
        finally:
            try:
                proc.kill()
            except Exception:  # noqa: BLE001
                pass

    async with async_playwright() as pw:
        await asyncio.gather(*(worker(i, pw) for i in range(args.concurrency)))


# ---------------------------------------------------------------- tools: trafilatura / readability (offline)


def _extract_worker(job):
    """Runs in a worker process. job = (tool, id, html_gz_path). Returns (text, ms, err)."""
    import signal

    tool, rid, path = job[:3]
    extra = job[3] if len(job) > 3 else None

    def _alarm(*_):
        raise TimeoutError("extraction exceeded %ss" % TIMEOUT_S)

    signal.signal(signal.SIGALRM, _alarm)
    signal.alarm(TIMEOUT_S)
    try:
        raw = gzip.open(path, "rb").read()
        t0 = time.perf_counter()
        if tool == "webfold-md":
            # offline control: the SAME webfold extractor (`webfold md`) on the curl-fetched raw HTML
            # (no page scripts run, no extra traffic). extra = (binary, url)
            import tempfile as _tf
            binp, url = extra
            from bs4 import UnicodeDammit
            # `webfold md FILE` requires a UTF-8 file (the fetch path transcodes by charset itself),
            # so transcode here; without this 21 non-UTF-8 pages were spurious 'crash' rows.
            try:
                raw.decode("utf-8")  # already UTF-8: no charset sniffing (UnicodeDammit on a 2 MB page can exceed the 30 s alarm)
            except UnicodeDecodeError:
                raw = (UnicodeDammit(raw).unicode_markup or raw.decode("utf-8", "replace")).encode("utf-8")
            with _tf.NamedTemporaryFile(prefix="wfb-md-", suffix=".html", delete=False) as tf:
                tf.write(raw)
                tmp = tf.name
            t0 = time.perf_counter()
            try:
                p = subprocess.run([binp, "md", tmp, url, "--json"], capture_output=True, timeout=TIMEOUT_S)
            finally:
                os.unlink(tmp)
            text = json.loads(p.stdout.decode("utf-8", "replace")).get("markdown", "") if p.returncode == 0 else ""
            if p.returncode != 0:
                raise RuntimeError(f"webfold md rc={p.returncode}: {p.stderr.decode('utf-8','replace')[:120]}")
            return text or "", (time.perf_counter() - t0) * 1000, None
        if tool == "trafilatura":
            import trafilatura
            from bs4 import UnicodeDammit

            html = UnicodeDammit(raw).unicode_markup or raw.decode("utf-8", "replace")
            text = trafilatura.extract(html) or ""
        else:
            from bs4 import BeautifulSoup
            from readability import Document

            doc = Document(raw)
            summary = doc.summary(html_partial=True)
            text = BeautifulSoup(summary, "lxml").get_text("\n")
        return text, (time.perf_counter() - t0) * 1000, None
    except TimeoutError as e:
        return "", TIMEOUT_S * 1000.0, f"timeout: {e}"
    except Exception as e:  # noqa: BLE001
        return "", 0.0, f"{type(e).__name__}: {e}"[:200]
    finally:
        signal.alarm(0)


def run_extractor(args, rows, write):
    from importlib.metadata import version as _v

    tool = args.tool
    if tool == "webfold-md":
        version = webfold_version(args.bin) + " `md` (extraction only, on curl-fetched HTML)"
    else:
        version = f"{'trafilatura' if tool == 'trafilatura' else 'readability-lxml'} {_v('trafilatura' if tool == 'trafilatura' else 'readability-lxml')} (extraction only, on curl-fetched HTML)"
    src = Path(args.html_from)
    curl = {r["id"]: r for r in map(json.loads, open(src / "curl.jsonl", encoding="utf-8"))}
    jobs, skipped = [], []
    for r in rows:
        c = curl.get(r["id"])
        p = src / "raw" / f"{r['id']}.html.gz"
        if c is None or c["outcome"] in ("timeout", "network_error", "http_error", "blocked") or not p.exists():
            skipped.append((r, c))
        else:
            jobs.append((r, (tool, r["id"], str(p), (args.bin, r["url"]))))
    for r, c in skipped:  # inherit the curl fetch failure; nothing to extract
        write(rec(r, tool, version, outcome=(c or {}).get("outcome", "crash"), status=(c or {}).get("status"),
                  error="inherited from curl fetch: " + str((c or {}).get("error"))))
    by_id = {r["id"]: r for r, _ in jobs}
    with cf.ProcessPoolExecutor(max_workers=args.concurrency) as ex:
        futs = {ex.submit(_extract_worker, j): r for r, j in jobs}
        for fut in cf.as_completed(futs):
            r = futs[fut]
            text, ms, err = fut.result()
            c = curl[r["id"]]
            if err:
                oc = "timeout" if err.startswith("timeout") else "crash"
            else:
                oc = "ok" if text.strip() else "empty"
            write(rec(r, tool, version, status=c.get("status"), outcome=oc, error=err, text=text, latency_ms=ms,
                      bytes_in=c.get("bytes_in")))


# ---------------------------------------------------------------- main


def main():
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--tool", required=True,
                    choices=["webfold", "webfold-native", "webfold-bulk", "webfold-headless", "webfold-engine", "webfold-md", "curl", "playwright", "trafilatura", "readability"])
    ap.add_argument("--out", required=True, help="results directory (created)")
    ap.add_argument("--dataset", default=str(DEFAULT_DATASET))
    ap.add_argument("--bin", default="/home/user/bin/webfold-snapshot", help="webfold binary (use a release build for latency)")
    ap.add_argument("--concurrency", type=int, default=8)
    ap.add_argument("--sample", type=int, default=0, help="random subset of N URLs (with --seed)")
    ap.add_argument("--seed", type=int, default=1337)
    ap.add_argument("--limit", type=int, default=0, help="first N ids after sampling (smoke tests)")
    ap.add_argument("--html-from", help="results dir of a curl run (trafilatura/readability)")
    ap.add_argument("--no-robots", dest="robots", action="store_false",
                    help="disable the runner-side robots.txt gate for `webfold`/`webfold-native` (bulk always checks)")
    ap.add_argument("--engine-port", type=int, default=9400, help="webfold-engine: first `headless serve` port (one per worker)")
    ap.add_argument("--retries", type=int, default=1, help="retries for transient failures (timeout/network_error) only; same for every tool")
    ap.add_argument("--retry-failed", action="store_true",
                    help="re-run ONLY the records of an existing <tool>.jsonl whose outcome is timeout/network_error (attempt 2, no further retries)")
    ap.add_argument("--bulk-wall-limit", type=int, default=7200)
    ap.add_argument("--reparse-curl", action="store_true",
                    help="regenerate curl.jsonl text from the stored raw HTML (no network); for records made before an html_to_text fix")
    ap.set_defaults(robots=True)
    args = ap.parse_args()

    out = Path(args.out)
    out.mkdir(parents=True, exist_ok=True)
    rows = load_dataset(args.dataset)
    if args.sample:
        ids = sorted(r["id"] for r in rows)
        keep = set(random.Random(args.seed).sample(ids, args.sample))
        rows = [r for r in rows if r["id"] in keep]
    if args.limit:
        rows = rows[: args.limit]
    out_path = out / f"{args.tool}.jsonl"
    if args.reparse_curl:
        recs = [json.loads(l) for l in open(out / "curl.jsonl", encoding="utf-8")]
        n_changed = 0
        for r in recs:
            p = out / "raw" / f"{r['id']}.html.gz"
            if r["outcome"] in ("ok", "empty") and p.exists():
                raw = gzip.open(p, "rb").read()
                if "pdf" in (r.get("error") or "").lower() or raw[:5] == b"%PDF-":
                    text = ""
                else:
                    text = html_to_text(raw)
                oc = "ok" if text.strip() else "empty"
                if text != r["text"]:
                    n_changed += 1
                r.update(text=text, outcome=oc, text_chars=len(text))
        with open(out / "curl.jsonl", "w", encoding="utf-8") as f:
            for r in recs:
                f.write(json.dumps(r, ensure_ascii=False) + "\n")
        print(f"reparsed curl.jsonl: {n_changed} records changed", file=sys.stderr)
        return
    prior_by_id: dict = {}
    if args.retry_failed and out_path.exists():
        recs_all = [json.loads(l) for l in open(out_path, encoding="utf-8") if l.strip()]
        keep = [r for r in recs_all if r["outcome"] not in TRANSIENT or r.get("attempts", 1) >= 2]
        prior_by_id = {r["id"]: r for r in recs_all if r["outcome"] in TRANSIENT and r.get("attempts", 1) < 2}
        with open(out_path, "w", encoding="utf-8") as f:
            for r in keep:
                f.write(json.dumps(r, ensure_ascii=False) + "\n")
        print(f"retry-failed: {len(prior_by_id)} transient records to re-run", file=sys.stderr)
    done_ids = set()
    if out_path.exists():
        done_ids = {json.loads(l)["id"] for l in open(out_path, encoding="utf-8") if l.strip()}
    todo = [r for r in rows if r["id"] not in done_ids]
    print(f"{args.tool}: {len(rows)} selected, {len(done_ids)} already done, {len(todo)} to run, concurrency {args.concurrency}",
          file=sys.stderr)
    if not todo:
        return

    counter = {"n": 0}
    fh = open(out_path, "a", encoding="utf-8")

    def write(r):
        with _write_lock:
            fh.write(json.dumps(r, ensure_ascii=False) + "\n")
            fh.flush()
            counter["n"] += 1
            if counter["n"] % 25 == 0:
                print(f"  {counter['n']}/{len(todo)}", file=sys.stderr)

    try:
        if args.tool == "webfold-bulk":
            fh.close()
            run_bulk(args, todo, out_path)
        elif args.tool == "webfold-engine":
            asyncio.run(run_webfold_engine(args, todo, write, prior_by_id))
        elif args.tool == "playwright":
            asyncio.run(run_playwright(args, todo, write, prior_by_id))
        elif args.tool in ("trafilatura", "readability", "webfold-md"):
            run_extractor(args, todo, write)
        else:
            if args.tool == "curl":
                fn, _ = make_curl(args)
            else:
                fn, _, _ = make_webfold(args, native=(args.tool == "webfold-native"))

            def safe(r):
                try:
                    write(with_retry(fn, r, args.retries, prior_by_id.get(r["id"])))
                except Exception as e:  # noqa: BLE001
                    write(rec(r, args.tool, "?", outcome="crash", error=f"{type(e).__name__}: {e}"[:200]))

            with cf.ThreadPoolExecutor(max_workers=args.concurrency) as ex:
                list(ex.map(safe, todo))
    finally:
        try:
            fh.close()
        except Exception:  # noqa: BLE001
            pass


if __name__ == "__main__":
    main()
