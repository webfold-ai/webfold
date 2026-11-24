#!/usr/bin/env bash
# One command: install the extractors, fetch the corpora, run every extractor, score, print the tables.
#   bash bench/tests/pdf-extractors-v1/reproduce.sh [--quick] [WORKDIR]
# Needs: python3.13, node >= 20, poppler-utils (pdftotext, pdftoppm), tesseract 5 with eng, git, network.
# Optional: WEBFOLD_BIN=/path/to/webfold (a build whose `pdf` command knows --no-ocr; webfold rows are skipped
# and reported "not run" without it).  --quick runs 6 corpus PDFs and 6 opendataloader PDFs (smoke test of the
# whole pipeline, minutes); without it the full run is the one reported (hours on a shared 4-core machine).
set -euo pipefail
QUICK=0; if [ "${1:-}" = "--quick" ]; then QUICK=1; shift; fi
HERE="$(cd "$(dirname "$0")" && pwd)"
W="$(mkdir -p "${1:-$PWD/pdfbench-work}" && cd "${1:-$PWD/pdfbench-work}" && pwd)"
ODL_REV=7af1d8f4d0c09f51ea1a5c6ba5f66e993286d109
mkdir -p "$W"
[ -x "$W/venv/bin/python" ] || { python3 -m venv "$W/venv"; "$W/venv/bin/pip" install --no-cache-dir -q -r "$HERE/requirements.txt"; }
PY="$W/venv/bin/python"
[ -d "$W/npm/node_modules/@llamaindex" ] || { mkdir -p "$W/npm"; cp "$HERE/package.json" "$W/npm/"; (cd "$W/npm" && npm install --silent --cache "$W/npm-cache" --no-audit --no-fund); }
export LIT_BIN="$W/npm/node_modules/.bin/lit" KATEX_DIR="$W/npm/node_modules/katex/dist" PY
echo "{\"tessdataPath\":\"${TESSDATA_PREFIX:-/usr/share/tesseract-ocr/5/tessdata}\"}" > "$W/lit-config.json"; export LIT_CONFIG="$W/lit-config.json"
"$PY" "$HERE/fetch_corpus.py" "$W/corpus"
[ -d "$W/odl" ] || { git clone -q https://github.com/opendataloader-project/opendataloader-bench "$W/odl"; git -C "$W/odl" checkout -q $ODL_REV; }
mkdir -p "$W/fixtures"; cp "$HERE/fixtures/"* "$W/fixtures/"
TOOLS=liteparse-md,liteparse-text,pdftotext,pdftotext-layout,pymupdf,pymupdf4llm,pdfminer,pdfplumber,pdfplumber-stitch,pypdf,pypdfium2,markitdown
if [ -n "${WEBFOLD_BIN:-}" ]; then TOOLS="webfold-native,$TOOLS"; else echo "WEBFOLD_BIN not set: webfold rows NOT RUN"; fi
LIM=(); [ $QUICK = 1 ] && LIM=(--limit 6)
export OMP_THREAD_LIMIT=1 WEBFOLD_OCR_TIMEOUT_SECS=900   # one Tesseract thread per process: stable on a shared machine
cd "$HERE"
# 1. olmOCR-bench sample, native text layers only
"$PY" run_extract.py --work "$W/corpus" --out "$W/out/native" --timeout 120 --tools "$TOOLS" "${LIM[@]}"
"$PY" -I score.py --work "$W/corpus" --out "$W/out/native" --math auto --katex-dir "$KATEX_DIR" 2>/dev/null | grep -E '^[a-z0-9-]+ +[0-9.]+%' || true
# 2. olmOCR-bench sample, OCR modes (scanned categories), labelled separately; overall is over these groups
OCRT=tesseract-only,liteparse-ocr; [ -n "${WEBFOLD_BIN:-}" ] && OCRT="webfold-ocr,$OCRT"
"$PY" run_extract.py --work "$W/corpus" --out "$W/out/ocr" --timeout 900 --tools "$OCRT" --categories old_scans,old_scans_math,long_tiny_text "${LIM[@]}"
"$PY" -I score.py --work "$W/corpus" --out "$W/out/ocr" --math auto --katex-dir "$KATEX_DIR" --groups old_scans,old_scans_math,long_tiny_text 2>/dev/null | grep -E '^[a-z0-9-]+ +[0-9.]+%' || true
# 3. the 8 fixtures (CER, warm-up + 6 timed calls per cell); both CER variants are in fixtures-cer.json
"$PY" run_extract.py --work "$W/corpus" --out "$W/out/fixtures" --no-corpus --fixtures "$W/fixtures" --rounds 7 --timeout 900 \
   --tools "${TOOLS},tesseract-only,liteparse-ocr${WEBFOLD_BIN:+,webfold-ocr}"
"$PY" score_fixtures.py --out "$W/out/fixtures" --fixtures "$W/fixtures"
# 4. opendataloader-bench (200 PDFs; its own evaluator) and the stray-line-break measure against its ground truth
# predictions go to their own directory: the checkout ships predictions of its own under prediction/ (markitdown, pymupdf4llm, ...)
[ $QUICK = 1 ] && echo "quick mode: odl scores below cover 6 of 200 documents; missing predictions score 0, so the numbers are a smoke test only"
"$PY" run_odl.py --repo "$W/odl" --out "$W/odl-pred" --tools "$TOOLS" "${LIM[@]}"
for t in ${TOOLS//,/ }; do
  echo "{\"engine_name\":\"$t\",\"document_count\":200}" > "$W/odl-pred/$t/summary.json"
  (cd "$W/odl" && "$PY" src/evaluator.py --engine "$t" --prediction-root "$W/odl-pred" --log-level ERROR >/dev/null)
  "$PY" -I linebreaks.py --mode odl --pred-root "$W/odl-pred/$t/markdown" --gt-dir "$W/odl/ground-truth/markdown" --out "$W/odl/lb-$t.json" | sed "s/^/odl line breaks $t /"
  "$PY" - "$W/odl-pred/$t/evaluation.json" "$t" <<'PYEOF'
import json, sys
s = json.load(open(sys.argv[1]))["metrics"]["score"]
print(f"odl {sys.argv[2]:18s} overall={s['overall_mean']:.3f} nid={s['nid_mean']:.3f} teds={s['teds_mean']:.3f} mhs={s['mhs_mean']:.3f}")
PYEOF
done
# 5. Federal Register of Legislation (60 PDFs + Word versions; 1.5 s between requests): stray line breaks
"$PY" fetch_frl.py "$W/frl" $([ $QUICK = 1 ] && echo 6)
"$PY" run_odl.py --pdf-dir "$W/frl/pdf" --out "$W/frl/prediction" --tools "$TOOLS" --timeout 300 "${LIM[@]}"
python3 born_digital_subset.py "$W/frl/pdf" > "$W/frl/born-digital.json"
for t in ${TOOLS//,/ }; do
  for sub in all bd; do
    X=(); [ $sub = bd ] && X=(--only "$W/frl/born-digital.json")
    "$PY" -I linebreaks.py --mode frl --pred-root "$W/frl/prediction/$t/markdown" --frl-dir "$W/frl/pdf" --docx-dir "$W/frl/docx" --pairs "$W/frl/pairs.json" "${X[@]}" --out "$W/frl/lb-$sub-$t.json" | sed "s/^/frl $sub $t /"
  done
done
# 6. Noisy OCR Dataset sample (OCR only)
"$PY" nod_prepare.py "$W/nod"
"$PY" run_extract.py --work "$W/corpus" --out "$W/out/nod" --no-corpus --fixtures "$W/nod/pdfs" --timeout 900 --tools "$OCRT"
"$PY" score_fixtures.py --out "$W/out/nod" --fixtures "$W/nod/pdfs"
# 7. py-pdf/benchmarks speed arm (calibrated best-of-3; CLI rows include process start-up)
[ -d "$W/pybench" ] || git clone -q https://github.com/py-pdf/benchmarks "$W/pybench"
"$PY" -I speed_arm.py --pybench "$W/pybench" --out "$W/out/speed.json" $([ $QUICK = 1 ] && echo "--docs 3")
echo "done: $W/out"
