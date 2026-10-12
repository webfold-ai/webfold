#!/usr/bin/env bash
set -euo pipefail

# tools/webfold/link_bench.sh: check out webfold-bench at a pinned revision and link its
# bench/webfold/{benchmarks,bench} back to this repository's root, where tests and gates read
# fixtures and evidence. The evidence itself lives only in webfold-bench (docs/BENCHMARKS.md).
#
#   WEBFOLD_BENCH_REPO  clone URL (default: https://github.com/webfold-ai/webfold-bench)
#   WEBFOLD_BENCH_REV   commit to check out (default: the pin below)
#   WEBFOLD_BENCH_DIR   checkout directory (default: .webfold-bench, gitignored)

ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
REPO="${WEBFOLD_BENCH_REPO:-https://github.com/webfold-ai/webfold-bench}"
REV="${WEBFOLD_BENCH_REV:-1885fc73f9c0c27ffc84a57ffb9f1bdbd4c36d7f}"
DEST="${WEBFOLD_BENCH_DIR:-${ROOT_DIR}/.webfold-bench}"

if [[ ! -d "${DEST}/.git" ]]; then
    git init -q "${DEST}"
    git -C "${DEST}" remote add origin "${REPO}"
fi
git -C "${DEST}" fetch -q --depth 1 origin "${REV}"
git -C "${DEST}" checkout -q --detach FETCH_HEAD

for dir in benchmarks bench; do
    source_dir="${DEST}/bench/webfold/${dir}"
    link="${ROOT_DIR}/${dir}"
    if [[ ! -d "${source_dir}" ]]; then
        echo "link_bench: ${source_dir} is missing at ${REV}" >&2
        exit 1
    fi
    if [[ -e "${link}" && ! -L "${link}" ]]; then
        echo "link_bench: ${link} exists and is not a link; refusing to replace it" >&2
        exit 1
    fi
    ln -sfn "${source_dir}" "${link}"
done
echo "link_bench: benchmarks/ and bench/ -> ${DEST} at ${REV}"
