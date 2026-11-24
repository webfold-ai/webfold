#!/bin/bash
# Round 2 driver: rebuilds every data/out/* and results/* file from data/src (no downloads).
# Usage: bench/scripts/run_all.sh > data/driver.log 2>&1 &   (wait on its PID)
#        RESUME=1 bench/scripts/run_all.sh >> data/driver.log 2>&1   (after an interruption: keeps every
#        existing per-tool output and results file, reruns only what is missing; never clears data)
# Steps: extract -> score -> pinned calibration -> runtime -> WebMainBench 545 -> summary.
# Every extraction runs with --workers 2 (runtime_single.py: 1 worker by design, see README).
# webfold_raw is a separate pass (CLI on the raw bytes), never inside a timed run.
# Requires: evalvenv (main), calibvenv (pinned trafilatura 2.0.0 / readability-lxml 0.8.4.1),
# node + data/node (readability.js baseline), data/nltk_data (punkt_tab for ROUGE-LSum).
set -u
EXT="$(cd "$(dirname "$0")/.." && pwd)"
PY=/home/user/tools/evalvenv/bin/python
CPY=/home/user/tools/calibvenv/bin/python
S="$EXT/scripts"
T9=webfold,trafilatura,readability,justext,boilerpy3,goose3,resiliparse,html_text,baseline
TN=$T9,newspaper4k   # newspaper4k: one child process per page with a hard timeout (README)
RAW=webfold_raw
if [ "${RESUME:-0}" = 1 ]; then SK=--skip-existing; else SK=; fi
WCEB="cetd cleaneval cleanportaleval dragnet google-trends-2017 l3s-gn1 readability scrapinghub"
cd "$EXT" || exit 1
step() { echo "== $1 $(date -Is)"; }
run() { "$@" || echo "FAILED: $*"; }
ex() { run $PY -I $S/run_extract.py --bench "$1" --tools "$2" --workers 2 $SK; }
js() { [ "$SK" ] && [ -f "data/out/$1/readability_js.json.gz" ] && { echo "exists, skipped: $1 readability_js"; return; }; run $PY -I $S/run_readability_js.py --bench "$1"; }

echo "START $(date -Is) RESUME=${RESUME:-0}"
step clean
if [ -z "$SK" ]; then rm -rf data/out data/runs results/*.json results/summary.md; fi
mkdir -p data/out results

step extract-main
ex sh "$TN,$RAW"
ex trafeval "$TN,$RAW"
ex wcxb_test "$TN,$RAW"
ex wcxb_dev "$TN,$RAW"
ex pl_news "$TN,$RAW"
ex pl_forums "$TN,$RAW"
ex daniel "$T9,$RAW"
for s in $WCEB; do ex wceb_$s "$T9,$RAW"; done
step readability-js
js wcxb_test
js wcxb_dev

step pinned-extract
run $CPY -I $S/run_extract.py --bench sh --tools trafilatura,readability --workers 2 --out-tag pinned $SK
run $CPY -I $S/run_extract.py --bench wcxb_test --tools trafilatura,readability --workers 2 --out-tag pinned $SK
for s in $WCEB; do
  run $CPY -I $S/run_extract.py --bench wceb_$s --tools trafilatura,readability --workers 2 --out-tag pinned $SK
done

step score
run $PY -I $S/score_sh.py --tools $TN,$RAW
run $PY -I $S/score_all.py --bench trafeval --tools $TN,$RAW
run $PY -I $S/score_all.py --bench wcxb_test --tools $TN,$RAW,readability_js
run $PY -I $S/score_all.py --bench wcxb_dev --tools $TN,$RAW,readability_js
run $PY -I $S/score_all.py --bench pl_news --tools $TN,$RAW
run $PY -I $S/score_all.py --bench pl_forums --tools $TN,$RAW
run $PY -I $S/score_all.py --bench daniel --tools $T9,$RAW
for s in $WCEB; do run $PY -I $S/score_all.py --bench wceb_$s --tools $T9,$RAW; done

step score-pinned
run $PY -I $S/score_sh.py --out-tag pinned --tools trafilatura,readability --run-tag sh-pinned
run $PY -I $S/score_all.py --bench wcxb_test --tools trafilatura,readability --dir-tag pinned
for s in $WCEB; do
  run $PY -I $S/score_all.py --bench wceb_$s --tools trafilatura,readability --dir-tag pinned
done

step calib-pl
run $PY -I $S/calib_pl_repo_baseline.py

step runtime-sh-single
run $PY -I $S/run_extract.py --bench sh --tools $TN --workers 1 --out-tag single
run $PY -I $S/runtime_single.py

step webmainbench-545
# Round 5: official WebMainBench toolkit (9d991bd, exported to data/src/wmb_toolkit_9d991bd), pinned venv
# (trafilatura 2.0.0, as the published leaderboard), the symlink overlay of eval-venv packages, and bench/scripts/wmb_stubs.
run $CPY -I -B $S/webmainbench_eval.py --tag 545 --file "$EXT/data/src/webmainbench/WebMainBench_545.jsonl" --overlay "$EXT/data/overlay_pkgs" --fresh --workers 3

step calib-wceb-published
run $PY -I $S/calib_wceb_published.py

step summary
run $PY -I $S/make_summary.py
echo "ALL_DONE $(date -Is)"
