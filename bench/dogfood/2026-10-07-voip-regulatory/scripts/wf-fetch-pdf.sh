#!/bin/bash
# Fetch a PDF and extract text via pypdf (webfold pdf needs pdffold).
# Usage: wf-fetch-pdf.sh <slug> <pdf-url>
set -euo pipefail
HERE="$(cd "$(dirname "$0")" && pwd)"
REG="$(cd "$HERE/../docs/architecture/voip-customer/regulatory" && pwd)"
SLUG="$1"
URL="$2"
OUT="$REG/sources/${SLUG}.txt"
mkdir -p "$REG/sources"
START=$(date +%s%N)
DATE=$(date -u +'%Y-%m-%dT%H:%M:%SZ')
WORK=$(mktemp -d)
PDF="$WORK/doc.pdf"
# Download PDF
curl -sSL -A "Mozilla/5.0" -o "$PDF" "$URL"
# Extract text using pypdf
TEXT=$(python3 - "$PDF" <<'PY'
import sys
from pypdf import PdfReader
r = PdfReader(sys.argv[1])
out = []
for i, p in enumerate(r.pages):
    out.append(f"--- PAGE {i+1} ---")
    out.append(p.extract_text())
print("\n".join(out))
PY
)
EXIT=$?
END=$(date +%s%N)
ELAPSED_MS=$(( (END - START) / 1000000 ))
BYTES=$(wc -c < "$PDF")
{
  echo "# Source: ${SLUG}"
  echo "# URL: ${URL}"
  echo "# Fetch date (UTC): ${DATE}"
  echo "# Command: curl + pypdf extract"
  echo "# PDF size (bytes): ${BYTES}"
  echo "# pypdf exit: $EXIT"
  echo "# Wall time (ms): ${ELAPSED_MS}"
  echo "# ---- BEGIN BODY ----"
  echo "$TEXT"
  echo "# ---- END BODY ----"
} > "$OUT"
SHA=$(sha256sum "$OUT" | awk '{print $1}')
sed -i "5a\# sha256: ${SHA}" "$OUT"
rm -rf "$WORK"
echo "[wf-fetch-pdf] slug=${SLUG} pdf_bytes=${BYTES} elapsed_ms=${ELAPSED_MS} text_bytes=$(wc -c <"$OUT") sha256=${SHA}"