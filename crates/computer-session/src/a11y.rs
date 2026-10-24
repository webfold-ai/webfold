//! Accessibility (AT-SPI2) for Computers.
//!
//! Three pieces, all opt-in (`feature = "a11y"`, and `ComputerSpec::a11y` per Computer):
//!
//! * [`A11yBackend`] wraps any [`ComputerBackend`]. For a Computer whose spec asks for it, it starts
//!   a private accessibility bus ([`computer_a11y::A11yBus`]) next to the desktop, makes every
//!   workload inherit that bus's environment, and tears the bus down with the Computer. Computers
//!   that do not ask for it are untouched.
//! * [`A11yGate`] fences accessibility **actions** with the takeover arbiter, exactly as
//!   `x11_action::InputGate` fences XTEST input: the decision and the action happen under the
//!   Computer's one lock, so a takeover cannot land between them, and after a handback nothing is
//!   sent until the agent resumes. Reads (observing the tree) are never gated.
//! * [`authorize`] turns a capability token into the access an MCP session may have to the bus.

use crate::backend::{
    BackendError, ComputerBackend, ComputerSpec, HardeningReport, Instance, Terminator, WorkloadId,
    WorkloadSpec, WorkloadStatus,
};
use crate::capability::Scope;
use crate::computer::{AgentHandle, Computer, ComputerError};
use crate::enforcement::{
    ControlReport, EnforceMode, EnforcementState, GapCode, HardeningRefusal, NotEnforced,
};
use crate::harden::{install, ChildPolicy, Rlimit};
use crate::ids::ComputerId;
use atspi_perception::agent::ActResult;
use atspi_perception::gate::{refused, ActGate, GateFuture};
use atspi_perception::{ActError, ActErrorCode};
use computer_a11y::{A11yBus, A11yConfig};
use computer_rfb::{FrameSource, InputSink};
use computer_x11::DisplayAddr;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

/// How long a gated accessibility action may hold the Computer's lock. A takeover, a handback and
/// every status request wait behind it, so an application that never answers delays them by at
/// most this long. When the budget runs out the call is cancelled (dropping the future abandons the
/// D-Bus call) and the action is reported as having possibly taken effect.
///
/// The lock is kept on purpose: an action in flight must finish, or be abandoned, before a takeover
/// is acknowledged, so that no agent action is issued after the acknowledgement. The price is the
/// takeover latency bounded here. Measured on a normal application an action takes a few
/// milliseconds; 500 ms is about a hundred times that.
pub const DEFAULT_LOCK_BUDGET: Duration = Duration::from_millis(500);

/// A backend that adds a private accessibility bus to Computers whose spec asks for one.
pub struct A11yBackend<B> {
    inner: B,
    cfg: A11yConfig,
}

impl<B: ComputerBackend> A11yBackend<B> {
    /// Wraps `inner`. Bus directories live under `root/.a11y/` (`root` is typically the inner
    /// backend's session base directory: private, owned by the gateway user). Helpers run with
    /// `no_new_privs` and resource limits.
    pub fn new(inner: B, root: PathBuf) -> Self {
        let mut cfg = A11yConfig::new(root);
        cfg.configure = Some(helper_policy(None));
        Self { inner, cfg }
    }

    /// Wraps `inner` with an explicit bus configuration.
    pub fn with_config(inner: B, cfg: A11yConfig) -> Self {
        Self { inner, cfg }
    }

    /// Kills and removes buses left by a gateway that died without cleaning up.
    pub fn reap_stale(&self) -> usize {
        computer_a11y::reap_stale(&self.cfg.root)
    }
}

impl<B: ComputerBackend> ComputerBackend for A11yBackend<B> {
    fn name(&self) -> &'static str {
        self.inner.name()
    }

    fn create(
        &self,
        id: &ComputerId,
        spec: &ComputerSpec,
    ) -> Result<Box<dyn Instance>, BackendError> {
        // The bus helpers can run under a private uid only with libnss_wrapper (see
        // `A11yConfig::nss_wrapper`). Without it a Computer that would get a private uid does not.
        let wrapper_missing = spec.a11y
            && self.cfg.nss_wrapper.is_none()
            && spec.hardening.private_uid != crate::PrivateUid::Off;
        let mut effective = spec.clone();
        let mut uid_note = None;
        if wrapper_missing {
            let gap = NotEnforced::new(
                "uid_isolation",
                GapCode::UidSwitchUnavailable,
                "libnss_wrapper.so (package libnss-wrapper) is not installed; the accessibility bus cannot run under a private uid",
            );
            if spec.hardening.private_uid == crate::PrivateUid::Required {
                return Err(BackendError::HardeningRefused(HardeningRefusal {
                    gaps: vec![gap],
                }));
            }
            effective.hardening.private_uid = crate::PrivateUid::Off;
            uid_note = Some(gap);
        }
        let inner = self.inner.create(id, &effective)?;
        if !spec.a11y {
            return Ok(inner);
        }
        // The bus helpers run as the Computer's own user when it has one: the daemon admits only
        // its own uid, so the workloads (same uid) can connect and another Computer's cannot.
        let mut cfg = self.cfg.clone();
        if let Some(identity) = inner.identity() {
            cfg.owner = Some(identity);
            cfg.configure = Some(helper_policy(Some(identity)));
        }
        // On failure `inner` is dropped, which destroys the desktop it just started.
        let bus = A11yBus::start(&cfg, id.as_str())
            .map_err(|e| BackendError::Failed(format!("accessibility bus: {e}")))?;
        // Publish the bus address on the display, as a desktop session does. Qt 5 reads it
        // synchronously at start-up; without it an application that starts quickly never
        // registers (see docs/computers/a11y.md, "Toolkits").
        if let Some(addr) = inner.x11_addr() {
            addr.set_root_property("AT_SPI_BUS", bus.a11y_address())
                .map_err(|e| BackendError::Failed(format!("AT_SPI_BUS on the display: {e}")))?;
        }
        Ok(Box::new(A11yInstance {
            inner,
            bus,
            uid_note,
        }))
    }
}

/// Limits for the bus helpers: `no_new_privs` and rlimits, as the given user when there is one.
/// They are trusted system daemons, not the workload: they are not placed in the Computer's
/// cgroup and take no seccomp filter. Their teardown is the bus directory's own process-group kill.
fn helper_policy(identity: Option<(u32, u32)>) -> computer_a11y::ConfigureFn {
    Arc::new(move |cmd| {
        install(
            cmd,
            ChildPolicy {
                rlimits: vec![
                    Rlimit::Core(0),
                    Rlimit::OpenFiles(1024),
                    Rlimit::AddressSpace(1 << 30),
                    Rlimit::FileSize(16 << 20),
                ],
                landlock: None,
                seccomp: None,
                cgroup_procs: None,
                identity,
            },
        );
    })
}

/// An instance plus its accessibility bus.
struct A11yInstance {
    inner: Box<dyn Instance>,
    bus: A11yBus,
    /// Why this Computer has no private uid although one was asked for, when that is the bus's doing.
    uid_note: Option<NotEnforced>,
}

impl Instance for A11yInstance {
    fn size(&self) -> (u16, u16) {
        self.inner.size()
    }

    fn frame_source(&self) -> Result<Box<dyn FrameSource>, BackendError> {
        self.inner.frame_source()
    }

    fn input_sink(&self) -> Result<Box<dyn InputSink>, BackendError> {
        self.inner.input_sink()
    }

    fn x11_addr(&self) -> Option<DisplayAddr> {
        self.inner.x11_addr()
    }

    fn a11y_address(&self) -> Option<String> {
        Some(self.bus.a11y_address().to_string())
    }

    fn identity(&self) -> Option<(u32, u32)> {
        self.inner.identity()
    }

    fn enforcement(&self) -> crate::EnforcementReport {
        let mut report = self.inner.enforcement();
        if let Some(gap) = &self.uid_note {
            report.uid = ControlReport {
                mode: EnforceMode::BestEffort,
                state: EnforcementState::Unavailable,
                enforced: Vec::new(),
                gaps: vec![gap.clone()],
            };
        }
        report
    }

    fn exec(&mut self, spec: &WorkloadSpec) -> Result<WorkloadId, BackendError> {
        // The Computer's bus replaces anything the caller put in these variables: a workload must
        // never be pointed at another bus (the host's, or another Computer's).
        let mut spec = spec.clone();
        spec.env
            .retain(|(k, _)| !A11yBus::env_names().contains(&k.as_str()));
        spec.env.extend(self.bus.workload_env());
        self.inner.exec(&spec)
    }

    fn kill_workload(&mut self, id: WorkloadId) -> bool {
        self.inner.kill_workload(id)
    }

    fn workloads(&mut self) -> Vec<WorkloadStatus> {
        self.inner.workloads()
    }

    fn is_alive(&mut self) -> bool {
        self.inner.is_alive()
    }

    fn hardening(&self) -> HardeningReport {
        self.inner.hardening()
    }

    fn process_ids(&self) -> Vec<u32> {
        let mut pids = self.inner.process_ids();
        pids.extend(self.bus.pids());
        pids
    }

    fn terminator(&self) -> Terminator {
        let inner = self.inner.terminator();
        let bus = self.bus.terminator();
        Arc::new(move || {
            inner();
            bus();
        })
    }

    fn destroy(&mut self) {
        self.inner.destroy();
        self.bus.shutdown();
    }
}

/// The takeover arbiter as an [`ActGate`] for accessibility actions.
#[derive(Clone, Debug)]
pub struct A11yGate {
    agent: AgentHandle,
    budget: Duration,
}

impl A11yGate {
    /// A gate for `agent` with the default lock budget.
    pub fn new(agent: AgentHandle) -> Self {
        Self {
            agent,
            budget: DEFAULT_LOCK_BUDGET,
        }
    }

    /// Changes how long one action may hold the Computer's lock.
    pub fn with_budget(mut self, budget: Duration) -> Self {
        self.budget = budget;
        self
    }
}

impl ActGate for A11yGate {
    fn permit_and_run<'a>(&'a self, act: GateFuture<'a>) -> GateFuture<'a> {
        Box::pin(async move { run_gated(&self.agent, self.budget, act).await })
    }
}

impl ActGate for AgentHandle {
    fn permit_and_run<'a>(&'a self, act: GateFuture<'a>) -> GateFuture<'a> {
        Box::pin(async move { run_gated(self, DEFAULT_LOCK_BUDGET, act).await })
    }
}

async fn run_gated(
    agent: &AgentHandle,
    budget: Duration,
    act: GateFuture<'_>,
) -> ActResult<atspi_perception::actuate::Performed> {
    use tokio::runtime::{Handle, RuntimeFlavor};
    // The decision and the action share one lock, and the lock is a blocking one, so the action
    // is driven to completion on this thread while the runtime keeps running elsewhere. That
    // needs a multi-thread runtime; on any other, fail closed rather than hold the lock across a
    // suspension point.
    let Ok(rt) = Handle::try_current() else {
        return Err(refused("no async runtime to run the action on"));
    };
    if rt.runtime_flavor() != RuntimeFlavor::MultiThread {
        return Err(refused(
            "accessibility actions need a multi-thread async runtime",
        ));
    }
    let outcome = agent
        .guarded(|| tokio::task::block_in_place(|| rt.block_on(tokio::time::timeout(budget, act))));
    match outcome {
        Err(refusal) => Err(refused(format!(
            "{} (re-observe, then resume)",
            refusal.code()
        ))),
        Ok(Ok(result)) => result,
        Ok(Err(_elapsed)) => Err(ActError::new(
            ActErrorCode::ActuationFailed,
            format!(
                "the application did not answer within {budget:?}; the action may have taken effect"
            ),
            "re-observe before acting again",
        )),
    }
}

/// How hard [`exec_until_registered`] tries.
#[derive(Clone, Copy, Debug)]
pub struct RegistrationPolicy {
    /// Starts at most, including the first.
    pub attempts: u32,
    /// How long one start may take to appear on the accessibility bus.
    pub within: Duration,
}

impl Default for RegistrationPolicy {
    fn default() -> Self {
        Self {
            attempts: 5,
            within: Duration::from_secs(15),
        }
    }
}

/// Starts `spec` and waits until an application named `app` is on the Computer's accessibility bus.
///
/// Some toolkits (measured: Qt 5 on Wayland) start their accessibility bridge before the bus has
/// answered, and then never register. A start that does not register within `policy.within` is
/// killed and started again, at most `policy.attempts` times. Each restart is logged with its
/// attempt and reason (target `computer_session::registration`). Returns the workload and how many
/// starts it took.
pub fn exec_until_registered(
    c: &crate::Computer,
    spec: &crate::WorkloadSpec,
    app: &str,
    policy: RegistrationPolicy,
) -> Result<(crate::WorkloadId, u32), crate::ComputerError> {
    let addr = c.a11y_address().ok_or_else(|| {
        crate::ComputerError::Backend("the Computer has no accessibility bus".into())
    })?;
    for attempt in 1..=policy.attempts.max(1) {
        let id = c.exec(spec)?;
        if wait_registered(&addr, app, policy.within) {
            return Ok((id, attempt));
        }
        tracing::warn!(
            target: "computer_session::registration",
            computer = %c.id(),
            app,
            attempt,
            "application did not register on the accessibility bus; killing it and starting it again"
        );
        c.kill_workload(id);
    }
    Err(crate::ComputerError::Backend(format!(
        "{app} did not register on the accessibility bus in {} starts",
        policy.attempts.max(1)
    )))
}

/// Polls the bus until an application named `app` is listed. Runs on its own thread, so it works
/// whatever runtime the caller is in.
fn wait_registered(addr: &str, app: &str, within: Duration) -> bool {
    let (addr, app) = (addr.to_string(), app.to_string());
    std::thread::spawn(move || {
        let Ok(rt) = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
        else {
            return false;
        };
        rt.block_on(async {
            let deadline = std::time::Instant::now() + within;
            loop {
                if let Ok(p) =
                    atspi_perception::Perception::connect_address(&addr, Duration::from_secs(2))
                        .await
                {
                    if let Ok(apps) = p.applications().await {
                        if apps.iter().any(|a| a.name == app) {
                            return true;
                        }
                    }
                }
                if std::time::Instant::now() >= deadline {
                    return false;
                }
                tokio::time::sleep(Duration::from_millis(100)).await;
            }
        })
    })
    .join()
    .unwrap_or(false)
}

/// The window manager's answer about which window is active, read from the Computer's display.
/// Hand it to `DesktopSession::with_active_window`; see [`atspi_perception::ActiveWindow`] for
/// when it is consulted.
#[derive(Clone, Debug)]
pub struct X11ActiveWindow {
    display: DisplayAddr,
}

impl X11ActiveWindow {
    /// For the display of one Computer (`Computer::x11_addr`).
    pub fn new(display: DisplayAddr) -> Self {
        Self { display }
    }
}

impl atspi_perception::ActiveWindow for X11ActiveWindow {
    fn active_window(&self) -> Option<atspi_perception::ActiveWindowInfo> {
        let w = self.display.active_window().ok()??;
        Some(atspi_perception::ActiveWindowInfo {
            pid: w.pid,
            title: w.title,
        })
    }
}

/// The focused window of a Computer's Sway, read over its IPC socket (the i3 protocol:
/// `GET_TREE`). The Wayland counterpart of [`X11ActiveWindow`].
#[derive(Clone, Debug)]
pub struct SwayActiveWindow {
    runtime_dir: std::path::PathBuf,
}

impl SwayActiveWindow {
    /// For the Sway whose runtime directory is `runtime_dir` (`wm::wayland_runtime_dir`).
    pub fn new(runtime_dir: std::path::PathBuf) -> Self {
        Self { runtime_dir }
    }

    fn query(&self) -> Option<serde_json::Value> {
        use std::io::{Read, Write};
        const GET_TREE: u32 = 4;
        let socket = std::fs::read_dir(&self.runtime_dir)
            .ok()?
            .flatten()
            .map(|e| e.path())
            .find(|p| {
                p.file_name()
                    .and_then(|n| n.to_str())
                    .is_some_and(|n| n.starts_with("sway-ipc.") && n.ends_with(".sock"))
            })?;
        let mut stream = std::os::unix::net::UnixStream::connect(socket).ok()?;
        stream
            .set_read_timeout(Some(std::time::Duration::from_secs(2)))
            .ok()?;
        let mut msg = b"i3-ipc".to_vec();
        msg.extend_from_slice(&0u32.to_ne_bytes());
        msg.extend_from_slice(&GET_TREE.to_ne_bytes());
        stream.write_all(&msg).ok()?;
        let mut head = [0u8; 14];
        stream.read_exact(&mut head).ok()?;
        let len = u32::from_ne_bytes([head[6], head[7], head[8], head[9]]) as usize;
        if len > 16 << 20 {
            return None;
        }
        let mut body = vec![0u8; len];
        stream.read_exact(&mut body).ok()?;
        serde_json::from_slice(&body).ok()
    }
}

fn focused_window(node: &serde_json::Value) -> Option<atspi_perception::ActiveWindowInfo> {
    if node["focused"] == true && node["type"] != "workspace" && node["type"] != "output" {
        return Some(atspi_perception::ActiveWindowInfo {
            pid: node["pid"].as_u64().and_then(|p| u32::try_from(p).ok()),
            title: node["name"].as_str().map(str::to_string),
        });
    }
    for key in ["nodes", "floating_nodes"] {
        if let Some(children) = node[key].as_array() {
            if let Some(found) = children.iter().find_map(focused_window) {
                return Some(found);
            }
        }
    }
    None
}

impl atspi_perception::ActiveWindow for SwayActiveWindow {
    fn active_window(&self) -> Option<atspi_perception::ActiveWindowInfo> {
        focused_window(&self.query()?)
    }
}

/// What a presented token allows on a Computer's accessibility bus.
#[derive(Clone)]
pub struct A11yAccess {
    computer_id: String,
    address: String,
    gate: Option<Arc<dyn ActGate>>,
}

impl std::fmt::Debug for A11yAccess {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("A11yAccess")
            .field("computer_id", &self.computer_id)
            .field("can_act", &self.gate.is_some())
            .finish()
    }
}

impl A11yAccess {
    /// The Computer.
    pub fn computer_id(&self) -> &str {
        &self.computer_id
    }

    /// The accessibility bus address to connect to. A path in a private directory: do not log or
    /// serialise it for viewers.
    pub fn address(&self) -> &str {
        &self.address
    }

    /// The gate to attach to a session, present only when this access may act.
    pub fn gate(&self) -> Option<Arc<dyn ActGate>> {
        self.gate.clone()
    }

    /// True when acts are allowed (still fenced by the arbiter on every one).
    pub fn can_act(&self) -> bool {
        self.gate.is_some()
    }
}

/// Why access was not granted.
#[derive(Debug)]
pub enum AccessError {
    /// The token was refused (unknown, expired, revoked, wrong Computer or tenant, closed).
    Token(ComputerError),
    /// The Computer has no accessibility bus.
    NoBus,
}

impl std::fmt::Display for AccessError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            AccessError::Token(e) => write!(f, "{e}"),
            AccessError::NoBus => f.write_str("the Computer has no accessibility bus"),
        }
    }
}

impl std::error::Error for AccessError {}

/// Decides what `token` may do with `computer`'s accessibility bus.
///
/// * `view`, `control` and `operator` tokens may **read** the tree: it shows what the pixels show.
/// * Only an `operator` token, presented together with the agent's [`AgentHandle`], may **act**;
///   a human's `control` token never drives the agent's channel. Every act is still fenced by the
///   arbiter ([`A11yGate`]), so holding the right to act is not holding control.
pub fn authorize(
    computer: &Computer,
    token: &str,
    agent: Option<AgentHandle>,
) -> Result<A11yAccess, AccessError> {
    let verified = computer
        .authenticate(token, &[Scope::View, Scope::Control, Scope::Operator])
        .map_err(AccessError::Token)?;
    let address = computer.a11y_address().ok_or(AccessError::NoBus)?;
    let gate = match (verified.scope, agent) {
        (Scope::Operator, Some(agent)) => Some(Arc::new(A11yGate::new(agent)) as Arc<dyn ActGate>),
        _ => None,
    };
    Ok(A11yAccess {
        computer_id: computer.id().as_str().to_string(),
        address,
        gate,
    })
}
