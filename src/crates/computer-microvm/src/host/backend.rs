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
use super::jail::SnapshotFiles;
use super::link::{GuestControl, GuestLink, Health, Heartbeat};
use super::vmm::{LaunchRequest, RestoreRequest, Vmm, VmmDriver};
use crate::guest::config::{GuestConfig, CONFIG_VERSION};
use crate::guest::ExitMode;
use crate::proto::{ExecRequest, Role, WireLimits, KEY_LEN};
use computer_display::x11::DisplayAddr;
use computer_display::{FrameSource, InputSink};
use computer_session::{
    BackendError, ComputerBackend, ComputerId, ComputerSpec, HardeningReport, Instance,
    LandlockStatus, Terminator, WorkloadId, WorkloadSpec, WorkloadStatus, MAX_WORKLOADS,
};
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::fs;
use std::io::Write;
use std::os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt, PermissionsExt};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// A parked guest's snapshot, kept on disk, from which Computers are restored.
#[derive(Debug)]
struct Template {
    files: SnapshotFiles,
    /// The key the parked guest holds. It authenticates exactly one thing: the re-key of a restore.
    old_key: [u8; KEY_LEN],
}

/// What `meta.json` of a template holds.
#[derive(serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct TemplateMeta {
    class: String,
    identity: String,
    key: String,
}

/// The micro-VM backend.
pub struct MicroVmBackend {
    cfg: MicroVmConfig,
    driver: Arc<dyn VmmDriver>,
    templates: Mutex<HashMap<String, Arc<Template>>>,
    /// One template is built at a time.
    building: Mutex<()>,
}

/// How a guest is brought up.
enum Origin<'a> {
    /// Boot a kernel.
    Boot,
    /// Restore a snapshot.
    Restore(&'a Template),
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
        if let Some(d) = &cfg.snapshot_dir {
            if !driver.can_snapshot() {
                return Err(BackendError::Invalid(format!(
                    "snapshot_dir is set but the {} driver cannot snapshot",
                    driver.name()
                )));
            }
            fs::DirBuilder::new()
                .recursive(true)
                .mode(0o700)
                .create(d)
                .map_err(|e| BackendError::Failed(format!("cannot create {}: {e}", d.display())))?;
        }
        Ok(Self {
            cfg,
            driver,
            templates: Mutex::new(HashMap::new()),
            building: Mutex::new(()),
        })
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

    /// Pooling is offered only through snapshot restore: a pool member is a restored, re-keyed
    /// guest, never a booted one left idle.
    fn supports_pool(&self) -> bool {
        self.cfg.snapshot_dir.is_some() && self.driver.can_snapshot()
    }

    fn create(
        &self,
        id: &ComputerId,
        spec: &ComputerSpec,
    ) -> Result<Box<dyn Instance>, BackendError> {
        spec.validate()?;
        // A template that already exists is the fast path; building one is not something a tenant's
        // request should pay for, so without one this boots as it always did.
        if let Some(t) = self.template_if_ready(spec) {
            match self.restore_instance(id, spec, &t) {
                Ok(inst) => return Ok(Box::new(inst)),
                Err(e) => {
                    tracing::warn!(
                        target: "computer_microvm",
                        error = %e,
                        "restoring from the snapshot failed; booting instead"
                    );
                }
            }
        }
        self.bring_up(id, spec, Origin::Boot)
            .map(|i| Box::new(i) as Box<dyn Instance>)
            .map_err(BackendError::from)
    }

    fn create_pooled(
        &self,
        id: &ComputerId,
        spec: &ComputerSpec,
    ) -> Result<Box<dyn Instance>, BackendError> {
        spec.validate()?;
        if !self.supports_pool() {
            return Err(BackendError::Invalid(
                "micro-VM pooling needs snapshot restore (snapshot_dir and a driver that snapshots)"
                    .into(),
            ));
        }
        // Building the template takes one boot, once per class, and the booted guest is destroyed
        // as soon as its snapshot exists. Members are always restored, never booted.
        let t = self.ensure_template(spec).map_err(BackendError::from)?;
        self.restore_instance(id, spec, &t)
            .map(|i| Box::new(i) as Box<dyn Instance>)
            .map_err(BackendError::from)
    }
}

impl MicroVmBackend {
    /// Makes the state directory and brings the guest up; removes the directory on failure.
    fn bring_up(
        &self,
        id: &ComputerId,
        spec: &ComputerSpec,
        origin: Origin<'_>,
    ) -> Result<MicroVmInstance, MicroVmError> {
        let state_dir = self.cfg.base_dir.join(id.as_str());
        fs::DirBuilder::new()
            .mode(0o700)
            .create(&state_dir)
            .map_err(|e| {
                MicroVmError::Stage(format!("cannot create {}: {e}", state_dir.display()))
            })?;
        match self.start(id, spec, &state_dir, origin) {
            Ok(inst) => Ok(inst),
            Err(e) => {
                let _ = fs::remove_dir_all(&state_dir);
                Err(e)
            }
        }
    }

    /// Restores from `t`. If the VMM could not load the snapshot (a file is gone, the VMM does not
    /// accept it any more) the template is forgotten and deleted, so the next pooled request builds
    /// a fresh one instead of failing forever. A failed re-key is not that: it says something is
    /// wrong with the guest, not with the files, and is reported as it is.
    fn restore_instance(
        &self,
        id: &ComputerId,
        spec: &ComputerSpec,
        t: &Arc<Template>,
    ) -> Result<MicroVmInstance, MicroVmError> {
        let r = self.bring_up(id, spec, Origin::Restore(t));
        if matches!(
            &r,
            Err(MicroVmError::Api { .. }
                | MicroVmError::ApiTransport(_)
                | MicroVmError::VmmExited(_)
                | MicroVmError::Spawn(_)
                | MicroVmError::Stage(_))
        ) {
            let class = self.class_of(spec);
            self.templates
                .lock()
                .unwrap_or_else(|p| p.into_inner())
                .remove(&class);
            if let Some(d) = self.class_dir(&class) {
                let _ = fs::remove_dir_all(d);
            }
        }
        r
    }

    fn guest_config(&self, spec: &ComputerSpec, key: &[u8; KEY_LEN]) -> GuestConfig {
        GuestConfig {
            v: CONFIG_VERSION,
            key: crate::proto::to_hex(key),
            width: spec.width,
            height: spec.height,
            port: self.cfg.agent_port,
            uid: self.cfg.guest_user.0,
            gid: self.cfg.guest_user.1,
            network: self.cfg.has_network(),
            scratch_noexec: self.cfg.scratch_noexec,
            exit: match self.driver.family() {
                super::config::VmmFamily::Firecracker => ExitMode::Reset,
                super::config::VmmFamily::Pci => ExitMode::Poweroff,
            },
        }
    }

    fn start(
        &self,
        id: &ComputerId,
        spec: &ComputerSpec,
        state_dir: &std::path::Path,
        origin: Origin<'_>,
    ) -> Result<MicroVmInstance, MicroVmError> {
        let cfg = &self.cfg;
        let mut key = [0u8; KEY_LEN];
        getrandom::fill(&mut key).map_err(|_| MicroVmError::Config("no randomness".into()))?;
        let mut required = cfg.required_caps;
        if cfg.has_network() || !cfg.require_no_network_report {
            required &= !crate::proto::Caps::NO_NETWORK;
        }
        let new_link = |vmm: &dyn Vmm, key: [u8; KEY_LEN]| {
            GuestLink::new(
                vmm.connector(),
                key,
                cfg.agent_port,
                required,
                cfg.timeouts.guest_io,
                cfg.timeouts.guest_io,
            )
        };
        let deadline = Instant::now() + cfg.timeouts.boot;
        let (mut vmm, link) = match origin {
            Origin::Boot => {
                let block = self
                    .guest_config(spec, &key)
                    .to_block()
                    .map_err(|e| MicroVmError::Config(e.to_string()))?;
                let vmm = self.driver.launch(&LaunchRequest {
                    computer_id: id.as_str(),
                    cfg,
                    state_dir,
                    guest_cfg_block: block,
                })?;
                // From here `vmm`'s Drop kills and cleans up on every error path.
                write_record(state_dir, &*vmm)?;
                let link = new_link(&*vmm, key);
                (vmm, link)
            }
            Origin::Restore(t) => {
                // The restored guest never reads its configuration drive again; what is staged for
                // it has no key in it.
                let keyless = self
                    .guest_config(spec, &[0u8; KEY_LEN])
                    .to_block()
                    .map_err(|e| MicroVmError::Config(e.to_string()))?;
                let mut vmm = self.driver.restore(&RestoreRequest {
                    computer_id: id.as_str(),
                    cfg,
                    state_dir,
                    files: &t.files,
                    keyless_block: keyless,
                })?;
                write_record(state_dir, &*vmm)?;
                // The guest answers one thing: the re-key, under the key it was parked with.
                let old = new_link(&*vmm, t.old_key);
                let rekeyed = {
                    let vmm_ref = &mut vmm;
                    old.wait_ready(Role::Restore, deadline, &mut || {
                        if vmm_ref.is_running() {
                            Ok(())
                        } else {
                            Err(MicroVmError::VmmExited(format!(
                                "before the restored guest answered: {}",
                                vmm_ref.output_tail().trim()
                            )))
                        }
                    })
                    .and_then(|session| old.complete_rekey(session, key).map_err(Into::into))
                };
                match rekeyed {
                    Ok(link) => (vmm, link),
                    Err(e) => {
                        vmm.cleanup();
                        return Err(e);
                    }
                }
            }
        };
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
            keep_state_dir: false,
            max_missed: cfg.timeouts.max_missed_heartbeats,
            grace: cfg.timeouts.shutdown_grace,
            workloads_seen: Vec::new(),
            count: 0,
            destroyed: Arc::new(AtomicBool::new(false)),
        })
    }

    // ---- snapshot templates ------------------------------------------------------------------

    /// Everything that makes one snapshot unusable for another guest: screen size, resources, the
    /// image files (path, size, modification time), the VMM binary, the agent port and user.
    fn class_of(&self, spec: &ComputerSpec) -> String {
        let c = &self.cfg;
        let stamp = |p: &std::path::Path| {
            let m = fs::metadata(p).ok();
            format!(
                "{}:{}:{:?}",
                p.display(),
                m.as_ref().map_or(0, fs::Metadata::len),
                m.and_then(|m| m.modified().ok())
            )
        };
        let mut h = Sha256::new();
        h.update(
            format!(
                "{}x{}|{:?}|{}|{}|{:?}|{}|{}|{:?}|{}",
                spec.width,
                spec.height,
                c.resources,
                stamp(&c.image.kernel),
                stamp(&c.image.rootfs),
                c.image.initrd.as_deref().map(stamp),
                c.agent_port,
                c.scratch_noexec,
                c.guest_user,
                self.driver.snapshot_identity(),
            )
            .as_bytes(),
        );
        let d = h.finalize();
        format!(
            "{}x{}-{}",
            spec.width,
            spec.height,
            crate::proto::to_hex(&d[..8])
        )
    }

    fn class_dir(&self, class: &str) -> Option<PathBuf> {
        self.cfg.snapshot_dir.as_ref().map(|d| d.join(class))
    }

    /// The template for this spec's class if one exists (in memory or on disk), without building.
    fn template_if_ready(&self, spec: &ComputerSpec) -> Option<Arc<Template>> {
        self.cfg.snapshot_dir.as_ref()?;
        let class = self.class_of(spec);
        if let Some(t) = self
            .templates
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .get(&class)
        {
            return Some(t.clone());
        }
        let t = Arc::new(self.load_template(&class)?);
        self.templates
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .insert(class, t.clone());
        Some(t)
    }

    fn load_template(&self, class: &str) -> Option<Template> {
        let dir = self.class_dir(class)?;
        let meta: TemplateMeta =
            serde_json::from_slice(&fs::read(dir.join("meta.json")).ok()?).ok()?;
        if meta.class != class || meta.identity != self.driver.snapshot_identity() {
            return None;
        }
        let old_key = crate::proto::from_hex::<KEY_LEN>(&meta.key)?;
        let files = SnapshotFiles {
            state: dir.join(super::jail::SNAP_STATE),
            mem: dir.join(super::jail::SNAP_MEM),
            template_state_dir: dir.join("tplvm"),
        };
        for f in [&files.state, &files.mem] {
            if !fs::metadata(f).ok()?.is_file() {
                return None;
            }
        }
        if matches!(self.cfg.jail, JailMode::Unjailed)
            && !fs::metadata(files.template_state_dir.join("cfg.img"))
                .ok()?
                .is_file()
        {
            return None;
        }
        Some(Template { files, old_key })
    }

    /// Builds the class's template if there is none: boots one guest, parks it, snapshots it and
    /// destroys it. The snapshot is the only thing that stays.
    pub fn prepare_template(&self, spec: &ComputerSpec) -> Result<(), BackendError> {
        spec.validate()?;
        if self.cfg.snapshot_dir.is_none() {
            return Err(BackendError::Invalid(
                "snapshot_dir is not configured".into(),
            ));
        }
        self.ensure_template(spec)
            .map(|_| ())
            .map_err(BackendError::from)
    }

    fn ensure_template(&self, spec: &ComputerSpec) -> Result<Arc<Template>, MicroVmError> {
        if let Some(t) = self.template_if_ready(spec) {
            return Ok(t);
        }
        let _one_at_a_time = self.building.lock().unwrap_or_else(|p| p.into_inner());
        if let Some(t) = self.template_if_ready(spec) {
            return Ok(t);
        }
        let class = self.class_of(spec);
        let dir = self
            .class_dir(&class)
            .ok_or_else(|| MicroVmError::Config("snapshot_dir is not configured".into()))?;
        let _ = fs::remove_dir_all(&dir);
        fs::DirBuilder::new()
            .mode(0o700)
            .create(&dir)
            .map_err(|e| MicroVmError::Stage(format!("{}: {e}", dir.display())))?;
        match self.build_template(spec, &class, &dir) {
            Ok(t) => {
                let t = Arc::new(t);
                self.templates
                    .lock()
                    .unwrap_or_else(|p| p.into_inner())
                    .insert(class, t.clone());
                Ok(t)
            }
            Err(e) => {
                let _ = fs::remove_dir_all(&dir);
                Err(e)
            }
        }
    }

    fn build_template(
        &self,
        spec: &ComputerSpec,
        class: &str,
        dir: &std::path::Path,
    ) -> Result<Template, MicroVmError> {
        let unjailed = matches!(self.cfg.jail, JailMode::Unjailed);
        let id = ComputerId::random().map_err(|e| MicroVmError::Config(e.to_string()))?;
        // Unjailed, the snapshot records the configuration drive's path, so the template's state
        // directory has to be one that stays.
        let state_dir = if unjailed {
            dir.join("tplvm")
        } else {
            self.cfg.base_dir.join(id.as_str())
        };
        fs::DirBuilder::new()
            .mode(0o700)
            .create(&state_dir)
            .map_err(|e| MicroVmError::Stage(format!("{}: {e}", state_dir.display())))?;
        let mut inst = match self.start(&id, spec, &state_dir, Origin::Boot) {
            Ok(i) => i,
            Err(e) => {
                if !unjailed {
                    let _ = fs::remove_dir_all(&state_dir);
                }
                return Err(e);
            }
        };
        inst.keep_state_dir = unjailed;
        let result = self.snapshot_parked(&mut inst, spec, class, dir);
        inst.destroy();
        if unjailed {
            // Only the key-less configuration drive stays in the template's state directory.
            if let Ok(rd) = fs::read_dir(&state_dir) {
                for e in rd.flatten() {
                    if e.file_name() != "cfg.img" {
                        let p = e.path();
                        if p.is_dir() {
                            let _ = fs::remove_dir_all(&p);
                        } else {
                            let _ = fs::remove_file(&p);
                        }
                    }
                }
            }
        }
        result
    }

    fn snapshot_parked(
        &self,
        inst: &mut MicroVmInstance,
        spec: &ComputerSpec,
        class: &str,
        dir: &std::path::Path,
    ) -> Result<Template, MicroVmError> {
        let old_key = inst.link.key();
        // The heartbeat would reconnect under the key that is about to stop being served.
        if let Some(mut hb) = inst.heartbeat.take() {
            hb.stop();
        }
        inst.control.park()?;
        inst.control.close();
        let vmm = inst
            .vmm
            .as_mut()
            .ok_or_else(|| MicroVmError::Config("no VMM".into()))?;
        let target = vmm
            .snapshot_target()
            .ok_or_else(|| MicroVmError::Config("this VMM cannot take snapshots".into()))?;
        vmm.snapshot(&target)?;
        let files = SnapshotFiles {
            state: dir.join(super::jail::SNAP_STATE),
            mem: dir.join(super::jail::SNAP_MEM),
            template_state_dir: dir.join("tplvm"),
        };
        for (from, to) in [
            (&target.state_host, &files.state),
            (&target.mem_host, &files.mem),
        ] {
            move_file(from, to)?;
            let uid_gid = match &self.cfg.jail {
                JailMode::Jailer(j) => Some((j.uid, j.gid)),
                JailMode::Unjailed => None,
            };
            fs::set_permissions(to, std::fs::Permissions::from_mode(0o400))
                .map_err(|e| MicroVmError::Stage(format!("chmod {}: {e}", to.display())))?;
            if let Some((uid, gid)) = uid_gid {
                rustix::fs::chown(
                    to,
                    Some(rustix::fs::Uid::from_raw(uid)),
                    Some(rustix::fs::Gid::from_raw(gid)),
                )
                .map_err(|e| MicroVmError::Stage(format!("chown {}: {e}", to.display())))?;
            }
        }
        if matches!(self.cfg.jail, JailMode::Unjailed) {
            // The drive the snapshot names stays, with the key taken out of it.
            let keyless = self
                .guest_config(spec, &[0u8; KEY_LEN])
                .to_block()
                .map_err(|e| MicroVmError::Config(e.to_string()))?;
            let cfg_img = files.template_state_dir.join("cfg.img");
            let _ = fs::remove_file(&cfg_img);
            let mut f = fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .mode(0o400)
                .open(&cfg_img)
                .map_err(|e| MicroVmError::Stage(format!("{}: {e}", cfg_img.display())))?;
            f.write_all(&keyless)
                .map_err(|e| MicroVmError::Stage(format!("{}: {e}", cfg_img.display())))?;
        }
        let meta = TemplateMeta {
            class: class.to_string(),
            identity: self.driver.snapshot_identity(),
            key: crate::proto::to_hex(&old_key),
        };
        let text = serde_json::to_vec(&meta).map_err(|e| MicroVmError::Stage(e.to_string()))?;
        let mp = dir.join("meta.json");
        let mut f = fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&mp)
            .map_err(|e| MicroVmError::Stage(format!("{}: {e}", mp.display())))?;
        f.write_all(&text)
            .and_then(|()| f.sync_all())
            .map_err(|e| MicroVmError::Stage(format!("{}: {e}", mp.display())))?;
        Ok(Template { files, old_key })
    }
}

/// Moves a file, copying across file systems.
fn move_file(from: &std::path::Path, to: &std::path::Path) -> Result<(), MicroVmError> {
    match fs::rename(from, to) {
        Ok(()) => Ok(()),
        Err(e) if e.raw_os_error() == Some(libc::EXDEV) => fs::copy(from, to)
            .and_then(|_| fs::remove_file(from))
            .map_err(|e| MicroVmError::Stage(format!("move {}: {e}", from.display()))),
        Err(e) => Err(MicroVmError::Stage(format!("move {}: {e}", from.display()))),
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
    /// Leave the state directory in place on destroy (a template's).
    keep_state_dir: bool,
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

    fn claim_check(&mut self) -> Result<(), BackendError> {
        if !self.is_alive() {
            return Err(be("the pooled guest is not alive"));
        }
        // Nothing but the agent reaches the guest's display, and the agent starts nothing by
        // itself: "no workload ever, display up" is what an untouched restored guest looks like.
        match self.control.status() {
            Ok(s) if s.display_up && s.workloads.is_empty() => Ok(()),
            Ok(_) => Err(be("the pooled guest has been used")),
            Err(e) => Err(be(e)),
        }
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
        if !self.keep_state_dir {
            let _ = fs::remove_dir_all(&self.state_dir);
        }
    }
}

impl Drop for MicroVmInstance {
    fn drop(&mut self) {
        self.destroy();
    }
}
