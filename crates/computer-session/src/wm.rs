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
}

impl WmConfig {
    /// Defaults with the configuration in `dir`.
    pub fn new(dir: PathBuf) -> Self {
        Self {
            dir,
            openbox: PathBuf::from("/usr/bin/openbox"),
            ready_timeout: Duration::from_secs(10),
        }
    }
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
