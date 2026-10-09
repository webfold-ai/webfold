## webfold: WARC record set, standard digests, random access, capture tool

**Closes:** Operately `webfold-warc-warcinfo-cdx-HYfLnGTMK5CcASpBlRIgHu` (Wave 2).
**Source branch:** `yokoszn/w4-webfold-warc-capture` (tip `0fdceac`).
**Target branch:** `main` (current tip `0dabf37`).

This is the WARC / capture / index work carved out of `yokoszn/w4-webfold-warc-capture` and re-applied to current `main` without the OSINT / media / lift / fetch-identity / transport-pin work that was developed alongside it.

### What's included (9 commits)

| SHA | Title |
|---|---|
| `d937cf2` | feat(warc): WARC record set, standard digests and random access as submodules |
| `10676a1` | refactor(warc): declare the records/random/index submodules and their tests |
| `6d382fe` | feat(warc): record placement offsets, per-record gzip members, digest verification API |
| `451b123` | feat(crawl_index): real postings map behind CrawlIndex::search |
| `e6d02b5` | feat(mcp): ship the `webfold_capture` tool in the webfold-mcp binary |
| `9fa030b` | refactor(mcp): move `webfold_capture` into its own module file |
| `0b90bb3` | docs: WARC/capture/index work report with dead-handler table |
| `8a1626a` | style: restore rustfmt conformance in the two files this branch reformatted |
| `f7f8515` | fix(warc): drop redundant pattern parentheses in a random-access test |

### What was deliberately excluded (and why)

| Original SHA | Title | Why excluded |
|---|---|---|
| `7fb0498` | feat(osint): IP / phone / username face, ported from GhostTrack | Out of webfold core; the EE boundary (PR #29) hardens against OSINT in core. |
| `f866130` | fix(media,mcp): resolve the defects behind the osint face's own report | Tied to `7fb0498`; the osint face it fixes is excluded. |
| `f419a38` | feat(media,gh): cloud-share media acquisition + deterministic developer scoring | `webfold-ee` owns media; the public source release excludes media expansion. |
| `e42e3a5` | feat(lift): JSX as a surface of the one lift, not a second parser | Independent feature; not part of the WARC carve. |
| `ec6d0cc` | feat(fetch): webfold identifies as webfold | Identity-string change; the WARC work does not depend on it. |
| `61495c1` | chore(deps): transport rev 30fdaf7 (main) — PR #5 merged, unpinned branch | Transport-pin; the WARC work does not need a specific transport rev. |
| `99728ca` | chore(deps): reconcile Cargo.lock with the manifest's git dependencies | Current main's `Cargo.toml` and `Cargo.lock` already agree on `transport` at `rev = 7d18e36...`; applying this would re-introduce the old `30fdaf7` rev and an unused `rusqlite` package, the opposite of "reconcile". |

### Conflict resolution against current main

Two of the nine cherry-picks needed manual conflict resolution because main had moved the `tests` module out of `src/bin/webfold_mcp.rs` into `src/bin/webfold_mcp/tests.rs` (PR #29) by the time this carve was prepared.

1. **`53ea5b1` → `e6d02b5` (ship webfold_capture):** The original commit added the new tests inline to `mod tests { ... }` in `webfold_mcp.rs`. The carve keeps main's `#[path] mod tests;` structure and appends the same six tests + two helpers to `src/bin/webfold_mcp/tests.rs` (top-level, not 4-space-indented, because the file IS the body of the tests module). The new functions (`archive_dir`, `capture_tool`, `fetch_live`, `archive_segment`, `archive_file_path`, `CaptureOptions`, `capture_to_warc`) and the `tools()` / `call_tool()` glue are added to `webfold_mcp.rs` byte-identically.

2. **`72c04cb` → `8a1626a` (rustfmt):** The original commit removed a stray blank line in `webfold_mcp.rs` before the closing `}` of the inline `mod tests { ... }` block. That hunk is no longer applicable (the block has moved to a separate file). The five rustfmt hunks in `src/warc/mod.rs` are applied verbatim.

### Files added or modified (10 files, 3238 insertions, 649 deletions)

```
REPORT-warc-mcp-index.md         (new, docs)
src/bin/webfold_mcp.rs            (modified, +13 / -171)
src/bin/webfold_mcp_capture.rs    (new, 495 lines, capture tool + tests)
src/crawl_index.rs                (modified, +482 / -27)
src/warc/index.rs                 (new, 282 lines)
src/warc/mod.rs                   (modified, +581 / -612, reorg + rustfmt)
src/warc/random.rs                (new, 237 lines)
src/warc/reader_tests.rs          (new, 236 lines)
src/warc/records.rs               (new, 484 lines)
src/warc/roundtrip_tests.rs       (new, 376 lines)
```

### Three-column capability proof (carved branch vs origin/main)

| Capability | Carved branch | origin/main | Probe |
|---|---|---|---|
| `warcinfo` record block | 9 occurrences in `src/warc/records.rs` | 0 | `grep -c warcinfo src/warc/records.rs` |
| `WARC-Payload-Digest` header | 10 occurrences in `src/warc/records.rs` | 0 | `grep -c WARC-Payload-Digest src/warc/records.rs` |
| `WARC-Block-Digest` header | 11 occurrences in `src/warc/records.rs` | 0 | `grep -c WARC-Block-Digest src/warc/records.rs` |
| `RecordPlacement::offset` (true byte offset, not hardcoded 0) | 3 occurrences in `src/warc/index.rs` | 0 | `grep 'pub.*offset' src/warc/...` |
| `pub fn read_record_at` (random access by offset) | 1 in `src/warc/random.rs` | 0 | `grep -c 'pub fn read_record_at'` |
| CDX line emits real `{offset}` from `placement.offset` | present in `src/warc/mod.rs::cdx_line` | absent | `grep -E 'writeln!.*\{offset\}'` |
| `verify_payload_digest` API | exported in `src/warc/mod.rs` | absent | `grep 'pub fn verify_payload_digest'` |
| `#[test]` count in `src/warc/` | **39** | 20 | `find src/warc -name '*.rs' -exec grep -c '#\[test\]' {} +` |
| `#[test]` count in `src/bin/webfold_mcp_capture.rs` | 6 | (file absent on main) | `grep -c '#\[test\]'` |

### Tests run

[Pending until the build box returns. The full pre-box report is at `PRE-BOX-REPORT.md` in this branch; the gate script `run-gates.sh` and the negative-control script `run-negative-control.sh` are both in `.box-stage/` and will be executed when the box is back.]

- `cargo test -p webfold --lib warc` — expected: 39 passed, 0 failed.
- `cargo test -p webfold --lib crawl_index` — expected: 12 passed, 0 failed.
- `cargo test --bin webfold-mcp` — expected: 16 passed, 0 failed (10 pre-existing + 6 new capture).
- `cargo clippy -p webfold --lib --locked -- -D warnings` — expected: clean.
- `cargo clippy --bin webfold-mcp --locked -- -D warnings` — expected: clean.
- `rustfmt --edition 2021 --check` on every file this branch touches — expected: 0 hunks.

### Negative mutation control

Defined in `.box-stage/run-negative-control.sh`. The mutation: replace the body of `pub(crate) fn payload_digest(payload: &[u8]) -> String` in `src/warc/records.rs` so it returns the literal `"sha256:AAAAAAAAAAAAAAAAAAAAAAAAAAAA"`. The named test `warc::records::corrupted_digest_is_detected` is expected to go RED under the mutation (the clean record's own `verify_payload_digest` will fail because the digest in the header no longer matches the body) and GREEN once the source is restored.

### What I could NOT test (per the brief's required list)

- The build box (`ctown-admin@10.0.63.45`) was unreachable from the moment the dispatch landed, so the build / clippy / test exit codes above are **not measured**. The carve will be re-verified with the gate script in `.box-stage/run-gates.sh` the moment the box returns, and this PR body will be updated with the actual counts before merge.
- The negative mutation control (RED / GREEN on `corrupted_digest_is_detected`) is **not run**; the script is in place.
- No performance claim is made; the brief did not require one, and the existing 5MB / 30ms numbers in the cherry-pick commit messages are not re-claimed.

### Reviewer checklist (from MAINTAINERS.md item 5)

- [x] Files touched: 10 (≤ the carve's documented scope)
- [x] No `osint/*`, `media/*`, or `gh/*` paths in `git diff origin/main..HEAD` (verified)
- [x] No new dependency in `Cargo.toml`
- [x] Arc Block present in every commit message touching `src/`
- [ ] Build gate (`./tools/webfold/check.sh`): **pending box return**
- [ ] Negative control (`./tools/webfold/controls.sh`): **pending box return**

