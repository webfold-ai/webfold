//! What this host can enforce. Detection is read-only and cheap; the backend refuses (fails closed)
//! when a control it was told to require is missing, and reports what it found.

use std::fs;
use std::path::{Path, PathBuf};

/// How the cgroup hierarchy is mounted.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CgroupMode {
    /// No usable cgroup filesystem.
    None,
    /// cgroup v1 controllers (possibly with a controller-less unified mount beside them: "hybrid").
    V1,
    /// cgroup v2 mounted at `/sys/fs/cgroup`.
    V2,
}

/// Which cgroup limits the host can enforce for a container.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct LimitSupport {
    /// `memory.max` / `memory.limit_in_bytes`.
    pub memory: bool,
    /// Swap can be capped (`memory.swap.max` / `memory.memsw.limit_in_bytes`).
    pub swap: bool,
    /// `pids.max`.
    pub pids: bool,
    /// `cpu.max` / `cpu.cfs_quota_us`.
    pub cpu: bool,
    /// An I/O weight (`io.weight` / `blkio.weight`).
    pub io_weight: bool,
}

/// User-namespace strategy.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UserNsMode {
    /// The gateway is root: each Computer gets its own 65536-wide range of host uids, and the
    /// workload runs as an unprivileged uid inside it.
    Rootful,
    /// The gateway is unprivileged: the container's uid 0 is the gateway's own uid (no
    /// capabilities, no new privileges), because only one id can be mapped without `newuidmap`.
    Rootless,
}

/// An OCI runtime found on this host.
#[derive(Clone, Debug)]
pub struct RuntimeInfo {
    /// Absolute path of the binary.
    pub path: PathBuf,
    /// First line of `--version`.
    pub version: String,
}

/// A snapshot of host capabilities.
#[derive(Clone, Debug)]
pub struct HostCaps {
    /// Effective uid of this process.
    pub euid: u32,
    /// Strategy implied by `euid`.
    pub userns_mode: UserNsMode,
    /// The kernel allows user namespaces (`user.max_user_namespaces > 0`).
    pub userns_available: bool,
    /// cgroup layout.
    pub cgroup: CgroupMode,
    /// Where the cgroup controllers are mounted (v1: the directory holding one subdirectory per
    /// controller; v2: the unified root).
    pub cgroup_root: PathBuf,
    /// The cgroup tree can be written by this process.
    pub cgroup_writable: bool,
    /// Limits the host can enforce.
    pub limits: LimitSupport,
    /// The kernel has IPv6 (the `net.ipv6` sysctl tree exists).
    pub ipv6: bool,
    /// Path of `nft`, when installed.
    pub nft: Option<PathBuf>,
    /// The kernel has seccomp filtering.
    pub seccomp: bool,
}

impl HostCaps {
    /// Probes the host.
    pub fn detect() -> HostCaps {
        let euid = rustix::process::geteuid().as_raw();
        let userns_available =
            read_u64("/proc/sys/user/max_user_namespaces").is_some_and(|n| n > 0);
        let mountinfo = fs::read_to_string("/proc/self/mountinfo").unwrap_or_default();
        let (cgroup, cgroup_root) = detect_cgroup(&mountinfo);
        let mut limits = LimitSupport::default();
        match cgroup {
            CgroupMode::V1 => {
                // A v1 controller is available when it is mounted; some files (pids.max,
                // blkio.weight) exist only in child cgroups or under a particular I/O scheduler,
                // so the mount, plus the files the root does carry, is what can be checked.
                let mounted = v1_controllers(&mountinfo);
                let has = |ctl: &str, file: &str| {
                    mounted.iter().any(|c| c == ctl) && cgroup_root.join(ctl).join(file).exists()
                };
                limits.memory = has("memory", "memory.limit_in_bytes");
                limits.swap = has("memory", "memory.memsw.limit_in_bytes");
                limits.pids = mounted.iter().any(|c| c == "pids");
                limits.cpu = has("cpu", "cpu.cfs_quota_us");
                limits.io_weight = has("blkio", "blkio.weight") || has("blkio", "blkio.bfq.weight");
            }
            CgroupMode::V2 => {
                let ctl =
                    fs::read_to_string(cgroup_root.join("cgroup.controllers")).unwrap_or_default();
                let has = |c: &str| ctl.split_whitespace().any(|x| x == c);
                limits.memory = has("memory");
                limits.swap = limits.memory;
                limits.pids = has("pids");
                limits.cpu = has("cpu");
                limits.io_weight = has("io");
            }
            CgroupMode::None => {}
        }
        let cgroup_writable = match cgroup {
            CgroupMode::None => false,
            _ => rustix::fs::access(&cgroup_root, rustix::fs::Access::WRITE_OK).is_ok(),
        };
        HostCaps {
            euid,
            userns_mode: if euid == 0 {
                UserNsMode::Rootful
            } else {
                UserNsMode::Rootless
            },
            userns_available,
            cgroup,
            cgroup_root,
            cgroup_writable,
            limits,
            ipv6: Path::new("/proc/sys/net/ipv6").exists(),
            nft: find_binary("nft"),
            seccomp: fs::read_to_string("/proc/self/status")
                .is_ok_and(|s| s.lines().any(|l| l.starts_with("Seccomp:"))),
        }
    }

    /// Can this host enforce every limit a container needs (memory, swap, pids, cpu)? The I/O
    /// weight is best-effort and reported separately.
    pub fn can_enforce_core_limits(&self) -> Result<(), String> {
        if self.cgroup == CgroupMode::None {
            return Err("no cgroup filesystem is mounted".into());
        }
        if !self.cgroup_writable {
            return Err(format!(
                "{} is not writable by uid {} (no cgroup delegation)",
                self.cgroup_root.display(),
                self.euid
            ));
        }
        let mut missing = Vec::new();
        if !self.limits.memory {
            missing.push("memory");
        }
        if !self.limits.swap {
            missing.push("swap");
        }
        if !self.limits.pids {
            missing.push("pids");
        }
        if !self.limits.cpu {
            missing.push("cpu");
        }
        if missing.is_empty() {
            Ok(())
        } else {
            Err(format!(
                "cgroup controllers unavailable: {}",
                missing.join(", ")
            ))
        }
    }

    /// One line per fact, for logs and the operations guide.
    pub fn summary(&self) -> Vec<String> {
        vec![
            format!("euid {} ({:?} user namespace)", self.euid, self.userns_mode),
            format!("user namespaces available: {}", self.userns_available),
            format!(
                "cgroup {:?} at {} (writable: {}), limits {:?}",
                self.cgroup,
                self.cgroup_root.display(),
                self.cgroup_writable,
                self.limits
            ),
            format!(
                "ipv6: {}, nft: {:?}, seccomp: {}",
                self.ipv6, self.nft, self.seccomp
            ),
        ]
    }
}

fn read_u64(p: &str) -> Option<u64> {
    fs::read_to_string(p).ok()?.trim().parse().ok()
}

fn detect_cgroup(mountinfo: &str) -> (CgroupMode, PathBuf) {
    let root = PathBuf::from("/sys/fs/cgroup");
    let mut v1 = false;
    for line in mountinfo.lines() {
        // "... mountpoint opts - fstype source superopts"
        let Some((pre, post)) = line.split_once(" - ") else {
            continue;
        };
        let mp = pre.split_whitespace().nth(4).unwrap_or("");
        let fstype = post.split_whitespace().next().unwrap_or("");
        if fstype == "cgroup2" && mp == "/sys/fs/cgroup" {
            return (CgroupMode::V2, root);
        }
        if fstype == "cgroup" && mp.starts_with("/sys/fs/cgroup/") {
            v1 = true;
        }
    }
    if v1 {
        (CgroupMode::V1, root)
    } else {
        (CgroupMode::None, root)
    }
}

/// Controller names of the v1 hierarchies mounted under `/sys/fs/cgroup`.
fn v1_controllers(mountinfo: &str) -> Vec<String> {
    let mut out = Vec::new();
    for line in mountinfo.lines() {
        let Some((pre, post)) = line.split_once(" - ") else {
            continue;
        };
        let mp = pre.split_whitespace().nth(4).unwrap_or("");
        let mut it = post.split_whitespace();
        if it.next() != Some("cgroup") || !mp.starts_with("/sys/fs/cgroup/") {
            continue;
        }
        let supers = it.nth(1).unwrap_or("");
        out.extend(
            supers
                .split(',')
                .filter(|o| {
                    !matches!(*o, "rw" | "ro" | "relatime" | "nosuid" | "nodev" | "noexec")
                        && !o.starts_with("name=")
                })
                .map(str::to_string),
        );
    }
    out
}

/// Finds an executable on the usual administrative paths.
pub fn find_binary(name: &str) -> Option<PathBuf> {
    for dir in [
        "/usr/local/sbin",
        "/usr/local/bin",
        "/usr/sbin",
        "/usr/bin",
        "/sbin",
        "/bin",
    ] {
        let p = Path::new(dir).join(name);
        if p.is_file() {
            return Some(p);
        }
    }
    None
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;

    #[test]
    fn cgroup_layouts_are_told_apart() {
        let v2 = "35 28 0:30 / /sys/fs/cgroup rw,nosuid - cgroup2 cgroup2 rw\n";
        assert_eq!(detect_cgroup(v2).0, CgroupMode::V2);
        let hybrid = "30 29 0:26 / /sys/fs/cgroup tmpfs rw - tmpfs tmpfs rw\n\
                      31 30 0:27 / /sys/fs/cgroup/memory rw - cgroup cgroup rw,memory\n\
                      40 30 0:35 / /sys/fs/cgroup/unified rw - cgroup2 cgroup2 rw\n";
        assert_eq!(detect_cgroup(hybrid).0, CgroupMode::V1);
        assert_eq!(detect_cgroup("").0, CgroupMode::None);
    }

    #[test]
    fn v1_controllers_come_from_the_mount_options() {
        let m = "31 30 0:27 / /sys/fs/cgroup/memory rw,relatime - cgroup cgroup rw,memory\n\
                 32 30 0:28 / /sys/fs/cgroup/cpu,cpuacct rw - cgroup cgroup rw,cpu,cpuacct\n\
                 33 30 0:29 / /sys/fs/cgroup/systemd rw - cgroup cgroup rw,name=systemd\n\
                 40 30 0:35 / /sys/fs/cgroup/unified rw - cgroup2 cgroup2 rw\n";
        assert_eq!(v1_controllers(m), vec!["memory", "cpu", "cpuacct"]);
    }

    #[test]
    fn missing_controllers_are_named() {
        let mut caps = HostCaps::detect();
        caps.cgroup = CgroupMode::V1;
        caps.cgroup_writable = true;
        caps.limits = LimitSupport {
            memory: true,
            swap: false,
            pids: true,
            cpu: false,
            io_weight: false,
        };
        let e = caps.can_enforce_core_limits().unwrap_err();
        assert!(
            e.contains("swap") && e.contains("cpu") && !e.contains("pids"),
            "{e}"
        );
        caps.cgroup_writable = false;
        assert!(caps
            .can_enforce_core_limits()
            .unwrap_err()
            .contains("delegation"));
        caps.cgroup = CgroupMode::None;
        assert!(caps
            .can_enforce_core_limits()
            .unwrap_err()
            .contains("no cgroup"));
    }
}
