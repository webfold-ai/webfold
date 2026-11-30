//! cgroup limits and containment for the process tier, when the host lets the gateway have them.
//!
//! One cgroup per Computer, named `computer-<id>`, holds Xvfb and every workload. The child
//! moves itself into it in `pre_exec` (a write of `0` to `cgroup.procs` through a descriptor opened
//! by the parent), so there is no window in which it runs outside the limits.
//!
//! What it gives, beyond rlimits: a **per-Computer** memory ceiling (`memory.max`), process count
//! (`pids.max`; `RLIMIT_NPROC` is per uid and root ignores it), CPU share (`cpu.max`), and a
//! kill switch that reaches processes that left the process group (`setsid`) or were
//! re-parented, which the process-group kill cannot.
//!
//! ## Layouts
//!
//! * **v2** (unified): `<base>/computer-<id>/{memory.max,pids.max,cpu.max,cgroup.procs}`. `<base>`
//!   is the operator's delegated, process-free cgroup ([`CgroupHost::root`]) or, without one,
//!   the gateway's own cgroup. The controllers must be enabled in `<base>/cgroup.subtree_control`;
//!   the module writes `+memory +pids +cpu` for the ones it needs, which the kernel refuses
//!   (`EBUSY`) while `<base>` itself contains processes: give the gateway an empty delegated
//!   subtree (systemd: `Delegate=yes` on a slice the gateway is not inside, or a leaf cgroup for
//!   the gateway beside it). When `<base>` is a non-root cgroup that holds processes, the module
//!   does not touch its controllers at all (enabling even the threaded `pids` controller there
//!   makes every child "domain invalid", which refuses processes with `EOPNOTSUPP` in the forked
//!   child) and reports `CgroupNotDelegated` for each wanted limit: `best_effort` runs without
//!   cgroup limits, `required` refuses before any process exists. A created child whose
//!   `cgroup.type` says "invalid" is removed and reported the same way.
//! * **v1** (legacy, also the hybrid layout): one directory per controller under its own mount,
//!   `memory.limit_in_bytes`, `pids.max`, `cpu.cfs_quota_us`. v1 has no "no internal process" rule,
//!   so the gateway's own cgroup is used as the parent.
//!
//! v2 is preferred when its parent offers every controller that is needed; otherwise v1 is tried;
//! otherwise whichever offers more is used and the rest is reported as not enforced.
//!
//! Everything that is not applied is a [`NotEnforced`] entry with a stable code; under `Required`
//! any entry refuses the Computer before a process exists.

use crate::enforcement::{
    ControlReport, EnforceMode, EnforcementState, GapCode, HardeningRefusal, NotEnforced,
};
use crate::kernel_caps::errno_text;
use std::collections::BTreeMap;
use std::fs::{self, File};
use std::io::{self, Write};
use std::os::unix::fs::DirBuilderExt;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

/// CFS period used for `cpu.max` / `cpu.cfs_period_us`.
const CPU_PERIOD_US: u64 = 100_000;

/// Limits applied to the cgroup of a Computer. `None` leaves that resource alone.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CgroupLimits {
    /// `memory.max` in bytes (v1: `memory.limit_in_bytes`). Exceeding it OOM-kills inside the
    /// cgroup only.
    pub memory_max_bytes: Option<u64>,
    /// `pids.max`: processes and threads of the whole Computer.
    pub pids_max: Option<u64>,
    /// `cpu.max` as a percentage of one CPU (100 = one core, 250 = two and a half).
    pub cpu_percent: Option<u32>,
}

impl Default for CgroupLimits {
    fn default() -> Self {
        Self {
            memory_max_bytes: Some(4 << 30),
            pids_max: Some(2048),
            cpu_percent: None,
        }
    }
}

/// The cgroup policy of a Computer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CgroupPolicy {
    /// Off, best effort (use what the host delegates, report what it does not) or required.
    pub mode: EnforceMode,
    /// What to limit.
    pub limits: CgroupLimits,
}

impl Default for CgroupPolicy {
    fn default() -> Self {
        Self {
            mode: EnforceMode::BestEffort,
            limits: CgroupLimits::default(),
        }
    }
}

/// Where the host's cgroup facts are read from (overridable for tests).
#[derive(Clone, Debug)]
pub struct CgroupHost {
    /// `/proc/self/cgroup`.
    pub proc_self_cgroup: PathBuf,
    /// `/proc/self/mountinfo`.
    pub mountinfo: PathBuf,
    /// A delegated, process-free v2 parent cgroup directory to use instead of the gateway's own.
    pub root: Option<PathBuf>,
}

impl Default for CgroupHost {
    fn default() -> Self {
        Self {
            proc_self_cgroup: PathBuf::from("/proc/self/cgroup"),
            mountinfo: PathBuf::from("/proc/self/mountinfo"),
            root: None,
        }
    }
}

/// The file operations the module needs. The real one is `std::fs`; tests script a kernel.
pub(crate) trait CgFs: Send + Sync {
    fn read(&self, p: &Path) -> io::Result<String>;
    fn write(&self, p: &Path, s: &str) -> io::Result<()>;
    fn mkdir(&self, p: &Path) -> io::Result<()>;
    fn rmdir(&self, p: &Path) -> io::Result<()>;
    fn exists(&self, p: &Path) -> bool;
    /// Opens `cgroup.procs` of a cgroup for writing, for the `pre_exec` placement.
    fn open_procs(&self, dir: &Path) -> io::Result<File>;
}

pub(crate) struct RealFs;

impl CgFs for RealFs {
    fn read(&self, p: &Path) -> io::Result<String> {
        fs::read_to_string(p)
    }
    fn write(&self, p: &Path, s: &str) -> io::Result<()> {
        // A cgroup control file wants one write(2) of the whole value.
        let mut f = fs::OpenOptions::new().write(true).open(p)?;
        f.write_all(s.as_bytes())
    }
    fn mkdir(&self, p: &Path) -> io::Result<()> {
        fs::DirBuilder::new().mode(0o755).create(p)
    }
    fn rmdir(&self, p: &Path) -> io::Result<()> {
        fs::remove_dir(p)
    }
    fn exists(&self, p: &Path) -> bool {
        p.exists()
    }
    fn open_procs(&self, dir: &Path) -> io::Result<File> {
        fs::OpenOptions::new()
            .write(true)
            .open(dir.join("cgroup.procs"))
    }
}

// ---- discovery -------------------------------------------------------------------------------

#[derive(Clone, Debug, PartialEq, Eq)]
struct V1Mount {
    mountpoint: PathBuf,
    root: String,
    controllers: Vec<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct Hierarchies {
    /// The v2 mount point, if any.
    v2_mount: Option<PathBuf>,
    /// This process's v2 path (`0::/path`).
    v2_path: Option<String>,
    v1_mounts: Vec<V1Mount>,
    /// controller -> this process's path in that v1 hierarchy.
    v1_paths: BTreeMap<String, String>,
}

fn parse_mountinfo(text: &str, out: &mut Hierarchies) {
    for line in text.lines() {
        let Some((left, right)) = line.split_once(" - ") else {
            continue;
        };
        let l: Vec<&str> = left.split_whitespace().collect();
        let r: Vec<&str> = right.split_whitespace().collect();
        if l.len() < 5 || r.len() < 3 {
            continue;
        }
        let (root, mountpoint, fstype, superopts) = (l[3], l[4], r[0], r[2]);
        match fstype {
            "cgroup2" => {
                if out.v2_mount.is_none() {
                    out.v2_mount = Some(PathBuf::from(unescape(mountpoint)));
                }
            }
            "cgroup" => out.v1_mounts.push(V1Mount {
                mountpoint: PathBuf::from(unescape(mountpoint)),
                root: unescape(root),
                controllers: superopts
                    .split(',')
                    .filter(|o| !matches!(*o, "rw" | "ro") && !o.contains('='))
                    .map(str::to_string)
                    .collect(),
            }),
            _ => {}
        }
    }
}

/// mountinfo escapes space, tab, newline and backslash as octal.
fn unescape(s: &str) -> String {
    s.replace("\\040", " ")
        .replace("\\011", "\t")
        .replace("\\012", "\n")
        .replace("\\134", "\\")
}

fn parse_proc_cgroup(text: &str, out: &mut Hierarchies) {
    for line in text.lines() {
        let mut it = line.splitn(3, ':');
        let (Some(_id), Some(ctrls), Some(path)) = (it.next(), it.next(), it.next()) else {
            continue;
        };
        if ctrls.is_empty() {
            out.v2_path = Some(path.to_string());
        } else {
            for c in ctrls.split(',') {
                out.v1_paths.insert(c.to_string(), path.to_string());
            }
        }
    }
}

fn discover(host: &CgroupHost, fs: &dyn CgFs) -> Hierarchies {
    let mut h = Hierarchies::default();
    if let Ok(t) = fs.read(&host.mountinfo) {
        parse_mountinfo(&t, &mut h);
    }
    if let Ok(t) = fs.read(&host.proc_self_cgroup) {
        parse_proc_cgroup(&t, &mut h);
    }
    h
}

/// `mount.join(path - root)`, the directory of cgroup `path` in a mount whose own root is `root`.
fn dir_in_mount(mount: &Path, root: &str, path: &str) -> Option<PathBuf> {
    let rel = if root == "/" {
        path.trim_start_matches('/')
    } else {
        path.strip_prefix(root)?.trim_start_matches('/')
    };
    Some(if rel.is_empty() {
        mount.to_path_buf()
    } else {
        mount.join(rel)
    })
}

// ---- the plan --------------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Res {
    Memory,
    Pids,
    Cpu,
}

impl Res {
    fn v2_name(self) -> &'static str {
        match self {
            Res::Memory => "memory",
            Res::Pids => "pids",
            Res::Cpu => "cpu",
        }
    }
    fn control(self) -> String {
        format!("cgroup.{}", self.v2_name())
    }
}

fn wanted(l: &CgroupLimits) -> Vec<Res> {
    let mut w = Vec::new();
    if l.memory_max_bytes.is_some() {
        w.push(Res::Memory);
    }
    if l.pids_max.is_some() {
        w.push(Res::Pids);
    }
    if l.cpu_percent.is_some() {
        w.push(Res::Cpu);
    }
    w
}

/// A control file to write and the value it must read back as.
struct Setting {
    res: Res,
    file: &'static str,
    value: String,
    /// Reading back may give a larger, page-rounded number (v1 memory).
    rounded: bool,
    /// A failure is not a gap (swap accounting may not exist).
    optional: bool,
}

fn settings(layout: Layout, l: &CgroupLimits) -> Vec<Setting> {
    let mut s = Vec::new();
    if let Some(m) = l.memory_max_bytes {
        match layout {
            Layout::V2 => {
                s.push(Setting {
                    res: Res::Memory,
                    file: "memory.max",
                    value: m.to_string(),
                    rounded: false,
                    optional: false,
                });
                s.push(Setting {
                    res: Res::Memory,
                    file: "memory.swap.max",
                    value: "0".into(),
                    rounded: false,
                    optional: true,
                });
                s.push(Setting {
                    res: Res::Memory,
                    file: "memory.oom.group",
                    value: "1".into(),
                    rounded: false,
                    optional: true,
                });
            }
            Layout::V1 => {
                s.push(Setting {
                    res: Res::Memory,
                    file: "memory.limit_in_bytes",
                    value: m.to_string(),
                    rounded: true,
                    optional: false,
                });
            }
        }
    }
    if let Some(p) = l.pids_max {
        s.push(Setting {
            res: Res::Pids,
            file: "pids.max",
            value: p.to_string(),
            rounded: false,
            optional: false,
        });
    }
    if let Some(pc) = l.cpu_percent {
        let quota = u64::from(pc) * CPU_PERIOD_US / 100;
        match layout {
            Layout::V2 => s.push(Setting {
                res: Res::Cpu,
                file: "cpu.max",
                value: format!("{quota} {CPU_PERIOD_US}"),
                rounded: false,
                optional: false,
            }),
            Layout::V1 => {
                s.push(Setting {
                    res: Res::Cpu,
                    file: "cpu.cfs_period_us",
                    value: CPU_PERIOD_US.to_string(),
                    rounded: false,
                    optional: false,
                });
                s.push(Setting {
                    res: Res::Cpu,
                    file: "cpu.cfs_quota_us",
                    value: quota.to_string(),
                    rounded: false,
                    optional: false,
                });
            }
        }
    }
    s
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Layout {
    V2,
    V1,
}

impl Layout {
    fn name(self) -> &'static str {
        match self {
            Layout::V2 => "v2",
            Layout::V1 => "v1",
        }
    }
}

/// A live per-Computer cgroup (one directory in v2, one per controller in v1).
pub(crate) struct Cgroup {
    layout: Layout,
    dirs: Vec<PathBuf>,
    procs: Arc<Vec<File>>,
    fs: Arc<dyn CgFs>,
}

/// What [`setup`] produced.
pub(crate) struct CgroupSetup {
    pub cgroup: Option<Cgroup>,
    pub report: ControlReport,
    pub layout: &'static str,
}

fn off_report() -> CgroupSetup {
    CgroupSetup {
        cgroup: None,
        report: ControlReport::off("cgroup"),
        layout: "none",
    }
}

fn gap(res: Res, code: GapCode, detail: impl Into<String>) -> NotEnforced {
    NotEnforced::new(res.control(), code, detail)
}

/// Candidate base directories for the chosen layout and the resources each offers.
struct Candidate {
    layout: Layout,
    /// (resource, base directory) it can serve.
    serves: Vec<(Res, PathBuf)>,
    /// Why it cannot serve the others.
    misses: Vec<NotEnforced>,
}

fn v2_candidate(
    h: &Hierarchies,
    host: &CgroupHost,
    want: &[Res],
    fs: &dyn CgFs,
) -> Option<Candidate> {
    let mount = h.v2_mount.as_ref()?;
    let base = match (&host.root, &h.v2_path) {
        (Some(r), _) => r.clone(),
        (None, Some(p)) => dir_in_mount(mount, "/", p)?,
        (None, None) => return None,
    };
    let available: Vec<String> = fs
        .read(&base.join("cgroup.controllers"))
        .map(|t| t.split_whitespace().map(str::to_string).collect())
        .unwrap_or_default();
    let mut c = Candidate {
        layout: Layout::V2,
        serves: Vec::new(),
        misses: Vec::new(),
    };
    for r in want {
        if available.iter().any(|a| a == r.v2_name()) {
            c.serves.push((*r, base.clone()));
        } else {
            c.misses.push(gap(
                *r,
                GapCode::CgroupControllerMissing,
                format!(
                    "the {} controller is not available in the cgroup v2 parent {} (controllers: {})",
                    r.v2_name(),
                    base.display(),
                    if available.is_empty() { "none".to_string() } else { available.join(" ") }
                ),
            ));
        }
    }
    Some(c)
}

fn v1_candidate(h: &Hierarchies, want: &[Res]) -> Option<Candidate> {
    if h.v1_mounts.is_empty() {
        return None;
    }
    let mut c = Candidate {
        layout: Layout::V1,
        serves: Vec::new(),
        misses: Vec::new(),
    };
    for r in want {
        let ctrl = r.v2_name();
        let served = h
            .v1_mounts
            .iter()
            .find(|m| m.controllers.iter().any(|x| x == ctrl))
            .and_then(|m| {
                let p = h.v1_paths.get(ctrl)?;
                dir_in_mount(&m.mountpoint, &m.root, p)
            });
        match served {
            Some(dir) => c.serves.push((*r, dir)),
            None => c.misses.push(gap(
                *r,
                GapCode::CgroupControllerMissing,
                format!("no cgroup v1 hierarchy with the {ctrl} controller is mounted"),
            )),
        }
    }
    Some(c)
}

fn io_gap(res: Res, what: &str, e: &io::Error) -> NotEnforced {
    let errno = e.raw_os_error();
    let code = match errno {
        Some(libc::EACCES | libc::EPERM | libc::EROFS | libc::EBUSY) => GapCode::CgroupNotDelegated,
        _ => GapCode::CgroupWriteFailed,
    };
    let mut detail = format!(
        "{what}: {}",
        errno.map_or_else(|| e.to_string(), errno_text)
    );
    if errno == Some(libc::EBUSY) {
        detail.push_str(
            " (a cgroup v2 parent with processes cannot delegate controllers: use an empty \
             delegated cgroup as the parent)",
        );
    }
    gap(res, code, detail)
}

fn read_back_ok(have: &str, want: &str, rounded: bool) -> bool {
    let have = have.trim();
    if have == want {
        return true;
    }
    if rounded {
        if let (Ok(h), Ok(w)) = (have.parse::<u64>(), want.parse::<u64>()) {
            return h >= w && h - w < (1 << 20);
        }
    }
    false
}

/// Creates the cgroup for `name` and applies the limits. Never starts a process.
///
/// `Required` returns a refusal (the directories created so far are removed) if anything wanted is
/// not applied. `BestEffort` returns whatever was applied and lists the rest.
pub(crate) fn setup(
    policy: &CgroupPolicy,
    host: &CgroupHost,
    fs: &Arc<dyn CgFs>,
    name: &str,
) -> Result<CgroupSetup, HardeningRefusal> {
    let want = wanted(&policy.limits);
    if policy.mode == EnforceMode::Off || want.is_empty() {
        return Ok(off_report());
    }
    let h = discover(host, fs.as_ref());
    let v2 = v2_candidate(&h, host, &want, fs.as_ref());
    let v1 = v1_candidate(&h, &want);
    let chosen = match (v2, v1) {
        (Some(a), Some(b)) => {
            // Prefer v2 when it serves everything; otherwise the one that serves more.
            if a.serves.len() == want.len() || a.serves.len() >= b.serves.len() {
                a
            } else {
                b
            }
        }
        (Some(a), None) => a,
        (None, Some(b)) => b,
        (None, None) => {
            let gaps = vec![NotEnforced::new(
                "cgroup",
                GapCode::CgroupUnavailable,
                "no cgroup hierarchy is mounted or readable",
            )];
            return unavailable(policy.mode, gaps);
        }
    };
    let mut gaps = chosen.misses.clone();
    let layout = chosen.layout;
    let mut dirs: Vec<PathBuf> = Vec::new();
    let mut procs: Vec<File> = Vec::new();
    let mut enforced: Vec<String> = vec![format!("layout={}", layout.name())];
    let mut applied: Vec<Res> = Vec::new();
    let all_settings = settings(layout, &policy.limits);
    let abort = |dirs: &[PathBuf], fs: &Arc<dyn CgFs>| {
        for d in dirs {
            let _ = fs.rmdir(d);
        }
    };

    match layout {
        Layout::V2 => {
            let Some((_, base)) = chosen.serves.first() else {
                return unavailable(policy.mode, gaps);
            };
            // Enable the controllers in the parent.
            let enabled: Vec<String> = fs
                .read(&base.join("cgroup.subtree_control"))
                .map(|t| t.split_whitespace().map(str::to_string).collect())
                .unwrap_or_default();
            let mut usable: Vec<Res> = Vec::new();
            // The "no internal processes" rule. A non-root cgroup that holds processes cannot hand
            // domain controllers (memory, cpu) to its children (EBUSY), and handing it only the
            // threaded `pids` controller makes every child a "domain invalid" cgroup that refuses
            // processes (EOPNOTSUPP at the `cgroup.procs` write, i.e. in the child, after the fork).
            // So the controllers are not touched at all in that case: the reason is reported while
            // there is still time to refuse or degrade. The root cgroup is exempt from the rule.
            let populated = h.v2_mount.as_ref().is_some_and(|m| m != base)
                && fs
                    .read(&base.join("cgroup.procs"))
                    .is_ok_and(|t| !t.trim().is_empty());
            for (res, _) in &chosen.serves {
                if enabled.iter().any(|e| e == res.v2_name()) {
                    usable.push(*res);
                    continue;
                }
                if populated {
                    gaps.push(gap(
                        *res,
                        GapCode::CgroupNotDelegated,
                        format!(
                            "{} holds processes of its own (the gateway), and a cgroup v2 parent \
                             with processes cannot delegate controllers (EBUSY, or children that \
                             cannot take processes): use an empty delegated cgroup as the parent \
                             (systemd: Delegate=yes on a slice the gateway is not inside)",
                            base.display()
                        ),
                    ));
                    continue;
                }
                match fs.write(
                    &base.join("cgroup.subtree_control"),
                    &format!("+{}", res.v2_name()),
                ) {
                    Ok(()) => usable.push(*res),
                    Err(e) => gaps.push(io_gap(
                        *res,
                        &format!("enabling {} in {}", res.v2_name(), base.display()),
                        &e,
                    )),
                }
            }
            let Some(first) = usable.first().copied() else {
                return unavailable(policy.mode, gaps);
            };
            let dir = base.join(name);
            if let Err(e) = fs.mkdir(&dir) {
                gaps.push(io_gap(first, &format!("creating {}", dir.display()), &e));
                return unavailable(policy.mode, gaps);
            }
            // Whatever the parent's state, a child that cannot take a process is useless: the write
            // would fail in the forked child. The kernel says so in `cgroup.type`.
            if fs
                .read(&dir.join("cgroup.type"))
                .is_ok_and(|t| t.trim().contains("invalid"))
            {
                let _ = fs.rmdir(&dir);
                gaps.push(gap(
                    first,
                    GapCode::CgroupNotDelegated,
                    format!(
                        "{} cannot hold processes (cgroup.type is \"domain invalid\": its parent \
                         has processes and delegated a threaded controller); use an empty \
                         delegated cgroup as the parent",
                        dir.display()
                    ),
                ));
                return unavailable(policy.mode, gaps);
            }
            dirs.push(dir.clone());
            for res in usable {
                match apply_res(fs.as_ref(), &dir, res, &all_settings) {
                    Ok(mut facts) => {
                        enforced.append(&mut facts);
                        applied.push(res);
                    }
                    Err(mut g) => gaps.append(&mut g),
                }
            }
        }
        Layout::V1 => {
            for (res, base) in &chosen.serves {
                let dir = base.join(name);
                if let Err(e) = fs.mkdir(&dir) {
                    gaps.push(io_gap(*res, &format!("creating {}", dir.display()), &e));
                    continue;
                }
                dirs.push(dir.clone());
                match apply_res(fs.as_ref(), &dir, *res, &all_settings) {
                    Ok(mut facts) => {
                        enforced.append(&mut facts);
                        applied.push(*res);
                    }
                    Err(mut g) => gaps.append(&mut g),
                }
            }
        }
    }

    // Placement: the child writes its own pid into every directory's cgroup.procs.
    if !applied.is_empty() {
        for d in &dirs {
            match fs.open_procs(d) {
                Ok(f) => procs.push(f),
                Err(e) => {
                    gaps.push(io_gap(
                        applied[0],
                        &format!("opening {}/cgroup.procs", d.display()),
                        &e,
                    ));
                    applied.clear();
                    break;
                }
            }
        }
    }
    if applied.is_empty() {
        abort(&dirs, fs);
        return unavailable(policy.mode, gaps);
    }
    // Resources whose directory could not take the process are not applied.
    let missing: Vec<Res> = want
        .iter()
        .copied()
        .filter(|r| !applied.contains(r))
        .collect();
    for r in &missing {
        if !gaps.iter().any(|g| g.control == r.control()) {
            gaps.push(gap(
                *r,
                GapCode::CgroupWriteFailed,
                "the limit was not applied",
            ));
        }
    }
    if policy.mode == EnforceMode::Required && !gaps.is_empty() {
        abort(&dirs, fs);
        return Err(HardeningRefusal { gaps });
    }
    let state = if gaps.is_empty() {
        EnforcementState::Enforced
    } else {
        EnforcementState::Partial
    };
    Ok(CgroupSetup {
        cgroup: Some(Cgroup {
            layout,
            dirs,
            procs: Arc::new(procs),
            fs: fs.clone(),
        }),
        report: ControlReport {
            mode: policy.mode,
            state,
            enforced,
            gaps,
        },
        layout: layout.name(),
    })
}

fn unavailable(mode: EnforceMode, gaps: Vec<NotEnforced>) -> Result<CgroupSetup, HardeningRefusal> {
    if mode == EnforceMode::Required {
        return Err(HardeningRefusal { gaps });
    }
    Ok(CgroupSetup {
        cgroup: None,
        report: ControlReport {
            mode,
            state: EnforcementState::Unavailable,
            enforced: Vec::new(),
            gaps,
        },
        layout: "none",
    })
}

/// Applies every setting of one resource in `dir`. Either all the non-optional ones read back as
/// written (and the facts to report are returned) or none is claimed.
fn apply_res(
    fs: &dyn CgFs,
    dir: &Path,
    res: Res,
    all: &[Setting],
) -> Result<Vec<String>, Vec<NotEnforced>> {
    let mut facts = Vec::new();
    let mut gaps = Vec::new();
    for s in all.iter().filter(|s| s.res == res) {
        match apply_one(fs, dir, s) {
            Ok(()) if !s.optional => facts.push(format!("{}={}", s.file, s.value)),
            Ok(()) => {}
            Err(_) if s.optional => {}
            Err(g) => gaps.push(g),
        }
    }
    if gaps.is_empty() {
        Ok(facts)
    } else {
        Err(gaps)
    }
}

fn apply_one(fs: &dyn CgFs, dir: &Path, s: &Setting) -> Result<(), NotEnforced> {
    let path = dir.join(s.file);
    fs.write(&path, &s.value).map_err(|e| {
        io_gap(
            s.res,
            &format!("writing {} to {}", s.value, path.display()),
            &e,
        )
    })?;
    // Trust the kernel's answer, not our write.
    let have = fs
        .read(&path)
        .map_err(|e| io_gap(s.res, &format!("reading back {}", path.display()), &e))?;
    if read_back_ok(&have, &s.value, s.rounded) {
        Ok(())
    } else {
        Err(gap(
            s.res,
            GapCode::CgroupWriteFailed,
            format!(
                "{} reads back as {:?}, not {:?}",
                path.display(),
                have.trim(),
                s.value
            ),
        ))
    }
}

impl Cgroup {
    /// Descriptors of every `cgroup.procs` the child must write `0` to (see `harden`).
    pub(crate) fn procs(&self) -> Arc<Vec<File>> {
        self.procs.clone()
    }

    /// A handle that kills everything in the cgroup, usable from any thread without the instance.
    pub(crate) fn killer(&self) -> Arc<dyn Fn() + Send + Sync> {
        let dirs = self.dirs.clone();
        let fs = self.fs.clone();
        let layout = self.layout;
        Arc::new(move || kill_all(fs.as_ref(), &dirs, layout))
    }

    /// Kills every member and removes the directories. Idempotent; waits at most about a second.
    pub(crate) fn destroy(&self) {
        remove(self.fs.as_ref(), &self.dirs, self.layout);
    }

    /// Changes the limits of the running cgroup from `old` to `new`: a resource with a value is
    /// written (and read back, as at creation); one that had a value and now has none is set to
    /// no limit. Either every write took or the error says which did not (earlier ones stay
    /// written: the caller restores `old` by calling this again with the arguments swapped).
    pub(crate) fn update_limits(
        &self,
        old: &CgroupLimits,
        new: &CgroupLimits,
    ) -> Result<(), String> {
        let mut todo: Vec<(Setting, bool)> = settings(self.layout, new)
            .into_iter()
            .map(|s| (s, true))
            .collect();
        for (res, had, has) in [
            (
                Res::Memory,
                old.memory_max_bytes.is_some(),
                new.memory_max_bytes.is_some(),
            ),
            (Res::Pids, old.pids_max.is_some(), new.pids_max.is_some()),
            (
                Res::Cpu,
                old.cpu_percent.is_some(),
                new.cpu_percent.is_some(),
            ),
        ] {
            if had && !has {
                todo.extend(unlimited(self.layout, res).into_iter().map(|s| (s, false)));
            }
        }
        let mut failures = Vec::new();
        for (setting, check) in &todo {
            let mut wrote = false;
            for dir in &self.dirs {
                let path = dir.join(setting.file);
                if self.fs.read(&path).is_err() {
                    continue; // this directory does not have the control file
                }
                let r = if *check {
                    apply_one(self.fs.as_ref(), dir, setting).map_err(|g| g.detail)
                } else {
                    self.fs
                        .write(&path, &setting.value)
                        .map_err(|e| e.to_string())
                };
                match r {
                    Ok(()) => wrote = true,
                    Err(why) if !setting.optional => {
                        failures.push(format!("{}: {why}", setting.file))
                    }
                    Err(_) => wrote = true,
                }
            }
            if !wrote && !setting.optional {
                failures.push(format!("{}: no such control file", setting.file));
            }
        }
        if failures.is_empty() {
            Ok(())
        } else {
            Err(failures.join("; "))
        }
    }
}

/// The settings that remove a resource's limit.
fn unlimited(layout: Layout, res: Res) -> Vec<Setting> {
    let one = |file, value: &str| Setting {
        res,
        file,
        value: value.to_string(),
        rounded: false,
        optional: false,
    };
    match (layout, res) {
        (Layout::V2, Res::Memory) => vec![one("memory.max", "max")],
        (Layout::V1, Res::Memory) => vec![one("memory.limit_in_bytes", "-1")],
        (_, Res::Pids) => vec![one("pids.max", "max")],
        (Layout::V2, Res::Cpu) => vec![one("cpu.max", &format!("max {CPU_PERIOD_US}"))],
        (Layout::V1, Res::Cpu) => vec![one("cpu.cfs_quota_us", "-1")],
    }
}

fn pids_in(fs: &dyn CgFs, dirs: &[PathBuf]) -> Vec<u32> {
    let mut pids: Vec<u32> = dirs
        .iter()
        .filter_map(|d| fs.read(&d.join("cgroup.procs")).ok())
        .flat_map(|t| {
            t.lines()
                .filter_map(|l| l.trim().parse().ok())
                .collect::<Vec<u32>>()
        })
        .collect();
    pids.sort_unstable();
    pids.dedup();
    pids
}

fn kill_all(fs: &dyn CgFs, dirs: &[PathBuf], layout: Layout) {
    use rustix::process::{kill_process, Pid, Signal};
    if layout == Layout::V2 {
        for d in dirs {
            // cgroup.kill (Linux 5.14) is atomic: nothing can fork out of it.
            let _ = fs.write(&d.join("cgroup.kill"), "1");
        }
    }
    for _ in 0..8 {
        let pids = pids_in(fs, dirs);
        if pids.is_empty() {
            return;
        }
        for p in pids {
            if let Some(pid) = i32::try_from(p).ok().and_then(Pid::from_raw) {
                let _ = kill_process(pid, Signal::KILL);
            }
        }
        std::thread::sleep(Duration::from_millis(5));
    }
}

fn remove(fs: &dyn CgFs, dirs: &[PathBuf], layout: Layout) {
    for d in dirs {
        for _ in 0..100 {
            kill_all(fs, std::slice::from_ref(d), layout);
            match fs.rmdir(d) {
                Ok(()) => break,
                Err(e) if e.kind() == io::ErrorKind::NotFound => break,
                Err(_) => std::thread::sleep(Duration::from_millis(10)),
            }
        }
    }
}

/// Kills and removes a leftover cgroup `name` in every place `setup` might have put it.
pub(crate) fn remove_named(host: &CgroupHost, fs: &Arc<dyn CgFs>, name: &str) {
    let h = discover(host, fs.as_ref());
    let want = [Res::Memory, Res::Pids, Res::Cpu];
    let mut v2_dirs = Vec::new();
    if let Some(c) = v2_candidate(&h, host, &want, fs.as_ref()) {
        if let Some((_, base)) = c.serves.first() {
            v2_dirs.push(base.join(name));
        } else if let (Some(m), Some(p)) = (&h.v2_mount, &h.v2_path) {
            if let Some(b) = dir_in_mount(m, "/", p) {
                v2_dirs.push(b.join(name));
            }
        }
    }
    v2_dirs.retain(|d| fs.exists(d));
    remove(fs.as_ref(), &v2_dirs, Layout::V2);
    let mut v1_dirs: Vec<PathBuf> = Vec::new();
    if let Some(c) = v1_candidate(&h, &want) {
        for (_, base) in &c.serves {
            let d = base.join(name);
            if fs.exists(&d) && !v1_dirs.contains(&d) {
                v1_dirs.push(d);
            }
        }
    }
    remove(fs.as_ref(), &v1_dirs, Layout::V1);
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;
    use std::collections::{BTreeMap, BTreeSet};
    use std::sync::Mutex;

    /// A scripted kernel: directories, files, a rule for what mkdir creates, failures on demand.
    #[derive(Default)]
    struct FakeFs {
        files: Mutex<BTreeMap<PathBuf, String>>,
        dirs: Mutex<BTreeSet<PathBuf>>,
        /// (path suffix, errno): a write to a path ending with the suffix fails.
        write_fail: Mutex<Vec<(String, i32)>>,
        /// (path suffix, errno): an mkdir of a path ending with the suffix fails.
        mkdir_fail: Mutex<Vec<(String, i32)>>,
        /// Files a new cgroup directory gets, by parent directory's subtree_control.
        v1: bool,
        /// New cgroups report `cgroup.type` = "domain invalid".
        invalid_children: std::sync::atomic::AtomicBool,
    }

    impl FakeFs {
        fn put(&self, p: &str, v: &str) {
            self.files
                .lock()
                .unwrap()
                .insert(PathBuf::from(p), v.to_string());
        }
        fn get(&self, p: &str) -> Option<String> {
            self.files.lock().unwrap().get(Path::new(p)).cloned()
        }
        fn fail_write(&self, suffix: &str, errno: i32) {
            self.write_fail.lock().unwrap().push((suffix.into(), errno));
        }
        fn fail_mkdir(&self, suffix: &str, errno: i32) {
            self.mkdir_fail.lock().unwrap().push((suffix.into(), errno));
        }
    }

    impl CgFs for FakeFs {
        fn read(&self, p: &Path) -> io::Result<String> {
            self.files
                .lock()
                .unwrap()
                .get(p)
                .cloned()
                .ok_or_else(|| io::Error::from_raw_os_error(libc::ENOENT))
        }
        fn write(&self, p: &Path, s: &str) -> io::Result<()> {
            let ps = p.to_string_lossy().to_string();
            if let Some((_, e)) = self
                .write_fail
                .lock()
                .unwrap()
                .iter()
                .find(|(suf, _)| ps.ends_with(suf))
            {
                return Err(io::Error::from_raw_os_error(*e));
            }
            let mut files = self.files.lock().unwrap();
            if !files.contains_key(p) {
                return Err(io::Error::from_raw_os_error(libc::ENOENT));
            }
            if ps.ends_with("cgroup.subtree_control") {
                let cur = files[p].clone();
                let mut set: Vec<String> = cur.split_whitespace().map(String::from).collect();
                if let Some(c) = s.strip_prefix('+') {
                    set.push(c.to_string());
                }
                files.insert(p.to_path_buf(), set.join(" "));
            } else {
                files.insert(p.to_path_buf(), s.to_string());
            }
            Ok(())
        }
        fn mkdir(&self, p: &Path) -> io::Result<()> {
            let ps = p.to_string_lossy().to_string();
            if let Some((_, e)) = self
                .mkdir_fail
                .lock()
                .unwrap()
                .iter()
                .find(|(suf, _)| ps.ends_with(suf))
            {
                return Err(io::Error::from_raw_os_error(*e));
            }
            if !self.dirs.lock().unwrap().insert(p.to_path_buf()) {
                return Err(io::Error::from_raw_os_error(libc::EEXIST));
            }
            // What the kernel puts in a new cgroup.
            let parent = p.parent().unwrap().to_path_buf();
            let mut files = self.files.lock().unwrap();
            let sc = files
                .get(&parent.join("cgroup.subtree_control"))
                .cloned()
                .unwrap_or_default();
            let mut add = |f: &str, v: &str| {
                files.insert(p.join(f), v.to_string());
            };
            add("cgroup.procs", "");
            if self
                .invalid_children
                .load(std::sync::atomic::Ordering::SeqCst)
            {
                add("cgroup.type", "domain invalid");
            }
            if self.v1 {
                let pstr = p.to_string_lossy();
                if pstr.contains("/memory") {
                    add("memory.limit_in_bytes", "9223372036854771712");
                }
                if pstr.contains("/pids") {
                    add("pids.max", "max");
                }
                if pstr.contains("/cpu") {
                    add("cpu.cfs_quota_us", "-1");
                    add("cpu.cfs_period_us", "100000");
                }
            } else {
                let enabled: Vec<&str> = sc.split_whitespace().collect();
                if enabled.contains(&"memory") {
                    add("memory.max", "max");
                    add("memory.swap.max", "max");
                    add("memory.oom.group", "0");
                }
                if enabled.contains(&"pids") {
                    add("pids.max", "max");
                }
                if enabled.contains(&"cpu") {
                    add("cpu.max", "max 100000");
                }
                add("cgroup.kill", "");
            }
            Ok(())
        }
        fn rmdir(&self, p: &Path) -> io::Result<()> {
            if self
                .files
                .lock()
                .unwrap()
                .get(&p.join("cgroup.procs"))
                .is_some_and(|s| !s.trim().is_empty())
            {
                return Err(io::Error::from_raw_os_error(libc::EBUSY));
            }
            if !self.dirs.lock().unwrap().remove(p) {
                return Err(io::Error::from_raw_os_error(libc::ENOENT));
            }
            self.files.lock().unwrap().retain(|k, _| !k.starts_with(p));
            Ok(())
        }
        fn exists(&self, p: &Path) -> bool {
            self.dirs.lock().unwrap().contains(p)
        }
        fn open_procs(&self, dir: &Path) -> io::Result<File> {
            if !self
                .files
                .lock()
                .unwrap()
                .contains_key(&dir.join("cgroup.procs"))
            {
                return Err(io::Error::from_raw_os_error(libc::ENOENT));
            }
            File::open("/dev/null")
        }
    }

    fn host() -> CgroupHost {
        CgroupHost {
            proc_self_cgroup: PathBuf::from("/fake/proc_cgroup"),
            mountinfo: PathBuf::from("/fake/mountinfo"),
            root: None,
        }
    }

    /// Pure v2: a delegated parent with the given controllers available and enabled.
    fn v2_host(avail: &str, enabled: &str) -> Arc<FakeFs> {
        let f = Arc::new(FakeFs::default());
        f.put(
            "/fake/mountinfo",
            "30 25 0:26 / /sys/fs/cgroup rw,nosuid - cgroup2 cgroup2 rw\n",
        );
        f.put("/fake/proc_cgroup", "0::/gw.slice\n");
        f.dirs
            .lock()
            .unwrap()
            .insert(PathBuf::from("/sys/fs/cgroup/gw.slice"));
        f.put("/sys/fs/cgroup/gw.slice/cgroup.controllers", avail);
        f.put("/sys/fs/cgroup/gw.slice/cgroup.subtree_control", enabled);
        f
    }

    /// The hybrid layout of this sandbox: controllers on v1, almost nothing on v2.
    fn hybrid_host() -> Arc<FakeFs> {
        let f = Arc::new(FakeFs {
            v1: true,
            ..FakeFs::default()
        });
        f.put(
            "/fake/mountinfo",
            "25 20 0:21 / /sys/fs/cgroup/memory rw,relatime - cgroup cgroup rw,memory\n\
             26 20 0:22 / /sys/fs/cgroup/pids rw,relatime - cgroup cgroup rw,pids\n\
             27 20 0:23 / /sys/fs/cgroup/cpu rw,relatime - cgroup cgroup rw,cpu\n\
             28 20 0:24 / /sys/fs/cgroup/unified rw,relatime - cgroup2 cgroup rw\n",
        );
        f.put(
            "/fake/proc_cgroup",
            "4:memory:/svc/gw\n3:pids:/\n2:cpu:/\n0::/\n",
        );
        for d in [
            "/sys/fs/cgroup/memory/svc/gw",
            "/sys/fs/cgroup/pids",
            "/sys/fs/cgroup/cpu",
            "/sys/fs/cgroup/unified",
        ] {
            f.dirs.lock().unwrap().insert(PathBuf::from(d));
        }
        f.put("/sys/fs/cgroup/unified/cgroup.controllers", "hugetlb");
        f.put("/sys/fs/cgroup/unified/cgroup.subtree_control", "");
        f
    }

    fn policy(mode: EnforceMode, cpu: Option<u32>) -> CgroupPolicy {
        CgroupPolicy {
            mode,
            limits: CgroupLimits {
                memory_max_bytes: Some(256 << 20),
                pids_max: Some(64),
                cpu_percent: cpu,
            },
        }
    }

    fn run(f: &Arc<FakeFs>, p: &CgroupPolicy) -> Result<CgroupSetup, HardeningRefusal> {
        let fs: Arc<dyn CgFs> = f.clone();
        setup(p, &host(), &fs, "computer-abc")
    }

    #[test]
    fn mountinfo_and_proc_cgroup_are_parsed_for_both_layouts() {
        let f = hybrid_host();
        let h = discover(&host(), f.as_ref());
        assert_eq!(h.v2_mount, Some(PathBuf::from("/sys/fs/cgroup/unified")));
        assert_eq!(h.v1_mounts.len(), 3);
        assert_eq!(h.v1_mounts[0].controllers, vec!["memory"]);
        assert_eq!(h.v1_paths["memory"], "/svc/gw");
        assert_eq!(h.v2_path.as_deref(), Some("/"));
        assert_eq!(
            dir_in_mount(Path::new("/m"), "/docker/x", "/docker/x/sub"),
            Some(PathBuf::from("/m/sub"))
        );
        assert_eq!(dir_in_mount(Path::new("/m"), "/docker/x", "/other"), None);
    }

    #[test]
    fn v2_enables_controllers_writes_every_limit_and_reads_them_back() {
        let f = v2_host("cpuset cpu io memory pids", "");
        let s = run(&f, &policy(EnforceMode::Required, Some(250))).unwrap();
        assert_eq!(s.report.state, EnforcementState::Enforced, "{:?}", s.report);
        assert!(s.report.gaps.is_empty());
        assert_eq!(s.layout, "v2");
        let d = "/sys/fs/cgroup/gw.slice/computer-abc";
        assert_eq!(
            f.get(&format!("{d}/memory.max")).unwrap(),
            (256u64 << 20).to_string()
        );
        assert_eq!(f.get(&format!("{d}/pids.max")).unwrap(), "64");
        assert_eq!(f.get(&format!("{d}/cpu.max")).unwrap(), "250000 100000");
        assert_eq!(f.get(&format!("{d}/memory.swap.max")).unwrap(), "0");
        assert_eq!(f.get(&format!("{d}/memory.oom.group")).unwrap(), "1");
        let sc = f
            .get("/sys/fs/cgroup/gw.slice/cgroup.subtree_control")
            .unwrap();
        for c in ["memory", "pids", "cpu"] {
            assert!(sc.split_whitespace().any(|x| x == c), "{sc}");
        }
        for e in ["layout=v2", "pids.max=64", "cpu.max=250000 100000"] {
            assert!(
                s.report.enforced.contains(&e.to_string()),
                "{e}: {:?}",
                s.report.enforced
            );
        }
        assert_eq!(s.cgroup.unwrap().procs().len(), 1);
    }

    #[test]
    fn limits_can_be_changed_and_removed_on_a_running_cgroup_and_are_read_back() {
        let f = v2_host("cpuset cpu io memory pids", "");
        let s = run(&f, &policy(EnforceMode::Required, Some(250))).unwrap();
        let cg = s.cgroup.unwrap();
        let d = "/sys/fs/cgroup/gw.slice/computer-abc";
        let was = CgroupLimits {
            memory_max_bytes: Some(256 << 20),
            pids_max: Some(64),
            cpu_percent: Some(250),
        };
        // Tighten memory and pids, remove the cpu limit.
        let now = CgroupLimits {
            memory_max_bytes: Some(128 << 20),
            pids_max: Some(32),
            cpu_percent: None,
        };
        cg.update_limits(&was, &now).unwrap();
        assert_eq!(
            f.get(&format!("{d}/memory.max")).unwrap(),
            (128u64 << 20).to_string()
        );
        assert_eq!(f.get(&format!("{d}/pids.max")).unwrap(), "32");
        assert_eq!(f.get(&format!("{d}/cpu.max")).unwrap(), "max 100000");
        // Put a limit back, drop the others.
        let again = CgroupLimits {
            memory_max_bytes: None,
            pids_max: None,
            cpu_percent: Some(50),
        };
        cg.update_limits(&now, &again).unwrap();
        assert_eq!(f.get(&format!("{d}/memory.max")).unwrap(), "max");
        assert_eq!(f.get(&format!("{d}/pids.max")).unwrap(), "max");
        assert_eq!(f.get(&format!("{d}/cpu.max")).unwrap(), "50000 100000");
    }

    #[test]
    fn a_limit_the_kernel_does_not_accept_is_an_error_not_a_claim() {
        let f = v2_host("cpuset cpu io memory pids", "");
        let s = run(&f, &policy(EnforceMode::Required, None)).unwrap();
        let cg = s.cgroup.unwrap();
        let d = "/sys/fs/cgroup/gw.slice/computer-abc";
        // The control file disappears (a controller was disabled under us).
        f.files
            .lock()
            .unwrap()
            .remove(&PathBuf::from(format!("{d}/pids.max")));
        let old = CgroupLimits {
            memory_max_bytes: Some(256 << 20),
            pids_max: Some(64),
            cpu_percent: None,
        };
        let new = CgroupLimits {
            pids_max: Some(10),
            ..old
        };
        let e = cg.update_limits(&old, &new).unwrap_err();
        assert!(e.contains("pids.max"), "{e}");
    }

    #[test]
    fn a_missing_cpu_controller_is_partial_under_best_effort_and_a_refusal_under_required() {
        let f = v2_host("memory pids", "memory pids");
        let s = run(&f, &policy(EnforceMode::BestEffort, Some(100))).unwrap();
        assert_eq!(s.report.state, EnforcementState::Partial);
        assert_eq!(s.report.gaps.len(), 1);
        assert_eq!(s.report.gaps[0].control, "cgroup.cpu");
        assert_eq!(s.report.gaps[0].code, GapCode::CgroupControllerMissing);
        assert!(
            !s.report.enforced.iter().any(|e| e.starts_with("cpu.")),
            "{:?}",
            s.report.enforced
        );
        assert!(s
            .report
            .enforced
            .iter()
            .any(|e| e.starts_with("memory.max=")));

        let f = v2_host("memory pids", "memory pids");
        let refusal = run(&f, &policy(EnforceMode::Required, Some(100)))
            .err()
            .unwrap();
        assert_eq!(refusal.gaps[0].control, "cgroup.cpu");
        assert!(
            !f.dirs
                .lock()
                .unwrap()
                .contains(Path::new("/sys/fs/cgroup/gw.slice/computer-abc")),
            "a refused Computer leaves no cgroup behind"
        );
    }

    #[test]
    fn a_parent_with_processes_cannot_delegate_and_the_reason_says_so() {
        let f = v2_host("memory pids", "");
        f.fail_write("cgroup.subtree_control", libc::EBUSY);
        let s = run(&f, &policy(EnforceMode::BestEffort, None)).unwrap();
        assert_eq!(s.report.state, EnforcementState::Unavailable);
        assert!(s.cgroup.is_none());
        let g = &s.report.gaps[0];
        assert_eq!(g.code, GapCode::CgroupNotDelegated);
        assert!(
            g.detail.contains("EBUSY") && g.detail.contains("empty delegated"),
            "{}",
            g.detail
        );
        assert!(run(&f, &policy(EnforceMode::Required, None)).is_err());
    }

    #[test]
    fn a_non_root_parent_with_processes_is_not_touched_and_both_modes_get_the_reason() {
        let f = v2_host("memory pids", "");
        f.put("/sys/fs/cgroup/gw.slice/cgroup.procs", "4242\n");
        let s = run(&f, &policy(EnforceMode::BestEffort, None)).unwrap();
        assert_eq!(s.report.state, EnforcementState::Unavailable);
        assert!(s.cgroup.is_none());
        assert!(!s.report.gaps.is_empty());
        assert!(
            s.report
                .gaps
                .iter()
                .all(|g| g.code == GapCode::CgroupNotDelegated
                    && g.detail.contains("holds processes"))
        );
        assert_eq!(
            f.get("/sys/fs/cgroup/gw.slice/cgroup.subtree_control")
                .as_deref(),
            Some(""),
            "no controller was enabled: that would have turned the children invalid"
        );
        assert!(!f
            .dirs
            .lock()
            .unwrap()
            .iter()
            .any(|d| d.to_string_lossy().contains("computer-")));
        assert!(run(&f, &policy(EnforceMode::Required, None)).is_err());
    }

    #[test]
    fn a_child_the_kernel_marks_domain_invalid_is_removed_and_reported() {
        let f = v2_host("memory pids", "memory pids");
        f.put("/sys/fs/cgroup/gw.slice/cgroup.procs", "");
        f.invalid_children
            .store(true, std::sync::atomic::Ordering::SeqCst);
        let s = run(&f, &policy(EnforceMode::BestEffort, None)).unwrap();
        assert_eq!(s.report.state, EnforcementState::Unavailable);
        assert!(s.report.gaps[0].detail.contains("domain invalid"));
        assert!(!f
            .dirs
            .lock()
            .unwrap()
            .iter()
            .any(|d| d.to_string_lossy().contains("computer-")));
        assert!(run(&f, &policy(EnforceMode::Required, None)).is_err());
    }

    #[test]
    fn an_unwritable_limit_is_a_gap_and_is_not_claimed() {
        let f = v2_host("memory pids", "memory pids");
        f.fail_write("pids.max", libc::EACCES);
        let s = run(&f, &policy(EnforceMode::BestEffort, None)).unwrap();
        assert_eq!(s.report.state, EnforcementState::Partial);
        assert_eq!(s.report.gaps[0].control, "cgroup.pids");
        assert_eq!(s.report.gaps[0].code, GapCode::CgroupNotDelegated);
        assert!(!s.report.enforced.iter().any(|e| e.starts_with("pids.max")));
        assert!(s
            .report
            .enforced
            .iter()
            .any(|e| e.starts_with("memory.max")));
    }

    #[test]
    fn a_directory_that_cannot_be_created_is_not_delegated() {
        let f = v2_host("memory pids", "memory pids");
        f.fail_mkdir("computer-abc", libc::EACCES);
        let s = run(&f, &policy(EnforceMode::BestEffort, None)).unwrap();
        assert_eq!(s.report.state, EnforcementState::Unavailable);
        assert_eq!(s.report.gaps[0].code, GapCode::CgroupNotDelegated);
        assert!(s.report.gaps[0].detail.contains("EACCES"));
        let h = hybrid_host();
        h.fail_mkdir("pids/computer-abc", libc::EROFS);
        let s = run(&h, &policy(EnforceMode::BestEffort, None)).unwrap();
        assert_eq!(
            s.report.state,
            EnforcementState::Partial,
            "memory still applied: {:?}",
            s.report
        );
        assert_eq!(s.report.gaps[0].control, "cgroup.pids");
        assert!(run(
            &hybrid_host_failing_pids(),
            &policy(EnforceMode::Required, None)
        )
        .is_err());
    }

    fn hybrid_host_failing_pids() -> Arc<FakeFs> {
        let h = hybrid_host();
        h.fail_mkdir("pids/computer-abc", libc::EROFS);
        h
    }

    #[test]
    fn a_value_that_does_not_read_back_is_not_claimed() {
        let f = v2_host("memory pids", "memory pids");
        // The "kernel" ignores the pids write: the file keeps `max`.
        let fs: Arc<dyn CgFs> = f.clone();
        struct Lying(Arc<dyn CgFs>);
        impl CgFs for Lying {
            fn read(&self, p: &Path) -> io::Result<String> {
                self.0.read(p)
            }
            fn write(&self, p: &Path, s: &str) -> io::Result<()> {
                if p.ends_with("pids.max") {
                    return Ok(());
                }
                self.0.write(p, s)
            }
            fn mkdir(&self, p: &Path) -> io::Result<()> {
                self.0.mkdir(p)
            }
            fn rmdir(&self, p: &Path) -> io::Result<()> {
                self.0.rmdir(p)
            }
            fn exists(&self, p: &Path) -> bool {
                self.0.exists(p)
            }
            fn open_procs(&self, d: &Path) -> io::Result<File> {
                self.0.open_procs(d)
            }
        }
        let lying: Arc<dyn CgFs> = Arc::new(Lying(fs));
        let s = setup(
            &policy(EnforceMode::BestEffort, None),
            &host(),
            &lying,
            "computer-abc",
        )
        .unwrap();
        assert_eq!(s.report.state, EnforcementState::Partial);
        assert!(
            s.report.gaps[0].detail.contains("reads back as \"max\""),
            "{:?}",
            s.report.gaps
        );
    }

    #[test]
    fn the_hybrid_layout_uses_v1_per_controller_directories() {
        let f = hybrid_host();
        let s = run(&f, &policy(EnforceMode::Required, Some(50))).unwrap();
        assert_eq!(s.layout, "v1");
        assert_eq!(s.report.state, EnforcementState::Enforced, "{:?}", s.report);
        assert_eq!(
            f.get("/sys/fs/cgroup/memory/svc/gw/computer-abc/memory.limit_in_bytes")
                .unwrap(),
            (256u64 << 20).to_string()
        );
        assert_eq!(
            f.get("/sys/fs/cgroup/pids/computer-abc/pids.max").unwrap(),
            "64"
        );
        assert_eq!(
            f.get("/sys/fs/cgroup/cpu/computer-abc/cpu.cfs_quota_us")
                .unwrap(),
            "50000"
        );
        let cg = s.cgroup.unwrap();
        assert_eq!(
            cg.procs().len(),
            3,
            "one placement descriptor per hierarchy"
        );
        cg.destroy();
        assert!(!f.exists(Path::new("/sys/fs/cgroup/pids/computer-abc")));
    }

    #[test]
    fn no_hierarchy_at_all_is_unavailable_with_its_own_code() {
        let f = Arc::new(FakeFs::default());
        let s = run(&f, &policy(EnforceMode::BestEffort, None)).unwrap();
        assert_eq!(s.report.state, EnforcementState::Unavailable);
        assert_eq!(s.report.gaps[0].code, GapCode::CgroupUnavailable);
        assert!(run(&f, &policy(EnforceMode::Required, None)).is_err());
    }

    #[test]
    fn off_and_empty_limits_touch_nothing() {
        let f = v2_host("memory pids", "memory pids");
        let off = run(&f, &policy(EnforceMode::Off, None)).unwrap();
        assert_eq!(off.report.state, EnforcementState::Off);
        let none = CgroupPolicy {
            mode: EnforceMode::Required,
            limits: CgroupLimits {
                memory_max_bytes: None,
                pids_max: None,
                cpu_percent: None,
            },
        };
        assert_eq!(run(&f, &none).unwrap().report.state, EnforcementState::Off);
        assert!(f.dirs.lock().unwrap().len() == 1, "no directory created");
    }

    #[test]
    fn destroy_kills_members_waits_for_them_and_removes_the_directory() {
        let f = v2_host("memory pids", "memory pids");
        let s = run(&f, &policy(EnforceMode::BestEffort, None)).unwrap();
        let cg = s.cgroup.unwrap();
        // Leave a (fake) member: rmdir says EBUSY until it is gone; nothing real is signalled
        // because pid 0 is not a valid target.
        f.put("/sys/fs/cgroup/gw.slice/computer-abc/cgroup.procs", "");
        cg.destroy();
        assert!(!f.exists(Path::new("/sys/fs/cgroup/gw.slice/computer-abc")));
        cg.destroy(); // idempotent
    }
}
