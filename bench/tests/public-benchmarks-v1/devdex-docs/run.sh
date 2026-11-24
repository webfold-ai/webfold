#!/bin/sh
# One command for the derived DevDex docs-survival metric (needs ../obcode/data from obcode/fetch_dataset.sh for the shared extractor module).
set -e
cd "$(dirname "$0")"
sh ../obcode/fetch_dataset.sh >/dev/null
sh fetch_dataset.sh
[ -f data/resolved.json ] || "${PYTHON:-python3}" -I resolve_pages.py
OUT="results/${RUN_DATE:-$(date -u +%F)}"
nice -n 10 "${PYTHON:-python3}" run.py "$OUT"
"${PYTHON:-python3}" -I make_report.py "$OUT"
