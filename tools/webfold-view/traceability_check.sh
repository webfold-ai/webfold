#!/usr/bin/env bash
# M1.5 mutation-control gate: tools/webfold-view/proof/TRACEABILITY.md's row count MUST equal
# the number of `^theorem` declarations across tools/webfold-view/proof/*.lean. A theorem
# added without a traceability row, or a row deleted while its theorem
# still exists, MUST fail this check (exit 1).
set -euo pipefail

repo_root="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
proof_dir="$repo_root/tools/webfold-view/proof"
traceability_file="$proof_dir/TRACEABILITY.md"

if [[ ! -d "$proof_dir" ]]; then
  echo "FAIL: $proof_dir not found" >&2
  exit 1
fi
if [[ ! -f "$traceability_file" ]]; then
  echo "FAIL: $traceability_file not found" >&2
  exit 1
fi

lean_files=("$proof_dir"/*.lean)
if [[ ! -e "${lean_files[0]}" ]]; then
  echo "FAIL: no tools/webfold-view/proof/*.lean files found" >&2
  exit 1
fi

theorem_count="$(grep -h -c "^theorem " "${lean_files[@]}" | awk '{sum += $1} END {print sum}')"

# Data rows: lines of the form "| `name` | ..." — excludes the header row
# ("| Theorem | ...") and the separator row ("|---|...").
row_count="$(grep -cE '^\| `[A-Za-z0-9_'"'"']+` \|' "$traceability_file" || true)"

echo "theorems in tools/webfold-view/proof/*.lean: $theorem_count"
echo "rows in $traceability_file: $row_count"

if [[ "$theorem_count" -ne "$row_count" ]]; then
  echo "FAIL: theorem count ($theorem_count) != traceability row count ($row_count)" >&2
  exit 1
fi

echo "PASS: traceability row count matches theorem count ($theorem_count)"
