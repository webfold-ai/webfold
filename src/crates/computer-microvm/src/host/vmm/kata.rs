//! The Kata Containers driver: a configuration generator and a `kata-runtime` OCI CLI driver.
//!
//! Kata runs an OCI bundle inside a lightweight VM. Here the "container" is the guest agent
//! (`computer-guest-agent --serve-vsock`), which then starts the display and the workloads inside
//! the Kata guest; the same guest rootfs a container backend would use as its OCI rootfs is the
//! `root.path` of the bundle. Differences from the Firecracker driver that matter:
//!
//! * the VM boundary is Kata's (its hypervisor, its guest kernel and agent), and so is its
//!   containment of the VMM; this driver does not run a jailer;
//! * there is no network: `internetworking_model = "none"` and a network namespace with no
//!   interfaces. The generated configuration also sets `shared_fs = "none"` so no host directory is
//!   shared into the guest (the root file system travels as a block device);
//! * the session key reaches the agent in the container environment, because a config drive is not
//!   Kata's model. The key is defence in depth only here (see the document).
//!
//! **Status.** The configuration and bundle generators and the CLI driver are tested (the CLI
//! against a strict fake `kata-runtime` script). Nothing here has been run against a real Kata
//! installation: the configuration keys and the hybrid-vsock socket path are written from the
//! upstream documentation and must be verified against the installed release.

use super::{LaunchRequest, Vmm, VmmDriver, VmmFacts};
use crate::host::config::{MicroVmConfig, VmmFamily};
use crate::host::error::MicroVmError;
use crate::host::link::{Connector, VsockUds};
use computer_session::oci::{hardened_config, OciSpec};
use serde_json::{json, Value};
use std::io::Read;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// Operator settings for the Kata driver.
#[derive(Clone, Debug)]
pub struct KataSettings {
    /// The `kata-runtime` binary.
    pub runtime: PathBuf,
    /// The hypervisor binary named in the generated configuration (cloud-hypervisor).
    pub hypervisor: PathBuf,
    /// The guest kernel Kata boots.
    pub kernel: PathBuf,
    /// Kata's guest image (the small image holding kata-agent).
    pub guest_image: PathBuf,
    /// The OCI root file system directory (holds the guest agent, Xvfb and the workloads).
    pub rootfs_dir: PathBuf,
    /// `kata-runtime --root`: where it keeps container state.
    pub run_root: PathBuf,
    /// Where Kata's cloud-hypervisor exposes the hybrid vsock socket; `{id}` is the sandbox id.
    pub vsock_socket_template: String,
}

impl KataSettings {
    /// Upstream-default locations; verify against the installed release.
    pub fn new(rootfs_dir: impl Into<PathBuf>) -> Self {
        Self {
            runtime: PathBuf::from("/opt/kata/bin/kata-runtime"),
            hypervisor: PathBuf::from("/opt/kata/bin/cloud-hypervisor"),
            kernel: PathBuf::from("/opt/kata/share/kata-containers/vmlinux.container"),
            guest_image: PathBuf::from("/opt/kata/share/kata-containers/kata-containers.img"),
            rootfs_dir: rootfs_dir.into(),
            run_root: PathBuf::from("/run/computers-kata"),
            vsock_socket_template: "/run/vc/vm/{id}/clh.sock".into(),
        }
    }
}

fn quote(p: &Path) -> String {
    // TOML basic string: the paths come from validated configuration, but escape anyway.
    let s = p.to_string_lossy();
    format!("\"{}\"", s.replace('\\', "\\\\").replace('"', "\\\""))
}

/// The Kata `configuration.toml` for one Computer.
pub fn render_kata_config(cfg: &MicroVmConfig, k: &KataSettings) -> String {
    let mut s = String::new();
    s.push_str("# Generated. Do not edit: one file per Computer.\n");
    s.push_str("[hypervisor.clh]\n");
    s.push_str(&format!("path = {}\n", quote(&k.hypervisor)));
    s.push_str(&format!("kernel = {}\n", quote(&k.kernel)));
    s.push_str(&format!("image = {}\n", quote(&k.guest_image)));
    s.push_str("rootfs_type = \"ext4\"\n");
    s.push_str(&format!("default_vcpus = {}\n", cfg.resources.vcpus));
    s.push_str(&format!("default_maxvcpus = {}\n", cfg.resources.vcpus));
    s.push_str(&format!("default_memory = {}\n", cfg.resources.mem_mib));
    s.push_str("default_bridges = 1\n");
    s.push_str("shared_fs = \"none\"\n");
    s.push_str("disable_block_device_use = false\n");
    s.push_str("block_device_driver = \"virtio-blk\"\n");
    s.push_str("enable_iothreads = false\n");
    s.push_str("disable_vhost_net = true\n");
    s.push_str("use_vsock = true\n");
    s.push_str("kernel_params = \"ipv6.disable=1\"\n");
    s.push_str("\n[agent.kata]\n");
    s.push_str("kernel_modules = []\n");
    s.push_str("dial_timeout = 45\n");
    s.push_str("\n[runtime]\n");
    s.push_str("internetworking_model = \"none\"\n");
    s.push_str("disable_new_netns = false\n");
    s.push_str("sandbox_cgroup_only = true\n");
    s.push_str("enable_pprof = false\n");
    s.push_str("disable_guest_seccomp = false\n");
    s
}

/// The bundle's `config.json`: the hardened container configuration with the host paths taken out
/// and the user namespace dropped (the VM is the boundary; Kata does not map user namespaces).
pub fn kata_bundle(
    cfg: &MicroVmConfig,
    k: &KataSettings,
    guest_config_json: &str,
) -> Result<Value, MicroVmError> {
    let spec = OciSpec {
        args: vec!["/sbin/computer-guest-agent".into(), "--serve-vsock".into()],
        uid: cfg.guest_user.0,
        host_uid: cfg.guest_user.0.max(1),
        memory_bytes: u64::from(cfg.resources.mem_mib) << 20,
        pids: cfg.resources.pids_max.max(64),
        scratch_host_path: "/unused/scratch".into(),
        x11_socket_dir: "/unused/x11".into(),
        env: vec![
            "PATH=/usr/local/bin:/usr/bin:/bin".into(),
            format!("COMPUTER_GUEST_CONFIG={guest_config_json}"),
        ],
    };
    let mut v = hardened_config(&spec).map_err(|e| MicroVmError::Config(e.to_string()))?;
    let root = v
        .get_mut("root")
        .and_then(Value::as_object_mut)
        .ok_or_else(|| MicroVmError::Config("bundle has no root".into()))?;
    root.insert("path".into(), json!(k.rootfs_dir.to_string_lossy()));
    root.insert("readonly".into(), json!(true));
    // No host path in any mount: bind mounts become tmpfs.
    if let Some(mounts) = v.get_mut("mounts").and_then(Value::as_array_mut) {
        for m in mounts.iter_mut() {
            if m.get("type").and_then(Value::as_str) == Some("bind") {
                let dest = m.get("destination").cloned().unwrap_or(Value::Null);
                *m = json!({
                    "destination": dest, "type": "tmpfs", "source": "tmpfs",
                    "options": ["nosuid", "noexec", "nodev", "mode=1777", "size=256m"]
                });
            }
        }
    }
    if let Some(lx) = v.get_mut("linux").and_then(Value::as_object_mut) {
        if let Some(ns) = lx.get_mut("namespaces").and_then(Value::as_array_mut) {
            ns.retain(|n| n.get("type").and_then(Value::as_str) != Some("user"));
        }
        lx.remove("uidMappings");
        lx.remove("gidMappings");
    }
    Ok(v)
}

/// Weaknesses of a Kata bundle: the container audit, minus the user-namespace rule (documented
/// deviation), plus "no host path anywhere".
pub fn kata_bundle_weaknesses(v: &Value) -> Vec<String> {
    let mut w: Vec<String> = computer_session::oci::weaknesses(v)
        .into_iter()
        .filter(|m| m != "no user namespace")
        .collect();
    if let Some(mounts) = v.get("mounts").and_then(Value::as_array) {
        for m in mounts {
            if m.get("type").and_then(Value::as_str) == Some("bind") {
                w.push(format!(
                    "mount {} is a host bind mount",
                    m.get("destination").and_then(Value::as_str).unwrap_or("?")
                ));
            }
        }
    }
    w
}

/// The Kata driver.
pub struct KataDriver {
    settings: KataSettings,
}

impl KataDriver {
    /// A driver.
    pub fn new(settings: KataSettings) -> Self {
        Self { settings }
    }
}

struct Cli {
    runtime: PathBuf,
    config: PathBuf,
    root: PathBuf,
}

impl Cli {
    fn command(&self, args: &[&str]) -> Command {
        let mut c = Command::new(&self.runtime);
        c.arg("--config")
            .arg(&self.config)
            .arg("--root")
            .arg(&self.root)
            .args(args)
            .env_clear()
            .env("PATH", "/usr/sbin:/usr/bin:/sbin:/bin")
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .process_group(0);
        c
    }

    /// Runs a command with a deadline; returns (success, stdout, stderr).
    fn run(
        &self,
        args: &[&str],
        timeout: Duration,
    ) -> Result<(bool, String, String), MicroVmError> {
        let mut child = self
            .command(args)
            .spawn()
            .map_err(|e| MicroVmError::Spawn(format!("{}: {e}", self.runtime.display())))?;
        let deadline = Instant::now() + timeout;
        loop {
            match child.try_wait() {
                Ok(Some(st)) => {
                    let mut out = String::new();
                    let mut err = String::new();
                    if let Some(mut o) = child.stdout.take() {
                        let _ = o.by_ref().take(64 * 1024).read_to_string(&mut out);
                    }
                    if let Some(mut e) = child.stderr.take() {
                        let _ = e.by_ref().take(64 * 1024).read_to_string(&mut err);
                    }
                    return Ok((st.success(), out, err));
                }
                Ok(None) if Instant::now() < deadline => {
                    std::thread::sleep(Duration::from_millis(10))
                }
                Ok(None) => {
                    let _ = child.kill();
                    let _ = child.wait();
                    return Err(MicroVmError::Timeout("kata-runtime"));
                }
                Err(e) => return Err(MicroVmError::Spawn(e.to_string())),
            }
        }
    }
}

struct KataVmm {
    cli: Arc<Cli>,
    id: String,
    bundle: PathBuf,
    vsock: PathBuf,
    pid_file: PathBuf,
    facts: VmmFacts,
    cleaned: bool,
}

impl KataVmm {
    fn status(&self) -> Option<String> {
        let (ok, out, _) = self
            .cli
            .run(&["state", &self.id], Duration::from_secs(5))
            .ok()?;
        if !ok {
            return None;
        }
        serde_json::from_str::<Value>(&out)
            .ok()?
            .get("status")
            .and_then(Value::as_str)
            .map(str::to_owned)
    }
}

impl Vmm for KataVmm {
    fn connector(&self) -> Arc<dyn Connector> {
        Arc::new(VsockUds {
            path: self.vsock.clone(),
        })
    }
    fn is_running(&mut self) -> bool {
        matches!(self.status().as_deref(), Some("running" | "created"))
    }
    fn request_stop(&mut self) {
        let _ = self
            .cli
            .run(&["kill", &self.id, "TERM"], Duration::from_secs(5));
    }
    fn wait_exit(&mut self, timeout: Duration) -> bool {
        let deadline = Instant::now() + timeout;
        while Instant::now() < deadline {
            if !self.is_running() {
                return true;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        !self.is_running()
    }
    fn kill(&mut self) {
        let _ = self
            .cli
            .run(&["kill", &self.id, "KILL"], Duration::from_secs(5));
        let _ = self
            .cli
            .run(&["delete", "--force", &self.id], Duration::from_secs(10));
    }
    fn kill_switch(&self) -> Arc<dyn Fn() + Send + Sync> {
        let cli = self.cli.clone();
        let id = self.id.clone();
        Arc::new(move || {
            let _ = cli.run(&["kill", &id, "KILL"], Duration::from_secs(5));
        })
    }
    fn pids(&self) -> Vec<u32> {
        std::fs::read_to_string(&self.pid_file)
            .ok()
            .and_then(|s| s.trim().parse().ok())
            .into_iter()
            .collect()
    }
    fn cleanup(&mut self) {
        if self.cleaned {
            return;
        }
        self.kill();
        self.cleaned = true;
        let _ = std::fs::remove_dir_all(&self.bundle);
        let _ = std::fs::remove_file(&self.cli.config);
    }
    fn facts(&self) -> VmmFacts {
        self.facts.clone()
    }
    fn output_tail(&self) -> String {
        String::new()
    }
}

impl Drop for KataVmm {
    fn drop(&mut self) {
        self.cleanup();
    }
}

impl VmmDriver for KataDriver {
    fn name(&self) -> &'static str {
        "kata"
    }

    fn family(&self) -> VmmFamily {
        VmmFamily::Pci
    }

    fn launch(&self, req: &LaunchRequest<'_>) -> Result<Box<dyn Vmm>, MicroVmError> {
        let cfg = req.cfg;
        if cfg.has_network() {
            return Err(MicroVmError::Config(
                "the Kata driver supports only the no-network mode".into(),
            ));
        }
        let k = &self.settings;
        let id = crate::host::jail::jail_id(req.computer_id)?;
        let bundle = req.state_dir.join("bundle");
        let config_toml = req.state_dir.join("kata.toml");
        std::fs::create_dir(&bundle).map_err(|e| MicroVmError::Stage(format!("bundle: {e}")))?;
        // The block carries the session key; the agent reads it from the environment as JSON.
        let block = req.guest_cfg_block.clone();
        let end = block.iter().position(|b| *b == 0).unwrap_or(block.len());
        let json_text = String::from_utf8(block[..end].to_vec())
            .map_err(|_| MicroVmError::Config("guest configuration is not UTF-8".into()))?;
        let bundle_json = kata_bundle(cfg, k, &json_text)?;
        let weak = kata_bundle_weaknesses(&bundle_json);
        if !weak.is_empty() {
            return Err(MicroVmError::Hardening(format!(
                "the generated bundle is weak: {}",
                weak.join("; ")
            )));
        }
        let write = |p: &Path, bytes: &[u8]| {
            use std::io::Write;
            use std::os::unix::fs::OpenOptionsExt;
            std::fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .mode(0o600)
                .open(p)
                .and_then(|mut f| f.write_all(bytes))
                .map_err(|e| MicroVmError::Stage(format!("{}: {e}", p.display())))
        };
        write(
            &bundle.join("config.json"),
            &serde_json::to_vec(&bundle_json).map_err(|e| MicroVmError::Config(e.to_string()))?,
        )?;
        write(&config_toml, render_kata_config(cfg, k).as_bytes())?;
        let pid_file = req.state_dir.join("kata.pid");
        let cli = Arc::new(Cli {
            runtime: k.runtime.clone(),
            config: config_toml,
            root: k.run_root.clone(),
        });
        let facts = VmmFacts {
            vmm: "kata",
            jailed: false,
            seccomp: true,
            netns: true,
            cgroup: true,
            pid_ns: true,
            nics: 0,
            drives_read_only: true,
            host_mounts: 0,
        };
        let vmm = KataVmm {
            cli: cli.clone(),
            id: id.clone(),
            bundle: bundle.clone(),
            vsock: PathBuf::from(k.vsock_socket_template.replace("{id}", &id)),
            pid_file: pid_file.clone(),
            facts,
            cleaned: false,
        };
        let t = cfg.timeouts.api_request.max(Duration::from_secs(30));
        let bundle_s = bundle.to_string_lossy().into_owned();
        let pid_s = pid_file.to_string_lossy().into_owned();
        for args in [
            vec![
                "create",
                "--bundle",
                bundle_s.as_str(),
                "--pid-file",
                pid_s.as_str(),
                id.as_str(),
            ],
            vec!["start", id.as_str()],
        ] {
            let (ok, _out, err) = cli.run(&args, t)?;
            if !ok {
                let first = err
                    .lines()
                    .next()
                    .unwrap_or("")
                    .chars()
                    .take(200)
                    .collect::<String>();
                return Err(MicroVmError::Spawn(format!(
                    "kata-runtime {} failed: {first}",
                    args[0]
                )));
            }
        }
        if vmm.status().as_deref() != Some("running") {
            return Err(MicroVmError::VmmExited(
                "the container is not running after start".into(),
            ));
        }
        Ok(Box::new(vmm))
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;
    use crate::host::config::{GuestImage, JailMode};
    use std::os::unix::fs::PermissionsExt;

    fn cfg() -> MicroVmConfig {
        MicroVmConfig::new(
            "/state",
            GuestImage::new("/k/vmlinux", "/k/rootfs.ext4"),
            JailMode::Unjailed,
        )
    }

    fn settings() -> KataSettings {
        KataSettings::new("/var/lib/computers/rootfs")
    }

    #[test]
    fn the_runtime_configuration_denies_network_and_shared_directories() {
        let t = render_kata_config(&cfg(), &settings());
        for line in [
            "internetworking_model = \"none\"",
            "shared_fs = \"none\"",
            "disable_vhost_net = true",
            "use_vsock = true",
            "default_vcpus = 2",
            "default_memory = 2048",
            "disable_guest_seccomp = false",
            "sandbox_cgroup_only = true",
            "enable_pprof = false",
        ] {
            assert!(t.lines().any(|l| l == line), "missing {line:?} in\n{t}");
        }
        assert!(!t.contains("virtio-fs"), "no file sharing");
        // Structural sanity: every non-comment, non-blank line is a section header or key = value.
        for l in t
            .lines()
            .filter(|l| !l.trim().is_empty() && !l.starts_with('#'))
        {
            assert!(
                l.starts_with('[') && l.ends_with(']') || l.contains(" = "),
                "{l}"
            );
        }
    }

    #[test]
    fn quoting_cannot_break_out_of_a_toml_string() {
        let mut k = settings();
        k.kernel = PathBuf::from("/a\"b\\c");
        let t = render_kata_config(&cfg(), &k);
        assert!(t.contains("kernel = \"/a\\\"b\\\\c\""));
    }

    #[test]
    fn the_bundle_has_no_host_path_no_capability_and_the_guest_rootfs() {
        let b = kata_bundle(&cfg(), &settings(), "{\"v\":1}").unwrap();
        assert_eq!(b["root"]["path"], "/var/lib/computers/rootfs");
        assert_eq!(b["root"]["readonly"], true);
        assert_eq!(
            b["process"]["args"],
            json!(["/sbin/computer-guest-agent", "--serve-vsock"])
        );
        assert_eq!(kata_bundle_weaknesses(&b), Vec::<String>::new());
        let text = serde_json::to_string(&b).unwrap();
        assert!(!text.contains("/unused/"), "host placeholder paths removed");
        assert!(b["process"]["env"]
            .as_array()
            .unwrap()
            .iter()
            .any(|e| e.as_str().unwrap().starts_with("COMPUTER_GUEST_CONFIG={")));
        // The audit does catch a host bind mount if one sneaks back in.
        let mut bad = b.clone();
        bad["mounts"].as_array_mut().unwrap().push(json!({"destination":"/h","type":"bind","source":"/home","options":["rbind","rw","noexec","nosuid"]}));
        assert!(!kata_bundle_weaknesses(&bad).is_empty());
        assert!(
            b["linux"]["namespaces"]
                .as_array()
                .unwrap()
                .iter()
                .any(|n| n["type"] == "network"),
            "a network namespace with no interface"
        );
    }

    /// A fake `kata-runtime`: strict about its arguments, keeps state in files next to it.
    fn fake_runtime(dir: &Path) -> PathBuf {
        let p = dir.join("kata-runtime");
        let script = r#"#!/bin/sh
set -u
STATE="$(dirname "$0")/state"
mkdir -p "$STATE"
[ "$1" = "--config" ] || { echo "expected --config first" >&2; exit 64; }
[ -f "$2" ] || { echo "config file missing" >&2; exit 65; }
[ "$3" = "--root" ] || { echo "expected --root" >&2; exit 64; }
shift 4
cmd="$1"; shift
case "$cmd" in
  create)
    [ "$1" = "--bundle" ] && [ -f "$2/config.json" ] || { echo "bad create args" >&2; exit 64; }
    [ "$3" = "--pid-file" ] || { echo "bad create args" >&2; exit 64; }
    echo 4242 > "$4"
    [ ! -e "$STATE/$5" ] || { echo "exists" >&2; exit 1; }
    echo created > "$STATE/$5" ;;
  start)
    [ "$(cat "$STATE/$1" 2>/dev/null)" = created ] || { echo "not created" >&2; exit 1; }
    echo running > "$STATE/$1" ;;
  state)
    s="$(cat "$STATE/$1" 2>/dev/null)" || { echo "no such container" >&2; exit 1; }
    printf '{"ociVersion":"1.0.2","id":"%s","status":"%s"}\n' "$1" "$s" ;;
  kill)
    echo stopped > "$STATE/$1" ;;
  delete)
    [ "$1" = "--force" ] || { echo "bad delete args" >&2; exit 64; }
    rm -f "$STATE/$2" ;;
  *) echo "unknown $cmd" >&2; exit 64 ;;
esac
"#;
        std::fs::write(&p, script).unwrap();
        std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o755)).unwrap();
        p
    }

    #[test]
    fn the_oci_lifecycle_against_a_strict_fake_runtime() {
        let d = tempfile::tempdir().unwrap();
        let mut k = settings();
        k.runtime = fake_runtime(d.path());
        k.run_root = d.path().join("root");
        k.vsock_socket_template = format!("{}/{{id}}.sock", d.path().display());
        let state = d.path().join("st");
        std::fs::create_dir(&state).unwrap();
        let drv = KataDriver::new(k);
        let c = cfg();
        let block = crate::guest::GuestConfig {
            v: 1,
            key: "ab".repeat(32),
            width: 1280,
            height: 800,
            port: 10240,
            uid: 1000,
            gid: 1000,
            network: false,
            scratch_noexec: true,
            exit: crate::guest::ExitMode::Poweroff,
        }
        .to_block()
        .unwrap();
        let mut vmm = drv
            .launch(&LaunchRequest {
                computer_id: "cmp_00000000000000000000000000000001",
                cfg: &c,
                state_dir: &state,
                guest_cfg_block: block,
            })
            .unwrap();
        assert!(vmm.is_running());
        assert_eq!(vmm.pids(), vec![4242]);
        assert!(vmm.facts().nics == 0 && vmm.facts().host_mounts == 0);
        assert!(vmm
            .connector()
            .describe()
            .ends_with("cmp-00000000000000000000000000000001.sock"));
        vmm.request_stop();
        assert!(
            vmm.wait_exit(Duration::from_secs(2)),
            "the fake marks the container stopped"
        );
        vmm.cleanup();
        assert!(!state.join("bundle").exists() && !state.join("kata.toml").exists());
        vmm.cleanup(); // idempotent
    }

    #[test]
    fn a_failing_runtime_is_an_error_and_leaves_nothing_behind() {
        let d = tempfile::tempdir().unwrap();
        let mut k = settings();
        k.runtime = d.path().join("missing-runtime");
        let state = d.path().join("st");
        std::fs::create_dir(&state).unwrap();
        let r = KataDriver::new(k).launch(&LaunchRequest {
            computer_id: "cmp_00000000000000000000000000000001",
            cfg: &cfg(),
            state_dir: &state,
            guest_cfg_block: b"{\"v\":1}".to_vec(),
        });
        assert!(matches!(r, Err(MicroVmError::Spawn(_))));
        assert!(
            !state.join("bundle").exists(),
            "the failed launch cleaned up (Drop)"
        );
    }

    #[test]
    fn tap_mode_is_refused() {
        let mut c = cfg();
        c.network = crate::host::config::NetworkMode::Tap(crate::host::config::TapConfig {
            tap: "t".into(),
            guest_mac: "06:00:00:00:00:01".into(),
            egress: vec![],
        });
        let r = KataDriver::new(settings()).launch(&LaunchRequest {
            computer_id: "cmp_00000000000000000000000000000001",
            cfg: &c,
            state_dir: Path::new("/nonexistent"),
            guest_cfg_block: vec![],
        });
        assert!(matches!(r, Err(MicroVmError::Config(_))));
    }
}
