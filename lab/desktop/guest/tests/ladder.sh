#!/bin/busybox sh
# Runs the static musl build of the `landlock_ladder` test binary, one test at a time.
/lab/tests/facts.sh
cd /root
exec /usr/bin/landlock_ladder --test-threads=1 --nocapture ${LAB_TEST_ARGS:-}
