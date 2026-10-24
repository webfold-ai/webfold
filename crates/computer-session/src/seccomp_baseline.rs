//! The platform seccomp baseline for customer workloads, as data.
//!
//! The baseline is a **denylist over a default-allow filter**. That is a recorded
//! decision, not an oversight: the platform cannot know the syscall set of an
//! arbitrary customer binary, and an allowlist that has not been validated
//! against the real workload turns into an outage (or into an "unconfined"
//! override that is worse than the denylist). The guest kernel is already behind a
//! hardware boundary for every class that runs hostile code (`trust.rs`), so this
//! filter reduces the guest kernel's reachable attack surface and removes the
//! specific syscalls a web-shell post-exploitation chain needs; it is not the
//! tenant boundary. Known recipes (PHP-FPM, static servers) can move to an
//! allowlist once one has been captured and replayed against the real binary;
//! that is listed as residual work in the decision record.
//!
//! Two properties matter and are tested:
//!
//! 1. **Everything a web shell needs to escalate or pivot is denied**:
//!    `ptrace`, `mount` and friends, kernel-module loading, `bpf`,
//!    `userfaultfd`, `unshare`/`setns`, namespace-creating `clone` flags,
//!    raw/packet/vsock/alg sockets, `kexec`, clock changes.
//! 2. **The noexec data volume cannot be bypassed from inside the guest**:
//!    `memfd_create` + `execveat(fd, "", AT_EMPTY_PATH)` is the standard
//!    fileless-execution route around a `noexec` mount, so both are denied unless
//!    the recorded override [`crate::hardening::Control::NoMemfdCreate`] exists.
//!    Write+execute mappings (`mmap`/`mprotect` with `PROT_WRITE|PROT_EXEC`) are
//!    denied unless [`crate::hardening::Control::NoWxMappings`] is overridden.
//!    A filter that blocks only *simultaneous* W+X does not stop a process that
//!    maps RW, writes, then `mprotect`s RX; that residual is stated in the decision
//!    record, not hidden here.
//!
//! seccomp cannot filter by path, so "deny `execve` from the data volume and
//! `/tmp`" is **not** a seccomp rule: it is the `noexec` mount flag
//! ([`crate::hardening::MountFlags`]), which the kernel applies to `execve`,
//! `execveat` and `mmap(PROT_EXEC)` alike. The OCI renderer in `sandbox-oci`
//! emits both.

use std::collections::BTreeSet;

use serde::{Deserialize, Serialize};

/// `EPERM`.
pub const EPERM: u32 = 1;
/// `ENOSYS`: returned for `clone3`, whose flags live in a struct seccomp cannot
/// read, so libc falls back to `clone` where the namespace flags are filterable.
pub const ENOSYS: u32 = 38;

/// What happens to a matching syscall.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Action {
    /// Fail the call with this errno.
    Errno(u32),
}

/// Comparison operator for an argument condition (OCI `SCMP_CMP_*`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ArgOp {
    /// `arg == value`.
    Eq,
    /// `(arg & value) == value_two`.
    MaskedEq,
}

impl ArgOp {
    /// The OCI runtime-spec name.
    #[must_use]
    pub fn oci_name(self) -> &'static str {
        match self {
            Self::Eq => "SCMP_CMP_EQ",
            Self::MaskedEq => "SCMP_CMP_MASKED_EQ",
        }
    }
}

/// One argument condition.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ArgCond {
    /// Argument index (0-5).
    pub index: u32,
    /// Compared value (the mask for [`ArgOp::MaskedEq`]).
    pub value: u64,
    /// Second value (the expected masked result for [`ArgOp::MaskedEq`]).
    pub value_two: u64,
    /// Operator.
    pub op: ArgOp,
}

/// One filter rule: these syscalls, optionally only with these argument values.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Rule {
    /// Syscall names. A name unknown to the architecture is skipped by the runtime.
    pub names: Vec<&'static str>,
    /// What to do on a match.
    pub action: Action,
    /// All conditions must hold (AND). Empty means unconditional.
    pub args: Vec<ArgCond>,
    /// Why the rule exists (kept for the decision record and for the rendered profile's audit).
    pub why: &'static str,
}

/// Architectures the filter is installed for. x32 and 32-bit x86/ARM are listed so a process
/// cannot reach a denied syscall through another ABI's numbering.
pub const ARCHITECTURES: [&str; 5] = [
    "SCMP_ARCH_X86_64",
    "SCMP_ARCH_X86",
    "SCMP_ARCH_X32",
    "SCMP_ARCH_AARCH64",
    "SCMP_ARCH_ARM",
];

/// Syscalls denied unconditionally by the baseline.
pub const DENIED_ALWAYS: &[(&str, &[&str])] = &[
    (
        "cross-process memory access and tracing (web-shell to sibling-process pivot)",
        &["ptrace", "process_vm_readv", "process_vm_writev", "kcmp"],
    ),
    (
        "mount API (remounting a noexec volume exec, binding over the read-only rootfs)",
        &[
            "mount", "umount", "umount2", "pivot_root", "chroot", "mount_setattr", "move_mount",
            "open_tree", "fsopen", "fsconfig", "fsmount", "fspick",
        ],
    ),
    (
        "kernel module and kexec loading",
        &[
            "init_module", "finit_module", "delete_module", "create_module", "query_module",
            "get_kernel_syms", "kexec_load", "kexec_file_load",
        ],
    ),
    (
        "kernel attack surface with a record of local privilege escalation and no use in a web workload",
        &["bpf", "perf_event_open", "userfaultfd", "io_uring_setup", "io_uring_enter", "io_uring_register"],
    ),
    (
        "namespace creation and entry",
        &["unshare", "setns"],
    ),
    (
        "kernel keyring and handle-based file access (container escape primitives)",
        &["keyctl", "add_key", "request_key", "open_by_handle_at", "name_to_handle_at"],
    ),
    (
        "host-global state: reboot, swap, accounting, quotas, time, hostname, I/O ports, kernel log",
        &[
            "reboot", "swapon", "swapoff", "acct", "quotactl", "quotactl_fd", "settimeofday",
            "clock_settime", "clock_adjtime", "adjtimex", "stime", "sethostname", "setdomainname",
            "syslog", "iopl", "ioperm", "modify_ldt", "lookup_dcookie", "vm86", "vm86old",
            "uselib", "nfsservctl", "_sysctl", "pciconfig_read", "pciconfig_write", "pciconfig_iobase",
        ],
    ),
    (
        "NUMA policy syscalls (cross-tenant side channel and kernel bug surface; no use here)",
        &["mbind", "migrate_pages", "move_pages", "set_mempolicy", "get_mempolicy"],
    ),
];

/// `clone(2)` namespace flags (`CLONE_NEWNS|NEWCGROUP|NEWUTS|NEWIPC|NEWUSER|NEWPID|NEWNET`).
pub const CLONE_NS_FLAGS: [u64; 7] = [
    0x0002_0000, // CLONE_NEWNS
    0x0200_0000, // CLONE_NEWCGROUP
    0x0400_0000, // CLONE_NEWUTS
    0x0800_0000, // CLONE_NEWIPC
    0x1000_0000, // CLONE_NEWUSER
    0x2000_0000, // CLONE_NEWPID
    0x4000_0000, // CLONE_NEWNET
];

/// Socket families a web workload never needs and an attacker wants: packet (raw capture and
/// injection), vsock (guest to host channel), alg (kernel crypto API LPE history), key.
pub const DENIED_SOCKET_FAMILIES: [(u64, &str); 4] = [
    (17, "AF_PACKET"),
    (40, "AF_VSOCK"),
    (38, "AF_ALG"),
    (15, "AF_KEY"),
];

/// `SOCK_RAW`.
pub const SOCK_RAW: u64 = 3;
/// `PROT_WRITE | PROT_EXEC`.
pub const PROT_WX: u64 = 0x2 | 0x4;
/// `AT_EMPTY_PATH`.
pub const AT_EMPTY_PATH: u64 = 0x1000;

/// Which seccomp profile a workload runs with. There is no free-form rule list: a profile the
/// platform did not author cannot be validated, so it is not representable.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "profile", rename_all = "snake_case")]
pub enum Seccomp {
    /// The platform baseline, with the two recorded-override relaxations.
    Baseline {
        /// Permit simultaneous write+execute mappings (JIT runtimes).
        #[serde(default)]
        allow_wx: bool,
        /// Permit `memfd_create` and `execveat(AT_EMPTY_PATH)` (fileless exec).
        #[serde(default)]
        allow_memfd: bool,
    },
    /// No filter. Never admitted; representable so a spec that asks for it can be refused by name.
    Unconfined,
}

impl Seccomp {
    /// The strict baseline.
    #[must_use]
    pub const fn strict() -> Self {
        Self::Baseline {
            allow_wx: false,
            allow_memfd: false,
        }
    }

    /// The rules this profile installs. Empty for [`Seccomp::Unconfined`].
    #[must_use]
    pub fn rules(&self) -> Vec<Rule> {
        let Self::Baseline {
            allow_wx,
            allow_memfd,
        } = *self
        else {
            return Vec::new();
        };
        let mut rules: Vec<Rule> = DENIED_ALWAYS
            .iter()
            .map(|(why, names)| Rule {
                names: names.to_vec(),
                action: Action::Errno(EPERM),
                args: Vec::new(),
                why,
            })
            .collect();

        rules.push(Rule {
            names: vec!["clone3"],
            action: Action::Errno(ENOSYS),
            args: Vec::new(),
            why: "clone3 flags are in a struct seccomp cannot inspect; ENOSYS makes libc use clone, whose namespace flags are filtered below",
        });
        for flag in CLONE_NS_FLAGS {
            rules.push(Rule {
                names: vec!["clone"],
                action: Action::Errno(EPERM),
                args: vec![ArgCond {
                    index: 0,
                    value: flag,
                    value_two: flag,
                    op: ArgOp::MaskedEq,
                }],
                why: "clone with a namespace flag",
            });
        }
        for (family, _name) in DENIED_SOCKET_FAMILIES {
            rules.push(Rule {
                names: vec!["socket"],
                action: Action::Errno(EPERM),
                args: vec![ArgCond {
                    index: 0,
                    value: family,
                    value_two: 0,
                    op: ArgOp::Eq,
                }],
                why: "packet, vsock, alg and key sockets",
            });
        }
        rules.push(Rule {
            names: vec!["socket"],
            action: Action::Errno(EPERM),
            // The low nibble is the type; SOCK_NONBLOCK/SOCK_CLOEXEC live above it.
            args: vec![ArgCond {
                index: 1,
                value: 0xf,
                value_two: SOCK_RAW,
                op: ArgOp::MaskedEq,
            }],
            why: "raw sockets (no ICMP crafting, no spoofing, no port scanning from the guest)",
        });
        if !allow_wx {
            rules.push(Rule {
                names: vec!["mmap", "mprotect", "pkey_mprotect"],
                action: Action::Errno(EPERM),
                args: vec![ArgCond {
                    index: 2,
                    value: PROT_WX,
                    value_two: PROT_WX,
                    op: ArgOp::MaskedEq,
                }],
                why: "write+execute mappings (shellcode loaders map RWX)",
            });
        }
        if !allow_memfd {
            rules.push(Rule {
                names: vec!["memfd_create", "memfd_secret"],
                action: Action::Errno(EPERM),
                args: Vec::new(),
                why: "anonymous executable files: the standard fileless bypass of a noexec mount",
            });
            rules.push(Rule {
                names: vec!["execveat"],
                action: Action::Errno(EPERM),
                args: vec![ArgCond {
                    index: 4,
                    value: AT_EMPTY_PATH,
                    value_two: AT_EMPTY_PATH,
                    op: ArgOp::MaskedEq,
                }],
                why: "execveat on a bare file descriptor",
            });
        }
        rules
    }

    /// Every syscall name denied with no argument condition.
    #[must_use]
    pub fn unconditionally_denied(&self) -> BTreeSet<&'static str> {
        self.rules()
            .iter()
            .filter(|r| r.args.is_empty())
            .flat_map(|r| r.names.iter().copied())
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn denies(p: Seccomp, name: &str) -> bool {
        p.rules().iter().any(|r| r.names.contains(&name))
    }

    #[test]
    fn the_strict_baseline_denies_the_post_exploitation_syscalls() {
        let p = Seccomp::strict();
        for s in [
            "ptrace",
            "process_vm_writev",
            "mount",
            "umount2",
            "pivot_root",
            "init_module",
            "finit_module",
            "kexec_load",
            "bpf",
            "userfaultfd",
            "unshare",
            "setns",
            "keyctl",
            "open_by_handle_at",
            "reboot",
            "settimeofday",
            "io_uring_setup",
            "memfd_create",
            "execveat",
            "mmap",
            "mprotect",
            "socket",
            "clone",
            "clone3",
        ] {
            assert!(denies(p, s), "{s} must be filtered by the strict baseline");
        }
    }

    #[test]
    fn the_unconditional_set_has_no_argument_dependent_syscall_hiding_in_it() {
        let set = Seccomp::strict().unconditionally_denied();
        assert!(set.contains("ptrace") && set.contains("memfd_create"));
        // mmap and mprotect are only denied with W+X, never unconditionally.
        assert!(!set.contains("mmap") && !set.contains("mprotect"));
        assert!(!set.contains("socket") && !set.contains("clone") && !set.contains("execve"));
    }

    #[test]
    fn wx_and_memfd_relaxations_remove_exactly_their_own_rules() {
        let strict = Seccomp::strict();
        let wx = Seccomp::Baseline {
            allow_wx: true,
            allow_memfd: false,
        };
        let memfd = Seccomp::Baseline {
            allow_wx: false,
            allow_memfd: true,
        };
        assert!(denies(strict, "mprotect") && !denies(wx, "mprotect") && denies(memfd, "mprotect"));
        assert!(
            denies(strict, "memfd_create")
                && denies(wx, "memfd_create")
                && !denies(memfd, "memfd_create")
        );
        // execveat(AT_EMPTY_PATH) goes with memfd: without memfd it has nothing to run.
        assert!(!denies(memfd, "execveat") && denies(wx, "execveat"));
        // The relaxations never touch the rest.
        for p in [wx, memfd] {
            assert!(denies(p, "ptrace") && denies(p, "mount"));
        }
        assert!(Seccomp::Unconfined.rules().is_empty());
    }

    #[test]
    fn socket_rules_cover_packet_vsock_alg_key_and_sock_raw() {
        let rules = Seccomp::strict().rules();
        let socket: Vec<_> = rules.iter().filter(|r| r.names == ["socket"]).collect();
        for (fam, name) in DENIED_SOCKET_FAMILIES {
            assert!(
                socket.iter().any(|r| r.args
                    == [ArgCond {
                        index: 0,
                        value: fam,
                        value_two: 0,
                        op: ArgOp::Eq
                    }]),
                "{name}"
            );
        }
        assert!(socket.iter().any(|r| r
            .args
            .iter()
            .any(|a| a.index == 1 && a.value == 0xf && a.value_two == SOCK_RAW)));
        // AF_INET, AF_INET6, AF_UNIX and AF_NETLINK stay usable: DNS, the database, FPM.
        for fam in [1u64, 2, 10, 16] {
            assert!(!socket
                .iter()
                .any(|r| r.args.iter().any(|a| a.index == 0 && a.value == fam)));
        }
    }

    #[test]
    fn every_clone_namespace_flag_has_a_rule() {
        let rules = Seccomp::strict().rules();
        for flag in CLONE_NS_FLAGS {
            assert!(
                rules.iter().any(|r| r.names == ["clone"]
                    && r.args
                        .iter()
                        .any(|a| a.value == flag && a.value_two == flag)),
                "{flag:#x}"
            );
        }
        // Plain thread creation (CLONE_VM|CLONE_THREAD|...) must not match a namespace mask.
        // CLONE_VM|FS|FILES|SIGHAND|THREAD|SYSVSEM|SETTLS|PARENT_SETTID|CHILD_CLEARTID.
        let thread = 0x003d_0f00_u64;
        assert!(CLONE_NS_FLAGS.iter().all(|f| thread & f != *f));
    }

    #[test]
    fn serde_uses_a_tagged_form_and_rejects_unknown_profiles() {
        let s: Seccomp =
            serde_json::from_str(r#"{"profile":"baseline"}"#).unwrap_or(Seccomp::Unconfined);
        assert_eq!(s, Seccomp::strict());
        assert!(serde_json::from_str::<Seccomp>(r#"{"profile":"custom"}"#).is_err());
    }
}
