#!/usr/bin/env python3
"""Write entries/<page>.json: the data the website's Measured block consumes, built only from the retained
result files in results/. Shape = `{slug, measured: MeasuredBlock[]}` with exactly the fields of the website's
`MeasuredBlock` type (id, title, date, question, corpus, tools, metrics, head, rows, reproduce, limits, source).

  build_entries.py [--label after] [--date 2026-11-12] [--webfold-commit HASH] [--superdocuments-commit HASH] [--bench-commit HASH]
"""
import json, pathlib, subprocess, sys, importlib.metadata as md

ROOT = pathlib.Path(__file__).resolve().parent.parent
a = sys.argv


def arg(n, d=""):
    return a[a.index(n) + 1] if n in a else d


LABEL, DATE = arg("--label", "after"), arg("--date", "2026-11-12")
SD_COMMIT, BENCH_COMMIT = arg("--superdocuments-commit", "unrecorded"), arg("--bench-commit", "unrecorded")
PAGES = {"rtf": ["rtf"], "docx": ["docx"], "pptx": ["pptx"], "spreadsheets": ["xlsx", "xls", "ods", "csv"],
         "opendocument": ["odt", "ods", "odp"], "epub": ["epub"]}
KEY_METRIC = {"rtf": ("headings", "Headings"), "docx": ("cells", "Table cells"), "pptx": ("speaker_notes", "Speaker notes"), "spreadsheets": ("cells", "Table cells"),
              "opendocument": ("cells", "Table cells"), "epub": ("spine_order", "Spine order")}
GROUPS = [("generated-truth", "generated files with truth by construction", "truth"),
          ("libreoffice-agreement", "agreement with a LibreOffice export (not truth)", "agreement"),
          ("pandoc-golden", "agreement with Pandoc's own golden files (self-referential for Pandoc)", "agreement")]
METRIC_DEFS = [
    ("Overall", "Mean of token F1 and structure, per file; then mean over files with a bootstrap 95% CI (1000 resamples, seed 7)."),
    ("Token F1", "F1 of the multiset of output tokens against the expected text (NFKC, case-folded, Unicode words, one token per CJK character)."),
    ("Structure", "Mean of the applicable ones among: heading text F1, list-item F1, table-cell F1 (whole-cell match), link-target F1, recall of footnote, speaker-note and comment bodies, recall of formula cached values, image-count ratio."),
    ("Table cells", "Multiset F1 of normalised table cells: a cell counts only when its whole text matches."),
    ("Notes and comments", "Recall of footnote, endnote, speaker-note and review-comment bodies found anywhere in the output."),
    ("Spine order", "EPUB: longest increasing subsequence of the positions of the spine items found in the output, over items found (1.0 = reading order kept)."),
    ("Converted / claimed", "Files the tool converted over files of the format it claims to read. Formats a tool does not claim are not counted and not shown; error, timeout and crash are failures and are counted."),
    ("Cold CPU s", "Median over files of the median of repeated one-process-per-call runs (start-up and file read included), user plus system CPU seconds of the child. Only successful calls."),
]
GENERAL_LIMITS = [
    "Agreement with a LibreOffice export is agreement, not accuracy: where LibreOffice is wrong or empty a tool can be penalised for being right. Files with an empty reference are skipped and counted in the result files.",
    "Pandoc is run as 3.1.3 against goldens written for Pandoc's current development branch, so Pandoc scores on its own goldens are below 1.0 for version reasons.",
    "Visual fidelity (fonts, colours, layout) is not measured: the output is Markdown. Images are counted, not compared.",
    "Timings come from a shared 4-core virtual machine with a load average above the core count; CPU seconds are the figure to read, and tools are compared within one table only.",
    "Docling and Unstructured are not run (their installs exceed the disk budget of the benchmark machine); their test files are used as corpora.",
    "Supersedes the 2026-09 speed-only comparison with anydoc on a few fixtures: that run counted failed calls as timings and ranked speed without fidelity.",
]
PAGE_LIMITS = {
    "rtf": ["Only RTF the corpora contain: 63 public files plus 5 generated. Embedded objects, pictures and legacy \\\\pict data are listed, not decoded."],
    "docx": ["Tracked changes are exposed in their accepted form by every tool here; review comments are scored as recall of the comment body only."],
    "pptx": ["Slide order is scored through the text order; slide layout, SmartArt and chart data are not scored."],
    "spreadsheets": ["Formulas are scored as cached values, not as formula text. Cell formatting, merged-cell geometry and charts are not scored; a Markdown table cannot show a merge."],
    "opendocument": ["ODT, ODS and ODP are scored with the same structure metrics as their OOXML counterparts; draw shapes and embedded objects are not scored."],
    "epub": ["Reading order is scored from the package spine of each file. Standard Ebooks and the W3C epubcheck valid files are not in the corpus: the epubcheck valid set ships as unpacked directories, not .epub files."],
}


def versions(webfold):
    v = {}
    try:
        v["Pandoc"] = subprocess.run(["pandoc", "--version"], capture_output=True, text=True).stdout.splitlines()[0].replace("pandoc ", "")
        v["LibreOffice"] = subprocess.run(["soffice", "--version"], capture_output=True, text=True).stdout.split("\n")[0].replace("LibreOffice ", "").split(" ")[0]
    except Exception:  # noqa: BLE001
        pass
    for tool, pkg in (("markitdown", "markitdown"), ("python-docx", "python-docx"), ("python-pptx", "python-pptx"), ("openpyxl", "openpyxl"), ("pandas-calamine", "python-calamine"),
                      ("xlrd", "xlrd"), ("odfpy", "odfpy"), ("ebooklib", "EbookLib"), ("striprtf", "striprtf")):
        try:
            v[tool] = md.version(pkg)
        except Exception:  # noqa: BLE001
            pass
    v["tika"] = "tika-app 3.3.3"; v["anydoc"] = "0.2.4 @ 261fc257"; v["webfold"] = "superdocuments 0.9.0 @ " + webfold
    v["libreoffice"] = v.get("LibreOffice", "")
    v["pandoc"] = v.get("Pandoc", "")
    return v


ROLE = {"webfold": "subject (superdocuments)", "pandoc": "converter (Markdown, GFM)", "libreoffice": "converter (HTML export, headless)", "tika": "converter (XHTML)", "anydoc": "converter (Markdown)",
        "markitdown": "converter (Markdown)"}


def pct(x):
    return "%.0f%%" % (100 * x)


def fmt(d):
    return "-" if not d else "%.3f" % d["mean"]


def main():
    ver = versions(SD_COMMIT)
    out_dir = ROOT / "entries"; out_dir.mkdir(exist_ok=True)
    manifest = json.loads((ROOT / "corpus" / "manifest.json").read_text())
    for page, fmts in PAGES.items():
        sums = {f: json.loads((ROOT / "results" / f"{f}.summary.{LABEL}.json").read_text()) for f in fmts if (ROOT / "results" / f"{f}.summary.{LABEL}.json").exists()}
        if not sums:
            continue
        speeds = {f: json.loads((ROOT / "results" / f"{f}.speed.{LABEL}.json").read_text()) for f in fmts if (ROOT / "results" / f"{f}.speed.{LABEL}.json").exists()}
        tools = sorted({t for s in sums.values() for g in s.values() if isinstance(g, dict) for t in g.get("tools", {})}, key=lambda t: (t != "webfold", t))
        npub = sum(1 for e in manifest if e["format"] in sums)
        ngen = sum(1 for f in sums for _ in (ROOT / "corpus" / "generated" / f).glob("*.truth.json"))
        suites = sorted({e["source"] for e in manifest if e["format"] in sums})
        corpus = ("%d public files from the test suites and fixture sets of %s (pinned by commit and SHA-256 in corpus/manifest.json; licences per suite in SOURCES.md; nothing redistributed) "
                  "plus %d generated files with truth by construction (Apache-2.0)." % (npub, ", ".join(suites), ngen))
        blocks = []
        key, keyname = KEY_METRIC[page]
        for g, gtitle, truth in GROUPS:
            rows = []
            for f, s in sums.items():
                if g not in s:
                    continue
                for t, d in sorted(s[g]["tools"].items(), key=lambda kv: (kv[0] != "webfold", -(kv[1]["overall"]["mean"] if kv[1]["overall"] else -1))):
                    fl = "%d / %d / %d" % tuple(d["failures"].get(k, 0) for k in ("error", "timeout", "crash"))
                    o = d["overall"]
                    rows.append([f, t, "%d / %d (%s)" % (d["converted"], d["files"], pct(d["success_rate"])), fl,
                                 "-" if not o else "%.3f [%.3f, %.3f]" % (o["mean"], o["ci95"][0], o["ci95"][1]), fmt(d["token_f1"]), fmt(d["structure"]), fmt(d["cells"]), fmt(d[key]),
                                 str(d["converted"])])
            if rows:
                blocks.append({"id": "fidelity-" + g, "title": "Fidelity: " + gtitle, "date": DATE,
                               "question": "How faithfully does each tool that claims %s read these files (%s), and how often does it fail?" % (", ".join(sums), gtitle),
                               "corpus": corpus, "tools": [{"name": t, "version": ver.get(t, ""), "role": ROLE.get(t, "library, plain documented extraction recipe")} for t in tools],
                               "metrics": [{"name": n, "definition": dfn} for n, dfn in METRIC_DEFS[:7]],
                               "head": ["Format", "Tool", "Converted / claimed", "Failed (error / timeout / crash)", "Overall [95% CI]", "Token F1", "Structure", "Table cells", keyname, "n"],
                               "rows": rows,
                               "reproduce": {"command": "cd bench/tests/formats-fidelity-v1 && ./reproduce.sh " + ",".join(sums), "ref": "github.com/webfold-ai/webfold/tree/main/bench, bench/tests/formats-fidelity-v1 (README.md, harness/, results/)"},
                               "limits": GENERAL_LIMITS + PAGE_LIMITS[page] + (["Scores are agreement with another tool's output, never accuracy; read the cross-run matrix in RESULTS.md before ranking."] if truth == "agreement" else ["Small n: the generated set is a few adversarial files per format, chosen to probe known hard cases; it is not a sample of real documents."]),
                               "source": "bench/tests/formats-fidelity-v1/results/%s.summary.%s.json (+ files.%s.json, disagreements)" % ("{" + ",".join(sums) + "}", LABEL, LABEL)})
        rows = []
        for f, j in speeds.items():
            s = sums.get(f, {})
            for t, d in j["tools"].items():
                c, cp, h, r = d.get("cold_seconds"), d.get("cold_cpu_seconds"), d.get("hot_seconds"), d.get("peak_rss_kib")
                fid = [s.get(g, {}).get("tools", {}).get(t, {}).get("overall") for g in ("generated-truth", "libreoffice-agreement")]
                rows.append([f, t, "%d / %d (%s)" % (d["succeeded"], d["files"], pct(d.get("success_rate", d["succeeded"] / max(1, d["files"])))),
                             "-" if not cp else "%.3f" % cp["median"], "-" if not c else "%.3f [%.3f, %.3f]" % (c["median"], c["q1"], c["q3"]), "-" if not h else "%.4f" % h["median"],
                             "-" if not r else "%.0f" % (r["median"] / 1024), fmt(fid[0]), fmt(fid[1])])
        if rows:
            j0 = next(iter(speeds.values()))
            blocks.append({"id": "speed", "title": "Speed at stated fidelity", "date": DATE,
                           "question": "How long does each tool take per file, with the share of calls that succeeded and the fidelity of the same tool on the same format beside it?",
                           "corpus": "Up to 20 files per format spread over the size range of all corpus files of the format, whether or not any tool converts them (%s)." % corpus,
                           "tools": [{"name": t, "version": ver.get(t, ""), "role": ROLE.get(t, "library, plain documented extraction recipe")} for t in tools],
                           "metrics": [{"name": n, "definition": dfn} for n, dfn in METRIC_DEFS if n in ("Cold CPU s", "Converted / claimed", "Overall")] + [{"name": "Hot s", "definition": "In-process median seconds after warm-up (webfold and the Python libraries only; Pandoc, LibreOffice, Tika and anydoc are separate programs and have no hot figure here)."}],
                           "head": ["Format", "Tool", "Succeeded / sampled", "Cold CPU s (median)", "Cold wall s (median [Q1, Q3])", "Hot s (median)", "Peak RSS MiB", "Overall, generated truth", "Overall, LibreOffice agreement"],
                           "rows": rows,
                           "reproduce": {"command": "cd bench/tests/formats-fidelity-v1 && ./reproduce.sh " + ",".join(sums), "ref": "github.com/webfold-ai/webfold/tree/main/bench, bench/tests/formats-fidelity-v1 (harness/speed.py)"},
                           "limits": ["Load average at the start of the speed run: %s on %s cores." % ("/".join("%.1f" % x for x in j0["loadavg_start"]), j0["machine"]["cores"])] + GENERAL_LIMITS + PAGE_LIMITS[page],
                           "source": "bench/tests/formats-fidelity-v1/results/%s.speed.%s.json" % ("{" + ",".join(speeds) + "}", LABEL)})
        (out_dir / f"{page}.json").write_text(json.dumps({"slug": page, "measured": blocks,
                                                                "supersedes": {"documents-" + page: "2026-09-24 speed-only comparison with anydoc on public fixtures: superseded by the blocks here (fidelity beside speed, success rate, failures shown)",
                                                                               **({"cli-pool": "2026-09-25 calls-per-second pool counted failed calls (80 of 288 Pandoc xlsx calls) as calls: not re-measured here; do not quote its figures as speed"} if page in ("docx", "spreadsheets") else {})}, "commits": {"superdocuments": SD_COMMIT, "webfold": BENCH_COMMIT}}, indent=1, ensure_ascii=False) + "\n")
        print(page, len(blocks), "blocks")


main()
