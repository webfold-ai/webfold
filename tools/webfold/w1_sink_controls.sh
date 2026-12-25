#!/usr/bin/env bash
set -euo pipefail

# tools/webfold/w1_sink_controls.sh: Negative mutation control suite for the W1 sink module
# (docs/REFINERY-PARITY-AND-MIGRATION.md wave W1). Protocol per mutant, per AGENTS.md Pillar 4:
# BASELINE GREEN -> MUTANT RED -> RESTORE GREEN.

ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
cd "${ROOT_DIR}"

cleanup() {
    for f in src/sink/jsonl.rs src/sink/parquet.rs src/sink/iceberg.rs; do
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

echo "=== W1 Sink Module — Negative Mutation Control Suite ==="

# ─────────────────────────────────────────────────────────────────────────────
# MUTATION CONTROL 1: JsonlSink drops the trailing newline
# ─────────────────────────────────────────────────────────────────────────────
echo "--> Testing Control 1: JsonlSink trailing-newline separator"

TARGET="src/sink/jsonl.rs"
cp "${TARGET}" "${TARGET}.control_bak"

cargo test --all-features --lib sink::jsonl::tests::writes_100_records_and_round_trips_content --quiet

python3 -c '
with open("src/sink/jsonl.rs", "r") as f:
    content = f.read()
target = "line.push(b\x27\\n\x27);"
mutated = content.replace(target, "// mutated: newline dropped")
if mutated == content:
    raise RuntimeError("Mutation 1 pattern match failed")
with open("src/sink/jsonl.rs", "w") as f:
    f.write(mutated)
'

assertion_red sink::jsonl::tests::writes_100_records_and_round_trips_content cargo test --locked --all-features --lib sink::jsonl::tests::writes_100_records_and_round_trips_content -- --exact
echo "  [OK] Mutant 1 correctly detected (RED)."

cp "${TARGET}.control_bak" "${TARGET}"
cargo test --all-features --lib sink::jsonl::tests::writes_100_records_and_round_trips_content --quiet
echo "  [OK] Baseline restored (GREEN)."
rm -f "${TARGET}.control_bak"

# ─────────────────────────────────────────────────────────────────────────────
# MUTATION CONTROL 2: ParquetSink writes the wrong schema
# ─────────────────────────────────────────────────────────────────────────────
echo "--> Testing Control 2: ParquetSink 3-column raw-landing schema"

TARGET="src/sink/parquet.rs"
cp "${TARGET}" "${TARGET}.control_bak"

cargo test --all-features --lib sink::parquet::tests::writes_100_records_and_round_trips_schema_and_content --quiet

python3 -c '
with open("src/sink/parquet.rs", "r") as f:
    content = f.read()
target = "required binary extracted_at (UTF8)"
mutated = content.replace(target, "required binary captured_at (UTF8)")
if mutated == content:
    raise RuntimeError("Mutation 2 pattern match failed")
with open("src/sink/parquet.rs", "w") as f:
    f.write(mutated)
'

assertion_red sink::parquet::tests::writes_100_records_and_round_trips_schema_and_content cargo test --locked --all-features --lib sink::parquet::tests::writes_100_records_and_round_trips_schema_and_content -- --exact
echo "  [OK] Mutant 2 correctly detected (RED)."

cp "${TARGET}.control_bak" "${TARGET}"
cargo test --all-features --lib sink::parquet::tests::writes_100_records_and_round_trips_schema_and_content --quiet
echo "  [OK] Baseline restored (GREEN)."
rm -f "${TARGET}.control_bak"

# ─────────────────────────────────────────────────────────────────────────────
# MUTATION CONTROL 3: IcebergSinkConfig accepts an empty catalog_uri
# ─────────────────────────────────────────────────────────────────────────────
echo "--> Testing Control 3: IcebergSinkConfig empty catalog_uri rejection"

TARGET="src/sink/iceberg.rs"
cp "${TARGET}" "${TARGET}.control_bak"

cargo test --all-features --lib sink::iceberg::tests::flush_rejects_empty_catalog_uri_before_connecting --quiet

python3 -c '
with open("src/sink/iceberg.rs", "r") as f:
    content = f.read()
target = "if cfg.catalog_uri.is_empty() {"
mutated = content.replace(target, "if false {")
if mutated == content:
    raise RuntimeError("Mutation 3 pattern match failed")
with open("src/sink/iceberg.rs", "w") as f:
    f.write(mutated)
'

# Bounded: the mutant falls through to a real (fast-failing, no-network) catalog-builder call.
assertion_red sink::iceberg::tests::flush_rejects_empty_catalog_uri_before_connecting timeout 30 cargo test --locked --all-features --lib sink::iceberg::tests::flush_rejects_empty_catalog_uri_before_connecting -- --exact
echo "  [OK] Mutant 3 correctly detected (RED)."

cp "${TARGET}.control_bak" "${TARGET}"
cargo test --all-features --lib sink::iceberg::tests::flush_rejects_empty_catalog_uri_before_connecting --quiet
echo "  [OK] Baseline restored (GREEN)."
rm -f "${TARGET}.control_bak"

echo "========================================="
echo "ALL W1 SINK MUTATION CONTROLS PASSED."
echo "========================================="
