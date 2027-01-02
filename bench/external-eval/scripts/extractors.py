"""Uniform main-content extractors for the external evaluation (round 2).

Every extractor takes (html_str, bench) and returns a dict:
    {"text": plain text, "md": markdown or None, "paras": list or None}
or raises. `bench` selects the official runner configuration of each benchmark (justext
stoplist and parameters, readability output form, html_text layout guessing); see CONFIG below
and README.md. `paras` is only filled for DANIEL, where waddle's segmentation rule per tool is
applied before the <p>-wrapping (see score_all.py score_daniel).

Decoding: every page is read as bytes and decoded once with trafilatura.utils.decode_file (charset
detection), and that single string is given to every tool. webfold receives the same string,
written as UTF-8. The raw bytes are given to the webfold CLI in a separate pass (tool "webfold_raw")
to record whether it accepts the file as delivered (webfold_raw_exit); that pass is never timed.

webfold is run exactly as a user would: `webfold scrape <file> <base> --json`, reading "markdown"
(base = the page URL on WebMainBench, http://localhost/ elsewhere; see WEBFOLD_BASE).
"""
import gzip
import hashlib
import json
import os
import re
import subprocess
import tomllib
from pathlib import Path

HERE = Path(__file__).resolve().parent
EXT = HERE.parent
os.environ.setdefault("NLTK_DATA", str(EXT / "data" / "nltk_data"))  # punkt_tab (newspaper4k)
SCRATCH = EXT / "data" / "tmp"  # per-process webfold input files, deleted after each call
SCRATCH.mkdir(parents=True, exist_ok=True)

REPO_ROOT = HERE.parents[2]
WEBFOLD_BIN = os.environ.get("WEBFOLD_BIN", str(REPO_ROOT / "target" / "release" / "webfold"))


def require_current_webfold(root=REPO_ROOT, binary=None):
    """Preflight once, outside timed extraction. Never fall back to an old release."""
    binary = Path(binary or WEBFOLD_BIN).resolve(strict=True)
    version = tomllib.loads((root / "Cargo.toml").read_text())["package"]["version"]
    revision = subprocess.check_output(
        ["git", "-C", str(root), "rev-parse", "HEAD"], text=True, timeout=15).strip()
    subprocess.run(["git", "-C", str(root), "diff", "--quiet", "HEAD", "--",
                    "Cargo.toml", "Cargo.lock", "build.rs", "src", "crates", "assets"],
                   check=True, timeout=15)
    doctor = json.loads(subprocess.check_output(
        [str(binary), "doctor", "--json"], text=True, timeout=15))
    if (doctor.get("webfold_version"), doctor.get("git_head"), doctor.get("build_profile")) != (version, revision, "release"):
        raise RuntimeError(f"stale/unverified Webfold: expected {version} {revision} release, got {doctor}")
    with binary.open("rb") as f:
        digest = hashlib.file_digest(f, "sha256").hexdigest()
    return {"doctor": doctor, "binary_sha256": digest, "checkout": revision}

# webfold resolves relative links against its `base` argument. Without one it uses the local path of the
# input file, so output depended on where the harness was checked out (round-3 review). Every text benchmark
# gives its tools no URL, so webfold gets this fixed neutral base there. WebMainBench passes each page's URL,
# the same URL the official runner gives trafilatura.
WEBFOLD_BASE = "http://localhost/"

# [text](url) and ![alt](url), with nested brackets in the text and balanced parentheses in the URL.
# Applied repeatedly so that [[text](u)](v) is fully unwrapped.
_IMG_RE = re.compile(r"!\[((?:[^\[\]]|\[[^\[\]]*\])*)\]\((?:[^()\s]|\([^()\s]*\))*\)")
_LINK_RE = re.compile(r"\[((?:[^\[\]]|\[[^\[\]]*\])*)\]\((?:[^()\s]|\([^()\s]*\))*\)")


def strip_links_images(md):
    """Remove image syntax and unwrap link syntax to the link text (nested brackets handled)."""
    prev = None
    while prev != md:
        prev = md
        md = _IMG_RE.sub("", md)
        md = _LINK_RE.sub(r"\1", md)
    return md

JT_PARAMS = (50, 200, 0.1, 0.2, 0.2, 200, True)  # ScrapingHub, WCEB and trafilatura eval runners

# resiliparse flags of the WCEB runner (extractors/extractors.py extract_resiliparse)
WCEB_RESILI = {"preserve_formatting": True, "main_content": True, "list_bullets": False,
               "comments": False, "links": False, "alt_texts": False}

# Per-benchmark runner configuration, copied from each benchmark's own runner code.
#   sh: ScrapingHub runners (English justext stoplist, html_text default layout)
#   wceb: WCEB extractors.py (justext English stoplist with JT_PARAMS joined by a space, readability
#         and html_text with the default guess_layout=True, resiliparse WCEB_RESILI flags)
#   trafeval: trafilatura eval runners (union stoplist, html_text guess_layout=False, raw readability
#         summary()); the default for the other benchmarks.
#   daniel: waddle get_paragraphs_JT (union of justext stoplists, justext DEFAULT thresholds)
CONFIG = {
    "sh": {"justext": "English", "justext_defaults": False, "join": "\n",
           "html_text_guess_layout": True, "readability_raw": False, "resiliparse": None},
    "wceb": {"justext": "English", "justext_defaults": False, "join": " ",
             "html_text_guess_layout": True, "readability_raw": False, "resiliparse": WCEB_RESILI},
    "trafeval": {"justext": "union", "justext_defaults": False, "join": "\n",
                 "html_text_guess_layout": False, "readability_raw": True, "resiliparse": None},
    "daniel": {"justext": "union", "justext_defaults": True, "join": "\n",
               "html_text_guess_layout": False, "readability_raw": False, "resiliparse": None},
}
DEFAULT_CONFIG = {"justext": "union", "justext_defaults": False, "join": "\n",
                  "html_text_guess_layout": False, "readability_raw": False, "resiliparse": None}


def cfg(bench):
    """Runner configuration for a benchmark name (out-tags are not part of the name)."""
    key = "wceb" if bench.startswith("wceb_") else bench
    return CONFIG.get(key, DEFAULT_CONFIG)


def read_raw(path):
    """Original bytes of the page as delivered (gunzipped if *.gz)."""
    p = str(path)
    opener = gzip.open if p.endswith(".gz") else open
    with opener(p, "rb") as f:
        return f.read()


_DECODE = None


def decode(raw):
    global _DECODE
    if _DECODE is None:
        from trafilatura.utils import decode_file
        _DECODE = decode_file
    return _DECODE(raw)


def read_html(path):
    return decode(read_raw(path))


def md_to_text(md):
    """Strip markdown syntax to plain text. Conversion rules:
    code fences dropped (content kept); images removed; [text](url) -> text;
    <url> autolinks and raw HTML tags removed; heading/quote/list markers removed;
    table pipes -> spaces, separator rows dropped; emphasis/code/strike markers removed."""
    out = []
    for line in md.splitlines():
        s = line.rstrip()
        if re.match(r"^\s*(```|~~~)", s):
            continue
        if re.match(r"^\s*(\|?\s*:?-{2,}:?\s*\|?)+\s*$", s) and "-" in s:
            continue
        prev = None
        while prev != s:  # nested links: [[text](u)](v)
            prev = s
            s = _IMG_RE.sub(" ", s)
            s = _LINK_RE.sub(r"\1", s)
        s = re.sub(r"\[([^\]]*)\]\[[^\]]*\]", r"\1", s)
        s = re.sub(r"<https?://[^>]+>", " ", s)
        s = re.sub(r"</?[a-zA-Z][^>]*>", " ", s)
        s = re.sub(r"^\s{0,3}#{1,6}\s+", "", s)
        s = re.sub(r"^\s*>+\s?", "", s)
        s = re.sub(r"^\s*(?:[-*+]|\d+[.)])\s+", "", s)
        s = s.replace("|", " ")
        s = re.sub(r"(\*\*|__|~~|\*|`)", "", s)
        out.append(s)
    text = "\n".join(out)
    return re.sub(r"\n{3,}", "\n\n", text).strip()


def _run_webfold_file(path, base=None):
    proc = subprocess.run([WEBFOLD_BIN, "scrape", str(path), base or WEBFOLD_BASE, "--json"],
                          capture_output=True, text=True, timeout=120)
    return proc


def webfold_extract(html, bench="", daniel=False, base=None):
    """Decoded string written as UTF-8 to a temp file, then `webfold scrape <file> <base> --json`."""
    path = SCRATCH / f"webfold_input_{os.getpid()}.html"
    path.write_text(html, encoding="utf-8", errors="strict")
    proc = _run_webfold_file(path, base)
    try:
        path.unlink()
    except OSError:
        pass
    if proc.returncode != 0:
        raise RuntimeError(f"webfold exit {proc.returncode}: {proc.stderr[:200]}")
    data = json.loads(proc.stdout)
    md = data.get("markdown") or ""
    out = {"text": md_to_text(md), "md": md}
    if daniel:
        out["paras"] = [t for t in (md_to_text(p) for p in md.split("\n\n")) if t]
    return out


def webfold_raw_exit(raw_bytes, base=None):
    """Whether the webfold CLI accepts the page as delivered (raw bytes, no decoding by us)."""
    path = SCRATCH / f"webfold_raw_{os.getpid()}.html"
    path.write_bytes(raw_bytes)
    proc = _run_webfold_file(path, base)
    try:
        path.unlink()
    except OSError:
        pass
    return {"exit": proc.returncode, "stderr": proc.stderr[:160] if proc.returncode else ""}


def trafilatura_extract(html, bench="", daniel=False):
    import trafilatura
    txt = trafilatura.extract(html, include_comments=False) or ""
    out = {"text": txt, "md": None}
    if daniel:
        out["paras"] = txt.split("\n")
    return out


def _jt_stoplist(bench):
    import justext
    if cfg(bench)["justext"] == "English":
        return justext.get_stoplist("English")
    from trafilatura.external import jt_stoplist_init
    return jt_stoplist_init()


def justext_extract(html, bench="", daniel=False):
    import justext
    c = cfg(bench)
    params = () if c["justext_defaults"] else JT_PARAMS
    paras = justext.justext(html, _jt_stoplist(bench), *params)
    kept = [p.text for p in paras if not p.is_boilerplate]
    out = {"text": c["join"].join(kept), "md": None}
    if daniel:
        out["paras"] = kept
    return out


def readability_extract(html, bench="", daniel=False):
    import html_text
    from readability import Document
    if cfg(bench)["readability_raw"]:
        # trafeval runner: Document(html).summary() written raw (no html_partial)
        raw = Document(html).summary()
        out = {"text": raw, "md": None}
        if daniel:
            out["paras"] = raw.split("\n")  # waddle READABILITY: raw summary split on newlines
        return out
    summary = Document(html).summary(html_partial=True)
    text = html_text.extract_text(summary, guess_layout=cfg(bench)["html_text_guess_layout"]) or ""
    out = {"text": text, "md": None}
    if daniel:
        out["paras"] = summary.split("\n")
    return out


def boilerpy3_extract(html, bench="", daniel=False):
    from boilerpy3 import extractors
    txt = extractors.ArticleExtractor().get_content(html) or ""
    out = {"text": txt, "md": None}
    if daniel:
        out["paras"] = txt.split("\n")
    return out


def newspaper_extract(html, bench="", daniel=False):
    from newspaper import Article
    a = Article(url="")
    a.html = html
    a.is_downloaded = True
    a.parse()
    txt = a.text or ""
    out = {"text": txt, "md": None}
    if daniel:
        out["paras"] = txt.split("\n\n")
    return out


_GOOSE = None


def goose_extract(html, bench="", daniel=False):
    global _GOOSE
    from goose3 import Goose
    if _GOOSE is None:
        _GOOSE = Goose({"enable_image_fetching": False})
    art = _GOOSE.extract(raw_html=html)
    txt = art.cleaned_text or ""
    out = {"text": txt, "md": None}
    if daniel:
        out["paras"] = txt.split("\n\n")
    return out


def resiliparse_extract(html, bench="", daniel=False):
    from resiliparse.extract.html2text import extract_plain_text
    from resiliparse.parse.html import HTMLTree
    flags = cfg(bench)["resiliparse"]
    if flags is None:
        txt = extract_plain_text(html, main_content=True) or ""
    else:  # WCEB runner: HTMLTree.parse, then the WCEB flags
        txt = extract_plain_text(HTMLTree.parse(html), **flags) or ""
    out = {"text": txt, "md": None}
    if daniel:
        out["paras"] = txt.split("\n")
    return out


def html_text_extract(html, bench="", daniel=False):
    """Full-page text with no main-content selection (the floor in each benchmark's table)."""
    import html_text
    txt = html_text.extract_text(html, guess_layout=cfg(bench)["html_text_guess_layout"]) or ""
    out = {"text": txt, "md": None}
    if daniel:
        out["paras"] = txt.split("\n")
    return out


def baseline_extract(html, bench="", daniel=False):
    """trafilatura's 'baseline (text markup)' extractor, the calibration row."""
    from trafilatura.core import baseline
    _, txt, _ = baseline(html)
    txt = txt or ""
    out = {"text": txt, "md": None}
    if daniel:
        out["paras"] = txt.split("\n")
    return out


TOOLS = {
    "webfold": webfold_extract,
    "trafilatura": trafilatura_extract,
    "readability": readability_extract,
    "justext": justext_extract,
    "boilerpy3": boilerpy3_extract,
    "goose3": goose_extract,
    "resiliparse": resiliparse_extract,
    "html_text": html_text_extract,
    "baseline": baseline_extract,
}
# Run in child processes with a hard timeout (SIGALRM does not stop newspaper4k, which catches it).
ISOLATED_TOOLS = {"newspaper4k": newspaper_extract}
TOOLS_ALL = dict(TOOLS, **ISOLATED_TOOLS)


def warm(tool):
    """Import (and run once) an isolated tool in the parent process, before the per-page forks.
    The children inherit the loaded module, so the import is not timed as part of a page."""
    if tool == "newspaper4k":
        from newspaper import Article
        a = Article(url="")
        a.html = "<html><body><p>Warm up sentence for the newspaper parser.</p></body></html>"
        a.is_downloaded = True
        try:
            a.parse()
        except Exception:  # warm-up only; a failure shows up per page instead
            pass


def raw_rejects_summary(bench_dir_name):
    """Counts of pages the webfold CLI rejects as delivered, from data/out/<bench>/webfold_raw.json.gz.
    Returns None when that pass has not been run. Written into results/<bench>.json at scoring time."""
    import gzip
    p = EXT / "data" / "out" / bench_dir_name / "webfold_raw.json.gz"
    if not p.exists():
        return None
    d = json.load(gzip.open(p, "rt", encoding="utf-8"))
    res = d["results"]
    rej = {k: v["extra"]["raw_webfold"] for k, v in res.items()
           if (v.get("extra") or {}).get("raw_webfold", {}).get("exit")}
    return {"pages": len(res), "rejected": len(rej),
            "examples": [{"id": k, "exit": v["exit"], "stderr": v["stderr"]} for k, v in list(rej.items())[:5]]}


def package_versions():
    from importlib import metadata
    names = ["trafilatura", "readability-lxml", "justext", "boilerpy3", "newspaper4k",
             "goose3", "resiliparse", "html-text", "lxml", "rouge-score", "html2text"]
    out = {}
    for n in names:
        try:
            out[n] = metadata.version(n)
        except metadata.PackageNotFoundError:
            out[n] = None
    return out
