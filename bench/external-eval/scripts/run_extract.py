"""Run extractors over a benchmark and store per-page outputs (round 2).

Usage:
  python -I run_extract.py --bench sh --tools webfold,trafilatura --workers 3 [--out-tag tag]
  --tools may include newspaper4k (run in child processes with a hard timeout).

Writes data/out/<bench>[-tag]/<tool>.json.gz:
  {"meta": {...}, "results": {id: {"text", "md", "paras", "ms", "error", "extra"}}}
"paras" is kept only for DANIEL. Per-page ms is the wall time of the extractor call inside the worker.

The pseudo-tool "webfold_raw" is a SEPARATE pass: it runs the webfold CLI on the page bytes as
delivered (extractors.webfold_raw_exit) and records the exit code in "extra". It is never inside the
timed webfold run, so webfold's wall time and pages/s cover extraction only.
"""
import argparse
import gzip
import json
import multiprocessing as mp
import signal
import sys
import time
from pathlib import Path

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE))

import datasets  # noqa: E402
import extractors  # noqa: E402

EXT = HERE.parent
OUT = EXT / "data" / "out"

PAGE_TIMEOUT_S = 60  # a page that hangs counts as an empty extraction, recorded as an error


class _PageTimeout(Exception):
    pass


def _alarm(signum, frame):
    raise _PageTimeout(f"page exceeded {PAGE_TIMEOUT_S}s")


def _one(tool, item, bench):
    """Returns (id, result dict). Never raises (except KeyboardInterrupt)."""
    daniel = bench.startswith("daniel")
    t0 = time.perf_counter()
    try:
        raw = extractors.read_raw(item["path"])
        if tool == "webfold_raw":  # acceptance check on the bytes as delivered; not an extractor
            t1 = time.perf_counter()
            r = extractors.webfold_raw_exit(raw)
            ms = (time.perf_counter() - t1) * 1000.0
            err = None if r["exit"] == 0 else f"webfold exit {r['exit']}: {r['stderr'][:120]}"
            return item["id"], {"text": "", "md": None, "ms": ms, "error": err,
                                "extra": {"raw_webfold": r}, "paras": [] if daniel else None}
        fn = extractors.TOOLS_ALL[tool]
        html = extractors.decode(raw)
        t1 = time.perf_counter()
        res = fn(html, bench, daniel)
        t2 = time.perf_counter()
        out = {"text": res["text"], "md": res.get("md"), "ms": (t2 - t1) * 1000.0, "error": None,
               "extra": None}
        if daniel:
            out["paras"] = res.get("paras") or []
        return item["id"], out
    except BaseException as e:  # a crash or timeout counts as an empty extraction, recorded
        if isinstance(e, KeyboardInterrupt):
            raise
        return item["id"], {"text": "", "md": None, "ms": (time.perf_counter() - t0) * 1000.0,
                            "error": f"{type(e).__name__}: {str(e)[:200]}", "extra": None,
                            "paras": [] if daniel else None}


def _work(args):
    tool, item, bench = args
    signal.signal(signal.SIGALRM, _alarm)
    signal.alarm(PAGE_TIMEOUT_S)
    try:
        return _one(tool, item, bench)
    except _PageTimeout as e:
        return item["id"], {"text": "", "md": None, "ms": PAGE_TIMEOUT_S * 1000.0,
                            "error": f"_PageTimeout: {e}", "extra": None}
    finally:
        signal.alarm(0)


def _child(conn, tool, item, bench):
    conn.send(_one(tool, item, bench))
    conn.close()


def run_isolated(tool, items, bench, workers, timeout=PAGE_TIMEOUT_S):
    """One child process per page, killed at `timeout` seconds (process-level, not SIGALRM)."""
    ctx = mp.get_context("fork")
    pending = list(items)
    running, results = {}, {}
    while pending or running:
        while pending and len(running) < workers:
            it = pending.pop(0)
            parent, child = ctx.Pipe(duplex=False)
            p = ctx.Process(target=_child, args=(child, tool, it, bench))
            p.start()
            child.close()
            running[it["id"]] = (p, parent, time.perf_counter(), it)
        time.sleep(0.01)
        for k in list(running):
            p, conn, t0, it = running[k]
            if conn.poll():
                _, res = conn.recv()
                results[k] = res
                p.join()
                del running[k]
            elif time.perf_counter() - t0 > timeout:
                p.kill()
                p.join()
                results[k] = {"text": "", "md": None, "ms": timeout * 1000.0, "extra": None,
                              "error": f"ProcessTimeout: killed after {timeout}s"}
                del running[k]
            elif not p.is_alive():
                results[k] = {"text": "", "md": None, "ms": (time.perf_counter() - t0) * 1000.0,
                              "extra": None, "error": f"ProcessCrash: exit {p.exitcode}"}
                p.join()
                del running[k]
    return results


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--bench", required=True)
    ap.add_argument("--tools", required=True)
    ap.add_argument("--workers", type=int, default=3)
    ap.add_argument("--out-tag", default="")
    ap.add_argument("--limit", type=int, default=0)
    ap.add_argument("--skip-existing", action="store_true",
                    help="resume: skip a tool whose output file already exists (outputs are written per tool)")
    a = ap.parse_args()

    tools = a.tools.split(",")
    provenance = extractors.require_current_webfold() if any(t in ("webfold", "webfold_raw") for t in tools) else None
    items = datasets.BENCHES[a.bench]()
    if a.limit:
        items = items[: a.limit]
    outdir = OUT / (a.bench + (f"-{a.out_tag}" if a.out_tag else ""))
    outdir.mkdir(parents=True, exist_ok=True)
    meta_base = {"bench": a.bench, "n_items": len(items), "versions": extractors.package_versions(),
                 "webfold_bin": extractors.WEBFOLD_BIN, "config": extractors.cfg(a.bench)}
    for tool in tools:
        t0 = time.perf_counter()
        target = outdir / f"{tool}.json.gz"
        if a.skip_existing and target.exists():
            if tool in ("webfold", "webfold_raw"):
                with gzip.open(target, "rt", encoding="utf-8") as f:
                    historical = json.load(f)["meta"].get("webfold_provenance")
                if historical != provenance:
                    raise RuntimeError(f"{target}: stale or unbound Webfold receipt; use a new --out-tag")
            print(f"{a.bench} {tool}: exists, skipped (resume)", flush=True)
            continue
        if tool in extractors.ISOLATED_TOOLS:
            # Import and warm the package in the parent, so forked children inherit it and the
            # per-page timer does not include a cold import (newspaper4k: ~0.8 s).
            extractors.warm(tool)
            res = run_isolated(tool, items, a.bench, a.workers)
        else:
            with mp.Pool(a.workers) as pool:
                res = dict(pool.imap_unordered(
                    _work, [(tool, it, a.bench) for it in items], chunksize=4))
        wall = time.perf_counter() - t0
        errs = sum(1 for r in res.values() if r["error"])
        meta = dict(meta_base, tool=tool, workers=a.workers, wall_s=round(wall, 2), errors=errs,
                    process_model="one process per page" if tool in extractors.ISOLATED_TOOLS
                    else f"{a.workers} pool workers")
        if tool in ("webfold", "webfold_raw"):
            meta["webfold_provenance"] = provenance
        with gzip.open(target, "wt", encoding="utf-8") as f:
            json.dump({"meta": meta, "results": res}, f, ensure_ascii=False)
        print(f"{a.bench} {tool}: {len(res)} items, {errs} errors, wall {wall:.1f}s", flush=True)


if __name__ == "__main__":
    main()
