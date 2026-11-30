//! A VMM that is a child process with a unix-socket API (Firecracker, cloud-hypervisor).

use super::{SnapshotTarget, Vmm, VmmFacts};
use crate::host::api::ApiClient;
use crate::host::config::CgroupVersion;
use crate::host::error::MicroVmError;
use crate::host::jail::{process_start_time, remove_cgroups, CgroupSpec, KillSwitch, LaunchPlan};
use crate::host::link::{Connector, VsockUds};
use serde::{Deserialize, Serialize};
use std::collections::VecDeque;
use std::io::Read;
use std::os::unix::process::CommandExt;
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const TAIL_BYTES: usize = 8 * 1024;

/// What is written next to a Computer so a later gateway can clean up after a crashed one.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct ReapRecord {
    /// The gateway process that owns the VM.
    pub owner_pid: u32,
    /// Its start time (clock ticks), so a recycled pid is not mistaken for it.
    pub owner_start: u64,
    /// The spawned child (the jailer or the VMM).
    pub child_pid: Option<u32>,
    /// The child's start time.
    pub child_start: Option<u64>,
    /// The jailer's pid file.
    pub pid_file: Option<PathBuf>,
    /// The VMM executable's name.
    pub exec_name: String,
    /// cgroup mount root, version (1 or 2), parent and leaf.
    pub cgroup: Option<(PathBuf, u8, String, String)>,
    /// Directories to delete.
    pub remove_dirs: Vec<PathBuf>,
}

impl ReapRecord {
    /// True while the recorded owner is a live process, the caller included: a record whose owner
    /// is this very process describes a Computer that is running, not one left behind.
    pub fn owner_alive(&self) -> bool {
        process_start_time(self.owner_pid) == Some(self.owner_start)
    }

    fn plan_like(&self) -> LaunchPlan {
        LaunchPlan {
            program: PathBuf::new(),
            args: Vec::new(),
            vmm: crate::host::jail::VmPaths {
                kernel: String::new(),
                rootfs: String::new(),
                initrd: None,
                cfg: String::new(),
                vsock: String::new(),
            },
            host: crate::host::jail::HostPaths {
                api_sock: PathBuf::new(),
                vsock_uds: PathBuf::new(),
                state_dir: PathBuf::new(),
            },
            mkdirs: Vec::new(),
            stage: Vec::new(),
            remove_dirs: self.remove_dirs.clone(),
            cgroup: self
                .cgroup
                .as_ref()
                .map(|(root, v, parent, id)| CgroupSpec {
                    root: root.clone(),
                    version: if *v == 1 {
                        CgroupVersion::V1
                    } else {
                        CgroupVersion::V2
                    },
                    parent: parent.clone(),
                    id: id.clone(),
                }),
            pid_file: self.pid_file.clone(),
            exec_name: self.exec_name.clone(),
            jailed: self.cgroup.is_some(),
            restore: None,
            detached: false,
        }
    }

    /// Kills what the record names (each target verified) and removes its cgroups and directories.
    pub fn reap(&self) {
        let plan = self.plan_like();
        if let Some(pid) = self.child_pid {
            // The switch checks the recorded start time before it signals the child.
            let sw = KillSwitch::from_parts(pid, self.child_start, &plan);
            sw.fire();
        } else {
            KillSwitch::from_parts(0, None, &plan).fire();
        }
        if let Some(c) = &plan.cgroup {
            let _ = remove_cgroups(c, Duration::from_secs(2));
        }
        for d in &plan.remove_dirs {
            let _ = std::fs::remove_dir_all(d);
        }
    }
}

/// The last few KiB of a stream, kept in memory.
#[derive(Clone, Default)]
pub struct Tail(Arc<Mutex<VecDeque<u8>>>);

impl Tail {
    fn pump<R: Read + Send + 'static>(&self, mut r: R) -> Option<std::thread::JoinHandle<()>> {
        let me = self.clone();
        std::thread::Builder::new()
            .name("microvm-output".into())
            .spawn(move || {
                let mut buf = [0u8; 1024];
                while let Ok(n) = r.read(&mut buf) {
                    if n == 0 {
                        break;
                    }
                    let mut q = me.0.lock().unwrap_or_else(|p| p.into_inner());
                    q.extend(&buf[..n]);
                    while q.len() > TAIL_BYTES {
                        q.pop_front();
                    }
                }
            })
            .ok()
    }

    /// The captured text, lossily decoded.
    pub fn text(&self) -> String {
        let q = self.0.lock().unwrap_or_else(|p| p.into_inner());
        let v: Vec<u8> = q.iter().copied().collect();
        String::from_utf8_lossy(&v).into_owned()
    }
}

/// How a process VMM is asked to stop through its API.
pub type StopFn = Box<dyn Fn(&ApiClient) + Send>;

/// A running process VMM.
pub struct ProcessVmm {
    child: Option<Child>,
    plan: LaunchPlan,
    switch: Arc<KillSwitch>,
    api: ApiClient,
    out: Tail,
    err: Tail,
    pumps: Vec<std::thread::JoinHandle<()>>,
    stop: StopFn,
    facts: VmmFacts,
    cleaned: bool,
    exited: bool,
    stopped_probe: Option<StoppedProbe>,
    snapshotter: Option<SnapshotFn>,
    /// For a detached launcher: the VMM's pid and start time, read from the jailer's pid file.
    vmm_proc: Option<(u32, Option<u64>)>,
    launcher_failed: Option<String>,
}

/// Asks the VMM's API whether the guest has stopped while the process still runs.
pub type StoppedProbe = Box<dyn Fn(&ApiClient) -> bool + Send>;

/// Makes the VMM write a snapshot through its API.
pub type SnapshotFn = Box<dyn Fn(&ApiClient, &SnapshotTarget) -> Result<(), MicroVmError> + Send>;

impl ProcessVmm {
    /// Spawns the plan's program with a clean environment, its own process group, and bounded
    /// output capture. Nothing is inherited: no descriptors beyond the three standard ones.
    pub fn spawn(
        plan: LaunchPlan,
        api_timeout: Duration,
        stop: StopFn,
        facts: VmmFacts,
    ) -> Result<ProcessVmm, MicroVmError> {
        let mut cmd = Command::new(&plan.program);
        cmd.args(&plan.args)
            .env_clear()
            .env("PATH", "/usr/sbin:/usr/bin:/sbin:/bin")
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .process_group(0);
        let mut child = cmd
            .spawn()
            .map_err(|e| MicroVmError::Spawn(format!("{}: {e}", plan.program.display())))?;
        let switch = Arc::new(KillSwitch::new(child.id(), &plan));
        let (out, err) = (Tail::default(), Tail::default());
        let mut pumps = Vec::new();
        if let Some(o) = child.stdout.take() {
            pumps.extend(out.pump(o));
        }
        if let Some(e) = child.stderr.take() {
            pumps.extend(err.pump(e));
        }
        let api = ApiClient::new(plan.host.api_sock.clone(), api_timeout);
        Ok(ProcessVmm {
            child: Some(child),
            plan,
            switch,
            api,
            out,
            err,
            pumps,
            stop,
            facts,
            cleaned: false,
            exited: false,
            stopped_probe: None,
            snapshotter: None,
            vmm_proc: None,
            launcher_failed: None,
        })
    }

    /// The API client.
    pub fn api(&self) -> &ApiClient {
        &self.api
    }

    /// The plan this VMM was started with.
    pub fn plan(&self) -> &LaunchPlan {
        &self.plan
    }

    /// Installs the probe [`Vmm::guest_stopped`] uses besides process liveness.
    pub fn set_stopped_probe(&mut self, f: StoppedProbe) {
        self.stopped_probe = Some(f);
    }

    /// Installs how this VMM takes a snapshot.
    pub fn set_snapshotter(&mut self, f: SnapshotFn) {
        self.snapshotter = Some(f);
    }

    /// Updates a fact once it has been read back from the VMM.
    pub fn set_facts(&mut self, f: VmmFacts) {
        self.facts = f;
    }

    /// Waits (bounded) for the output pumps to reach the end of the pipes, so that a process that
    /// has just exited has its last words in [`Vmm::output_tail`] before the error is built.
    fn drain_output(&self) {
        let until = Instant::now() + Duration::from_millis(500);
        while Instant::now() < until && !self.pumps.iter().all(std::thread::JoinHandle::is_finished)
        {
            std::thread::sleep(Duration::from_millis(2));
        }
    }

    /// Waits for the API socket to accept a connection; fails fast if the process exits.
    pub fn wait_for_api(&mut self, timeout: Duration) -> Result<(), MicroVmError> {
        let deadline = Instant::now() + timeout;
        loop {
            if !self.is_running() {
                self.drain_output();
                return Err(MicroVmError::VmmExited(format!(
                    "before its API came up: {}",
                    self.output_tail().trim()
                )));
            }
            if crate::stream::uds_connect(&self.plan.host.api_sock).is_ok() {
                return Ok(());
            }
            if Instant::now() >= deadline {
                return Err(MicroVmError::Timeout("the VMM API socket did not appear"));
            }
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    /// Liveness of a VMM started by a launcher that exits (`jailer --new-pid-ns`): alive while the
    /// launcher runs, then while the process named by the pid file is the one first seen there.
    fn detached_running(&mut self) -> bool {
        if let Some(c) = self.child.as_mut() {
            match c.try_wait() {
                Ok(None) => return true,
                Ok(Some(st)) => {
                    if !st.success() {
                        self.launcher_failed = Some(format!("the jailer exited with {st}"));
                    }
                    self.child = None;
                    self.switch.disarm_child();
                }
                Err(_) => self.child = None,
            }
        }
        if self.launcher_failed.is_some() {
            self.exited = true;
            return false;
        }
        if self.vmm_proc.is_none() {
            let pid = self
                .plan
                .pid_file
                .as_ref()
                .and_then(|p| std::fs::read_to_string(p).ok())
                .and_then(|s| s.trim().parse::<u32>().ok());
            self.vmm_proc = pid.map(|p| (p, process_start_time(p)));
        }
        let alive = match self.vmm_proc {
            Some((pid, start)) => {
                start.is_some()
                    && process_start_time(pid) == start
                    && std::fs::read_to_string(format!("/proc/{pid}/stat")).is_ok_and(|s| {
                        s.rsplit_once(')')
                            .is_some_and(|(_, r)| !r.trim_start().starts_with('Z'))
                    })
            }
            None => false,
        };
        if !alive {
            self.exited = true;
        }
        alive
    }

    fn reap(&mut self) {
        if let Some(mut c) = self.child.take() {
            let _ = c.kill();
            let _ = c.wait();
        }
        self.switch.disarm_child();
        self.exited = true;
        // The pump threads end on their own when the pipes close. They are detached rather than
        // joined: a descendant that still held a pipe open must not be able to block teardown.
        self.pumps.clear();
    }
}

impl Vmm for ProcessVmm {
    fn connector(&self) -> Arc<dyn Connector> {
        Arc::new(VsockUds {
            path: self.plan.host.vsock_uds.clone(),
        })
    }

    fn is_running(&mut self) -> bool {
        if self.plan.detached {
            return self.detached_running();
        }
        match self.child.as_mut().map(Child::try_wait) {
            Some(Ok(None)) => true,
            Some(Ok(Some(_))) | Some(Err(_)) | None => {
                self.exited = true;
                false
            }
        }
    }

    fn guest_stopped(&mut self) -> bool {
        if !self.is_running() {
            return true;
        }
        match &self.stopped_probe {
            Some(p) => p(&self.api),
            None => false,
        }
    }

    fn request_stop(&mut self) {
        (self.stop)(&self.api);
    }

    fn wait_exit(&mut self, timeout: Duration) -> bool {
        let deadline = Instant::now() + timeout;
        while Instant::now() < deadline {
            if !self.is_running() {
                return true;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        !self.is_running()
    }

    fn kill(&mut self) {
        self.switch.fire();
        self.reap();
    }

    fn kill_switch(&self) -> Arc<dyn Fn() + Send + Sync> {
        let s = self.switch.clone();
        Arc::new(move || s.fire())
    }

    fn pids(&self) -> Vec<u32> {
        self.child
            .iter()
            .map(Child::id)
            .chain(self.vmm_proc.map(|(p, _)| p))
            .collect()
    }

    fn cleanup(&mut self) {
        if self.cleaned {
            return;
        }
        self.kill();
        self.cleaned = true;
        if let Some(c) = &self.plan.cgroup {
            let _ = remove_cgroups(c, Duration::from_secs(2));
        }
        for d in &self.plan.remove_dirs {
            let _ = std::fs::remove_dir_all(d);
        }
        let _ = std::fs::remove_file(&self.plan.host.api_sock);
        let _ = std::fs::remove_file(&self.plan.host.vsock_uds);
    }

    fn facts(&self) -> VmmFacts {
        self.facts.clone()
    }

    fn reap_record(&self) -> Option<ReapRecord> {
        let child = self.child.as_ref().map(Child::id);
        Some(ReapRecord {
            owner_pid: std::process::id(),
            owner_start: process_start_time(std::process::id()).unwrap_or(0),
            child_pid: child,
            child_start: child.and_then(process_start_time),
            pid_file: self.plan.pid_file.clone(),
            exec_name: self.plan.exec_name.clone(),
            cgroup: self.plan.cgroup.as_ref().map(|c| {
                (
                    c.root.clone(),
                    if c.version == CgroupVersion::V1 { 1 } else { 2 },
                    c.parent.clone(),
                    c.id.clone(),
                )
            }),
            remove_dirs: self.plan.remove_dirs.clone(),
        })
    }

    fn snapshot_target(&self) -> Option<SnapshotTarget> {
        self.snapshotter.as_ref()?;
        let (state, mem) = (crate::host::jail::SNAP_STATE, crate::host::jail::SNAP_MEM);
        if self.plan.jailed {
            let root = self.plan.host.vsock_uds.parent()?.to_path_buf();
            Some(SnapshotTarget {
                state_vmm: format!("/{state}"),
                mem_vmm: format!("/{mem}"),
                state_host: root.join(state),
                mem_host: root.join(mem),
            })
        } else {
            let d = &self.plan.host.state_dir;
            Some(SnapshotTarget {
                state_vmm: d.join(state).to_string_lossy().into_owned(),
                mem_vmm: d.join(mem).to_string_lossy().into_owned(),
                state_host: d.join(state),
                mem_host: d.join(mem),
            })
        }
    }

    fn snapshot(&mut self, target: &SnapshotTarget) -> Result<(), MicroVmError> {
        match &self.snapshotter {
            Some(f) => f(&self.api, target),
            None => Err(MicroVmError::Config(
                "this VMM cannot take snapshots".to_string(),
            )),
        }
    }

    fn output_tail(&self) -> String {
        let (o, e) = (self.out.text(), self.err.text());
        let mut t = if o.is_empty() { e } else { format!("{e}\n{o}") };
        if let Some(m) = &self.launcher_failed {
            t = format!("{m}\n{t}");
        }
        t
    }
}

impl Drop for ProcessVmm {
    fn drop(&mut self) {
        self.cleanup();
    }
}
