//! The container tier of the Computer isolation ladder.
//!
//! [`OciBackend`] implements `computer_session::ComputerBackend` on top of an OCI runtime
//! (`runc`; `crun` and `youki` take the same bundle and command line). A Computer is one container:
//!
//! * its own user, pid, mount, ipc, uts, cgroup and network namespaces, with a uid range of its
//!   own per Computer (two Computers never share a host uid, and nothing maps host root);
//! * a read-only root filesystem shared between Computers, tmpfs for `/tmp`, `/dev/shm` and the
//!   xkb cache, and a **per-Computer X socket directory** bind-mounted at `/tmp/.X11-unix`, so the
//!   host's shared socket directory is never exposed;
//! * no capabilities, `no_new_privs`, masked and read-only kernel paths, and a seccomp allow-list
//!   with argument filters (no namespace-creating `clone`, no `clone3`, sockets limited to
//!   unix/inet/inet6, no write+execute mappings, no `memfd_create`/`execveat(AT_EMPTY_PATH)`);
//! * cgroup limits on memory (swap zero), pids, cpu and I/O weight, enforced by the kernel for every
//!   process in the container;
//! * **no network interface but loopback** unless an [`EgressPolicy`] says otherwise; an
//!   allow-list adds one routed veth, a default-drop nftables table scoped to it, and a DNS stub
//!   that answers only allowed names.
//!
//! One generator builds the bundle: `computer_session::oci::hardened_config`, refined in [`spec`]
//! and audited by `computer_session::oci::weaknesses` plus the container rules there. A bundle
//! that fails the audit is never started.
//!
//! Landlock inside the container is the landlock builder's work and is not applied here; see
//! `docs/desktop/computers/oci.md` for the hook.
#![forbid(unsafe_code)]
#![warn(missing_docs)]

mod backend;
mod cgroup;
mod config;
mod dns;
mod egress;
mod error;
mod host;
mod netlink;
mod rootfs;
mod runtime;
pub mod spec;

pub use backend::{
    mounts_under, CreateOptions, OciBackend, OciExecBackend, OciInstance, OciReport, ReapReport,
};
pub use cgroup::{CgroupView, ObservedLimits};
pub use computer_session::CreateTimings;
pub use config::{
    ContainerLimits, OciConfig, RuntimeConfig, ScratchKind, SeccompOptions, CONTAINER_UID,
    ID_RANGE_WIDTH,
};
pub use dns::{DnsStats, DnsStub, ANSWER_TTL};
pub use egress::{
    is_reserved, render_nft, AllowRule, Cidr, Destination, EgressAttachment, EgressConfig,
    EgressCounters, EgressPolicy, Ipv4Pool, Plumbing, Protocol, Resolver, StaticResolver,
    SystemResolver, MAX_ALLOW_ENTRIES, MAX_PORTS,
};
pub use error::OciError;
pub use host::{find_binary, CgroupMode, HostCaps, LimitSupport, RuntimeInfo, UserNsMode};
pub use netlink::Netlink;
pub use rootfs::{
    missing_mount_points, tree_digest, BundleRootfs, HostClosure, Rootfs, RootfsSource,
    MOUNT_POINT_DIRS, MOUNT_POINT_FILES,
};
pub use runtime::{valid_container_id, ContainerState, ContainerStatus, Runtime, RuntimeKind};
