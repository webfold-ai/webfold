#!/bin/sh
# One command: fetch pinned data, fetch the 30 gold pages politely, run all extractors, score, write results/<date>/.
# Needs: python venv with trafilatura readability-lxml html2text tiktoken python-dotenv requests; WEBFOLD_BIN=path to a prebuilt webfold.
set -e
cd "$(dirname "$0")"
sh fetch_dataset.sh
OUT="results/${RUN_DATE:-$(date -u +%F)}"
nice -n 10 "${PYTHON:-python3}" -I run_proxy.py --out "$OUT" "$@"
"${PYTHON:-python3}" -I render_control.py "$OUT"
"${PYTHON:-python3}" -I make_report.py "$OUT"
