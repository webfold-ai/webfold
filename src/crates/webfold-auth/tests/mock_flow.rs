//! The device grant against a scripted loopback authorization server: slow_down, access_denied, expired_token, an
//! unknown device_code, refresh, revocation and storage permissions. SYNTHETIC servers and tokens only.

use std::io::{Read, Write};
use std::net::TcpListener;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use webfold_auth::device::{self, Config, Error};
use webfold_auth::store::Store;

type Handler = dyn Fn(&str, &str) -> (u16, String) + Send + Sync;

struct Mock {
    base: String,
    log: Arc<Mutex<Vec<(String, String)>>>,
}

fn mock(handler: impl Fn(&str, &str) -> (u16, String) + Send + Sync + 'static) -> Mock {
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://{}", l.local_addr().unwrap());
    let log = Arc::new(Mutex::new(Vec::new()));
    let (log2, h): (_, Arc<Handler>) = (log.clone(), Arc::new(handler));
    std::thread::spawn(move || {
        for s in l.incoming() {
            let Ok(mut s) = s else { continue };
            let mut buf = vec![0u8; 16384];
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
            let body = t.split("\r\n\r\n").nth(1).unwrap_or("").to_string();
            log2.lock().unwrap().push((path.clone(), body.clone()));
            let (code, out) = h(&path, &body);
            let _ = write!(s, "HTTP/1.1 {code} X\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{out}", out.len());
        }
    });
    Mock { base, log }
}

fn cfg(m: &Mock) -> Config {
    Config {
        issuer: m.base.clone(),
        client_id: "webfold-cli".into(),
        scope: "openid offline_access webfold:device".into(),
        audience: "webfold-api".into(),
    }
}
fn err(code: &str) -> (u16, String) {
    (
        400,
        format!(r#"{{"error":"{code}","error_description":"x"}}"#),
    )
}
fn ok_tokens(refresh: &str, exp: u64) -> (u16, String) {
    (
        200,
        format!(
            r#"{{"access_token":"at-{refresh}","refresh_token":"{refresh}","expires_in":{exp},"scope":"openid","token_type":"bearer"}}"#
        ),
    )
}
fn dc(expires: u64) -> device::DeviceCode {
    device::DeviceCode {
        device_code: "dc1".into(),
        user_code: "ABCD2345".into(),
        verification_uri: "x".into(),
        verification_uri_complete: None,
        expires_in: expires,
        interval: 5,
    }
}
fn tmp(name: &str) -> Store {
    let d = std::path::PathBuf::from(env!("CARGO_TARGET_TMPDIR"))
        .join(format!("{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    Store::at(d)
}

#[test]
fn pending_then_slow_down_then_approved_waits_longer_each_time() {
    let n = Arc::new(Mutex::new(0));
    let n2 = n.clone();
    let m = mock(move |p, _| {
        assert_eq!(p, "/oauth2/token");
        let mut k = n2.lock().unwrap();
        *k += 1;
        match *k {
            1 => err("authorization_pending"),
            2 => err("slow_down"),
            3 => err("authorization_pending"),
            _ => ok_tokens("r1", 3600),
        }
    });
    let mut slept = vec![];
    let t = device::poll_token(
        &cfg(&m),
        &dc(600),
        &mut |d| slept.push(d.as_secs()),
        &|| 1000,
    )
    .unwrap();
    assert_eq!(t.access_token, "at-r1");
    assert_eq!(
        slept,
        vec![5, 5, 10, 10],
        "interval grows by 5 s after slow_down and stays there"
    );
}

#[test]
fn access_denied_is_reported_as_denied() {
    let m = mock(|_, _| err("access_denied"));
    let e = device::poll_token(&cfg(&m), &dc(600), &mut |_| {}, &|| 1).unwrap_err();
    assert!(matches!(e, Error::AccessDenied), "{e}");
}

#[test]
fn expired_token_from_the_server_and_the_local_deadline_both_end_the_wait() {
    let m = mock(|_, _| err("expired_token"));
    assert!(matches!(
        device::poll_token(&cfg(&m), &dc(600), &mut |_| {}, &|| 1).unwrap_err(),
        Error::Expired
    ));
    // Local deadline: the clock jumps past expires_in before the first poll; the server is never asked.
    let ticks = Mutex::new(0u64);
    let m2 = mock(|_, _| panic!("must not be called"));
    let clock = || {
        let mut t = ticks.lock().unwrap();
        *t += 1000;
        *t
    };
    assert!(matches!(
        device::poll_token(&cfg(&m2), &dc(10), &mut |_| {}, &clock).unwrap_err(),
        Error::Expired
    ));
    assert!(m2.log.lock().unwrap().is_empty());
}

#[test]
fn unknown_device_code_is_an_oauth_error_not_a_hang() {
    let m = mock(|_, _| err("invalid_grant"));
    match device::poll_token(&cfg(&m), &dc(600), &mut |_| {}, &|| 1).unwrap_err() {
        Error::OAuth { code, .. } => assert_eq!(code, "invalid_grant"),
        e => panic!("{e}"),
    }
}

#[test]
fn request_sends_client_and_scope_and_no_secret() {
    let m = mock(|p, _| {
        assert_eq!(p, "/oauth2/device/auth");
        (200, r#"{"device_code":"d","user_code":"U","verification_uri":"https://a/v","expires_in":600,"interval":5}"#.into())
    });
    let d = device::request_device_code(&cfg(&m)).unwrap();
    assert_eq!(d.user_code, "U");
    let log = m.log.lock().unwrap();
    assert!(
        log[0].1.contains("client_id=webfold-cli") && log[0].1.contains("scope=openid"),
        "{}",
        log[0].1
    );
    assert!(!log[0].1.contains("client_secret"));
}

#[test]
fn bearer_returns_a_fresh_token_without_a_request_and_refreshes_an_expiring_one() {
    let m = mock(|_, body| {
        assert!(
            body.contains("grant_type=refresh_token") && body.contains("refresh_token=r-old"),
            "{body}"
        );
        ok_tokens("r-new", 3600)
    });
    let c = cfg(&m);
    let st = tmp("refresh");
    let t = |exp: u64| device::Tokens {
        access_token: "at-old".into(),
        refresh_token: Some("r-old".into()),
        id_token: None,
        expires_at: exp,
        scope: "openid".into(),
    };
    st.save(&c.issuer, &c.client_id, &t(10_000)).unwrap();
    assert_eq!(device::bearer_with(&c, &st, 1_000).unwrap(), "at-old");
    assert!(
        m.log.lock().unwrap().is_empty(),
        "a fresh token needs no network"
    );
    assert_eq!(device::bearer_with(&c, &st, 9_990).unwrap(), "at-r-new");
    let stored = st.load(&c.issuer, &c.client_id).unwrap().unwrap();
    assert_eq!(
        stored.refresh_token.as_deref(),
        Some("r-new"),
        "the rotated refresh token is stored"
    );
}

#[test]
fn a_revoked_grant_means_not_signed_in_and_the_file_is_removed() {
    let m = mock(|_, _| err("invalid_grant"));
    let c = cfg(&m);
    let st = tmp("revoked");
    st.save(
        &c.issuer,
        &c.client_id,
        &device::Tokens {
            access_token: "a".into(),
            refresh_token: Some("r".into()),
            id_token: None,
            expires_at: 1,
            scope: String::new(),
        },
    )
    .unwrap();
    assert!(matches!(
        device::bearer_with(&c, &st, 100).unwrap_err(),
        Error::NotSignedIn(_)
    ));
    assert!(!st.path().exists());
    assert!(matches!(
        device::bearer_with(&c, &st, 100).unwrap_err(),
        Error::NotSignedIn(_)
    ));
}

#[test]
fn logout_revokes_the_refresh_token_and_deletes_the_file() {
    let m = mock(|p, body| {
        assert_eq!(p, "/oauth2/revoke");
        assert!(body.contains("token=r-secret") && body.contains("client_id=webfold-cli"));
        (200, "{}".into())
    });
    let c = cfg(&m);
    let st = tmp("logout");
    st.save(
        &c.issuer,
        &c.client_id,
        &device::Tokens {
            access_token: "a".into(),
            refresh_token: Some("r-secret".into()),
            id_token: None,
            expires_at: 1,
            scope: String::new(),
        },
    )
    .unwrap();
    assert!(device::logout_with(&c, &st).unwrap());
    assert!(!st.path().exists());
    assert_eq!(m.log.lock().unwrap().len(), 1);
    assert!(
        !device::logout_with(&c, &st).unwrap(),
        "logging out twice is harmless"
    );
}

#[cfg(unix)]
#[test]
fn the_token_file_is_private_and_debug_never_shows_a_token() {
    use std::os::unix::fs::PermissionsExt;
    let st = tmp("perms");
    let t = device::Tokens {
        access_token: "SECRET-AT".into(),
        refresh_token: Some("SECRET-RT".into()),
        id_token: None,
        expires_at: 1,
        scope: String::new(),
    };
    st.save("https://i", "c", &t).unwrap();
    assert_eq!(
        std::fs::metadata(st.path()).unwrap().permissions().mode() & 0o777,
        0o600
    );
    assert_eq!(
        std::fs::metadata(st.path().parent().unwrap())
            .unwrap()
            .permissions()
            .mode()
            & 0o777,
        0o700
    );
    let dbg = format!("{t:?}");
    assert!(!dbg.contains("SECRET"), "{dbg}");
    let s = device::status_with(
        &Config {
            issuer: "https://i".into(),
            client_id: "c".into(),
            scope: String::new(),
            audience: String::new(),
        },
        &st,
        0,
    );
    assert!(s.signed_in && s.has_refresh_token);
    assert!(!serde_json::to_string(&s).unwrap().contains("SECRET"));
    // A file written for another issuer is not offered to this one.
    assert!(st.load("https://other", "c").unwrap().is_none());
}

#[test]
fn plain_http_is_refused_except_to_loopback() {
    let bad = Config {
        issuer: "http://auth.example.com".into(),
        client_id: "c".into(),
        scope: String::new(),
        audience: String::new(),
    };
    assert!(bad.validate().is_err());
    assert!(Config {
        issuer: "https://auth.example.com".into(),
        ..bad.clone()
    }
    .validate()
    .is_ok());
    assert!(Config {
        issuer: "http://127.0.0.1:1".into(),
        ..bad
    }
    .validate()
    .is_ok());
    let _ = Duration::from_secs(0);
}

#[test]
fn an_auth_json_written_before_backends_existed_still_loads_and_the_file_backend_is_labelled_last_resort(
) {
    let st = tmp("legacy");
    std::fs::create_dir_all(st.path().parent().unwrap()).unwrap();
    std::fs::write(st.path(), br#"{"issuer":"https://i","client_id":"c","tokens":{"access_token":"a","refresh_token":"r","expires_at":5,"scope":"openid"}}"#).unwrap();
    let t = st
        .load("https://i", "c")
        .unwrap()
        .expect("the old layout loads as the file backend");
    assert_eq!(t.expires_at, 5);
    assert_eq!(st.backend(), Some(webfold_auth::store::Backend::File));
    let s = device::status_with(
        &Config {
            issuer: "https://i".into(),
            client_id: "c".into(),
            scope: String::new(),
            audience: String::new(),
        },
        &st,
        0,
    );
    assert!(s.storage.unwrap().contains("last resort"));
}

#[test]
fn forcing_an_unavailable_backend_fails_instead_of_silently_downgrading() {
    // Built without the kleis feature here, so forcing it must error, never fall back to a plaintext file.
    #[cfg(not(feature = "kleis"))]
    {
        std::env::set_var("WEBFOLD_AUTH_STORE", "kleis");
        std::env::set_var(
            "WEBFOLD_CONFIG_DIR",
            std::path::Path::new(env!("CARGO_TARGET_TMPDIR"))
                .join(format!("forced-{}", std::process::id())),
        );
        let st = Store::default_location().unwrap();
        let t = device::Tokens {
            access_token: "a".into(),
            refresh_token: None,
            id_token: None,
            expires_at: 1,
            scope: String::new(),
        };
        assert!(st.save("https://i", "c", &t).is_err());
        assert!(!st.path().exists(), "nothing was written");
        std::env::remove_var("WEBFOLD_AUTH_STORE");
        std::env::remove_var("WEBFOLD_CONFIG_DIR");
    }
}
