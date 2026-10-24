//! `MicroVmBackend`: a `ComputerBackend` whose desktops live in micro-VMs.
//!
//! `create` stages and starts a guest through a [`VmmDriver`], waits for the guest agent to prove it
//! holds the session key and the capabilities the host requires, and returns an [`Instance`]. The
//! instance serves the same `FrameSource` / `InputSink` the local tier does, so the gateway, the
//! RFB server, noVNC and the takeover arbiter work unchanged.
//!
//! Teardown, in the order that leaks nothing: the heartbeat stops; if the VMM still runs, the guest
//! is asked to shut down and given a short grace; then the VMM and everything of its jail is killed
//! (process, pid-file process, cgroup), the cgroups are removed, and the state directory is deleted.
//! `Computer::close` kills first through [`Instance::terminator`] (which is the lock-free
//! [`KillSwitch`](super::jail::KillSwitch)), so on that path `destroy` only reaps and cleans.

use super::config::{JailMode, MicroVmConfig};
use super::error::MicroVmError;
use super::link::{GuestControl, GuestLink, Health, Heartbeat};
use super::vmm::{LaunchRequest, Vmm, VmmDriver};
use crate::guest::config::{GuestConfig, CONFIG_VERSION};
use crate::guest::ExitMode;
use crate::proto::{ExecRequest, Role, WireLimits, KEY_LEN};
use computer_rfb::{FrameSource, InputSink};
use computer_session::{
    BackendError, ComputerBackend, ComputerId, ComputerSpec, HardeningReport, Instance,
    LandlockStatus, Terminator, WorkloadId, WorkloadSpec, WorkloadStatus, MAX_WORKLOADS,
};
use computer_x11::DisplayAddr;
use std::fs;
use std::io::Write;
use std::os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt, PermissionsExt};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// The micro-VM backend.
pub struct MicroVmBackend {
    cfg: MicroVmConfig,
    driver: Arc<dyn VmmDriver>,
}

impl MicroVmBackend {
    /// Validates the configuration, prepares `base_dir` (mode 0700, owned by the gateway user) and
    /// refuses a jailer setup it cannot honour.
    pub fn new(cfg: MicroVmConfig, driver: Arc<dyn VmmDriver>) -> Result<Self, BackendError> {
        cfg.validate().map_err(BackendError::from)?;
        if let JailMode::Jailer(j) = &cfg.jail {
            if rustix::process::geteuid().as_raw() != 0 {
                return Err(BackendError::HardeningUnavailable(
                    "the jailer needs root; refusing to fall back to an unjailed VMM".into(),
                ));
            }
            for (what, p) in [("jailer", &j.jailer), ("exec file", &j.exec_file)] {
                let md = fs::metadata(p)
                    .map_err(|e| BackendError::Invalid(format!("{what} {}: {e}", p.display())))?;
                if !md.is_file() || md.permissions().mode() & 0o111 == 0 {
                    return Err(BackendError::Invalid(format!(
                        "{what} {} is not an executable file",
                        p.display()
                    )));
                }
            }
        }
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
        Ok(Self { cfg, driver })
    }

    /// Kills and removes micro-VMs left behind by a gateway that died without cleaning up. A
    /// Computer's directory is touched only if the gateway recorded in it is gone; its VMM is found
    /// by the pid file, the cgroup and the child pid recorded at start, each checked before it is
    /// signalled. Returns how many Computers were cleaned up.
    pub fn reap_stale(&self) -> usize {
        let mut n = 0;
        let Ok(rd) = fs::read_dir(&self.cfg.base_dir) else {
            return 0;
        };
        for e in rd.flatten() {
            let dir = e.path();
            let Ok(text) = fs::read_to_string(dir.join("vm.json")) else {
                continue;
            };
            let Ok(rec) = serde_json::from_str::<super::vmm::ReapRecord>(&text) else {
                continue;
            };
            if rec.owner_alive() {
                continue;
            }
            rec.reap();
            if fs::remove_dir_all(&dir).is_ok() {
                n += 1;
            }
        }
        n
    }
}

fn wire_limits(l: &computer_session::Limits) -> WireLimits {
    WireLimits {
        cpu_seconds: l.cpu_seconds,
        address_space_bytes: l.address_space_bytes,
        open_files: l.open_files,
        processes: l.processes,
        file_size_bytes: l.file_size_bytes,
    }
}

impl ComputerBackend for MicroVmBackend {
    fn name(&self) -> &'static str {
        "microvm"
    }

    fn create(
        &self,
        id: &ComputerId,
        spec: &ComputerSpec,
    ) -> Result<Box<dyn Instance>, BackendError> {
        spec.validate()?;
        let cfg = &self.cfg;
        let state_dir = cfg.base_dir.join(id.as_str());
        fs::DirBuilder::new()
            .mode(0o700)
            .create(&state_dir)
            .map_err(|e| {
                BackendError::Failed(format!("cannot create {}: {e}", state_dir.display()))
            })?;
        match self.start(id, spec, &state_dir) {
            Ok(inst) => Ok(Box::new(inst)),
            Err(e) => {
                let _ = fs::remove_dir_all(&state_dir);
                Err(e.into())
            }
        }
    }
}

impl MicroVmBackend {
    fn start(
        &self,
        id: &ComputerId,
        spec: &ComputerSpec,
        state_dir: &std::path::Path,
    ) -> Result<MicroVmInstance, MicroVmError> {
        let cfg = &self.cfg;
        let mut key = [0u8; KEY_LEN];
        getrandom::fill(&mut key).map_err(|_| MicroVmError::Config("no randomness".into()))?;
        let guest_cfg = GuestConfig {
            v: CONFIG_VERSION,
            key: crate::proto::to_hex(&key),
            width: spec.width,
            height: spec.height,
            port: cfg.agent_port,
            uid: cfg.guest_user.0,
            gid: cfg.guest_user.1,
            network: cfg.has_network(),
            scratch_noexec: cfg.scratch_noexec,
            exit: match self.driver.family() {
                super::config::VmmFamily::Firecracker => ExitMode::Reset,
                super::config::VmmFamily::Pci => ExitMode::Poweroff,
            },
        };
        let block = guest_cfg
            .to_block()
            .map_err(|e| MicroVmError::Config(e.to_string()))?;
        let mut vmm = self.driver.launch(&LaunchRequest {
            computer_id: id.as_str(),
            cfg,
            state_dir,
            guest_cfg_block: block,
        })?;
        // From here `vmm`'s Drop kills and cleans up on every error path.
        write_record(state_dir, &*vmm)?;
        let mut required = cfg.required_caps;
        if cfg.has_network() || !cfg.require_no_network_report {
            required &= !crate::proto::Caps::NO_NETWORK;
        }
        let link = GuestLink::new(
            vmm.connector(),
            key,
            cfg.agent_port,
            required,
            cfg.timeouts.guest_io,
            cfg.timeouts.guest_io,
        );
        let deadline = Instant::now() + cfg.timeouts.boot;
        let first = {
            let vmm_ref = &mut vmm;
            link.wait_ready(Role::Heartbeat, deadline, &mut || {
                if vmm_ref.is_running() {
                    Ok(())
                } else {
                    Err(MicroVmError::VmmExited(format!(
                        "before the guest agent answered: {}",
                        vmm_ref.output_tail().trim()
                    )))
                }
            })
        };
        let first = match first {
            Ok(s) => s,
            Err(e) => {
                let tail = vmm.output_tail();
                vmm.cleanup();
                return Err(match e {
                    MicroVmError::Guest(super::error::LinkError::NotReady)
                        if !tail.trim().is_empty() =>
                    {
                        MicroVmError::Timeout(
                            "the guest agent did not answer in time (see VMM output in logs)",
                        )
                    }
                    other => other,
                });
            }
        };
        if first.size != (spec.width, spec.height) {
            vmm.cleanup();
            return Err(MicroVmError::Hardening(format!(
                "the guest runs a {}x{} screen, expected {}x{}",
                first.size.0, first.size.1, spec.width, spec.height
            )));
        }
        let control = link.control();
        let heartbeat = Heartbeat::start(link.clone(), first, cfg.timeouts.heartbeat);
        let health = heartbeat.health();
        let kill = vmm.kill_switch();
        Ok(MicroVmInstance {
            vmm: Some(vmm),
            link,
            control,
            heartbeat: Some(heartbeat),
            health,
            kill,
            size: (spec.width, spec.height),
            state_dir: state_dir.to_path_buf(),
            max_missed: cfg.timeouts.max_missed_heartbeats,
            grace: cfg.timeouts.shutdown_grace,
            workloads_seen: Vec::new(),
            count: 0,
            destroyed: Arc::new(AtomicBool::new(false)),
        })
    }
}

fn write_record(state_dir: &std::path::Path, vmm: &dyn Vmm) -> Result<(), MicroVmError> {
    let Some(rec) = vmm.reap_record() else {
        return Ok(());
    };
    let text = serde_json::to_vec(&rec).map_err(|e| MicroVmError::Stage(e.to_string()))?;
    let path = state_dir.join("vm.json");
    let tmp = state_dir.join("vm.json.tmp");
    let mut f = fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .mode(0o600)
        .open(&tmp)
        .map_err(|e| MicroVmError::Stage(format!("{}: {e}", tmp.display())))?;
    f.write_all(&text)
        .and_then(|()| f.sync_all())
        .and_then(|()| fs::rename(&tmp, &path))
        .map_err(|e| MicroVmError::Stage(format!("{}: {e}", path.display())))
}

/// One running micro-VM Computer.
pub struct MicroVmInstance {
    vmm: Option<Box<dyn Vmm>>,
    link: GuestLink,
    control: GuestControl,
    heartbeat: Option<Heartbeat>,
    health: Arc<Health>,
    kill: Arc<dyn Fn() + Send + Sync>,
    size: (u16, u16),
    state_dir: PathBuf,
    max_missed: u32,
    grace: Duration,
    workloads_seen: Vec<WorkloadStatus>,
    count: u32,
    destroyed: Arc<AtomicBool>,
}

impl MicroVmInstance {
    fn gone(&self) -> bool {
        self.destroyed.load(Ordering::SeqCst)
    }
}

fn be(e: impl std::fmt::Display) -> BackendError {
    BackendError::Failed(e.to_string())
}

impl Instance for MicroVmInstance {
    fn size(&self) -> (u16, u16) {
        self.size
    }

    fn frame_source(&self) -> Result<Box<dyn FrameSource>, BackendError> {
        if self.gone() {
            return Err(be("the Computer is destroyed"));
        }
        self.link
            .frame_source()
            .map(|f| Box::new(f) as Box<dyn FrameSource>)
            .map_err(be)
    }

    fn input_sink(&self) -> Result<Box<dyn InputSink>, BackendError> {
        if self.gone() {
            return Err(be("the Computer is destroyed"));
        }
        self.link
            .input_sink()
            .map(|i| Box::new(i) as Box<dyn InputSink>)
            .map_err(be)
    }

    fn x11_addr(&self) -> Option<DisplayAddr> {
        // The display lives in the guest; in-process agent actuators cannot reach it.
        None
    }

    fn exec(&mut self, spec: &WorkloadSpec) -> Result<WorkloadId, BackendError> {
        spec.validate()?;
        if self.gone() {
            return Err(be("the Computer is destroyed"));
        }
        if self.count as usize >= MAX_WORKLOADS {
            return Err(BackendError::Invalid("too many workloads".into()));
        }
        let program = spec
            .program
            .to_str()
            .ok_or_else(|| BackendError::Invalid("the program path is not UTF-8".into()))?
            .to_string();
        let id = self
            .control
            .exec(ExecRequest {
                program,
                args: spec.args.clone(),
                env: spec.env.clone(),
                limits: wire_limits(&spec.limits),
            })
            .map_err(be)?;
        self.count += 1;
        Ok(WorkloadId(id))
    }

    fn workloads(&mut self) -> Vec<WorkloadStatus> {
        if self.gone() {
            return self.workloads_seen.clone();
        }
        match self.control.status() {
            Ok(s) => {
                self.workloads_seen = s
                    .workloads
                    .into_iter()
                    .map(|w| WorkloadStatus {
                        id: WorkloadId(w.id),
                        running: w.running,
                        exit_code: w.exit_code,
                    })
                    .collect();
            }
            Err(_) => {
                // The guest cannot be asked: keep the last answer but never claim "running".
                for w in &mut self.workloads_seen {
                    w.running = false;
                }
            }
        }
        self.workloads_seen.clone()
    }

    fn is_alive(&mut self) -> bool {
        if self.gone() {
            return false;
        }
        let vmm_ok = self
            .vmm
            .as_mut()
            .is_some_and(|v| v.is_running() && !v.guest_stopped());
        vmm_ok && self.health.missed() < self.max_missed && !self.health.display_down()
    }

    fn hardening(&self) -> HardeningReport {
        let facts = self.vmm.as_ref().map(|v| v.facts());
        let jailed = facts.as_ref().is_some_and(|f| f.jailed);
        let nics = facts.as_ref().map_or(1, |f| f.nics);
        HardeningReport {
            tier: if jailed {
                "microvm"
            } else {
                "microvm-unjailed"
            },
            shared_kernel: false,
            network_isolated: nics == 0,
            pid_isolated: true,
            no_new_privs: true,
            process_group: true,
            env_scrubbed: true,
            fds_closed: true,
            rlimits: vec!["CPU", "AS", "NOFILE", "NPROC", "FSIZE", "CORE"],
            landlock: LandlockStatus::Off,
        }
    }

    fn process_ids(&self) -> Vec<u32> {
        self.vmm.as_ref().map(|v| v.pids()).unwrap_or_default()
    }

    fn terminator(&self) -> Terminator {
        let kill = self.kill.clone();
        Arc::new(move || kill())
    }

    fn destroy(&mut self) {
        if self.destroyed.swap(true, Ordering::SeqCst) {
            return;
        }
        if let Some(mut hb) = self.heartbeat.take() {
            hb.stop();
        }
        if let Some(mut vmm) = self.vmm.take() {
            if vmm.is_running() {
                // Ask nicely, briefly: the guest's state is all in memory, so a hard stop loses
                // nothing, but a guest that answers can stop its display and workloads cleanly.
                self.control.set_io_timeout(Duration::from_millis(500));
                let asked = self.control.shutdown().is_ok();
                if asked && vmm.wait_exit(self.grace) {
                    // the guest powered itself off and the VMM followed
                } else {
                    vmm.request_stop();
                    let _ = vmm.wait_exit(Duration::from_millis(300));
                }
            }
            self.control.close();
            vmm.kill();
            vmm.cleanup();
        }
        let _ = fs::remove_dir_all(&self.state_dir);
    }
}

impl Drop for MicroVmInstance {
    fn drop(&mut self) {
        self.destroy();
    }
}
