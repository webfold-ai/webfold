#!/usr/bin/env python3
"""Generate the provenance re-pin sidecar (Orca item 543, option B).

The reviewed capture covers 125 source members. This records, for each of
them, the reviewed hash and the current path/hash, and lists by path what the
current tree has beyond that set: members added after the reviewed cut (from
git) and members present at the cut but outside the capture's scope. It never
claims the additions were reviewed.

Usage: python3 tools/corpus_review/gen_provenance_repin.py
"""
import hashlib
import json
import pathlib
import subprocess
import sys

ROOT = pathlib.Path(__file__).resolve().parents[2]
sys.path.insert(0, str(ROOT / "tools/corpus_review"))
import capture  # noqa: E402

PROVENANCE = "benchmarks/review/repairs/pr6-merge-ready/provenance.json"
CORPUS = "benchmarks/review/repairs/pr6-merge-ready/corpus/manifest.json"
BUNDLE = "bench/webfold/benchmarks/review-bundle-pr6-merge-ready"
OUT = ROOT / "tools/corpus_review/provenance-repin.json"
OVERRIDES = {
    "src/bin/webfold_scanner.rs": "crates/webfold-seo/src/bin/webfold-scanner.rs",
    "src/cdp.rs": "src/crates/webfold-view/src/cdp.rs",
    "src/dom.rs": "src/crates/webfold-core/src/dom.rs",
    "src/document.rs": "src/crates/webfold-core/src/document.rs",
    "src/engine.rs": "src/crates/webfold-view/src/engine.rs",
    "src/fold.rs": "src/crates/webfold-core/src/fold.rs",
    "src/render.rs": "src/crates/webfold-view/src/render.rs",
}


def git(*args, check=True):
    r = subprocess.run(["git", "-C", str(ROOT), *args], capture_output=True, text=True)
    if check and r.returncode:
        raise SystemExit(f"git {' '.join(args)}: {r.stderr}")
    return r.stdout


def digest(path):
    return hashlib.sha256(path.read_bytes()).hexdigest()


def exists_at(commit, path):
    return subprocess.run(["git", "-C", str(ROOT), "cat-file", "-e", f"{commit}:{path}"],
                          capture_output=True).returncode == 0


def index_suffixes():
    table = {}
    for base in ("src", "crates", "tools", "proof", "tests", "docs"):
        for p in (ROOT / base).rglob("*"):
            if p.is_file() and "historical-snapshots" not in p.parts:
                rel = str(p.relative_to(ROOT))
                parts = rel.split("/")
                for i in range(1, len(parts)):
                    table.setdefault("/".join(parts[i:]), []).append(rel)
    return table


def main():
    provenance = json.loads((ROOT / PROVENANCE).read_text())
    corpus = json.loads((ROOT / CORPUS).read_text())
    saved = corpus["identities"]["webfold"]
    captured = saved["source_hashes"]
    cut = saved["git_revision"]
    current = capture.project_identity(ROOT)["source_hashes"]
    suffixes = index_suffixes()
    current_paths = set(current)

    # A captured path that still exists claims itself first.
    claimed = {p: p for p in captured if p in current_paths}
    members = []
    for path in sorted(captured):
        reviewed = captured[path]
        target = claimed.get(path)
        if target is None:
            suffix = path.split("src/", 1)[1] if "src/" in path else pathlib.PurePosixPath(path).name
            cands = [c for c in sorted(set(suffixes.get(suffix, []))) if c not in claimed.values()]
            if path in OVERRIDES:
                cands = [OVERRIDES[path]]
            elif len(cands) > 1:
                cands = sorted(cands, key=lambda c: (not c.startswith("src/crates/"), c.count("/"), c))
            target = cands[0] if cands else None
        if target is not None:
            claimed[path] = target
            state = "unchanged" if target == path else "relocated"
            if state == "relocated":
                reason = git("log", "--follow", "--diff-filter=R", "--format=%h %s", "-1", "--", target).strip()
                if not reason:
                    reason = git("log", "--follow", "--format=%h %s", "-1", "--", target).strip()
                reason = "renamed: " + reason if reason else "renamed by the crate split"
            else:
                subjects = [s for s in git("log", "--format=%s", f"{cut}..HEAD", "--", path).splitlines() if s]
                reason = "; ".join(dict.fromkeys(subjects)) or "unchanged since the reviewed cut"
            members.append({"captured_path": path, "reviewed_sha256": reviewed,
                            "current_path": target, "current_sha256": current[target],
                            "current_bytes": (ROOT / target).stat().st_size,
                            "state": state, "reason": reason[:400]})
        else:
            removed = git("log", "--diff-filter=D", "--format=%h %s", "-1", "--", path).strip()
            members.append({"captured_path": path, "reviewed_sha256": reviewed,
                            "current_path": None, "current_sha256": None, "current_bytes": None,
                            "state": "split_or_removed",
                            "reason": ("no single current file: " + (removed or "split into a module directory by the crate split"))[:400]})

    # What the current tree has beyond the reviewed set, by path.
    diff = git("diff", "--name-status", "--find-renames", f"{cut}..HEAD")
    status = {}
    for line in diff.splitlines():
        fields = line.split("\t")
        if fields[0].startswith("R") and len(fields) == 3:
            status[fields[2]] = {"git_status": "R", "from": fields[1]}
        elif len(fields) == 2:
            status[fields[1]] = {"git_status": fields[0]}
    additions, uncaptured = [], []
    for path in sorted(current_paths - set(claimed.values())):
        row = status.get(path, {})
        if exists_at(cut, path):
            uncaptured.append({"path": path,
                               "reason": "present at the reviewed cut; outside the capture's source-member scope"})
        else:
            additions.append({"path": path, "git_status": row.get("git_status", "A"),
                              "from": row.get("from")})

    sidecar = {
        "schema": 1,
        "reason": ("The reviewed capture was made at a workstation worktree of revision "
                   f"{cut} and its identity recorded that absolute root. The source tree has moved "
                   "since (the Orca item 422 crate split among others), so the current-tree binding "
                   "is restated here for the 125 REVIEWED members only, and what is beyond them is "
                   "listed by path as outside the reviewed scope."),
        "bundle": {"path": BUNDLE, "index_sha256": digest(ROOT / BUNDLE / "index.json")},
        "normalization": {
            "rule": ("the identity comparison strips the capture's recorded root prefix from both "
                     "sides and compares member relative paths and hashes exactly; hashes and "
                     "relative paths are never normalized"),
            "capture_root": "redacted: the capture recorded a workstation worktree path (public repository)",
        },
        "scope": ("the capture covers the 125 reviewed members and the gate verifies THAT set is "
                  "intact in the current tree; additions are listed, not captured or reviewed"),
        "capture": {"cut_commit": cut, "members": len(captured),
                    "manifests": {k: v["path"] for k, v in provenance["manifests"].items()}},
        "members": members,
        "additions": {"rule": "added after the reviewed cut; outside this capture's reviewed scope",
                      "from_cut": cut, "count": len(additions), "paths": additions},
        "uncaptured_at_cut": {"rule": "present at the reviewed cut but outside the capture's source-member scope",
                              "count": len(uncaptured), "paths": uncaptured},
    }
    OUT.write_text(json.dumps(sidecar, indent=1) + "\n")
    states = {}
    for row in members:
        states[row["state"]] = states.get(row["state"], 0) + 1
    print(f"members {states}; additions {len(additions)}; uncaptured-at-cut {len(uncaptured)}")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
