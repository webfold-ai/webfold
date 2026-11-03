//! The one place in this crate that needs `unsafe`: installing a `pre_exec` hook that confines a
//! child between `fork` and `exec`.
//!
//! Why it cannot be avoided: `std::process::Command::pre_exec` is an `unsafe fn`, because the
//! closure runs in the forked child where only async-signal-safe operations are strictly allowed.
//! Everything done inside is a plain system call (`write` of `0` to a cgroup file opened by the
//! parent, `setrlimit`, `prctl`, `close_range`), the Landlock restriction, or the seccomp filter
//! install. The Landlock ruleset and the seccomp programs (and every allocation they need) were
//! built in the parent before the fork; the child only calls `landlock_restrict_self` and
//! `seccomp(SECCOMP_SET_MODE_FILTER)` (through `seccompiler::apply_filter`, a safe function that
//! allocates nothing on its success path). The alternative, wrapping the program in
//! `setpriv`/`prlimit` binaries, would add programs to the trusted base and cannot apply
//! Landlock, seccomp or a cgroup placement before the first instruction runs.
//!
//! Order matters: cgroup placement first (so nothing is charged outside the limits), then rlimits
//! and `no_new_privs` (after the optional switch to the Computer's own uid and gid), then Landlock, then seccomp last (the filter must not forbid the calls
//! the earlier steps make, and `close_range` and `execve` stay allowed), then descriptors.
//!
//! The hook fails closed: any error aborts the spawn, so a child is never exec'd half-confined.
//! Whether a control is wanted at all, and what to do when the host cannot provide it, is decided
//! before the fork (`landlock_plan`, `seccomp`, `cgroup`); the hook only enforces what it was given.

use crate::seccomp::Compiled;
use landlock::RulesetCreated;
use std::fs::File;
use std::io;
use std::os::fd::AsRawFd;
use std::os::unix::process::CommandExt;
use std::process::Command;
use std::sync::Arc;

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
    /// Filters to install after Landlock.
    pub seccomp: Option<Arc<Compiled>>,
    /// `cgroup.procs` descriptors the child writes `0` to (itself) before anything else.
    pub cgroup_procs: Option<Arc<Vec<File>>>,
    /// The uid and gid to run as (supplementary groups are dropped). Applied after cgroup
    /// placement and before the resource limits, so `RLIMIT_NPROC` counts that uid's processes.
    pub identity: Option<(u32, u32)>,
}

/// Installs the policy on `cmd`. Always sets `no_new_privs` and marks descriptors above 2
/// close-on-exec (so nothing the parent holds leaks into the child).
#[expect(
    unsafe_code,
    reason = "Command::pre_exec is unsafe; see the module comment"
)]
pub(crate) fn install(cmd: &mut Command, policy: ChildPolicy) {
    let ChildPolicy {
        rlimits,
        landlock,
        seccomp,
        cgroup_procs,
        identity,
    } = policy;
    let mut landlock = landlock;
    // SAFETY: the closure only performs system calls and consumes a ruleset built before the fork;
    // it does not touch locks held by other threads of the parent.
    unsafe {
        cmd.pre_exec(move || {
            // The most descriptors the parent could hold, read before the rlimits below lower it
            // (only the fallback for kernels without `close_range` needs it).
            let mut nofile = libc::rlimit {
                rlim_cur: 0,
                rlim_max: 0,
            };
            let fd_limit = if libc::getrlimit(libc::RLIMIT_NOFILE, &raw mut nofile) == 0 {
                nofile.rlim_cur.min(1 << 20)
            } else {
                1 << 16
            };
            if let Some(files) = &cgroup_procs {
                for f in files.iter() {
                    // "0" means "the writing process". One write(2): cgroup files take a whole value.
                    if libc::write(f.as_raw_fd(), b"0".as_ptr().cast(), 1) != 1 {
                        return Err(io::Error::last_os_error());
                    }
                }
            }
            if let Some((uid, gid)) = identity {
                // Groups first, then the gid, then the uid: after setuid the process may no
                // longer be allowed to change the others.
                if libc::setgroups(0, std::ptr::null()) != 0
                    || libc::setgid(gid) != 0
                    || libc::setuid(uid) != 0
                {
                    return Err(io::Error::last_os_error());
                }
            }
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
            if let Some(filters) = &seccomp {
                filters.install()?;
            }
            // CLOSE_RANGE_CLOEXEC (1 << 2): mark, rather than close, so std's own exec-error pipe
            // keeps working until the exec happens. `close_range` is Linux 5.9 and its CLOEXEC flag
            // 5.11: on older kernels (Ubuntu 20.04's 5.4, RHEL 8's 4.18) it fails with ENOSYS or
            // EINVAL and every descriptor up to the limit the parent could have opened is marked one
            // by one (found by running the hardening tests on a 5.4 kernel in the kernel lab: every
            // spawn failed with ENOSYS).
            if libc::syscall(libc::SYS_close_range, 3u32, u32::MAX, 4u32) != 0 {
                match io::Error::last_os_error().raw_os_error() {
                    Some(libc::ENOSYS | libc::EINVAL) => {
                        let limit = libc::c_int::try_from(fd_limit).unwrap_or(libc::c_int::MAX);
                        let mut fd: libc::c_int = 3;
                        while fd < limit {
                            // EBADF for a descriptor that is not open is the normal case.
                            libc::fcntl(fd, libc::F_SETFD, libc::FD_CLOEXEC);
                            fd += 1;
                        }
                    }
                    _ => return Err(io::Error::last_os_error()),
                }
            }
            Ok(())
        });
    }
}
