//! The VMM drivers.
//!
//! A [`VmmDriver`] turns a [`LaunchRequest`] into a running guest and hands back a [`Vmm`]: the
//! handle the backend uses to reach the guest agent, watch the VMM, stop it, and clean up.
//! Firecracker and cloud-hypervisor are *process* VMMs (spawn, configure over a unix-socket API);
//! [`ProcessVmm`] is the shared handle for both. Kata is driven through an OCI runtime CLI instead.

mod cloud_hypervisor;
mod firecracker;
mod kata;
mod process;

pub use cloud_hypervisor::{ch_vm_config, CloudHypervisorDriver};
pub use firecracker::{
    firecracker_config_requests, firecracker_restore_requests, firecracker_snapshot_requests,
    FcRequest, FirecrackerDriver,
};
pub use kata::{kata_bundle, render_kata_config, KataDriver, KataSettings};
pub use process::{ProcessVmm, ReapRecord, Tail};

use super::config::{MicroVmConfig, VmmFamily};
use super::error::MicroVmError;
use super::jail::SnapshotFiles;
use super::link::Connector;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

/// Everything a driver needs to start one guest.
pub struct LaunchRequest<'a> {
    /// The Computer id (names the jail and the processes).
    pub computer_id: &'a str,
    /// Backend configuration.
    pub cfg: &'a MicroVmConfig,
    /// The per-Computer state directory (exists, mode 0700).
    pub state_dir: &'a Path,
    /// The guest's boot configuration block (carries the session key).
    pub guest_cfg_block: Vec<u8>,
}

/// Everything a driver needs to restore one guest from a snapshot instead of booting it.
pub struct RestoreRequest<'a> {
    /// The Computer id (names the jail and the processes).
    pub computer_id: &'a str,
    /// Backend configuration.
    pub cfg: &'a MicroVmConfig,
    /// The per-Computer state directory (exists, mode 0700).
    pub state_dir: &'a Path,
    /// The template's snapshot files.
    pub files: &'a SnapshotFiles,
    /// The configuration drive the snapshot names, with **no key** in it: the restored guest does
    /// not read it again, so the old key must not be on it either.
    pub keyless_block: Vec<u8>,
}

/// Where a snapshot is written: the same two files as the VMM names them and as the host finds them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SnapshotTarget {
    /// VMM state, VMM's view.
    pub state_vmm: String,
    /// Memory, VMM's view.
    pub mem_vmm: String,
    /// VMM state, host's view.
    pub state_host: PathBuf,
    /// Memory, host's view.
    pub mem_host: PathBuf,
}

/// What the VMM was actually configured with and how it is contained. Facts about the running
/// instance, read back where the VMM allows it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VmmFacts {
    /// Which VMM.
    pub vmm: &'static str,
    /// Contained by the jailer (chroot, uid drop, cgroups).
    pub jailed: bool,
    /// The VMM's seccomp filter is on.
    pub seccomp: bool,
    /// The VMM joined a dedicated network namespace.
    pub netns: bool,
    /// cgroup limits applied to the VMM.
    pub cgroup: bool,
    /// The VMM runs in its own PID namespace.
    pub pid_ns: bool,
    /// Network devices attached to the guest (read back from the VMM).
    pub nics: usize,
    /// Every block device is read-only (read back from the VMM).
    pub drives_read_only: bool,
    /// Host directories shared into the guest (always none).
    pub host_mounts: usize,
}

/// A started guest.
pub trait Vmm: Send {
    /// How to reach the guest agent.
    fn connector(&self) -> Arc<dyn Connector>;
    /// The VMM process (or runtime) is alive.
    fn is_running(&mut self) -> bool;
    /// The guest has stopped (powered off or crashed) even if the VMM process lingers.
    fn guest_stopped(&mut self) -> bool {
        !self.is_running()
    }
    /// Asks the VMM to stop through its own API. Best effort; the guest was already asked to power off.
    fn request_stop(&mut self);
    /// Waits up to `timeout` for the VMM to exit; true when it has.
    fn wait_exit(&mut self, timeout: Duration) -> bool;
    /// Kills everything of this VM and reaps it. Idempotent.
    fn kill(&mut self);
    /// A closure that kills everything of this VM without needing the handle.
    fn kill_switch(&self) -> Arc<dyn Fn() + Send + Sync>;
    /// Process ids to report.
    fn pids(&self) -> Vec<u32>;
    /// Removes every file, directory and cgroup of this VM. Idempotent; kills first if needed.
    fn cleanup(&mut self);
    /// What is configured and enforced.
    fn facts(&self) -> VmmFacts;
    /// The last output of the VMM (diagnostics; bounded).
    fn output_tail(&self) -> String;
    /// What a later gateway needs to find and kill this VM if this one dies without cleaning up.
    fn reap_record(&self) -> Option<ReapRecord> {
        None
    }
    /// Where this VM would write a snapshot, if its VMM can make one.
    fn snapshot_target(&self) -> Option<SnapshotTarget> {
        None
    }
    /// Pauses the guest and writes a full snapshot to `target`. The guest stays paused.
    fn snapshot(&mut self, _target: &SnapshotTarget) -> Result<(), MicroVmError> {
        Err(MicroVmError::Config(
            "this VMM cannot take snapshots".to_string(),
        ))
    }
}

/// Starts guests.
pub trait VmmDriver: Send + Sync + 'static {
    /// Short name for logs.
    fn name(&self) -> &'static str;
    /// Kernel command line family.
    fn family(&self) -> VmmFamily;
    /// Starts a guest and returns once the VMM reports it running. The guest agent may not be
    /// answering yet; the backend waits for it.
    fn launch(&self, req: &LaunchRequest<'_>) -> Result<Box<dyn Vmm>, MicroVmError>;
    /// What a snapshot taken through this driver depends on besides the guest: the VMM binary. A
    /// snapshot is only restored by the driver that reports the same identity.
    fn snapshot_identity(&self) -> String {
        self.name().to_string()
    }
    /// True when this driver can snapshot a guest and restore one ([`VmmDriver::restore`]).
    fn can_snapshot(&self) -> bool {
        false
    }
    /// Starts a guest from a snapshot and resumes it. The guest's agent is parked and answers only
    /// the re-key exchange until the backend completes it.
    fn restore(&self, _req: &RestoreRequest<'_>) -> Result<Box<dyn Vmm>, MicroVmError> {
        Err(MicroVmError::Config(
            "this VMM cannot restore snapshots".to_string(),
        ))
    }
}
