//! What hardening is **actually in force** for a Computer, and what is not.
//!
//! Three process-tier controls can be missing on a given host: Landlock (kernel), seccomp-bpf
//! (kernel and this process's own state) and cgroup limits (host delegation). Each is governed
//! by an [`EnforceMode`]:
//!
//! * `Off`: the operator turned it off. It is reported as `disabled_by_policy`.
//! * `BestEffort`: use whatever the host offers. Whatever it does not offer is listed in
//!   [`EnforcementReport::not_enforced`], logged, counted, and shown by the status endpoint.
//! * `Required`: refuse to create the Computer unless the whole control is enforceable. The
//!   refusal is a typed [`HardeningRefusal`] raised **before any process is started**.
//!
//! The report is built from facts the backend established (a probe, a trial restriction, the
//! values read back from the cgroup files), never from the configuration alone.

use std::fmt;
use std::sync::atomic::{AtomicU64, Ordering};

/// Governs one hardening control.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum EnforceMode {
    /// Do not apply the control.
    Off,
    /// Apply what the host offers and report what it does not.
    BestEffort,
    /// Refuse to create the Computer unless the whole control can be enforced.
    Required,
}

impl EnforceMode {
    /// Stable name (`off`, `best_effort`, `required`).
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Off => "off",
            Self::BestEffort => "best_effort",
            Self::Required => "required",
        }
    }
}

impl From<crate::LandlockMode> for EnforceMode {
    fn from(m: crate::LandlockMode) -> Self {
        match m {
            crate::LandlockMode::Off => Self::Off,
            crate::LandlockMode::BestEffort => Self::BestEffort,
            crate::LandlockMode::Required => Self::Required,
        }
    }
}

/// Stable, machine-readable reason a control is not (fully) enforced.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum GapCode {
    /// The operator set the control to `off`.
    DisabledByPolicy,
    /// `landlock_create_ruleset` returned `ENOSYS`: no Landlock in the kernel.
    LandlockNotBuilt,
    /// `EOPNOTSUPP`: Landlock is built in but not in the boot LSM list.
    LandlockDisabledAtBoot,
    /// `EPERM`/`EACCES`: a policy (usually a seccomp filter on this process) refuses it.
    LandlockBlocked,
    /// Any other errno from the version probe.
    LandlockProbeError,
    /// The kernel's ABI lacks a right the policy asks for (one gap per right).
    LandlockAbiTooOld,
    /// The probe passed but a trial `restrict_self` failed (for example nested too deep).
    LandlockRestrictFailed,
    /// The kernel enforced only part of the trial ruleset.
    LandlockPartial,
    /// A seccomp filter cannot be installed by this process.
    SeccompUnavailable,
    /// seccomp is not implemented for this CPU architecture.
    SeccompArchUnsupported,
    /// The filter could not be compiled.
    SeccompBuildFailed,
    /// No usable cgroup hierarchy was found.
    CgroupUnavailable,
    /// A hierarchy exists but this process may not create or populate cgroups in it.
    CgroupNotDelegated,
    /// The controller needed for a limit is not available in the hierarchy.
    CgroupControllerMissing,
    /// A limit file could not be written or did not read back as written.
    CgroupWriteFailed,
    /// The gateway cannot switch to another uid (it is not root and lacks `CAP_SETUID`,
    /// `CAP_SETGID` or `CAP_CHOWN`), so the Computers share the gateway's uid.
    UidSwitchUnavailable,
    /// Every uid of the private range is in use.
    UidRangeExhausted,
}

impl GapCode {
    /// Stable snake_case name for APIs, logs and metrics.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::DisabledByPolicy => "disabled_by_policy",
            Self::LandlockNotBuilt => "landlock_not_built",
            Self::LandlockDisabledAtBoot => "landlock_disabled_at_boot",
            Self::LandlockBlocked => "landlock_blocked",
            Self::LandlockProbeError => "landlock_probe_error",
            Self::LandlockAbiTooOld => "landlock_abi_too_old",
            Self::LandlockRestrictFailed => "landlock_restrict_failed",
            Self::LandlockPartial => "landlock_partially_enforced",
            Self::SeccompUnavailable => "seccomp_unavailable",
            Self::SeccompArchUnsupported => "seccomp_arch_unsupported",
            Self::SeccompBuildFailed => "seccomp_build_failed",
            Self::CgroupUnavailable => "cgroup_unavailable",
            Self::CgroupNotDelegated => "cgroup_not_delegated",
            Self::CgroupControllerMissing => "cgroup_controller_missing",
            Self::CgroupWriteFailed => "cgroup_write_failed",
            Self::UidSwitchUnavailable => "uid_switch_unavailable",
            Self::UidRangeExhausted => "uid_range_exhausted",
        }
    }
}

/// One thing that is not enforced.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NotEnforced {
    /// `landlock`, `landlock.<right>`, `seccomp`, `cgroup`, `cgroup.memory`, ...
    pub control: String,
    /// Stable reason.
    pub code: GapCode,
    /// One sentence for a human.
    pub detail: String,
}

impl NotEnforced {
    /// Builds a gap.
    #[must_use]
    pub fn new(control: impl Into<String>, code: GapCode, detail: impl Into<String>) -> Self {
        Self {
            control: control.into(),
            code,
            detail: detail.into(),
        }
    }

    /// `landlock` for `landlock.truncate`.
    #[must_use]
    pub fn family(&self) -> &str {
        self.control.split('.').next().unwrap_or(&self.control)
    }
}

impl fmt::Display for NotEnforced {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "{} [{}]: {}",
            self.control,
            self.code.as_str(),
            self.detail
        )
    }
}

/// A `Required` control that the host cannot enforce. Raised before any process is started.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HardeningRefusal {
    /// Everything that was required and cannot be enforced.
    pub gaps: Vec<NotEnforced>,
}

impl fmt::Display for HardeningRefusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("required hardening cannot be enforced on this host: ")?;
        for (i, g) in self.gaps.iter().enumerate() {
            if i > 0 {
                f.write_str("; ")?;
            }
            write!(f, "{g}")?;
        }
        Ok(())
    }
}

impl std::error::Error for HardeningRefusal {}

/// State of one control.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum EnforcementState {
    /// Turned off by policy.
    Off,
    /// Fully in force.
    Enforced,
    /// In force, but not everything the policy asked for.
    Partial,
    /// Wanted, and nothing of it is in force.
    Unavailable,
    /// The backend does not report (backends other than the local one).
    NotReported,
}

impl EnforcementState {
    /// Stable name.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Off => "off",
            Self::Enforced => "enforced",
            Self::Partial => "partial",
            Self::Unavailable => "unavailable",
            Self::NotReported => "not_reported",
        }
    }

    fn index(self) -> usize {
        match self {
            Self::Off => 0,
            Self::Enforced => 1,
            Self::Partial => 2,
            Self::Unavailable => 3,
            Self::NotReported => 4,
        }
    }
}

/// Report for one control.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ControlReport {
    /// Requested mode.
    pub mode: EnforceMode,
    /// What happened.
    pub state: EnforcementState,
    /// Facts about what is in force (`handles:truncate`, `memory.max=...`).
    pub enforced: Vec<String>,
    /// What is not.
    pub gaps: Vec<NotEnforced>,
}

impl ControlReport {
    /// A control the operator turned off.
    #[must_use]
    pub fn off(control: &str) -> Self {
        Self {
            mode: EnforceMode::Off,
            state: EnforcementState::Off,
            enforced: Vec::new(),
            gaps: vec![NotEnforced::new(
                control,
                GapCode::DisabledByPolicy,
                "turned off by policy",
            )],
        }
    }

    /// A control the backend does not report on.
    #[must_use]
    pub fn not_reported() -> Self {
        Self {
            mode: EnforceMode::Off,
            state: EnforcementState::NotReported,
            enforced: Vec::new(),
            gaps: Vec::new(),
        }
    }

    fn to_json(&self) -> serde_json::Value {
        serde_json::json!({
            "mode": self.mode.as_str(),
            "state": self.state.as_str(),
            "enforced": self.enforced,
            "not_enforced": self.gaps.iter().map(gap_json).collect::<Vec<_>>(),
        })
    }
}

fn gap_json(g: &NotEnforced) -> serde_json::Value {
    serde_json::json!({ "control": g.control, "code": g.code.as_str(), "detail": g.detail })
}

/// Facts about the host kernel that the decisions were based on.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct KernelFacts {
    /// Landlock probe result in words (`available (ABI 7)`, `disabled at boot (EOPNOTSUPP)`).
    pub landlock: String,
    /// The ABI, when there is one.
    pub landlock_abi: Option<u32>,
    /// The LSM list, when readable.
    pub lsm: Option<Vec<String>>,
    /// Why the LSM list could not be read (securityfs is often not mounted).
    pub lsm_unreadable: Option<String>,
    /// Whether a seccomp filter could be installed.
    pub seccomp_installable: bool,
    /// This process's own `Seccomp:` mode.
    pub self_seccomp_mode: Option<u32>,
    /// `v2`, `v1`, or `none`.
    pub cgroup_layout: String,
}

impl KernelFacts {
    /// Facts for a backend that did not look.
    #[must_use]
    pub fn unknown() -> Self {
        Self {
            landlock: "not probed".into(),
            landlock_abi: None,
            lsm: None,
            lsm_unreadable: None,
            seccomp_installable: false,
            self_seccomp_mode: None,
            cgroup_layout: "none".into(),
        }
    }

    pub(crate) fn from_caps(caps: &crate::kernel_caps::KernelCaps, cgroup_layout: &str) -> Self {
        Self {
            landlock: caps.landlock.to_string(),
            landlock_abi: match caps.landlock {
                crate::kernel_caps::LandlockSupport::Available { abi } => Some(abi),
                _ => None,
            },
            lsm: match &caps.lsm {
                crate::kernel_caps::LsmList::Listed(l) => Some(l.clone()),
                crate::kernel_caps::LsmList::Unreadable(_) => None,
            },
            lsm_unreadable: match &caps.lsm {
                crate::kernel_caps::LsmList::Listed(_) => None,
                crate::kernel_caps::LsmList::Unreadable(why) => Some(why.clone()),
            },
            seccomp_installable: caps.seccomp == crate::kernel_caps::SeccompSupport::Available,
            self_seccomp_mode: caps.self_seccomp_mode,
            cgroup_layout: cgroup_layout.to_string(),
        }
    }
}

/// Everything the status endpoint should say about enforcement.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EnforcementReport {
    /// Landlock.
    pub landlock: ControlReport,
    /// seccomp-bpf.
    pub seccomp: ControlReport,
    /// cgroup limits.
    pub cgroup: ControlReport,
    /// A private uid and gid per Computer (process tier): what keeps one Computer's workloads
    /// from connecting to another Computer's X socket, accessibility bus or files. Not counted in
    /// the per-control metrics.
    pub uid: ControlReport,
    /// What the decisions were based on.
    pub kernel: KernelFacts,
}

impl EnforcementReport {
    /// For a backend that does not report enforcement.
    #[must_use]
    pub fn unreported() -> Self {
        Self {
            landlock: ControlReport::not_reported(),
            seccomp: ControlReport::not_reported(),
            cgroup: ControlReport::not_reported(),
            uid: ControlReport::not_reported(),
            kernel: KernelFacts::unknown(),
        }
    }

    /// Everything that is not enforced, controls in the order landlock, seccomp, cgroup.
    pub fn not_enforced(&self) -> impl Iterator<Item = &NotEnforced> {
        self.landlock
            .gaps
            .iter()
            .chain(&self.seccomp.gaps)
            .chain(&self.cgroup.gaps)
            .chain(&self.uid.gaps)
    }

    /// Whether one Computer's workloads are kept from connecting to another Computer's display and
    /// accessibility bus sockets: `"enforced"` when each Computer has its own uid, `"partial"`
    /// otherwise (the sockets are then protected by unguessable paths, the X cookie and Landlock's
    /// view of the filesystem, but not by the kernel's permission check on `connect`).
    #[must_use]
    pub fn a11y_cross_computer_isolation(&self) -> &'static str {
        match self.uid.state {
            EnforcementState::Enforced => "enforced",
            EnforcementState::NotReported => "not_reported",
            _ => "partial",
        }
    }

    /// True when something the operator wanted is not in force (a control turned off on
    /// purpose is not degradation).
    #[must_use]
    pub fn degraded(&self) -> bool {
        self.not_enforced()
            .any(|g| g.code != GapCode::DisabledByPolicy)
    }

    /// JSON for the status endpoint.
    #[must_use]
    pub fn to_json(&self) -> serde_json::Value {
        serde_json::json!({
            "landlock": self.landlock.to_json(),
            "seccomp": self.seccomp.to_json(),
            "cgroup": self.cgroup.to_json(),
            "uid": self.uid.to_json(),
            "a11y_cross_computer_isolation": self.a11y_cross_computer_isolation(),
            "not_enforced": self.not_enforced().map(gap_json).collect::<Vec<_>>(),
            "degraded": self.degraded(),
            "kernel": {
                "landlock": self.kernel.landlock,
                "landlock_abi": self.kernel.landlock_abi,
                "lsm": self.kernel.lsm,
                "lsm_unreadable": self.kernel.lsm_unreadable,
                "seccomp_installable": self.kernel.seccomp_installable,
                "self_seccomp_mode": self.kernel.self_seccomp_mode,
                "cgroup_layout": self.kernel.cgroup_layout,
            },
        })
    }

    /// One `key=value` line for logs: `landlock=enforced seccomp=enforced cgroup=unavailable
    /// not_enforced=cgroup:cgroup_unavailable`.
    #[must_use]
    pub fn log_line(&self) -> String {
        let gaps: Vec<String> = self
            .not_enforced()
            .map(|g| format!("{}:{}", g.control, g.code.as_str()))
            .collect();
        format!(
            "landlock={} seccomp={} cgroup={} uid={} not_enforced={}",
            self.landlock.state.as_str(),
            self.seccomp.state.as_str(),
            self.cgroup.state.as_str(),
            self.uid.state.as_str(),
            if gaps.is_empty() {
                "none".to_string()
            } else {
                gaps.join(",")
            }
        )
    }
}

const CONTROLS: [&str; 3] = ["landlock", "seccomp", "cgroup"];
const STATES: [&str; 5] = ["off", "enforced", "partial", "unavailable", "not_reported"];

fn control_index(name: &str) -> Option<usize> {
    CONTROLS.iter().position(|c| *c == name)
}

/// Process-wide counters of how Computers were hardened. Rendered into the gateway's
/// `/metrics` with [`render_hardening_metrics`].
#[derive(Debug, Default)]
pub struct HardeningMetrics {
    computers: [[AtomicU64; 5]; 3],
    refused: [AtomicU64; 3],
    degraded: AtomicU64,
}

static METRICS: HardeningMetrics = HardeningMetrics {
    computers: [
        [const { AtomicU64::new(0) }; 5],
        [const { AtomicU64::new(0) }; 5],
        [const { AtomicU64::new(0) }; 5],
    ],
    refused: [const { AtomicU64::new(0) }; 3],
    degraded: AtomicU64::new(0),
};

/// The process-wide counters.
#[must_use]
pub fn hardening_metrics() -> &'static HardeningMetrics {
    &METRICS
}

/// Prometheus text for the process-wide counters.
#[must_use]
pub fn render_hardening_metrics() -> String {
    METRICS.render()
}

impl HardeningMetrics {
    /// Counts one created Computer.
    pub fn record_created(&self, r: &EnforcementReport) {
        for (i, c) in [&r.landlock, &r.seccomp, &r.cgroup].into_iter().enumerate() {
            self.computers[i][c.state.index()].fetch_add(1, Ordering::Relaxed);
        }
        if r.degraded() {
            self.degraded.fetch_add(1, Ordering::Relaxed);
        }
    }

    /// Counts one refused creation.
    pub fn record_refused(&self, refusal: &HardeningRefusal) {
        let mut seen = [false; 3];
        for g in &refusal.gaps {
            if let Some(i) = control_index(g.family()) {
                if !seen[i] {
                    seen[i] = true;
                    self.refused[i].fetch_add(1, Ordering::Relaxed);
                }
            }
        }
    }

    /// Prometheus text.
    #[must_use]
    pub fn render(&self) -> String {
        let mut s = String::new();
        s.push_str(
            "# HELP computer_hardening_computers_total Computers created, by control and the state it was in.\n\
             # TYPE computer_hardening_computers_total counter\n",
        );
        for (i, c) in CONTROLS.iter().enumerate() {
            for (j, st) in STATES.iter().enumerate() {
                s.push_str(&format!(
                    "computer_hardening_computers_total{{control=\"{c}\",state=\"{st}\"}} {}\n",
                    self.computers[i][j].load(Ordering::Relaxed)
                ));
            }
        }
        s.push_str(
            "# HELP computer_hardening_degraded_total Computers created with a wanted control not (fully) enforced.\n\
             # TYPE computer_hardening_degraded_total counter\n",
        );
        s.push_str(&format!(
            "computer_hardening_degraded_total {}\n",
            self.degraded.load(Ordering::Relaxed)
        ));
        s.push_str(
            "# HELP computer_hardening_refused_total Computers refused because a required control cannot be enforced.\n\
             # TYPE computer_hardening_refused_total counter\n",
        );
        for (i, c) in CONTROLS.iter().enumerate() {
            s.push_str(&format!(
                "computer_hardening_refused_total{{control=\"{c}\"}} {}\n",
                self.refused[i].load(Ordering::Relaxed)
            ));
        }
        s
    }

    /// A counter, for tests.
    #[must_use]
    pub fn created(&self, control: &str, state: EnforcementState) -> u64 {
        control_index(control)
            .map(|i| self.computers[i][state.index()].load(Ordering::Relaxed))
            .unwrap_or(0)
    }

    /// A counter, for tests.
    #[must_use]
    pub fn refused(&self, control: &str) -> u64 {
        control_index(control)
            .map(|i| self.refused[i].load(Ordering::Relaxed))
            .unwrap_or(0)
    }

    /// A counter, for tests.
    #[must_use]
    pub fn degraded(&self) -> u64 {
        self.degraded.load(Ordering::Relaxed)
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;

    fn report(landlock: ControlReport) -> EnforcementReport {
        EnforcementReport {
            landlock,
            seccomp: ControlReport {
                mode: EnforceMode::BestEffort,
                state: EnforcementState::Enforced,
                enforced: vec!["profile=desktop".into()],
                gaps: vec![],
            },
            cgroup: ControlReport::off("cgroup"),
            uid: ControlReport::off("uid_isolation"),
            kernel: KernelFacts::unknown(),
        }
    }

    fn missing() -> ControlReport {
        ControlReport {
            mode: EnforceMode::BestEffort,
            state: EnforcementState::Unavailable,
            enforced: vec![],
            gaps: vec![NotEnforced::new(
                "landlock",
                GapCode::LandlockDisabledAtBoot,
                "disabled",
            )],
        }
    }

    #[test]
    fn a_missing_control_is_listed_logged_and_marks_the_report_degraded() {
        let r = report(missing());
        assert!(r.degraded());
        let json = r.to_json();
        assert_eq!(json["degraded"], true);
        assert_eq!(json["landlock"]["state"], "unavailable");
        assert_eq!(json["not_enforced"][0]["code"], "landlock_disabled_at_boot");
        assert_eq!(json["not_enforced"][1]["code"], "disabled_by_policy");
        let line = r.log_line();
        assert!(line.contains("landlock=unavailable"), "{line}");
        assert!(
            line.contains("landlock:landlock_disabled_at_boot"),
            "{line}"
        );
    }

    #[test]
    fn a_control_turned_off_on_purpose_is_listed_but_is_not_degradation() {
        let mut r = report(ControlReport::off("landlock"));
        r.cgroup = ControlReport::off("cgroup");
        assert!(!r.degraded());
        // landlock, cgroup and the uid control (off in this report) are each listed.
        assert_eq!(r.not_enforced().count(), 3);
        assert!(r.log_line().contains("landlock:disabled_by_policy"));
    }

    #[test]
    fn an_unreporting_backend_never_claims_enforcement() {
        let r = EnforcementReport::unreported();
        assert_eq!(r.to_json()["landlock"]["state"], "not_reported");
        assert!(!r.degraded());
        assert_eq!(r.not_enforced().count(), 0);
    }

    #[test]
    fn the_refusal_names_every_gap() {
        let e = HardeningRefusal {
            gaps: vec![
                NotEnforced::new("landlock", GapCode::LandlockBlocked, "refused"),
                NotEnforced::new(
                    "cgroup.memory",
                    GapCode::CgroupControllerMissing,
                    "no memory",
                ),
            ],
        };
        let text = e.to_string();
        assert!(
            text.contains("landlock [landlock_blocked]: refused"),
            "{text}"
        );
        assert!(
            text.contains("cgroup.memory [cgroup_controller_missing]"),
            "{text}"
        );
    }

    #[test]
    fn metrics_count_states_refusals_and_degradation() {
        let m = HardeningMetrics::default();
        m.record_created(&report(missing()));
        m.record_created(&report(ControlReport::off("landlock")));
        assert_eq!(m.created("landlock", EnforcementState::Unavailable), 1);
        assert_eq!(m.created("landlock", EnforcementState::Off), 1);
        assert_eq!(m.created("seccomp", EnforcementState::Enforced), 2);
        assert_eq!(m.degraded(), 1);
        m.record_refused(&HardeningRefusal {
            gaps: vec![
                NotEnforced::new("landlock.truncate", GapCode::LandlockAbiTooOld, "x"),
                NotEnforced::new("landlock.refer", GapCode::LandlockAbiTooOld, "y"),
                NotEnforced::new("cgroup", GapCode::CgroupUnavailable, "z"),
            ],
        });
        assert_eq!(
            m.refused("landlock"),
            1,
            "one refusal per control, not per gap"
        );
        assert_eq!(m.refused("cgroup"), 1);
        let text = m.render();
        assert!(text.contains(
            "computer_hardening_computers_total{control=\"landlock\",state=\"unavailable\"} 1"
        ));
        assert!(text.contains("computer_hardening_degraded_total 1"));
        assert!(text.contains("computer_hardening_refused_total{control=\"landlock\"} 1"));
    }
}
