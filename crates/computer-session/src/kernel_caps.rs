//! What the running kernel (and the state of this very process) lets the process tier enforce.
//!
//! Everything the hardening code decides about Landlock and seccomp starts from a
//! [`KernelProbe`]: one trait, one real implementation ([`SystemProbe`]) and one scripted
//! implementation ([`FixedProbe`]) so that every state a kernel can be in has a test.
//!
//! The probe deliberately does not use the `landlock` crate's own status, because that status
//! folds every failure except `EOPNOTSUPP` into "not implemented". Telling the cases apart
//! matters to an operator:
//!
//! | `landlock_create_ruleset(NULL, 0, VERSION)` | meaning |
//! |---|---|
//! | returns `n >= 1` | Landlock ABI `n` |
//! | `ENOSYS` | the kernel is built without Landlock, **or** a seccomp filter hides the syscall |
//! | `EOPNOTSUPP` | built in but disabled at boot (`lsm=` / `CONFIG_LSM` leaves `landlock` out) |
//! | `EPERM`/`EACCES` | a policy (seccomp, another LSM) refuses the call |
//!
//! The LSM list (`/sys/kernel/security/lsm`) is corroborating evidence only: securityfs is often
//! not mounted (a container, a micro-VM), so its absence says nothing.

use std::fmt;
use std::io;
use std::path::PathBuf;

/// Where the kernel lists the active LSMs, when securityfs is mounted.
pub const LSM_LIST_PATH: &str = "/sys/kernel/security/lsm";

/// What `landlock_create_ruleset(NULL, 0, LANDLOCK_CREATE_RULESET_VERSION)` said.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LandlockSupport {
    /// The kernel enforces Landlock at this ABI version.
    Available {
        /// The ABI version the kernel reports (1 = Linux 5.13, 2 = 5.19, 3 = 6.2, 4 = 6.7,
        /// 5 = 6.10, 6 = 6.12, 7 = 6.15 ...).
        abi: u32,
    },
    /// `ENOSYS`: not built into the kernel, or hidden by a seccomp filter.
    NotBuilt,
    /// `EOPNOTSUPP`: built in, disabled at boot.
    DisabledAtBoot,
    /// `EPERM` or `EACCES`: refused by a policy.
    Blocked,
    /// Any other errno (the number is kept).
    Unknown(i32),
}

impl LandlockSupport {
    /// Maps the errno of the probing syscall.
    #[must_use]
    pub fn from_errno(errno: i32) -> Self {
        match errno {
            libc::ENOSYS => Self::NotBuilt,
            libc::EOPNOTSUPP => Self::DisabledAtBoot,
            libc::EPERM | libc::EACCES => Self::Blocked,
            other => Self::Unknown(other),
        }
    }
}

/// The active Linux Security Modules, when the kernel will say.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LsmList {
    /// The list, in the order the kernel stacks them.
    Listed(Vec<String>),
    /// securityfs is not mounted or not readable; the reason is kept for the report.
    Unreadable(String),
}

impl LsmList {
    /// Parses the content of `/sys/kernel/security/lsm` (`lockdown,capability,landlock,...`).
    #[must_use]
    pub fn parse(text: &str) -> Self {
        let list: Vec<String> = text
            .trim()
            .split(',')
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string)
            .collect();
        if list.is_empty() {
            Self::Unreadable("the LSM list is empty".into())
        } else {
            Self::Listed(list)
        }
    }

    /// `Some(true)` when the list names `landlock`, `Some(false)` when it is known not to,
    /// `None` when the list could not be read.
    #[must_use]
    pub fn has_landlock(&self) -> Option<bool> {
        match self {
            Self::Listed(l) => Some(l.iter().any(|s| s == "landlock")),
            Self::Unreadable(_) => None,
        }
    }
}

/// Whether a seccomp-bpf filter can be installed by this process.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SeccompSupport {
    /// A filter was installed on a throwaway thread.
    Available,
    /// It could not be; the reason is an errno or a message.
    Unavailable(String),
}

/// What a trial Landlock restriction of a throwaway thread did.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RestrictTrial {
    /// Every right of the trial ruleset is enforced.
    Enforced,
    /// The kernel enforces only part of what was asked.
    Partial,
    /// The call succeeded but enforced nothing.
    NotEnforced,
    /// The call failed (for example `E2BIG`: this process already has 16 stacked domains).
    Failed {
        /// errno, when there was one.
        errno: Option<i32>,
        /// What failed.
        detail: String,
    },
}

/// How the hardening code asks the kernel what it can do.
///
/// Implementations must be cheap and side-effect free for the process (a probe that restricts
/// anything does so on a throwaway thread).
pub trait KernelProbe: fmt::Debug + Send + Sync + 'static {
    /// The Landlock ABI, or why there is none.
    fn landlock(&self) -> LandlockSupport;

    /// The active LSM list.
    fn lsm(&self) -> LsmList;

    /// Whether a seccomp filter can be installed.
    fn seccomp(&self) -> SeccompSupport;

    /// The `Seccomp:` mode of this process (0 off, 1 strict, 2 filter), when readable.
    fn self_seccomp_mode(&self) -> Option<u32>;

    /// Restricts a throwaway thread with a Landlock ruleset that handles the rights of `abi`
    /// (and the signal scope from ABI 6), granting read access to `/`. This is the check that
    /// the call chain `create_ruleset`, `add_rule`, `restrict_self` really works for this
    /// process now, which the version probe alone cannot tell (`restrict_self` fails with
    /// `E2BIG` after 16 nested domains, `EPERM` under some policies).
    fn landlock_trial(&self, abi: u32) -> RestrictTrial;
}

/// The real kernel.
#[derive(Clone, Debug)]
pub struct SystemProbe {
    lsm_file: PathBuf,
    status_file: PathBuf,
}

impl Default for SystemProbe {
    fn default() -> Self {
        Self {
            lsm_file: PathBuf::from(LSM_LIST_PATH),
            status_file: PathBuf::from("/proc/self/status"),
        }
    }
}

impl SystemProbe {
    /// Reads the LSM list from `path` instead of securityfs (for a securityfs mounted
    /// elsewhere, and for tests).
    #[must_use]
    pub fn with_lsm_file(mut self, path: impl Into<PathBuf>) -> Self {
        self.lsm_file = path.into();
        self
    }
}

#[expect(
    unsafe_code,
    reason = "a raw landlock_create_ruleset(NULL, 0, VERSION) call: the landlock crate hides the errno"
)]
fn landlock_version_syscall() -> Result<u32, i32> {
    // SAFETY: with a NULL attribute pointer, size 0 and the VERSION flag the kernel dereferences
    // nothing and changes nothing; it only returns the ABI version or an errno.
    let r = unsafe {
        libc::syscall(
            libc::SYS_landlock_create_ruleset,
            std::ptr::null::<libc::c_void>(),
            0usize,
            1u32, // LANDLOCK_CREATE_RULESET_VERSION
        )
    };
    if r < 0 {
        Err(io::Error::last_os_error().raw_os_error().unwrap_or(0))
    } else {
        Ok(u32::try_from(r).unwrap_or(u32::MAX))
    }
}

impl KernelProbe for SystemProbe {
    fn landlock(&self) -> LandlockSupport {
        // Landlock is process state of the kernel, not of a thread: asking from any thread works.
        match landlock_version_syscall() {
            Ok(abi) => LandlockSupport::Available { abi },
            Err(errno) => LandlockSupport::from_errno(errno),
        }
    }

    fn lsm(&self) -> LsmList {
        match std::fs::read_to_string(&self.lsm_file) {
            Ok(text) => LsmList::parse(&text),
            Err(e) => LsmList::Unreadable(format!("{}: {e}", self.lsm_file.display())),
        }
    }

    fn seccomp(&self) -> SeccompSupport {
        crate::seccomp::trial_install()
    }

    fn self_seccomp_mode(&self) -> Option<u32> {
        let text = std::fs::read_to_string(&self.status_file).ok()?;
        text.lines()
            .find_map(|l| l.strip_prefix("Seccomp:"))
            .and_then(|v| v.trim().parse().ok())
    }

    fn landlock_trial(&self, abi: u32) -> RestrictTrial {
        crate::landlock_plan::trial_restrict(abi)
    }
}

/// A scripted kernel, for tests and for dry-running a policy against a kernel you do not have.
///
/// Anything left `None` is answered by the real kernel; so `FixedProbe::landlock_abi(3)` on a
/// modern kernel produces a policy that handles only the ABI 3 rights, and that policy is then
/// enforced by the real kernel.
#[derive(Clone, Debug, Default)]
pub struct FixedProbe {
    /// Replaces the Landlock version probe.
    pub landlock: Option<LandlockSupport>,
    /// Replaces the LSM list.
    pub lsm: Option<LsmList>,
    /// Replaces the seccomp installability probe.
    pub seccomp: Option<SeccompSupport>,
    /// Replaces the `Seccomp:` mode of this process.
    pub self_seccomp_mode: Option<Option<u32>>,
    /// Replaces the trial restriction.
    pub trial: Option<RestrictTrial>,
}

impl FixedProbe {
    /// A kernel whose Landlock ABI is `abi`.
    #[must_use]
    pub fn landlock_abi(abi: u32) -> Self {
        Self {
            landlock: Some(LandlockSupport::Available { abi }),
            ..Self::default()
        }
    }

    /// A kernel whose Landlock probe says `support`.
    #[must_use]
    pub fn landlock_is(support: LandlockSupport) -> Self {
        Self {
            landlock: Some(support),
            ..Self::default()
        }
    }
}

impl KernelProbe for FixedProbe {
    fn landlock(&self) -> LandlockSupport {
        self.landlock
            .clone()
            .unwrap_or_else(|| SystemProbe::default().landlock())
    }

    fn lsm(&self) -> LsmList {
        self.lsm
            .clone()
            .unwrap_or_else(|| SystemProbe::default().lsm())
    }

    fn seccomp(&self) -> SeccompSupport {
        self.seccomp
            .clone()
            .unwrap_or_else(|| SystemProbe::default().seccomp())
    }

    fn self_seccomp_mode(&self) -> Option<u32> {
        self.self_seccomp_mode
            .unwrap_or_else(|| SystemProbe::default().self_seccomp_mode())
    }

    fn landlock_trial(&self, abi: u32) -> RestrictTrial {
        self.trial
            .clone()
            .unwrap_or_else(|| SystemProbe::default().landlock_trial(abi))
    }
}

/// One reading of everything the policy depends on.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct KernelCaps {
    /// Landlock.
    pub landlock: LandlockSupport,
    /// LSM list.
    pub lsm: LsmList,
    /// seccomp installability.
    pub seccomp: SeccompSupport,
    /// This process's own seccomp mode.
    pub self_seccomp_mode: Option<u32>,
}

impl KernelCaps {
    /// Probes now.
    #[must_use]
    pub fn detect(probe: &dyn KernelProbe) -> Self {
        Self {
            landlock: probe.landlock(),
            lsm: probe.lsm(),
            seccomp: probe.seccomp(),
            self_seccomp_mode: probe.self_seccomp_mode(),
        }
    }

    /// A stable machine code and a human sentence for why Landlock is not usable, or `None` when
    /// the version probe says it is.
    #[must_use]
    pub fn landlock_unavailable(&self) -> Option<(crate::enforcement::GapCode, String)> {
        use crate::enforcement::GapCode;
        let in_list = self.lsm.has_landlock();
        let filtered = self.self_seccomp_mode == Some(2);
        match &self.landlock {
            LandlockSupport::Available { .. } => None,
            LandlockSupport::NotBuilt => Some(if in_list == Some(true) && filtered {
                (
                    GapCode::LandlockBlocked,
                    "landlock_create_ruleset returns ENOSYS although the LSM list names landlock \
                     and this process runs under a seccomp filter: the filter is hiding Landlock"
                        .into(),
                )
            } else if in_list == Some(false) {
                (
                    GapCode::LandlockNotBuilt,
                    format!(
                        "landlock_create_ruleset returns ENOSYS and the LSM list ({}) has no \
                         landlock: the kernel has no Landlock{}",
                        self.lsm_text(),
                        if filtered {
                            " (or a seccomp filter hides it)"
                        } else {
                            ""
                        }
                    ),
                )
            } else {
                (
                    GapCode::LandlockNotBuilt,
                    format!(
                        "landlock_create_ruleset returns ENOSYS: the kernel is built without \
                         Landlock{}",
                        if filtered {
                            " or a seccomp filter on this process hides it"
                        } else {
                            ""
                        }
                    ),
                )
            }),
            LandlockSupport::DisabledAtBoot => Some((
                GapCode::LandlockDisabledAtBoot,
                match in_list {
                    Some(false) => format!(
                        "Landlock is disabled at boot: the LSM list ({}) leaves landlock out \
                         (lsm= boot parameter or CONFIG_LSM)",
                        self.lsm_text()
                    ),
                    _ => "Landlock is disabled at boot (landlock_create_ruleset returns \
                          EOPNOTSUPP; add landlock to lsm= / CONFIG_LSM)"
                        .into(),
                },
            )),
            LandlockSupport::Blocked => Some((
                GapCode::LandlockBlocked,
                format!(
                    "landlock_create_ruleset is refused with EPERM/EACCES{}",
                    if filtered {
                        " (this process runs under a seccomp filter)"
                    } else {
                        " (a security policy denies it)"
                    }
                ),
            )),
            LandlockSupport::Unknown(e) => Some((
                GapCode::LandlockProbeError,
                format!(
                    "landlock_create_ruleset failed unexpectedly: {}",
                    errno_text(*e)
                ),
            )),
        }
    }

    fn lsm_text(&self) -> String {
        match &self.lsm {
            LsmList::Listed(l) => l.join(","),
            LsmList::Unreadable(why) => format!("unreadable: {why}"),
        }
    }
}

/// `errno` as `NAME (text)`.
#[must_use]
pub fn errno_text(errno: i32) -> String {
    let name = match errno {
        libc::EPERM => "EPERM",
        libc::EACCES => "EACCES",
        libc::ENOSYS => "ENOSYS",
        libc::EOPNOTSUPP => "EOPNOTSUPP",
        libc::E2BIG => "E2BIG",
        libc::EINVAL => "EINVAL",
        libc::ENOMEM => "ENOMEM",
        libc::EBUSY => "EBUSY",
        libc::ENOENT => "ENOENT",
        libc::EROFS => "EROFS",
        libc::EEXIST => "EEXIST",
        libc::EFAULT => "EFAULT",
        _ => "errno",
    };
    format!("{name} {errno} ({})", io::Error::from_raw_os_error(errno))
}

impl fmt::Display for LandlockSupport {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Available { abi } => write!(f, "available (ABI {abi})"),
            Self::NotBuilt => f.write_str("not built (ENOSYS)"),
            Self::DisabledAtBoot => f.write_str("disabled at boot (EOPNOTSUPP)"),
            Self::Blocked => f.write_str("blocked (EPERM)"),
            Self::Unknown(e) => write!(f, "unknown ({})", errno_text(*e)),
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;
    use crate::enforcement::GapCode;

    fn caps(landlock: LandlockSupport, lsm: LsmList, filtered: bool) -> KernelCaps {
        KernelCaps {
            landlock,
            lsm,
            seccomp: SeccompSupport::Available,
            self_seccomp_mode: Some(if filtered { 2 } else { 0 }),
        }
    }

    fn lsm(s: &str) -> LsmList {
        LsmList::parse(s)
    }

    #[test]
    fn errno_mapping_is_exact() {
        assert_eq!(
            LandlockSupport::from_errno(libc::ENOSYS),
            LandlockSupport::NotBuilt
        );
        assert_eq!(
            LandlockSupport::from_errno(libc::EOPNOTSUPP),
            LandlockSupport::DisabledAtBoot
        );
        assert_eq!(
            LandlockSupport::from_errno(libc::EPERM),
            LandlockSupport::Blocked
        );
        assert_eq!(
            LandlockSupport::from_errno(libc::EACCES),
            LandlockSupport::Blocked
        );
        assert_eq!(
            LandlockSupport::from_errno(libc::EFAULT),
            LandlockSupport::Unknown(libc::EFAULT)
        );
    }

    #[test]
    fn the_lsm_list_parses_what_the_kernel_prints() {
        assert_eq!(
            lsm("lockdown,capability,landlock,selinux,bpf\n"),
            LsmList::Listed(
                ["lockdown", "capability", "landlock", "selinux", "bpf"]
                    .map(String::from)
                    .to_vec()
            )
        );
        assert_eq!(
            lsm("lockdown,capability,landlock\n").has_landlock(),
            Some(true)
        );
        assert_eq!(lsm("capability,selinux\n").has_landlock(), Some(false));
        assert!(matches!(lsm(""), LsmList::Unreadable(_)));
        assert!(matches!(lsm("\n,,\n"), LsmList::Unreadable(_)));
        assert_eq!(lsm("").has_landlock(), None);
    }

    #[test]
    fn every_failure_has_its_own_code_and_a_sentence_that_names_the_evidence() {
        let with = lsm("lockdown,capability,landlock,bpf");
        let without = lsm("lockdown,capability,selinux,bpf");
        let none = LsmList::Unreadable("no securityfs".into());
        let cases = [
            // (support, lsm, under seccomp, expected code, fragment)
            (
                LandlockSupport::NotBuilt,
                without.clone(),
                false,
                GapCode::LandlockNotBuilt,
                "no landlock",
            ),
            (
                LandlockSupport::NotBuilt,
                none.clone(),
                false,
                GapCode::LandlockNotBuilt,
                "built without Landlock",
            ),
            (
                LandlockSupport::NotBuilt,
                none.clone(),
                true,
                GapCode::LandlockNotBuilt,
                "seccomp filter",
            ),
            (
                LandlockSupport::NotBuilt,
                with.clone(),
                true,
                GapCode::LandlockBlocked,
                "hiding Landlock",
            ),
            (
                LandlockSupport::DisabledAtBoot,
                without.clone(),
                false,
                GapCode::LandlockDisabledAtBoot,
                "leaves landlock out",
            ),
            (
                LandlockSupport::DisabledAtBoot,
                none.clone(),
                false,
                GapCode::LandlockDisabledAtBoot,
                "EOPNOTSUPP",
            ),
            (
                LandlockSupport::Blocked,
                with.clone(),
                true,
                GapCode::LandlockBlocked,
                "seccomp filter",
            ),
            (
                LandlockSupport::Blocked,
                with,
                false,
                GapCode::LandlockBlocked,
                "security policy",
            ),
            (
                LandlockSupport::Unknown(libc::EFAULT),
                none,
                false,
                GapCode::LandlockProbeError,
                "EFAULT",
            ),
        ];
        for (support, l, filtered, code, fragment) in cases {
            let (got, text) = caps(support.clone(), l, filtered)
                .landlock_unavailable()
                .unwrap();
            assert_eq!(got, code, "{support:?}");
            assert!(text.contains(fragment), "{support:?}: {text}");
        }
        assert!(caps(LandlockSupport::Available { abi: 3 }, without, false)
            .landlock_unavailable()
            .is_none());
    }

    #[test]
    fn the_real_probe_agrees_with_the_syscall_on_this_host() {
        // Whatever the host is, the probe must classify, not guess: a version means ABI >= 1.
        match SystemProbe::default().landlock() {
            LandlockSupport::Available { abi } => assert!(abi >= 1),
            other => eprintln!("host Landlock: {other}"),
        }
    }

    #[test]
    fn an_unreadable_lsm_file_is_reported_not_assumed() {
        let p = SystemProbe::default().with_lsm_file("/nonexistent/security/lsm");
        assert!(matches!(p.lsm(), LsmList::Unreadable(why) if why.contains("/nonexistent")));
        let dir = tempfile::tempdir().unwrap();
        let f = dir.path().join("lsm");
        std::fs::write(&f, "capability,landlock\n").unwrap();
        assert_eq!(
            SystemProbe::default()
                .with_lsm_file(&f)
                .lsm()
                .has_landlock(),
            Some(true)
        );
    }
}
