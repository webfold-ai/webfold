#!/bin/busybox sh
# Runs the static musl build of the `kernel_compat` test binary, one test at a time.
/lab/tests/facts.sh
cd /root
exec /usr/bin/kernel_compat --test-threads=1 --nocapture ${LAB_TEST_ARGS:-}
