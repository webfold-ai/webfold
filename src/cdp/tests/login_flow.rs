//! The whole sign-in, end to end: a local site with an identifier-first form, a password step, an authenticator-code
//! step and a cookie session, driven through `login()` on a real page target. These are the paths a person relies on
//! (logins, MFA) and until now only the field detectors were tested, never the loop that uses them.
//!
//! The site is stateful and records every request, so the tests can assert what was and was not sent where.
#![cfg(feature = "secrets")]

use super::*;
use crate::cdp::login::{login, LoginCredential, LoginOpts};
use crate::engine::Engine;
use std::collections::HashMap;
use tokio::io::{AsyncReadExt, AsyncWriteExt};

/// RFC 6238 SHA-1 key "12345678901234567890", base32.
const SEED: &str = "GEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQ";
const WRONG_SEED: &str = "JBSWY3DPEHPK3PXPJBSWY3DPEHPK3PXP";

#[derive(Default)]
struct Site {
    /// `METHOD path body` of every request, in order.
    log: Vec<String>,
    /// What the OTP step accepts: the codes the seed gives for this and the neighbouring steps.
    mode: Mode,
}

#[derive(Clone, Copy, Default, PartialEq)]
enum Mode {
    /// username -> password -> authenticator code -> session cookie.
    #[default]
    Totp,
    /// username -> password -> a text message code only a person can read.
    Sms,
    /// after the password, send the visitor to another origin's sign-in page.
    Redirect,
}

fn now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

fn totp_ok(code: &str) -> bool {
    let secret = hashtrinity_totp::totp::Secret::parse(SEED).expect("seed");
    [now().saturating_sub(30), now(), now() + 30]
        .iter()
        .any(|t| secret.code(*t) == code)
}

fn form_field(body: &str, key: &str) -> String {
    body.split('&')
        .filter_map(|p| p.split_once('='))
        .find(|(k, _)| *k == key)
        .map(|(_, v)| v.replace('+', " ").replace("%40", "@"))
        .unwrap_or_default()
}

fn page(title: &str, inner: &str) -> String {
    format!("<!doctype html><html><head><title>{title}</title></head><body><h1>{title}</h1>{inner}</body></html>")
}

fn respond(status: &str, headers: &[(&str, String)], body: String) -> Vec<u8> {
    let mut out = format!("HTTP/1.1 {status}\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n", body.len());
    for (k, v) in headers {
        out.push_str(&format!("{k}: {v}\r\n"));
    }
    out.push_str("\r\n");
    out.push_str(&body);
    out.into_bytes()
}

fn handle(
    site: &mut Site,
    method: &str,
    path: &str,
    cookie: &str,
    body: &str,
    other: &str,
) -> Vec<u8> {
    site.log.push(format!("{method} {path} {body}"));
    match (method, path) {
        ("GET", "/login") => respond(
            "200 OK",
            &[],
            page(
                "Sign in",
                r#"<form method="post" action="/login/user"><input type="email" name="email"><button type="submit">Next</button></form>"#,
            ),
        ),
        ("POST", "/login/user") if form_field(body, "email") == "ada@example.test" => respond(
            "200 OK",
            &[],
            page(
                "Welcome ada",
                r#"<form method="post" action="/login/pass"><input type="hidden" name="email" value="ada@example.test"><input type="password" name="password"><button type="submit">Sign in</button></form>"#,
            ),
        ),
        ("POST", "/login/pass") if form_field(body, "password") == "correct horse" => {
            match site.mode {
                Mode::Totp => respond(
                    "200 OK",
                    &[],
                    page(
                        "Two-step verification",
                        r#"<p>Enter the 6-digit verification code from your authenticator app</p><form method="post" action="/login/otp"><input name="code" autocomplete="one-time-code" maxlength="6"><button type="submit">Verify</button></form>"#,
                    ),
                ),
                Mode::Sms => respond(
                    "200 OK",
                    &[],
                    page(
                        "Check your phone",
                        r#"<p>We sent a text message to your phone with a verification code</p><form method="post" action="/login/otp"><input name="code" autocomplete="one-time-code" maxlength="6"><button type="submit">Verify</button></form>"#,
                    ),
                ),
                Mode::Redirect => respond(
                    "302 Found",
                    &[("Location", format!("{other}/login"))],
                    String::new(),
                ),
            }
        }
        ("POST", "/login/pass") => respond(
            "200 OK",
            &[],
            page(
                "Welcome ada",
                r#"<p>Incorrect password.</p><form method="post" action="/login/pass"><input type="password" name="password"><button type="submit">Sign in</button></form>"#,
            ),
        ),
        ("POST", "/login/otp") if totp_ok(&form_field(body, "code")) => respond(
            "302 Found",
            &[
                ("Location", "/account".to_string()),
                ("Set-Cookie", "sid=s3cret; Path=/; HttpOnly".to_string()),
            ],
            String::new(),
        ),
        ("POST", "/login/otp") => respond(
            "200 OK",
            &[],
            page(
                "Two-step verification",
                r#"<p>That code is not valid.</p><form method="post" action="/login/otp"><input name="code" autocomplete="one-time-code" maxlength="6"><button type="submit">Verify</button></form>"#,
            ),
        ),
        ("GET", "/account") if cookie.contains("sid=s3cret") => respond(
            "200 OK",
            &[],
            page("Your account", "<p>Signed in as ada.</p>"),
        ),
        ("GET", "/account") => respond(
            "302 Found",
            &[("Location", "/login".to_string())],
            String::new(),
        ),
        _ => respond("404 Not Found", &[], page("Not found", "")),
    }
}

/// Serve `site` on a loopback port. `other` is the base URL of the second origin (for the redirect mode).
async fn serve(site: Arc<std::sync::Mutex<Site>>, other: Arc<std::sync::Mutex<String>>) -> String {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .expect("bind");
    let base = format!("http://{}", listener.local_addr().expect("addr"));
    tokio::spawn(async move {
        loop {
            let Ok((mut stream, _)) = listener.accept().await else {
                break;
            };
            let site = site.clone();
            let other = other.clone();
            tokio::spawn(async move {
                let mut req = Vec::new();
                let mut buf = [0u8; 4096];
                let (head_end, content_len) = loop {
                    match stream.read(&mut buf).await {
                        Ok(0) | Err(_) => return,
                        Ok(n) => req.extend_from_slice(&buf[..n]),
                    }
                    if let Some(p) = req.windows(4).position(|w| w == b"\r\n\r\n") {
                        let head = String::from_utf8_lossy(&req[..p]).to_ascii_lowercase();
                        let cl = head
                            .lines()
                            .find_map(|l| l.strip_prefix("content-length:"))
                            .and_then(|v| v.trim().parse::<usize>().ok())
                            .unwrap_or(0);
                        break (p + 4, cl);
                    }
                };
                while req.len() < head_end + content_len {
                    match stream.read(&mut buf).await {
                        Ok(0) | Err(_) => break,
                        Ok(n) => req.extend_from_slice(&buf[..n]),
                    }
                }
                let text = String::from_utf8_lossy(&req).into_owned();
                let mut lines = text.lines();
                let first = lines.next().unwrap_or("");
                let mut parts = first.split_whitespace();
                let (method, path) = (
                    parts.next().unwrap_or("GET").to_string(),
                    parts.next().unwrap_or("/").to_string(),
                );
                let cookie = text
                    .lines()
                    .find_map(|l| {
                        l.strip_prefix("Cookie: ")
                            .or_else(|| l.strip_prefix("cookie: "))
                    })
                    .unwrap_or("")
                    .to_string();
                let body = String::from_utf8_lossy(&req[head_end.min(req.len())..]).into_owned();
                let other_base = other.lock().unwrap().clone();
                let out = handle(
                    &mut site.lock().unwrap(),
                    &method,
                    &path,
                    &cookie,
                    &body,
                    &other_base,
                );
                let _ = stream.write_all(&out).await;
                let _ = stream.shutdown().await;
            });
        }
    });
    base
}

struct Fixture {
    base: String,
    site: Arc<std::sync::Mutex<Site>>,
    other_log: Arc<std::sync::Mutex<Site>>,
    session: Session,
    _rx: mpsc::UnboundedReceiver<Value>,
}

async fn fixture(mode: Mode) -> Fixture {
    // WEBFOLD_LOOPBACK-style destination policy is process-global; the other CDP tests already rely on loopback.
    let other_site = Arc::new(std::sync::Mutex::new(Site::default()));
    let other_base = serve(
        other_site.clone(),
        Arc::new(std::sync::Mutex::new(String::new())),
    )
    .await;
    let site = Arc::new(std::sync::Mutex::new(Site {
        mode,
        ..Site::default()
    }));
    let base = serve(site.clone(), Arc::new(std::sync::Mutex::new(other_base))).await;
    let (tx, rx) = mpsc::unbounded_channel();
    let mut eng = Engine::new();
    let id = eng.new_page("about:blank");
    let mut session = Session::new(Arc::new(Mutex::new(eng)), tx);
    session.target_id = Some(id.to_string());
    Fixture {
        base,
        site,
        other_log: other_site,
        session,
        _rx: rx,
    }
}

fn cred(base: &str, totp: Option<&str>, password: &str) -> LoginCredential {
    LoginCredential {
        url: format!("{base}/login"),
        username: "ada@example.test".into(),
        password: password.into(),
        totp: totp.map(str::to_string),
        origins: vec![],
        check_url: Some(format!("{base}/account")),
    }
}

fn state(v: &Value) -> &str {
    v["state"].as_str().unwrap_or("?")
}

#[tokio::test]
async fn identifier_first_password_and_authenticator_code_sign_in_and_the_session_is_real() {
    let mut f = fixture(Mode::Totp).await;
    let out = login(
        &mut f.session,
        &cred(&f.base, Some(SEED), "correct horse"),
        &LoginOpts::default(),
    )
    .await
    .unwrap();
    assert_eq!(state(&out), "authenticated", "{out}");
    assert_eq!(out["evidence"]["check"], "passed", "{out}");
    assert!(
        out["evidence"]["cookies_added"].as_u64().unwrap_or(0) >= 1,
        "the session cookie reached the jar: {out}"
    );
    let log = f.site.lock().unwrap().log.join("\n");
    for step in [
        "POST /login/user",
        "POST /login/pass",
        "POST /login/otp",
        "GET /account",
    ] {
        assert!(log.contains(step), "missing {step} in\n{log}");
    }
    // The signed-in page really was fetched with the cookie (the second GET /account is the check, not a redirect).
    assert!(!out.to_string().contains("sign-in form"), "{out}");
}

#[tokio::test]
async fn a_wrong_password_fails_and_never_reaches_the_code_step() {
    let mut f = fixture(Mode::Totp).await;
    let out = login(
        &mut f.session,
        &cred(&f.base, Some(SEED), "battery staple"),
        &LoginOpts::default(),
    )
    .await
    .unwrap();
    assert_eq!(state(&out), "failed", "{out}");
    assert!(
        !f.site.lock().unwrap().log.join("\n").contains("/login/otp"),
        "no code may be sent after a rejected password"
    );
}

#[tokio::test]
async fn a_wrong_authenticator_seed_fails_instead_of_looping() {
    let mut f = fixture(Mode::Totp).await;
    let out = login(
        &mut f.session,
        &cred(&f.base, Some(WRONG_SEED), "correct horse"),
        &LoginOpts::default(),
    )
    .await
    .unwrap();
    assert_eq!(state(&out), "failed", "{out}");
    let otp_posts = f
        .site
        .lock()
        .unwrap()
        .log
        .iter()
        .filter(|l| l.starts_with("POST /login/otp"))
        .count();
    assert!(
        (1..=3).contains(&otp_posts),
        "bounded retries, not a loop: {otp_posts}"
    );
}

#[tokio::test]
async fn a_text_message_code_is_a_challenge_for_a_person_and_a_supplied_code_resumes_it() {
    let mut f = fixture(Mode::Sms).await;
    let out = login(
        &mut f.session,
        &cred(&f.base, None, "correct horse"),
        &LoginOpts::default(),
    )
    .await
    .unwrap();
    assert_eq!(state(&out), "challenge", "{out}");
    assert_eq!(out["detail"], "sms_code", "{out}");
    // Nothing was guessed at the code box.
    assert!(!f
        .site
        .lock()
        .unwrap()
        .log
        .join("\n")
        .contains("POST /login/otp"));
    // A person reads the code and supplies it: the call resumes on the page that is showing the box.
    let code = hashtrinity_totp::totp::Secret::parse(SEED)
        .unwrap()
        .code(now());
    let opts = LoginOpts {
        code: Some(code),
        resume: true,
    };
    let out = login(&mut f.session, &cred(&f.base, None, "correct horse"), &opts)
        .await
        .unwrap();
    assert_eq!(state(&out), "authenticated", "{out}");
}

#[tokio::test]
async fn the_password_is_never_typed_on_another_origin() {
    let mut f = fixture(Mode::Redirect).await;
    let out = login(
        &mut f.session,
        &cred(&f.base, Some(SEED), "correct horse"),
        &LoginOpts::default(),
    )
    .await
    .unwrap();
    assert_eq!(state(&out), "failed", "{out}");
    assert!(
        out["detail"]
            .as_str()
            .unwrap_or("")
            .contains("not the credential's"),
        "{out}"
    );
    let other = f.other_log.lock().unwrap().log.join("\n");
    assert!(
        !other.contains("correct+horse")
            && !other.contains("correct%20horse")
            && !other.contains("POST"),
        "nothing was typed or posted to the other origin:\n{other}"
    );
}

/// The entry point `webfold login` and the MCP `webfold_login` tool use: a credential sealed in kleis, an in-process
/// engine, and a profile directory that keeps what the sign-in set. A second run must find the session still there.
#[tokio::test]
async fn a_sealed_credential_signs_in_through_the_real_entry_point_and_the_profile_keeps_the_session(
) {
    let dir = std::env::temp_dir().join(format!("webfold-login-flow-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::env::set_var("WEBFOLD_KLEIS_DIR", dir.join("kleis"));
    std::env::set_var("WEBFOLD_KLEIS_SEED", "login-flow-seed-0123456789");
    let profile_dir = dir.join("profile");

    let f = fixture(Mode::Totp).await;
    let sealed = json!({
        "url": format!("{}/login", f.base),
        "username": "ada@example.test",
        "password": "correct horse",
        "totp": SEED,
        "check_url": format!("{}/account", f.base),
    });
    crate::secrets::login_put("ada", &sealed.to_string()).unwrap();

    let out = crate::cdp::login_in_process("ada", None, None, Some(&profile_dir))
        .await
        .unwrap();
    assert_eq!(state(&out), "authenticated", "{out}");
    assert!(
        !out.to_string().contains("correct horse") && !out.to_string().contains(SEED),
        "no secret in the result: {out}"
    );

    // The session is on disk, in the profile.
    // A long-lived process keeps one open profile per directory (`OPEN_PROFILES`), so repeated logins in an MCP
    // server share it instead of fighting over its lock; read the cookies through that same registry.
    let kept = crate::cdp::open_profile(&profile_dir).unwrap().cookies();
    let on_disk: String = std::fs::read_dir(&profile_dir)
        .unwrap()
        .filter_map(|e| std::fs::read_to_string(e.ok()?.path()).ok())
        .collect();
    assert!(
        on_disk.contains("sid"),
        "the session cookie was written to the profile directory, not only held in memory"
    );
    assert!(
        kept.iter().any(|c| c["name"] == "sid"),
        "the session cookie was written to the profile: {kept:?}"
    );

    // A fresh process (a new engine) opened on the same profile is already signed in: no form is submitted again.
    let before = f.site.lock().unwrap().log.len();
    let url = format!("{}/account", f.base);
    let out = crate::cdp::login_in_process("ada", Some(&url), None, Some(&profile_dir))
        .await
        .unwrap();
    assert_eq!(state(&out), "authenticated", "{out}");
    assert_eq!(out["evidence"]["already_signed_in"], true, "{out}");
    let log = f.site.lock().unwrap().log.clone();
    assert!(
        log[before..].iter().all(|l| l.starts_with("GET")),
        "the second run submitted nothing: {:?}",
        &log[before..]
    );

    let _ = std::fs::remove_dir_all(&dir);
}
