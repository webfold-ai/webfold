#!/usr/bin/env bash
# tools/webfold/review_corpus_gate.sh: bind the 54-fixture corpus claim to this tree's sources.
#
# `benchmarks/review/corpus/final/manifest.json` records the Webfold tree it converted: revision
# 23e727347950138aa9fefd36d6fee89689990465, `git_dirty: true`, and 83 `source_hashes` that match
# neither this parser nor 35 of its `src/**` files. `check_review.py --capture` still exits 0 on it,
# so the corpus verdict binds to that archived revision unless a recapture report is required with
# `--recapture`. This script is the route that produces one and refuses the unbound form.
#
# Four steps, in this order, each a precondition of the next:
#
#   1. Materialise `bench/webfold/benchmarks/review-bundle` -- 73,746 files, 1,300,583,348 original bytes behind a
#      234 MB archive, one fsync per published file. Skipped only when a stamp pins this bundle's
#      `index.json` digest and every published file under `benchmarks/review/corpus/` still hashes
#      to its manifest row. That prefix is the whole read population of steps 3 and 4: the frozen
#      inputs, the archived `webfold.md` bytes, the manifest and the contracts all live there.
#   2. `cargo build --bin webfold --offline --locked`, so the binary is built from this tree and
#      carries its own `WEBFOLD_GIT_SHA`. Step 3 refuses a binary older than any parser source and
#      one whose baked revision is not `HEAD`, so this step is what makes step 3 earned rather than
#      inherited.
#   3. `audit_recapture.py --report`: re-convert the 54 frozen `input.html` receipts with that
#      binary and compare byte for byte with the archived `webfold` output.
#   4. `check_review.py --capture ... --recapture <report>`: score the review, bound to step 3. The
#      binding is refused before any checkpoint runs when the report drifts, binds another capture,
#      is incomplete, is ungraded, is for the wrong arm or has an unsupported schema.
#
# Callers: `tools/webfold/check.sh` and the `corpus-recapture` job in `.gitlab-ci.yml`. Both pass no
# arguments; `WEBFOLD_REVIEW_GATE_OUT` overrides the report directory (default `target/review-gate`,
# which is where the CI job collects it from).

set -euo pipefail

ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
cd "${ROOT_DIR}"

BUNDLE="bench/webfold/benchmarks/review-bundle"
CAPTURE="benchmarks/review/corpus/final/manifest.json"
CONTRACTS="benchmarks/review/corpus/contracts-v2.json"
CORPUS_PREFIX="benchmarks/review/corpus/"
STAMP="target/review-bundle.stamp"
OUT_DIR="${WEBFOLD_REVIEW_GATE_OUT:-target/review-gate}"
REPORT="${OUT_DIR}/recapture.json"

mkdir -p "${OUT_DIR}" "$(dirname "${STAMP}")"

digest() { sha256sum "$1" | cut -d' ' -f1; }

# A cache hit has to be a claim about bytes, not about a directory that happens to exist. Answer
# with the bundle index digest the stamp pins and a per-file hash of every published corpus file,
# which is what steps 3 and 4 read.
cached() {
  python3 - "${ROOT_DIR}" "${BUNDLE}" "${STAMP}" "${CAPTURE}" "${CORPUS_PREFIX}" <<'PY'
import hashlib, json, sys
from pathlib import Path

root, bundle, stamp, capture = (Path(a) for a in sys.argv[1:5])
prefix = sys.argv[5]


def sha(path):
    total = hashlib.sha256()
    with path.open('rb') as stream:
        for block in iter(lambda: stream.read(1 << 20), b''):
            total.update(block)
    return total.hexdigest()


pinned = {}
if stamp.is_file():
    for line in stamp.read_text().splitlines():
        key, _, value = line.partition(' ')
        pinned[key] = value

index = sha(bundle / 'index.json')
if pinned.get('index') != index:
    print(f'cache miss: {stamp} does not pin bundle index {index}', file=sys.stderr)
    raise SystemExit(1)

manifest = json.loads((bundle / 'manifest.json').read_bytes())
rows = [row for row in manifest['files'] if row['path'].startswith(prefix)]
differing = []
for row in rows:
    path = root / row['path']
    if not path.is_file() or path.stat().st_size != row['bytes'] or sha(path) != row['sha256']:
        differing.append(row['path'])
if differing:
    print(f'cache miss: {len(differing)} of {len(rows)} published corpus files differ from the '
          f'bundle, first {differing[0]}', file=sys.stderr)
    raise SystemExit(1)

if not capture.is_file() or pinned.get('capture') != sha(capture):
    print(f'cache miss: {stamp} does not pin the sha256 of {capture}', file=sys.stderr)
    raise SystemExit(1)

print(f'cache hit: {len(rows)} published corpus files ({sum(r["bytes"] for r in rows)} bytes) match '
      f'bundle index {index}')
PY
}

step=0
# Steps 3 and 4 finish in well under a second, so report milliseconds rather than a rounded zero.
started=0
mark() { step=$((step + 1)); printf '\n=== [%d/4] %s ===\n' "${step}" "$1"; started="$(date +%s%3N)"; }
elapsed() { local now; now="$(date +%s%3N)"; printf 'elapsed: %d.%03ds\n' $(( (now - started) / 1000 )) $(( (now - started) % 1000 )); }

mark 'materialise the byte-pinned review bundle'
BUNDLE_INDEX="$(digest "${BUNDLE}/index.json")"
if cached; then
  echo "PASS: ${BUNDLE} already materialised in this working tree."
else
  # No usable stamp, so the bundle's own validation decides: it hashes every part, every object and
  # every complete file, and refuses to overwrite a destination whose bytes differ.
  python3 tools/webfold/review_bundle.py --materialize "${BUNDLE}" --root .
  printf 'index %s\ncapture %s\n' "${BUNDLE_INDEX}" "$(digest "${CAPTURE}")" > "${STAMP}"
  echo "PASS: materialised; ${STAMP} written."
fi
elapsed

mark 'build the conversion binary from this tree'
cargo build --bin webfold --offline --locked
elapsed

mark 're-earn the archived webfold arm from the current sources'
python3 tools/corpus_review/audit_recapture.py --report "${REPORT}"
echo "report: ${REPORT}"
elapsed

mark 'score the review, bound to that recapture'
python3 tools/corpus_review/check_review.py \
  --capture "${CAPTURE}" \
  --contracts "${CONTRACTS}" \
  --require-webfold-pass \
  --recapture "${REPORT}"
elapsed

echo "========================================="
echo "PASS: the 54-fixture corpus verdict is bound to ${CAPTURE} at this tree's own sources."
