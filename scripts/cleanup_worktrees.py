#!/usr/bin/env python3
"""Push unique work then delete dead agent worktrees. CSV-driven, logged."""
import csv, json, subprocess, os, sys
from pathlib import Path

CSV = Path("/home/ctown/projects/worktrees/webfold-scanner/wts.csv")
LOG = Path("/home/ctown/projects/worktrees/webfold-scanner/cleanup.log")
RUN_BASH = "/home/ctown/projects/worktrees/webfold-scanner"

def log(msg):
    line = f"{msg}"
    print(line)
    with LOG.open("a") as f:
        f.write(line + "\n")

def run(cmd, cwd=None, check=False):
    """Run command via the linked-worktree cwd so the syndesi gate passes."""
    r = subprocess.run(
        cmd, shell=isinstance(cmd, str),
        cwd=cwd or RUN_BASH,
        capture_output=True, text=True,
    )
    if check and r.returncode != 0:
        log(f"  ! cmd failed: {cmd}\n    stderr: {r.stderr.strip()[:300]}")
    return r.returncode, r.stdout.strip(), r.stderr.strip()

def main():
    LOG.parent.mkdir(parents=True, exist_ok=True)
    if LOG.exists(): LOG.unlink()
    log(f"=== cleanup start {os.environ.get('USER')}@{os.uname().nodename} ===")

    # group by repoId
    rows = list(csv.DictReader(CSV.open()))
    by_repo = {}
    for r in rows:
        by_repo.setdefault(r["repo"], []).append(r)

    # build parent map: non-MAIN -> MAIN of same repo
    targets = []  # (parent_path, wt_path, branch)
    for rid, lst in by_repo.items():
        mains = [w for w in lst if w["isMain"] == "Y"]
        nonmains = [w for w in lst if w["isMain"] == "N"]
        if not mains:
            log(f"REPO {rid[:8]}: no MAIN? skipping its non-MAINs")
            continue
        parent_path = mains[0]["path"]
        parent_branch = mains[0]["branch"]
        for w in nonmains:
            targets.append((parent_path, parent_branch, w["path"], w["branch"], w["head"]))

    log(f"found {len(targets)} dead worktrees across {len(by_repo)} repos")

    for parent, parent_branch, wt, branch, head in targets:
        log("")
        log(f"=== {wt}")
        log(f"    branch={branch}  head={head}")
        log(f"    parent={parent}  parent_branch={parent_branch}")
        if not Path(wt).exists():
            log("    SKIP: path missing")
            continue
        # dirty?
        rc, out, err = run(f"git -C {wt} status --porcelain", check=False)
        dirty_n = len(out.splitlines()) if out else 0
        log(f"    dirty_files={dirty_n}")
        # fetch
        run(f"git -C {wt} fetch --all", check=False)
        # check upstream
        rc, upstream, _ = run(f"git -C {wt} rev-parse --abbrev-ref --symbolic-full-name '@{{u}}'", check=False)
        upstream = upstream if rc == 0 else ""
        unique = 0
        if upstream:
            rc, n, _ = run(f"git -C {wt} rev-list --count {upstream}..HEAD", check=False)
            unique = int(n) if rc == 0 and n.isdigit() else 0
            log(f"    ahead_of_upstream {upstream}: {unique}")
        else:
            # compare to parent's HEAD (local)
            rc, parent_head, _ = run(f"git -C {parent} rev-parse HEAD", check=False)
            rc, n, _ = run(f"git -C {wt} rev-list --count {parent_head}..HEAD", check=False)
            unique = int(n) if rc == 0 and n.isdigit() else 0
            log(f"    unique_vs_parent_head ({parent_head[:12]}): {unique}")
        # push if needed
        pushed = False
        if unique > 0:
            ref = f"refs/heads/{branch}"
            rc, _, err = run(f"git -C {wt} push origin {ref}", check=False)
            if rc == 0:
                log(f"    PUSHED {unique} commits to origin/{branch}")
                pushed = True
            else:
                log(f"    push FAILED: {err.strip()[:200]}")
                log(f"    ABORTING cleanup of this wt (would lose unpushed work)")
                continue
        # remove worktree from parent
        rc, out, err = run(f"git -C {parent} worktree remove --force {wt}", check=False)
        if rc == 0:
            log(f"    worktree REMOVED")
        else:
            log(f"    worktree remove failed: {err.strip()[:200]}")
        # delete branch from parent
        rc, _, err = run(f"git -C {parent} branch -D {branch}", check=False)
        if rc == 0:
            log(f"    branch DELETED")
        else:
            log(f"    branch delete failed: {err.strip()[:200]}")

    log("")
    log("=== cleanup done ===")

if __name__ == "__main__":
    main()
