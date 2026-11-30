//! PID 1 duties for the real guest: mount the pseudo and scratch filesystems, read the boot
//! configuration, run the agent, and leave the machine when asked.
//!
//! This is the part of the guest that cannot be exercised on a host without a VM (it mounts over
//! `/proc` and calls `reboot(2)`); the mount table is pure data and is unit-tested, the system
//! calls are not. See `docs/desktop/computers/microvm.md` for the label.

use super::agent::{Agent, AgentOptions};
use super::config::{ExitMode, GuestConfig};
use crate::stream::{Listener, VsockListener};
use rustix::mount::{mount, MountFlags};
use std::io::Write;
use std::path::Path;

/// One mount.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MountSpec {
    /// Source (the file system name for pseudo file systems).
    pub source: &'static str,
    /// Target directory.
    pub target: String,
    /// File system type.
    pub fstype: &'static str,
    /// `nosuid`.
    pub nosuid: bool,
    /// `nodev`.
    pub nodev: bool,
    /// `noexec`.
    pub noexec: bool,
    /// Mount data.
    pub data: String,
}

impl MountSpec {
    fn flags(&self) -> MountFlags {
        let mut f = MountFlags::empty();
        if self.nosuid {
            f |= MountFlags::NOSUID;
        }
        if self.nodev {
            f |= MountFlags::NODEV;
        }
        if self.noexec {
            f |= MountFlags::NOEXEC;
        }
        f
    }
}

/// The mount table. Every writable area is `nosuid,nodev`, and `noexec` unless the configuration
/// says scratch may execute: what the workload writes cannot run, the same property the local tier
/// gets from Landlock.
pub fn mount_plan(cfg: &GuestConfig) -> Vec<MountSpec> {
    let m = |source, target: &str, fstype, noexec, data: String| MountSpec {
        source,
        target: target.to_string(),
        fstype,
        nosuid: true,
        nodev: true,
        noexec,
        data,
    };
    let scratch_noexec = cfg.scratch_noexec;
    vec![
        m("proc", "/proc", "proc", true, "hidepid=2".into()),
        m("sysfs", "/sys", "sysfs", true, String::new()),
        // devtmpfs may be mounted by the kernel already (CONFIG_DEVTMPFS_MOUNT); that is not an error.
        m("devtmpfs", "/dev", "devtmpfs", true, "mode=0755".into()),
        m(
            "devpts",
            "/dev/pts",
            "devpts",
            true,
            "gid=5,mode=0620,ptmxmode=0666".into(),
        ),
        m(
            "tmpfs",
            "/dev/shm",
            "tmpfs",
            true,
            "mode=1777,size=64m".into(),
        ),
        m("tmpfs", "/run", "tmpfs", true, "mode=0755,size=16m".into()),
        m(
            "tmpfs",
            "/tmp",
            "tmpfs",
            scratch_noexec,
            "mode=1777,size=256m".into(),
        ),
        m(
            "tmpfs",
            "/home/computer",
            "tmpfs",
            scratch_noexec,
            format!("mode=0700,uid={},gid={},size=256m", cfg.uid, cfg.gid),
        ),
    ]
}

fn console(msg: &str) {
    if let Ok(mut f) = std::fs::OpenOptions::new().write(true).open("/dev/console") {
        let _ = writeln!(f, "computer-guest-agent: {msg}");
    }
}

fn apply_mounts(plan: &[MountSpec]) -> Result<(), String> {
    for ms in plan {
        let _ = std::fs::create_dir_all(&ms.target);
        let data = std::ffi::CString::new(ms.data.as_str()).map_err(|e| e.to_string())?;
        match mount(
            ms.source,
            ms.target.as_str(),
            ms.fstype,
            ms.flags(),
            data.as_c_str(),
        ) {
            Ok(()) => {}
            Err(rustix::io::Errno::BUSY) => {} // already mounted by the kernel
            Err(e) => return Err(format!("mount {} on {}: {e}", ms.fstype, ms.target)),
        }
    }
    let _ = std::fs::create_dir_all("/tmp/.X11-unix");
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions("/tmp/.X11-unix", std::fs::Permissions::from_mode(0o1777));
    }
    Ok(())
}

/// How the host reaches the agent, from `computer.transport=` on the kernel command line.
///
/// Production images use `AF_VSOCK` (the default). `char:<device>` and `virtio:<port name>` run the
/// same protocol, multiplexed by [`crate::mux`], over one character device or one virtio-serial port:
/// for a VMM without a usable vsock device (QEMU under software emulation in the kernel lab, `deploy/lab/desktop/`). The `computer.` prefix is reserved: the operator's
/// extra boot arguments cannot set it, and a workload cannot change the command line, so only the
/// host's own launch code can select it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Transport {
    /// `AF_VSOCK`, the host being context id 2.
    Vsock,
    /// A character device under `/dev`.
    Char(String),
    /// The virtio-serial port the VMM named so (found through sysfs).
    Virtio(String),
}

/// The transport named on the command line; anything unrecognised means vsock.
pub fn transport(cmdline: &str) -> Transport {
    let Some(v) = cmdline
        .split_whitespace()
        .find_map(|a| a.strip_prefix("computer.transport="))
    else {
        return Transport::Vsock;
    };
    if let Some(p) = v.strip_prefix("char:") {
        if p.starts_with("/dev/") && !p.contains("..") {
            return Transport::Char(p.to_string());
        }
    }
    if let Some(n) = v.strip_prefix("virtio:") {
        if (1..=64).contains(&n.len())
            && n.bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'))
        {
            return Transport::Virtio(n.to_string());
        }
    }
    Transport::Vsock
}

fn open_listener(t: &Transport, port: u32) -> std::io::Result<Box<dyn Listener>> {
    match t {
        Transport::Vsock => Ok(Box::new(VsockListener::bind(port)?)),
        Transport::Char(dev) => Ok(Box::new(crate::mux::open_char_listener(
            Path::new(dev),
            port,
            std::time::Duration::from_secs(10),
        )?)),
        Transport::Virtio(name) => Ok(Box::new(crate::mux::open_virtio_listener(
            name,
            port,
            std::time::Duration::from_secs(10),
        )?)),
    }
}

/// Where the configuration block is, from `computer.cfg=` on the kernel command line.
pub fn config_device(cmdline: &str) -> &str {
    cmdline
        .split_whitespace()
        .find_map(|a| a.strip_prefix("computer.cfg="))
        .unwrap_or("/dev/vdb")
}

fn leave(mode: ExitMode) -> ! {
    rustix::fs::sync();
    let cmd = match mode {
        ExitMode::Reset => rustix::system::RebootCommand::Restart,
        ExitMode::Poweroff => rustix::system::RebootCommand::PowerOff,
    };
    let _ = rustix::system::reboot(cmd);
    // reboot(2) failed (or returned): never let PID 1 exit, the kernel would panic.
    loop {
        std::thread::sleep(std::time::Duration::from_secs(3600));
    }
}

/// The PID 1 main. Never returns: it ends by asking the VMM to stop the machine.
pub fn run() -> ! {
    if std::process::id() != 1 && std::env::var_os("COMPUTER_GUEST_ALLOW_NON_INIT").is_none() {
        console("--init refused: not PID 1");
        std::process::exit(2);
    }
    // Mount enough to read the kernel command line before anything else.
    let _ = std::fs::create_dir_all("/proc");
    let _ = mount(
        "proc",
        "/proc",
        "proc",
        MountFlags::NOSUID | MountFlags::NODEV | MountFlags::NOEXEC,
        None,
    );
    let cmdline = std::fs::read_to_string("/proc/cmdline").unwrap_or_default();
    let cfg = match GuestConfig::read(Path::new(config_device(&cmdline))) {
        Ok(c) => c,
        Err(e) => {
            console(&e.to_string());
            leave(ExitMode::Reset);
        }
    };
    if let Err(e) = apply_mounts(&mount_plan(&cfg)) {
        console(&e);
        leave(cfg.exit);
    }
    let exit = cfg.exit;
    let port = cfg.port;
    let opts = AgentOptions::guest(&cfg);
    let agent = match Agent::start(cfg, opts) {
        Ok(a) => a,
        Err(e) => {
            console(&e.to_string());
            leave(exit);
        }
    };
    let transport = transport(&cmdline);
    let listener = match open_listener(&transport, port) {
        Ok(l) => l,
        Err(e) => {
            console(&format!("listen on {port} ({transport:?}): {e}"));
            agent.terminate();
            leave(exit);
        }
    };
    agent.serve(&*listener);
    leave(exit)
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;
    use crate::guest::config::CONFIG_VERSION;

    fn cfg(noexec: bool) -> GuestConfig {
        GuestConfig {
            v: CONFIG_VERSION,
            key: "00".repeat(32),
            width: 1280,
            height: 800,
            port: 10240,
            uid: 1000,
            gid: 1000,
            network: false,
            scratch_noexec: noexec,
            exit: ExitMode::Reset,
        }
    }

    #[test]
    fn every_mount_drops_suid_and_devices_and_scratch_cannot_execute() {
        let plan = mount_plan(&cfg(true));
        assert!(plan.iter().all(|m| m.nosuid && m.nodev));
        for m in &plan {
            assert!(m.noexec, "{} must be noexec", m.target);
        }
        let plan = mount_plan(&cfg(false));
        let exec: Vec<_> = plan
            .iter()
            .filter(|m| !m.noexec)
            .map(|m| m.target.as_str())
            .collect();
        assert_eq!(exec, ["/tmp", "/home/computer"]);
    }

    #[test]
    fn mount_order_puts_parents_before_children() {
        let plan = mount_plan(&cfg(true));
        let pos = |t: &str| plan.iter().position(|m| m.target == t).unwrap();
        assert!(pos("/dev") < pos("/dev/pts"));
        assert!(pos("/dev") < pos("/dev/shm"));
        assert!(pos("/proc") < pos("/sys"));
    }

    #[test]
    fn the_home_mount_belongs_to_the_workload_user() {
        let plan = mount_plan(&cfg(true));
        let home = plan.iter().find(|m| m.target == "/home/computer").unwrap();
        assert!(home.data.contains("uid=1000") && home.data.contains("gid=1000"));
        assert!(home.data.contains("mode=0700"));
    }

    #[test]
    fn the_transport_is_vsock_unless_the_host_names_a_device_under_dev() {
        assert_eq!(transport("console=ttyS0 ro"), Transport::Vsock);
        assert_eq!(
            transport("ro computer.transport=char:/dev/vport0p1 quiet"),
            Transport::Char("/dev/vport0p1".into())
        );
        assert_eq!(
            transport("computer.transport=virtio:computer.agent"),
            Transport::Virtio("computer.agent".into())
        );
        // Anything else is the default, never a path the guest would open from a surprising place.
        for bad in [
            "computer.transport=virtio:../../x",
            "computer.transport=virtio:",
            "computer.transport=char:/etc/passwd",
            "computer.transport=char:/dev/../etc/passwd",
            "computer.transport=char:relative",
            "computer.transport=tcp:1.2.3.4",
            "computer.transport=",
        ] {
            assert_eq!(transport(bad), Transport::Vsock, "{bad}");
        }
    }

    #[test]
    fn the_config_device_comes_from_the_command_line() {
        assert_eq!(
            config_device("console=ttyS0 ro computer.cfg=/dev/vdc"),
            "/dev/vdc"
        );
        assert_eq!(config_device("console=ttyS0 ro"), "/dev/vdb");
    }
}
