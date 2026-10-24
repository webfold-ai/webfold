//! From "what ABI does the kernel have" to "which rights does this Computer's ruleset handle, and
//! which does it not".
//!
//! The ruleset is built from the **kernel's** ABI, capped at the ABI the policy was written for
//! ([`POLICY_ABI`]), not from a constant. A right the kernel does not know is not requested, and
//! it is then *named* in the report as not enforced. This is the difference between
//! "best effort" and "silently unconfined": with ABI 2 the workload can still `truncate` any file
//! it has permission for, and the status says `landlock.truncate` is not enforced.
//!
//! | ABI | adds (Linux) | policy right |
//! |---|---|---|
//! | 1 | 5.13 | execute, read/write file, read dir, remove, make_* |
//! | 2 | 5.19 | `refer` (rename/link across directories) |
//! | 3 | 6.2 | `truncate` |
//! | 4 | 6.7 | TCP bind/connect (not used: the process tier does not isolate the network) |
//! | 5 | 6.10 | `ioctl_dev` |
//! | 6 | 6.12 | scope: signals to processes outside the domain (abstract unix sockets: not used, X11 needs them) |
//! | 7 | 6.15 | audit logging of denials (nothing to enforce) |
//!
//! Newer ABIs are treated as [`POLICY_ABI`]: a right the policy has not been written and tested
//! for (ABI 9's `resolve_unix` would stop connecting to the X socket) is never requested.

use crate::enforcement::{
    ControlReport, EnforceMode, EnforcementState, GapCode, HardeningRefusal, NotEnforced,
};
use crate::kernel_caps::{errno_text, KernelCaps, KernelProbe, LandlockSupport, RestrictTrial};
use landlock::{
    path_beneath_rules, Access, AccessFs, BitFlags, CompatLevel, Compatible, Ruleset, RulesetAttr,
    RulesetCreated, RulesetCreatedAttr, RulesetError, RulesetStatus, Scope, ABI,
};
use std::path::PathBuf;

/// The newest Landlock ABI the policy is written and tested for.
pub const POLICY_ABI: u32 = 6;

fn abi_of(n: u32) -> ABI {
    ABI::from(i32::try_from(n).unwrap_or(i32::MAX))
}

/// Snake case name of a right (`MakeSym` becomes `make_sym`).
fn right_name(r: AccessFs) -> String {
    let camel = format!("{r:?}");
    let mut out = String::new();
    for (i, c) in camel.chars().enumerate() {
        if c.is_ascii_uppercase() {
            if i > 0 {
                out.push('_');
            }
            out.push(c.to_ascii_lowercase());
        } else {
            out.push(c);
        }
    }
    out
}

/// Every filesystem right of the policy, with the ABI that introduced it.
fn fs_rights() -> Vec<(AccessFs, String, u32)> {
    AccessFs::from_all(ABI::V6)
        .iter()
        .map(|r| {
            let min = (1..=POLICY_ABI)
                .find(|n| AccessFs::from_all(abi_of(*n)).contains(r))
                .unwrap_or(POLICY_ABI);
            (r, right_name(r), min)
        })
        .collect()
}

/// What a Landlock ruleset for this Computer will handle.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LandlockPlan {
    /// The ABI the kernel reports.
    pub kernel_abi: u32,
    /// The ABI the ruleset is built for: `min(kernel_abi, POLICY_ABI)`.
    pub abi: u32,
    /// Names of the handled filesystem rights (and `scope_signal`).
    pub handled: Vec<String>,
    /// Policy rights the kernel's ABI cannot enforce.
    pub gaps: Vec<NotEnforced>,
}

impl LandlockPlan {
    /// The plan for a kernel with ABI `kernel_abi`.
    #[must_use]
    pub fn for_abi(kernel_abi: u32) -> Self {
        let abi = kernel_abi.min(POLICY_ABI);
        let mut handled = Vec::new();
        let mut gaps = Vec::new();
        for (_, name, min) in fs_rights() {
            if min <= abi {
                handled.push(name);
            } else {
                gaps.push(NotEnforced::new(
                    format!("landlock.{name}"),
                    GapCode::LandlockAbiTooOld,
                    format!("needs Landlock ABI {min}; the kernel has ABI {kernel_abi}"),
                ));
            }
        }
        if abi >= 6 {
            handled.push("scope_signal".into());
        } else {
            gaps.push(NotEnforced::new(
                "landlock.scope_signal",
                GapCode::LandlockAbiTooOld,
                format!(
                    "needs Landlock ABI 6; the kernel has ABI {kernel_abi}: the workload can \
                     signal processes outside its domain (Xvfb, the gateway)"
                ),
            ));
        }
        Self {
            kernel_abi,
            abi,
            handled,
            gaps,
        }
    }
}

/// What to do about Landlock for a Computer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum LandlockDecision {
    /// Not requested.
    Off,
    /// Build and enforce a ruleset.
    Enforce(LandlockPlan),
    /// Start without Landlock (best effort); the gaps say why.
    Skip,
}

/// Decides, from a probe reading, the mode and a trial restriction.
///
/// `Required` returns a [`HardeningRefusal`] naming everything that is missing; nothing has been
/// started when this runs.
pub(crate) fn decide(
    mode: EnforceMode,
    caps: &KernelCaps,
    probe: &dyn KernelProbe,
) -> Result<(LandlockDecision, ControlReport), HardeningRefusal> {
    if mode == EnforceMode::Off {
        return Ok((LandlockDecision::Off, ControlReport::off("landlock")));
    }
    let unavailable = |gaps: Vec<NotEnforced>| -> Result<_, HardeningRefusal> {
        if mode == EnforceMode::Required {
            Err(HardeningRefusal { gaps })
        } else {
            Ok((
                LandlockDecision::Skip,
                ControlReport {
                    mode,
                    state: EnforcementState::Unavailable,
                    enforced: Vec::new(),
                    gaps,
                },
            ))
        }
    };
    if let Some((code, why)) = caps.landlock_unavailable() {
        return unavailable(vec![NotEnforced::new("landlock", code, why)]);
    }
    let LandlockSupport::Available { abi: kernel_abi } = caps.landlock else {
        return unavailable(vec![NotEnforced::new(
            "landlock",
            GapCode::LandlockProbeError,
            "the Landlock probe gave no ABI",
        )]);
    };
    let plan = LandlockPlan::for_abi(kernel_abi);
    // The version probe says the kernel can; the trial says this process can, now.
    match probe.landlock_trial(plan.abi) {
        RestrictTrial::Enforced => {}
        RestrictTrial::Partial => {
            return unavailable(vec![NotEnforced::new(
                "landlock",
                GapCode::LandlockPartial,
                "a trial restriction was only partially enforced by the kernel",
            )]);
        }
        RestrictTrial::NotEnforced => {
            return unavailable(vec![NotEnforced::new(
                "landlock",
                GapCode::LandlockRestrictFailed,
                "a trial restriction succeeded but enforced nothing",
            )]);
        }
        RestrictTrial::Failed { errno, detail } => {
            let why = match errno {
                Some(e) => format!(
                    "landlock restrict_self failed for this process ({}): {detail}",
                    errno_text(e)
                ),
                None => format!("landlock restrict_self failed for this process: {detail}"),
            };
            return unavailable(vec![NotEnforced::new(
                "landlock",
                GapCode::LandlockRestrictFailed,
                why,
            )]);
        }
    }
    if mode == EnforceMode::Required && !plan.gaps.is_empty() {
        return Err(HardeningRefusal {
            gaps: plan.gaps.clone(),
        });
    }
    let state = if plan.gaps.is_empty() {
        EnforcementState::Enforced
    } else {
        EnforcementState::Partial
    };
    let mut enforced = vec![format!("abi={}", plan.abi)];
    enforced.extend(plan.handled.iter().map(|h| format!("handles:{h}")));
    let report = ControlReport {
        mode,
        state,
        enforced,
        gaps: plan.gaps.clone(),
    };
    Ok((LandlockDecision::Enforce(plan), report))
}

/// The paths a workload may use.
pub(crate) struct PathPolicy {
    /// Read and execute.
    pub exec: Vec<PathBuf>,
    /// Read only.
    pub read: Vec<PathBuf>,
    /// Devices: (path, writable).
    pub devices: &'static [(&'static str, bool)],
    /// Read and write, never execute.
    pub rw_noexec: Vec<PathBuf>,
    /// Directories where files may be created, used and removed by name, never listed.
    pub shm_dirs: Vec<PathBuf>,
    /// One file, read only.
    pub read_file: PathBuf,
    /// One file, read and write (the X socket).
    pub rw_file: PathBuf,
}

fn level(mode: EnforceMode) -> CompatLevel {
    if mode == EnforceMode::Required {
        CompatLevel::HardRequirement
    } else {
        CompatLevel::BestEffort
    }
}

/// Builds the ruleset for a Computer's workload. Runs in the parent, before the fork.
pub(crate) fn build_ruleset(
    plan: &LandlockPlan,
    mode: EnforceMode,
    paths: &PathPolicy,
) -> Result<RulesetCreated, RulesetError> {
    let abi = abi_of(plan.abi);
    let mut rs = Ruleset::default()
        .set_compatibility(level(mode))
        .handle_access(AccessFs::from_all(abi))?;
    if plan.abi >= 6 {
        rs = rs.scope(Scope::Signal)?;
    }
    let mut rs = rs.create()?;
    let read = AccessFs::from_read(abi);
    let no_exec =
        AccessFs::from_all(abi) & !(AccessFs::Execute | AccessFs::MakeChar | AccessFs::MakeBlock);
    let file_rw = AccessFs::ReadFile | AccessFs::WriteFile | AccessFs::Truncate;
    let file_rw: BitFlags<AccessFs> = file_rw & AccessFs::from_all(abi);

    rs = rs.add_rules(path_beneath_rules(&paths.exec, read))?;
    rs = rs.add_rules(path_beneath_rules(&paths.read, read & !AccessFs::Execute))?;
    for (dev, writable) in paths.devices {
        let access: BitFlags<AccessFs> = if *writable {
            AccessFs::ReadFile | AccessFs::WriteFile
        } else {
            AccessFs::ReadFile.into()
        };
        rs = rs.add_rules(path_beneath_rules([*dev], access))?;
    }
    // Read-write, never execute: whatever the workload writes cannot be run.
    rs = rs.add_rules(path_beneath_rules(&paths.rw_noexec, no_exec))?;
    let shm: BitFlags<AccessFs> = (AccessFs::MakeReg
        | AccessFs::ReadFile
        | AccessFs::WriteFile
        | AccessFs::Truncate
        | AccessFs::RemoveFile)
        & AccessFs::from_all(abi);
    rs = rs.add_rules(path_beneath_rules(&paths.shm_dirs, shm))?;
    rs = rs.add_rules(path_beneath_rules(
        [&paths.read_file],
        BitFlags::from(AccessFs::ReadFile),
    ))?;
    rs = rs.add_rules(path_beneath_rules([&paths.rw_file], file_rw))?;
    Ok(rs)
}

/// The real trial: restricts a throwaway thread and reports what the kernel did.
pub(crate) fn trial_restrict(abi: u32) -> RestrictTrial {
    let abi = abi.min(POLICY_ABI);
    let handle = std::thread::Builder::new()
        .name("landlock-trial".into())
        .spawn(move || -> Result<RulesetStatus, RulesetError> {
            let a = abi_of(abi);
            let mut rs = Ruleset::default().handle_access(AccessFs::from_all(a))?;
            if abi >= 6 {
                rs = rs.scope(Scope::Signal)?;
            }
            let created = rs
                .create()?
                .add_rules(path_beneath_rules(["/"], AccessFs::from_read(a)))?;
            Ok(created.restrict_self()?.ruleset)
        });
    let joined = match handle {
        Ok(h) => h.join(),
        Err(e) => {
            return RestrictTrial::Failed {
                errno: e.raw_os_error(),
                detail: format!("cannot start the trial thread: {e}"),
            }
        }
    };
    match joined {
        Ok(Ok(RulesetStatus::FullyEnforced)) => RestrictTrial::Enforced,
        Ok(Ok(RulesetStatus::PartiallyEnforced)) => RestrictTrial::Partial,
        Ok(Ok(RulesetStatus::NotEnforced)) => RestrictTrial::NotEnforced,
        Ok(Err(e)) => RestrictTrial::Failed {
            errno: error_errno(&e),
            detail: e.to_string(),
        },
        Err(_) => RestrictTrial::Failed {
            errno: None,
            detail: "the trial thread panicked".into(),
        },
    }
}

/// The errno somewhere in the error's source chain (`add_rule`, `create_ruleset` and
/// `restrict_self` all wrap an `io::Error`).
fn error_errno(e: &RulesetError) -> Option<i32> {
    let mut cur: Option<&(dyn std::error::Error + 'static)> = Some(e);
    while let Some(err) = cur {
        if let Some(io) = err.downcast_ref::<std::io::Error>() {
            return io.raw_os_error();
        }
        cur = err.source();
    }
    None
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;
    use crate::kernel_caps::{FixedProbe, LsmList, SeccompSupport};

    fn caps(landlock: LandlockSupport) -> KernelCaps {
        KernelCaps {
            landlock,
            lsm: LsmList::Unreadable("n/a".into()),
            seccomp: SeccompSupport::Available,
            self_seccomp_mode: Some(0),
        }
    }

    fn trial_ok() -> FixedProbe {
        FixedProbe {
            trial: Some(RestrictTrial::Enforced),
            ..FixedProbe::default()
        }
    }

    fn names(gaps: &[NotEnforced]) -> Vec<&str> {
        gaps.iter()
            .map(|g| g.control.trim_start_matches("landlock."))
            .collect()
    }

    #[test]
    fn rights_names_and_introducing_abis_come_from_the_crate() {
        let t: Vec<(String, u32)> = fs_rights().into_iter().map(|(_, n, m)| (n, m)).collect();
        let abi = |n: &str| t.iter().find(|(x, _)| x == n).map(|(_, m)| *m);
        assert_eq!(abi("execute"), Some(1));
        assert_eq!(abi("make_sym"), Some(1));
        assert_eq!(abi("refer"), Some(2));
        assert_eq!(abi("truncate"), Some(3));
        assert_eq!(abi("ioctl_dev"), Some(5));
        assert_eq!(t.len(), 16, "ABI 1..5 define 16 filesystem rights: {t:?}");
    }

    #[test]
    fn each_abi_handles_exactly_its_rights_and_names_the_rest() {
        // (kernel abi, rights missing, scope handled)
        let table: [(u32, &[&str], bool); 9] = [
            (
                1,
                &["refer", "truncate", "ioctl_dev", "scope_signal"],
                false,
            ),
            (2, &["truncate", "ioctl_dev", "scope_signal"], false),
            (3, &["ioctl_dev", "scope_signal"], false),
            (4, &["ioctl_dev", "scope_signal"], false),
            (5, &["scope_signal"], false),
            (6, &[], true),
            (7, &[], true),
            (8, &[], true),
            (9, &[], true),
        ];
        for (abi, missing, scope) in table {
            let plan = LandlockPlan::for_abi(abi);
            assert_eq!(plan.abi, abi.min(POLICY_ABI), "abi {abi}");
            let mut got = names(&plan.gaps);
            got.sort_unstable();
            let mut want = missing.to_vec();
            want.sort_unstable();
            assert_eq!(got, want, "abi {abi}");
            assert_eq!(plan.handled.contains(&"scope_signal".to_string()), scope);
            // handled + missing partition the policy: nothing is both, nothing is lost.
            let total = fs_rights().len() + 1;
            assert_eq!(plan.handled.len() + plan.gaps.len(), total, "abi {abi}");
            for g in &plan.gaps {
                assert_eq!(g.code, GapCode::LandlockAbiTooOld);
                assert!(g.detail.contains(&format!("ABI {abi}")), "{}", g.detail);
            }
        }
    }

    #[test]
    fn best_effort_degrades_per_abi_and_states_partial_until_the_full_policy_fits() {
        for abi in 1..=9 {
            let (d, report) = decide(
                EnforceMode::BestEffort,
                &caps(LandlockSupport::Available { abi }),
                &trial_ok(),
            )
            .unwrap();
            let LandlockDecision::Enforce(plan) = d else {
                panic!("abi {abi}: {d:?}")
            };
            assert_eq!(plan.kernel_abi, abi);
            if abi >= 6 {
                assert_eq!(report.state, EnforcementState::Enforced, "abi {abi}");
                assert!(report.gaps.is_empty());
            } else {
                assert_eq!(report.state, EnforcementState::Partial, "abi {abi}");
                assert!(!report.gaps.is_empty());
            }
            assert!(report.enforced.contains(&"handles:execute".to_string()));
        }
    }

    #[test]
    fn required_refuses_every_abi_below_the_policy_and_lists_what_is_missing() {
        for abi in 1..=9 {
            let r = decide(
                EnforceMode::Required,
                &caps(LandlockSupport::Available { abi }),
                &trial_ok(),
            );
            if abi >= 6 {
                assert!(r.is_ok(), "abi {abi}");
            } else {
                let refusal = r.unwrap_err();
                assert_eq!(refusal.gaps, LandlockPlan::for_abi(abi).gaps, "abi {abi}");
                assert!(refusal.to_string().contains("scope_signal"));
            }
        }
    }

    #[test]
    fn a_kernel_without_landlock_is_skipped_by_best_effort_and_refused_by_required() {
        for (support, code) in [
            (LandlockSupport::NotBuilt, GapCode::LandlockNotBuilt),
            (
                LandlockSupport::DisabledAtBoot,
                GapCode::LandlockDisabledAtBoot,
            ),
            (LandlockSupport::Blocked, GapCode::LandlockBlocked),
            (
                LandlockSupport::Unknown(libc::EFAULT),
                GapCode::LandlockProbeError,
            ),
        ] {
            let (d, report) =
                decide(EnforceMode::BestEffort, &caps(support.clone()), &trial_ok()).unwrap();
            assert_eq!(d, LandlockDecision::Skip, "{support:?}");
            assert_eq!(report.state, EnforcementState::Unavailable);
            assert_eq!(report.gaps.len(), 1);
            assert_eq!(report.gaps[0].code, code);
            assert!(
                report.enforced.is_empty(),
                "nothing may be claimed: {report:?}"
            );

            let refusal =
                decide(EnforceMode::Required, &caps(support.clone()), &trial_ok()).unwrap_err();
            assert_eq!(refusal.gaps.len(), 1);
            assert_eq!(refusal.gaps[0].code, code);
        }
    }

    #[test]
    fn off_never_probes_and_says_so() {
        let (d, report) = decide(
            EnforceMode::Off,
            &caps(LandlockSupport::NotBuilt),
            &trial_ok(),
        )
        .unwrap();
        assert_eq!(d, LandlockDecision::Off);
        assert_eq!(report.state, EnforcementState::Off);
        assert_eq!(report.gaps[0].code, GapCode::DisabledByPolicy);
    }

    #[test]
    fn a_trial_that_fails_beats_a_good_version_probe() {
        for (trial, code) in [
            (
                RestrictTrial::Failed {
                    errno: Some(libc::E2BIG),
                    detail: "too many nested domains".into(),
                },
                GapCode::LandlockRestrictFailed,
            ),
            (RestrictTrial::NotEnforced, GapCode::LandlockRestrictFailed),
            (RestrictTrial::Partial, GapCode::LandlockPartial),
        ] {
            let probe = FixedProbe {
                trial: Some(trial.clone()),
                ..FixedProbe::default()
            };
            let c = caps(LandlockSupport::Available { abi: 7 });
            let (d, report) = decide(EnforceMode::BestEffort, &c, &probe).unwrap();
            assert_eq!(d, LandlockDecision::Skip, "{trial:?}");
            assert_eq!(report.state, EnforcementState::Unavailable);
            assert_eq!(report.gaps[0].code, code);
            let refusal = decide(EnforceMode::Required, &c, &probe).unwrap_err();
            assert_eq!(refusal.gaps[0].code, code);
        }
        let e2big = decide(
            EnforceMode::BestEffort,
            &caps(LandlockSupport::Available { abi: 7 }),
            &FixedProbe {
                trial: Some(RestrictTrial::Failed {
                    errno: Some(libc::E2BIG),
                    detail: "x".into(),
                }),
                ..FixedProbe::default()
            },
        )
        .unwrap();
        assert!(e2big.1.gaps[0].detail.contains("E2BIG"), "{:?}", e2big.1);
    }

    #[test]
    fn the_real_trial_on_this_kernel_matches_the_version_probe() {
        let probe = crate::kernel_caps::SystemProbe::default();
        match probe.landlock() {
            LandlockSupport::Available { abi } => {
                assert_eq!(probe.landlock_trial(abi), RestrictTrial::Enforced);
            }
            other => {
                assert!(
                    !matches!(probe.landlock_trial(1), RestrictTrial::Enforced),
                    "{other}: a trial must not succeed where the probe says no"
                );
            }
        }
    }
}
