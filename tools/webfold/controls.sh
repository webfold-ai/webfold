#!/usr/bin/env bash
set -euo pipefail

# tools/webfold/controls.sh: Negative mutation control suite for webfold.
# Mandated by AGENTS.md §4 (Pillar 4: Falsifiable Verification Gates & Negative Mutation Controls).
# Verifies that critical security and algebraic invariants are non-vacuous and fail-closed.
# Protocol per mutant: BASELINE GREEN -> MUTANT RED -> RESTORE GREEN.

ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
cd "${ROOT_DIR}"

# Restore exact frozen artifacts before any gate consumes their descriptors.
python3 tools/webfold/review_bundle.py --materialize bench/webfold/benchmarks/review-bundle --root .
python3 tools/webfold/review_bundle.py --materialize bench/webfold/benchmarks/review-bundle-pr6-merge-ready --root .

mkdir -p "${ROOT_DIR}/.bench-out"
CONTROL_OUT="${WEBFOLD_CONTROL_OUT:-$(mktemp -d "${ROOT_DIR}/.bench-out/controls.XXXXXX")}"
mkdir -p "${CONTROL_OUT}"

TARGET_FILE="src/crates/webfold-core/src/html_extract.rs"
BACKUP_FILE="src/crates/webfold-core/src/html_extract.rs.control_bak"
CONTENT_FILE="src/crates/webfold-core/src/html_extract/content.rs"
CONTENT_BAK="src/crates/webfold-core/src/html_extract/content.rs.control_bak"
URL_FILE="src/crates/webfold-core/src/html_extract/url.rs"
URL_BAK="src/crates/webfold-core/src/html_extract/url.rs.control_bak"
SUBSTRATE_FILE="src/crates/webfold-core/src/substrate.rs"
SUBSTRATE_BAK="src/crates/webfold-core/src/substrate.rs.control_bak"
SCAN_FILE="src/crates/webfold-core/src/html_extract/scan.rs"
SCAN_BAK="src/crates/webfold-core/src/html_extract/scan.rs.control_bak"
STATE_FILE="src/crates/webfold-core/src/html_extract/extraction_state.rs"
STATE_BAK="src/crates/webfold-core/src/html_extract/extraction_state.rs.control_bak"

cleanup() {
    if [[ -f "${BACKUP_FILE}" ]]; then
        mv -f "${BACKUP_FILE}" "${TARGET_FILE}"
        echo "[cleanup] Restored original ${TARGET_FILE}"
    fi
    if [[ -f "${SUBSTRATE_BAK}" ]]; then
        mv -f "${SUBSTRATE_BAK}" "${SUBSTRATE_FILE}"
        echo "[cleanup] Restored original ${SUBSTRATE_FILE}"
    fi
    if [[ -f "${CONTENT_BAK}" ]]; then
        mv -f "${CONTENT_BAK}" "${CONTENT_FILE}"
        echo "[cleanup] Restored original ${CONTENT_FILE}"
    fi
    if [[ -f "${URL_BAK}" ]]; then
        mv -f "${URL_BAK}" "${URL_FILE}"
        echo "[cleanup] Restored original ${URL_FILE}"
    fi
    if [[ -f "${SCAN_BAK}" ]]; then
        mv -f "${SCAN_BAK}" "${SCAN_FILE}"
        echo "[cleanup] Restored original ${SCAN_FILE}"
    fi
    if [[ -f "${STATE_BAK}" ]]; then
        mv -f "${STATE_BAK}" "${STATE_FILE}"
        echo "[cleanup] Restored original ${STATE_FILE}"
    fi
}
trap cleanup EXIT INT TERM


# A compile error or timeout is not evidence that the invariant was exercised.
assertion_red() {
    local control_log control_status=0
    control_log=$(mktemp)
    "$@" >"$control_log" 2>&1 || control_status=$?
    if [[ "$control_status" -ne 101 ]] || ! grep -Eq '^test .* \.\.\. FAILED$' "$control_log" || ! grep -Eq 'assertion|Mismatched close tag leaked nav content' "$control_log"; then
        cat "$control_log"
        rm -f "$control_log"
        echo "FAIL: mutant did not reach a failing test assertion"
        exit 1
    fi
    rm -f "$control_log"
}

echo "=== Negative Mutation Control Suite ==="

# Ensure clean baseline
cp "${TARGET_FILE}" "${BACKUP_FILE}"
cp "${CONTENT_FILE}" "${CONTENT_BAK}"
cp "${URL_FILE}" "${URL_BAK}"

# ─────────────────────────────────────────────────────────────────────────────
# MUTATION CONTROL 1: DropTag Stack Containment
# ─────────────────────────────────────────────────────────────────────────────
echo "--> Testing Control 1: DropTag Stack Containment"

# Verify baseline passes
cargo test -p webfold-core --lib html_extract::tests::mismatched_drop_close_tags_do_not_leak_subtrees --quiet

# Inject mutant: clear the stack on any closing drop tag (simulating mismatched tag leak)
python3 -c '
with open("src/crates/webfold-core/src/html_extract/content.rs", "r") as f:
    content = f.read()
target = "let position = self\n            .frames\n            .iter()\n            .rposition(|frame| eqi(frame.tag.as_bytes(), tag))?;"
replacement = "let Some(position) = self.frames.iter().rposition(|frame| eqi(frame.tag.as_bytes(), tag)) else { *self = Self::default(); return None; };"
if content.count(target) != 1:
    raise RuntimeError("Mutation 1 target must be unique")
mutated = content.replace(target, replacement)
if mutated == content:
    raise RuntimeError("Mutation 1 pattern match failed")
with open("src/crates/webfold-core/src/html_extract/content.rs", "w") as f:
    f.write(mutated)
'

# The test MUST fail (RED)
assertion_red cargo test -p webfold-core --locked --lib html_extract::tests::mismatched_drop_close_tags_do_not_leak_subtrees
echo "  [OK] Mutant 1 correctly detected (RED)."

# Restore and verify green
cp "${CONTENT_BAK}" "${CONTENT_FILE}"
cargo test -p webfold-core --lib html_extract::tests::mismatched_drop_close_tags_do_not_leak_subtrees --quiet
echo "  [OK] Baseline restored (GREEN)."

# ─────────────────────────────────────────────────────────────────────────────
# MUTATION CONTROL 2: Dangerous Scheme Resolution Defense
# ─────────────────────────────────────────────────────────────────────────────
echo "--> Testing Control 2: Dangerous Scheme Resolution Defense"

# Verify baseline passes
cargo test -p webfold-core --lib html_extract::tests::resolve_preserves_dangerous_and_non_http_schemes --quiet

# Inject mutant: disable explicit scheme preservation in resolve
python3 -c '
with open("src/crates/webfold-core/src/html_extract/url.rs", "r") as f:
    content = f.read()
target = " || scheme(href).is_some()"
if content.count(target) != 1:
    raise RuntimeError("Mutation 2 target must be unique")
mutated = content.replace(target, " || false")
if mutated == content:
    raise RuntimeError("Mutation 2 pattern match failed")
with open("src/crates/webfold-core/src/html_extract/url.rs", "w") as f:
    f.write(mutated)
'

# The test MUST fail (RED)
assertion_red cargo test -p webfold-core --locked --lib html_extract::tests::resolve_preserves_dangerous_and_non_http_schemes
echo "  [OK] Mutant 2 correctly detected (RED)."

# Restore and verify green
cp "${URL_BAK}" "${URL_FILE}"
cargo test -p webfold-core --lib html_extract::tests::resolve_preserves_dangerous_and_non_http_schemes --quiet
echo "  [OK] Baseline restored (GREEN)."

# ─────────────────────────────────────────────────────────────────────────────
# MUTATION CONTROL 3: mix2 Guarded Coordinate Fold
# ─────────────────────────────────────────────────────────────────────────────
echo "--> Testing Control 3: mix2 Guarded Coordinate Fold"

# Verify baseline passes
cargo test --test firecrawl_compat -- template_deduplication --quiet

# Inject mutant: collapse mix2 coordinate fold to constant 0
python3 -c '
with open("src/crates/webfold-core/src/html_extract.rs", "r") as f:
    content = f.read()
target = "p ^ a.wrapping_sub(b)"
mutated = content.replace(target, "0u64")
if mutated == content:
    raise RuntimeError("Mutation 3 pattern match failed")
with open("src/crates/webfold-core/src/html_extract.rs", "w") as f:
    f.write(mutated)
'

# The test MUST fail (RED)
assertion_red cargo test --locked --test firecrawl_compat -- template_deduplication
echo "  [OK] Mutant 3 correctly detected (RED)."

# Restore and verify green
cp "${BACKUP_FILE}" "${TARGET_FILE}"
cargo test --test firecrawl_compat -- template_deduplication --quiet
echo "  [OK] Baseline restored (GREEN)."

rm -f "${BACKUP_FILE}"
rm -f "${URL_BAK}"

# ─────────────────────────────────────────────────────────────────────────────
# MUTATION CONTROL 4: Combinator Step Termination Budget
# ─────────────────────────────────────────────────────────────────────────────
echo "--> Testing Control 4: Combinator Step Termination Budget"

cp "${SUBSTRATE_FILE}" "${SUBSTRATE_BAK}"

# Verify baseline passes
cargo test -p webfold-core --lib substrate::tests::step_budget_prevents_infinite_reduction_loop --quiet

# Inject mutant: swallow the step budget error by returning Ok on budget exceeded
python3 -c '
with open("src/crates/webfold-core/src/substrate.rs", "r") as f:
    content = f.read()
target = "return Err(format!(\n                    \"reduction step budget exceeded ({max_steps} steps)\"\n                ));"
mutated = content.replace(target, "return Ok(self.term_to_value(&t));")
if mutated == content:
    raise RuntimeError("Mutation 4 pattern match failed")
with open("src/crates/webfold-core/src/substrate.rs", "w") as f:
    f.write(mutated)
'

# The test MUST fail (RED)
assertion_red cargo test -p webfold-core --locked --lib substrate::tests::step_budget_prevents_infinite_reduction_loop
echo "  [OK] Mutant 4 correctly detected (RED)."

# Restore and verify green
cp "${SUBSTRATE_BAK}" "${SUBSTRATE_FILE}"
rm -f "${SUBSTRATE_BAK}"
cargo test -p webfold-core --lib substrate::tests::step_budget_prevents_infinite_reduction_loop --quiet
echo "  [OK] Baseline restored (GREEN)."

# ─────────────────────────────────────────────────────────────────────────────
# MUTATION CONTROL 5: Single-pass scanners (raw-text terminator, depth-gate close match)
# ─────────────────────────────────────────────────────────────────────────────
echo "--> Testing Control 5: single-pass raw-text and depth-gate scanners"
cp "${SCAN_FILE}" "${SCAN_BAK}"
cp "${STATE_FILE}" "${STATE_BAK}"
for control in rawtext_terminator depth_gate_close; do
    if [[ "$control" == rawtext_terminator ]]; then
        test_name=html_extract::scan::tests::rawtext_end_needs_a_terminated_case_insensitive_name
    else
        test_name=html_extract::extraction_state::tests::depth_gate_matches_bounded_extraction
    fi
    cargo test -p webfold-core --locked --lib "$test_name" -- --exact --quiet
    python3 - "$control" <<'PY'
import pathlib
import sys
path, old, new = {
    # Accept a closing name without its terminator byte (`</scripts` ends a script).
    "rawtext_terminator": (
        "src/crates/webfold-core/src/html_extract/scan.rs",
        "            && (window[name.len()].is_ascii_whitespace()\n                || matches!(window[name.len()], b'/' | b'>'))\n",
        "            && true\n",
    ),
    # Pop the innermost element on any end tag, matching or not.
    "depth_gate_close": (
        "src/crates/webfold-core/src/html_extract/extraction_state.rs",
        "        if !innermost.eq_ignore_ascii_case(&src[name.0..name.1]) {\n            return;\n        }\n",
        "",
    ),
}[sys.argv[1]]
path = pathlib.Path(path)
source = path.read_text()
assert source.count(old) == 1, "mutation target must be unique"
path.write_text(source.replace(old, new))
PY
    assertion_red cargo test -p webfold-core --locked --lib "$test_name" -- --exact
    echo "  [OK] $control mutant detected by assertion (RED)."
    cp "${SCAN_BAK}" "${SCAN_FILE}"
    cp "${STATE_BAK}" "${STATE_FILE}"
    cargo test -p webfold-core --locked --lib "$test_name" -- --exact --quiet
    echo "  [OK] $control baseline restored (GREEN)."
done
rm -f "${SCAN_BAK}" "${STATE_BAK}"

# Parser formatting contracts: each mutant must compile and fail its named assertion.
cp "${CONTENT_FILE}" "${CONTENT_BAK}"
for control in blockquote language empty_attrs; do
    if [[ "$control" == blockquote ]]; then
        test_name=standard_conversions::test_blockquote_nested_blocks
    elif [[ "$control" == language ]]; then
        test_name=standard_conversions::test_pre_code_language_classes
    else
        test_name=standard_conversions::test_paragraphs_single_and_multiple
    fi
    cargo test --locked --test firecrawl_compat "$test_name" -- --exact
    python3 - "$control" <<'PY'
import pathlib
import sys
path = pathlib.Path("src/crates/webfold-core/src/html_extract/content.rs")
source = path.read_text()
old, new = {
    "blockquote": ("w.blockquote_depth += 1;", "w.blockquote_depth += 0;"),
    "language": ("w.cur.insert_str(3, lang);", "let _ = lang;"),
    "empty_attrs": ("if attrs.is_empty() {\n        return false;", "if attrs.is_empty() {\n        return true;"),
}[sys.argv[1]]
assert source.count(old) == 1, "mutation target must be unique"
path.write_text(source.replace(old, new))
PY
    log=$(mktemp)
    control_status=0
    cargo test --locked --test firecrawl_compat "$test_name" -- --exact >"$log" 2>&1 || control_status=$?
    if [[ "$control_status" -ne 101 ]] || ! grep -F "test $test_name ... FAILED" "$log" || ! grep -F 'assertion' "$log"; then
        cat "$log"
        rm -f "$log"
        echo "FAIL: $control mutation did not reach its assertion"
        exit 1
    fi
    rm -f "$log"
    echo "  [OK] $control mutant detected by assertion (RED)."
    cp "${CONTENT_BAK}" "${CONTENT_FILE}"
    cargo test --locked --test firecrawl_compat "$test_name" -- --exact
    echo "  [OK] $control baseline restored (GREEN)."
done
rm -f "${CONTENT_BAK}"

echo "========================================="
echo "Running source/formal mutation controls..."
# 600 s was measured too tight: the fresh proof build plus the audits passed it
# on a shared runner (Five-Pillar run 49673954454, exit 124). 1800 s is a hang
# guard, not a grade.
WEBFOLD_PROOF_CONTROL_LOGS="${CONTROL_OUT}/proof-control-logs" timeout 1800 python3 proof/controls.py
WEBFOLD_DAG_CONTROL_LOG="${CONTROL_OUT}/docs/dag-equality-mutant.log" timeout 1800 bash docs/dag/proof/controls.sh
echo "========================================="

python3 tools/webfold/review_bundle.py --self-test
python3 tools/webfold/check_evidence.py --controls

python3 tools/webfold/parser_controls.py --receipt "${CONTROL_OUT}/parser-controls.json"
python3 tools/webfold/check_dataset.py --controls

python3 tools/webfold/net_policy_controls.py
python3 tools/webfold/fetch_transport_controls.py
python3 tools/webfold/mcp_controls.py
python3 tools/webfold/runtime_parser_controls.py
python3 tools/webfold/cli_controls.py
python3 tools/webfold/bench_controls.py
python3 tools/webfold/a11y_controls.py
python3 tools/webfold/verify_perf_units.py --controls
python3 tools/corpus_review/capture.py --self-test
python3 tools/corpus_review/check_review.py --controls
python3 tools/corpus_review/table_controls.py

python3 tools/webfold/empty_forms_controls.py --receipt "${CONTROL_OUT}/aggregate-forms-controls.json"
python3 tools/webfold/repaired_controls.py --receipt "${CONTROL_OUT}/aggregate-controls.json"
python3 tools/webfold/acquisition_controls.py --receipt "${CONTROL_OUT}/acquisition-controls.json"
python3 tools/webfold/check_repair_ledger.py --controls
python3 tools/corpus_review/replay_repairs.py --verify benchmarks/review/repairs/pr6-merge-ready/replay/manifest.json --controls
python3 tools/corpus_review/check_repair_provenance.py --provenance benchmarks/review/repairs/pr6-merge-ready/provenance.json --controls
python3 tools/corpus_review/check_empty_cases.py --current benchmarks/review/repairs/pr6-merge-ready/replay/manifest.json --controls

python3 tools/corpus_review/adapter_policy_controls.py --receipt "${CONTROL_OUT}/aggregate-adapter-controls.json"

python3 tools/corpus_review/check_recovery_cases.py --contracts benchmarks/review/repairs/recovery-native-trace/contracts.json --results benchmarks/review/repairs/recovery-native-trace/cumulative-native-final/results.json --controls

# Actual Chromium, direct transport and rendered CLI compiling faults.
python3 tools/webfold/browser_controls.py --receipt "${CONTROL_OUT}/browser-controls.json"
python3 tools/webfold/native_response_controls.py --receipt "${CONTROL_OUT}/native-response-controls.json"
python3 tools/webfold/rendered_cli_controls.py --receipt-dir "${CONTROL_OUT}/rendered-cli"
WEBFOLD_NATIVE_TRACE_CONTROL_OUT="${CONTROL_OUT}/native-trace" python3 tools/webfold/native_trace_controls.py

# Retain main's scanner sink and development-search mutation suites alongside
# the PR's expanded parser, runtime, corpus, formal, and acquisition controls.
"${ROOT_DIR}/tools/webfold/w1_sink_controls.sh"
"${ROOT_DIR}/tools/webfold/dev_search_bench_mutants.sh"
echo "PASS: all implemented negative controls completed and clean sources restored."
