//! The one place in this crate that needs `unsafe`: installing a `pre_exec` hook that confines a
//! child between `fork` and `exec`.
//!
//! Why it cannot be avoided: `std::process::Command::pre_exec` is an `unsafe fn`, because the
//! closure runs in the forked child where only async-signal-safe operations are strictly allowed.
//! Everything done inside is a plain system call (`setrlimit`, `prctl`, `close_range`) or the
//! Landlock restriction, whose ruleset (and every allocation it needs) was built in the parent
//! before the fork; the child only calls `landlock_restrict_self`. The alternative, wrapping the
//! program in `setpriv`/`prlimit` binaries, would add programs to the trusted base and cannot
//! apply Landlock.
//!
//! The hook fails closed: any error aborts the spawn, so a child is never exec'd half-confined.

use landlock::RulesetCreated;
use std::io;
use std::os::unix::process::CommandExt;
use std::process::Command;

/// A resource limit to apply.
#[derive(Clone, Copy, Debug)]
pub(crate) enum Rlimit {
    Cpu(u64),
    AddressSpace(u64),
    OpenFiles(u64),
    Processes(u64),
    FileSize(u64),
    Core(u64),
}

impl Rlimit {
    pub(crate) fn name(self) -> &'static str {
        match self {
            Rlimit::Cpu(_) => "RLIMIT_CPU",
            Rlimit::AddressSpace(_) => "RLIMIT_AS",
            Rlimit::OpenFiles(_) => "RLIMIT_NOFILE",
            Rlimit::Processes(_) => "RLIMIT_NPROC",
            Rlimit::FileSize(_) => "RLIMIT_FSIZE",
            Rlimit::Core(_) => "RLIMIT_CORE",
        }
    }
}

/// What to impose on the child.
pub(crate) struct ChildPolicy {
    pub rlimits: Vec<Rlimit>,
    pub landlock: Option<RulesetCreated>,
}

/// Installs the policy on `cmd`. Always sets `no_new_privs` and marks descriptors above 2
/// close-on-exec (so nothing the parent holds leaks into the child).
#[expect(
    unsafe_code,
    reason = "Command::pre_exec is unsafe; see the module comment"
)]
pub(crate) fn install(cmd: &mut Command, policy: ChildPolicy) {
    let ChildPolicy { rlimits, landlock } = policy;
    let mut landlock = landlock;
    // SAFETY: the closure only performs system calls and consumes a ruleset built before the fork;
    // it does not touch locks held by other threads of the parent.
    unsafe {
        cmd.pre_exec(move || {
            for r in &rlimits {
                let (resource, value) = match *r {
                    Rlimit::Cpu(v) => (libc::RLIMIT_CPU, v),
                    Rlimit::AddressSpace(v) => (libc::RLIMIT_AS, v),
                    Rlimit::OpenFiles(v) => (libc::RLIMIT_NOFILE, v),
                    Rlimit::Processes(v) => (libc::RLIMIT_NPROC, v),
                    Rlimit::FileSize(v) => (libc::RLIMIT_FSIZE, v),
                    Rlimit::Core(v) => (libc::RLIMIT_CORE, v),
                };
                let lim = libc::rlimit {
                    rlim_cur: value,
                    rlim_max: value,
                };
                if libc::setrlimit(resource, &lim) != 0 {
                    return Err(io::Error::last_os_error());
                }
            }
            if libc::prctl(libc::PR_SET_NO_NEW_PRIVS, 1, 0, 0, 0) != 0 {
                return Err(io::Error::last_os_error());
            }
            if let Some(ruleset) = landlock.take() {
                ruleset
                    .restrict_self()
                    .map_err(|e| io::Error::other(format!("landlock: {e}")))?;
            }
            // CLOSE_RANGE_CLOEXEC (1 << 2): mark, rather than close, so std's own exec-error pipe
            // keeps working until the exec happens.
            if libc::syscall(libc::SYS_close_range, 3u32, u32::MAX, 4u32) != 0 {
                return Err(io::Error::last_os_error());
            }
            Ok(())
        });
    }
}
