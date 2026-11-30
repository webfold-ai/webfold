//! The Firecracker driver.
//!
//! Start (jailed): stage the chroot, run `jailer … -- `, wait for the API socket, then configure
//! over the API in a fixed order and `InstanceStart`:
//!
//! ```text
//! PUT /machine-config   PUT /boot-source   PUT /drives/rootfs   PUT /drives/cfg
//! [PUT /network-interfaces/eth0  only in tap mode]   PUT /vsock   GET /vm/config (read-back)
//! PUT /actions {InstanceStart}   GET / (state Running)
//! ```
//!
//! There is deliberately no `PUT /mmds` (no metadata service), no balloon, no vhost-user device and
//! no `/logger` or `/metrics` sink: nothing in the guest-visible configuration that the design does
//! not name. The read-back before the start compares what Firecracker *holds* with what was asked
//! for, and refuses to start a VM whose device list differs.

use super::process::ProcessVmm;
use super::{LaunchRequest, RestoreRequest, SnapshotTarget, Vmm, VmmDriver, VmmFacts};
use crate::host::api::ApiClient;
use crate::host::config::{
    kernel_cmdline, JailMode, MicroVmConfig, NetworkMode, SeccompMode, VmmFamily,
};
use crate::host::error::MicroVmError;
use crate::host::jail::{build_plan, build_plan_for, stage, LaunchPlan, RestorePaths, VmPaths};
use serde_json::{json, Value};
use std::path::PathBuf;

/// One API request of the configuration sequence.
#[derive(Clone, Debug, PartialEq)]
pub struct FcRequest {
    /// HTTP method.
    pub method: &'static str,
    /// Path.
    pub path: String,
    /// JSON body.
    pub body: Value,
}

/// The guest CID. Fixed: every VM is its own vsock namespace behind its own unix socket, so there is
/// nothing to collide with.
pub const GUEST_CID: u32 = 3;

/// The ordered configuration requests (pure), ending with `InstanceStart`.
pub fn firecracker_config_requests(cfg: &MicroVmConfig, paths: &VmPaths) -> Vec<FcRequest> {
    let put = |path: &str, body: Value| FcRequest {
        method: "PUT",
        path: path.to_string(),
        body,
    };
    let mut boot = json!({
        "kernel_image_path": paths.kernel,
        "boot_args": kernel_cmdline(VmmFamily::Firecracker, &cfg.image),
    });
    if let (Some(i), Some(o)) = (&paths.initrd, boot.as_object_mut()) {
        o.insert("initrd_path".into(), json!(i));
    }
    let mut v = vec![
        put(
            "/machine-config",
            json!({
                "vcpu_count": cfg.resources.vcpus,
                "mem_size_mib": cfg.resources.mem_mib,
                "smt": false,
                "track_dirty_pages": false,
            }),
        ),
        put("/boot-source", boot),
        put(
            "/drives/rootfs",
            json!({
                "drive_id": "rootfs",
                "path_on_host": paths.rootfs,
                "is_root_device": true,
                "is_read_only": true,
            }),
        ),
        put(
            "/drives/cfg",
            json!({
                "drive_id": "cfg",
                "path_on_host": paths.cfg,
                "is_root_device": false,
                "is_read_only": true,
            }),
        ),
    ];
    if let NetworkMode::Tap(t) = &cfg.network {
        v.push(put(
            "/network-interfaces/eth0",
            json!({
                "iface_id": "eth0",
                "host_dev_name": t.tap,
                "guest_mac": t.guest_mac,
            }),
        ));
    }
    v.push(put(
        "/vsock",
        json!({ "guest_cid": GUEST_CID, "uds_path": paths.vsock }),
    ));
    v.push(put("/actions", json!({ "action_type": "InstanceStart" })));
    v
}

/// The requests that pause a running guest and write a full snapshot (Firecracker v1.17 shapes).
/// The first is `PATCH /vm`, the second `PUT /snapshot/create`.
pub fn firecracker_snapshot_requests(t: &SnapshotTarget) -> Vec<FcRequest> {
    vec![
        FcRequest {
            method: "PATCH",
            path: "/vm".to_string(),
            body: json!({ "state": "Paused" }),
        },
        FcRequest {
            method: "PUT",
            path: "/snapshot/create".to_string(),
            body: json!({
                "snapshot_type": "Full",
                "snapshot_path": t.state_vmm,
                "mem_file_path": t.mem_vmm,
            }),
        },
    ]
}

/// The requests that bring a fresh Firecracker process to the snapshot's state and resume it
/// (v1.17 shapes). `PUT /snapshot/load` is the only configuration request a restore sends: the
/// devices come from the snapshot. The memory is mapped privately from the file (`File` backend),
/// so many restores can share one memory file. `resume_vm` is false so the host can check what was
/// loaded (`GET /vm/config`) before the guest runs one instruction.
pub fn firecracker_restore_requests(r: &RestorePaths, vsock_uds: &str) -> Vec<FcRequest> {
    vec![
        FcRequest {
            method: "PUT",
            path: "/snapshot/load".to_string(),
            body: json!({
                "snapshot_path": r.state,
                "mem_backend": { "backend_type": "File", "backend_path": r.mem },
                "resume_vm": false,
                "vsock_override": { "uds_path": vsock_uds },
            }),
        },
        FcRequest {
            method: "PATCH",
            path: "/vm".to_string(),
            body: json!({ "state": "Resumed" }),
        },
    ]
}

fn fc_snapshot(api: &ApiClient, t: &SnapshotTarget) -> Result<(), MicroVmError> {
    let reqs = firecracker_snapshot_requests(t);
    let state_is = |want: &str| -> Result<(), MicroVmError> {
        let info = api.get("/")?.json()?;
        if info.get("state").and_then(Value::as_str) == Some(want) {
            Ok(())
        } else {
            Err(MicroVmError::ApiTransport(format!(
                "the VMM state is {:?}, expected {want}",
                info.get("state")
            )))
        }
    };
    state_is("Running")?;
    let (pause, create) = (&reqs[0], &reqs[1]);
    api.call(pause.method, &pause.path, Some(&pause.body))?
        .ok()?;
    state_is("Paused")?;
    api.call(create.method, &create.path, Some(&create.body))?
        .ok()?;
    Ok(())
}

/// What the read-back of `GET /vm/config` must show.
fn verify_read_back(cfg: &MicroVmConfig, vm_config: &Value) -> Result<(usize, bool), MicroVmError> {
    let bad = |m: String| {
        Err(MicroVmError::Hardening(format!(
            "Firecracker holds an unexpected configuration: {m}"
        )))
    };
    let nics = vm_config
        .get("network-interfaces")
        .and_then(Value::as_array)
        .map_or(0, Vec::len);
    let want_nics = usize::from(cfg.has_network());
    if nics != want_nics {
        return bad(format!("{nics} network interfaces, expected {want_nics}"));
    }
    let drives = vm_config.get("drives").and_then(Value::as_array);
    let Some(drives) = drives else {
        return bad("no drive list".into());
    };
    if drives.len() != 2 {
        return bad(format!("{} drives, expected 2", drives.len()));
    }
    let all_ro = drives
        .iter()
        .all(|d| d.get("is_read_only") == Some(&Value::Bool(true)));
    if !all_ro {
        return bad("a drive is writable".into());
    }
    for (key, name) in [
        ("balloon", "balloon"),
        ("mmds-config", "metadata service"),
        ("logger", "logger"),
        ("metrics", "metrics sink"),
    ] {
        if vm_config.get(key).is_some_and(|v| !v.is_null()) {
            return bad(format!("{name} is configured"));
        }
    }
    if vm_config
        .get("pmem")
        .and_then(Value::as_array)
        .is_some_and(|a| !a.is_empty())
    {
        return bad("a persistent-memory device is configured".into());
    }
    Ok((nics, all_ro))
}

/// The Firecracker driver.
pub struct FirecrackerDriver {
    binary: PathBuf,
}

impl FirecrackerDriver {
    /// A driver. `binary` is the `firecracker` executable; in jailed mode the jail configuration's
    /// `exec_file` is what runs and `binary` is only used for the unjailed shape.
    pub fn new(binary: impl Into<PathBuf>) -> Self {
        Self {
            binary: binary.into(),
        }
    }

    fn facts(cfg: &MicroVmConfig, plan: &LaunchPlan) -> VmmFacts {
        let (netns, pid_ns, seccomp) = match &cfg.jail {
            JailMode::Jailer(j) => (
                j.netns.is_some(),
                j.new_pid_ns,
                j.seccomp != SeccompMode::Disabled,
            ),
            // Unjailed, Firecracker still installs its own seccomp filters unless told not to, and
            // this driver never tells it not to.
            JailMode::Unjailed => (false, false, true),
        };
        VmmFacts {
            vmm: "firecracker",
            jailed: plan.jailed,
            seccomp,
            netns,
            cgroup: plan.cgroup.is_some(),
            pid_ns,
            nics: usize::from(cfg.has_network()),
            drives_read_only: true,
            host_mounts: 0,
        }
    }
}

fn require_privileges(cfg: &MicroVmConfig) -> Result<(), MicroVmError> {
    if matches!(cfg.jail, JailMode::Jailer(_)) && rustix::process::geteuid().as_raw() != 0 {
        return Err(MicroVmError::Hardening(
            "the jailer needs root (chroot, mknod, setuid, cgroups); refusing to run the VMM unjailed instead".into(),
        ));
    }
    Ok(())
}

impl VmmDriver for FirecrackerDriver {
    fn name(&self) -> &'static str {
        "firecracker"
    }

    fn family(&self) -> VmmFamily {
        VmmFamily::Firecracker
    }

    fn launch(&self, req: &LaunchRequest<'_>) -> Result<Box<dyn Vmm>, MicroVmError> {
        let cfg = req.cfg;
        require_privileges(cfg)?;
        let plan = build_plan(
            cfg,
            req.computer_id,
            req.state_dir,
            req.guest_cfg_block.clone(),
            &self.binary,
        )?;
        let facts = Self::facts(cfg, &plan);
        if let Err(e) = stage(&plan) {
            for d in &plan.remove_dirs {
                let _ = std::fs::remove_dir_all(d);
            }
            return Err(e);
        }
        let requests = firecracker_config_requests(cfg, &plan.vmm);
        let stop: super::process::StopFn = Box::new(|api: &ApiClient| {
            let _ = api.call(
                "PUT",
                "/actions",
                Some(&json!({ "action_type": "SendCtrlAltDel" })),
            );
        });
        // From here the handle's Drop kills the process and removes everything, whatever fails.
        let mut vmm = ProcessVmm::spawn(plan, cfg.timeouts.api_request, stop, facts)?;
        vmm.set_snapshotter(Box::new(fc_snapshot));
        vmm.wait_for_api(cfg.timeouts.api_ready)?;

        let info = vmm.api().get("/")?.json()?;
        if info.get("app_name").and_then(Value::as_str) != Some("Firecracker")
            || info.get("state").and_then(Value::as_str) != Some("Not started")
        {
            return Err(MicroVmError::ApiTransport(
                "the API socket is not a fresh Firecracker".into(),
            ));
        }
        let (start, pre) = requests
            .split_last()
            .ok_or_else(|| MicroVmError::Config("empty request list".into()))?;
        for r in pre {
            vmm.api().call(r.method, &r.path, Some(&r.body))?.ok()?;
        }
        let held = vmm.api().get("/vm/config")?.json()?;
        let (nics, ro) = verify_read_back(cfg, &held)?;
        let mut f = vmm.facts();
        f.nics = nics;
        f.drives_read_only = ro;
        vmm.set_facts(f);
        vmm.api()
            .call(start.method, &start.path, Some(&start.body))?
            .ok()?;
        let after = vmm.api().get("/")?.json()?;
        if after.get("state").and_then(Value::as_str) != Some("Running") {
            return Err(MicroVmError::ApiTransport(format!(
                "after InstanceStart the state is {:?}, not Running",
                after.get("state")
            )));
        }
        Ok(Box::new(vmm))
    }

    fn can_snapshot(&self) -> bool {
        true
    }

    fn snapshot_identity(&self) -> String {
        let m = std::fs::metadata(&self.binary).ok();
        format!(
            "firecracker:{}:{}:{:?}",
            self.binary.display(),
            m.as_ref().map_or(0, std::fs::Metadata::len),
            m.and_then(|m| m.modified().ok())
        )
    }

    fn restore(&self, req: &RestoreRequest<'_>) -> Result<Box<dyn Vmm>, MicroVmError> {
        let cfg = req.cfg;
        require_privileges(cfg)?;
        if cfg.has_network() {
            return Err(MicroVmError::Config(
                "a restored guest cannot have a network device".into(),
            ));
        }
        let plan = build_plan_for(
            cfg,
            req.computer_id,
            req.state_dir,
            req.keyless_block.clone(),
            &self.binary,
            Some(req.files),
        )?;
        let facts = Self::facts(cfg, &plan);
        if let Err(e) = stage(&plan) {
            for d in &plan.remove_dirs {
                let _ = std::fs::remove_dir_all(d);
            }
            return Err(e);
        }
        let Some(paths) = plan.restore.clone() else {
            return Err(MicroVmError::Config(
                "a restore plan without snapshot paths".into(),
            ));
        };
        let requests = firecracker_restore_requests(&paths, &plan.vmm.vsock);
        let stop: super::process::StopFn = Box::new(|api: &ApiClient| {
            let _ = api.call(
                "PUT",
                "/actions",
                Some(&json!({ "action_type": "SendCtrlAltDel" })),
            );
        });
        let mut vmm = ProcessVmm::spawn(plan, cfg.timeouts.api_request, stop, facts)?;
        vmm.set_snapshotter(Box::new(fc_snapshot));
        vmm.wait_for_api(cfg.timeouts.api_ready)?;
        let info = vmm.api().get("/")?.json()?;
        if info.get("app_name").and_then(Value::as_str) != Some("Firecracker")
            || info.get("state").and_then(Value::as_str) != Some("Not started")
        {
            return Err(MicroVmError::ApiTransport(
                "the API socket is not a fresh Firecracker".into(),
            ));
        }
        let (resume, load) = requests
            .split_last()
            .ok_or_else(|| MicroVmError::Config("empty request list".into()))?;
        // A failed load makes the real Firecracker exit; the error carries its message and the
        // handle's Drop cleans up.
        for r in load {
            vmm.api().call(r.method, &r.path, Some(&r.body))?.ok()?;
        }
        let held = vmm.api().get("/vm/config")?.json()?;
        let (nics, ro) = verify_read_back(cfg, &held)?;
        let mut f = vmm.facts();
        f.nics = nics;
        f.drives_read_only = ro;
        vmm.set_facts(f);
        let paused = vmm.api().get("/")?.json()?;
        if paused.get("state").and_then(Value::as_str) != Some("Paused") {
            return Err(MicroVmError::ApiTransport(format!(
                "after loading the snapshot the state is {:?}, not Paused",
                paused.get("state")
            )));
        }
        vmm.api()
            .call(resume.method, &resume.path, Some(&resume.body))?
            .ok()?;
        let after = vmm.api().get("/")?.json()?;
        if after.get("state").and_then(Value::as_str) != Some("Running") {
            return Err(MicroVmError::ApiTransport(format!(
                "after resuming the state is {:?}, not Running",
                after.get("state")
            )));
        }
        Ok(Box::new(vmm))
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;
    use crate::host::config::{EgressProto, EgressRule, GuestImage, TapConfig};

    fn cfg() -> MicroVmConfig {
        MicroVmConfig::new(
            "/state",
            GuestImage::new("/k/vmlinux", "/k/rootfs.ext4"),
            JailMode::Unjailed,
        )
    }

    fn paths() -> VmPaths {
        VmPaths {
            kernel: "/vmlinux".into(),
            rootfs: "/rootfs.img".into(),
            initrd: None,
            cfg: "/cfg.img".into(),
            vsock: "/v.sock".into(),
        }
    }

    #[test]
    fn the_sequence_is_ordered_and_has_no_network_by_default() {
        let r = firecracker_config_requests(&cfg(), &paths());
        let order: Vec<&str> = r.iter().map(|x| x.path.as_str()).collect();
        assert_eq!(
            order,
            [
                "/machine-config",
                "/boot-source",
                "/drives/rootfs",
                "/drives/cfg",
                "/vsock",
                "/actions"
            ]
        );
        assert!(r.iter().all(|x| x.method == "PUT"));
        assert!(
            !order.iter().any(|p| p.starts_with("/network-interfaces")),
            "egress deny: no NIC"
        );
        assert!(!order
            .iter()
            .any(|p| p.starts_with("/mmds") || p.starts_with("/balloon")));
        assert_eq!(
            r.last().unwrap().body,
            json!({"action_type": "InstanceStart"})
        );
        assert_eq!(r[0].body["mem_size_mib"], 2048);
        assert_eq!(r[0].body["vcpu_count"], 2);
        for d in &r[2..4] {
            assert_eq!(d.body["is_read_only"], true);
        }
        assert_eq!(r[2].body["is_root_device"], true);
        assert_eq!(r[3].body["is_root_device"], false);
        assert_eq!(r[4].body["guest_cid"], 3);
    }

    #[test]
    fn the_snapshot_requests_pause_first_and_write_a_full_snapshot() {
        let t = SnapshotTarget {
            state_vmm: "/snap.state".into(),
            mem_vmm: "/snap.mem".into(),
            state_host: "/r/snap.state".into(),
            mem_host: "/r/snap.mem".into(),
        };
        let r = firecracker_snapshot_requests(&t);
        assert_eq!((r[0].method, r[0].path.as_str()), ("PATCH", "/vm"));
        assert_eq!(r[0].body, json!({"state": "Paused"}));
        assert_eq!(
            (r[1].method, r[1].path.as_str()),
            ("PUT", "/snapshot/create")
        );
        assert_eq!(r[1].body["snapshot_type"], "Full");
        assert_eq!(r[1].body["snapshot_path"], "/snap.state");
        assert_eq!(r[1].body["mem_file_path"], "/snap.mem");
    }

    #[test]
    fn the_restore_requests_load_without_resuming_then_resume_and_name_no_device() {
        let p = RestorePaths {
            state: "/snap.state".into(),
            mem: "/snap.mem".into(),
        };
        let r = firecracker_restore_requests(&p, "/v.sock");
        assert_eq!(r.len(), 2);
        assert_eq!((r[0].method, r[0].path.as_str()), ("PUT", "/snapshot/load"));
        assert_eq!(
            r[0].body["resume_vm"], false,
            "the host looks before the guest runs"
        );
        assert_eq!(r[0].body["mem_backend"]["backend_type"], "File");
        assert!(
            r[0].body.get("mem_file_path").is_none(),
            "exactly one memory source"
        );
        assert_eq!(r[0].body["vsock_override"]["uds_path"], "/v.sock");
        assert!(r[0].body.get("network_overrides").is_none(), "no NIC, ever");
        assert_eq!((r[1].method, r[1].path.as_str()), ("PATCH", "/vm"));
        assert_eq!(r[1].body, json!({"state": "Resumed"}));
        // And nothing else configures the VM: no machine-config, drives or boot source.
        assert!(r
            .iter()
            .all(|x| x.path == "/snapshot/load" || x.path == "/vm"));
    }

    #[test]
    fn tap_mode_adds_exactly_one_interface_before_the_vsock() {
        let mut c = cfg();
        c.network = NetworkMode::Tap(TapConfig {
            tap: "tap0".into(),
            guest_mac: "06:00:ac:10:00:02".into(),
            egress: vec![EgressRule {
                dest: "93.184.216.34".into(),
                proto: EgressProto::Tcp,
                port: 443,
            }],
        });
        let r = firecracker_config_requests(&c, &paths());
        let nics: Vec<_> = r
            .iter()
            .filter(|x| x.path.starts_with("/network-interfaces"))
            .collect();
        assert_eq!(nics.len(), 1);
        assert_eq!(nics[0].body["host_dev_name"], "tap0");
        let pos = |p: &str| r.iter().position(|x| x.path == p).unwrap();
        assert!(pos("/network-interfaces/eth0") < pos("/vsock"));
    }

    #[test]
    fn the_initrd_is_passed_only_when_there_is_one() {
        let mut p = paths();
        assert!(firecracker_config_requests(&cfg(), &p)[1]
            .body
            .get("initrd_path")
            .is_none());
        p.initrd = Some("/initrd.img".into());
        assert_eq!(
            firecracker_config_requests(&cfg(), &p)[1].body["initrd_path"],
            "/initrd.img"
        );
    }

    #[test]
    fn the_read_back_refuses_a_vm_that_is_not_what_was_asked_for() {
        let c = cfg();
        let good = json!({
            "drives": [{"drive_id":"rootfs","is_read_only":true},{"drive_id":"cfg","is_read_only":true}],
            "network-interfaces": [], "balloon": null, "logger": null, "metrics": null, "mmds-config": null, "pmem": []
        });
        assert_eq!(verify_read_back(&c, &good).unwrap(), (0, true));
        let mut m = good.clone();
        m["network-interfaces"] = json!([{"iface_id":"eth0"}]);
        assert!(
            verify_read_back(&c, &m).is_err(),
            "a NIC the config did not ask for"
        );
        let mut m = good.clone();
        m["drives"][1]["is_read_only"] = json!(false);
        assert!(verify_read_back(&c, &m).is_err());
        let mut m = good.clone();
        m["drives"] = json!([]);
        assert!(verify_read_back(&c, &m).is_err());
        let mut m = good.clone();
        m["balloon"] = json!({"amount_mib": 1});
        assert!(verify_read_back(&c, &m).is_err());
        let mut m = good.clone();
        m["mmds-config"] = json!({"version":"V2"});
        assert!(verify_read_back(&c, &m).is_err(), "a metadata service");
        let mut m = good;
        m["pmem"] = json!([{"id":"x"}]);
        assert!(verify_read_back(&c, &m).is_err());
        assert!(verify_read_back(&c, &json!({})).is_err());
    }
}
