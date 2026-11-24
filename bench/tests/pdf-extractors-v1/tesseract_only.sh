#!/usr/bin/env bash
# OCR reference: render page 1 with poppler at 300 dpi, OCR with Tesseract (eng, default psm). Text on stdout.
set -euo pipefail
d=$(mktemp -d); trap 'rm -rf "$d"' EXIT
pdftoppm -r 300 -f 1 -l 1 -gray -png "$1" "$d/p"
tesseract "$d"/p*.png - -l eng 2>/dev/null
