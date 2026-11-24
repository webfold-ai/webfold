#!/usr/bin/env bash
# One command: venv + corpus download + tool builds + fidelity + speed + report.
#   ./reproduce.sh [FORMATS]        FORMATS default: rtf,docx,pptx,xlsx,xls,ods,csv,odt,odp,epub
# Environment: WORK (default ./.work), SD_REPO (superdocuments git URL), SD_REF (branch/commit, default main),
#              LABEL (default after), SPEED=0 to skip timing, JOBS (default 2).
# Needs: git, python3 (3.11+), cargo, java, pandoc, soffice (LibreOffice), curl. Heavy steps run under nice.
set -euo pipefail
HERE="$(cd "$(dirname "$0")" && pwd)"
WORK="${WORK:-$HERE/.work}"; LABEL="${LABEL:-after}"; JOBS="${JOBS:-2}"
SD_REPO="${SD_REPO:-https://github.com/webfold-ai/superdocuments}"; SD_REF="${SD_REF:-main}"
FORMATS="${1:-rtf,docx,pptx,xlsx,xls,ods,csv,odt,odp,epub}"
ANYDOC_REV=261fc257d17c3eab0f673be31c408fd9fdc2171a
TIKA_VER=3.3.3; TIKA_SHA1=7a23f5b43f6cdf6ec1839b4cc282743e81747dfb
for c in git python3 cargo java pandoc soffice curl; do command -v "$c" >/dev/null || { echo "missing: $c"; exit 1; }; done
mkdir -p "$WORK/bin" "$WORK/tools"; df -h "$WORK" | tail -1
N="nice -n 10"
# 1. Python environment (pinned)
[ -d "$WORK/venv" ] || python3 -m venv "$WORK/venv"
"$WORK/venv/bin/pip" install -q -r "$HERE/requirements.txt"
PY="$WORK/venv/bin/python"
# 2. webfold: superdocuments `formats_bench` example, release build only
if [ ! -x "$WORK/bin/formats_bench" ]; then
  [ -d "$WORK/sd" ] || git clone -q "$SD_REPO" "$WORK/sd"
  git -C "$WORK/sd" fetch -q origin "$SD_REF" && git -C "$WORK/sd" checkout -q FETCH_HEAD
  (cd "$WORK/sd" && CARGO_BUILD_JOBS=2 CARGO_TARGET_DIR="$WORK/sd-target" CARGO_PROFILE_RELEASE_DEBUG=0 $N cargo build --release --locked --example formats_bench)
  cp "$WORK/sd-target/release/examples/formats_bench" "$WORK/bin/formats_bench"
fi
git -C "$WORK/sd" rev-parse HEAD > "$WORK/webfold.commit" 2>/dev/null || true
# 3. anydoc (firecrawl/anydoc, the revision the 2026-09 benchmark used), example `convert`
if [ ! -x "$WORK/bin/anydoc-convert" ]; then
  mkdir -p "$WORK/anydoc-src" && cd "$WORK/anydoc-src" && git init -q . 2>/dev/null; git remote add origin https://github.com/firecrawl/anydoc 2>/dev/null || true
  git fetch -q --depth 1 origin "$ANYDOC_REV" && git checkout -q FETCH_HEAD
  CARGO_BUILD_JOBS=2 CARGO_TARGET_DIR="$WORK/anydoc-target" CARGO_PROFILE_RELEASE_DEBUG=0 $N cargo build --release --example convert
  cp "$WORK/anydoc-target/release/examples/convert" "$WORK/bin/anydoc-convert"; rm -rf "$WORK/anydoc-target"; cd "$HERE"
fi
# 4. Apache Tika
JAR="$WORK/tools/tika-app-$TIKA_VER.jar"
if [ ! -f "$JAR" ]; then
  curl -sS -o "$JAR" "https://repo1.maven.org/maven2/org/apache/tika/tika-app/$TIKA_VER/tika-app-$TIKA_VER.jar"
  echo "$TIKA_SHA1  $JAR" | sha1sum -c -
fi
export WEBFOLD_BIN="$WORK/bin/formats_bench" ANYDOC_BIN="$WORK/bin/anydoc-convert" TIKA_JAR="$JAR" FMT_WORK="$WORK" SOFFICE_PROFILE="$WORK/lo-profile"
# 5. corpus: pinned commits, SHA-256 verified (Project Gutenberg files may drift: reported, not fatal)
$N "$PY" -I "$HERE/harness/fetch_corpus.py" --work "$WORK"
# 6. fidelity (LibreOffice runs one process at a time), speed, disagreements, report
$N "$PY" "$HERE/harness/run_fidelity.py" "$FORMATS" --label "$LABEL" --jobs "$JOBS"
if [ "${SPEED:-1}" = 1 ]; then for f in ${FORMATS//,/ }; do $N "$PY" "$HERE/harness/speed.py" "$f" --label "$LABEL"; done; fi
"$PY" "$HERE/harness/disagree.py" "$FORMATS" --label "$LABEL"
"$PY" "$HERE/harness/make_report.py" --label "$LABEL"
echo "done: RESULTS.md, results/*.${LABEL}.json"
