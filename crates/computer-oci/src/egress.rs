//! Egress: nothing by default, and a short explicit list when policy says so.
//!
//! The default container has a network namespace holding only a loopback interface. There is no
//! veth, no route and no resolver, so there is nothing to filter: every connection attempt to the
//! host, the host's loopback, the cloud metadata address, the internet or the DNS fails at the
//! routing step.
//!
//! An allow-list adds, per Computer: one veth pair routed (never bridged) to the host, a `/30`, an
//! nftables table scoped to that veth with default-drop, and (for host names) a DNS stub. The
//! rules live in the **host's** network namespace, where the workload, which has no capabilities
//! and a namespace of its own, cannot edit them.
//!
//! The policy types match `hosting-core`'s egress contract (`mode`-tagged enum, `deny_all`,
//! `via_proxy`, an `open` variant that is representable only so it can be refused by name, the
//! same private/loopback/link-local/CGNAT/reserved space that no entry may overlap, at most 64
//! entries, nothing broader than a /16). They are redefined here because `hosting-core` is another
//! repository; the reserved-space table is the one place the two must be kept in step.

use crate::dns::{DnsStub, OnResolve};
use crate::error::{scrub, OciError};
use crate::netlink::Netlink;
use rustix::fd::AsFd;
use rustix::thread::{move_into_link_name_space, LinkNameSpaceType};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::io::Write;
use std::net::{Ipv4Addr, SocketAddr};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Arc;

/// Most allow-list entries.
pub const MAX_ALLOW_ENTRIES: usize = 64;
/// Most ports per entry.
pub const MAX_PORTS: usize = 16;

/// IPv4 space no allow-list entry may overlap (mirrors `hosting-core`'s `RESERVED`, IPv4 rows).
const RESERVED: &[(&str, u8)] = &[
    ("0.0.0.0", 8),
    ("10.0.0.0", 8),
    ("100.64.0.0", 10),
    ("127.0.0.0", 8),
    ("169.254.0.0", 16),
    ("172.16.0.0", 12),
    ("192.0.0.0", 24),
    ("192.168.0.0", 16),
    ("198.18.0.0", 15),
    ("224.0.0.0", 4),
    ("240.0.0.0", 4),
];

/// Name suffixes that resolve inside the platform or a local network (mirrors `hosting-core`).
const INTERNAL_SUFFIXES: &[&str] = &[
    "localhost",
    "local",
    "internal",
    "localdomain",
    "lan",
    "home",
    "corp",
    "intranet",
    "tas.twn.network",
];

/// True when `a` is in space no guest should be handed or allowed.
pub fn is_reserved(a: Ipv4Addr) -> bool {
    RESERVED.iter().any(|(net, p)| {
        net.parse::<Ipv4Addr>()
            .is_ok_and(|n| Cidr { net: n, prefix: *p }.contains(a))
    })
}

/// An IPv4 network.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Cidr {
    net: Ipv4Addr,
    prefix: u8,
}

impl Cidr {
    /// Builds a network; host bits must be zero.
    pub fn new(net: Ipv4Addr, prefix: u8) -> Result<Cidr, String> {
        if prefix > 32 {
            return Err("prefix longer than 32".into());
        }
        let c = Cidr { net, prefix };
        if u32::from(net) & !c.mask() != 0 {
            return Err("host bits are set".into());
        }
        Ok(c)
    }

    fn mask(&self) -> u32 {
        if self.prefix == 0 {
            0
        } else {
            u32::MAX << (32 - u32::from(self.prefix))
        }
    }

    /// True when `a` is inside.
    pub fn contains(&self, a: Ipv4Addr) -> bool {
        u32::from(a) & self.mask() == u32::from(self.net)
    }

    fn overlaps(&self, o: &Cidr) -> bool {
        self.contains(o.net) || o.contains(self.net)
    }
}

impl fmt::Display for Cidr {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}/{}", self.net, self.prefix)
    }
}

/// Where a rule points: a network, or one exact host name resolved by the DNS stub.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Destination {
    /// An IPv4 network.
    Cidr(Cidr),
    /// A lowercase DNS name, exact (no wildcard: a suffix pattern would let the stub be used as a
    /// tunnel to any name under it).
    Host(String),
}

impl TryFrom<String> for Destination {
    type Error = String;
    fn try_from(s: String) -> Result<Self, String> {
        let s = s.trim().to_ascii_lowercase();
        if s.is_empty() {
            return Err("empty destination".into());
        }
        if s.starts_with("*.") || s.starts_with('.') || s.contains('*') {
            return Err("wildcard and suffix destinations are not supported".into());
        }
        if s.contains(':') {
            return Err("IPv6 destinations are not supported (the guest has no IPv6)".into());
        }
        if let Some((net, prefix)) = s.split_once('/') {
            let net: Ipv4Addr = net.parse().map_err(|_| "unparseable network".to_string())?;
            let prefix: u8 = prefix
                .parse()
                .map_err(|_| "unparseable prefix".to_string())?;
            return Cidr::new(net, prefix).map(Destination::Cidr);
        }
        if let Ok(ip) = s.parse::<Ipv4Addr>() {
            return Ok(Destination::Cidr(Cidr {
                net: ip,
                prefix: 32,
            }));
        }
        let ok_label = |l: &str| {
            !l.is_empty()
                && l.len() <= 63
                && !l.starts_with('-')
                && !l.ends_with('-')
                && l.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
        };
        if s.len() > 253 || !s.split('.').all(ok_label) || !s.contains('.') {
            return Err("not a valid host name".into());
        }
        Ok(Destination::Host(s))
    }
}

impl From<Destination> for String {
    fn from(d: Destination) -> String {
        match d {
            Destination::Cidr(c) => c.to_string(),
            Destination::Host(h) => h,
        }
    }
}

impl Serialize for Destination {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(&String::from(self.clone()))
    }
}

impl<'de> Deserialize<'de> for Destination {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let s = String::deserialize(d)?;
        Destination::try_from(s).map_err(serde::de::Error::custom)
    }
}

/// Transport protocol of a rule.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Protocol {
    /// TCP.
    #[default]
    Tcp,
    /// UDP.
    Udp,
}

impl Protocol {
    fn nft(self) -> &'static str {
        match self {
            Protocol::Tcp => "tcp",
            Protocol::Udp => "udp",
        }
    }
}

/// One permitted destination and the ports on it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AllowRule {
    /// Where.
    pub destination: Destination,
    /// Which destination ports (1 to 16, none zero).
    pub ports: Vec<u16>,
    /// Which protocol.
    #[serde(default)]
    pub protocol: Protocol,
}

/// What a Computer may open outbound connections to.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "mode", rename_all = "snake_case", deny_unknown_fields)]
pub enum EgressPolicy {
    /// No outbound traffic and no interface but loopback. The default.
    DenyAll,
    /// Exactly one address:port, an egress proxy that enforces the destination list itself. The
    /// proxy address may be private (that is where proxies live); `allow` is validated, then
    /// enforced by the proxy, not by this crate.
    ViaProxy {
        /// The proxy.
        proxy: SocketAddr,
        /// The destinations the proxy will be told to permit.
        #[serde(default)]
        allow: Vec<Destination>,
    },
    /// Named networks and hosts, port by port. Everything else is rejected.
    AllowList {
        /// The rules.
        rules: Vec<AllowRule>,
    },
    /// Unrestricted. Representable only so a request for it can be refused by name.
    Open,
}

impl EgressPolicy {
    /// Checks the policy is one this crate will enforce. `Open` is an error.
    pub fn validate(&self) -> Result<(), OciError> {
        let bad = |m: String| Err(OciError::Invalid(format!("egress: {m}")));
        match self {
            EgressPolicy::DenyAll => Ok(()),
            EgressPolicy::Open => bad("unrestricted egress is never admitted".into()),
            EgressPolicy::ViaProxy { proxy, allow } => {
                if !proxy.is_ipv4() || proxy.port() == 0 {
                    return bad("the proxy must be an IPv4 address with a non-zero port".into());
                }
                if allow.len() > MAX_ALLOW_ENTRIES {
                    return bad(format!("more than {MAX_ALLOW_ENTRIES} allow entries"));
                }
                allow.iter().try_for_each(check_destination)
            }
            EgressPolicy::AllowList { rules } => {
                if rules.is_empty() || rules.len() > MAX_ALLOW_ENTRIES {
                    return bad(format!(
                        "{} rules (1 to {MAX_ALLOW_ENTRIES}; use deny_all for none)",
                        rules.len()
                    ));
                }
                for r in rules {
                    check_destination(&r.destination)?;
                    if r.ports.is_empty() || r.ports.len() > MAX_PORTS || r.ports.contains(&0) {
                        return bad(format!(
                            "rule for {} needs 1 to {MAX_PORTS} non-zero ports",
                            String::from(r.destination.clone())
                        ));
                    }
                }
                Ok(())
            }
        }
    }

    /// True when the Computer needs a network interface at all.
    pub fn needs_interface(&self) -> bool {
        !matches!(self, EgressPolicy::DenyAll)
    }

    /// Exact host names the DNS stub must answer.
    pub fn host_names(&self) -> BTreeSet<String> {
        match self {
            EgressPolicy::AllowList { rules } => rules
                .iter()
                .filter_map(|r| match &r.destination {
                    Destination::Host(h) => Some(h.clone()),
                    Destination::Cidr(_) => None,
                })
                .collect(),
            _ => BTreeSet::new(),
        }
    }
}

fn check_destination(d: &Destination) -> Result<(), OciError> {
    let bad = |e: &str| {
        Err(OciError::Invalid(format!(
            "egress entry {}: {e}",
            String::from(d.clone())
        )))
    };
    match d {
        Destination::Cidr(c) => {
            if c.prefix < 16 {
                return bad("network is broader than a /16");
            }
            if RESERVED
                .iter()
                .filter_map(|(n, p)| {
                    Some(Cidr {
                        net: n.parse().ok()?,
                        prefix: *p,
                    })
                })
                .any(|r| r.overlaps(c))
            {
                return bad("overlaps private, loopback, link-local (the metadata address), CGNAT or reserved space");
            }
            Ok(())
        }
        Destination::Host(h) => {
            let h = h.trim_end_matches('.');
            if INTERNAL_SUFFIXES
                .iter()
                .any(|s| h == *s || h.ends_with(&format!(".{s}")))
            {
                return bad("names platform-internal or local-network space");
            }
            Ok(())
        }
    }
}

/// Resolves names for the DNS stub.
pub trait Resolver: Send + Sync {
    /// IPv4 addresses for `name`.
    fn resolve(&self, name: &str) -> Result<Vec<Ipv4Addr>, String>;
}

/// The host's resolver.
pub struct SystemResolver;

impl Resolver for SystemResolver {
    fn resolve(&self, name: &str) -> Result<Vec<Ipv4Addr>, String> {
        use std::net::ToSocketAddrs;
        (name, 0)
            .to_socket_addrs()
            .map(|it| {
                it.filter_map(|a| match a.ip() {
                    std::net::IpAddr::V4(v4) => Some(v4),
                    std::net::IpAddr::V6(_) => None,
                })
                .collect()
            })
            .map_err(|e| e.to_string())
    }
}

/// A fixed table, for tests and for deployments that pin addresses.
pub struct StaticResolver(BTreeMap<String, Vec<Ipv4Addr>>);

impl StaticResolver {
    /// Builds a table from `(name, addresses)` pairs; unparseable addresses are skipped.
    pub fn new(entries: &[(&str, &[&str])]) -> Self {
        Self(
            entries
                .iter()
                .map(|(n, a)| {
                    (
                        (*n).to_string(),
                        a.iter().filter_map(|x| x.parse().ok()).collect(),
                    )
                })
                .collect(),
        )
    }
}

impl Resolver for StaticResolver {
    fn resolve(&self, name: &str) -> Result<Vec<Ipv4Addr>, String> {
        self.0
            .get(name)
            .cloned()
            .ok_or_else(|| "no such name".to_string())
    }
}

/// A pool of /30 networks, one per Computer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Ipv4Pool {
    /// First address of the pool.
    pub base: Ipv4Addr,
    /// Prefix length of the pool (at most 29, at least 8).
    pub prefix: u8,
}

impl Default for Ipv4Pool {
    fn default() -> Self {
        Self {
            base: Ipv4Addr::new(10, 200, 0, 0),
            prefix: 16,
        }
    }
}

impl Ipv4Pool {
    fn slots(&self) -> u32 {
        1u32 << (30 - u32::from(self.prefix))
    }

    /// `(host, guest)` addresses of the `slot`-th /30.
    pub fn pair(&self, slot: u32) -> Option<(Ipv4Addr, Ipv4Addr)> {
        if slot >= self.slots() {
            return None;
        }
        let net = u32::from(self.base) + slot * 4;
        Some((Ipv4Addr::from(net + 1), Ipv4Addr::from(net + 2)))
    }

    fn validate(&self) -> Result<(), OciError> {
        if !(8..=29).contains(&self.prefix) {
            return Err(OciError::Invalid(
                "egress pool prefix must be 8 to 29".into(),
            ));
        }
        Cidr::new(self.base, self.prefix)
            .map_err(|e| OciError::Invalid(format!("egress pool: {e}")))?;
        Ok(())
    }
}

/// Egress settings of the backend.
#[derive(Clone)]
pub struct EgressConfig {
    /// The policy every Computer starts with.
    pub policy: EgressPolicy,
    /// Where per-Computer /30s come from. Must not overlap anything routed on the host.
    pub pool: Ipv4Pool,
    /// Source-NAT the guest's traffic to the host's address on the way out. Off by default: the
    /// platform's routing decides how a /30 reaches the world.
    pub masquerade: bool,
    /// Name resolution for the stub.
    pub resolver: Arc<dyn Resolver>,
}

impl Default for EgressConfig {
    fn default() -> Self {
        Self {
            policy: EgressPolicy::DenyAll,
            pool: Ipv4Pool::default(),
            masquerade: false,
            resolver: Arc::new(SystemResolver),
        }
    }
}

impl fmt::Debug for EgressConfig {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("EgressConfig")
            .field("policy", &self.policy)
            .field("pool", &self.pool)
            .field("masquerade", &self.masquerade)
            .finish()
    }
}

impl EgressConfig {
    /// Checks the policy and the pool.
    pub fn validate(&self) -> Result<(), OciError> {
        self.policy.validate()?;
        self.pool.validate()
    }
}

// ---- nftables ---------------------------------------------------------------------------------

/// Names and addresses of one Computer's plumbing.
#[derive(Clone, Debug)]
pub struct Plumbing {
    /// nft table name (`tcc_` + 8 hex).
    pub table: String,
    /// Host-side interface name (`tcv` + 8 hex).
    pub veth: String,
    /// Host address of the /30.
    pub host_ip: Ipv4Addr,
    /// Guest address of the /30.
    pub guest_ip: Ipv4Addr,
}

impl Plumbing {
    /// Derives stable names from the container id.
    pub fn new(container_id: &str, host_ip: Ipv4Addr, guest_ip: Ipv4Addr) -> Plumbing {
        let h = Sha256::digest(container_id.as_bytes());
        let short: String = h.iter().take(4).map(|b| format!("{b:02x}")).collect();
        Plumbing {
            table: format!("tcc_{short}"),
            veth: format!("tcv{short}"),
            host_ip,
            guest_ip,
        }
    }
}

fn ident_ok(s: &str, max: usize) -> bool {
    !s.is_empty() && s.len() <= max && s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
}

/// Renders the nftables ruleset that confines one Computer. Validate-then-render: an invalid
/// policy or identifier is an error, never a permissive ruleset. Identifiers are charset-checked
/// and addresses are typed, so a hostile name cannot inject nft syntax.
pub fn render_nft(
    p: &Plumbing,
    policy: &EgressPolicy,
    masquerade: bool,
) -> Result<String, OciError> {
    policy.validate()?;
    if !ident_ok(&p.table, 32) || !ident_ok(&p.veth, 15) {
        return Err(OciError::Invalid(
            "invalid identifier for the egress ruleset".into(),
        ));
    }
    let (t, v) = (&p.table, &p.veth);
    let dns = !policy.host_names().is_empty();
    let mut o = String::new();
    o.push_str(&format!("table inet {t} {{\n"));
    o.push_str("\tcounter allowed { }\n\tcounter denied { }\n");
    o.push_str("\tset hosts_tcp { type ipv4_addr . inet_service; flags timeout; }\n");
    o.push_str("\tset hosts_udp { type ipv4_addr . inet_service; flags timeout; }\n");
    // Traffic the guest sends to the host itself: DNS to the stub when there is one, nothing else.
    o.push_str("\tchain input {\n\t\ttype filter hook input priority -5; policy accept;\n");
    o.push_str(&format!("\t\tiifname != \"{v}\" return\n"));
    o.push_str("\t\tmeta nfproto ipv6 counter name denied drop\n");
    o.push_str(&format!(
        "\t\tip saddr != {} counter name denied drop\n",
        p.guest_ip
    ));
    if dns {
        o.push_str(&format!(
            "\t\tip daddr {} udp dport 53 counter name allowed accept\n",
            p.host_ip
        ));
    }
    o.push_str("\t\tcounter name denied drop\n\t}\n");
    // Traffic that crosses the host.
    o.push_str("\tchain forward {\n\t\ttype filter hook forward priority -5; policy accept;\n");
    o.push_str(&format!(
        "\t\toifname \"{v}\" ct state established,related accept\n\t\toifname \"{v}\" counter name denied drop\n"
    ));
    o.push_str(&format!("\t\tiifname != \"{v}\" return\n"));
    o.push_str("\t\tmeta nfproto ipv6 counter name denied drop\n");
    o.push_str(&format!(
        "\t\tip saddr != {} counter name denied drop\n",
        p.guest_ip
    ));
    match policy {
        EgressPolicy::DenyAll | EgressPolicy::Open => {}
        EgressPolicy::ViaProxy { proxy, .. } => {
            o.push_str(&format!(
                "\t\tip daddr {} tcp dport {} counter name allowed accept\n",
                proxy.ip(),
                proxy.port()
            ));
        }
        EgressPolicy::AllowList { rules } => {
            for r in rules {
                let ports = r
                    .ports
                    .iter()
                    .map(u16::to_string)
                    .collect::<Vec<_>>()
                    .join(", ");
                let proto = r.protocol.nft();
                match &r.destination {
                    Destination::Cidr(c) => o.push_str(&format!(
                        "\t\tip daddr {c} {proto} dport {{ {ports} }} counter name allowed accept\n"
                    )),
                    Destination::Host(_) => {} // opened by the DNS stub, element by element
                }
            }
            o.push_str("\t\tip daddr . tcp dport @hosts_tcp counter name allowed accept\n");
            o.push_str("\t\tip daddr . udp dport @hosts_udp counter name allowed accept\n");
        }
    }
    o.push_str("\t\tcounter name denied reject with icmp type admin-prohibited\n\t}\n");
    if masquerade {
        o.push_str("\tchain postrouting {\n\t\ttype nat hook postrouting priority srcnat; policy accept;\n");
        o.push_str(&format!(
            "\t\tip saddr {} oifname != \"{v}\" masquerade\n\t}}\n",
            p.guest_ip
        ));
    }
    o.push_str("}\n");
    Ok(o)
}

fn run_nft(nft: &Path, script: &str) -> Result<(), OciError> {
    let mut child = Command::new(nft)
        .args(["-f", "-"])
        .env_clear()
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| OciError::Net(format!("cannot run nft: {e}")))?;
    if let Some(mut si) = child.stdin.take() {
        si.write_all(script.as_bytes())
            .map_err(|e| OciError::Net(format!("nft stdin: {e}")))?;
    }
    let out = child
        .wait_with_output()
        .map_err(|e| OciError::Net(format!("nft: {e}")))?;
    if out.status.success() {
        Ok(())
    } else {
        Err(OciError::Net(format!(
            "nft refused the ruleset: {}",
            scrub(&String::from_utf8_lossy(&out.stderr))
        )))
    }
}

fn nft_output(nft: &Path, args: &[&str]) -> Result<String, OciError> {
    let out = Command::new(nft)
        .args(args)
        .env_clear()
        .stdin(Stdio::null())
        .output()
        .map_err(|e| OciError::Net(format!("cannot run nft: {e}")))?;
    if out.status.success() {
        Ok(String::from_utf8_lossy(&out.stdout).into_owned())
    } else {
        Err(OciError::Net(scrub(&String::from_utf8_lossy(&out.stderr))))
    }
}

/// Packets counted by one Computer's firewall.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct EgressCounters {
    /// Packets accepted by an allow rule.
    pub allowed_packets: u64,
    /// Packets dropped or rejected.
    pub denied_packets: u64,
}

fn counter_packets(listing: &str, name: &str) -> u64 {
    let mut lines = listing.lines();
    while let Some(l) = lines.next() {
        if l.trim_start().starts_with(&format!("counter {name} ")) {
            if let Some(next) = lines.next() {
                return next
                    .split_whitespace()
                    .skip_while(|w| *w != "packets")
                    .nth(1)
                    .and_then(|n| n.parse().ok())
                    .unwrap_or(0);
            }
        }
    }
    0
}

/// The live plumbing of one Computer with an interface.
pub struct EgressAttachment {
    plumbing: Plumbing,
    nft: PathBuf,
    dns: Option<DnsStub>,
    torn_down: bool,
}

impl EgressAttachment {
    /// Builds the veth, the addresses, the route, the firewall and the DNS stub for the container
    /// whose init process is `container_pid`. Must run before the container's process starts.
    pub fn setup(
        cfg: &EgressConfig,
        nft: &Path,
        slot: u32,
        container_id: &str,
        container_pid: u32,
    ) -> Result<EgressAttachment, OciError> {
        cfg.validate()?;
        let (host_ip, guest_ip) = cfg
            .pool
            .pair(slot)
            .ok_or_else(|| OciError::Net(format!("egress pool exhausted (slot {slot})")))?;
        let plumbing = Plumbing::new(container_id, host_ip, guest_ip);
        let ruleset = render_nft(&plumbing, &cfg.policy, cfg.masquerade)?;
        let mut att = EgressAttachment {
            plumbing,
            nft: nft.to_path_buf(),
            dns: None,
            torn_down: false,
        };
        if let Err(e) = att.build(cfg, &ruleset, container_pid) {
            att.teardown();
            return Err(e);
        }
        Ok(att)
    }

    fn build(&mut self, cfg: &EgressConfig, ruleset: &str, pid: u32) -> Result<(), OciError> {
        let p = self.plumbing.clone();
        let ns = std::fs::File::open(format!("/proc/{pid}/ns/net")).map_err(|e| {
            OciError::Net(format!(
                "cannot open the container's network namespace: {e}"
            ))
        })?;
        let mut nl = Netlink::open()?;
        nl.add_veth(&p.veth, "eth0", ns.as_fd())?;
        let idx = nl
            .index_of(&p.veth)?
            .ok_or_else(|| OciError::Net("the veth vanished".into()))?;
        nl.add_addr(idx, p.host_ip, 30)?;
        nl.set_up(idx)?;
        // Forwarding on this interface only; the global switch is the administrator's decision.
        std::fs::write(
            format!("/proc/sys/net/ipv4/conf/{}/forwarding", p.veth),
            b"1",
        )
        .map_err(|e| OciError::Net(format!("cannot enable forwarding on {}: {e}", p.veth)))?;
        // The guest end, configured from inside its namespace on a short-lived thread.
        let (gip, hip) = (p.guest_ip, p.host_ip);
        let guest = std::thread::Builder::new()
            .name("computer-netns".into())
            .spawn(move || -> Result<(), OciError> {
                move_into_link_name_space(ns.as_fd(), Some(LinkNameSpaceType::Network))
                    .map_err(|e| OciError::Net(format!("setns: {e}")))?;
                let mut nl = Netlink::open()?;
                let i = nl
                    .index_of("eth0")?
                    .ok_or_else(|| OciError::Net("eth0 is missing in the container".into()))?;
                nl.add_addr(i, gip, 30)?;
                nl.set_up(i)?;
                nl.add_default_route(hip, i)
            })
            .map_err(|e| OciError::Net(format!("thread: {e}")))?;
        guest
            .join()
            .map_err(|_| OciError::Net("the namespace thread panicked".into()))??;
        run_nft(&self.nft, ruleset)?;
        let names = cfg.policy.host_names();
        if !names.is_empty() {
            let rules: Vec<AllowRule> = match &cfg.policy {
                EgressPolicy::AllowList { rules } => rules.clone(),
                _ => Vec::new(),
            };
            let (nft, table) = (self.nft.clone(), p.table.clone());
            let on: OnResolve = Arc::new(move |name: &str, addrs: &[Ipv4Addr]| {
                let mut script = String::new();
                for r in rules
                    .iter()
                    .filter(|r| r.destination == Destination::Host(name.to_string()))
                {
                    let set = match r.protocol {
                        Protocol::Tcp => "hosts_tcp",
                        Protocol::Udp => "hosts_udp",
                    };
                    for a in addrs {
                        for port in &r.ports {
                            script.push_str(&format!(
                                "add element inet {table} {set} {{ {a} . {port} timeout 120s }}\n"
                            ));
                        }
                    }
                }
                if !script.is_empty() {
                    let _ = run_nft(&nft, &script);
                }
            });
            let stub = DnsStub::start(
                SocketAddr::new(p.host_ip.into(), 53),
                names,
                cfg.resolver.clone(),
                on,
            )
            .map_err(|e| {
                OciError::Net(format!("cannot start the DNS stub on {}: {e}", p.host_ip))
            })?;
            self.dns = Some(stub);
        }
        Ok(())
    }

    /// Names and addresses.
    pub fn plumbing(&self) -> &Plumbing {
        &self.plumbing
    }

    /// The DNS stub's counters, when there is one.
    pub fn dns_stats(&self) -> Option<Arc<crate::dns::DnsStats>> {
        self.dns.as_ref().map(|d| d.stats.clone())
    }

    /// The firewall's packet counters.
    pub fn counters(&self) -> Result<EgressCounters, OciError> {
        let listing = nft_output(&self.nft, &["list", "table", "inet", &self.plumbing.table])?;
        Ok(EgressCounters {
            allowed_packets: counter_packets(&listing, "allowed"),
            denied_packets: counter_packets(&listing, "denied"),
        })
    }

    /// Removes the DNS stub, the firewall table and the veth. Idempotent; every step is attempted.
    pub fn teardown(&mut self) {
        if self.torn_down {
            return;
        }
        self.torn_down = true;
        if let Some(mut d) = self.dns.take() {
            d.stop();
        }
        let _ = nft_output(
            &self.nft,
            &["delete", "table", "inet", &self.plumbing.table],
        );
        if let Ok(mut nl) = Netlink::open() {
            let _ = nl.del_link(&self.plumbing.veth);
        }
    }
}

impl Drop for EgressAttachment {
    fn drop(&mut self) {
        self.teardown();
    }
}

/// Removes a Computer's plumbing by name, for stale reaping when no attachment object exists.
pub fn remove_plumbing(nft: Option<&Path>, table: &str, veth: &str) {
    if let (Some(nft), true) = (nft, ident_ok(table, 32)) {
        let _ = nft_output(nft, &["delete", "table", "inet", table]);
    }
    if ident_ok(veth, 15) {
        if let Ok(mut nl) = Netlink::open() {
            let _ = nl.del_link(veth);
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;

    fn d(s: &str) -> Destination {
        Destination::try_from(s.to_string()).unwrap()
    }

    fn allow(dest: &str, ports: &[u16]) -> EgressPolicy {
        EgressPolicy::AllowList {
            rules: vec![AllowRule {
                destination: d(dest),
                ports: ports.to_vec(),
                protocol: Protocol::Tcp,
            }],
        }
    }

    #[test]
    fn deny_all_is_the_default_and_open_is_never_admitted() {
        assert_eq!(EgressConfig::default().policy, EgressPolicy::DenyAll);
        assert!(!EgressPolicy::DenyAll.needs_interface());
        assert!(EgressPolicy::Open
            .validate()
            .unwrap_err()
            .to_string()
            .contains("never admitted"));
        assert!(EgressPolicy::DenyAll.validate().is_ok());
    }

    #[test]
    fn entries_cannot_name_internal_space_or_the_metadata_address() {
        for bad in [
            "169.254.169.254",
            "169.254.0.0/16",
            "10.0.0.0/24",
            "10.1.2.3",
            "127.0.0.1",
            "192.168.1.0/24",
            "172.16.5.0/24",
            "100.64.0.0/16",
            "0.0.0.0/16",
            "224.0.0.0/16",
        ] {
            let r = allow(bad, &[80]).validate();
            assert!(r.is_err(), "{bad} must be refused");
        }
        // A broad public network is refused too; a narrow public one passes.
        assert!(allow("8.0.0.0/8", &[443]).validate().is_err());
        assert!(allow("198.51.100.0/24", &[443]).validate().is_ok());
        assert!(allow("198.51.100.7", &[443]).validate().is_ok());
        // Internal names.
        assert!(allow("db.internal", &[5432]).validate().is_err());
        assert!(allow("x.tas.twn.network", &[443]).validate().is_err());
        assert!(allow("api.example.test", &[443]).validate().is_ok());
    }

    #[test]
    fn destinations_reject_wildcards_ipv6_and_junk() {
        for bad in [
            "*.example.com",
            ".example.com",
            "::1",
            "2001:db8::/32",
            "",
            "bad host",
            "-x.com",
            "nodot",
            "1.2.3.4/33",
            "1.2.3.4/24",
        ] {
            assert!(Destination::try_from(bad.to_string()).is_err(), "{bad:?}");
        }
        assert_eq!(
            d("API.Example.COM"),
            Destination::Host("api.example.com".into())
        );
    }

    #[test]
    fn rule_shape_is_bounded() {
        assert!(allow("198.51.100.7", &[]).validate().is_err());
        assert!(allow("198.51.100.7", &[0]).validate().is_err());
        assert!(allow("198.51.100.7", &[1; 17]).validate().is_err());
        assert!(EgressPolicy::AllowList { rules: vec![] }
            .validate()
            .is_err());
        let many = EgressPolicy::AllowList {
            rules: (0..65)
                .map(|i| AllowRule {
                    destination: d(&format!("198.51.100.{i}")),
                    ports: vec![80],
                    protocol: Protocol::Tcp,
                })
                .collect(),
        };
        assert!(many.validate().is_err());
        assert!(EgressPolicy::ViaProxy {
            proxy: "10.0.0.5:3128".parse().unwrap(),
            allow: vec![d("api.example.test")]
        }
        .validate()
        .is_ok());
        assert!(EgressPolicy::ViaProxy {
            proxy: "10.0.0.5:0".parse().unwrap(),
            allow: vec![]
        }
        .validate()
        .is_err());
        assert!(EgressPolicy::ViaProxy {
            proxy: "[::1]:3128".parse().unwrap(),
            allow: vec![]
        }
        .validate()
        .is_err());
    }

    #[test]
    fn policies_round_trip_in_the_hosting_core_shape() {
        let p: EgressPolicy = serde_json::from_str(
            r#"{"mode":"allow_list","rules":[{"destination":"198.51.100.0/24","ports":[443]},
                {"destination":"api.example.test","ports":[443,8443],"protocol":"tcp"}]}"#,
        )
        .unwrap();
        assert!(p.validate().is_ok());
        assert_eq!(p.host_names().len(), 1);
        let back = serde_json::to_value(&p).unwrap();
        assert_eq!(back["mode"], "allow_list");
        assert_eq!(back["rules"][0]["destination"], "198.51.100.0/24");
        assert_eq!(
            serde_json::from_str::<EgressPolicy>(r#"{"mode":"deny_all"}"#).unwrap(),
            EgressPolicy::DenyAll
        );
        assert!(serde_json::from_str::<EgressPolicy>(
            r#"{"mode":"allow_list","rules":[{"destination":"*.x.com","ports":[1]}]}"#
        )
        .is_err());
        assert!(serde_json::from_str::<EgressPolicy>(r#"{"mode":"open"}"#)
            .unwrap()
            .validate()
            .is_err());
    }

    #[test]
    fn the_pool_hands_out_disjoint_slash_thirties() {
        let pool = Ipv4Pool::default();
        assert_eq!(
            pool.pair(0).unwrap(),
            ("10.200.0.1".parse().unwrap(), "10.200.0.2".parse().unwrap())
        );
        assert_eq!(
            pool.pair(1).unwrap().0,
            "10.200.0.5".parse::<Ipv4Addr>().unwrap()
        );
        assert_eq!(pool.slots(), 16384);
        assert!(pool.pair(16384).is_none());
        assert!(Ipv4Pool {
            base: Ipv4Addr::new(10, 200, 0, 1),
            prefix: 16
        }
        .validate()
        .is_err());
        assert!(Ipv4Pool {
            base: Ipv4Addr::new(10, 200, 0, 0),
            prefix: 30
        }
        .validate()
        .is_err());
    }

    fn plumbing() -> Plumbing {
        Plumbing::new(
            "cmp_00112233445566778899aabbccddeeff",
            "10.200.0.1".parse().unwrap(),
            "10.200.0.2".parse().unwrap(),
        )
    }

    #[test]
    fn the_ruleset_is_default_drop_and_scoped_to_one_interface() {
        let p = plumbing();
        let r = render_nft(&p, &allow("198.51.100.0/24", &[443, 8443]), false).unwrap();
        assert!(r.contains(&format!("table inet {}", p.table)));
        assert!(r.contains(
            "ip daddr 198.51.100.0/24 tcp dport { 443, 8443 } counter name allowed accept"
        ));
        // Both chains end in a drop or reject of everything not matched, after leaving other
        // interfaces alone.
        assert!(r.contains(&format!("iifname != \"{}\" return", p.veth)));
        assert!(r.contains("counter name denied reject with icmp type admin-prohibited"));
        assert!(r.contains("counter name denied drop\n\t}"));
        // Spoofed sources and IPv6 are dropped before any allow rule.
        assert!(r.contains("ip saddr != 10.200.0.2 counter name denied drop"));
        let spoof = r.find("ip saddr != 10.200.0.2").unwrap();
        let allow_rule = r.find("ip daddr 198.51.100.0/24").unwrap();
        assert!(spoof < allow_rule);
        assert!(r.contains("meta nfproto ipv6 counter name denied drop"));
        // The guest may not talk to the host at all without a DNS stub.
        let input = &r[r.find("chain input").unwrap()..r.find("chain forward").unwrap()];
        assert!(!input.contains("counter name allowed"), "{input}");
        assert!(!input.contains(" accept\n"), "{input}");
        // Nothing masquerades unless asked.
        assert!(!r.contains("masquerade"));
        assert!(render_nft(&p, &allow("198.51.100.7", &[1]), true)
            .unwrap()
            .contains("masquerade"));
    }

    #[test]
    fn dns_is_opened_only_when_there_are_names() {
        let p = plumbing();
        let with_names = render_nft(&p, &allow("api.example.test", &[443]), false).unwrap();
        assert!(with_names.contains("ip daddr 10.200.0.1 udp dport 53 counter name allowed accept"));
        // No static rule for a host: the stub opens it.
        assert!(!with_names.contains("api.example.test"));
        assert!(with_names.contains("@hosts_tcp"));
        let cidr_only = render_nft(&p, &allow("198.51.100.7", &[443]), false).unwrap();
        assert!(!cidr_only.contains("dport 53"));
    }

    #[test]
    fn a_proxy_policy_opens_exactly_one_address_and_port() {
        let p = plumbing();
        let r = render_nft(
            &p,
            &EgressPolicy::ViaProxy {
                proxy: "10.9.9.9:3128".parse().unwrap(),
                allow: vec![],
            },
            false,
        )
        .unwrap();
        assert!(r.contains("ip daddr 10.9.9.9 tcp dport 3128 counter name allowed accept"));
        // Replies to the guest, and the proxy: nothing else is accepted.
        assert_eq!(r.matches("accept\n").count(), 2, "{r}");
    }

    #[test]
    fn hostile_identifiers_cannot_inject_syntax() {
        let mut p = plumbing();
        p.table = "x { } ; drop".into();
        assert!(render_nft(&p, &EgressPolicy::DenyAll, false).is_err());
        let mut p = plumbing();
        p.veth = "a\"b".into();
        assert!(render_nft(&p, &EgressPolicy::DenyAll, false).is_err());
        assert!(render_nft(&plumbing(), &EgressPolicy::Open, false).is_err());
    }

    #[test]
    fn counters_are_read_from_nft_listings() {
        let l = "table inet t {\n\tcounter allowed {\n\t\tpackets 12 bytes 800\n\t}\n\tcounter denied {\n\t\tpackets 3 bytes 180\n\t}\n}\n";
        assert_eq!(counter_packets(l, "allowed"), 12);
        assert_eq!(counter_packets(l, "denied"), 3);
        assert_eq!(counter_packets(l, "missing"), 0);
    }

    #[test]
    fn names_are_stable_and_distinct() {
        let a = Plumbing::new("cmp_a", Ipv4Addr::LOCALHOST, Ipv4Addr::LOCALHOST);
        let b = Plumbing::new("cmp_b", Ipv4Addr::LOCALHOST, Ipv4Addr::LOCALHOST);
        assert_eq!(
            a.veth,
            Plumbing::new("cmp_a", Ipv4Addr::LOCALHOST, Ipv4Addr::LOCALHOST).veth
        );
        assert_ne!(a.veth, b.veth);
        assert!(a.veth.len() <= 15);
    }
}
