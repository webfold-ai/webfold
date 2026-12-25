#!/usr/bin/env bash
set -euo pipefail

# tools/webfold/dev_search_bench_mutants.sh: negative mutation control suite for the
# dev-search-bench (bench/dev-search-bench/). Protocol per mutant, matching
# tools/webfold/w1_sink_controls.sh: BASELINE GREEN -> MUTANT RED -> RESTORE GREEN.
#
# Three controls, one per moving part the bench depends on being correct:
#   1. The indexer (CrawlIndex::crawl in src/crawl_index.rs) drops the first page.
#   2. The ranker (CrawlIndex::search's sort_by in src/crawl_index.rs) is inverted.
#   3. The gold comparator (is_relevant in src/bin/dev_search_bench.rs) accepts a miss as a hit.
# A mutant that does NOT turn its target test RED has zero evidentiary weight (AGENTS.md/
# governance/STANDARD.md Pillar 4) — this script fails loudly (exit 1) if that happens, rather
# than silently reporting success.

ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
cd "${ROOT_DIR}"

cleanup() {
    for f in src/crawl_index.rs src/bin/dev_search_bench.rs; do
        if [[ -f "${f}.control_bak" ]]; then
            mv -f "${f}.control_bak" "${f}"
            echo "[cleanup] Restored original ${f}"
        fi
    done
}
trap cleanup EXIT INT TERM

# Accept only the named runtime failure; compile errors and timeouts are not controls.
assertion_red() {
    local expected_test="$1" control_log control_status=0
    shift
    control_log=$(mktemp)
    "$@" >"$control_log" 2>&1 || control_status=$?
    if [[ "$control_status" -ne 101 ]] || ! grep -Fq "test $expected_test ... FAILED" "$control_log" || ! grep -Eq "^thread .* panicked at" "$control_log"; then
        cat "$control_log"
        rm -f "$control_log"
        echo "FAIL: mutant did not reach the named runtime assertion"
        exit 1
    fi
    grep -F "test $expected_test ... FAILED" "$control_log"
    rm -f "$control_log"
}

echo "=== dev-search-bench — Negative Mutation Control Suite ==="

# ─────────────────────────────────────────────────────────────────────────────
# MUTATION CONTROL 1: CrawlIndex::crawl drops the first page
# ─────────────────────────────────────────────────────────────────────────────
echo "--> Testing Control 1: indexer drops the first crawled page"

TARGET="src/crawl_index.rs"
cp "${TARGET}" "${TARGET}.control_bak"

cargo test --lib crawl_index::tests::crawls_full_gearhaven_fixture_offline --quiet

python3 -c '
with open("src/crawl_index.rs", "r") as f:
    content = f.read()
target = "            report.fetched.push(url.clone());"
mutated = content.replace(
    target,
    "            if !report.fetched.is_empty() { report.fetched.push(url.clone()); } // mutated: first page dropped",
    1,
)
if mutated == content:
    raise RuntimeError("Mutation 1 pattern match failed")
with open("src/crawl_index.rs", "w") as f:
    f.write(mutated)
'

assertion_red crawl_index::tests::crawls_full_gearhaven_fixture_offline cargo test --locked --lib crawl_index::tests::crawls_full_gearhaven_fixture_offline -- --exact
echo "  [OK] Mutant 1 correctly detected (RED)."

cp "${TARGET}.control_bak" "${TARGET}"
cargo test --lib crawl_index::tests::crawls_full_gearhaven_fixture_offline --quiet
echo "  [OK] Baseline restored (GREEN)."
rm -f "${TARGET}.control_bak"

# ─────────────────────────────────────────────────────────────────────────────
# MUTATION CONTROL 2: CrawlIndex::search's ranker is inverted
# ─────────────────────────────────────────────────────────────────────────────
echo "--> Testing Control 2: ranker sort order inverted"

TARGET="src/crawl_index.rs"
cp "${TARGET}" "${TARGET}.control_bak"

cargo test --lib crawl_index::tests::search_ranks_best_match_first_on_gearhaven_fixture --quiet

python3 -c '
with open("src/crawl_index.rs", "r") as f:
    content = f.read()
target = "            b.score\n                .partial_cmp(&a.score)"
mutated = content.replace(
    target,
    "            a.score\n                .partial_cmp(&b.score) // mutated: ranker inverted",
    1,
)
if mutated == content:
    raise RuntimeError("Mutation 2 pattern match failed")
with open("src/crawl_index.rs", "w") as f:
    f.write(mutated)
'

assertion_red crawl_index::tests::search_ranks_best_match_first_on_gearhaven_fixture cargo test --locked --lib crawl_index::tests::search_ranks_best_match_first_on_gearhaven_fixture -- --exact
echo "  [OK] Mutant 2 correctly detected (RED)."

cp "${TARGET}.control_bak" "${TARGET}"
cargo test --lib crawl_index::tests::search_ranks_best_match_first_on_gearhaven_fixture --quiet
echo "  [OK] Baseline restored (GREEN)."
rm -f "${TARGET}.control_bak"

# ─────────────────────────────────────────────────────────────────────────────
# MUTATION CONTROL 3: the gold comparator accepts a miss as a hit
# ─────────────────────────────────────────────────────────────────────────────
echo "--> Testing Control 3: gold comparator accepts a miss as a hit"

TARGET="src/bin/dev_search_bench.rs"
cp "${TARGET}" "${TARGET}.control_bak"

cargo test --bin dev-search-bench comparator_rejects_a_known_miss --quiet

python3 -c '
with open("src/bin/dev_search_bench.rs", "r") as f:
    content = f.read()
target = "fn is_relevant(key: &str, relevant: &[String]) -> bool {\n    relevant.iter().any(|r| r == key)\n}"
mutated = content.replace(
    target,
    "fn is_relevant(_key: &str, _relevant: &[String]) -> bool {\n    true // mutated: accepts a miss as a hit\n}",
    1,
)
if mutated == content:
    raise RuntimeError("Mutation 3 pattern match failed")
with open("src/bin/dev_search_bench.rs", "w") as f:
    f.write(mutated)
'

assertion_red tests::comparator_rejects_a_known_miss cargo test --locked --bin dev-search-bench tests::comparator_rejects_a_known_miss -- --exact
echo "  [OK] Mutant 3 correctly detected (RED)."

cp "${TARGET}.control_bak" "${TARGET}"
cargo test --bin dev-search-bench comparator_rejects_a_known_miss --quiet
echo "  [OK] Baseline restored (GREEN)."
rm -f "${TARGET}.control_bak"

echo "========================================="
echo "ALL DEV-SEARCH-BENCH MUTATION CONTROLS PASSED."
echo "========================================="
