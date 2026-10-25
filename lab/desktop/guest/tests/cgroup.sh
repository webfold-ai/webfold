#!/bin/busybox sh
# Runs the static musl build of the `cgroup_real` test binary, one test at a time.
/lab/tests/facts.sh
cd /root
exec /usr/bin/cgroup_real --test-threads=1 --nocapture ${LAB_TEST_ARGS:-}
