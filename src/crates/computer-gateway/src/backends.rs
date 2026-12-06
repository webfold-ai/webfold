//! Choosing and building the isolation backend: `process` (Xvfb under Landlock, seccomp and
//! cgroups), `container` (an OCI runtime, `computer-oci`) or `microvm` (Firecracker or Cloud
//! Hypervisor, `computer-microvm`). The gateway code does not know which one it has; the status
//! endpoint says (`isolation.tier`, `isolation.shared_kernel`).

use crate::config::GatewayConfig;
use computer_microvm::host::{
    CloudHypervisorDriver, FirecrackerDriver, GuestImage, JailConfig, JailMode, MicroVmBackend,
    MicroVmConfig, Timeouts, VmmDriver,
};
use computer_microvm::proto::Caps;
use computer_oci::{
    BundleRootfs, HostClosure, OciBackend, OciConfig, RootfsSource, RuntimeKind, ScratchKind,
};
use computer_session::{
    CgroupLimits, CgroupPolicy, ComputerBackend, EnforceMode, KernelProbe, LocalConfig,
    LocalXvfbBackend, SeccompPolicy, SeccompProfile,
};
use serde::Deserialize;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

/// Which isolation tier Computers get.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BackendKind {
    /// Processes on the gateway's host under Landlock, seccomp and cgroups (shared kernel).
    #[default]
    Process,
    /// One OCI container per Computer (shared kernel, own namespaces, cgroup limits, own seccomp).
    Container,
    /// One micro-VM per Computer (own kernel).
    Microvm,
}

/// Process-tier hardening knobs (the container and micro-VM tiers carry their own).
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct HardeningSection {
    /// `off`, `best_effort` or `required` (`required` refuses to create a Computer the host cannot
    /// filter: HTTP 503 `hardening_unavailable`).
    pub seccomp: String,
    /// `desktop` or `strict`.
    pub seccomp_profile: String,
    /// `off`, `best_effort` or `required`.
    pub cgroup: String,
    /// A delegated, process-free cgroup v2 directory to place Computers under.
    pub cgroup_root: Option<PathBuf>,
    /// Memory ceiling per Computer in MiB (absent: 4096; 0: none).
    pub cgroup_memory_mb: Option<u64>,
    /// `pids.max` per Computer (absent: 2048; 0: none).
    pub cgroup_pids: Option<u64>,
    /// CPU per Computer as a percentage of one core (absent or 0: none).
    pub cgroup_cpu_percent: Option<u32>,
}

impl Default for HardeningSection {
    fn default() -> Self {
        Self {
            seccomp: "best_effort".into(),
            seccomp_profile: "desktop".into(),
            cgroup: "best_effort".into(),
            cgroup_root: None,
            cgroup_memory_mb: None,
            cgroup_pids: None,
            cgroup_cpu_percent: None,
        }
    }
}

fn mode(s: &str) -> EnforceMode {
    match s {
        "off" => EnforceMode::Off,
        "required" => EnforceMode::Required,
        _ => EnforceMode::BestEffort,
    }
}

impl HardeningSection {
    fn validate(&self) -> Result<(), String> {
        for (name, v) in [("seccomp", &self.seccomp), ("cgroup", &self.cgroup)] {
            if !matches!(v.as_str(), "off" | "best_effort" | "required") {
                return Err(format!(
                    "hardening.{name} must be off, best_effort or required"
                ));
            }
        }
        if !matches!(self.seccomp_profile.as_str(), "desktop" | "strict") {
            return Err("hardening.seccomp_profile must be desktop or strict".into());
        }
        if self.cgroup_root.as_ref().is_some_and(|p| !p.is_absolute()) {
            return Err("hardening.cgroup_root must be an absolute path".into());
        }
        Ok(())
    }

    /// The seccomp policy for a Computer.
    pub fn seccomp_policy(&self) -> SeccompPolicy {
        SeccompPolicy {
            mode: mode(&self.seccomp),
            profile: if self.seccomp_profile == "strict" {
                SeccompProfile::Strict
            } else {
                SeccompProfile::Desktop
            },
        }
    }

    /// The cgroup policy for a Computer.
    pub fn cgroup_policy(&self) -> CgroupPolicy {
        let d = CgroupLimits::default();
        let pick = |v: Option<u64>, default: Option<u64>, unit: u64| match v {
            None => default,
            Some(0) => None,
            Some(n) => Some(n * unit),
        };
        CgroupPolicy {
            mode: mode(&self.cgroup),
            limits: CgroupLimits {
                memory_max_bytes: pick(self.cgroup_memory_mb, d.memory_max_bytes, 1 << 20),
                pids_max: pick(self.cgroup_pids, d.pids_max, 1),
                cpu_percent: self.cgroup_cpu_percent.filter(|c| *c > 0),
            },
        }
    }
}

// ---- container ----------------------------------------------------------------------------------

/// The `container` section.
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ContainerSection {
    /// Runtime state, rootfs cache and per-Computer directories (`0700`, one gateway per directory).
    pub base_dir: PathBuf,
    /// The OCI runtime binary (default `/usr/bin/runc`).
    #[serde(default)]
    pub runtime: Option<PathBuf>,
    /// `runc`, `crun` or `youki` (default `runc`).
    #[serde(default)]
    pub runtime_kind: Option<String>,
    /// The root filesystem.
    pub rootfs: RootfsSection,
    /// Where built root filesystems are cached (default `<base_dir>/rootfs`).
    #[serde(default)]
    pub rootfs_cache: Option<PathBuf>,
    /// `computer-init` inside the rootfs (default `/usr/libexec/computer-init`).
    #[serde(default)]
    pub init_path: Option<PathBuf>,
    /// `Xvfb` inside the rootfs (default `/usr/bin/Xvfb`).
    #[serde(default)]
    pub xvfb_path: Option<PathBuf>,
    /// Memory ceiling per container in MiB (default 1024).
    #[serde(default)]
    pub memory_mb: Option<u64>,
    /// `pids.max` (default 256).
    #[serde(default)]
    pub pids: Option<u64>,
    /// CPU in thousandths of a core (default 2000).
    #[serde(default)]
    pub cpu_millis: Option<u32>,
    /// Size of each tmpfs in MiB (default 64).
    #[serde(default)]
    pub tmpfs_mb: Option<u64>,
    /// `tmpfs` (default; memory-backed, capped) or `host_dir` (development only).
    #[serde(default)]
    pub scratch: Option<String>,
    /// Launcher every exec'd workload starts through (first element absolute, inside the rootfs).
    #[serde(default)]
    pub exec_wrapper: Vec<String>,
    /// Refuse to create a Computer the host cannot limit (default true; leave it).
    #[serde(default = "yes")]
    pub require_cgroup_limits: bool,
    /// Allow writable+executable mappings in the container's seccomp profile.
    #[serde(default)]
    pub allow_wx: bool,
    /// Allow `memfd_create` and `execveat(AT_EMPTY_PATH)`.
    #[serde(default)]
    pub allow_memfd: bool,
    /// How long the desktop may take to come up (default 20 s).
    #[serde(default)]
    pub start_timeout_secs: Option<u64>,
}

fn yes() -> bool {
    true
}

/// Where the container's root filesystem comes from.
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "snake_case")]
pub enum RootfsSection {
    /// An already-unpacked, digest-verified image directory (production).
    Bundle {
        /// The directory (owned by the gateway user).
        path: PathBuf,
        /// The content identity the puller verified.
        digest: String,
    },
    /// Built from host binaries and their library closure (development and tests: it runs `ldd`).
    HostClosure {
        /// Binaries to copy with their libraries.
        #[serde(default)]
        binaries: Vec<CopyPair>,
        /// Files to copy.
        #[serde(default)]
        files: Vec<CopyPair>,
        /// Trees to copy.
        #[serde(default)]
        trees: Vec<CopyPair>,
    },
}

/// A host path and where it goes in the rootfs.
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CopyPair {
    /// On the host.
    pub host: PathBuf,
    /// Inside the rootfs.
    pub dest: PathBuf,
}

// ---- micro-VM -----------------------------------------------------------------------------------

/// The `microvm` section.
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MicrovmSection {
    /// Per-Computer directories (`0700`).
    pub base_dir: PathBuf,
    /// `firecracker` or `cloud_hypervisor`.
    pub vmm: String,
    /// The VMM binary (for a jailer setup: the `exec_file` of the jailer section is used).
    pub vmm_binary: PathBuf,
    /// Guest kernel.
    pub kernel: PathBuf,
    /// Guest root filesystem image (attached read-only).
    pub rootfs: PathBuf,
    /// Optional initrd.
    #[serde(default)]
    pub initrd: Option<PathBuf>,
    /// `unjailed` (development; status says so) or `{"jailer": {...}}`.
    #[serde(default)]
    pub jail: JailSection,
    /// Virtual CPUs (default 2).
    #[serde(default)]
    pub vcpus: Option<u8>,
    /// Guest memory in MiB (default 2048).
    #[serde(default)]
    pub mem_mib: Option<u32>,
    /// Capabilities the guest must report, by name (`display`, `input`, `exec`, `shutdown`,
    /// `no_network`, `workload_unprivileged`). Default: all of them.
    #[serde(default)]
    pub required_caps: Option<Vec<String>>,
    /// Seconds the guest agent may take to answer after start (default from the backend).
    #[serde(default)]
    pub boot_timeout_secs: Option<u64>,
    /// Heartbeat period in milliseconds (default from the backend).
    #[serde(default)]
    pub heartbeat_ms: Option<u64>,
}

/// Containment of the VMM.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "snake_case")]
pub enum JailSection {
    /// A plain child of the gateway. Development only.
    #[default]
    Unjailed,
    /// Through the jailer (needs root).
    Jailer {
        /// The `jailer` binary.
        jailer: PathBuf,
        /// The `firecracker` binary it execs.
        exec_file: PathBuf,
        /// Chroot base.
        chroot_base: PathBuf,
        /// Unprivileged uid the VMM drops to.
        uid: u32,
        /// Unprivileged gid.
        gid: u32,
        /// A network namespace to join.
        #[serde(default)]
        netns: Option<PathBuf>,
    },
}

// ---- validation and construction ----------------------------------------------------------------

/// Checks the backend-related parts of the configuration.
pub fn validate(cfg: &GatewayConfig) -> Result<(), String> {
    cfg.hardening.validate()?;
    let abs = |what: &str, p: &PathBuf| {
        if p.is_absolute() {
            Ok(())
        } else {
            Err(format!("{what} must be an absolute path"))
        }
    };
    match cfg.backend {
        BackendKind::Process => {}
        BackendKind::Container => {
            let c = cfg
                .container
                .as_ref()
                .ok_or("backend \"container\" needs a \"container\" section")?;
            abs("container.base_dir", &c.base_dir)?;
            if let Some(k) = &c.runtime_kind {
                if !matches!(k.as_str(), "runc" | "crun" | "youki") {
                    return Err("container.runtime_kind must be runc, crun or youki".into());
                }
            }
            if let Some(s) = &c.scratch {
                if !matches!(s.as_str(), "tmpfs" | "host_dir") {
                    return Err("container.scratch must be tmpfs or host_dir".into());
                }
            }
            if !c.require_cgroup_limits {
                tracing::warn!("container.require_cgroup_limits is off: Computers may have no resource boundary");
            }
        }
        BackendKind::Microvm => {
            let m = cfg
                .microvm
                .as_ref()
                .ok_or("backend \"microvm\" needs a \"microvm\" section")?;
            abs("microvm.base_dir", &m.base_dir)?;
            abs("microvm.vmm_binary", &m.vmm_binary)?;
            if !matches!(m.vmm.as_str(), "firecracker" | "cloud_hypervisor") {
                return Err("microvm.vmm must be firecracker or cloud_hypervisor".into());
            }
            if let Some(caps) = &m.required_caps {
                for c in caps {
                    cap_bit(c)?;
                }
            }
        }
    }
    Ok(())
}

fn cap_bit(name: &str) -> Result<u32, String> {
    Ok(match name {
        "display" => Caps::DISPLAY,
        "input" => Caps::INPUT,
        "exec" => Caps::EXEC,
        "shutdown" => Caps::SHUTDOWN,
        "no_network" => Caps::NO_NETWORK,
        "workload_unprivileged" => Caps::WORKLOAD_UNPRIVILEGED,
        other => return Err(format!("unknown guest capability {other:?}")),
    })
}

/// Builds the configured backend, reaping what a previous gateway left behind.
pub fn build(cfg: &GatewayConfig) -> Result<Arc<dyn ComputerBackend>, String> {
    build_with_probe(cfg, None)
}

/// [`build`] with the process tier asking `probe` what the kernel can enforce instead of the real
/// kernel (tests script a host that lacks seccomp or Landlock; see `FixedProbe`).
pub fn build_with_probe(
    cfg: &GatewayConfig,
    probe: Option<Arc<dyn KernelProbe>>,
) -> Result<Arc<dyn ComputerBackend>, String> {
    match cfg.backend {
        BackendKind::Process => {
            let mut local = LocalConfig::new(cfg.session_dir.clone());
            local.xvfb = cfg.xvfb.clone();
            local.cgroup_host.root = cfg.hardening.cgroup_root.clone();
            if let Some(p) = probe {
                local.probe = p;
            }
            let b = LocalXvfbBackend::new(local).map_err(|e| e.to_string())?;
            let reaped = b.reap_stale();
            if reaped > 0 {
                tracing::warn!(reaped, "removed sessions left by a previous gateway");
            }
            Ok(Arc::new(b))
        }
        BackendKind::Container => {
            let c = cfg.container.as_ref().ok_or("no container section")?;
            let b =
                OciBackend::new(oci_config(c)?).map_err(|e| format!("container backend: {e}"))?;
            tracing::info!("container backend ready (one OCI container per Computer)");
            Ok(Arc::new(b))
        }
        BackendKind::Microvm => {
            let m = cfg.microvm.as_ref().ok_or("no microvm section")?;
            let (mc, driver) = microvm_config(m)?;
            let b = MicroVmBackend::new(mc, driver).map_err(|e| format!("microvm backend: {e}"))?;
            let reaped = b.reap_stale();
            if reaped > 0 {
                tracing::warn!(reaped, "removed micro-VMs left by a previous gateway");
            }
            Ok(Arc::new(b))
        }
    }
}

fn oci_config(c: &ContainerSection) -> Result<OciConfig, String> {
    let rootfs: Arc<dyn RootfsSource> = match &c.rootfs {
        RootfsSection::Bundle { path, digest } => {
            Arc::new(BundleRootfs::new(path.clone(), digest.clone()).map_err(|e| e.to_string())?)
        }
        RootfsSection::HostClosure {
            binaries,
            files,
            trees,
        } => {
            let mut h = HostClosure::new();
            for p in binaries {
                h = h.binary(&p.host, &p.dest);
            }
            for p in files {
                h = h.file(&p.host, &p.dest);
            }
            for p in trees {
                h = h.tree(&p.host, &p.dest);
            }
            Arc::new(h)
        }
    };
    let mut o = OciConfig::new(c.base_dir.clone(), rootfs);
    if let Some(r) = &c.runtime {
        o.runtime.binary = r.clone();
    }
    o.runtime.kind = match c.runtime_kind.as_deref() {
        Some("crun") => RuntimeKind::Crun,
        Some("youki") => RuntimeKind::Youki,
        _ => RuntimeKind::Runc,
    };
    o.rootfs_cache = c.rootfs_cache.clone();
    if let Some(p) = &c.init_path {
        o.init_path = p.clone();
    }
    if let Some(p) = &c.xvfb_path {
        o.xvfb_path = p.clone();
    }
    if let Some(m) = c.memory_mb {
        o.limits.memory_bytes = m << 20;
    }
    if let Some(p) = c.pids {
        o.limits.pids = p;
    }
    if let Some(m) = c.cpu_millis {
        o.limits.cpu_millis = m;
    }
    if let Some(t) = c.tmpfs_mb {
        o.limits.tmpfs_bytes = t << 20;
    }
    if c.scratch.as_deref() == Some("host_dir") {
        o.scratch = ScratchKind::HostDir;
    }
    o.exec_wrapper = c.exec_wrapper.clone();
    o.require_cgroup_limits = c.require_cgroup_limits;
    o.seccomp.allow_wx = c.allow_wx;
    o.seccomp.allow_memfd = c.allow_memfd;
    if let Some(s) = c.start_timeout_secs {
        o.start_timeout = Duration::from_secs(s);
    }
    Ok(o)
}

fn microvm_config(m: &MicrovmSection) -> Result<(MicroVmConfig, Arc<dyn VmmDriver>), String> {
    let mut image = GuestImage::new(m.kernel.clone(), m.rootfs.clone());
    image.initrd = m.initrd.clone();
    let jail = match &m.jail {
        JailSection::Unjailed => JailMode::Unjailed,
        JailSection::Jailer {
            jailer,
            exec_file,
            chroot_base,
            uid,
            gid,
            netns,
        } => {
            let mut j = JailConfig::new(
                jailer.clone(),
                exec_file.clone(),
                chroot_base.clone(),
                *uid,
                *gid,
            );
            j.netns = netns.clone();
            JailMode::Jailer(j)
        }
    };
    let mut c = MicroVmConfig::new(&m.base_dir, image, jail);
    if let Some(v) = m.vcpus {
        c.resources.vcpus = v;
    }
    if let Some(v) = m.mem_mib {
        c.resources.mem_mib = v;
    }
    if let Some(caps) = &m.required_caps {
        let mut bits = 0;
        for n in caps {
            bits |= cap_bit(n)?;
        }
        c.required_caps = bits;
    }
    let mut t: Timeouts = c.timeouts;
    if let Some(s) = m.boot_timeout_secs {
        t.boot = Duration::from_secs(s);
    }
    if let Some(ms) = m.heartbeat_ms {
        t.heartbeat = Duration::from_millis(ms);
    }
    c.timeouts = t;
    let driver: Arc<dyn VmmDriver> = if m.vmm == "cloud_hypervisor" {
        Arc::new(CloudHypervisorDriver::new(&m.vmm_binary))
    } else {
        Arc::new(FirecrackerDriver::new(&m.vmm_binary))
    };
    Ok((c, driver))
}

/// The stage-2 lifecycle, attached from the `stage2` config section. `main` and the integration fixture
/// both build the manager with [`stage2::build_manager`], so the live gateway and the tests build it
/// the same way.
pub mod stage2 {

    use crate::config::Stage2Section;
    use computer_session::{
        AdmissionConfig, AdmitPolicy, ComputerManager, IdRanges, ProcHostProbe, Stage2Config,
    };
    use std::collections::BTreeSet;
    use std::sync::Arc;

    /// The `Stage2Config` a config section describes.
    pub fn stage2_config(s: &Stage2Section) -> Result<Stage2Config, String> {
        let mut sc = Stage2Config::new(&s.journal_dir);
        let mut policy = AdmitPolicy {
            segments: s.segments.as_ref().map(|v| v.iter().cloned().collect()),
            image_classes: s
                .image_classes
                .as_ref()
                .map(|v| v.iter().cloned().collect()),
            require_dialkey: s.require_dialkey,
            dialkeys: None,
        };
        if let Some(fps) = &s.dialkey_fingerprints {
            let set: BTreeSet<String> = fps.iter().map(|f| f.to_ascii_lowercase()).collect();
            if set
                .iter()
                .any(|f| f.len() != 64 || !f.bytes().all(|b| b.is_ascii_hexdigit()))
            {
                return Err("stage2.dialkey_fingerprints must be 64-hex sha256 values".into());
            }
            policy.dialkeys = Some(set);
        }
        sc.policy = policy;
        sc.policy.validate().map_err(|e| format!("stage2: {e}"))?;
        if let Some(u) = &s.subid_user {
            sc.idranges = Some(Arc::new(
                IdRanges::from_host(u).map_err(|e| format!("stage2.subid_user: {e}"))?,
            ));
        }
        if let Some(n) = s.max_closed_records {
            sc.bounds.max_closed_records = n;
        }
        Ok(sc)
    }

    /// Attaches stage 2 (journal, startup adoption, placement policy, reaper, bounds), host
    /// admission and the exit watch as the section asks. Logs what startup adopted and which exit
    /// mechanism is in force.
    pub fn apply(manager: ComputerManager, s: &Stage2Section) -> Result<ComputerManager, String> {
        let mut m = manager
            .with_stage2(stage2_config(s)?)
            .map_err(|e| format!("stage2: {e}"))?;
        if s.admission {
            m = m.with_admission(
                AdmissionConfig::default(),
                Arc::new(ProcHostProbe::with_state_dir(&s.journal_dir)),
            );
        }
        if s.crashwatch {
            m = m.with_crashwatch_netlink();
        }
        if let Some(r) = m.startup_report() {
            tracing::info!(
                adopted = r.adopted.len(),
                unverified = r.unverified.len(),
                quarantined = r.quarantined.len(),
                torn = r.torn.len(),
                "stage 2: journal adopted"
            );
            for (id, why) in &r.quarantined {
                tracing::warn!(computer = %id, reason = %why, "stage 2: session quarantined at startup");
            }
            for id in &r.torn {
                tracing::error!(computer = %id, "stage 2: torn journal record moved aside, not adopted");
            }
        }
        tracing::info!(mode = m.crashwatch_mode().as_str(), "stage 2: exit watch");
        Ok(m)
    }

    /// Builds the gateway's `ComputerManager` from its configuration: limits, durable audit, the
    /// stage-2 lifecycle, the warm pool, in that order (adoption needs the audit factory, and a pooled
    /// claim is journaled like any other create). `main` and the integration fixture both call this,
    /// so a test that turns red when stage 2 is dropped here is a test of the live gateway.
    pub fn build_manager(
        cfg: &crate::GatewayConfig,
        backend: Arc<dyn computer_session::ComputerBackend>,
        audit: Option<&Arc<crate::audit::GatewayAudit>>,
    ) -> Result<ComputerManager, String> {
        let mut manager = ComputerManager::new(
            backend,
            computer_session::ManagerLimits {
                max_total: cfg.max_computers,
                max_per_tenant: cfg.max_computers_per_tenant,
            },
        );
        if let Some(ga) = audit {
            manager = manager.with_audit(ga.factory());
        }
        if let Some(s) = &cfg.stage2 {
            manager = apply(manager, s)?;
        }
        if let Some(w) = &cfg.warm_pool {
            let class = crate::app::default_spec(cfg).map_err(|e| e.to_string())?;
            manager = manager
                .with_pool(
                    computer_session::PoolConfig::new(std::time::Duration::from_secs(
                        w.max_idle_secs,
                    ))
                    .class(class, w.size),
                )
                .map_err(|e| e.to_string())?;
            tracing::info!(
                size = w.size,
                max_idle_secs = w.max_idle_secs,
                "warm pool enabled"
            );
        }
        Ok(manager)
    }
}
