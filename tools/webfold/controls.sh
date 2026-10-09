#!/usr/bin/env bash
set -euo pipefail

# tools/webfold/controls.sh: negative mutation control suite for webfold.
# Runs one script per wave/epic as they land: W1 sink (docs/REFINERY-PARITY-AND-MIGRATION.md
# wave W1) and dev-search-bench (bench/dev-search-bench/). Each script follows the same
# protocol: BASELINE GREEN -> MUTANT RED -> RESTORE GREEN.

ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
cd "${ROOT_DIR}"

"${ROOT_DIR}/tools/webfold/w1_sink_controls.sh"
"${ROOT_DIR}/tools/webfold/dev_search_bench_mutants.sh"
