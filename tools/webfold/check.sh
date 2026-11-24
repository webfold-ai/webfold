#!/usr/bin/env bash
set -euo pipefail

# tools/webfold/check.sh: Authoritative five-pillar verification harness for webfold.
# Governed by AGENTS.md §4 and §6.

ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
cd "${ROOT_DIR}"

# Restore exact frozen artifacts before any gate consumes their descriptors.
python3 tools/webfold/review_bundle.py --materialize benchmarks/review-bundle --root .
python3 tools/webfold/review_bundle.py --materialize benchmarks/review-bundle-pr6-merge-ready --root .

echo "=== [1/5] Formatting Gate (cargo fmt) ==="
cargo fmt --all -- --check
echo "PASS: Code formatting conforms to rustfmt."

echo "=== [2/5] Linter Gate (cargo clippy -D warnings) ==="
# `--all-features` is load-bearing, not decoration. `src/sandbox.rs` is
# `#![cfg(feature = "sandbox")]` and `sandbox = ["dep:landlock"]` is not implied
# by any other feature, so without this flag no gate in this repository ever
# compiled it: the lane broke silently against landlock 0.4's three-variant
# `RulesetStatus` while the default-feature gate stayed green. Every cargo lane
# below is either `--all-features` (compile/lint here), `--no-default-features`
# (the reduced lane in step 3), or a plain build; this is the only one that
# reaches feature-gated code, so it carries the compile verdict for it.
cargo check --workspace --all-targets --all-features --locked
cargo clippy --workspace --all-features --all-targets --locked -- -D warnings
echo "PASS: Zero clippy warnings across workspace, all features compiled."

echo "=== [3/5] Test Suite Gate (cargo test) ==="
# --all-features is load-bearing here, for the same reason it is in step 2: several test targets are
# gated on features the default set does not enable. computer-display’s pristine/randr/ready/
# real_xvfb need x11 (unification enables it under --workspace, which is why they run at all), and
# computer-gateway’s backends test needs computer-microvm/test-support to build the fake-vmm and
# guest binaries it drives. Without the features that test reports a bare create_failed instead of
# naming the missing backend.
# The display tests spawn Xvfb themselves with a cleared environment and a fixed PATH, so a server
# outside /usr/bin must be named: WEBFOLD_XVFB=$(command -v Xvfb) bash tools/webfold/check.sh.
# Link headroom: at CARGO_BUILD_JOBS=4 the linker dies on computer-session/local_display
# ("ld terminated with signal 7 [Bus error]"); two jobs links.
cargo test --workspace --locked --all-features
cargo test --manifest-path tools/corpus_review/Cargo.toml --locked --offline
cargo check --locked --no-default-features
cargo test --locked --no-default-features --lib
cargo test --locked --no-default-features --test arithmetic_review --test parser_semantics_review --test empty_forms_review --test empty_hydration_review --test empty_cms_review --test empty_booking_review --test empty_video_review --test hydration_authority_review --test empty_photo_review --test inline_structure_review --test aria_policy_review --test form_content_policy_review --test hydration_scope_review --test tag_storage_review
echo "PASS: All workspace test suites passed cleanly."

echo "=== [4/5] Formal Verification Gate (Lean 4 proofs) ==="
timeout 240 ./proof/regen.sh --check
timeout 180 ./proof/regen_acquisition.sh --check
timeout 180 python3 proof/audit.py
timeout 240 bash -c 'cd proof && lake build ScannerProofs'
# PR-45: compile the standalone webfold-dag proof package too. Its current
# proof file is an explicit status stub, not a verified engine refinement.
timeout 600 bash -c 'cd webfold-dag/proof && lake build'
echo "PASS: Regeneration matches and all proof targets compile; root axiom audit is clean."

echo "=== [5/5] Structural Perimeter & Boundary Audit ==="
python3 - << 'EOF'
import sys
import os

EXEMPT_FILE = "exempt.txt"
file_exemptions = {}
dir_exemptions = {}

if os.path.exists(EXEMPT_FILE):
    with open(EXEMPT_FILE) as f:
        for line in f:
            line = line.strip()
            if not line or line.startswith("#"):
                continue
            parts = line.split(None, 3)
            if len(parts) >= 3:
                kind, target, limit_str = parts[0], parts[1], parts[2]
                try:
                    limit = int(limit_str)
                    if kind == "file-length":
                        file_exemptions[target] = limit
                    elif kind == "dir-fanout":
                        dir_exemptions[target] = limit
                except ValueError:
                    pass

violations = []

# Audit source file lengths (<= 1500 lines). Files compiled into src/ from outside it, through
# #[path = "..."] or include!("..."), are owned files too: the kernels under proof/ count.
# A #[path] or include! target resolves relative to the directory of the file that names it.
import re
def reached_rs_files():
    pending = []
    for root, dirs, files in os.walk("src"):
        for file in files:
            if file.endswith(".rs"):
                pending.append(os.path.join(root, file))
    seen = set()
    while pending:
        path = os.path.normpath(pending.pop())
        if path in seen or not os.path.isfile(path):
            continue
        seen.add(path)
        with open(path, "r", encoding="utf-8", errors="ignore") as f:
            text = f.read()
        base = os.path.dirname(path)
        for match in re.finditer(r'#\[path = "([^"]+)"\]|include!\("([^"]+)"\)', text):
            pending.append(os.path.join(base, match.group(1) or match.group(2)))
    return sorted(seen)

reached = reached_rs_files()
for path in reached:
    with open(path, "r", encoding="utf-8", errors="ignore") as f:
        lines = sum(1 for _ in f)
    limit = file_exemptions.get(path, 1500)
    if lines > limit:
        violations.append(f"File {path} exceeds limit: {lines} lines (ceiling {limit})")

# Audit directory fanout (<= 12 files): every directory under src/, and every directory outside it
# that holds a file reached from src/.
fanout_dirs = [root for root, dirs, files in os.walk("src")]
fanout_dirs += sorted({os.path.dirname(path) for path in reached} - set(fanout_dirs))
for root in fanout_dirs:
    files = [f for f in os.listdir(root) if os.path.isfile(os.path.join(root, f))]
    rs_files = [f for f in files if f.endswith(".rs")]
    count = len(rs_files)
    limit = dir_exemptions.get(root, 12)
    if count > limit:
        violations.append(f"Directory {root} exceeds fanout: {count} files (ceiling {limit})")

if violations:
    print("FAIL: Structural perimeter bounds violated:")
    for v in violations:
        print(f"  - {v}")
    sys.exit(1)
else:
    print("PASS: Structural code bounds and directory perimeters satisfied.")
EOF

echo "========================================="
python3 tools/webfold/check_evidence.py
python3 tools/webfold/check_dataset.py
python3 tools/corpus_review/capture.py --verify-source benchmarks/review/repairs/pr6-merge-ready/corpus/manifest.json
python3 tools/corpus_review/check_review.py --capture benchmarks/review/repairs/pr6-merge-ready/corpus/manifest.json --contracts benchmarks/review/corpus/contracts-v2.json --require-webfold-pass
# The 54-fixture corpus verdict, bound to this tree's parser rather than to the archived revision
# 23e727347950138aa9fefd36d6fee89689990465 that final/manifest.json records. Materialise, build,
# recapture, then score with --recapture; see tools/webfold/review_corpus_gate.sh.
./tools/webfold/review_corpus_gate.sh
python3 tools/webfold/check_repair_ledger.py
python3 tools/corpus_review/replay_repairs.py --verify benchmarks/review/repairs/pr6-merge-ready/replay/manifest.json
python3 tools/corpus_review/check_repair_provenance.py --provenance benchmarks/review/repairs/pr6-merge-ready/provenance.json
python3 tools/corpus_review/check_empty_cases.py --current benchmarks/review/repairs/pr6-merge-ready/replay/manifest.json
python3 -m unittest discover -s tests -p test_recovery_cases.py
python3 tools/corpus_review/check_recovery_cases.py --contracts benchmarks/review/repairs/recovery-native-trace/contracts.json --results benchmarks/review/repairs/recovery-native-trace/cumulative-native-final/results.json
python3 benchmarks/competitive/openserp/scripts/verify_perf_units.py
echo "PASS: implemented verification checks completed; broader DoD obligations remain separately assessed."
echo "========================================="
