#!/bin/bash
# Fetch a specific HTML page (or document_1) and save body as clean text.
# Usage: wf-fetch-html.sh <slug> <url>
set -euo pipefail
HERE="$(cd "$(dirname "$0")" && pwd)"
REG="$(cd "$HERE/../docs/architecture/voip-customer/regulatory" && pwd)"
SLUG="$1"
URL="$2"
OUT="$REG/sources/${SLUG}.txt"
mkdir -p "$REG/sources"
START=$(date +%s%N)
DATE=$(date -u +'%Y-%m-%dT%H:%M:%SZ')
LOG=$(mktemp)
{
  webfold fetch "$URL" --dump html "$@" 2>&1
} > "$LOG" || true
END=$(date +%s%N)
ELAPSED_MS=$(( (END - START) / 1000000 ))
BYTES=$(wc -c < "$LOG")
# Convert HTML to clean text using Python
CLEAN=$(mktemp)
python3 - "$LOG" >"$CLEAN" <<'PY'
import sys, re
with open(sys.argv[1], 'r', encoding='utf-8', errors='replace') as f:
    html = f.read()
# Strip nav
m = re.search(r'<body[^>]*>(.*)</body>', html, re.DOTALL)
body = m.group(1) if m else html
# Replace common entities
repl = {'&#xa;': ' ', '&nbsp;': ' ', '&#x2011;': '-', '&#x2019;': "'",
        '&#x2014;': '—', '&lt;': '<', '&gt;': '>', '&amp;': '&'}
for k, v in repl.items():
    body = body.replace(k, v)
body = re.sub(r'</p>', '\n', body)
body = re.sub(r'<br[^>]*>', '\n', body)
body = re.sub(r'</h[1-6]>', '\n', body)
body = re.sub(r'<a [^>]*>', '', body)
body = re.sub(r'<span [^>]*>', '', body)
body = re.sub(r'<[^>]+>', '', body)
body = re.sub(r'\n[ \t]+\n', '\n\n', body)
body = re.sub(r'\n{3,}', '\n\n', body)
# Drop the very long TOC if present (recognise it by repeating chapter names)
print(body.strip())
PY
{
  echo "# Source: ${SLUG}"
  echo "# URL: ${URL}"
  echo "# Fetch date (UTC): ${DATE}"
  echo "# Command: webfold fetch ${URL} --dump html $*"
  echo "# Exit bytes (raw html): ${BYTES}"
  echo "# Wall time (ms): ${ELAPSED_MS}"
  echo "# ---- BEGIN BODY ----"
  cat "$CLEAN"
  echo ""
  echo "# ---- END BODY ----"
} > "$OUT"
SHA=$(sha256sum "$OUT" | awk '{print $1}')
sed -i "5a\# sha256: ${SHA}" "$OUT"
rm "$LOG" "$CLEAN"
echo "[wf-fetch-html] slug=${SLUG} raw_bytes=${BYTES} elapsed_ms=${ELAPSED_MS} sha256=${SHA}"
