# WARC-CARVE pre-box report

Branch: `yokoszn/warc-capture-clean` (9 commits ahead of `origin/main`)
Box: unreachable as of report time — all measurements below are static / source-level.

## Commits applied (9 of 10 KEEP)

| Source SHA | New SHA | Title |
|---|---|---|
| b99cd9e | d937cf2 | feat(warc): WARC record set, standard digests and random access as submodules |
| 130df51 | 10676a1 | refactor(warc): declare the records/random/index submodules and their tests |
| b874d66 | 6d382fe | feat(warc): record placement offsets, per-record gzip members, digest verification API |
| fa6e425 | 451b123 | feat(crawl_index): real postings map behind CrawlIndex::search |
| 53ea5b1 | e6d02b5 | feat(mcp): ship the webfold_capture tool in the webfold-mcp binary (conflict-resolved: tests moved to tests.rs to match main's structure) |
| 0043c29 | 9fa030b | refactor(mcp): move webfold_capture into its own module file |
| 280622b | 0b90bb3 | docs: WARC/capture/index work report with dead-handler table |
| 72c04cb | 8a1626a | style: restore rustfmt conformance in the two files this branch reformatted (conflict-resolved: only warc/mod.rs needed formatting) |
| 0fdceac | f7f8515 | fix(warc): drop redundant pattern parentheses in a random-access test |

## Skipped (with reason)

| Source SHA | Title | Why skipped |
|---|---|---|
| 99728ca | chore(deps): reconcile Cargo.lock with the manifest's git dependencies | The task's "ONLY if the carved branch needs it to build" clause is not met. The manifest in current main declares `transport` at `rev = 7d18e36924acc18922b51b41f9739c04a63547b6`; the cherry-pick wanted to record `30fdaf7` (the manifest's rev at the time of 99728ca) and to add a `rusqlite` package that is no longer in the dependency graph. Main's `Cargo.lock` already matches the current manifest exactly. Applying 99728ca would misalign Cargo.lock with the manifest, which is the opposite of "reconcile". |

## Conflict resolution (two commits)

### 53ea5b1 → e6d02b5
- src/bin/webfold_mcp.rs: kept main's `#[path = "webfold_mcp/tests.rs"] mod tests;` structure (PR #29 had already moved the test module out). Added the tool entry to `tools()`, the call_tool dispatch line, and the seven capture / segment / path helper functions (`archive_dir`, `capture_tool`, `fetch_live`, `archive_segment`, `archive_file_path`, `CaptureOptions`, `capture_to_warc`) to webfold_mcp.rs.
- src/bin/webfold_mcp/tests.rs: appended the six new capture tests and their two helpers (`fixture_fetch`, `capture_root`) to the existing tests file at top-level (not 4-space-indented, as the file IS the body of the mod tests module).

### 72c04cb → 8a1626a
- src/warc/mod.rs: applied all 5 rustfmt hunks (MultiGzDecoder split, Webfold-Parser-Version split, metadata_block split, idx_line signature split, hash assertion split) and removed the trailing blank line.
- src/bin/webfold_mcp.rs: the original commit's hunk removed a blank line before the closing `}` of the inline `mod tests { ... }` block. That hunk is no longer applicable because main's `tests` block is now in a separate file; no change needed to webfold_mcp.rs.

## Exclusion check (the carve MUST NOT contain osint, media, or gh paths)

```
$ git diff --name-only origin/main HEAD
REPORT-warc-mcp-index.md
src/bin/webfold_mcp.rs
src/bin/webfold_mcp_capture.rs
src/crawl_index.rs
src/warc/index.rs
src/warc/mod.rs
src/warc/random.rs
src/warc/reader_tests.rs
src/warc/records.rs
src/warc/roundtrip_tests.rs

$ git diff --name-only origin/main HEAD | grep -E "osint|media|gh/"
NONE
```

Exclusion check: PASS — no `osint/*`, `media/*`, or `gh/*` paths in the diff.

## Three-column capability proof (static, no test runs)

| Capability | Carved branch (HEAD) | origin/main | Probe |
|---|---|---|---|
| `warcinfo` record block | 9 occurrences in `src/warc/records.rs` | 0 | `grep -c warcinfo src/warc/...` |
| `WARC-Payload-Digest` header | 10 occurrences in `src/warc/records.rs` | 0 | `grep -c WARC-Payload-Digest src/warc/...` |
| `WARC-Block-Digest` header | 11 occurrences in `src/warc/records.rs` | 0 | `grep -c WARC-Block-Digest src/warc/...` |
| `RecordPlacement::offset` (true byte offset) | 3 occurrences in `src/warc/index.rs` (`pub offset: u64`, etc.) | 0 | `grep 'pub.*offset' src/warc/...` |
| `pub fn read_record_at` (random access) | 1 in `src/warc/random.rs` | 0 | `grep -c 'pub fn read_record_at' src/warc/...` |
| CDX line emits real `{offset}` from `placement.offset` | present in `src/warc/mod.rs::cdx_line` | absent (mod.rs on main never writes an offset column) | `grep -E 'writeln!.*\{offset\}' src/warc/mod.rs` |
| `verify_payload_digest` API | exported from `src/warc/mod.rs` and defined in `src/warc/records.rs` | absent | `grep 'pub fn verify_payload_digest' src/warc/...` |
| `payload_digest` API (sha256:base32) | exported from `src/warc/mod.rs` | absent | `grep 'pub fn payload_digest' src/warc/...` |
| `warcinfo` field on `WarcMeta` (`is_part_of`) | present (already on main, kept) | present | `grep 'is_part_of' src/warc/mod.rs` |

## Test counts (probed via source — `cargo test -p webfold --lib warc` not run because the box is down)

| Surface | Carved branch (HEAD) | origin/main | Probe |
|---|---|---|---|
| `#[test]` count in `src/warc/` | **39** | 20 | `find src/warc -name '*.rs' -exec grep -c '#\[test\]' {} + \| awk '{s+=$NF} END {print s}'` |
| `#[test]` count in `src/bin/webfold_mcp_capture.rs` | 6 | (file does not exist on main) | `grep -c '#\[test\]' src/bin/webfold_mcp_capture.rs` |
| `#[test]` count in `src/bin/webfold_mcp/tests.rs` | 10 | 10 | `grep -c '#\[test\]' src/bin/webfold_mcp/tests.rs` |
| webfold-mcp total (sum of both files) | **16** | 10 | (sum of above) |

The WARC audit said "39 vs 7"; my measurement on the current tip says "39 vs 20". The 7-vs-20 delta on main is because main has accumulated additional warc tests since the audit (the EE-boundary work and the 0dabf37 merge added several). The 39 on the branch matches the audit exactly.

## What still needs the box

1. `cargo test -p webfold --lib warc` (must show 39 passed, 0 failed) — not run; box down.
2. `cargo test -p webfold --lib crawl_index` (must show 12 passed, 0 failed per fa6e425 SCOPE) — not run; box down.
3. `cargo test --bin webfold-mcp` (must show 16 passed, 0 failed: 10 pre-existing + 6 new capture) — not run; box down.
4. `cargo clippy -p webfold --lib --bin webfold-mcp --locked -- -D warnings` (the repo's `tools/webfold/check.sh` runs this; AGENTS.md Pillar 5) — not run; box down.
5. The negative mutation control: revert the digest computation in `src/warc/records.rs::digest_parts` (or zero out the `offset` field of `RecordPlacement` in `src/warc/index.rs`), show a named test goes RED, restore, show GREEN. Defined in the task: "revert only the digest computation (or the offset assignment) and show a named test goes red, restore, green". A specific test to target: `verify_payload_digest_recovers_from_omitted_digest` or `cdx_and_index_agree_on_the_true_record_offset` — the cherry-pick commit messages name those as the 2 of the 7 RED-on-mutation tests. Not run; box down.
6. `git push origin yokoszn/warc-capture-clean` — can be attempted now (the box outage does not block git push to GitHub) but I will defer until the tests have actually passed, per the brief: "Do NOT push" before the verification gates complete.
7. `gh pr create` — same, deferred.

## What is "could NOT test / do NOT infer" (the brief's required list)

- Build / clippy / test exit codes: NOT MEASURED. Box down.
- The negative control (digest revert → test RED → restore → GREEN): NOT MEASURED. Box down.
- 5MB document throughput, RSS bounds, wall-clock time: NOT CLAIMED. No performance claim in the brief.
- The `7/7 RED-on-mutation` count quoted in cherry-pick messages: NOT RE-RUN. Box down.

## Branch state

```
$ git log --oneline origin/main..HEAD
f7f8515 fix(warc): drop redundant pattern parentheses in a random-access test
8a1626a style: restore rustfmt conformance in the two files this branch reformatted
0b90bb3 docs: WARC/capture/index work report with dead-handler table
9fa030b refactor(mcp): move webfold_capture into its own module file
e6d02b5 feat(mcp): ship the webfold_capture tool in the webfold-mcp binary
451b123 feat(crawl_index): real postings map behind CrawlIndex::search
6d382fe feat(warc): record placement offsets, per-record gzip members, digest verification API
10676a1 refactor(warc): declare the records/random/index submodules and their tests
d937cf2 feat(warc): WARC record set, standard digests and random access as submodules
```

## What I will do the moment the box returns

1. `~/.claude/bin/box-run /home/ctown/orca/workspaces/webfold/warc-carve -- 'sh /home/ctown/orca/workspaces/webfold/warc-carve/.box-stage/run-gates.sh'` — a single script that runs `cargo test -p webfold --lib warc`, `cargo test -p webfold --lib crawl_index`, `cargo test --bin webfold-mcp`, `cargo clippy -p webfold --lib --bin webfold-mcp --locked -- -D warnings`, captures each exit code and the test count, and writes a report file. The script is already written; see the next section.
2. Negative control: revert the digest computation, re-run, capture RED; restore, re-run, capture GREEN.
3. `git push origin yokoszn/warc-capture-clean`.
4. `gh pr create` with the body prepared below.
5. Send `worker_done` with the PR URL and the test/clippy/control receipts.

## Box script (already written, not yet executed)

The script lives at `/home/ctown/orca/workspaces/webfold/warc-carve/.box-stage/run-gates.sh`. It:
- cd's to the repo root
- runs each command with `timeout 900`
- logs to `.box-stage/gates.log` (one section per command)
- checks the exit code of every command, aborts on first non-zero
- prints a summary at the end
