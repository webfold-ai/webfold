#![allow(dead_code, clippy::unwrap_used, clippy::expect_used, clippy::panic)]
//! A [`VmmDriver`] that boots the guest image under QEMU with software emulation (TCG, no KVM), for
//! the kernel lab (`deploy/lab/desktop/`, `docs/desktop/computers/lab.md`). It is test code: nothing here ships.
//!
//! Faithful to the production boot: the kernel command line is the real [`kernel_cmdline`] for a PCI
//! VMM (root `/dev/vda` read-only, `init=/sbin/computer-guest-agent`, configuration on `/dev/vdb`),
//! the root file system and the configuration block are two read-only virtio-blk drives in that
//! order, and there is no network device unless the test asks for one. Two things differ from
//! Firecracker and are the point of the lab's honesty section: the transport (QEMU's vsock needs
//! `vhost-vsock`, so the agent speaks the same protocol over a virtio-serial port, multiplexed by
//! `computer_microvm::mux`), and the machine (PC chipset, ACPI power-off, instead of a microVM).

use computer_microvm::host::config::kernel_cmdline;
use computer_microvm::host::vmm::{LaunchRequest, Vmm, VmmDriver, VmmFacts};
use computer_microvm::host::{Connector, MicroVmError, VmmFamily};
use computer_microvm::mux::{Mux, MuxConnector, Side};
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// What the driver did, for the test to inspect after the Computer is gone.
#[derive(Default)]
pub struct Observed {
    /// The VMM had to be killed (the guest did not power itself off).
    pub killed: AtomicBool,
    /// The VMM exited without being killed.
    pub exited_by_itself: AtomicBool,
    /// The exit status of qemu, when it exited by itself.
    pub exit_code: Mutex<Option<i32>>,
    /// The whole serial console of the last guest.
    pub console: Mutex<String>,
    /// qemu's process id.
    pub pid: AtomicU32,
    /// Time from spawning qemu until the control socket appeared.
    pub spawn_to_socket: Mutex<Option<Duration>>,
}

pub struct QemuLabDriver {
    pub qemu: PathBuf,
    pub nic: bool,
    pub smp: u8,
    pub mem_mib: u32,
    /// Also attach the serial console to the log (the production line has none).
    pub observed: Arc<Observed>,
    /// Where to keep the console after cleanup (the lab's output directory), when set.
    pub keep_console_in: Option<PathBuf>,
}

impl QemuLabDriver {
    pub fn new(qemu: impl Into<PathBuf>) -> Self {
        Self {
            qemu: qemu.into(),
            nic: false,
            smp: 2,
            mem_mib: 768,
            observed: Arc::new(Observed::default()),
            keep_console_in: None,
        }
    }
}

impl VmmDriver for QemuLabDriver {
    fn name(&self) -> &'static str {
        "qemu-tcg-lab"
    }

    fn family(&self) -> VmmFamily {
        // Exit by ACPI power-off, like cloud-hypervisor and every PCI VMM.
        VmmFamily::Pci
    }

    fn launch(&self, req: &LaunchRequest<'_>) -> Result<Box<dyn Vmm>, MicroVmError> {
        let stage =
            |what: &str, e: &dyn std::fmt::Display| MicroVmError::Stage(format!("{what}: {e}"));
        let dir = req.state_dir;
        // The configuration block, as its own read-only drive.
        let cfg_img = dir.join("cfg.img");
        std::fs::write(&cfg_img, &req.guest_cfg_block).map_err(|e| stage("cfg.img", &e))?;
        let console_path = dir.join("console.log");
        let sock = dir.join("agent.sock");

        // The production command line, plus the console (debug) and the char transport (the host's own
        // launch code is the only thing that may set `computer.*`).
        let mut image = req.cfg.image.clone();
        image.debug_console = true;
        let cmdline = format!(
            "{} computer.transport=virtio:computer.agent",
            kernel_cmdline(VmmFamily::Pci, &image)
        );
        let mut cmd = Command::new(&self.qemu);
        cmd.args([
            "-accel",
            "tcg,thread=multi",
            "-cpu",
            "max",
            "-display",
            "none",
            "-monitor",
            "none",
            "-no-reboot",
        ])
        .arg("-smp")
        .arg(self.smp.to_string())
        .arg("-m")
        .arg(self.mem_mib.to_string())
        .arg("-kernel")
        .arg(&req.cfg.image.kernel)
        .arg("-append")
        .arg(&cmdline);
        if let Some(initrd) = &req.cfg.image.initrd {
            cmd.arg("-initrd").arg(initrd);
        }
        cmd
            // The serial console goes to a file; stdout/stderr of qemu itself are kept for errors.
            .arg("-serial")
            .arg(format!("file:{}", console_path.display()))
            // Drive order matters: vda is the root file system, vdb the configuration block.
            .arg("-drive")
            .arg(format!(
                "if=none,id=root,format=raw,readonly=on,file={}",
                req.cfg.image.rootfs.display()
            ))
            .args(["-device", "virtio-blk-pci,drive=root"])
            .arg("-drive")
            .arg(format!(
                "if=none,id=cfg,format=raw,readonly=on,file={}",
                cfg_img.display()
            ))
            .args(["-device", "virtio-blk-pci,drive=cfg"])
            // The agent's transport: one virtio-serial port, served on a unix socket for the host.
            .args(["-device", "virtio-serial-pci,id=vs0"])
            .arg("-chardev")
            .arg(format!(
                "socket,id=agent,path={},server=on,wait=off",
                sock.display()
            ))
            .args([
                "-device",
                "virtserialport,bus=vs0.0,chardev=agent,name=computer.agent",
            ]);
        if self.nic {
            cmd.args([
                "-netdev",
                "user,id=n0",
                "-device",
                "virtio-net-pci,netdev=n0",
            ]);
        } else {
            cmd.args(["-nic", "none"]);
        }
        cmd.stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(
                std::fs::File::create(dir.join("qemu.stderr")).map_err(|e| stage("stderr", &e))?,
            )
            .process_group(0);
        let started = Instant::now();
        let child = cmd
            .spawn()
            .map_err(|e| MicroVmError::Spawn(format!("{}: {e}", self.qemu.display())))?;
        self.observed.pid.store(child.id(), Ordering::SeqCst);
        let mut vmm = QemuVmm {
            child: Some(child),
            dir: dir.to_path_buf(),
            console_path,
            observed: self.observed.clone(),
            mux: None,
            killed: false,
            nic: self.nic,
            keep_console_in: self.keep_console_in.clone(),
            computer_id: req.computer_id.to_string(),
        };
        // Wait for qemu to create the socket, then connect (before the guest boots, so the
        // guest's announcement is not lost).
        let end = Instant::now() + Duration::from_secs(20);
        let stream = loop {
            if !vmm.is_running() {
                return Err(MicroVmError::VmmExited(format!(
                    "qemu exited at once: {}",
                    std::fs::read_to_string(dir.join("qemu.stderr")).unwrap_or_default()
                )));
            }
            if let Ok(s) = std::os::unix::net::UnixStream::connect(&sock) {
                break s;
            }
            if Instant::now() > end {
                return Err(MicroVmError::Timeout(
                    "qemu did not create the agent socket",
                ));
            }
            std::thread::sleep(Duration::from_millis(20));
        };
        *self.observed.spawn_to_socket.lock().unwrap() = Some(started.elapsed());
        let reader = stream.try_clone().map_err(|e| stage("socket", &e))?;
        let closer = stream.try_clone().map_err(|e| stage("socket", &e))?;
        vmm.mux = Some(Arc::new(
            Mux::start_with_closer(
                Box::new(reader),
                Box::new(stream),
                Side::Host,
                Some(Box::new(move || {
                    let _ = closer.shutdown(std::net::Shutdown::Both);
                })),
            )
            .map_err(|e| stage("mux", &e))?,
        ));
        Ok(Box::new(vmm))
    }
}

pub struct QemuVmm {
    child: Option<Child>,
    dir: PathBuf,
    console_path: PathBuf,
    observed: Arc<Observed>,
    mux: Option<Arc<Mux>>,
    killed: bool,
    nic: bool,
    keep_console_in: Option<PathBuf>,
    computer_id: String,
}

impl QemuVmm {
    fn snapshot_console(&self) {
        // Keep the last non-empty reading: `cleanup` removes the file, and a later snapshot (from
        // `Drop`) must not overwrite the text with nothing.
        if let Ok(b) = std::fs::read(&self.console_path) {
            if !b.is_empty() {
                *self.observed.console.lock().unwrap() = String::from_utf8_lossy(&b).into_owned();
            }
        }
    }
}

impl Vmm for QemuVmm {
    fn connector(&self) -> Arc<dyn Connector> {
        Arc::new(MuxConnector {
            mux: self.mux.clone().expect("the link is up after launch"),
        })
    }

    fn is_running(&mut self) -> bool {
        let Some(c) = self.child.as_mut() else {
            return false;
        };
        match c.try_wait() {
            Ok(None) => true,
            Ok(Some(st)) => {
                if !self.killed {
                    self.observed.exited_by_itself.store(true, Ordering::SeqCst);
                    *self.observed.exit_code.lock().unwrap() = st.code();
                }
                self.snapshot_console();
                false
            }
            Err(_) => false,
        }
    }

    fn request_stop(&mut self) {}

    fn wait_exit(&mut self, timeout: Duration) -> bool {
        let end = Instant::now() + timeout;
        while Instant::now() < end {
            if !self.is_running() {
                return true;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        !self.is_running()
    }

    fn kill(&mut self) {
        if self.is_running() {
            self.killed = true;
            self.observed.killed.store(true, Ordering::SeqCst);
            if let Some(c) = self.child.as_mut() {
                let _ = c.kill();
                let _ = c.wait();
            }
        }
        self.snapshot_console();
        if let Some(m) = &self.mux {
            m.shutdown();
        }
    }

    fn kill_switch(&self) -> Arc<dyn Fn() + Send + Sync> {
        let pid = self.child.as_ref().map(Child::id);
        let observed = self.observed.clone();
        Arc::new(move || {
            if let Some(p) = pid
                .and_then(|p| i32::try_from(p).ok())
                .and_then(rustix::process::Pid::from_raw)
            {
                observed.killed.store(true, Ordering::SeqCst);
                let _ = rustix::process::kill_process(p, rustix::process::Signal::KILL);
            }
        })
    }

    fn pids(&self) -> Vec<u32> {
        self.child.iter().map(Child::id).collect()
    }

    fn cleanup(&mut self) {
        self.kill();
        if let Some(keep) = &self.keep_console_in {
            let _ = std::fs::create_dir_all(keep);
            let _ = std::fs::copy(
                &self.console_path,
                keep.join(format!("console-{}.log", self.computer_id)),
            );
        }
        for f in ["cfg.img", "agent.sock", "console.log", "qemu.stderr"] {
            let _ = std::fs::remove_file(self.dir.join(f));
        }
    }

    fn facts(&self) -> VmmFacts {
        VmmFacts {
            vmm: "qemu-tcg-lab",
            jailed: false,
            seccomp: false,
            netns: false,
            cgroup: false,
            pid_ns: false,
            nics: usize::from(self.nic),
            drives_read_only: true,
            host_mounts: 0,
        }
    }

    fn output_tail(&self) -> String {
        let text = std::fs::read_to_string(&self.console_path).unwrap_or_default();
        let n = text.len().saturating_sub(4096);
        text[text
            .char_indices()
            .map(|(i, _)| i)
            .find(|i| *i >= n)
            .unwrap_or(0)..]
            .to_string()
    }
}

impl Drop for QemuVmm {
    fn drop(&mut self) {
        self.cleanup();
    }
}

pub fn kernel_and_rootfs() -> (PathBuf, PathBuf) {
    let get = |k: &str| {
        PathBuf::from(
            std::env::var(k)
                .unwrap_or_else(|_| panic!("{k} is not set (see docs/desktop/computers/lab.md)")),
        )
    };
    (get("COMPUTERS_LAB_KERNEL"), get("COMPUTERS_LAB_ROOTFS"))
}

pub fn path_str(p: &Path) -> String {
    p.display().to_string()
}
