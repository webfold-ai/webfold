#!/bin/busybox sh
# What this kernel is and how this boot is set up. No assertions.
echo "FACT uname=$(uname -r)"
echo "FACT cmdline=$(cat /proc/cmdline)"
echo "FACT lsm=$(cat /sys/kernel/security/lsm 2>/dev/null || echo unreadable)"
echo "FACT cgroup_mounts=$(grep -E ' cgroup2? ' /proc/self/mountinfo | awk '{print $5 ":" $9}' | tr '\n' ' ')"
echo "FACT cgroup_controllers_v2=$(cat /sys/fs/cgroup/cgroup.controllers 2>/dev/null || echo none)"
echo "FACT cgroups_v1_enabled=$(tail -n +2 /proc/cgroups | awk '$4==1{printf "%s(h%s) ", $1, $2}')"
echo "FACT virtio_drivers=$(ls /sys/bus/virtio/drivers 2>/dev/null | tr '\n' ' ')"
echo "FACT cpus=$(grep -c ^processor /proc/cpuinfo)"
echo "FACT mem_kb=$(awk '/MemTotal/{print $2}' /proc/meminfo)"
echo "FACT nics=$(ls /sys/class/net | tr '\n' ' ')"
exit 0
