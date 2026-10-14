#!/usr/bin/env bash
set -euo pipefail

ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
cd "$ROOT_DIR"
MATH="${ROOT_DIR}/webfold-dag/proof/WebfoldDAGMath.lean"
BACKUP="${MATH}.control-bak"
LOG="${WEBFOLD_DAG_CONTROL_LOG:-${ROOT_DIR}/.bench-out/webfold-dag-equality-mutant.log}"

cleanup() {
  if [[ -f "$BACKUP" ]]; then
    mv -f "$BACKUP" "$MATH"
  fi
}
trap cleanup EXIT INT TERM
mkdir -p "$(dirname "$LOG")"

if [[ -e "$BACKUP" ]]; then
  echo "Refusing to overwrite existing mutation backup: $BACKUP" >&2
  exit 1
fi
cp "$MATH" "$BACKUP"

cd webfold-dag/proof
lake build
cd "$ROOT_DIR"

python3 - "$MATH" <<'PY'
from pathlib import Path
import sys
path = Path(sys.argv[1])
source = path.read_text()
old = "| .eq => compare c2.a_channel c1.a_channel != .gt"
new = "| .eq => compare c2.a_channel c1.a_channel == .gt"
assert source.count(old) == 1, "equality comparator mutation target must be unique"
path.write_text(source.replace(old, new))
PY

mutant_status=0
(cd webfold-dag/proof && lake build) >"$LOG" 2>&1 || mutant_status=$?
if [[ "$mutant_status" -eq 0 ]] || ! grep -Fq 'Tactic `rfl` failed' "$LOG"; then
  cat "$LOG" >&2
  echo "FAIL: equality mutant was not detected by the regression example" >&2
  exit 1
fi

mv -f "$BACKUP" "$MATH"
(cd webfold-dag/proof && lake build)
echo "PASS: equality mutant failed at the regression assertion; restored baseline builds."
