//! The container tier's OCI bundle: `computer-session`'s hardened generator plus the refinements
//! that need a real runtime (namespaced ids, cgroup limits, seccomp argument filters, the mounts a
//! desktop needs), then an audit that refuses to start anything that is weaker than the rules.
//!
//! There is one generator. [`computer_session::oci::hardened_config`] produces the baseline and
//! [`computer_session::oci::weaknesses`] audits it; this module only adds to that baseline and
//! audits the additions. The syscall deny list lives in
//! [`computer_session::oci::DENIED_SYSCALLS`], mirroring `hosting-core`'s seccomp baseline.

use crate::config::{ContainerLimits, ScratchKind, SeccompOptions, CONTAINER_UID, ID_RANGE_WIDTH};
use crate::error::OciError;
use crate::host::{HostCaps, UserNsMode};
use computer_session::oci::{hardened_config, weaknesses, OciSpec};
use computer_session::WorkloadSpec;
use serde_json::{json, Value};
use std::path::{Path, PathBuf};

/// Display number every Computer uses inside its own mount namespace.
pub const DISPLAY_NUMBER: u32 = 1;
/// Where the workload's home and scratch space is mounted.
pub const SCRATCH: &str = "/scratch";
/// The Xauthority file inside the container.
pub const XAUTHORITY: &str = "/run/xauth/Xauthority";
/// Where the init process writes how the desktop ended.
pub const CTL_DIR: &str = "/run/ctl";

const CLONE_NEW_MASK: u64 = 0x0002_0000 // CLONE_NEWNS
    | 0x0200_0000 // CLONE_NEWCGROUP
    | 0x0400_0000 // CLONE_NEWUTS
    | 0x0800_0000 // CLONE_NEWIPC
    | 0x1000_0000 // CLONE_NEWUSER
    | 0x2000_0000 // CLONE_NEWPID
    | 0x4000_0000; // CLONE_NEWNET
const PROT_WRITE: u64 = 0x2;
const PROT_EXEC: u64 = 0x4;
const AT_EMPTY_PATH: u64 = 0x1000;
const ENOSYS: u64 = 38;

/// The new mount API. `runc` 1.2+ tries it after the filter is installed (to reopen its exec fifo
/// through a private procfs) and falls back to the classic API only when it gets `ENOSYS`, not
/// `EPERM`. Answering `ENOSYS` is also the honest answer for "this kernel has no such call".
const NEW_MOUNT_API: &[&str] = &[
    "fsopen",
    "fsconfig",
    "fsmount",
    "fspick",
    "move_mount",
    "open_tree",
    "mount_setattr",
];
const AF_UNIX: u64 = 1;
const AF_INET: u64 = 2;
const AF_INET6: u64 = 10;

/// Host directories the container sees. All are private to the Computer.
#[derive(Clone, Debug)]
pub struct SessionDirs {
    /// Writable home and scratch space (`noexec`).
    pub home: PathBuf,
    /// The per-Computer X socket directory, mounted at `/tmp/.X11-unix`.
    pub x11: PathBuf,
    /// Directory holding the Xauthority file (read-only in the container).
    pub xauth: PathBuf,
    /// Directory the init process reports its exit status in.
    pub ctl: PathBuf,
    /// The `resolv.conf` file for this Computer (read-only in the container).
    pub resolv_conf: PathBuf,
}

/// Everything the bundle depends on.
pub struct BundleParams<'a> {
    /// The runtime's container id.
    pub container_id: &'a str,
    /// Absolute path of the shared read-only rootfs.
    pub rootfs: &'a Path,
    /// `computer-init`, inside the rootfs.
    pub init: &'a Path,
    /// `Xvfb`, inside the rootfs.
    pub xvfb: &'a Path,
    /// Extra Xvfb arguments.
    pub xvfb_args: &'a [String],
    /// Screen size.
    pub size: (u16, u16),
    /// First host id of this Computer's range (rootful) or the gateway's own uid (rootless).
    pub host_id_base: u32,
    /// Limits.
    pub limits: &'a ContainerLimits,
    /// Host facts.
    pub host: &'a HostCaps,
    /// Cgroup path (`/parent/id`).
    pub cgroup_path: &'a str,
    /// Seccomp relaxations.
    pub seccomp: SeccompOptions,
    /// Where `/scratch` lives.
    pub scratch: ScratchKind,
    /// Host directories.
    pub dirs: &'a SessionDirs,
}

fn path_str(p: &Path) -> Result<String, OciError> {
    p.to_str()
        .filter(|s| !s.contains('\0'))
        .map(str::to_string)
        .ok_or_else(|| OciError::Spec(format!("{} is not valid UTF-8", p.display())))
}

fn arch() -> &'static str {
    if cfg!(target_arch = "aarch64") {
        "SCMP_ARCH_AARCH64"
    } else {
        "SCMP_ARCH_X86_64"
    }
}

fn arg(index: u32, value: u64, op: &str) -> Value {
    json!({ "index": index, "value": value, "valueTwo": 0, "op": op })
}

/// Names the baseline allows unconditionally that the container tier restricts further.
const RESTRICTED: &[&str] = &[
    "clone",
    "clone3",
    "socket",
    "mmap",
    "mprotect",
    "execveat",
    "memfd_create",
];

fn refine_seccomp(cfg: &mut Value, opts: SeccompOptions) -> Result<(), OciError> {
    let sc = cfg
        .pointer_mut("/linux/seccomp")
        .ok_or_else(|| OciError::Spec("the baseline has no seccomp section".into()))?;
    let base_names: Vec<String> = sc
        .pointer("/syscalls/0/names")
        .and_then(Value::as_array)
        .map(|a| {
            a.iter()
                .filter_map(|v| v.as_str().map(str::to_string))
                .collect()
        })
        .ok_or_else(|| OciError::Spec("the baseline seccomp allow list is missing".into()))?;
    let plain: Vec<&String> = base_names
        .iter()
        .filter(|n| !RESTRICTED.contains(&n.as_str()))
        .collect();
    let mut rules = vec![json!({ "names": plain, "action": "SCMP_ACT_ALLOW" })];
    // clone: never with a namespace flag. A struct-argument clone3 cannot be filtered, so it is
    // answered ENOSYS and libc falls back to clone.
    rules.push(json!({
        "names": ["clone"], "action": "SCMP_ACT_ALLOW",
        "args": [arg(0, CLONE_NEW_MASK, "SCMP_CMP_MASKED_EQ")]
    }));
    rules.push(json!({ "names": ["clone3"], "action": "SCMP_ACT_ERRNO", "errnoRet": ENOSYS }));
    rules.push(json!({ "names": NEW_MOUNT_API, "action": "SCMP_ACT_ERRNO", "errnoRet": ENOSYS }));
    // sockets: unix, and IPv4/IPv6 (useless without an interface, needed once egress is allowed).
    // Not packet, netlink, vsock, alg, key.
    for fam in [AF_UNIX, AF_INET, AF_INET6] {
        rules.push(json!({
            "names": ["socket"], "action": "SCMP_ACT_ALLOW", "args": [arg(0, fam, "SCMP_CMP_EQ")]
        }));
    }
    if opts.allow_wx {
        rules.push(json!({ "names": ["mmap", "mprotect"], "action": "SCMP_ACT_ALLOW" }));
    } else {
        for prot in [0, PROT_WRITE, PROT_EXEC] {
            rules.push(json!({
                "names": ["mmap", "mprotect"], "action": "SCMP_ACT_ALLOW",
                "args": [{ "index": 2, "value": PROT_WRITE | PROT_EXEC, "valueTwo": prot,
                           "op": "SCMP_CMP_MASKED_EQ" }]
            }));
        }
    }
    if opts.allow_memfd {
        rules.push(json!({ "names": ["memfd_create", "execveat"], "action": "SCMP_ACT_ALLOW" }));
    } else {
        rules.push(json!({
            "names": ["execveat"], "action": "SCMP_ACT_ALLOW",
            "args": [{ "index": 4, "value": AT_EMPTY_PATH, "valueTwo": 0, "op": "SCMP_CMP_MASKED_EQ" }]
        }));
    }
    sc["syscalls"] = Value::Array(rules);
    sc["architectures"] = json!([arch()]);
    Ok(())
}

/// Builds the audited `config.json` for one Computer.
pub fn build_config(p: &BundleParams<'_>) -> Result<Value, OciError> {
    let init = path_str(p.init)?;
    let xvfb = path_str(p.xvfb)?;
    let mut args = vec![
        init,
        "--ctl".to_string(),
        CTL_DIR.to_string(),
        "--".to_string(),
        xvfb,
        format!(":{DISPLAY_NUMBER}"),
        "-screen".to_string(),
        "0".to_string(),
        format!("{}x{}x24", p.size.0, p.size.1),
        "-nolisten".to_string(),
        "tcp".to_string(),
        "-nolisten".to_string(),
        "local".to_string(),
        "-noreset".to_string(),
        "-auth".to_string(),
        XAUTHORITY.to_string(),
    ];
    args.extend(p.xvfb_args.iter().cloned());
    build_config_for(p, args)
}

/// The same hardened bundle as [`build_config`] with `args` as the container's command line (PID 1). The
/// Computer path passes `computer-init -- Xvfb ...`; the headless exec path passes `computer-init -- PROGRAM ...`.
/// Everything else (ids, mounts, seccomp, cgroup resources, rlimits) is identical, so a headless exec is held to
/// the same audit as a desktop.
pub fn build_config_for(p: &BundleParams<'_>, args: Vec<String>) -> Result<Value, OciError> {
    let rootful = p.host.userns_mode == UserNsMode::Rootful;
    let host_uid_for_baseline = if rootful {
        p.host_id_base
            .checked_add(CONTAINER_UID)
            .ok_or_else(|| OciError::Spec("host id range overflows".into()))?
    } else {
        p.host_id_base
    };
    let env = base_env();
    let mut cfg = hardened_config(&OciSpec {
        args,
        uid: CONTAINER_UID,
        host_uid: host_uid_for_baseline,
        memory_bytes: p.limits.memory_bytes,
        pids: p.limits.pids,
        scratch_host_path: path_str(&p.dirs.home)?,
        x11_socket_dir: path_str(&p.dirs.x11)?,
        env,
    })
    .map_err(|e| OciError::Spec(e.to_string()))?;

    let root = cfg
        .pointer_mut("/root")
        .ok_or_else(|| OciError::Spec("no root section".into()))?;
    root["path"] = json!(path_str(p.rootfs)?);

    // Ids. Rootful: the whole range, container 0.. onto this Computer's own host range, so two
    // Computers never share a host uid and nothing maps host root. Rootless: the one id we have.
    let (maps, user) = if rootful {
        (
            json!([{ "containerID": 0, "hostID": p.host_id_base, "size": ID_RANGE_WIDTH }]),
            json!({ "uid": CONTAINER_UID, "gid": CONTAINER_UID }),
        )
    } else {
        (
            json!([{ "containerID": 0, "hostID": p.host_id_base, "size": 1 }]),
            json!({ "uid": 0, "gid": 0 }),
        )
    };
    cfg["linux"]["uidMappings"] = maps.clone();
    cfg["linux"]["gidMappings"] = maps;
    cfg["process"]["user"] = user;

    // Rlimits: the cgroup is the boundary; RLIMIT_NPROC is a backstop at four times the cgroup's
    // pids.max so it never masks a broken cgroup limit.
    cfg["process"]["rlimits"] = json!([
        { "type": "RLIMIT_NOFILE", "hard": 4096, "soft": 4096 },
        { "type": "RLIMIT_CORE", "hard": 0, "soft": 0 },
        { "type": "RLIMIT_NPROC", "hard": p.limits.pids.saturating_mul(4), "soft": p.limits.pids.saturating_mul(4) }
    ]);

    // Mounts the desktop needs, all `nosuid,noexec,nodev`.
    let tmpfs = format!("size={}", p.limits.tmpfs_bytes);
    let mounts = cfg["mounts"]
        .as_array_mut()
        .ok_or_else(|| OciError::Spec("no mounts".into()))?;
    for m in mounts.iter_mut() {
        // Size every tmpfs from the limits instead of the baseline's fixed 64k/64m.
        let dest = m["destination"].as_str().unwrap_or("").to_string();
        if matches!(dest.as_str(), "/tmp" | "/dev/shm") {
            if let Some(opts) = m["options"].as_array_mut() {
                opts.retain(|o| !o.as_str().is_some_and(|s| s.starts_with("size=")));
                opts.push(json!(tmpfs));
            }
        }
    }
    if p.scratch == ScratchKind::Tmpfs {
        // Replace the baseline's host bind with a private, capped tmpfs owned by the workload.
        for m in mounts.iter_mut() {
            if m["destination"] == SCRATCH {
                *m = json!({
                    "destination": SCRATCH, "type": "tmpfs", "source": "tmpfs",
                    "options": ["nosuid", "noexec", "nodev", "mode=0700",
                                format!("uid={CONTAINER_UID}"), format!("gid={CONTAINER_UID}"),
                                format!("size={}", p.limits.tmpfs_bytes)]
                });
            }
        }
    }
    mounts.push(json!({
        "destination": "/var/lib/xkb", "type": "tmpfs", "source": "tmpfs",
        "options": ["nosuid", "noexec", "nodev", "mode=1777", "size=8388608"]
    }));
    mounts.push(json!({
        "destination": "/run/xauth", "type": "bind", "source": path_str(&p.dirs.xauth)?,
        "options": ["rbind", "ro", "nosuid", "noexec", "nodev"]
    }));
    mounts.push(json!({
        "destination": CTL_DIR, "type": "bind", "source": path_str(&p.dirs.ctl)?,
        "options": ["rbind", "rw", "nosuid", "noexec", "nodev"]
    }));
    mounts.push(json!({
        "destination": "/etc/resolv.conf", "type": "bind", "source": path_str(&p.dirs.resolv_conf)?,
        "options": ["bind", "ro", "nosuid", "noexec", "nodev"]
    }));

    // Resources (cgroup). Swap is capped to zero by setting memory+swap equal to memory.
    let l = &p.limits;
    let mut resources = json!({
        "memory": { "limit": l.memory_bytes, "swap": l.memory_bytes },
        "pids": { "limit": l.pids },
        "cpu": { "quota": u64::from(l.cpu_millis) * 100, "period": 100_000 },
        "devices": [{ "allow": false, "access": "rwm" }]
    });
    if p.host.limits.io_weight {
        resources["blockIO"] = json!({ "weight": l.io_weight });
    }
    if rootful || p.host.cgroup_writable {
        cfg["linux"]["resources"] = resources;
        cfg["linux"]["cgroupsPath"] = json!(p.cgroup_path);
    } else {
        cfg["linux"].as_object_mut().map(|o| o.remove("resources"));
    }
    if p.host.ipv6 {
        cfg["linux"]["sysctl"] = json!({
            "net.ipv6.conf.all.disable_ipv6": "1",
            "net.ipv6.conf.default.disable_ipv6": "1"
        });
    }
    cfg["process"]["oomScoreAdj"] = json!(0);
    cfg["annotations"] = json!({
        "cloud.tasmanian.computer": p.container_id,
        "cloud.tasmanian.tier": "container",
    });

    refine_seccomp(&mut cfg, p.seccomp)?;

    let problems = audit(&cfg, p.host.userns_mode, p.seccomp);
    if problems.is_empty() {
        Ok(cfg)
    } else {
        Err(OciError::Spec(format!(
            "the generated bundle is weaker than the rules: {}",
            problems.join("; ")
        )))
    }
}

fn base_env() -> Vec<String> {
    vec![
        "PATH=/usr/local/bin:/usr/bin:/bin".into(),
        format!("HOME={SCRATCH}"),
        "TMPDIR=/tmp".into(),
        "XDG_RUNTIME_DIR=/tmp".into(),
        format!("DISPLAY=:{DISPLAY_NUMBER}"),
        format!("XAUTHORITY={XAUTHORITY}"),
        "LANG=C.UTF-8".into(),
    ]
}

/// Everything wrong with a container-tier `config.json`; empty when it meets the rules.
pub fn audit(cfg: &Value, mode: UserNsMode, seccomp: SeccompOptions) -> Vec<String> {
    let mut out: Vec<String> = weaknesses(cfg);
    if mode == UserNsMode::Rootless {
        // The one accepted exception, stated in the docs: uid 0 inside an unprivileged user
        // namespace, mapped to the gateway's own unprivileged uid, with every capability set empty.
        out.retain(|w| w != "the process runs as root");
    }
    let mut weak = |m: String| out.push(m);
    let ns: Vec<&str> = cfg
        .pointer("/linux/namespaces")
        .and_then(Value::as_array)
        .map(|a| a.iter().filter_map(|n| n["type"].as_str()).collect())
        .unwrap_or_default();
    if !ns.contains(&"cgroup") {
        weak("no cgroup namespace".into());
    }
    if cfg.get("hooks").is_some() {
        weak("the bundle declares runtime hooks, which run host code".into());
    }
    if cfg.pointer("/linux/devices").is_some() {
        weak("the bundle adds device nodes".into());
    }
    match cfg.pointer("/root/path").and_then(Value::as_str) {
        Some(p) if Path::new(p).is_absolute() && p != "/" && !p.contains("..") => {}
        _ => weak("the rootfs path is not an absolute, canonical, non-root path".into()),
    }
    // Id mappings: never host root, never a system id, and not shared with anything else we know.
    for key in ["uidMappings", "gidMappings"] {
        let maps = cfg
            .pointer(&format!("/linux/{key}"))
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        if maps.is_empty() {
            weak(format!("no {key}"));
        }
        for m in &maps {
            let host = m["hostID"].as_u64().unwrap_or(0);
            let size = m["size"].as_u64().unwrap_or(0);
            let floor = if mode == UserNsMode::Rootful {
                65536
            } else {
                1
            };
            if host < floor || size == 0 {
                weak(format!(
                    "{key} maps host id {host} (below {floor}) or is empty"
                ));
            }
            if mode == UserNsMode::Rootful && size > u64::from(ID_RANGE_WIDTH) {
                weak(format!("{key} maps more than one Computer's range"));
            }
        }
    }
    // cgroup limits.
    let res = cfg.pointer("/linux/resources");
    if let Some(res) = res {
        let mem = res.pointer("/memory/limit").and_then(Value::as_u64);
        let swap = res.pointer("/memory/swap").and_then(Value::as_u64);
        if mem.is_none() || swap != mem {
            weak("swap is not capped to zero (memory.swap must equal memory.limit)".into());
        }
        if res.pointer("/cpu/quota").and_then(Value::as_u64).is_none() {
            weak("no cpu quota".into());
        }
        match cfg.pointer("/linux/cgroupsPath").and_then(Value::as_str) {
            Some(p) if p.starts_with('/') && p.len() > 1 && !p.contains("..") => {}
            _ => weak("no private cgroup path".into()),
        }
    } else if mode == UserNsMode::Rootful {
        weak("a rootful container without cgroup resources".into());
    }
    // The X socket directory must be this Computer's own, never the host's shared one.
    if let Some(mounts) = cfg["mounts"].as_array() {
        for m in mounts {
            if m["destination"] == "/tmp/.X11-unix" {
                let src = m["source"].as_str().unwrap_or("");
                if src == "/tmp/.X11-unix" || src.starts_with("/tmp/.X11-unix/") {
                    weak("the host's shared /tmp/.X11-unix is exposed".into());
                }
            }
        }
    }
    // Seccomp argument filters.
    let rules = cfg
        .pointer("/linux/seccomp/syscalls")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let unconditional = |name: &str| {
        rules.iter().any(|r| {
            r["action"] == "SCMP_ACT_ALLOW"
                && r.get("args")
                    .and_then(Value::as_array)
                    .is_none_or(Vec::is_empty)
                && r["names"]
                    .as_array()
                    .is_some_and(|n| n.iter().any(|x| x == name))
        })
    };
    for name in ["clone", "socket"] {
        if unconditional(name) {
            weak(format!("seccomp allows {name} without argument filters"));
        }
    }
    if unconditional("clone3") {
        weak("seccomp allows clone3, whose namespace flags cannot be filtered".into());
    }
    if !seccomp.allow_wx {
        for name in ["mmap", "mprotect"] {
            if unconditional(name) {
                weak(format!("seccomp allows {name} with write+execute"));
            }
        }
    }
    if !seccomp.allow_memfd {
        for name in ["memfd_create", "execveat"] {
            if unconditional(name) {
                weak(format!(
                    "seccomp allows {name} (fileless execution bypasses noexec)"
                ));
            }
        }
    }
    let clone_filtered = rules.iter().any(|r| {
        r["names"]
            .as_array()
            .is_some_and(|n| n.iter().any(|x| x == "clone"))
            && r["args"].as_array().is_some_and(|a| {
                a.iter().any(|c| {
                    c["op"] == "SCMP_CMP_MASKED_EQ"
                        && c["index"] == 0
                        && c["valueTwo"] == 0
                        && c["value"]
                            .as_u64()
                            .is_some_and(|m| m & CLONE_NEW_MASK == CLONE_NEW_MASK)
                })
            })
    });
    if !clone_filtered {
        weak("clone is not filtered against every namespace flag".into());
    }
    out
}

/// The process definition for `runc exec`: the container's own process section with the
/// workload's program, arguments, environment and limits.
pub fn exec_process(cfg: &Value, w: &WorkloadSpec, wrapper: &[String]) -> Result<Value, OciError> {
    w.validate().map_err(|e| OciError::Invalid(e.to_string()))?;
    let mut p = cfg
        .get("process")
        .cloned()
        .ok_or_else(|| OciError::Spec("no process section".into()))?;
    let program = path_str(&w.program)?;
    let mut args: Vec<String> = wrapper.to_vec();
    args.push(program);
    args.extend(w.args.iter().cloned());
    p["args"] = json!(args);
    let mut env = base_env();
    for (k, v) in &w.env {
        env.retain(|e| !e.starts_with(&format!("{k}=")));
        env.push(format!("{k}={v}"));
    }
    p["env"] = json!(env);
    p["cwd"] = json!(SCRATCH);
    let l = w.limits;
    p["rlimits"] = json!([
        { "type": "RLIMIT_CPU", "hard": l.cpu_seconds, "soft": l.cpu_seconds },
        { "type": "RLIMIT_NOFILE", "hard": l.open_files, "soft": l.open_files },
        { "type": "RLIMIT_FSIZE", "hard": l.file_size_bytes, "soft": l.file_size_bytes },
        { "type": "RLIMIT_CORE", "hard": 0, "soft": 0 },
        { "type": "RLIMIT_NPROC", "hard": l.processes, "soft": l.processes }
    ]);
    // A hog loses to the desktop when the memory ceiling is hit.
    p["oomScoreAdj"] = json!(500);
    Ok(p)
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;
    use crate::host::{CgroupMode, LimitSupport};

    pub(crate) fn host(mode: UserNsMode) -> HostCaps {
        HostCaps {
            euid: if mode == UserNsMode::Rootful { 0 } else { 1000 },
            userns_mode: mode,
            userns_available: true,
            cgroup: CgroupMode::V1,
            cgroup_root: PathBuf::from("/sys/fs/cgroup"),
            cgroup_writable: true,
            limits: LimitSupport {
                memory: true,
                swap: true,
                pids: true,
                cpu: true,
                io_weight: true,
            },
            ipv6: true,
            nft: None,
            seccomp: true,
        }
    }

    fn params<'a>(
        h: &'a HostCaps,
        limits: &'a ContainerLimits,
        dirs: &'a SessionDirs,
        base: u32,
    ) -> BundleParams<'a> {
        BundleParams {
            container_id: "cmp_00",
            rootfs: Path::new("/var/lib/computers/rootfs/abc"),
            init: Path::new("/usr/libexec/computer-init"),
            xvfb: Path::new("/usr/bin/Xvfb"),
            xvfb_args: &[],
            size: (640, 480),
            host_id_base: base,
            limits,
            host: h,
            cgroup_path: "/tascloud-computers/cmp_00",
            seccomp: SeccompOptions::default(),
            scratch: ScratchKind::HostDir,
            dirs,
        }
    }

    fn dirs() -> SessionDirs {
        SessionDirs {
            home: "/run/s/cmp_00/home".into(),
            x11: "/run/s/cmp_00/x11".into(),
            xauth: "/run/s/cmp_00/xauth".into(),
            ctl: "/run/s/cmp_00/ctl".into(),
            resolv_conf: "/run/s/cmp_00/resolv.conf".into(),
        }
    }

    fn rootful() -> Value {
        let h = host(UserNsMode::Rootful);
        let l = ContainerLimits::default();
        let d = dirs();
        build_config(&params(&h, &l, &d, 0x2000_0000)).unwrap()
    }

    #[test]
    fn the_rootful_bundle_meets_every_rule() {
        let cfg = rootful();
        assert!(audit(&cfg, UserNsMode::Rootful, SeccompOptions::default()).is_empty());
        assert_eq!(cfg["root"]["readonly"], true);
        assert_eq!(cfg["root"]["path"], "/var/lib/computers/rootfs/abc");
        assert_eq!(cfg["process"]["user"]["uid"], 65532);
        assert_eq!(
            cfg["linux"]["resources"]["memory"]["swap"],
            cfg["linux"]["resources"]["memory"]["limit"]
        );
        assert_eq!(cfg["linux"]["resources"]["cpu"]["quota"], 200_000);
        assert_eq!(cfg["linux"]["cgroupsPath"], "/tascloud-computers/cmp_00");
        let args = cfg["process"]["args"].as_array().unwrap();
        assert_eq!(args[0], "/usr/libexec/computer-init");
        assert!(args.iter().any(|a| a == "640x480x24"));
        // The socket directory is the Computer's own.
        let x = cfg["mounts"]
            .as_array()
            .unwrap()
            .iter()
            .find(|m| m["destination"] == "/tmp/.X11-unix")
            .unwrap();
        assert_eq!(x["source"], "/run/s/cmp_00/x11");
        assert!(x["options"]
            .as_array()
            .unwrap()
            .iter()
            .any(|o| o == "noexec"));
        // The id range is this Computer's alone and nothing maps host root.
        assert_eq!(cfg["linux"]["uidMappings"][0]["hostID"], 0x2000_0000u32);
        assert_eq!(cfg["linux"]["uidMappings"][0]["size"], 65536);
    }

    #[test]
    fn two_computers_never_share_host_ids() {
        let h = host(UserNsMode::Rootful);
        let l = ContainerLimits::default();
        let d = dirs();
        let a = build_config(&params(&h, &l, &d, 0x2000_0000)).unwrap();
        let b = build_config(&params(&h, &l, &d, 0x2000_0000 + 65536)).unwrap();
        let range = |c: &Value| {
            let m = &c["linux"]["uidMappings"][0];
            (
                m["hostID"].as_u64().unwrap(),
                m["hostID"].as_u64().unwrap() + m["size"].as_u64().unwrap(),
            )
        };
        let (a0, a1) = range(&a);
        let (b0, b1) = range(&b);
        assert!(a1 <= b0 || b1 <= a0, "ranges overlap");
    }

    #[test]
    fn the_rootless_bundle_is_audited_with_its_one_stated_exception() {
        let h = host(UserNsMode::Rootless);
        let l = ContainerLimits::default();
        let d = dirs();
        let cfg = build_config(&params(&h, &l, &d, 1000)).unwrap();
        assert_eq!(cfg["process"]["user"]["uid"], 0);
        assert_eq!(cfg["linux"]["uidMappings"][0]["size"], 1);
        // As rootful it would be refused.
        assert!(audit(&cfg, UserNsMode::Rootful, SeccompOptions::default())
            .iter()
            .any(|w| w.contains("runs as root")));
        // Capabilities are still empty.
        assert_eq!(cfg["process"]["capabilities"]["effective"], json!([]));
    }

    #[test]
    fn seccomp_has_argument_filters_and_no_banned_syscall() {
        let cfg = rootful();
        let rules = cfg["linux"]["seccomp"]["syscalls"].as_array().unwrap();
        let allowed: Vec<&str> = rules
            .iter()
            .filter(|r| r["action"] == "SCMP_ACT_ALLOW")
            .flat_map(|r| r["names"].as_array().unwrap())
            .filter_map(Value::as_str)
            .collect();
        for banned in computer_session::oci::DENIED_SYSCALLS {
            assert!(!allowed.contains(banned), "{banned} is allowed");
        }
        // clone3 is answered ENOSYS, not allowed.
        assert!(rules
            .iter()
            .any(|r| r["names"] == json!(["clone3"]) && r["errnoRet"] == 38));
        // Nothing allows memfd_create by default.
        assert!(!allowed.contains(&"memfd_create"));
        // socket is allowed for exactly three families.
        let socket: Vec<u64> = rules
            .iter()
            .filter(|r| r["names"] == json!(["socket"]))
            .map(|r| r["args"][0]["value"].as_u64().unwrap())
            .collect();
        assert_eq!(socket, vec![1, 2, 10]);
    }

    /// Breaks the bundle in each way the audit exists to catch, and requires a finding every time.
    fn allow_rule(c: &mut Value, rule: Value) {
        c["linux"]["seccomp"]["syscalls"]
            .as_array_mut()
            .unwrap()
            .push(rule);
    }

    #[test]
    fn every_container_rule_is_checked_by_breaking_it() {
        let good = rootful();
        let findings = |c: &Value| audit(c, UserNsMode::Rootful, SeccompOptions::default());

        type Break = Box<dyn Fn(&mut Value)>;
        let cases: Vec<(&str, Break, &str)> = vec![
            (
                "host root mapped",
                Box::new(|c| c["linux"]["uidMappings"][0]["hostID"] = json!(0)),
                "maps host id",
            ),
            (
                "system id range",
                Box::new(|c| c["linux"]["gidMappings"][0]["hostID"] = json!(1000)),
                "maps host id",
            ),
            (
                "range too wide",
                Box::new(|c| c["linux"]["uidMappings"][0]["size"] = json!(1 << 20)),
                "more than one",
            ),
            (
                "no cgroup ns",
                Box::new(|c| {
                    let a = c["linux"]["namespaces"].as_array_mut().unwrap();
                    a.retain(|n| n["type"] != "cgroup");
                }),
                "no cgroup namespace",
            ),
            (
                "swap allowed",
                Box::new(|c| c["linux"]["resources"]["memory"]["swap"] = json!(u64::MAX)),
                "swap",
            ),
            (
                "no cpu",
                Box::new(|c| {
                    c["linux"]["resources"]
                        .as_object_mut()
                        .unwrap()
                        .remove("cpu");
                }),
                "cpu quota",
            ),
            (
                "no cgroup path",
                Box::new(|c| {
                    c["linux"].as_object_mut().unwrap().remove("cgroupsPath");
                }),
                "cgroup path",
            ),
            (
                "shared x dir",
                Box::new(|c| {
                    for m in c["mounts"].as_array_mut().unwrap() {
                        if m["destination"] == "/tmp/.X11-unix" {
                            m["source"] = json!("/tmp/.X11-unix");
                        }
                    }
                }),
                "shared /tmp/.X11-unix",
            ),
            (
                "hooks",
                Box::new(|c| c["hooks"] = json!({ "prestart": [] })),
                "hooks",
            ),
            (
                "devices",
                Box::new(|c| c["linux"]["devices"] = json!([])),
                "device",
            ),
            (
                "relative root",
                Box::new(|c| c["root"]["path"] = json!("rootfs")),
                "rootfs path",
            ),
            (
                "host root as rootfs",
                Box::new(|c| c["root"]["path"] = json!("/")),
                "rootfs path",
            ),
            (
                "unfiltered clone",
                Box::new(|c| allow_rule(c, json!({"names":["clone"],"action":"SCMP_ACT_ALLOW"}))),
                "clone without argument",
            ),
            (
                "clone3",
                Box::new(|c| allow_rule(c, json!({"names":["clone3"],"action":"SCMP_ACT_ALLOW"}))),
                "clone3",
            ),
            (
                "any socket",
                Box::new(|c| allow_rule(c, json!({"names":["socket"],"action":"SCMP_ACT_ALLOW"}))),
                "socket without",
            ),
            (
                "wx mmap",
                Box::new(|c| allow_rule(c, json!({"names":["mmap"],"action":"SCMP_ACT_ALLOW"}))),
                "write+execute",
            ),
            (
                "memfd",
                Box::new(|c| {
                    allow_rule(
                        c,
                        json!({"names":["memfd_create"],"action":"SCMP_ACT_ALLOW"}),
                    )
                }),
                "memfd_create",
            ),
            (
                "execveat",
                Box::new(|c| {
                    allow_rule(c, json!({"names":["execveat"],"action":"SCMP_ACT_ALLOW"}))
                }),
                "execveat",
            ),
            (
                "ptrace",
                Box::new(|c| allow_rule(c, json!({"names":["ptrace"],"action":"SCMP_ACT_ALLOW"}))),
                "ptrace",
            ),
            (
                "unshare",
                Box::new(|c| allow_rule(c, json!({"names":["unshare"],"action":"SCMP_ACT_ALLOW"}))),
                "unshare",
            ),
            (
                "clone filter weakened",
                Box::new(|c| {
                    for r in c["linux"]["seccomp"]["syscalls"].as_array_mut().unwrap() {
                        if r["names"] == json!(["clone"]) {
                            r["args"][0]["value"] = json!(0x1000_0000u64);
                        }
                    }
                }),
                "clone is not filtered",
            ),
            (
                "netns joined by path",
                Box::new(|c| {
                    for n in c["linux"]["namespaces"].as_array_mut().unwrap() {
                        if n["type"] == "network" {
                            n["path"] = json!("/proc/1/ns/net");
                        }
                    }
                }),
                "joined by path",
            ),
            (
                "writable root",
                Box::new(|c| c["root"]["readonly"] = json!(false)),
                "writable",
            ),
            (
                "caps",
                Box::new(|c| c["process"]["capabilities"]["effective"] = json!(["CAP_SYS_ADMIN"])),
                "capability",
            ),
        ];
        assert!(findings(&good).is_empty());
        for (name, mutate, expect) in cases {
            let mut c = good.clone();
            mutate(&mut c);
            let f = findings(&c);
            assert!(
                f.iter().any(|w| w.contains(expect)),
                "breaking {name} must be reported (expected {expect:?}); got {f:?}"
            );
        }
    }

    #[test]
    fn relaxations_are_explicit_and_audited() {
        let h = host(UserNsMode::Rootful);
        let l = ContainerLimits::default();
        let d = dirs();
        let mut p = params(&h, &l, &d, 0x2000_0000);
        p.seccomp = SeccompOptions {
            allow_wx: true,
            allow_memfd: true,
        };
        let cfg = build_config(&p).unwrap();
        // Fine under the relaxed options, a finding under the defaults.
        assert!(audit(&cfg, UserNsMode::Rootful, p.seccomp).is_empty());
        let strict = audit(&cfg, UserNsMode::Rootful, SeccompOptions::default());
        assert!(
            strict.iter().any(|w| w.contains("memfd_create")),
            "{strict:?}"
        );
        assert!(
            strict.iter().any(|w| w.contains("write+execute")),
            "{strict:?}"
        );
    }

    #[test]
    fn exec_processes_inherit_the_container_restrictions() {
        let cfg = rootful();
        let mut w = WorkloadSpec::new("/usr/bin/app", &["--x"]);
        w.env = vec![("FOO".into(), "bar".into())];
        let p = exec_process(&cfg, &w, &[]).unwrap();
        assert_eq!(p["args"], json!(["/usr/bin/app", "--x"]));
        assert_eq!(p["noNewPrivileges"], true);
        assert_eq!(p["user"]["uid"], 65532);
        assert_eq!(p["capabilities"]["bounding"], json!([]));
        assert_eq!(p["cwd"], "/scratch");
        assert!(p["env"].as_array().unwrap().iter().any(|e| e == "FOO=bar"));
        assert!(p["env"]
            .as_array()
            .unwrap()
            .iter()
            .any(|e| e == "DISPLAY=:1"));
        assert_eq!(p["oomScoreAdj"], 500);
        // RLIMIT_AS is never set: the cgroup is the memory boundary.
        assert!(!p["rlimits"]
            .as_array()
            .unwrap()
            .iter()
            .any(|r| r["type"] == "RLIMIT_AS"));
        // Dangerous workloads are refused before they reach the runtime.
        let mut bad = WorkloadSpec::new("/usr/bin/app", &[]);
        bad.env = vec![("LD_PRELOAD".into(), "/tmp/x".into())];
        assert!(exec_process(&cfg, &bad, &[]).is_err());
        assert!(exec_process(&cfg, &WorkloadSpec::new("relative", &[]), &[]).is_err());
        // A launcher goes in front, and the workload stays an argument of it.
        let wrapped = exec_process(&cfg, &w, &["/usr/libexec/launch".into(), "--".into()]).unwrap();
        assert_eq!(
            wrapped["args"],
            json!(["/usr/libexec/launch", "--", "/usr/bin/app", "--x"])
        );
    }
}
