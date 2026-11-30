#!/bin/busybox sh
# Runs the static musl build of the `local_backend` test binary, one test at a time.
/lab/tests/facts.sh
cd /root
exec /usr/bin/local_backend --test-threads=1 --nocapture ${LAB_TEST_ARGS:-}
