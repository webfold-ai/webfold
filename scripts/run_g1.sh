#!/bin/sh
# Run on the box via ~/.claude/bin/box-run.
# Pipeline for G1:
#   1. Download the WARC (938 MB) into $BOXRUN_WORK/.
#   2. Verify sha256 + record count.
#   3. Build the seedbench example (--release; default features so webfold's
#      HTML extraction is wired through superdocuments).
#   4. Run all measurement modes (build, rebuild, seed, queries, corrupt,
#     eager). Every step logs to a separate file in $BOXRUN_WORK/logs and its
#     exit code is checked explicitly (pipe-to-tail masks exit codes).
#   5. Generate queries from real terms in the data (200 queries, frequency
#      >= 5 docs to ensure statistical power).
#
# All artifacts land in $BOXRUN_WORK (= <mirror>/.box on the box): survives
# every rsync sync. box-run's --fetch brings the logs and measurements back.
set -u
LOGS="$BOXRUN_WORK/logs"
WORK="$BOXRUN_WORK"
mkdir -p "$LOGS" "$WORK"

WARC="$WORK/CC-MAIN-20260904131603-20260904161603-00000.warc.gz"
URL="https://data.commoncrawl.org/crawl-data/CC-MAIN-2026-39/segments/1788492699475.64/warc/CC-MAIN-20260904131603-20260904161603-00000.warc.gz"
EXPECTED_BYTES=938695574
EXPECTED_SHA256=""

step() {
    name=$1; shift
    echo "== STEP $name start $(date +%T) load=$(cut -d' ' -f1-3 /proc/loadavg)"
    "$@" > "$LOGS/$name.log" 2>&1
    rc=$?
    echo "== STEP $name rc=$rc end $(date +%T) load=$(cut -d' ' -f1-3 /proc/loadavg)"
    tail -n 3 "$LOGS/$name.log" | cut -c1-200
    [ "$rc" -eq 0 ] || { echo "FAILED at step $name (rc=$rc)"; tail -50 "$LOGS/$name.log" >&2; exit "$rc"; }
}

echo "== env: rustc $(rustc --version | cut -d' ' -f2) | $(grep -m1 'model name' /proc/cpuinfo | cut -d: -f2 | xargs) | $(nproc) cores | $(free -h | head -2 | tail -1)"

# --- step 1: download the WARC ---
if [ ! -s "$WARC" ]; then
    step download_warc curl -sSL -o "$WARC" "$URL"
fi
SIZE=$(stat -c %s "$WARC" 2>/dev/null || echo 0)
echo "== WARC size: $SIZE (expected $EXPECTED_BYTES)"
[ "$SIZE" -eq "$EXPECTED_BYTES" ] || { echo "FAILED: WARC size mismatch"; exit 91; }

# --- step 2: sha256 + record count ---
step sha256 sha256sum "$WARC" | tee "$LOGS/sha256.txt"
step record_count bash -c "gunzip -c '$WARC' | grep -c '^WARC/1.0' || true"

# --- step 3: build the seedbench example ---
# cd was already done by box-run; $CARGO_TARGET_DIR is set as env.
BIN="$CARGO_TARGET_DIR/release/examples/seedbench"
step build_example cargo build --release --example seedbench

[ -x "$BIN" ] || { echo "FAILED: seedbench binary not built at $BIN"; exit 92; }

# --- step 4: write the seed ---
SEED="$WORK/seed.bin"
rm -f "$SEED"
step write_seed "$BIN" build "$WARC" "$SEED"

# --- step 5: rebuild-only timing (separate process so RSS is fresh) ---
step rebuild_only "$BIN" rebuild "$WARC" "$SEED"

# --- step 6: seed open + first query (cold + warm) ---
step seed_open "$BIN" seed "$WARC" "$SEED"

# --- step 7: generate queries from the seed (200 terms, df in [5, 5000]) ---
QUERIES="$WORK/queries.txt"
# Run outside `step()` so its stdout (one term per line) lands cleanly in $QUERIES.
"$BIN" gen_queries "$WARC" "$SEED" "" > "$QUERIES" 2>"$LOGS/gen_queries.err"
[ -s "$QUERIES" ] || { echo "FAILED: gen_queries produced empty $QUERIES"; tail "$LOGS/gen_queries.err" >&2; exit 93; }
wc -l "$QUERIES"

# --- step 8: query correctness (RAM top-10 vs SEED top-10) ---
step query_correctness "$BIN" queries "$WARC" "$SEED" "$QUERIES"

# --- step 9: negative control — corrupt one byte inside the postings section ---
step corrupt_control "$BIN" corrupt "$WARC" "$SEED"

# --- step 10: negative control — eager decode of every section ---
step eager_control "$BIN" eager "$WARC" "$SEED"

echo "== done $(date +%T) load=$(cut -d' ' -f1-3 /proc/loadavg)"
ls -la "$WORK"/*.bin "$WORK"/*.warc.gz "$WORK"/*.txt 2>/dev/null