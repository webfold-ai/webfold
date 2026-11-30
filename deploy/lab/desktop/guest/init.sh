#!/bin/busybox sh
# PID 1 of the lab's "tests" guests: a few mounts, the cgroup layout the test asks for, then one test
# script. The result is a line `LAB-EXIT: <status>` on the serial console, then power off.
#
# Kernel command-line parameters understood (everything else is the kernel's):
#   lab.test=NAME        run /lab/tests/NAME.sh
#   lab.cgroup=v2|v1|hybrid   which cgroup hierarchies to mount (default v2: nothing else is mounted, so
#                        the unified hierarchy owns every controller, like a systemd host on v2)
#   lab.leaf=1           (v2) put the test in a leaf cgroup `svc` (it cannot delegate controllers); a
#                        delegated, process-free sibling `delegated` always exists in v2 mode
#   lab.env.NAME=VALUE   exported to the test

export PATH=/bin:/usr/bin:/sbin:/usr/sbin
export HOME=/root
mount -t proc proc /proc
mount -t sysfs sysfs /sys
mount -t devtmpfs devtmpfs /dev 2>/dev/null
mkdir -p /dev/pts /dev/shm /run /tmp /root
mount -t devpts devpts /dev/pts
mount -t tmpfs -o mode=1777 tmpfs /tmp
mount -t tmpfs -o mode=1777 tmpfs /dev/shm
mount -t tmpfs -o mode=0755 tmpfs /run
mount -t securityfs securityfs /sys/kernel/security 2>/dev/null
mkdir -p /tmp/.X11-unix && chmod 1777 /tmp/.X11-unix

TEST= ; CGMODE=v2 ; LEAF=0
for w in $(cat /proc/cmdline); do
  case "$w" in
    lab.test=*) TEST=${w#lab.test=} ;;
    lab.cgroup=*) CGMODE=${w#lab.cgroup=} ;;
    lab.leaf=*) LEAF=${w#lab.leaf=} ;;
    lab.env.*=*) kv=${w#lab.env.}; export "${kv%%=*}=${kv#*=}" ;;
  esac
done

mount_v1() {
  mount -t tmpfs -o mode=0755 tmpfs /sys/fs/cgroup
  for c in $(tail -n +2 /proc/cgroups | while read -r name hier num en; do [ "$en" = 1 ] && echo "$name"; done); do
    mkdir -p "/sys/fs/cgroup/$c"
    mount -t cgroup -o "$c" "cgroup-$c" "/sys/fs/cgroup/$c" 2>/dev/null || rmdir "/sys/fs/cgroup/$c" 2>/dev/null
  done
}
case "$CGMODE" in
  v2) mount -t cgroup2 cgroup2 /sys/fs/cgroup ;;
  v1) mount_v1 ;;
  hybrid) mount_v1; mkdir -p /sys/fs/cgroup/unified; mount -t cgroup2 cgroup2 /sys/fs/cgroup/unified ;;
  *) echo "lab: bad lab.cgroup=$CGMODE"; echo "LAB-EXIT: 98"; poweroff -f ;;
esac
if [ "$CGMODE" = v2 ]; then
  # An empty, delegated sibling with every controller enabled, as systemd's Delegate=yes gives a service.
  cd /sys/fs/cgroup
  mkdir delegated
  for c in $(cat cgroup.controllers); do echo "+$c" > cgroup.subtree_control 2>/dev/null; done
  for c in $(cat cgroup.controllers); do echo "+$c" > delegated/cgroup.subtree_control 2>/dev/null; done
  export LAB_CG_DELEGATED=/sys/fs/cgroup/delegated
  if [ "$LEAF" = 1 ]; then
    # The test runs in a leaf: its cgroup has a process in it, so it cannot enable controllers for children.
    mkdir svc
    echo $$ > svc/cgroup.procs
    export LAB_CG_LEAF=1
  fi
  cd /
fi
# Everything is 10-50x slower under software emulation; the tests' waits scale with this.
: "${COMPUTERS_TEST_TIME_FACTOR:=15}"; export COMPUTERS_TEST_TIME_FACTOR

echo "LAB-BEGIN: kernel=$(uname -r) test=$TEST cgroup=$CGMODE leaf=$LEAF"
if [ -x "/lab/tests/$TEST.sh" ]; then
  /lab/tests/$TEST.sh
  rc=$?
else
  echo "lab: no such test: $TEST"
  rc=97
fi
echo "LAB-EXIT: $rc"
sync
poweroff -f
sleep 60
