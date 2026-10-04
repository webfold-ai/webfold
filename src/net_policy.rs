//! Network authority adapter — the one decision point for every hop's destination,
//! its dialled address and which credentials that hop may carry.
//!
//! THREAT MODEL (this is a security boundary; read it before changing the checks).
//! webfold runs as a hosted crawler on a rented box for clients that are NOT trusted
//! and not mutually trusted, so every URL is attacker-controlled and gets the same
//! authority check whether webfold or the caller chose it. There is no "the caller
//! picked it, so it is fine" exemption at hop 0.
//!
//! Three decisions live here, in this order, and this module exists because they must
//! be taken together and separately from the socket that consumes them:
//!
//! 1. **Destination.** [`classify`] names why an address is refused. It does not
//!    *decide* — [`crate::fetch::hop_guard`] decides, from the committed per-hop
//!    destination policy that every egress route already runs. This adapter wraps the
//!    committed decision so the refusal names a class (`private RFC 1918`, `IPv6 ULA`,
//!    `IPv6 link-local`, …) instead of "non-public". `tests/net_policy.rs`
//!    (`classify_agrees_with_the_committed_hop_guard`) checks the two agree address
//!    for address, so the naming layer cannot drift into a second policy.
//! 2. **Binding.** [`authorize_with`] resolves a name ONCE and returns the one address
//!    the hop's socket must dial ([`AuthorizedHop::pin`]). [`connect_to`] then refuses
//!    any resolution that does not contain that pin, so a name that rebinds between
//!    authorization and connect is refused rather than followed to a new address.
//! 3. **Credentials.** [`credential_scope`] withholds `Authorization`, `Cookie` and
//!    their siblings from any hop whose origin differs from the origin the caller
//!    supplied them for, and [`authorize_from`] refuses such a hop outright.
//!    [`hop_head`] strips them as well, so a caller that ignores the refusal and builds
//!    the head itself still cannot leak them.
//!
//! Nothing here opens a socket, resolves by itself, or reads configuration. The socket,
//! the TLS SNI name and the `Host` header stay with the transport; this module supplies
//! the authority that must hold before any of them are used.

use std::net::{IpAddr, SocketAddr, ToSocketAddrs};

use crate::fetch::hop_guard::{self, DestinationPolicy};

/// A scheme/host/port triple. Two origins are equal only when all three are, so the
/// default port is already normalised (https is 443, http is 80) and `https://h` and
/// `https://h:443` are the same origin.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Origin {
    pub scheme: String,
    pub host: String,
    pub port: u16,
}

impl Origin {
    /// The `(scheme, host, port)` webfold normalises a URL to.
    /// Complexity: O(len(url)) time, O(len(url)) space — one linear scan of the URL
    /// performed by [`hop_guard::parse_authority`], plus the three lowered-case copies.
    pub fn of(url: &str) -> Result<Self, String> {
        let (scheme, host, port) =
            hop_guard::parse_authority(url).map_err(|e| format!("refused {e}"))?;
        Ok(Self { scheme, host, port })
    }
}

/// Why an address is refused. [`DestinationClass::is_public`] is the adapter's
/// agreement surface with the committed guard: exactly the classes the guard refuses
/// are everything other than [`DestinationClass::Public`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DestinationClass {
    Public,
    Ipv4Unspecified,
    Ipv4PrivateRfc1918,
    Ipv4CarrierNat,
    Ipv4Loopback,
    Ipv4LinkLocal,
    Ipv4IetfProtocolAssignment,
    Ipv4Benchmark,
    Ipv4Documentation,
    Ipv4Multicast,
    Ipv4Reserved,
    Ipv6Loopback,
    Ipv6UniqueLocal,
    Ipv6LinkLocal,
    Ipv6SixToFour,
    Ipv6Special,
    Ipv6OutsideGlobalUnicast,
    /// An IPv6 address that embeds an IPv4 address in its low 32 bits (`::ffff:a.b.c.d`).
    /// Carries the embedded address so the refusal names what is inside it.
    Ipv6EmbeddedV4(IpAddr),
}

impl DestinationClass {
    /// True for a destination a fetch may reach.
    /// Complexity: O(1) time and O(1) space.
    pub fn is_public(&self) -> bool {
        match self {
            Self::Public => true,
            Self::Ipv6EmbeddedV4(ip) => Self::classify_v4(match ip {
                IpAddr::V4(v4) => v4.octets(),
                // `Ipv6EmbeddedV4` is only ever built from a v4-mapped address.
                IpAddr::V6(_) => [0, 0, 0, 0],
            })
            .is_public(),
            _ => false,
        }
    }

    /// The stable name a refusal quotes, so the refusal says which destination class
    /// was hit. Complexity: O(1) time and O(1) space — one `&'static str` per variant.
    pub fn name(&self) -> &'static str {
        match self {
            Self::Public => "public unicast",
            Self::Ipv4Unspecified => "IPv4 `this network` 0.0.0.0/8",
            Self::Ipv4PrivateRfc1918 => "private RFC 1918",
            Self::Ipv4CarrierNat => "carrier-grade NAT 100.64.0.0/10",
            Self::Ipv4Loopback => "IPv4 loopback 127.0.0.0/8",
            Self::Ipv4LinkLocal => "IPv4 link-local 169.254.0.0/16",
            Self::Ipv4IetfProtocolAssignment => "IPv4 IETF protocol assignment 192.0.0.0/24",
            Self::Ipv4Benchmark => "IPv4 benchmarking 198.18.0.0/15",
            Self::Ipv4Documentation => "IPv4 documentation",
            Self::Ipv4Multicast => "IPv4 multicast 224.0.0.0/4",
            Self::Ipv4Reserved => "IPv4 reserved 240.0.0.0/4",
            Self::Ipv6Loopback => "IPv6 loopback ::1",
            Self::Ipv6UniqueLocal => "IPv6 unique local fc00::/7",
            Self::Ipv6LinkLocal => "IPv6 link-local fe80::/10",
            Self::Ipv6SixToFour => "IPv6 6to4 2002::/16",
            Self::Ipv6Special => {
                "IPv6 special-purpose (2001:0000::/32, 2001:0002::/48, 2001:0db8::/32)"
            }
            Self::Ipv6OutsideGlobalUnicast => "IPv6 outside global unicast 2000::/3",
            Self::Ipv6EmbeddedV4(_) => "IPv6-embedded IPv4 address",
        }
    }

    /// The class of an IPv4 address, by the clauses of the committed guard.
    /// Complexity: O(1) time and O(1) space — a fixed case analysis over four octets.
    pub fn classify_v4([a, b, c, _]: [u8; 4]) -> Self {
        if a == 10 || (a == 172 && (16..=31).contains(&b)) || (a == 192 && b == 168) {
            return Self::Ipv4PrivateRfc1918;
        }
        if a == 0 {
            return Self::Ipv4Unspecified;
        }
        if a == 127 {
            return Self::Ipv4Loopback;
        }
        if a == 100 && (64..=127).contains(&b) {
            return Self::Ipv4CarrierNat;
        }
        if a == 169 && b == 254 {
            return Self::Ipv4LinkLocal;
        }
        if a == 192 && b == 0 && c == 0 {
            return Self::Ipv4IetfProtocolAssignment;
        }
        if a == 198 && (b == 18 || b == 19) {
            return Self::Ipv4Benchmark;
        }
        if (a == 192 && b == 0 && c == 2)
            || (a == 198 && b == 51 && c == 100)
            || (a == 203 && b == 0 && c == 113)
        {
            return Self::Ipv4Documentation;
        }
        if (224..240).contains(&a) {
            return Self::Ipv4Multicast;
        }
        if a >= 240 {
            return Self::Ipv4Reserved;
        }
        Self::Public
    }
}

/// The class of an address, over IPv4 or IPv6.
///
/// The IPv6 arms mirror the committed guard's refusal clauses exactly: an
/// IPv4-mapped address is classified by what it carries, `2002::/16` and
/// `2001:0000::/32`, `2001:0002::/48`, `2001:0db8::/32` are refused, and every
/// address outside global unicast `2000::/3` is refused — which is what covers
/// `fc00::/7` and `fe80::/10`.
///
/// Complexity: O(1) time and O(1) space — a fixed case analysis over four octets or
/// eight segments.
pub fn classify(ip: IpAddr) -> DestinationClass {
    let IpAddr::V6(ip) = ip else {
        return DestinationClass::classify_v4(match ip {
            IpAddr::V4(v4) => v4.octets(),
            IpAddr::V6(_) => [0, 0, 0, 0],
        });
    };
    if let Some(mapped) = ip.to_ipv4_mapped() {
        return DestinationClass::Ipv6EmbeddedV4(IpAddr::V4(mapped));
    }
    let s = ip.segments();
    if s == [0, 0, 0, 0, 0, 0, 0, 1] {
        return DestinationClass::Ipv6Loopback;
    }
    if (s[0] & 0xfe00) == 0xfc00 {
        return DestinationClass::Ipv6UniqueLocal;
    }
    if (s[0] & 0xffc0) == 0xfe80 {
        return DestinationClass::Ipv6LinkLocal;
    }
    if s[0] == 0x2002 {
        return DestinationClass::Ipv6SixToFour;
    }
    if s[0] == 0x2001 && (s[1] == 0 || s[1] == 2 || s[1] == 0x0db8) {
        return DestinationClass::Ipv6Special;
    }
    if (s[0] & 0xe000) != 0x2000 {
        return DestinationClass::Ipv6OutsideGlobalUnicast;
    }
    DestinationClass::Public
}

/// Header fields that carry a caller credential. Sending one to an origin other than
/// the origin the caller supplied it for hands a secret to that origin, so these are
/// the fields [`credential_scope`] governs.
///
/// Complexity: O(len(name)) time, O(1) space — one case-insensitive comparison per name.
pub fn is_credential_header(name: &str) -> bool {
    const CREDENTIALS: [&str; 4] = ["authorization", "proxy-authorization", "cookie", "cookie2"];
    let lowered = name.to_ascii_lowercase();
    CREDENTIALS.iter().any(|c| *c == lowered)
}

/// Whether a hop may carry the caller's credentials.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CredentialScope {
    /// The caller supplied no credential header, so there is nothing to withhold.
    None,
    /// The caller's credential headers are disclosed to this origin only.
    Disclosed(Origin),
    /// The hop's origin differs from the origin the caller's credential headers belong
    /// to; they are not disclosed here.
    Withheld { from: Origin, to: Origin },
}

impl CredentialScope {
    /// True when a credential header may be sent on this hop.
    /// Complexity: O(1) time and O(1) space.
    pub fn discloses(&self) -> bool {
        !matches!(self, Self::Withheld { .. })
    }
}

/// The credential scope of one hop: `Disclosed` when the hop's origin is the origin
/// the caller's credentials belong to, `Withheld` when it is not, `None` when the
/// caller supplied none. A scheme downgrade is an origin change, so credentials do not
/// survive `https` → `http` for the same host.
///
/// Complexity: O(1) time and O(1) space — one comparison of two already-parsed
/// triples, plus one `Option` clone on the withheld path.
pub fn credential_scope(
    credential_origin: Option<&Origin>,
    hop_origin: &Origin,
) -> CredentialScope {
    let from = credential_origin;
    if from.is_some() && from != Some(hop_origin) {
        return CredentialScope::Withheld {
            from: from.cloned().expect("checked"),
            to: hop_origin.clone(),
        };
    }
    match from {
        Some(origin) => CredentialScope::Disclosed(origin.clone()),
        None => CredentialScope::None,
    }
}

/// The header set one hop sends, and the credential fields that were held back.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HopHead {
    pub headers: Vec<(String, String)>,
    /// Lowercased names of credential fields present in the caller's set and withheld
    /// for this hop's origin, so a caller can evidence the withholding.
    pub withheld: Vec<String>,
}

/// Build one hop's header set: the fixed request fields, plus the caller's fields, less
/// the credential fields this hop's `scope` does not disclose. This is the second,
/// independent barrier behind [`authorize_from`]'s refusal — a caller that ignores the
/// refusal and builds the head itself still cannot send the field.
///
/// Complexity: O(H) time and O(H) space for the H header fields, plus O(len(name)) per
/// credential name compared.
pub fn hop_head(
    fixed: &[(String, String)],
    extra: &[(String, String)],
    scope: &CredentialScope,
) -> HopHead {
    let mut headers = fixed.to_vec();
    let mut withheld = Vec::new();
    for (name, value) in extra {
        if is_credential_header(name) && !scope.discloses() {
            withheld.push(name.to_ascii_lowercase());
            continue;
        }
        headers.push((name.clone(), value.clone()));
    }
    HopHead { headers, withheld }
}

/// One hop the network authority has authorised: its origin, the addresses the name
/// answered with, the ONE of them whose socket may be opened, and the credential scope
/// of that hop.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AuthorizedHop {
    /// The URL webfold requested for this hop.
    pub url: String,
    /// The origin of that URL.
    pub origin: Origin,
    /// Every address the name answered with, each permitted by the committed guard, in
    /// resolver order, bounded by [`hop_guard::MAX_ADDRESSES`].
    pub resolved: Vec<SocketAddr>,
    /// The address this hop's socket must dial. A client that resolves the name again
    /// instead of dialling this is not holding this authority.
    pub pin: SocketAddr,
    /// Which of the caller's credential headers this hop may carry.
    pub scope: CredentialScope,
}

/// Resolve `url` under `policy` and refuse it unless every answer is permitted.
///
/// Thin wrapper over [`authorize_with`] with the committed guard as the resolver.
/// Complexity: O(A) time and O(A) space for the A ≤ [`hop_guard::MAX_ADDRESSES`]
/// answers, one resolver call.
pub fn authorize(url: &str, policy: DestinationPolicy) -> Result<AuthorizedHop, String> {
    authorize_from(url, None, policy)
}

/// [`authorize`] for a hop that may carry `credential_origin`'s credentials: the hop is
/// refused outright when its origin differs from that origin, because a redirect to a
/// different origin must not receive the credential.
///
/// Complexity: as [`authorize`].
pub fn authorize_from(
    url: &str,
    credential_origin: Option<&Origin>,
    policy: DestinationPolicy,
) -> Result<AuthorizedHop, String> {
    authorize_with(url, credential_origin, policy, resolve_all)
}

/// Resolve `host:port` to its answers, WITHOUT deciding whether they are permitted.
///
/// The adapter makes that decision itself, over [`hop_guard::address_is_permitted`], so
/// the refusal can name the destination class instead of the committed guard's
/// undifferentiated "non-public address". The empty-answer and address-bound checks
/// live in [`authorize_with`], which every caller of this resolver goes through.
///
/// Complexity: O(A) time and O(A) space for the A answers the resolver returns; the
/// bound is enforced by the caller, not by truncating here.
pub fn resolve_all(host: &str, port: u16) -> Result<Vec<SocketAddr>, String> {
    let addrs: Vec<SocketAddr> = (host, port)
        .to_socket_addrs()
        .map_err(|e| format!("destination host {host:?} did not resolve: {e}"))?
        .collect();
    Ok(addrs)
}

/// [`authorize_from`] with the resolver supplied, so the bound between authorization and
/// connect can be exercised without a live resolver. `resolve` is called EXACTLY ONCE:
/// the returned [`AuthorizedHop::pin`] is the address the socket must dial, and the
/// caller's own second resolution is a fact this module must not depend on.
///
/// Complexity: O(A) time and O(A) space for the A answers; one `resolve` call, one
/// linear pass, no loop over anything else.
pub fn authorize_with<F>(
    url: &str,
    credential_origin: Option<&Origin>,
    policy: DestinationPolicy,
    resolve: F,
) -> Result<AuthorizedHop, String>
where
    F: Fn(&str, u16) -> Result<Vec<SocketAddr>, String>,
{
    let origin = Origin::of(url)?;
    let resolved = resolve(&origin.host, origin.port)?;
    if resolved.is_empty() {
        return Err(format!(
            "refused: {url} resolved to no address for hop {}",
            origin.host
        ));
    }
    if resolved.len() > hop_guard::MAX_ADDRESSES {
        return Err(format!(
            "refused: {url} resolved to {} addresses, bound is {}",
            resolved.len(),
            hop_guard::MAX_ADDRESSES
        ));
    }
    // Fail closed on the whole answer, not the first entry: a rebinding name must not
    // hide a refused address behind permitted ones.
    if let Some(denied) = resolved
        .iter()
        .find(|a| !hop_guard::address_is_permitted(a.ip(), policy))
    {
        let class = classify(denied.ip());
        return Err(format!(
            "refused: {url} resolves to {} {}, which is not a permitted destination",
            denied.ip(),
            class.name()
        ));
    }
    let scope = credential_scope(credential_origin, &origin);
    if let CredentialScope::Withheld { from, to } = &scope {
        return Err(format!(
            "refused: {url} is origin {}://{}:{} and the caller's credentials belong to {}://{}:{}, so no credential is disclosed across the redirect",
            to.scheme, to.host, to.port, from.scheme, from.host, from.port
        ));
    }
    Ok(AuthorizedHop {
        url: url.to_string(),
        origin,
        pin: resolved[0],
        resolved,
        scope,
    })
}

/// The address this hop's socket must dial, checked against the resolution the connect
/// step actually got.
///
/// Refuses, by name: an empty answer, an answer over [`hop_guard::MAX_ADDRESSES`], any
/// answer containing an address the committed guard does not permit, and — the
/// rebinding case — an answer that does not contain [`AuthorizedHop::pin`]. Returns the
/// pin on success, so the caller cannot dial anything else.
///
/// Complexity: O(A) time and O(A) space for the A answers of the connect-time
/// resolution; two linear passes and no allocation beyond the iterator.
pub fn connect_to(hop: &AuthorizedHop, fresh: &[SocketAddr]) -> Result<SocketAddr, String> {
    if fresh.is_empty() {
        return Err(format!(
            "refused: {} resolved to no address at connect time; the hop was authorised against {}",
            hop.origin.host, hop.pin
        ));
    }
    if fresh.len() > hop_guard::MAX_ADDRESSES {
        return Err(format!(
            "refused: {} resolved to {} addresses at connect time, bound is {}",
            hop.origin.host,
            fresh.len(),
            hop_guard::MAX_ADDRESSES
        ));
    }
    if let Some(denied) = fresh
        .iter()
        .find(|a| !hop_guard::address_is_permitted(a.ip(), hop_guard::destination_policy()))
    {
        let class = classify(denied.ip());
        return Err(format!(
            "refused: {} resolved to {} {} at connect time, which is not a permitted destination",
            hop.origin.host,
            denied.ip(),
            class.name()
        ));
    }
    if !fresh.contains(&hop.pin) {
        return Err(format!(
            "refused: {} rebound between authorization and connect — it was authorised against {} and now answers {:?}; the hop is not dialled",
            hop.origin.host,
            hop.pin,
            fresh
        ));
    }
    Ok(hop.pin)
}
