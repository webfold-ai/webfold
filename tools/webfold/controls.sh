#!/usr/bin/env bash
set -euo pipefail

# tools/webfold/controls.sh: negative mutation control suite for webfold.
# Runs one script per wave/epic as they land; this branch only carries the W1 sink controls
# so far (docs/REFINERY-PARITY-AND-MIGRATION.md wave W1). Each script follows the same
# protocol: BASELINE GREEN -> MUTANT RED -> RESTORE GREEN.

ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
cd "${ROOT_DIR}"

"${ROOT_DIR}/tools/webfold/w1_sink_controls.sh"
