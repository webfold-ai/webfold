//! `OciBackend`: a Computer is one OCI container, started from a bundle by an OCI runtime.
//!
//! Inside: `computer-init` as PID 1, which runs Xvfb and reaps; workloads are added with the
//! runtime's `exec`. Outside: a private 0700 session directory per Computer holding the bundle,
//! the X socket directory (bind-mounted at `/tmp/.X11-unix`, so the host's shared directory is
//! never involved), the Xauthority cookie, the workload's home, and a state file that lets a
//! restarted gateway find and remove everything a dead one left.

use crate::cgroup::CgroupView;
use crate::config::{OciConfig, ScratchKind, CONTAINER_UID, ID_RANGE_WIDTH};
use crate::egress::{remove_plumbing, EgressAttachment, EgressCounters, EgressPolicy, Plumbing};
use crate::error::OciError;
use crate::host::{HostCaps, UserNsMode};
use crate::rootfs::Rootfs;
use crate::runtime::{spawn_exec, Runtime};
mod exec;
pub use exec::OciExecBackend;

use crate::spec::{build_config, exec_process, BundleParams, SessionDirs, DISPLAY_NUMBER};
use computer_display::x11::{write_xauthority, Cookie, DisplayAddr, X11Frames, X11Input};
use computer_display::{FrameSource, InputSink};
use computer_session::{
    BackendError, ComputerBackend, ComputerId, ComputerSpec, CreateTimings, HardeningReport,
    Instance, InstanceFault, LandlockMode, LandlockStatus, Liveness, ResourceUsage, Stopwatch,
    Terminator, WorkloadId, WorkloadSpec, WorkloadStatus, MAX_WORKLOADS,
};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeSet;
use std::fs;
use std::io::Write;
use std::os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::process::Child;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// Longest path of a unix socket (`sun_path` is 108 bytes including the NUL).
const MAX_SOCKET_PATH: usize = 100;

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|p| p.into_inner())
}

/// Per-Computer overrides of the backend defaults.
#[derive(Clone, Debug, Default)]
pub struct CreateOptions {
    /// Egress policy for this Computer; `None` uses the backend's.
    pub egress: Option<EgressPolicy>,
}

/// What a sweep of stale state found and removed.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ReapReport {
    /// Containers the runtime still knew.
    pub containers: usize,
    /// Session directories removed.
    pub dirs: usize,
    /// Veth interfaces removed.
    pub veths: usize,
    /// nftables tables removed.
    pub tables: usize,
    /// Cgroup leaves removed.
    pub cgroups: usize,
    /// Things that could not be removed (their slots stay reserved).
    pub failed: Vec<String>,
}

#[derive(Serialize, Deserialize, Debug, Clone)]
struct StateFile {
    version: u32,
    container: String,
    slot: u32,
    owner_pid: u32,
    owner_start: u64,
    cgroup: String,
    veth: String,
    table: String,
}

pub(crate) fn proc_stat(pid: u32) -> Option<(char, u64)> {
    let stat = fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
    let after = stat.rsplit_once(')')?.1;
    let mut it = after.split_whitespace();
    let state = it.next()?.chars().next()?;
    let start = it.nth(18)?.parse().ok()?;
    Some((state, start))
}

fn pid_alive(pid: u32, start: u64) -> bool {
    matches!(proc_stat(pid), Some((s, st)) if st == start && s != 'Z' && s != 'X')
}

/// Mount points at or below `dir` in this process's mount namespace.
pub fn mounts_under(dir: &Path) -> Vec<String> {
    let Ok(text) = fs::read_to_string("/proc/self/mountinfo") else {
        return Vec::new();
    };
    let prefix = dir.to_string_lossy().into_owned();
    text.lines()
        .filter_map(|l| l.split_whitespace().nth(4))
        .filter(|mp| *mp == prefix || mp.starts_with(&format!("{prefix}/")))
        .map(str::to_string)
        .collect()
}

struct Slots {
    used: BTreeSet<u32>,
    max: u32,
}

pub(crate) struct Inner {
    cfg: OciConfig,
    host: HostCaps,
    runtime: Runtime,
    rootfs: Rootfs,
    base: PathBuf,
    slots: Mutex<Slots>,
    live: Mutex<BTreeSet<String>>,
    nft: Option<PathBuf>,
    _lock: fs::File,
}

/// The container-tier backend.
#[derive(Clone)]
pub struct OciBackend {
    inner: Arc<Inner>,
    startup: Arc<ReapReport>,
}

impl OciBackend {
    /// Checks the host, materialises the rootfs, takes the base directory's lock, and removes
    /// whatever a previous gateway left behind.
    pub fn new(cfg: OciConfig) -> Result<OciBackend, OciError> {
        let host = cfg.host.clone().unwrap_or_else(HostCaps::detect);
        cfg.validate(&host)?;
        if !host.userns_available {
            return Err(OciError::Host(
                "the kernel does not allow user namespaces".into(),
            ));
        }
        if !host.seccomp {
            return Err(OciError::Host("the kernel has no seccomp filtering".into()));
        }
        if cfg.require_cgroup_limits {
            host.can_enforce_core_limits().map_err(OciError::Host)?;
        }
        let mut b = fs::DirBuilder::new();
        b.recursive(true).mode(0o700);
        b.create(&cfg.base_dir)?;
        let md = fs::metadata(&cfg.base_dir)?;
        if md.permissions().mode() & 0o077 != 0 {
            return Err(OciError::Host(format!(
                "{} must not be accessible to group or others",
                cfg.base_dir.display()
            )));
        }
        if md.uid() != host.euid {
            return Err(OciError::Host(format!(
                "{} is not owned by the gateway user",
                cfg.base_dir.display()
            )));
        }
        let base = fs::canonicalize(&cfg.base_dir)?;
        // One gateway per base directory: this is what makes "everything not mine is stale" true.
        let lock_file = fs::OpenOptions::new()
            .create(true)
            .truncate(false)
            .write(true)
            .mode(0o600)
            .open(base.join(".lock"))?;
        rustix::fs::flock(
            &lock_file,
            rustix::fs::FlockOperation::NonBlockingLockExclusive,
        )
        .map_err(|_| OciError::Host(format!("{} is in use by another gateway", base.display())))?;
        let state_root = base.join("runtime");
        b.create(&state_root)?;
        let runtime = Runtime::new(&cfg.runtime, state_root);
        runtime.version()?;
        let cache = cfg
            .rootfs_cache
            .clone()
            .unwrap_or_else(|| base.join("rootfs"));
        let rootfs = cfg.rootfs.materialize(&cache)?;
        for p in [&cfg.init_path, &cfg.xvfb_path] {
            if !rootfs.contains(p) {
                return Err(OciError::Rootfs(format!(
                    "{} is not in the rootfs ({})",
                    p.display(),
                    cfg.rootfs.describe()
                )));
            }
        }
        let max = if host.userns_mode == UserNsMode::Rootful {
            cfg.id_slots
        } else {
            cfg.id_slots
                .min(cfg.egress.pool.pair(0).map_or(1, |_| 4096))
        };
        let inner = Arc::new(Inner {
            nft: host.nft.clone(),
            cfg,
            host,
            runtime,
            rootfs,
            base,
            slots: Mutex::new(Slots {
                used: BTreeSet::new(),
                max,
            }),
            live: Mutex::new(BTreeSet::new()),
            _lock: lock_file,
        });
        let startup = Arc::new(inner.reap_stale());
        Ok(OciBackend { inner, startup })
    }

    /// What the host can enforce.
    pub fn host_caps(&self) -> &HostCaps {
        &self.inner.host
    }

    /// The materialised rootfs.
    pub fn rootfs(&self) -> &Rootfs {
        &self.inner.rootfs
    }

    /// The runtime handle (for operators and tests).
    pub fn runtime(&self) -> &Runtime {
        &self.inner.runtime
    }

    /// The session directory root.
    pub fn base_dir(&self) -> &Path {
        &self.inner.base
    }

    /// What the sweep at startup removed.
    pub fn startup_reap(&self) -> &ReapReport {
        &self.startup
    }

    /// Removes the state of every Computer this backend is not currently running. Safe to call
    /// at any time; `new` calls it once.
    pub fn reap_stale(&self) -> ReapReport {
        self.inner.reap_stale()
    }

    /// Creates a Computer with per-Computer overrides, returning the concrete instance.
    pub fn create_with(
        &self,
        id: &ComputerId,
        spec: &ComputerSpec,
        opts: &CreateOptions,
    ) -> Result<OciInstance, OciError> {
        Inner::create(&self.inner, id, spec, opts)
    }
}

impl ComputerBackend for OciBackend {
    fn name(&self) -> &'static str {
        "oci"
    }

    fn supports_pool(&self) -> bool {
        true
    }

    fn create(
        &self,
        id: &ComputerId,
        spec: &ComputerSpec,
    ) -> Result<Box<dyn Instance>, BackendError> {
        let i = self.create_with(id, spec, &CreateOptions::default())?;
        Ok(Box::new(i))
    }

    /// Proof for the stage-2 lease reaper. `Alive` if this backend is running it or the runtime
    /// still lists its container; `Dead` only when neither holds (the runtime answered and does not
    /// know it); `Unknown` when the runtime cannot be asked. This backend never *adopts*: its
    /// startup sweep (`reap_stale`) removes every container it is not running, so a session a
    /// previous process left is `Down`, and this is what lets the reaper settle it.
    fn liveness(&self, id: &ComputerId) -> Liveness {
        let cid = id.as_str();
        if lock(&self.inner.live).contains(cid) {
            return Liveness::Alive;
        }
        match self.inner.runtime.list() {
            Ok(l) if l.iter().any(|c| c == cid) => Liveness::Alive,
            Ok(_) => Liveness::Dead,
            Err(_) => Liveness::Unknown,
        }
    }

    /// Removes the session directory, veth, nft table and cgroup leaf of a Computer
    /// [`liveness`](Self::liveness) proved dead. Refuses (false) for one this backend is running.
    fn reap_leftovers(&self, id: &ComputerId) -> bool {
        let cid = id.as_str();
        if lock(&self.inner.live).contains(cid) {
            return false;
        }
        let mut rep = ReapReport::default();
        self.inner
            .teardown_by_name(cid, &self.inner.base.join(cid), None, &mut rep);
        rep.failed.is_empty()
    }
}

impl Inner {
    fn id_base(&self, slot: u32) -> u32 {
        match self.host.userns_mode {
            UserNsMode::Rootful => self.cfg.id_base + slot * ID_RANGE_WIDTH,
            UserNsMode::Rootless => self.host.euid,
        }
    }

    fn take_slot(&self) -> Result<u32, OciError> {
        let mut s = lock(&self.slots);
        let free = (0..s.max).find(|n| !s.used.contains(n));
        match free {
            Some(n) => {
                s.used.insert(n);
                Ok(n)
            }
            None => Err(OciError::Host(
                "no free id range: too many Computers".into(),
            )),
        }
    }

    fn release_slot(&self, n: u32) {
        lock(&self.slots).used.remove(&n);
    }

    fn cgroup_path(&self, cid: &str) -> String {
        format!("/{}/{}", self.cfg.cgroup_parent, cid)
    }

    fn create(
        this: &Arc<Inner>,
        id: &ComputerId,
        spec: &ComputerSpec,
        opts: &CreateOptions,
    ) -> Result<OciInstance, OciError> {
        spec.validate()
            .map_err(|e| OciError::Invalid(e.to_string()))?;
        match spec.hardening.landlock {
            LandlockMode::Required => {
                return Err(OciError::Host(
                    "Landlock is required but the container tier does not apply it (see docs/desktop/computers/oci.md)".into(),
                ))
            }
            LandlockMode::Off | LandlockMode::BestEffort => {}
        }
        let policy = opts
            .egress
            .clone()
            .unwrap_or_else(|| this.cfg.egress.policy.clone());
        policy.validate()?;
        if policy.needs_interface() {
            if this.host.userns_mode != UserNsMode::Rootful {
                return Err(OciError::Host(
                    "an egress allow-list needs a rootful gateway".into(),
                ));
            }
            if this.nft.is_none() {
                return Err(OciError::Host("an egress allow-list needs nft".into()));
            }
        }
        let cid = id.as_str().to_string();
        if !crate::runtime::valid_container_id(&cid) {
            return Err(OciError::Invalid("unusable container id".into()));
        }
        let slot = this.take_slot()?;
        lock(&this.live).insert(cid.clone());
        let dir = this.base.join(&cid);
        let mut st = Setup {
            this: this.clone(),
            cid: cid.clone(),
            dir: dir.clone(),
            slot,
            created: false,
            egress: None,
            done: false,
        };
        match st.run(id, spec, policy) {
            Ok(inst) => {
                st.done = true;
                Ok(inst)
            }
            Err(e) => Err(e), // Setup::drop tears everything down
        }
    }

    /// Everything about one Computer that exists outside the process: container, plumbing,
    /// cgroup, files. Safe to repeat and to run against half-built state.
    fn teardown_by_name(
        &self,
        cid: &str,
        dir: &Path,
        st: Option<&StateFile>,
        report: &mut ReapReport,
    ) {
        let had = matches!(self.runtime.state(cid), Ok(Some(_)));
        let _ = self
            .runtime
            .with_timeout(Duration::from_secs(10))
            .kill_all(cid);
        if had {
            report.containers += 1;
        }
        if let Err(e) = self.runtime.delete(cid) {
            report.failed.push(format!("{cid}: {e}"));
        }
        let cg_path = st.map_or_else(|| self.cgroup_path(cid), |s| s.cgroup.clone());
        let view = CgroupView::new(&self.host, &cg_path);
        if !view.leftovers().is_empty() {
            view.remove();
            if view.leftovers().is_empty() {
                report.cgroups += 1;
            } else {
                report
                    .failed
                    .push(format!("{cid}: cgroup leaf could not be removed"));
            }
        }
        let (veth, table) = match st {
            Some(s) => (s.veth.clone(), s.table.clone()),
            None => {
                let p = Plumbing::new(
                    cid,
                    std::net::Ipv4Addr::UNSPECIFIED,
                    std::net::Ipv4Addr::UNSPECIFIED,
                );
                (p.veth, p.table)
            }
        };
        let had_link = crate::netlink::Netlink::open()
            .and_then(|mut n| n.index_of(&veth))
            .ok()
            .flatten()
            .is_some();
        let had_table = self.nft.as_deref().is_some_and(|nft| {
            std::process::Command::new(nft)
                .args(["list", "table", "inet", &table])
                .env_clear()
                .stdin(std::process::Stdio::null())
                .stdout(std::process::Stdio::null())
                .stderr(std::process::Stdio::null())
                .status()
                .is_ok_and(|s| s.success())
        });
        remove_plumbing(self.nft.as_deref(), &table, &veth);
        if had_table {
            report.tables += 1;
        }
        if had_link {
            report.veths += 1;
        }
        if dir.exists() {
            if !mounts_under(dir).is_empty() {
                report
                    .failed
                    .push(format!("{cid}: mounts remain under the session directory"));
            } else if fs::remove_dir_all(dir).is_ok() {
                report.dirs += 1;
            } else {
                report
                    .failed
                    .push(format!("{cid}: session directory could not be removed"));
            }
        }
    }

    fn reap_stale(&self) -> ReapReport {
        let mut rep = ReapReport::default();
        let live = lock(&self.live).clone();
        let mut known: BTreeSet<String> = BTreeSet::new();
        if let Ok(entries) = fs::read_dir(&self.base) {
            for e in entries.flatten() {
                let name = e.file_name().to_string_lossy().into_owned();
                if !name.starts_with("cmp_") || live.contains(&name) || !e.path().is_dir() {
                    continue;
                }
                known.insert(name.clone());
                let st: Option<StateFile> = fs::read_to_string(e.path().join("state.json"))
                    .ok()
                    .and_then(|t| serde_json::from_str(&t).ok());
                let before = rep.failed.len();
                self.teardown_by_name(&name, &e.path(), st.as_ref(), &mut rep);
                if rep.failed.len() > before {
                    // Leave the range reserved so its uids and /30 are not handed out again.
                    if let Some(s) = &st {
                        lock(&self.slots).used.insert(s.slot);
                    }
                }
            }
        }
        // Containers the runtime holds that have no directory (a crash between create and the
        // state file, or a deleted directory).
        for cid in self.runtime.list().unwrap_or_default() {
            if cid.starts_with("cmp_") && !live.contains(&cid) && !known.contains(&cid) {
                let mut r2 = ReapReport::default();
                self.teardown_by_name(&cid, &self.base.join(&cid), None, &mut r2);
                rep.containers += r2.containers.max(1);
                rep.cgroups += r2.cgroups;
                rep.veths += r2.veths;
                rep.failed.extend(r2.failed);
            }
        }
        rep
    }
}

/// Construction in progress. Dropping it before `done` removes everything built so far, so a
/// failure at any step leaves nothing behind.
struct Setup {
    this: Arc<Inner>,
    cid: String,
    dir: PathBuf,
    slot: u32,
    created: bool,
    egress: Option<EgressAttachment>,
    done: bool,
}

impl Drop for Setup {
    fn drop(&mut self) {
        if self.done {
            return;
        }
        let mut sink = ReapReport::default();
        if let Some(mut e) = self.egress.take() {
            e.teardown();
        }
        let st: Option<StateFile> = fs::read_to_string(self.dir.join("state.json"))
            .ok()
            .and_then(|t| serde_json::from_str(&t).ok());
        self.this
            .teardown_by_name(&self.cid, &self.dir, st.as_ref(), &mut sink);
        let _ = self.created;
        if sink.failed.is_empty() {
            self.this.release_slot(self.slot);
        }
        lock(&self.this.live).remove(&self.cid);
    }
}

fn mkdir(p: &Path, mode: u32) -> Result<(), OciError> {
    fs::DirBuilder::new()
        .mode(mode)
        .create(p)
        .map_err(|e| OciError::Io(format!("{}: {e}", p.display())))
}

fn write_private(p: &Path, bytes: &[u8], mode: u32) -> Result<(), OciError> {
    let mut f = fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(mode)
        .open(p)
        .map_err(|e| OciError::Io(format!("{}: {e}", p.display())))?;
    // No fsync, on purpose. These files describe a container that cannot outlive the host: after
    // a gateway crash the page cache still holds them, and after a power loss or kernel panic
    // the container, cgroup, veth and firewall table they describe are gone with the kernel.
    // `reap_stale` already treats a missing or torn `state.json` as "remove the directory", so
    // durability would buy nothing and cost a disk flush (tens of ms under I/O load) per file.
    f.write_all(bytes)
        .map_err(|e| OciError::Io(format!("{}: {e}", p.display())))
}

impl Setup {
    fn chown_to_container(&self, p: &Path) -> Result<(), OciError> {
        if self.this.host.userns_mode == UserNsMode::Rootful {
            let id = self.this.id_base(self.slot) + CONTAINER_UID;
            let uid = rustix::fs::Uid::from_raw(id);
            let gid = rustix::fs::Gid::from_raw(id);
            rustix::fs::chown(p, Some(uid), Some(gid))
                .map_err(|e| OciError::Io(format!("chown {}: {e}", p.display())))?;
        }
        Ok(())
    }

    fn run(
        &mut self,
        _id: &ComputerId,
        spec: &ComputerSpec,
        policy: EgressPolicy,
    ) -> Result<OciInstance, OciError> {
        let this = self.this.clone();
        let t0 = Instant::now();
        let mut ph = Stopwatch::new();
        let dir = self.dir.clone();
        let plumbing = {
            let (h, g) = this.cfg.egress.pool.pair(self.slot).unwrap_or((
                std::net::Ipv4Addr::UNSPECIFIED,
                std::net::Ipv4Addr::UNSPECIFIED,
            ));
            Plumbing::new(&self.cid, h, g)
        };
        let cgroup = this.cgroup_path(&self.cid);
        mkdir(&dir, 0o700)?;
        let me = std::process::id();
        let state = StateFile {
            version: 1,
            container: self.cid.clone(),
            slot: self.slot,
            owner_pid: me,
            owner_start: proc_stat(me).map_or(0, |(_, s)| s),
            cgroup: cgroup.clone(),
            veth: plumbing.veth.clone(),
            table: plumbing.table.clone(),
        };
        // Written first: whatever happens next, a restarted gateway can find and remove it all.
        write_private(
            &dir.join("state.json"),
            serde_json::to_string(&state)
                .map_err(|e| OciError::Io(e.to_string()))?
                .as_bytes(),
            0o600,
        )?;
        ph.mark("state_file");
        let dirs = SessionDirs {
            home: dir.join("home"),
            x11: dir.join("x11"),
            xauth: dir.join("xauth"),
            ctl: dir.join("ctl"),
            resolv_conf: dir.join("resolv.conf"),
        };
        let mut private_dirs = vec![&dirs.x11, &dirs.xauth, &dirs.ctl];
        if this.cfg.scratch == ScratchKind::HostDir {
            private_dirs.push(&dirs.home);
        }
        for d in private_dirs {
            mkdir(d, 0o700)?;
            self.chown_to_container(d)?;
        }
        let bundle = dir.join("bundle");
        mkdir(&bundle, 0o700)?;
        ph.mark("session_dirs");
        let sock = dirs.x11.join(format!("X{DISPLAY_NUMBER}"));
        if sock.as_os_str().len() > MAX_SOCKET_PATH {
            return Err(OciError::Invalid(format!(
                "the X socket path {} is longer than {MAX_SOCKET_PATH} bytes; use a shorter base_dir",
                sock.display()
            )));
        }
        let cookie = Cookie::random().map_err(|e| OciError::Io(e.to_string()))?;
        let auth = dirs.xauth.join("Xauthority");
        write_xauthority(&auth, DISPLAY_NUMBER, &cookie)
            .map_err(|e| OciError::Io(e.to_string()))?;
        self.chown_to_container(&auth)?;
        ph.mark("cookie_xauth");
        let dns = !policy.host_names().is_empty();
        let resolv = if dns {
            format!(
                "nameserver {}\noptions timeout:1 attempts:2\n",
                plumbing.host_ip
            )
        } else {
            String::new()
        };
        write_private(&dirs.resolv_conf, resolv.as_bytes(), 0o644)?;
        ph.mark("resolv_conf");

        let cfg = build_config(&BundleParams {
            container_id: &self.cid,
            rootfs: &this.rootfs.path,
            init: &this.cfg.init_path,
            xvfb: &this.cfg.xvfb_path,
            xvfb_args: &this.cfg.xvfb_args,
            size: (spec.width, spec.height),
            host_id_base: this.id_base(self.slot),
            limits: &this.cfg.limits,
            host: &this.host,
            cgroup_path: &cgroup,
            seccomp: this.cfg.seccomp,
            scratch: this.cfg.scratch,
            dirs: &dirs,
        })?;
        ph.mark("build_spec");
        write_private(
            &bundle.join("config.json"),
            serde_json::to_string(&cfg)
                .map_err(|e| OciError::Spec(e.to_string()))?
                .as_bytes(),
            0o600,
        )?;
        let pid_file = dir.join("init.pid");
        let log = dir.join("init.log");
        ph.mark("write_config");
        self.created = true;
        // Without an interface to move into the container's network namespace there is nothing to
        // do between `create` and `start`, so one `run --detach` replaces the two commands and the
        // `state` query that sat between them.
        let (init_pid, init_start);
        if policy.needs_interface() {
            this.runtime.create(&self.cid, &bundle, &pid_file, &log)?;
            ph.mark("runc_create");
            init_pid = Runtime::read_pid(&pid_file)?;
            init_start = proc_stat(init_pid).map_or(0, |(_, s)| s);
            ph.mark("read_pid");
            let mut ecfg = this.cfg.egress.clone();
            ecfg.policy = policy.clone();
            let nft = this
                .nft
                .clone()
                .ok_or_else(|| OciError::Host("nft is missing".into()))?;
            self.egress = Some(EgressAttachment::setup(
                &ecfg, &nft, self.slot, &self.cid, init_pid,
            )?);
            ph.mark("egress");
            this.runtime.start(&self.cid)?;
            ph.mark("runc_start");
        } else {
            this.runtime
                .run_detached(&self.cid, &bundle, &pid_file, &log)?;
            ph.mark("runc_run");
            init_pid = Runtime::read_pid(&pid_file)?;
            init_start = proc_stat(init_pid).map_or(0, |(_, s)| s);
            ph.mark("read_pid");
        }

        let addr = DisplayAddr {
            number: DISPLAY_NUMBER,
            socket_dir: dirs.x11.clone(),
            cookie,
        };
        // Event-driven readiness (see computer_display::x11::wait_serving): an inotify watch on the socket
        // directory, one setup exchange with the server, and a pidfd of init to notice its death.
        let pidfd = computer_display::x11::pidfd_of(init_pid);
        let mut alive = || pid_alive(init_pid, init_start);
        let waited = computer_display::x11::wait_serving(
            &addr,
            computer_display::x11::Liveness {
                pidfd: pidfd.as_ref().map(std::os::fd::AsFd::as_fd),
                alive: &mut alive,
            },
            this.cfg.start_timeout,
        );
        if let Err(e) = waited {
            return Err(if pid_alive(init_pid, init_start) {
                OciError::Runtime {
                    op: "start",
                    detail: format!("the desktop did not become ready: {e}"),
                }
            } else {
                let why = fs::read_to_string(&log).unwrap_or_default();
                let tail: String = why
                    .chars()
                    .rev()
                    .take(400)
                    .collect::<Vec<_>>()
                    .into_iter()
                    .rev()
                    .collect();
                OciError::Runtime {
                    op: "start",
                    detail: format!(
                        "the desktop exited during start: {}",
                        crate::error::scrub(&tail)
                    ),
                }
            });
        }
        ph.mark("xvfb_ready");
        let start_latency = t0.elapsed();
        let view = CgroupView::new(&this.host, &cgroup);
        let egress = self.egress.take();
        let killer = Arc::new(Killer {
            runtime: this.runtime.with_timeout(Duration::from_secs(10)),
            cid: self.cid.clone(),
            init_pid,
            init_start,
            cgroup: view.clone(),
        });
        Ok(OciInstance {
            inner: this,
            cid: self.cid.clone(),
            dir,
            slot: self.slot,
            addr,
            size: (spec.width, spec.height),
            init_pid,
            init_start,
            config: cfg,
            workloads: Vec::new(),
            next_id: 1,
            destroyed: false,
            egress,
            cgroup: view,
            killer,
            start_latency,
            timings: ph.finish(),
            policy,
        })
    }
}

/// Kills a Computer without needing the instance.
struct Killer {
    runtime: Runtime,
    cid: String,
    init_pid: u32,
    init_start: u64,
    cgroup: CgroupView,
}

impl Killer {
    fn kill(&self) {
        let _ = self.runtime.kill_all(&self.cid);
        // The cgroup is authoritative about who belongs to the Computer.
        for pid in self.cgroup.procs() {
            if let Some(p) = i32::try_from(pid)
                .ok()
                .and_then(rustix::process::Pid::from_raw)
            {
                let _ = rustix::process::kill_process(p, rustix::process::Signal::KILL);
            }
        }
        if pid_alive(self.init_pid, self.init_start) {
            if let Some(p) = i32::try_from(self.init_pid)
                .ok()
                .and_then(rustix::process::Pid::from_raw)
            {
                let _ = rustix::process::kill_process(p, rustix::process::Signal::KILL);
            }
        }
    }
}

struct Running {
    id: WorkloadId,
    child: Child,
}

/// What a running Computer is, for operators and tests.
#[derive(Clone, Debug)]
pub struct OciReport {
    /// Runtime container id.
    pub container: String,
    /// Host pid of the container's init.
    pub init_pid: u32,
    /// Cgroup path.
    pub cgroup: String,
    /// First host id of this Computer's range, and its width (rootful).
    pub id_range: Option<(u32, u32)>,
    /// Session directory.
    pub dir: PathBuf,
    /// Host-side interface, when the policy gave one.
    pub veth: Option<String>,
    /// Rootfs identity.
    pub rootfs: String,
    /// Time from `create` to a connectable display.
    pub start_latency: Duration,
    /// Where that time went, phase by phase.
    pub timings: CreateTimings,
}

/// One running container Computer.
pub struct OciInstance {
    inner: Arc<Inner>,
    cid: String,
    dir: PathBuf,
    slot: u32,
    addr: DisplayAddr,
    size: (u16, u16),
    init_pid: u32,
    init_start: u64,
    config: Value,
    workloads: Vec<Running>,
    next_id: u32,
    destroyed: bool,
    egress: Option<EgressAttachment>,
    cgroup: CgroupView,
    killer: Arc<Killer>,
    start_latency: Duration,
    timings: CreateTimings,
    policy: EgressPolicy,
}

impl OciInstance {
    /// Facts about this Computer.
    pub fn report(&self) -> OciReport {
        OciReport {
            container: self.cid.clone(),
            init_pid: self.init_pid,
            cgroup: self.inner.cgroup_path(&self.cid),
            id_range: (self.inner.host.userns_mode == UserNsMode::Rootful)
                .then(|| (self.inner.id_base(self.slot), ID_RANGE_WIDTH)),
            dir: self.dir.clone(),
            veth: self.egress.as_ref().map(|e| e.plumbing().veth.clone()),
            rootfs: self.inner.rootfs.id.clone(),
            start_latency: self.start_latency,
            timings: self.timings.clone(),
        }
    }

    /// The session directory (the workload's `$HOME` is `home/` inside it).
    pub fn dir(&self) -> &Path {
        &self.dir
    }

    /// The cgroup view, for tests and operators.
    pub fn cgroup(&self) -> &CgroupView {
        &self.cgroup
    }

    /// The bundle's `config.json` as generated.
    pub fn config(&self) -> &Value {
        &self.config
    }

    /// The egress attachment when the policy gave this Computer an interface.
    pub fn egress(&self) -> Option<&EgressAttachment> {
        self.egress.as_ref()
    }

    /// The firewall's packet counters, when there is a firewall.
    pub fn egress_counters(&self) -> Option<EgressCounters> {
        self.egress.as_ref().and_then(|e| e.counters().ok())
    }

    fn init_alive(&self) -> bool {
        !self.destroyed && pid_alive(self.init_pid, self.init_start)
    }

    fn exit_status(&self) -> Option<i32> {
        let mut buf = String::new();
        let f = fs::File::open(self.dir.join("ctl/exit")).ok()?;
        std::io::Read::read_to_string(&mut std::io::Read::take(f, 64), &mut buf).ok()?;
        let mut it = buf.split_whitespace();
        match (it.next()?, it.next()?.parse::<i32>().ok()?) {
            ("exit", c) if (0..=255).contains(&c) => Some(c),
            ("signal", s) if (1..=64).contains(&s) => Some(128 + s),
            _ => None,
        }
    }
}

impl Instance for OciInstance {
    fn size(&self) -> (u16, u16) {
        self.size
    }

    fn frame_source(&self) -> Result<Box<dyn FrameSource>, BackendError> {
        X11Frames::connect(&self.addr, true)
            .map(|f| Box::new(f) as Box<dyn FrameSource>)
            .map_err(|e| BackendError::Failed(e.to_string()))
    }

    fn input_sink(&self) -> Result<Box<dyn InputSink>, BackendError> {
        X11Input::connect(&self.addr)
            .map(|i| Box::new(i) as Box<dyn InputSink>)
            .map_err(|e| BackendError::Failed(e.to_string()))
    }

    fn x11_addr(&self) -> Option<DisplayAddr> {
        Some(self.addr.clone())
    }

    fn exec(&mut self, spec: &WorkloadSpec) -> Result<WorkloadId, BackendError> {
        spec.validate()?;
        if self.destroyed || !self.init_alive() {
            return Err(BackendError::Failed("the Computer is not running".into()));
        }
        if self.workloads.len() >= MAX_WORKLOADS {
            return Err(BackendError::Invalid("too many workloads".into()));
        }
        let process = exec_process(&self.config, spec, &self.inner.cfg.exec_wrapper)?;
        let n = self.next_id;
        let path = self.dir.join(format!("exec-{n}.json"));
        write_private(
            &path,
            serde_json::to_string(&process)
                .map_err(|e| OciError::Spec(e.to_string()))?
                .as_bytes(),
            0o600,
        )?;
        let cmd = self.inner.runtime.exec_command(&self.cid, &path)?;
        let child = spawn_exec(cmd)?;
        let id = WorkloadId(n);
        self.next_id += 1;
        self.workloads.push(Running { id, child });
        Ok(id)
    }

    fn workloads(&mut self) -> Vec<WorkloadStatus> {
        use std::os::unix::process::ExitStatusExt;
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
        self.init_alive()
    }

    fn hardening(&self) -> HardeningReport {
        let landlock = match self.inner.cfg_landlock_note() {
            Some(n) => LandlockStatus::Unavailable(n),
            None => LandlockStatus::Off,
        };
        HardeningReport {
            tier: "container",
            shared_kernel: true,
            network_isolated: self.policy == EgressPolicy::DenyAll,
            pid_isolated: true,
            no_new_privs: true,
            process_group: true,
            env_scrubbed: true,
            fds_closed: true,
            rlimits: vec![
                "RLIMIT_CPU",
                "RLIMIT_NOFILE",
                "RLIMIT_FSIZE",
                "RLIMIT_CORE",
                "RLIMIT_NPROC",
            ],
            landlock,
        }
    }

    fn process_ids(&self) -> Vec<u32> {
        let mut p = self.cgroup.procs();
        if p.is_empty() && self.init_alive() {
            p.push(self.init_pid);
        }
        p
    }

    fn primary_pid(&self) -> Option<u32> {
        self.init_alive().then_some(self.init_pid)
    }

    fn terminator(&self) -> Terminator {
        let k = self.killer.clone();
        Arc::new(move || k.kill())
    }

    fn usage(&mut self) -> Option<ResourceUsage> {
        if self.destroyed {
            return None;
        }
        Some(self.cgroup.usage())
    }

    fn fault(&mut self) -> Option<InstanceFault> {
        if self.destroyed || self.init_alive() {
            return None;
        }
        let kills = self.cgroup.oom_kills().unwrap_or(0);
        if kills > 0 {
            return Some(InstanceFault::OomKilled { kills });
        }
        match self.exit_status() {
            Some(code) => Some(InstanceFault::DesktopExited { code: Some(code) }),
            None => Some(InstanceFault::Boundary(
                "the container's init ended without reporting a status".into(),
            )),
        }
    }

    fn claim_check(&mut self) -> Result<(), BackendError> {
        if !self.init_alive() {
            return Err(BackendError::Failed(
                "the pooled Computer is not alive".into(),
            ));
        }
        if !self.workloads.is_empty() {
            return Err(BackendError::Failed(
                "the pooled Computer has run a workload".into(),
            ));
        }
        computer_display::x11::assert_pristine(&self.addr)
            .map_err(|e| BackendError::Failed(format!("the pooled desktop was touched: {e}")))
    }

    fn create_timings(&self) -> Option<CreateTimings> {
        Some(self.timings.clone())
    }

    fn destroy(&mut self) {
        if self.destroyed {
            return;
        }
        self.killer.kill();
        // The `exec` children end once their targets are dead; reap them, force it if they linger.
        let end = Instant::now() + Duration::from_secs(3);
        for w in &mut self.workloads {
            while Instant::now() < end && matches!(w.child.try_wait(), Ok(None)) {
                std::thread::sleep(Duration::from_millis(5));
            }
            if matches!(w.child.try_wait(), Ok(None)) {
                let _ = w.child.kill();
                let _ = w.child.wait();
            }
        }
        // Wait until nothing of the Computer is left, so deleting its cgroup cannot race a process.
        let end = Instant::now() + Duration::from_secs(5);
        while Instant::now() < end
            && (!self.cgroup.procs().is_empty() || pid_alive(self.init_pid, self.init_start))
        {
            self.killer.kill();
            std::thread::sleep(Duration::from_millis(10));
        }
        self.destroyed = true;
        let _ = self.inner.runtime.delete(&self.cid);
        if let Some(mut e) = self.egress.take() {
            e.teardown();
        }
        self.cgroup.remove();
        let _ = fs::remove_dir_all(&self.dir);
        self.inner.release_slot(self.slot);
        lock(&self.inner.live).remove(&self.cid);
    }
}

impl Drop for OciInstance {
    fn drop(&mut self) {
        self.destroy();
    }
}

impl Inner {
    fn cfg_landlock_note(&self) -> Option<String> {
        Some("not applied in the container tier; the in-container hook is documented in docs/desktop/computers/oci.md".into())
    }
}
