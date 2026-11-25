#!/usr/bin/env bash
# The axe-core bench's gate: the unit tests, and (with --run) the bench itself.
#
#   bash axe-test.sh                 # the unit tests only
#   bash axe-test.sh --run           # the unit tests, then the whole bench
#   bash axe-test.sh --run --rules image-alt   # the bench, on a subset of the rules
#
# The bench needs the tools under .tools/ (npm: axe-core 4.14.0 and the browser driver) and the
# webfold runner (.tools/bin/axe_dump, built on the build box).
set -uo pipefail
cd "$(dirname "$0")"

if [ "${1:-}" = "--run" ]; then
    shift
    python3 -m unittest -v || exit 1
    python3 run_bench.py "$@"
    exit $?
fi

# Any other argument is a test name pattern for the unit tests.
python3 -m unittest -v "$@"
