//! The seccomp deny policy for the process tier, as data.
//!
//! The policy is a denylist over a default-allow filter. The platform cannot know the syscall
//! set of an arbitrary workload, and an allowlist that has not been captured against the real
//! binary turns into an outage or into an unconfined override. Every entry below either removes a
//! path a same-uid attacker uses to reach another process, the kernel, the host namespace, or
//! the noexec boundary, or it removes a syscall that no desktop or web workload needs.
//!
//! The filter is a reduction of attack surface, not the isolation boundary. Isolation comes from
//! the uid split, Landlock, the mount flags and the cgroup limits; this list closes the syscalls
//! that would let a process undo those.
//!
//! Two properties are tested:
//!
//! 1. The post-exploitation primitives are denied: cross-process memory access, the mount API,
//!    module loading, `bpf`, `userfaultfd`, namespace creation and entry, handle-based opens and
//!    the keyring, raw and privileged socket families, and clock or host-global changes.
//! 2. The noexec boundary cannot be walked around from inside. `memfd_create` followed by
//!    `execveat(fd, "", AT_EMPTY_PATH)` runs an executable that no mount flag ever saw, and a
//!    write+execute mapping runs shellcode a W^X check would have stopped. Both are denied unless
//!    the profile relaxes them explicitly ([`Seccomp::Baseline`]).
//!
//! seccomp cannot match a path, so "no execution from the data volume" is not a rule here. It is
//! the `noexec` mount flag, which the kernel applies to `execve`, `execveat` and `mmap(PROT_EXEC)`
//! alike.

use std::collections::BTreeSet;

use serde::{Deserialize, Serialize};

/// `EPERM`: the errno a denied call returns. The filter answers with an errno instead of
/// killing the process, because glibc, Chromium and others probe for these calls and fall back.
pub const EPERM: u32 = 1;
/// `ENOSYS`, returned for `clone3`. Its flags live in a struct seccomp cannot read, so the
/// answer makes libc fall back to `clone`, whose namespace flags can be matched.
pub const ENOSYS: u32 = 38;

/// What happens to a matching syscall.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Action {
    /// Fail the call with this errno.
    Errno(u32),
}

/// Comparison operator for an argument condition, named as in the OCI runtime spec.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ArgOp {
    /// `arg == value`.
    Eq,
    /// `(arg & value) == value_two`.
    MaskedEq,
}

impl ArgOp {
    /// The OCI runtime-spec name for this operator.
    #[must_use]
    pub fn oci_name(self) -> &'static str {
        match self {
            Self::Eq => "SCMP_CMP_EQ",
            Self::MaskedEq => "SCMP_CMP_MASKED_EQ",
        }
    }
}

/// One condition on a syscall argument.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ArgCond {
    /// Argument index, 0 to 5.
    pub index: u32,
    /// The compared value. For [`ArgOp::MaskedEq`] this is the mask.
    pub value: u64,
    /// The second value. For [`ArgOp::MaskedEq`] this is the result the masked argument must equal.
    pub value_two: u64,
    /// The operator.
    pub op: ArgOp,
}

/// One filter rule: these syscalls, and only with these argument conditions when any are given.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Rule {
    /// Syscall names. A name the architecture does not have is skipped by the runtime.
    pub names: Vec<&'static str>,
    /// What a match does.
    pub action: Action,
    /// Every condition must hold. An empty list means the rule is unconditional.
    pub args: Vec<ArgCond>,
    /// The reason for the rule, carried into the rendered profile so an audit can show it.
    pub why: &'static str,
}

/// The architectures the filter is installed for. The 32-bit and x32 ABIs are listed so that a
/// process cannot reach a denied call through another ABI's numbering.
pub const ARCHITECTURES: [&str; 5] = [
    "SCMP_ARCH_X86_64",
    "SCMP_ARCH_X86",
    "SCMP_ARCH_X32",
    "SCMP_ARCH_AARCH64",
    "SCMP_ARCH_ARM",
];

/// The syscalls denied with no argument condition, grouped by the reason they are denied.
pub const DENIED_ALWAYS: &[(&str, &[&str])] = &[
    (
        "reading or writing another process's memory, and tracing it",
        &["ptrace", "process_vm_readv", "process_vm_writev", "kcmp"],
    ),
    (
        "the mount API: remounting a noexec volume without it, or binding over the read-only root",
        &[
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
        ],
    ),
    (
        "loading and unloading kernel code",
        &[
            "init_module",
            "finit_module",
            "delete_module",
            "create_module",
            "query_module",
            "get_kernel_syms",
            "kexec_load",
            "kexec_file_load",
        ],
    ),
    (
        "kernel interfaces with a history of local privilege escalation and no use in a workload",
        &[
            "bpf",
            "perf_event_open",
            "userfaultfd",
            "io_uring_setup",
            "io_uring_enter",
            "io_uring_register",
        ],
    ),
    ("entering or creating namespaces", &["unshare", "setns"]),
    (
        "the kernel keyring, and opening files by handle (container escape primitives)",
        &[
            "keyctl",
            "add_key",
            "request_key",
            "open_by_handle_at",
            "name_to_handle_at",
        ],
    ),
    (
        "host-global state: power, swap, accounting, quotas, clocks, hostname, ports, kernel log",
        &[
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
        ],
    ),
    (
        "NUMA memory policy: a cross-tenant timing channel and kernel bug surface, unused here",
        &[
            "mbind",
            "migrate_pages",
            "move_pages",
            "set_mempolicy",
            "get_mempolicy",
        ],
    ),
];

/// The `clone(2)` flags that create a namespace: mount, cgroup, UTS, IPC, user, PID and net.
pub const CLONE_NS_FLAGS: [u64; 7] = [
    0x0002_0000, // CLONE_NEWNS
    0x0200_0000, // CLONE_NEWCGROUP
    0x0400_0000, // CLONE_NEWUTS
    0x0800_0000, // CLONE_NEWIPC
    0x1000_0000, // CLONE_NEWUSER
    0x2000_0000, // CLONE_NEWPID
    0x4000_0000, // CLONE_NEWNET
];

/// Socket families no workload needs and an attacker wants: packet capture and injection,
/// the guest-to-host vsock channel, the kernel crypto API, and the key management socket.
/// AF_INET, AF_INET6, AF_UNIX and AF_NETLINK stay allowed, because the desktop and its
/// database clients use them.
pub const DENIED_SOCKET_FAMILIES: [(u64, &str); 4] = [
    (17, "AF_PACKET"),
    (40, "AF_VSOCK"),
    (38, "AF_ALG"),
    (15, "AF_KEY"),
];

/// `SOCK_RAW`, the socket type in the low nibble of the `socket(2)` type argument.
pub const SOCK_RAW: u64 = 3;
/// `PROT_WRITE | PROT_EXEC`, the protection bits that make a write+execute mapping.
pub const PROT_WX: u64 = 0x2 | 0x4;
/// `AT_EMPTY_PATH`, the `execveat` flag that runs a bare file descriptor.
pub const AT_EMPTY_PATH: u64 = 0x1000;

/// Which seccomp profile a workload runs with. There is no free-form rule list: a profile the
/// platform did not author cannot be checked, so it cannot be expressed.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "profile", rename_all = "snake_case")]
pub enum Seccomp {
    /// The platform policy, with two explicit relaxations for desktop software.
    Baseline {
        /// Allow simultaneous write+execute mappings. JIT runtimes need this.
        #[serde(default)]
        allow_wx: bool,
        /// Allow `memfd_create` and `execveat(AT_EMPTY_PATH)`. Mesa, GTK, Chromium and Wayland
        /// use `memfd_create` for shared memory.
        #[serde(default)]
        allow_memfd: bool,
    },
    /// No filter. Never admitted. It is representable so a spec that asks for it can be refused
    /// by name.
    Unconfined,
}

impl Seccomp {
    /// The policy with both relaxations off.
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
            why: "clone3 keeps its flags in a struct that seccomp cannot read; ENOSYS sends libc \
                  back to clone, whose namespace flags are matched below",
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
                why: "clone with a namespace flag set",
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
                why: "packet, vsock, crypto-API and key sockets",
            });
        }

        rules.push(Rule {
            names: vec!["socket"],
            action: Action::Errno(EPERM),
            // The socket type is the low nibble; SOCK_NONBLOCK and SOCK_CLOEXEC sit above it.
            args: vec![ArgCond {
                index: 1,
                value: 0xf,
                value_two: SOCK_RAW,
                op: ArgOp::MaskedEq,
            }],
            why: "raw sockets: no crafted packets, no address spoofing, no scanning from inside",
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
                why: "write+execute mappings, which loaders use to run shellcode",
            });
        }

        if !allow_memfd {
            rules.push(Rule {
                names: vec!["memfd_create", "memfd_secret"],
                action: Action::Errno(EPERM),
                args: Vec::new(),
                why: "anonymous files that can be executed, which bypass a noexec mount",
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
    fn the_strict_policy_denies_the_post_exploitation_syscalls() {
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
            assert!(denies(p, s), "{s} must be filtered by the strict policy");
        }
    }

    #[test]
    fn the_unconditional_set_has_no_argument_dependent_syscall_in_it() {
        let set = Seccomp::strict().unconditionally_denied();
        assert!(set.contains("ptrace") && set.contains("memfd_create"));
        // mmap and mprotect are denied only with W+X, never unconditionally.
        assert!(!set.contains("mmap") && !set.contains("mprotect"));
        assert!(!set.contains("socket") && !set.contains("clone") && !set.contains("execve"));
    }

    #[test]
    fn the_relaxations_remove_exactly_their_own_rules() {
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
        for p in [wx, memfd] {
            assert!(denies(p, "ptrace") && denies(p, "mount"));
        }
        assert!(Seccomp::Unconfined.rules().is_empty());
    }

    #[test]
    fn socket_rules_cover_packet_vsock_alg_key_and_raw() {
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
        // AF_INET, AF_INET6, AF_UNIX and AF_NETLINK stay usable.
        for fam in [1u64, 2, 10, 16] {
            assert!(!socket
                .iter()
                .any(|r| r.args.iter().any(|a| a.index == 0 && a.value == fam)));
        }
    }

    #[test]
    fn every_clone_namespace_flag_has_a_rule_and_thread_creation_does_not_match() {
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
        // CLONE_VM|FS|FILES|SIGHAND|THREAD|SYSVSEM|SETTLS|PARENT_SETTID|CHILD_CLEARTID: what
        // pthread_create passes. None of its bits is a namespace flag.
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
