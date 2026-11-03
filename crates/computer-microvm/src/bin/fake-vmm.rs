//! The fake VMM process used by the tests. Not for production: it stands in for Firecracker or
//! cloud-hypervisor on hosts without `/dev/kvm`.
//!
//! `fake-vmm <firecracker|cloud-hypervisor> --api-sock PATH [--id ID]`, with the guest agent and the
//! working directory taken from `FAKE_VMM_AGENT`, `FAKE_VMM_WORKDIR`, `FAKE_VMM_FAULT_DIR`,
//! `FAKE_VMM_NO_KVM` and `FAKE_VMM_DROP`.

use computer_microvm::fake::guest::FakeGuestOptions;
use computer_microvm::fake::{run, FakeVmmOptions, Kind};
use std::path::PathBuf;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let kind = match args.first().map(String::as_str) {
        Some("firecracker") => Kind::Firecracker,
        Some("cloud-hypervisor") => Kind::CloudHypervisor,
        _ => {
            eprintln!("usage: fake-vmm <firecracker|cloud-hypervisor> --api-sock PATH [--id ID]");
            std::process::exit(2);
        }
    };
    let mut api_sock = None;
    let mut id = "fake".to_string();
    let mut it = args.iter().skip(1);
    while let Some(a) = it.next() {
        match a.as_str() {
            "--api-sock" => api_sock = it.next().cloned(),
            // cloud-hypervisor style: --api-socket path=...
            "--api-socket" => {
                api_sock = it
                    .next()
                    .and_then(|v| v.strip_prefix("path=").map(str::to_owned));
            }
            "--id" => {
                if let Some(v) = it.next() {
                    id = v.clone();
                }
            }
            // Accepted and ignored: --seccomp true, --landlock, --landlock-rules ...
            _ => {}
        }
    }
    let Some(api_sock) = api_sock else {
        eprintln!("--api-sock is required");
        std::process::exit(2);
    };
    let env = |k: &str| std::env::var_os(k);
    let Some(agent) = env("FAKE_VMM_AGENT") else {
        eprintln!("FAKE_VMM_AGENT is required");
        std::process::exit(2);
    };
    let workdir = env("FAKE_VMM_WORKDIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(&api_sock).with_file_name("guest"));
    let drop_to = env("FAKE_VMM_DROP").and_then(|v| {
        let v = v.to_string_lossy().into_owned();
        let (u, g) = v.split_once(':')?;
        Some((u.parse().ok()?, g.parse().ok()?))
    });
    let net_dir = env("FAKE_VMM_NET_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            let d = workdir.join("sys-class-net");
            let _ = std::fs::create_dir_all(d.join("lo"));
            d
        });
    std::process::exit(run(FakeVmmOptions {
        kind,
        api_sock: PathBuf::from(api_sock),
        id,
        no_kvm: env("FAKE_VMM_NO_KVM").is_some(),
        guest: FakeGuestOptions {
            agent: PathBuf::from(agent),
            workdir,
            net_dir,
            drop_to,
            fault_dir: env("FAKE_VMM_FAULT_DIR").map(PathBuf::from),
        },
    }));
}
