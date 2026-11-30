//! Configuration of the container backend.

use crate::egress::EgressConfig;
use crate::error::OciError;
use crate::host::{HostCaps, UserNsMode};
use crate::rootfs::RootfsSource;
use crate::runtime::RuntimeKind;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

/// uid and gid of the workload inside a rootful container.
pub const CONTAINER_UID: u32 = 65532;
/// Width of the host id range given to each Computer.
pub const ID_RANGE_WIDTH: u32 = 65536;

/// Per-Computer cgroup limits. They are a property of the container, enforced by the kernel for
/// every process in it, desktop and workloads alike.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ContainerLimits {
    /// Memory ceiling in bytes. Swap is capped to zero: the ceiling is real RAM.
    pub memory_bytes: u64,
    /// Processes and threads (the cgroup `pids.max`).
    pub pids: u64,
    /// CPU in thousandths of a core (2000 = two cores' worth of time per period).
    pub cpu_millis: u32,
    /// Relative block-I/O weight, 10 to 1000 (best effort: only where the host supports it).
    pub io_weight: u16,
    /// Size of each tmpfs (`/tmp`, `/dev/shm`, the xkb cache), in bytes. tmpfs memory is charged
    /// to the memory ceiling, so this is a cap inside it.
    pub tmpfs_bytes: u64,
}

impl Default for ContainerLimits {
    fn default() -> Self {
        Self {
            memory_bytes: 1 << 30,
            pids: 256,
            cpu_millis: 2000,
            io_weight: 100,
            tmpfs_bytes: 64 << 20,
        }
    }
}

impl ContainerLimits {
    /// Bounds-checks the limits.
    pub fn validate(&self) -> Result<(), OciError> {
        let bad = |m: &str| Err(OciError::Invalid(m.into()));
        if self.memory_bytes < (96 << 20) {
            return bad("memory limit below 96 MiB cannot hold a desktop");
        }
        if self.pids < 8 {
            return bad("pids limit below 8 cannot hold a desktop");
        }
        if !(100..=64_000).contains(&self.cpu_millis) {
            return bad("cpu_millis must be between 100 and 64000");
        }
        if !(10..=1000).contains(&self.io_weight) {
            return bad("io_weight must be between 10 and 1000");
        }
        if self.tmpfs_bytes < (4 << 20) || self.tmpfs_bytes > self.memory_bytes / 4 {
            return bad("tmpfs size must be 4 MiB up to a quarter of the memory limit");
        }
        Ok(())
    }
}

/// Where the workload's home and scratch space (`/scratch`, `$HOME`) lives.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ScratchKind {
    /// A size-capped tmpfs inside the container: memory-backed, counted against the memory limit,
    /// gone with the Computer, never on the host's disk. The default, and the only choice that
    /// bounds what a workload can write.
    #[default]
    Tmpfs,
    /// A directory in the Computer's session directory, bind-mounted read-write and `noexec`. The
    /// host can read and write it (tests and development use this), but nothing bounds how much
    /// the workload writes to the host disk beyond `RLIMIT_FSIZE` per file. Do not use it for
    /// untrusted workloads without a quota on the filesystem underneath.
    HostDir,
}

/// Seccomp relaxations. Both default to off; they exist because some real workloads (a JIT, a
/// browser) need them, and every use should be a recorded decision.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SeccompOptions {
    /// Allow writable+executable memory mappings.
    pub allow_wx: bool,
    /// Allow `memfd_create` and `execveat(AT_EMPTY_PATH)`, which together run code that was never
    /// on a `noexec` mount.
    pub allow_memfd: bool,
}

/// Which OCI runtime drives the bundle, and where its state lives.
#[derive(Clone, Debug)]
pub struct RuntimeConfig {
    /// Absolute path of the binary (`runc`, `crun` or `youki`).
    pub binary: PathBuf,
    /// Command-line family. The bundle is identical for all; only `exec`'s spelling can differ.
    pub kind: RuntimeKind,
    /// How long one runtime command may run before it is killed.
    pub command_timeout: Duration,
}

impl RuntimeConfig {
    /// `/usr/bin/runc`.
    pub fn runc() -> Self {
        Self {
            binary: PathBuf::from("/usr/bin/runc"),
            kind: RuntimeKind::Runc,
            command_timeout: Duration::from_secs(30),
        }
    }

    /// `/usr/bin/crun`: the same command line and bundle, written in C. On the machine this was
    /// measured on its `create` took about half as long as `runc`'s and its `delete --force` about
    /// a fifth (see `docs/desktop/computers/latency-create.md`).
    pub fn crun() -> Self {
        Self {
            binary: PathBuf::from("/usr/bin/crun"),
            kind: RuntimeKind::Crun,
            command_timeout: Duration::from_secs(30),
        }
    }
}

/// Everything the backend needs.
#[derive(Clone)]
pub struct OciConfig {
    /// Directory holding the runtime state, the rootfs cache and one subdirectory per Computer.
    /// Created 0700 and refused if others can enter it.
    pub base_dir: PathBuf,
    /// The OCI runtime.
    pub runtime: RuntimeConfig,
    /// The root filesystem.
    pub rootfs: Arc<dyn RootfsSource>,
    /// Where built root filesystems are cached (content-addressed). `None`: `base_dir/rootfs`.
    /// Point several gateways, or a test suite, at one directory to build the tree once.
    pub rootfs_cache: Option<PathBuf>,
    /// Absolute path, inside the rootfs, of the `computer-init` binary.
    pub init_path: PathBuf,
    /// Absolute path, inside the rootfs, of `Xvfb`.
    pub xvfb_path: PathBuf,
    /// Extra Xvfb arguments. The default uses the built-in fonts (so no font tree is needed) and
    /// turns the GLX extension off, which more than halves Xvfb's own start-up; remove
    /// `-extension GLX` to get indirect GL back.
    pub xvfb_args: Vec<String>,
    /// Per-Computer limits.
    pub limits: ContainerLimits,
    /// Egress policy and plumbing. Default: deny all, no interface but loopback.
    pub egress: EgressConfig,
    /// Seccomp relaxations.
    pub seccomp: SeccompOptions,
    /// Where `/scratch` lives.
    pub scratch: ScratchKind,
    /// A launcher every `exec`ed workload is started through: `wrapper... PROGRAM ARGS...`. The
    /// first element is an absolute path inside the rootfs. This is the hook for Landlock (or any
    /// other per-workload confinement) applied inside the container; see docs/desktop/computers/oci.md.
    /// Empty: workloads start directly.
    pub exec_wrapper: Vec<String>,
    /// Parent cgroup (relative to each controller's root) under which Computers get a leaf.
    pub cgroup_parent: String,
    /// First host uid of the first Computer's range (rootful mode).
    pub id_base: u32,
    /// How many Computers may hold a range at once (rootful mode).
    pub id_slots: u32,
    /// Refuse to create a Computer if the host cannot enforce memory, swap, pids and cpu limits.
    /// Leave on: turning it off means a Computer without a resource boundary.
    pub require_cgroup_limits: bool,
    /// How long the desktop may take to come up.
    pub start_timeout: Duration,
    /// Override of the detected host capabilities (tests; production leaves it `None`).
    pub host: Option<HostCaps>,
}

impl OciConfig {
    /// Defaults with `base_dir` and a rootfs; `init_path`/`xvfb_path` follow the layout
    /// `HostClosure` documents (`/usr/libexec/computer-init`, `/usr/bin/Xvfb`).
    pub fn new(base_dir: PathBuf, rootfs: Arc<dyn RootfsSource>) -> Self {
        Self {
            base_dir,
            runtime: RuntimeConfig::runc(),
            rootfs,
            rootfs_cache: None,
            init_path: PathBuf::from("/usr/libexec/computer-init"),
            xvfb_path: PathBuf::from("/usr/bin/Xvfb"),
            xvfb_args: vec![
                "-fp".into(),
                "built-ins".into(),
                "-extension".into(),
                "GLX".into(),
            ],
            limits: ContainerLimits::default(),
            egress: EgressConfig::default(),
            seccomp: SeccompOptions::default(),
            scratch: ScratchKind::default(),
            exec_wrapper: Vec::new(),
            cgroup_parent: "tascloud-computers".into(),
            id_base: 0x2000_0000,
            id_slots: 1024,
            require_cgroup_limits: true,
            start_timeout: Duration::from_secs(20),
            host: None,
        }
    }

    pub(crate) fn validate(&self, host: &HostCaps) -> Result<(), OciError> {
        self.limits.validate()?;
        if self.exec_wrapper.len() > 8
            || self
                .exec_wrapper
                .iter()
                .any(|a| a.contains('\0') || a.len() > 4096)
            || self
                .exec_wrapper
                .first()
                .is_some_and(|w| !std::path::Path::new(w).is_absolute())
        {
            return Err(OciError::Invalid(
                "exec_wrapper must be at most 8 arguments, the first an absolute path".into(),
            ));
        }
        if !self.init_path.is_absolute() || !self.xvfb_path.is_absolute() {
            return Err(OciError::Invalid(
                "init_path and xvfb_path must be absolute".into(),
            ));
        }
        let ok_seg = |s: &str| {
            !s.is_empty()
                && s.len() <= 64
                && s.bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_' || b == b'.')
                && !s.starts_with('.')
        };
        if !self.cgroup_parent.split('/').all(ok_seg) {
            return Err(OciError::Invalid(
                "cgroup_parent must be slash-separated segments of [A-Za-z0-9._-]".into(),
            ));
        }
        if self.xvfb_args.len() > 16
            || self
                .xvfb_args
                .iter()
                .any(|a| a.contains('\0') || a.len() > 256)
        {
            return Err(OciError::Invalid(
                "xvfb_args are too many or too long".into(),
            ));
        }
        if host.userns_mode == UserNsMode::Rootful {
            let end =
                u64::from(self.id_base) + u64::from(self.id_slots) * u64::from(ID_RANGE_WIDTH);
            if self.id_base < ID_RANGE_WIDTH || end > u64::from(u32::MAX - 1) || self.id_slots == 0
            {
                return Err(OciError::Invalid(
                    "id_base/id_slots must give ranges above 65535 that fit below 2^32-2".into(),
                ));
            }
        }
        self.egress.validate()?;
        Ok(())
    }
}
