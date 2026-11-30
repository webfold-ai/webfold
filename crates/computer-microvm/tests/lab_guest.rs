#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
//! The guest image booted for real, under QEMU software emulation (TCG, no KVM), in the kernel lab.
//! **Gated twice**: `#[ignore]` and `COMPUTERS_LAB=1` (it needs QEMU, a guest kernel and the root
//! file system `deploy/lab/desktop/mkrootfs.sh` builds, and takes minutes). Run it through `deploy/lab/desktop/guest.sh`.
//!
//! What it proves, and what it does not, is stated in `docs/desktop/computers/lab.md`: this is the real
//! PID 1 (`computer-guest-agent`), the real in-guest init (mounts, uid drop, no-NIC check, Xvfb,
//! `reboot(2)`), a real Linux kernel and the real protocol with its mutual authentication; it is not
//! KVM, not Firecracker's kernel configuration or machine model, and not the vsock transport (the
//! same protocol runs over a multiplexed virtio-serial port).

#[path = "support/qemu_lab.rs"]
mod qemu_lab;

use computer_display::client::RfbClient;
use computer_display::{serve, FrameSource, Rect, RfbConfig};
use computer_microvm::host::{GuestImage, JailMode, MicroVmBackend, MicroVmConfig, Timeouts};
use computer_microvm::proto::Caps;
use computer_session::{Computer, ComputerManager, ComputerSpec, ManagerLimits, Scope, TenantId};
use qemu_lab::{kernel_and_rootfs, Observed, QemuLabDriver};
use std::sync::Arc;
use std::time::{Duration, Instant};

fn sh(script: &str) -> computer_session::WorkloadSpec {
    computer_session::WorkloadSpec::new("/bin/sh", &["-c", script])
}

/// Every wait in this file is scaled for an emulated machine.
fn slow() -> f64 {
    std::env::var("COMPUTERS_TEST_TIME_FACTOR")
        .ok()
        .and_then(|v| v.parse::<f64>().ok())
        .filter(|f| f.is_finite() && *f >= 1.0)
        .unwrap_or(6.0)
}

fn gate() {
    if std::env::var("COMPUTERS_LAB").as_deref() != Ok("1") {
        // Failing is deliberate: a green result must never mean "skipped".
        panic!("lab_guest: NOT RUN: set COMPUTERS_LAB=1 (see docs/desktop/computers/lab.md)");
    }
}

struct Lab {
    backend: Arc<MicroVmBackend>,
    mgr: ComputerManager,
    observed: Arc<Observed>,
    _dir: tempfile::TempDir,
}

fn lab(nic: bool) -> Lab {
    let (kernel, rootfs) = kernel_and_rootfs();
    let dir = tempfile::tempdir().unwrap();
    let mut image = GuestImage::new(kernel, rootfs);
    // Kernels whose virtio-blk is a module boot through a small initrd that loads it (deploy/lab/desktop/mkkmodinit.sh).
    image.initrd = std::env::var("COMPUTERS_LAB_INITRD").ok().map(Into::into);
    let mut cfg = MicroVmConfig::new(dir.path().join("computers"), image, JailMode::Unjailed);
    let f = slow();
    cfg.timeouts = Timeouts {
        api_ready: Duration::from_secs(20),
        api_request: Duration::from_secs(20),
        boot: Duration::from_secs_f64(60.0 * f),
        guest_io: Duration::from_secs_f64(5.0 * f),
        shutdown_grace: Duration::from_secs_f64(30.0 * f),
        heartbeat: Duration::from_secs(2),
        max_missed_heartbeats: 30,
    };
    cfg.required_caps = Caps::ALL_BASE | Caps::NO_NETWORK;
    let mut driver = QemuLabDriver::new(
        std::env::var("COMPUTERS_LAB_QEMU").unwrap_or_else(|_| "qemu-system-x86_64".into()),
    );
    driver.nic = nic;
    driver.keep_console_in = std::env::var("COMPUTERS_LAB_OUT").ok().map(Into::into);
    let observed = driver.observed.clone();
    let backend = Arc::new(MicroVmBackend::new(cfg, Arc::new(driver)).unwrap());
    Lab {
        mgr: ComputerManager::new(backend.clone(), ManagerLimits::default()),
        backend,
        observed,
        _dir: dir,
    }
}

fn tenant() -> TenantId {
    TenantId::new("lab").unwrap()
}

fn spec() -> ComputerSpec {
    ComputerSpec {
        width: 640,
        height: 480,
        ..ComputerSpec::default()
    }
}

fn wait_for(what: &str, mut f: impl FnMut() -> bool) {
    let end = Instant::now() + Duration::from_secs_f64(20.0 * slow());
    while Instant::now() < end {
        if f() {
            return;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    panic!("timed out waiting for {what}");
}

fn pixel(f: &mut Box<dyn FrameSource>, x: u16, y: u16) -> [u8; 3] {
    let d = f.grab(Rect { x, y, w: 1, h: 1 }).unwrap();
    [d[0], d[1], d[2]]
}

/// Runs `script` as a workload and returns its exit code.
fn exit_code(c: &Computer, script: &str) -> Option<i32> {
    let id = c.exec(&sh(script)).unwrap();
    let mut code = None;
    wait_for("the check to finish", || {
        let w = c.status().workloads;
        match w.iter().find(|x| x.id == id) {
            Some(x) if !x.running => {
                code = x.exit_code;
                true
            }
            _ => false,
        }
    });
    code
}

fn fact(k: &str, v: impl std::fmt::Display) {
    println!("LABFACT {k}={v}");
}

fn kernel_seconds(console: &str, needle: &str) -> Option<f64> {
    console
        .lines()
        .find(|l| l.contains(needle))
        .and_then(|l| l.trim_start().strip_prefix('['))
        .and_then(|l| l.split_once(']'))
        .and_then(|(t, _)| t.trim().parse::<f64>().ok())
}

#[test]
#[ignore = "needs QEMU and the lab's guest image; COMPUTERS_LAB=1; see the module documentation"]
fn a_guest_boots_serves_a_desktop_enforces_its_own_rules_and_powers_off() {
    gate();
    let lab = lab(false);
    let probe = computer_session::WorkloadSpec::new("/usr/bin/guest-probe", &[]);

    let t0 = Instant::now();
    let c = lab
        .mgr
        .create(&tenant(), &spec(), Some(&probe))
        .unwrap_or_else(|e| {
            let console = lab.observed.console.lock().unwrap().clone();
            panic!("the guest must boot: {e}\n--- console ---\n{console}")
        });
    let ready = t0.elapsed();
    fact(
        "boot_to_ready_seconds_tcg",
        format!("{:.1}", ready.as_secs_f64()),
    );
    fact("TCG_NOT_KVM", "this timing says nothing about KVM");

    let st = c.status();
    assert_eq!(st.size, (640, 480));
    assert_eq!(st.hardening.tier, "microvm-unjailed");
    assert!(!st.hardening.shared_kernel && st.hardening.network_isolated);

    // The desktop is the guest's: the probe's window shows up in a frame fetched over the stream.
    let mut f = c.frame_source().unwrap();
    assert_eq!(f.size().unwrap(), (640, 480));
    wait_for("the probe window", || {
        pixel(&mut f, 10, 10) == [0x99, 0x66, 0x33]
    });
    assert_eq!(pixel(&mut f, 400, 300), [0, 0, 0], "the bare root window");
    let t = Instant::now();
    assert_eq!(f.grab(Rect::full(640, 480)).unwrap().len(), 640 * 480 * 4);
    fact("full_frame_over_the_stream_ms", t.elapsed().as_millis());

    // Facts only the guest can check, reported through exit codes. Each line is (name, script).
    let checks: &[(&str, &str)] = &[
        (
            "the guest sees only loopback",
            "for d in /sys/class/net/*; do [ \"$d\" = /sys/class/net/lo ] || exit 1; done",
        ),
        ("workload is not root", "[ \"$(id -u)\" = 1000 ] && [ \"$(id -g)\" = 1000 ]"),
        ("no_new_privs", "grep -q 'NoNewPrivs:.1' /proc/self/status"),
        (
            "the display server runs as the workload user",
            "for p in /proc/[0-9]*; do read c < $p/comm; [ \"$c\" = Xvfb ] && [ \"$(stat -c %u $p)\" = 1000 ] && exit 0; done; exit 1",
        ),
        (
            "root file system is read-only (mount flag and behaviour)",
            "grep -q ' / ext4 ro[ ,]' /proc/mounts && ! touch /usr/bin/x 2>/dev/null",
        ),
        (
            "scratch areas are nosuid,nodev,noexec tmpfs",
            "for m in /tmp /dev/shm /run /home/computer; do grep -E \" $m tmpfs \" /proc/mounts | grep -q nosuid || exit 1; grep -E \" $m tmpfs \" /proc/mounts | grep -q nodev || exit 2; grep -E \" $m tmpfs \" /proc/mounts | grep -q noexec || exit 3; done",
        ),
        (
            "a copied executable cannot run from scratch",
            "cp /bin/true /tmp/t && ! /tmp/t 2>/dev/null && cp /bin/true $HOME/t && ! $HOME/t 2>/dev/null",
        ),
        (
            "hidepid=2 is in the /proc mount options",
            "grep -E ' /proc proc ' /proc/mounts | grep -qE 'hidepid=(2|invisible)'",
        ),
        (
            "the agent (PID 1) is invisible to the workload",
            "! cat /proc/1/cmdline >/dev/null 2>&1 && [ ! -e /proc/1/status ]",
        ),
        (
            "no route and no way out",
            "[ \"$(wc -l < /proc/net/route)\" -le 1 ] && ! nc -w 3 1.1.1.1 53 2>/dev/null",
        ),
        (
            "the session key is not readable by the workload",
            "! cat /dev/vdb >/dev/null 2>&1 && ! grep -rl '[0-9a-f]\\{64\\}' /proc/cmdline 2>/dev/null | grep -q .",
        ),
    ];
    // One workload runs them all (a guest takes at most 8 workloads): the exit code is the number of
    // the first check that failed, 0 when all passed.
    let chain: String = checks
        .iter()
        .enumerate()
        .map(|(i, (_, script))| format!("( {script} ) || exit {}", i + 1))
        .collect::<Vec<_>>()
        .join("\n");
    let code = exit_code(&c, &format!("{chain}\nexit 0"));
    for (name, _) in checks {
        fact(
            &format!("check[{name}]"),
            if code == Some(0) { "pass" } else { "see below" },
        );
    }
    if let Some(n) = code.filter(|n| *n != 0) {
        panic!(
            "guest check failed: {}",
            checks[usize::try_from(n - 1).unwrap_or(0)].0
        );
    }
    assert_eq!(code, Some(0), "the checks did not finish");

    // PID 1 reaps orphans: a grandchild that outlives its parent is re-parented to the agent and,
    // once it exits, must not stay a zombie.
    let reap = "( ( sleep 1; exit 0 ) & ) ; sleep 6; for p in /proc/[0-9]*; do \
                read -r line < $p/stat 2>/dev/null || continue; \
                rest=${line##*) }; set -- $rest; \
                [ \"$1\" = Z ] && [ \"$2\" = 1 ] && exit 1; done; exit 0";
    assert_eq!(
        exit_code(&c, reap),
        Some(0),
        "an orphaned zombie was left under PID 1"
    );
    fact("pid1_reaps_orphans", "ok");

    // Input through a human takeover reaches the X client in the guest and its repaint comes back.
    let tok = c
        .mint_token(Scope::Control, Duration::from_secs(600))
        .unwrap();
    let v = c.authenticate(&tok.token, &[Scope::Control]).unwrap();
    c.takeover(&v, "lab").unwrap();
    c.human_input(&v, |s| s.key(true, 0x61)).unwrap();
    c.human_input(&v, |s| s.key(false, 0x61)).unwrap();
    wait_for("the repaint after a key", || {
        pixel(&mut f, 10, 10) == [0x66, 0x33, 0x99]
    });
    c.handback(&v).unwrap();
    fact("key_to_repaint_over_the_stream", "ok");

    // The terminator path (what the gateway's `close` uses) is a hard stop by design.
    c.close("lab");
    let console = lab.observed.console.lock().unwrap().clone();
    fact(
        "kernel_release",
        console
            .lines()
            .find(|l| l.contains("Linux version"))
            .unwrap_or("")
            .trim(),
    );
    // With an initrd (kernels whose virtio-blk is a module) the kernel's first process is the initrd's
    // `/init`, which hands over to the agent; otherwise the agent itself.
    let first = if console.contains("Run /sbin/computer-guest-agent as init process") {
        "Run /sbin/computer-guest-agent as init process"
    } else {
        "Run /init as init process"
    };
    if let Some(s) = kernel_seconds(&console, first) {
        fact("kernel_time_to_init_seconds_tcg", s);
    }
    assert!(console.contains(first), "{console}");
}

#[test]
#[ignore = "needs QEMU and the lab's guest image; COMPUTERS_LAB=1; see the module documentation"]
fn dropping_a_computer_shuts_the_guest_down_cleanly_and_the_vmm_follows() {
    gate();
    let lab = lab(false);
    let id = computer_session::ComputerId::random().unwrap();
    let mut inst = computer_session::ComputerBackend::create(&*lab.backend, &id, &spec())
        .unwrap_or_else(|e| {
            let console = lab.observed.console.lock().unwrap().clone();
            panic!("the guest must boot: {e}\n--- console ---\n{console}")
        });
    // A workload that would outlive a hard stop.
    inst.exec(&sh("sleep 300")).unwrap();
    let t = Instant::now();
    // Shutdown -> workloads killed -> display stopped -> sync -> reboot(2) power-off -> qemu exits.
    inst.destroy();
    fact(
        "shutdown_to_vmm_exit_seconds_tcg",
        format!("{:.1}", t.elapsed().as_secs_f64()),
    );
    let console = lab.observed.console.lock().unwrap().clone();
    assert!(
        lab.observed
            .exited_by_itself
            .load(std::sync::atomic::Ordering::SeqCst)
            && !lab
                .observed
                .killed
                .load(std::sync::atomic::Ordering::SeqCst),
        "the guest must power itself off, not be killed; console:\n{console}"
    );
    assert_eq!(*lab.observed.exit_code.lock().unwrap(), Some(0));
    assert!(
        console.contains("reboot: Power down")
            || console.contains("ACPI: PM: Preparing to enter system sleep state S5"),
        "reboot(2) power-off reached the kernel:\n{console}"
    );
    fact(
        "clean_shutdown",
        "guest called reboot(2), qemu exited by itself with status 0",
    );
}

#[test]
#[ignore = "needs QEMU and the lab's guest image; COMPUTERS_LAB=1; see the module documentation"]
fn the_agent_refuses_to_start_in_a_guest_that_has_a_network_device() {
    gate();
    let lab = lab(true);
    let t0 = Instant::now();
    let r = lab.mgr.create(&tenant(), &spec(), None);
    let Err(e) = r else {
        panic!("a guest with a NIC must not become a Computer")
    };
    let msg = e.to_string();
    let console = lab.observed.console.lock().unwrap().clone();
    fact(
        "nic_refusal_seconds_tcg",
        format!("{:.1}", t0.elapsed().as_secs_f64()),
    );
    assert!(
        console.contains(
            "the host promised no network device, but the guest has one: refusing to start"
        ),
        "the agent said why on the console:\n{console}\n(error: {msg})"
    );
    assert!(
        msg.contains("exited") || msg.contains("VMM"),
        "the VMM ended before the agent ever answered: {msg}"
    );
    fact("nic_refusal", "agent refused; guest powered itself off");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "needs QEMU and the lab's guest image; COMPUTERS_LAB=1; see the module documentation"]
async fn an_rfb_session_runs_end_to_end_through_the_emulated_guest() {
    gate();
    let probe = computer_session::WorkloadSpec::new("/usr/bin/guest-probe", &[]);
    let (c, frames, sink, lab) = tokio::task::spawn_blocking(move || {
        let lab = lab(false);
        let c = lab.mgr.create(&tenant(), &spec(), Some(&probe)).unwrap();
        let mut f = c.frame_source().unwrap();
        wait_for("the probe window", || {
            pixel(&mut f, 10, 10) == [0x99, 0x66, 0x33]
        });
        let sink = takeover_sink(&c);
        (c, f, sink, lab)
    })
    .await
    .unwrap();
    let (server_end, client_end) = tokio::io::duplex(256 * 1024);
    let server = tokio::spawn(serve(
        server_end,
        frames,
        sink,
        RfbConfig {
            max_fps: 20,
            ..RfbConfig::default()
        },
    ));
    let mut client = RfbClient::connect(client_end, "RFB 003.008\n")
        .await
        .unwrap();
    assert_eq!((client.width, client.height), (640, 480));
    client.set_encodings(&[16, 0, -223]).await.unwrap();
    client.request_full().await.unwrap();
    let t = Instant::now();
    let rects = tokio::time::timeout(Duration::from_secs_f64(60.0 * slow()), client.read_update())
        .await
        .unwrap()
        .unwrap();
    fact(
        "rfb_first_update_ms_over_the_stream",
        t.elapsed().as_millis(),
    );
    assert!(!rects.is_empty());
    assert_eq!(
        client.pixel(10, 10),
        Some([0x99, 0x66, 0x33]),
        "ZRLE-decoded guest pixels"
    );
    client.key(true, 0x7a).await.unwrap();
    client.key(false, 0x7a).await.unwrap();
    // The key reached the X client in the guest: it repaints, and the repaint comes back as an update.
    let deadline = Instant::now() + Duration::from_secs_f64(60.0 * slow());
    loop {
        client.request(true, Rect::full(640, 480)).await.unwrap();
        let _ = tokio::time::timeout(Duration::from_secs(30), client.read_update()).await;
        if client.pixel(10, 10) == Some([0x66, 0x33, 0x99]) {
            break;
        }
        assert!(Instant::now() < deadline, "the repaint never came back");
    }
    fact("rfb_key_roundtrip", "ok");
    drop(client);
    let _ = tokio::time::timeout(Duration::from_secs(5), server).await;
    tokio::task::spawn_blocking(move || {
        c.close("lab");
        drop(lab);
    })
    .await
    .unwrap();
}

fn takeover_sink(c: &Computer) -> Box<dyn computer_display::InputSink> {
    struct Forward(Computer, computer_session::Verified);
    impl computer_display::InputSink for Forward {
        fn key(&mut self, down: bool, keysym: u32) -> Result<(), computer_display::SinkError> {
            self.0
                .human_input(&self.1, |s| s.key(down, keysym))
                .map_err(|_| computer_display::SinkError::Refused)
        }
        fn pointer(&mut self, b: u8, x: u16, y: u16) -> Result<(), computer_display::SinkError> {
            self.0
                .human_input(&self.1, |s| s.pointer(b, x, y))
                .map_err(|_| computer_display::SinkError::Refused)
        }
        fn release_all(&mut self) {}
    }
    let tok = c
        .mint_token(Scope::Control, Duration::from_secs(1200))
        .unwrap();
    let v = c.authenticate(&tok.token, &[Scope::Control]).unwrap();
    c.takeover(&v, "rfb").unwrap();
    Box::new(Forward(c.clone(), v))
}
