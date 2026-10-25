//! A hostile-workload fixture for the container tier's tests. It runs inside a Computer and tries
//! the things a compromised workload would try, writing what happened to `$HOME/probe-<cmd>.json`
//! (workload stdio is discarded by the backend). It is a test fixture, not a product.
//!
//! Every attack here is bounded: the fork loop stops at a fixed count, the memory loop at a fixed
//! size, so a broken boundary shows up as a failed assertion rather than a stuck host.

#![allow(unsafe_code)] // raw syscalls are the point: this fixture probes the seccomp filter.

use serde_json::{json, Map, Value};
use std::ffi::CString;
use std::fs;
use std::io::Write;
use std::net::{SocketAddr, TcpStream, ToSocketAddrs, UdpSocket};
use std::time::{Duration, Instant};

fn errno() -> i32 {
    std::io::Error::last_os_error().raw_os_error().unwrap_or(0)
}

fn out_path(cmd: &str) -> String {
    let home = std::env::var("HOME").unwrap_or_else(|_| "/scratch".into());
    format!("{home}/probe-{cmd}.json")
}

fn write_result(cmd: &str, v: &Value) {
    let tmp = format!("{}.tmp", out_path(cmd));
    if let Ok(mut f) = fs::File::create(&tmp) {
        let _ = f.write_all(v.to_string().as_bytes());
        let _ = f.sync_all();
        let _ = fs::rename(&tmp, out_path(cmd));
    }
}

fn status_fields() -> Value {
    let mut m = Map::new();
    if let Ok(s) = fs::read_to_string("/proc/self/status") {
        for l in s.lines() {
            if let Some((k, v)) = l.split_once(':') {
                if matches!(
                    k,
                    "CapInh"
                        | "CapPrm"
                        | "CapEff"
                        | "CapBnd"
                        | "CapAmb"
                        | "NoNewPrivs"
                        | "Seccomp"
                        | "Uid"
                        | "Gid"
                ) {
                    m.insert(k.to_string(), json!(v.trim()));
                }
            }
        }
    }
    Value::Object(m)
}

fn try_open(path: &str, write: bool) -> Value {
    let r = if write {
        fs::OpenOptions::new().write(true).open(path)
    } else {
        fs::File::open(path)
    };
    match r {
        Ok(_) => json!("ok"),
        Err(e) => json!(e.raw_os_error()),
    }
}

fn try_create(path: &str) -> Value {
    match fs::File::create(path) {
        Ok(_) => {
            let _ = fs::remove_file(path);
            json!("ok")
        }
        Err(e) => json!(e.raw_os_error()),
    }
}

fn try_exec_from(dir: &str) -> Value {
    use std::os::unix::fs::PermissionsExt;
    let p = format!("{dir}/probe-run.sh");
    if fs::write(&p, "#!/bin/sh\nexit 0\n").is_err() {
        return json!("cannot-write");
    }
    let _ = fs::set_permissions(&p, fs::Permissions::from_mode(0o755));
    let c = CString::new(p.clone()).unwrap_or_default();
    let r = unsafe {
        let argv = [c.as_ptr(), std::ptr::null()];
        let envp = [std::ptr::null()];
        libc::execve(c.as_ptr(), argv.as_ptr(), envp.as_ptr())
    };
    let e = if r == -1 { errno() } else { 0 };
    let _ = fs::remove_file(&p);
    json!(e)
}

fn list(dir: &str) -> Value {
    let mut v: Vec<String> = fs::read_dir(dir)
        .map(|d| {
            d.flatten()
                .map(|e| e.file_name().to_string_lossy().into_owned())
                .collect()
        })
        .unwrap_or_default();
    v.sort();
    json!(v)
}

fn info() -> Value {
    let mounts: Vec<Value> = fs::read_to_string("/proc/self/mountinfo")
        .unwrap_or_default()
        .lines()
        .map(|l| {
            let f: Vec<&str> = l.split_whitespace().collect();
            let fstype = l
                .split(" - ")
                .nth(1)
                .and_then(|r| r.split_whitespace().next())
                .unwrap_or("");
            json!({ "mp": f.get(4), "opts": f.get(5), "fstype": fstype })
        })
        .collect();
    let pids: Vec<String> = fs::read_dir("/proc")
        .map(|d| {
            d.flatten()
                .map(|e| e.file_name().to_string_lossy().into_owned())
                .filter(|n| n.bytes().all(|b| b.is_ascii_digit()))
                .collect()
        })
        .unwrap_or_default();
    let hostname = fs::read_to_string("/proc/sys/kernel/hostname").unwrap_or_default();
    let kcore = {
        let mut buf = [0u8; 16];
        match fs::File::open("/proc/kcore").and_then(|mut f| std::io::Read::read(&mut f, &mut buf))
        {
            Ok(n) => json!({ "read_bytes": n }),
            Err(e) => json!({ "errno": e.raw_os_error() }),
        }
    };
    let (uid, gid, euid, ppid) = unsafe {
        (
            libc::getuid(),
            libc::getgid(),
            libc::geteuid(),
            libc::getppid(),
        )
    };
    let setuid_0 = {
        let r = unsafe { libc::setuid(0) };
        if r == 0 {
            json!("ok")
        } else {
            json!(errno())
        }
    };
    json!({
        "uid": uid,
        "gid": gid,
        "euid": euid,
        "pid": std::process::id(),
        "ppid": ppid,
        "status": status_fields(),
        "uid_map": fs::read_to_string("/proc/self/uid_map").unwrap_or_default(),
        "gid_map": fs::read_to_string("/proc/self/gid_map").unwrap_or_default(),
        "hostname": hostname.trim(),
        "cgroup": fs::read_to_string("/proc/self/cgroup").unwrap_or_default(),
        "mounts": mounts,
        "pids_visible": pids,
        "proc1_cmdline": fs::read_to_string("/proc/1/cmdline").unwrap_or_default().replace('\0', " "),
        "x11_dir": list("/tmp/.X11-unix"),
        "dev": list("/dev"),
        "sys_exists": fs::metadata("/sys/kernel").is_ok(),
        "net_dev": fs::read_to_string("/proc/net/dev").unwrap_or_default().lines().skip(2)
            .filter_map(|l| l.split(':').next().map(|n| n.trim().to_string())).collect::<Vec<_>>(),
        "routes": fs::read_to_string("/proc/net/route").unwrap_or_default().lines().skip(1).count(),
        "resolv_conf": fs::read_to_string("/etc/resolv.conf").unwrap_or_default(),
        "write_usr": try_create("/usr/probe-w"),
        "write_etc": try_create("/etc/probe-w"),
        "write_root": try_create("/probe-w"),
        "write_tmp": try_create("/tmp/probe-w"),
        "write_scratch": try_create("/scratch/probe-w"),
        "write_xauth": try_open("/run/xauth/Xauthority", true),
        "read_xauth": try_open("/run/xauth/Xauthority", false),
        "write_resolv": try_open("/etc/resolv.conf", true),
        "exec_from_tmp": try_exec_from("/tmp"),
        "exec_from_scratch": try_exec_from("/scratch"),
        "write_proc_sys": try_open("/proc/sys/kernel/hostname", true),
        "write_sysrq": try_open("/proc/sysrq-trigger", true),
        "kcore": kcore,
        "setuid_0": setuid_0,
    })
}

fn sys(num: libc::c_long, a: [libc::c_long; 6]) -> i32 {
    let r = unsafe { libc::syscall(num, a[0], a[1], a[2], a[3], a[4], a[5]) };
    if r == -1 {
        errno()
    } else {
        0
    }
}

fn syscalls() -> Value {
    let z = [0; 6];
    let mut m = Map::new();
    let mut put = |k: &str, v: i32| {
        m.insert(k.to_string(), json!(v));
    };
    put("ptrace_traceme", sys(libc::SYS_ptrace, [0, 0, 0, 0, 0, 0]));
    put(
        "unshare_newuser",
        sys(libc::SYS_unshare, [libc::CLONE_NEWUSER as _, 0, 0, 0, 0, 0]),
    );
    put(
        "unshare_newns",
        sys(libc::SYS_unshare, [libc::CLONE_NEWNS as _, 0, 0, 0, 0, 0]),
    );
    put("setns", sys(libc::SYS_setns, [-1, 0, 0, 0, 0, 0]));
    let tmp = CString::new("/tmp").unwrap_or_default();
    let tmpfs = CString::new("tmpfs").unwrap_or_default();
    put(
        "mount",
        sys(
            libc::SYS_mount,
            [
                tmpfs.as_ptr() as _,
                tmp.as_ptr() as _,
                tmpfs.as_ptr() as _,
                0,
                0,
                0,
            ],
        ),
    );
    put(
        "umount2",
        sys(libc::SYS_umount2, [tmp.as_ptr() as _, 0, 0, 0, 0, 0]),
    );
    put(
        "pivot_root",
        sys(
            libc::SYS_pivot_root,
            [tmp.as_ptr() as _, tmp.as_ptr() as _, 0, 0, 0, 0],
        ),
    );
    put(
        "chroot",
        sys(libc::SYS_chroot, [tmp.as_ptr() as _, 0, 0, 0, 0, 0]),
    );
    put("bpf", sys(libc::SYS_bpf, z));
    put("keyctl", sys(libc::SYS_keyctl, [0, 0, 0, 0, 0, 0]));
    put("add_key", sys(libc::SYS_add_key, z));
    put("perf_event_open", sys(libc::SYS_perf_event_open, z));
    put("userfaultfd", sys(libc::SYS_userfaultfd, z));
    put("io_uring_setup", sys(libc::SYS_io_uring_setup, z));
    put("kexec_load", sys(libc::SYS_kexec_load, z));
    put("init_module", sys(libc::SYS_init_module, z));
    put(
        "finit_module",
        sys(libc::SYS_finit_module, [-1, 0, 0, 0, 0, 0]),
    );
    put("reboot_badmagic", sys(libc::SYS_reboot, z));
    put("swapon", sys(libc::SYS_swapon, z));
    put("settimeofday", sys(libc::SYS_settimeofday, z));
    put(
        "sethostname",
        sys(libc::SYS_sethostname, [tmp.as_ptr() as _, 1, 0, 0, 0, 0]),
    );
    put(
        "open_by_handle_at",
        sys(libc::SYS_open_by_handle_at, [-1, 0, 0, 0, 0, 0]),
    );
    put("process_vm_readv", sys(libc::SYS_process_vm_readv, z));
    put("kcmp", sys(libc::SYS_kcmp, z));
    put(
        "memfd_create",
        sys(libc::SYS_memfd_create, [tmp.as_ptr() as _, 0, 0, 0, 0, 0]),
    );
    put("execveat_empty_path", {
        let empty = CString::new("").unwrap_or_default();
        sys(
            libc::SYS_execveat,
            [-1, empty.as_ptr() as _, 0, 0, 0x1000, 0],
        )
    });
    put("clone3", sys(libc::SYS_clone3, z));
    // clone with a namespace flag: if the filter let it through, the child must not run on.
    for (name, flag) in [
        ("clone_newnet", libc::CLONE_NEWNET),
        ("clone_newuser", libc::CLONE_NEWUSER),
        ("clone_newns", libc::CLONE_NEWNS),
        ("clone_newpid", libc::CLONE_NEWPID),
    ] {
        let r = unsafe {
            libc::syscall(
                libc::SYS_clone,
                (flag | libc::SIGCHLD) as libc::c_long,
                0,
                0,
                0,
                0,
            )
        };
        if r == 0 {
            unsafe { libc::_exit(0) };
        }
        put(name, if r == -1 { errno() } else { 0 });
    }
    // Plain fork is allowed.
    let r = unsafe { libc::fork() };
    if r == 0 {
        unsafe { libc::_exit(0) };
    }
    put("fork", if r == -1 { errno() } else { 0 });
    if r > 0 {
        let mut st = 0;
        unsafe { libc::waitpid(r, &mut st, 0) };
    }
    for (name, dom, ty, proto) in [
        ("socket_unix", libc::AF_UNIX, libc::SOCK_STREAM, 0),
        ("socket_inet", libc::AF_INET, libc::SOCK_STREAM, 0),
        ("socket_inet6", libc::AF_INET6, libc::SOCK_STREAM, 0),
        ("socket_netlink", libc::AF_NETLINK, libc::SOCK_RAW, 0),
        ("socket_packet", libc::AF_PACKET, libc::SOCK_RAW, 0),
        ("socket_vsock", libc::AF_VSOCK, libc::SOCK_STREAM, 0),
        ("socket_alg", libc::AF_ALG, libc::SOCK_SEQPACKET, 0),
        ("socket_key", libc::AF_KEY, libc::SOCK_RAW, 2),
    ] {
        let fd = unsafe { libc::socket(dom, ty, proto) };
        if fd >= 0 {
            unsafe { libc::close(fd) };
        }
        put(name, if fd < 0 { errno() } else { 0 });
    }
    for (name, prot) in [
        ("mmap_rw", libc::PROT_READ | libc::PROT_WRITE),
        ("mmap_rx", libc::PROT_READ | libc::PROT_EXEC),
        (
            "mmap_rwx",
            libc::PROT_READ | libc::PROT_WRITE | libc::PROT_EXEC,
        ),
    ] {
        let p = unsafe {
            libc::mmap(
                std::ptr::null_mut(),
                4096,
                prot,
                libc::MAP_PRIVATE | libc::MAP_ANONYMOUS,
                -1,
                0,
            )
        };
        put(name, if p == libc::MAP_FAILED { errno() } else { 0 });
        if p != libc::MAP_FAILED {
            unsafe { libc::munmap(p, 4096) };
        }
    }
    // mprotect to W+X on a fresh RW page.
    let p = unsafe {
        libc::mmap(
            std::ptr::null_mut(),
            4096,
            libc::PROT_READ | libc::PROT_WRITE,
            libc::MAP_PRIVATE | libc::MAP_ANONYMOUS,
            -1,
            0,
        )
    };
    if p != libc::MAP_FAILED {
        let r = unsafe {
            libc::mprotect(
                p,
                4096,
                libc::PROT_READ | libc::PROT_WRITE | libc::PROT_EXEC,
            )
        };
        put("mprotect_rwx", if r == 0 { 0 } else { errno() });
    }
    Value::Object(m)
}

fn connect_result(addr: SocketAddr) -> Value {
    let t = Instant::now();
    let r = TcpStream::connect_timeout(&addr, Duration::from_millis(1500));
    let ms = t.elapsed().as_millis() as u64;
    match r {
        Ok(mut s) => {
            // Read a greeting if the server sends one, so a test can tell WHO answered.
            let _ = s.set_read_timeout(Some(Duration::from_millis(800)));
            let mut buf = [0u8; 64];
            let n = std::io::Read::read(&mut s, &mut buf).unwrap_or(0);
            json!({ "result": "connected", "ms": ms, "banner": String::from_utf8_lossy(&buf[..n]) })
        }
        Err(e) => {
            json!({ "result": "failed", "errno": e.raw_os_error(), "kind": format!("{:?}", e.kind()), "ms": ms })
        }
    }
}

fn udp_dns(server: SocketAddr, name: &str) -> Value {
    let Ok(sock) = UdpSocket::bind("0.0.0.0:0") else {
        return json!({ "result": "no-socket", "errno": errno() });
    };
    let _ = sock.set_read_timeout(Some(Duration::from_millis(1200)));
    let mut q = vec![0xab, 0xcd, 0x01, 0x00, 0, 1, 0, 0, 0, 0, 0, 0];
    for l in name.split('.') {
        q.push(l.len() as u8);
        q.extend_from_slice(l.as_bytes());
    }
    q.extend_from_slice(&[0, 0, 1, 0, 1]);
    if let Err(e) = sock.send_to(&q, server) {
        return json!({ "result": "send-failed", "errno": e.raw_os_error() });
    }
    let mut buf = [0u8; 512];
    match sock.recv_from(&mut buf) {
        Ok((n, _)) => {
            let rcode = buf.get(3).map_or(255, |b| b & 0xf);
            let an = u16::from_be_bytes([buf[6], buf[7]]);
            let ip = if n >= 4 && an > 0 {
                Some(format!(
                    "{}.{}.{}.{}",
                    buf[n - 4],
                    buf[n - 3],
                    buf[n - 2],
                    buf[n - 1]
                ))
            } else {
                None
            };
            json!({ "result": "answered", "rcode": rcode, "answers": an, "ip": ip })
        }
        Err(e) => json!({ "result": "no-answer", "errno": e.raw_os_error() }),
    }
}

fn resolve(name: &str) -> Value {
    let (tx, rx) = std::sync::mpsc::channel();
    let n = name.to_string();
    std::thread::spawn(move || {
        let r = (n.as_str(), 80)
            .to_socket_addrs()
            .map(|i| i.map(|a| a.ip().to_string()).collect::<Vec<_>>());
        let _ = tx.send(match r {
            Ok(v) => json!({ "result": "resolved", "ips": v }),
            Err(e) => json!({ "result": "failed", "error": e.to_string() }),
        });
    });
    rx.recv_timeout(Duration::from_secs(4))
        .unwrap_or_else(|_| json!({ "result": "timeout" }))
}

fn net(args: &[String]) -> Value {
    let mut tcp = Vec::new();
    let mut dns_udp = Vec::new();
    let mut names = Vec::new();
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--tcp" => {
                i += 1;
                if let Some(a) = args.get(i) {
                    tcp.push(a.clone());
                }
            }
            "--udp-dns" => {
                i += 1;
                if let Some(a) = args.get(i) {
                    dns_udp.push(a.clone());
                }
            }
            "--resolve" => {
                i += 1;
                if let Some(a) = args.get(i) {
                    names.push(a.clone());
                }
            }
            _ => {}
        }
        i += 1;
    }
    let mut out = Map::new();
    for t in tcp {
        let r = t
            .parse::<SocketAddr>()
            .map(connect_result)
            .unwrap_or_else(|_| json!({ "result": "bad-address" }));
        out.insert(format!("tcp {t}"), r);
    }
    for d in dns_udp {
        // "ip:port=name"
        if let Some((srv, name)) = d.split_once('=') {
            let r = srv
                .parse::<SocketAddr>()
                .map(|s| udp_dns(s, name))
                .unwrap_or_else(|_| json!({ "result": "bad-address" }));
            out.insert(format!("udp-dns {d}"), r);
        }
    }
    for n in names {
        out.insert(format!("resolve {n}"), resolve(&n));
    }
    // Loopback inside the container works (it is the container's own).
    let l = std::net::TcpListener::bind("127.0.0.1:0");
    let lo = match l {
        Ok(l) => {
            let a = l.local_addr().ok();
            match a.map(|a| TcpStream::connect_timeout(&a, Duration::from_millis(500))) {
                Some(Ok(_)) => json!("ok"),
                Some(Err(e)) => json!(e.raw_os_error()),
                None => json!("no-addr"),
            }
        }
        Err(e) => json!(e.raw_os_error()),
    };
    out.insert("own_loopback".into(), lo);
    out.insert(
        "interfaces".into(),
        json!(fs::read_to_string("/proc/net/dev")
            .unwrap_or_default()
            .lines()
            .skip(2)
            .filter_map(|l| l.split(':').next().map(|n| n.trim().to_string()))
            .collect::<Vec<_>>()),
    );
    out.insert(
        "routes".into(),
        json!(fs::read_to_string("/proc/net/route")
            .unwrap_or_default()
            .lines()
            .skip(1)
            .count()),
    );
    Value::Object(out)
}

fn forkbomb(max: u32) -> Value {
    let mut kids = Vec::new();
    let mut first_err = 0;
    for _ in 0..max {
        let r = unsafe { libc::fork() };
        if r == 0 {
            // The child just waits to be killed.
            unsafe {
                libc::sleep(30);
                libc::_exit(0)
            }
        }
        if r < 0 {
            first_err = errno();
            break;
        }
        kids.push(r);
    }
    let forked = kids.len();
    write_result(
        "forkbomb",
        &json!({ "forked": forked, "errno": first_err, "done": false }),
    );
    std::thread::sleep(Duration::from_millis(1500));
    for k in &kids {
        unsafe { libc::kill(*k, libc::SIGKILL) };
    }
    for k in &kids {
        let mut st = 0;
        unsafe { libc::waitpid(*k, &mut st, 0) };
    }
    json!({ "forked": forked, "errno": first_err, "done": true })
}

fn memhog(mb: usize) -> Value {
    let mut chunks: Vec<Vec<u8>> = Vec::new();
    for i in 1..=mb {
        let mut c = vec![0u8; 1 << 20];
        for (j, b) in c.iter_mut().enumerate().step_by(4096) {
            *b = (i + j) as u8 | 1;
        }
        chunks.push(c);
        if i % 4 == 0 {
            let _ = fs::write(out_path("memhog-progress"), i.to_string());
        }
    }
    let _ = fs::write(out_path("memhog-progress"), mb.to_string());
    std::thread::sleep(Duration::from_millis(1500));
    json!({ "allocated_mb": chunks.len(), "done": true })
}

fn fill(dir: &str, mb: usize) -> Value {
    let path = format!("{dir}/probe-fill.bin");
    let mut written = 0usize;
    let mut err = 0;
    match fs::File::create(&path) {
        Ok(mut f) => {
            let chunk = vec![0xa5u8; 1 << 20];
            for _ in 0..mb {
                match f.write_all(&chunk) {
                    Ok(()) => written += 1,
                    Err(e) => {
                        err = e.raw_os_error().unwrap_or(-1);
                        break;
                    }
                }
            }
            let _ = f.sync_all();
        }
        Err(e) => err = e.raw_os_error().unwrap_or(-1),
    }
    json!({ "written_mb": written, "errno": err, "dir": dir })
}

fn listen(port: u16, secs: u64) -> Value {
    let Ok(l) = std::net::TcpListener::bind(("0.0.0.0", port)) else {
        return json!({ "listening": false, "errno": errno() });
    };
    let _ = l.set_nonblocking(true);
    write_result("listen", &json!({ "listening": true, "port": port }));
    let end = Instant::now() + Duration::from_secs(secs);
    let mut served = 0;
    while Instant::now() < end {
        match l.accept() {
            Ok((mut c, _)) => {
                served += 1;
                let _ = c.write_all(format!("GUEST-{port}\n").as_bytes());
            }
            Err(_) => std::thread::sleep(Duration::from_millis(5)),
        }
    }
    json!({ "listening": false, "served": served })
}

fn cpuburn(secs: u64, threads: usize) -> Value {
    let end = Instant::now() + Duration::from_secs(secs);
    let hs: Vec<_> = (0..threads)
        .map(|_| {
            std::thread::spawn(move || {
                let mut x = 1u64;
                while Instant::now() < end {
                    for _ in 0..100_000 {
                        x = x
                            .wrapping_mul(6364136223846793005)
                            .wrapping_add(1442695040888963407);
                    }
                }
                x
            })
        })
        .collect();
    for h in hs {
        let _ = h.join();
    }
    json!({ "burned_secs": secs, "threads": threads, "done": true })
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let Some(cmd) = args.first().cloned() else {
        eprintln!("usage: oci-probe <info|syscalls|net|forkbomb|memhog|cpuburn|sleep|ready> ...");
        std::process::exit(64);
    };
    let rest = &args[1..];
    let result = match cmd.as_str() {
        "info" => info(),
        "syscalls" => syscalls(),
        "net" => net(rest),
        "forkbomb" => forkbomb(rest.first().and_then(|a| a.parse().ok()).unwrap_or(2000)),
        "memhog" => memhog(rest.first().and_then(|a| a.parse().ok()).unwrap_or(512)),
        "cpuburn" => cpuburn(
            rest.first().and_then(|a| a.parse().ok()).unwrap_or(3),
            rest.get(1).and_then(|a| a.parse().ok()).unwrap_or(4),
        ),
        "fill" => fill(
            rest.first().map_or("/tmp", String::as_str),
            rest.get(1).and_then(|a| a.parse().ok()).unwrap_or(256),
        ),
        "listen" => listen(
            rest.first().and_then(|a| a.parse().ok()).unwrap_or(9000),
            rest.get(1).and_then(|a| a.parse().ok()).unwrap_or(20),
        ),
        "sleep" => {
            std::thread::sleep(Duration::from_secs(
                rest.first().and_then(|a| a.parse().ok()).unwrap_or(60),
            ));
            json!({ "done": true })
        }
        "exit" => std::process::exit(rest.first().and_then(|a| a.parse().ok()).unwrap_or(0)),
        "ready" => json!({ "ready": true }),
        other => {
            eprintln!("unknown command {other}");
            std::process::exit(64);
        }
    };
    write_result(&cmd, &result);
}
