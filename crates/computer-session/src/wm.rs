//! An optional window manager inside a Computer.
//!
//! A bare X server has no notion of an active window: keyboard focus follows the pointer, a new
//! window is not focused, a dialog is not stacked over its parent, and toolkits that wait to be
//! activated (Qt, Chromium, GTK 4) report no `active` window, so the accessibility layer refuses
//! synthesized keys ("the application has no active window"). [`WmBackend`] adds a window manager
//! to Computers whose spec asks for one ([`WindowManager::Openbox`]).
//!
//! The window manager is started as the **first workload** of the Computer, through the inner
//! backend's own `exec`. It therefore runs inside exactly the hardening every other workload has
//! (Landlock, seccomp, rlimits, `no_new_privs`, the cgroup, the Computer's uid when there is one),
//! is killed with the Computer, and appears in its workload list. The configuration is one small
//! file shared by all Computers, read-only to them.

use crate::backend::{
    BackendError, ComputerBackend, ComputerSpec, Instance, WindowManager, WorkloadSpec,
};
use crate::ids::ComputerId;
use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;
use std::time::{Duration, Instant};

/// Where the window manager and its configuration live.
#[derive(Clone, Debug)]
pub struct WmConfig {
    /// A directory for the shared configuration (created 0755 if missing). It holds no secret.
    pub dir: PathBuf,
    /// The Openbox binary.
    pub openbox: PathBuf,
    /// How long the window manager may take to announce itself.
    pub ready_timeout: Duration,
    /// The backend's session root (each Computer's directory is `<root>/<id>`). Needed for a
    /// Wayland compositor, whose socket lives in the Computer's home.
    pub session_root: Option<PathBuf>,
    /// The Sway binary.
    pub sway: PathBuf,
}

impl WmConfig {
    /// Defaults with the configuration in `dir`.
    pub fn new(dir: PathBuf) -> Self {
        Self {
            dir,
            openbox: PathBuf::from("/usr/bin/openbox"),
            ready_timeout: Duration::from_secs(10),
            session_root: None,
            sway: PathBuf::from("/usr/bin/sway"),
        }
    }
}

/// The name of the Wayland socket a Computer's Sway listens on, inside `<home>/rt`.
pub const WAYLAND_SOCKET: &str = "wayland-1";

/// Where a Computer's Sway keeps its socket: `<session root>/<id>/home/rt`.
pub fn wayland_runtime_dir(session_root: &std::path::Path, id: &ComputerId) -> PathBuf {
    session_root.join(id.as_str()).join("home").join("rt")
}

/// Openbox's configuration for a Computer: click to focus, new windows take focus, one desktop,
/// no key bindings and no menus (nothing in a Computer should run a program because a key was
/// pressed), left click focuses and raises, Alt-drag is not bound.
const OPENBOX_RC: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<openbox_config xmlns="http://openbox.org/3.4/rc">
  <focus>
    <focusNew>yes</focusNew>
    <followMouse>no</followMouse>
    <focusLast>yes</focusLast>
    <underMouse>no</underMouse>
    <focusDelay>0</focusDelay>
    <raiseOnFocus>no</raiseOnFocus>
  </focus>
  <placement><policy>Smart</policy><center>yes</center></placement>
  <theme><name>Clearlooks</name><titleLayout>NLIMC</titleLayout><keepBorder>yes</keepBorder></theme>
  <desktops><number>1</number><firstdesk>1</firstdesk></desktops>
  <keyboard></keyboard>
  <mouse>
    <context name="Frame">
      <mousebind button="Left" action="Press"><action name="Focus"/><action name="Raise"/></mousebind>
    </context>
    <context name="Client">
      <mousebind button="Left" action="Press"><action name="Focus"/><action name="Raise"/></mousebind>
    </context>
    <context name="Titlebar">
      <mousebind button="Left" action="Press"><action name="Focus"/><action name="Raise"/></mousebind>
      <mousebind button="Left" action="Drag"><action name="Move"/></mousebind>
    </context>
    <context name="Close"><mousebind button="Left" action="Click"><action name="Close"/></mousebind></context>
  </mouse>
</openbox_config>
"#;

/// A backend that adds a window manager to Computers whose spec asks for one.
pub struct WmBackend<B> {
    inner: B,
    cfg: WmConfig,
}

impl<B: ComputerBackend> WmBackend<B> {
    /// Wraps `inner`; the shared configuration lives in `dir` (typically `<root>/.wm`).
    pub fn new(inner: B, dir: PathBuf) -> Self {
        Self {
            inner,
            cfg: WmConfig::new(dir),
        }
    }

    /// Wraps `inner` with an explicit configuration.
    pub fn with_config(inner: B, cfg: WmConfig) -> Self {
        Self { inner, cfg }
    }

    /// Where the session root is, for a Wayland compositor's socket.
    pub fn with_session_root(mut self, root: PathBuf) -> Self {
        self.cfg.session_root = Some(root);
        self
    }

    /// Writes the shared configuration file (idempotent) and returns its path.
    fn write_config(&self) -> Result<PathBuf, BackendError> {
        let fail = |what: &str, e: std::io::Error| {
            BackendError::Failed(format!("window manager {what}: {e}"))
        };
        std::fs::create_dir_all(&self.cfg.dir).map_err(|e| fail("directory", e))?;
        std::fs::set_permissions(&self.cfg.dir, std::fs::Permissions::from_mode(0o755))
            .map_err(|e| fail("directory", e))?;
        let path = self.cfg.dir.join("openbox-rc.xml");
        if std::fs::read_to_string(&path).ok().as_deref() != Some(OPENBOX_RC) {
            let tmp = self.cfg.dir.join(".openbox-rc.xml.tmp");
            std::fs::write(&tmp, OPENBOX_RC).map_err(|e| fail("configuration", e))?;
            std::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(0o644))
                .map_err(|e| fail("configuration", e))?;
            std::fs::rename(&tmp, &path).map_err(|e| fail("configuration", e))?;
        }
        Ok(path)
    }
}

impl<B: ComputerBackend> WmBackend<B> {
    fn create_sway(
        &self,
        id: &ComputerId,
        spec: &ComputerSpec,
    ) -> Result<Box<dyn Instance>, BackendError> {
        let root = self.cfg.session_root.as_ref().ok_or_else(|| {
            BackendError::Invalid("window_manager: sway needs WmBackend::with_session_root".into())
        })?;
        if !self.cfg.sway.is_file() {
            return Err(BackendError::HardeningUnavailable(format!(
                "window_manager: sway requested but {} is not installed",
                self.cfg.sway.display()
            )));
        }
        let fail = |what: &str, e: std::io::Error| {
            BackendError::Failed(format!("window manager {what}: {e}"))
        };
        std::fs::create_dir_all(&self.cfg.dir).map_err(|e| fail("directory", e))?;
        std::fs::set_permissions(&self.cfg.dir, std::fs::Permissions::from_mode(0o755))
            .map_err(|e| fail("directory", e))?;
        let conf = self
            .cfg
            .dir
            .join(format!("sway-{}x{}.conf", spec.width, spec.height));
        let text = format!(
            "# generated: one headless output, no bars, no bindings\n\
             output HEADLESS-1 resolution {}x{}\n\
             default_border none\n\
             focus_follows_mouse no\n\
             bar {{\n    mode invisible\n}}\n",
            spec.width, spec.height
        );
        std::fs::write(&conf, text).map_err(|e| fail("configuration", e))?;
        std::fs::set_permissions(&conf, std::fs::Permissions::from_mode(0o644))
            .map_err(|e| fail("configuration", e))?;
        let mut spec = spec.clone();
        spec.hardening.extra_read_paths.push(self.cfg.dir.clone());
        spec.hardening
            .extra_read_paths
            .push(PathBuf::from("/etc/sway"));
        spec.hardening.extra_read_paths.push(PathBuf::from("/proc"));
        spec.hardening
            .extra_shm_dirs
            .push(PathBuf::from("/dev/shm"));
        let mut inst = self.inner.create(id, &spec)?;
        let runtime = wayland_runtime_dir(root, id);
        std::fs::create_dir_all(&runtime).map_err(|e| fail("runtime directory", e))?;
        std::fs::set_permissions(&runtime, std::fs::Permissions::from_mode(0o700))
            .map_err(|e| fail("runtime directory", e))?;
        if let Some((uid, gid)) = inst.identity() {
            rustix::fs::chown(
                &runtime,
                Some(rustix::fs::Uid::from_raw(uid)),
                Some(rustix::fs::Gid::from_raw(gid)),
            )
            .map_err(|e| fail("runtime directory owner", e.into()))?;
        }
        let mut w = WorkloadSpec::new(
            self.cfg
                .sway
                .to_str()
                .ok_or_else(|| BackendError::Invalid("sway path is not UTF-8".into()))?,
            &["--config", &conf.to_string_lossy()],
        );
        w.env = vec![
            (
                "XDG_RUNTIME_DIR".into(),
                runtime.to_string_lossy().into_owned(),
            ),
            ("WLR_BACKENDS".into(), "headless".into()),
            ("WLR_RENDERER".into(), "pixman".into()),
            ("WLR_LIBINPUT_NO_DEVICES".into(), "1".into()),
        ];
        // A compositor is a browser-sized process: leave the address space unbounded.
        w.limits.address_space_bytes = u64::MAX;
        w.limits.processes = 512;
        inst.exec(&w)?;
        let socket = runtime.join(WAYLAND_SOCKET);
        let end = Instant::now() + self.cfg.ready_timeout;
        loop {
            if std::os::unix::net::UnixStream::connect(&socket).is_ok() {
                return Ok(inst);
            }
            if Instant::now() >= end {
                return Err(BackendError::Failed(
                    "window manager: sway did not open its Wayland socket in time".into(),
                ));
            }
            std::thread::sleep(Duration::from_millis(20));
        }
    }
}

impl<B: ComputerBackend> ComputerBackend for WmBackend<B> {
    fn name(&self) -> &'static str {
        self.inner.name()
    }

    fn create(
        &self,
        id: &ComputerId,
        spec: &ComputerSpec,
    ) -> Result<Box<dyn Instance>, BackendError> {
        if spec.window_manager == WindowManager::None {
            return self.inner.create(id, spec);
        }
        if spec.window_manager == WindowManager::Sway {
            return self.create_sway(id, spec);
        }
        if !self.cfg.openbox.is_file() {
            return Err(BackendError::HardeningUnavailable(format!(
                "window_manager: openbox requested but {} is not installed",
                self.cfg.openbox.display()
            )));
        }
        let rc = self.write_config()?;
        // The window manager reads its configuration (and nothing else outside /usr) through the
        // Landlock rules the inner backend builds, so that one directory is granted.
        let mut spec = spec.clone();
        spec.hardening.extra_read_paths.push(self.cfg.dir.clone());
        let mut inst = self.inner.create(id, &spec)?;
        let wm = WorkloadSpec::new(
            self.cfg
                .openbox
                .to_str()
                .ok_or_else(|| BackendError::Invalid("openbox path is not UTF-8".into()))?,
            &["--sm-disable", "--config-file", &rc.to_string_lossy()],
        );
        // On any failure below `inst` is dropped, which destroys the desktop it holds.
        inst.exec(&wm)?;
        let addr = inst.x11_addr().ok_or_else(|| {
            BackendError::Failed("window manager: the Computer has no X display".into())
        })?;
        let end = Instant::now() + self.cfg.ready_timeout;
        loop {
            if addr
                .has_root_property("_NET_SUPPORTING_WM_CHECK")
                .unwrap_or(false)
            {
                return Ok(inst);
            }
            if Instant::now() >= end {
                return Err(BackendError::Failed(
                    "window manager: openbox did not announce itself in time".into(),
                ));
            }
            std::thread::sleep(Duration::from_millis(20));
        }
    }
}
