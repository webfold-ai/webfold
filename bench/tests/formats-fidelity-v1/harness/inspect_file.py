#!/usr/bin/env python3
"""Show how one tool's output for one file compares with the expected structure.

  inspect_file.py FORMAT FILE-ID-SUBSTRING TOOL [--label before|after] [--work DIR]
"""
import json, os, pathlib, sys
HERE = pathlib.Path(__file__).resolve().parent
sys.path.insert(0, str(HERE))
sys.argv_saved = sys.argv
import adapters as A, fmtlib as F, reference as R  # noqa: E402


def arg(n, d):
    return sys.argv[sys.argv.index(n) + 1] if n in sys.argv else d


fmt, sub, tool = sys.argv[1:4]
WORK = pathlib.Path(arg("--work", os.environ.get("FMT_WORK", "/tmp/fmt-work")))
LABEL = arg("--label", "after")
sys.argv = [sys.argv[0], fmt] + sys.argv[4:]
import run_fidelity as RF  # noqa: E402
es = [e for e in RF.entries(fmt) if sub in e["id"]]
for e in es[:1]:
    g = R.expected(e, WORK)
    out = (WORK / "out" / LABEL / fmt / tool / (pathlib.Path(e["file"]).name + ".out")).read_text(errors="replace")
    p = F.from_html(out) if A.KIND.get(tool) == "html" else F.from_markdown(out)
    print("ID", e["id"], "kind", e["expected"]["kind"])
    for n in ("headings", "items", "tables", "links", "notes", "images"):
        print(f"  {n:9s} gold {len(getattr(g, n)) if n != 'images' else g.images:4d}  pred {len(getattr(p, n)) if n != 'images' else p.images:4d}")
    print("  scores", {k: (round(v, 3) if isinstance(v, float) else v) for k, v in F.score(p, g).items()})
    print("--- gold text (first 600)"); print(g.text[:600])
    print("--- pred text (first 600)"); print(p.text[:600])
    print("--- gold headings", g.headings[:8]); print("--- pred headings", p.headings[:8])
    print("--- gold items", g.items[:6]); print("--- pred items", p.items[:6])
