#!/usr/bin/env bash
# The AXE-P7 acceptance run: the same 105 rules x 210 pages, at the merged head (the P7 fixes in),
# on the build box: build the port's runner, install the npm driver once, compare, print the counts.
set -euo pipefail
cd "$(dirname "$0")"
echo "== commit =="; git -C "$PWD" log --oneline -1 2>/dev/null || echo "(no git on the box mirror)"
# `bundled-fonts` is not optional here. Without it `render::FontBook::bundled()` is `None` and the
# layout measures text with the legacy bitmap metrics instead of the product's fonts: the boxes a
# rule reads are then boxes no real run produces. Measured 2026-11-27 — a runner built without it
# reported `scrollable-region-focusable` pass (axe: violation, a false pass) and `skip-link`
# not-applicable (axe: violation); with it, both agree. The feature set is the one the bench's own
# README and `webfold-build.txt` name.
echo "== build the runner =="
cargo build --release --example axe_dump -p webfold --no-default-features \
  --features native,osint,secrets,bundled-fonts 2>&1 | tail -2
BIN="${CARGO_TARGET_DIR:-$PWD/target}/release/examples/axe_dump"
# A build that fails must stop the run: the script used to report "runner: <size> <path>" for
# whatever binary happened to be there and then measure the previous build's tree. On 2026-11-27 a
# build killed from outside (another lane's watchdog) did exactly that.
[ -x "$BIN" ] || { echo "run-rerun: the build did not produce $BIN" >&2; exit 1; }
ls -la "$BIN" | awk '{print "runner:", $5, $9}'
if [ -n "${CARGO_TARGET_DIR:-}" ]; then echo "target dir: $(du -sm "$CARGO_TARGET_DIR" | cut -f1) MB"; fi
export WEBFOLD_AXE_BIN="$BIN"
cd bench/axe-bench
if [ ! -f .tools/node_modules/puppeteer-core/package.json ] || [ "$(node -e "console.log(require('./.tools/node_modules/puppeteer-core/package.json').version.split('.')[0])" 2>/dev/null)" != "23" ]; then
  echo "== installing the driver =="
  mkdir -p .tools && (cd .tools && npm install --silent --no-audit --no-fund axe-core@4.14.0 puppeteer@23 2>&1 | tail -2)
fi
echo "== the bench =="
python3 run_bench.py --out results/2026-11-26 2>&1 | tail -12
echo "== the counts =="
sed -n '/## 2\. The counts/,/## 3/p' results/2026-11-26/report.md 2>/dev/null | head -12
