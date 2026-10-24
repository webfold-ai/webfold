//! The cloud-hypervisor driver (REST API over a unix socket).
//!
//! cloud-hypervisor has no jailer. Its own containment is seccomp (on by default and always passed
//! explicitly here) and, optionally, Landlock. The driver therefore refuses [`JailMode::Jailer`]
//! rather than pretend: run it under [`JailMode::Unjailed`] and contain the process with the
//! service manager (a dedicated user, a cgroup, `PrivateNetwork=`), which the status endpoint then
//! reports as `microvm-unjailed`.
//!
//! Sequence: `PUT /api/v1/vm.create` with the whole configuration, `PUT /api/v1/vm.boot`, read
//! `GET /api/v1/vm.info` back and refuse to continue unless the held configuration matches.

use super::process::ProcessVmm;
use super::{LaunchRequest, Vmm, VmmDriver, VmmFacts};
use crate::host::api::ApiClient;
use crate::host::config::{kernel_cmdline, JailMode, MicroVmConfig, NetworkMode, VmmFamily};
use crate::host::error::MicroVmError;
use crate::host::jail::{build_plan, stage, LaunchPlan, VmPaths};
use serde_json::{json, Value};
use std::ffi::OsString;
use std::path::PathBuf;

/// The guest CID.
const GUEST_CID: u32 = 3;

/// The VM configuration document for `vm.create` (pure).
pub fn ch_vm_config(cfg: &MicroVmConfig, paths: &VmPaths, landlock: &[(String, &str)]) -> Value {
    let mut payload = json!({
        "kernel": paths.kernel,
        "cmdline": kernel_cmdline(VmmFamily::Pci, &cfg.image),
    });
    if let (Some(i), Some(o)) = (&paths.initrd, payload.as_object_mut()) {
        o.insert("initramfs".into(), json!(i));
    }
    let net: Vec<Value> = match &cfg.network {
        NetworkMode::None => Vec::new(),
        NetworkMode::Tap(t) => vec![json!({ "tap": t.tap, "mac": t.guest_mac })],
    };
    let mut v = json!({
        "cpus": { "boot_vcpus": cfg.resources.vcpus, "max_vcpus": cfg.resources.vcpus },
        "memory": { "size": u64::from(cfg.resources.mem_mib) << 20 },
        "payload": payload,
        "disks": [
            { "id": "rootfs", "path": paths.rootfs, "readonly": true },
            { "id": "cfg", "path": paths.cfg, "readonly": true },
        ],
        "net": net,
        "rng": { "src": "/dev/urandom" },
        "vsock": { "cid": GUEST_CID, "socket": paths.vsock },
        "serial": { "mode": if cfg.image.debug_console { "Tty" } else { "Off" } },
        "console": { "mode": "Off" },
        "watchdog": false,
    });
    if let (false, Some(o)) = (landlock.is_empty(), v.as_object_mut()) {
        o.insert("landlock_enable".into(), json!(true));
        o.insert(
            "landlock_rules".into(),
            json!(landlock
                .iter()
                .map(|(p, a)| json!({ "path": p, "access": a }))
                .collect::<Vec<_>>()),
        );
    }
    v
}

/// The cloud-hypervisor driver.
pub struct CloudHypervisorDriver {
    binary: PathBuf,
    landlock: bool,
}

impl CloudHypervisorDriver {
    /// A driver for the `cloud-hypervisor` executable.
    pub fn new(binary: impl Into<PathBuf>) -> Self {
        Self {
            binary: binary.into(),
            landlock: false,
        }
    }

    /// Also confine the VMM with Landlock (state directory read-write; kernel, root image and the
    /// device nodes it needs). Off by default: the rule set is not verified against a booting guest.
    #[must_use]
    pub fn with_landlock(mut self, on: bool) -> Self {
        self.landlock = on;
        self
    }

    /// The Landlock rules put in the VM configuration when Landlock is on (the command-line flags
    /// `--landlock --landlock-rules` are rejected by the real binary without `--kernel`, found by
    /// running it; the REST configuration carries the same settings).
    pub fn landlock_rules(
        &self,
        plan: &LaunchPlan,
        cfg: &MicroVmConfig,
    ) -> Vec<(String, &'static str)> {
        if !self.landlock {
            return Vec::new();
        }
        vec![
            (plan.host.state_dir.display().to_string(), "rw"),
            (cfg.image.kernel.display().to_string(), "r"),
            (cfg.image.rootfs.display().to_string(), "r"),
            ("/dev/kvm".to_string(), "rw"),
            ("/dev/urandom".to_string(), "r"),
        ]
    }

    /// The VMM command line for a plan.
    pub fn args(&self, plan: &LaunchPlan, cfg: &MicroVmConfig) -> Vec<OsString> {
        let mut a: Vec<OsString> = vec![
            "--api-socket".into(),
            format!("path={}", plan.host.api_sock.display()).into(),
            "--seccomp".into(),
            "true".into(),
        ];
        a
    }
}

impl VmmDriver for CloudHypervisorDriver {
    fn name(&self) -> &'static str {
        "cloud-hypervisor"
    }

    fn family(&self) -> VmmFamily {
        VmmFamily::Pci
    }

    fn launch(&self, req: &LaunchRequest<'_>) -> Result<Box<dyn Vmm>, MicroVmError> {
        let cfg = req.cfg;
        if matches!(cfg.jail, JailMode::Jailer(_)) {
            return Err(MicroVmError::Config(
                "cloud-hypervisor has no jailer; use JailMode::Unjailed and contain the process with the service manager".into(),
            ));
        }
        let mut plan = build_plan(
            cfg,
            req.computer_id,
            req.state_dir,
            req.guest_cfg_block.clone(),
            &self.binary,
        )?;
        plan.args = self.args(&plan, cfg);
        let facts = VmmFacts {
            vmm: "cloud-hypervisor",
            jailed: false,
            seccomp: true,
            netns: false,
            cgroup: false,
            pid_ns: false,
            nics: usize::from(cfg.has_network()),
            drives_read_only: true,
            host_mounts: 0,
        };
        stage(&plan)?;
        let vm_config = ch_vm_config(cfg, &plan.vmm, &self.landlock_rules(&plan, cfg));
        let stop: super::process::StopFn = Box::new(|api: &ApiClient| {
            let _ = api.call("PUT", "/api/v1/vm.shutdown", None);
            let _ = api.call("PUT", "/api/v1/vmm.shutdown", None);
        });
        let mut vmm = ProcessVmm::spawn(plan, cfg.timeouts.api_request, stop, facts)?;
        vmm.set_stopped_probe(Box::new(|api: &ApiClient| {
            api.get("/api/v1/vm.info")
                .and_then(|r| r.json())
                .map(|v| v.get("state").and_then(Value::as_str) == Some("Shutdown"))
                .unwrap_or(false)
        }));
        vmm.wait_for_api(cfg.timeouts.api_ready)?;
        vmm.api().get("/api/v1/vmm.ping")?;
        vmm.api().put("/api/v1/vm.create", &vm_config)?;
        let held = vmm.api().get("/api/v1/vm.info")?.json()?;
        let cfg_held = held.get("config").cloned().unwrap_or(Value::Null);
        let nics = cfg_held
            .get("net")
            .and_then(Value::as_array)
            .map_or(0, Vec::len);
        if nics != usize::from(cfg.has_network()) {
            return Err(MicroVmError::Hardening(format!(
                "cloud-hypervisor holds {nics} network devices, expected {}",
                usize::from(cfg.has_network())
            )));
        }
        let all_ro = cfg_held
            .get("disks")
            .and_then(Value::as_array)
            .is_some_and(|d| {
                !d.is_empty()
                    && d.iter()
                        .all(|x| x.get("readonly") == Some(&Value::Bool(true)))
            });
        if !all_ro {
            return Err(MicroVmError::Hardening(
                "cloud-hypervisor holds a writable disk".into(),
            ));
        }
        if cfg_held
            .get("fs")
            .and_then(Value::as_array)
            .is_some_and(|a| !a.is_empty())
        {
            return Err(MicroVmError::Hardening(
                "cloud-hypervisor holds a shared directory".into(),
            ));
        }
        vmm.api().put_empty("/api/v1/vm.boot")?;
        let info = vmm.api().get("/api/v1/vm.info")?.json()?;
        if info.get("state").and_then(Value::as_str) != Some("Running") {
            return Err(MicroVmError::ApiTransport(format!(
                "after vm.boot the state is {:?}, not Running",
                info.get("state")
            )));
        }
        Ok(Box::new(vmm))
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;
    use crate::host::config::GuestImage;

    fn cfg() -> MicroVmConfig {
        MicroVmConfig::new(
            "/state",
            GuestImage::new("/k/vmlinux", "/k/rootfs.ext4"),
            JailMode::Unjailed,
        )
    }

    fn paths() -> VmPaths {
        VmPaths {
            kernel: "/k/vmlinux".into(),
            rootfs: "/k/rootfs.ext4".into(),
            initrd: None,
            cfg: "/state/x/cfg.img".into(),
            vsock: "/state/x/v.sock".into(),
        }
    }

    #[test]
    fn the_configuration_has_no_network_no_shared_directory_and_read_only_disks() {
        let v = ch_vm_config(&cfg(), &paths(), &[]);
        assert_eq!(v["net"], json!([]));
        assert!(v.get("fs").is_none() && v.get("devices").is_none() && v.get("pmem").is_none());
        for d in v["disks"].as_array().unwrap() {
            assert_eq!(d["readonly"], true);
        }
        assert_eq!(v["vsock"]["cid"], 3);
        assert_eq!(v["memory"]["size"], 2048u64 << 20);
        assert_eq!(v["serial"]["mode"], "Off");
        assert!(v["payload"]["cmdline"]
            .as_str()
            .unwrap()
            .contains("init=/sbin/computer-guest-agent"));
        assert!(!v["payload"]["cmdline"]
            .as_str()
            .unwrap()
            .contains("pci=off"));
    }

    #[test]
    fn seccomp_is_always_explicit_and_landlock_is_opt_in() {
        let d = CloudHypervisorDriver::new("/usr/bin/cloud-hypervisor");
        let c = cfg();
        let plan = build_plan(
            &c,
            "cmp_00000000000000000000000000000001",
            std::path::Path::new("/state/x"),
            vec![],
            &d.binary,
        )
        .unwrap();
        let a: Vec<String> = d
            .args(&plan, &c)
            .iter()
            .map(|x| x.to_string_lossy().into_owned())
            .collect();
        assert_eq!(
            a,
            [
                "--api-socket",
                "path=/state/x/api.sock",
                "--seccomp",
                "true"
            ]
        );
        let d = d.with_landlock(true);
        let a: Vec<String> = d
            .args(&plan, &c)
            .iter()
            .map(|x| x.to_string_lossy().into_owned())
            .collect();
        assert_eq!(a.len(), 4, "the command line never carries Landlock flags");
        let rules = d.landlock_rules(&plan, &c);
        let v = ch_vm_config(&c, &plan.vmm, &rules);
        assert_eq!(v["landlock_enable"], true);
        let paths: Vec<&str> = v["landlock_rules"]
            .as_array()
            .unwrap()
            .iter()
            .map(|r| r["path"].as_str().unwrap())
            .collect();
        assert!(
            paths.contains(&"/state/x")
                && paths.contains(&"/k/rootfs.ext4")
                && paths.contains(&"/dev/kvm")
        );
        assert!(ch_vm_config(&c, &plan.vmm, &[])
            .get("landlock_enable")
            .is_none());
    }

    #[test]
    fn the_jailer_is_refused() {
        let mut c = cfg();
        c.jail = JailMode::Jailer(crate::host::config::JailConfig::new(
            "/j", "/f", "/b", 1000, 1000,
        ));
        let d = CloudHypervisorDriver::new("/usr/bin/cloud-hypervisor");
        let r = d.launch(&LaunchRequest {
            computer_id: "cmp_00000000000000000000000000000001",
            cfg: &c,
            state_dir: std::path::Path::new("/nonexistent"),
            guest_cfg_block: vec![],
        });
        assert!(matches!(r, Err(MicroVmError::Config(_))));
    }
}
