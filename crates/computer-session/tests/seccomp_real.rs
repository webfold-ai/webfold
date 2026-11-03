#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
//! seccomp-bpf against the real kernel.
//!
//! A re-executed child installs the real filter on itself and then makes each denied system call
//! with harmless arguments; the kernel answers, not our model of it. The same filter is then
//! checked on real Xvfb and workload processes through the backend (`/proc/<pid>/status`, and a
//! workload that really tries to mount and unshare as root).

mod hardening_common;

use computer_session::seccomp::{install_on_current_thread, syscall_nr, unconditionally_denied};
use computer_session::*;
use hardening_common::*;

fn profile_of(s: &str) -> SeccompProfile {
    match s {
        "desktop" => SeccompProfile::Desktop,
        "strict" => SeccompProfile::Strict,
        other => panic!("{other}"),
    }
}

/// Arguments that make an UNFILTERED call fail harmlessly (bad pointers, bad fds, bad requests),
/// so a rule that does not work shows up as a different errno, never as an effect on the host.
fn harmless(name: &str) -> [i64; 6] {
    match name {
        "ptrace" => [0x7fff, 0, 0, 0, 0, 0],
        "sethostname" | "setdomainname" | "settimeofday" => [1, 1, 0, 0, 0, 0],
        "clock_settime" | "clock_adjtime" => [0, 1, 0, 0, 0, 0],
        "adjtimex" | "acct" | "swapoff" | "chroot" => [1, 0, 0, 0, 0, 0],
        "swapon" | "umount2" | "delete_module" | "fsopen" => [1, 0, 0, 0, 0, 0],
        "mount" => [1, 1, 1, 0, 1, 0],
        "pivot_root" => [1, 1, 0, 0, 0, 0],
        "mount_setattr" => [-1, 1, 0, 1, 8, 0],
        "move_mount" => [-1, 1, -1, 1, 0, 0],
        "open_tree" | "fspick" => [-1, 1, 0, 0, 0, 0],
        "fsconfig" => [-1, 0, 1, 1, 0, 0],
        "fsmount" => [-1, 0, 0, 0, 0, 0],
        "init_module" => [1, 1, 1, 0, 0, 0],
        "finit_module" => [-1, 1, 0, 0, 0, 0],
        "kexec_load" => [0, 0, 1, 0, 0, 0],
        "kexec_file_load" => [-1, -1, 0, 1, 0, 0],
        "bpf" => [0x7fff, 1, 0, 0, 0, 0],
        "perf_event_open" => [1, 0, 0, -1, 0, 0],
        "userfaultfd" => [0xdead_0000_u32 as i64, 0, 0, 0, 0, 0],
        "io_uring_setup" => [0, 1, 0, 0, 0, 0],
        "io_uring_enter" | "io_uring_register" => [-1, 0, 0, 0, 0, 0],
        "setns" => [-1, 0, 0, 0, 0, 0],
        "keyctl" => [0x7fff, 0, 0, 0, 0, 0],
        "add_key" => [1, 1, 1, 1, 0, 0],
        "request_key" => [1, 1, 1, 0, 0, 0],
        "open_by_handle_at" => [-1, 1, 0, 0, 0, 0],
        "name_to_handle_at" => [-1, 1, 1, 1, 0, 0],
        "quotactl" => [0, 1, 0, 1, 0, 0],
        "quotactl_fd" => [-1, 0, 0, 1, 0, 0],
        "syslog" => [99, 0, 0, 0, 0, 0],
        "mbind" | "migrate_pages" => [1, 0, 0, 1, 0, 0],
        "move_pages" => [0, 0, 1, 1, 1, 0],
        "set_mempolicy" => [0x7fff, 0, 0, 0, 0, 0],
        "get_mempolicy" => [1, 0, 0, 0, 0, 0],
        "kcmp" => [0, 0, 0x7f, 0, 0, 0],
        "process_vm_readv" | "process_vm_writev" => [0, 1, 1, 1, 1, 0],
        "pidfd_getfd" => [-1, -1, 0, 0, 0, 0],
        "process_madvise" => [-1, 0, 0, 0, 0, 0],
        "memfd_secret" | "memfd_create" => [0, 0, 0, 0, 0, 0],
        _ => [0; 6],
    }
}

fn raw(nr: i64, a: [i64; 6]) -> i64 {
    // SAFETY: test-only. The arguments are chosen to be rejected by the kernel without effect.
    unsafe { libc::syscall(nr, a[0], a[1], a[2], a[3], a[4], a[5]) }
}

fn errno() -> i32 {
    std::io::Error::last_os_error().raw_os_error().unwrap_or(0)
}

fn try_call(nr: i64, a: [i64; 6]) -> i32 {
    if raw(nr, a) == -1 {
        errno()
    } else {
        0
    }
}

#[test]
#[ignore = "re-executed with SECCOMP_CASE set"]
fn seccomp_child() {
    let Ok(case) = std::env::var("SECCOMP_CASE") else {
        return;
    };
    let profile = profile_of(&case);
    if case == "control" {
        return;
    }
    install_on_current_thread(profile).unwrap();
    // 1. Every unconditionally denied syscall that exists on this architecture.
    let mut checked = 0;
    for name in unconditionally_denied(profile) {
        let Some(nr) = syscall_nr(name) else { continue };
        let e = try_call(nr, harmless(name));
        let want = if name == "clone3" {
            libc::ENOSYS
        } else {
            libc::EPERM
        };
        emit(&format!("denied.{name}"), e);
        assert_eq!(
            e, want,
            "{name} must be answered {want} by the filter, got {e}"
        );
        checked += 1;
    }
    emit("checked", checked);
    // 2. Argument-dependent rules.
    let sock = |d: i32, t: i32| -> i32 {
        let fd = unsafe { libc::socket(d, t, 0) };
        if fd >= 0 {
            unsafe { libc::close(fd) };
            0
        } else {
            errno()
        }
    };
    for (name, fam) in [
        ("packet", libc::AF_PACKET),
        ("vsock", libc::AF_VSOCK),
        ("alg", libc::AF_ALG),
        ("key", libc::AF_KEY),
    ] {
        let e = sock(fam, libc::SOCK_DGRAM);
        // EPERM from the filter; EAFNOSUPPORT means the family never reached the kernel's check.
        assert_eq!(e, libc::EPERM, "AF_{name}: {e}");
    }
    assert_eq!(
        sock(libc::AF_INET, libc::SOCK_RAW),
        libc::EPERM,
        "raw sockets"
    );
    assert_eq!(
        sock(libc::AF_INET, libc::SOCK_STREAM),
        0,
        "TCP must still work"
    );
    assert_eq!(
        sock(libc::AF_UNIX, libc::SOCK_STREAM),
        0,
        "unix sockets must still work"
    );
    assert_eq!(
        sock(
            libc::AF_INET,
            libc::SOCK_DGRAM | libc::SOCK_CLOEXEC | libc::SOCK_NONBLOCK
        ),
        0
    );
    assert_eq!(
        sock(libc::AF_NETLINK, libc::SOCK_RAW),
        libc::EPERM,
        "SOCK_RAW is refused whatever the family"
    );
    assert_eq!(
        sock(libc::AF_NETLINK, libc::SOCK_DGRAM),
        0,
        "netlink datagram sockets stay (DNS, interfaces)"
    );
    // Namespaces. unshare(2) as root would succeed in an unfiltered child.
    assert_eq!(
        try_call(libc::SYS_unshare, [libc::CLONE_NEWNS as i64, 0, 0, 0, 0, 0]),
        libc::EPERM
    );
    assert_eq!(
        try_call(
            libc::SYS_unshare,
            [libc::CLONE_NEWUSER as i64, 0, 0, 0, 0, 0]
        ),
        libc::EPERM
    );
    // clone with a namespace flag and an otherwise invalid combination: EINVAL if it reached the
    // kernel, EPERM from the filter.
    let bad_ns_clone = (libc::CLONE_NEWUSER | libc::CLONE_THREAD) as i64;
    assert_eq!(
        try_call(libc::SYS_clone, [bad_ns_clone, 0, 0, 0, 0, 0]),
        libc::EPERM
    );
    // personality: ask is fine, ADDR_NO_RANDOMIZE is not.
    assert_ne!(raw(libc::SYS_personality, [0xffff_ffff, 0, 0, 0, 0, 0]), -1);
    assert_eq!(
        try_call(libc::SYS_personality, [0x0040_0000, 0, 0, 0, 0, 0]),
        libc::EPERM
    );
    // 3. Profile differences.
    // The raw system call, not libc's `mmap`: musl turns the kernel's EPERM for an anonymous mapping
    // into ENOMEM ("fixup incorrect EPERM"), which would hide the filter's answer on a musl build
    // (found by running this file, built for musl, in the kernel lab).
    let rwx_errno = try_call(
        libc::SYS_mmap,
        [
            0,
            4096,
            i64::from(libc::PROT_READ | libc::PROT_WRITE | libc::PROT_EXEC),
            i64::from(libc::MAP_PRIVATE | libc::MAP_ANONYMOUS),
            -1,
            0,
        ],
    );
    let rw = unsafe {
        libc::mmap(
            std::ptr::null_mut(),
            4096,
            libc::PROT_READ | libc::PROT_WRITE,
            libc::MAP_PRIVATE | libc::MAP_ANONYMOUS,
            -1,
            0,
        )
    };
    assert_ne!(rw, libc::MAP_FAILED, "ordinary mappings stay");
    let memfd = try_call(
        libc::SYS_memfd_create,
        [c"x".as_ptr() as i64, 0, 0, 0, 0, 0],
    );
    emit("rwx_errno", rwx_errno);
    emit("memfd_errno", memfd);
    match profile {
        SeccompProfile::Desktop => assert_eq!(
            (rwx_errno, memfd),
            (0, 0),
            "desktop software needs JIT and memfd"
        ),
        SeccompProfile::Strict => assert_eq!((rwx_errno, memfd), (libc::EPERM, libc::EPERM)),
    }
    // 4. What must keep working: threads, fork+exec (clone3 answers ENOSYS and libc falls back),
    //    reading, writing, signals.
    std::thread::spawn(|| 7).join().unwrap();
    let st = std::process::Command::new("/bin/true").status().unwrap();
    assert!(st.success(), "fork+exec must work under the filter");
    assert_eq!(unsafe { libc::getpid() } as u32, std::process::id());
    // (A kernel without Landlock answers ENOSYS with or without our filter: nothing to keep usable.)
    let landlock_wanted = match SystemProbe::default().landlock() {
        LandlockSupport::Available { .. } => 0,
        _ => libc::ENOSYS,
    };
    assert_eq!(
        try_call(libc::SYS_landlock_create_ruleset, [0, 0, 1, 0, 0, 0]),
        landlock_wanted,
        "landlock stays usable by the workload"
    );
    // 5. x32 numbers.
    #[cfg(target_arch = "x86_64")]
    {
        let e = try_call(0x4000_0000 | libc::SYS_getpid, [0; 6]);
        emit("x32_getpid_errno", e);
        assert_eq!(e, libc::ENOSYS);
    }
    emit("sigsys", "not_reached");
}

fn run_child(case: &str) -> std::collections::HashMap<String, String> {
    reported(&rerun("seccomp_child", &[("SECCOMP_CASE", case)]))
}

#[test]
fn real_kernel_answers_eperm_to_every_denied_syscall_in_the_desktop_profile() {
    let r = run_child("desktop");
    let checked: usize = r["checked"].parse().unwrap();
    assert!(
        checked >= 60,
        "{checked} syscalls checked against the kernel"
    );
    eprintln!("REAL kernel: {checked} denied syscalls answered by the filter, desktop profile");
}

#[test]
fn real_kernel_answers_eperm_to_every_denied_syscall_in_the_strict_profile() {
    let r = run_child("strict");
    let checked: usize = r["checked"].parse().unwrap();
    assert!(checked >= 60);
    assert_eq!(r["rwx_errno"], "1");
    assert_eq!(r["memfd_errno"], "1");
    eprintln!("REAL kernel: {checked} denied syscalls answered by the filter, strict profile");
}

#[cfg(target_arch = "x86_64")]
#[test]
#[ignore = "re-executed with IA32_CASE set"]
fn ia32_child() {
    let Ok(case) = std::env::var("IA32_CASE") else {
        return;
    };
    if case == "filtered" {
        install_on_current_thread(SeccompProfile::Desktop).unwrap();
    }
    // int 0x80 is the 32-bit system call entry; eax = 20 is getpid in the i386 table.
    let pid: i64;
    unsafe {
        std::arch::asm!("int 0x80", inlateout("eax") 20i64 => pid, options(nostack));
    }
    emit("pid", pid);
}

#[cfg(target_arch = "x86_64")]
#[test]
fn the_32_bit_entry_is_killed_by_the_filter_where_the_host_has_one() {
    use std::os::unix::process::ExitStatusExt;
    let exe = std::env::current_exe().unwrap();
    let run = |case: &str| {
        std::process::Command::new(&exe)
            .args([
                "--exact",
                "ia32_child",
                "--ignored",
                "--nocapture",
                "--test-threads=1",
            ])
            .env("IA32_CASE", case)
            .output()
            .unwrap()
    };
    let control = run("control");
    if control.status.signal().is_some() || !control.status.success() {
        // IA32_EMULATION is off in this kernel: int 0x80 never reaches seccomp.
        eprintln!("SKIPPED: this host cannot run 32-bit system calls at all ({:?}); the filter's architecture check is covered by the BPF interpreter test only", control.status);
        return;
    }
    let filtered = run("filtered");
    assert_eq!(
        filtered.status.signal(),
        Some(libc::SIGSYS),
        "{:?}",
        filtered.status
    );
    eprintln!("REAL kernel: a 32-bit system call under the filter ends the process with SIGSYS");
}

// ---- through the backend: real Xvfb and workloads -----------------------------------------------

fn seccomp_only(profile: SeccompProfile, mode: EnforceMode) -> Hardening {
    Hardening {
        landlock: LandlockMode::Off,
        seccomp: SeccompPolicy { mode, profile },
        cgroup: CgroupPolicy {
            mode: EnforceMode::Off,
            ..CgroupPolicy::default()
        },
        ..Hardening::default()
    }
}

/// One field of `/proc/<pid>/status`. The process must be alive: a workload that has already
/// exited (and been reaped) has no such file, so callers keep theirs running (`sleep`) instead of
/// racing its exit.
fn proc_status(pid: u32, field: &str) -> String {
    std::fs::read_to_string(format!("/proc/{pid}/status"))
        .unwrap_or_else(|e| {
            panic!("/proc/{pid}/status: {e} (the process exited before it was read)")
        })
        .lines()
        .find_map(|l| l.strip_prefix(&format!("{field}:")))
        .unwrap_or("")
        .trim()
        .to_string()
}

#[test]
fn xvfb_and_the_workload_really_run_under_the_filter_in_both_profiles() {
    for profile in [SeccompProfile::Desktop, SeccompProfile::Strict] {
        let r = rig();
        let c = r
            .mgr
            .create(
                &tenant(),
                &spec(seccomp_only(profile, EnforceMode::Required)),
                Some(&sh("sleep 60")),
            )
            .unwrap_or_else(|e| panic!("{profile:?}: Xvfb must start under the filter: {e}"));
        let st = c.status();
        assert_eq!(st.enforcement.seccomp.state, EnforcementState::Enforced);
        assert!(st
            .enforcement
            .seccomp
            .enforced
            .contains(&format!("profile={}", profile.as_str())));
        assert_eq!(st.pids.len(), 2);
        for pid in &st.pids {
            assert_eq!(proc_status(*pid, "Seccomp"), "2", "pid {pid} ({profile:?})");
            let filters: u32 = proc_status(*pid, "Seccomp_filters").parse().unwrap();
            assert!(filters >= 2, "pid {pid}: {filters} filters");
            assert_eq!(proc_status(*pid, "NoNewPrivs"), "1");
        }
        // The desktop still works: frames come out of the filtered Xvfb.
        let mut frames = c.frame_source().unwrap();
        assert_eq!(frames.size().unwrap(), (640, 480));
        assert!(!frames
            .grab(computer_display::Rect::full(640, 480))
            .unwrap()
            .is_empty());
    }
}

#[test]
fn a_root_workload_cannot_mount_or_unshare_with_the_filter_and_can_without_it() {
    if !rustix::process::geteuid().is_root() || !have("unshare") {
        eprintln!("SKIPPED: needs root and unshare to show the filter doing work the uid would otherwise be allowed to do");
        return;
    }
    let script = r#"
        out=$HOME/out.txt
        t() { if "$@" >/dev/null 2>&1; then echo "$label=ALLOWED" >> $out; else echo "$label=DENIED" >> $out; fi; }
        label=unshare_mount t unshare -m true
        label=unshare_user t unshare -U true
        label=mount_tmpfs t sh -c 'mkdir -p $TMPDIR/m && mount -t tmpfs none $TMPDIR/m'
        label=fork_exec t /bin/true
        echo done >> $out
    "#;
    let run = |h: Hardening| {
        let r = rig();
        let _c = r
            .mgr
            .create(&tenant(), &spec(h), Some(&sh(script)))
            .unwrap();
        results(&session_dir(&r))
    };
    let with = run(seccomp_only(SeccompProfile::Desktop, EnforceMode::Required));
    assert_eq!(with["unshare_mount"], "DENIED", "{with:?}");
    assert_eq!(with["unshare_user"], "DENIED");
    assert_eq!(with["mount_tmpfs"], "DENIED");
    assert_eq!(with["fork_exec"], "ALLOWED");
    let without = run(seccomp_only(SeccompProfile::Desktop, EnforceMode::Off));
    if without["unshare_mount"] == "DENIED" {
        eprintln!("NOTE: this host denies unshare even without the filter ({without:?}); the control has no teeth here");
    } else {
        assert_eq!(
            without["unshare_mount"], "ALLOWED",
            "teeth: the same uid is allowed without the filter"
        );
        assert_eq!(without["mount_tmpfs"], "ALLOWED");
    }
}

#[test]
fn the_default_hardening_stacks_landlock_seccomp_and_cgroup_without_breaking_the_desktop() {
    let r = rig();
    // The probe script ends in `sleep`: this test reads /proc/<pid>/status of every pid in the
    // status, and a workload that finishes right after writing `done` is gone (reaped) by then on a
    // loaded machine. That race, not the product, was the flake (1 in ~40 under CPU load).
    let c = r
        .mgr
        .create(
            &tenant(),
            &spec(Hardening::default()),
            Some(&sh(&format!("{PROBE}\nsleep 60"))),
        )
        .unwrap();
    let st = c.status();
    let res = results(&session_dir(&r));
    assert_eq!(res["etc_passwd"], "DENIED", "{res:?}");
    assert_eq!(res["home_write"], "ALLOWED");
    assert_eq!(res["exec_written"], "DENIED");
    // Landlock is whole only on an ABI-6+ kernel (the policy's ABI); below it, partial.
    let want_landlock = match SystemProbe::default().landlock() {
        LandlockSupport::Available { abi } if abi < 6 => EnforcementState::Partial,
        _ => EnforcementState::Enforced,
    };
    assert_eq!(st.enforcement.landlock.state, want_landlock);
    assert_eq!(st.enforcement.seccomp.state, EnforcementState::Enforced);
    eprintln!(
        "default hardening on this host: {}",
        st.enforcement.log_line()
    );
    assert!(st.pids.iter().all(|p| proc_status(*p, "Seccomp") == "2"));
    assert!(c.frame_source().is_ok());
}

#[test]
fn a_denied_syscall_list_edit_is_noticed_because_the_workload_would_gain_a_syscall() {
    // Mutation-style guard on the data the backend installs: every name below must stay denied.
    let denied = unconditionally_denied(SeccompProfile::Desktop);
    for must in [
        "ptrace",
        "mount",
        "umount2",
        "bpf",
        "kexec_load",
        "kexec_file_load",
        "init_module",
        "finit_module",
        "perf_event_open",
        "userfaultfd",
        "io_uring_setup",
        "io_uring_enter",
        "keyctl",
        "add_key",
        "open_by_handle_at",
        "pidfd_getfd",
        "unshare",
        "setns",
        "process_vm_readv",
        "process_vm_writev",
        "clone3",
    ] {
        assert!(denied.contains(&must), "{must} must be in the deny list");
    }
}

#[test]
fn documented_limit_fileless_execution_is_possible_in_the_desktop_profile_and_not_in_strict() {
    // Landlock's Execute right does not cover an anonymous memfd, so "the data area cannot be
    // executed from" holds for files only. The desktop profile allows memfd_create (Mesa, GTK and
    // Chromium need it), so a workload can run code it never wrote to a file; the strict profile
    // refuses memfd_create. This test pins that limit so that a change to it is a decision.
    if !have_python3() {
        eprintln!("SKIPPED: no python3");
        return;
    }
    let script = r#"
      python3 - >> $HOME/out.txt <<'PY'
import os
try:
    fd = os.memfd_create("x")
except OSError as e:
    print("memfd_exec=DENIED_AT_MEMFD_CREATE:%d" % e.errno)
else:
    os.write(fd, open("/usr/bin/true", "rb").read())
    pid = os.fork()
    if pid == 0:
        os.execve("/proc/self/fd/%d" % fd, ["true"], {})
    _, st = os.waitpid(pid, 0)
    print("memfd_exec=%s" % ("ALLOWED" if os.waitstatus_to_exitcode(st) == 0 else "DENIED"))
PY
      echo done >> $HOME/out.txt
    "#;
    for (profile, want) in [
        (SeccompProfile::Desktop, "ALLOWED"),
        (SeccompProfile::Strict, "DENIED_AT_MEMFD_CREATE:1"),
    ] {
        let r = rig();
        let mut h = Hardening::default();
        h.seccomp.profile = profile;
        h.cgroup.mode = EnforceMode::Off;
        let _c = r
            .mgr
            .create(&tenant(), &spec(h), Some(&sh(script)))
            .unwrap();
        let res = results(&session_dir(&r));
        assert_eq!(res["memfd_exec"], want, "{profile:?}");
    }
}
