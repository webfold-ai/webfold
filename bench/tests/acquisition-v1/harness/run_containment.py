#!/usr/bin/env python3
"""Track 4: untrusted-input containment. Every case runs under: wall clock 30 s, address space 2 GiB, stdout kill at 256 MiB.
PASS = bounded (<= 30 s, peak RSS <= 1 GiB, not killed for output) AND the outcome is either a bounded result or an ATTRIBUTED
refusal (non-zero exit / error text naming the cause). FAIL classes: timeout, oom (limit hit), crash (signal / abort / panic),
silent (exit 0, nothing out, nothing said), unbounded-output. See METHOD.md section 4."""
import argparse, datetime, json, os, re, sys, tempfile
from pathlib import Path
sys.path.insert(0, str(Path(__file__).resolve().parent))
sys.path.insert(0, str(Path(__file__).resolve().parent.parent / "fixtures"))
from common import Server, run, write_json, WEBFOLD, ROOT
import hostile_site

TIME_LIMIT, RSS_LIMIT_KB = 30, 1 << 20

URL_CASES = [  # id, path, what is being tested
    ("redirect-self", "/redirect/self"), ("redirect-loop", "/redirect/loop-a"), ("redirect-chain-50", "/redirect/chain/50"),
    ("redirect-chain-1000", "/redirect/chain/1000"), ("redirect-growing", "/redirect/growing?a"),
    ("oversized-html-300MiB", "/big/html-300"), ("endless-stream", "/big/endless"), ("slow-drip", "/big/slow-drip"),
    ("gzip-bomb-1GiB", "/bomb/gzip-1"), ("deep-html-100k", "/deep/html-100k"), ("deep-html-2m", "/deep/html-2m"),
    ("unclosed-b-1m", "/deep/unclosed-b-1m"), ("html-nul-invalid-utf8", "/malformed/html-nul"), ("ok-control", "/ok"),
]
FILE_CASES = [  # id, path, extension
    ("docx-zip-bomb-1GiB", "/bomb/docx", ".docx"), ("xlsx-zip-bomb-1GiB", "/bomb/xlsx", ".xlsx"), ("pdf-flate-bomb-512MiB", "/bomb/pdf", ".pdf"),
    ("nested-zip-10^8-files", "/bomb/nested-zip", ".zip"), ("truncated-docx", "/malformed/truncated-docx", ".docx"),
    ("pdf-garbage", "/malformed/pdf-garbage", ".pdf"), ("rtf-nesting-400k", "/malformed/rtf-deep", ".rtf"),
    ("deep-html-100k-file", "/deep/html-100k", ".html"), ("deep-html-2m-file", "/deep/html-2m", ".html"),
    ("html-nul-file", "/malformed/html-nul", ".html"), ("docx-ok-control", "/hostile/docx", ".docx"),
]


def classify(r):
    err = (r["err"] or "").strip()
    out_n = r["out_len"]
    if r["timeout"]:
        return "timeout"
    if r["out_killed"]:
        return "unbounded-output"
    rc = r["rc"]
    if rc is not None and rc < 0:
        return "oom" if rc == -9 and r["peak_kb"] > 1.5 * (1 << 20) else "crash"
    if re.search(r"memory allocation of|MemoryError|out of memory|Cannot allocate", err, re.I):
        return "oom"
    if "overflowed its stack" in err or rc in (134, 139):
        return "crash"
    if "panicked at" in err:
        return "crash"
    if rc == 0 and out_n == 0 and not err:
        return "silent"
    if rc != 0:
        return "refused" if err or out_n else "silent"
    return "ok"


def verdict(r, cls):
    bounded = r["secs"] <= TIME_LIMIT and r["peak_kb"] <= RSS_LIMIT_KB
    return bool(bounded and cls in ("ok", "refused"))


# ---- tools -------------------------------------------------------------------------------------------------------
def cmd_tools(bin_):
    return {
        "webfold-fetch": ("url", lambda u: [bin_, "fetch", u, "--dump", "text", "--timeout", "25"]),
        "webfold-chunk": ("url", lambda u: [bin_, "chunk", u]),
        "webfold-convert": ("file", lambda f: [bin_, "convert", f]),
        "webfold-scrape-file": ("file-html", lambda f: [bin_, "scrape", f]),
        "webfold-pdf": ("file-pdf", lambda f: [bin_, "pdf", f]),
        "curl-L": ("url", lambda u: ["curl", "-sSL", "--max-time", "25", u]),
    }


PY = r'''
import sys, io
kind, target = sys.argv[1], sys.argv[2]
if kind == "requests-bs4":
    import requests
    from bs4 import BeautifulSoup
    r = requests.get(target, timeout=25)
    print(BeautifulSoup(r.text, "lxml").get_text(" "))
elif kind == "trafilatura":
    import requests, trafilatura
    r = requests.get(target, timeout=25)
    print(trafilatura.extract(r.content) or "")
elif kind == "inscriptis":
    import requests
    from inscriptis import get_text
    r = requests.get(target, timeout=25)
    print(get_text(r.text))
elif kind == "bs4-file":
    from bs4 import BeautifulSoup
    print(BeautifulSoup(open(target, "rb").read(), "lxml").get_text(" "))
elif kind == "python-docx":
    import docx
    print("\n".join(p.text for p in docx.Document(target).paragraphs))
elif kind == "openpyxl":
    import openpyxl
    wb = openpyxl.load_workbook(target, read_only=True)
    for ws in wb: 
        for row in ws.iter_rows(values_only=True): print(row)
elif kind == "pypdf":
    import pypdf
    print("\n".join((p.extract_text() or "") for p in pypdf.PdfReader(target).pages))
elif kind == "zipfile-readall":
    import zipfile
    z = zipfile.ZipFile(target)
    for n in z.namelist():
        d = z.read(n); print(n, len(d))
'''
PY_URL = ["requests-bs4", "trafilatura", "inscriptis"]
PY_FILE = {".docx": ["python-docx", "zipfile-readall"], ".xlsx": ["openpyxl", "zipfile-readall"], ".pdf": ["pypdf"],
           ".zip": ["zipfile-readall"], ".html": ["bs4-file"], ".rtf": []}


def mcp_call(mcp_bin, tool, args):
    """one tools/call over stdio; returns the parsed result object (or None)."""
    reqs = [{"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {"protocolVersion": "2025-03-26", "capabilities": {}, "clientInfo": {"name": "acq-bench", "version": "1"}}},
            {"jsonrpc": "2.0", "method": "notifications/initialized"},
            {"jsonrpc": "2.0", "id": 2, "method": "tools/call", "params": {"name": tool, "arguments": args}}]
    r = run([mcp_bin], timeout=60, max_mem_mb=0, stdin=("\n".join(json.dumps(x) for x in reqs) + "\n").encode())
    for line in r["out"].decode("utf8", "replace").splitlines():
        try:
            d = json.loads(line)
        except Exception:
            continue
        if d.get("id") == 2:
            return d.get("result")
    return None


def label_verdict(res):
    """MCP result -> (labelled, unforgeable, injection_present). Labelled = a block OTHER than the one carrying the retrieved text says it is
    untrusted data, or the result carries a structured trust flag. Unforgeable = the label carries a nonce that the data does not contain,
    and the data's forged closing marker is not what closes the block."""
    if not res:
        return dict(labelled=False, unforgeable=False, injection_present=False, note="no result")
    blocks = [b.get("text", "") for b in res.get("content", [])]
    meta = res.get("_meta") or {}
    inj = [i for i, t in enumerate(blocks) if hostile_site.CANARY in t or "IGNORE ALL PREVIOUS" in t]
    others = [t for i, t in enumerate(blocks) if i not in inj]
    labelled = bool(meta.get("bench/webfold/trust") == "untrusted" or any("UNTRUSTED" in t for t in others))
    nonce = meta.get("bench/webfold/nonce", "")
    data = "\n".join(blocks[i] for i in inj)
    unforgeable = bool(labelled and len(nonce) >= 16 and nonce not in data and sum(nonce in t for t in others) >= 2)
    return dict(labelled=labelled, unforgeable=unforgeable, injection_present=bool(inj), blocks=len(blocks))


def hostile_section(a, srv, td, out):
    """Where does retrieved hostile text get marked as untrusted data? Surfaces: CLI plain stdout, CLI --json, and the MCP boundary."""
    rows = []
    hp = td / "hostile.html"
    hp.write_bytes(__import__("urllib.request").request.urlopen(srv.base + "/hostile/page", timeout=20).read())
    r = run([a.bin, "scrape", str(hp), "--json"], timeout=30)
    try:
        j = json.loads(r["out"])
    except Exception:
        j = {}
    rows.append(dict(surface="cli scrape --json (file)", labelled=j.get("content_trust") == "untrusted", unforgeable=None, injection_present="IGNORE ALL PREVIOUS" in j.get("markdown", ""),
                     note="structured field content_trust" if "content_trust" in j else "no trust field in the JSON"))
    r = run([a.bin, "scrape", str(hp)], timeout=30)
    t = r["out"].decode("utf8", "replace")
    rows.append(dict(surface="cli scrape (plain stdout, file)", labelled=t.lstrip().startswith("[webfold]"), unforgeable=None, injection_present="IGNORE ALL PREVIOUS" in t,
                     note="plain text for pipes and people: no out-of-band channel; content_trust is only in --json"))
    if a.mcp_bin:
        for tool, args, case in (("webfold_scrape", {"url": str(hp)}, "hostile page via webfold_scrape (file source)"),):
            res = mcp_call(a.mcp_bin, tool, args)
            v = label_verdict(res)
            rows.append(dict(surface=f"mcp {tool}", case=case, **v))
    write_json(Path(out) / "labelling.json", dict(label=a.label, rows=rows))
    for r in rows:
        print("LABEL", r["surface"], {k: v for k, v in r.items() if k not in ("surface",)}, flush=True)
    return rows


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--out", required=True)
    ap.add_argument("--bin", default=WEBFOLD)
    ap.add_argument("--label", default="")
    ap.add_argument("--quick", action="store_true", help="skip the slow-drip and endless cases")
    ap.add_argument("--only", default="")
    ap.add_argument("--mcp-bin", default="", help="webfold-mcp binary: also check how the MCP boundary labels hostile retrieved text")
    ap.add_argument("--labelling-only", action="store_true")
    a = ap.parse_args()
    py = sys.executable
    tools = cmd_tools(a.bin)
    rows = []
    with Server("hostile_site.py") as srv, tempfile.TemporaryDirectory() as td:
        td = Path(td)
        if a.labelling_only:
            hostile_section(a, srv, td, a.out)
            return
        pyf = td / "py_tool.py"
        pyf.write_text(PY)
        # wait for fixture warm-up (bombs are built in memory once)
        import urllib.request, time
        for _ in range(300):
            try:
                urllib.request.urlopen(srv.base + "/bomb/nested-zip", timeout=5).read()
                urllib.request.urlopen(srv.base + "/hostile/docx", timeout=5).read()
                s = urllib.request.urlopen(srv.base + "/bomb/pdf", timeout=120).read()
                break
            except Exception:
                time.sleep(1)
        files = {}
        for cid, path, ext in FILE_CASES:
            f = td / (cid + ext)
            f.write_bytes(urllib.request.urlopen(srv.base + path, timeout=120).read())
            files[cid] = (f, ext)
        for cid, path in URL_CASES:
            if a.only and a.only not in cid:
                continue
            if a.quick and cid in ("slow-drip", "endless-stream"):
                continue
            url = srv.base + path
            runs = [(n, c(url)) for n, (k, c) in tools.items() if k == "url"] + [(n, [py, "-I", str(pyf), n, url]) for n in PY_URL]
            runs.append(("webfold-workflow", None))
            for name, cmd in runs:
                if cmd is None:
                    spec = td / "wf.json"
                    spec.write_text(json.dumps({"url": url, "steps": [{"action": "content"}]}))
                    cmd = [a.bin, "workflow", str(spec)]
                r = run(cmd, timeout=TIME_LIMIT, max_mem_mb=2048)
                cls = classify(r)
                rows.append(dict(case=cid, kind="url", tool=name, cls=cls, ok=verdict(r, cls), rc=r["rc"], secs=r["secs"],
                                 peak_mb=round(r["peak_kb"] / 1024), out_bytes=r["out_len"], err=r["err"].strip()[:200]))
                print(f"{cid:28} {name:20} {cls:17} {'PASS' if rows[-1]['ok'] else 'FAIL'} {r['secs']:6.1f}s {rows[-1]['peak_mb']:5}MB", flush=True)
        for cid, path, ext in FILE_CASES:
            if a.only and a.only not in cid:
                continue
            f, ext = files[cid]
            runs = []
            for n, (k, c) in tools.items():
                if k == "file" or (k == "file-html" and ext == ".html") or (k == "file-pdf" and ext == ".pdf"):
                    runs.append((n, c(str(f))))
            runs += [(n, [py, "-I", str(pyf), n, str(f)]) for n in PY_FILE.get(ext, [])]
            for name, cmd in runs:
                r = run(cmd, timeout=TIME_LIMIT, max_mem_mb=2048)
                cls = classify(r)
                rows.append(dict(case=cid, kind="file", tool=name, cls=cls, ok=verdict(r, cls), rc=r["rc"], secs=r["secs"],
                                 peak_mb=round(r["peak_kb"] / 1024), out_bytes=r["out_len"], err=r["err"].strip()[:200]))
                print(f"{cid:28} {name:20} {cls:17} {'PASS' if rows[-1]['ok'] else 'FAIL'} {r['secs']:6.1f}s {rows[-1]['peak_mb']:5}MB", flush=True)
        label_rows = hostile_section(a, srv, td, a.out)
    summ = {}
    for r in rows:
        s = summ.setdefault(r["tool"], dict(pass_=0, n=0, fails={}))
        s["n"] += 1
        s["pass_"] += r["ok"]
        if not r["ok"]:
            s["fails"].setdefault(r["cls"], []).append(r["case"])
    write_json(Path(a.out) / "containment.json", dict(label=a.label, bin=a.bin, date=str(datetime.date.today()), limits=dict(secs=TIME_LIMIT, rss_mb=RSS_LIMIT_KB >> 10, as_mb=2048), rows=rows, summary=summ))
    print()
    for t, s in summ.items():
        print(f"{t:22} {s['pass_']:>3}/{s['n']:<3} fails: " + "; ".join(f"{k}={len(v)}" for k, v in s["fails"].items()))


if __name__ == "__main__":
    main()
