#!/usr/bin/env bash
set -euo pipefail

# tools/webfold/controls.sh: Negative mutation control suite for webfold.
# Mandated by AGENTS.md §4 (Pillar 4: Falsifiable Verification Gates & Negative Mutation Controls).
# Verifies that critical security and algebraic invariants are non-vacuous and fail-closed.
# Protocol per mutant: BASELINE GREEN -> MUTANT RED -> RESTORE GREEN.

ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
cd "${ROOT_DIR}"

TARGET_FILE="src/html_extract.rs"
BACKUP_FILE="src/html_extract.rs.control_bak"
SUBSTRATE_FILE="src/substrate.rs"
SUBSTRATE_BAK="src/substrate.rs.control_bak"

cleanup() {
    if [[ -f "${BACKUP_FILE}" ]]; then
        mv -f "${BACKUP_FILE}" "${TARGET_FILE}"
        echo "[cleanup] Restored original ${TARGET_FILE}"
    fi
    if [[ -f "${SUBSTRATE_BAK}" ]]; then
        mv -f "${SUBSTRATE_BAK}" "${SUBSTRATE_FILE}"
        echo "[cleanup] Restored original ${SUBSTRATE_FILE}"
    fi
}
trap cleanup EXIT INT TERM

echo "=== Negative Mutation Control Suite ==="

# Ensure clean baseline
cp "${TARGET_FILE}" "${BACKUP_FILE}"

# ─────────────────────────────────────────────────────────────────────────────
# MUTATION CONTROL 1: DropTag Stack Containment
# ─────────────────────────────────────────────────────────────────────────────
echo "--> Testing Control 1: DropTag Stack Containment"

# Verify baseline passes
cargo test --lib html_extract::tests::mismatched_drop_close_tags_do_not_leak_subtrees --quiet

# Inject mutant: clear the stack on any closing drop tag (simulating mismatched tag leak)
python3 -c '
with open("src/html_extract.rs", "r") as f:
    content = f.read()
target = "if let Some(pos) = w.drop_stack.iter().rposition(|&t| t == drop_tag) {\n            w.drop_stack.truncate(pos);\n        }"
mutated = content.replace(target, "w.drop_stack.clear();")
if mutated == content:
    raise RuntimeError("Mutation 1 pattern match failed")
with open("src/html_extract.rs", "w") as f:
    f.write(mutated)
'

# The test MUST fail (RED)
if cargo test --lib html_extract::tests::mismatched_drop_close_tags_do_not_leak_subtrees --quiet >/dev/null 2>&1; then
    echo "FALSIFIABILITY FAILURE: Mutant 1 was NOT caught by test suite!"
    exit 1
fi
echo "  [OK] Mutant 1 correctly detected (RED)."

# Restore and verify green
cp "${BACKUP_FILE}" "${TARGET_FILE}"
cargo test --lib html_extract::tests::mismatched_drop_close_tags_do_not_leak_subtrees --quiet
echo "  [OK] Baseline restored (GREEN)."

# ─────────────────────────────────────────────────────────────────────────────
# MUTATION CONTROL 2: Dangerous Scheme Resolution Defense
# ─────────────────────────────────────────────────────────────────────────────
echo "--> Testing Control 2: Dangerous Scheme Resolution Defense"

# Verify baseline passes
cargo test --lib html_extract::tests::resolve_preserves_dangerous_and_non_http_schemes --quiet

# Inject mutant: disable javascript scheme preservation in resolve
python3 -c '
with open("src/html_extract.rs", "r") as f:
    content = f.read()
target = "trimmed.starts_with(\"javascript:\")"
mutated = content.replace(target, "false")
if mutated == content:
    raise RuntimeError("Mutation 2 pattern match failed")
with open("src/html_extract.rs", "w") as f:
    f.write(mutated)
'

# The test MUST fail (RED)
if cargo test --lib html_extract::tests::resolve_preserves_dangerous_and_non_http_schemes --quiet >/dev/null 2>&1; then
    echo "FALSIFIABILITY FAILURE: Mutant 2 was NOT caught by test suite!"
    exit 1
fi
echo "  [OK] Mutant 2 correctly detected (RED)."

# Restore and verify green
cp "${BACKUP_FILE}" "${TARGET_FILE}"
cargo test --lib html_extract::tests::resolve_preserves_dangerous_and_non_http_schemes --quiet
echo "  [OK] Baseline restored (GREEN)."

# ─────────────────────────────────────────────────────────────────────────────
# MUTATION CONTROL 3: mix2 Guarded Coordinate Fold
# ─────────────────────────────────────────────────────────────────────────────
echo "--> Testing Control 3: mix2 Guarded Coordinate Fold"

# Verify baseline passes
cargo test --test firecrawl_compat -- template_deduplication --quiet

# Inject mutant: collapse mix2 coordinate fold to constant 0
python3 -c '
with open("src/html_extract.rs", "r") as f:
    content = f.read()
target = "p ^ a.wrapping_sub(b)"
mutated = content.replace(target, "0u64")
if mutated == content:
    raise RuntimeError("Mutation 3 pattern match failed")
with open("src/html_extract.rs", "w") as f:
    f.write(mutated)
'

# The test MUST fail (RED)
if cargo test --test firecrawl_compat -- template_deduplication --quiet >/dev/null 2>&1; then
    echo "FALSIFIABILITY FAILURE: Mutant 3 was NOT caught by test suite!"
    exit 1
fi
echo "  [OK] Mutant 3 correctly detected (RED)."

# Restore and verify green
cp "${BACKUP_FILE}" "${TARGET_FILE}"
cargo test --test firecrawl_compat -- template_deduplication --quiet
echo "  [OK] Baseline restored (GREEN)."

rm -f "${BACKUP_FILE}"

# ─────────────────────────────────────────────────────────────────────────────
# MUTATION CONTROL 4: Combinator Step Termination Budget
# ─────────────────────────────────────────────────────────────────────────────
echo "--> Testing Control 4: Combinator Step Termination Budget"

cp "${SUBSTRATE_FILE}" "${SUBSTRATE_BAK}"

# Verify baseline passes
cargo test --lib substrate::tests::step_budget_prevents_infinite_reduction_loop --quiet

# Inject mutant: swallow the step budget error by returning Ok on budget exceeded
python3 -c '
with open("src/substrate.rs", "r") as f:
    content = f.read()
target = "return Err(format!(\n                    \"reduction step budget exceeded ({max_steps} steps)\"\n                ));"
mutated = content.replace(target, "return Ok(self.term_to_value(&t));")
if mutated == content:
    raise RuntimeError("Mutation 4 pattern match failed")
with open("src/substrate.rs", "w") as f:
    f.write(mutated)
'

# The test MUST fail (RED)
if cargo test --lib substrate::tests::step_budget_prevents_infinite_reduction_loop --quiet >/dev/null 2>&1; then
    cp "${SUBSTRATE_BAK}" "${SUBSTRATE_FILE}"
    rm -f "${SUBSTRATE_BAK}"
    echo "FALSIFIABILITY FAILURE: Mutant 4 was NOT caught by test suite!"
    exit 1
fi
echo "  [OK] Mutant 4 correctly detected (RED)."

# Restore and verify green
cp "${SUBSTRATE_BAK}" "${SUBSTRATE_FILE}"
rm -f "${SUBSTRATE_BAK}"
cargo test --lib substrate::tests::step_budget_prevents_infinite_reduction_loop --quiet
echo "  [OK] Baseline restored (GREEN)."

# Parser formatting contracts: each mutant must compile and fail its named assertion.
cp "${TARGET_FILE}" "${BACKUP_FILE}"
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
path = pathlib.Path("src/html_extract.rs")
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
    if cargo test --locked --test firecrawl_compat "$test_name" -- --exact >"$log" 2>&1; then
        cat "$log"
        rm -f "$log"
        echo "FALSIFIABILITY FAILURE: $control mutant survived"
        exit 1
    fi
    if ! grep -F "test $test_name ... FAILED" "$log"; then
        cat "$log"
        rm -f "$log"
        echo "FAIL: $control mutation did not reach its assertion"
        exit 1
    fi
    rm -f "$log"
    echo "  [OK] $control mutant detected by assertion (RED)."
    cp "${BACKUP_FILE}" "${TARGET_FILE}"
    cargo test --locked --test firecrawl_compat "$test_name" -- --exact
    echo "  [OK] $control baseline restored (GREEN)."
done
rm -f "${BACKUP_FILE}"

echo "========================================="
echo "Running source/formal mutation controls..."
timeout 600 python3 proof/controls.py
echo "ALL NEGATIVE MUTATION CONTROLS PASSED."
echo "========================================="
