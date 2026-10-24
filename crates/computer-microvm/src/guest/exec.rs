//! Starting a workload inside the guest: validation, and the re-exec shim that applies resource
//! limits and `no_new_privs` to the process image that becomes the workload.
//!
//! `std::process::Command` can change the user and group but not set limits (that needs a `pre_exec`
//! hook, which is unsafe). Instead the agent starts *itself* as `computer-guest-agent --exec-shim …`
//! under the workload's user; the shim sets the limits and `no_new_privs` on itself and `exec`s the
//! program, which inherits both. No unsafe code, and no window in which the program runs unlimited.

use crate::proto::{ExecRequest, WireLimits, MAX_ARGS, MAX_ENV, MAX_STR};
use rustix::process::{setrlimit, Resource, Rlimit};
use std::os::unix::process::CommandExt;
use std::path::Path;
use std::process::Command;

/// Environment variables a workload may never set. Mirrors `computer-session`'s rule (a
/// differential test in the host build checks the two agree on a corpus).
const FORBIDDEN_ENV_PREFIXES: &[&str] =
    &["LD_", "DYLD_", "GCONV_", "LOCPATH", "NLSPATH", "MALLOC_"];
const FORBIDDEN_ENV: &[&str] = &[
    "DISPLAY",
    "XAUTHORITY",
    "HOME",
    "PATH",
    "TMPDIR",
    "IFS",
    "BASH_ENV",
    "ENV",
];

/// Checks an `Exec` the same way the host does; the guest never assumes the host checked.
pub fn validate_exec(x: &ExecRequest) -> Result<(), String> {
    if !Path::new(&x.program).is_absolute() || x.program.contains('\0') {
        return Err("the program path must be absolute".into());
    }
    if x.args.len() > MAX_ARGS || x.args.iter().any(|a| a.len() > MAX_STR || a.contains('\0')) {
        return Err("too many or too long arguments".into());
    }
    if x.env.len() > MAX_ENV {
        return Err("too many environment entries".into());
    }
    for (k, v) in &x.env {
        let ok_key = !k.is_empty()
            && k.len() <= 128
            && k.bytes()
                .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit() || b == b'_')
            && !k.as_bytes()[0].is_ascii_digit();
        if !ok_key {
            return Err("environment name is not [A-Z_][A-Z0-9_]*".into());
        }
        if FORBIDDEN_ENV.contains(&k.as_str())
            || FORBIDDEN_ENV_PREFIXES.iter().any(|p| k.starts_with(p))
        {
            return Err(format!("environment variable {k} may not be set"));
        }
        if v.len() > MAX_STR || v.contains('\0') {
            return Err("environment value is invalid".into());
        }
    }
    let l = &x.limits;
    if l.cpu_seconds == 0
        || l.address_space_bytes < (16 << 20)
        || l.open_files < 8
        || l.processes == 0
    {
        return Err("limits are too small to run anything".into());
    }
    Ok(())
}

/// The shim's command line: five limits, `--`, program, arguments.
pub fn shim_args(limits: &WireLimits, program: &str, args: &[String]) -> Vec<String> {
    let mut v = vec![
        "--exec-shim".to_string(),
        limits.cpu_seconds.to_string(),
        limits.address_space_bytes.to_string(),
        limits.open_files.to_string(),
        limits.processes.to_string(),
        limits.file_size_bytes.to_string(),
        "--".to_string(),
        program.to_string(),
    ];
    v.extend(args.iter().cloned());
    v
}

/// Parses what [`shim_args`] produced (without the leading `--exec-shim`).
pub fn parse_shim_args(a: &[String]) -> Result<(WireLimits, &str, &[String]), String> {
    if a.len() < 7 || a[5] != "--" {
        return Err("usage: --exec-shim CPU AS NOFILE NPROC FSIZE -- PROGRAM [ARGS...]".into());
    }
    let n = |i: usize| {
        a[i].parse::<u64>()
            .map_err(|_| format!("bad limit {}", a[i]))
    };
    Ok((
        WireLimits {
            cpu_seconds: n(0)?,
            address_space_bytes: n(1)?,
            open_files: n(2)?,
            processes: n(3)?,
            file_size_bytes: n(4)?,
        },
        &a[6],
        &a[7..],
    ))
}

/// Runs in the shim process: apply the limits and `no_new_privs`, then replace this process with
/// the program. Returns only on failure.
pub fn run_shim(a: &[String]) -> String {
    let (limits, program, args) = match parse_shim_args(a) {
        Ok(t) => t,
        Err(e) => return e,
    };
    let lim = |v: u64| Rlimit {
        current: Some(v),
        maximum: Some(v),
    };
    for (res, v) in [
        (Resource::Cpu, limits.cpu_seconds),
        (Resource::As, limits.address_space_bytes),
        (Resource::Nofile, limits.open_files),
        (Resource::Nproc, limits.processes),
        (Resource::Fsize, limits.file_size_bytes),
        (Resource::Core, 0),
    ] {
        if let Err(e) = setrlimit(res, lim(v)) {
            return format!("setrlimit {res:?}: {e}");
        }
    }
    if let Err(e) = rustix::thread::set_no_new_privs(true) {
        return format!("no_new_privs: {e}");
    }
    let err = Command::new(program).args(args).exec();
    format!("cannot execute {program}: {err}")
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;

    fn req() -> ExecRequest {
        ExecRequest {
            program: "/bin/true".into(),
            args: vec![],
            env: vec![],
            limits: WireLimits {
                cpu_seconds: 10,
                address_space_bytes: 1 << 30,
                open_files: 64,
                processes: 32,
                file_size_bytes: 1 << 20,
            },
        }
    }

    #[test]
    fn validation_rejects_the_dangerous() {
        assert!(validate_exec(&req()).is_ok());
        let mut r = req();
        r.program = "bin/true".into();
        assert!(validate_exec(&r).is_err());
        for (k, v) in [
            ("LD_PRELOAD", "x"),
            ("DISPLAY", ":0"),
            ("PATH", "/tmp"),
            ("lower", "x"),
            ("1A", "x"),
            ("", "x"),
        ] {
            let mut r = req();
            r.env = vec![(k.into(), v.into())];
            assert!(validate_exec(&r).is_err(), "{k}");
        }
        let mut r = req();
        r.limits.address_space_bytes = 1;
        assert!(validate_exec(&r).is_err());
    }

    #[test]
    fn shim_arguments_round_trip() {
        let l = req().limits;
        let argv = shim_args(&l, "/bin/echo", &["a".into(), "--".into(), "b".into()]);
        assert_eq!(argv[0], "--exec-shim");
        let (back, prog, args) = parse_shim_args(&argv[1..]).unwrap();
        assert_eq!(back, l);
        assert_eq!(prog, "/bin/echo");
        assert_eq!(args, ["a", "--", "b"]);
        assert!(parse_shim_args(&argv[1..5]).is_err());
        let mut bad = argv.clone();
        bad[1] = "x".into();
        assert!(parse_shim_args(&bad[1..]).is_err());
    }
}
