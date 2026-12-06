//! The seam between the lifecycle manager and whatever actually hosts a desktop.

use crate::cgroup::CgroupPolicy;
use crate::enforcement::{EnforcementReport, HardeningRefusal};
use crate::ids::ComputerId;
use crate::seccomp::SeccompPolicy;
use crate::usage::{InstanceFault, ResourceUsage};
use computer_display::x11::DisplayAddr;
use computer_display::{FrameSource, InputSink};
use computer_mobile::{DeviceCtl, DeviceKind, UiTreeSource};
use computer_takeover::input::TouchSink;
use std::fmt;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

/// Most arguments a workload may be given.
pub const MAX_ARGS: usize = 64;
/// Longest single argument or environment value, in bytes.
pub const MAX_ARG_LEN: usize = 4096;
/// Most extra environment entries.
pub const MAX_ENV: usize = 32;
/// Most workloads per Computer.
pub const MAX_WORKLOADS: usize = 8;

/// Environment variables a caller may never set: they would let a workload change what its
/// dynamic loader runs, or point at another display.
const FORBIDDEN_ENV_PREFIXES: &[&str] =
    &["LD_", "DYLD_", "GCONV_", "LOCPATH", "NLSPATH", "MALLOC_"];
const FORBIDDEN_ENV: &[&str] = &[
    "DISPLAY",
    "XAUTHORITY",
    "HOME",
    "PATH",
    "TMPDIR",
    "IFS",
    "BASH_ENV",
    "ENV",
];

/// Failure of a backend operation.
#[derive(Debug)]
pub enum BackendError {
    /// The request was invalid.
    Invalid(String),
    /// The host could not do it.
    Failed(String),
    /// A required hardening control could not be applied (fail closed).
    HardeningUnavailable(String),
    /// A control set to `Required` cannot be enforced on this host. Typed: it names every gap with
    /// a stable code. Raised before any process of the Computer exists.
    HardeningRefused(HardeningRefusal),
}

impl fmt::Display for BackendError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            BackendError::Invalid(m) => write!(f, "invalid request: {m}"),
            BackendError::Failed(m) => write!(f, "backend failure: {m}"),
            BackendError::HardeningUnavailable(m) => write!(f, "hardening unavailable: {m}"),
            BackendError::HardeningRefused(r) => write!(f, "hardening unavailable: {r}"),
        }
    }
}

impl std::error::Error for BackendError {}

/// Resource limits for one workload (POSIX rlimits for the local backend; cgroup limits for a
/// container backend).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Limits {
    /// CPU seconds (`RLIMIT_CPU`).
    pub cpu_seconds: u64,
    /// Address space in bytes (`RLIMIT_AS`).
    pub address_space_bytes: u64,
    /// Open files (`RLIMIT_NOFILE`).
    pub open_files: u64,
    /// Processes (`RLIMIT_NPROC`). Counted per user id by the kernel, so this is only a real
    /// per-Computer bound when the workload runs under its own uid.
    pub processes: u64,
    /// Largest file the workload may create (`RLIMIT_FSIZE`).
    pub file_size_bytes: u64,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            cpu_seconds: 3600,
            address_space_bytes: 4 << 30,
            open_files: 1024,
            processes: 512,
            file_size_bytes: 1 << 30,
        }
    }
}

/// How hard to try with Landlock.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LandlockMode {
    /// Do not use Landlock.
    Off,
    /// Use what the kernel offers; report honestly when it offers nothing.
    BestEffort,
    /// Refuse to start a workload unless the whole policy can be enforced.
    Required,
}

/// Hardening choices for a Computer.
#[derive(Clone, Debug)]
pub struct Hardening {
    /// Landlock confinement of the workload to its session directory plus read-only system paths.
    pub landlock: LandlockMode,
    /// seccomp-bpf: the platform syscall deny list on Xvfb and every workload.
    pub seccomp: SeccompPolicy,
    /// cgroup placement and limits (memory, pids, cpu) when the host delegates cgroups.
    pub cgroup: CgroupPolicy,
    /// Extra read-only paths the workload may read (not execute).
    pub extra_read_paths: Vec<PathBuf>,
    /// Extra read-only paths the workload may read and execute.
    pub extra_exec_paths: Vec<PathBuf>,
    /// Directories in which the workload may create, use and remove files by name but not list
    /// them (for example `/dev/shm`, which a Wayland compositor's `shm_open` needs). The directory
    /// is shared by every Computer on the host, so a file is only as private as its random name:
    /// grant this to Computers that run a compositor, not by default.
    pub extra_shm_dirs: Vec<PathBuf>,
    /// Run the Computer's processes (display, accessibility bus, workloads) under a uid and gid of
    /// their own, taken from a private range. This is what makes the kernel refuse a `connect` to
    /// another Computer's unix sockets (Landlock does not mediate unix-socket connects) and gives
    /// `RLIMIT_NPROC` a per-Computer meaning. Needs a gateway that is root (or holds `CAP_SETUID`,
    /// `CAP_SETGID`, `CAP_CHOWN`, `CAP_DAC_OVERRIDE` and `CAP_FOWNER`). `BestEffort` falls back to
    /// the gateway's uid and reports `uid_isolation` as unavailable; `Required` refuses.
    pub private_uid: PrivateUid,
}

/// See [`Hardening::private_uid`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PrivateUid {
    /// Share the gateway's uid.
    Off,
    /// Use a private uid when the host allows it, otherwise report why not.
    BestEffort,
    /// Refuse to create the Computer without one.
    Required,
}

impl Default for Hardening {
    fn default() -> Self {
        Self {
            landlock: LandlockMode::BestEffort,
            seccomp: SeccompPolicy::default(),
            cgroup: CgroupPolicy::default(),
            extra_read_paths: Vec::new(),
            extra_exec_paths: Vec::new(),
            extra_shm_dirs: Vec::new(),
            private_uid: PrivateUid::BestEffort,
        }
    }
}

/// The window manager of a Computer's X display.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum WindowManager {
    /// None: a bare X server, where keyboard focus follows the pointer and no window is "active".
    /// Applications that wait to be activated (Qt, Chromium, GTK 4) report no active window, which
    /// refuses synthesized keys.
    #[default]
    None,
    /// Openbox, started as the first workload of the Computer, inside the same hardening.
    /// Honoured by `wm::WmBackend`; other backends ignore it.
    Openbox,
    /// Sway on the headless wlroots backend with software rendering: a native Wayland session
    /// for applications that are pointed at it (`WAYLAND_DISPLAY=wayland-1`, `XDG_RUNTIME_DIR` =
    /// `<home>/rt`; the Xvfb display stays up beside it). It is the first workload of the
    /// Computer, so it runs inside the same hardening, plus write access by name to `/dev/shm`
    /// (wlroots creates its shared-memory buffers there). Honoured by `wm::WmBackend`, which needs
    /// the session root (`WmBackend::with_session_root`).
    Sway,
}

/// What a Computer is.
#[derive(Clone, Debug)]
pub struct ComputerSpec {
    /// Screen width.
    pub width: u16,
    /// Screen height.
    pub height: u16,
    /// The Computer is closed this long after creation.
    pub max_lifetime: Duration,
    /// The Computer is closed after this long without input or viewer activity.
    pub idle_timeout: Duration,
    /// Takeover timing.
    pub takeover_idle_timeout: Duration,
    /// Longest single takeover.
    pub max_takeover: Duration,
    /// Hardening.
    pub hardening: Hardening,
    /// Give the Computer a private accessibility (AT-SPI2) bus. Honoured by the `a11y` wrapper
    /// backend (`a11y::A11yBackend`); other backends ignore it.
    pub a11y: bool,
    /// What kind of device this is. Only the backend registered for the kind can create it.
    pub kind: DeviceKind,
    /// The device preset (`pixel-6`, ...) for a mobile kind; `None` for a desktop. The preset
    /// fixes the screen; a caller never supplies a program or arguments for a mobile Computer.
    pub profile: Option<String>,
    /// Settings beyond the fields above, applied on top of the defaults and of this spec's own
    /// size, timeouts and cgroup limits (see [`crate::ComputerSettings::for_spec`]). Create-only
    /// fields (the screen's allocation, which hardening fields are `adjustable`) can only be set
    /// here.
    pub settings: crate::settings::SettingsPatch,
    /// The window manager (default none). Honoured by `wm::WmBackend`.
    pub window_manager: WindowManager,
}

impl Default for ComputerSpec {
    fn default() -> Self {
        Self {
            width: 1280,
            height: 800,
            max_lifetime: Duration::from_secs(4 * 3600),
            idle_timeout: Duration::from_secs(30 * 60),
            takeover_idle_timeout: Duration::from_secs(5 * 60),
            max_takeover: Duration::from_secs(30 * 60),
            hardening: Hardening::default(),
            a11y: false,
            kind: DeviceKind::Desktop,
            profile: None,
            settings: crate::settings::SettingsPatch::default(),
            window_manager: WindowManager::None,
        }
    }
}

impl ComputerSpec {
    /// Bounds-checks a request.
    pub fn validate(&self) -> Result<(), BackendError> {
        let bad = |m: &str| Err(BackendError::Invalid(m.to_string()));
        if !(160..=4096).contains(&self.width) || !(160..=4096).contains(&self.height) {
            return bad("screen size must be between 160x160 and 4096x4096");
        }
        if self.max_lifetime.is_zero() || self.max_lifetime > Duration::from_secs(24 * 3600) {
            return bad("max_lifetime must be between 1 ms and 24 h");
        }
        if self.idle_timeout.is_zero()
            || self.takeover_idle_timeout.is_zero()
            || self.max_takeover.is_zero()
        {
            return bad("timeouts must be positive");
        }
        match (self.kind.is_mobile(), &self.profile) {
            (false, Some(_)) => return bad("a desktop has no device profile"),
            (true, None) => return bad("a mobile Computer needs a device profile"),
            (true, Some(p)) if computer_mobile::profile(p).is_none() => {
                return bad("unknown device profile")
            }
            _ => {}
        }
        crate::settings::ComputerSettings::for_spec(self)
            .map_err(|e| BackendError::Invalid(format!("settings: {e}")))?;
        Ok(())
    }
}

/// A program to run inside a Computer.
#[derive(Clone, Debug)]
pub struct WorkloadSpec {
    /// Absolute path of the executable.
    pub program: PathBuf,
    /// Arguments.
    pub args: Vec<String>,
    /// Extra environment entries (the rest of the environment is scrubbed).
    pub env: Vec<(String, String)>,
    /// Resource limits.
    pub limits: Limits,
}

impl WorkloadSpec {
    /// A workload with default limits.
    pub fn new(program: impl Into<PathBuf>, args: &[&str]) -> Self {
        Self {
            program: program.into(),
            args: args.iter().map(|a| (*a).to_string()).collect(),
            env: Vec::new(),
            limits: Limits::default(),
        }
    }

    /// Bounds-checks a request.
    pub fn validate(&self) -> Result<(), BackendError> {
        let bad = |m: String| Err(BackendError::Invalid(m));
        if !self.program.is_absolute() {
            return bad("the program path must be absolute".into());
        }
        if self.args.len() > MAX_ARGS
            || self
                .args
                .iter()
                .any(|a| a.len() > MAX_ARG_LEN || a.contains('\0'))
        {
            return bad("too many or too long arguments".into());
        }
        if self.env.len() > MAX_ENV {
            return bad("too many environment entries".into());
        }
        for (k, v) in &self.env {
            let ok_key = !k.is_empty()
                && k.len() <= 128
                && k.bytes()
                    .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit() || b == b'_')
                && !k.as_bytes()[0].is_ascii_digit();
            if !ok_key {
                return bad(format!("environment name {k:?} is not [A-Z_][A-Z0-9_]*"));
            }
            if FORBIDDEN_ENV.contains(&k.as_str())
                || FORBIDDEN_ENV_PREFIXES.iter().any(|p| k.starts_with(p))
            {
                return bad(format!("environment variable {k} may not be set"));
            }
            if v.len() > MAX_ARG_LEN || v.contains('\0') {
                return bad(format!("environment value for {k} is invalid"));
            }
        }
        let l = &self.limits;
        if l.cpu_seconds == 0
            || l.address_space_bytes < (16 << 20)
            || l.open_files < 8
            || l.processes == 0
        {
            return bad("limits are too small to run anything".into());
        }
        Ok(())
    }
}

/// Handle to a started workload.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WorkloadId(pub u32);

/// Observed state of a workload.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WorkloadStatus {
    /// Its handle.
    pub id: WorkloadId,
    /// Still running.
    pub running: bool,
    /// Exit code, or the terminating signal as `128 + signal`, once finished.
    pub exit_code: Option<i32>,
}

/// What hardening actually took effect. Every field is a fact about the running instance, not a
/// hope: a control that could not be applied says so.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HardeningReport {
    /// The isolation tier, named for what it is: `"process"` means the workload shares the host
    /// kernel, network and PID space with the gateway.
    pub tier: &'static str,
    /// The workload shares the host kernel.
    pub shared_kernel: bool,
    /// The workload has its own network namespace (egress can be denied by default).
    pub network_isolated: bool,
    /// The workload has its own PID namespace.
    pub pid_isolated: bool,
    /// `no_new_privs` is set on every workload.
    pub no_new_privs: bool,
    /// Workloads run in their own process group, killed as a group.
    pub process_group: bool,
    /// The workload environment is built from an allow-list.
    pub env_scrubbed: bool,
    /// Descriptors above 2 are marked close-on-exec before exec.
    pub fds_closed: bool,
    /// rlimits applied.
    pub rlimits: Vec<&'static str>,
    /// Landlock outcome.
    pub landlock: LandlockStatus,
}

/// Landlock status for a workload.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LandlockStatus {
    /// Not requested.
    Off,
    /// The kernel offers no (usable) Landlock; the workload runs unconfined by it.
    Unavailable(String),
    /// Confinement in force at this kernel ABI version.
    Enforced {
        /// Highest ABI the crate negotiated with the kernel.
        abi: u32,
        /// Every requested right could be enforced (otherwise some were downgraded).
        fully: bool,
    },
}

/// What the screen of a Computer is set to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Geometry {
    /// Width in pixels.
    pub width: u16,
    /// Height in pixels.
    pub height: u16,
    /// Refresh rate in hertz.
    pub refresh_hz: u16,
    /// Resolution in dots per inch (physical size, `Xft.dpi`, the scale of workloads started later).
    pub dpi: u16,
}

/// Changes the screen of a running Computer. Obtained from [`Instance::display_control`] and
/// usable without access to the instance, so a resize never waits for (or holds) the Computer's
/// lock.
pub trait DisplayControl: Send + Sync {
    /// Sets the screen. Either all of it is applied or the old geometry is still in force.
    fn set_geometry(&self, g: Geometry) -> Result<(), BackendError>;

    /// The screen as the display reports it now.
    fn geometry(&self) -> Result<Geometry, BackendError>;
}

/// See [`Instance::terminator`].
pub type Terminator = std::sync::Arc<dyn Fn() + Send + Sync>;

/// One hosted desktop. Dropping it destroys it.
pub trait Instance: Send {
    /// Screen size.
    fn size(&self) -> (u16, u16);

    /// A new frame source (its own display connection).
    fn frame_source(&self) -> Result<Box<dyn FrameSource>, BackendError>;

    /// A new input injector (its own display connection).
    fn input_sink(&self) -> Result<Box<dyn InputSink>, BackendError>;

    /// X11 address and cookie, when the backend is X11-based (for in-process agent actuators).
    /// `None` for a mobile device.
    fn x11_addr(&self) -> Option<DisplayAddr>;

    /// The uid and gid the Computer's processes run as, when it has a private one.
    fn identity(&self) -> Option<(u32, u32)> {
        None
    }

    /// A handle that changes the screen at run time, when the backend can (the local backend can;
    /// a backend that cannot says so with `None` and every display setting is refused as
    /// unsupported).
    fn display_control(&self) -> Option<std::sync::Arc<dyn DisplayControl>> {
        None
    }

    /// Changes the cgroup limits of the Computer while it runs. The default refuses: a backend
    /// without cgroup limits in force cannot honour a new limit and must not pretend to.
    fn apply_cgroup_limits(
        &mut self,
        _limits: &crate::cgroup::CgroupLimits,
    ) -> Result<(), BackendError> {
        Err(BackendError::Failed(
            "no cgroup limits are in force for this Computer".into(),
        ))
    }

    /// The resolution workloads started from now on should assume (their scale environment).
    fn set_workload_dpi(&mut self, _dpi: u16) {}

    /// Address of the Computer's private accessibility bus (`unix:path=…`), when it has one.
    fn a11y_address(&self) -> Option<String> {
        None
    }

    /// A new touch injector for a touch device, or `None` for a desktop. A Computer that has one
    /// routes every human and agent touch through it under the takeover fence, and never calls
    /// [`Instance::input_sink`].
    fn touch_sink(&self) -> Result<Option<Box<dyn TouchSink>>, BackendError> {
        Ok(None)
    }

    /// The control plane of a mobile device (rotate, install, open URL, clear state, network).
    fn device_ctl(&self) -> Option<Arc<dyn DeviceCtl>> {
        None
    }

    /// The UI-tree reader of a mobile device.
    fn perception(&self) -> Option<Arc<dyn UiTreeSource>> {
        None
    }

    /// True when the device is itself a VM guest (an Android emulator under KVM inside a container
    /// reports `tier: "container"` with `vm_guest: true`).
    fn vm_guest(&self) -> bool {
        false
    }

    /// Starts a workload inside the Computer.
    fn exec(&mut self, spec: &WorkloadSpec) -> Result<WorkloadId, BackendError>;

    /// Kills one workload (its whole process group) and reaps it. `false` when there is no such
    /// workload or the backend cannot kill one by itself.
    fn kill_workload(&mut self, _id: WorkloadId) -> bool {
        false
    }

    /// Status of every workload started so far.
    fn workloads(&mut self) -> Vec<WorkloadStatus>;

    /// True while the desktop itself is alive.
    fn is_alive(&mut self) -> bool;

    /// What hardening is in force.
    fn hardening(&self) -> HardeningReport;

    /// What is enforced and, precisely, what is not (Landlock rights, seccomp, cgroup limits),
    /// with stable codes. Backends that do not report get "not reported", never a claim.
    fn enforcement(&self) -> EnforcementReport {
        EnforcementReport::unreported()
    }

    /// Process ids of the desktop and the workloads (for operators and leak checks).
    fn process_ids(&self) -> Vec<u32>;

    /// The one host process whose exit means the Computer is over (the display server, the
    /// container's init). The stage-2 exit watch closes a session when this process exits and only
    /// journals the exit of any other pid. `process_ids` makes no promise about its order, so this
    /// is separate and explicit. `None` (the default): the backend names no such process, and
    /// `Computer::tick`'s `is_alive` poll is what notices a dead desktop.
    fn primary_pid(&self) -> Option<u32> {
        None
    }

    /// A handle that kills every process of this Computer **without** needing access to the
    /// instance, so it works while another thread is blocked inside the instance (for example
    /// writing to a wedged X server while holding the Computer's lock). It only kills; `destroy`
    /// still has to run afterwards to reap and clean up. Safe to call repeatedly, from any thread.
    fn terminator(&self) -> Terminator;

    /// What the Computer consumes right now, when the backend can measure it at the isolation
    /// boundary. `None` means unknown.
    fn usage(&mut self) -> Option<ResourceUsage> {
        None
    }

    /// Why the Computer is dead or dying, when the backend can tell (for example an out-of-memory
    /// kill). `None` means no fault is known. Meaningful once [`Instance::is_alive`] is false.
    fn fault(&mut self) -> Option<InstanceFault> {
        None
    }

    /// Called on a warm-pool member at the moment it is handed to a tenant, after however long it
    /// sat idle. It must verify that nothing has touched the desktop since it was created (no
    /// client, no clipboard, no workload) and that it is alive. An error means "poisoned": the
    /// member is destroyed and never handed out. The default says nothing is wrong, which is only
    /// acceptable for a backend that does not opt in to pooling ([`ComputerBackend::supports_pool`]).
    fn claim_check(&mut self) -> Result<(), BackendError> {
        Ok(())
    }

    /// Where the time of this Computer's create went, when the backend recorded it.
    fn create_timings(&self) -> Option<crate::CreateTimings> {
        None
    }

    /// Kills every workload and the desktop and removes every file and socket. Idempotent.
    fn destroy(&mut self);
}

/// Creates Computers.
pub trait ComputerBackend: Send + Sync + 'static {
    /// Short name for logs and metrics.
    fn name(&self) -> &'static str;

    /// Whether this backend's instances can wait unclaimed in a warm pool: they are created fresh
    /// with nothing tenant-specific baked in, and [`Instance::claim_check`] really verifies them.
    /// Off by default; a backend opts in only after both are true.
    fn supports_pool(&self) -> bool {
        false
    }

    /// Creates a desktop for the Computer `id` with the given spec. The id names the backend's
    /// on-disk state, so operators can map a directory or process back to a Computer.
    fn create(
        &self,
        id: &ComputerId,
        spec: &ComputerSpec,
    ) -> Result<Box<dyn Instance>, BackendError>;

    /// Creates a desktop for the warm pool. Same contract as [`ComputerBackend::create`]; the
    /// separate entry lets a backend refuse to build a pool member the expensive way. The micro-VM
    /// backend, for one, only ever restores a pool member from a snapshot: a booted guest left
    /// idle is exactly what its pool does not do. The default is `create`.
    fn create_pooled(
        &self,
        id: &ComputerId,
        spec: &ComputerSpec,
    ) -> Result<Box<dyn Instance>, BackendError> {
        self.create(id, spec)
    }

    /// Takes over a desktop a previous process of this manager created and that is still running
    /// (startup adoption). `Ok(Some(_))`: it is alive and now owned by the caller. `Ok(None)`: this
    /// backend cannot adopt, or nothing by that id survives; the session is then settled as `Unverified`.
    /// The default is `Ok(None)`: a backend that cannot prove a desktop is the one it created must
    /// not claim it.
    fn adopt(
        &self,
        _id: &ComputerId,
        _spec: &ComputerSpec,
    ) -> Result<Option<Box<dyn Instance>>, BackendError> {
        Ok(None)
    }

    /// Can the backend *prove* that nothing of the Computer `id` is alive? The lease reaper removes
    /// leftovers of an Unverified, Down or Quarantined session only on [`Liveness::Dead`]. The default is
    /// [`Liveness::Unknown`], which never reaps.
    fn liveness(&self, _id: &ComputerId) -> Liveness {
        Liveness::Unknown
    }

    /// Removes whatever the backend still holds for a Computer that [`ComputerBackend::liveness`]
    /// proved dead. Idempotent. The default removes nothing and returns false.
    fn reap_leftovers(&self, _id: &ComputerId) -> bool {
        false
    }
}

/// What a backend can prove about a Computer that is not in the registry.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Liveness {
    /// Proven: no process, namespace or mount of it remains.
    Dead,
    /// Something of it is running.
    Alive,
    /// The backend cannot tell. Never acted on.
    Unknown,
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;

    #[test]
    fn specs_are_bounds_checked() {
        assert!(ComputerSpec::default().validate().is_ok());
        for mutate in [
            |s: &mut ComputerSpec| s.width = 10,
            |s: &mut ComputerSpec| s.height = 5000,
            |s: &mut ComputerSpec| s.max_lifetime = Duration::ZERO,
            |s: &mut ComputerSpec| s.max_lifetime = Duration::from_secs(48 * 3600),
            |s: &mut ComputerSpec| s.idle_timeout = Duration::ZERO,
        ] {
            let mut s = ComputerSpec::default();
            mutate(&mut s);
            assert!(s.validate().is_err());
        }
    }

    #[test]
    fn workload_specs_reject_dangerous_input() {
        assert!(WorkloadSpec::new("/bin/true", &[]).validate().is_ok());
        assert!(WorkloadSpec::new("bin/true", &[]).validate().is_err());
        let mut w = WorkloadSpec::new("/bin/true", &[]);
        for (k, v) in [
            ("LD_PRELOAD", "/tmp/x.so"),
            ("LD_LIBRARY_PATH", "/tmp"),
            ("DISPLAY", ":0"),
            ("XAUTHORITY", "/etc/shadow"),
            ("PATH", "/tmp"),
            ("HOME", "/"),
            ("lower", "x"),
            ("1BAD", "x"),
            ("", "x"),
            ("A-B", "x"),
            ("OK_NAME", "has\0nul"),
        ] {
            w.env = vec![(k.to_string(), v.to_string())];
            assert!(w.validate().is_err(), "{k}={v:?}");
        }
        w.env = vec![("LANG".into(), "C".into())];
        assert!(w.validate().is_ok());
        let mut w = WorkloadSpec::new("/bin/true", &[]);
        w.args = vec!["x".repeat(MAX_ARG_LEN + 1)];
        assert!(w.validate().is_err());
        w.args = vec!["x".to_string(); MAX_ARGS + 1];
        assert!(w.validate().is_err());
        let mut w = WorkloadSpec::new("/bin/true", &[]);
        w.limits.address_space_bytes = 1;
        assert!(w.validate().is_err());
    }
}
