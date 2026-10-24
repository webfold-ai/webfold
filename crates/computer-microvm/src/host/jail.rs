//! The launch plan of a VMM process: exact arguments, the chroot layout the jailer will build, the
//! files to stage into it, and how to tear everything down.
//!
//! The plan is pure data built from the configuration, so it can be inspected and tested without
//! starting anything. Two shapes exist: [`JailMode::Jailer`] (`jailer ... -- <vmm args>`, the
//! production shape) and [`JailMode::Unjailed`] (the VMM straight as a child, development only).
//!
//! What the jailer gives, per the Firecracker jailer documentation and checked against the real
//! 1.17 binaries in `tests/real_binaries.rs`: a chroot at `<base>/<exec>/<id>/root` entered with
//! `pivot_root` in a new mount namespace; `/dev/kvm`, `/dev/net/tun` and the other device nodes made
//! inside it; privileges dropped to `uid:gid`; cgroup limits; an optional network namespace;
//! optionally a new PID namespace; resource limits. Firecracker's own seccomp filters are on unless
//! disabled. None of the staged files is chowned (they are hard links to shared read-only images);
//! only the per-VM configuration drive belongs to the VMM's user.

use super::config::{CgroupVersion, JailConfig, JailMode, MicroVmConfig, SeccompMode, VmResources};
use super::error::MicroVmError;
use crate::proto::to_hex;
use std::ffi::OsString;
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, Instant};

/// Paths as the VMM process sees them (inside the chroot when jailed).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VmPaths {
    /// Kernel image.
    pub kernel: String,
    /// Root file system image (read-only drive `rootfs`).
    pub rootfs: String,
    /// Optional initrd.
    pub initrd: Option<String>,
    /// The configuration drive (read-only drive `cfg`).
    pub cfg: String,
    /// The unix socket the VMM creates for host-initiated vsock connections.
    pub vsock: String,
}

/// The snapshot files of a template, as the host stores them (shared, read-only).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SnapshotFiles {
    /// The VMM state file.
    pub state: PathBuf,
    /// The guest memory file.
    pub mem: PathBuf,
    /// Unjailed mode only: the directory whose `cfg.img` the snapshot's drive list names.
    pub template_state_dir: PathBuf,
}

/// Paths of a restore, as the VMM process sees them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RestorePaths {
    /// The VMM state file.
    pub state: String,
    /// The guest memory file.
    pub mem: String,
}

/// Paths as the host sees them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HostPaths {
    /// The VMM's API socket.
    pub api_sock: PathBuf,
    /// The vsock unix socket.
    pub vsock_uds: PathBuf,
    /// The per-Computer state directory.
    pub state_dir: PathBuf,
}

/// What to put where before the VMM starts.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum StageKind {
    /// A hard link to a shared read-only file (copied when the file systems differ).
    Link(PathBuf),
    /// A file with these contents.
    Create(Vec<u8>),
}

/// One staged file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StageItem {
    /// Destination (host path).
    pub dest: PathBuf,
    /// What it is.
    pub kind: StageKind,
    /// Mode for created files.
    pub mode: u32,
    /// Owner for created files.
    pub owner: Option<(u32, u32)>,
}

/// cgroup bookkeeping for teardown.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CgroupSpec {
    /// Where the hierarchies are mounted.
    pub root: PathBuf,
    /// Version.
    pub version: CgroupVersion,
    /// The parent cgroup name the jailer uses.
    pub parent: String,
    /// The jail id (the leaf).
    pub id: String,
}

/// A complete launch plan.
#[derive(Clone, Debug)]
pub struct LaunchPlan {
    /// The program to run (the jailer, or the VMM itself).
    pub program: PathBuf,
    /// Its arguments.
    pub args: Vec<OsString>,
    /// Paths for the VMM's own API calls.
    pub vmm: VmPaths,
    /// Paths for the host.
    pub host: HostPaths,
    /// Directories to create first, with modes.
    pub mkdirs: Vec<(PathBuf, u32)>,
    /// Files to stage.
    pub stage: Vec<StageItem>,
    /// Directories removed at teardown (children first is not needed: removed recursively).
    pub remove_dirs: Vec<PathBuf>,
    /// cgroup cleanup, when jailed.
    pub cgroup: Option<CgroupSpec>,
    /// The jailer's pid file, when jailed.
    pub pid_file: Option<PathBuf>,
    /// The VMM executable's file name (used to recognise its pid).
    pub exec_name: String,
    /// True when the jailer contains the VMM.
    pub jailed: bool,
    /// Set for a restore: the snapshot files to load.
    pub restore: Option<RestorePaths>,
    /// The spawned process is only a launcher: with `--new-pid-ns` the jailer forks the VMM into a
    /// new PID namespace and exits, so the VMM's liveness is its pid file, not the child.
    pub detached: bool,
}

/// The jailer's identifier for a Computer id: `[A-Za-z0-9-]` only, at most 64.
pub fn jail_id(computer_id: &str) -> Result<String, MicroVmError> {
    let id: String = computer_id.replace('_', "-");
    if id.is_empty() || id.len() > 64 || !id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
    {
        return Err(MicroVmError::Config(format!(
            "{computer_id:?} cannot be a jail id"
        )));
    }
    Ok(id)
}

fn flag(args: &mut Vec<OsString>, name: &str, val: impl Into<OsString>) {
    args.push(name.into());
    args.push(val.into());
}

const KERNEL: &str = "vmlinux";
const ROOTFS: &str = "rootfs.img";
const INITRD: &str = "initrd.img";
const CFG: &str = "cfg.img";
const VSOCK: &str = "v.sock";
/// Snapshot file names inside a jail (and in a template's state directory).
pub const SNAP_STATE: &str = "snap.state";
/// Guest memory.
pub const SNAP_MEM: &str = "snap.mem";
/// Firecracker's default API socket inside the chroot.
const JAIL_API: &str = "run/firecracker.socket";

/// The jailer's cgroup settings for a resource budget.
pub fn cgroup_settings(v: CgroupVersion, r: &VmResources) -> Vec<(String, String)> {
    let quota = u64::from(r.vcpus) * 100_000;
    match v {
        CgroupVersion::V2 => vec![
            ("cpu.max".into(), format!("{quota} 100000")),
            ("memory.max".into(), r.cgroup_memory_bytes().to_string()),
            ("pids.max".into(), r.pids_max.to_string()),
        ],
        CgroupVersion::V1 => vec![
            ("cpu.cfs_period_us".into(), "100000".into()),
            ("cpu.cfs_quota_us".into(), quota.to_string()),
            (
                "memory.limit_in_bytes".into(),
                r.cgroup_memory_bytes().to_string(),
            ),
            ("pids.max".into(), r.pids_max.to_string()),
        ],
    }
}

/// Builds the plan for Computer `computer_id`.
pub fn build_plan(
    cfg: &MicroVmConfig,
    computer_id: &str,
    state_dir: &Path,
    cfg_block: Vec<u8>,
    vmm_binary: &Path,
) -> Result<LaunchPlan, MicroVmError> {
    build_plan_for(cfg, computer_id, state_dir, cfg_block, vmm_binary, None)
}

/// Like [`build_plan`], for a Computer restored from `restore` instead of booted. The kernel is not
/// staged (a restore does not boot one); the snapshot files are linked in read-only; the
/// configuration drive the snapshot names is staged with `cfg_block`, which must hold no key.
pub fn build_plan_for(
    cfg: &MicroVmConfig,
    computer_id: &str,
    state_dir: &Path,
    cfg_block: Vec<u8>,
    vmm_binary: &Path,
    restore: Option<&SnapshotFiles>,
) -> Result<LaunchPlan, MicroVmError> {
    let jid = jail_id(computer_id)?;
    match &cfg.jail {
        JailMode::Jailer(j) => jailed_plan(cfg, j, &jid, state_dir, cfg_block, restore),
        JailMode::Unjailed => Ok(direct_plan(
            cfg, &jid, state_dir, cfg_block, vmm_binary, restore,
        )),
    }
}

fn exec_name(j: &JailConfig) -> Result<String, MicroVmError> {
    j.exec_file
        .file_name()
        .and_then(|n| n.to_str())
        .map(str::to_owned)
        .ok_or_else(|| MicroVmError::Config("exec file name is not UTF-8".into()))
}

fn jailed_plan(
    cfg: &MicroVmConfig,
    j: &JailConfig,
    jid: &str,
    state_dir: &Path,
    cfg_block: Vec<u8>,
    restore: Option<&SnapshotFiles>,
) -> Result<LaunchPlan, MicroVmError> {
    j.validate()?;
    let name = exec_name(j)?;
    let jail_dir = j.chroot_base.join(&name).join(jid);
    let root = jail_dir.join("root");
    let parent = j.parent_cgroup.clone().unwrap_or_else(|| name.clone());

    let mut args: Vec<OsString> = Vec::new();
    flag(&mut args, "--id", jid);
    flag(&mut args, "--exec-file", j.exec_file.clone());
    flag(&mut args, "--uid", j.uid.to_string());
    flag(&mut args, "--gid", j.gid.to_string());
    flag(&mut args, "--chroot-base-dir", j.chroot_base.clone());
    flag(
        &mut args,
        "--cgroup-version",
        match j.cgroup_version {
            CgroupVersion::V1 => "1",
            CgroupVersion::V2 => "2",
        },
    );
    flag(&mut args, "--parent-cgroup", parent.as_str());
    for (k, v) in cgroup_settings(j.cgroup_version, &cfg.resources) {
        flag(&mut args, "--cgroup", format!("{k}={v}"));
    }
    flag(
        &mut args,
        "--resource-limit",
        format!("no-file={}", cfg.resources.nofile),
    );
    flag(
        &mut args,
        "--resource-limit",
        format!("fsize={}", cfg.resources.fsize_bytes),
    );
    if let Some(ns) = &j.netns {
        flag(&mut args, "--netns", ns.clone());
    }
    if j.new_pid_ns {
        args.push("--new-pid-ns".into());
    }
    args.push("--".into());
    match j.seccomp {
        SeccompMode::Default => {}
        SeccompMode::LegacyLevel2 => {
            args.push("--seccomp-level".into());
            args.push("2".into());
        }
        SeccompMode::Disabled => args.push("--no-seccomp".into()),
    }

    let mut stage = Vec::new();
    if restore.is_none() {
        stage.push(StageItem {
            dest: root.join(KERNEL),
            kind: StageKind::Link(cfg.image.kernel.clone()),
            mode: 0,
            owner: None,
        });
    }
    stage.push(StageItem {
        dest: root.join(ROOTFS),
        kind: StageKind::Link(cfg.image.rootfs.clone()),
        mode: 0,
        owner: None,
    });
    stage.push(StageItem {
        dest: root.join(CFG),
        kind: StageKind::Create(cfg_block),
        mode: 0o400,
        owner: Some((j.uid, j.gid)),
    });
    if let Some(f) = restore {
        // Private to the VMM's user: the memory file holds whatever the template's memory held.
        for (src, name) in [(&f.state, SNAP_STATE), (&f.mem, SNAP_MEM)] {
            stage.push(StageItem {
                dest: root.join(name),
                kind: StageKind::Link(src.clone()),
                mode: 0o400,
                owner: Some((j.uid, j.gid)),
            });
        }
    }
    if restore.is_none() {
        if let Some(i) = &cfg.image.initrd {
            stage.push(StageItem {
                dest: root.join(INITRD),
                kind: StageKind::Link(i.clone()),
                mode: 0,
                owner: None,
            });
        }
    }
    Ok(LaunchPlan {
        program: j.jailer.clone(),
        args,
        vmm: VmPaths {
            kernel: format!("/{KERNEL}"),
            rootfs: format!("/{ROOTFS}"),
            initrd: cfg.image.initrd.as_ref().map(|_| format!("/{INITRD}")),
            cfg: format!("/{CFG}"),
            vsock: format!("/{VSOCK}"),
        },
        host: HostPaths {
            api_sock: root.join(JAIL_API),
            vsock_uds: root.join(VSOCK),
            state_dir: state_dir.to_path_buf(),
        },
        mkdirs: vec![(jail_dir.clone(), 0o700), (root.clone(), 0o700)],
        stage,
        remove_dirs: vec![jail_dir.clone()],
        cgroup: Some(CgroupSpec {
            root: j.cgroup_root.clone(),
            version: j.cgroup_version,
            parent,
            id: jid.to_string(),
        }),
        pid_file: Some(root.join(format!("{name}.pid"))),
        exec_name: name,
        jailed: true,
        restore: restore.map(|_| RestorePaths {
            state: format!("/{SNAP_STATE}"),
            mem: format!("/{SNAP_MEM}"),
        }),
        detached: j.new_pid_ns,
    })
}

fn direct_plan(
    cfg: &MicroVmConfig,
    jid: &str,
    state_dir: &Path,
    cfg_block: Vec<u8>,
    vmm_binary: &Path,
    restore: Option<&SnapshotFiles>,
) -> LaunchPlan {
    let api = state_dir.join("api.sock");
    let vsock = state_dir.join(VSOCK);
    // A restore opens the drive path the snapshot recorded, which is the template's.
    let cfg_path = match restore {
        Some(f) => f.template_state_dir.join(CFG),
        None => state_dir.join(CFG),
    };
    let path = |p: &Path| p.to_string_lossy().into_owned();
    LaunchPlan {
        program: vmm_binary.to_path_buf(),
        args: vec![
            "--api-sock".into(),
            api.clone().into(),
            "--id".into(),
            jid.into(),
        ],
        vmm: VmPaths {
            kernel: path(&cfg.image.kernel),
            rootfs: path(&cfg.image.rootfs),
            initrd: cfg.image.initrd.as_deref().map(path),
            cfg: path(&cfg_path),
            vsock: path(&vsock),
        },
        host: HostPaths {
            api_sock: api,
            vsock_uds: vsock,
            state_dir: state_dir.to_path_buf(),
        },
        mkdirs: Vec::new(),
        stage: if restore.is_some() {
            // The shared, key-less configuration drive of the template is already in place.
            let _ = cfg_block;
            Vec::new()
        } else {
            vec![StageItem {
                dest: cfg_path,
                kind: StageKind::Create(cfg_block),
                mode: 0o400,
                owner: None,
            }]
        },
        remove_dirs: Vec::new(),
        cgroup: None,
        pid_file: None,
        exec_name: vmm_binary
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("vmm")
            .to_string(),
        jailed: false,
        restore: restore.map(|f| RestorePaths {
            state: path(&f.state),
            mem: path(&f.mem),
        }),
        detached: false,
    }
}

/// Creates the directories and files of a plan.
pub fn stage(plan: &LaunchPlan) -> Result<(), MicroVmError> {
    let err = |what: &str, p: &Path, e: &dyn std::fmt::Display| {
        MicroVmError::Stage(format!("{what} {}: {e}", p.display()))
    };
    for (dir, mode) in &plan.mkdirs {
        if let Some(parent) = dir.parent() {
            std::fs::create_dir_all(parent).map_err(|e| err("create", parent, &e))?;
        }
        match std::fs::create_dir(dir) {
            Ok(()) => {}
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
                return Err(err("already exists, refusing to reuse", dir, &e));
            }
            Err(e) => return Err(err("create", dir, &e)),
        }
        std::fs::set_permissions(dir, std::fs::Permissions::from_mode(*mode))
            .map_err(|e| err("chmod", dir, &e))?;
    }
    for item in &plan.stage {
        match &item.kind {
            StageKind::Link(src) => {
                link_or_copy(src, &item.dest)?;
                if item.mode != 0 {
                    // A private file (the snapshot): the link shares the template's inode and so
                    // its mode and owner; a copy gets them here.
                    std::fs::set_permissions(
                        &item.dest,
                        std::fs::Permissions::from_mode(item.mode),
                    )
                    .map_err(|e| err("chmod", &item.dest, &e))?;
                    if let Some((uid, gid)) = item.owner {
                        rustix::fs::chown(
                            &item.dest,
                            Some(rustix::fs::Uid::from_raw(uid)),
                            Some(rustix::fs::Gid::from_raw(gid)),
                        )
                        .map_err(|e| err("chown", &item.dest, &e))?;
                    }
                }
            }
            StageKind::Create(bytes) => {
                use std::io::Write;
                let mut f = std::fs::OpenOptions::new()
                    .write(true)
                    .create_new(true)
                    .mode(item.mode)
                    .open(&item.dest)
                    .map_err(|e| err("create", &item.dest, &e))?;
                f.write_all(bytes)
                    .and_then(|()| f.sync_all())
                    .map_err(|e| err("write", &item.dest, &e))?;
                if let Some((uid, gid)) = item.owner {
                    rustix::fs::chown(
                        &item.dest,
                        Some(rustix::fs::Uid::from_raw(uid)),
                        Some(rustix::fs::Gid::from_raw(gid)),
                    )
                    .map_err(|e| err("chown", &item.dest, &e))?;
                }
            }
        }
    }
    Ok(())
}

fn link_or_copy(src: &Path, dest: &Path) -> Result<(), MicroVmError> {
    match std::fs::hard_link(src, dest) {
        Ok(()) => Ok(()),
        Err(e) if e.raw_os_error() == Some(libc::EXDEV) => {
            std::fs::copy(src, dest).map(|_| ()).map_err(|e| {
                MicroVmError::Stage(format!("copy {} -> {}: {e}", src.display(), dest.display()))
            })?;
            std::fs::set_permissions(dest, std::fs::Permissions::from_mode(0o444))
                .map_err(|e| MicroVmError::Stage(format!("chmod {}: {e}", dest.display())))
        }
        Err(e) => Err(MicroVmError::Stage(format!(
            "link {} -> {}: {e}",
            src.display(),
            dest.display()
        ))),
    }
}

// ---------------------------------------------------------------------------------------------
// Teardown

/// The cgroup directories that exist for a jail right now.
pub fn discover_cgroup_dirs(spec: &CgroupSpec) -> Vec<PathBuf> {
    match spec.version {
        CgroupVersion::V2 => {
            let d = spec.root.join(&spec.parent).join(&spec.id);
            if d.is_dir() {
                vec![d]
            } else {
                Vec::new()
            }
        }
        CgroupVersion::V1 => {
            let Ok(rd) = std::fs::read_dir(&spec.root) else {
                return Vec::new();
            };
            rd.flatten()
                .map(|e| e.path().join(&spec.parent).join(&spec.id))
                .filter(|p| p.is_dir())
                .collect()
        }
    }
}

/// Kills every process in a cgroup directory: `cgroup.kill` where the kernel has it, otherwise each
/// pid listed in `cgroup.procs`.
pub fn kill_cgroup(dir: &Path) {
    let kill = dir.join("cgroup.kill");
    if kill.exists() && std::fs::write(&kill, b"1").is_ok() {
        return;
    }
    if let Ok(procs) = std::fs::read_to_string(dir.join("cgroup.procs")) {
        for pid in procs.lines().filter_map(|l| l.trim().parse::<i32>().ok()) {
            if pid > 1 {
                if let Some(p) = rustix::process::Pid::from_raw(pid) {
                    let _ = rustix::process::kill_process(p, rustix::process::Signal::KILL);
                }
            }
        }
    }
}

/// Removes the jail's cgroups once empty, waiting briefly for the kernel to finish with them.
/// Returns true when none is left.
pub fn remove_cgroups(spec: &CgroupSpec, wait: Duration) -> bool {
    let deadline = Instant::now() + wait;
    loop {
        let dirs = discover_cgroup_dirs(spec);
        if dirs.is_empty() {
            return true;
        }
        for d in &dirs {
            kill_cgroup(d);
            let _ = std::fs::remove_dir(d);
        }
        if discover_cgroup_dirs(spec).is_empty() {
            return true;
        }
        if Instant::now() >= deadline {
            return false;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// `/proc/<pid>/stat` start time (clock ticks since boot).
pub fn process_start_time(pid: u32) -> Option<u64> {
    let stat = std::fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
    stat.rsplit_once(')')?
        .1
        .split_whitespace()
        .nth(19)?
        .parse()
        .ok()
}

fn comm_matches(pid: u32, exec_name: &str) -> bool {
    let Ok(comm) = std::fs::read_to_string(format!("/proc/{pid}/comm")) else {
        return false;
    };
    let comm = comm.trim_end();
    !comm.is_empty() && exec_name.starts_with(comm)
}

fn kill_pid(pid: u32) {
    if pid > 1 {
        if let Some(p) = i32::try_from(pid)
            .ok()
            .and_then(rustix::process::Pid::from_raw)
        {
            let _ = rustix::process::kill_process(p, rustix::process::Signal::KILL);
        }
    }
}

fn kill_group(pid: u32) {
    if pid > 1 {
        if let Some(p) = i32::try_from(pid)
            .ok()
            .and_then(rustix::process::Pid::from_raw)
        {
            let _ = rustix::process::kill_process_group(p, rustix::process::Signal::KILL);
        }
    }
}

/// Kills everything that belongs to one VM, without needing access to the VM object. Safe to call
/// repeatedly from any thread; only ever signals processes it can still prove are its own (matching
/// start time for the spawned child, matching executable name for the jailer's pid file).
pub struct KillSwitch {
    inner: Mutex<KillTargets>,
}

struct KillTargets {
    child: Option<(u32, Option<u64>)>,
    pid_file: Option<PathBuf>,
    exec_name: String,
    cgroup: Option<CgroupSpec>,
}

impl KillSwitch {
    /// A switch for a spawned child and (when jailed) its pid file and cgroups.
    pub fn new(child_pid: u32, plan: &LaunchPlan) -> Self {
        Self {
            inner: Mutex::new(KillTargets {
                child: Some((child_pid, process_start_time(child_pid))),
                pid_file: plan.pid_file.clone(),
                exec_name: plan.exec_name.clone(),
                cgroup: plan.cgroup.clone(),
            }),
        }
    }

    /// A switch from recorded parts (used when cleaning up after a crashed gateway). A `child_pid`
    /// of 0 or without a start time is never signalled.
    pub fn from_parts(child_pid: u32, child_start: Option<u64>, plan: &LaunchPlan) -> Self {
        Self {
            inner: Mutex::new(KillTargets {
                child: if child_pid > 1 {
                    Some((child_pid, child_start))
                } else {
                    None
                },
                pid_file: plan.pid_file.clone(),
                exec_name: plan.exec_name.clone(),
                cgroup: plan.cgroup.clone(),
            }),
        }
    }

    /// Kills everything.
    pub fn fire(&self) {
        let t = self.inner.lock().unwrap_or_else(|p| p.into_inner());
        if let Some(c) = &t.cgroup {
            for d in discover_cgroup_dirs(c) {
                kill_cgroup(&d);
            }
        }
        if let Some(pf) = &t.pid_file {
            if let Some(pid) = std::fs::read_to_string(pf)
                .ok()
                .and_then(|s| s.trim().parse::<u32>().ok())
            {
                if comm_matches(pid, &t.exec_name) {
                    kill_pid(pid);
                }
            }
        }
        if let Some((pid, start)) = t.child {
            if process_start_time(pid) == start && start.is_some() {
                kill_group(pid);
                kill_pid(pid);
            }
        }
    }

    /// Forgets the child (after it was reaped, so a recycled pid is never signalled).
    pub fn disarm_child(&self) {
        self.inner.lock().unwrap_or_else(|p| p.into_inner()).child = None;
    }
}

/// A short random token for names that must not collide.
pub fn random_token() -> String {
    let mut b = [0u8; 6];
    let _ = getrandom::fill(&mut b);
    to_hex(&b)
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;
    use crate::host::config::{GuestImage, MicroVmConfig};
    use std::os::unix::fs::PermissionsExt;

    fn cfg(jail: JailMode) -> (tempfile::TempDir, MicroVmConfig) {
        let d = tempfile::tempdir().unwrap();
        for f in ["vmlinux", "rootfs.ext4", "initrd"] {
            let p = d.path().join(f);
            std::fs::write(&p, b"x").unwrap();
            std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o644)).unwrap();
        }
        let mut img = GuestImage::new(d.path().join("vmlinux"), d.path().join("rootfs.ext4"));
        img.initrd = Some(d.path().join("initrd"));
        let c = MicroVmConfig::new(d.path().join("state"), img, jail);
        (d, c)
    }

    fn jail() -> JailMode {
        let mut j = JailConfig::new(
            "/opt/fc/jailer",
            "/opt/fc/firecracker-v1.17.0",
            "/srv/jailer",
            10042,
            10042,
        );
        j.netns = Some("/var/run/netns/tc-x".into());
        JailMode::Jailer(j)
    }

    fn args(p: &LaunchPlan) -> Vec<String> {
        p.args
            .iter()
            .map(|a| a.to_string_lossy().into_owned())
            .collect()
    }

    #[test]
    fn the_jailer_command_line_is_exactly_this() {
        let (_d, c) = cfg(jail());
        let p = build_plan(
            &c,
            "cmp_0123456789abcdef0123456789abcdef",
            Path::new("/state/x"),
            vec![1],
            Path::new("/unused"),
        )
        .unwrap();
        assert_eq!(p.program, Path::new("/opt/fc/jailer"));
        let a = args(&p);
        let expect: Vec<String> = [
            "--id",
            "cmp-0123456789abcdef0123456789abcdef",
            "--exec-file",
            "/opt/fc/firecracker-v1.17.0",
            "--uid",
            "10042",
            "--gid",
            "10042",
            "--chroot-base-dir",
            "/srv/jailer",
            "--cgroup-version",
            "2",
            "--parent-cgroup",
            "firecracker-v1.17.0",
            "--cgroup",
            "cpu.max=200000 100000",
            "--cgroup",
            "memory.max=2415919104",
            "--cgroup",
            "pids.max=256",
            "--resource-limit",
            "no-file=2048",
            "--resource-limit",
            "fsize=67108864",
            "--netns",
            "/var/run/netns/tc-x",
            "--new-pid-ns",
            "--",
        ]
        .iter()
        .map(ToString::to_string)
        .collect();
        assert_eq!(a, expect);
        assert!(!a.contains(&"--no-seccomp".to_string()), "seccomp stays on");
        assert!(
            !a.contains(&"--daemonize".to_string()),
            "the gateway must keep the process"
        );
    }

    #[test]
    fn cgroup_v1_uses_v1_file_names() {
        let mut j = match jail() {
            JailMode::Jailer(j) => j,
            JailMode::Unjailed => unreachable!(),
        };
        j.cgroup_version = CgroupVersion::V1;
        let (_d, c) = cfg(JailMode::Jailer(j));
        let p = build_plan(
            &c,
            "cmp_00000000000000000000000000000001",
            Path::new("/s"),
            vec![],
            Path::new("/x"),
        )
        .unwrap();
        let a = args(&p).join(" ");
        for k in [
            "cpu.cfs_period_us=100000",
            "cpu.cfs_quota_us=200000",
            "memory.limit_in_bytes=2415919104",
            "pids.max=256",
            "--cgroup-version 1",
        ] {
            assert!(a.contains(k), "{k}: {a}");
        }
    }

    #[test]
    fn legacy_seccomp_level_is_only_passed_when_asked_for() {
        let mut j = match jail() {
            JailMode::Jailer(j) => j,
            JailMode::Unjailed => unreachable!(),
        };
        j.seccomp = SeccompMode::LegacyLevel2;
        let (_d, c) = cfg(JailMode::Jailer(j));
        let p = build_plan(
            &c,
            "cmp_00000000000000000000000000000001",
            Path::new("/s"),
            vec![],
            Path::new("/x"),
        )
        .unwrap();
        let a = args(&p);
        assert_eq!(&a[a.len() - 3..], ["--", "--seccomp-level", "2"]);
    }

    #[test]
    fn the_chroot_layout_and_staging() {
        let (_d, c) = cfg(jail());
        let p = build_plan(
            &c,
            "cmp_00000000000000000000000000000001",
            Path::new("/state/x"),
            vec![9, 9],
            Path::new("/x"),
        )
        .unwrap();
        let root =
            Path::new("/srv/jailer/firecracker-v1.17.0/cmp-00000000000000000000000000000001/root");
        assert_eq!(p.host.api_sock, root.join("run/firecracker.socket"));
        assert_eq!(p.host.vsock_uds, root.join("v.sock"));
        assert_eq!(p.vmm.kernel, "/vmlinux");
        assert_eq!(p.vmm.rootfs, "/rootfs.img");
        assert_eq!(p.vmm.cfg, "/cfg.img");
        assert_eq!(p.vmm.vsock, "/v.sock");
        assert_eq!(p.vmm.initrd.as_deref(), Some("/initrd.img"));
        assert_eq!(
            p.pid_file.as_deref(),
            Some(root.join("firecracker-v1.17.0.pid").as_path())
        );
        // Shared images are linked, never chowned; the per-VM drive is created 0400 for the VMM user.
        let by = |n: &str| p.stage.iter().find(|s| s.dest.ends_with(n)).unwrap();
        assert!(matches!(by("vmlinux").kind, StageKind::Link(_)) && by("vmlinux").owner.is_none());
        assert!(
            matches!(by("rootfs.img").kind, StageKind::Link(_)) && by("rootfs.img").owner.is_none()
        );
        assert_eq!(by("cfg.img").mode, 0o400);
        assert_eq!(by("cfg.img").owner, Some((10042, 10042)));
        assert_eq!(by("cfg.img").kind, StageKind::Create(vec![9, 9]));
        assert!(p.remove_dirs[0].ends_with("cmp-00000000000000000000000000000001"));
        assert_eq!(p.cgroup.as_ref().unwrap().parent, "firecracker-v1.17.0");
        assert!(p.jailed);
    }

    #[test]
    fn the_unjailed_plan_says_so_and_stays_in_the_state_dir() {
        let (_d, c) = cfg(JailMode::Unjailed);
        let p = build_plan(
            &c,
            "cmp_00000000000000000000000000000001",
            Path::new("/state/x"),
            vec![],
            Path::new("/usr/bin/firecracker"),
        )
        .unwrap();
        assert!(!p.jailed && p.cgroup.is_none() && p.pid_file.is_none());
        assert_eq!(p.program, Path::new("/usr/bin/firecracker"));
        assert_eq!(p.host.api_sock, Path::new("/state/x/api.sock"));
        assert_eq!(p.host.vsock_uds, Path::new("/state/x/v.sock"));
        assert!(p.vmm.cfg.starts_with("/state/x/"));
    }

    #[test]
    fn bad_ids_cannot_become_jail_ids() {
        assert_eq!(jail_id("cmp_abc").unwrap(), "cmp-abc");
        for bad in ["", "../x", "a b", "a/b", &"a".repeat(65)] {
            assert!(jail_id(bad).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn staging_creates_links_and_a_private_config_drive_and_refuses_reuse() {
        let (d, c) = cfg(JailMode::Unjailed);
        let state = d.path().join("st");
        std::fs::create_dir(&state).unwrap();
        let mut p = build_plan(
            &c,
            "cmp_00000000000000000000000000000001",
            &state,
            vec![7; 10],
            Path::new("/x"),
        )
        .unwrap();
        // Add a linked item and a directory to exercise every branch.
        p.mkdirs.push((state.join("jail"), 0o700));
        p.stage.push(StageItem {
            dest: state.join("jail/vmlinux"),
            kind: StageKind::Link(c.image.kernel.clone()),
            mode: 0,
            owner: None,
        });
        stage(&p).unwrap();
        let cfgp = state.join("cfg.img");
        assert_eq!(std::fs::read(&cfgp).unwrap(), vec![7; 10]);
        assert_eq!(
            std::fs::metadata(&cfgp).unwrap().permissions().mode() & 0o777,
            0o400
        );
        use std::os::unix::fs::MetadataExt;
        assert_eq!(
            std::fs::metadata(state.join("jail/vmlinux")).unwrap().ino(),
            std::fs::metadata(&c.image.kernel).unwrap().ino(),
            "a hard link, not a copy"
        );
        assert_eq!(
            std::fs::metadata(state.join("jail"))
                .unwrap()
                .permissions()
                .mode()
                & 0o777,
            0o700
        );
        // Re-staging the same plan must fail instead of overwriting anything.
        assert!(stage(&p).is_err());
    }

    #[test]
    fn cgroup_discovery_and_removal_on_a_fake_hierarchy() {
        let d = tempfile::tempdir().unwrap();
        let spec = CgroupSpec {
            root: d.path().to_path_buf(),
            version: CgroupVersion::V1,
            parent: "fc".into(),
            id: "j1".into(),
        };
        for ctl in ["cpu", "memory", "pids"] {
            std::fs::create_dir_all(d.path().join(ctl).join("fc").join("j1")).unwrap();
        }
        std::fs::create_dir_all(d.path().join("cpu/fc/other")).unwrap();
        let found = discover_cgroup_dirs(&spec);
        assert_eq!(found.len(), 3);
        assert!(found.iter().all(|p| p.ends_with("fc/j1")));
        // On a plain directory tree the kernel's emptiness rule does not apply, so rmdir succeeds.
        assert!(remove_cgroups(&spec, Duration::from_millis(200)));
        assert!(discover_cgroup_dirs(&spec).is_empty());
        assert!(
            d.path().join("cpu/fc/other").exists(),
            "siblings are left alone"
        );
        let v2 = CgroupSpec {
            version: CgroupVersion::V2,
            root: d.path().to_path_buf(),
            parent: "fc".into(),
            id: "j2".into(),
        };
        assert!(discover_cgroup_dirs(&v2).is_empty());
        std::fs::create_dir_all(d.path().join("fc/j2")).unwrap();
        assert_eq!(discover_cgroup_dirs(&v2).len(), 1);
    }

    #[test]
    fn kill_cgroup_signals_each_listed_pid_but_never_pid_one() {
        let d = tempfile::tempdir().unwrap();
        let mut child = std::process::Command::new("sleep")
            .arg("30")
            .spawn()
            .unwrap();
        std::fs::write(
            d.path().join("cgroup.procs"),
            format!("1\n{}\nnot-a-pid\n", child.id()),
        )
        .unwrap();
        kill_cgroup(d.path());
        let st = child.wait().unwrap();
        use std::os::unix::process::ExitStatusExt;
        assert_eq!(st.signal(), Some(9));
    }
}
