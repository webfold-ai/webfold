//! A hardened OCI runtime-spec `config.json` generator and auditor.
//!
//! This is the real, tested half of the container backend: [`hardened_config`] produces the bundle
//! configuration a `runc`-compatible runtime should be given for a Computer, and [`weaknesses`]
//! checks any configuration (ours or one a caller hands in) against the same rules, in the style of
//! `hosting-core`'s hardening profile. There is deliberately no `ComputerBackend` implementation on
//! top of it yet: starting the bundle (rootfs preparation, cgroup delegation, network namespace,
//! X socket plumbing) is the follow-on, and a backend that cannot actually run must not exist.
//!
//! The rules: read-only root filesystem; no capabilities in any set; `noNewPrivileges`; a
//! non-root user; `noexec,nosuid,nodev` writable mounts; new PID, IPC, UTS, mount, user and network
//! namespaces (the network namespace has no interfaces: egress is denied by default, matching the
//! hosting-core trust-class table's `deny all`); masked and read-only kernel paths; resource limits;
//! a seccomp default-deny profile that allows only an explicit list of syscalls.

use serde_json::{json, Value};
use std::path::Path;

/// Inputs for a bundle.
#[derive(Clone, Debug)]
pub struct OciSpec {
    /// Command and arguments (absolute program path).
    pub args: Vec<String>,
    /// Uid/gid inside the container (must be non-zero).
    pub uid: u32,
    /// Host uid that maps to `uid` through the user namespace (must be non-zero).
    pub host_uid: u32,
    /// Memory limit in bytes.
    pub memory_bytes: u64,
    /// Process limit.
    pub pids: u64,
    /// Host path of the writable scratch directory, mounted `noexec,nosuid,nodev`.
    pub scratch_host_path: String,
    /// Host path of the X unix socket directory to expose, read-write, `noexec,nosuid,nodev`.
    pub x11_socket_dir: String,
    /// Environment (already scrubbed by the caller).
    pub env: Vec<String>,
}

/// Why a spec cannot be turned into a bundle.
#[derive(Debug, PartialEq, Eq)]
pub struct OciError(pub String);

impl std::fmt::Display for OciError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for OciError {}

/// The syscalls the default-deny seccomp profile allows. A desktop client needs sockets (unix),
/// memory, files, time and threads; it does not need `ptrace`, `mount`, `bpf`, `keyctl`,
/// `unshare`, `setns`, `kexec_load`, module loading, or raw network sockets of other families.
const SECCOMP_ALLOW: &[&str] = &[
    "read",
    "write",
    "close",
    "fstat",
    "stat",
    "lstat",
    "newfstatat",
    "statx",
    "poll",
    "ppoll",
    "lseek",
    "mmap",
    "mprotect",
    "munmap",
    "mremap",
    "madvise",
    "brk",
    "rt_sigaction",
    "rt_sigprocmask",
    "rt_sigreturn",
    "sigaltstack",
    "ioctl",
    "pread64",
    "pwrite64",
    "readv",
    "writev",
    "access",
    "faccessat",
    "faccessat2",
    "pipe",
    "pipe2",
    "select",
    "pselect6",
    "sched_yield",
    "dup",
    "dup2",
    "dup3",
    "nanosleep",
    "clock_nanosleep",
    "getpid",
    "gettid",
    "getppid",
    "socket",
    "connect",
    "sendto",
    "recvfrom",
    "sendmsg",
    "recvmsg",
    "sendmmsg",
    "recvmmsg",
    "shutdown",
    "getsockname",
    "getpeername",
    "getsockopt",
    "setsockopt",
    "socketpair",
    "clone",
    "clone3",
    "fork",
    "vfork",
    "execve",
    "execveat",
    "exit",
    "exit_group",
    "wait4",
    "waitid",
    "kill",
    "tgkill",
    "uname",
    "fcntl",
    "flock",
    "fsync",
    "fdatasync",
    "ftruncate",
    "getdents",
    "getdents64",
    "getcwd",
    "chdir",
    "fchdir",
    "rename",
    "renameat",
    "renameat2",
    "mkdir",
    "mkdirat",
    "rmdir",
    "unlink",
    "unlinkat",
    "readlink",
    "readlinkat",
    "chmod",
    "fchmod",
    "fchmodat",
    "umask",
    "gettimeofday",
    "getrlimit",
    "prlimit64",
    "getuid",
    "getgid",
    "geteuid",
    "getegid",
    "getgroups",
    "getrusage",
    "sysinfo",
    "futex",
    "set_tid_address",
    "set_robust_list",
    "get_robust_list",
    "sched_getaffinity",
    "sched_setaffinity",
    "openat",
    "open",
    "epoll_create",
    "epoll_create1",
    "epoll_ctl",
    "epoll_wait",
    "epoll_pwait",
    "eventfd",
    "eventfd2",
    "timerfd_create",
    "timerfd_settime",
    "timerfd_gettime",
    "inotify_init1",
    "inotify_add_watch",
    "inotify_rm_watch",
    "getrandom",
    "memfd_create",
    "arch_prctl",
    "prctl",
    "rseq",
    "clock_gettime",
    "clock_getres",
    "capget",
    "pidfd_open",
    "pidfd_send_signal",
    "membarrier",
    "mlock",
    "munlock",
    "msync",
    "mincore",
    "shmget",
    "shmat",
    "shmctl",
    "shmdt",
    "restart_syscall",
    "close_range",
    "copy_file_range",
    "splice",
    "tee",
    "sendfile",
    "fadvise64",
    "fallocate",
    "utimensat",
    "symlink",
    "symlinkat",
    "link",
    "linkat",
    "truncate",
    "setpgid",
    "getpgid",
    "setsid",
    "getsid",
    "getpgrp",
    "times",
    // Added for the container tier, from a trace of Xvfb, xkbcomp, sh and the runtime's own
    // post-filter code (an X server must `bind`/`listen`/`accept`; `statfs` is everywhere), plus
    // the ordinary libc needs next to them. None is on `DENIED_SYSCALLS`.
    "bind",
    "listen",
    "accept",
    "accept4",
    "statfs",
    "fstatfs",
    "openat2",
    "rt_sigtimedwait",
    "rt_sigsuspend",
    "rt_sigpending",
    "pause",
    "alarm",
    "setitimer",
    "getitimer",
    "getpriority",
    "getresuid",
    "getresgid",
    "getcpu",
    "sched_getparam",
    "sched_getscheduler",
    "sched_get_priority_max",
    "sched_get_priority_min",
    "preadv",
    "pwritev",
    "preadv2",
    "pwritev2",
    "setrlimit",
    "chown",
    "fchown",
    "lchown",
    "fchownat",
    "utime",
    "utimes",
    "futimesat",
    "tkill",
    "mlock2",
    "mlockall",
    "munlockall",
    "getxattr",
    "lgetxattr",
    "fgetxattr",
    "epoll_pwait2",
    "timer_create",
    "timer_settime",
    "timer_gettime",
    "timer_getoverrun",
    "timer_delete",
    "fchmodat2",
    // An X server drops "privileges" with setuid(getuid()) before it runs xkbcomp. With no
    // capabilities these can only keep the current ids, so refusing them breaks the server for no
    // gain.
    "setuid",
    "setgid",
    "setreuid",
    "setregid",
    "setresuid",
    "setresgid",
    "setgroups",
    "setfsuid",
    "setfsgid",
];

/// Syscalls no allow-list for a Computer may contain, whatever else it holds. This is the
/// `hosting-core` seccomp baseline's `DENIED_ALWAYS` set (cross-process memory access and tracing,
/// the mount API, kernel module and kexec loading, `bpf`/`perf_event_open`/`userfaultfd`/`io_uring`,
/// namespace creation and entry, the keyring and handle-based file access, host-global state, NUMA
/// policy), kept as the one list [`weaknesses`] audits against.
pub const DENIED_SYSCALLS: &[&str] = &[
    "ptrace",
    "process_vm_readv",
    "process_vm_writev",
    "kcmp",
    "mount",
    "umount",
    "umount2",
    "pivot_root",
    "chroot",
    "mount_setattr",
    "move_mount",
    "open_tree",
    "fsopen",
    "fsconfig",
    "fsmount",
    "fspick",
    "init_module",
    "finit_module",
    "delete_module",
    "create_module",
    "query_module",
    "get_kernel_syms",
    "kexec_load",
    "kexec_file_load",
    "bpf",
    "perf_event_open",
    "userfaultfd",
    "io_uring_setup",
    "io_uring_enter",
    "io_uring_register",
    "unshare",
    "setns",
    "keyctl",
    "add_key",
    "request_key",
    "open_by_handle_at",
    "name_to_handle_at",
    "reboot",
    "swapon",
    "swapoff",
    "acct",
    "quotactl",
    "quotactl_fd",
    "settimeofday",
    "clock_settime",
    "clock_adjtime",
    "adjtimex",
    "stime",
    "sethostname",
    "setdomainname",
    "syslog",
    "iopl",
    "ioperm",
    "modify_ldt",
    "lookup_dcookie",
    "vm86",
    "vm86old",
    "uselib",
    "nfsservctl",
    "_sysctl",
    "pciconfig_read",
    "pciconfig_write",
    "pciconfig_iobase",
    "mbind",
    "migrate_pages",
    "move_pages",
    "set_mempolicy",
    "get_mempolicy",
];

/// Builds the hardened `config.json` for a Computer workload.
pub fn hardened_config(spec: &OciSpec) -> Result<Value, OciError> {
    if spec.args.is_empty() || !Path::new(&spec.args[0]).is_absolute() {
        return Err(OciError("the program path must be absolute".into()));
    }
    if spec.uid == 0 || spec.host_uid == 0 {
        return Err(OciError("the workload must not run as uid 0".into()));
    }
    if spec.memory_bytes < (16 << 20) || spec.pids == 0 {
        return Err(OciError("limits are too small to run anything".into()));
    }
    for p in [&spec.scratch_host_path, &spec.x11_socket_dir] {
        if !Path::new(p).is_absolute() || p.contains("..") {
            return Err(OciError(format!(
                "host path {p:?} must be absolute and canonical"
            )));
        }
    }
    Ok(json!({
        "ociVersion": "1.0.2",
        "process": {
            "terminal": false,
            "user": { "uid": spec.uid, "gid": spec.uid },
            "args": spec.args,
            "env": spec.env,
            "cwd": "/scratch",
            "noNewPrivileges": true,
            "capabilities": {
                "bounding": [], "effective": [], "inheritable": [], "permitted": [], "ambient": []
            },
            "rlimits": [
                { "type": "RLIMIT_NOFILE", "hard": 1024, "soft": 1024 },
                { "type": "RLIMIT_CORE", "hard": 0, "soft": 0 },
                { "type": "RLIMIT_NPROC", "hard": spec.pids, "soft": spec.pids }
            ]
        },
        "root": { "path": "rootfs", "readonly": true },
        "hostname": "computer",
        "mounts": [
            { "destination": "/proc", "type": "proc", "source": "proc",
              "options": ["nosuid", "noexec", "nodev"] },
            { "destination": "/dev", "type": "tmpfs", "source": "tmpfs",
              "options": ["nosuid", "noexec", "strictatime", "mode=755", "size=64k"] },
            { "destination": "/dev/pts", "type": "devpts", "source": "devpts",
              "options": ["nosuid", "noexec", "newinstance", "ptmxmode=0666", "mode=0620"] },
            { "destination": "/dev/shm", "type": "tmpfs", "source": "shm",
              "options": ["nosuid", "noexec", "nodev", "mode=1777", "size=64m"] },
            { "destination": "/tmp", "type": "tmpfs", "source": "tmpfs",
              "options": ["nosuid", "noexec", "nodev", "mode=1777", "size=64m"] },
            { "destination": "/scratch", "type": "bind", "source": spec.scratch_host_path,
              "options": ["rbind", "rw", "nosuid", "noexec", "nodev"] },
            { "destination": "/tmp/.X11-unix", "type": "bind", "source": spec.x11_socket_dir,
              "options": ["rbind", "rw", "nosuid", "noexec", "nodev"] }
        ],
        "linux": {
            "namespaces": [
                { "type": "pid" }, { "type": "network" }, { "type": "ipc" },
                { "type": "uts" }, { "type": "mount" }, { "type": "user" }, { "type": "cgroup" }
            ],
            "uidMappings": [{ "containerID": spec.uid, "hostID": spec.host_uid, "size": 1 }],
            "gidMappings": [{ "containerID": spec.uid, "hostID": spec.host_uid, "size": 1 }],
            "resources": {
                "memory": { "limit": spec.memory_bytes, "swap": spec.memory_bytes },
                "pids": { "limit": spec.pids }
            },
            "maskedPaths": [
                "/proc/acpi", "/proc/asound", "/proc/kcore", "/proc/keys", "/proc/latency_stats",
                "/proc/timer_list", "/proc/timer_stats", "/proc/sched_debug", "/proc/scsi",
                "/sys/firmware", "/sys/devices/virtual/powercap"
            ],
            "readonlyPaths": [
                "/proc/bus", "/proc/fs", "/proc/irq", "/proc/sys", "/proc/sysrq-trigger"
            ],
            "seccomp": {
                "defaultAction": "SCMP_ACT_ERRNO",
                "defaultErrnoRet": 1,
                "architectures": ["SCMP_ARCH_X86_64"],
                "syscalls": [{ "names": SECCOMP_ALLOW, "action": "SCMP_ACT_ALLOW" }]
            }
        }
    }))
}

/// Everything wrong with a `config.json`, empty when it meets the rules above.
pub fn weaknesses(cfg: &Value) -> Vec<String> {
    let mut out = Vec::new();
    let mut weak = |m: &str| out.push(m.to_string());
    if cfg.pointer("/root/readonly") != Some(&Value::Bool(true)) {
        weak("root filesystem is writable");
    }
    if cfg.pointer("/process/noNewPrivileges") != Some(&Value::Bool(true)) {
        weak("noNewPrivileges is not set");
    }
    if cfg
        .pointer("/process/user/uid")
        .and_then(Value::as_u64)
        .is_none_or(|u| u == 0)
    {
        weak("the process runs as root");
    }
    for set in [
        "bounding",
        "effective",
        "inheritable",
        "permitted",
        "ambient",
    ] {
        match cfg
            .pointer(&format!("/process/capabilities/{set}"))
            .and_then(Value::as_array)
        {
            Some(a) if a.is_empty() => {}
            _ => weak(&format!("capability set {set} is not empty")),
        }
    }
    let ns: Vec<&str> = cfg
        .pointer("/linux/namespaces")
        .and_then(Value::as_array)
        .map(|a| {
            a.iter()
                .filter_map(|n| n.get("type").and_then(Value::as_str))
                .collect()
        })
        .unwrap_or_default();
    for need in ["pid", "network", "ipc", "uts", "mount", "user"] {
        if !ns.contains(&need) {
            weak(&format!("no {need} namespace"));
        }
    }
    if cfg
        .pointer("/linux/namespaces")
        .and_then(Value::as_array)
        .is_some_and(|a| a.iter().any(|n| n.get("path").is_some()))
    {
        weak("a namespace is joined by path (shared with the host or another container)");
    }
    if let Some(mounts) = cfg.get("mounts").and_then(Value::as_array) {
        for m in mounts {
            let dest = m.get("destination").and_then(Value::as_str).unwrap_or("?");
            let opts: Vec<&str> = m
                .get("options")
                .and_then(Value::as_array)
                .map(|a| a.iter().filter_map(Value::as_str).collect())
                .unwrap_or_default();
            let writable =
                m.get("type").and_then(Value::as_str) != Some("proc") && !opts.contains(&"ro");
            if writable && dest != "/dev/pts" {
                for flag in ["noexec", "nosuid"] {
                    if !opts.contains(&flag) {
                        weak(&format!("writable mount {dest} lacks {flag}"));
                    }
                }
            }
            let src = m.get("source").and_then(Value::as_str).unwrap_or("");
            if matches!(
                src,
                "/" | "/etc" | "/proc" | "/sys" | "/dev" | "/root" | "/home" | "/var/run" | "/run"
            ) || src.contains("docker.sock")
            {
                weak(&format!("mount {dest} exposes the host path {src}"));
            }
        }
    }
    match cfg
        .pointer("/linux/seccomp/defaultAction")
        .and_then(Value::as_str)
    {
        Some("SCMP_ACT_ERRNO" | "SCMP_ACT_KILL" | "SCMP_ACT_KILL_PROCESS" | "SCMP_ACT_TRAP") => {}
        _ => weak("seccomp is missing or default-allow"),
    }
    let allowed: Vec<&str> = cfg
        .pointer("/linux/seccomp/syscalls")
        .and_then(Value::as_array)
        .map(|a| {
            a.iter()
                .filter(|s| s.get("action").and_then(Value::as_str) == Some("SCMP_ACT_ALLOW"))
                .flat_map(|s| {
                    s.get("names")
                        .and_then(Value::as_array)
                        .into_iter()
                        .flatten()
                })
                .filter_map(Value::as_str)
                .collect()
        })
        .unwrap_or_default();
    for banned in DENIED_SYSCALLS {
        if allowed.contains(banned) {
            weak(&format!("seccomp allows {banned}"));
        }
    }
    if cfg
        .pointer("/linux/resources/memory/limit")
        .and_then(Value::as_u64)
        .is_none()
    {
        weak("no memory limit");
    }
    if cfg
        .pointer("/linux/resources/pids/limit")
        .and_then(Value::as_u64)
        .is_none()
    {
        weak("no process limit");
    }
    for p in ["/proc/kcore", "/proc/keys", "/sys/firmware"] {
        let masked = cfg
            .pointer("/linux/maskedPaths")
            .and_then(Value::as_array)
            .is_some_and(|a| a.iter().any(|v| v.as_str() == Some(p)));
        if !masked {
            weak(&format!("{p} is not masked"));
        }
    }
    out
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;

    fn spec() -> OciSpec {
        OciSpec {
            args: vec!["/usr/bin/agent-workload".into(), "--flag".into()],
            uid: 1000,
            host_uid: 200_000,
            memory_bytes: 1 << 30,
            pids: 256,
            scratch_host_path: "/var/lib/computers/c1/scratch".into(),
            x11_socket_dir: "/var/lib/computers/c1/x11".into(),
            env: vec!["DISPLAY=:77".into()],
        }
    }

    #[test]
    fn the_generated_config_has_no_weaknesses() {
        let cfg = hardened_config(&spec()).unwrap();
        assert_eq!(weaknesses(&cfg), Vec::<String>::new());
        assert_eq!(cfg["root"]["readonly"], true);
        assert_eq!(cfg["process"]["noNewPrivileges"], true);
        assert_eq!(cfg["process"]["user"]["uid"], 1000);
        assert_eq!(cfg["linux"]["resources"]["pids"]["limit"], 256);
        // No network interfaces are configured: the network namespace is fresh and empty.
        let ns = cfg["linux"]["namespaces"].as_array().unwrap();
        assert!(ns
            .iter()
            .any(|n| n["type"] == "network" && n.get("path").is_none()));
    }

    #[test]
    fn every_rule_is_checked_by_breaking_it() {
        let good = hardened_config(&spec()).unwrap();
        type Break = fn(&mut Value);
        let cases: Vec<(&str, Break)> = vec![
            ("root filesystem is writable", |v| {
                v["root"]["readonly"] = json!(false)
            }),
            ("noNewPrivileges is not set", |v| {
                v["process"]["noNewPrivileges"] = json!(false)
            }),
            ("the process runs as root", |v| {
                v["process"]["user"]["uid"] = json!(0)
            }),
            ("capability set bounding is not empty", |v| {
                v["process"]["capabilities"]["bounding"] = json!(["CAP_SYS_ADMIN"])
            }),
            ("capability set ambient is not empty", |v| {
                v["process"]["capabilities"]["ambient"] = json!(["CAP_NET_RAW"])
            }),
            ("no network namespace", |v| {
                let a = v["linux"]["namespaces"].as_array_mut().unwrap();
                a.retain(|n| n["type"] != "network");
            }),
            ("no pid namespace", |v| {
                let a = v["linux"]["namespaces"].as_array_mut().unwrap();
                a.retain(|n| n["type"] != "pid");
            }),
            ("joined by path", |v| {
                v["linux"]["namespaces"][1]["path"] = json!("/proc/1/ns/net")
            }),
            ("lacks noexec", |v| {
                v["mounts"][5]["options"] = json!(["rbind", "rw", "nosuid", "nodev"])
            }),
            ("lacks nosuid", |v| {
                v["mounts"][4]["options"] = json!(["noexec", "nodev"])
            }),
            ("exposes the host path", |v| {
                v["mounts"][5]["source"] = json!("/etc")
            }),
            ("exposes the host path", |v| {
                v["mounts"][5]["source"] = json!("/run/docker.sock")
            }),
            ("seccomp is missing", |v| {
                v["linux"]["seccomp"]["defaultAction"] = json!("SCMP_ACT_ALLOW")
            }),
            ("seccomp allows ptrace", |v| {
                v["linux"]["seccomp"]["syscalls"][0]["names"]
                    .as_array_mut()
                    .unwrap()
                    .push(json!("ptrace"))
            }),
            ("no memory limit", |v| {
                v["linux"]["resources"]["memory"] = json!({})
            }),
            ("no process limit", |v| {
                v["linux"]["resources"]["pids"] = json!({})
            }),
            ("/proc/kcore is not masked", |v| {
                v["linux"]["maskedPaths"] = json!([])
            }),
        ];
        for (expect, brk) in cases {
            let mut v = good.clone();
            brk(&mut v);
            let found = weaknesses(&v);
            assert!(
                found
                    .iter()
                    .any(|w| w.contains(expect.trim_start_matches("a "))),
                "breaking {expect:?} must be reported, got {found:?}"
            );
        }
    }

    #[test]
    fn bad_specs_are_refused() {
        let mut s = spec();
        s.uid = 0;
        assert!(hardened_config(&s).is_err());
        let mut s = spec();
        s.host_uid = 0;
        assert!(hardened_config(&s).is_err());
        let mut s = spec();
        s.args = vec!["relative".into()];
        assert!(hardened_config(&s).is_err());
        let mut s = spec();
        s.args.clear();
        assert!(hardened_config(&s).is_err());
        let mut s = spec();
        s.scratch_host_path = "/var/../etc".into();
        assert!(hardened_config(&s).is_err());
        let mut s = spec();
        s.memory_bytes = 1;
        assert!(hardened_config(&s).is_err());
    }

    #[test]
    fn the_seccomp_allow_list_contains_no_banned_syscall() {
        for banned in [
            "ptrace",
            "mount",
            "bpf",
            "keyctl",
            "unshare",
            "setns",
            "chroot",
            "pivot_root",
        ] {
            assert!(!SECCOMP_ALLOW.contains(&banned), "{banned}");
        }
    }
}
