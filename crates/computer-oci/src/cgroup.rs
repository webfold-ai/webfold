//! Reading a container's cgroup: accounting, the limits actually in force, membership, leaks.
//!
//! The runtime creates and removes the leaf; this module only reads it (and removes what the
//! runtime left behind). Paths are derived from the cgroup path we put in the bundle, never from
//! anything the workload can influence.

use crate::host::{CgroupMode, HostCaps};
use computer_session::ResourceUsage;
use std::fs;
use std::path::{Path, PathBuf};

/// The limits the kernel reports for a leaf, for checking they are what the bundle asked for.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ObservedLimits {
    /// Memory ceiling in bytes.
    pub memory: Option<u64>,
    /// Memory plus swap ceiling in bytes (equal to `memory` means no swap).
    pub memory_swap: Option<u64>,
    /// Process ceiling.
    pub pids: Option<u64>,
    /// CPU quota per period, in microseconds, and the period.
    pub cpu_quota_us: Option<(i64, u64)>,
}

/// A view of one container's cgroup.
#[derive(Clone, Debug)]
pub struct CgroupView {
    mode: CgroupMode,
    root: PathBuf,
    rel: String,
}

fn read_u64(p: &Path) -> Option<u64> {
    let s = fs::read_to_string(p).ok()?;
    let t = s.trim();
    if t == "max" {
        return None;
    }
    t.parse().ok()
}

fn stat_field(p: &Path, key: &str) -> Option<u64> {
    fs::read_to_string(p).ok()?.lines().find_map(|l| {
        let mut it = l.split_whitespace();
        (it.next()? == key).then(|| it.next()?.parse().ok())?
    })
}

/// Counts at or above this are "unlimited" in cgroup v1.
const V1_UNLIMITED: u64 = 1 << 62;

impl CgroupView {
    /// The view of cgroup `rel` (for example `/tascloud-computers/cmp_x`).
    pub fn new(host: &HostCaps, rel: &str) -> CgroupView {
        CgroupView {
            mode: host.cgroup,
            root: host.cgroup_root.clone(),
            rel: rel.trim_start_matches('/').to_string(),
        }
    }

    fn dir(&self, controller: &str) -> PathBuf {
        match self.mode {
            CgroupMode::V1 => self.root.join(controller).join(&self.rel),
            _ => self.root.join(&self.rel),
        }
    }

    /// Every directory the leaf occupies (one per controller on v1).
    fn dirs(&self) -> Vec<PathBuf> {
        match self.mode {
            CgroupMode::V1 => ["memory", "pids", "cpu", "cpuacct", "blkio", "devices"]
                .iter()
                .map(|c| self.dir(c))
                .collect(),
            CgroupMode::V2 => vec![self.dir("")],
            CgroupMode::None => Vec::new(),
        }
    }

    /// Leaf directories that still exist.
    pub fn leftovers(&self) -> Vec<PathBuf> {
        self.dirs().into_iter().filter(|d| d.exists()).collect()
    }

    /// Removes leaf directories the runtime left behind. Fails quietly for a leaf with live
    /// processes (the kernel refuses).
    pub fn remove(&self) {
        for d in self.dirs() {
            let _ = fs::remove_dir(&d);
        }
    }

    /// Process ids in the leaf (host pid namespace).
    pub fn procs(&self) -> Vec<u32> {
        let file = match self.mode {
            CgroupMode::V1 => self.dir("pids").join("cgroup.procs"),
            _ => self.dir("").join("cgroup.procs"),
        };
        fs::read_to_string(file)
            .map(|s| s.lines().filter_map(|l| l.trim().parse().ok()).collect())
            .unwrap_or_default()
    }

    /// Kernel-reported OOM kills in the leaf.
    pub fn oom_kills(&self) -> Option<u64> {
        match self.mode {
            CgroupMode::V1 => {
                stat_field(&self.dir("memory").join("memory.oom_control"), "oom_kill")
            }
            CgroupMode::V2 => stat_field(&self.dir("").join("memory.events"), "oom_kill"),
            CgroupMode::None => None,
        }
    }

    /// A reading of what the leaf consumes and what bounds it.
    pub fn usage(&self) -> ResourceUsage {
        let mut u = ResourceUsage::default();
        match self.mode {
            CgroupMode::V1 => {
                let m = self.dir("memory");
                u.memory_bytes = read_u64(&m.join("memory.usage_in_bytes"));
                u.memory_peak_bytes = read_u64(&m.join("memory.max_usage_in_bytes"));
                u.memory_limit_bytes =
                    read_u64(&m.join("memory.limit_in_bytes")).filter(|v| *v < V1_UNLIMITED);
                let p = self.dir("pids");
                u.pids = read_u64(&p.join("pids.current"));
                u.pids_limit = read_u64(&p.join("pids.max"));
                u.cpu_usage_ns = read_u64(&self.dir("cpuacct").join("cpuacct.usage"));
                u.cpu_throttled_periods =
                    stat_field(&self.dir("cpu").join("cpu.stat"), "nr_throttled");
            }
            CgroupMode::V2 => {
                let d = self.dir("");
                u.memory_bytes = read_u64(&d.join("memory.current"));
                u.memory_peak_bytes = read_u64(&d.join("memory.peak"));
                u.memory_limit_bytes = read_u64(&d.join("memory.max"));
                u.pids = read_u64(&d.join("pids.current"));
                u.pids_limit = read_u64(&d.join("pids.max"));
                u.cpu_usage_ns =
                    stat_field(&d.join("cpu.stat"), "usage_usec").map(|us| us.saturating_mul(1000));
                u.cpu_throttled_periods = stat_field(&d.join("cpu.stat"), "nr_throttled");
            }
            CgroupMode::None => {}
        }
        u.oom_kills = self.oom_kills();
        u
    }

    /// The limits the kernel holds for the leaf.
    pub fn observed_limits(&self) -> ObservedLimits {
        let mut o = ObservedLimits::default();
        match self.mode {
            CgroupMode::V1 => {
                let m = self.dir("memory");
                o.memory = read_u64(&m.join("memory.limit_in_bytes")).filter(|v| *v < V1_UNLIMITED);
                o.memory_swap =
                    read_u64(&m.join("memory.memsw.limit_in_bytes")).filter(|v| *v < V1_UNLIMITED);
                o.pids = read_u64(&self.dir("pids").join("pids.max"));
                let c = self.dir("cpu");
                let quota = fs::read_to_string(c.join("cpu.cfs_quota_us"))
                    .ok()
                    .and_then(|s| s.trim().parse::<i64>().ok());
                let period = read_u64(&c.join("cpu.cfs_period_us"));
                o.cpu_quota_us = quota.zip(period);
            }
            CgroupMode::V2 => {
                let d = self.dir("");
                o.memory = read_u64(&d.join("memory.max"));
                // v2 reports the swap ceiling alone; memory + swap equals memory when it is zero.
                o.memory_swap = match (read_u64(&d.join("memory.swap.max")), o.memory) {
                    (Some(swap), Some(mem)) => Some(mem + swap),
                    _ => None,
                };
                o.pids = read_u64(&d.join("pids.max"));
                o.cpu_quota_us = fs::read_to_string(d.join("cpu.max")).ok().and_then(|s| {
                    let mut it = s.split_whitespace();
                    let q = it.next()?;
                    let p: u64 = it.next()?.parse().ok()?;
                    let q: i64 = if q == "max" { -1 } else { q.parse().ok()? };
                    Some((q, p))
                });
            }
            CgroupMode::None => {}
        }
        o
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;
    use crate::host::LimitSupport;

    fn host(mode: CgroupMode, root: &Path) -> HostCaps {
        let mut h = HostCaps::detect();
        h.cgroup = mode;
        h.cgroup_root = root.to_path_buf();
        h.limits = LimitSupport::default();
        h
    }

    fn put(dir: &Path, file: &str, text: &str) {
        fs::create_dir_all(dir).unwrap();
        fs::write(dir.join(file), text).unwrap();
    }

    #[test]
    fn v1_files_are_read_with_the_right_units() {
        let d = tempfile::tempdir().unwrap();
        let r = d.path();
        let leaf = "tc/cmp_x";
        put(
            &r.join("memory").join(leaf),
            "memory.usage_in_bytes",
            "1048576\n",
        );
        put(
            &r.join("memory").join(leaf),
            "memory.max_usage_in_bytes",
            "2097152\n",
        );
        put(
            &r.join("memory").join(leaf),
            "memory.limit_in_bytes",
            "268435456\n",
        );
        put(
            &r.join("memory").join(leaf),
            "memory.memsw.limit_in_bytes",
            "268435456\n",
        );
        put(
            &r.join("memory").join(leaf),
            "memory.oom_control",
            "oom_kill_disable 0\nunder_oom 0\noom_kill 3\n",
        );
        put(&r.join("pids").join(leaf), "pids.current", "7\n");
        put(&r.join("pids").join(leaf), "pids.max", "64\n");
        put(&r.join("pids").join(leaf), "cgroup.procs", "100\n101\n");
        put(&r.join("cpuacct").join(leaf), "cpuacct.usage", "123456\n");
        put(
            &r.join("cpu").join(leaf),
            "cpu.stat",
            "nr_periods 10\nnr_throttled 2\nthrottled_time 5\n",
        );
        put(&r.join("cpu").join(leaf), "cpu.cfs_quota_us", "200000\n");
        put(&r.join("cpu").join(leaf), "cpu.cfs_period_us", "100000\n");
        let v = CgroupView::new(&host(CgroupMode::V1, r), "/tc/cmp_x");
        let u = v.usage();
        assert_eq!(u.memory_bytes, Some(1_048_576));
        assert_eq!(u.memory_peak_bytes, Some(2_097_152));
        assert_eq!(u.memory_limit_bytes, Some(268_435_456));
        assert_eq!((u.pids, u.pids_limit), (Some(7), Some(64)));
        assert_eq!(u.cpu_usage_ns, Some(123_456));
        assert_eq!(u.cpu_throttled_periods, Some(2));
        assert_eq!(u.oom_kills, Some(3));
        assert_eq!(v.procs(), vec![100, 101]);
        let l = v.observed_limits();
        assert_eq!(l.memory, l.memory_swap);
        assert_eq!(l.cpu_quota_us, Some((200_000, 100_000)));
        assert_eq!(v.leftovers().len(), 4);
        v.remove(); // non-empty dirs (files inside) cannot be rmdir'd: they stay
        assert_eq!(v.leftovers().len(), 4);
    }

    #[test]
    fn v1_unlimited_memory_is_reported_as_none() {
        let d = tempfile::tempdir().unwrap();
        put(
            &d.path().join("memory/a"),
            "memory.limit_in_bytes",
            "9223372036854771712\n",
        );
        let v = CgroupView::new(&host(CgroupMode::V1, d.path()), "a");
        assert_eq!(v.usage().memory_limit_bytes, None);
        assert_eq!(v.observed_limits().memory, None);
    }

    #[test]
    fn v2_files_are_read() {
        let d = tempfile::tempdir().unwrap();
        let leaf = d.path().join("tc/cmp_x");
        put(&leaf, "memory.current", "4096\n");
        put(&leaf, "memory.peak", "8192\n");
        put(&leaf, "memory.max", "1000\n");
        put(&leaf, "memory.swap.max", "0\n");
        put(
            &leaf,
            "memory.events",
            "low 0\nhigh 0\nmax 4\noom 1\noom_kill 1\n",
        );
        put(&leaf, "pids.max", "max\n");
        put(&leaf, "cpu.stat", "usage_usec 77\nnr_throttled 1\n");
        put(&leaf, "cpu.max", "200000 100000\n");
        let v = CgroupView::new(&host(CgroupMode::V2, d.path()), "tc/cmp_x");
        let u = v.usage();
        assert_eq!(
            (u.memory_bytes, u.memory_peak_bytes),
            (Some(4096), Some(8192))
        );
        assert_eq!(u.cpu_usage_ns, Some(77_000));
        assert_eq!(u.oom_kills, Some(1));
        assert_eq!(u.pids_limit, None, "max means no ceiling");
        let l = v.observed_limits();
        assert_eq!((l.memory, l.memory_swap), (Some(1000), Some(1000)));
        assert_eq!(l.cpu_quota_us, Some((200_000, 100_000)));
    }

    #[test]
    fn a_missing_leaf_reads_as_unknown_not_zero() {
        let d = tempfile::tempdir().unwrap();
        let v = CgroupView::new(&host(CgroupMode::V1, d.path()), "gone");
        assert_eq!(v.usage(), ResourceUsage::default());
        assert!(v.procs().is_empty());
        assert!(v.leftovers().is_empty());
    }
}
