#!/usr/bin/env python3
"""Legacy .doc fallback (labelled route 'other:soffice-docx+native'): webfold 0.1.0 cannot read OLE2 .doc files. This converts them with
LibreOffice (headless) to .docx and then runs the same `webfold convert` on the result. It is a pipeline workaround, not a webfold feature.
The converted copy is a derived file: its provenance (source sha256 -> derived sha256, soffice version) is kept in the record."""
import json, pathlib, subprocess, hashlib, glob, os, time, datetime, shutil
ROOT = pathlib.Path(__file__).resolve().parent.parent
WF = "/tmp/claude-0/-home-user/7140ace6-8c79-5e0b-862a-dcd7d087d66c/scratchpad/au/bin/webfold"
S = pathlib.Path("/tmp/claude-0/-home-user/7140ace6-8c79-5e0b-862a-dcd7d087d66c/scratchpad/au/docconv")
(S / "home").mkdir(parents=True, exist_ok=True); (S / "out").mkdir(exist_ok=True)
docs = sorted(glob.glob(str(ROOT / "raw/frl/*/*.doc")))
ver = subprocess.run(["soffice", "--version"], capture_output=True, text=True, env={**os.environ, "HOME": str(S / "home")}).stdout.strip()
t0 = time.time()
r = subprocess.run(["soffice", "--headless", "--convert-to", "docx", "--outdir", str(S / "out"), *docs], capture_output=True, text=True, timeout=1500, env={**os.environ, "HOME": str(S / "home")})
wall = round(time.time() - t0, 1)
recdir = ROOT / "out/rec-after"; mddir = ROOT / "out/md-after"; mddir.mkdir(exist_ok=True)
out = []
for d in docs:
    p = pathlib.Path(d); did = p.name; conv = S / "out" / (p.stem + ".docx")
    rp = recdir / (did + ".json"); rec = json.load(open(rp))
    if not conv.exists():
        out.append({"id": did, "ok": False}); continue
    t1 = time.time(); w = subprocess.run([WF, "convert", str(conv)], capture_output=True, timeout=120); md = w.stdout.decode("utf8", "replace")
    rec["attempts"].append({"route": "other", "cmd": f"soffice --convert-to docx ({ver}) then webfold convert", "rc": w.returncode, "wall_s": round(time.time() - t1, 2), "timed_out": False, "stderr": w.stderr.decode("utf8", "replace")[:300], "chars": len(md)})
    if w.returncode == 0 and md.strip():
        (mddir / (did + ".md")).write_text(md)
        rec.update(route="other:soffice-docx+native", md_file=str((mddir / (did + ".md")).relative_to(ROOT)), md_sha256=hashlib.sha256(md.encode()).hexdigest(), md_chars=len(md),
                   derived_from={"source_sha256": rec["sha256"], "derived_docx_sha256": hashlib.sha256(conv.read_bytes()).hexdigest(), "derived_bytes": conv.stat().st_size, "tool": ver})
        rp.write_text(json.dumps(rec)); out.append({"id": did, "ok": True, "chars": len(md)})
    else:
        out.append({"id": did, "ok": False})
allrecs = {json.load(open(p))["id"]: json.load(open(p)) for p in recdir.glob("*.json")}
(ROOT / "data/process-results-after.json").write_text(json.dumps(allrecs, indent=1))
json.dump({"soffice": ver, "docs": len(docs), "converted": sum(1 for o in out if o["ok"]), "soffice_wall_s": wall, "rc": r.returncode, "results": out}, open(ROOT / "data/doc-fallback.json", "w"), indent=1)
print(sum(1 for o in out if o["ok"]), "of", len(docs), "in", wall, "s")
