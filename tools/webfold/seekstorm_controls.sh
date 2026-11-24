#!/usr/bin/env bash
set -euo pipefail

# tools/webfold/seekstorm_controls.sh: negative mutation control suite for the seekstorm
# protocol harness (src/search/seekstorm/). Protocol per mutant, matching
# tools/webfold/dev_search_bench_mutants.sh: BASELINE GREEN -> MUTANT RED -> RESTORE GREEN.
#
# One control per law the harness is held to. A mutant that does NOT turn its target test
# RED has zero evidentiary weight (AGENTS.md Pillar 4) — this script fails loudly (exit
# 1) if that happens, rather than silently reporting success.
#
#   1. The count of a query is a property of the query, not of the ranking arm.
#   2. The phrase shape counts only adjacent occurrences.
#   3. The incumbent's ranking is descending, and equal scores break by the document id.
#   4. The fused ranking is the exhaustive fusion's top k.
#   5. The tokenizer is the reference's (the 40-byte length filter included).
#   6. The query parser reads the reference's three shapes.
#   7. The harness's intersection is the postings' intersection.
#   8. The cell path ranks by the norm form of the meet.
#   9. The ranking key is the norm form (the product of the channels).
#  10. The meet refuses on overflow instead of wrapping.
#
# Usage: tools/webfold/seekstorm_controls.sh [cargo test arguments...]
#        (default: --locked --no-default-features --features native,osint,secrets --lib)

ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
cd "${ROOT_DIR}"

CARGO_ARGS=("$@")
if [ ${#CARGO_ARGS[@]} -eq 0 ]; then
    CARGO_ARGS=(--locked --no-default-features --features native,osint,secrets --lib)
fi

INDEX=src/search/seekstorm/index.rs
QUERY=src/search/seekstorm/query.rs
CELL=src/search/seekstorm/cellpath.rs
TARGETS=("$INDEX" "$QUERY" "$CELL")

cleanup() {
    for f in "${TARGETS[@]}"; do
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

# Apply a mutation to a file: replace `old` with `new`, exactly once, and fail loudly when
# the pattern is not there (a control that cannot be applied is not a control).
mutate() {
    local file="$1" old="$2" new="$3" label="$4"
    python3 - "$file" "$old" "$new" "$label" <<'PY'
import sys
path, old, new, label = sys.argv[1], sys.argv[2], sys.argv[3], sys.argv[4]
with open(path, "r") as f:
    content = f.read()
if content.count(old) != 1:
    raise SystemExit(f"mutation {label}: pattern occurs {content.count(old)} times in {path}, expected 1")
with open(path, "w") as f:
    f.write(content.replace(old, new, 1))
PY
}

restore() {
    for f in "${TARGETS[@]}"; do
        if [[ -f "${f}.control_bak" ]]; then
            mv -f "${f}.control_bak" "${f}"
        fi
    done
}

echo "=== seekstorm protocol harness — Negative Mutation Control Suite ==="

# ─────────────────────────────────────────────────────────────────────────────
# MUTATION CONTROL 1: the count is taken from the ranking instead of the candidate set
# ─────────────────────────────────────────────────────────────────────────────
echo "--> Control 1: the count is a property of the arm, not of the query"
cp "${INDEX}" "${INDEX}.control_bak"
mutate "${INDEX}" \
    '        let count = candidates.len() as u64;' \
    '        let count = if matches!(arm, Arm::RrfExact) { 0 } else { candidates.len() as u64 };' \
    "control-1"
assertion_red "search::seekstorm::tests::the_count_is_a_property_of_the_query_and_not_of_the_arm" \
    cargo test "${CARGO_ARGS[@]}" search::seekstorm::tests::the_count_is_a_property_of_the_query_and_not_of_the_arm -- --exact
restore

# ─────────────────────────────────────────────────────────────────────────────
# MUTATION CONTROL 2: the phrase shape stops requiring adjacency
# ─────────────────────────────────────────────────────────────────────────────
echo "--> Control 2: the phrase shape counts the terms, not the phrase"
cp "${INDEX}" "${INDEX}.control_bak"
mutate "${INDEX}" \
    '        acc.into_iter()
            .filter(|doc_id| contains_run(&self.doc_tokens[*doc_id as usize], &run))
            .collect()' \
    '        acc' \
    "control-2"
assertion_red "search::seekstorm::tests::the_phrase_shape_counts_only_adjacent_occurrences" \
    cargo test "${CARGO_ARGS[@]}" search::seekstorm::tests::the_phrase_shape_counts_only_adjacent_occurrences -- --exact
restore

# ─────────────────────────────────────────────────────────────────────────────
# MUTATION CONTROL 3: the incumbent's ranking is reversed
# ─────────────────────────────────────────────────────────────────────────────
echo "--> Control 3: the incumbent's ranking is ascending"
cp "${INDEX}" "${INDEX}.control_bak"
mutate "${INDEX}" \
    '        ranked.sort_by(|a, b| {
            b.score
                .total_cmp(&a.score)
                .then_with(|| a.doc_id.cmp(&b.doc_id))
        });' \
    '        ranked.sort_by(|a, b| {
            a.score
                .total_cmp(&b.score)
                .then_with(|| b.doc_id.cmp(&a.doc_id))
        });' \
    "control-3"
assertion_red "search::seekstorm::tests::the_bm25_ranking_is_descending_and_breaks_ties_by_doc_id" \
    cargo test "${CARGO_ARGS[@]}" search::seekstorm::tests::the_bm25_ranking_is_descending_and_breaks_ties_by_doc_id -- --exact
restore

# ─────────────────────────────────────────────────────────────────────────────
# MUTATION CONTROL 4: the fusion uses a different constant than the exhaustive oracle
# ─────────────────────────────────────────────────────────────────────────────
echo "--> Control 4: the fusion's constant is not the reference's"
cp "${INDEX}" "${INDEX}.control_bak"
mutate "${INDEX}" \
    '        let (fused, _report) = rrf::rrf_fuse_exact(&[&first, &second], rrf::DEFAULT_K, n);' \
    '        let (fused, _report) = rrf::rrf_fuse_exact(&[&first, &second], rrf::DEFAULT_K + 1, n);' \
    "control-4"
assertion_red "search::seekstorm::tests::the_fused_ranking_is_the_exhaustive_fusion" \
    cargo test "${CARGO_ARGS[@]}" search::seekstorm::tests::the_fused_ranking_is_the_exhaustive_fusion -- --exact
restore

# ─────────────────────────────────────────────────────────────────────────────
# MUTATION CONTROL 5: the tokenizer loses the length filter
# ─────────────────────────────────────────────────────────────────────────────
echo "--> Control 5: the tokenizer keeps the tokens the reference drops"
cp "${QUERY}" "${QUERY}.control_bak"
mutate "${QUERY}" \
    '    if current.len() <= MAX_TOKEN_LEN {' \
    '    if current.len() <= MAX_TOKEN_LEN + 1 {' \
    "control-5"
assertion_red "search::seekstorm::tests::the_tokenizer_is_the_reference_tokenizer" \
    cargo test "${CARGO_ARGS[@]}" search::seekstorm::tests::the_tokenizer_is_the_reference_tokenizer -- --exact
restore

# ─────────────────────────────────────────────────────────────────────────────
# MUTATION CONTROL 6: the query parser stops reading the `+` marker
# ─────────────────────────────────────────────────────────────────────────────
echo "--> Control 6: the query parser does not read the intersection marker"
cp "${QUERY}" "${QUERY}.control_bak"
mutate "${QUERY}" \
    "        if ch == '+' || ch == '-' {" \
    "        if ch == '-' {" \
    "control-6"
assertion_red "search::seekstorm::tests::the_query_parser_reads_the_three_shapes" \
    cargo test "${CARGO_ARGS[@]}" search::seekstorm::tests::the_query_parser_reads_the_three_shapes -- --exact
restore

# ─────────────────────────────────────────────────────────────────────────────
# MUTATION CONTROL 7: the intersection merge is not a merge
# ─────────────────────────────────────────────────────────────────────────────
echo "--> Control 7: the intersection merge skips the wrong side"
cp "${INDEX}" "${INDEX}.control_bak"
mutate "${INDEX}" \
    '            std::cmp::Ordering::Less => i += 1,
            std::cmp::Ordering::Greater => j += 1,
            std::cmp::Ordering::Equal => {
                out.push(a[i]);' \
    '            std::cmp::Ordering::Less => j += 1,
            std::cmp::Ordering::Greater => i += 1,
            std::cmp::Ordering::Equal => {
                out.push(a[i]);' \
    "control-7"
assertion_red "search::seekstorm::tests::the_merge_is_the_postings_intersection" \
    cargo test "${CARGO_ARGS[@]}" search::seekstorm::tests::the_merge_is_the_postings_intersection -- --exact
restore

# ─────────────────────────────────────────────────────────────────────────────
# MUTATION CONTROL 8: the cell path ranks by the document id instead of the key
# ─────────────────────────────────────────────────────────────────────────────
echo "--> Control 8: the cell path ranks by the document id"
cp "${INDEX}" "${INDEX}.control_bak"
mutate "${INDEX}" \
    '        ranked.sort_by(|a, b| b.key.cmp(&a.key).then_with(|| a.doc_id.cmp(&b.doc_id)));' \
    '        ranked.sort_by(|a, b| a.doc_id.cmp(&b.doc_id));' \
    "control-8"
assertion_red "search::seekstorm::tests::the_cell_ranking_is_by_the_key_and_does_not_depend_on_the_term_order" \
    cargo test "${CARGO_ARGS[@]}" search::seekstorm::tests::the_cell_ranking_is_by_the_key_and_does_not_depend_on_the_term_order -- --exact
restore

# ─────────────────────────────────────────────────────────────────────────────
# MUTATION CONTROL 9: the ranking key is not the norm form
# ─────────────────────────────────────────────────────────────────────────────
echo "--> Control 9: the ranking key is the first slot, not the norm form"
cp "${CELL}" "${CELL}.control_bak"
mutate "${CELL}" \
    '    let a = cell.a.checked_mul(cell.a)?;
    let b = cell.b.checked_mul(cell.b)?;
    a.checked_sub(b)' \
    '    Some(cell.a)' \
    "control-9"
assertion_red "search::seekstorm::tests::the_key_is_the_product_of_the_channels_and_vanishes_on_the_null_cone" \
    cargo test "${CARGO_ARGS[@]}" search::seekstorm::tests::the_key_is_the_product_of_the_channels_and_vanishes_on_the_null_cone -- --exact
restore

# ─────────────────────────────────────────────────────────────────────────────
# MUTATION CONTROL 10: the meet wraps instead of refusing
# ─────────────────────────────────────────────────────────────────────────────
echo "--> Control 10: the meet wraps on overflow instead of refusing"
cp "${CELL}" "${CELL}.control_bak"
mutate "${CELL}" \
    '        acc = acc.checked_mul(DIAL, *cell)?;' \
    '        acc = acc.mul(DIAL, *cell);' \
    "control-10"
assertion_red "search::seekstorm::tests::the_meet_refuses_on_overflow" \
    cargo test "${CARGO_ARGS[@]}" search::seekstorm::tests::the_meet_refuses_on_overflow -- --exact
restore

# ─────────────────────────────────────────────────────────────────────────────
# MUTATION CONTROL 11: the aggregation over documents keeps only the first cell
# ─────────────────────────────────────────────────────────────────────────────
echo "--> Control 11: the aggregate over documents is not the sum"
cp "${CELL}" "${CELL}.control_bak"
mutate "${CELL}" \
    '    cells.iter().fold(Cell::zero(), |acc, cell| acc.add(*cell))' \
    '    cells.first().copied().unwrap_or_else(Cell::zero)' \
    "control-11"
assertion_red "search::seekstorm::tests::the_aggregate_over_documents_is_the_componentwise_sum" \
    cargo test "${CARGO_ARGS[@]}" search::seekstorm::tests::the_aggregate_over_documents_is_the_componentwise_sum -- --exact
restore

echo "=== every control reached its named assertion: BASELINE GREEN -> MUTANT RED -> RESTORE GREEN ==="