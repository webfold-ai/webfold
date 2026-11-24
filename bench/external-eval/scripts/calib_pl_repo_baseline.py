#!/usr/bin/env python3
"""Calibration for the PL set: run the PL repo's own 2021 'baseline (text markup)' function
(run_baseline_2, extracted verbatim from data/src/pl/tests - comparison/comparison_news.py) and
score it with this harness's PL scorer. Writes results/calibration_pl_repo_baseline.json."""
import ast
import json
import re
import sys
from pathlib import Path

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE))
import datasets  # noqa: E402
import score_all  # noqa: E402
from lxml import html as lxml_html  # noqa: E402

EXT = HERE.parent
SRC = EXT / "data" / "src" / "pl" / "tests — comparison" / "comparison_news.py"
PUBLISHED = {"pl_news": 0.660, "pl_forums": 0.364}  # README 01.06.2021, 'baseline (text markup)' F


def load_document_string(path):
    """Verbatim port of the PL repo's load_document_string (comparison_news.py): read as text
    (default encoding), and on UnicodeDecodeError read bytes and decode with chardet's guess."""
    import chardet
    try:
        with open(path, "r") as inputf:
            htmlstring = inputf.read()
    except UnicodeDecodeError:
        with open(path, "rb") as inputf:
            htmlbinary = inputf.read()
        guessed_encoding = chardet.detect(htmlbinary)["encoding"]
        htmlstring = htmlbinary
        if guessed_encoding is not None:
            try:
                htmlstring = htmlbinary.decode(guessed_encoding)
            except UnicodeDecodeError:
                htmlstring = htmlbinary
    return htmlstring


def load_run_baseline_2():
    tree = ast.parse(SRC.read_text(encoding="utf-8"))
    fn = [n for n in tree.body if isinstance(n, ast.FunctionDef) and n.name == "run_baseline_2"][0]
    ns = {"re": re, "html": lxml_html}
    exec(compile(ast.Module(body=[fn], type_ignores=[]), "pl_repo_baseline", "exec"), ns)
    return ns["run_baseline_2"]


def main():
    fn = load_run_baseline_2()
    out = {}
    for bench, pub in PUBLISHED.items():
        tot = [0, 0, 0, 0]
        items = datasets.BENCHES[bench]()
        for it in items:
            html_text = load_document_string(it["path"])  # the PL repo's own loader, ported verbatim
            c = score_all._pl_count(fn(html_text), it)
            tot = [a + b for a, b in zip(tot, c)]
        tp, fn_, fp, tn = tot
        f = 2 * tp / (2 * tp + fp + fn_)
        out[bench] = {"published_F": pub, "reproduced_F": round(f, 4), "diff": round(f - pub, 4),
                      "precision": round(tp / (tp + fp), 4), "recall": round(tp / (tp + fn_), 4),
                      "n_pages": len(items)}
    (EXT / "results" / "calibration_pl_repo_baseline.json").write_text(
        json.dumps({"note": "PL repo 2021 run_baseline_2 scored with this harness's PL scorer",
                    "tools": out}, indent=2), encoding="utf-8")
    print(json.dumps(out, indent=2))


if __name__ == "__main__":
    main()
