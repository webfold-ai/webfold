//! A fake Firecracker API server. The rules were taken from the OpenAPI document shipped with
//! Firecracker v1.17.0 and then checked against the real binary request by request (the
//! differential test in `tests/real_binaries.rs` replays the same requests at both and compares the
//! status codes), including the places where the real server is more lenient than its document:
//! it accepts `guest_cid` 0 to 2, and it does not open a tap device before `InstanceStart`.

use super::http::{Request, Response};
use serde_json::{json, Map, Value};
use std::os::unix::net::UnixListener;
use std::path::Path;
use std::sync::Mutex;

/// What a started VM looked like when `InstanceStart` arrived.
#[derive(Clone, Debug)]
pub struct FcSnapshot {
    /// Boot source kernel path.
    pub kernel: String,
    /// Boot arguments.
    pub boot_args: Option<String>,
    /// vCPUs.
    pub vcpus: u64,
    /// Memory (MiB).
    pub mem_mib: u64,
    /// `(drive_id, path, is_root, read_only)` in configuration order.
    pub drives: Vec<(String, String, bool, bool)>,
    /// Network interface ids.
    pub nics: Vec<String>,
    /// vsock `(guest_cid, uds_path)`.
    pub vsock: Option<(u64, String)>,
}

/// Behaviour switches for the fake.
#[derive(Clone, Debug)]
pub struct FakeFcOptions {
    /// The instance id (`--id`).
    pub id: String,
    /// When false, `InstanceStart` fails with the error the real binary gives on a host without
    /// `/dev/kvm`, after all the other checks.
    pub kvm: bool,
}

#[derive(Default)]
struct State {
    started: bool,
    /// Stopped (after `PATCH /vm Paused`, or after a snapshot load that did not resume).
    paused: bool,
    /// Any boot-specific resource was configured; a snapshot can no longer be loaded.
    configured: bool,
    boot: Option<(String, Option<String>, Option<String>)>,
    machine: (u64, u64, bool, bool, String),
    drives: Vec<Value>,
    nics: Vec<Value>,
    vsock: Option<(u64, String)>,
    vsock_listener: Option<UnixListener>,
    balloon: Option<Value>,
    logger: Option<Value>,
}

/// What a snapshot load hands the hook: the files and the vsock socket path to listen on.
#[derive(Clone, Debug)]
pub struct FcLoad {
    /// The memory file.
    pub mem: String,
    /// The vsock device's unix socket path (the override if one was given).
    pub vsock_uds: String,
    /// The drives the snapshot recorded: `(drive_id, path, is_root, read_only)`.
    pub drives: Vec<(String, String, bool, bool)>,
    /// Whether the guest runs right away.
    pub resume: bool,
}

/// Writes the fake guest's "memory" to the given path when a snapshot is created.
pub type SnapshotHook = Box<dyn FnMut(&str) -> Result<(), String> + Send>;

/// Brings a "guest" up from a loaded snapshot; `Err` fails the load.
pub type LoadHook = Box<dyn FnMut(FcLoad) -> Result<(), String> + Send>;

/// A start hook: receives the snapshot and the vsock listener.
pub type StartHook = Box<dyn FnMut(FcSnapshot, Option<UnixListener>) -> Result<(), String> + Send>;

/// The fake server's logic.
pub struct FakeFirecracker {
    opts: FakeFcOptions,
    st: Mutex<State>,
    /// Called on a valid `InstanceStart` with the snapshot and the vsock listener; `Err` becomes a
    /// 400 like a failed boot would.
    pub on_start: Mutex<Option<StartHook>>,
    /// Called when a snapshot is created, to write the guest's memory.
    pub on_snapshot: Mutex<Option<SnapshotHook>>,
    /// Called when a snapshot is loaded, to bring the guest up.
    pub on_load: Mutex<Option<LoadHook>>,
    /// Set when the real server would have exited (a failed snapshot load ends the process).
    pub exit: std::sync::atomic::AtomicBool,
}

fn dmsg(m: &str) -> String {
    format!("An error occurred when deserializing the json body of a request: {m}")
}

fn parse_obj(
    body: &[u8],
    required: &[&str],
    allowed: &[&str],
) -> Result<Map<String, Value>, String> {
    let v: Value = serde_json::from_slice(body).map_err(|e| dmsg(&e.to_string()))?;
    let Value::Object(m) = v else {
        return Err(dmsg("invalid type: expected a map"));
    };
    for k in m.keys() {
        if !allowed.contains(&k.as_str()) {
            return Err(dmsg(&format!(
                "unknown field `{k}`, expected one of {}",
                allowed.join(", ")
            )));
        }
    }
    for r in required {
        if !m.contains_key(*r) {
            return Err(dmsg(&format!("missing field `{r}`")));
        }
    }
    Ok(m)
}

fn want_str<'a>(m: &'a Map<String, Value>, k: &str) -> Result<Option<&'a str>, String> {
    match m.get(k) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(s)) => Ok(Some(s)),
        Some(_) => Err(dmsg(&format!("invalid type for `{k}`, expected a string"))),
    }
}

fn want_uint(m: &Map<String, Value>, k: &str, max: u64) -> Result<Option<u64>, String> {
    match m.get(k) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::Number(n)) => match n.as_u64() {
            Some(v) if v <= max => Ok(Some(v)),
            _ => Err(dmsg(&format!(
                "invalid value for `{k}`, expected an integer up to {max}"
            ))),
        },
        Some(_) => Err(dmsg(&format!(
            "invalid type for `{k}`, expected an integer"
        ))),
    }
}

fn want_bool(m: &Map<String, Value>, k: &str) -> Result<Option<bool>, String> {
    match m.get(k) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::Bool(b)) => Ok(Some(*b)),
        Some(_) => Err(dmsg(&format!("invalid type for `{k}`, expected a boolean"))),
    }
}

fn want_enum<'a>(
    m: &'a Map<String, Value>,
    k: &str,
    ok: &[&str],
) -> Result<Option<&'a str>, String> {
    match want_str(m, k)? {
        Some(s) if ok.contains(&s) => Ok(Some(s)),
        Some(s) => Err(dmsg(&format!(
            "unknown variant `{s}`, expected one of {}",
            ok.join(", ")
        ))),
        None => Ok(None),
    }
}

fn valid_mac(s: &str) -> bool {
    let p: Vec<&str> = s.split(':').collect();
    p.len() == 6
        && p.iter()
            .all(|o| o.len() == 2 && u8::from_str_radix(o, 16).is_ok())
}

const FAKE_STATE_MAGIC: &str = "fake-firecracker-snapshot-v1";

/// A checksum over the fake's state file (the real one is a CRC64 of its own format).
fn fake_crc(b: &[u8]) -> u64 {
    b.iter().fold(0xcbf2_9ce4_8422_2325u64, |h, x| {
        (h ^ u64::from(*x)).wrapping_mul(0x0100_0000_01b3)
    })
}

const NOT_AFTER: &str = "The requested operation is not supported after starting the microVM.";
const NOT_BEFORE: &str = "The requested operation is not supported before starting the microVM.";

impl FakeFirecracker {
    /// A new fake in the "Not started" state.
    pub fn new(opts: FakeFcOptions) -> Self {
        let st = State {
            machine: (1, 128, false, false, "None".into()),
            ..State::default()
        };
        Self {
            opts,
            st: Mutex::new(st),
            on_start: Mutex::new(None),
            on_snapshot: Mutex::new(None),
            on_load: Mutex::new(None),
            exit: std::sync::atomic::AtomicBool::new(false),
        }
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, State> {
        self.st.lock().unwrap_or_else(|p| p.into_inner())
    }

    /// Handles one request.
    pub fn handle(&self, req: &Request) -> Response {
        let path = req.path.trim_end_matches('/');
        let invalid = || {
            Response::fault(
                400,
                &format!(
                    "Invalid request method and/or path: {} {}.",
                    req.method,
                    path.trim_start_matches('/')
                ),
            )
        };
        let seg: Vec<&str> = path.trim_start_matches('/').split('/').collect();
        match (req.method.as_str(), seg.as_slice()) {
            ("GET", [""]) => {
                let st = self.lock();
                Response::json(
                    200,
                    &json!({"id": self.opts.id, "state": if st.paused {"Paused"} else if st.started {"Running"} else {"Not started"}, "vmm_version": "1.17.0", "app_name": "Firecracker"}),
                )
            }
            ("GET", ["version"]) => Response::json(200, &json!({"firecracker_version": "1.17.0"})),
            ("GET", ["machine-config"]) => Response::json(200, &self.machine_json()),
            ("GET", ["vm", "config"]) => self.vm_config(),
            ("PUT" | "PATCH", _) if req.body.is_empty() && req.method == "PUT" => {
                Response::fault(400, "Empty PUT request.")
            }
            ("PUT", ["boot-source"]) => self.pre_boot(|s| {
                s.configured = true;
                s.put_boot(&req.body)
            }),
            ("PUT" | "PATCH", ["machine-config"]) => self.pre_boot(|s| {
                s.configured = true;
                s.put_machine(&req.body, req.method == "PATCH")
            }),
            ("PUT", ["drives", id]) => self.pre_boot(|s| {
                s.configured = true;
                s.put_drive(id, &req.body)
            }),
            ("PUT", ["network-interfaces", id]) => self.pre_boot(|s| {
                s.configured = true;
                s.put_nic(id, &req.body)
            }),
            ("PUT", ["vsock"]) => self.pre_boot(|s| {
                s.configured = true;
                s.put_vsock(&req.body)
            }),
            ("PUT", ["balloon"]) => self.pre_boot(|s| {
                s.configured = true;
                s.put_balloon(&req.body)
            }),
            ("PATCH", ["vm"]) => self.patch_vm(&req.body),
            ("PUT", ["snapshot", "create"]) => self.snapshot_create(&req.body),
            ("PUT", ["snapshot", "load"]) => self.snapshot_load(&req.body),
            ("PUT", ["logger"]) => self.pre_boot(|s| s.put_logger(&req.body)),
            ("PUT", ["entropy"]) => self.pre_boot(|_| Ok(())),
            ("PUT", ["actions"]) => self.action(&req.body),
            _ => invalid(),
        }
    }

    fn pre_boot(&self, f: impl FnOnce(&mut State) -> Result<(), String>) -> Response {
        let mut st = self.lock();
        if st.started {
            return Response::fault(400, NOT_AFTER);
        }
        match f(&mut st) {
            Ok(()) => Response::no_content(),
            Err(m) => Response::fault(400, &m),
        }
    }

    fn machine_json(&self) -> Value {
        let st = self.lock();
        let (v, m, smt, dirty, huge) = &st.machine;
        json!({"vcpu_count": v, "mem_size_mib": m, "smt": smt, "track_dirty_pages": dirty, "huge_pages": huge})
    }

    fn vm_config(&self) -> Response {
        let st = self.lock();
        let (v, m, smt, dirty, huge) = &st.machine;
        let boot = st
            .boot
            .as_ref()
            .map(|(k, i, a)| json!({"kernel_image_path": k, "initrd_path": i, "boot_args": a}));
        Response::json(
            200,
            &json!({
                "balloon": st.balloon,
                "drives": st.drives,
                "boot-source": boot,
                "cpu-config": null,
                "logger": st.logger,
                "machine-config": {"vcpu_count": v, "mem_size_mib": m, "smt": smt, "track_dirty_pages": dirty, "huge_pages": huge},
                "metrics": null,
                "mmds-config": null,
                "network-interfaces": st.nics,
                "vsock": st.vsock.as_ref().map(|(c, p)| json!({"guest_cid": c, "uds_path": p})),
                "entropy": null,
                "pmem": [],
                "memory-hotplug": null,
            }),
        )
    }

    /// `PATCH /vm`: pause or resume a started guest.
    fn patch_vm(&self, body: &[u8]) -> Response {
        let m = match parse_obj(body, &["state"], &["state"]) {
            Ok(m) => m,
            Err(e) => return Response::fault(400, &e),
        };
        let want = match want_enum(&m, "state", &["Paused", "Resumed"]) {
            Ok(Some(w)) => w.to_string(),
            Ok(None) => return Response::fault(400, &dmsg("missing field `state`")),
            Err(e) => return Response::fault(400, &e),
        };
        let mut st = self.lock();
        if !st.started {
            return Response::fault(400, NOT_BEFORE);
        }
        // Pausing a paused guest or resuming a running one: the real server's answer is not known
        // (it needs a guest); this fake refuses both, so a driver cannot come to rely on either.
        match (want.as_str(), st.paused) {
            ("Paused", false) => st.paused = true,
            ("Resumed", true) => st.paused = false,
            _ => {
                return Response::fault(
                    400,
                    "Invalid state transition (not verified against the real server).",
                )
            }
        }
        Response::no_content()
    }

    /// `PUT /snapshot/create`. Deserialization first, then the state, as the real server does.
    fn snapshot_create(&self, body: &[u8]) -> Response {
        let m = match parse_obj(
            body,
            &["snapshot_path", "mem_file_path"],
            &[
                "snapshot_type",
                "snapshot_path",
                "mem_file_path",
                "sync_snapshot_files",
            ],
        ) {
            Ok(m) => m,
            Err(e) => return Response::fault(400, &e),
        };
        let (state_path, mem_path) = match (
            want_str(&m, "snapshot_path"),
            want_str(&m, "mem_file_path"),
            want_enum(&m, "snapshot_type", &["Diff", "Full"]),
            want_bool(&m, "sync_snapshot_files"),
        ) {
            (Ok(Some(a)), Ok(Some(b)), Ok(_), Ok(_)) => (a.to_string(), b.to_string()),
            (Err(e), ..) | (_, Err(e), ..) | (_, _, Err(e), _) | (_, _, _, Err(e)) => {
                return Response::fault(400, &e)
            }
            _ => return Response::fault(400, &dmsg("missing field")),
        };
        let st = self.lock();
        if !st.started {
            return Response::fault(400, NOT_BEFORE);
        }
        if !st.paused {
            // The real wording is not known without a guest; the condition is.
            return Response::fault(
                400,
                "Create snapshot error: the microVM must be paused (not verified against the real server).",
            );
        }
        let vm = json!({
            "magic": FAKE_STATE_MAGIC,
            "drives": st.drives,
            "vsock": st.vsock.as_ref().map(|(c, p)| json!({"guest_cid": c, "uds_path": p})),
            "machine": {"vcpu_count": st.machine.0, "mem_size_mib": st.machine.1},
            "nics": st.nics,
        });
        drop(st);
        if let Some(h) = self
            .on_snapshot
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .as_mut()
        {
            if let Err(e) = h(&mem_path) {
                return Response::fault(400, &format!("Create snapshot error: {e}"));
            }
        } else if std::fs::write(&mem_path, b"fake memory").is_err() {
            return Response::fault(400, "Create snapshot error: cannot write the memory file");
        }
        let mut bytes = vm.to_string().into_bytes();
        let sum = fake_crc(&bytes);
        bytes.extend_from_slice(&sum.to_be_bytes());
        match std::fs::write(&state_path, bytes) {
            Ok(()) => Response::no_content(),
            Err(e) => Response::fault(400, &format!("Create snapshot error: {e}")),
        }
    }

    /// `PUT /snapshot/load`. A load that fails after it was accepted ends the process, as it does
    /// in the real server (checked against v1.17.0: the 400 is answered and the process exits).
    fn snapshot_load(&self, body: &[u8]) -> Response {
        const FIELDS: &[&str] = &[
            "snapshot_path",
            "mem_file_path",
            "mem_backend",
            "enable_diff_snapshots",
            "track_dirty_pages",
            "resume_vm",
            "network_overrides",
            "vsock_override",
            "clock_realtime",
            "huge_pages",
        ];
        let m = match parse_obj(body, &["snapshot_path"], FIELDS) {
            Ok(m) => m,
            Err(e) => return Response::fault(400, &e),
        };
        let parsed = (|| -> Result<(String, String, bool, Option<String>), String> {
            let state = want_str(&m, "snapshot_path")?.unwrap_or("").to_string();
            let mem_file = want_str(&m, "mem_file_path")?.map(str::to_owned);
            let backend = match m.get("mem_backend") {
                None | Some(Value::Null) => None,
                Some(Value::Object(b)) => {
                    let allowed = ["backend_type", "backend_path"];
                    for k in b.keys() {
                        if !allowed.contains(&k.as_str()) {
                            return Err(dmsg(&format!("unknown field `{k}` in mem_backend")));
                        }
                    }
                    let t = want_enum(b, "backend_type", &["File", "Uffd"])?
                        .ok_or_else(|| dmsg("missing field `backend_type`"))?
                        .to_string();
                    let p = want_str(b, "backend_path")?
                        .ok_or_else(|| dmsg("missing field `backend_path`"))?
                        .to_string();
                    Some((t, p))
                }
                Some(_) => return Err(dmsg("invalid type for `mem_backend`, expected a map")),
            };
            let mem = match (&mem_file, &backend) {
                (None, None) => {
                    return Err(dmsg(
                        "missing field: either `mem_backend` or `mem_file_path` is required.",
                    ))
                }
                (Some(_), Some(_)) => {
                    return Err(dmsg(
                        "too many fields: either `mem_backend` or `mem_file_path` exclusively is required.",
                    ))
                }
                (Some(f), None) => f.clone(),
                (None, Some((t, p))) => {
                    if t == "Uffd" {
                        return Err("this fake does not model the Uffd backend".to_string());
                    }
                    p.clone()
                }
            };
            let resume = want_bool(&m, "resume_vm")?.unwrap_or(false);
            want_bool(&m, "enable_diff_snapshots")?;
            want_bool(&m, "track_dirty_pages")?;
            want_bool(&m, "clock_realtime")?;
            want_enum(&m, "huge_pages", &["Snapshot", "None", "Transparent", "2M"])?;
            let vsock = match m.get("vsock_override") {
                None | Some(Value::Null) => None,
                Some(Value::Object(v)) => {
                    for k in v.keys() {
                        if k != "uds_path" {
                            return Err(dmsg(&format!("unknown field `{k}` in vsock_override")));
                        }
                    }
                    Some(
                        want_str(v, "uds_path")?
                            .ok_or_else(|| dmsg("missing field `uds_path`"))?
                            .to_string(),
                    )
                }
                Some(_) => return Err(dmsg("invalid type for `vsock_override`")),
            };
            match m.get("network_overrides") {
                None | Some(Value::Null) => {}
                Some(Value::Array(_)) => {}
                Some(_) => return Err(dmsg("invalid type for `network_overrides`")),
            }
            Ok((state, mem, resume, vsock))
        })();
        let (state_path, mem_path, resume, vsock_override) = match parsed {
            Ok(p) => p,
            Err(e) => return Response::fault(400, &e),
        };
        let mut st = self.lock();
        if st.started || st.configured || st.paused {
            return Response::fault(
                400,
                "Load snapshot error: Loading a microVM snapshot not allowed after configuring boot-specific resources.",
            );
        }
        drop(st);
        let fail = |why: String| {
            self.exit.store(true, std::sync::atomic::Ordering::SeqCst);
            Response::fault(
                400,
                &format!("Load snapshot error: Failed to restore from snapshot: {why}"),
            )
        };
        let raw = match std::fs::read(&state_path) {
            Ok(b) => b,
            Err(e) => {
                let code = e.raw_os_error().unwrap_or(0);
                let msg = match e.kind() {
                    std::io::ErrorKind::NotFound => "No such file or directory".to_string(),
                    _ => e.to_string(),
                };
                return fail(format!(
                    "Failed to get snapshot state from file: Failed to open snapshot file: {msg} (os error {code})"
                ));
            }
        };
        if raw.len() < 8 {
            return fail("Failed to get snapshot state from file: Failed to load snapshot state from file: IO Error: File too short to contain CRC".into());
        }
        let (body_bytes, crc) = raw.split_at(raw.len() - 8);
        if fake_crc(body_bytes).to_be_bytes() != crc {
            return fail("Failed to get snapshot state from file: Failed to load snapshot state from file: Snapshot CRC64 mismatch (unverified wording)".into());
        }
        let vm: Value = match serde_json::from_slice::<Value>(body_bytes) {
            Ok(v) if v["magic"] == FAKE_STATE_MAGIC => v,
            _ => {
                return fail(
                    "Failed to get snapshot state from file: not a snapshot of this fake".into(),
                )
            }
        };
        let drives: Vec<(String, String, bool, bool)> = vm["drives"]
            .as_array()
            .map(|a| {
                a.iter()
                    .map(|d| {
                        (
                            d["drive_id"].as_str().unwrap_or("").to_string(),
                            d["path_on_host"].as_str().unwrap_or("").to_string(),
                            d["is_root_device"].as_bool().unwrap_or(false),
                            d["is_read_only"].as_bool().unwrap_or(false),
                        )
                    })
                    .collect()
            })
            .unwrap_or_default();
        // The device backing files must exist where the snapshot says they do.
        for (id, path, _, _) in &drives {
            if std::fs::File::open(path).is_err() {
                return fail(format!(
                    "Failed to build microVM from snapshot: cannot open the backing file of drive {id}: {path}: No such file or directory (os error 2)"
                ));
            }
        }
        if std::fs::File::open(&mem_path).is_err() {
            return fail(format!("Failed to open the memory file {mem_path}: No such file or directory (os error 2) (unverified wording)"));
        }
        let recorded_uds = vm["vsock"]["uds_path"].as_str().unwrap_or("").to_string();
        let vsock_uds = vsock_override.unwrap_or(recorded_uds);
        let hook = self
            .on_load
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .take();
        if let Some(mut h) = hook {
            if let Err(e) = h(FcLoad {
                mem: mem_path,
                vsock_uds: vsock_uds.clone(),
                drives: drives.clone(),
                resume,
            }) {
                return fail(format!("Failed to build microVM from snapshot: {e}"));
            }
        }
        st = self.lock();
        st.drives = vm["drives"].as_array().cloned().unwrap_or_default();
        st.nics = vm["nics"].as_array().cloned().unwrap_or_default();
        st.vsock = Some((3, vsock_uds));
        st.machine.0 = vm["machine"]["vcpu_count"].as_u64().unwrap_or(1);
        st.machine.1 = vm["machine"]["mem_size_mib"].as_u64().unwrap_or(128);
        st.started = true;
        st.paused = !resume;
        // As documented for a restored VM: no boot source.
        st.boot = None;
        Response::no_content()
    }

    fn action(&self, body: &[u8]) -> Response {
        let m = match parse_obj(body, &["action_type"], &["action_type"]) {
            Ok(m) => m,
            Err(e) => return Response::fault(400, &e),
        };
        let kind = match want_enum(
            &m,
            "action_type",
            &["FlushMetrics", "InstanceStart", "SendCtrlAltDel"],
        ) {
            Ok(Some(k)) => k.to_string(),
            Ok(None) => return Response::fault(400, &dmsg("missing field `action_type`")),
            Err(e) => return Response::fault(400, &e),
        };
        let mut st = self.lock();
        match (kind.as_str(), st.started) {
            ("InstanceStart", true) => Response::fault(400, NOT_AFTER),
            ("InstanceStart", false) => {
                let Some((kernel, _, args)) = st.boot.clone() else {
                    return Response::fault(
                        400,
                        "Start microvm error: Cannot start microvm without kernel configuration.",
                    );
                };
                if !self.opts.kvm {
                    return Response::fault(
                        400,
                        "Start microvm error: Kvm error: Error creating KVM object: No such file or directory (os error 2) Make sure the user launching the firecracker process is \\\nconfigured on the /dev/kvm file's ACL.",
                    );
                }
                let snap = FcSnapshot {
                    kernel,
                    boot_args: args,
                    vcpus: st.machine.0,
                    mem_mib: st.machine.1,
                    drives: st
                        .drives
                        .iter()
                        .map(|d| {
                            (
                                d["drive_id"].as_str().unwrap_or("").to_string(),
                                d["path_on_host"].as_str().unwrap_or("").to_string(),
                                d["is_root_device"].as_bool().unwrap_or(false),
                                d["is_read_only"].as_bool().unwrap_or(false),
                            )
                        })
                        .collect(),
                    nics: st
                        .nics
                        .iter()
                        .filter_map(|n| n["iface_id"].as_str().map(str::to_owned))
                        .collect(),
                    vsock: st.vsock.clone(),
                };
                let listener = st.vsock_listener.take();
                let hook = self
                    .on_start
                    .lock()
                    .unwrap_or_else(|p| p.into_inner())
                    .take();
                if let Some(mut h) = hook {
                    if let Err(e) = h(snap, listener) {
                        return Response::fault(400, &format!("Start microvm error: {e}"));
                    }
                }
                st.started = true;
                Response::no_content()
            }
            (_, false) => Response::fault(400, NOT_BEFORE),
            ("SendCtrlAltDel" | "FlushMetrics", true) => Response::no_content(),
            _ => Response::fault(400, "unreachable"),
        }
    }
}

impl State {
    fn put_boot(&mut self, body: &[u8]) -> Result<(), String> {
        let m = parse_obj(
            body,
            &["kernel_image_path"],
            &["kernel_image_path", "initrd_path", "boot_args"],
        )?;
        let kernel = want_str(&m, "kernel_image_path")?.unwrap_or("").to_string();
        let initrd = want_str(&m, "initrd_path")?.map(str::to_owned);
        let args = want_str(&m, "boot_args")?.map(str::to_owned);
        if std::fs::File::open(&kernel).is_err() {
            return Err("Boot source error: The kernel file cannot be opened: No such file or directory (os error 2)".into());
        }
        if let Some(i) = &initrd {
            if std::fs::File::open(i).is_err() {
                return Err("Boot source error: Cannot open the initrd file".into());
            }
        }
        self.boot = Some((kernel, initrd, args));
        Ok(())
    }

    fn put_machine(&mut self, body: &[u8], patch: bool) -> Result<(), String> {
        const F: &[&str] = &[
            "vcpu_count",
            "mem_size_mib",
            "smt",
            "cpu_template",
            "track_dirty_pages",
            "huge_pages",
        ];
        let m = parse_obj(
            body,
            if patch {
                &[]
            } else {
                &["vcpu_count", "mem_size_mib"]
            },
            F,
        )?;
        let (mut v, mut mem, mut smt, mut dirty, mut huge) = self.machine.clone();
        if patch {
            // PATCH keeps what is not named.
        } else {
            smt = false;
            dirty = false;
            huge = "None".into();
        }
        if let Some(x) = want_uint(&m, "vcpu_count", 255)? {
            v = x;
        }
        if let Some(x) = want_uint(&m, "mem_size_mib", u64::from(u32::MAX))? {
            mem = x;
        }
        if let Some(x) = want_bool(&m, "smt")? {
            smt = x;
        }
        if let Some(x) = want_bool(&m, "track_dirty_pages")? {
            dirty = x;
        }
        if let Some(x) = want_enum(&m, "huge_pages", &["None", "2M"])? {
            huge = x.to_string();
        }
        want_enum(
            &m,
            "cpu_template",
            &["C3", "T2", "T2S", "T2CL", "T2A", "V1N1", "None"],
        )?;
        if v == 0 || v > 32 || (smt && v != 1 && v % 2 != 0) {
            return Err("Machine config error: The number of vCPUs must be greater than 0, less than 32 and must be 1 or an even number if SMT is enabled.".into());
        }
        if mem == 0 || (huge == "2M" && mem % 2 != 0) {
            return Err("Machine config error: The memory size (MiB) is either 0, or not a multiple of the configured page size.".into());
        }
        self.machine = (v, mem, smt, dirty, huge);
        Ok(())
    }

    fn put_drive(&mut self, path_id: &str, body: &[u8]) -> Result<(), String> {
        const F: &[&str] = &[
            "drive_id",
            "partuuid",
            "is_root_device",
            "cache_type",
            "is_read_only",
            "discard",
            "path_on_host",
            "rate_limiter",
            "io_engine",
            "blk_size",
            "topology",
            "socket",
        ];
        let m = parse_obj(body, &["drive_id", "is_root_device"], F)?;
        let id = want_str(&m, "drive_id")?.unwrap_or("").to_string();
        if id != path_id {
            return Err("The id from the path does not match the id from the body!".into());
        }
        let root = want_bool(&m, "is_root_device")?.unwrap_or(false);
        want_enum(&m, "cache_type", &["Unsafe", "Writeback"])?;
        want_enum(&m, "io_engine", &["Sync", "Async"])?;
        let ro = want_bool(&m, "is_read_only")?.unwrap_or(false);
        let path = want_str(&m, "path_on_host")?.map(str::to_owned);
        let Some(path) = path else {
            return Err("Drive config error: Unable to create the virtio block device: Invalid block config.".into());
        };
        if std::fs::File::open(&path).is_err() {
            return Err(format!(
                "Drive config error: Unable to create the virtio block device: Virtio backend error: Error manipulating the backing file: No such file or directory (os error 2) {path}"
            ));
        }
        if root
            && self
                .drives
                .iter()
                .any(|d| d["is_root_device"] == true && d["drive_id"] != id)
        {
            return Err("Drive config error: A root block device already exists!".into());
        }
        let entry = json!({
            "drive_id": id, "partuuid": m.get("partuuid"), "is_root_device": root,
            "cache_type": m.get("cache_type").cloned().unwrap_or(json!("Unsafe")),
            "is_read_only": ro, "discard": false, "path_on_host": path, "rate_limiter": null,
            "io_engine": m.get("io_engine").cloned().unwrap_or(json!("Sync")), "blk_size": 512, "socket": null,
        });
        match self.drives.iter().position(|d| d["drive_id"] == id) {
            Some(i) => self.drives[i] = entry,
            None => self.drives.push(entry),
        }
        Ok(())
    }

    fn put_nic(&mut self, path_id: &str, body: &[u8]) -> Result<(), String> {
        const F: &[&str] = &[
            "guest_mac",
            "host_dev_name",
            "iface_id",
            "mtu",
            "rx_rate_limiter",
            "tx_rate_limiter",
        ];
        let m = parse_obj(body, &["host_dev_name", "iface_id"], F)?;
        let id = want_str(&m, "iface_id")?.unwrap_or("");
        if id != path_id {
            return Err(format!(
                "The id from the path [{path_id}] does not match the id from the body [{id}]!"
            ));
        }
        if let Some(mac) = want_str(&m, "guest_mac")? {
            if !valid_mac(mac) {
                return Err(dmsg("The provided MAC address is invalid."));
            }
        }
        if let Some(mtu) = want_uint(&m, "mtu", 65535)? {
            if mtu < 68 {
                return Err(dmsg("mtu below 68"));
            }
        }
        let entry = json!({"iface_id": id, "host_dev_name": m.get("host_dev_name"), "guest_mac": m.get("guest_mac")});
        match self.nics.iter().position(|n| n["iface_id"] == id) {
            Some(i) => self.nics[i] = entry,
            None => self.nics.push(entry),
        }
        Ok(())
    }

    fn put_vsock(&mut self, body: &[u8]) -> Result<(), String> {
        let m = parse_obj(
            body,
            &["guest_cid", "uds_path"],
            &["guest_cid", "uds_path", "vsock_id"],
        )?;
        let cid = want_uint(&m, "guest_cid", u64::from(u32::MAX))?.unwrap_or(0);
        let path = want_str(&m, "uds_path")?.unwrap_or("").to_string();
        // The real server binds the socket now; a stale file is "Address in use".
        self.vsock_listener = None;
        match UnixListener::bind(Path::new(&path)) {
            Ok(l) => {
                let _ = l.set_nonblocking(true);
                self.vsock_listener = Some(l);
            }
            Err(e) => {
                let why = match e.kind() {
                    std::io::ErrorKind::AddrInUse => "Address in use (os error 98)".to_string(),
                    std::io::ErrorKind::NotFound => {
                        "No such file or directory (os error 2)".to_string()
                    }
                    _ => e.to_string(),
                };
                return Err(format!(
                    "Vsock config error: Cannot create backend for vsock device: Error binding to the host-side Unix socket: {why}"
                ));
            }
        }
        self.vsock = Some((cid, path));
        Ok(())
    }

    fn put_balloon(&mut self, body: &[u8]) -> Result<(), String> {
        let m = parse_obj(
            body,
            &["amount_mib", "deflate_on_oom"],
            &["amount_mib", "deflate_on_oom", "stats_polling_interval_s"],
        )?;
        self.balloon = Some(Value::Object(m));
        Ok(())
    }

    fn put_logger(&mut self, body: &[u8]) -> Result<(), String> {
        let v: Value = serde_json::from_slice(body).map_err(|e| dmsg(&e.to_string()))?;
        self.logger = Some(v);
        Ok(())
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;

    fn req(method: &str, path: &str, body: &str) -> Request {
        Request {
            method: method.into(),
            path: path.into(),
            body: body.as_bytes().to_vec(),
        }
    }

    fn fake(kvm: bool) -> FakeFirecracker {
        FakeFirecracker::new(FakeFcOptions {
            id: "t".into(),
            kvm,
        })
    }

    fn files() -> (tempfile::TempDir, String, String) {
        let d = tempfile::tempdir().unwrap();
        let k = d.path().join("k");
        let r = d.path().join("r");
        std::fs::write(&k, b"k").unwrap();
        std::fs::write(&r, b"r").unwrap();
        (d, k.display().to_string(), r.display().to_string())
    }

    #[test]
    fn invalid_configurations_are_rejected_like_the_real_server() {
        let f = fake(true);
        for (m, p, b) in [
            ("PUT", "/boot-source", "{}"),
            (
                "PUT",
                "/boot-source",
                r#"{"kernel_image_path":"/nonexistent"}"#,
            ),
            (
                "PUT",
                "/boot-source",
                r#"{"kernel_image_path":"/etc/passwd","bogus":1}"#,
            ),
            (
                "PUT",
                "/machine-config",
                r#"{"vcpu_count":0,"mem_size_mib":128}"#,
            ),
            (
                "PUT",
                "/machine-config",
                r#"{"vcpu_count":33,"mem_size_mib":128}"#,
            ),
            ("PUT", "/machine-config", r#"{"vcpu_count":2}"#),
            (
                "PUT",
                "/machine-config",
                r#"{"vcpu_count":2,"mem_size_mib":0}"#,
            ),
            (
                "PUT",
                "/machine-config",
                r#"{"vcpu_count":3,"mem_size_mib":128,"smt":true}"#,
            ),
            (
                "PUT",
                "/machine-config",
                r#"{"vcpu_count":256,"mem_size_mib":128}"#,
            ),
            (
                "PUT",
                "/machine-config",
                r#"{"vcpu_count":"2","mem_size_mib":128}"#,
            ),
            (
                "PUT",
                "/drives/a",
                r#"{"drive_id":"b","is_root_device":true,"path_on_host":"/etc/passwd"}"#,
            ),
            (
                "PUT",
                "/drives/a",
                r#"{"drive_id":"a","is_root_device":true,"path_on_host":"/nonexistent"}"#,
            ),
            (
                "PUT",
                "/drives/a",
                r#"{"drive_id":"a","is_root_device":true}"#,
            ),
            ("PUT", "/vsock", r#"{"guest_cid":3}"#),
            (
                "PUT",
                "/network-interfaces/eth0",
                r#"{"iface_id":"eth1","host_dev_name":"t"}"#,
            ),
            ("PUT", "/network-interfaces/eth0", r#"{"iface_id":"eth0"}"#),
            (
                "PUT",
                "/network-interfaces/eth0",
                r#"{"iface_id":"eth0","host_dev_name":"t","guest_mac":"zz"}"#,
            ),
            ("PUT", "/actions", r#"{"action_type":"Bogus"}"#),
            ("PUT", "/actions", ""),
            ("DELETE", "/boot-source", ""),
            ("GET", "/nothing", ""),
        ] {
            assert_eq!(f.handle(&req(m, p, b)).status, 400, "{m} {p} {b}");
        }
    }

    #[test]
    fn what_the_real_server_accepts_the_fake_accepts() {
        let f = fake(true);
        let (_d, k, r) = files();
        let sock = _d.path().join("v.sock");
        for (m, p, b) in [
            (
                "PUT",
                "/boot-source".to_string(),
                format!(r#"{{"kernel_image_path":"{k}","boot_args":"x"}}"#),
            ),
            (
                "PUT",
                "/machine-config".to_string(),
                r#"{"vcpu_count":3,"mem_size_mib":128}"#.to_string(),
            ),
            (
                "PUT",
                "/machine-config".to_string(),
                r#"{"vcpu_count":32,"mem_size_mib":128}"#.to_string(),
            ),
            (
                "PUT",
                "/drives/a".to_string(),
                format!(r#"{{"drive_id":"a","is_root_device":true,"path_on_host":"{r}"}}"#),
            ),
            (
                "PUT",
                "/drives/b".to_string(),
                format!(
                    r#"{{"drive_id":"b","is_root_device":false,"path_on_host":"{r}","is_read_only":true}}"#
                ),
            ),
            (
                "PUT",
                "/network-interfaces/eth0".to_string(),
                r#"{"iface_id":"eth0","host_dev_name":"tap0"}"#.to_string(),
            ),
            (
                "PUT",
                "/vsock".to_string(),
                format!(r#"{{"guest_cid":2,"uds_path":"{}"}}"#, sock.display()),
            ),
        ] {
            let resp = f.handle(&req(m, &p, &b));
            assert_eq!(resp.status, 204, "{m} {p} {b}: {}", resp.body);
        }
        // A second root device is refused; replacing the same id is not.
        assert_eq!(
            f.handle(&req(
                "PUT",
                "/drives/c",
                &format!(r#"{{"drive_id":"c","is_root_device":true,"path_on_host":"{r}"}}"#)
            ))
            .status,
            400
        );
        assert_eq!(
            f.handle(&req(
                "PUT",
                "/drives/a",
                &format!(r#"{{"drive_id":"a","is_root_device":true,"path_on_host":"{r}"}}"#)
            ))
            .status,
            204
        );
    }

    #[test]
    fn a_stale_vsock_socket_is_address_in_use() {
        let f = fake(true);
        let d = tempfile::tempdir().unwrap();
        let sock = d.path().join("v.sock");
        std::fs::write(&sock, b"").unwrap();
        let r = f.handle(&req(
            "PUT",
            "/vsock",
            &format!(r#"{{"guest_cid":3,"uds_path":"{}"}}"#, sock.display()),
        ));
        assert_eq!(r.status, 400);
        assert!(r.body.contains("Address in use"));
    }

    #[test]
    fn start_needs_a_kernel_then_kvm_then_works_once() {
        let f = fake(true);
        let start = req("PUT", "/actions", r#"{"action_type":"InstanceStart"}"#);
        assert_eq!(f.handle(&start).status, 400, "no kernel");
        let (_d, k, r) = files();
        assert_eq!(
            f.handle(&req(
                "PUT",
                "/boot-source",
                &format!(r#"{{"kernel_image_path":"{k}"}}"#)
            ))
            .status,
            204
        );
        assert_eq!(f.handle(&req("PUT", "/drives/rootfs", &format!(r#"{{"drive_id":"rootfs","is_root_device":true,"path_on_host":"{r}","is_read_only":true}}"#))).status, 204);
        assert_eq!(
            f.handle(&req(
                "PUT",
                "/actions",
                r#"{"action_type":"SendCtrlAltDel"}"#
            ))
            .status,
            400,
            "not before start"
        );
        assert_eq!(f.handle(&start).status, 204);
        let again = f.handle(&start);
        assert_eq!(again.status, 400, "double start");
        assert!(again.body.contains("not supported after starting"));
        assert_eq!(
            f.handle(&req(
                "PUT",
                "/machine-config",
                r#"{"vcpu_count":1,"mem_size_mib":128}"#
            ))
            .status,
            400,
            "pre-boot only"
        );
        assert_eq!(
            f.handle(&req(
                "PUT",
                "/actions",
                r#"{"action_type":"SendCtrlAltDel"}"#
            ))
            .status,
            204
        );
        let info: Value = serde_json::from_str(&f.handle(&req("GET", "/", "")).body).unwrap();
        assert_eq!(info["state"], "Running");
    }

    #[test]
    fn without_kvm_the_start_fails_with_the_real_message() {
        let f = fake(false);
        let (_d, k, _r) = files();
        f.handle(&req(
            "PUT",
            "/boot-source",
            &format!(r#"{{"kernel_image_path":"{k}"}}"#),
        ));
        let r = f.handle(&req(
            "PUT",
            "/actions",
            r#"{"action_type":"InstanceStart"}"#,
        ));
        assert_eq!(r.status, 400);
        assert!(r.body.contains("Kvm error"));
        let info: Value = serde_json::from_str(&f.handle(&req("GET", "/", "")).body).unwrap();
        assert_eq!(info["state"], "Not started");
    }
}
