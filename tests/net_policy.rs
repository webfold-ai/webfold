//! C3 network authority: the destination, binding and credential decisions the adapter
//! makes before any hop's socket opens.
//!
//! Every refusal below is webfold's own and is produced by `src/net_policy.rs`. Each one
//! is what `tools/webfold/net_policy_controls.py` removes, one mutant per refusal, so a
//! mutant that leaves this file green means that control does not exercise the invariant.
//!
//! No test here opens a socket or needs a live resolver: `authorize_with` takes the
//! resolver as an argument, which is how the bound between authorization and connect is
//! exercised with two different answers for the same name. The `authorize` calls that do
//! reach the committed guard use numeric literals, which the resolver parses without a
//! DNS query.

use std::net::{IpAddr, SocketAddr};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

use webfold::fetch::hop_guard::{self, DestinationPolicy};
use webfold::net_policy::{self, CredentialScope, DestinationClass, Origin};

/// A public address no test may depend on resolving: `example.com`'s own, used as a
/// literal so the resolver parses it with no DNS query.
const PUBLIC_V4: &str = "93.184.216.34";
const PUBLIC_V4_URL: &str = "http://93.184.216.34/page";
const PUBLIC_V6: &str = "2606:2800:220:1:248:1893:25c8:1946";
const PUBLIC_V6_URL: &str = "http://[2606:2800:220:1:248:1893:25c8:1946]/page";

/// A resolver that always answers `addr`, counted so a test can see how many times the
/// adapter consulted it. The return tuple cannot be named: `impl Trait` in a type alias is
/// still unstable, so the complexity lint is scoped off here rather than crate-wide.
#[allow(clippy::type_complexity)]
fn answering(
    addr: &'static str,
) -> (
    Arc<AtomicUsize>,
    impl Fn(&str, u16) -> Result<Vec<SocketAddr>, String> + Send + Sync,
) {
    let calls = Arc::new(AtomicUsize::new(0));
    let counted = Arc::clone(&calls);
    let ip: IpAddr = addr.parse().expect("a literal address");
    let resolve = move |_host: &str, port: u16| {
        counted.fetch_add(1, Ordering::SeqCst);
        Ok(vec![SocketAddr::new(ip, port)])
    };
    (calls, resolve)
}

/// CONTROL: every private IPv4 destination class is refused by name, on the class layer
/// and on the authorisation layer, and one permitted address is not.
#[test]
fn private_ipv4_destinations_are_refused() {
    let refused: &[(&str, DestinationClass)] = &[
        ("10.0.0.5", DestinationClass::Ipv4PrivateRfc1918),
        ("172.16.0.1", DestinationClass::Ipv4PrivateRfc1918),
        ("172.31.255.255", DestinationClass::Ipv4PrivateRfc1918),
        ("192.168.1.1", DestinationClass::Ipv4PrivateRfc1918),
        ("127.0.0.1", DestinationClass::Ipv4Loopback),
        ("127.255.255.254", DestinationClass::Ipv4Loopback),
        ("169.254.169.254", DestinationClass::Ipv4LinkLocal),
        ("0.0.0.0", DestinationClass::Ipv4Unspecified),
        ("100.64.0.1", DestinationClass::Ipv4CarrierNat),
        ("192.0.0.1", DestinationClass::Ipv4IetfProtocolAssignment),
        ("192.0.2.1", DestinationClass::Ipv4Documentation),
        ("198.51.100.1", DestinationClass::Ipv4Documentation),
        ("203.0.113.1", DestinationClass::Ipv4Documentation),
        ("198.18.0.1", DestinationClass::Ipv4Benchmark),
        ("224.0.0.1", DestinationClass::Ipv4Multicast),
        ("255.255.255.255", DestinationClass::Ipv4Reserved),
    ];
    for (literal, class) in refused {
        let ip: IpAddr = literal.parse().expect("a literal address");
        assert_eq!(
            net_policy::classify(ip),
            *class,
            "{literal} must classify as {class:?}"
        );
        assert!(
            !class.is_public(),
            "{literal} is refused, so its class cannot be public"
        );
    }

    // The authorisation layer: each class is refused by name, through the committed guard.
    for (literal, class) in refused {
        let refused =
            net_policy::authorize(&format!("http://{literal}/x"), DestinationPolicy::default())
                .expect_err("a private IPv4 destination must not be authorised");
        assert!(refused.contains("refused"), "{literal}: got {refused:?}");
        assert!(
            refused.contains(class.name()),
            "{literal}: the refusal must name {} — got {refused:?}",
            class.name()
        );
    }

    // Non-vacuity: the same route authorises a public address, and the operator's
    // loopback class is still the committed policy's to widen, not the adapter's.
    let authorised = net_policy::authorize(PUBLIC_V4_URL, DestinationPolicy::default())
        .expect("a public IPv4 literal must be authorised");
    assert_eq!(authorised.pin.to_string(), format!("{PUBLIC_V4}:80"));

    let widened =
        net_policy::authorize("http://127.0.0.1:9/x", DestinationPolicy { loopback: true })
            .expect("the operator policy, not this module, widens the loopback class");
    assert_eq!(widened.pin.port(), 9);
}

/// CONTROL: every private IPv6 destination class is refused by name — unique local,
/// link-local, loopback, 6to4, special-purpose, outside global unicast, and an IPv4
/// address embedded in IPv6.
#[test]
fn ipv6_private_destinations_are_refused() {
    let refused: &[(&str, DestinationClass)] = &[
        ("::1", DestinationClass::Ipv6Loopback),
        ("fc00::1", DestinationClass::Ipv6UniqueLocal),
        ("fd12:3456:789a::1", DestinationClass::Ipv6UniqueLocal),
        ("fe80::1", DestinationClass::Ipv6LinkLocal),
        ("fe80::1:0:0:0", DestinationClass::Ipv6LinkLocal),
        ("2002:7f00:1::", DestinationClass::Ipv6SixToFour),
        ("2001::1", DestinationClass::Ipv6Special),
        ("2001:db8::1", DestinationClass::Ipv6Special),
        ("fe00::1", DestinationClass::Ipv6OutsideGlobalUnicast),
        ("::", DestinationClass::Ipv6OutsideGlobalUnicast),
    ];
    for (literal, class) in refused {
        let ip: IpAddr = literal.parse().expect("a literal address");
        assert_eq!(
            net_policy::classify(ip),
            *class,
            "{literal} must classify as {class:?}"
        );
    }

    // An IPv4-mapped address is refused for what it carries, not for being IPv6.
    let mapped: IpAddr = "::ffff:127.0.0.1".parse().expect("a mapped literal");
    assert_eq!(
        net_policy::classify(mapped),
        DestinationClass::Ipv6EmbeddedV4("127.0.0.1".parse().expect("v4"))
    );
    assert!(!net_policy::classify(mapped).is_public());

    for literal in [
        "::1",
        "fc00::1",
        "fd12:3456::1",
        "fe80::1",
        "::ffff:169.254.169.254",
    ] {
        let url = format!("http://[{literal}]/x");
        let refused = net_policy::authorize(&url, DestinationPolicy::default())
            .expect_err("a private IPv6 destination must not be authorised");
        assert!(refused.contains("refused"), "{url}: got {refused:?}");
        assert!(
            refused.contains("not a permitted destination"),
            "{url}: the refusal must say the destination is not permitted — got {refused:?}"
        );
    }

    // Non-vacuity on the IPv6 branch: a global-unicast literal is authorised, and its
    // default port is the https port, because the guard lowers it.
    let authorised = net_policy::authorize(PUBLIC_V6_URL, DestinationPolicy::default())
        .expect("a global-unicast IPv6 literal must be authorised");
    assert_eq!(authorised.origin.host, PUBLIC_V6);
    assert_eq!(authorised.pin.to_string(), format!("[{PUBLIC_V6}]:80"));
}

/// CONTROL: a name that answers differently at connect time than it did at authorization
/// is refused, and the unchanged resolution yields exactly the address authorisation
/// pinned — resolved once, and never resolved a second time by the adapter.
#[test]
fn rebinding_resolution_is_refused_and_the_pin_is_dialed() {
    let (calls, resolve) = answering(PUBLIC_V4);
    let hop =
        net_policy::authorize_with(PUBLIC_V4_URL, None, DestinationPolicy::default(), resolve)
            .expect("a public name must be authorised");
    assert_eq!(
        calls.load(Ordering::SeqCst),
        1,
        "authorisation must resolve the name once; the pin is what the socket dials"
    );
    assert_eq!(hop.pin.to_string(), format!("{PUBLIC_V4}:80"));
    assert_eq!(hop.resolved.len(), 1);

    // Unchanged resolution: the pin is the address to dial, not merely an inspected one.
    let dialled = net_policy::connect_to(&hop, &[hop.pin]).expect("an unchanged resolution");
    assert_eq!(dialled, hop.pin);

    // Rebinding: a different permitted answer for the same name is refused by name.
    let rebound: SocketAddr = "94.184.216.34:80".parse().expect("an addr");
    let refused = net_policy::connect_to(&hop, &[rebound])
        .expect_err("a name that rebound must not be dialled");
    assert!(
        refused.contains("rebound"),
        "the refusal must name the rebinding: got {refused:?}"
    );
    assert!(
        refused.contains(&format!("{PUBLIC_V4}:80")),
        "the refusal must name the address authorised against: got {refused:?}"
    );

    // Fail closed at connect time: a resolution that answers with a refused address is
    // refused even when the pin is present beside it.
    let private: SocketAddr = "127.0.0.1:80".parse().expect("an addr");
    let refused = net_policy::connect_to(&hop, &[hop.pin, private])
        .expect_err("a private address at connect time must refuse the hop");
    assert!(
        refused.contains("not a permitted destination"),
        "got {refused:?}"
    );

    // An empty or unbounded answer at connect time is refused too.
    assert!(
        net_policy::connect_to(&hop, &[]).is_err(),
        "an empty connect-time answer must refuse the hop"
    );
    let many: Vec<SocketAddr> = (0..hop_guard::MAX_ADDRESSES + 1)
        .map(|i| SocketAddr::new(hop.pin.ip(), 1000 + i as u16))
        .collect();
    assert!(
        net_policy::connect_to(&hop, &many).is_err(),
        "a connect-time answer over the address bound must refuse the hop"
    );
}

/// CONTROL: a caller's `Authorization`/`Cookie` are not forwarded to the origin a
/// redirect lands on, and the hop is refused by name rather than silently stripped.
#[test]
fn credentials_are_not_forwarded_across_origins() {
    let origin = Origin::of(PUBLIC_V4_URL).expect("a usable origin");
    let same_origin = |host: &str, port: u16| {
        Ok(vec![SocketAddr::new(
            host.parse().expect("a literal address"),
            port,
        )])
    };

    // Same origin: authorised, with the credential disclosed.
    let same = net_policy::authorize_with(
        PUBLIC_V4_URL,
        Some(&origin),
        DestinationPolicy::default(),
        same_origin,
    )
    .expect("the caller's own origin must keep its credentials");
    assert_eq!(same.scope, CredentialScope::Disclosed(origin.clone()));

    // A redirect to a different origin: refused, naming both origins.
    let other = "http://8.8.8.8/next";
    let refused = net_policy::authorize_with(
        other,
        Some(&origin),
        DestinationPolicy::default(),
        same_origin,
    )
    .expect_err("a credential must not cross to another origin");
    assert!(refused.contains("refused"), "got {refused:?}");
    assert!(
        refused.contains(&origin.host),
        "the refusal must name the origin the credential belongs to: got {refused:?}"
    );
    assert!(
        refused.contains("8.8.8.8"),
        "the refusal must name the origin the redirect landed on: got {refused:?}"
    );

    // Second barrier: a caller that builds the head itself still cannot send them.
    let fixed = vec![("Accept".to_string(), "text/html".to_string())];
    let extra = vec![
        ("Accept-Language".to_string(), "en-US".to_string()),
        ("Authorization".to_string(), "Bearer secret".to_string()),
        ("Cookie".to_string(), "session=secret".to_string()),
    ];
    let withheld_scope =
        net_policy::credential_scope(Some(&origin), &Origin::of(other).expect("origin"));
    let head = net_policy::hop_head(&fixed, &extra, &withheld_scope);
    assert_eq!(
        head.headers,
        vec![
            ("Accept".to_string(), "text/html".to_string()),
            ("Accept-Language".to_string(), "en-US".to_string()),
        ],
        "a non-credential field survives; a credential does not"
    );
    assert_eq!(
        head.withheld,
        vec!["authorization".to_string(), "cookie".to_string()]
    );

    // The credential field names are the ones a caller actually sets, case-insensitively.
    for name in [
        "Authorization",
        "authorization",
        "Cookie",
        "cookie",
        "Proxy-Authorization",
        "Cookie2",
    ] {
        assert!(
            net_policy::is_credential_header(name),
            "{name} must be a credential field"
        );
    }
    for name in [
        "Accept",
        "X-Api-Trace",
        "Authorization-Info",
        "Cookie-Policy",
    ] {
        assert!(
            !net_policy::is_credential_header(name),
            "{name} must not be a credential field"
        );
    }
}

/// CONTROL: the class layer is a naming layer over the committed guard, not a second
/// policy. Address for address the two must agree, including on the permitted side.
#[test]
fn classify_agrees_with_the_committed_hop_guard() {
    let mut literals: Vec<String> = vec![
        // Every address named in the refusals above, plus the boundaries around them.
        "0.0.0.0".into(),
        "0.255.255.255".into(),
        "1.0.0.0".into(),
        "9.255.255.255".into(),
        "10.0.0.0".into(),
        "10.255.255.255".into(),
        "11.0.0.0".into(),
        "100.63.255.255".into(),
        "100.64.0.0".into(),
        "100.127.255.255".into(),
        "100.128.0.0".into(),
        "126.255.255.255".into(),
        "127.0.0.0".into(),
        "127.255.255.255".into(),
        "128.0.0.0".into(),
        "169.253.255.255".into(),
        "169.254.0.0".into(),
        "169.254.255.255".into(),
        "169.255.0.0".into(),
        "172.15.255.255".into(),
        "172.16.0.0".into(),
        "172.31.255.255".into(),
        "172.32.0.0".into(),
        "192.0.0.0".into(),
        "192.0.1.0".into(),
        "192.0.2.255".into(),
        "192.0.3.0".into(),
        "192.168.0.0".into(),
        "192.168.255.255".into(),
        "192.169.0.0".into(),
        "198.17.255.255".into(),
        "198.18.0.0".into(),
        "198.19.255.255".into(),
        "198.20.0.0".into(),
        "198.51.100.0".into(),
        "198.51.101.0".into(),
        "203.0.113.255".into(),
        "203.0.114.0".into(),
        "223.255.255.255".into(),
        "224.0.0.0".into(),
        "239.255.255.255".into(),
        "240.0.0.0".into(),
        "255.255.255.255".into(),
        "::".into(),
        "::1".into(),
        "::2".into(),
        "::ffff:0.0.0.0".into(),
        "::ffff:8.8.8.8".into(),
        "::ffff:10.0.0.1".into(),
        "::ffff:127.0.0.1".into(),
        "::ffff:169.254.169.254".into(),
        "::ffff:192.168.0.1".into(),
        "64:ff9b::8.8.8.8".into(),
        "2001::1".into(),
        "2001:1::1".into(),
        "2001:2::1".into(),
        "2001:3::1".into(),
        "2001:db8::1".into(),
        "2001:dc0::1".into(),
        "2002::1".into(),
        "2002:7f00:1::".into(),
        "2003::1".into(),
        "3fff::1".into(),
        "fc00::".into(),
        "fdff::1".into(),
        "fe00::1".into(),
        "fe7f:ffff::1".into(),
        "fe80::1".into(),
        "febf:ffff::1".into(),
        "fec0::1".into(),
        "ff00::1".into(),
        "2001:4860:4860::8888".into(),
        "2606:2800:220:1:248:1893:25c8:1946".into(),
    ]
    .into_iter()
    .collect();
    literals.push(PUBLIC_V4.to_string());
    literals.push(PUBLIC_V6.to_string());
    literals.dedup();

    let mut public = 0usize;
    for literal in &literals {
        let ip: IpAddr = literal
            .parse()
            .unwrap_or_else(|e| panic!("{literal} must parse as an address: {e}"));
        let class = net_policy::classify(ip);
        assert_eq!(
            class.is_public(),
            hop_guard::address_is_public(ip),
            "{literal}: the adapter's class layer must agree with the committed guard"
        );
        if class.is_public() {
            public += 1;
        }
    }
    assert!(
        public >= 8,
        "the table must keep its permitted cases: only {public} of {} were public",
        literals.len()
    );
    assert!(
        literals.len() >= 60,
        "the table must keep its refused cases: only {} addresses",
        literals.len()
    );
}

/// A scheme change is an origin change, so a credential does not survive a downgrade
/// even for the same host.
#[test]
fn a_scheme_downgrade_withholds_credentials() {
    let https = Origin::of("https://example.com/x").expect("origin");
    let http = Origin::of("http://example.com/x").expect("origin");
    assert_eq!(https.host, http.host);
    assert_ne!(https.scheme, http.scheme);
    assert_eq!(
        net_policy::credential_scope(Some(&https), &http),
        CredentialScope::Withheld {
            from: https.clone(),
            to: http.clone(),
        }
    );

    let refused = net_policy::authorize_from(
        "http://93.184.216.34/x",
        Some(&https),
        DestinationPolicy::default(),
    )
    .expect_err("a https credential must not be sent over http");
    assert!(refused.contains("refused"), "got {refused:?}");
}
