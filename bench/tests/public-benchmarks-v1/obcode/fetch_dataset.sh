#!/bin/sh
# Downloads the public OB-Code rows and the runner files at PINNED revisions into ./data (gitignored; nothing third-party is committed).
# Verifies sha256 against CHECKSUMS. Usage: sh fetch_dataset.sh [--update-checksums]
set -e
cd "$(dirname "$0")"
HF_REV=aeab6af7ccde640c0540bcd36d50d9115f777093       # openbenchmarks/OB-Code-Websearch, lastModified 2026-08-25
RUNNER_REV=a4fc6411013b504385d035fa74f57fab9fd83940   # openbenchmarks-labs/web-search-for-coding-agents HEAD, read 2026-11-12
mkdir -p data/hf data/runner/coding_search
curl -sSL --fail -o data/hf/eval.jsonl "https://huggingface.co/datasets/openbenchmarks/OB-Code-Websearch/resolve/$HF_REV/data/eval.jsonl"
curl -sSL --fail -o data/hf/README.md  "https://huggingface.co/datasets/openbenchmarks/OB-Code-Websearch/resolve/$HF_REV/README.md"
for f in README.md LICENSE requirements.txt; do
  curl -sSL --fail -o "data/runner/$f" "https://raw.githubusercontent.com/openbenchmarks-labs/web-search-for-coding-agents/$RUNNER_REV/$f"
done
for f in __init__ judge tasks search agent eval env rawlog tracing; do
  curl -sSL -o "data/runner/coding_search/$f.py" "https://raw.githubusercontent.com/openbenchmarks-labs/web-search-for-coding-agents/$RUNNER_REV/scripts/coding_search/$f.py" -w "" || true
done
curl -sSL --fail -o data/runner/nimble.py "https://raw.githubusercontent.com/openbenchmarks-labs/web-search-for-coding-agents/$RUNNER_REV/scripts/nimble.py"
# files that 404 come back as small text bodies; drop them
find data/runner/coding_search -name '*.py' -size -200c -exec grep -l '^404' {} + 2>/dev/null | xargs -r rm -f
if [ "$1" = "--update-checksums" ]; then (cd data && find hf runner -type f | sort | xargs sha256sum) > CHECKSUMS; echo "CHECKSUMS rewritten"; fi
(cd data && sha256sum -c ../CHECKSUMS)
