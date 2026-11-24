#!/usr/bin/env bash
# Reruns the one-shot measurements from measured-2026-09-20.md against whatever webfold
# release binary is on PATH or at $WEBFOLD_BIN. Uses hyperfine (statistical, multi-run) where
# available, falls back to a single /usr/bin/time -v pass otherwise.
set -euo pipefail

BIN="${WEBFOLD_BIN:-$(command -v webfold || true)}"
if [ -z "$BIN" ]; then
    echo "no webfold binary found — set WEBFOLD_BIN or put it on PATH" >&2
    exit 1
fi

URL="${1:-https://example.com}"

if command -v hyperfine >/dev/null 2>&1; then
    echo "=== hyperfine: scrape ==="
    hyperfine --warmup 2 --min-runs 10 "$BIN scrape $URL"
    echo "=== hyperfine: headless run ==="
    hyperfine --warmup 2 --min-runs 10 "$BIN headless run $URL"
else
    echo "hyperfine not found — falling back to a single /usr/bin/time pass (not statistical)" >&2
    /usr/bin/time -v "$BIN" scrape "$URL" >/dev/null
    /usr/bin/time -v "$BIN" headless run "$URL" >/dev/null
fi
