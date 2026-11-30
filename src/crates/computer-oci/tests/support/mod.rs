#![allow(dead_code, clippy::unwrap_used, clippy::expect_used, clippy::panic)]
//! Shared fixtures for the container-tier tests: host detection with explicit skips, a cached
//! test rootfs, and helpers to run the probe inside a Computer and read what it found.

use computer_oci::*;
use computer_session::{ComputerId, ComputerSpec, Instance, WorkloadSpec};
use serde_json::Value;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

pub const PROBE: &str = "/usr/libexec/oci-probe";

/// Why this host cannot run container tests, or `None` when it can.
fn unsupported() -> Option<String> {
    let h = HostCaps::detect();
    if h.euid != 0 {
        return Some(format!(
            "not root (euid {}): the rootful container tier needs root",
            h.euid
        ));
    }
    let rt = if std::env::var("COMPUTER_OCI_RUNTIME").as_deref() == Ok("crun") {
        "/usr/bin/crun"
    } else {
        "/usr/bin/runc"
    };
    if !Path::new(rt).exists() {
        return Some(format!("{rt} is not installed"));
    }
    if !h.userns_available {
        return Some("user namespaces are disabled".into());
    }
    if let Err(e) = h.can_enforce_core_limits() {
        return Some(format!("cgroup limits cannot be enforced here: {e}"));
    }
    for b in [
        "/usr/bin/Xvfb",
        "/usr/bin/xkbcomp",
        "/bin/sh",
        "/usr/bin/ldd",
    ] {
        if !Path::new(b).exists() {
            return Some(format!("{b} is not installed"));
        }
    }
    None
}

/// Returns true when the test may run. Otherwise prints why it is skipped; with
/// `COMPUTER_OCI_REQUIRE=1` a skip is a failure, so CI cannot pass by silently not testing.
pub fn can_run(test: &str) -> bool {
    match unsupported() {
        None => true,
        Some(why) => {
            if std::env::var("COMPUTER_OCI_REQUIRE").as_deref() == Ok("1") {
                panic!("{test}: required but unsupported here: {why}");
            }
            eprintln!("SKIPPED {test}: {why}");
            false
        }
    }
}

pub fn skip(test: &str, why: &str) {
    if std::env::var("COMPUTER_OCI_REQUIRE").as_deref() == Ok("1") {
        panic!("{test}: required but unsupported here: {why}");
    }
    eprintln!("SKIPPED {test}: {why}");
}

fn target_dir() -> PathBuf {
    // .../target/<profile>/deps/<test-exe>
    let exe = std::env::current_exe().unwrap();
    exe.parent()
        .unwrap()
        .parent()
        .unwrap()
        .parent()
        .unwrap()
        .to_path_buf()
}

pub fn bin(name: &str) -> PathBuf {
    let p = target_dir().join("debug").join(name);
    if !p.exists() {
        // The gateway's test workload is not built for this package's tests.
        let st = std::process::Command::new(env!("CARGO"))
            .args(["build", "-p", "computer-gateway", "--bin", name])
            .status()
            .unwrap();
        assert!(st.success(), "cannot build {name}");
    }
    p
}

pub fn closure() -> HostClosure {
    closure_with(false)
}

pub fn closure_with(x11_probe: bool) -> HostClosure {
    let mut c = HostClosure::new()
        .binary("/usr/bin/Xvfb", "/usr/bin/Xvfb")
        .binary("/usr/bin/xkbcomp", "/usr/bin/xkbcomp")
        .binary("/bin/sh", "/bin/sh")
        .tree("/usr/share/X11/xkb", "/usr/share/X11/xkb")
        .binary(
            env!("CARGO_BIN_EXE_computer-init"),
            "/usr/libexec/computer-init",
        )
        .binary(env!("CARGO_BIN_EXE_oci-probe"), PROBE);
    // The gateway's X11 test client, when the end-to-end test needs it.
    if x11_probe {
        c = c.binary(bin("computer-probe"), "/usr/libexec/computer-probe");
    }
    c
}

pub fn rootfs_cache() -> PathBuf {
    target_dir().join("oci-test-rootfs")
}

pub struct Rig {
    pub backend: OciBackend,
    pub base: tempfile::TempDir,
}

pub fn config(base: &Path) -> OciConfig {
    let mut cfg = OciConfig::new(base.to_path_buf(), Arc::new(closure()));
    cfg.rootfs_cache = Some(rootfs_cache());
    // Tests read what the probe writes from the host side.
    cfg.scratch = ScratchKind::HostDir;
    runtime_from_env(&mut cfg);
    cfg
}

/// `COMPUTER_OCI_RUNTIME=crun` runs the whole suite on crun instead of runc.
pub fn runtime_from_env(cfg: &mut OciConfig) {
    cfg.runtime = runtime_config();
}

pub fn runtime_config() -> RuntimeConfig {
    if std::env::var("COMPUTER_OCI_RUNTIME").as_deref() == Ok("crun") {
        RuntimeConfig::crun()
    } else {
        RuntimeConfig::runc()
    }
}

pub fn config_with_x11_probe(base: &Path) -> OciConfig {
    let mut cfg = OciConfig::new(base.to_path_buf(), Arc::new(closure_with(true)));
    cfg.rootfs_cache = Some(rootfs_cache());
    cfg.scratch = ScratchKind::HostDir;
    runtime_from_env(&mut cfg);
    cfg
}

pub fn rig_with(tweak: impl FnOnce(&mut OciConfig)) -> Rig {
    let base = tempfile::Builder::new()
        .prefix("tc")
        .tempdir_in("/tmp")
        .unwrap();
    let mut cfg = config(&base.path().join("s"));
    tweak(&mut cfg);
    let backend = OciBackend::new(cfg).unwrap();
    Rig { backend, base }
}

pub fn rig() -> Rig {
    rig_with(|_| {})
}

pub fn spec() -> ComputerSpec {
    ComputerSpec {
        width: 640,
        height: 480,
        ..ComputerSpec::default()
    }
}

pub fn new_id() -> ComputerId {
    ComputerId::random().unwrap()
}

pub fn create(r: &Rig) -> OciInstance {
    r.backend
        .create_with(&new_id(), &spec(), &CreateOptions::default())
        .unwrap()
}

pub fn wait_for(what: &str, mut f: impl FnMut() -> bool) {
    let end = Instant::now() + Duration::from_secs(20);
    while Instant::now() < end {
        if f() {
            return;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    panic!("timed out waiting for {what}");
}

/// Runs `oci-probe <args>` in the Computer and returns what it wrote, once its workload has ended.
pub fn probe(inst: &mut OciInstance, args: &[&str]) -> Value {
    let cmd = args[0];
    let out = inst.dir().join("home").join(format!("probe-{cmd}.json"));
    let _ = std::fs::remove_file(&out);
    let id = inst.exec(&WorkloadSpec::new(PROBE, args)).unwrap();
    wait_for(&format!("probe {cmd} to finish"), || {
        inst.workloads().iter().any(|w| w.id == id && !w.running)
    });
    let text = std::fs::read_to_string(&out).unwrap_or_else(|e| {
        panic!(
            "probe {cmd} left no result ({e}); workloads: {:?}",
            inst.workloads()
        )
    });
    serde_json::from_str(&text).unwrap()
}

/// Starts the probe without waiting; returns the workload id.
pub fn probe_bg(inst: &mut OciInstance, args: &[&str]) -> computer_session::WorkloadId {
    let cmd = args[0];
    let _ = std::fs::remove_file(inst.dir().join("home").join(format!("probe-{cmd}.json")));
    inst.exec(&WorkloadSpec::new(PROBE, args)).unwrap()
}

pub fn read_json(p: &Path) -> Option<Value> {
    serde_json::from_str(&std::fs::read_to_string(p).ok()?).ok()
}

/// Everything that must be gone after a Computer is destroyed.
pub struct Leaks {
    pub container: String,
    pub dir: PathBuf,
    pub cgroup: CgroupView,
    pub veth: Option<String>,
}

pub fn leaks_of(inst: &OciInstance) -> Leaks {
    let rep = inst.report();
    Leaks {
        container: rep.container.clone(),
        dir: rep.dir.clone(),
        cgroup: inst.cgroup().clone(),
        veth: rep.veth.clone(),
    }
}

pub fn assert_no_leaks(r: &Rig, l: &Leaks) {
    let known = r.backend.runtime().list().unwrap();
    assert!(
        !known.contains(&l.container),
        "container still known to the runtime: {known:?}"
    );
    assert!(
        !l.dir.exists(),
        "session directory still exists: {}",
        l.dir.display()
    );
    assert!(
        mounts_under(&r.base.path().canonicalize().unwrap()).is_empty(),
        "mounts leaked: {:?}",
        mounts_under(&r.base.path().canonicalize().unwrap())
    );
    assert!(
        l.cgroup.leftovers().is_empty(),
        "cgroup leaked: {:?}",
        l.cgroup.leftovers()
    );
    assert!(
        l.cgroup.procs().is_empty(),
        "processes leaked: {:?}",
        l.cgroup.procs()
    );
    if let Some(v) = &l.veth {
        let mut nl = Netlink::open().unwrap();
        assert!(nl.index_of(v).unwrap().is_none(), "veth {v} leaked");
    }
}

pub fn hex_ids() -> usize {
    0
}

// ---- network fixtures ---------------------------------------------------------------------------

use std::io::{Read, Write};
use std::net::{Ipv4Addr, SocketAddr, TcpListener, UdpSocket};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;
use std::thread::JoinHandle;

/// Tests that use the shared 198.51.100.0/24 "far" network run one at a time.
static FAR_LOCK: Mutex<()> = Mutex::new(());

/// A TCP server on the host's loopback or on all addresses that greets with `HOST-<port>`.
pub struct HostServer {
    pub port: u16,
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl HostServer {
    pub fn start(bind: &str) -> HostServer {
        let l = TcpListener::bind(format!("{bind}:0")).unwrap();
        l.set_nonblocking(true).unwrap();
        let port = l.local_addr().unwrap().port();
        let stop = Arc::new(AtomicBool::new(false));
        let s2 = stop.clone();
        let thread = std::thread::spawn(move || {
            while !s2.load(Ordering::Relaxed) {
                match l.accept() {
                    Ok((mut c, _)) => {
                        let _ = c.write_all(format!("HOST-{port}\n").as_bytes());
                    }
                    Err(_) => std::thread::sleep(Duration::from_millis(5)),
                }
            }
        });
        HostServer {
            port,
            stop,
            thread: Some(thread),
        }
    }
}

impl Drop for HostServer {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

/// The source address the host would use to reach the outside, when it has a route at all.
pub fn host_outside_ip() -> Option<Ipv4Addr> {
    let s = UdpSocket::bind("0.0.0.0:0").ok()?;
    s.connect("192.0.2.1:9").ok()?;
    match s.local_addr().ok()? {
        SocketAddr::V4(a) if !a.ip().is_loopback() => Some(*a.ip()),
        _ => None,
    }
}

/// A second network namespace holding `198.51.100.7`, joined to the host by a routed veth, with TCP
/// servers on the given ports that greet with `FAR-<port> peer=<address they see>`. It stands in for
/// "the internet" in allow-list tests, using real kernel routing, forwarding and NAT.
pub struct FarNet {
    _guard: std::sync::MutexGuard<'static, ()>,
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
    holder: std::process::Child,
    pub far_ip: Ipv4Addr,
    pub host_side_ip: Ipv4Addr,
}

const FAR_VETH: &str = "tcfarh0";

impl FarNet {
    pub fn start(ports: &[u16]) -> FarNet {
        use rustix::fd::AsFd;
        let guard = FAR_LOCK.lock().unwrap_or_else(|p| p.into_inner());
        // A leftover from a crashed earlier run would make creation fail.
        if let Ok(mut nl) = Netlink::open() {
            let _ = nl.del_link(FAR_VETH);
        }
        let holder = std::process::Command::new("unshare")
            .args(["-n", "sleep", "600"])
            .spawn()
            .unwrap();
        let mine = std::fs::read_link("/proc/self/ns/net").unwrap();
        let ns_path = format!("/proc/{}/ns/net", holder.id());
        wait_for("the far network namespace", || {
            std::fs::read_link(&ns_path).is_ok_and(|l| l != mine)
        });
        let ns = std::fs::File::open(&ns_path).unwrap();
        let far_ip = Ipv4Addr::new(198, 51, 100, 7);
        let host_side_ip = Ipv4Addr::new(198, 51, 100, 1);
        let mut nl = Netlink::open().unwrap();
        nl.add_veth(FAR_VETH, "far0", ns.as_fd()).unwrap();
        let idx = nl.index_of(FAR_VETH).unwrap().unwrap();
        nl.add_addr(idx, host_side_ip, 24).unwrap();
        nl.set_up(idx).unwrap();
        std::fs::write(
            format!("/proc/sys/net/ipv4/conf/{FAR_VETH}/forwarding"),
            b"1",
        )
        .unwrap();
        let stop = Arc::new(AtomicBool::new(false));
        let s2 = stop.clone();
        let ports = ports.to_vec();
        let (tx, rx) = std::sync::mpsc::channel();
        let thread = std::thread::spawn(move || {
            rustix::thread::move_into_link_name_space(
                ns.as_fd(),
                Some(rustix::thread::LinkNameSpaceType::Network),
            )
            .unwrap();
            let mut nl = Netlink::open().unwrap();
            let lo = nl.index_of("lo").unwrap().unwrap();
            nl.set_up(lo).unwrap();
            let f = nl.index_of("far0").unwrap().unwrap();
            nl.add_addr(f, far_ip, 24).unwrap();
            nl.set_up(f).unwrap();
            nl.add_default_route(host_side_ip, f).unwrap();
            let listeners: Vec<(u16, TcpListener)> = ports
                .iter()
                .map(|p| {
                    let l = TcpListener::bind(("0.0.0.0", *p)).unwrap();
                    l.set_nonblocking(true).unwrap();
                    (*p, l)
                })
                .collect();
            tx.send(()).unwrap();
            while !s2.load(Ordering::Relaxed) {
                let mut idle = true;
                for (p, l) in &listeners {
                    if let Ok((mut c, peer)) = l.accept() {
                        idle = false;
                        let _ = c.write_all(format!("FAR-{p} peer={}\n", peer.ip()).as_bytes());
                    }
                }
                if idle {
                    std::thread::sleep(Duration::from_millis(5));
                }
            }
        });
        rx.recv_timeout(Duration::from_secs(10))
            .expect("the far network did not come up");
        FarNet {
            _guard: guard,
            stop,
            thread: Some(thread),
            holder,
            far_ip,
            host_side_ip,
        }
    }
}

impl Drop for FarNet {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
        if let Ok(mut nl) = Netlink::open() {
            let _ = nl.del_link(FAR_VETH);
        }
        let _ = self.holder.kill();
        let _ = self.holder.wait();
    }
}

/// Names of nftables tables this crate would have created.
pub fn our_tables() -> Vec<String> {
    let out = std::process::Command::new("nft")
        .args(["list", "tables"])
        .output()
        .unwrap();
    String::from_utf8_lossy(&out.stdout)
        .lines()
        .filter_map(|l| l.split_whitespace().last())
        .filter(|t| t.starts_with("tcc_"))
        .map(str::to_string)
        .collect()
}

pub fn our_links() -> Vec<String> {
    Netlink::open()
        .unwrap()
        .link_names()
        .unwrap()
        .into_iter()
        .map(|(_, n)| n)
        .filter(|n| n.starts_with("tcv"))
        .collect()
}

pub fn read_to_string_lossy(mut r: impl Read) -> String {
    let mut b = Vec::new();
    let _ = r.read_to_end(&mut b);
    String::from_utf8_lossy(&b).into_owned()
}
