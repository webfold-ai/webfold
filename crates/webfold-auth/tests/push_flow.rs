//! Opt-in pushes: dry-run planning, sync-off refusal, registration once, chunking, and that the hostname never leaves the
//! machine. A scripted loopback "platform"; SYNTHETIC tokens and data only.

use std::io::{Read, Write};
use std::net::TcpListener;
use std::sync::{Arc, Mutex};
use webfold_auth::device::{Config, Tokens};
use webfold_auth::push::{self, Plan, Platform};
use webfold_auth::store::Store;

type Log = Arc<Mutex<Vec<(String, String, String)>>>;

fn mock() -> (String, Log) {
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://{}", l.local_addr().unwrap());
    let log: Log = Arc::new(Mutex::new(Vec::new()));
    let log2 = log.clone();
    std::thread::spawn(move || {
        for s in l.incoming() {
            let Ok(mut s) = s else { continue };
            let mut buf = vec![0u8; 1 << 20];
            let mut n = 0;
            loop {
                let k = s.read(&mut buf[n..]).unwrap_or(0);
                if k == 0 {
                    break;
                }
                n += k;
                let t = String::from_utf8_lossy(&buf[..n]).to_string();
                if let Some(i) = t.find("\r\n\r\n") {
                    let cl = t
                        .lines()
                        .find_map(|l| {
                            l.to_ascii_lowercase()
                                .strip_prefix("content-length:")
                                .map(|v| v.trim().parse::<usize>().unwrap_or(0))
                        })
                        .unwrap_or(0);
                    if n >= i + 4 + cl {
                        break;
                    }
                }
            }
            let t = String::from_utf8_lossy(&buf[..n]).to_string();
            let path = t.split_whitespace().nth(1).unwrap_or("").to_string();
            let auth = t
                .lines()
                .find(|l| l.to_ascii_lowercase().starts_with("authorization:"))
                .unwrap_or("")
                .to_string();
            let body = t.split("\r\n\r\n").nth(1).unwrap_or("").to_string();
            let out = if path == "/v1/devices" {
                r#"{"device":{"id":"dev_7"}}"#.to_string()
            } else {
                let v: serde_json::Value = serde_json::from_str(&body).unwrap_or_default();
                let n = v["entries"]
                    .as_array()
                    .or(v["sessions"].as_array())
                    .map(|a| a.len())
                    .unwrap_or(0);
                format!(r#"{{"accepted":{n}}}"#)
            };
            log2.lock().unwrap().push((path, auth, body));
            let _ = write!(s, "HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{out}", out.len());
        }
    });
    (base, log)
}

fn setup(name: &str, sync: bool) -> (Config, Store, String, Log) {
    let (base, log) = mock();
    let d = std::path::PathBuf::from(
        std::env::var("WF_DT_TMP").unwrap_or_else(|_| env!("CARGO_TARGET_TMPDIR").to_string()),
    )
    .join(format!("push-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    let st = Store::at(d);
    let cfg = Config {
        issuer: "http://127.0.0.1:1".into(),
        client_id: "webfold-cli".into(),
        scope: String::new(),
        audience: String::new(),
    };
    st.save(
        &cfg.issuer,
        &cfg.client_id,
        &Tokens {
            access_token: "SYNTH-ACCESS".into(),
            refresh_token: None,
            id_token: None,
            expires_at: u64::MAX / 2,
            scope: String::new(),
        },
    )
    .unwrap();
    push::save(
        &st,
        &Platform {
            sync,
            api: base.clone(),
            device_id: None,
        },
    )
    .unwrap();
    (cfg, st, base, log)
}

fn usage_rows(n: usize) -> String {
    let rows: Vec<String> = (0..n)
        .map(|i| {
            format!(
                r#"{{"day":"2026-11-{:02}","agent":"claude","model":"m{i}","requests":1}}"#,
                1 + i % 28
            )
        })
        .collect();
    format!(r#"{{"entries":[{}]}}"#, rows.join(","))
}

#[test]
fn sync_is_off_by_default_and_a_dry_run_sends_nothing() {
    assert!(!Platform::default().sync);
    let (cfg, st, _b, log) = setup("off", false);
    let plan = push::plan_usage(usage_rows(3).as_bytes(), None).unwrap();
    assert_eq!(plan.items(), 3);
    let e = push::send(&cfg, &st, &plan, "0.2.0", 1).unwrap_err();
    assert!(e.to_string().contains("sync is off"), "{e}");
    assert!(
        log.lock().unwrap().is_empty(),
        "nothing is sent while sync is off"
    );
}

#[test]
fn unknown_fields_are_an_error_not_silently_dropped() {
    assert!(push::plan_usage(
        br#"{"entries":[{"day":"2026-11-01","agent":"a","model":"m","prompt":"secret"}]}"#,
        None
    )
    .is_err());
    assert!(push::plan_sessions(br#"{"sessions":[{"id":"s","agent":"a","started_at":"2026-11-01T00:00:00Z","transcript":"x"}]}"#, None).is_err());
    assert!(push::plan_usage(br#"{"entries":[],"extra":1}"#, None).is_err());
}

#[test]
fn since_filters_and_large_pushes_are_chunked_to_what_the_server_accepts() {
    let p = push::plan_usage(usage_rows(1001).as_bytes(), None).unwrap();
    assert_eq!(p.bodies().len(), 2);
    let none = push::plan_usage(usage_rows(5).as_bytes(), Some("2027-01-01")).unwrap();
    assert_eq!(none.items(), 0);
    let s = push::plan_sessions(br#"{"sessions":[{"id":"old","agent":"a","started_at":"2026-01-01T00:00:00Z"},{"id":"new","agent":"a","started_at":"2026-11-20T00:00:00Z","title":"t"}]}"#, Some("2026-11-01")).unwrap();
    assert_eq!(s.items(), 1);
    assert_eq!(
        s.content_items(),
        1,
        "a title is content and is flagged in the dry run"
    );
    assert!(matches!(s, Plan::Sessions(_)));
}

#[test]
fn send_registers_once_hashes_the_hostname_and_pushes_each_chunk() {
    let (cfg, st, _b, log) = setup("send", true);
    let plan = push::plan_usage(usage_rows(1001).as_bytes(), None).unwrap();
    let n = push::send(&cfg, &st, &plan, "0.2.0", 1).unwrap();
    assert_eq!(n, 1001);
    {
        let l = log.lock().unwrap();
        assert_eq!(l.iter().filter(|(p, _, _)| p == "/v1/devices").count(), 1);
        assert_eq!(
            l.iter()
                .filter(|(p, _, _)| p == "/v1/devices/dev_7/usage")
                .count(),
            2,
            "two chunks, two requests"
        );
        let reg = l.iter().find(|(p, _, _)| p == "/v1/devices").unwrap();
        let body: serde_json::Value = serde_json::from_str(&reg.2).unwrap();
        let hash = body["hostname_hash"].as_str().unwrap();
        assert_eq!(hash.len(), 64);
        let host = std::fs::read_to_string("/etc/hostname").unwrap_or_default();
        if !host.trim().is_empty() {
            assert!(
                !reg.2.contains(host.trim()) || host.trim().len() < 4,
                "the hostname itself is never sent"
            );
            assert_eq!(hash, push::sha256_hex(host.trim()));
        }
        assert!(l
            .iter()
            .all(|(_, a, _)| a.to_ascii_lowercase().contains("bearer synth-access")));
    }
    // a second push reuses the stored device id: no second registration
    push::send(
        &cfg,
        &st,
        &push::plan_usage(usage_rows(1).as_bytes(), None).unwrap(),
        "0.2.0",
        1,
    )
    .unwrap();
    assert_eq!(
        log.lock()
            .unwrap()
            .iter()
            .filter(|(p, _, _)| p == "/v1/devices")
            .count(),
        1
    );
    assert_eq!(push::load(&st).device_id.as_deref(), Some("dev_7"));
}

#[test]
fn sha256_matches_the_known_vector() {
    assert_eq!(
        push::sha256_hex("abc"),
        "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
    );
}
