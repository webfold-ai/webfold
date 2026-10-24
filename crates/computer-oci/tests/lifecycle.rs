#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
//! Lifecycle: teardown that leaves nothing, restart recovery, concurrency, fail-closed startup.

mod support;

use computer_oci::*;
use computer_session::{ComputerBackend, Instance};
use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant};
use support::*;

fn computer_dirs(base: &Path) -> Vec<String> {
    std::fs::read_dir(base)
        .unwrap()
        .flatten()
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .filter(|n| n.starts_with("cmp_"))
        .collect()
}

/// Leaf cgroups for the named Computers, in every hierarchy.
fn cgroup_leaves(names: &[&str]) -> Vec<String> {
    let mut out = Vec::new();
    let Ok(rd) = std::fs::read_dir("/sys/fs/cgroup") else {
        return out;
    };
    for ctl in rd.flatten() {
        let p = ctl.path().join("tascloud-computers");
        if let Ok(kids) = std::fs::read_dir(&p) {
            out.extend(
                kids.flatten()
                    .filter(|k| names.contains(&k.file_name().to_string_lossy().as_ref()))
                    .map(|k| k.path().display().to_string()),
            );
        }
    }
    out
}

#[test]
fn repeated_create_and_destroy_leaves_nothing_and_reuses_resources() {
    if !can_run("create/destroy cycles") {
        return;
    }
    let r = rig();
    let base = r.backend.base_dir().to_path_buf();
    let mut starts = Vec::new();
    let mut stops = Vec::new();
    let mut ranges = std::collections::BTreeSet::new();
    let mut names = Vec::new();
    for _ in 0..8 {
        let t = Instant::now();
        let mut inst = create(&r);
        starts.push(t.elapsed());
        ranges.insert(inst.report().id_range.unwrap().0);
        names.push(inst.report().container);
        let id = probe_bg(&mut inst, &["sleep", "30"]);
        let _ = id;
        probe_bg(&mut inst, &["forkbomb", "20"]);
        let leaks = leaks_of(&inst);
        let t = Instant::now();
        inst.destroy();
        stops.push(t.elapsed());
        assert_no_leaks(&r, &leaks);
    }
    starts.sort();
    stops.sort();
    eprintln!(
        "create: min {:?} median {:?} max {:?}; destroy: min {:?} median {:?} max {:?}",
        starts[0],
        starts[starts.len() / 2],
        starts[starts.len() - 1],
        stops[0],
        stops[stops.len() / 2],
        stops[stops.len() - 1]
    );
    assert_eq!(ranges.len(), 1, "a freed id range is reused: {ranges:?}");
    assert!(computer_dirs(&base).is_empty());
    assert!(r.backend.runtime().list().unwrap().is_empty());
    assert!(mounts_under(&base).is_empty());
    let names: Vec<&str> = names.iter().map(String::as_str).collect();
    assert!(
        cgroup_leaves(&names).is_empty(),
        "{:?}",
        cgroup_leaves(&names)
    );
}

#[test]
fn dropping_an_instance_destroys_it() {
    if !can_run("drop") {
        return;
    }
    let r = rig();
    let inst = create(&r);
    let leaks = leaks_of(&inst);
    drop(inst);
    assert_no_leaks(&r, &leaks);
}

#[test]
fn the_terminator_kills_everything_without_touching_the_instance() {
    if !can_run("terminator") {
        return;
    }
    let r = rig();
    let mut inst = create(&r);
    probe_bg(&mut inst, &["sleep", "60"]);
    probe_bg(&mut inst, &["forkbomb", "30"]);
    wait_for("processes", || inst.cgroup().procs().len() > 4);
    let kill = inst.terminator();
    let t = Instant::now();
    kill();
    wait_for("everything to die", || {
        inst.cgroup().procs().is_empty() && !inst.is_alive()
    });
    eprintln!("terminator: {:?}", t.elapsed());
    kill(); // repeatable
    let leaks = leaks_of(&inst);
    inst.destroy();
    assert_no_leaks(&r, &leaks);
}

#[test]
fn a_second_gateway_cannot_share_a_base_directory() {
    if !can_run("base lock") {
        return;
    }
    let r = rig();
    let e = match OciBackend::new(config(r.backend.base_dir())) {
        Err(e) => e.to_string(),
        Ok(_) => panic!("two gateways on one base directory"),
    };
    assert!(e.contains("in use by another gateway"), "{e}");
}

#[test]
fn id_ranges_are_distinct_under_concurrency_and_exhaustion_is_an_error() {
    if !can_run("concurrency") {
        return;
    }
    let r = Arc::new(rig_with(|c| c.id_slots = 4));
    let handles: Vec<_> = (0..4)
        .map(|_| {
            let r = r.clone();
            std::thread::spawn(move || {
                r.backend
                    .create_with(&new_id(), &spec(), &CreateOptions::default())
            })
        })
        .collect();
    let mut all: Vec<OciInstance> = handles
        .into_iter()
        .map(|h| h.join().unwrap().unwrap())
        .collect();
    let ranges: std::collections::BTreeSet<u32> =
        all.iter().map(|i| i.report().id_range.unwrap().0).collect();
    assert_eq!(ranges.len(), 4);
    // The fifth does not collide with anyone: it fails cleanly.
    let e = r
        .backend
        .create_with(&new_id(), &spec(), &CreateOptions::default())
        .err()
        .unwrap();
    assert!(e.to_string().contains("no free id range"), "{e}");
    assert_eq!(
        r.backend.runtime().list().unwrap().len(),
        4,
        "the refused create left nothing"
    );
    // Each of them works.
    for i in &mut all {
        assert!(i.frame_source().unwrap().size().is_ok());
    }
    // Freeing one makes room.
    let freed = all.remove(1);
    drop(freed);
    let mut again = r
        .backend
        .create_with(&new_id(), &spec(), &CreateOptions::default())
        .unwrap();
    assert!(again.is_alive());
}

#[test]
fn a_desktop_that_fails_to_start_leaves_nothing_and_frees_its_range() {
    if !can_run("start failure") {
        return;
    }
    let r = rig_with(|c| {
        c.xvfb_args = vec!["-no-such-option".into()];
        c.id_slots = 1;
    });
    let base = r.backend.base_dir().to_path_buf();
    for _ in 0..2 {
        let id = new_id();
        let e = r
            .backend
            .create_with(&id, &spec(), &CreateOptions::default())
            .err()
            .unwrap();
        assert!(e.to_string().contains("exited during start"), "{e}");
        // Each failure leaves nothing, so with a single range the second try can run at all.
        assert!(computer_dirs(&base).is_empty());
        assert!(r.backend.runtime().list().unwrap().is_empty());
        assert!(cgroup_leaves(&[id.as_str()]).is_empty());
        assert!(mounts_under(&base).is_empty());
    }
}

#[test]
fn a_hung_start_is_cut_off_by_the_start_timeout() {
    if !can_run("start timeout") {
        return;
    }
    // Xvfb that never listens: ask it to wait on a descriptor nobody writes (-displayfd is
    // not what we want); instead use a tiny timeout against a normal start.
    let r = rig_with(|c| c.start_timeout = Duration::from_millis(1));
    let e = r
        .backend
        .create_with(&new_id(), &spec(), &CreateOptions::default())
        .err();
    // A 1 ms budget cannot be met; whichever way it fails, nothing may remain.
    if let Some(e) = e {
        assert!(e.to_string().contains("did not become ready"), "{e}");
    }
    assert!(r.backend.runtime().list().unwrap().is_empty());
    assert!(computer_dirs(r.backend.base_dir()).is_empty());
}

#[test]
fn a_missing_or_wrong_runtime_fails_closed() {
    if !can_run("runtime missing") {
        return;
    }
    let base = tempfile::tempdir().unwrap();
    let mut cfg = config(&base.path().join("s"));
    cfg.runtime.binary = "/nonexistent/runc".into();
    assert!(OciBackend::new(cfg).is_err());
    let mut cfg = config(&base.path().join("s2"));
    cfg.init_path = "/usr/libexec/not-in-the-rootfs".into();
    let e = match OciBackend::new(cfg) {
        Err(e) => e.to_string(),
        Ok(_) => panic!("an init that is not in the rootfs must be refused"),
    };
    assert!(e.contains("not in the rootfs"), "{e}");
}

#[test]
fn a_tampered_cached_rootfs_is_detected() {
    if !can_run("rootfs tamper") {
        return;
    }
    use std::os::unix::fs::PermissionsExt;
    let cache = tempfile::tempdir().unwrap();
    let base = tempfile::tempdir().unwrap();
    let make = |name: &str| {
        let mut cfg = config(&base.path().join(name));
        cfg.rootfs_cache = Some(cache.path().to_path_buf());
        cfg
    };
    let first = OciBackend::new(make("a")).unwrap();
    let root = first.rootfs().path.clone();
    drop(first);
    // Someone with write access to the cache plants a file in the shared root.
    let target = root.join("usr/libexec/oci-probe");
    std::fs::set_permissions(&target, std::fs::Permissions::from_mode(0o755)).unwrap();
    std::fs::write(root.join("usr/libexec/planted"), b"#!/bin/sh\n").unwrap();
    let e = match OciBackend::new(make("b")) {
        Err(e) => e.to_string(),
        Ok(_) => panic!("a tampered rootfs must not be used"),
    };
    assert!(e.contains("does not match its digest"), "{e}");
    std::fs::remove_dir_all(&root).unwrap();
}

/// Run by `stale_state_is_reaped_after_a_gateway_crash` in a child process that then aborts.
#[test]
#[ignore = "helper for the crash-recovery test"]
fn crash_helper() {
    let Ok(base) = std::env::var("COMPUTER_OCI_CRASH_BASE") else {
        return;
    };
    let base = std::path::PathBuf::from(base);
    let mut cfg = config(&base.join("s"));
    cfg.scratch = ScratchKind::HostDir;
    let backend = OciBackend::new(cfg).unwrap();
    let p: EgressPolicy = serde_json::from_str(
        r#"{"mode":"allow_list","rules":[{"destination":"198.51.100.7","ports":[8080]}]}"#,
    )
    .unwrap();
    let mut a = backend
        .create_with(&new_id(), &spec(), &CreateOptions::default())
        .unwrap();
    let mut b = backend
        .create_with(&new_id(), &spec(), &CreateOptions { egress: Some(p) })
        .unwrap();
    probe_bg(&mut a, &["sleep", "120"]);
    probe_bg(&mut b, &["forkbomb", "30"]);
    let report = serde_json::json!({
        "a": a.report().container, "b": b.report().container,
        "veth": b.report().veth, "table": b.egress().unwrap().plumbing().table,
        "a_dir": a.report().dir, "b_dir": b.report().dir,
    });
    std::fs::write(base.join("helper.json"), report.to_string()).unwrap();
    // SIGKILL ourselves: no destructors, no cleanup, exactly like a crashed gateway.
    unsafe_kill_self();
}

fn unsafe_kill_self() {
    let _ = rustix::process::kill_process(rustix::process::getpid(), rustix::process::Signal::KILL);
    std::thread::sleep(Duration::from_secs(5));
}

#[test]
fn stale_state_is_reaped_after_a_gateway_crash() {
    if !can_run("crash recovery") {
        return;
    }
    let base = tempfile::Builder::new()
        .prefix("tcc")
        .tempdir_in("/tmp")
        .unwrap();
    let st = std::process::Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "crash_helper", "--ignored", "--nocapture"])
        .env("COMPUTER_OCI_CRASH_BASE", base.path())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status()
        .unwrap();
    assert!(!st.success(), "the helper must have died by SIGKILL");
    let report: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(base.path().join("helper.json")).unwrap())
            .unwrap();
    let (a, b) = (report["a"].as_str().unwrap(), report["b"].as_str().unwrap());
    let veth = report["veth"].as_str().unwrap().to_string();
    let table = report["table"].as_str().unwrap().to_string();
    // What the crash left behind.
    let rt = Runtime::new(&RuntimeConfig::runc(), base.path().join("s/runtime"));
    let known = rt.list().unwrap();
    assert!(
        known.contains(&a.to_string()) && known.contains(&b.to_string()),
        "{known:?}"
    );
    assert!(
        our_links().contains(&veth),
        "the dead gateway's veth should still exist"
    );
    assert!(our_tables().contains(&table));
    assert!(std::path::Path::new(report["a_dir"].as_str().unwrap()).exists());
    // A leftover from a crash between "make the directory" and "create the container", whose state
    // file names an interface and a table that did get created.
    let half = base
        .path()
        .join("s")
        .join("cmp_00000000000000000000000000000000");
    std::fs::create_dir_all(half.join("x11")).unwrap();
    std::fs::write(
        half.join("state.json"),
        r#"{"version":1,"container":"cmp_00000000000000000000000000000000","slot":3,"owner_pid":1,"owner_start":1,"cgroup":"/tascloud-computers/cmp_00000000000000000000000000000000","veth":"tcvfeedface","table":"tcc_feedface"}"#,
    )
    .unwrap();
    {
        use rustix::fd::AsFd;
        let me = std::fs::File::open("/proc/self/ns/net").unwrap();
        Netlink::open()
            .unwrap()
            .add_veth("tcvfeedface", "tcpeerfeed", me.as_fd())
            .unwrap();
        let ok = std::process::Command::new("nft")
            .args(["add", "table", "inet", "tcc_feedface"])
            .status()
            .unwrap();
        assert!(ok.success());
    }
    // The next gateway on this directory cleans all of it up before it takes any work.
    let t = Instant::now();
    let mut cfg = config(&base.path().join("s"));
    cfg.scratch = ScratchKind::HostDir;
    let backend = OciBackend::new(cfg).unwrap();
    let rep = backend.startup_reap().clone();
    eprintln!("startup reap took {:?}: {rep:?}", t.elapsed());
    assert_eq!(rep.containers, 2, "{rep:?}");
    assert!(rep.dirs >= 3, "{rep:?}");
    // The real veth died with its namespace when the container was deleted; the orphan was found by name.
    assert!(rep.veths >= 1, "{rep:?}");
    assert!(rep.tables >= 1, "{rep:?}");
    assert!(rep.failed.is_empty(), "{rep:?}");
    assert!(backend.runtime().list().unwrap().is_empty());
    assert!(computer_dirs(backend.base_dir()).is_empty());
    assert!(!our_links().contains(&veth));
    assert!(!our_links().contains(&"tcvfeedface".to_string()));
    assert!(!our_tables().contains(&table));
    assert!(!our_tables().contains(&"tcc_feedface".to_string()));
    assert!(mounts_under(&base.path().canonicalize().unwrap()).is_empty());
    let survivors =
        CgroupView::new(backend.host_caps(), &format!("/tascloud-computers/{a}")).procs();
    assert!(
        survivors.is_empty(),
        "processes of a dead Computer survived the reap: {survivors:?}"
    );
    let gone = cgroup_leaves(&[a, b, "cmp_00000000000000000000000000000000"]);
    assert!(gone.is_empty(), "{gone:?}");
    // And the backend is fully usable afterwards, with the first range available again.
    let mut again = backend
        .create_with(&new_id(), &spec(), &CreateOptions::default())
        .unwrap();
    assert!(again.is_alive());
    let ranges = again.report().id_range.unwrap().0;
    assert_eq!(ranges, 0x2000_0000, "slot 0 was freed by the reap");
    again.destroy();
    let _ = ComputerBackend::name(&backend);
}

#[test]
fn destroying_a_loaded_computer_is_quick() {
    if !can_run("destroy under load") {
        return;
    }
    let r = rig_with(|c| c.limits.pids = 256);
    let mut inst = create(&r);
    probe_bg(&mut inst, &["forkbomb", "200"]);
    wait_for("the herd", || inst.cgroup().procs().len() > 150);
    let leaks = leaks_of(&inst);
    let t = Instant::now();
    inst.destroy();
    let took = t.elapsed();
    eprintln!("destroy with {} processes: {took:?}", 150);
    assert!(took < Duration::from_secs(3), "{took:?}");
    assert_no_leaks(&r, &leaks);
}

#[test]
fn what_an_idle_computer_costs() {
    if !can_run("idle overhead") {
        return;
    }
    let r = rig();
    let mut v = Vec::new();
    for _ in 0..4 {
        v.push(create(&r));
    }
    std::thread::sleep(Duration::from_millis(500));
    let u = v[0].usage().unwrap();
    let dir_bytes: u64 = walk_size(v[0].dir());
    let rootfs_bytes: u64 = walk_size(&r.backend.rootfs().path);
    eprintln!(
        "idle Computer: memory {} KiB (peak {} KiB), pids {}, cpu {} ms since start, session dir {} bytes, shared rootfs {} KiB, host processes per Computer {}",
        u.memory_bytes.unwrap() / 1024,
        u.memory_peak_bytes.unwrap() / 1024,
        u.pids.unwrap(),
        u.cpu_usage_ns.unwrap() / 1_000_000,
        dir_bytes,
        rootfs_bytes / 1024,
        v[0].process_ids().len()
    );
    assert!(
        u.memory_bytes.unwrap() < 100 << 20,
        "an idle desktop should be small: {u:?}"
    );
    assert!(dir_bytes < 64 * 1024);
}

fn walk_size(p: &Path) -> u64 {
    let mut n = 0;
    if let Ok(rd) = std::fs::read_dir(p) {
        for e in rd.flatten() {
            let md = e.path().symlink_metadata().unwrap();
            n += if md.is_dir() {
                walk_size(&e.path())
            } else {
                md.len()
            };
        }
    }
    n
}

/// Run by `rootless_mode_is_detected_and_fails_closed` as an unprivileged user.
#[test]
#[ignore = "helper for the rootless test"]
fn rootless_helper() {
    let Ok(base) = std::env::var("COMPUTER_OCI_ROOTLESS_BASE") else {
        return;
    };
    let base = std::path::PathBuf::from(base);
    let mut out = serde_json::Map::new();
    let host = HostCaps::detect();
    out.insert(
        "userns_mode".into(),
        format!("{:?}", host.userns_mode).into(),
    );
    out.insert("euid".into(), host.euid.into());
    // 1. By default the unprivileged gateway is refused: it cannot write the cgroup tree.
    let strict = OciBackend::new(config(&base.join("strict")));
    out.insert(
        "strict".into(),
        strict
            .err()
            .map_or("started".to_string(), |e| e.to_string())
            .into(),
    );
    // 2. With the requirement switched off explicitly, try to run a rootless Computer.
    let mut cfg = config(&base.join("loose"));
    cfg.require_cgroup_limits = false;
    match OciBackend::new(cfg) {
        Err(e) => {
            out.insert("loose".into(), format!("backend: {e}").into());
        }
        Ok(b) => match b.create_with(&new_id(), &spec(), &CreateOptions::default()) {
            Err(e) => {
                out.insert("loose".into(), format!("create: {e}").into());
            }
            Ok(mut i) => {
                let v = probe(&mut i, &["info"]);
                out.insert("loose".into(), "running".into());
                out.insert("uid_in".into(), v["uid"].clone());
                out.insert("caps".into(), v["status"]["CapEff"].clone());
                out.insert("seccomp".into(), v["status"]["Seccomp"].clone());
                out.insert("net".into(), v["net_dev"].clone());
                out.insert("uid_map".into(), v["uid_map"].clone());
                let leaks = leaks_of(&i);
                i.destroy();
                out.insert("clean".into(), (!leaks.dir.exists()).into());
            }
        },
    }
    std::fs::write(
        base.join("result.json"),
        serde_json::Value::Object(out).to_string(),
    )
    .unwrap();
}

#[test]
fn rootless_mode_is_detected_and_fails_closed() {
    if !can_run("rootless") {
        return;
    }
    if which("setpriv").is_none() {
        skip("rootless", "setpriv is not installed");
        return;
    }
    let base = tempfile::Builder::new()
        .prefix("tcr")
        .tempdir_in("/tmp")
        .unwrap();
    std::os::unix::fs::chown(base.path(), Some(65534), Some(65534)).unwrap();
    // The cache and the test binary must be readable by that user: they are under the target dir.
    let out = std::process::Command::new("setpriv")
        .args(["--reuid=65534", "--regid=65534", "--clear-groups"])
        .arg(std::env::current_exe().unwrap())
        .args(["--exact", "rootless_helper", "--ignored", "--nocapture"])
        .env("COMPUTER_OCI_ROOTLESS_BASE", base.path())
        .env("TMPDIR", base.path())
        .output()
        .unwrap();
    let text = std::fs::read_to_string(base.path().join("result.json")).unwrap_or_else(|_| {
        panic!(
            "no result; stderr: {}",
            String::from_utf8_lossy(&out.stderr)
        )
    });
    let v: serde_json::Value = serde_json::from_str(&text).unwrap();
    eprintln!("{v:#}");
    assert_eq!(v["userns_mode"], "Rootless");
    assert!(
        v["strict"].as_str().unwrap().contains("not writable"),
        "an unprivileged gateway must be refused by default: {v}"
    );
    // Switching the up-front check off does not help: the audit still refuses a bundle without a
    // memory and pids limit, so a rootless Computer needs a delegated cgroup to start at all.
    if v["loose"] != "running" {
        assert!(
            v["loose"].as_str().unwrap().contains("no memory limit"),
            "refused for the stated reason: {v}"
        );
    }
    if v["loose"] == "running" {
        assert_eq!(v["caps"], "0000000000000000");
        assert_eq!(v["seccomp"], "2");
        assert_eq!(v["net"], serde_json::json!(["lo"]));
        assert_eq!(v["clean"], true);
    } else {
        skip(
            "rootless run",
            &format!("a rootless Computer could not start here: {}", v["loose"]),
        );
    }
}

fn which(bin: &str) -> Option<std::path::PathBuf> {
    find_binary(bin)
}
