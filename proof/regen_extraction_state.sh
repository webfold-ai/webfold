#!/usr/bin/env bash
# Regenerate and check the extracted scalar frame-edge decision.
#
# Admitted root: `crate::frames::decide_edge_bounds` in `src/crates/webfold-core/src/acquisition/frames.rs`,
# the pure depth/loop bound decision the frame-edge guard calls. Same A2 shape as
# `regen_acquisition.sh`: the same pinned Charon/Aeneas invocation, the same
# deterministic import adapter (Aeneas prelude -> `Constructive`, linter options
# dropped, `@[discriminant isize]` metadata dropped), fail-by-name pins on the whole
# admitted surface, and a `--check` mode that regenerates into a temporary directory.
#
# Two differences from A2, both forced by this slice's file budget:
#
#   * there is no committed `*Math.lean` for this root yet — registering one means
#     adding it to the `roots` list in `proof/lakefile.lean` and committing it,
#     neither of which is in this task's three files. So `--check` pins the
#     generated body by assertion (the same coverage check A2 runs) and then
#     type-checks that body, with its axiom cone, against `proof/Constructive.lean`
#     through `lake env lean`. What is not yet established is any theorem about the
#     body: the refinement statements live in the next slice.
#   * `write` prints the adapted file to stdout instead of copying it into
#     `proof/`, for the same reason: there is no admitted destination to write to.
#
# The carrier bound this root exists to satisfy: `Constructive.lean` is scalar-only
# (words, `Result`, `Error`), so the admitted body must carry no `String`, `Vec`,
# map, set, slice or loop. That is asserted here by name, not by convention.
set -euo pipefail
PROOF_DIR="$(cd -- "$(dirname -- "$0")" && pwd)"
cd "$PROOF_DIR/.."
CHARON="${WEBFOLD_CHARON:-/home/socol/Workspace/aeneas/charon/bin/charon}"
AENEAS="${WEBFOLD_AENEAS:-/home/socol/Workspace/aeneas/bin/aeneas}"
MODE="${1:---check}"
if [[ "$MODE" != write && "$MODE" != --check ]]; then
    echo "usage: proof/regen_extraction_state.sh [--check]" >&2
    exit 2
fi
TMP=$(mktemp -d)
trap 'rm -rf "$TMP"' EXIT

"$CHARON" rustc --sysroot default --preset aeneas \
    --dest-file "$TMP/webfold_extraction_state.llbc" \
    --start-from crate::frames::decide_edge_bounds \
    -- --crate-type lib --crate-name webfold_extraction_state --edition=2021 \
    "$PROOF_DIR/extract_acquisition.rs"
"$AENEAS" -backend lean -namespace webfold_extraction_state -dest "$TMP" \
    -warnings-as-errors -no-progress-bar "$TMP/webfold_extraction_state.llbc"
python3 - "$TMP/WebfoldExtractionState.lean" "$PROOF_DIR/../src/crates/webfold-core/src/acquisition/frames.rs" "$MODE" <<'PY'
import pathlib
import re
import sys

path = pathlib.Path(sys.argv[1])
source = pathlib.Path(sys.argv[2]).read_text()
mode = sys.argv[3]

raw = path.read_text()
assert raw.count('public import Aeneas') == 1, 'Unexpected Aeneas import surface'
assert raw.count('open Aeneas Aeneas.Std Result ControlFlow Error') == 1, 'Unexpected Aeneas support surface'
match = re.search(r'^namespace webfold_extraction_state\n(.*?)^end webfold_extraction_state\s*$', raw, re.M | re.S)
assert match, 'Expected webfold_extraction_state namespace'
body = match.group(1)
assert body.count('@[discriminant isize]') == 1, 'Unexpected enum discriminant metadata'
# Aeneas emits this annotation as support for Rust numeric discriminant reads.
# This admitted root uses only named variants, so strip exactly the metadata line;
# numeric representation, reads and casts remain outside the model.
body = body.replace('@[discriminant isize]\n', '')
assert 'discriminant' not in body, 'Unsupported numeric discriminant use'
code = re.sub(r'/--.*?-/', '', body, flags=re.S)
code = re.sub(r'\n{3,}', '\n\n', code)

# The real source, not a model: the extracted root's recorded span is the production
# function's own span in `src/crates/webfold-core/src/acquisition/frames.rs`. Both sides are read from the
# tree, so an insertion above the function moves them together and a body extracted
# from anywhere else fails here by name. Charon records an item's span as beginning
# on its declaration line or the line after it (measured: both hold for this file),
# so the start is checked against those two lines and the end against the closing
# brace, which is that function's alone.
lines = source.split('\n')
starts = [i for i, line in enumerate(lines) if line.startswith('pub fn decide_edge_bounds(')]
assert len(starts) == 1, 'src/crates/webfold-core/src/acquisition/frames.rs no longer declares exactly one decide_edge_bounds'
start = starts[0]
closes = [i for i in range(start + 1, len(lines)) if lines[i].rstrip() == '}']
assert closes, 'decide_edge_bounds in src/crates/webfold-core/src/acquisition/frames.rs has no closing brace at column 0'
recorded = re.findall(
    r"Source: 'proof/\.\./src/crates/webfold-core/src/acquisition/frames\.rs', lines (\d+):(\d+)-(\d+):(\d+)",
    raw,
)
assert len(recorded) == 2, (
    f'Expected spans for the frames.rs enum and function, found {len(recorded)}'
)
lo_line, _, hi_line, hi_col = (int(n) for n in recorded[1])
assert lo_line in (start, start + 1) and hi_line == closes[0] + 1 and hi_col == 1, (
    f'Extracted body is not src/crates/webfold-core/src/acquisition/frames.rs decide_edge_bounds '
    f'(measured lines {lo_line}:{start}-{hi_line}:{hi_col}, function is '
    f'{start + 1}-{closes[0] + 1}); the admitted root must be the executing '
    f'function itself'
)

inductives = re.findall(r'^inductive frames\.(\w+) where$', code, re.M)
definitions = re.findall(r'^def (\w+(?:\.\w+)*)\b', code, re.M)
assert inductives == ['EdgeBound'], 'Enum surface changed; review required'
assert definitions == ['frames.decide_edge_bounds'], 'Kernel surface changed; review required'
constructors = re.findall(r'^\| (\w+) : frames\.(\w+)$', code, re.M)
assert constructors == [
    ('Admissible', 'EdgeBound'), ('DepthExceeded', 'EdgeBound'), ('Loop', 'EdgeBound'),
], 'Enum constructors/order changed; review required'

# Each admitted bound is named on its own so a mutated Rust source reports which
# bound moved, before the whole-body pin below rejects the change outright.
assert re.search(r'\bif depth > max_depth\b', code), 'Admitted depth inequality changed (depth > max_depth); review required'
assert re.search(r'then ok frames\.EdgeBound\.DepthExceeded', code), 'Admitted depth refusal constructor changed; review required'
assert re.search(r'else\n\s+if own_parent\n\s+then ok frames\.EdgeBound\.Loop\n\s+else', code), 'Admitted forbidden-edge test changed (own_parent must refuse before repeated); review required'
assert re.search(r'else\n\s+if repeated\n\s+then ok frames\.EdgeBound\.Loop\n\s+else ok frames\.EdgeBound\.Admissible', code), 'Admitted forbidden-edge test changed (repeated must refuse before acceptance); review required'
assert re.search(r'else ok frames\.EdgeBound\.Admissible', code), 'Admitted acceptance constructor changed; review required'
assert code.index('if depth > max_depth') < code.index('if own_parent'), (
    'Admitted bound order changed: the depth bound is read before the loop bound'
)

# The carrier is scalar and loop-free, so the admitted body may not mention any
# collection, string, reference or loop. This is asserted, not assumed.
for forbidden, what in [
    (r'\bString\b|\bstr\b', 'string'),
    (r'\bVec\b|\bBTreeSet\b|\bBTreeMap\b|\bHashSet\b|\bHashMap\b|\bList\b|\bArray\b|\bSlice\b', 'collection'),
    (r'(?<![\w.])(for|while|loop)(?![\w])', 'loop'),
    (r'(?<![\w.])(and|or|&&|\|\|)(?![\w])', 'short-circuit operator'),
    (r'&(?!\[)|\*\s', 'reference or raw pointer'),
    (r'\bfn\b|extern|unsafe', 'nested function or FFI'),
]:
    assert not re.search(forbidden, code), f'Unsupported {what} in the admitted scalar body; review required'

assert not re.search(r'\b(sorry|axiom|opaque|unsafe|partial_fixpoint|noncomputable|repr|cast)\b', body, re.I), 'Unsupported extraction'

decision = re.search(r'''\bdef frames\.decide_edge_bounds
  \(depth : Std\.U64\) \(max_depth : Std\.U64\) \(own_parent : Bool\) \(repeated : Bool\)
  :
  Result frames\.EdgeBound
  := do
  if depth > max_depth
  then ok frames\.EdgeBound\.DepthExceeded
  else
    if own_parent
    then ok frames\.EdgeBound\.Loop
    else
      if repeated
      then ok frames\.EdgeBound\.Loop
      else ok frames\.EdgeBound\.Admissible''', code, re.S)
assert decision, 'Scalar frame-edge decision body changed; review required'
# Account for every token in the admitted declaration bodies. The recognizers
# above establish their shapes; this residual check rejects extra expressions,
# declarations, effects and unrecognized syntax.
coverage_patterns = [
    r'inductive frames\.EdgeBound where\s*\| Admissible : frames\.EdgeBound\s*\| DepthExceeded : frames\.EdgeBound\s*\| Loop : frames\.EdgeBound',
    decision.re.pattern,
]
covered = list(code)
for pattern in coverage_patterns:
    matches = list(re.finditer(pattern, code, re.S))
    assert len(matches) == 1, 'Expected exactly one complete admitted declaration span'
    for index in range(matches[0].start(), matches[0].end()):
        covered[index] = ' '
assert not ''.join(covered).strip(), 'Unsupported or unaccounted generated body text'

adapted = raw.replace('public import Aeneas', 'public import Constructive').replace(
    'open Aeneas Aeneas.Std Result ControlFlow Error', 'open WebfoldModel WebfoldModel.Std Result Error')
adapted = '\n'.join(line for line in adapted.split('\n') if not line.startswith('set_option linter.'))
adapted = adapted.replace('@[discriminant isize]\n', '')
assert adapted.split('namespace webfold_extraction_state\n', 1)[1].split('\nend webfold_extraction_state', 1)[0] + '\n' == body, 'Adapter changed generated bodies beyond discriminant metadata'
assert re.search(r'^namespace webfold_extraction_state\n', adapted, re.M)
assert re.search(r'^end webfold_extraction_state\s*$', adapted, re.M)

if mode == 'write':
    sys.stdout.write(adapted)
    sys.exit(0)

# Type-check the admitted body against `Constructive.lean` and close its axiom
# cone here, where the extracted body is not yet a committed module of the package.
audit = '''
open Lean Elab Command

run_cmd do
  let env ← getEnv
  let required := #[
    `webfold_extraction_state.frames.decide_edge_bounds,
    `webfold_extraction_state.frames.EdgeBound.Admissible,
    `webfold_extraction_state.frames.EdgeBound.DepthExceeded,
    `webfold_extraction_state.frames.EdgeBound.Loop
  ]
  for name in required do
    unless env.contains name do throwError "EXTRACTION STATE AUDIT FAILED: missing {name}"
    let axioms ← collectAxioms name
    unless axioms.isEmpty do throwError "EXTRACTION STATE AXIOM AUDIT FAILED: {name}: {axioms}"
  logInfo m!"EXTRACTION STATE AXIOM AUDIT PASS: {required.size} admitted declarations; empty transitive axiom sets (including sorryAx)."
'''
path.write_text(adapted + audit)
PY

if [[ "$MODE" == --check ]]; then
    (cd "$PROOF_DIR" && lake build Constructive)
    (cd "$PROOF_DIR" && lake env lean "$TMP/WebfoldExtractionState.lean")
    echo "PASS: extracted scalar frame-edge decision matches the admitted surface and closes its axiom cone."
fi