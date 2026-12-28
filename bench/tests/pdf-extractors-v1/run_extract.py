#!/usr/bin/env python3
"""Run every extractor over every sampled PDF, one fresh process per (tool, pdf).

usage: run_extract.py --work WORK_DIR --out OUT_DIR [--tools a,b,...] [--timeout 120] [--rounds 1]
 - output: OUT/<tool>/<category>/<pdf stem>_pg1_repeat1.md   (what olmOCR-bench's scorer expects)
 - OUT/runs.jsonl: one row per (tool, pdf, round): status ok|error|timeout, wall_s, user_s, sys_s, peak_rss_mb,
   exit code, stderr tail, and for the Python workers import_s / extract_s.
 - tools are interleaved round-robin over PDFs (pdf outer loop, tool inner loop) so that load from other
   processes on a shared machine hits all tools alike.  Timing is still noisy; see METHOD.md.
Env: WEBFOLD_BIN (path to the webfold binary), LIT_BIN (path to `lit`), PY (python of the venv),
     LIT_CONFIG (json with tessdataPath for liteparse OCR).
"""
import argparse, hashlib, json, os, pathlib, resource, subprocess, sys, time

here = pathlib.Path(__file__).parent
WEBFOLD = os.environ.get("WEBFOLD_BIN", "webfold")
LIT = os.environ.get("LIT_BIN", "lit")
PY = os.environ.get("PY", sys.executable)
LIT_CONFIG = os.environ.get("LIT_CONFIG", "")
# superdocuments examples (webfold-ai/superdocuments examples/pdf_markdown.rs and ocr_file.rs): the native parser
# and the production fallback without the webfold CLI wrapper
SD_NATIVE_BIN = os.environ.get("SD_NATIVE_BIN", "pdf_markdown")
SD_OCR_BIN = os.environ.get("SD_OCR_BIN", "ocr_file")
SD_CLI_BIN = os.environ.get("SD_CLI_BIN")


def tools():
    w = str(here / "extractors.py")
    return {
        "webfold-native": lambda f: [WEBFOLD, "pdf", f, "--no-ocr"],
        "webfold-ocr": lambda f: [WEBFOLD, "pdf", f],
        "sd-native": lambda f: [SD_NATIVE_BIN, "-", f],
        "sd-production": lambda f: [SD_OCR_BIN, f],
        "liteparse-md": lambda f: [LIT, "parse", f, "--format", "markdown", "--no-ocr", "-q"],
        "liteparse-text": lambda f: [LIT, "parse", f, "--format", "text", "--no-ocr", "-q"],
        "liteparse-ocr": lambda f: [LIT, "parse", f, "--format", "markdown", "-q", "--config", LIT_CONFIG],
        "pdftotext": lambda f: ["pdftotext", f, "-"],
        "pdftotext-layout": lambda f: ["pdftotext", "-layout", f, "-"],
        **{t: (lambda f, t=t: [PY, "-I", w, t, f]) for t in
           ["pymupdf", "pymupdf4llm", "pdfminer", "pdfplumber", "pdfplumber-stitch", "pypdf", "pypdfium2", "markitdown"]},
        "tesseract-only": lambda f: ["bash", str(here / "tesseract_only.sh"), f],
        **({"sd-cli-native": lambda f: [SD_CLI_BIN, "convert", f, "--output", "markdown"],
            "sd-cli-ocr": lambda f: [SD_CLI_BIN, "convert", f, "--output", "markdown", "--ocr", "--ocr-languages", "eng", "--ocr-max-pages", "1", "--ocr-workers", "1", "--ocr-timeout-secs", "60"]} if SD_CLI_BIN else {}),
    }


def run_one_wait4(cmd, timeout):
    """Per-child peak RSS via os.wait4 (ru_maxrss in KiB on Linux)."""
    t0 = time.perf_counter()
    p = subprocess.Popen(cmd, stdout=subprocess.PIPE, stderr=subprocess.PIPE, stdin=subprocess.DEVNULL,
                         start_new_session=True)
    import threading
    bufs = {}
    def drain(name, f):
        bufs[name] = f.read()
    ths = [threading.Thread(target=drain, args=(n, f)) for n, f in (("out", p.stdout), ("err", p.stderr))]
    for t in ths:
        t.start()
    status = None
    deadline = t0 + timeout
    while True:
        pid, st, ru = os.wait4(p.pid, os.WNOHANG)
        if pid:
            p.returncode = os.waitstatus_to_exitcode(st)
            break
        if time.perf_counter() > deadline:
            os.killpg(p.pid, 9)
            pid, st, ru = os.wait4(p.pid, 0)
            p.returncode = -9
            status = "timeout"
            break
        time.sleep(0.005)
    for t in ths:
        t.join()
    wall = time.perf_counter() - t0
    if status is None:
        status = "ok" if p.returncode == 0 else "error"
    return bufs["out"], bufs["err"], status, wall, ru.ru_utime, ru.ru_stime, ru.ru_maxrss / 1024.0, p.returncode


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--work", required=True)
    ap.add_argument("--out", required=True)
    ap.add_argument("--tools")
    ap.add_argument("--manifest", type=pathlib.Path, default=here / "corpus-manifest.json")
    ap.add_argument("--sd-cli-sha256", help="required exact binary SHA256 for SD CLI arms")
    ap.add_argument("--sd-source-revision", help="required exact built source revision for SD CLI arms")
    ap.add_argument("--timeout", type=float, default=120)
    ap.add_argument("--rounds", type=int, default=1)
    ap.add_argument("--limit", type=int)
    ap.add_argument("--resume", action="store_true", help="skip (tool, pdf) pairs already in OUT/runs.jsonl round 0")
    ap.add_argument("--categories", help="comma list: only corpus PDFs of these categories")
    ap.add_argument("--no-corpus", action="store_true", help="only the --fixtures directory")
    ap.add_argument("--fixtures", help="directory of extra PDFs (flat) to run too, category 'fixtures'")
    a = ap.parse_args()
    work, out = pathlib.Path(a.work), pathlib.Path(a.out)
    all_tools = tools()
    names = a.tools.split(",") if a.tools else list(all_tools)
    if any(name not in all_tools for name in names):
        ap.error("unknown tool or missing required executable configuration")
    sd_cli = any(name in {"sd-cli-native", "sd-cli-ocr"} for name in names)
    if sd_cli:
        if not a.sd_cli_sha256 or not a.sd_source_revision or len(a.sd_source_revision) != 40 or any(c not in "0123456789abcdef" for c in a.sd_source_revision):
            ap.error("SD CLI arms require --sd-cli-sha256 and --sd-source-revision")
        if hashlib.sha256(pathlib.Path(SD_CLI_BIN).read_bytes()).hexdigest() != a.sd_cli_sha256:
            ap.error("SD CLI binary digest mismatch")
    man = json.load(open(a.manifest))
    if man.get("immutable_full_group"):
        if a.rounds < 1 or len(set(names)) != len(names):
            ap.error("immutable full-group replay requires >=1 round and distinct tools")
        if a.limit is not None or a.categories or a.no_corpus or a.fixtures:
            ap.error("immutable full-group replay forbids filters and additional fixtures")
        for g in man["annotation_groups"]:
            annotation = work / "bench_data" / f"{g}.jsonl"
            if not annotation.is_file() or hashlib.sha256(annotation.read_bytes()).hexdigest() != man["annotation_sha256"][g]:
                ap.error(f"unverified full-group annotations {g}")
        for e in man["pdfs"]:
            p = work / e["path"]
            if not p.is_file() or p.stat().st_size != e["size"] or hashlib.sha256(p.read_bytes()).hexdigest() != e["sha256"]:
                ap.error(f"unverified full-group input {e['path']}")
    pdfs = [] if a.no_corpus else [(e["path"].split("bench_data/pdfs/")[1], work / e["path"]) for e in man["pdfs"]]
    if a.categories:
        keep = set(a.categories.split(","))
        pdfs = [p for p in pdfs if p[0].split("/")[0] in keep]
    if a.fixtures:
        pdfs += [("fixtures/" + p.name, p) for p in sorted(pathlib.Path(a.fixtures).glob("*.pdf"))]
    if a.limit:
        pdfs = pdfs[: a.limit]
    if man.get("immutable_full_group") and (a.resume or (out / "runs.jsonl").exists()):
        ap.error("immutable full-group replay requires a fresh output receipt")
    out.mkdir(parents=True, exist_ok=True)
    done = set()
    if a.resume and (out / "runs.jsonl").exists():
        done = {(r["tool"], r["pdf"]) for r in map(json.loads, (out / "runs.jsonl").read_text().splitlines()) if r["round"] == 0}
    log = open(out / "runs.jsonl", "a")
    for rnd in range(a.rounds):
        for rel, path in pdfs:
            for name in names:
                if rnd == 0 and (name, rel) in done:
                    continue
                cmd = all_tools[name](str(path))
                o, e, status, wall, ut, st, rss, rc = run_one_wait4(cmd, a.timeout)
                md_path = out / name / (os.path.splitext(rel)[0] + "_pg1_repeat1.md")
                if rnd == 0:
                    md_path.parent.mkdir(parents=True, exist_ok=True)
                    md_path.write_bytes(o if status == "ok" else b"")
                row = {"tool": name, "pdf": rel, "round": rnd, "status": status, "rc": rc, "wall_s": round(wall, 4),
                       "user_s": round(ut, 4), "sys_s": round(st, 4), "peak_rss_mb": round(rss, 1),
                       "out_bytes": len(o)}
                if name in {"sd-cli-native", "sd-cli-ocr"}:
                    row["binary_sha256"] = a.sd_cli_sha256
                    row["source_revision"] = a.sd_source_revision
                if status != "ok":
                    row["stderr_tail"] = e.decode("utf8", "replace")[-300:]
                last = e.decode("utf8", "replace").strip().splitlines()[-1:] 
                if name in ("pymupdf", "pymupdf4llm", "pdfminer", "pdfplumber", "pdfplumber-stitch", "pypdf", "pypdfium2", "markitdown") and status == "ok":
                    try:
                        row.update(json.loads(last[0]))
                    except Exception:
                        pass
                log.write(json.dumps(row) + "\n")
                log.flush()
        print(f"round {rnd} done", file=sys.stderr)
    if sd_cli and hashlib.sha256(pathlib.Path(SD_CLI_BIN).read_bytes()).hexdigest() != a.sd_cli_sha256:
        sys.exit("SD CLI binary changed during replay; results not qualified")


if __name__ == "__main__":
    main()
