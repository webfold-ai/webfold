#![allow(dead_code, clippy::unwrap_used, clippy::expect_used, clippy::panic)]
//! A rig for the end-to-end tests: the backend, a wrapper that starts the fake VMM with the real
//! guest agent behind it, and helpers to wait for things and check that nothing leaks.

use computer_microvm::host::{
    CloudHypervisorDriver, FirecrackerDriver, GuestImage, JailMode, MicroVmBackend, MicroVmConfig,
    Timeouts,
};
use computer_microvm::proto::Caps;
use computer_session::{ComputerManager, ComputerSpec, ManagerLimits, TenantId, WorkloadSpec};
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

pub const AGENT: &str = env!("CARGO_BIN_EXE_computer-guest-agent");
pub const FAKE_VMM: &str = env!("CARGO_BIN_EXE_fake-vmm");
pub const PROBE: &str = env!("CARGO_BIN_EXE_guest-probe");

pub struct Rig {
    pub dir: tempfile::TempDir,
    pub base: PathBuf,
    pub fault: PathBuf,
    pub mgr: ComputerManager,
    pub backend: Arc<MicroVmBackend>,
    pub wrapper: PathBuf,
}

pub fn tenant() -> TenantId {
    TenantId::new("acme").unwrap()
}

pub fn spec() -> ComputerSpec {
    ComputerSpec {
        width: 640,
        height: 480,
        ..ComputerSpec::default()
    }
}

pub fn probe() -> WorkloadSpec {
    WorkloadSpec::new(PROBE, &[])
}

pub fn sh(script: &str) -> WorkloadSpec {
    WorkloadSpec::new("/bin/sh", &["-c", script])
}

/// Caps the development agent can honestly report (it runs as the test user, not root-with-drop).
pub fn dev_caps() -> u32 {
    Caps::DISPLAY | Caps::INPUT | Caps::EXEC | Caps::SHUTDOWN | Caps::NO_NETWORK
}

pub fn test_timeouts() -> Timeouts {
    Timeouts {
        api_ready: Duration::from_secs(5),
        api_request: Duration::from_secs(5),
        boot: Duration::from_secs(30),
        guest_io: Duration::from_secs(3),
        shutdown_grace: Duration::from_secs(3),
        heartbeat: Duration::from_millis(100),
        max_missed_heartbeats: 3,
    }
}

pub fn write_wrapper(dir: &Path, extra_env: &[(&str, &str)], fault: &Path, kind: &str) -> PathBuf {
    let p = dir.join(format!("fake-{kind}.sh"));
    let mut s = String::from("#!/bin/sh\n");
    s.push_str(&format!("export FAKE_VMM_AGENT='{AGENT}'\n"));
    s.push_str(&format!(
        "export FAKE_VMM_FAULT_DIR='{}'\n",
        fault.display()
    ));
    // The VMM is spawned with a cleared environment, so this script is how a value reaches it — the
    // same way FAKE_VMM_AGENT does. The guest’s display needs an Xvfb that may live outside /usr/bin
    // (nix, a container, a pinned toolchain); WEBFOLD_XVFB names it, and the fake guest forwards it
    // on to the agent. Exported only when set, so the default stays the default.
    match std::env::var("WEBFOLD_XVFB") {
        Ok(p) if !p.is_empty() => s.push_str(&format!("export WEBFOLD_XVFB='{p}'\n")),
        _ => {}
    }
    for (k, v) in extra_env {
        s.push_str(&format!("export {k}='{v}'\n"));
    }
    s.push_str(&format!("exec '{FAKE_VMM}' {kind} \"$@\"\n"));
    std::fs::write(&p, s).unwrap();
    std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o755)).unwrap();
    p
}

impl Rig {
    pub fn new() -> Rig {
        Self::with(|_| {})
    }

    pub fn with(tweak: impl FnOnce(&mut MicroVmConfig)) -> Rig {
        Self::build("firecracker", &[], tweak)
    }

    /// A rig whose "VMM" is this shell script instead of the fake (a VMM that never serves an API,
    /// one that exits at once, ...).
    pub fn with_vmm_script(body: &str, tweak: impl FnOnce(&mut MicroVmConfig)) -> Rig {
        let r = Self::build("firecracker", &[], tweak);
        std::fs::write(&r.wrapper, format!("#!/bin/sh\n{body}\n")).unwrap();
        r
    }

    pub fn build(kind: &str, env: &[(&str, &str)], tweak: impl FnOnce(&mut MicroVmConfig)) -> Rig {
        let dir = tempfile::tempdir().unwrap();
        let fault = dir.path().join("fault");
        std::fs::create_dir(&fault).unwrap();
        for f in ["vmlinux", "rootfs.ext4"] {
            let p = dir.path().join(f);
            std::fs::write(&p, b"not a real image").unwrap();
            std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o644)).unwrap();
        }
        let wrapper = write_wrapper(dir.path(), env, &fault, kind);
        let base = dir.path().join("computers");
        let image = GuestImage::new(dir.path().join("vmlinux"), dir.path().join("rootfs.ext4"));
        let mut cfg = MicroVmConfig::new(&base, image, JailMode::Unjailed);
        cfg.required_caps = dev_caps();
        cfg.timeouts = test_timeouts();
        tweak(&mut cfg);
        let driver: Arc<dyn computer_microvm::host::VmmDriver> = if kind == "cloud-hypervisor" {
            Arc::new(CloudHypervisorDriver::new(&wrapper))
        } else {
            Arc::new(FirecrackerDriver::new(&wrapper))
        };
        let backend = Arc::new(MicroVmBackend::new(cfg, driver).unwrap());
        let mgr = ComputerManager::new(backend.clone(), ManagerLimits::default());
        Rig {
            dir,
            base,
            fault,
            mgr,
            backend,
            wrapper,
        }
    }

    /// The directory the fake VMM keeps the guest's files in, for the only Computer there is.
    pub fn guest_dir(&self) -> PathBuf {
        let mut dirs: Vec<_> = std::fs::read_dir(&self.base)
            .unwrap()
            .map(|e| e.unwrap().path())
            .collect();
        assert_eq!(dirs.len(), 1, "{dirs:?}");
        dirs.remove(0).join("guest")
    }

    pub fn backend_create(
        &self,
        id: &computer_session::ComputerId,
    ) -> Box<dyn computer_session::Instance> {
        computer_session::ComputerBackend::create(&*self.backend, id, &spec()).unwrap()
    }

    pub fn state_dirs(&self) -> Vec<PathBuf> {
        std::fs::read_dir(&self.base)
            .map(|r| r.map(|e| e.unwrap().path()).collect())
            .unwrap_or_default()
    }
}

pub fn wait_for(what: &str, mut f: impl FnMut() -> bool) {
    let end = Instant::now() + Duration::from_secs(20);
    while Instant::now() < end {
        if f() {
            return;
        }
        std::thread::sleep(Duration::from_millis(25));
    }
    panic!("timed out waiting for {what}");
}

pub fn gone(pid: u32) -> bool {
    match std::fs::read_to_string(format!("/proc/{pid}/stat")) {
        Err(_) => true,
        Ok(s) => s
            .rsplit_once(')')
            .is_some_and(|(_, r)| r.trim_start().starts_with('Z')),
    }
}

/// Descriptors open in this process.
pub fn open_fds() -> usize {
    std::fs::read_dir("/proc/self/fd")
        .map(|r| r.count())
        .unwrap_or(0)
}

/// Pids of live processes whose command line contains `needle`.
pub fn pids_with(needle: &str) -> Vec<u32> {
    let me = std::process::id();
    std::fs::read_dir("/proc")
        .unwrap()
        .flatten()
        .filter_map(|e| e.file_name().to_str().and_then(|n| n.parse::<u32>().ok()))
        .filter(|p| *p != me)
        .filter(|p| {
            !gone(*p)
                && std::fs::read(format!("/proc/{p}/cmdline"))
                    .map(|c| {
                        String::from_utf8_lossy(&c)
                            .replace('\0', " ")
                            .contains(needle)
                    })
                    .unwrap_or(false)
        })
        .collect()
}
