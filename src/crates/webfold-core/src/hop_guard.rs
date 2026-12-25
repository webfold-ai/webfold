use std::net::{IpAddr, SocketAddr, ToSocketAddrs};

/// Destination classes an operator has authorised in addition to public
/// addresses. `Default` authorises public addresses only, which refuses
/// loopback, link-local (including cloud metadata), private and every other
/// non-global destination. Set by in-process operator code through
/// [`set_destination_policy`]; see the module-level threat-model note above for
/// why no request, CLI flag, config file or environment variable participates.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct DestinationPolicy {
    /// Permit `127.0.0.0/8` and `::1` destinations — an in-process fixture or
    /// service the operator bound on loopback.
    pub loopback: bool,
}

static POLICY: std::sync::RwLock<DestinationPolicy> =
    std::sync::RwLock::new(DestinationPolicy { loopback: false });

/// The operator's destination policy. The only writer in the whole process is
/// [`set_destination_policy`]; it is called from an embedding `main` or a test
/// run's fixture setup, never from anything a request carries. Complexity:
/// O(1) time and O(1) space — one `RwLock` read of a two-field copy.
pub fn destination_policy() -> DestinationPolicy {
    *POLICY
        .read()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// Replace the process-wide destination policy. Complexity: O(1) time and O(1)
/// space — one `RwLock` write of a two-field copy.
pub fn set_destination_policy(policy: DestinationPolicy) {
    *POLICY
        .write()
        .unwrap_or_else(|poisoned| poisoned.into_inner()) = policy;
}

/// Upper bound on the addresses one host name may answer with. A longer
/// answer is refused rather than sampled, so a rebinding name cannot hide a
/// private address behind 33 public ones.
pub const MAX_ADDRESSES: usize = 32;

/// Split `url` into `(scheme, host, port)`, permitting only `http`/`https`.
/// `file:`, `data:`, `blob:` and `javascript:` never reach a socket from this
/// policy. Complexity: O(len(url)) time, O(1) extra space, one linear scan of
/// the URL with no allocation beyond the lowered-case scheme and host.
pub fn parse_authority(url: &str) -> Result<(String, String, u16), String> {
    if url.is_empty() || url.len() > 8192 || url.chars().any(|c| c.is_control()) {
        return Err("destination URL is empty, oversized or carries control characters".into());
    }
    let (scheme, rest) = url
        .split_once("://")
        .ok_or("destination URL has no scheme")?
        .to_owned();
    let scheme = scheme.to_ascii_lowercase();
    if scheme != "http" && scheme != "https" {
        return Err(format!(
            "destination scheme {scheme:?} is not http or https"
        ));
    }
    let authority_end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    let authority = &rest[..authority_end];
    if authority.is_empty() || authority.contains('@') {
        return Err("destination authority is empty or carries userinfo".into());
    }
    let default_port = if scheme == "https" { 443 } else { 80 };
    // A bracketed IPv6 literal holds several colons, so only an unbracketed
    // `host:digits` suffix counts as an explicit port.
    let (host, port) = match authority.rsplit_once(':') {
        Some((h, p))
            if !h.contains('[') && !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit()) =>
        {
            (
                h.to_ascii_lowercase(),
                p.parse::<u16>()
                    .map_err(|_| format!("destination port {p:?} is out of range"))?,
            )
        }
        // A bracketed IPv6 literal: `[::1]` or `[::1]:8080`. The brackets are not
        // part of the host, and the port (if present) follows the closing bracket.
        _ if authority.starts_with('[') => {
            let inner = authority
                .split_once(']')
                .ok_or_else(|| format!("destination authority {authority:?} is malformed"))?;
            let host = inner.0.trim_start_matches('[').to_ascii_lowercase();
            match inner.1.strip_prefix(':') {
                Some(p) if !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit()) => (
                    host,
                    p.parse::<u16>()
                        .map_err(|_| format!("destination port {p:?} is out of range"))?,
                ),
                None => (host, default_port),
                Some(_) => {
                    return Err(format!("destination authority {authority:?} is malformed"));
                }
            }
        }
        _ => (authority.to_ascii_lowercase(), default_port),
    };
    if host.is_empty() {
        return Err("destination host is empty".into());
    }
    Ok((scheme, host, port))
}

/// True when `ip` lies outside every destination network a fetch must refuse:
/// IPv4 `0/8`, `10/8`, `100.64/10`, `127/8`, `169.254/16` (cloud metadata),
/// `172.16/12`, `192.168/16`, `192.0.0/24`, `192.0.2/24`, `198.18/15`,
/// `198.51.100/24`, `203.0.113/24`, `224/4` and above; IPv6 `::1`, IPv4-mapped
/// and 6to4 wrappers of any of those, `2002::/16`, and every address outside
/// global unicast `2000::/3` (which covers `fc00::/7` and `fe80::/10`).
/// Complexity: O(1) time and O(1) space — a fixed case analysis over four
/// octets or eight segments, no loop over a data-dependent range beyond the
/// eight-segment walk.
pub fn address_is_public(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(ip) => {
            let [a, b, c, _] = ip.octets();
            !(a == 0
                || a == 10
                || a == 127
                || a >= 224
                || (a == 100 && (64..=127).contains(&b))
                || (a == 169 && b == 254)
                || (a == 172 && (16..=31).contains(&b))
                || (a == 192 && (b == 168 || (b == 0 && (c == 0 || c == 2))))
                || (a == 198 && (b == 18 || b == 19 || (b == 51 && c == 100)))
                || (a == 203 && b == 0 && c == 113))
        }
        IpAddr::V6(ip) => {
            if let Some(mapped) = ip.to_ipv4_mapped() {
                return address_is_public(IpAddr::V4(mapped));
            }
            let s = ip.segments();
            (s[0] & 0xe000) == 0x2000
                && s[0] != 0x2002
                && !(s[0] == 0x2001 && (s[1] == 0 || s[1] == 2 || s[1] == 0x0db8))
        }
    }
}

/// True when `ip` is a destination the operator's `policy` permits: a public
/// address, or loopback when the operator authorised it. Every class refused by
/// [`address_is_public`] stays refused — the policy only ADDS the loopback class.
/// Complexity: O(1) time and O(1) space — one predicate call plus an `is_loopback`.
pub fn address_is_permitted(ip: IpAddr, policy: DestinationPolicy) -> bool {
    address_is_public(ip) || (policy.loopback && ip.is_loopback())
}

/// Resolve `host:port` and require every answer to be permitted by
/// [`destination_policy`]. Fails closed: an empty answer, an answer longer than
/// [`MAX_ADDRESSES`], or any single non-permitted address refuses the hop.
/// The returned addresses are the ones the caller must DIAL, not merely the ones
/// that were inspected.
/// Complexity: O(A) time and O(A) space for the A ≤ `MAX_ADDRESSES` answers;
/// the bound is a `count` after the resolver returns, not a truncation.
pub fn resolve_public(host: &str, port: u16) -> Result<Vec<SocketAddr>, String> {
    resolve_permitted(host, port, destination_policy())
}

/// [`resolve_public`] against an explicit policy, so a caller can evaluate a
/// destination under a stated configuration without mutating the process-wide
/// one. Complexity: as [`resolve_public`].
pub fn resolve_permitted(
    host: &str,
    port: u16,
    policy: DestinationPolicy,
) -> Result<Vec<SocketAddr>, String> {
    let addrs: Vec<SocketAddr> = (host, port)
        .to_socket_addrs()
        .map_err(|e| format!("destination host {host:?} did not resolve: {e}"))?
        .collect();
    if addrs.is_empty() {
        return Err(format!("destination host {host:?} resolved to no address"));
    }
    if addrs.len() > MAX_ADDRESSES {
        return Err(format!(
            "destination host {host:?} resolved to {} addresses, bound is {MAX_ADDRESSES}",
            addrs.len()
        ));
    }
    if let Some(denied) = addrs.iter().find(|a| !address_is_permitted(a.ip(), policy)) {
        return Err(format!(
            "destination host {host:?} resolves to non-public address {denied}"
        ));
    }
    Ok(addrs)
}

/// The per-hop check: scheme, authority shape, then the resolved destination.
/// Every caller on an egress route runs this immediately before it opens the
/// socket for that hop — including the caller's own URL, because in this
/// deployment the caller is untrusted. The returned addresses are the ones to
/// dial. Complexity: O(A) time, O(A) space, as [`resolve_public`].
pub fn check_url(url: &str) -> Result<Vec<SocketAddr>, String> {
    check_url_permitted(url, destination_policy())
}

/// [`check_url`] against an explicit policy. Complexity: as [`resolve_public`].
pub fn check_url_permitted(
    url: &str,
    policy: DestinationPolicy,
) -> Result<Vec<SocketAddr>, String> {
    let (_, host, port) = parse_authority(url)?;
    resolve_permitted(&host, port, policy)
}
