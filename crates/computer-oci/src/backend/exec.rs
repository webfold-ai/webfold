//! Headless exec on the container tier: "run this argv in a sandbox with this stdin and stream me what
//! happens", with no desktop, no X server and no human, behind [`computer_exec::ExecBackend`].
//!
//! It is the same container as a Computer, not a second isolation story: the bundle comes from the same
//! generator and is held to the same audit (`spec::build_config_for`), the id range, cgroup, session
//! directory and teardown are the Computer path's (`Setup`, `teardown_by_name`, `reap_stale`), and egress is
//! the same default-deny with the same allow-list / `via_proxy` attachment. What differs is PID 1's job:
//! `computer-init -- PROGRAM ARGS...` runs the program instead of Xvfb, so orphans are reaped and the exit
//! status is recorded, and the program's stdio are pipes the backend owns instead of a log file.
//!
//! * One container per exec, destroyed when it ends: no state reaches the next exec, another tenant or the
//!   host (`fresh_state_per_exec`).
//! * Exactly one terminal event: `exit` (the program ended by itself, with its code or signal),
//!   `cancelled` (cancel, `timeout_ms`, or the output budget), or `error` (`limit_memory` when the kernel's
//!   OOM killer fired in the exec's cgroup, `host` when the sandbox itself failed).
//! * Order. Within a stream, bytes arrive in order. Between stdout and stderr the order is the order the
//!   backend *observed* them: two pipes carry no timestamps, so writes made microseconds apart can swap.
//!   Programs that need a visible interleaving separate their writes in time.
//! * Limits enforced: memory (cgroup `memory.max`, swap zero), pids (cgroup `pids.max`), cpu seconds
//!   (`RLIMIT_CPU`) and file size (`RLIMIT_FSIZE`). A request for a limit above the ceiling is refused up
//!   front, never quietly weakened.
//!
//! Not provided: `display`, `cwd`, `profile` (all refused as unsupported), pause/takeover.

use super::{lock, mkdir, proc_stat, write_private, Inner, OciBackend, Setup, StateFile};
use crate::config::{ContainerLimits, ScratchKind};
use crate::egress::{EgressAttachment, Plumbing};
use crate::error::OciError;
use crate::host::UserNsMode;
use crate::runtime::{PipedIo, Runtime};
use crate::spec::{build_config_for, BundleParams, SessionDirs, CTL_DIR};
use computer_exec::{
    check_against_caps, codes, CancelReason, EventLog, ExecBackend, ExecCaps, ExecContext,
    ExecError, ExecHandle, ExecLimits, ExecRequest, OutputFlow,
};
use serde_json::{json, Value};
use std::fs;
use std::io::{Read, Write};
use std::net::Ipv4Addr;
use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

const MIB: u64 = 1024 * 1024;
/// Ceilings the backend advertises for the two limits it enforces with rlimits.
const MAX_CPU_SECONDS: u32 = 86_400;
const MAX_FILE_MIB: u32 = 1024;
/// Poll interval for cancellation and the deadline while the program is silent.
const TICK: Duration = Duration::from_millis(25);
/// How long the init process gets to be reaped after the pipes close.
const REAP_WAIT: Duration = Duration::from_secs(5);

/// The headless exec tier of [`OciBackend`]. Cheap to clone; shares the backend's slots, runtime and rootfs.
#[derive(Clone)]
pub struct OciExecBackend {
    inner: Arc<Inner>,
}

impl OciBackend {
    /// The headless exec face of this backend. The Computer face keeps working beside it; both draw from
    /// the same id ranges, so the total of live Computers and execs is bounded by `id_slots`.
    #[must_use]
    pub fn exec_backend(&self) -> OciExecBackend {
        OciExecBackend {
            inner: self.inner.clone(),
        }
    }
}

fn host_err(e: &OciError) -> ExecError {
    ExecError::Backend(e.to_string())
}

impl ExecBackend for OciExecBackend {
    fn caps(&self) -> ExecCaps {
        let l = &self.inner.cfg.limits;
        ExecCaps {
            tier: "container",
            limit_ceilings: ExecLimits {
                cpu_seconds: Some(MAX_CPU_SECONDS),
                memory_mib: u32::try_from(l.memory_bytes / MIB).ok(),
                pids: u32::try_from(l.pids).ok(),
                file_size_mib: Some(MAX_FILE_MIB),
            },
            display: false,
            pause: false,
            cwd: false,
            fresh_state_per_exec: true,
        }
    }

    fn start(
        &self,
        ctx: &ExecContext,
        req: ExecRequest,
        log: Arc<EventLog>,
    ) -> Result<Box<dyn ExecHandle>, ExecError> {
        check_against_caps(&req, &self.caps())?;
        if req.profile.is_some() {
            return Err(ExecError::Unsupported("profile"));
        }
        // The program is a path inside the rootfs, never a shell string: absolute, no whitespace or control
        // characters. (`argv` is non-empty: `check_against_caps` validated it.)
        let program = req.argv.first().map_or("", String::as_str);
        if !program.starts_with('/') || program.chars().any(|c| c.is_whitespace() || c.is_control())
        {
            return Err(ExecError::invalid(
                "argv",
                "the program must be an absolute path",
            ));
        }
        let this = self.inner.clone();
        let policy = this.cfg.egress.policy.clone();
        policy.validate().map_err(|e| host_err(&e))?;
        if policy.needs_interface() {
            if this.host.userns_mode != UserNsMode::Rootful {
                return Err(ExecError::Backend(
                    "an egress allow-list needs a rootful gateway".into(),
                ));
            }
            if this.nft.is_none() {
                return Err(ExecError::Backend("an egress allow-list needs nft".into()));
            }
        }
        let cid = format!("cmp_x{}", ctx.exec_id);
        if !crate::runtime::valid_container_id(&cid) {
            return Err(ExecError::Internal("unusable container id".into()));
        }
        let slot = this
            .take_slot()
            .map_err(|_| ExecError::Busy("no free sandbox slot"))?;
        lock(&this.live).insert(cid.clone());
        let mut setup = Setup {
            this: this.clone(),
            cid: cid.clone(),
            dir: this.base.join(&cid),
            slot,
            created: false,
            egress: None,
            done: false,
        };
        let launched = launch(&mut setup, &req, policy)?;
        // From here the supervisor owns `setup`: its Drop removes everything once the exec has ended.
        log.started();
        let cancel = Arc::new(AtomicU8::new(0));
        let done = Arc::new((Mutex::new(false), Condvar::new()));
        let handle = ExecHandleImpl {
            cancel: cancel.clone(),
            done: done.clone(),
        };
        let run = Run {
            setup,
            launched,
            req,
            log,
            cancel,
        };
        std::thread::Builder::new()
            .name("oci-exec".into())
            .spawn(move || {
                supervise(run);
                let (m, cv) = &*done;
                *lock(m) = true;
                cv.notify_all();
            })
            .map_err(|e| ExecError::Internal(e.to_string()))?;
        Ok(Box::new(handle))
    }
}

/// Cancellation request: 0 none, otherwise a [`CancelReason`] code.
fn reason_code(r: CancelReason) -> u8 {
    match r {
        CancelReason::Client => 1,
        CancelReason::Timeout => 2,
        CancelReason::Disconnect => 3,
        CancelReason::OutputLimit => 4,
        CancelReason::Shutdown => 5,
        _ => 1,
    }
}

fn code_reason(c: u8) -> CancelReason {
    match c {
        2 => CancelReason::Timeout,
        3 => CancelReason::Disconnect,
        4 => CancelReason::OutputLimit,
        5 => CancelReason::Shutdown,
        _ => CancelReason::Client,
    }
}

struct ExecHandleImpl {
    cancel: Arc<AtomicU8>,
    done: Arc<(Mutex<bool>, Condvar)>,
}

impl ExecHandle for ExecHandleImpl {
    fn cancel(&self, reason: CancelReason) {
        // First reason wins.
        let _ = self.cancel.compare_exchange(
            0,
            reason_code(reason),
            Ordering::SeqCst,
            Ordering::SeqCst,
        );
    }

    fn wait(&self, timeout: Duration) -> bool {
        let (m, cv) = &*self.done;
        let g = lock(m);
        let (g, _) = cv
            .wait_timeout_while(g, timeout, |d| !*d)
            .unwrap_or_else(|p| p.into_inner());
        *g
    }
}

struct Launched {
    io: PipedIo,
    init_pid: u32,
    init_start: u64,
    cgroup: crate::cgroup::CgroupView,
    ctl: std::path::PathBuf,
}

struct Run {
    setup: Setup,
    launched: Launched,
    req: ExecRequest,
    log: Arc<EventLog>,
    cancel: Arc<AtomicU8>,
}

/// Builds the session, the audited bundle and the container, and starts the program. On any failure
/// `setup`'s Drop removes whatever was built.
fn launch(
    setup: &mut Setup,
    req: &ExecRequest,
    policy: crate::egress::EgressPolicy,
) -> Result<Launched, ExecError> {
    launch_inner(setup, req, policy).map_err(|e| host_err(&e))
}

fn launch_inner(
    setup: &mut Setup,
    req: &ExecRequest,
    policy: crate::egress::EgressPolicy,
) -> Result<Launched, OciError> {
    let this = setup.this.clone();
    let dir = setup.dir.clone();
    let cgroup = this.cgroup_path(&setup.cid);
    let plumbing = {
        let (h, g) = this
            .cfg
            .egress
            .pool
            .pair(setup.slot)
            .unwrap_or((Ipv4Addr::UNSPECIFIED, Ipv4Addr::UNSPECIFIED));
        Plumbing::new(&setup.cid, h, g)
    };
    mkdir(&dir, 0o700)?;
    let me = std::process::id();
    let state = StateFile {
        version: 1,
        container: setup.cid.clone(),
        slot: setup.slot,
        owner_pid: me,
        owner_start: proc_stat(me).map_or(0, |(_, s)| s),
        cgroup: cgroup.clone(),
        veth: plumbing.veth.clone(),
        table: plumbing.table.clone(),
    };
    // Written first, so a gateway that dies mid-start leaves a trail `reap_stale` can follow.
    write_private(
        &dir.join("state.json"),
        serde_json::to_string(&state)
            .map_err(|e| OciError::Io(e.to_string()))?
            .as_bytes(),
        0o600,
    )?;
    let dirs = SessionDirs {
        home: dir.join("home"),
        x11: dir.join("x11"),
        xauth: dir.join("xauth"),
        ctl: dir.join("ctl"),
        resolv_conf: dir.join("resolv.conf"),
    };
    // The bundle generator mounts the X directories; a headless exec gets them empty and unused.
    let mut private_dirs = vec![&dirs.x11, &dirs.xauth, &dirs.ctl];
    if this.cfg.scratch == ScratchKind::HostDir {
        private_dirs.push(&dirs.home);
    }
    for d in private_dirs {
        mkdir(d, 0o700)?;
        setup.chown_to_container(d)?;
    }
    let bundle = dir.join("bundle");
    mkdir(&bundle, 0o700)?;
    let resolv = if policy.host_names().is_empty() {
        String::new()
    } else {
        format!(
            "nameserver {}\noptions timeout:1 attempts:2\n",
            plumbing.host_ip
        )
    };
    write_private(&dirs.resolv_conf, resolv.as_bytes(), 0o644)?;

    let mut limits: ContainerLimits = this.cfg.limits;
    if let Some(m) = req.limits.memory_mib {
        limits.memory_bytes = u64::from(m) * MIB;
    }
    if let Some(p) = req.limits.pids {
        limits.pids = u64::from(p);
    }
    let init = this
        .cfg
        .init_path
        .to_str()
        .filter(|s| !s.contains('\0'))
        .ok_or_else(|| OciError::Spec("the init path is not valid UTF-8".into()))?
        .to_string();
    let mut args = vec![
        init,
        "--ctl".to_string(),
        CTL_DIR.to_string(),
        "--stdio".to_string(),
        "inherit".to_string(),
        "--".to_string(),
    ];
    args.extend(req.argv.iter().cloned());
    let mut cfg = build_config_for(
        &BundleParams {
            container_id: &setup.cid,
            rootfs: &this.rootfs.path,
            init: &this.cfg.init_path,
            xvfb: &this.cfg.xvfb_path,
            xvfb_args: &[],
            size: (1, 1),
            host_id_base: this.id_base(setup.slot),
            limits: &limits,
            host: &this.host,
            cgroup_path: &cgroup,
            seccomp: this.cfg.seccomp,
            scratch: this.cfg.scratch,
            dirs: &dirs,
        },
        args,
    )?;
    apply_request(&mut cfg, req)?;
    write_private(
        &bundle.join("config.json"),
        serde_json::to_string(&cfg)
            .map_err(|e| OciError::Spec(e.to_string()))?
            .as_bytes(),
        0o600,
    )?;
    let pid_file = dir.join("init.pid");
    let rt_log = dir.join("runtime.log");
    setup.created = true;
    let io = this
        .runtime
        .create_piped(&setup.cid, &bundle, &pid_file, &rt_log)?;
    let init_pid = Runtime::read_pid(&pid_file)?;
    let init_start = proc_stat(init_pid).map_or(0, |(_, s)| s);
    if policy.needs_interface() {
        let mut ecfg = this.cfg.egress.clone();
        ecfg.policy = policy;
        let nft = this
            .nft
            .clone()
            .ok_or_else(|| OciError::Host("nft is missing".into()))?;
        setup.egress = Some(EgressAttachment::setup(
            &ecfg, &nft, setup.slot, &setup.cid, init_pid,
        )?);
    }
    this.runtime.start(&setup.cid)?;
    Ok(Launched {
        io,
        init_pid,
        init_start,
        cgroup: crate::cgroup::CgroupView::new(&this.host, &cgroup),
        ctl: dirs.ctl,
    })
}

/// Adds what the request carries to the generated bundle: its environment, and the rlimits that enforce
/// `cpu_seconds` and `file_size_mib`.
fn apply_request(cfg: &mut Value, req: &ExecRequest) -> Result<(), OciError> {
    let env = cfg
        .pointer_mut("/process/env")
        .and_then(Value::as_array_mut)
        .ok_or_else(|| OciError::Spec("the bundle has no process.env".into()))?;
    for (k, v) in &req.env {
        let prefix = format!("{k}=");
        env.retain(|e| !e.as_str().is_some_and(|s| s.starts_with(&prefix)));
        env.push(json!(format!("{k}={v}")));
    }
    let rl = cfg
        .pointer_mut("/process/rlimits")
        .and_then(Value::as_array_mut)
        .ok_or_else(|| OciError::Spec("the bundle has no process.rlimits".into()))?;
    if let Some(s) = req.limits.cpu_seconds {
        rl.push(json!({ "type": "RLIMIT_CPU", "hard": s, "soft": s }));
    }
    if let Some(m) = req.limits.file_size_mib {
        let b = u64::from(m) * MIB;
        rl.push(json!({ "type": "RLIMIT_FSIZE", "hard": b, "soft": b }));
    }
    Ok(())
}

fn pid_gone(pid: u32, start: u64) -> bool {
    !matches!(proc_stat(pid), Some((s, st)) if st == start && s != 'Z' && s != 'X')
}

/// Streams the program's output into the log until it ends, is cancelled or times out, then writes the
/// terminal event and tears the container down.
fn supervise(run: Run) {
    let Run {
        setup,
        launched,
        req,
        log,
        cancel,
    } = run;
    let this = setup.this.clone();
    let killer = this.runtime.with_timeout(Duration::from_secs(10));
    let cid = setup.cid.clone();
    let Launched {
        io,
        init_pid,
        init_start,
        cgroup,
        ctl,
    } = launched;
    let PipedIo {
        mut stdin,
        stdout,
        stderr,
    } = io;

    // stdin goes in on its own thread: a program that echoes 1 MiB while we are still writing it would
    // otherwise deadlock against our own reader.
    let input = req.stdin.clone();
    let writer = std::thread::Builder::new()
        .name("oci-exec-stdin".into())
        .spawn(move || {
            let _ = stdin.write_all(&input);
            // Dropping closes the pipe: the program sees EOF.
        });

    let deadline = req
        .timeout_ms
        .map(|ms| Instant::now() + Duration::from_millis(ms));
    let mut ended_by: Option<CancelReason> = None;
    let stop = |why: CancelReason, ended_by: &mut Option<CancelReason>| {
        if ended_by.is_none() {
            *ended_by = Some(why);
            let _ = killer.kill_all(&cid);
        }
    };

    let mut out = Some(stdout);
    let mut err = Some(stderr);
    let mut buf = vec![0u8; 16 * 1024];
    while out.is_some() || err.is_some() {
        let c = cancel.load(Ordering::SeqCst);
        if c != 0 {
            stop(code_reason(c), &mut ended_by);
        }
        if deadline.is_some_and(|d| Instant::now() >= d) {
            stop(CancelReason::Timeout, &mut ended_by);
        }
        let ts = rustix::event::Timespec {
            tv_sec: 0,
            tv_nsec: i64::try_from(TICK.as_nanos()).unwrap_or(25_000_000),
        };
        let ready = {
            let mut fds = Vec::with_capacity(2);
            if let Some(o) = &out {
                fds.push(rustix::event::PollFd::new(o, rustix::event::PollFlags::IN));
            }
            if let Some(e) = &err {
                fds.push(rustix::event::PollFd::new(e, rustix::event::PollFlags::IN));
            }
            let _ = rustix::event::poll(&mut fds, Some(&ts));
            let flag = |f: &rustix::event::PollFd<'_>| {
                f.revents().intersects(
                    rustix::event::PollFlags::IN
                        | rustix::event::PollFlags::HUP
                        | rustix::event::PollFlags::ERR,
                )
            };
            let mut it = fds.iter();
            let o = out
                .as_ref()
                .map(|_| it.next().is_some_and(flag))
                .unwrap_or(false);
            let e = err
                .as_ref()
                .map(|_| it.next().is_some_and(flag))
                .unwrap_or(false);
            (o, e)
        };
        if ready.0 {
            if let Some(o) = out.as_mut() {
                match o.read(&mut buf) {
                    Ok(0) | Err(_) => out = None,
                    Ok(n) => {
                        if log.stdout(&buf[..n]) == OutputFlow::Stop {
                            stop(CancelReason::OutputLimit, &mut ended_by);
                        }
                    }
                }
            }
        }
        if ready.1 {
            if let Some(e) = err.as_mut() {
                match e.read(&mut buf) {
                    Ok(0) | Err(_) => err = None,
                    Ok(n) => {
                        if log.stderr(&buf[..n]) == OutputFlow::Stop {
                            stop(CancelReason::OutputLimit, &mut ended_by);
                        }
                    }
                }
            }
        }
    }
    if let Ok(w) = writer {
        let _ = w.join();
    }

    // Both pipes are closed: the program (and anything it spawned) is gone, or init is about to be.
    let reaped_by = Instant::now() + REAP_WAIT;
    while !pid_gone(init_pid, init_start) && Instant::now() < reaped_by {
        std::thread::sleep(Duration::from_millis(5));
    }
    if !pid_gone(init_pid, init_start) {
        let _ = killer.kill_all(&cid);
    }
    let status = fs::read_to_string(ctl.join("exit")).unwrap_or_default();
    match ended_by {
        Some(why) => {
            log.cancelled(why);
        }
        None => {
            if cgroup.oom_kills().unwrap_or(0) > 0 {
                log.error(codes::LIMIT_MEMORY);
            } else {
                match parse_status(&status) {
                    Some((code, signal)) => {
                        log.exit(code, signal);
                    }
                    None => {
                        log.error(codes::HOST);
                    }
                }
            }
        }
    }
    // `setup` drops here, not before: container, plumbing, cgroup and session directory go, the slot is
    // released, and the terminal event above was already published.
    drop(setup);
}

/// `computer-init` records `exit N` or `signal N`.
fn parse_status(text: &str) -> Option<(Option<i32>, Option<i32>)> {
    let t = text.trim();
    if let Some(n) = t.strip_prefix("exit ") {
        return n.trim().parse().ok().map(|c| (Some(c), None));
    }
    if let Some(n) = t.strip_prefix("signal ") {
        return n.trim().parse().ok().map(|s| (None, Some(s)));
    }
    None
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn init_status_lines_parse_and_garbage_does_not() {
        assert_eq!(parse_status("exit 0\n"), Some((Some(0), None)));
        assert_eq!(parse_status("exit 42"), Some((Some(42), None)));
        assert_eq!(parse_status("signal 9\n"), Some((None, Some(9))));
        for bad in ["", "exit", "exit x", "signal -", "exited 1", "exit 1 2"] {
            assert_eq!(parse_status(bad), None, "{bad:?}");
        }
    }

    #[test]
    fn cancel_reasons_round_trip_and_zero_is_none() {
        for r in [
            CancelReason::Client,
            CancelReason::Timeout,
            CancelReason::Disconnect,
            CancelReason::OutputLimit,
            CancelReason::Shutdown,
        ] {
            assert_eq!(code_reason(reason_code(r)), r);
            assert_ne!(reason_code(r), 0);
        }
    }

    #[test]
    fn request_env_replaces_the_baseline_and_limits_become_rlimits() {
        let mut cfg =
            json!({ "process": { "env": ["PATH=/usr/bin", "HOME=/home/agent"], "rlimits": [] } });
        let mut req = ExecRequest::new(&["/bin/true"]);
        req.env.insert("HOME".into(), "/x".into());
        req.env.insert("TOKEN".into(), "t".into());
        req.limits.cpu_seconds = Some(7);
        req.limits.file_size_mib = Some(2);
        apply_request(&mut cfg, &req).unwrap();
        let env: Vec<&str> = cfg["process"]["env"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(Value::as_str)
            .collect();
        assert!(
            env.contains(&"HOME=/x") && env.contains(&"TOKEN=t") && env.contains(&"PATH=/usr/bin")
        );
        assert_eq!(env.iter().filter(|e| e.starts_with("HOME=")).count(), 1);
        let rl = cfg["process"]["rlimits"].as_array().unwrap();
        assert!(rl
            .iter()
            .any(|r| r["type"] == "RLIMIT_CPU" && r["soft"] == 7));
        assert!(rl
            .iter()
            .any(|r| r["type"] == "RLIMIT_FSIZE" && r["soft"] == 2 * 1024 * 1024));
    }
}
