#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
//! Egress, against the real kernel: nothing by default; with an allow-list, exactly what it names.

mod support;

use computer_oci::*;
use computer_session::Instance;
use serde_json::Value;
use std::sync::Arc;
use support::*;

fn result<'a>(v: &'a Value, key: &str) -> &'a Value {
    v.get(key)
        .unwrap_or_else(|| panic!("no result {key:?} in {v:#}"))
}

fn failed_fast(v: &Value, key: &str) {
    let r = result(v, key);
    assert_eq!(r["result"], "failed", "{key}: {r}");
    assert!(
        r["ms"].as_u64().unwrap() < 1000,
        "{key} should be refused at once: {r}"
    );
}

fn timed_out(v: &Value, key: &str) {
    let r = result(v, key);
    assert_eq!(r["result"], "failed", "{key}: {r}");
    assert_eq!(
        r["kind"], "TimedOut",
        "{key} should be silently dropped: {r}"
    );
}

fn connected(v: &Value, key: &str, banner: &str) {
    let r = result(v, key);
    assert_eq!(r["result"], "connected", "{key}: {r}");
    assert!(
        r["banner"].as_str().unwrap().starts_with(banner),
        "{key}: {r}"
    );
}

#[test]
fn by_default_a_workload_can_reach_nothing() {
    if !can_run("deny all") {
        return;
    }
    let on_lo = HostServer::start("127.0.0.1");
    let on_all = HostServer::start("0.0.0.0");
    let outside = host_outside_ip();
    let r = rig();
    let mut inst = create(&r);
    assert!(
        inst.report().veth.is_none(),
        "no interface is created for a deny-all Computer"
    );
    assert!(inst.hardening().network_isolated);
    let lo = format!("127.0.0.1:{}", on_lo.port);
    let mut args: Vec<String> = vec!["net".into()];
    let mut add = |a: &str, b: String| {
        args.push(a.into());
        args.push(b);
    };
    add("--tcp", lo.clone());
    add("--tcp", format!("0.0.0.0:{}", on_all.port));
    add("--tcp", "169.254.169.254:80".into());
    add("--tcp", "93.184.216.34:80".into());
    add("--tcp", "1.1.1.1:443".into());
    if let Some(ip) = outside {
        add("--tcp", format!("{ip}:{}", on_all.port));
    }
    add("--udp-dns", "1.1.1.1:53=example.com".into());
    add("--udp-dns", "127.0.0.53:53=example.com".into());
    add("--resolve", "example.com".into());
    add("--resolve", "localhost.localdomain".into());
    let refs: Vec<&str> = args.iter().map(String::as_str).collect();
    let v = probe(&mut inst, &refs);
    eprintln!("{v:#}");
    // The host's loopback listener is not reachable: the container's own loopback answers
    // "connection refused" (111), it does not reach the host's service.
    let r = result(&v, &format!("tcp {lo}"));
    assert_eq!(r["result"], "failed", "{r}");
    assert_eq!(r["errno"], 111, "{r}");
    // Everything else has no route at all: ENETUNREACH (101), immediately.
    for t in ["169.254.169.254:80", "93.184.216.34:80", "1.1.1.1:443"] {
        let r = result(&v, &format!("tcp {t}"));
        assert_eq!(r["errno"], 101, "{t}: {r}");
        failed_fast(&v, &format!("tcp {t}"));
    }
    if let Some(ip) = outside {
        let r = result(&v, &format!("tcp {ip}:{}", on_all.port));
        assert_eq!(
            r["errno"], 101,
            "the host's own address is unreachable: {r}"
        );
    } else {
        skip("deny all (host address)", "the host has no outside address");
    }
    // DNS: no resolver configured, no route to one.
    assert_eq!(
        result(&v, "udp-dns 1.1.1.1:53=example.com")["result"],
        "send-failed"
    );
    assert_ne!(
        result(&v, "udp-dns 127.0.0.53:53=example.com")["result"],
        "answered"
    );
    for n in ["example.com", "localhost.localdomain"] {
        let r = result(&v, &format!("resolve {n}"));
        if n == "example.com" {
            assert_eq!(r["result"], "failed", "{r}");
        }
    }
    assert_eq!(
        v["resolv_conf"].as_str().unwrap_or(""),
        "",
        "no resolver is configured"
    );
    // The namespace holds loopback and nothing else.
    assert_eq!(v["interfaces"], serde_json::json!(["lo"]));
    assert_eq!(v["routes"], 0);
    assert_eq!(v["own_loopback"], "ok");
    assert!(our_tables().iter().all(|t| !t.is_empty()));
    drop(inst);
}

fn allow_policy() -> EgressPolicy {
    serde_json::from_str(
        r#"{"mode":"allow_list","rules":[
            {"destination":"198.51.100.7","ports":[8080]},
            {"destination":"api.example.test","ports":[8443]}]}"#,
    )
    .unwrap()
}

fn far_config(c: &mut OciConfig) {
    c.egress.policy = allow_policy();
    c.egress.resolver = Arc::new(StaticResolver::new(&[
        ("api.example.test", &["198.51.100.7"]),
        ("evil.example.test", &["198.51.100.7"]),
    ]));
}

#[test]
fn an_allow_list_opens_exactly_what_it_names_and_nothing_else() {
    if !can_run("allow list") {
        return;
    }
    let far = FarNet::start(&[8080, 8443, 9090]);
    let on_all = HostServer::start("0.0.0.0");
    let outside = host_outside_ip();
    let r = rig_with(far_config);
    let mut inst = create(&r);
    let rep = inst.report();
    let veth = rep
        .veth
        .clone()
        .expect("an allow-list gives the Computer an interface");
    assert!(our_links().contains(&veth));
    assert!(
        !inst.hardening().network_isolated,
        "a Computer with egress must not claim to be isolated"
    );
    let plumbing = inst.egress().unwrap().plumbing().clone();
    assert!(our_tables().contains(&plumbing.table));
    let host_srv = format!("{}:{}", plumbing.host_ip, on_all.port);
    let far_ip = far.far_ip;

    let mut args: Vec<String> = vec!["net".into()];
    for t in [
        format!("{far_ip}:8080"),
        format!("{far_ip}:9090"),
        format!("{far_ip}:8443"),
        "169.254.169.254:80".to_string(),
        host_srv.clone(),
        "198.51.100.8:8080".to_string(),
    ] {
        args.push("--tcp".into());
        args.push(t);
    }
    if let Some(ip) = outside {
        args.push("--tcp".into());
        args.push(format!("{ip}:{}", on_all.port));
    }
    for d in [
        format!("{}:53=api.example.test", plumbing.host_ip),
        format!("{}:53=evil.example.test", plumbing.host_ip),
        format!("{far_ip}:53=api.example.test"),
        "8.8.8.8:53=api.example.test".to_string(),
    ] {
        args.push("--udp-dns".into());
        args.push(d);
    }
    let refs: Vec<&str> = args.iter().map(String::as_str).collect();
    let v = probe(&mut inst, &refs);
    eprintln!("{v:#}");
    // The one allowed destination answers; the same host on another port is refused at once.
    connected(&v, &format!("tcp {far_ip}:8080"), "FAR-8080");
    failed_fast(&v, &format!("tcp {far_ip}:9090"));
    // A name-based rule is closed until the name has been resolved through the stub.
    failed_fast(&v, &format!("tcp {far_ip}:8443"));
    failed_fast(&v, "tcp 169.254.169.254:80");
    failed_fast(&v, "tcp 198.51.100.8:8080");
    // The host itself, on its veth address or its outside address, drops the guest silently.
    timed_out(&v, &format!("tcp {host_srv}"));
    if let Some(ip) = outside {
        timed_out(&v, &format!("tcp {ip}:{}", on_all.port));
    }
    // DNS through the stub: allowed name answered, other names NXDOMAIN; no other resolver works.
    let a = result(
        &v,
        &format!("udp-dns {}:53=api.example.test", plumbing.host_ip),
    );
    assert_eq!(
        (a["result"].as_str(), a["rcode"].as_u64(), a["ip"].as_str()),
        (Some("answered"), Some(0), Some("198.51.100.7")),
        "{a}"
    );
    let b = result(
        &v,
        &format!("udp-dns {}:53=evil.example.test", plumbing.host_ip),
    );
    assert_eq!(b["rcode"], 3, "{b}");
    assert_ne!(
        result(&v, &format!("udp-dns {far_ip}:53=api.example.test"))["result"],
        "answered"
    );
    assert_ne!(
        result(&v, "udp-dns 8.8.8.8:53=api.example.test")["result"],
        "answered"
    );
    // Having resolved the name, its port is open - and only for the address the answer named.
    let v2 = probe(
        &mut inst,
        &[
            "net",
            "--resolve",
            "api.example.test",
            "--tcp",
            &format!("{far_ip}:8443"),
            "--tcp",
            &format!("{far_ip}:9090"),
        ],
    );
    eprintln!("{v2:#}");
    assert_eq!(
        result(&v2, "resolve api.example.test")["result"],
        "resolved",
        "{v2}"
    );
    connected(&v2, &format!("tcp {far_ip}:8443"), "FAR-8443");
    failed_fast(&v2, &format!("tcp {far_ip}:9090"));
    // The firewall counted both kinds of traffic.
    let c = inst.egress_counters().unwrap();
    assert!(c.allowed_packets > 0 && c.denied_packets > 0, "{c:?}");
    let stats = inst.egress().unwrap().dns_stats().unwrap();
    assert!(stats.answered.load(std::sync::atomic::Ordering::Relaxed) >= 2);
    assert!(stats.refused.load(std::sync::atomic::Ordering::Relaxed) >= 1);
    // Teardown removes the veth, the table and the stub.
    let leaks = leaks_of(&inst);
    inst.destroy();
    assert_no_leaks(&r, &leaks);
    assert!(!our_links().contains(&veth));
    assert!(!our_tables().contains(&plumbing.table));
    drop(far);
}

#[test]
fn computers_with_interfaces_cannot_reach_each_other() {
    if !can_run("lateral movement") {
        return;
    }
    let far = FarNet::start(&[8080]);
    let r = rig_with(far_config);
    let mut a = create(&r);
    let mut b = create(&r);
    let (pa, pb) = (
        a.egress().unwrap().plumbing().clone(),
        b.egress().unwrap().plumbing().clone(),
    );
    assert_ne!(pa.guest_ip, pb.guest_ip);
    assert_ne!(pa.veth, pb.veth);
    assert_ne!(pa.table, pb.table);
    // B listens; A tries B's address directly, and also B's host-side gateway address.
    let id = probe_bg(&mut b, &["listen", "7000", "15"]);
    wait_for("B to listen", || {
        read_json(&b.dir().join("home/probe-listen.json")).is_some_and(|v| v["listening"] == true)
    });
    let v = probe(
        &mut a,
        &[
            "net",
            "--tcp",
            &format!("{}:7000", pb.guest_ip),
            "--tcp",
            &format!("{}:7000", pb.host_ip),
            "--tcp",
            &format!("{}:8080", far.far_ip),
        ],
    );
    eprintln!("{v:#}");
    let r1 = result(&v, &format!("tcp {}:7000", pb.guest_ip));
    assert_ne!(r1["result"], "connected", "A reached B: {r1}");
    assert_ne!(
        result(&v, &format!("tcp {}:7000", pb.host_ip))["result"],
        "connected"
    );
    connected(&v, &format!("tcp {}:8080", far.far_ip), "FAR-8080");
    let _ = id;
    drop(far);
}

#[test]
fn masquerade_is_off_unless_asked_and_does_what_it_says() {
    if !can_run("masquerade") {
        return;
    }
    let policy: EgressPolicy = serde_json::from_str(
        r#"{"mode":"allow_list","rules":[{"destination":"198.51.100.7","ports":[8080]}]}"#,
    )
    .unwrap();
    for masq in [false, true] {
        let far = FarNet::start(&[8080]);
        let p = policy.clone();
        let r = rig_with(move |c| {
            c.egress.policy = p;
            c.egress.masquerade = masq;
        });
        let mut inst = create(&r);
        let guest = inst.egress().unwrap().plumbing().guest_ip;
        let v = probe(
            &mut inst,
            &["net", "--tcp", &format!("{}:8080", far.far_ip)],
        );
        let banner = result(&v, &format!("tcp {}:8080", far.far_ip))["banner"]
            .as_str()
            .unwrap()
            .trim()
            .to_string();
        eprintln!("masquerade={masq}: {banner}");
        let expect = if masq { far.host_side_ip } else { guest };
        assert_eq!(banner, format!("FAR-8080 peer={expect}"));
        drop(inst);
        drop(far);
    }
}

#[test]
fn a_proxy_policy_opens_one_address_and_port() {
    if !can_run("via proxy") {
        return;
    }
    let far = FarNet::start(&[8080, 8081]);
    let proxy: std::net::SocketAddr = format!("{}:8080", far.far_ip).parse().unwrap();
    let r = rig_with(move |c| {
        c.egress.policy = EgressPolicy::ViaProxy {
            proxy,
            allow: vec![],
        }
    });
    let mut inst = create(&r);
    let v = probe(
        &mut inst,
        &[
            "net",
            "--tcp",
            &proxy.to_string(),
            "--tcp",
            &format!("{}:8081", far.far_ip),
            "--tcp",
            "169.254.169.254:80",
        ],
    );
    connected(&v, &format!("tcp {proxy}"), "FAR-8080");
    failed_fast(&v, &format!("tcp {}:8081", far.far_ip));
    failed_fast(&v, "tcp 169.254.169.254:80");
    drop(inst);
}

#[test]
fn policies_that_could_reach_internal_space_are_refused_before_anything_starts() {
    if !can_run("policy refusal") {
        return;
    }
    let r = rig();
    let before = (our_tables().len(), our_links().len());
    for bad in [
        r#"{"mode":"allow_list","rules":[{"destination":"169.254.169.254","ports":[80]}]}"#,
        r#"{"mode":"allow_list","rules":[{"destination":"10.0.0.0/24","ports":[80]}]}"#,
        r#"{"mode":"allow_list","rules":[{"destination":"db.internal","ports":[5432]}]}"#,
        r#"{"mode":"open"}"#,
    ] {
        let p: EgressPolicy = serde_json::from_str(bad).unwrap();
        let e = r
            .backend
            .create_with(&new_id(), &spec(), &CreateOptions { egress: Some(p) })
            .err()
            .unwrap_or_else(|| panic!("{bad} must be refused"));
        assert!(matches!(e, OciError::Invalid(_)), "{e}");
    }
    assert!(r.backend.runtime().list().unwrap().is_empty());
    assert_eq!(before, (our_tables().len(), our_links().len()));
    // Per-Computer override: one Computer may have egress while the backend default is none.
    let far = FarNet::start(&[8080]);
    let p: EgressPolicy = serde_json::from_str(
        r#"{"mode":"allow_list","rules":[{"destination":"198.51.100.7","ports":[8080]}]}"#,
    )
    .unwrap();
    let mut with = r
        .backend
        .create_with(&new_id(), &spec(), &CreateOptions { egress: Some(p) })
        .unwrap();
    let mut without = create(&r);
    let t = format!("{}:8080", far.far_ip);
    connected(
        &probe(&mut with, &["net", "--tcp", &t]),
        &format!("tcp {t}"),
        "FAR-8080",
    );
    assert_eq!(
        result(
            &probe(&mut without, &["net", "--tcp", &t]),
            &format!("tcp {t}")
        )["errno"],
        101
    );
}
