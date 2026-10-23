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
use crate::harden::{install, ChildPolicy, Rlimit};
use crate::ids::ComputerId;
use computer_rfb::{FrameSource, InputSink};
use computer_x11::{DisplayAddr, X11Frames, X11Input, XvfbOptions, XvfbServer};
use landlock::{
    path_beneath_rules, Access, AccessFs, CompatLevel, Compatible, LandlockStatus as KernelStatus,
    Ruleset, RulesetAttr, RulesetCreated, RulesetCreatedAttr, RulesetStatus, ABI,
};
use std::fs;
use std::io::Write;
use std::os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt, PermissionsExt};
use std::os::unix::process::{CommandExt, ExitStatusExt};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::OnceLock;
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
    /// Where X puts its unix sockets.
    pub socket_dir: PathBuf,
    /// Display numbers to draw from.
    pub display_range: std::ops::RangeInclusive<u32>,
    /// How long Xvfb may take to come up.
    pub start_timeout: Duration,
}

impl LocalConfig {
    /// Defaults with `base_dir` as the session root.
    pub fn new(base_dir: PathBuf) -> Self {
        Self {
            base_dir,
            xvfb: PathBuf::from("/usr/bin/Xvfb"),
            socket_dir: PathBuf::from("/tmp/.X11-unix"),
            display_range: 1000..=59000,
            start_timeout: Duration::from_secs(15),
        }
    }
}

/// The local backend.
pub struct LocalXvfbBackend {
    cfg: LocalConfig,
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
        if md.permissions().mode() & 0o077 != 0 {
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
        Ok(Self { cfg })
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
            if fs::remove_dir_all(&dir).is_ok() {
                removed += 1;
            }
        }
        removed
    }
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

fn landlock_probe() -> LandlockStatus {
    static PROBE: OnceLock<LandlockStatus> = OnceLock::new();
    PROBE
        .get_or_init(|| {
            // Landlock restricts the calling thread only, so probe on a throwaway thread.
            let handle = std::thread::spawn(|| {
                Ruleset::default()
                    .handle_access(AccessFs::from_all(ABI::V1))
                    .and_then(|r| r.create())
                    .and_then(|r| r.restrict_self())
            });
            match handle.join() {
                Ok(Ok(st)) => match (&st.ruleset, st.landlock) {
                    (&RulesetStatus::NotEnforced, KernelStatus::NotImplemented) => {
                        LandlockStatus::Unavailable("the kernel does not implement Landlock".into())
                    }
                    (&RulesetStatus::NotEnforced, KernelStatus::NotEnabled) => {
                        LandlockStatus::Unavailable("Landlock is not enabled at boot".into())
                    }
                    (&RulesetStatus::NotEnforced, _) => {
                        LandlockStatus::Unavailable("Landlock was not enforced".into())
                    }
                    (
                        _,
                        KernelStatus::Available {
                            effective_abi,
                            kernel_abi,
                        },
                    ) => LandlockStatus::Enforced {
                        abi: kernel_abi
                            .and_then(|k| u32::try_from(k).ok())
                            .unwrap_or(effective_abi as u32),
                        fully: matches!(st.ruleset, RulesetStatus::FullyEnforced),
                    },
                    _ => LandlockStatus::Unavailable("unexpected Landlock status".into()),
                },
                Ok(Err(e)) => LandlockStatus::Unavailable(format!("Landlock probe failed: {e}")),
                Err(_) => LandlockStatus::Unavailable("Landlock probe thread panicked".into()),
            }
        })
        .clone()
}

impl ComputerBackend for LocalXvfbBackend {
    fn name(&self) -> &'static str {
        "local-xvfb"
    }

    fn create(
        &self,
        id: &ComputerId,
        spec: &ComputerSpec,
    ) -> Result<Box<dyn Instance>, BackendError> {
        spec.validate()?;
        let dir = self.cfg.base_dir.join(id.as_str());
        let mk = |p: &Path| {
            fs::DirBuilder::new()
                .mode(0o700)
                .create(p)
                .map_err(|e| BackendError::Failed(format!("cannot create {}: {e}", p.display())))
        };
        mk(&dir)?;
        let result = (|| {
            mk(&dir.join("home"))?;
            mk(&dir.join("tmp"))?;
            let mut o = XvfbOptions::new(dir.clone());
            o.width = spec.width;
            o.height = spec.height;
            o.xvfb = self.cfg.xvfb.clone();
            o.socket_dir = self.cfg.socket_dir.clone();
            o.display_range = self.cfg.display_range.clone();
            o.start_timeout = self.cfg.start_timeout;
            o.configure = Some(std::sync::Arc::new(|cmd: &mut Command| {
                install(
                    cmd,
                    ChildPolicy {
                        rlimits: vec![Rlimit::Core(0), Rlimit::OpenFiles(4096)],
                        landlock: None,
                    },
                );
            }));
            let xvfb = XvfbServer::start(o).map_err(|e| BackendError::Failed(e.to_string()))?;
            let leaders: Leaders = Default::default();
            if let Some(p) = xvfb.pid() {
                lock_leaders(&leaders).push((p, process_start_time(p)));
            }
            let inst = LocalInstance {
                leaders,
                dir: dir.clone(),
                xvfb,
                workloads: Vec::new(),
                spec: spec.clone(),
                next_id: 1,
                destroyed: false,
            };
            inst.write_pids()?;
            Ok::<_, BackendError>(inst)
        })();
        match result {
            Ok(inst) => Ok(Box::new(inst)),
            Err(e) => {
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

struct LocalInstance {
    leaders: Leaders,
    dir: PathBuf,
    xvfb: XvfbServer,
    workloads: Vec<Running>,
    spec: ComputerSpec,
    next_id: u32,
    destroyed: bool,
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
        f.write_all(text.as_bytes())
            .and_then(|()| f.sync_all())
            .and_then(|()| fs::rename(&tmp, &path))
            .map_err(|e| BackendError::Failed(format!("pids: {e}")))
    }

    fn landlock_rules(&self, spec: &WorkloadSpec) -> Result<Option<RulesetCreated>, BackendError> {
        let mode = self.spec.hardening.landlock;
        if mode == LandlockMode::Off {
            return Ok(None);
        }
        let abi = ABI::V6;
        let mut rs = Ruleset::default();
        if mode == LandlockMode::Required {
            rs = rs.set_compatibility(CompatLevel::HardRequirement);
        }
        let fail = |e: landlock::RulesetError| {
            if mode == LandlockMode::Required {
                BackendError::HardeningUnavailable(format!("Landlock: {e}"))
            } else {
                BackendError::Failed(format!("Landlock: {e}"))
            }
        };
        let mut rs = rs
            .handle_access(AccessFs::from_all(abi))
            .map_err(fail)?
            .create()
            .map_err(fail)?;
        let read = AccessFs::from_read(abi);
        let no_exec = AccessFs::from_all(abi)
            & !(AccessFs::Execute | AccessFs::MakeChar | AccessFs::MakeBlock);
        let file_rw = AccessFs::ReadFile | AccessFs::WriteFile | AccessFs::Truncate;

        let exec_paths: Vec<&Path> = SYSTEM_EXEC
            .iter()
            .map(Path::new)
            .chain(
                self.spec
                    .hardening
                    .extra_exec_paths
                    .iter()
                    .map(PathBuf::as_path),
            )
            .chain(std::iter::once(spec.program.as_path()))
            .collect();
        rs = rs
            .add_rules(path_beneath_rules(exec_paths, read))
            .map_err(fail)?;
        let read_paths: Vec<&Path> = SYSTEM_READ
            .iter()
            .map(Path::new)
            .chain(
                self.spec
                    .hardening
                    .extra_read_paths
                    .iter()
                    .map(PathBuf::as_path),
            )
            .collect();
        rs = rs
            .add_rules(path_beneath_rules(read_paths, read & !AccessFs::Execute))
            .map_err(fail)?;
        for (dev, writable) in DEVICES {
            let access = if *writable {
                AccessFs::ReadFile | AccessFs::WriteFile
            } else {
                AccessFs::ReadFile.into()
            };
            rs = rs
                .add_rules(path_beneath_rules([*dev], access))
                .map_err(fail)?;
        }
        // Read-write, never execute: whatever the workload writes cannot be run.
        rs = rs
            .add_rules(path_beneath_rules(
                [self.dir.join("home"), self.dir.join("tmp")],
                no_exec,
            ))
            .map_err(fail)?;
        // The cookie file: read only.
        rs = rs
            .add_rules(path_beneath_rules(
                [self.xvfb.xauthority().clone()],
                AccessFs::ReadFile,
            ))
            .map_err(fail)?;
        // The X unix socket lives in a shared directory; connecting needs write access to it.
        rs = rs
            .add_rules(path_beneath_rules(
                [self.xvfb.addr().socket_path()],
                file_rw,
            ))
            .map_err(fail)?;
        Ok(Some(rs))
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
            .envs(spec.env.iter().map(|(k, v)| (k.as_str(), v.as_str())))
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
        let landlock = match self.spec.hardening.landlock {
            LandlockMode::Off => LandlockStatus::Off,
            _ => landlock_probe(),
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

    fn process_ids(&self) -> Vec<u32> {
        self.xvfb
            .pid()
            .into_iter()
            .chain(self.workloads.iter().map(|w| w.child.id()))
            .collect()
    }

    fn terminator(&self) -> Terminator {
        let leaders = self.leaders.clone();
        std::sync::Arc::new(move || {
            for (pid, start) in lock_leaders(&leaders).iter() {
                // Only a process that is still the one we started: a recycled pid is left alone.
                if process_start_time(*pid) == *start {
                    kill_group(*pid);
                }
            }
        })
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
        let _ = fs::remove_dir_all(&self.dir);
    }
}

impl Drop for LocalInstance {
    fn drop(&mut self) {
        self.destroy();
    }
}
