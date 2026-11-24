"""Expected structures for every corpus file, one per expected-output kind.

native     Pandoc golden .native -> `pandoc -f native -t json` -> Struct
doclingmd  Docling golden .md -> Struct
ref        no golden: LibreOffice HTML export (Writer, Calc, Impress), the spine of an EPUB read straight
           from its package, or the file itself for CSV. These are agreements with a reference, not truth.
csvjson    csv-spectrum parsed rows (truth shipped with the file)
gen        generated file: the truth JSON written next to it by gen_corpus.py
"""
import csv, io, json, os, pathlib, re, subprocess, sys, zipfile

HERE = pathlib.Path(__file__).resolve().parent
sys.path.insert(0, str(HERE))
import fmtlib as F  # noqa: E402

PROFILE = os.environ.get("SOFFICE_PROFILE", "/tmp/fmt-lo-profile")


def lo_batch(files, outdir, fmt):
    """Convert files to HTML with LibreOffice; returns the number converted. One file per call on failure."""
    outdir.mkdir(parents=True, exist_ok=True)
    filt = "html:impress_html_Export" if fmt in ("pptx", "odp") else "html"
    todo = [f for f in files if not (outdir / (pathlib.Path(f).stem + ".html")).exists()]
    for i in range(0, len(todo), 12):
        chunk = todo[i:i + 12]
        cmd = ["timeout", "240", "soffice", f"-env:UserInstallation=file://{PROFILE}", "--headless", "--convert-to", filt, "--outdir", str(outdir)] + chunk
        subprocess.run(cmd, capture_output=True)
        for f in chunk:  # a hung or crashed batch: retry singly
            if not (outdir / (pathlib.Path(f).stem + ".html")).exists():
                subprocess.run(["timeout", "90", "soffice", f"-env:UserInstallation=file://{PROFILE}", "--headless", "--convert-to", filt, "--outdir", str(outdir), f], capture_output=True)
    return sum(1 for f in files if (outdir / (pathlib.Path(f).stem + ".html")).exists())


def epub_spine(path):
    z = zipfile.ZipFile(path)
    from bs4 import BeautifulSoup
    cont = BeautifulSoup(z.read("META-INF/container.xml"), "xml")
    opf_path = cont.find("rootfile")["full-path"]
    opf = BeautifulSoup(z.read(opf_path), "xml")
    base = os.path.dirname(opf_path)
    man = {i["id"]: i["href"] for i in opf.find_all("item")}
    st = F.Struct()
    texts = []
    for ref in opf.find_all("itemref"):
        href = man.get(ref["idref"])
        if not href:
            continue
        name = os.path.normpath(os.path.join(base, href.split("#")[0])).replace("\\", "/")
        try:
            h = z.read(name).decode("utf-8", "replace")
        except KeyError:
            continue
        s = F.from_html(h)
        st.headings += s.headings; st.items += s.items; st.tables += s.tables; st.links += s.links; st.images += s.images; st.notes += s.notes
        texts.append(s.text); st.spine.append(s.text)
    st.text = "\n".join(texts)
    return st


def csv_struct(path):
    raw = open(path, "rb").read()
    for enc in ("utf-8-sig", "utf-16", "latin-1"):
        try:
            txt = raw.decode(enc); break
        except UnicodeDecodeError:
            continue
    try:
        dialect = csv.Sniffer().sniff(txt[:4096], delimiters=",;\t|")
    except csv.Error:
        dialect = csv.excel
    rows = [r for r in csv.reader(io.StringIO(txt), dialect) if any(c.strip() for c in r)]
    st = F.Struct(); st.tables = [rows]; st.text = "\n".join(c for r in rows for c in r)
    return st


def expected(entry, wdir):
    """Struct for a manifest/generated entry; wdir holds the public files and the cached LO output."""
    kind = entry["expected"]["kind"]
    fmt = entry["format"]
    f = pathlib.Path(entry["file"])
    if kind == "gen":
        t = json.loads(open(entry["expected"]["truth"]).read())
        st = F.Struct()
        st.text = t.get("text", ""); st.headings = [tuple(h) for h in t.get("headings", [])]; st.items = t.get("items", [])
        st.tables = t.get("tables", []); st.links = [tuple(l) for l in t.get("links", [])]; st.notes = t.get("notes", []); st.speaker_notes = t.get("speaker_notes", []); st.comments = t.get("comments", []); st.formula_values = t.get("formula_values", []); st.spine = t.get("spine", []); st.images = t.get("images", 0); st.extra_text = t.get("extra_text", "")
        return st
    if kind == "native":
        nat = pathlib.Path(str(f) + ".expected.native")
        j = subprocess.run(["pandoc", "-f", "native", "-t", "json"], input=nat.read_bytes(), capture_output=True)
        if j.returncode:
            raise RuntimeError("pandoc could not read the golden: " + j.stderr.decode()[:80])
        return F.from_pandoc_json(json.loads(j.stdout))
    if kind == "csvjson":  # csv-spectrum: list of {header: value} objects, order of keys = column order
        rows = json.loads(pathlib.Path(str(f) + ".expected.json").read_text(encoding="utf-8"))
        st = F.Struct()
        if rows:
            st.tables = [[list(rows[0].keys())] + [[str(v) for v in r.values()] for r in rows]]
            st.text = "\n".join(c for r in st.tables[0] for c in r)
        return st
    if kind == "doclingmd":
        return F.from_markdown(pathlib.Path(str(f) + ".expected.md").read_text(encoding="utf-8", errors="replace"))
    if fmt == "csv":
        return csv_struct(f)
    if fmt == "epub":
        return epub_spine(f)
    h = wdir / "ref" / fmt / (f.stem + ".html")
    if not h.exists():
        raise FileNotFoundError("no LibreOffice reference for " + f.name)
    return F.from_html(h.read_text(encoding="utf-8", errors="replace"))
