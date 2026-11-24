#!/usr/bin/env python3
"""Fetch the public corpus described by corpus/manifest.json, or rebuild the manifest.

  fetch_corpus.py [--work DIR]            download every manifest file (git, pinned commits) and verify SHA-256
  fetch_corpus.py --select [--work DIR]   rebuild corpus/manifest.json from sources.py (deterministic selection)

Selection rule, per (source, format): take files matching the glob whose size is between 300 bytes and
3 MB, drop names that signal corruption, encryption or fuzzing (unless the suite ships a golden for the
file), order by SHA-256 of the repository path, keep the first `quota`. Files land in DIR/public/<format>/.
"""
import fnmatch, hashlib, json, os, pathlib, re, subprocess, sys, urllib.request

HERE = pathlib.Path(__file__).resolve().parent
ROOT = HERE.parent
sys.path.insert(0, str(HERE))
from sources import SOURCES, GUTENBERG, EXCL, ZIP_SOURCES, DIRPACK_SOURCES  # noqa: E402
import urllib.parse, zipfile  # noqa: E402


def arg(n, d):
    return sys.argv[sys.argv.index(n) + 1] if n in sys.argv else d


WORK = pathlib.Path(arg("--work", os.environ.get("FMT_WORK", "/tmp/fmt-work")))
MANIFEST = ROOT / "corpus" / "manifest.json"
MAX, MIN = 3_000_000, 300


def sh(*a, cwd=None, check=True):
    return subprocess.run(a, cwd=cwd, check=check, capture_output=True, text=True).stdout


def repo_dir(name, src):
    d = WORK / "dl" / name
    if not (d / ".git").exists():
        d.mkdir(parents=True, exist_ok=True)
        sh("git", "init", "-q", cwd=d)
        sh("git", "remote", "add", "origin", f"https://github.com/{src['repo']}", cwd=d)
    sh("git", "fetch", "-q", "--depth", "1", "--filter=blob:none", "origin", src["commit"], cwd=d)
    return d


def tree(d, commit):
    out = {}
    # No -l: sizes would make a blobless clone download every blob. Sizes are checked after checkout.
    for path in sh("git", "ls-tree", "-r", "--name-only", commit, cwd=d).splitlines():
        out[path] = 0
    return out


def sha256(p):
    return hashlib.sha256(pathlib.Path(p).read_bytes()).hexdigest()


def checkout(d, commit, paths):
    sh("git", "checkout", "-q", commit, "--pathspec-from-file=-", cwd=d) if False else subprocess.run(
        ["git", "checkout", "-q", commit, "--pathspec-from-file=-"], cwd=d, input="\n".join(paths), text=True, check=True)


def select():
    """--only a,b rebuilds just those sources and keeps every other manifest entry as it is."""
    only = arg("--only", "").split(",") if "--only" in sys.argv else None
    manifest = [e for e in json.loads(MANIFEST.read_text()) if only and e["source"] not in only and e["source"] != "gutenberg"] if only else []
    for name, src in SOURCES.items():
        if only and name not in only:
            continue
        d = repo_dir(name, src)
        files = tree(d, src["commit"])
        picks = []
        for rule in src["rules"]:
            cands = []
            for p, size in files.items():
                if not pathlib.PurePosixPath(p).full_match(rule["glob"]):
                    continue
                exp = None
                if "expect" in rule:
                    kind, tmpl = rule["expect"]
                    pp = pathlib.PurePosixPath(p)
                    exp_path = tmpl.format(file=pp.name, stem=pp.stem, dir=str(pp.parent), base=pp.name)
                    if exp_path not in files:
                        continue
                    exp = (kind, exp_path)
                elif re.search(EXCL, p):
                    continue
                cands.append((hashlib.sha256(p.encode()).hexdigest(), p, exp))
            cands = sorted(cands)[: rule["quota"] * 2]  # over-fetch, then drop by size
            checkout(d, src["commit"], [p for _, p, _ in cands] + [e[1] for _, _, e in cands if e])
            kept = [(h, p, e) for h, p, e in cands if rule.get("min", MIN) <= (d / p).stat().st_size <= MAX]
            for _, p, exp in kept[: rule["quota"]]:
                picks.append((rule["fmt"], p, exp))
        for fmt, p, exp in picks:
            ext = pathlib.PurePosixPath(p).suffix
            flat = re.sub(r"[^A-Za-z0-9._-]+", "_", p.split("/", 1)[-1] if len(p) > 80 else p)
            e = {"id": f"{name}__{flat}", "format": fmt, "source": name, "repo": src["repo"], "commit": src["commit"],
                 "path": p, "license": src["license"], "sha256": sha256(d / p), "bytes": (d / p).stat().st_size, "ext": ext.lstrip(".")}
            if exp:
                e["expected"] = {"kind": exp[0], "path": exp[1], "sha256": sha256(d / exp[1])}
            else:
                e["expected"] = {"kind": "ref"}
            manifest.append(e)
    if not only or "euses" in only:
        manifest = [e for e in manifest if e["source"] != "euses"] + zip_entries()
    if not only or any(n in only for n in DIRPACK_SOURCES):
        manifest = [e for e in manifest if e["source"] not in DIRPACK_SOURCES] + dirpack_entries()
    for uname, fn in URL_SOURCES.items():
        if not only or uname in only:
            manifest = [e for e in manifest if e["source"] != uname] + fn()
    if not only:
        manifest += gutenberg_entries()
    else:
        manifest += [e for e in json.loads(MANIFEST.read_text()) if e["source"] == "gutenberg"]
    MANIFEST.write_text(json.dumps(manifest, indent=1, ensure_ascii=False) + "\n")
    print(len(manifest), "files")


def zip_path(name, zname, md5):
    """Download (once) and md5-verify an archive into WORK/dl-zip; returns the local path."""
    f = WORK / "dl-zip" / name / zname
    if not f.exists():
        f.parent.mkdir(parents=True, exist_ok=True)
        req = urllib.request.Request(ZIP_SOURCES[name]["url"].format(zip=zname), headers={"User-Agent": "formats-fidelity-bench/1"})
        f.write_bytes(urllib.request.urlopen(req, timeout=300).read())
    if hashlib.md5(f.read_bytes()).hexdigest() != md5:
        raise RuntimeError(f"md5 mismatch for {zname}")
    return f


def zip_entries():
    out = []
    for name, src in ZIP_SOURCES.items():
        for zname, md5 in src["zips"].items():
            z = zipfile.ZipFile(zip_path(name, zname, md5))
            cands = sorted((hashlib.sha256(i.filename.encode()).hexdigest(), i) for i in z.infolist()
                           if fnmatch.fnmatch(i.filename.lower(), src["glob"]) and MIN <= i.file_size <= MAX and not i.is_dir())
            for _, i in cands[: src["quota"]]:
                data = z.read(i.filename)
                flat = re.sub(r"[^A-Za-z0-9._-]+", "_", zname[:-4] + "__" + i.filename)
                out.append({"id": f"{name}__{flat}", "format": src["fmt"], "source": name, "repo": src["url"].format(zip=zname).split("?")[0], "commit": md5,
                            "path": i.filename, "license": src["license"], "sha256": hashlib.sha256(data).hexdigest(), "bytes": len(data),
                            "ext": src["fmt"], "expected": {"kind": "ref"}})
    return out


def http_get(url, timeout=120):
    req = urllib.request.Request(url, headers={"User-Agent": "formats-fidelity-bench/1"})
    return urllib.request.urlopen(req, timeout=timeout).read()


def jget(url):
    return json.loads(http_get(url))


# Zenodo10K (PPTAgent, Hugging Face): permissive-licence folders only, pinned by the dataset commit
Z10K_LICENCES = ["cc-by-4.0", "cc-by-3.0", "cc-by-2.0", "apache2.0", "bsd-3-clause", "cc-zero", "mit-license", "other-pd"]


def zenodo10k_entries(quota=20):
    sha = jget("https://huggingface.co/api/datasets/Forceless/Zenodo10K")["sha"]
    cands = []
    for lic in Z10K_LICENCES:
        for f in jget(f"https://huggingface.co/api/datasets/Forceless/Zenodo10K/tree/{sha}/pptx/{lic}?recursive=true"):
            if f["type"] == "file" and f["path"].lower().endswith(".pptx") and MIN <= f.get("size", 0) <= MAX:
                cands.append((hashlib.sha256(f["path"].encode()).hexdigest(), f["path"], lic, f))
    out = []
    for _, path, lic, f in sorted(cands)[: quota * 2]:
        url = f"https://huggingface.co/datasets/Forceless/Zenodo10K/resolve/{sha}/{urllib.parse.quote(path)}"
        data = http_get(url)
        flat = re.sub(r"[^A-Za-z0-9._-]+", "_", path.split("/", 1)[1])
        out.append({"id": f"zenodo10k__{flat}", "format": "pptx", "source": "zenodo10k", "repo": "Forceless/Zenodo10K", "commit": sha, "path": url,
                    "license": f"{lic} (per-file licence folder of the dataset)", "sha256": hashlib.sha256(data).hexdigest(), "bytes": len(data), "ext": "pptx", "expected": {"kind": "ref"}})
        if len(out) >= quota:
            break
    return out


def docxcorpus_entries(quota=30):
    cands = []
    for off in range(0, 300000, 50000):
        rows = jget(f"https://datasets-server.huggingface.co/rows?dataset=superdoc-dev/docx-corpus&config=default&split=train&offset={off}&length=100")["rows"]
        cands += [r["row"] for r in rows if r["row"]["language"] == "en" and 80 <= r["row"]["word_count"] <= 4000]
    out = []
    for r in sorted(cands, key=lambda r: hashlib.sha256(r["id"].encode()).hexdigest()):
        try:
            data = http_get(r["url"])
        except Exception:  # noqa: BLE001
            continue
        if not (MIN <= len(data) <= MAX) or data[:2] != b"PK":
            continue
        out.append({"id": f"docx-corpus__{r['id'][:16]}.docx", "format": "docx", "source": "docx-corpus", "repo": "superdoc-dev/docx-corpus", "commit": "",
                    "path": r["url"], "license": "dataset metadata ODC-BY; each file is a public web document with its own rights, not redistributed here",
                    "sha256": hashlib.sha256(data).hexdigest(), "bytes": len(data), "ext": "docx", "expected": {"kind": "ref"}})
        if len(out) >= quota:
            break
    return out


def pack_epub(d, root, members):
    import io
    buf = io.BytesIO()
    with zipfile.ZipFile(buf, "w") as z:
        z.writestr(zipfile.ZipInfo("mimetype", (2020, 1, 1, 0, 0, 0)), b"application/epub+zip", zipfile.ZIP_STORED)
        for m in sorted(members):
            if m.endswith("/mimetype") or m == root + "/mimetype":
                continue
            z.writestr(zipfile.ZipInfo(m[len(root) + 1:], (2020, 1, 1, 0, 0, 0)), (d / m).read_bytes(), zipfile.ZIP_DEFLATED)
    return buf.getvalue()


def dirpack_entries():
    out = []
    for name, src in DIRPACK_SOURCES.items():
        d = repo_dir(name, src)
        files = list(tree(d, src["commit"]))
        roots = sorted({str(pathlib.PurePosixPath(f).parents[1]) for f in files if f.startswith(src["root"] + "/") and f.endswith("/META-INF/container.xml")}, key=lambda r: hashlib.sha256(r.encode()).hexdigest())
        for r in roots[: src["quota"]]:
            members = [f for f in files if f.startswith(r + "/")]
            checkout(d, src["commit"], members)
            data = pack_epub(d, r, members)
            out.append({"id": f"{name}__{pathlib.PurePosixPath(r).name}.epub", "format": "epub", "source": name, "repo": src["repo"], "commit": src["commit"], "path": r,
                        "license": src["license"], "sha256": hashlib.sha256(data).hexdigest(), "bytes": len(data), "ext": "epub", "expected": {"kind": "ref"}})
    return out


URL_SOURCES = {"zenodo10k": zenodo10k_entries, "docx-corpus": docxcorpus_entries}


def gutenberg_url(n):
    return f"https://www.gutenberg.org/ebooks/{n}.epub.noimages"


def gutenberg_entries():
    out = []
    dest = WORK / "gutenberg"
    dest.mkdir(parents=True, exist_ok=True)
    for n in GUTENBERG:
        f = dest / f"pg{n}.epub"
        if not f.exists():
            try:
                req = urllib.request.Request(gutenberg_url(n), headers={"User-Agent": "formats-fidelity-bench/1 (research; contact via repository)"})
                f.write_bytes(urllib.request.urlopen(req, timeout=60).read())
            except Exception as e:  # noqa: BLE001
                print("gutenberg", n, "failed", e)
                continue
        if not (MIN <= f.stat().st_size <= 4_000_000):
            continue
        out.append({"id": f"gutenberg__pg{n}.epub", "format": "epub", "source": "gutenberg", "repo": "https://www.gutenberg.org",
                    "commit": "", "path": gutenberg_url(n), "license": "Public domain (Project Gutenberg, US)", "sha256": sha256(f),
                    "bytes": f.stat().st_size, "ext": "epub", "expected": {"kind": "ref"}})
    return out


def materialize():
    man = json.loads(MANIFEST.read_text())
    by_src = {}
    for e in man:
        by_src.setdefault(e["source"], []).append(e)
    bad = 0
    for name, es in by_src.items():
        if name in DIRPACK_SOURCES:
            src = DIRPACK_SOURCES[name]
            d = repo_dir(name, src)
            for e in es:
                out = WORK / "public" / e["format"] / e["id"]
                if out.exists() and sha256(out) == e["sha256"]:
                    continue
                members = [f for f in tree(d, src["commit"]) if f.startswith(e["path"] + "/")]
                checkout(d, src["commit"], members)
                out.parent.mkdir(parents=True, exist_ok=True); out.write_bytes(pack_epub(d, e["path"], members))
                if sha256(out) != e["sha256"]:
                    print("HASH MISMATCH", e["id"]); bad += 1
            continue
        if name in URL_SOURCES:
            for e in es:
                out = WORK / "public" / e["format"] / e["id"]
                if out.exists() and sha256(out) == e["sha256"]:
                    continue
                out.parent.mkdir(parents=True, exist_ok=True); out.write_bytes(http_get(e["path"]))
                if sha256(out) != e["sha256"]:
                    print("DRIFT (web file changed since the manifest was written)", e["id"])
            continue
        if name in ZIP_SOURCES:
            src = ZIP_SOURCES[name]
            for e in es:
                out = WORK / "public" / e["format"] / e["id"]
                if out.exists() and sha256(out) == e["sha256"]:
                    continue
                zname = pathlib.PurePosixPath(e["repo"]).name
                data = zipfile.ZipFile(zip_path(name, zname, e["commit"])).read(e["path"])
                out.parent.mkdir(parents=True, exist_ok=True); out.write_bytes(data)
                if hashlib.sha256(data).hexdigest() != e["sha256"]:
                    print("HASH MISMATCH", e["id"]); bad += 1
            continue
        if name == "gutenberg":
            for e in es:
                f = WORK / "gutenberg" / pathlib.Path(e["id"].split("__")[1])
                if not f.exists():
                    f.parent.mkdir(parents=True, exist_ok=True)
                    req = urllib.request.Request(e["path"], headers={"User-Agent": "formats-fidelity-bench/1"})
                    f.write_bytes(urllib.request.urlopen(req, timeout=60).read())
                out = WORK / "public" / e["format"] / (e["id"])
                out.parent.mkdir(parents=True, exist_ok=True)
                out.write_bytes(f.read_bytes())
                if sha256(out) != e["sha256"]:
                    # gutenberg.org regenerates its EPUBs; the file is scored against its own spine, so drift is reported, not fatal
                    print("DRIFT (Project Gutenberg regenerated the file)", e["id"])
            continue
        src = SOURCES[name]
        # files already downloaded with the right hash (and their golden) are not fetched again
        es = [e for e in es if not ((WORK / "public" / e["format"] / e["id"]).exists() and sha256(WORK / "public" / e["format"] / e["id"]) == e["sha256"]
              and ("path" not in e["expected"] or (WORK / "public" / e["format"] / (e["id"] + ".expected." + {"doclingmd": "md", "csvjson": "json"}.get(e["expected"]["kind"], "native"))).exists()))]
        if not es:
            continue
        d = repo_dir(name, src)
        paths = [e["path"] for e in es] + [e["expected"]["path"] for e in es if "path" in e["expected"]]
        checkout(d, src["commit"], paths)
        for e in es:
            out = WORK / "public" / e["format"] / e["id"]
            out.parent.mkdir(parents=True, exist_ok=True)
            out.write_bytes((d / e["path"]).read_bytes())
            if sha256(out) != e["sha256"]:
                print("HASH MISMATCH", e["id"]); bad += 1
            if "path" in e["expected"]:
                x = e["expected"]
                (WORK / "public" / e["format"] / (e["id"] + ".expected." + {"doclingmd": "md", "csvjson": "json"}.get(x["kind"], "native"))).write_bytes((d / x["path"]).read_bytes())
    print("verified", len(man), "files;", bad, "mismatches")
    sys.exit(1 if bad else 0)


if __name__ == "__main__":
    select() if "--select" in sys.argv else materialize()
