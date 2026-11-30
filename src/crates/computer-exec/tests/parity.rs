#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
//! The SSRF tables of this tier and the container tier must agree. This test compares them address
//! by address and name by name, through the container tier's own public validation.

use computer_exec::wasm::egress::{is_forbidden_v4, HostRule};
use computer_oci::{AllowRule, Destination, EgressPolicy as OciPolicy, Protocol};
use std::net::Ipv4Addr;

fn oci_refuses_address(a: Ipv4Addr) -> bool {
    let dest = Destination::try_from(format!("{a}/32")).unwrap();
    let p = OciPolicy::AllowList {
        rules: vec![AllowRule {
            destination: dest,
            ports: vec![443],
            protocol: Protocol::Tcp,
        }],
    };
    p.validate().is_err()
}

#[test]
fn ipv4_reserved_space_is_the_same_in_both_tiers() {
    let mut samples: Vec<Ipv4Addr> = Vec::new();
    for a in [
        0u8, 1, 9, 10, 11, 63, 64, 100, 126, 127, 128, 169, 170, 172, 191, 192, 198, 199, 223, 224,
        239, 240, 255,
    ] {
        for b in [0u8, 1, 15, 16, 31, 63, 64, 127, 128, 168, 254, 255] {
            samples.push(Ipv4Addr::new(a, b, 0, 1));
            samples.push(Ipv4Addr::new(a, b, 255, 254));
        }
    }
    samples.extend([
        Ipv4Addr::new(169, 254, 169, 254),
        Ipv4Addr::new(255, 255, 255, 255),
        Ipv4Addr::new(93, 184, 216, 34),
    ]);
    for a in samples {
        assert_eq!(is_forbidden_v4(a), oci_refuses_address(a), "{a}");
        assert_eq!(is_forbidden_v4(a), computer_oci::is_reserved(a), "{a}");
    }
}

#[test]
fn platform_internal_names_are_refused_by_both_tiers() {
    let names = [
        "localhost",
        "x.localhost",
        "box.local",
        "a.internal",
        "b.localdomain",
        "c.lan",
        "d.home",
        "e.corp",
        "f.intranet",
        "g.tas.twn.network",
        "example.com",
        "api.example.org",
        "tas.twn.network.example",
    ];
    for n in names {
        let ours = HostRule::new(n, &[443]).is_ok();
        // A name the container tier cannot even parse as a destination is refused by it too.
        let theirs = match Destination::try_from(n.to_string()) {
            Ok(dest) => {
                let p = OciPolicy::AllowList {
                    rules: vec![AllowRule {
                        destination: dest,
                        ports: vec![443],
                        protocol: Protocol::Tcp,
                    }],
                };
                p.validate().is_ok()
            }
            Err(_) => false,
        };
        assert_eq!(ours, theirs, "{n}");
    }
}
