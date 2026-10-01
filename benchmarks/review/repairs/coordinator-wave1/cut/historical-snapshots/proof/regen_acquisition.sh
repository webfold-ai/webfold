#!/usr/bin/env bash
set -euo pipefail
PROOF_DIR="$(cd -- "$(dirname -- "$0")" && pwd)"
cd "$PROOF_DIR/.."
CHARON="${WEBFOLD_CHARON:-/home/socol/Workspace/aeneas/charon/bin/charon}"
AENEAS="${WEBFOLD_AENEAS:-/home/socol/Workspace/aeneas/bin/aeneas}"
MODE="${1:-write}"
if [[ "$MODE" != write && "$MODE" != --check ]]; then
    echo "usage: proof/regen_acquisition.sh [--check]" >&2
    exit 2
fi
TMP=$(mktemp -d)
trap 'rm -rf "$TMP"' EXIT
"$CHARON" rustc --sysroot default --preset aeneas \
    --dest-file "$TMP/webfold_acquisition.llbc" \
    --start-from crate::core::action_eligible \
    --start-from crate::core::reserve_action \
    -- --crate-type lib --crate-name webfold_acquisition --edition=2021 \
    "$PROOF_DIR/extract_acquisition.rs"
"$AENEAS" -backend lean -namespace webfold_acquisition -dest "$TMP" \
    -warnings-as-errors -no-progress-bar "$TMP/webfold_acquisition.llbc"
python3 - "$TMP/WebfoldAcquisition.lean" <<'PY'
import pathlib
import re
import sys

path = pathlib.Path(sys.argv[1])
raw = path.read_text()
assert raw.count('public import Aeneas') == 1, 'Unexpected Aeneas import surface'
assert raw.count('open Aeneas Aeneas.Std Result ControlFlow Error') == 1, 'Unexpected Aeneas support surface'
match = re.search(r'^namespace webfold_acquisition\n(.*?)^end webfold_acquisition\s*$', raw, re.M | re.S)
assert match, 'Expected webfold_acquisition namespace'
body = match.group(1)
assert body.count('def core.action_eligible') == 1 and body.count('def core.reserve_action') == 1, 'Kernel surface changed; review required'
code = re.sub(r'/--.*?-/', '', body, flags=re.S)
code = re.sub(r'\n{3,}', '\n\n', code)
expected = re.compile(r'''\s*def core\.action_eligible
  \(remaining : Std\.U32\) \(authorized : Bool\) : Result Bool := do
  if remaining > \d+#u32
  then ok authorized
  else ok false

def core\.reserve_action
  \(remaining : Std\.U32\) \(authorized : Bool\) : Result Std\.U32 := do
  let b ← core\.action_eligible remaining authorized
  if b
  then remaining - \d+#u32
  else ok remaining\s*''', re.S)
assert expected.fullmatch(code), 'Unsupported acquisition syntax/effect; review required'
assert not re.search(r'\b(sorry|axiom|opaque|unsafe|partial_fixpoint|noncomputable)\b', body), 'Unsupported extraction'
adapted = raw.replace('public import Aeneas', 'public import Constructive').replace(
    'open Aeneas Aeneas.Std Result ControlFlow Error', 'open WebfoldModel WebfoldModel.Std Result Error')
adapted = '\n'.join(line for line in adapted.split('\n') if not line.startswith('set_option linter.'))
assert adapted.split('namespace webfold_acquisition\n', 1)[1].split('\nend webfold_acquisition', 1)[0] + '\n' == body, 'Adapter changed generated function bodies'
assert re.search(r'^namespace webfold_acquisition\n', adapted, re.M)
assert re.search(r'^end webfold_acquisition\s*$', adapted, re.M)
path.write_text(adapted)
PY
if [[ "$MODE" == --check ]]; then
    diff -u "$PROOF_DIR/AcquisitionMath.lean" "$TMP/WebfoldAcquisition.lean"
    echo "PASS: fresh acquisition Charon/Aeneas extraction matches the constructive model."
else
    cp "$TMP/WebfoldAcquisition.lean" "$PROOF_DIR/AcquisitionMath.lean"
fi
