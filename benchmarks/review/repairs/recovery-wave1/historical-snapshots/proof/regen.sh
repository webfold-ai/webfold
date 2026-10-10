#!/usr/bin/env bash
set -euo pipefail
PROOF_DIR="$(cd -- "$(dirname -- "$0")" && pwd)"
cd "$PROOF_DIR/.."
CHARON="${WEBFOLD_CHARON:-/home/socol/Workspace/aeneas/charon/bin/charon}"
AENEAS="${WEBFOLD_AENEAS:-/home/socol/Workspace/aeneas/bin/aeneas}"
MODE="${1:-write}"
if [[ "$MODE" != write && "$MODE" != --check ]]; then
    echo "usage: proof/regen.sh [--check]" >&2
    exit 2
fi
TMP=$(mktemp -d)
trap 'rm -rf "$TMP"' EXIT
"$CHARON" rustc --sysroot default --preset aeneas \
    --dest-file "$TMP/webfold_math.llbc" \
    --start-from crate::template_freq_add --start-from crate::is_chrome \
    --start-from crate::keep_content --start-from crate::is_drop_tag \
    --start-from crate::to_lowercase_ascii --start-from crate::is_safe_public_ipv4 \
    --start-from crate::mix2_guard_active --start-from crate::retry_step \
    --start-from crate::must_escalate --start-from crate::aria_hidden_suppressed \
    -- --crate-type lib --crate-name webfold_math "$PROOF_DIR/extract_algebra.rs"
"$AENEAS" -backend lean -dest "$TMP" -warnings-as-errors -no-progress-bar "$TMP/webfold_math.llbc"
python3 - "$TMP/WebfoldMath.lean" <<'PY'
import pathlib
import re
import sys
path = pathlib.Path(sys.argv[1])
raw = path.read_text()
# The constructive adapter changes only the support prologue. Rust-translated
# bodies remain byte-for-byte Aeneas output; unsupported effects fail to compile.
assert raw.count('public import Aeneas') == 1
assert raw.count('open Aeneas Aeneas.Std Result ControlFlow Error') == 1
body = raw.split('namespace webfold_math\n', 1)[1]
expected = set('template_freq_add is_chrome keep_content is_drop_tag to_lowercase_ascii is_safe_public_ipv4 mix2_guard_active retry_step must_escalate aria_hidden_suppressed'.split())
assert set(re.findall(r'^def (\w+)', body, re.M)) == expected, 'Kernel surface changed; review required'
assert not re.search(r'\b(sorry|axiom|opaque|unsafe|partial_fixpoint|noncomputable)\b|Result\.div', body), 'Unsupported extraction'
adapted = raw.replace('public import Aeneas', 'public import Constructive').replace(
    'open Aeneas Aeneas.Std Result ControlFlow Error', 'open WebfoldModel WebfoldModel.Std Result Error')
adapted = '\n'.join(line for line in adapted.split('\n') if not line.startswith('set_option linter.'))
assert adapted.split('namespace webfold_math\n', 1)[1] == body
path.write_text(adapted)
PY
if [[ "$MODE" == --check ]]; then
    diff -u "$PROOF_DIR/WebfoldMath.lean" "$TMP/WebfoldMath.lean"
    echo "PASS: fresh Charon/Aeneas extraction matches the constructive model."
else
    cp "$TMP/WebfoldMath.lean" "$PROOF_DIR/WebfoldMath.lean"
fi
