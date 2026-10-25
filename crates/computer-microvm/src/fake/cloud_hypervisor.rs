//! A fake cloud-hypervisor REST server, modelled on the OpenAPI document of v54.0
//! (`vmm/src/api/openapi/cloud-hypervisor.yaml`). Unlike the Firecracker fake it could **not** be
//! compared with the real binary: cloud-hypervisor needs `/dev/kvm` before it opens its API socket.
//! Where the document is silent (error status codes for malformed bodies, unknown fields) this fake
//! chooses the strict answer.

use super::http::{Request, Response};
use serde_json::{json, Map, Value};
use std::os::unix::net::UnixListener;
use std::path::Path;
use std::sync::Mutex;

/// What `vm.boot` gets to act on.
#[derive(Clone, Debug)]
pub struct ChSnapshot {
    /// The kernel.
    pub kernel: String,
    /// The disks `(path, readonly)` in order.
    pub disks: Vec<(String, bool)>,
    /// Number of network devices.
    pub nets: usize,
    /// vsock `(cid, socket)`.
    pub vsock: Option<(u64, String)>,
    /// The full configuration as received.
    pub config: Value,
}

#[derive(PartialEq, Eq, Clone, Copy)]
enum Phase {
    None,
    Created,
    Running,
    Shutdown,
}

/// A boot hook: receives the snapshot and the vsock listener.
pub type BootHook = Box<dyn FnMut(ChSnapshot, Option<UnixListener>) -> Result<(), String> + Send>;

/// The fake's logic.
pub struct FakeCloudHypervisor {
    st: Mutex<(Phase, Value)>,
    /// Called on `vm.boot` with the snapshot and the freshly bound vsock listener.
    pub on_boot: Mutex<Option<BootHook>>,
    /// Called on `vm.shutdown` and `vmm.shutdown`.
    pub on_shutdown: Mutex<Option<Box<dyn FnMut() + Send>>>,
    /// Set by `vmm.shutdown`: the process should exit.
    pub exit: std::sync::atomic::AtomicBool,
}

const TOP: &[&str] = &[
    "cpus",
    "memory",
    "payload",
    "rate_limit_groups",
    "disks",
    "net",
    "rng",
    "balloon",
    "fs",
    "generic_vhost_user",
    "pmem",
    "serial",
    "console",
    "debug_console",
    "devices",
    "user_devices",
    "vdpa",
    "vsock",
    "numa",
    "watchdog",
    "rtc",
    "pvpanic",
    "pci_segments",
    "platform",
    "tpm",
    "landlock_enable",
    "landlock_rules",
];
const DISK: &[&str] = &[
    "path",
    "readonly",
    "direct",
    "iommu",
    "num_queues",
    "queue_size",
    "vhost_user",
    "vhost_socket",
    "rate_limiter_config",
    "pci_segment",
    "pci_device_id",
    "id",
    "serial",
    "rate_limit_group",
    "queue_affinity",
    "backing_files",
    "sparse",
    "image_type",
    "lock_granularity",
    "guest_block_size",
];
const PAYLOAD: &[&str] = &[
    "firmware",
    "kernel",
    "cmdline",
    "initramfs",
    "igvm",
    "host_data",
];

fn strict(m: &Map<String, Value>, allowed: &[&str], what: &str) -> Result<(), String> {
    for k in m.keys() {
        if !allowed.contains(&k.as_str()) {
            return Err(format!("unknown field `{k}` in {what}"));
        }
    }
    Ok(())
}

fn validate(v: &Value) -> Result<ChSnapshot, String> {
    let m = v
        .as_object()
        .ok_or("the VM configuration must be an object")?;
    strict(m, TOP, "the VM configuration")?;
    let payload = m
        .get("payload")
        .and_then(Value::as_object)
        .ok_or("missing field `payload`")?;
    strict(payload, PAYLOAD, "payload")?;
    let kernel = payload
        .get("kernel")
        .and_then(Value::as_str)
        .ok_or("the payload names no kernel or firmware")?
        .to_string();
    if std::fs::File::open(&kernel).is_err() {
        return Err(format!("cannot open the kernel {kernel}"));
    }
    if let Some(c) = m.get("cpus").and_then(Value::as_object) {
        let boot = c
            .get("boot_vcpus")
            .and_then(Value::as_u64)
            .ok_or("cpus.boot_vcpus is required")?;
        let max = c
            .get("max_vcpus")
            .and_then(Value::as_u64)
            .ok_or("cpus.max_vcpus is required")?;
        if boot == 0 || max < boot {
            return Err("cpus: boot_vcpus must be at least 1 and no more than max_vcpus".into());
        }
    }
    if let Some(mem) = m.get("memory").and_then(Value::as_object) {
        if mem
            .get("size")
            .and_then(Value::as_u64)
            .is_none_or(|s| s == 0)
        {
            return Err("memory.size is required and must be positive".into());
        }
    }
    let mut disks = Vec::new();
    for d in m
        .get("disks")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
    {
        let d = d.as_object().ok_or("a disk must be an object")?;
        strict(d, DISK, "a disk")?;
        let path = d
            .get("path")
            .and_then(Value::as_str)
            .ok_or("a disk needs a path")?;
        if std::fs::File::open(path).is_err() {
            return Err(format!("cannot open the disk {path}"));
        }
        disks.push((
            path.to_string(),
            d.get("readonly").and_then(Value::as_bool).unwrap_or(false),
        ));
    }
    let nets = m.get("net").and_then(Value::as_array).map_or(0, Vec::len);
    let vsock = match m.get("vsock") {
        None | Some(Value::Null) => None,
        Some(Value::Object(s)) => {
            let cid = s
                .get("cid")
                .and_then(Value::as_u64)
                .ok_or("vsock.cid is required")?;
            let sock = s
                .get("socket")
                .and_then(Value::as_str)
                .ok_or("vsock.socket is required")?;
            if cid < 3 {
                return Err("vsock.cid must be at least 3".into());
            }
            Some((cid, sock.to_string()))
        }
        Some(_) => return Err("vsock must be an object".into()),
    };
    for (key, modes) in [
        ("console", ["Off", "Pty", "Tty", "File", "Socket", "Null"]),
        ("serial", ["Off", "Pty", "Tty", "File", "Socket", "Null"]),
    ] {
        if let Some(c) = m.get(key).and_then(Value::as_object) {
            let mode = c
                .get("mode")
                .and_then(Value::as_str)
                .ok_or_else(|| format!("{key}.mode is required"))?;
            if !modes.contains(&mode) {
                return Err(format!("{key}.mode {mode:?} is not a console mode"));
            }
        }
    }
    Ok(ChSnapshot {
        kernel,
        disks,
        nets,
        vsock,
        config: v.clone(),
    })
}

impl Default for FakeCloudHypervisor {
    fn default() -> Self {
        Self::new()
    }
}

impl FakeCloudHypervisor {
    /// A fake with no VM created.
    pub fn new() -> Self {
        Self {
            st: Mutex::new((Phase::None, Value::Null)),
            on_boot: Mutex::new(None),
            on_shutdown: Mutex::new(None),
            exit: std::sync::atomic::AtomicBool::new(false),
        }
    }

    /// The guest powered itself off.
    pub fn guest_stopped(&self) {
        let mut st = self.st.lock().unwrap_or_else(|p| p.into_inner());
        if st.0 == Phase::Running {
            st.0 = Phase::Shutdown;
        }
    }

    /// Handles one request.
    pub fn handle(&self, req: &Request) -> Response {
        let Some(op) = req.path.strip_prefix("/api/v1/") else {
            return Response::fault(404, "not found");
        };
        let mut st = self.st.lock().unwrap_or_else(|p| p.into_inner());
        let conflict = || Response {
            status: 409,
            body: "The operation conflicts with the current state of the VM".into(),
        };
        match (req.method.as_str(), op) {
            ("GET", "vmm.ping") => Response::json(
                200,
                &json!({"build_version": "v54.0", "version": "v54.0-fake", "pid": std::process::id(), "features": []}),
            ),
            ("PUT", "vm.create") => {
                if st.0 != Phase::None {
                    return conflict();
                }
                let v: Value = match serde_json::from_slice(&req.body) {
                    Ok(v) => v,
                    Err(e) => {
                        return Response {
                            status: 400,
                            body: e.to_string(),
                        }
                    }
                };
                match validate(&v) {
                    Ok(_) => {
                        *st = (Phase::Created, v);
                        Response::no_content()
                    }
                    Err(e) => Response {
                        status: 400,
                        body: e,
                    },
                }
            }
            ("PUT", "vm.boot") => match st.0 {
                Phase::None => Response {
                    status: 404,
                    body: "the VM is not created".into(),
                },
                Phase::Running => conflict(),
                Phase::Created | Phase::Shutdown => {
                    let snap = match validate(&st.1) {
                        Ok(s) => s,
                        Err(e) => {
                            return Response {
                                status: 400,
                                body: e,
                            }
                        }
                    };
                    let listener = snap
                        .vsock
                        .as_ref()
                        .and_then(|(_, p)| UnixListener::bind(Path::new(p)).ok());
                    if snap.vsock.is_some() && listener.is_none() {
                        return Response {
                            status: 400,
                            body: "cannot bind the vsock socket".into(),
                        };
                    }
                    let hook = self
                        .on_boot
                        .lock()
                        .unwrap_or_else(|p| p.into_inner())
                        .take();
                    if let Some(mut h) = hook {
                        if let Err(e) = h(snap, listener) {
                            return Response {
                                status: 500,
                                body: e,
                            };
                        }
                    }
                    st.0 = Phase::Running;
                    Response::no_content()
                }
            },
            ("GET", "vm.info") => match st.0 {
                Phase::None => Response {
                    status: 404,
                    body: "no VM".into(),
                },
                p => Response::json(
                    200,
                    &json!({
                        "config": st.1,
                        "state": match p { Phase::Created => "Created", Phase::Running => "Running", _ => "Shutdown" },
                        "memory_actual_size": 0,
                    }),
                ),
            },
            ("PUT", "vm.shutdown") => match st.0 {
                Phase::Running => {
                    st.0 = Phase::Shutdown;
                    if let Some(f) = self
                        .on_shutdown
                        .lock()
                        .unwrap_or_else(|p| p.into_inner())
                        .as_mut()
                    {
                        f();
                    }
                    Response::no_content()
                }
                _ => conflict(),
            },
            ("PUT", "vm.delete") => match st.0 {
                Phase::Created | Phase::Shutdown => {
                    *st = (Phase::None, Value::Null);
                    Response::no_content()
                }
                _ => conflict(),
            },
            ("PUT", "vmm.shutdown") => {
                if let Some(f) = self
                    .on_shutdown
                    .lock()
                    .unwrap_or_else(|p| p.into_inner())
                    .as_mut()
                {
                    f();
                }
                self.exit.store(true, std::sync::atomic::Ordering::SeqCst);
                Response::no_content()
            }
            _ => Response::fault(404, "not found"),
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;

    fn req(method: &str, path: &str, body: &Value) -> Request {
        Request {
            method: method.into(),
            path: format!("/api/v1/{path}"),
            body: body.to_string().into_bytes(),
        }
    }

    fn good(d: &Path) -> Value {
        let k = d.join("k");
        let r = d.join("r");
        std::fs::write(&k, b"k").unwrap();
        std::fs::write(&r, b"r").unwrap();
        json!({
            "cpus": {"boot_vcpus": 2, "max_vcpus": 2},
            "memory": {"size": 1u64 << 30},
            "payload": {"kernel": k, "cmdline": "x"},
            "disks": [{"path": r, "readonly": true}],
            "net": [],
            "vsock": {"cid": 3, "socket": d.join("v.sock")},
            "serial": {"mode": "Off"}, "console": {"mode": "Off"},
        })
    }

    #[test]
    fn create_boot_info_shutdown_delete() {
        let d = tempfile::tempdir().unwrap();
        let f = FakeCloudHypervisor::new();
        assert_eq!(f.handle(&req("GET", "vm.info", &json!(null))).status, 404);
        assert_eq!(f.handle(&req("PUT", "vm.boot", &json!(null))).status, 404);
        assert_eq!(
            f.handle(&req("PUT", "vm.create", &good(d.path()))).status,
            204
        );
        assert_eq!(
            f.handle(&req("PUT", "vm.create", &good(d.path()))).status,
            409
        );
        let info: Value =
            serde_json::from_str(&f.handle(&req("GET", "vm.info", &json!(null))).body).unwrap();
        assert_eq!(info["state"], "Created");
        assert_eq!(f.handle(&req("PUT", "vm.boot", &json!(null))).status, 204);
        assert_eq!(
            f.handle(&req("PUT", "vm.boot", &json!(null))).status,
            409,
            "double boot"
        );
        let info: Value =
            serde_json::from_str(&f.handle(&req("GET", "vm.info", &json!(null))).body).unwrap();
        assert_eq!(info["state"], "Running");
        assert_eq!(
            f.handle(&req("PUT", "vm.delete", &json!(null))).status,
            409,
            "not while running"
        );
        assert_eq!(
            f.handle(&req("PUT", "vm.shutdown", &json!(null))).status,
            204
        );
        assert_eq!(f.handle(&req("PUT", "vm.delete", &json!(null))).status, 204);
    }

    #[test]
    fn invalid_configurations_are_refused() {
        let d = tempfile::tempdir().unwrap();
        let ok = good(d.path());
        let mut cases = Vec::new();
        for (key, val) in [
            ("bogus", json!(1)),
            ("payload", json!({})),
            ("payload", json!({"kernel": "/nonexistent"})),
            ("cpus", json!({"boot_vcpus": 0, "max_vcpus": 1})),
            ("cpus", json!({"boot_vcpus": 2, "max_vcpus": 1})),
            ("memory", json!({"size": 0})),
            ("disks", json!([{"path": "/nonexistent"}])),
            ("disks", json!([{"path": "/etc/passwd", "bogus": true}])),
            ("vsock", json!({"cid": 2, "socket": "/x"})),
            ("vsock", json!({"cid": 3})),
            ("serial", json!({"mode": "Bogus"})),
        ] {
            let mut v = ok.clone();
            v[key] = val;
            cases.push(v);
        }
        for v in cases {
            let f = FakeCloudHypervisor::new();
            assert_eq!(f.handle(&req("PUT", "vm.create", &v)).status, 400, "{v}");
        }
    }
}
