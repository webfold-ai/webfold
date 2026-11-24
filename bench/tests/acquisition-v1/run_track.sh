#!/usr/bin/env bash
# One command per track. usage: ./run_track.sh <encoding|containment|crawl|stateful|all> --bin /path/to/webfold [--mcp-bin /path/to/webfold-mcp] [--label NAME]
# Needs: python3 (venv is created in .venv), curl, wget, node with Playwright (PLAYWRIGHT_NODE_MODULES, default /opt/node-tools/node_modules/playwright) and
# a Chromium (PLAYWRIGHT_BROWSERS_PATH). Everything is served on 127.0.0.1 on ephemeral ports; nothing leaves the machine.
set -euo pipefail
HERE="$(cd "$(dirname "$0")" && pwd)"
track="${1:?track}"; shift || true
BIN=""; MCP=""; LABEL="run"
while [ $# -gt 0 ]; do case "$1" in --bin) BIN="$2"; shift 2;; --mcp-bin) MCP="$2"; shift 2;; --label) LABEL="$2"; shift 2;; *) echo "unknown arg $1"; exit 2;; esac; done
[ -n "$BIN" ] || { echo "--bin /path/to/webfold is required"; exit 2; }
if [ ! -x "$HERE/.venv/bin/python" ]; then
  python3 -m venv --system-site-packages "$HERE/.venv"
  "$HERE/.venv/bin/pip" install --no-cache-dir -q -r "$HERE/requirements.txt"
fi
PY="$HERE/.venv/bin/python -I"
OUT="$HERE/results/$(date +%F)/$track-$LABEL"; mkdir -p "$OUT"
export WEBFOLD_BIN="$BIN"
run() { nice -n 10 $PY "$HERE/harness/$1" "${@:2}"; }
case "$track" in
  encoding)    run run_encoding.py --out "$OUT" --label "$LABEL";;
  containment) run run_containment.py --bin "$BIN" ${MCP:+--mcp-bin "$MCP"} --out "$OUT" --label "$LABEL";;
  crawl)       run run_crawl.py --bin "$BIN" --guarded --out "$OUT" --label "$LABEL";;
  stateful)    run run_stateful.py --bin "$BIN" --out "$OUT" --label "$LABEL"
               run run_stateful.py --bin "$BIN" --updatepanel --workflows W1,W3 --drivers careful-requests,playwright-chromium,webfold-workflow --out "$OUT/async" --label "$LABEL async" 2>/dev/null || true
               run run_stateful.py --bin "$BIN" --resume --drivers careful-requests,scrapy-formrequest,playwright-chromium --workflows W1 --out "$OUT/resume" --label "$LABEL resume" 2>/dev/null || true;;
  all)         for t in encoding containment crawl stateful; do "$0" "$t" --bin "$BIN" ${MCP:+--mcp-bin "$MCP"} --label "$LABEL"; done;;
  *) echo "unknown track $track"; exit 2;;
esac
echo "results in $OUT"
