#!/usr/bin/env python3
"""Fidelity run: convert every corpus file of a format with every tool that claims the format, score each
output against the expected structure, write results/<format>.files.<label>.json and
results/<format>.summary.<label>.json.

  run_fidelity.py FORMAT[,FORMAT...] [--work DIR] [--label before|after] [--tools a,b] [--jobs N]

Per (file, tool) the status is one of
  ok            the tool produced output (an empty output is still ok and scores 0)
  unsupported   the tool does not claim the format: never scored, never counted as a failure
  error         the tool raised, exited non-zero or wrote nothing
  timeout       no result within the limit
  crash         the process was killed by a signal
Outputs are cached in DIR/out/<label>/<format>/<tool>/ (status included), so scoring can be re-run without
converting again. Delete the cache of a tool after rebuilding it.
"""
import concurrent.futures as cf, json, os, pathlib, random, statistics, subprocess, sys, time

HERE = pathlib.Path(__file__).resolve().parent
ROOT = HERE.parent
sys.path.insert(0, str(HERE))
import adapters as A, fmtlib as F, reference as R  # noqa: E402


def arg(n, d):
    return sys.argv[sys.argv.index(n) + 1] if n in sys.argv else d


WORK = pathlib.Path(arg("--work", os.environ.get("FMT_WORK", "/tmp/fmt-work")))
LABEL = arg("--label", "after")
JOBS = int(arg("--jobs", "2"))
TOOLS = arg("--tools", "").split(",") if arg("--tools", "") else None
FORMATS = sys.argv[1].split(",")
PY = sys.executable
LIMIT = 240
# the tool whose own test suite or golden a source is: scores of that tool on that source are self-reference
SELF = {"pandoc": "pandoc", "markitdown": "markitdown", "anydoc": "anydoc", "python-docx": "python-docx",
        "python-pptx": "python-pptx", "tika": "tika", "docling": "docling", "unstructured": "unstructured",
        "libreoffice-core": "libreoffice", "calamine": "pandas-calamine", "xlrd": "xlrd", "odfpy": "odfpy"}
METRICS = ["overall", "token_f1", "structure", "order", "headings", "items", "cells", "tables_exact", "links", "notes",
           "speaker_notes", "comments", "formula_values", "spine_cov", "spine_order", "images"]


def entries(fmt):
    mf = ROOT / "corpus" / "manifest.json"
    man = json.loads(mf.read_text()) if mf.exists() else []
    out = []
    for e in man:
        if e["format"] != fmt:
            continue
        e = dict(e); e["file"] = str(WORK / "public" / fmt / e["id"]); e["origin"] = e["source"]
        if os.path.exists(e["file"]):
            out.append(e)
    gen = ROOT / "corpus" / "generated" / fmt
    if gen.exists():
        for t in sorted(gen.glob("*.truth.json")):
            f = next(p for p in gen.glob(t.name.replace(".truth.json", ".*")) if not p.name.endswith(".truth.json"))
            out.append({"id": "generated__" + f.name, "format": fmt, "source": "generated", "origin": "generated", "file": str(f),
                        "expected": {"kind": "gen", "truth": str(t)}, "category": json.loads(t.read_text()).get("category", "")})
    return out


def tika_batch(fmt, files, outdir):
    """One JVM for the whole format: Tika's own batch mode (-i dir -o dir). Failures leave no output."""
    todo = [f for f in files if not (outdir / (pathlib.Path(f).name + ".status")).exists()]
    if not todo:
        return
    src = WORK / "tika-in" / fmt
    if src.exists():
        subprocess.run(["rm", "-rf", str(src)])
    tmp = WORK / "tika-out" / fmt
    if tmp.exists():
        subprocess.run(["rm", "-rf", str(tmp)])
    src.mkdir(parents=True); tmp.mkdir(parents=True)
    for f in todo:
        os.symlink(f, src / pathlib.Path(f).name)
    subprocess.run(["timeout", "3000", "java", "-Xmx2g", "-jar", os.environ["TIKA_JAR"], "-h", "-i", str(src), "-o", str(tmp)], capture_output=True)
    for f in todo:
        n = pathlib.Path(f).name
        o = next(iter(tmp.rglob(n + ".html")), None)
        if o is None or not o.stat().st_size:  # batch mode drops files under load: retry once in single-file mode (as speed.py runs it)
            r = subprocess.run(["timeout", "120", "java", "-Xmx2g", "-jar", os.environ["TIKA_JAR"], "-h", f], capture_output=True)
            if r.returncode == 0 and r.stdout.strip():
                (outdir / (n + ".out")).write_bytes(r.stdout)
                (outdir / (n + ".status")).write_text("ok")
                continue
        if o is not None and o.stat().st_size:
            (outdir / (n + ".out")).write_bytes(o.read_bytes())
            (outdir / (n + ".status")).write_text("ok")
        else:
            (outdir / (n + ".status")).write_text("error: tika produced no output (batch)")


def convert(tool, fmt, path, outdir, env):
    name = pathlib.Path(path).name
    o, st = outdir / (name + ".out"), outdir / (name + ".status")
    if st.exists():
        s = st.read_text()
        return (s, o.read_text(encoding="utf-8", errors="replace") if s == "ok" and o.exists() else "")
    if tool == "libreoffice":
        h = WORK / "ref" / fmt / (pathlib.Path(path).stem + ".html")
        if h.exists():
            txt = h.read_text(encoding="utf-8", errors="replace")
            o.write_text(txt, encoding="utf-8"); st.write_text("ok")
            return ("ok", txt)
        st.write_text("error: no output")
        return ("error: no output", "")
    try:
        p = subprocess.run([PY, "-I", str(HERE / "adapters.py"), tool, fmt, path], capture_output=True, env=env, timeout=LIMIT)
    except subprocess.TimeoutExpired:
        st.write_text("timeout")
        return ("timeout", "")
    if p.returncode == 3:
        return ("unsupported", "")
    if p.returncode == 4:
        s = "timeout"
    elif p.returncode < 0:
        s = "crash: signal %d" % -p.returncode
    elif p.returncode:
        s = "error: " + p.stderr.decode("utf-8", "replace")[:160].replace("\n", " ")
    else:
        txt = p.stdout.decode("utf-8", "replace")
        o.write_text(txt, encoding="utf-8"); st.write_text("ok")
        return ("ok", txt)
    st.write_text(s)
    return (s, "")


def main():
    env = dict(os.environ)
    for fmt in FORMATS:
        es = entries(fmt)
        print(fmt, len(es), "files", flush=True)
        tools = [t for t in A.SUPPORT if fmt in A.SUPPORT[t] and (not TOOLS or t in TOOLS)]
        # LibreOffice (as reference and as a tool): one process, files in sequence, never two at once
        if "libreoffice" in tools or any(e["expected"]["kind"] == "ref" and fmt not in ("csv", "epub") for e in es):
            R.lo_batch([e["file"] for e in es], WORK / "ref" / fmt, fmt)
        res, skipped = [], []
        for e in es:
            try:
                gold = R.expected(e, WORK)
            except Exception as ex:  # noqa: BLE001
                skipped.append({"id": e["id"], "source": e["source"], "reason": str(ex)[:120]})
                continue
            if not F.tokens(gold.text) and not [c for c in gold.cells() if c.strip()]:
                skipped.append({"id": e["id"], "source": e["source"], "reason": "empty expected output"})
                continue
            row = {"id": e["id"], "source": e["source"], "origin": e["origin"], "expected_kind": e["expected"]["kind"], "bytes": os.path.getsize(e["file"]),
                   "category": e.get("category", ""), "gold": {"tokens": len(F.tokens(gold.text)), "headings": len(gold.headings), "items": len(gold.items),
                   "tables": len(gold.tables), "cells": len(gold.cells()), "links": len(gold.links), "notes": len(gold.notes), "images": gold.images}, "tools": {}}
            res.append(row)
            e["_row"], e["_gold"] = row, gold
        for t in tools:
            (WORK / "out" / LABEL / fmt / t).mkdir(parents=True, exist_ok=True)
        if "tika" in tools:
            tika_batch(fmt, [e["file"] for e in es if "_row" in e], WORK / "out" / LABEL / fmt / "tika")
        work_items = [(e, t) for e in es if "_row" in e for t in tools if not (t == "libreoffice" and e["expected"]["kind"] == "ref")]

        def job(it):
            e, t = it
            outdir = WORK / "out" / LABEL / fmt / t
            status, txt = convert(t, fmt, e["file"], outdir, env)
            if status != "ok":
                return e, t, {"status": status}
            pred = F.from_html(txt) if A.KIND.get(t) == "html" else F.from_markdown(txt)
            s = F.score(pred, e["_gold"])
            s["status"] = "ok"; s["out_chars"] = len(txt)
            return e, t, s
        with cf.ThreadPoolExecutor(JOBS) as ex:
            for e, t, s in ex.map(job, work_items):
                s["self_reference"] = SELF.get(e["source"]) == t or (e["expected"]["kind"] == "native" and t == "pandoc") or (e["expected"]["kind"] == "doclingmd" and t == "docling")
                e["_row"]["tools"][t] = s
        (ROOT / "results").mkdir(exist_ok=True)
        (ROOT / "results" / f"{fmt}.files.{LABEL}.json").write_text(json.dumps({"skipped": skipped, "files": res}, indent=1))
        summ = summarise(res)
        summ["_skipped"] = len(skipped)
        (ROOT / "results" / f"{fmt}.summary.{LABEL}.json").write_text(json.dumps(summ, indent=1))
        print_summary(fmt, summ)


def boot(xs, fn=statistics.fmean, n=1000, seed=7):
    rng = random.Random(seed)
    bs = sorted(fn([rng.choice(xs) for _ in xs]) for _ in range(n))
    return [round(bs[int(0.025 * n)], 4), round(bs[int(0.975 * n)], 4)]


def stat(xs):
    xs = [x for x in xs if x is not None]
    if not xs:
        return None
    q = statistics.quantiles(xs, n=4) if len(xs) > 1 else [xs[0]] * 3
    return {"mean": round(statistics.fmean(xs), 4), "median": round(statistics.median(xs), 4), "q1": round(q[0], 4), "q3": round(q[2], 4),
            "ci95": boot(xs) if len(xs) > 1 else [round(xs[0], 4)] * 2, "n": len(xs)}


def groups_of(res):
    """Never pool across expected kinds: generated truth, goldens shipped by a tool, and LibreOffice agreement are separate."""
    g = {}
    for kind, name in (("gen", "generated-truth"), ("native", "pandoc-golden"), ("doclingmd", "docling-golden"), ("csvjson", "csv-spectrum-truth"), ("ref", "libreoffice-agreement")):
        g[name] = (lambda k: lambda r: r["expected_kind"] == k)(kind)
    for k in sorted({r["origin"] for r in res}):
        g["suite:" + k] = (lambda k: lambda r: r["origin"] == k)(k)
    return g


def summarise(res):
    """Per group and tool: files claimed, converted, failure breakdown, metric statistics over the files it converted
    (mean, median, IQR, bootstrap 95% CI over files), and 'overall_failures_as_zero' (every failed file scores 0)."""
    out = {}
    for g, pred in groups_of(res).items():
        rows = [r for r in res if pred(r)]
        tools = sorted({t for r in rows for t in r["tools"]})
        gout = {}
        for t in tools:
            have = [r for r in rows if t in r["tools"] and r["tools"][t]["status"] != "unsupported"]
            if not have:
                continue
            ok = [r["tools"][t] for r in have if r["tools"][t]["status"] == "ok"]
            fails = {}
            for r in have:
                s = r["tools"][t]["status"]
                if s != "ok":
                    k = s.split(":")[0]
                    fails[k] = fails.get(k, 0) + 1
            d = {"files": len(have), "converted": len(ok), "success_rate": round(len(ok) / len(have), 4), "failures": fails,
                 "self_reference_files": sum(1 for r in have if r["tools"][t].get("self_reference"))}
            for m in METRICS:
                d[m] = stat([x.get(m) for x in ok])
            d["overall_failures_as_zero"] = round(sum((r["tools"][t].get("overall") or 0.0) if r["tools"][t]["status"] == "ok" else 0.0 for r in have) / len(have), 4)
            gout[t] = d
        if gout:
            out[g] = {"files": len(rows), "tools": gout}
    return out


def print_summary(fmt, s):
    for g, v in s.items():
        if g.startswith("_"):
            continue
        print(f"  [{g}] files={v['files']}")
        for t, d in v["tools"].items():
            o = d["overall"]["mean"] if d["overall"] else None
            tf = d["token_f1"]["mean"] if d["token_f1"] else None
            print(f"    {t:16s} ok {d['converted']:3d}/{d['files']:3d} fail {d['failures']} overall {o} token_f1 {tf} zero-fill {d['overall_failures_as_zero']}")


if __name__ == "__main__":
    main()
