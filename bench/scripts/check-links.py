#!/usr/bin/env python3
"""Check every link target in the repository's tracked Markdown and JSON files.

Usage:  python3 bench/scripts/check-links.py [--report] [--list-skipped] [PATH ...]
Run from anywhere inside the repository; PATH limits the check to those files or directories.
Exit status 1 if anything is reported (--report always exits 0).

What is checked
  Markdown  inline links and images `[t](target)`, reference definitions `[id]: target`, autolinks `<url>`,
            HTML `href=`/`src=` attributes. Fenced code blocks and inline code spans are not links and are skipped.
  JSON      every string value is searched for the same forms (Markdown links, `href=`/`src=`), a string that is itself a
            `file://` URL, and, in a key named `artifacts`, the comma-separated repository paths it lists.

What is reported (one line each: file:line, kind, target)
  broken-path    a relative target (or a target starting with `/`, which GitHub resolves from the repository root) that is not
                 a tracked file or directory. The check is against `git ls-files`, so a file that exists only in a working
                 tree (untracked or ignored) is broken for every reader of the repository.
  broken-anchor  `file.md#heading` or `#heading` where the Markdown file has no such heading (GitHub's slug rules) or
                 `<a id/name>`.
  file-url       any `file://` link target (it points at the author's disk, not at anything a reader has).
  marketing      any link target mentioning the internal marketing repository (this repository is meant to become public).
  Targets with a scheme (http, https, mailto, ...) are not fetched; only the `marketing` and `file-url` rules apply to them.

SKIPPED lists captured output (links that belong to the converted or crawled documents, not to this repository) and frozen
snapshots. Every entry carries its reason and the count of links skipped is printed (`--list-skipped` shows them); nothing
else is ignored. BUNDLED counts links to raw review artifacts that exist only inside the byte-pinned review bundle (see below).
  marketing      is also reported for any occurrence of the name in any tracked text file, not only in link targets.
"""
import json
import os
import re
import subprocess
import sys
import unicodedata
from collections import Counter, defaultdict
from urllib.parse import unquote

ROOT = subprocess.run(["git", "rev-parse", "--show-toplevel"], capture_output=True, text=True, cwd=os.path.dirname(os.path.abspath(__file__))).stdout.strip()

# (substring of the file path, reason). A link in a file under the prefix is not checked for broken-path/broken-anchor; file-url and
# marketing are still reported. Add an entry only for captured output, never for authored documents.
SKIPPED = [
    ("bench/demo/au-public-docs/out/", "converter output of the demo's documents (webfold 0.1.0 Markdown/JSON): image placeholders img_N.png whose images were never written, footnote anchors and markers of the source documents; the output is the record, so it is not edited"),
    ("bench/demo/au-public-docs/site/data/docs/", "the same converter output as shown by the demo page, plus the first 3,000 characters of the saved ABS HTML page (root-relative links of abs.gov.au)"),
    ("bench/tests/lexbench/tasks/", "scenario fixtures: HTML served by the benchmark's own test server (/v0_4/... paths exist only there)"),
    ("bench/seo-audit-bench/defects.json", "SEO audit defect catalogue: HTML snippets planted into generated fixture sites (site-relative paths exist only on the fixture server, and some are broken on purpose)"),
    ("bench/competitive/firecrawl_maxun/raw/", "raw captured peer output: site-relative links of the crawled pages"),
    ("bench/competitive/firecrawl_maxun/fixtures/", "gold-standard link lists of the fixture sites (site-relative paths of the fixture, not files of this repository)"),
    ("bench/competitive/steel/fixtures/", "gold-standard link lists of the fixture sites (site-relative paths of the fixture, not files of this repository)"),
    ("bench/tests/harness/js-expr-parity/", "JavaScript expression test vectors; `src=`/`href=` inside them are JS source text, not links"),
    ("bench/tests/public-benchmarks-v1/devdex-docs/results/", "captured converter output compared by binary_diff.json: site-relative links of the converted documentation pages"),
    ("/historical-snapshots/", "byte-pinned historical snapshots: a frozen copy of an earlier tree whose links point inside that earlier tree; editing them would break the pinned hashes"),
    ("tests/data/bm25-corpus/", "BM25 test corpus: documents captured from their source trees and fed to the search test as data; their relative links point inside those source trees, not at this repository"),
    ("tests/fixtures/pw_wire.json", "captured Playwright wire-protocol fixture: the `...args` strings are JavaScript source text inside the captured payload, not repository links"),
]
# Raw review artifacts are not files in the tree: they are byte-pinned in bench/webfold/benchmarks/review-bundle (zip parts,
# manifest of path + sha256) and become files only after `tools/webfold/review_bundle.py --materialize` from the webfold
# repository. A link to a path the manifest pins is counted as BUNDLED, not as broken; a path it does not pin is broken.
BUNDLE_MANIFEST = "bench/webfold/benchmarks/review-bundle/manifest.json"
BUNDLE_ROOT = "bench/webfold/"

# file:// strings that are the evidence itself, not links offered to a reader
FILE_URL_EVIDENCE = [
    ("bench/demo/au-public-docs/data/evidence/defect-fixes/measure-before.json", "raw measurement of webfold 0.1.0 on the saved ABS page: the file:/// sample is the defect (history item 6) as measured"),
]

MARKETING = re.compile("web-agents-" + "marketing", re.I)  # the internal repository this one must not point at (name split so this file does not contain it)
FENCE = re.compile(r"^\s{0,3}(`{3,}|~{3,})")
INLINE_CODE = re.compile(r"(`+)(?:(?!\1).)+?\1")
REF_DEF = re.compile(r"^\s{0,3}\[[^\]]+\]:\s*(<[^>]*>|\S+)")
AUTOLINK = re.compile(r"<((?:https?|file|ftp|mailto):[^>\s]+)>")
HTML_ATTR = re.compile(r"""\b(?:href|src)\s*=\s*(?:"([^"]*)"|'([^']*)')""", re.I)
SCHEME = re.compile(r"^[A-Za-z][A-Za-z0-9+.-]*:")


def tracked_files():
    out = subprocess.run(["git", "ls-files", "-z"], capture_output=True, cwd=ROOT).stdout.decode("utf-8", "surrogateescape")
    return [p for p in out.split("\0") if p]


def inline_targets(line):
    """Yield targets of `[text](target "title")` and `![alt](target)` in one line of Markdown (balanced parentheses)."""
    i = 0
    while True:
        j = line.find("](", i)
        if j < 0:
            return
        k, depth, start = j + 2, 1, j + 2
        while k < len(line) and depth:
            c = line[k]
            if c == "\\":
                k += 2
                continue
            depth += (c == "(") - (c == ")")
            k += 1
        if depth == 0:
            body = line[start:k - 1].strip()
            if body.startswith("<") and ">" in body:
                body = body[1:body.index(">")]
            else:
                body = re.split(r"\s+[\"'(]", body, maxsplit=1)[0].split()[0] if body else ""
            if body:
                yield body
        i = j + 2


def md_links(text):
    """Return [(line_number, target)] for a Markdown document."""
    out, fence = [], None
    for n, raw in enumerate(text.split("\n"), 1):
        m = FENCE.match(raw)
        if m:
            if fence is None:
                fence = m.group(1)[0] * 3
            elif raw.strip().startswith(fence):
                fence = None
            continue
        if fence:
            continue
        line = INLINE_CODE.sub(lambda mm: " " * len(mm.group(0)), raw)
        out += [(n, t) for t in inline_targets(line)]
        m = REF_DEF.match(line)
        if m:
            out.append((n, m.group(1).strip("<>")))
        out += [(n, t) for t in AUTOLINK.findall(line)]
        out += [(n, a or b) for a, b in HTML_ATTR.findall(line)]
    return out


def slug(heading):
    h = re.sub(r"!?\[([^\]]*)\]\([^)]*\)", r"\1", heading)
    h = re.sub(r"<[^>]+>", "", h)
    h = re.sub(r"[`*_~]", lambda m: "_" if m.group(0) == "_" else "", h)
    h = unicodedata.normalize("NFKC", h).strip().lower()
    h = re.sub(r"[^\w\- ]", "", h)
    return h.replace(" ", "-")


_anchor_cache = {}


def anchors(rel, files):
    if rel in _anchor_cache:
        return _anchor_cache[rel]
    found, seen, fence = set(), Counter(), None
    with open(os.path.join(ROOT, rel), encoding="utf-8", errors="replace") as f:
        text = f.read()
    for raw in text.split("\n"):
        m = FENCE.match(raw)
        if m:
            fence = None if fence and raw.strip().startswith(fence) else (fence or m.group(1)[0] * 3)
            continue
        if fence:
            continue
        h = re.match(r"^ {0,3}#{1,6}\s+(.*?)\s*#*\s*$", raw)
        if h:
            s = slug(h.group(1))
            found.add(s if not seen[s] else f"{s}-{seen[s]}")
            seen[s] += 1
        for a in re.findall(r"""<a\s[^>]*?(?:id|name)\s*=\s*["']([^"']+)["']""", raw, re.I):
            found.add(a)
    _anchor_cache[rel] = found
    return found


def json_strings(node, key=None):
    if isinstance(node, str):
        yield key, node
    elif isinstance(node, dict):
        for k, v in node.items():
            yield from json_strings(v, k)
    elif isinstance(node, list):
        for v in node:
            yield from json_strings(v, key)


def json_links(text):
    """Return [(line_number, target, is_path_list_item)] for a JSON document (line numbers are where the string starts)."""
    try:
        data = json.loads(text)
    except ValueError as e:
        return [(1, None, str(e))]
    out, cursor, line = [], 0, 1
    for key, s in json_strings(data):
        probe = json.dumps(s[:40], ensure_ascii=False)[1:-1]
        pos = text.find(probe, cursor) if probe else -1
        if pos >= 0:  # strings come out in document order, so a moving cursor keeps this linear
            line += text.count("\n", cursor, pos)
            cursor = pos
        if s.startswith("file://") and not re.search(r"\s", s):
            out.append((line, s, False))
        low = s.lower()
        if "](" in s or "href" in low or "src" in low or "<http" in low or "<file" in low:
            out += [(line, t, False) for _, t in md_links(s)]
        if key == "artifacts":
            for tok in re.split(r",\s+", s):
                tok = re.split(r"\s+\(", tok, maxsplit=1)[0].strip()
                if re.search(r"[/.]", tok) and " " not in tok:
                    out.append((line, tok, True))
    return out


def resolve(target, src_rel, tracked, tracked_dirs, path_list):
    """Return None if fine, else a reason string. target has no scheme."""
    path, _, frag = target.partition("#")
    path = unquote(path.split("?", 1)[0])
    if not path:
        dest = src_rel
    else:
        base = os.path.dirname(src_rel)
        if path.startswith("/"):
            cands = [os.path.normpath(path.lstrip("/"))]
        elif path_list:  # artifact lists name paths relative to the demo directory, its data/ or the repository
            cands = []
            d = base
            while True:
                cands.append(os.path.normpath(os.path.join(d, path)))
                cands.append(os.path.normpath(os.path.join(d, "data", path)))
                if not d:
                    break
                d = os.path.dirname(d)
        else:
            cands = [os.path.normpath(os.path.join(base, path))]
        dest = next((c for c in cands if c in tracked or c in tracked_dirs), None)
        if dest is None and path_list and any(ch in path for ch in "*?"):
            import fnmatch
            if any(fnmatch.fnmatch(t, c) for c in cands for t in tracked):
                return None
        if dest is None:
            return "broken-path"
        if dest.startswith(".."):
            return "broken-path"
    if frag and dest in tracked and dest.lower().endswith((".md", ".markdown")):
        if unquote(frag) not in anchors(dest, tracked) and unquote(frag).lower() not in anchors(dest, tracked):
            return "broken-anchor"
    return None


def main(argv):
    report_only = "--report" in argv
    list_skipped = "--list-skipped" in argv
    only = [a for a in argv if not a.startswith("--")]
    rels = [os.path.relpath(os.path.abspath(a), ROOT) for a in only]
    tracked_all = tracked_files()
    tracked = set(tracked_all)
    tracked_dirs = {""}
    for p in tracked_all:
        d = os.path.dirname(p)
        while d and d not in tracked_dirs:
            tracked_dirs.add(d)
            d = os.path.dirname(d)
    targets = [p for p in tracked_all if p.lower().endswith((".md", ".markdown", ".json")) and os.path.isfile(os.path.join(ROOT, p))]
    if only:
        targets = [p for p in targets if any(p == r or p.startswith(r.rstrip("/") + "/") for r in rels)]
    problems, skipped, bundled, n_links, evidence = [], defaultdict(list), [], 0, Counter()
    bundle = set()
    if BUNDLE_MANIFEST in tracked:
        with open(os.path.join(ROOT, BUNDLE_MANIFEST), encoding="utf-8") as f:
            bundle = {BUNDLE_ROOT + e["path"] for e in json.load(f)["files"]}
    # Files pinned in bench/SOURCES.toml are fetched, not stored: a link to one is counted as FETCHED, not broken.
    fetched, fetched_links = set(), []
    if "bench/SOURCES.toml" in tracked:
        import tomllib

        with open(os.path.join(ROOT, "bench/SOURCES.toml"), "rb") as f:
            for s in tomllib.load(f).get("source", []):
                if s["kind"] == "git-files":
                    with open(os.path.join(ROOT, "bench", s["manifest"]), encoding="utf-8") as m:
                        fetched |= {"bench/" + s["local"].rstrip("/") + "/" + ln.rstrip("\n").split("\t", 2)[2] for ln in m if ln.strip()}
                elif s["kind"] == "http":
                    fetched.add("bench/" + s["local"])
    for rel in targets:
        with open(os.path.join(ROOT, rel), encoding="utf-8", errors="replace") as f:
            text = f.read()
        if rel.lower().endswith(".json"):
            links = json_links(text)
        else:
            links = [(n, t, False) for n, t in md_links(text)]
        skip = next(((sub, why) for sub, why in SKIPPED if sub in rel), None)
        for line, tgt, extra in links:
            if tgt is None:
                problems.append((rel, 1, "invalid-json", extra))
                continue
            n_links += 1
            if MARKETING.search(tgt):
                problems.append((rel, line, "marketing", tgt))
            if tgt.lower().startswith("file:"):
                ev = next((why for sub, why in FILE_URL_EVIDENCE if rel == sub), None)
                if ev:
                    evidence[(rel, ev)] += 1
                else:
                    problems.append((rel, line, "file-url", tgt))
                continue
            if SCHEME.match(tgt) and not extra:
                continue
            if skip:
                skipped[skip].append((rel, line, tgt))
                continue
            why = resolve(tgt, rel, tracked, tracked_dirs, extra)
            if why == "broken-path":
                pth = unquote(tgt.partition("#")[0].split("?", 1)[0])
                dest = os.path.normpath(pth.lstrip("/") if pth.startswith("/") else os.path.join(os.path.dirname(rel), pth))
                if dest in bundle or any(b.startswith(dest.rstrip("/") + "/") for b in bundle):
                    bundled.append((rel, line, tgt))
                    continue
                if dest in fetched or any(b.startswith(dest.rstrip("/") + "/") for b in fetched):
                    fetched_links.append((rel, line, tgt))
                    continue
            if why:
                problems.append((rel, line, why, tgt))
    if bundled:
        print(f"BUNDLED {len(bundled):5d} links to raw review artifacts pinned in {os.path.dirname(BUNDLE_MANIFEST)} (exist only after materialization)")
        if list_skipped:
            for rel, line, tgt in bundled:
                print(f"    {rel}:{line}: {tgt}")
    if fetched_links:
        print(f"FETCHED {len(fetched_links):5d} links to third-party files pinned in bench/SOURCES.toml (exist after `bench-fetch fetch`)")
        if list_skipped:
            for rel, line, tgt in fetched_links:
                print(f"    {rel}:{line}: {tgt}")
    for (rel, why), n in sorted(evidence.items()):
        print(f"EVIDENCE {n:4d} file:// strings in {rel}: {why}")
    for (sub, why), items in sorted(skipped.items()):
        print(f"SKIPPED {len(items):5d} links in paths containing {sub}: {why}")
        if list_skipped:
            for rel, line, tgt in items:
                print(f"    {rel}:{line}: {tgt}")
    scan = subprocess.run(["git", "grep", "-n", "-I", "-i", "-e", MARKETING.pattern, "--", ".", ":!bench/scripts/check-links.py"], capture_output=True, cwd=ROOT, text=True, errors="replace").stdout
    seen = {(r, l) for r, l, k, _ in problems if k == "marketing"}
    for hit in scan.splitlines():
        rel, line, text_ = hit.split(":", 2)
        if (rel, int(line)) not in seen and (not only or any(rel == r or rel.startswith(r.rstrip("/") + "/") for r in rels)):
            problems.append((rel, int(line), "marketing", text_.strip()[:100]))
    for rel, line, kind, tgt in problems:
        print(f"{rel}:{line}: {kind}: {tgt}")
    counts = Counter(k for _, _, k, _ in problems)
    print(f"checked {len(targets)} files, {n_links} link targets; problems: {sum(counts.values())}" + (" (" + ", ".join(f"{k} {v}" for k, v in sorted(counts.items())) + ")" if counts else ""))
    return 0 if report_only or not problems else 1


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
