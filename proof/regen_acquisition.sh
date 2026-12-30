#!/usr/bin/env bash
set -euo pipefail
PROOF_DIR="$(cd -- "$(dirname -- "$0")" && pwd)"
cd "$PROOF_DIR/.."
CHARON="${WEBFOLD_CHARON:-charon}"
AENEAS="${WEBFOLD_AENEAS:-aeneas}"
source "$PROOF_DIR/lean-header.sh"
MODE="${1:-write}"
if [[ "$MODE" != write && "$MODE" != --check ]]; then
    echo "usage: proof/regen_acquisition.sh [--check]" >&2
    exit 2
fi
TMP=$(mktemp -d)
trap 'rm -rf "$TMP"' EXIT

# The harness declares `crate::html_extract` as a stand-in for a production file
# that cannot be hosted from `proof/` (see the boundary note in
# `extract_acquisition.rs`). Fail by name when the two copies diverge, so the
# stand-in cannot drift into an unchecked model.
python3 - "$PROOF_DIR/../src/crates/webfold-core/src/html_extract.rs" "$PROOF_DIR/extract_acquisition.rs" <<'PY'
import pathlib
import re
import sys

production = pathlib.Path(sys.argv[1]).read_text()
harness = pathlib.Path(sys.argv[2]).read_text()
pattern = re.compile(
    r'/// Controls extraction of ordinary text.*?^[ \t]*pub struct ExtractionOptions \{.*?^[ \t]*\}\n',
    re.S | re.M,
)
match = pattern.search(production)
assert match, 'src/crates/webfold-core/src/html_extract.rs no longer declares the extraction policy types'
policy = match.group(0)
assert policy.count('pub enum') == 2 and policy.count('pub struct') == 1, (
    'Unexpected production extraction-policy surface; review required'
)
assert len(pattern.findall(harness)) == 1, (
    'Harness must carry exactly one extraction-policy stand-in block; review required'
)
mirrors = pattern.findall(harness)
# The stand-in sits inside `mod html_extract`, so its indentation is the
# harness's; the declarations themselves must be identical item for item.
flat = lambda text: [line.strip() for line in text.splitlines() if line.strip()]
assert flat(mirrors[0]) == flat(policy), (
    'Harness extraction-policy stand-in drifted from src/crates/webfold-core/src/html_extract.rs; review required'
)
PY

"$CHARON" rustc --sysroot default --preset aeneas \
    --dest-file "$TMP/webfold_acquisition.llbc" \
    --start-from crate::core::action_eligible \
    --start-from crate::core::reserve_action \
    --start-from crate::coordinator::select_strategy \
    -- --crate-type lib --crate-name webfold_acquisition --edition=2021 \
    "$PROOF_DIR/extract_acquisition.rs"
"$AENEAS" -backend lean -namespace webfold_acquisition -dest "$TMP" \
    -warnings-as-errors -no-progress-bar "$TMP/webfold_acquisition.llbc"
lean_module_header "$TMP/WebfoldAcquisition.lean"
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
assert body.count('@[discriminant isize]') == 3, 'Unexpected enum discriminant metadata'
# Aeneas emits this annotation as support for Rust numeric discriminant reads.
# This admitted slice uses only named variants, so strip exactly the metadata
# lines; numeric representation, reads and casts remain outside the model.
body = body.replace('@[discriminant isize]\n', '')
assert 'discriminant' not in body, 'Unsupported numeric discriminant use'
code = re.sub(r'/--.*?-/', '', body, flags=re.S)
code = re.sub(r'\n{3,}', '\n\n', code)
inductives = re.findall(r'^inductive coordinator\.(\w+) where$', code, re.M)
definitions = re.findall(r'^def (\w+(?:\.\w+)*)\b', code, re.M)
assert inductives == ['ResponseKind', 'RuntimeCapability', 'Strategy'], 'Enum surface changed; review required'
assert len(definitions) == 3 and set(definitions) == {
    'core.action_eligible', 'core.reserve_action', 'coordinator.select_strategy'
}, 'Kernel surface changed; review required'
constructors = re.findall(r'^\| (\w+) : coordinator\.(\w+)$', code, re.M)
assert constructors == [
    ('Clean', 'ResponseKind'), ('Blocked', 'ResponseKind'), ('Empty', 'ResponseKind'),
    ('DomNavigation', 'RuntimeCapability'), ('ConversionOnly', 'RuntimeCapability'),
    ('ReturnMarkdown', 'Strategy'), ('DomNavigation', 'Strategy'),
    ('OpenApiThenDomNavigation', 'Strategy'), ('RefuseBlocked', 'Strategy'),
    ('PreserveEmpty', 'Strategy'),
], 'Enum constructors/order changed; review required'
assert re.search(r'''\bdef core\.action_eligible
  \(remaining : Std\.U32\) \(authorized : Bool\) : Result Bool := do
  if remaining > \d+#u32
  then ok authorized
  else ok false''', code, re.S), 'Eligibility kernel changed; review required'
assert re.search(r'''\bdef core\.reserve_action
  \(remaining : Std\.U32\) \(authorized : Bool\) : Result Std\.U32 := do
  let b ← core\.action_eligible remaining authorized
  if b
  then remaining - \d+#u32
  else ok remaining''', code, re.S), 'Reservation kernel changed; review required'
selector = re.search(r'''def coordinator\.select_strategy
  \(kind : coordinator\.ResponseKind\)
  \(capability : coordinator\.RuntimeCapability\) :
  Result coordinator\.Strategy
  := do
  match kind with
  \| coordinator\.ResponseKind\.Clean =>
    match capability with
    \| coordinator\.RuntimeCapability\.DomNavigation =>
      ok coordinator\.Strategy\.(\w+)
    \| coordinator\.RuntimeCapability\.ConversionOnly =>
      ok coordinator\.Strategy\.(\w+)
  \| coordinator\.ResponseKind\.Blocked =>
    match capability with
    \| coordinator\.RuntimeCapability\.DomNavigation =>
      ok coordinator\.Strategy\.(\w+)
    \| coordinator\.RuntimeCapability\.ConversionOnly =>
      ok coordinator\.Strategy\.(\w+)
  \| coordinator\.ResponseKind\.Empty =>
    match capability with
    \| coordinator\.RuntimeCapability\.DomNavigation =>
      ok coordinator\.Strategy\.(\w+)
    \| coordinator\.RuntimeCapability\.ConversionOnly =>
      ok coordinator\.Strategy\.(\w+)''', code)
assert selector, 'Unsupported selector syntax/effect; review required'
assert all(name in {'ReturnMarkdown', 'DomNavigation', 'OpenApiThenDomNavigation', 'RefuseBlocked', 'PreserveEmpty'}
           for name in selector.groups()), 'Selector returned an undeclared strategy'
assert not re.search(r'\b(sorry|axiom|opaque|unsafe|partial_fixpoint|noncomputable|repr|cast)\b', body, re.I), 'Unsupported extraction'
# Account for every token in the admitted declaration bodies. The individual
# recognizers above establish their shapes; this residual check rejects extra
# expressions, declarations, effects, attributes, and unrecognized syntax.
coverage_patterns = [
    r'inductive coordinator\.ResponseKind where\s*\| Clean : coordinator\.ResponseKind\s*\| Blocked : coordinator\.ResponseKind\s*\| Empty : coordinator\.ResponseKind',
    r'inductive coordinator\.RuntimeCapability where\s*\| DomNavigation : coordinator\.RuntimeCapability\s*\| ConversionOnly : coordinator\.RuntimeCapability',
    r'inductive coordinator\.Strategy where\s*\| ReturnMarkdown : coordinator\.Strategy\s*\| DomNavigation : coordinator\.Strategy\s*\| OpenApiThenDomNavigation : coordinator\.Strategy\s*\| RefuseBlocked : coordinator\.Strategy\s*\| PreserveEmpty : coordinator\.Strategy',
    selector.re.pattern,
    r'\bdef core\.action_eligible\s*\(remaining : Std\.U32\) \(authorized : Bool\) : Result Bool := do\s*if remaining > \d+#u32\s*then ok authorized\s*else ok false',
    r'\bdef core\.reserve_action\s*\(remaining : Std\.U32\) \(authorized : Bool\) : Result Std\.U32 := do\s*let b ← core\.action_eligible remaining authorized\s*if b\s*then remaining - \d+#u32\s*else ok remaining',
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
assert adapted.split('namespace webfold_acquisition\n', 1)[1].split('\nend webfold_acquisition', 1)[0] + '\n' == body, 'Adapter changed generated bodies beyond discriminant metadata'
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
