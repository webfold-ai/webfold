//! The in-guest agent: owns the display server and the workloads, and answers the host over the
//! authenticated protocol of [`crate::proto`].
//!
//! Trust: the guest is the sandbox, so the agent treats the host as the authority (it follows
//! `Exec` and `Shutdown`) but still validates every request and bounds every resource, because the
//! same code is the only thing a compromised workload can reach from the host's side of the vsock.
//! In the other direction the host treats the agent as hostile (see `link.rs`).

use super::config::GuestConfig;
use super::exec::{shim_args, validate_exec};
use crate::proto::{
    self, Caps, ErrorCode, ExecRequest, Msg, ProtoError, Role, StatusInfo, WireWorkload, KEY_LEN,
    MAX_PIXEL_BYTES, NONCE_LEN, VERSION,
};
use crate::stream::{Duplex, Listener, Peer};
use computer_display::x11::{DisplayAddr, X11Frames, X11Input, XvfbOptions, XvfbServer};
use computer_display::{FrameSource, InputSink, Rect, SinkError};
use std::collections::HashMap;
use std::os::unix::fs::{DirBuilderExt, PermissionsExt};
use std::os::unix::process::{CommandExt, ExitStatusExt};
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

/// How long a connection has to finish authenticating.
const HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(5);
/// A heartbeat connection that says nothing for this long is dropped.
const HEARTBEAT_IDLE: Duration = Duration::from_secs(60);
/// Write deadline on every connection.
const WRITE_TIMEOUT: Duration = Duration::from_secs(10);
/// Most workloads per guest.
pub const MAX_WORKLOADS: usize = 8;

/// Where and how the agent runs. The init build uses [`AgentOptions::guest`]; tests build their own.
#[derive(Clone, Debug)]
pub struct AgentOptions {
    /// Private directory (created 0700) for the display's cookie and the agent's own files.
    pub run_dir: PathBuf,
    /// Where the X unix socket goes.
    pub socket_dir: PathBuf,
    /// The Xvfb binary.
    pub xvfb: PathBuf,
    /// The workload's home and working directory.
    pub home: PathBuf,
    /// The workload's temporary directory.
    pub tmp: PathBuf,
    /// Run the display and workloads as this `(uid, gid)`; `None` keeps the agent's own user.
    pub drop_to: Option<(u32, u32)>,
    /// Refuse vsock peers other than the host (context id 2).
    pub require_host_cid: bool,
    /// Where the network devices are listed (`/sys/class/net`).
    pub net_dir: PathBuf,
    /// The agent's own executable, re-run as the exec shim.
    pub shim_exe: PathBuf,
    /// Reap orphaned zombies (needed when the agent is PID 1).
    pub reap_orphans: bool,
    /// Report the `SHUTDOWN` capability (the caller will power off after `serve` returns).
    pub can_power_off: bool,
    /// Most simultaneous connections.
    pub max_conns: usize,
    /// Display numbers to draw from.
    pub display_range: std::ops::RangeInclusive<u32>,
    /// Start already parked, as the memory of a guest that was parked before its snapshot is when
    /// it is restored: only the `Restore` role is answered until the guest is re-keyed. The fake
    /// VMM uses this to stand in for restored memory; a real restored guest is parked because it
    /// was parked when the snapshot was taken.
    pub start_parked: bool,
}

impl AgentOptions {
    /// What the real guest uses.
    pub fn guest(cfg: &GuestConfig) -> AgentOptions {
        AgentOptions {
            run_dir: PathBuf::from("/run/computer"),
            socket_dir: PathBuf::from("/tmp/.X11-unix"),
            xvfb: PathBuf::from("/usr/bin/Xvfb"),
            home: PathBuf::from("/home/computer"),
            tmp: PathBuf::from("/tmp"),
            drop_to: Some((cfg.uid, cfg.gid)),
            require_host_cid: true,
            net_dir: PathBuf::from("/sys/class/net"),
            shim_exe: PathBuf::from("/sbin/computer-guest-agent"),
            reap_orphans: true,
            can_power_off: true,
            max_conns: 32,
            display_range: 1..=99,
            start_parked: false,
        }
    }
}

/// An agent that could not start.
#[derive(Debug)]
pub struct AgentError(pub String);

impl std::fmt::Display for AgentError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for AgentError {}

struct Workload {
    id: u32,
    child: Child,
}

/// Where the guest is in the life of a snapshot.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Phase {
    /// Serving normally under its session key.
    Live,
    /// Parked for a snapshot, or restored from one and not yet re-keyed: answers only `Restore`.
    Parked,
}

/// The agent. Cheap to share: every method takes `&self`.
pub struct Agent {
    cfg: GuestConfig,
    key: Mutex<[u8; KEY_LEN]>,
    phase: Mutex<Phase>,
    /// A re-key happened: this guest was restored, and may not be parked again.
    rekeyed: AtomicBool,
    opts: AgentOptions,
    started: Instant,
    xvfb: Mutex<Option<XvfbServer>>,
    addr: DisplayAddr,
    xauthority: PathBuf,
    caps: Caps,
    workloads: Mutex<Vec<Workload>>,
    next_workload: AtomicU32,
    stop: AtomicBool,
    conns: Mutex<HashMap<u64, Box<dyn Duplex>>>,
    next_conn: AtomicU64,
    role_counts: [AtomicUsize; 5],
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|p| p.into_inner())
}

fn role_index(r: Role) -> usize {
    match r {
        Role::Control => 0,
        Role::Frames => 1,
        Role::Input => 2,
        Role::Heartbeat => 3,
        Role::Restore => 4,
    }
}

fn role_limit(r: Role) -> usize {
    match r {
        Role::Control => 2,
        Role::Frames => 8,
        Role::Input => 4,
        Role::Heartbeat => 2,
        Role::Restore => 1,
    }
}

/// True when the only network device is loopback. A missing directory counts as "cannot tell",
/// which is not a pass.
pub fn only_loopback(net_dir: &std::path::Path) -> bool {
    match std::fs::read_dir(net_dir) {
        Ok(rd) => rd.flatten().all(|e| e.file_name() == "lo"),
        Err(_) => false,
    }
}

struct ConnGuard<'a> {
    agent: &'a Agent,
    id: u64,
    role: Option<Role>,
}

impl Drop for ConnGuard<'_> {
    fn drop(&mut self) {
        lock(&self.agent.conns).remove(&self.id);
        if let Some(r) = self.role {
            self.agent.role_counts[role_index(r)].fetch_sub(1, Ordering::SeqCst);
        }
    }
}

impl Agent {
    /// Creates the run directory, starts the display, checks the network, and returns the agent.
    pub fn start(cfg: GuestConfig, opts: AgentOptions) -> Result<Arc<Agent>, AgentError> {
        let key = cfg
            .session_key()
            .ok_or_else(|| AgentError("bad session key".into()))?;
        let err = |what: &str, e: &dyn std::fmt::Display| AgentError(format!("{what}: {e}"));
        std::fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(&opts.run_dir)
            .map_err(|e| err("run dir", &e))?;
        std::fs::set_permissions(&opts.run_dir, std::fs::Permissions::from_mode(0o700))
            .map_err(|e| err("run dir mode", &e))?;
        for d in [&opts.home, &opts.tmp] {
            std::fs::DirBuilder::new()
                .recursive(true)
                .mode(0o700)
                .create(d)
                .map_err(|e| err("directory", &e))?;
        }
        if let Some((uid, gid)) = opts.drop_to {
            for d in [&opts.run_dir, &opts.home] {
                chown(d, uid, gid).map_err(|e| err("chown", &e))?;
            }
        }
        let net_ok = only_loopback(&opts.net_dir);
        if !cfg.network && !net_ok {
            return Err(AgentError(
                "the host promised no network device, but the guest has one: refusing to start"
                    .into(),
            ));
        }

        let mut xo = XvfbOptions::new(opts.run_dir.clone());
        xo.width = cfg.width;
        xo.height = cfg.height;
        xo.xvfb = opts.xvfb.clone();
        xo.socket_dir = opts.socket_dir.clone();
        xo.display_range = opts.display_range.clone();
        xo.start_timeout = Duration::from_secs(20);
        let auth_path = opts.run_dir.join("Xauthority");
        let drop_to = opts.drop_to;
        let hook_auth = auth_path.clone();
        xo.configure = Some(Arc::new(move |cmd: &mut Command| {
            if let Some((uid, gid)) = drop_to {
                // The cookie file was just written by the agent; the display runs as the workload
                // user and must be able to read it.
                let _ = chown(&hook_auth, uid, gid);
                cmd.uid(uid).gid(gid);
            }
        }));
        let xvfb = XvfbServer::start(xo).map_err(|e| err("display", &e))?;
        let addr = xvfb.addr().clone();
        let xauthority = xvfb.xauthority().clone();

        let mut caps = Caps::DISPLAY | Caps::INPUT | Caps::EXEC;
        if net_ok {
            caps |= Caps::NO_NETWORK;
        }
        if opts.drop_to.is_some_and(|(u, _)| u != 0) {
            caps |= Caps::WORKLOAD_UNPRIVILEGED;
        }
        if opts.can_power_off {
            caps |= Caps::SHUTDOWN;
        }
        let phase = if opts.start_parked {
            Phase::Parked
        } else {
            Phase::Live
        };
        Ok(Arc::new(Agent {
            cfg,
            key: Mutex::new(key),
            phase: Mutex::new(phase),
            rekeyed: AtomicBool::new(false),
            opts,
            started: Instant::now(),
            xvfb: Mutex::new(Some(xvfb)),
            addr,
            xauthority,
            caps: Caps(caps),
            workloads: Mutex::new(Vec::new()),
            next_workload: AtomicU32::new(1),
            stop: AtomicBool::new(false),
            conns: Mutex::new(HashMap::new()),
            next_conn: AtomicU64::new(1),
            role_counts: Default::default(),
        }))
    }

    /// What the agent reports in `HelloAck`.
    pub fn caps(&self) -> Caps {
        self.caps
    }

    /// True once a shutdown was requested.
    pub fn is_stopping(&self) -> bool {
        self.stop.load(Ordering::SeqCst)
    }

    /// Asks `serve` to return.
    pub fn request_shutdown(&self) {
        self.stop.store(true, Ordering::SeqCst);
    }

    fn display_up(&self) -> bool {
        lock(&self.xvfb)
            .as_mut()
            .is_some_and(XvfbServer::is_running)
    }

    /// Accepts connections until a shutdown is requested, then stops everything: connections,
    /// workloads, the display. Returns when the guest is ready to power off.
    pub fn serve(self: &Arc<Self>, listener: &dyn Listener) {
        let mut last_reap = Instant::now();
        while !self.is_stopping() {
            match listener.try_accept() {
                Ok(Some((stream, peer))) => self.spawn_connection(stream, peer),
                Ok(None) => std::thread::sleep(Duration::from_millis(15)),
                Err(_) => std::thread::sleep(Duration::from_millis(100)),
            }
            if self.opts.reap_orphans && last_reap.elapsed() > Duration::from_millis(250) {
                self.reap_orphans();
                last_reap = Instant::now();
            }
        }
        self.terminate();
    }

    /// Closes every connection, kills every workload and stops the display. Idempotent.
    pub fn terminate(&self) {
        self.request_shutdown();
        for (_, c) in lock(&self.conns).drain() {
            let _ = c.shutdown();
        }
        for w in lock(&self.workloads).iter_mut() {
            if let Some(pid) = i32::try_from(w.child.id())
                .ok()
                .and_then(rustix::process::Pid::from_raw)
            {
                let _ = rustix::process::kill_process_group(pid, rustix::process::Signal::KILL);
            }
            let _ = w.child.kill();
            let _ = w.child.wait();
        }
        if let Some(mut x) = lock(&self.xvfb).take() {
            x.stop();
        }
    }

    fn spawn_connection(self: &Arc<Self>, stream: Box<dyn Duplex>, peer: Peer) {
        if self.opts.require_host_cid && peer.vsock_cid != Some(crate::vsock::CID_HOST) {
            let _ = stream.shutdown();
            return;
        }
        let id = self.next_conn.fetch_add(1, Ordering::SeqCst);
        {
            let mut conns = lock(&self.conns);
            if conns.len() >= self.opts.max_conns {
                let _ = stream.shutdown();
                return;
            }
            match stream.try_clone_box() {
                Ok(c) => {
                    conns.insert(id, c);
                }
                Err(_) => return,
            }
        }
        let me = self.clone();
        let spawned = std::thread::Builder::new()
            .name(format!("conn-{id}"))
            .spawn(move || {
                let mut guard = ConnGuard {
                    agent: &me,
                    id,
                    role: None,
                };
                let mut stream = stream;
                let _ = me.handle(&mut stream, &mut guard);
                let _ = stream.shutdown();
            });
        if spawned.is_err() {
            lock(&self.conns).remove(&id);
        }
    }

    /// Handshake and dispatch for one connection.
    fn handle(&self, s: &mut Box<dyn Duplex>, guard: &mut ConnGuard<'_>) -> Result<(), ProtoError> {
        s.set_timeouts(Some(HANDSHAKE_TIMEOUT), Some(WRITE_TIMEOUT))?;
        let Msg::Hello {
            version,
            role,
            nonce: nonce_h,
        } = proto::read_msg(s)?
        else {
            return refuse(s, ErrorCode::NotAllowed, "expected Hello");
        };
        if version != VERSION {
            return refuse(s, ErrorCode::Invalid, "unsupported protocol version");
        }
        // A parked guest answers only the Restore role; a live one never answers it. Said before
        // anything is proven, so a peer learns nothing but "not now".
        if !self.role_allowed(role) {
            return refuse(
                s,
                ErrorCode::NotAllowed,
                if role == Role::Restore {
                    "not parked"
                } else {
                    "parked: waiting to be restored"
                },
            );
        }
        let mut nonce_g = [0u8; NONCE_LEN];
        getrandom::fill(&mut nonce_g).map_err(|_| ProtoError::Malformed("no randomness"))?;
        let key_at_hello = *lock(&self.key);
        proto::write_msg(
            s,
            &Msg::HelloAck {
                version: VERSION,
                caps: self.caps,
                nonce: nonce_g,
                mac: proto::guest_mac(&key_at_hello, role, &nonce_h, &nonce_g),
                width: self.cfg.width,
                height: self.cfg.height,
            },
        )?;
        let Msg::Auth { mac } = proto::read_msg(s)? else {
            return refuse(s, ErrorCode::NotAllowed, "expected Auth");
        };
        // The key and the phase are read again here: a handshake that began under the old key and
        // finishes after a re-key must not get in on it.
        let key_now = *lock(&self.key);
        if key_now != key_at_hello
            || !proto::macs_equal(&mac, &proto::host_mac(&key_now, role, &nonce_h, &nonce_g))
        {
            return refuse(s, ErrorCode::Auth, "authentication failed");
        }
        if !self.role_allowed(role) {
            return refuse(s, ErrorCode::NotAllowed, "the guest changed state");
        }
        // Count the role only after authentication, so unauthenticated peers cannot use up slots.
        let n = self.role_counts[role_index(role)].fetch_add(1, Ordering::SeqCst);
        guard.role = Some(role);
        if n >= role_limit(role) {
            return refuse(s, ErrorCode::Limit, "too many connections for this role");
        }
        proto::write_msg(s, &Msg::AuthOk)?;
        match role {
            Role::Heartbeat => self.heartbeat(s),
            Role::Control => self.control(s, guard.id),
            Role::Frames => self.frames(s),
            Role::Input => self.input(s),
            Role::Restore => self.restore(s, &nonce_h),
        }
    }

    fn role_allowed(&self, role: Role) -> bool {
        match *lock(&self.phase) {
            Phase::Parked => role == Role::Restore,
            Phase::Live => role != Role::Restore,
        }
    }

    /// True once any workload has ever been started in this guest.
    fn has_run_workload(&self) -> bool {
        self.next_workload.load(Ordering::SeqCst) > 1 || !lock(&self.workloads).is_empty()
    }

    /// `Park`: ready for a snapshot. Only before any workload, only once, never after a re-key.
    fn park(&self, except_conn: u64) -> Result<(), (ErrorCode, String)> {
        let mut phase = lock(&self.phase);
        if self.rekeyed.load(Ordering::SeqCst) {
            return Err((
                ErrorCode::NotAllowed,
                "a restored guest cannot be parked".into(),
            ));
        }
        if self.has_run_workload() {
            return Err((
                ErrorCode::NotAllowed,
                "a workload has run in this guest".into(),
            ));
        }
        if *phase == Phase::Parked {
            return Err((ErrorCode::NotAllowed, "already parked".into()));
        }
        *phase = Phase::Parked;
        drop(phase);
        // A marker for the fake VMM, which has no memory to snapshot (the real one needs none).
        let _ = std::fs::write(self.opts.run_dir.join("parked"), b"");
        // Nothing authenticated under the soon-to-be-shared key stays connected.
        for (id, c) in lock(&self.conns).iter() {
            if *id != except_conn {
                let _ = c.shutdown();
            }
        }
        Ok(())
    }

    /// The Restore role's one exchange.
    fn restore(
        &self,
        s: &mut Box<dyn Duplex>,
        _hello_nonce: &[u8; NONCE_LEN],
    ) -> Result<(), ProtoError> {
        s.set_timeouts(Some(HANDSHAKE_TIMEOUT), Some(WRITE_TIMEOUT))?;
        let Msg::Rekey { nonce, sealed, mac } = proto::read_msg(s)? else {
            return refuse(s, ErrorCode::NotAllowed, "expected Rekey");
        };
        let new_key = {
            // Check and swap under one lock: two racing Rekeys cannot both win.
            let mut phase = lock(&self.phase);
            if *phase != Phase::Parked {
                drop(phase);
                return refuse(s, ErrorCode::NotAllowed, "not parked");
            }
            if self.has_run_workload() {
                drop(phase);
                return refuse(s, ErrorCode::NotAllowed, "a workload has run in this guest");
            }
            let mut key = lock(&self.key);
            let Some(new_key) = proto::open_rekey(&key, &nonce, &sealed, &mac) else {
                drop(key);
                drop(phase);
                return refuse(s, ErrorCode::Auth, "rekey refused");
            };
            // The old key stops existing here. (Best effort: copies the compiler made of it, and
            // the snapshot file, are outside the agent's reach; see docs/desktop/computers/microvm.md.)
            *key = new_key;
            self.rekeyed.store(true, Ordering::SeqCst);
            *phase = Phase::Live;
            new_key
        };
        proto::write_msg(
            s,
            &Msg::RekeyOk {
                mac: proto::rekey_ok_mac(&new_key, &nonce),
            },
        )
    }

    fn heartbeat(&self, s: &mut Box<dyn Duplex>) -> Result<(), ProtoError> {
        s.set_timeouts(Some(HEARTBEAT_IDLE), Some(WRITE_TIMEOUT))?;
        loop {
            match proto::read_msg(s)? {
                Msg::Ping { seq } => proto::write_msg(
                    s,
                    &Msg::Pong {
                        seq,
                        display_up: self.display_up(),
                    },
                )?,
                _ => {
                    return refuse(
                        s,
                        ErrorCode::NotAllowed,
                        "not allowed on a heartbeat connection",
                    )
                }
            }
        }
    }

    fn control(&self, s: &mut Box<dyn Duplex>, conn: u64) -> Result<(), ProtoError> {
        s.set_timeouts(None, Some(WRITE_TIMEOUT))?;
        loop {
            match proto::read_msg(s)? {
                Msg::Exec(x) => match self.exec(&x) {
                    Ok(id) => proto::write_msg(s, &Msg::ExecOk { id })?,
                    Err((code, m)) => proto::write_msg(s, &Msg::Error { code, message: m })?,
                },
                Msg::Status => proto::write_msg(s, &Msg::StatusReply(self.status()))?,
                Msg::Park => match self.park(conn) {
                    Ok(()) => {
                        proto::write_msg(s, &Msg::ParkOk)?;
                        return Ok(());
                    }
                    Err((code, message)) => proto::write_msg(s, &Msg::Error { code, message })?,
                },
                Msg::Shutdown => {
                    proto::write_msg(s, &Msg::ShutdownAck)?;
                    self.request_shutdown();
                    return Ok(());
                }
                _ => {
                    return refuse(
                        s,
                        ErrorCode::NotAllowed,
                        "not allowed on a control connection",
                    )
                }
            }
        }
    }

    fn frames(&self, s: &mut Box<dyn Duplex>) -> Result<(), ProtoError> {
        s.set_timeouts(None, Some(WRITE_TIMEOUT))?;
        let mut frames = match X11Frames::connect(&self.addr, true) {
            Ok(f) => f,
            Err(e) => return refuse(s, ErrorCode::Failed, &format!("display: {e}")),
        };
        loop {
            match proto::read_msg(s)? {
                Msg::Size => match frames.size() {
                    Ok((width, height)) => proto::write_msg(s, &Msg::SizeReply { width, height })?,
                    Err(e) => return refuse(s, ErrorCode::Failed, &e.0),
                },
                Msg::Grab(rect) => {
                    let (w, h) = match frames.size() {
                        Ok(sz) => sz,
                        Err(e) => return refuse(s, ErrorCode::Failed, &e.0),
                    };
                    let inside = rect.intersect(&Rect::full(w, h)) == rect;
                    if rect.is_empty() || !inside || rect.area() * 4 > MAX_PIXEL_BYTES {
                        proto::write_msg(
                            s,
                            &Msg::Error {
                                code: ErrorCode::Invalid,
                                message: "rectangle outside the screen or too large".into(),
                            },
                        )?;
                        continue;
                    }
                    match frames.grab(rect) {
                        Ok(data) => proto::write_msg(s, &Msg::Pixels { rect, data })?,
                        Err(e) => return refuse(s, ErrorCode::Failed, &e.0),
                    }
                }
                Msg::Damage => match frames.damage() {
                    Ok(d) => proto::write_msg(s, &Msg::DamageReply(d))?,
                    Err(e) => return refuse(s, ErrorCode::Failed, &e.0),
                },
                _ => {
                    return refuse(
                        s,
                        ErrorCode::NotAllowed,
                        "not allowed on a frames connection",
                    )
                }
            }
        }
    }

    fn input(&self, s: &mut Box<dyn Duplex>) -> Result<(), ProtoError> {
        s.set_timeouts(None, Some(WRITE_TIMEOUT))?;
        let mut input = match X11Input::connect(&self.addr) {
            Ok(i) => i,
            Err(e) => return refuse(s, ErrorCode::Failed, &format!("display: {e}")),
        };
        // Whatever ends this connection, nothing stays pressed.
        let result = (|| loop {
            match proto::read_msg(s)? {
                Msg::Key { down, keysym } => match input.key(down, keysym) {
                    Ok(()) | Err(SinkError::Refused) => {}
                    Err(SinkError::Fatal(m)) => return refuse(s, ErrorCode::Failed, &m),
                },
                Msg::Pointer { buttons, x, y } => match input.pointer(buttons, x, y) {
                    Ok(()) | Err(SinkError::Refused) => {}
                    Err(SinkError::Fatal(m)) => return refuse(s, ErrorCode::Failed, &m),
                },
                Msg::ReleaseAll => input.release_all(),
                _ => {
                    return refuse(
                        s,
                        ErrorCode::NotAllowed,
                        "not allowed on an input connection",
                    )
                }
            }
        })();
        input.release_all();
        result
    }

    fn status(&self) -> StatusInfo {
        let workloads = lock(&self.workloads)
            .iter_mut()
            .map(|w| match w.child.try_wait() {
                Ok(Some(st)) => WireWorkload {
                    id: w.id,
                    running: false,
                    exit_code: Some(st.code().unwrap_or_else(|| 128 + st.signal().unwrap_or(0))),
                },
                Ok(None) => WireWorkload {
                    id: w.id,
                    running: true,
                    exit_code: None,
                },
                Err(_) => WireWorkload {
                    id: w.id,
                    running: false,
                    exit_code: None,
                },
            })
            .collect();
        StatusInfo {
            display_up: self.display_up(),
            uptime_ms: u64::try_from(self.started.elapsed().as_millis()).unwrap_or(u64::MAX),
            workloads,
        }
    }

    fn exec(&self, x: &ExecRequest) -> Result<u32, (ErrorCode, String)> {
        validate_exec(x).map_err(|m| (ErrorCode::Invalid, m))?;
        if self.is_stopping() {
            return Err((ErrorCode::Failed, "the guest is shutting down".into()));
        }
        let mut ws = lock(&self.workloads);
        if ws.len() >= MAX_WORKLOADS {
            return Err((ErrorCode::Limit, "too many workloads".into()));
        }
        let mut cmd = Command::new(&self.opts.shim_exe);
        cmd.args(shim_args(&x.limits, &x.program, &x.args))
            .env_clear()
            .env("PATH", "/usr/local/bin:/usr/bin:/bin")
            .env("HOME", &self.opts.home)
            .env("TMPDIR", &self.opts.tmp)
            .env("XDG_RUNTIME_DIR", &self.opts.tmp)
            .env("DISPLAY", self.addr.display_string())
            .env("XAUTHORITY", &self.xauthority)
            .env("LANG", "C.UTF-8")
            .envs(x.env.iter().map(|(k, v)| (k.as_str(), v.as_str())))
            .current_dir(&self.opts.home)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .process_group(0);
        if let Some((uid, gid)) = self.opts.drop_to {
            cmd.uid(uid).gid(gid);
        }
        let child = cmd
            .spawn()
            .map_err(|e| (ErrorCode::Failed, format!("cannot start the workload: {e}")))?;
        let id = self.next_workload.fetch_add(1, Ordering::SeqCst);
        ws.push(Workload { id, child });
        Ok(id)
    }

    /// Reaps zombies the agent did not start itself (orphans re-parented to PID 1). Our own
    /// children are reaped through their `Child` handles; this never touches them.
    fn reap_orphans(&self) {
        let me = i64::from(std::process::id());
        let mut tracked: Vec<u32> = lock(&self.workloads).iter().map(|w| w.child.id()).collect();
        if let Some(x) = lock(&self.xvfb).as_ref() {
            tracked.extend(x.pid());
        }
        let Ok(rd) = std::fs::read_dir("/proc") else {
            return;
        };
        for e in rd.flatten() {
            let Some(pid) = e.file_name().to_str().and_then(|n| n.parse::<u32>().ok()) else {
                continue;
            };
            if tracked.contains(&pid) {
                continue;
            }
            let Ok(stat) = std::fs::read_to_string(format!("/proc/{pid}/stat")) else {
                continue;
            };
            let Some(rest) = stat.rsplit_once(')').map(|(_, r)| r) else {
                continue;
            };
            let mut f = rest.split_whitespace();
            let (Some(state), Some(ppid)) = (f.next(), f.next()) else {
                continue;
            };
            if state == "Z" && ppid.parse::<i64>() == Ok(me) {
                if let Some(p) = i32::try_from(pid)
                    .ok()
                    .and_then(rustix::process::Pid::from_raw)
                {
                    let _ = rustix::process::waitpid(Some(p), rustix::process::WaitOptions::NOHANG);
                }
            }
        }
    }
}

/// Sends an `Error` and ends the connection.
fn refuse(s: &mut Box<dyn Duplex>, code: ErrorCode, m: &str) -> Result<(), ProtoError> {
    let _ = proto::write_msg(
        s,
        &Msg::Error {
            code,
            message: m.chars().take(200).collect(),
        },
    );
    Ok(())
}

fn chown(path: &std::path::Path, uid: u32, gid: u32) -> std::io::Result<()> {
    rustix::fs::chown(
        path,
        Some(rustix::fs::Uid::from_raw(uid)),
        Some(rustix::fs::Gid::from_raw(gid)),
    )
    .map_err(std::io::Error::from)
}
