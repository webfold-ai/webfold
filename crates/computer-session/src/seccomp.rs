//! seccomp-bpf for the process tier: one syscall deny list shared with the platform baseline.
//!
//! ## One source of truth
//!
//! The deny list is the `hosting-core` seccomp baseline. [`crate::seccomp_baseline`] is a
//! **verbatim copy** of `crates/hosting-core/src/hardening/seccomp.rs` from the `hosting-runtime`
//! repository (commit `e883f824210363e7cb88d61b784f0ee6bc498855`, file SHA-256
//! [`BASELINE_SHA256`]); `hosting-core` cannot be a dependency of this repository (another
//! repository, with an HTTP client and secret-handling stack that a desktop gateway must not
//! link). Parity is asserted two ways: a pinned digest of the copy (so the copy cannot drift
//! unnoticed), and, whenever the upstream file is on disk (`HOSTING_CORE_SECCOMP_RS`, default
//! `/home/user/hosting-runtime/...`), a byte comparison. To take a baseline update: copy the file,
//! run the tests, update [`BASELINE_SHA256`] and the commit above.
//!
//! The Computer adds a short local list ([`LOCAL_EXTRA`]) for syscalls that matter to a same-uid
//! desktop and that the platform baseline does not name (`pidfd_getfd`, `process_madvise`,
//! `personality` with a non-default value). Those are candidates to move upstream.
//!
//! ## Denylist, not allowlist (recorded decision)
//!
//! The workload of a Computer is whatever a user or agent installs: browsers, JIT runtimes, GTK
//! and Qt applications. An allowlist that has not been captured against each of them is an outage
//! or an "unconfined" override. `hosting-core` reached the same conclusion for tenant workloads
//! and records it in the module comment of the copy. This is therefore a default-allow filter
//! that returns `EPERM` for the post-exploitation syscalls (ptrace, mount, module loading, bpf,
//! perf_event_open, userfaultfd, io_uring, keyrings, handle-based opens, unshare/setns,
//! namespace-creating `clone`, raw/packet/vsock/alg sockets, kexec, clock changes ...), and
//! `ENOSYS` for `clone3` so libc falls back to `clone`, whose namespace flags are filterable.
//! It returns an errno instead of killing: glibc, Chromium and others probe for these calls and
//! fall back.
//!
//! ## Profiles
//!
//! * [`SeccompProfile::Desktop`] (default): the baseline with `allow_wx` and `allow_memfd`. A
//!   desktop runs JIT engines (write+execute mappings) and uses `memfd_create` (Mesa, GTK,
//!   Chromium, Wayland shm); the strict baseline would stop them. Both relaxations are
//!   `hosting-core`'s own recorded overrides.
//! * [`SeccompProfile::Strict`]: the baseline unchanged. For workloads that need neither.
//!
//! ## What it does not do
//!
//! * x32 system calls (a syscall number with bit 30 set on x86_64) bypass any number-based
//!   filter; a leading program denies them. 32-bit x86 system calls end the process (the
//!   filter checks the audit architecture and kills on a mismatch), so 32-bit binaries do not run.
//! * seccomp filters cannot look inside pointers: `clone3` is answered with `ENOSYS`, and
//!   `open`/`execve` paths are the business of Landlock and mount flags.
//! * It is installed on the Xvfb child and every workload, in `pre_exec`, after Landlock.

use crate::enforcement::{
    ControlReport, EnforceMode, EnforcementState, GapCode, HardeningRefusal, NotEnforced,
};
use crate::kernel_caps::{KernelCaps, SeccompSupport};
use crate::seccomp_baseline::{Action, ArgOp, Seccomp};
use seccompiler::{
    BpfProgram, SeccompAction, SeccompCmpArgLen, SeccompCmpOp, SeccompCondition, SeccompFilter,
    SeccompRule, TargetArch,
};
use std::collections::BTreeMap;
use std::io;
use std::sync::Arc;

/// SHA-256 of `src/seccomp_baseline.rs`, which must equal the upstream file at the commit named
/// in the module documentation.
pub const BASELINE_SHA256: &str =
    "2fc7df1242eb8632032400b6a0f1395b159201d2439b9c6273e06d6b6a1f5bb0";

/// Which baseline variant to install.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum SeccompProfile {
    /// The baseline with write+execute mappings and `memfd_create` allowed (desktop software).
    Desktop,
    /// The baseline unchanged.
    Strict,
}

impl SeccompProfile {
    /// Stable name.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Desktop => "desktop",
            Self::Strict => "strict",
        }
    }

    fn baseline(self) -> Seccomp {
        match self {
            Self::Desktop => Seccomp::Baseline {
                allow_wx: true,
                allow_memfd: true,
            },
            Self::Strict => Seccomp::strict(),
        }
    }
}

/// The seccomp policy of a Computer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SeccompPolicy {
    /// Off, best effort (install if the host can, report if not) or required.
    pub mode: EnforceMode,
    /// Which profile.
    pub profile: SeccompProfile,
}

impl Default for SeccompPolicy {
    fn default() -> Self {
        Self {
            mode: EnforceMode::BestEffort,
            profile: SeccompProfile::Desktop,
        }
    }
}

/// Local additions to the baseline: `(why, syscalls)` denied unconditionally with `EPERM`.
pub const LOCAL_EXTRA: &[(&str, &[&str])] = &[
    (
        "descriptor theft from other processes of the same uid (the gateway's, Xvfb's)",
        &["pidfd_getfd"],
    ),
    (
        "cross-process memory advice (process_vm_* siblings)",
        &["process_madvise"],
    ),
];

/// The compiled filter set for one profile.
#[derive(Debug)]
pub(crate) struct Compiled {
    programs: Vec<BpfProgram>,
    /// Distinct syscall numbers the filters name.
    pub denied: usize,
    /// Baseline names this architecture does not have (nothing to deny).
    pub unresolved: Vec<&'static str>,
    pub profile: SeccompProfile,
}

fn target_arch() -> Result<TargetArch, (GapCode, String)> {
    #[cfg(target_arch = "x86_64")]
    {
        Ok(TargetArch::x86_64)
    }
    #[cfg(target_arch = "aarch64")]
    {
        Ok(TargetArch::aarch64)
    }
    #[cfg(not(any(target_arch = "x86_64", target_arch = "aarch64")))]
    {
        Err((
            GapCode::SeccompArchUnsupported,
            format!(
                "no syscall table for the {} architecture",
                std::env::consts::ARCH
            ),
        ))
    }
}

/// System call number of `name` on this architecture.
#[must_use]
pub fn syscall_nr(name: &str) -> Option<i64> {
    TABLE.iter().find(|(n, _)| *n == name).map(|(_, nr)| *nr)
}

/// Every name this module can resolve on this architecture.
pub fn known_syscalls() -> impl Iterator<Item = &'static str> {
    TABLE.iter().map(|(n, _)| *n)
}

#[cfg(target_arch = "x86_64")]
const TABLE: &[(&str, i64)] = &[
    ("_sysctl", 156),
    ("acct", 163),
    ("add_key", 248),
    ("adjtimex", 159),
    ("bpf", 321),
    ("chroot", 161),
    ("clock_adjtime", 305),
    ("clock_settime", 227),
    ("clone", 56),
    ("clone3", 435),
    ("create_module", 174),
    ("delete_module", 176),
    ("execveat", 322),
    ("finit_module", 313),
    ("fsconfig", 431),
    ("fsmount", 432),
    ("fsopen", 430),
    ("fspick", 433),
    ("get_kernel_syms", 177),
    ("get_mempolicy", 239),
    ("init_module", 175),
    ("io_uring_enter", 426),
    ("io_uring_register", 427),
    ("io_uring_setup", 425),
    ("ioperm", 173),
    ("iopl", 172),
    ("kcmp", 312),
    ("kexec_file_load", 320),
    ("kexec_load", 246),
    ("keyctl", 250),
    ("lookup_dcookie", 212),
    ("mbind", 237),
    ("memfd_create", 319),
    ("memfd_secret", 447),
    ("migrate_pages", 256),
    ("mmap", 9),
    ("modify_ldt", 154),
    ("mount", 165),
    ("mount_setattr", 442),
    ("move_mount", 429),
    ("move_pages", 279),
    ("mprotect", 10),
    ("name_to_handle_at", 303),
    ("nfsservctl", 180),
    ("open_by_handle_at", 304),
    ("open_tree", 428),
    ("perf_event_open", 298),
    ("personality", 135),
    ("pidfd_getfd", 438),
    ("pivot_root", 155),
    ("pkey_mprotect", 329),
    ("process_madvise", 440),
    ("process_vm_readv", 310),
    ("process_vm_writev", 311),
    ("ptrace", 101),
    ("query_module", 178),
    ("quotactl", 179),
    ("quotactl_fd", 443),
    ("reboot", 169),
    ("request_key", 249),
    ("set_mempolicy", 238),
    ("setdomainname", 171),
    ("sethostname", 170),
    ("setns", 308),
    ("settimeofday", 164),
    ("socket", 41),
    ("swapoff", 168),
    ("swapon", 167),
    ("syslog", 103),
    ("umount2", 166),
    ("unshare", 272),
    ("uselib", 134),
    ("userfaultfd", 323),
];

#[cfg(target_arch = "aarch64")]
const TABLE: &[(&str, i64)] = &[
    ("acct", 89),
    ("add_key", 217),
    ("adjtimex", 171),
    ("bpf", 280),
    ("chroot", 51),
    ("clock_adjtime", 266),
    ("clock_settime", 112),
    ("clone", 220),
    ("clone3", 435),
    ("delete_module", 106),
    ("execveat", 281),
    ("finit_module", 273),
    ("fsconfig", 431),
    ("fsmount", 432),
    ("fsopen", 430),
    ("fspick", 433),
    ("get_mempolicy", 236),
    ("init_module", 105),
    ("io_uring_enter", 426),
    ("io_uring_register", 427),
    ("io_uring_setup", 425),
    ("kcmp", 272),
    ("kexec_file_load", 294),
    ("kexec_load", 104),
    ("keyctl", 219),
    ("lookup_dcookie", 18),
    ("mbind", 235),
    ("memfd_create", 279),
    ("memfd_secret", 447),
    ("migrate_pages", 238),
    ("mmap", 222),
    ("mount", 40),
    ("mount_setattr", 442),
    ("move_mount", 429),
    ("move_pages", 239),
    ("mprotect", 226),
    ("name_to_handle_at", 264),
    ("nfsservctl", 42),
    ("open_by_handle_at", 265),
    ("open_tree", 428),
    ("perf_event_open", 241),
    ("personality", 92),
    ("pidfd_getfd", 438),
    ("pivot_root", 41),
    ("pkey_mprotect", 288),
    ("process_madvise", 440),
    ("process_vm_readv", 270),
    ("process_vm_writev", 271),
    ("ptrace", 117),
    ("quotactl", 60),
    ("quotactl_fd", 443),
    ("reboot", 142),
    ("request_key", 218),
    ("set_mempolicy", 237),
    ("setdomainname", 162),
    ("sethostname", 161),
    ("setns", 268),
    ("settimeofday", 170),
    ("socket", 198),
    ("swapoff", 225),
    ("swapon", 224),
    ("syslog", 116),
    ("umount2", 39),
    ("unshare", 97),
    ("userfaultfd", 282),
];

#[cfg(not(any(target_arch = "x86_64", target_arch = "aarch64")))]
const TABLE: &[(&str, i64)] = &[];

enum Slot {
    Always,
    When(Vec<SeccompRule>),
}

fn cond(index: u8, op: SeccompCmpOp, value: u64) -> Result<SeccompCondition, (GapCode, String)> {
    // Every argument the baseline looks at lives in the low 32 bits (ints, flag words, protection
    // bits): compare 32 bits so garbage in the upper half of the register cannot dodge a rule.
    SeccompCondition::new(index, SeccompCmpArgLen::Dword, op, value)
        .map_err(|e| (GapCode::SeccompBuildFailed, e.to_string()))
}

fn add(map: &mut BTreeMap<i64, Slot>, nr: i64, rule: Option<SeccompRule>) {
    match (map.remove(&nr), rule) {
        (_, None) | (Some(Slot::Always), _) => {
            map.insert(nr, Slot::Always);
        }
        (None, Some(r)) => {
            map.insert(nr, Slot::When(vec![r]));
        }
        (Some(Slot::When(mut v)), Some(r)) => {
            v.push(r);
            map.insert(nr, Slot::When(v));
        }
    }
}

fn build(
    groups: BTreeMap<u32, BTreeMap<i64, Slot>>,
    arch: TargetArch,
) -> Result<Vec<BpfProgram>, (GapCode, String)> {
    let mut programs = Vec::new();
    #[cfg(target_arch = "x86_64")]
    programs.push(x32_guard());
    for (errno, slots) in groups {
        let rules: BTreeMap<i64, Vec<SeccompRule>> = slots
            .into_iter()
            .map(|(nr, s)| {
                (
                    nr,
                    match s {
                        Slot::Always => Vec::new(),
                        Slot::When(v) => v,
                    },
                )
            })
            .collect();
        let filter = SeccompFilter::new(
            rules,
            SeccompAction::Allow,
            SeccompAction::Errno(errno),
            arch,
        )
        .map_err(|e| (GapCode::SeccompBuildFailed, e.to_string()))?;
        let program = BpfProgram::try_from(filter)
            .map_err(|e| (GapCode::SeccompBuildFailed, e.to_string()))?;
        programs.push(program);
    }
    Ok(programs)
}

/// A tiny program that answers `ENOSYS` to x32 system calls (`nr >= 0x4000_0000` under the
/// x86-64 audit architecture), which a filter keyed on syscall numbers would otherwise let through.
#[cfg(target_arch = "x86_64")]
fn x32_guard() -> BpfProgram {
    use seccompiler::sock_filter as ins;
    const LD_W_ABS: u16 = 0x20;
    const JEQ_K: u16 = 0x15;
    const JGE_K: u16 = 0x35;
    const RET_K: u16 = 0x06;
    const AUDIT_ARCH_X86_64: u32 = 0xc000_003e;
    const X32_BIT: u32 = 0x4000_0000;
    vec![
        ins {
            code: LD_W_ABS,
            jt: 0,
            jf: 0,
            k: 4,
        },
        ins {
            code: JEQ_K,
            jt: 1,
            jf: 0,
            k: AUDIT_ARCH_X86_64,
        },
        ins {
            code: RET_K,
            jt: 0,
            jf: 0,
            k: libc::SECCOMP_RET_KILL_PROCESS,
        },
        ins {
            code: LD_W_ABS,
            jt: 0,
            jf: 0,
            k: 0,
        },
        ins {
            code: JGE_K,
            jt: 0,
            jf: 1,
            k: X32_BIT,
        },
        ins {
            code: RET_K,
            jt: 0,
            jf: 0,
            k: libc::SECCOMP_RET_ERRNO | libc::ENOSYS as u32,
        },
        ins {
            code: RET_K,
            jt: 0,
            jf: 0,
            k: libc::SECCOMP_RET_ALLOW,
        },
    ]
}

/// Compiles the filters for `profile`: the shared baseline plus the local additions.
pub(crate) fn compile(profile: SeccompProfile) -> Result<Compiled, (GapCode, String)> {
    let arch = target_arch()?;
    let mut groups: BTreeMap<u32, BTreeMap<i64, Slot>> = BTreeMap::new();
    let mut unresolved: Vec<&'static str> = Vec::new();
    for rule in profile.baseline().rules() {
        let Action::Errno(errno) = rule.action;
        for name in &rule.names {
            let Some(nr) = syscall_nr(name) else {
                if !unresolved.contains(name) {
                    unresolved.push(name);
                }
                continue;
            };
            let slot = if rule.args.is_empty() {
                None
            } else {
                let mut conds = Vec::new();
                for a in &rule.args {
                    let index = u8::try_from(a.index).map_err(|_| {
                        (
                            GapCode::SeccompBuildFailed,
                            "argument index out of range".into(),
                        )
                    })?;
                    conds.push(match a.op {
                        ArgOp::Eq => cond(index, SeccompCmpOp::Eq, a.value)?,
                        ArgOp::MaskedEq => {
                            cond(index, SeccompCmpOp::MaskedEq(a.value), a.value_two)?
                        }
                    });
                }
                Some(
                    SeccompRule::new(conds)
                        .map_err(|e| (GapCode::SeccompBuildFailed, e.to_string()))?,
                )
            };
            add(groups.entry(errno).or_default(), nr, slot);
        }
    }
    let eperm = groups.entry(libc::EPERM as u32).or_default();
    for (_why, names) in LOCAL_EXTRA {
        for name in *names {
            match syscall_nr(name) {
                Some(nr) => add(eperm, nr, None),
                None => unresolved.push(name),
            }
        }
    }
    // personality(2): only the default persona and the query value; anything else changes how
    // the kernel lays out memory (ADDR_NO_RANDOMIZE) or executes (READ_IMPLIES_EXEC).
    if let Some(nr) = syscall_nr("personality") {
        let rule = SeccompRule::new(vec![
            cond(0, SeccompCmpOp::Ne, 0)?,
            cond(0, SeccompCmpOp::Ne, 0xffff_ffff)?,
        ])
        .map_err(|e| (GapCode::SeccompBuildFailed, e.to_string()))?;
        add(eperm, nr, Some(rule));
    }
    let denied = groups
        .values()
        .flat_map(|m| m.keys().copied())
        .collect::<std::collections::BTreeSet<i64>>()
        .len();
    let programs = build(groups, arch)?;
    Ok(Compiled {
        programs,
        denied,
        unresolved,
        profile,
    })
}

impl Compiled {
    /// Installs every program on the calling thread (`no_new_privs` is set first by the library).
    /// Meant for the `pre_exec` hook: it performs system calls only.
    pub(crate) fn install(&self) -> io::Result<()> {
        for p in &self.programs {
            seccompiler::apply_filter(p).map_err(|e| io::Error::other(format!("seccomp: {e}")))?;
        }
        Ok(())
    }

    /// The programs, for tests that evaluate them.
    #[cfg(test)]
    pub(crate) fn programs(&self) -> &[BpfProgram] {
        &self.programs
    }
}

/// Every syscall name `profile` denies with no argument condition: the baseline's list plus
/// [`LOCAL_EXTRA`]. Tests derive their expectations from this, never from a second list.
#[must_use]
pub fn unconditionally_denied(profile: SeccompProfile) -> Vec<&'static str> {
    let mut v: Vec<&'static str> = profile
        .baseline()
        .unconditionally_denied()
        .into_iter()
        .collect();
    v.extend(
        LOCAL_EXTRA
            .iter()
            .flat_map(|(_, names)| names.iter().copied()),
    );
    v.sort_unstable();
    v.dedup();
    v
}

/// Installs the filters of `profile` on the **calling thread** (and the threads it spawns, and the
/// processes it forks). Irreversible. For embedders that confine a helper process themselves and
/// for tests that run a child under the real filter; the backend uses the `pre_exec` path.
pub fn install_on_current_thread(profile: SeccompProfile) -> Result<(), String> {
    compile(profile)
        .map_err(|(_, why)| why)?
        .install()
        .map_err(|e| e.to_string())
}

/// Installs a trivial filter on a throwaway thread: the real check that this process may.
pub(crate) fn trial_install() -> SeccompSupport {
    let arch = match target_arch() {
        Ok(a) => a,
        Err((_, why)) => return SeccompSupport::Unavailable(why),
    };
    let Some(nr) = syscall_nr("ptrace") else {
        return SeccompSupport::Unavailable("no syscall table".into());
    };
    let program = match SeccompFilter::new(
        BTreeMap::from([(nr, Vec::new())]),
        SeccompAction::Allow,
        SeccompAction::Errno(libc::EPERM as u32),
        arch,
    )
    .map_err(|e| e.to_string())
    .and_then(|f| BpfProgram::try_from(f).map_err(|e| e.to_string()))
    {
        Ok(p) => p,
        Err(e) => return SeccompSupport::Unavailable(e),
    };
    let handle = std::thread::Builder::new()
        .name("seccomp-trial".into())
        .spawn(move || seccompiler::apply_filter(&program).map_err(|e| e.to_string()));
    match handle.map(std::thread::JoinHandle::join) {
        Ok(Ok(Ok(()))) => SeccompSupport::Available,
        Ok(Ok(Err(e))) => SeccompSupport::Unavailable(e),
        Ok(Err(_)) => SeccompSupport::Unavailable("the trial thread panicked".into()),
        Err(e) => SeccompSupport::Unavailable(format!("cannot start the trial thread: {e}")),
    }
}

/// Decides what to install, from the probe reading.
pub(crate) fn decide(
    policy: SeccompPolicy,
    caps: &KernelCaps,
) -> Result<(Option<Arc<Compiled>>, ControlReport), HardeningRefusal> {
    if policy.mode == EnforceMode::Off {
        return Ok((None, ControlReport::off("seccomp")));
    }
    let unavailable = |code: GapCode, why: String| -> Result<_, HardeningRefusal> {
        let gap = NotEnforced::new("seccomp", code, why);
        if policy.mode == EnforceMode::Required {
            Err(HardeningRefusal { gaps: vec![gap] })
        } else {
            Ok((
                None,
                ControlReport {
                    mode: policy.mode,
                    state: EnforcementState::Unavailable,
                    enforced: Vec::new(),
                    gaps: vec![gap],
                },
            ))
        }
    };
    if let SeccompSupport::Unavailable(why) = &caps.seccomp {
        return unavailable(
            GapCode::SeccompUnavailable,
            format!("this process cannot install a seccomp filter: {why}"),
        );
    }
    let compiled = match compile(policy.profile) {
        Ok(c) => c,
        Err((code, why)) => return unavailable(code, why),
    };
    if !compiled.unresolved.is_empty() {
        tracing::debug!(
            target: "computer_session::hardening",
            names = %compiled.unresolved.join(","),
            "baseline syscalls this architecture does not have (nothing to deny)"
        );
    }
    let mut enforced = vec![
        format!("profile={}", compiled.profile.as_str()),
        format!("denied_syscalls={}", compiled.denied),
        "action=errno".to_string(),
    ];
    if cfg!(target_arch = "x86_64") {
        enforced.push("x32_syscalls=denied".into());
    }
    if policy.profile == SeccompProfile::Desktop {
        enforced.push("allows=wx_mappings,memfd_create".into());
    }
    Ok((
        Some(Arc::new(compiled)),
        ControlReport {
            mode: policy.mode,
            state: EnforcementState::Enforced,
            enforced,
            gaps: Vec::new(),
        },
    ))
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;
    use sha2::{Digest, Sha256};

    // ---- a classic-BPF interpreter, enough for what seccompiler emits -------------------------

    const SECCOMP_RET_ACTION_FULL: u32 = 0xffff_0000;

    /// `seccomp_data`: nr, arch, instruction pointer, six 64-bit arguments.
    struct Data {
        nr: u32,
        arch: u32,
        args: [u64; 6],
    }

    fn run(prog: &BpfProgram, d: &Data) -> u32 {
        let mut a: u32 = 0;
        let mut pc = 0usize;
        let load = |off: u32| -> u32 {
            match off {
                0 => d.nr,
                4 => d.arch,
                16..=63 => {
                    let i = ((off - 16) / 8) as usize;
                    let v = d.args[i];
                    if (off - 16) % 8 == 0 {
                        v as u32
                    } else {
                        (v >> 32) as u32
                    }
                }
                _ => panic!("load at {off}"),
            }
        };
        for _ in 0..100_000 {
            let i = &prog[pc];
            pc += 1;
            match (i.code & 0x07, i.code & 0xf0, i.code & 0x08) {
                (0x00, _, _) if i.code == 0x20 => a = load(i.k),
                (0x04, 0x50, 0x00) => a &= i.k,        // ALU AND K
                (0x05, 0x00, _) => pc += i.k as usize, // JA
                (0x05, op, _) => {
                    let hit = match op {
                        0x10 => a == i.k,
                        0x20 => a > i.k,
                        0x30 => a >= i.k,
                        0x40 => a & i.k != 0,
                        _ => panic!("jump op {op:#x}"),
                    };
                    pc += usize::from(if hit { i.jt } else { i.jf });
                }
                (0x06, _, _) => return i.k,
                _ => panic!("opcode {:#x}", i.code),
            }
        }
        panic!("program did not terminate");
    }

    /// What the kernel decides with all programs stacked: the most restrictive result wins.
    fn verdict(c: &Compiled, nr: i64, args: [u64; 6]) -> u32 {
        let d = Data {
            nr: nr as u32,
            arch: AUDIT_ARCH,
            args,
        };
        c.programs()
            .iter()
            .map(|p| run(p, &d))
            .min_by_key(|v| (v & SECCOMP_RET_ACTION_FULL) as i32)
            .unwrap()
    }

    #[cfg(target_arch = "x86_64")]
    const AUDIT_ARCH: u32 = 0xc000_003e;
    #[cfg(target_arch = "aarch64")]
    const AUDIT_ARCH: u32 = 0xc000_00b7;

    const ALLOW: u32 = libc::SECCOMP_RET_ALLOW;
    fn errno(e: i32) -> u32 {
        libc::SECCOMP_RET_ERRNO | e as u32
    }
    fn nr(name: &str) -> i64 {
        syscall_nr(name).unwrap_or_else(|| panic!("no number for {name}"))
    }
    fn desktop() -> Compiled {
        compile(SeccompProfile::Desktop).unwrap()
    }
    fn strict() -> Compiled {
        compile(SeccompProfile::Strict).unwrap()
    }

    // ---- one source of truth ------------------------------------------------------------------

    #[test]
    fn the_vendored_baseline_is_byte_identical_to_what_was_pinned() {
        let digest = Sha256::digest(include_bytes!("seccomp_baseline.rs"));
        let hex: String = digest.iter().map(|b| format!("{b:02x}")).collect();
        assert_eq!(
            hex, BASELINE_SHA256,
            "src/seccomp_baseline.rs changed: it is a verbatim copy of hosting-core's \
             seccomp.rs. Re-copy it from upstream (do not edit it here) and update \
             BASELINE_SHA256 and the commit in the module documentation"
        );
    }

    #[test]
    fn the_vendored_baseline_matches_hosting_core_when_that_repository_is_here() {
        let path = std::env::var("HOSTING_CORE_SECCOMP_RS").unwrap_or_else(|_| {
            "/home/user/hosting-runtime/crates/hosting-core/src/hardening/seccomp.rs".into()
        });
        match std::fs::read(&path) {
            Ok(upstream) => assert_eq!(
                upstream,
                include_bytes!("seccomp_baseline.rs"),
                "hosting-core's seccomp.rs ({path}) has changed since it was vendored; \
                 re-copy it, run the tests and update BASELINE_SHA256"
            ),
            Err(e) => {
                assert!(
                    std::env::var_os("REQUIRE_HOSTING_CORE_PARITY").is_none(),
                    "REQUIRE_HOSTING_CORE_PARITY is set but {path} cannot be read: {e}"
                );
                eprintln!("SKIPPED upstream byte comparison ({path}: {e}); the pinned digest still applies");
            }
        }
    }

    #[test]
    fn every_baseline_name_resolves_except_the_ones_this_architecture_never_had() {
        let c = desktop();
        let mut got: Vec<&str> = c.unresolved.clone();
        got.sort_unstable();
        #[cfg(target_arch = "x86_64")]
        let want = [
            "pciconfig_iobase",
            "pciconfig_read",
            "pciconfig_write",
            "stime",
            "umount",
            "vm86",
            "vm86old",
        ];
        #[cfg(target_arch = "aarch64")]
        let want = [
            "_sysctl",
            "create_module",
            "get_kernel_syms",
            "ioperm",
            "iopl",
            "modify_ldt",
            "pciconfig_iobase",
            "pciconfig_read",
            "pciconfig_write",
            "query_module",
            "stime",
            "umount",
            "uselib",
            "vm86",
            "vm86old",
        ];
        assert_eq!(
            got, want,
            "a name that silently fails to resolve is a syscall that is not denied"
        );
    }

    #[test]
    fn syscall_numbers_agree_with_an_independent_table() {
        // seccompiler's JSON frontend has its own name table. For every name we know, compiling a
        // one-syscall filter through it must give exactly the program we compile with our number.
        #[cfg(target_arch = "x86_64")]
        let arch = TargetArch::x86_64;
        #[cfg(target_arch = "aarch64")]
        let arch = TargetArch::aarch64;
        for name in known_syscalls() {
            let json = format!(
                r#"{{"t": {{"mismatch_action": "allow", "match_action": {{"errno": 1}}, "filter": [{{"syscall": "{name}"}}]}}}}"#
            );
            let theirs = seccompiler::compile_from_json(json.as_bytes(), arch).unwrap();
            let ours = BpfProgram::try_from(
                SeccompFilter::new(
                    BTreeMap::from([(nr(name), Vec::new())]),
                    SeccompAction::Allow,
                    SeccompAction::Errno(1),
                    arch,
                )
                .unwrap(),
            )
            .unwrap();
            assert_eq!(theirs["t"], ours, "{name}");
        }
        // And a few against libc, which takes them from the kernel headers.
        assert_eq!(nr("ptrace"), libc::SYS_ptrace);
        assert_eq!(nr("mount"), libc::SYS_mount);
        assert_eq!(nr("bpf"), libc::SYS_bpf);
        assert_eq!(nr("io_uring_setup"), libc::SYS_io_uring_setup);
        assert_eq!(nr("clone3"), libc::SYS_clone3);
        assert_eq!(nr("pidfd_getfd"), libc::SYS_pidfd_getfd);
        assert_eq!(nr("personality"), libc::SYS_personality);
    }

    // ---- what the compiled programs decide ----------------------------------------------------

    #[test]
    fn the_post_exploitation_syscalls_get_eperm_in_both_profiles() {
        let none = [0u64; 6];
        for c in [desktop(), strict()] {
            for name in [
                "ptrace",
                "process_vm_readv",
                "process_vm_writev",
                "kcmp",
                "mount",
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
                "settimeofday",
                "clock_settime",
                "clock_adjtime",
                "adjtimex",
                "sethostname",
                "setdomainname",
                "syslog",
                "mbind",
                "migrate_pages",
                "move_pages",
                "set_mempolicy",
                "get_mempolicy",
                "pidfd_getfd",
                "process_madvise",
            ] {
                assert_eq!(
                    verdict(&c, nr(name), none),
                    errno(libc::EPERM),
                    "{name} ({:?})",
                    c.profile
                );
            }
            assert_eq!(
                verdict(&c, nr("clone3"), none),
                errno(libc::ENOSYS),
                "clone3 falls back to clone"
            );
        }
    }

    #[test]
    fn ordinary_syscalls_are_untouched() {
        let none = [0u64; 6];
        for c in [desktop(), strict()] {
            for name in [
                "read",
                "write",
                "openat",
                "close",
                "execve",
                "futex",
                "epoll_wait",
                "getpid",
                "kill",
                "nanosleep",
                "ioctl",
                "fcntl",
                "rt_sigaction",
                "setsid",
                "wait4",
                "landlock_create_ruleset",
                "prctl",
                "seccomp",
                "setrlimit",
                "memfd_create_not_a_name_placeholder",
            ] {
                let Some(n) = syscall_nr(name) else { continue };
                // The table only has the names we deny; the ones above are not in it, which is the
                // point: default-allow. The numbers come from libc.
                let _ = n;
            }
            for n in [
                libc::SYS_read,
                libc::SYS_write,
                libc::SYS_openat,
                libc::SYS_close,
                libc::SYS_execve,
                libc::SYS_futex,
                libc::SYS_getpid,
                libc::SYS_kill,
                libc::SYS_ioctl,
                libc::SYS_prctl,
                libc::SYS_seccomp,
                libc::SYS_setrlimit,
                libc::SYS_landlock_create_ruleset,
                libc::SYS_landlock_restrict_self,
                libc::SYS_close_range,
                libc::SYS_setsid,
            ] {
                assert_eq!(verdict(&c, n, none), ALLOW, "syscall {n} ({:?})", c.profile);
            }
        }
    }

    #[test]
    fn clone_with_a_namespace_flag_is_refused_and_thread_creation_is_not() {
        let c = desktop();
        for flag in crate::seccomp_baseline::CLONE_NS_FLAGS {
            let mut args = [0u64; 6];
            args[0] = flag;
            assert_eq!(
                verdict(&c, nr("clone"), args),
                errno(libc::EPERM),
                "{flag:#x}"
            );
            // Upper garbage must not hide the flag, and the flag mixed with others still matches.
            args[0] = flag | 0x0000_0100 | 0x00d0_0000;
            assert_eq!(verdict(&c, nr("clone"), args), errno(libc::EPERM));
        }
        let thread = 0x003d_0f00u64;
        assert_eq!(verdict(&c, nr("clone"), [thread, 0, 0, 0, 0, 0]), ALLOW);
        assert_eq!(
            verdict(&c, nr("clone"), [libc::SIGCHLD as u64, 0, 0, 0, 0, 0]),
            ALLOW,
            "fork"
        );
    }

    #[test]
    fn socket_families_are_decided_on_the_low_32_bits_so_upper_garbage_cannot_dodge() {
        let c = desktop();
        let sock = |domain: u64, ty: u64| [domain, ty, 0, 0, 0, 0];
        for (fam, _) in crate::seccomp_baseline::DENIED_SOCKET_FAMILIES {
            assert_eq!(
                verdict(&c, nr("socket"), sock(fam, 1)),
                errno(libc::EPERM),
                "family {fam}"
            );
            // The kernel takes an int: the register's upper half is ignored, so must the filter be.
            assert_eq!(
                verdict(&c, nr("socket"), sock(fam | (0xdead_beef << 32), 1)),
                errno(libc::EPERM),
                "family {fam} with garbage above bit 32"
            );
        }
        for fam in [1u64, 2, 10, 16] {
            assert_eq!(
                verdict(&c, nr("socket"), sock(fam, 1)),
                ALLOW,
                "family {fam}"
            );
        }
        // SOCK_RAW with the CLOEXEC/NONBLOCK bits is still raw.
        assert_eq!(
            verdict(&c, nr("socket"), sock(2, 3 | 0o2000000 | 0o4000)),
            errno(libc::EPERM)
        );
        assert_eq!(verdict(&c, nr("socket"), sock(2, 1 | 0o2000000)), ALLOW);
    }

    #[test]
    fn write_execute_mappings_and_memfd_depend_on_the_profile() {
        let wx = [0, 4096, 0x2 | 0x4, 0, 0, 0];
        let rw = [0, 4096, 0x1 | 0x2, 0, 0, 0];
        let strict = strict();
        let desktop = desktop();
        for call in ["mmap", "mprotect", "pkey_mprotect"] {
            assert_eq!(
                verdict(&strict, nr(call), wx),
                errno(libc::EPERM),
                "{call} strict"
            );
            assert_eq!(verdict(&strict, nr(call), rw), ALLOW);
            assert_eq!(verdict(&desktop, nr(call), wx), ALLOW, "{call} desktop");
        }
        assert_eq!(
            verdict(&strict, nr("memfd_create"), [0; 6]),
            errno(libc::EPERM)
        );
        assert_eq!(verdict(&desktop, nr("memfd_create"), [0; 6]), ALLOW);
        // Both profiles keep the rest.
        assert_eq!(verdict(&desktop, nr("ptrace"), [0; 6]), errno(libc::EPERM));
    }

    #[test]
    fn personality_is_allowed_only_to_ask_or_to_keep_the_default() {
        let c = desktop();
        let p = |v: u64| [v, 0, 0, 0, 0, 0];
        assert_eq!(verdict(&c, nr("personality"), p(0)), ALLOW);
        assert_eq!(verdict(&c, nr("personality"), p(0xffff_ffff)), ALLOW);
        for persona in [
            0x0040_0000u64, /* ADDR_NO_RANDOMIZE */
            0x0040_0000 | 0x0100_0000,
            0x0400_0000, /* READ_IMPLIES_EXEC */
            8,
        ] {
            assert_eq!(
                verdict(&c, nr("personality"), p(persona)),
                errno(libc::EPERM),
                "{persona:#x}"
            );
        }
    }

    #[test]
    fn foreign_architectures_are_killed_and_x32_numbers_are_refused() {
        let c = desktop();
        let d = |arch: u32, n: u32| Data {
            nr: n,
            arch,
            args: [0; 6],
        };
        let run_all = |d: &Data| {
            c.programs()
                .iter()
                .map(|p| run(p, d))
                .min_by_key(|v| (v & SECCOMP_RET_ACTION_FULL) as i32)
                .unwrap()
        };
        // 32-bit x86 (AUDIT_ARCH_I386) reaches the same kernel with other numbers.
        assert_eq!(run_all(&d(0x4000_0003, 1)), libc::SECCOMP_RET_KILL_PROCESS);
        #[cfg(target_arch = "x86_64")]
        {
            assert_eq!(
                run_all(&d(AUDIT_ARCH, 0x4000_0000 | 39)),
                errno(libc::ENOSYS),
                "x32 getpid"
            );
            assert_eq!(
                run_all(&d(AUDIT_ARCH, 0x4000_0000 | nr("ptrace") as u32)),
                errno(libc::ENOSYS)
            );
            assert_eq!(run_all(&d(AUDIT_ARCH, 39)), ALLOW);
        }
    }

    #[test]
    fn the_programs_fit_the_kernel_limit_and_every_denied_syscall_is_counted() {
        for c in [desktop(), strict()] {
            for p in c.programs() {
                assert!(p.len() < 4096, "{} instructions", p.len());
            }
            assert!(c.denied > 60, "{} syscalls denied", c.denied);
        }
        assert!(
            strict().denied > desktop().denied,
            "strict also names memfd_create, memfd_secret, execveat"
        );
    }

    #[test]
    fn mutation_removing_a_rule_is_noticed_by_the_verdict_tests() {
        // The check that the tests above have teeth: a profile without ptrace allows ptrace.
        let arch = {
            #[cfg(target_arch = "x86_64")]
            {
                TargetArch::x86_64
            }
            #[cfg(target_arch = "aarch64")]
            {
                TargetArch::aarch64
            }
        };
        let f = SeccompFilter::new(
            BTreeMap::from([(nr("mount"), Vec::new())]),
            SeccompAction::Allow,
            SeccompAction::Errno(libc::EPERM as u32),
            arch,
        )
        .unwrap();
        let broken = Compiled {
            programs: vec![BpfProgram::try_from(f).unwrap()],
            denied: 1,
            unresolved: vec![],
            profile: SeccompProfile::Desktop,
        };
        assert_eq!(verdict(&broken, nr("ptrace"), [0; 6]), ALLOW);
        assert_eq!(verdict(&broken, nr("mount"), [0; 6]), errno(libc::EPERM));
    }

    // ---- decisions ----------------------------------------------------------------------------

    fn caps(s: SeccompSupport) -> KernelCaps {
        KernelCaps {
            landlock: crate::kernel_caps::LandlockSupport::NotBuilt,
            lsm: crate::kernel_caps::LsmList::Unreadable("n/a".into()),
            seccomp: s,
            self_seccomp_mode: Some(0),
        }
    }

    #[test]
    fn modes_decide_what_an_unavailable_filter_means() {
        let ok = caps(SeccompSupport::Available);
        let no = caps(SeccompSupport::Unavailable("EPERM from seccomp(2)".into()));
        let pol = |mode| SeccompPolicy {
            mode,
            profile: SeccompProfile::Desktop,
        };
        let (c, r) = decide(pol(EnforceMode::Required), &ok).unwrap();
        assert!(c.is_some());
        assert_eq!(r.state, EnforcementState::Enforced);
        assert!(r.enforced.contains(&"profile=desktop".to_string()));
        assert!(r.enforced.iter().any(|e| e.starts_with("denied_syscalls=")));
        assert!(r.gaps.is_empty());

        let (c, r) = decide(pol(EnforceMode::BestEffort), &no).unwrap();
        assert!(c.is_none());
        assert_eq!(r.state, EnforcementState::Unavailable);
        assert_eq!(r.gaps[0].code, GapCode::SeccompUnavailable);
        assert!(r.gaps[0].detail.contains("EPERM from seccomp(2)"));
        assert!(r.enforced.is_empty(), "nothing may be claimed: {r:?}");

        let refusal = decide(pol(EnforceMode::Required), &no).err().unwrap();
        assert_eq!(refusal.gaps[0].code, GapCode::SeccompUnavailable);

        let (c, r) = decide(pol(EnforceMode::Off), &no).unwrap();
        assert!(c.is_none());
        assert_eq!(r.gaps[0].code, GapCode::DisabledByPolicy);
    }

    #[test]
    fn the_real_trial_install_works_on_a_throwaway_thread_and_leaves_this_thread_alone() {
        let before = std::fs::read_to_string("/proc/thread-self/status").unwrap();
        let had = |s: &str| {
            s.lines()
                .find(|l| l.starts_with("Seccomp_filters:"))
                .map(str::to_string)
        };
        let support = trial_install();
        let after = std::fs::read_to_string("/proc/thread-self/status").unwrap();
        assert_eq!(
            had(&before),
            had(&after),
            "the probe must not filter the calling thread"
        );
        eprintln!("seccomp trial install on this host: {support:?}");
        assert_eq!(support, SeccompSupport::Available);
    }
}
