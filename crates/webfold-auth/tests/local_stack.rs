//! The real device grant against the THROWAWAY local stack of webfold-webgui `deploy/auth/docker-compose.devicetest.yml`
//! (Postgres + Kratos + Hydra v26.2.0 + the bridge, loopback, fresh DB). `#[ignore]`d: it needs the stack. The test plays
//! the person's browser (a cookie jar, redirects followed by hand) and drives the library as the CLI would.
//!
//!   WF_DT_HYDRA=http://127.0.0.1:24444 WF_DT_BRIDGE=http://127.0.0.1:23001 WF_DT_KRATOS=http://127.0.0.1:24433 \
//!   cargo test -p webfold-auth --test local_stack -- --ignored --test-threads=1
//!
//! `expired_code` needs the stack started with `DT_DEVICE_TTL=3s`; it is skipped (passes with a note) otherwise.
//! Identities are synthetic and live only in the throwaway database.

use std::time::Duration;
use webfold_auth::device::{self, Config, Error};
use webfold_auth::store::Store;

fn env(k: &str) -> String {
    std::env::var(k).unwrap_or_else(|_| panic!("set {k} (see the file header)"))
}
fn cfg() -> Config {
    Config {
        issuer: env("WF_DT_HYDRA"),
        client_id: "webfold-cli".into(),
        scope: webfold_auth::DEFAULT_SCOPE.into(),
        audience: webfold_auth::DEFAULT_AUDIENCE.into(),
    }
}
fn store(name: &str) -> Store {
    let d = std::path::PathBuf::from(
        std::env::var("WF_DT_TMP").unwrap_or_else(|_| env!("CARGO_TARGET_TMPDIR").to_string()),
    )
    .join(format!("{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    Store::at(d)
}

fn browser() -> ureq::Agent {
    ureq::AgentBuilder::new()
        .redirects(0)
        .timeout(Duration::from_secs(20))
        .build()
}

fn field(html: &str, name: &str) -> String {
    let key = format!("name=\"{name}\" value=\"");
    let i = html
        .find(&key)
        .unwrap_or_else(|| panic!("no field {name} in page"));
    let rest = &html[i + key.len()..];
    rest[..rest.find('"').unwrap()].replace("&amp;", "&")
}

/// Register a throwaway identity in Kratos with this browser (the session cookie lands in its jar).
fn sign_up(b: &ureq::Agent) {
    let kratos = env("WF_DT_KRATOS");
    let flow: serde_json::Value = b
        .get(&format!("{kratos}/self-service/registration/browser"))
        .set("accept", "application/json")
        .call()
        .unwrap()
        .into_json()
        .unwrap();
    let id = flow["id"].as_str().unwrap().to_string();
    let csrf = flow["ui"]["nodes"]
        .as_array()
        .unwrap()
        .iter()
        .find(|n| n["attributes"]["name"] == "csrf_token")
        .map(|n| n["attributes"]["value"].as_str().unwrap().to_string())
        .unwrap();
    let n = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let r = b
        .post(&format!("{kratos}/self-service/registration?flow={id}"))
        .set("accept", "application/json")
        .send_json(serde_json::json!({
            "method": "password", "csrf_token": csrf,
            "password": "orbit-lantern-quiver-harbor-7Q",
            "traits": {"email": format!("dt-{n}@webfold.test"), "name": "Device Test"}
        }));
    match r {
        Ok(resp) => assert!(resp.status() < 400),
        Err(ureq::Error::Status(c, resp)) => {
            let v: serde_json::Value = resp.into_json().unwrap_or_default();
            let msgs: Vec<String> = v["ui"]["nodes"]
                .as_array()
                .into_iter()
                .flatten()
                .flat_map(|n| n["messages"].as_array().cloned().unwrap_or_default())
                .chain(v["ui"]["messages"].as_array().cloned().unwrap_or_default())
                .map(|m| m["text"].as_str().unwrap_or("").to_string())
                .collect();
            panic!("registration refused {c}: {msgs:?}")
        }
        Err(e) => panic!("{e}"),
    }
}

/// Follow the browser from `url` through bridge + Hydra until the device-done page, deciding on the consent screen.
fn approve(b: &ureq::Agent, start: &str, decision: &str) -> String {
    let mut url = start.to_string();
    for _ in 0..25 {
        let resp = match b.get(&url).call() {
            Ok(r) => r,
            Err(ureq::Error::Status(c, r)) => panic!(
                "{c} at {} : {}",
                url.split('?').next().unwrap(),
                r.into_string()
                    .unwrap_or_default()
                    .chars()
                    .take(200)
                    .collect::<String>()
            ),
            Err(e) => panic!("{e}"),
        };
        if (300..400).contains(&resp.status()) {
            let loc = resp
                .header("location")
                .expect("redirect without location")
                .to_string();
            url = url::Url::parse(&url)
                .unwrap()
                .join(&loc)
                .unwrap()
                .to_string();
            continue;
        }
        let path = url::Url::parse(&url).unwrap().path().to_string();
        let html = resp.into_string().unwrap();
        match path.as_str() {
            "/device" => {
                let ch = field(&html, "device_challenge");
                let code = field(&html, "user_code");
                let post = b
                    .post(&format!("{}/device", env("WF_DT_BRIDGE")))
                    .send_form(&[("device_challenge", &ch), ("user_code", &code)])
                    .unwrap();
                let loc = post
                    .header("location")
                    .expect("device accept must redirect")
                    .to_string();
                url = url::Url::parse(&url)
                    .unwrap()
                    .join(&loc)
                    .unwrap()
                    .to_string();
            }
            "/consent" => {
                assert!(html.contains("Webfold CLI"), "consent names the client");
                assert!(
                    html.contains("No prompts or file content"),
                    "consent shows what usage pushes"
                );
                let ch = field(&html, "consent_challenge");
                let post = b
                    .post(&format!("{}/consent", env("WF_DT_BRIDGE")))
                    .send_form(&[("consent_challenge", &ch), ("decision", decision)])
                    .unwrap();
                if decision == "deny" {
                    assert_eq!(
                        post.status(),
                        200,
                        "denying a device shows the bridge denied page, not a raw Hydra error"
                    );
                    return post.into_string().unwrap();
                }
                let loc = post
                    .header("location")
                    .expect("consent must redirect")
                    .to_string();
                url = url::Url::parse(&url)
                    .unwrap()
                    .join(&loc)
                    .unwrap()
                    .to_string();
            }
            "/device/done" => return html,
            other => panic!("browser ended on {other}"),
        }
    }
    panic!("redirect loop");
}

fn no_sleep() -> impl FnMut(Duration) {
    |_| std::thread::sleep(Duration::from_millis(400))
}

#[test]
#[ignore]
fn approve_then_token_then_refresh_then_whoami_then_logout() {
    let (c, st, b) = (cfg(), store("e2e"), browser());
    sign_up(&b);
    let dc = device::request_device_code(&c).unwrap();
    assert_eq!(dc.user_code.len(), 8);
    let url = dc.verification_uri_complete.clone().unwrap();
    // The CLI polls in this thread while the "browser" approves in another.
    let poller = {
        let (c, dc) = (c.clone(), dc.clone());
        std::thread::spawn(move || device::poll_token(&c, &dc, &mut no_sleep(), &device::now))
    };
    let done = approve(&b, &url, "accept");
    assert!(done.contains("webfold logout"));
    let t = poller.join().unwrap().expect("tokens after approval");
    assert!(
        t.refresh_token.is_some(),
        "offline_access yields a refresh token"
    );
    assert!(t.scope.contains("webfold:device.sessions"));
    st.save(&c.issuer, &c.client_id, &t).unwrap();

    // whoami through /userinfo, with the stored token
    let who = device::whoami_with(&c, &st, device::now()).unwrap();
    assert!(who["sub"].as_str().is_some_and(|s| !s.is_empty()));
    // refresh: force expiry, then bearer rotates the tokens
    let mut stale = st.load(&c.issuer, &c.client_id).unwrap().unwrap();
    let old_access = stale.access_token.clone();
    stale.expires_at = 1;
    st.save(&c.issuer, &c.client_id, &stale).unwrap();
    let fresh = device::bearer_with(&c, &st, device::now()).unwrap();
    assert_ne!(fresh, old_access, "refresh issues a new access token");
    // logout revokes: the refresh token no longer works
    let rt = st
        .load(&c.issuer, &c.client_id)
        .unwrap()
        .unwrap()
        .refresh_token
        .unwrap();
    assert!(device::logout_with(&c, &st).unwrap());
    assert!(
        matches!(
            device::refresh(&c, &rt, device::now()),
            Err(Error::NotSignedIn(_))
        ),
        "revoked refresh token is refused"
    );
}

#[test]
#[ignore]
fn deny_shows_a_friendly_page_and_hydra_keeps_the_code_pending() {
    let (c, b) = (cfg(), browser());
    sign_up(&b);
    let dc = device::request_device_code(&c).unwrap();
    let url = dc.verification_uri_complete.clone().unwrap();
    let page = approve(&b, &url, "deny");
    assert!(page.contains("Access denied"), "friendly denied page");
    // Finding (Hydra v26.2.0): a rejected consent does NOT turn the device grant into access_denied; the token endpoint keeps
    // answering authorization_pending until the code expires (ttl.device_user_code). The CLI waits it out or the user presses
    // Ctrl-C; webfold-auth still maps a server-sent access_denied (mock_flow).
    let r = device::exchange_device_code(&c, &dc.device_code, device::now());
    assert!(
        matches!(&r, Err(Error::OAuth { code, .. }) if code == "authorization_pending" || code == "access_denied"),
        "{r:?}"
    );
}

#[test]
#[ignore]
fn polling_faster_than_the_interval_stays_pending_hydra_does_not_enforce_slow_down() {
    let c = cfg();
    let dc = device::request_device_code(&c).unwrap();
    let first = device::exchange_device_code(&c, &dc.device_code, device::now());
    assert!(
        matches!(&first, Err(Error::OAuth { code, .. }) if code == "authorization_pending"),
        "{first:?}"
    );
    // Finding (Hydra v26.2.0): `token_polling_interval` is informational; Hydra does NOT answer slow_down to a fast poller, so
    // the client enforces its own interval (and honours slow_down if a server sends it, see mock_flow). The edge rate limit
    // is the server-side bound.
    let second = device::exchange_device_code(&c, &dc.device_code, device::now());
    assert!(
        matches!(&second, Err(Error::OAuth { code, .. }) if code == "authorization_pending" || code == "slow_down"),
        "{second:?}"
    );
}

#[test]
#[ignore]
fn an_unknown_device_code_is_refused() {
    let c = cfg();
    let r = device::exchange_device_code(&c, "ory_dc_not-a-real-code.x", device::now());
    assert!(
        matches!(&r, Err(Error::OAuth { code, .. }) if code == "invalid_grant" || code == "invalid_request"),
        "{r:?}"
    );
}

#[test]
#[ignore]
fn a_wrong_user_code_is_rejected_by_the_bridge_without_leaking_which_part_was_wrong() {
    let (c, b) = (cfg(), browser());
    sign_up(&b);
    let dc = device::request_device_code(&c).unwrap();
    let url = dc.verification_uri_complete.clone().unwrap();
    // Walk to the /device page, then post a code that does not exist.
    let mut u = url;
    let ch = loop {
        let r = b.get(&u).call().unwrap();
        if (300..400).contains(&r.status()) {
            u = url::Url::parse(&u)
                .unwrap()
                .join(r.header("location").unwrap())
                .unwrap()
                .to_string();
            continue;
        }
        break field(&r.into_string().unwrap(), "device_challenge");
    };
    let r = b
        .post(&format!("{}/device", env("WF_DT_BRIDGE")))
        .send_form(&[("device_challenge", &ch), ("user_code", "ZZZZZZZZ")]);
    match r {
        Err(ureq::Error::Status(400, resp)) => assert!(resp
            .into_string()
            .unwrap()
            .contains("That code was not accepted")),
        other => panic!("expected a 400 page, got {:?}", other.map(|r| r.status())),
    }
}

#[test]
#[ignore]
fn expired_code_cannot_be_approved_and_the_client_stops_at_its_own_deadline() {
    if std::env::var("WF_DT_TTL_SHORT").is_err() {
        eprintln!("skipped: start the stack with DT_DEVICE_TTL=6s and set WF_DT_TTL_SHORT=1");
        return;
    }
    let (c, b) = (cfg(), browser());
    sign_up(&b);
    let dc = device::request_device_code(&c).unwrap();
    assert!(dc.expires_in <= 10);
    std::thread::sleep(Duration::from_secs(dc.expires_in + 2));
    // Finding (Hydra v26.2.0): the token endpoint keeps answering authorization_pending after expiry and never expired_token, so the
    // deadline is enforced by the client (poll_token) AND by Hydra refusing the expired user code in the browser step.
    let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        approve(&b, &dc.verification_uri_complete.clone().unwrap(), "accept")
    }));
    assert!(r.is_err(), "an expired code must not be approvable");
    let after = device::exchange_device_code(&c, &dc.device_code, device::now());
    assert!(after.is_err(), "no token for an expired code: {after:?}");
    let polled = device::poll_token(
        &c,
        &dc,
        &mut |_| std::thread::sleep(Duration::from_secs(1)),
        &device::now,
    );
    assert!(matches!(polled, Err(Error::Expired)), "{polled:?}");
}

/// Two phases around a Hydra restart (the live apply restarts Hydra once): `WF_DT_PHASE=issue` signs in and keeps the
/// token file in `WF_DT_TMP/restart`; restart the hydra container; `WF_DT_PHASE=check` must still refresh from it.
#[test]
#[ignore]
fn refresh_token_survives_a_hydra_restart() {
    let Ok(phase) = std::env::var("WF_DT_PHASE") else {
        eprintln!("skipped: set WF_DT_PHASE=issue, restart hydra, then WF_DT_PHASE=check");
        return;
    };
    let c = cfg();
    let st = Store::at(std::path::PathBuf::from(env("WF_DT_TMP")).join("restart"));
    if phase == "issue" {
        let b = browser();
        sign_up(&b);
        let dc = device::request_device_code(&c).unwrap();
        let url = dc.verification_uri_complete.clone().unwrap();
        let poller = {
            let (c, dc) = (c.clone(), dc.clone());
            std::thread::spawn(move || device::poll_token(&c, &dc, &mut no_sleep(), &device::now))
        };
        approve(&b, &url, "accept");
        st.save(&c.issuer, &c.client_id, &poller.join().unwrap().unwrap())
            .unwrap();
    } else {
        let mut t = st
            .load(&c.issuer, &c.client_id)
            .unwrap()
            .expect("phase issue first");
        t.expires_at = 1;
        st.save(&c.issuer, &c.client_id, &t).unwrap();
        device::bearer_with(&c, &st, device::now())
            .expect("the refresh token issued before the restart still works");
        assert!(device::whoami_with(&c, &st, device::now()).is_ok());
    }
}

fn jwt_claims(token: &str) -> serde_json::Value {
    let seg = token
        .split('.')
        .nth(1)
        .expect("an access token for webfold-cli is a JWT");
    // base64url without padding, decoded by hand (no extra dependency for one test)
    let (mut acc, mut bits, mut out) = (0u32, 0u32, Vec::new());
    for ch in seg.bytes() {
        let v = match ch {
            b'A'..=b'Z' => ch - b'A',
            b'a'..=b'z' => ch - b'a' + 26,
            b'0'..=b'9' => ch - b'0' + 52,
            b'-' => 62,
            b'_' => 63,
            _ => panic!("not base64url"),
        } as u32;
        acc = (acc << 6) | v;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((acc >> bits) as u8);
            acc &= (1 << bits) - 1;
        }
    }
    serde_json::from_slice(&out).unwrap()
}

#[test]
#[ignore]
fn device_access_token_is_a_short_jwt_with_the_claims_the_api_checks_and_a_grant_that_survives_refresh(
) {
    let (c, st, b) = (cfg(), store("jwt"), browser());
    sign_up(&b);
    let dc = device::request_device_code(&c).unwrap();
    let url = dc.verification_uri_complete.clone().unwrap();
    let poller = {
        let (c, dc) = (c.clone(), dc.clone());
        std::thread::spawn(move || device::poll_token(&c, &dc, &mut no_sleep(), &device::now))
    };
    approve(&b, &url, "accept");
    let t = poller.join().unwrap().unwrap();
    let claims = jwt_claims(&t.access_token);
    assert_eq!(claims["iss"].as_str().unwrap(), c.issuer);
    assert!(
        claims["aud"].to_string().contains("webfold-api"),
        "aud: {}",
        claims["aud"]
    );
    assert_eq!(claims["client_id"], "webfold-cli");
    assert!(
        claims["scp"]
            .to_string()
            .contains("webfold:device.sessions"),
        "scp: {}",
        claims["scp"]
    );
    assert!(
        claims["exp"].as_u64().unwrap().saturating_sub(device::now()) <= 902 && claims["exp"].as_u64().unwrap() > device::now(),
        "access token lifetime is 15 minutes from issue (rounded up to a second): exp={} iat={} now={}", claims["exp"], claims["iat"], device::now()
    );
    assert!(claims["jti"].as_str().is_some() && claims["sub"].as_str().is_some());
    if let Ok(out) = std::env::var("WF_DT_TOKEN_OUT") {
        // A throwaway token of the throwaway stack, for the platform's real-token test (webfold-saas-api device_tests).
        std::fs::write(out, fresh_for_export(&t.access_token)).unwrap();
    }
    let grant = claims["ext"]["grant"]
        .as_str()
        .expect("the bridge stamps a grant id on device tokens")
        .to_string();
    assert_eq!(grant.len(), 32);
    // refresh keeps the same grant, so a revoked grant covers every token the device can mint
    st.save(&c.issuer, &c.client_id, &t).unwrap();
    let mut stale = t.clone();
    stale.expires_at = 1;
    st.save(&c.issuer, &c.client_id, &stale).unwrap();
    let fresh = device::bearer_with(&c, &st, device::now()).unwrap();
    assert_ne!(fresh, t.access_token);
    assert_eq!(jwt_claims(&fresh)["ext"]["grant"].as_str().unwrap(), grant);
    // a second approval is a different grant
    let b2 = browser();
    sign_up(&b2);
    let dc2 = device::request_device_code(&c).unwrap();
    let u2 = dc2.verification_uri_complete.clone().unwrap();
    let p2 = {
        let (c, dc) = (c.clone(), dc2.clone());
        std::thread::spawn(move || device::poll_token(&c, &dc, &mut no_sleep(), &device::now))
    };
    approve(&b2, &u2, "accept");
    let t2 = p2.join().unwrap().unwrap();
    assert_ne!(
        jwt_claims(&t2.access_token)["ext"]["grant"]
            .as_str()
            .unwrap(),
        grant
    );
}

fn fresh_for_export(t: &str) -> String {
    t.to_string()
}
