//! The opt-in network mode: validation of a tap configuration and the nftables ruleset that
//! constrains it.
//!
//! The default is **no network device at all**: the VMM is never given one, so there is nothing for
//! a guest to send on. This module exists for the operator who opts in. The tap device and the
//! network namespace that holds it are created by the operator (the tap must already be in the
//! namespace the jailer joins); [`render_nft`] produces the ruleset to load *inside that namespace*:
//! everything is dropped except established replies and the listed destinations, nothing may reach
//! the namespace's own addresses (the host side of the veth), and frames that do not carry the
//! guest's MAC are dropped at ingress.
//!
//! Status: the validation and the rendering are tested, and the rendering is syntax-checked with
//! `nft -c` where `nft` is installed. Loading the ruleset, creating the namespace and the tap, and
//! the address plan are the operator's (see `docs/desktop/computers/microvm.md`).

use super::config::{EgressProto, EgressRule, TapConfig};
use super::error::MicroVmError;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};

/// Most egress rules per VM.
pub const MAX_EGRESS_RULES: usize = 64;

fn bad<T>(m: impl Into<String>) -> Result<T, MicroVmError> {
    Err(MicroVmError::Config(m.into()))
}

/// Parses `addr` or `addr/prefix`.
pub fn parse_dest(s: &str) -> Result<(IpAddr, u8), MicroVmError> {
    let (a, p) = match s.split_once('/') {
        Some((a, p)) => (a, Some(p)),
        None => (s, None),
    };
    let ip: IpAddr = a.parse().map_err(|_| {
        MicroVmError::Config(format!(
            "egress destination {s:?} is not an IP address or CIDR"
        ))
    })?;
    let max = if ip.is_ipv4() { 32 } else { 128 };
    let prefix = match p {
        Some(p) => p
            .parse::<u8>()
            .ok()
            .filter(|n| *n <= max)
            .ok_or_else(|| MicroVmError::Config(format!("bad prefix length in {s:?}")))?,
        None => max,
    };
    Ok((ip, prefix))
}

fn in_v4(ip: Ipv4Addr, net: Ipv4Addr, prefix: u8) -> bool {
    let mask = if prefix == 0 {
        0
    } else {
        u32::MAX << (32 - u32::from(prefix))
    };
    u32::from(ip) & mask == u32::from(net) & mask
}

fn overlaps_v4(a: Ipv4Addr, ap: u8, b: Ipv4Addr, bp: u8) -> bool {
    // Two prefixes overlap exactly when one contains the other's network address.
    in_v4(a, b, bp) || in_v4(b, a, ap)
}

/// Destinations a guest must never be allowed to reach, whatever the operator lists: the host's
/// loopback, link-local (cloud metadata lives at 169.254.169.254) and the unspecified address.
fn forbidden(ip: IpAddr, prefix: u8) -> bool {
    match ip {
        IpAddr::V4(v4) => {
            prefix == 0
                || overlaps_v4(v4, prefix, Ipv4Addr::new(127, 0, 0, 0), 8)
                || overlaps_v4(v4, prefix, Ipv4Addr::new(169, 254, 0, 0), 16)
                || overlaps_v4(v4, prefix, Ipv4Addr::UNSPECIFIED, 8)
        }
        IpAddr::V6(v6) => {
            prefix == 0
                || v6 == Ipv6Addr::LOCALHOST
                || v6.is_unspecified()
                || (v6.segments()[0] & 0xffc0) == 0xfe80 // fe80::/10
                || v6.to_ipv4_mapped().is_some_and(|m| forbidden(IpAddr::V4(m), prefix.saturating_sub(96)))
        }
    }
}

/// Checks a tap configuration.
pub fn validate_tap(t: &TapConfig) -> Result<(), MicroVmError> {
    if t.tap.is_empty()
        || t.tap.len() > 15
        || !t
            .tap
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || matches!(b, b'_' | b'-'))
    {
        return bad("tap device name must be 1 to 15 characters of [a-z0-9_-]");
    }
    let octets: Vec<&str> = t.guest_mac.split(':').collect();
    let parsed: Vec<Option<u8>> = octets
        .iter()
        .map(|o| {
            if o.len() == 2 {
                u8::from_str_radix(o, 16).ok()
            } else {
                None
            }
        })
        .collect();
    if octets.len() != 6 || parsed.iter().any(Option::is_none) {
        return bad("guest MAC must be six hex octets separated by colons");
    }
    let first = parsed[0].unwrap_or(0);
    if first & 0x01 != 0 || first & 0x02 == 0 {
        return bad("guest MAC must be unicast and locally administered");
    }
    if t.egress.is_empty() {
        return bad(
            "tap mode needs at least one egress rule; use no network device to deny everything",
        );
    }
    if t.egress.len() > MAX_EGRESS_RULES {
        return bad("too many egress rules");
    }
    for r in &t.egress {
        let (ip, prefix) = parse_dest(&r.dest)?;
        if r.port == 0 {
            return bad("egress port must be non-zero");
        }
        if forbidden(ip, prefix) {
            return bad(format!("egress destination {:?} is never allowed", r.dest));
        }
    }
    Ok(())
}

/// A stable, nft-safe table name for a VM.
fn table_name(vm_id: &str) -> String {
    let h: String = vm_id
        .bytes()
        .filter(u8::is_ascii_alphanumeric)
        .map(char::from)
        .take(24)
        .collect();
    format!("tc_vm_{h}")
}

fn rule_line(r: &EgressRule, tap: &str) -> Result<String, MicroVmError> {
    let (ip, prefix) = parse_dest(&r.dest)?;
    let (fam, full) = match ip {
        IpAddr::V4(_) => ("ip", 32),
        IpAddr::V6(_) => ("ip6", 128),
    };
    let dest = if prefix == full {
        ip.to_string()
    } else {
        format!("{ip}/{prefix}")
    };
    let proto = match r.proto {
        EgressProto::Tcp => "tcp",
        EgressProto::Udp => "udp",
    };
    Ok(format!(
        "    iifname \"{tap}\" {fam} daddr {dest} {proto} dport {} ct state new accept\n",
        r.port
    ))
}

/// The ruleset to load in the VM's network namespace.
pub fn render_nft(vm_id: &str, t: &TapConfig) -> Result<String, MicroVmError> {
    validate_tap(t)?;
    let name = table_name(vm_id);
    let mut s = String::new();
    s.push_str(&format!("table netdev {name}_l2 {{\n"));
    s.push_str("  chain ingress {\n");
    s.push_str(&format!(
        "    type filter hook ingress device \"{}\" priority -500; policy accept;\n",
        t.tap
    ));
    s.push_str(&format!("    ether saddr != {} drop\n", t.guest_mac));
    s.push_str("  }\n}\n");
    s.push_str(&format!("table inet {name} {{\n"));
    s.push_str("  chain input {\n");
    s.push_str("    type filter hook input priority 0; policy drop;\n");
    s.push_str("    iifname \"lo\" accept\n");
    s.push_str("  }\n");
    s.push_str("  chain forward {\n");
    s.push_str("    type filter hook forward priority 0; policy drop;\n");
    s.push_str(&format!(
        "    oifname \"{}\" ct state established,related accept\n",
        t.tap
    ));
    s.push_str(&format!(
        "    iifname \"{}\" ct state established,related accept\n",
        t.tap
    ));
    for r in &t.egress {
        s.push_str(&rule_line(r, &t.tap)?);
    }
    s.push_str("  }\n");
    s.push_str("  chain output {\n");
    s.push_str("    type filter hook output priority 0; policy accept;\n");
    s.push_str("  }\n}\n");
    Ok(s)
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;

    fn tap() -> TapConfig {
        TapConfig {
            tap: "tap-abc".into(),
            guest_mac: "06:00:ac:10:00:02".into(),
            egress: vec![
                EgressRule {
                    dest: "93.184.216.34".into(),
                    proto: EgressProto::Tcp,
                    port: 443,
                },
                EgressRule {
                    dest: "2001:db8::/32".into(),
                    proto: EgressProto::Udp,
                    port: 53,
                },
            ],
        }
    }

    #[test]
    fn a_good_configuration_validates_and_renders() {
        let t = tap();
        validate_tap(&t).unwrap();
        let s = render_nft("cmp-0123abcd", &t).unwrap();
        assert!(s.contains("policy drop;"));
        assert!(s.contains(
            "iifname \"tap-abc\" ip daddr 93.184.216.34 tcp dport 443 ct state new accept"
        ));
        assert!(s.contains("ip6 daddr 2001:db8::/32 udp dport 53"));
        assert!(s.contains("ether saddr != 06:00:ac:10:00:02 drop"));
        // Deny by default in both directions, and nothing is accepted from the guest except the list.
        let forward = s
            .split("chain forward")
            .nth(1)
            .unwrap()
            .split("chain output")
            .next()
            .unwrap();
        assert!(forward.contains("policy drop"));
        assert_eq!(forward.matches("accept").count(), 2 + t.egress.len());
    }

    #[test]
    fn dangerous_or_meaningless_configurations_are_refused() {
        let mut t = tap();
        t.egress.clear();
        assert!(validate_tap(&t).is_err(), "empty allow-list");
        for dest in [
            "0.0.0.0/0",
            "127.0.0.1",
            "169.254.169.254",
            "169.254.0.0/16",
            "10.0.0.0/0",
            "::1",
            "fe80::1",
            "::",
            "::/0",
            "::ffff:127.0.0.1",
            "not-an-ip",
            "1.2.3.4/33",
            "1.2.3.4/x",
        ] {
            let mut t = tap();
            t.egress[0].dest = dest.into();
            assert!(validate_tap(&t).is_err(), "{dest}");
        }
        let mut t = tap();
        t.egress[0].port = 0;
        assert!(validate_tap(&t).is_err());
        for name in [
            "",
            "UPPER",
            "has space",
            "a-name-that-is-way-too-long",
            "x;y",
        ] {
            let mut t = tap();
            t.tap = name.into();
            assert!(validate_tap(&t).is_err(), "{name}");
        }
        for mac in [
            "",
            "06:00:ac:10:00",
            "07:00:ac:10:00:02",
            "04:00:ac:10:00:02",
            "zz:00:ac:10:00:02",
            "6:0:a:1:0:2",
        ] {
            let mut t = tap();
            t.guest_mac = mac.into();
            assert!(validate_tap(&t).is_err(), "{mac}");
        }
        let mut t = tap();
        t.egress = vec![t.egress[0].clone(); MAX_EGRESS_RULES + 1];
        assert!(validate_tap(&t).is_err());
    }

    #[test]
    fn the_table_name_is_nft_safe() {
        assert_eq!(table_name("cmp-0123-abcd"), "tc_vm_cmp0123abcd");
        assert!(table_name("a;b\"c")
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_'));
    }

    /// Syntax-checks the ruleset with the real `nft`, when it is installed. `nft -c` parses and
    /// evaluates without applying anything.
    #[test]
    fn nft_accepts_the_ruleset() {
        let Ok(nft) = which("nft") else {
            eprintln!("nft_accepts_the_ruleset: SKIPPED (no nft binary)");
            return;
        };
        let rules = render_nft("cmp-0123abcd", &tap()).unwrap();
        let dir = tempfile::tempdir().unwrap();
        let f = dir.path().join("r.nft");
        std::fs::write(&f, &rules).unwrap();
        let out = std::process::Command::new(nft)
            .arg("-c")
            .arg("-f")
            .arg(&f)
            .output()
            .unwrap();
        let err = String::from_utf8_lossy(&out.stderr);
        if err.contains("Operation not permitted")
            || err.contains("Could not process rule: Operation not supported")
        {
            eprintln!("nft_accepts_the_ruleset: SKIPPED (nft cannot run here: {err})");
            return;
        }
        assert!(
            out.status.success(),
            "nft -c rejected the ruleset: {err}\n{rules}"
        );
    }

    fn which(name: &str) -> Result<std::path::PathBuf, ()> {
        for dir in ["/usr/sbin", "/sbin", "/usr/bin", "/bin"] {
            let p = std::path::Path::new(dir).join(name);
            if p.exists() {
                return Ok(p);
            }
        }
        Err(())
    }
}
