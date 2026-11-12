#!/usr/bin/env bash
# Extract the real src/cdp/pw/bigint.rs kernels to Lean (Charon -> Aeneas) and build the proofs.
#
#   proof/bigint/regen.sh            re-extract, overwrite BigIntGen.lean, build, audit
#   proof/bigint/regen.sh --check    fail if BigIntGen.lean is stale w.r.t. the Rust, then build+audit
#   proof/bigint/regen.sh --extract-only   extract and check drift without running Lean
#   proof/bigint/regen.sh --no-audit       re-extract, overwrite, build, skip the axiom audit
#
# Environment (defaults are the layout `proof/bigint/README.md` describes):
#   AENEAS_HOME  unpacked Aeneas release (aeneas, charon, charon-driver, backends/lean)
#   LEAN_HOME    Lean 4.31.0 toolchain (bin/lean, bin/lake)
#   BIGINT_TARGET  cargo target dir for the extraction crate (default: a fresh temporary one)
#   BIGINT_LAKE_DIR  directory that holds the Lake packages (Mathlib, ...); linked as .lake
set -euo pipefail

HERE="$(cd -- "$(dirname -- "$0")" && pwd)"
ROOT="$(cd -- "$HERE/../.." && pwd)"
MODE="${1:-write}"
NO_AUDIT=0
if [ "${2:-}" = "--no-audit" ] || [ "$MODE" = "--no-audit" ]; then NO_AUDIT=1; [ "$MODE" = "--no-audit" ] && MODE=write; fi
case "$MODE" in write|--check|--extract-only) ;; *) echo "usage: $0 [--check|--extract-only|--no-audit]" >&2; exit 2;; esac

AENEAS_HOME="${AENEAS_HOME:-/home/user/proof-tools/aeneas-release}"
LEAN_HOME="${LEAN_HOME:-/home/user/proof-tools/lean-4.31.0}"
BIGINT_LAKE_DIR="${BIGINT_LAKE_DIR:-/home/user/proof-tools/bigint-lake}"
export PATH="$LEAN_HOME/bin:$PATH"
# shellcheck source=TOOLCHAIN.pins
. "$HERE/TOOLCHAIN.pins"

fail() { echo "regen: FAIL $*" >&2; exit 1; }
sha() { sha256sum "$1" | cut -d' ' -f1; }

echo "== tool identity =="
for pair in "aeneas:$AENEAS_SHA256" "charon:$CHARON_SHA256" "charon-driver:$CHARON_DRIVER_SHA256"; do
  tool="${pair%%:*}"; want="${pair##*:}"
  [ -x "$AENEAS_HOME/$tool" ] || fail "missing $AENEAS_HOME/$tool (see README: unpack the pinned Aeneas release)"
  got="$(sha "$AENEAS_HOME/$tool")"
  [ "$got" = "$want" ] || fail "$tool sha256 $got != pinned $want"
  echo "$tool $got == pinned"
done
echo "charon:  $("$AENEAS_HOME/charon" version)"
echo "aeneas:  $("$AENEAS_HOME/aeneas" -version)"
echo "rust:    $("$AENEAS_HOME/charon" toolchain-version) (pinned $CHARON_RUST_TOOLCHAIN)"
[ "$("$AENEAS_HOME/charon" toolchain-version)" = "$CHARON_RUST_TOOLCHAIN" ] || fail "charon toolchain mismatch"
echo "lean:    $(lean --version)"

echo "== source digests =="
sha256sum "$ROOT/src/cdp/pw/bigint.rs" "$ROOT/proof/extract_bigint/lib.rs" "$ROOT/proof/extract_bigint/Cargo.toml"

# The extracted kernels (Charon --start-from roots). Order is irrelevant to the output.
KERNELS="norm_shift divrem_one divrem_knuth divrem_ge norm_parts add_signed_parts mul_signed_parts divrem_signed_parts min_usize max_usize trimmed_len trim limb zeros concat limbs_range cmp_mag add_mag_raw add_mag sub_mag_raw
 sub_mag mul_row mul_school mul_small_add shift_limbs mul_mag shl_limbs shl_mag shr_limbs shr_mag
 divrem_small qhat_estimate mul_sub add_back divrem_loop divrem_mag"
ROOTS=()
for k in $KERNELS; do ROOTS+=(--start-from "crate::bigint::$k"); done

TMP="$(mktemp -d)"
BIGINT_TARGET="${BIGINT_TARGET:-$TMP/target}"
trap 'rm -rf -- "$TMP"' EXIT
echo "== charon =="
( cd "$ROOT/proof/extract_bigint" && CARGO_TARGET_DIR="$BIGINT_TARGET" \
  "$AENEAS_HOME/charon" cargo --preset aeneas --dest-file "$TMP/bigint.llbc" "${ROOTS[@]}" )
echo "== aeneas =="
"$AENEAS_HOME/aeneas" -backend lean -dest "$TMP/out" -no-progress-bar -warnings-as-errors "$TMP/bigint.llbc"
GEN="$TMP/out/Bigint.lean"
[ -f "$GEN" ] || fail "aeneas produced no Bigint.lean"
if grep -nE '^(axiom|opaque) ' "$GEN"; then fail "the extraction contains axioms/opaque declarations"; fi

if [ "$MODE" = write ]; then
  cp "$GEN" "$HERE/BigIntGen.lean"; echo "wrote $HERE/BigIntGen.lean"
else
  diff -u "$HERE/BigIntGen.lean" "$GEN" > "$TMP/drift.diff" || { head -40 "$TMP/drift.diff"; fail "BigIntGen.lean is stale: re-run proof/bigint/regen.sh"; }
  echo "BigIntGen.lean is up to date with the Rust"
fi
[ "$MODE" = --extract-only ] && exit 0

echo "== lake =="
cd "$HERE"
ln -sfn "$AENEAS_HOME/backends/lean" aeneas-backend
[ -e .lake ] || ln -s "$BIGINT_LAKE_DIR" .lake
lake build
echo "== unproved obligations (BigIntObligations.lean: must elaborate, every theorem ends in sorry) =="
lake env lean BigIntObligations.lean 2>&1 | tee "$TMP/obl.out" | grep -E "error" && fail "BigIntObligations.lean does not elaborate"
echo "unproved obligations still open: $(grep -c 'declaration uses' "$TMP/obl.out")"
if [ "$NO_AUDIT" = 1 ]; then exit 0; fi
echo "== axiom audit =="
python3 "$HERE/audit.py"
