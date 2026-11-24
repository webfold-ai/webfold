#!/bin/bash
# Fetch a URL with webfold and save as a quoted source under regulatory/sources/.
# Usage: wf-fetch.sh <slug> <url> [extra webfold args...]
# The slug is the basename for the .txt file.
set -euo pipefail
# Resolve regulatory dir from the script's location.
HERE="$(cd "$(dirname "$0")" && pwd)"
REG="$(cd "$HERE/../docs/architecture/voip-customer/regulatory" && pwd)"
SLUG="$1"
URL="$2"
shift 2
mkdir -p "$REG/sources"
OUT="$REG/sources/${SLUG}.txt"
START=$(date +%s%N)
DATE=$(date -u +'%Y-%m-%dT%H:%M:%SZ')
LOG=$(mktemp)
{
  webfold fetch "$URL" --dump text "$@" 2>&1
} > "$LOG" || true
END=$(date +%s%N)
ELAPSED_MS=$(( (END - START) / 1000000 ))
BYTES=$(wc -c < "$LOG")
{
  echo "# Source: ${SLUG}"
  echo "# URL: ${URL}"
  echo "# Fetch date (UTC): ${DATE}"
  echo "# Command: webfold fetch ${URL} --dump text $*"
  echo "# Exit bytes: ${BYTES}"
  echo "# Wall time (ms): ${ELAPSED_MS}"
  echo "# ---- BEGIN BODY ----"
  cat "$LOG"
  echo "# ---- END BODY ----"
} > "$OUT"
SHA=$(sha256sum "$OUT" | awk '{print $1}')
# Append sha256 to the file header in-place by rewriting the first 7 lines.
sed -i "5a\# sha256: ${SHA}" "$OUT"
rm "$LOG"
echo "[wf-fetch] slug=${SLUG} bytes=${BYTES} elapsed_ms=${ELAPSED_MS} sha256=${SHA}"