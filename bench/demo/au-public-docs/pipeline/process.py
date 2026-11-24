#!/usr/bin/env python3
"""Stage 3: run the prebuilt webfold release binary over every acquired document and record, per document,
route, warnings, timing and the Markdown it produced. Structure (JSON) is derived in structure.py from this Markdown.

usage: process.py [--ids substring ...]   (re-runnable; results are merged into data/process-results.json)"""
import json, sys, os, subprocess, time, hashlib, pathlib, re, glob, datetime, concurrent.futures as cf

ROOT = pathlib.Path(__file__).resolve().parent.parent
WF = os.environ.get("WEBFOLD_BIN", "/tmp/claude-0/-home-user/7140ace6-8c79-5e0b-862a-dcd7d087d66c/scratchpad/au/bin/webfold")
NATIVE_PDF_BIN = os.environ.get("NATIVE_PDF_BIN")  # set for the after-fix run: superdocuments example binary built from the fix branch
TAG = "-after" if NATIVE_PDF_BIN else ""
OUT = ROOT / "out" / ("md" + TAG); OUT.mkdir(parents=True, exist_ok=True)
RES = ROOT / "data" / ("process-results" + TAG + ".json")
REC = ROOT / "out" / ("rec" + TAG); REC.mkdir(parents=True, exist_ok=True)
PDF_NATIVE_TIMEOUT = 45
CONVERT_TIMEOUT = 90
MIN_CHARS_PER_PAGE = 40


def sha(p):
    return hashlib.sha256(pathlib.Path(p).read_bytes()).hexdigest()


def run(cmd, timeout):
    """Run cmd in its own process group; on timeout kill the whole group (webfold spawns pdftoppm/tesseract children)."""
    import signal
    t0 = time.time()
    p = subprocess.Popen(cmd, stdout=subprocess.PIPE, stderr=subprocess.PIPE, env={**os.environ, "LC_ALL": "C.UTF-8"}, start_new_session=True)
    try:
        out, err = p.communicate(timeout=timeout)
        return {"rc": p.returncode, "stdout": out, "stderr": err.decode("utf8", "replace"), "wall_s": round(time.time() - t0, 2), "timed_out": False}
    except subprocess.TimeoutExpired:
        try: os.killpg(p.pid, signal.SIGKILL)
        except ProcessLookupError: pass
        out, err = p.communicate()
        return {"rc": None, "stdout": out or b"", "stderr": (err or b"").decode("utf8", "replace"), "wall_s": round(time.time() - t0, 2), "timed_out": True}


def pdf_pages(p):
    info = subprocess.run(["pdfinfo", str(p)], capture_output=True, text=True).stdout
    m = re.search(r"Pages:\s+(\d+)", info)
    return int(m.group(1)) if m else 0


def pdf_image_pages(p):
    out = subprocess.run(["pdfimages", "-list", str(p)], capture_output=True, text=True).stdout.splitlines()[2:]
    return len({l.split()[0] for l in out if l.split()})


def ocr_direct(path, pages, tmp):
    """Forced OCR route run by this pipeline (webfold's `pdf` command only OCRs when native extraction returns nothing):
    pdftoppm -r 170 -gray + tesseract --psm 3 -l eng, i.e. the same two programs superdocuments shells out to. Returns (markdown, per-page chars, wall_s)."""
    t0 = time.time(); texts = []
    tmp = pathlib.Path(tmp); tmp.mkdir(parents=True, exist_ok=True)
    for pg in range(1, pages + 1):
        base = tmp / f"p{pg}"
        subprocess.run(["pdftoppm", "-r", "170", "-gray", "-png", "-f", str(pg), "-l", str(pg), "-singlefile", str(path), str(base)], capture_output=True, timeout=120)
        r = subprocess.run(["tesseract", str(base) + ".png", str(base), "-l", "eng", "--psm", "3"], capture_output=True, timeout=600, env={**os.environ, "OMP_THREAD_LIMIT": "1"})
        t = (tmp / f"p{pg}.txt").read_text(errors="replace") if (tmp / f"p{pg}.txt").exists() else ""
        texts.append(t.strip())
    return "\n\n".join(texts) + "\n", [len(t) for t in texts], round(time.time() - t0, 2)


def process(path, doc_id):
    path = pathlib.Path(path)
    ext = path.suffix.lower()
    t_start = datetime.datetime.now(datetime.timezone.utc).isoformat(timespec="milliseconds").replace("+00:00", "Z")
    rec = {"id": doc_id, "started_at": t_start, "file": str(path.relative_to(ROOT)), "bytes": path.stat().st_size, "sha256": sha(path), "ext": ext, "attempts": []}
    md = None
    if ext == ".pdf":
        pages = pdf_pages(path); img_pages = pdf_image_pages(path)
        rec["pdf"] = {"pages": pages, "pages_with_image": img_pages, "kind": "scanned-image pages" if pages and img_pages >= pages else "born-digital"}
        r = run([NATIVE_PDF_BIN, str(path)] if NATIVE_PDF_BIN else [WF, "pdf", str(path), "--no-ocr"], PDF_NATIVE_TIMEOUT)
        text = r["stdout"].decode("utf8", "replace")
        a = {"route": "native", "cmd": ("superdocuments example pdf_native (fix branch)" if NATIVE_PDF_BIN else "webfold pdf --no-ocr"), "rc": r["rc"], "wall_s": r["wall_s"], "timed_out": r["timed_out"], "stderr": r["stderr"][:800], "chars": len(text)}
        rec["attempts"].append(a)
        pop = subprocess.run(["pdftotext", str(path), "-"], capture_output=True, text=True).stdout
        rec["pdf"]["poppler_chars"] = len(pop.strip()); rec["pdf"]["native_chars"] = len(text.strip())
        rec["pdf"]["native_coverage_vs_poppler"] = round(len(text.strip()) / max(len(pop.strip()), 1), 3)
        stamp_only = rec["pdf"]["kind"] == "scanned-image pages" and rec["pdf"]["poppler_chars"] / max(pages, 1) < 150
        if not r["timed_out"] and r["rc"] == 0 and stamp_only:
            # every page is an image and the only text layer is a short stamp: the page content is unread by the native route
            a["failure"] = f"native text is only a stamp ({len(text.strip())} chars for {pages} image pages); page content unread"
            md, per, w = ocr_direct(path, pages, ROOT / "out" / "work" / ("ocr-" + doc_id))
            rec["attempts"].append({"route": "ocr", "cmd": "pipeline ocr_direct (pdftoppm -r 170 + tesseract --psm 3 -l eng)", "rc": 0, "wall_s": w, "timed_out": False, "stderr": "", "chars": len(md)})
            rec["route"] = "ocr"; rec["ocr_page_chars"] = per
            ln, starts = 1, []
            for t in md.split("\n\n"):
                starts.append(ln); ln += t.count("\n") + 2
            rec["page_line_starts"] = starts
        elif not r["timed_out"] and r["rc"] == 0 and len(text.strip()) >= MIN_CHARS_PER_PAGE * max(pages, 1):
            md, rec["route"] = text, "native"
            if rec["pdf"]["native_coverage_vs_poppler"] < 0.5 and rec["pdf"]["poppler_chars"] > 500:
                a["warning"] = f"native text is {rec['pdf']['native_coverage_vs_poppler']:.0%} of the {rec['pdf']['poppler_chars']} chars poppler finds in the text layer"
        else:
            if r["timed_out"]:
                a["failure"] = f"no output within {PDF_NATIVE_TIMEOUT}s"
            elif r["rc"] != 0:
                a["failure"] = "non-zero exit"
            else:
                a["failure"] = f"native text too short ({len(text.strip())} chars for {pages} pages)"
            if r["timed_out"] or r["rc"] != 0:
                # native extractor hung/crashed on a PDF that has a text layer: OCR is the wrong remedy. Record the failure and
                # take a clearly labelled 'other' route (poppler pdftotext -layout) so the document is still inspectable.
                rec["fallback_decision"] = "other: poppler pdftotext (webfold native route failed)"
                r3 = run(["pdftotext", "-layout", str(path), "-"], 60)
                t3 = r3["stdout"].decode("utf8", "replace")
                rec["attempts"].append({"route": "other", "cmd": "pdftotext -layout", "rc": r3["rc"], "wall_s": r3["wall_s"], "timed_out": r3["timed_out"], "stderr": r3["stderr"][:300], "chars": len(t3)})
                if r3["rc"] == 0 and t3.strip():
                    md, rec["route"] = t3, "other:pdftotext"
                else:
                    rec["route"] = "failed"
            else:
                rec["fallback_decision"] = "ocr via webfold pdf (tesseract): native text layer empty/short"
                r2 = run([WF, "pdf", str(path), "--ocr-timeout", "600"], 900)
                text2 = r2["stdout"].decode("utf8", "replace")
                b = {"route": "ocr", "cmd": "webfold pdf (default OCR fallback)", "rc": r2["rc"], "wall_s": r2["wall_s"], "timed_out": r2["timed_out"], "stderr": r2["stderr"][:800], "chars": len(text2)}
                rec["attempts"].append(b)
                if r2["rc"] == 0 and text2.strip():
                    md, rec["route"] = text2, "ocr"
                else:
                    rec["route"] = "failed"
    elif ext in (".docx", ".rtf", ".epub", ".xlsx", ".csv", ".html", ".htm", ".pptx", ".odp", ".odt", ".ods"):
        r = run([WF, "convert", str(path)], CONVERT_TIMEOUT)
        text = r["stdout"].decode("utf8", "replace")
        rec["attempts"].append({"route": "native", "cmd": "webfold convert", "rc": r["rc"], "wall_s": r["wall_s"], "timed_out": r["timed_out"], "stderr": r["stderr"][:800], "chars": len(text)})
        if r["rc"] == 0 and text.strip():
            md, rec["route"] = text, "native"
        else:
            rec["route"] = "failed"
    elif ext == ".doc":
        r = run([WF, "convert", str(path)], CONVERT_TIMEOUT)
        rec["attempts"].append({"route": "native", "cmd": "webfold convert", "rc": r["rc"], "wall_s": r["wall_s"], "timed_out": r["timed_out"], "stderr": (r["stdout"].decode("utf8", "replace") + r["stderr"])[:300], "chars": 0, "failure": "legacy .doc (OLE2) is not supported"})
        rec["route"] = "failed"
    else:
        rec["route"] = "unsupported"
    rec["finished_at"] = datetime.datetime.now(datetime.timezone.utc).isoformat(timespec="milliseconds").replace("+00:00", "Z")
    if md is not None:
        mp = OUT / (doc_id + ".md")
        mp.write_text(md)
        rec["md_file"] = str(mp.relative_to(ROOT)); rec["md_sha256"] = hashlib.sha256(md.encode()).hexdigest(); rec["md_chars"] = len(md)
    return rec


if __name__ == "__main__":
    args = sys.argv[1:]
    subs = args[args.index("--ids") + 1:] if "--ids" in args else []
    force = "--force" in args
    res = {}
    files = sorted(glob.glob(str(ROOT / "raw" / "*" / "*" / "*"))) + sorted(glob.glob(str(ROOT / "raw" / "abs" / "*"))) + sorted(glob.glob(str(ROOT / "raw" / "gallery" / "*")))
    todo = []
    for f in files:
        p = pathlib.Path(f)
        if not p.is_file() or "/probe/" in f or "/robots/" in f:
            continue
        doc_id = p.stem + "." + p.suffix.lstrip(".").lower() if False else p.name
        if subs and not any(s in doc_id for s in subs):
            continue
        todo.append((f, doc_id))
    def job(f, i):
        rp = REC / (i + ".json")
        if rp.exists() and not force:
            return json.load(open(rp))
        r = process(f, i)
        tmp = rp.with_suffix(".tmp"); tmp.write_text(json.dumps(r)); tmp.replace(rp)
        return r
    with cf.ThreadPoolExecutor(max_workers=4) as ex:
        futs = {ex.submit(job, f, i): i for f, i in todo}
        for fu in cf.as_completed(futs):
            i = futs[fu]
            try:
                res[i] = fu.result()
            except Exception as e:
                res[i] = {"id": i, "route": "pipeline-error", "error": repr(e)}
            print(i, res[i]["route"], [a.get("failure") for a in res[i].get("attempts", []) if a.get("failure")], flush=True)
    allrecs = {p.stem if False else json.load(open(p))["id"]: json.load(open(p)) for p in REC.glob("*.json")}
    tmp = RES.with_suffix(".tmp"); tmp.write_text(json.dumps(allrecs, indent=1)); tmp.replace(RES)
