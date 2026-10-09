# Runbook for completing the WARC-CARVE PR the moment the box returns

The worker's laptop-side work is committed on `yokoszn/warc-capture-clean` (9 commits ahead of `origin/main`).
The build box at `ctown-admin@10.0.63.45` is currently unreachable. The steps below assume the box is back
and the disk free check passes (>= 12 GB).

## Step 1 — Sanity-check the box and the worktree

```sh
ssh -A -o BatchMode=yes ctown-admin@10.0.63.45 'echo ok'          # must say "ok"
ls /home/ctown/orca/workspaces/webfold/warc-carve/.box-stage/    # run-gates.sh, run-negative-control.sh present
git -C /home/ctown/orca/workspaces/webfold/warc-carve log --oneline origin/main..HEAD  # expect 9 commits
```

## Step 2 — Run the focused gates

```sh
cd /home/ctown/orca/workspaces/webfold/warc-carve
~/.claude/bin/box-run /home/ctown/orca/workspaces/webfold/warc-carve -- \
  'sh /home/ctown/orca/workspaces/webfold/warc-carve/.box-stage/run-gates.sh'
```

The script logs to `.box-stage/gates.log`. Read it back via box-run's fetch mechanism or by mirroring the
file. The script runs in this order:

1. `cargo test -p webfold --lib warc` — expect 39 passed, 0 failed
2. `cargo test -p webfold --lib crawl_index` — expect 12 passed, 0 failed
3. `cargo test --bin webfold-mcp` — expect 16 passed, 0 failed (10 pre-existing + 6 new capture)
4. `cargo clippy -p webfold --lib --locked -- -D warnings` — expect clean
5. `cargo clippy --bin webfold-mcp --locked -- -D warnings` — expect clean
6. `rustfmt --edition 2021 --check` on every file this branch touches — expect 0 hunks

Any non-zero exit aborts the script. The box must have at least 12 GB free; if `box-run` exits 3
(disk pressure), STOP and report to the coordinator — do NOT delete anything on the box.

## Step 3 — Run the negative control

```sh
cd /home/ctown/orca/workspaces/webfold/warc-carve
~/.claude/bin/box-run /home/ctown/orca/workspaces/webfold/warc-carve -- \
  'sh /home/ctown/orca/workspaces/webfold/warc-carve/.box-stage/run-negative-control.sh'
```

This mutates `payload_digest` in `src/warc/records.rs` to return a fixed wrong digest, runs
`cargo test -p webfold --lib warc::records::corrupted_digest_is_detected` (expecting non-zero / RED),
restores the file, and re-runs (expecting zero / GREEN). The script logs to `.box-stage/negative-control.log`
and exits 0 only on the full RED-then-GREEN cycle. The source file is restored at the end; verify with
`git status` showing nothing modified in `src/`.

## Step 4 — Push and open the PR

```sh
cd /home/ctown/orca/workspaces/webfold/warc-carve
git push -u origin yokoszn/warc-capture-clean
gh pr create --base main --head yokoszn/warc-capture-clean \
  --title "webfold: WARC record set, standard digests, random access, capture tool" \
  --body-file .box-stage/PR-BODY.md
```

## Step 5 — Send worker_done

The worker_done body must include:
- The PR URL (printed by `gh pr create`)
- HEAD SHA
- Test counts vs main baseline (39 vs 20 for `src/warc/`; 16 vs 10 for webfold-mcp)
- Clippy exit codes (must be 0)
- Negative-control exit codes (RED non-zero, GREEN zero)
- Exclusion check (already done, included in PRE-BOX-REPORT.md)
- Could-NOT-test list (anything the gates did not cover)

The artifact with the full receipts is `.box-stage/PRE-BOX-REPORT.md` (update it with the dynamic numbers
when the box returns). The pre-box report already contains the static three-column proof and the
exclusion check, both of which are independent of the box.

## What NOT to do

- Do NOT retry `box-run` in a tight loop; the coordinator is monitoring the box.
- Do NOT edit `src/warc/records.rs` or `src/bin/webfold_mcp_capture.rs` — the carve is byte-identical
  to the WARC branch's state at `0fdceac` (modulo `let mut` on `WarcWriter::new_with`, which is the
  newer main version and is correct).
- Do NOT cherry-pick `99728ca`; main's Cargo.lock is already correct.
- Do NOT push to `main`; push only to `yokoszn/warc-capture-clean` and open a PR.
- Do NOT merge the PR.
