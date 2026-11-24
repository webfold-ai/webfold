#!/usr/bin/env python3
"""Noisy OCR Dataset (Zenodo 5068735, CC BY 4.0): fetch ground truth + three English conditions (clean binarised,
blurred, weak ink), pick 12 pages with random.Random(20260101), wrap each page image as a one-page image-only PDF.
Output DIR/pdfs/<condition>__<page>.pdf and .expected.txt next to it (score_fixtures.py reads that layout).
usage: nod_prepare.py DIR"""
import io, lzma, os, pathlib, random, sys, tarfile, urllib.request
from PIL import Image
Image.MAX_IMAGE_PIXELS = None
out = pathlib.Path(sys.argv[1]); (out / "dl").mkdir(parents=True, exist_ok=True); (out / "pdfs").mkdir(exist_ok=True)
CONDS = ["old_books_02_bin", "old_books_09_bin_blur", "old_books_10_bin_weak"]
def get(name):
    p = out / "dl" / f"{name}.tar.lzma"
    if not p.exists():
        p.write_bytes(urllib.request.urlopen(f"https://zenodo.org/records/5068735/files/{name}.tar.lzma?download=1", timeout=300).read())
    return tarfile.open(fileobj=lzma.open(p))
gt_tar = get("ground_truth")
gts = {os.path.basename(m.name)[:-4]: gt_tar.extractfile(m).read().decode("utf8", "replace")
       for m in gt_tar.getmembers() if m.name.startswith("ground_truth/old_books_gt/") and m.name.endswith(".txt")}
sel = None
for cond in CONDS:
    t = get(cond)
    mem = {os.path.splitext(os.path.basename(m.name))[0]: m for m in t.getmembers() if m.isfile()}
    if sel is None:
        sel = sorted(random.Random(20260101).sample(sorted(i for i in mem if i in gts), 12))
    for i in sel:
        im = Image.open(io.BytesIO(t.extractfile(mem[i]).read()))
        if im.mode not in ("L", "RGB", "1"):
            im = im.convert("L")
        im.save(out / "pdfs" / f"{cond}__{i}.pdf", resolution=300)
        (out / "pdfs" / f"{cond}__{i}.expected.txt").write_text(gts[i])
print(len(list((out / "pdfs").glob("*.pdf"))), "pdfs; pages", sel)
