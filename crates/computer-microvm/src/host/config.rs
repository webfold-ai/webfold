//! Operator configuration of the micro-VM tier.

use super::error::MicroVmError;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::time::Duration;

/// Which VMM family a command line is for (the kernel arguments differ).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum VmmFamily {
    /// Firecracker: virtio-mmio devices, no PCI, no ACPI.
    Firecracker,
    /// cloud-hypervisor and Kata guests: PCI and ACPI.
    Pci,
}

/// The guest image: a kernel and a root file system, both built outside this repository (see
/// `docs/desktop/computers/microvm.md`), never committed.
#[derive(Clone, Debug)]
pub struct GuestImage {
    /// An uncompressed `vmlinux` (Firecracker) or PVH-bootable kernel.
    pub kernel: PathBuf,
    /// The root file system image (ext4 or squashfs), attached read-only.
    pub rootfs: PathBuf,
    /// Optional initrd.
    pub initrd: Option<PathBuf>,
    /// Extra kernel arguments (validated; may not change root, init or the configuration drive).
    pub extra_boot_args: String,
    /// Wire the guest serial console to the VMM's output (debugging only; off for tenants).
    pub debug_console: bool,
}

impl GuestImage {
    /// An image from a kernel and a root file system.
    pub fn new(kernel: impl Into<PathBuf>, rootfs: impl Into<PathBuf>) -> Self {
        Self {
            kernel: kernel.into(),
            rootfs: rootfs.into(),
            initrd: None,
            extra_boot_args: String::new(),
            debug_console: false,
        }
    }

    /// Checks the files: regular, non-empty, absolute path, no symlink in the final component, and
    /// readable by everyone, because the VMM runs as another user inside the jail and the files are
    /// hard-linked (so they are shared read-only between VMs and must not be chowned).
    pub fn validate(&self) -> Result<(), MicroVmError> {
        for (what, p) in [
            ("kernel", Some(&self.kernel)),
            ("rootfs", Some(&self.rootfs)),
            ("initrd", self.initrd.as_ref()),
        ] {
            let Some(p) = p else { continue };
            check_image_file(what, p)?;
        }
        check_boot_args(&self.extra_boot_args)
    }
}

fn check_image_file(what: &str, p: &Path) -> Result<(), MicroVmError> {
    let bad = |m: String| Err(MicroVmError::Config(format!("{what} {}: {m}", p.display())));
    if !p.is_absolute() {
        return bad("path must be absolute".into());
    }
    let md = match std::fs::symlink_metadata(p) {
        Ok(m) => m,
        Err(e) => return bad(e.to_string()),
    };
    if !md.file_type().is_file() {
        return bad("must be a regular file (not a symlink)".into());
    }
    if md.len() == 0 {
        return bad("is empty".into());
    }
    if md.mode() & 0o004 == 0 {
        return bad("must be world-readable (mode o+r): the VMM runs as another user".into());
    }
    if md.mode() & 0o022 != 0 {
        return bad("must not be group- or world-writable".into());
    }
    Ok(())
}

/// Refuses extra kernel arguments that could undo the fixed ones.
pub fn check_boot_args(extra: &str) -> Result<(), MicroVmError> {
    if extra.len() > 512 {
        return Err(MicroVmError::Config("extra boot arguments too long".into()));
    }
    for tok in extra.split_whitespace() {
        let ok_chars = tok.bytes().all(|b| {
            b.is_ascii_alphanumeric() || matches!(b, b'=' | b',' | b'.' | b'_' | b':' | b'/' | b'-')
        });
        let name = tok.split('=').next().unwrap_or("");
        let reserved = matches!(
            name,
            "init"
                | "root"
                | "rootfstype"
                | "rootflags"
                | "ro"
                | "rw"
                | "rdinit"
                | "console"
                | "reboot"
                | "panic"
                | "pci"
                | "nomodules"
        ) || name.starts_with("computer.")
            || name.starts_with("ipv6.");
        if !ok_chars || reserved {
            return Err(MicroVmError::Config(format!(
                "kernel argument {tok:?} is not allowed"
            )));
        }
    }
    Ok(())
}

/// The kernel command line. Fixed arguments first; the operator's extras cannot override them
/// (they are validated against reserved names and come last).
pub fn kernel_cmdline(family: VmmFamily, image: &GuestImage) -> String {
    let mut a: Vec<&str> = vec![
        "panic=1",
        "nomodules",
        "random.trust_cpu=on",
        "ipv6.disable=1",
        "root=/dev/vda",
        "ro",
        "rootfstype=ext4",
        "init=/sbin/computer-guest-agent",
        "computer.cfg=/dev/vdb",
    ];
    match family {
        VmmFamily::Firecracker => a.extend([
            "reboot=k",
            "pci=off",
            "i8042.noaux",
            "i8042.nomux",
            "i8042.nopnp",
            "i8042.dumbkbd",
        ]),
        VmmFamily::Pci => {}
    }
    if image.debug_console {
        a.push("console=ttyS0");
    } else {
        a.extend(["8250.nr_uarts=0", "quiet", "loglevel=0"]);
    }
    let mut s = a.join(" ");
    if !image.extra_boot_args.trim().is_empty() {
        s.push(' ');
        s.push_str(image.extra_boot_args.trim());
    }
    s
}

/// Size of the guest.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct VmResources {
    /// Virtual CPUs (1 or an even number, at most 32, Firecracker's rule).
    pub vcpus: u8,
    /// Guest memory in MiB.
    pub mem_mib: u32,
    /// Host processes/threads the VMM and its helpers may create (cgroup `pids.max`).
    pub pids_max: u64,
    /// Open files for the VMM process (jailer `no-file`).
    pub nofile: u64,
    /// Largest file the VMM may create (jailer `fsize`).
    pub fsize_bytes: u64,
}

impl Default for VmResources {
    fn default() -> Self {
        Self {
            vcpus: 2,
            mem_mib: 2048,
            pids_max: 256,
            nofile: 2048,
            fsize_bytes: 64 << 20,
        }
    }
}

impl VmResources {
    /// Bounds.
    pub fn validate(&self) -> Result<(), MicroVmError> {
        let bad = |m: &str| Err(MicroVmError::Config(m.to_string()));
        if self.vcpus == 0 || self.vcpus > 32 || (self.vcpus > 1 && !self.vcpus.is_multiple_of(2)) {
            return bad("vcpus must be 1 or an even number up to 32");
        }
        if !(256..=64 * 1024).contains(&self.mem_mib) {
            return bad("memory must be between 256 MiB and 64 GiB");
        }
        if self.pids_max < 16 || self.nofile < 64 || self.fsize_bytes < (1 << 20) {
            return bad("VMM limits are too small to run");
        }
        Ok(())
    }

    /// Host memory the cgroup allows the VMM: guest RAM plus a fixed allowance for the VMM itself.
    pub fn cgroup_memory_bytes(&self) -> u64 {
        (u64::from(self.mem_mib) + 256) << 20
    }
}

/// One allowed destination in the opt-in network mode.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EgressRule {
    /// Destination address or CIDR (IPv4 or IPv6 literal, validated).
    pub dest: String,
    /// TCP or UDP.
    pub proto: EgressProto,
    /// Destination port.
    pub port: u16,
}

/// Transport of an egress rule.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EgressProto {
    /// TCP.
    Tcp,
    /// UDP.
    Udp,
}

/// Opt-in network: a tap device on the host, filtered by nftables, deny by default.
#[derive(Clone, Debug)]
pub struct TapConfig {
    /// Host tap device name (created by the operator, already in the VM's network namespace).
    pub tap: String,
    /// Guest MAC.
    pub guest_mac: String,
    /// What the guest may reach. Empty means nothing, which is the same as no network but with a
    /// device present; the backend refuses an empty list so "tap mode" always means something.
    pub egress: Vec<EgressRule>,
}

/// Whether the guest has a network device at all.
#[derive(Clone, Debug, Default)]
pub enum NetworkMode {
    /// No device. Egress is denied by hardware; this is the default.
    #[default]
    None,
    /// One tap-backed device with an explicit allow-list.
    Tap(TapConfig),
}

/// Which cgroup hierarchy the jailer uses.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CgroupVersion {
    /// cgroup v1 (per-controller hierarchies).
    V1,
    /// cgroup v2 (unified).
    V2,
}

/// The seccomp setting handed to Firecracker.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SeccompMode {
    /// Firecracker's built-in per-thread filters, which are on unless disabled. This is what the
    /// old `--seccomp-level 2` meant, and what every Firecracker since the flag was removed does.
    Default,
    /// Firecracker releases that still accept `--seccomp-level`: pass `--seccomp-level 2`.
    LegacyLevel2,
    /// No filter. Development only; refused unless [`JailConfig::allow_no_seccomp`] is set.
    Disabled,
}

/// The jailer plan inputs.
#[derive(Clone, Debug)]
pub struct JailConfig {
    /// The `jailer` binary.
    pub jailer: PathBuf,
    /// The `firecracker` binary the jailer execs.
    pub exec_file: PathBuf,
    /// Base directory of the chroots (`<base>/<exec name>/<id>/root`).
    pub chroot_base: PathBuf,
    /// User the VMM runs as after the jailer drops privileges (must not be 0).
    pub uid: u32,
    /// Group the VMM runs as (must not be 0).
    pub gid: u32,
    /// A network namespace to join (`/var/run/netns/<name>`); `None` uses the jailer's default of
    /// the caller's namespace. Tap mode requires one.
    pub netns: Option<PathBuf>,
    /// cgroup hierarchy.
    pub cgroup_version: CgroupVersion,
    /// Where the cgroup hierarchies are mounted.
    pub cgroup_root: PathBuf,
    /// Parent cgroup name (default: the executable's file name, the jailer's own default).
    pub parent_cgroup: Option<String>,
    /// Run the VMM in a new PID namespace.
    pub new_pid_ns: bool,
    /// Seccomp.
    pub seccomp: SeccompMode,
    /// Allow [`SeccompMode::Disabled`].
    pub allow_no_seccomp: bool,
}

impl JailConfig {
    /// Production defaults: cgroup v2, new PID namespace, Firecracker's default seccomp.
    pub fn new(
        jailer: impl Into<PathBuf>,
        exec_file: impl Into<PathBuf>,
        chroot_base: impl Into<PathBuf>,
        uid: u32,
        gid: u32,
    ) -> Self {
        Self {
            jailer: jailer.into(),
            exec_file: exec_file.into(),
            chroot_base: chroot_base.into(),
            uid,
            gid,
            netns: None,
            cgroup_version: CgroupVersion::V2,
            cgroup_root: PathBuf::from("/sys/fs/cgroup"),
            parent_cgroup: None,
            new_pid_ns: true,
            seccomp: SeccompMode::Default,
            allow_no_seccomp: false,
        }
    }

    /// Bounds and refusals.
    pub fn validate(&self) -> Result<(), MicroVmError> {
        let bad = |m: &str| Err(MicroVmError::Config(m.to_string()));
        for p in [
            &self.jailer,
            &self.exec_file,
            &self.chroot_base,
            &self.cgroup_root,
        ] {
            if !p.is_absolute() {
                return bad("jail paths must be absolute");
            }
        }
        if self.uid == 0 || self.gid == 0 {
            return bad("the VMM must not run as root: uid and gid must be non-zero");
        }
        if self.seccomp == SeccompMode::Disabled && !self.allow_no_seccomp {
            return bad("the VMM seccomp filter may not be disabled");
        }
        if let Some(n) = &self.netns {
            if !n.is_absolute() {
                return bad("netns path must be absolute");
            }
        }
        if let Some(p) = &self.parent_cgroup {
            if p.is_empty()
                || p.len() > 64
                || !p
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'))
            {
                return bad("parent cgroup name is invalid");
            }
        }
        if self.exec_file.file_name().is_none() {
            return bad("exec file has no name");
        }
        Ok(())
    }
}

/// How the VMM is contained on the host.
#[derive(Clone, Debug)]
pub enum JailMode {
    /// Via the jailer: chroot, new mount/PID namespaces, uid/gid drop, cgroups, optional netns,
    /// Firecracker's seccomp.
    Jailer(JailConfig),
    /// Straight as a child of the gateway, as the gateway's user. Development only; the status
    /// endpoint says `microvm-unjailed`. The guest is still hardware-isolated; the VMM process is
    /// not contained.
    Unjailed,
}

/// Timeouts of the lifecycle.
#[derive(Clone, Copy, Debug)]
pub struct Timeouts {
    /// The VMM's API socket must appear within this.
    pub api_ready: Duration,
    /// Each API request.
    pub api_request: Duration,
    /// The guest agent must answer within this after the VM starts.
    pub boot: Duration,
    /// One request/reply on a guest connection.
    pub guest_io: Duration,
    /// How long a guest has to power itself off after `Shutdown` before the VMM is killed.
    pub shutdown_grace: Duration,
    /// Heartbeat period.
    pub heartbeat: Duration,
    /// Consecutive missed heartbeats after which the guest is considered hung.
    pub max_missed_heartbeats: u32,
}

impl Default for Timeouts {
    fn default() -> Self {
        Self {
            api_ready: Duration::from_secs(10),
            api_request: Duration::from_secs(10),
            boot: Duration::from_secs(60),
            guest_io: Duration::from_secs(5),
            shutdown_grace: Duration::from_secs(5),
            heartbeat: Duration::from_secs(2),
            max_missed_heartbeats: 3,
        }
    }
}

/// Everything a `MicroVmBackend` needs besides the driver.
#[derive(Clone, Debug)]
pub struct MicroVmConfig {
    /// Directory holding one private subdirectory per Computer (created 0700).
    pub base_dir: PathBuf,
    /// The guest image.
    pub image: GuestImage,
    /// Guest size.
    pub resources: VmResources,
    /// Network.
    pub network: NetworkMode,
    /// Containment of the VMM.
    pub jail: JailMode,
    /// Timeouts.
    pub timeouts: Timeouts,
    /// The vsock port the guest agent listens on.
    pub agent_port: u32,
    /// User and group of the workload and the display inside the guest.
    pub guest_user: (u32, u32),
    /// Guest scratch areas are mounted `noexec`.
    pub scratch_noexec: bool,
    /// Capabilities the guest must report before the Computer is usable.
    pub required_caps: u32,
    /// Where the guest's `/sys/class/net` check applies: never relax in production.
    pub require_no_network_report: bool,
    /// Where snapshot templates are kept (absolute, created 0700). `Some` turns on the restore
    /// fast path: a Computer is restored from a snapshot of an already-booted, parked guest and
    /// given its own key, instead of booting a kernel. `None`: every Computer cold-boots. Only
    /// the Firecracker driver can snapshot, and only without a network device.
    pub snapshot_dir: Option<PathBuf>,
}

impl MicroVmConfig {
    /// Defaults: no network, jailer containment must be chosen explicitly.
    pub fn new(base_dir: impl Into<PathBuf>, image: GuestImage, jail: JailMode) -> Self {
        Self {
            base_dir: base_dir.into(),
            image,
            resources: VmResources::default(),
            network: NetworkMode::None,
            jail,
            timeouts: Timeouts::default(),
            agent_port: 10240,
            guest_user: (1000, 1000),
            scratch_noexec: true,
            required_caps: crate::proto::Caps::ALL_BASE | crate::proto::Caps::NO_NETWORK,
            require_no_network_report: true,
            snapshot_dir: None,
        }
    }

    /// Full validation (does not touch the file system beyond the image files).
    pub fn validate(&self) -> Result<(), MicroVmError> {
        self.image.validate()?;
        self.resources.validate()?;
        if let JailMode::Jailer(j) = &self.jail {
            j.validate()?;
            if matches!(self.network, NetworkMode::Tap(_)) && j.netns.is_none() {
                return Err(MicroVmError::Config(
                    "tap networking requires the jailer to join a dedicated network namespace"
                        .into(),
                ));
            }
        }
        if !self.base_dir.is_absolute() {
            return Err(MicroVmError::Config("base_dir must be absolute".into()));
        }
        if let NetworkMode::Tap(t) = &self.network {
            super::net::validate_tap(t)?;
        }
        if matches!(self.jail, JailMode::Unjailed) {
            // The VMM itself binds `<state dir>/api.sock` and `v.sock`; it cannot use the descriptor
            // trick the host uses, so these paths must fit `sun_path`.
            let longest = self.base_dir.as_os_str().len() + 1 + 36 + "/api.sock".len();
            if longest > crate::stream::MAX_SUN_PATH {
                return Err(MicroVmError::Config(format!(
                    "base_dir is too long: {longest} bytes needed for the VMM sockets, {} allowed",
                    crate::stream::MAX_SUN_PATH
                )));
            }
        }
        if self.agent_port < 1024 || self.agent_port == u32::MAX {
            return Err(MicroVmError::Config(
                "agent port must be 1024 or above".into(),
            ));
        }
        if let Some(d) = &self.snapshot_dir {
            if !d.is_absolute() {
                return Err(MicroVmError::Config("snapshot_dir must be absolute".into()));
            }
            if self.has_network() {
                return Err(MicroVmError::Config(
                    "snapshot restore is only supported without a network device (a restored \
                     guest would share the template's addresses)"
                        .into(),
                ));
            }
        }
        if self.guest_user.0 == 0 || self.guest_user.1 == 0 {
            return Err(MicroVmError::Config(
                "the guest workload user must not be root".into(),
            ));
        }
        Ok(())
    }

    /// True when the guest has a network device.
    pub fn has_network(&self) -> bool {
        matches!(self.network, NetworkMode::Tap(_))
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    fn image(dir: &Path) -> GuestImage {
        let k = dir.join("vmlinux");
        let r = dir.join("rootfs.ext4");
        for f in [&k, &r] {
            std::fs::write(f, b"x").unwrap();
            std::fs::set_permissions(f, std::fs::Permissions::from_mode(0o644)).unwrap();
        }
        GuestImage::new(k, r)
    }

    #[test]
    fn image_files_are_checked() {
        let d = tempfile::tempdir().unwrap();
        let mut i = image(d.path());
        assert!(i.validate().is_ok());
        std::fs::set_permissions(&i.rootfs, std::fs::Permissions::from_mode(0o600)).unwrap();
        assert!(i.validate().is_err(), "not world-readable");
        std::fs::set_permissions(&i.rootfs, std::fs::Permissions::from_mode(0o666)).unwrap();
        assert!(i.validate().is_err(), "world-writable");
        std::fs::set_permissions(&i.rootfs, std::fs::Permissions::from_mode(0o644)).unwrap();
        std::os::unix::fs::symlink(&i.rootfs, d.path().join("link")).unwrap();
        i.kernel = d.path().join("link");
        assert!(i.validate().is_err(), "symlink");
        i.kernel = d.path().join("missing");
        assert!(i.validate().is_err());
        i.kernel = PathBuf::from("relative");
        assert!(i.validate().is_err());
    }

    #[test]
    fn extra_boot_arguments_cannot_undo_the_fixed_ones() {
        for ok in ["", "mitigations=auto", "nokaslr transparent_hugepage=never"] {
            assert!(check_boot_args(ok).is_ok(), "{ok}");
        }
        for bad in [
            "init=/bin/sh",
            "root=/dev/vdb",
            "rw",
            "ro",
            "rdinit=/x",
            "console=ttyS0",
            "computer.cfg=/dev/vdc",
            "ipv6.disable=0",
            "panic=0",
            "a;b",
            "$(x)",
        ] {
            assert!(check_boot_args(bad).is_err(), "{bad}");
        }
        assert!(check_boot_args(&"a".repeat(600)).is_err());
    }

    #[test]
    fn the_kernel_command_line_is_fixed_and_the_console_is_off() {
        let d = tempfile::tempdir().unwrap();
        let mut i = image(d.path());
        let fc = kernel_cmdline(VmmFamily::Firecracker, &i);
        for must in [
            "root=/dev/vda",
            "init=/sbin/computer-guest-agent",
            " ro ",
            "reboot=k",
            "pci=off",
            "8250.nr_uarts=0",
            "ipv6.disable=1",
            "computer.cfg=/dev/vdb",
        ] {
            assert!(fc.contains(must), "{must} in {fc}");
        }
        assert!(!fc.contains("console=ttyS0"));
        let pci = kernel_cmdline(VmmFamily::Pci, &i);
        assert!(!pci.contains("pci=off") && !pci.contains("reboot=k"));
        i.debug_console = true;
        assert!(kernel_cmdline(VmmFamily::Firecracker, &i).contains("console=ttyS0"));
        i.extra_boot_args = "mitigations=auto".into();
        assert!(kernel_cmdline(VmmFamily::Firecracker, &i).ends_with("mitigations=auto"));
    }

    #[test]
    fn resources_follow_firecrackers_rules() {
        let mut r = VmResources::default();
        assert!(r.validate().is_ok());
        for v in [0u8, 3, 33, 64] {
            r.vcpus = v;
            assert!(r.validate().is_err(), "{v}");
        }
        r.vcpus = 1;
        assert!(r.validate().is_ok());
        r.vcpus = 32;
        assert!(r.validate().is_ok());
        r.mem_mib = 100;
        assert!(r.validate().is_err());
        assert_eq!(
            VmResources::default().cgroup_memory_bytes(),
            (2048 + 256) << 20
        );
    }

    #[test]
    fn the_jail_refuses_root_and_disabled_seccomp() {
        let mut j = JailConfig::new(
            "/usr/bin/jailer",
            "/usr/bin/firecracker",
            "/srv/jailer",
            10000,
            10000,
        );
        assert!(j.validate().is_ok());
        j.uid = 0;
        assert!(j.validate().is_err());
        j.uid = 10000;
        j.seccomp = SeccompMode::Disabled;
        assert!(j.validate().is_err());
        j.allow_no_seccomp = true;
        assert!(j.validate().is_ok());
        j.seccomp = SeccompMode::Default;
        j.parent_cgroup = Some("../escape".into());
        assert!(j.validate().is_err());
        j.parent_cgroup = None;
        j.jailer = PathBuf::from("jailer");
        assert!(j.validate().is_err());
    }
}
