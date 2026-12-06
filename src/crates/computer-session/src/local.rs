//! `LocalXvfbBackend`: a Computer is a private Xvfb plus workloads started as child processes of
//! the gateway under process-level hardening.
//!
//! What this isolates, honestly: a workload cannot see the gateway's environment, descriptors or
//! the session of another Computer's files (Landlock), cannot gain privileges (`no_new_privs`),
//! cannot exhaust CPU, memory, files or fork slots beyond its rlimits, and is killed as a process
//! group. What it does NOT isolate: the network (the workload shares the host network namespace),
//! PIDs (it can see other processes through `/proc` if you grant it), and a workload that calls
//! `setsid` leaves the process group and survives a close. Use a container or micro-VM backend for
//! untrusted code that needs those; this backend is the development and single-tenant-host option.

use crate::backend::*;
use crate::cgroup::{self, CgFs, Cgroup, CgroupHost, CgroupLimits, RealFs};
use crate::enforcement::{
    hardening_metrics, ControlReport, EnforceMode, EnforcementReport, EnforcementState, GapCode,
    HardeningRefusal, KernelFacts, NotEnforced,
};
use crate::harden::{install, ChildPolicy, Rlimit};
use crate::ids::ComputerId;
use crate::kernel_caps::{KernelCaps, KernelProbe, SystemProbe};
use crate::landlock_plan::{self, LandlockDecision, PathPolicy};
use crate::seccomp::{self, Compiled};
use crate::settings::ComputerSettings;
use computer_display::x11::{
    DisplayAddr, X11Display, X11Frames, X11Input, XvfbOptions, XvfbServer,
};
use computer_display::{FrameSource, InputSink};
use landlock::RulesetCreated;
use std::fs;
use std::io::Write;
use std::os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt, PermissionsExt};
use std::os::unix::process::{CommandExt, ExitStatusExt};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::Arc;
use std::time::Duration;

/// System directories a workload may read and execute from.
const SYSTEM_EXEC: &[&str] = &[
    "/usr", "/bin", "/sbin", "/lib", "/lib64", "/lib32", "/libx32",
];
/// System files and directories a workload may read (not execute).
const SYSTEM_READ: &[&str] = &[
    "/etc/ld.so.cache",
    "/etc/ld.so.conf",
    "/etc/ld.so.conf.d",
    "/etc/localtime",
    "/etc/fonts",
    "/etc/locale.alias",
    "/etc/X11",
];
/// Devices: (path, writable).
const DEVICES: &[(&str, bool)] = &[
    ("/dev/null", true),
    ("/dev/zero", false),
    ("/dev/urandom", false),
    ("/dev/random", false),
];

/// Where and how the local backend runs.
#[derive(Clone, Debug)]
pub struct LocalConfig {
    /// Directory holding one private subdirectory per Computer (created 0700 if missing).
    pub base_dir: PathBuf,
    /// Xvfb binary.
    pub xvfb: PathBuf,
    /// Extra Xvfb arguments; the default turns the GLX extension off (see
    /// [`computer_display::x11::XvfbOptions::extra_args`]). Empty: Xvfb's own defaults.
    pub xvfb_extra_args: Vec<String>,
    /// Where X puts its unix sockets.
    pub socket_dir: PathBuf,
    /// Display numbers to draw from.
    pub display_range: std::ops::RangeInclusive<u32>,
    /// How long Xvfb may take to come up.
    pub start_timeout: Duration,
    /// How the backend asks the kernel what it can enforce. The real kernel by default; a
    /// [`FixedProbe`](crate::FixedProbe) scripts one (see `docs/desktop/computers/OPERATIONS.md`).
    pub probe: Arc<dyn KernelProbe>,
    /// Where the cgroup facts are read from, and an optional delegated parent cgroup (v2).
    pub cgroup_host: CgroupHost,
    /// First uid (and gid) of the private range Computers draw from when
    /// [`Hardening::private_uid`] is on. Pick a range nothing else on the host uses.
    pub uid_base: u32,
    /// How many Computers may hold a uid at once.
    pub uid_slots: u32,
    /// Whether this process may run children under other uids. `None` asks the process (root, or
    /// the needed capabilities); tests script the answer with `Some(Err(reason))`.
    pub uid_switch: Option<Result<(), String>>,
}

impl LocalConfig {
    /// Defaults with `base_dir` as the session root.
    pub fn new(base_dir: PathBuf) -> Self {
        Self {
            base_dir,
            xvfb: PathBuf::from("/usr/bin/Xvfb"),
            xvfb_extra_args: computer_display::x11::default_extra_args(),
            socket_dir: PathBuf::from("/tmp/.X11-unix"),
            display_range: 1000..=59000,
            start_timeout: Duration::from_secs(15),
            probe: Arc::new(SystemProbe::default()),
            cgroup_host: CgroupHost::default(),
            uid_base: 0x5000_0000,
            uid_slots: 4096,
            uid_switch: None,
        }
    }
}

/// Capabilities the gateway needs to run Computers under other uids: change uid and gid, hand
/// files over, and keep reading them afterwards (the Computer's directories are 0700 its own).
const UID_CAPS: &[(u32, &str)] = &[
    (0, "CAP_CHOWN"),
    (1, "CAP_DAC_OVERRIDE"),
    (3, "CAP_FOWNER"),
    (6, "CAP_SETGID"),
    (7, "CAP_SETUID"),
];

/// `Ok` when this process can run children under other uids.
fn can_switch_uid() -> Result<(), String> {
    let status = fs::read_to_string("/proc/self/status")
        .map_err(|e| format!("cannot read /proc/self/status: {e}"))?;
    let eff = status
        .lines()
        .find_map(|l| l.strip_prefix("CapEff:"))
        .and_then(|v| u64::from_str_radix(v.trim(), 16).ok())
        .ok_or_else(|| "cannot read the effective capabilities".to_string())?;
    let missing: Vec<&str> = UID_CAPS
        .iter()
        .filter(|(bit, _)| eff & (1u64 << bit) == 0)
        .map(|(_, n)| *n)
        .collect();
    if missing.is_empty() {
        Ok(())
    } else {
        Err(format!(
            "the gateway (uid {}) lacks {}",
            rustix::process::geteuid().as_raw(),
            missing.join(", ")
        ))
    }
}

/// The uids currently handed out, shared by every Computer of one backend.
#[derive(Default)]
struct UidPool {
    used: std::sync::Mutex<std::collections::BTreeSet<u32>>,
}

/// One Computer's uid; returned to the pool when dropped.
struct UidLease {
    pool: Arc<UidPool>,
    slot: u32,
    uid: u32,
}

impl Drop for UidLease {
    fn drop(&mut self) {
        self.pool
            .used
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .remove(&self.slot);
    }
}

impl UidPool {
    fn lease(self: &Arc<Self>, base: u32, slots: u32) -> Option<UidLease> {
        let mut used = self.used.lock().unwrap_or_else(|p| p.into_inner());
        // Start somewhere different each time so a uid is not reused at once by the next
        // Computer: leftovers of the last owner (a straggler process) would then be its neighbour's.
        let start = (std::process::id().wrapping_add(used.len() as u32))
            .wrapping_mul(2_654_435_761)
            % slots.max(1);
        let slot = (0..slots)
            .map(|i| (start + i) % slots)
            .find(|s| !used.contains(s))?;
        used.insert(slot);
        Some(UidLease {
            pool: self.clone(),
            slot,
            uid: base + slot,
        })
    }
}

/// The local backend.
pub struct LocalXvfbBackend {
    cfg: LocalConfig,
    cgroup_fs: Arc<dyn CgFs>,
    uids: Arc<UidPool>,
}

impl LocalXvfbBackend {
    /// Creates the backend, making `base_dir` (mode 0700) if needed and refusing a base directory
    /// that others can enter.
    pub fn new(cfg: LocalConfig) -> Result<Self, BackendError> {
        fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(&cfg.base_dir)
            .map_err(|e| {
                BackendError::Failed(format!("cannot create {}: {e}", cfg.base_dir.display()))
            })?;
        let md = fs::metadata(&cfg.base_dir)
            .map_err(|e| BackendError::Failed(format!("{}: {e}", cfg.base_dir.display())))?;
        // Others may pass through (`--x`, which Computers with their own uid need to reach their
        // directory) but not list or read.
        if md.permissions().mode() & 0o066 != 0 {
            return Err(BackendError::Failed(format!(
                "{} must not be accessible to group or others",
                cfg.base_dir.display()
            )));
        }
        if md.uid() != rustix::process::geteuid().as_raw() {
            return Err(BackendError::Failed(format!(
                "{} is not owned by the gateway user",
                cfg.base_dir.display()
            )));
        }
        Ok(Self {
            cfg,
            cgroup_fs: Arc::new(RealFs),
            uids: Arc::default(),
        })
    }

    /// Decides Landlock and seccomp for a Computer from what the kernel and this process can do,
    /// before anything is created. A `Required` control that cannot be enforced is refused here.
    fn preflight(&self, h: &Hardening) -> Result<Confinement, BackendError> {
        let caps = KernelCaps::detect(&*self.cfg.probe);
        let landlock_mode = EnforceMode::from(h.landlock);
        let ll = landlock_plan::decide(landlock_mode, &caps, &*self.cfg.probe);
        let sc = seccomp::decide(h.seccomp, &caps);
        match (ll, sc) {
            (Ok((landlock, landlock_report)), Ok((seccomp, seccomp_report))) => Ok(Confinement {
                landlock,
                landlock_mode,
                seccomp,
                caps,
                landlock_report,
                seccomp_report,
            }),
            (ll, sc) => {
                let mut gaps = Vec::new();
                if let Err(r) = ll {
                    gaps.extend(r.gaps);
                }
                if let Err(r) = sc {
                    gaps.extend(r.gaps);
                }
                Err(refused(HardeningRefusal { gaps }))
            }
        }
    }

    /// Decides whether this Computer gets a uid of its own, before anything is created.
    fn decide_uid(&self, h: &Hardening) -> Result<(Option<UidLease>, ControlReport), BackendError> {
        let mode = match h.private_uid {
            PrivateUid::Off => return Ok((None, ControlReport::off("uid_isolation"))),
            PrivateUid::BestEffort => EnforceMode::BestEffort,
            PrivateUid::Required => EnforceMode::Required,
        };
        let gap = |code: GapCode, detail: String| NotEnforced::new("uid_isolation", code, detail);
        let supported = match &self.cfg.uid_switch {
            Some(answer) => answer.clone(),
            None => can_switch_uid(),
        };
        let problem = match supported {
            Err(why) => Some(gap(GapCode::UidSwitchUnavailable, why)),
            Ok(()) => match self.uids.lease(self.cfg.uid_base, self.cfg.uid_slots) {
                Some(lease) => {
                    let report = ControlReport {
                        mode,
                        state: EnforcementState::Enforced,
                        enforced: vec![format!("uid={}", lease.uid), format!("gid={}", lease.uid)],
                        gaps: Vec::new(),
                    };
                    return Ok((Some(lease), report));
                }
                None => Some(gap(
                    GapCode::UidRangeExhausted,
                    format!(
                        "all {} uids of the private range are in use",
                        self.cfg.uid_slots
                    ),
                )),
            },
        };
        let gap = problem.into_iter().collect::<Vec<_>>();
        if mode == EnforceMode::Required {
            return Err(refused(HardeningRefusal { gaps: gap }));
        }
        Ok((
            None,
            ControlReport {
                mode,
                state: EnforcementState::Unavailable,
                enforced: Vec::new(),
                gaps: gap,
            },
        ))
    }

    /// Kills and removes sessions left behind by a gateway that died without cleaning up. A
    /// process is signalled only if its pid AND start time still match what was recorded, so a
    /// recycled pid is never hit. Returns how many session directories were removed.
    pub fn reap_stale(&self) -> usize {
        let mut removed = 0;
        let Ok(entries) = fs::read_dir(&self.cfg.base_dir) else {
            return 0;
        };
        for e in entries.flatten() {
            let dir = e.path();
            let Ok(pids) = fs::read_to_string(dir.join("pids")) else {
                continue;
            };
            let mut owner_alive = false;
            let mut victims = Vec::new();
            for line in pids.lines() {
                let mut it = line.split_whitespace();
                let (Some(kind), Some(pid), Some(start)) = (it.next(), it.next(), it.next()) else {
                    continue;
                };
                let (Ok(pid), Ok(start)) = (pid.parse::<u32>(), start.parse::<u64>()) else {
                    continue;
                };
                let alive = process_start_time(pid) == Some(start);
                if kind == "owner" {
                    owner_alive = alive && pid != std::process::id();
                } else if alive {
                    victims.push(pid);
                }
            }
            if owner_alive {
                continue; // another live gateway owns this session
            }
            for pid in victims {
                kill_group(pid);
            }
            if let Some(id) = dir.file_name().and_then(|n| n.to_str()) {
                cgroup::remove_named(&self.cfg.cgroup_host, &self.cgroup_fs, &cgroup_name(id));
            }
            if fs::remove_dir_all(&dir).is_ok() {
                removed += 1;
            }
        }
        removed
    }
}

fn chown_path(p: &Path, uid: u32, gid: u32) -> Result<(), BackendError> {
    rustix::fs::chown(
        p,
        Some(rustix::fs::Uid::from_raw(uid)),
        Some(rustix::fs::Gid::from_raw(gid)),
    )
    .map_err(|e| BackendError::Failed(format!("chown {}: {e}", p.display())))
}

/// Start time (clock ticks since boot) of a process, from `/proc/<pid>/stat`.
fn process_start_time(pid: u32) -> Option<u64> {
    let stat = fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
    let after_comm = stat.rsplit_once(')')?.1;
    // Fields after the command name start at field 3 (state); starttime is field 22.
    after_comm.split_whitespace().nth(19)?.parse().ok()
}

fn lock_leaders(l: &Leaders) -> std::sync::MutexGuard<'_, Vec<(u32, Option<u64>)>> {
    l.lock().unwrap_or_else(|p| p.into_inner())
}

fn kill_group(pid: u32) {
    use rustix::process::{kill_process_group, Pid, Signal};
    if let Some(p) = i32::try_from(pid).ok().and_then(Pid::from_raw) {
        let _ = kill_process_group(p, Signal::KILL);
    }
}

/// The cgroup directory name of a Computer.
fn cgroup_name(id: &str) -> String {
    format!("computer-{id}")
}

fn refused(r: HardeningRefusal) -> BackendError {
    hardening_metrics().record_refused(&r);
    tracing::warn!(
        target: "computer_session::hardening",
        not_enforced = %r.gaps.iter().map(|g| format!("{}:{}", g.control, g.code.as_str())).collect::<Vec<_>>().join(","),
        "Computer refused: a required hardening control cannot be enforced on this host"
    );
    BackendError::HardeningRefused(r)
}

/// What to confine, decided before anything is started.
struct Confinement {
    landlock: LandlockDecision,
    landlock_mode: EnforceMode,
    seccomp: Option<Arc<Compiled>>,
    caps: KernelCaps,
    landlock_report: ControlReport,
    seccomp_report: ControlReport,
}

impl ComputerBackend for LocalXvfbBackend {
    fn name(&self) -> &'static str {
        "local-xvfb"
    }

    fn supports_pool(&self) -> bool {
        true
    }

    fn create(
        &self,
        id: &ComputerId,
        spec: &ComputerSpec,
    ) -> Result<Box<dyn Instance>, BackendError> {
        spec.validate()?;
        let mut ph = crate::Stopwatch::new();
        let settings = ComputerSettings::for_spec(spec)
            .map_err(|e| BackendError::Invalid(format!("settings: {e}")))?;
        let confinement = self.preflight(&spec.hardening)?;
        let (lease, uid_report) = self.decide_uid(&spec.hardening)?;
        ph.mark("preflight");
        let cg = cgroup::setup(
            &spec.hardening.cgroup,
            &self.cfg.cgroup_host,
            &self.cgroup_fs,
            &cgroup_name(id.as_str()),
        )
        .map_err(refused)?;
        let cgroup: Option<Arc<Cgroup>> = cg.cgroup.map(Arc::new);
        ph.mark("cgroup");
        let report = EnforcementReport {
            landlock: confinement.landlock_report.clone(),
            seccomp: confinement.seccomp_report.clone(),
            cgroup: cg.report,
            uid: uid_report,
            kernel: KernelFacts::from_caps(&confinement.caps, cg.layout),
        };
        let destroy_cgroup = |c: &Option<Arc<Cgroup>>| {
            if let Some(c) = c {
                c.destroy();
            }
        };
        let dir = self.cfg.base_dir.join(id.as_str());
        let mk = |p: &Path| {
            fs::DirBuilder::new()
                .mode(0o700)
                .create(p)
                .map_err(|e| BackendError::Failed(format!("cannot create {}: {e}", p.display())))
        };
        let identity = lease.as_ref().map(|l| (l.uid, l.uid));
        if let Err(e) = mk(&dir) {
            destroy_cgroup(&cgroup);
            return Err(e);
        }
        let result = (|| {
            mk(&dir.join("home"))?;
            mk(&dir.join("tmp"))?;
            if let Some((uid, gid)) = identity {
                // The Computer's own directories belong to its uid and nobody else may enter; the
                // base directory is passable (`--x`) so that uid can reach them.
                fs::set_permissions(&self.cfg.base_dir, fs::Permissions::from_mode(0o711))
                    .map_err(|e| BackendError::Failed(format!("base directory: {e}")))?;
                for p in [dir.clone(), dir.join("home"), dir.join("tmp")] {
                    chown_path(&p, uid, gid)?;
                }
            }
            ph.mark("dirs");
            let mut o = XvfbOptions::new(dir.clone());
            o.width = settings.display.width;
            o.height = settings.display.height;
            o.max_size = Some((settings.display.max_width, settings.display.max_height));
            o.refresh_hz = u32::from(settings.display.refresh_hz);
            o.dpi = u32::from(settings.display.dpi);
            o.xvfb = self.cfg.xvfb.clone();
            o.extra_args = self.cfg.xvfb_extra_args.clone();
            o.socket_dir = self.cfg.socket_dir.clone();
            o.display_range = self.cfg.display_range.clone();
            o.start_timeout = self.cfg.start_timeout;
            o.owner = identity;
            let xvfb_seccomp = confinement.seccomp.clone();
            let xvfb_procs = cgroup.as_ref().map(|c| c.procs());
            o.configure = Some(std::sync::Arc::new(move |cmd: &mut Command| {
                install(
                    cmd,
                    ChildPolicy {
                        rlimits: vec![Rlimit::Core(0), Rlimit::OpenFiles(4096)],
                        landlock: None,
                        seccomp: xvfb_seccomp.clone(),
                        cgroup_procs: xvfb_procs.clone(),
                        identity,
                    },
                );
            }));
            let xvfb = XvfbServer::start(o).map_err(|e| BackendError::Failed(e.to_string()))?;
            ph.mark("xvfb_start_to_ready");
            let leaders: Leaders = Default::default();
            if let Some(p) = xvfb.pid() {
                lock_leaders(&leaders).push((p, process_start_time(p)));
            }
            // The display controller: best effort, a display that cannot be controlled just says so.
            let display = xvfb.display_control().ok().map(|mut x| {
                // Applications read Xft.dpi when they start.
                let _ = x.set_xft_dpi(u32::from(settings.display.dpi));
                Arc::new(LocalDisplay {
                    x: std::sync::Mutex::new(x),
                })
            });
            let inst = LocalInstance {
                display,
                dpi: settings.display.dpi,
                cg_limits: spec.hardening.cgroup.limits,
                leaders,
                dir: dir.clone(),
                xvfb,
                workloads: Vec::new(),
                spec: spec.clone(),
                next_id: 1,
                destroyed: false,
                landlock: confinement.landlock.clone(),
                landlock_mode: confinement.landlock_mode,
                seccomp: confinement.seccomp.clone(),
                cgroup: cgroup.clone(),
                report: report.clone(),
                timings: None,
                identity,
                _lease: lease,
            };
            inst.write_pids()?;
            ph.mark("pids_file");
            Ok::<_, BackendError>(inst)
        })();
        match result {
            Ok(mut inst) => {
                inst.timings = Some(ph.finish());
                hardening_metrics().record_created(&report);
                if report.degraded() {
                    tracing::warn!(
                        target: "computer_session::hardening",
                        computer = %id,
                        degraded = true,
                        enforcement = %report.log_line(),
                        "Computer started with hardening NOT fully enforced"
                    );
                } else {
                    tracing::info!(
                        target: "computer_session::hardening",
                        computer = %id,
                        degraded = false,
                        enforcement = %report.log_line(),
                        "Computer hardening in force"
                    );
                }
                Ok(Box::new(inst))
            }
            Err(e) => {
                destroy_cgroup(&cgroup);
                let _ = fs::remove_dir_all(&dir);
                Err(e)
            }
        }
    }
}

struct Running {
    id: WorkloadId,
    child: Child,
    start_time: Option<u64>,
}

/// (pid, start time) of every process group leader we started, for [`Instance::terminator`].
type Leaders = std::sync::Arc<std::sync::Mutex<Vec<(u32, Option<u64>)>>>;

/// The RandR controller of a local Xvfb.
struct LocalDisplay {
    x: std::sync::Mutex<X11Display>,
}

impl DisplayControl for LocalDisplay {
    fn set_geometry(&self, g: Geometry) -> Result<(), BackendError> {
        let mut x = self.x.lock().unwrap_or_else(|p| p.into_inner());
        let before = x.state().map_err(|e| BackendError::Failed(e.to_string()))?;
        x.set_geometry(g.width, g.height, u32::from(g.refresh_hz), u32::from(g.dpi))
            .map_err(|e| match e {
                computer_display::x11::DisplayError::OutOfRange(m) => BackendError::Invalid(m),
                other => BackendError::Failed(other.to_string()),
            })?;
        if let Err(e) = x.set_xft_dpi(u32::from(g.dpi)) {
            // Leave the display as it was found rather than half changed.
            let hz = (before.refresh_mhz + 500) / 1000;
            let dpi =
                computer_display::x11::dpi_for(u32::from(before.width), before.width_mm).max(48);
            let _ = x.set_geometry(before.width, before.height, hz.clamp(10, 240), dpi);
            return Err(BackendError::Failed(e.to_string()));
        }
        Ok(())
    }

    fn geometry(&self) -> Result<Geometry, BackendError> {
        let x = self.x.lock().unwrap_or_else(|p| p.into_inner());
        let s = x.state().map_err(|e| BackendError::Failed(e.to_string()))?;
        let dpi = x.xft_dpi().ok().flatten().unwrap_or(0);
        Ok(Geometry {
            width: s.width,
            height: s.height,
            refresh_hz: u16::try_from((s.refresh_mhz + 500) / 1000).unwrap_or(0),
            dpi: u16::try_from(dpi).unwrap_or(0),
        })
    }
}

/// The scale environment for workloads at `dpi`: nothing at the standard 96, so existing
/// workloads are unchanged. GTK wants an integer scale plus a fractional text scale, Qt a factor.
fn scale_env(dpi: u16) -> Vec<(&'static str, String)> {
    if dpi == 96 {
        return Vec::new();
    }
    let factor = f64::from(dpi) / 96.0;
    let gdk = factor.round().max(1.0);
    vec![
        ("GDK_SCALE", format!("{gdk:.0}")),
        ("GDK_DPI_SCALE", format!("{:.3}", factor / gdk)),
        ("QT_SCALE_FACTOR", format!("{factor:.3}")),
        ("QT_AUTO_SCREEN_SCALE_FACTOR", "0".to_string()),
        ("QT_FONT_DPI", dpi.to_string()),
        ("XCURSOR_SIZE", format!("{:.0}", 24.0 * factor)),
    ]
}

struct LocalInstance {
    display: Option<Arc<LocalDisplay>>,
    /// The resolution new workloads assume.
    dpi: u16,
    /// The cgroup limits in force.
    cg_limits: CgroupLimits,
    leaders: Leaders,
    dir: PathBuf,
    xvfb: XvfbServer,
    workloads: Vec<Running>,
    spec: ComputerSpec,
    next_id: u32,
    destroyed: bool,
    landlock: LandlockDecision,
    landlock_mode: EnforceMode,
    seccomp: Option<Arc<Compiled>>,
    cgroup: Option<Arc<Cgroup>>,
    report: EnforcementReport,
    timings: Option<crate::CreateTimings>,
    /// The Computer's private uid and gid, when it has one.
    identity: Option<(u32, u32)>,
    _lease: Option<UidLease>,
}

impl LocalInstance {
    fn write_pids(&self) -> Result<(), BackendError> {
        let mut text = String::new();
        let me = std::process::id();
        text.push_str(&format!(
            "owner {me} {}\n",
            process_start_time(me).unwrap_or(0)
        ));
        if let Some(p) = self.xvfb.pid() {
            text.push_str(&format!(
                "xvfb {p} {}\n",
                process_start_time(p).unwrap_or(0)
            ));
        }
        for w in &self.workloads {
            text.push_str(&format!(
                "workload {} {}\n",
                w.child.id(),
                w.start_time.unwrap_or(0)
            ));
        }
        let path = self.dir.join("pids");
        let tmp = self.dir.join("pids.tmp");
        let mut f = fs::OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(true)
            .mode(0o600)
            .open(&tmp)
            .map_err(|e| BackendError::Failed(format!("pids: {e}")))?;
        // No fsync before the rename: this file lets a restarted gateway find processes of a
        // crashed one. A process crash leaves the page cache intact; after a power loss the
        // processes it names are gone, and the rename keeps a half-written file from being seen.
        f.write_all(text.as_bytes())
            .and_then(|()| fs::rename(&tmp, &path))
            .map_err(|e| BackendError::Failed(format!("pids: {e}")))
    }

    fn landlock_rules(&self, spec: &WorkloadSpec) -> Result<Option<RulesetCreated>, BackendError> {
        let LandlockDecision::Enforce(plan) = &self.landlock else {
            return Ok(None);
        };
        let hardening = &self.spec.hardening;
        let paths = PathPolicy {
            exec: SYSTEM_EXEC
                .iter()
                .map(PathBuf::from)
                .chain(hardening.extra_exec_paths.iter().cloned())
                .chain(std::iter::once(spec.program.clone()))
                .collect(),
            read: SYSTEM_READ
                .iter()
                .map(PathBuf::from)
                .chain(hardening.extra_read_paths.iter().cloned())
                .collect(),
            devices: DEVICES,
            rw_noexec: vec![self.dir.join("home"), self.dir.join("tmp")],
            shm_dirs: hardening.extra_shm_dirs.clone(),
            read_file: self.xvfb.xauthority().clone(),
            rw_file: self.xvfb.addr().socket_path(),
        };
        landlock_plan::build_ruleset(plan, self.landlock_mode, &paths)
            .map(Some)
            .map_err(|e| BackendError::Failed(format!("Landlock: {e}")))
    }
}

impl Instance for LocalInstance {
    fn size(&self) -> (u16, u16) {
        self.xvfb.size()
    }

    fn frame_source(&self) -> Result<Box<dyn FrameSource>, BackendError> {
        X11Frames::connect(self.xvfb.addr(), true)
            .map(|f| Box::new(f) as Box<dyn FrameSource>)
            .map_err(|e| BackendError::Failed(e.to_string()))
    }

    fn input_sink(&self) -> Result<Box<dyn InputSink>, BackendError> {
        X11Input::connect(self.xvfb.addr())
            .map(|i| Box::new(i) as Box<dyn InputSink>)
            .map_err(|e| BackendError::Failed(e.to_string()))
    }

    fn x11_addr(&self) -> Option<DisplayAddr> {
        Some(self.xvfb.addr().clone())
    }

    fn identity(&self) -> Option<(u32, u32)> {
        self.identity
    }

    fn display_control(&self) -> Option<Arc<dyn DisplayControl>> {
        self.display.clone().map(|d| d as Arc<dyn DisplayControl>)
    }

    fn apply_cgroup_limits(&mut self, limits: &CgroupLimits) -> Result<(), BackendError> {
        let Some(cg) = &self.cgroup else {
            return Err(BackendError::Failed(
                "no cgroup limits are in force for this Computer".into(),
            ));
        };
        cg.update_limits(&self.cg_limits, limits)
            .map_err(BackendError::Failed)?;
        self.cg_limits = *limits;
        Ok(())
    }

    fn set_workload_dpi(&mut self, dpi: u16) {
        self.dpi = dpi;
    }

    fn exec(&mut self, spec: &WorkloadSpec) -> Result<WorkloadId, BackendError> {
        spec.validate()?;
        if self.destroyed {
            return Err(BackendError::Failed("the Computer is destroyed".into()));
        }
        if self.workloads.len() >= MAX_WORKLOADS {
            return Err(BackendError::Invalid("too many workloads".into()));
        }
        let home = self.dir.join("home");
        let tmp = self.dir.join("tmp");
        // A Qt 5 application runs as an X11 client on this Computer's display, under the window manager
        // the Computer was created with (its focus needs one). See crate::qt.
        let qt_env = match crate::qt::qt_major(&spec.program, &spec.args) {
            Some(5) => {
                if self.spec.window_manager != crate::WindowManager::Openbox {
                    return Err(BackendError::Invalid(
                        "a Qt 5 application needs a window manager in its Computer: create it with window_manager Openbox"
                            .into(),
                    ));
                }
                vec![("QT_QPA_PLATFORM".to_string(), "xcb".to_string())]
            }
            _ => Vec::new(),
        };
        let mut cmd = Command::new(&spec.program);
        cmd.args(&spec.args)
            .env_clear()
            .env("PATH", "/usr/local/bin:/usr/bin:/bin")
            .env("HOME", &home)
            .env("TMPDIR", &tmp)
            .env("XDG_RUNTIME_DIR", &tmp)
            .env("DISPLAY", self.xvfb.display_string())
            .env("XAUTHORITY", self.xvfb.xauthority())
            .env("LANG", "C.UTF-8")
            .envs(scale_env(self.dpi))
            .envs(spec.env.iter().map(|(k, v)| (k.as_str(), v.as_str())))
            .envs(qt_env.iter().map(|(k, v)| (k.as_str(), v.as_str())))
            .current_dir(&home)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .process_group(0);
        let l = spec.limits;
        install(
            &mut cmd,
            ChildPolicy {
                rlimits: vec![
                    Rlimit::Cpu(l.cpu_seconds),
                    Rlimit::AddressSpace(l.address_space_bytes),
                    Rlimit::OpenFiles(l.open_files),
                    Rlimit::Processes(l.processes),
                    Rlimit::FileSize(l.file_size_bytes),
                    Rlimit::Core(0),
                ],
                landlock: self.landlock_rules(spec)?,
                seccomp: self.seccomp.clone(),
                cgroup_procs: self.cgroup.as_ref().map(|c| c.procs()),
                identity: self.identity,
            },
        );
        let child = cmd.spawn().map_err(|e| {
            BackendError::Failed(format!("cannot start {}: {e}", spec.program.display()))
        })?;
        let id = WorkloadId(self.next_id);
        self.next_id += 1;
        let start_time = process_start_time(child.id());
        self.workloads.push(Running {
            id,
            child,
            start_time,
        });
        self.write_pids()?;
        Ok(id)
    }

    fn kill_workload(&mut self, id: WorkloadId) -> bool {
        let Some(w) = self.workloads.iter_mut().find(|w| w.id == id) else {
            return false;
        };
        kill_group(w.child.id());
        let _ = w.child.kill();
        let _ = w.child.wait();
        true
    }

    fn workloads(&mut self) -> Vec<WorkloadStatus> {
        self.workloads
            .iter_mut()
            .map(|w| match w.child.try_wait() {
                Ok(Some(st)) => WorkloadStatus {
                    id: w.id,
                    running: false,
                    exit_code: Some(st.code().unwrap_or_else(|| 128 + st.signal().unwrap_or(0))),
                },
                Ok(None) => WorkloadStatus {
                    id: w.id,
                    running: true,
                    exit_code: None,
                },
                Err(_) => WorkloadStatus {
                    id: w.id,
                    running: false,
                    exit_code: None,
                },
            })
            .collect()
    }

    fn is_alive(&mut self) -> bool {
        !self.destroyed && self.xvfb.is_running()
    }

    fn hardening(&self) -> HardeningReport {
        let landlock = match (&self.landlock, self.report.landlock.state) {
            (LandlockDecision::Off, _) => LandlockStatus::Off,
            (LandlockDecision::Enforce(plan), _) => LandlockStatus::Enforced {
                abi: plan.kernel_abi,
                fully: plan.gaps.is_empty(),
            },
            (LandlockDecision::Skip, _) => {
                LandlockStatus::Unavailable(self.report.landlock.gaps.first().map_or_else(
                    || "Landlock is not enforced".to_string(),
                    |g| g.detail.clone(),
                ))
            }
        };
        HardeningReport {
            tier: "process",
            shared_kernel: true,
            network_isolated: false,
            pid_isolated: false,
            no_new_privs: true,
            process_group: true,
            env_scrubbed: true,
            fds_closed: true,
            rlimits: [
                Rlimit::Cpu(0),
                Rlimit::AddressSpace(0),
                Rlimit::OpenFiles(0),
                Rlimit::Processes(0),
                Rlimit::FileSize(0),
                Rlimit::Core(0),
            ]
            .iter()
            .map(|r| r.name())
            .collect(),
            landlock,
        }
    }

    fn enforcement(&self) -> EnforcementReport {
        self.report.clone()
    }

    fn process_ids(&self) -> Vec<u32> {
        self.xvfb
            .pid()
            .into_iter()
            .chain(self.workloads.iter().map(|w| w.child.id()))
            .collect()
    }

    fn primary_pid(&self) -> Option<u32> {
        self.xvfb.pid()
    }

    fn terminator(&self) -> Terminator {
        let leaders = self.leaders.clone();
        let cgroup = self.cgroup.as_ref().map(|c| c.killer());
        std::sync::Arc::new(move || {
            for (pid, start) in lock_leaders(&leaders).iter() {
                // Only a process that is still the one we started: a recycled pid is left alone.
                if process_start_time(*pid) == *start {
                    kill_group(*pid);
                }
            }
            // Members that left the process group (setsid) or were re-parented.
            if let Some(kill) = &cgroup {
                kill();
            }
        })
    }

    fn claim_check(&mut self) -> Result<(), BackendError> {
        if !self.is_alive() {
            return Err(BackendError::Failed(
                "the pooled Computer is not alive".into(),
            ));
        }
        if !self.workloads.is_empty() {
            return Err(BackendError::Failed(
                "the pooled Computer has run a workload".into(),
            ));
        }
        computer_display::x11::assert_pristine(self.xvfb.addr())
            .map_err(|e| BackendError::Failed(format!("the pooled desktop was touched: {e}")))
    }

    fn create_timings(&self) -> Option<crate::CreateTimings> {
        self.timings.clone()
    }

    fn destroy(&mut self) {
        if self.destroyed {
            return;
        }
        self.destroyed = true;
        lock_leaders(&self.leaders).clear();
        for w in &mut self.workloads {
            kill_group(w.child.id());
            let _ = w.child.kill();
            let _ = w.child.wait();
        }
        self.xvfb.kill();
        if let Some(cg) = &self.cgroup {
            cg.destroy();
        }
        let _ = fs::remove_dir_all(&self.dir);
    }
}

impl Drop for LocalInstance {
    fn drop(&mut self) {
        self.destroy();
    }
}
