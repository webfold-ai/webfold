"""Item loaders for each benchmark. Each returns a list of dicts:
    {"id": str, "path": str (HTML file, may be .gz), ...benchmark-specific annotation}
Paths point into data/src, the trimmed clones described in README.md.
"""
import importlib.util
import json
from pathlib import Path

EXT = Path(__file__).resolve().parent.parent
SRC = EXT / "data" / "src"


def scrapinghub():
    gt = json.load(open(SRC / "scrapinghub" / "ground-truth.json", encoding="utf-8"))
    return [{"id": k, "path": str(SRC / "scrapinghub" / "html" / f"{k}.html.gz")} for k in gt]


def wcxb_split(split):
    base = SRC / "wcxb" / split
    items = []
    for f in sorted((base / "ground-truth").glob("*.json")):
        items.append({"id": f.stem, "path": str(base / "html" / f"{f.stem}.html.gz")})
    return items


def wcxb_test():
    return wcxb_split("test")


def wcxb_dev():
    return wcxb_split("dev")


# All eight WCEB sub-datasets (paper Table 1 counts: 700, 738, 71, 1379, 180, 621, 115, 181).
WCEB_SUBSETS = ["cetd", "cleaneval", "cleanportaleval", "dragnet", "google-trends-2017",
                "l3s-gn1", "readability", "scrapinghub"]


def wceb(sub):
    base = EXT / "data" / "wceb" / "combined"
    gt = [json.loads(l) for l in open(base / "ground-truth" / f"{sub}.jsonl", encoding="utf-8")]
    return [
        {"id": r["page_id"], "path": str(base / "html" / sub / f"{r['page_id']}.html"),
         "plaintext": r["plaintext"]}
        for r in gt
    ]


def trafilatura_eval():
    base = SRC / "trafilatura" / "tests"
    data = json.load(open(base / "evaldata.json", encoding="utf-8"))
    items = []
    for url, ann in data.items():
        path = None
        for sub in ("cache", "eval"):
            p = base / sub / ann["file"]
            if p.is_file():
                path = p
                break
        if path is None:
            raise FileNotFoundError(ann["file"])
        items.append({"id": url, "path": str(path), "with": ann["with"], "without": ann["without"]})
    return items


def _load_module(path, name):
    spec = importlib.util.spec_from_file_location(name, path)
    mod = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(mod)
    return mod


def pl(which):
    """which: 'news' or 'forums'. Annotations are EVAL_PAGES dicts in the PL repo."""
    base = SRC / "pl" / "tests — comparison"
    mod = _load_module(base / f"evaldata_{which}.py", f"evaldata_{which}")
    items = []
    for url, ann in mod.EVAL_PAGES.items():
        items.append({"id": url, "path": str(base / "eval" / ann["file"]),
                      "with": ann["with"], "without": ann["without"]})
    return items


def daniel():
    """DANIEL corpus (Lejeune & Zhu 2018) as used by Lejeune & Barbaresi 2020: html files that have
    an exactly named reference in reference/; the 431 extra references without html are unused."""
    base = SRC / "waddle" / "corpora" / "Corpus_daniel_v2.1"
    lg = json.load(open(base / "doc_lg.json", encoding="utf-8"))
    items = []
    for f in sorted((base / "html").iterdir()):
        ref = base / "reference" / f.name
        if f.name in lg and ref.is_file():
            items.append({"id": f.name, "path": str(f), "ref": str(ref), "lang": lg[f.name]})
    return items


BENCHES = {
    "sh": scrapinghub,
    "wcxb_test": wcxb_test,
    "wcxb_dev": wcxb_dev,
    "trafeval": trafilatura_eval,
    "pl_news": lambda: pl("news"),
    "pl_forums": lambda: pl("forums"),
    "daniel": daniel,
}
for _s in WCEB_SUBSETS:
    BENCHES[f"wceb_{_s}"] = (lambda s: (lambda: wceb(s)))(_s)
