//! Sign-in for any site, driven by what the page is, not by who runs it.
//!
//! `webfold.login` finds the sign-in controls from page structure (type, autocomplete, name, id,
//! label and placeholder), fills them from a credential held in kleis, submits, looks at what the
//! page became, and repeats until it is signed in, needs a person, or has stopped making progress.
//! That covers password-only forms, identifier-first flows (user, then password on the next page) and
//! an authenticator-app code (TOTP) step, in any order, with no per-site adapter.
//!
//! The field heuristics (the candidate selector lists) are taken from agent-browser's `auth login`
//! (github.com/vercel-labs/agent-browser, Apache-2.0; see NOTICE), which fills one fixed
//! user/password/submit sequence; the origin guard follows its `--no-navigate` origin binding. What
//! this adds is the page-state loop, OTP detection, challenge hand-off and progress checks.
//!
//! Safety properties:
//! * A secret is only typed into a page whose origin is the credential's own (or one it lists).
//!   Any other origin, including one reached by redirect, ends the login without filling.
//! * Nothing secret is returned: the result names steps and states, never values.
//! * A page that asks for something webfold cannot supply (a code sent by SMS or email, a push
//!   approval, a passkey, a CAPTCHA) ends the login as `challenge` with the kind, before any guess is
//!   typed into it.

use super::input::{ancestors_or_self, implicit_submit, insert_into, read_doc, set_control_value, write_doc};
use super::dom::styled_visible;
use super::*;
use crate::dom::Document;

/// What a credential in the store says. `totp` is a base32 seed or an `otpauth://` URI.
pub struct LoginCredential {
    pub url: String,
    pub username: String,
    pub password: String,
    pub totp: Option<String>,
    /// Further origins the sign-in may legitimately pass through (an SSO host).
    pub origins: Vec<String>,
}

// Candidate selectors, in order of preference (from agent-browser's `auth login`).
const USER_PREFERRED: &[&str] = &[
    "input[type=email]",
    "input[name=email]",
    "input[id=email]",
    "input[autocomplete=email]",
    "input[autocomplete=username]",
    "input[name=username]",
    "input[name*=email i]",
    "input[name*=user i]",
    "input[id*=email i]",
    "input[id*=user i]",
    "input[name*=login i]",
    "input[id*=login i]",
    "input[type=text][autocomplete=email]",
    "input[type=text][autocomplete=username]",
];
const USER_FALLBACK: &[&str] = &["input[type=text]", "input:not([type])", "input[type=tel]"];
const SUBMIT: &[&str] = &["button[type=submit]", "input[type=submit]", "button:not([type])"];
const MAX_STEPS: usize = 8;

/// The sign-in controls on a page, as element indices.
#[derive(Debug, Default, PartialEq, Eq)]
pub(super) struct Fields {
    pub user: Option<usize>,
    pub pass: Option<usize>,
    pub otp: Option<usize>,
    pub submit: Option<usize>,
}

fn attr(doc: &Document, i: usize, n: &str) -> String {
    doc.elements.get(i).and_then(|e| e.attr(n)).unwrap_or("").to_string()
}

fn tag(doc: &Document, i: usize) -> String {
    doc.elements.get(i).map(|e| e.tag_name.to_ascii_lowercase()).unwrap_or_default()
}

fn usable(doc: &Document, i: usize) -> bool {
    let Some(e) = doc.elements.get(i) else { return false };
    e.attr("disabled").is_none()
        && e.attr("readonly").is_none()
        && !attr(doc, i, "type").eq_ignore_ascii_case("hidden")
        && styled_visible(doc, i)
}

fn form_of(doc: &Document, i: usize) -> Option<usize> {
    ancestors_or_self(doc, i).into_iter().skip(1).find(|&a| tag(doc, a) == "form")
}

/// Text that names a field: its attributes plus the label that points at it or wraps it.
fn hints(doc: &Document, i: usize) -> String {
    let mut h = ["name", "id", "autocomplete", "placeholder", "aria-label", "inputmode", "title"]
        .iter()
        .map(|n| attr(doc, i, n))
        .collect::<Vec<_>>()
        .join(" ");
    let id = attr(doc, i, "id");
    for l in doc.get_elements_by_tag_name("label") {
        let points = !id.is_empty() && attr(doc, l, "for") == id;
        let wraps = ancestors_or_self(doc, i).contains(&l);
        if points || wraps {
            h.push(' ');
            h.push_str(&doc.inner_text(l));
        }
    }
    h.to_ascii_lowercase()
}

/// Is `i` a one-time-code field?
fn is_otp(doc: &Document, i: usize, page: &str) -> bool {
    if tag(doc, i) != "input" || !usable(doc, i) {
        return false;
    }
    let ty = attr(doc, i, "type").to_ascii_lowercase();
    if !matches!(ty.as_str(), "" | "text" | "tel" | "number" | "password" | "numeric") {
        return false;
    }
    if attr(doc, i, "autocomplete").to_ascii_lowercase().contains("one-time-code") {
        return true;
    }
    let h = hints(doc, i);
    const OFF: &[&str] = &["zip", "postal", "promo", "coupon", "country", "area", "discount", "captcha", "gift", "email", "user"];
    if OFF.iter().any(|w| h.contains(w)) {
        return false;
    }
    const STRONG: &[&str] = &[
        "otp", "totp", "2fa", "mfa", "one-time", "one time", "onetime", "verification", "authenticator",
        "passcode", "security code", "security_code", "securitycode", "6-digit", "6 digit", "authentication code",
    ];
    if STRONG.iter().any(|w| h.contains(w)) {
        return true;
    }
    // A short numeric box on a page that is plainly asking for a code.
    let maxlen = attr(doc, i, "maxlength").parse::<usize>().unwrap_or(0);
    let numeric = h.contains("numeric") || ty == "tel" || ty == "number" || attr(doc, i, "pattern").contains("\\d") || attr(doc, i, "pattern").contains("0-9");
    let asks = ["verification code", "security code", "authentication code", "enter the code", "6-digit", "two-factor", "2-step", "two-step"]
        .iter()
        .any(|w| page.contains(w));
    (4..=8).contains(&maxlen) && numeric && asks
        || (h.contains("code") && asks && (maxlen == 0 || (4..=8).contains(&maxlen)))
}

/// The sign-in controls of `doc`. `page` is its lower-cased visible text.
pub(super) fn detect(doc: &Document, page: &str, url: &str) -> Fields {
    let inputs = doc.get_elements_by_tag_name("input");
    let pass = inputs
        .iter()
        .copied()
        .find(|&i| attr(doc, i, "type").eq_ignore_ascii_case("password") && usable(doc, i) && !is_otp(doc, i, page));
    let otp = if pass.is_some() { None } else { inputs.iter().copied().find(|&i| is_otp(doc, i, page)) };
    let scope = pass.or(otp).and_then(|f| form_of(doc, f));
    let in_scope = |i: usize| scope.is_none() || form_of(doc, i) == scope;
    let loginish = {
        let u = url.to_ascii_lowercase();
        ["login", "signin", "sign-in", "sign_in", "log-in", "auth", "sso", "session", "identifier", "account", "oauth"]
            .iter()
            .any(|w| u.contains(w))
            || ["sign in", "log in", "login", "sign-in"].iter().any(|w| page.contains(w))
    };
    let mut user = None;
    if otp.is_none() && (pass.is_some() || loginish) {
        for sel in USER_PREFERRED.iter().chain(USER_FALLBACK) {
            user = crate::css::select_all(doc, sel)
                .into_iter()
                .find(|&i| usable(doc, i) && in_scope(i) && Some(i) != pass && !is_otp(doc, i, page));
            if user.is_some() {
                break;
            }
        }
    }
    let anchor = pass.or(otp).or(user);
    let submit = anchor.and_then(|a| {
        let form = form_of(doc, a);
        SUBMIT.iter().find_map(|sel| {
            crate::css::select_all(doc, sel)
                .into_iter()
                .find(|&i| usable(doc, i) && (form.is_none() || form_of(doc, i) == form))
        })
    });
    Fields { user, pass, otp, submit }
}

/// A sign-in step webfold cannot take for the user, if the page is asking for one.
pub(super) fn challenge(doc: &Document, page: &str, has_totp: bool) -> Option<&'static str> {
    let has = |ws: &[&str]| ws.iter().any(|w| page.contains(w));
    let captcha_frame = doc.get_elements_by_tag_name("iframe").into_iter().any(|i| {
        let s = attr(doc, i, "src").to_ascii_lowercase();
        s.contains("recaptcha") || s.contains("hcaptcha") || s.contains("turnstile")
    });
    let captcha_class = ["g-recaptcha", "h-captcha", "cf-turnstile"]
        .iter()
        .any(|c| !crate::css::select_all(doc, &format!(".{c}")).is_empty());
    if captcha_frame || captcha_class || has(&["i'm not a robot", "i am not a robot", "complete the captcha", "verify you are human"]) {
        return Some("captcha");
    }
    if has(&["passkey", "security key", "webauthn", "touch your security key"]) {
        return Some("passkey");
    }
    if has(&["push notification", "check your phone", "approve the sign-in", "approve this sign-in", "approve this request", "open the app on your"]) {
        return Some("push_approval");
    }
    let authenticator = has(&["authenticator", "authentication app", "totp"]);
    if !authenticator || !has_totp {
        if has(&["text message", "sent to your phone", "sms", "sent a code to +", "sent you a code by text"]) {
            return Some("sms_code");
        }
        if has(&["check your email", "sent to your email", "emailed you", "code to your email", "email you a code", "we emailed"]) {
            return Some("email_code");
        }
    }
    None
}

fn origin(url: &str) -> Option<String> {
    let (scheme, rest) = url.split_once("://")?;
    let end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    let auth = rest[..end].rsplit('@').next()?.to_ascii_lowercase();
    let scheme = scheme.to_ascii_lowercase();
    let auth = match (scheme.as_str(), auth.rsplit_once(':')) {
        ("http", Some((h, "80"))) | ("https", Some((h, "443"))) => h.to_string(),
        _ => auth,
    };
    (!auth.is_empty()).then(|| format!("{scheme}://{auth}"))
}

async fn page_state(session: &Session, id: u64) -> (String, String) {
    let eng = session.engine.lock().await;
    (
        eng.page_url(id).unwrap_or("").to_string(),
        eng.page_text(id).unwrap_or_default().to_ascii_lowercase(),
    )
}

async fn fill(session: &mut Session, id: u64, idx: usize, text: &str) -> Result<(), (i64, String)> {
    write_doc(session, id, |d| set_control_value(d, idx, "")).await?;
    insert_into(session, id, idx, text, "insertText").await
}

/// The error text a page is showing, to say why a login stopped.
fn visible_error(doc: &Document) -> Option<String> {
    for sel in ["[role=alert]", ".error", ".errors", ".alert", ".invalid", "[class*=error i]", "[class*=invalid i]"] {
        for i in crate::css::select_all(doc, sel) {
            let t = doc.inner_text(i);
            let t = t.split_whitespace().collect::<Vec<_>>().join(" ");
            if !t.is_empty() && styled_visible(doc, i) {
                return Some(t.chars().take(160).collect());
            }
        }
    }
    None
}

fn result(state: &str, detail: Option<&str>, steps: &[String], url: &str) -> Value {
    let mut v = json!({ "state": state, "steps": steps, "url": url });
    if let Some(d) = detail {
        v["detail"] = json!(d);
    }
    v
}

/// Sign in with `cred` on the current page target. Returns `{state, steps, url, detail?}` where `state`
/// is `authenticated`, `challenge` (a person is needed; `detail` is the kind) or `failed`.
pub(super) async fn login(session: &mut Session, cred: &LoginCredential) -> Result<Value, (i64, String)> {
    let id = target_id(session)?;
    let mut allowed: Vec<String> = cred.origins.iter().filter_map(|u| origin(u)).collect();
    let home = origin(&cred.url).ok_or((-32602, "credential url is not http(s)".to_string()))?;
    allowed.push(home);
    let mut steps: Vec<String> = Vec::new();

    page::run_navigation(session, &cred.url, None, None).await?;
    steps.push("navigate".into());

    let mut last_sig: Option<(String, String)> = None;
    let mut idle = 0;
    for _ in 0..MAX_STEPS {
        let (url, page) = page_state(session, id).await;
        let here = origin(&url).unwrap_or_default();
        if !allowed.contains(&here) {
            return Ok(result("failed", Some(&format!("page origin {here} is not the credential's; nothing was typed there")), &steps, &url));
        }
        let totp = cred.totp.is_some();
        let (fields, chal, err) = read_doc(session, id, |d| (detect(d, &page, &url), challenge(d, &page, totp), visible_error(d))).await?;
        let sig = (url.clone(), format!("{fields:?}"));
        if fields == Fields::default() {
            // Nothing to fill. A page that is still drawing gets a moment; one that is done is signed in.
            if idle < 3 && steps.len() == 1 {
                idle += 1;
                tokio::time::sleep(std::time::Duration::from_millis(200)).await;
                continue;
            }
            // After a submit, a page with no sign-in controls that is showing an error is a
            // rejected sign-in, not a successful one.
            return Ok(match (chal, err) {
                (Some(kind), _) => result("challenge", Some(kind), &steps, &url),
                (None, Some(why)) if steps.iter().any(|s| s == "submit") => result("failed", Some(&why), &steps, &url),
                (None, _) => result("authenticated", None, &steps, &url),
            });
        }
        if let Some(kind) = chal {
            if fields.otp.is_some() || fields.pass.is_none() {
                return Ok(result("challenge", Some(kind), &steps, &url));
            }
        }
        if last_sig.as_ref() == Some(&sig) {
            let why = err.unwrap_or_else(|| "the page did not change after submitting".into());
            return Ok(result("failed", Some(&why), &steps, &url));
        }
        last_sig = Some(sig);

        let anchor;
        if let Some(o) = fields.otp {
            let Some(seed) = &cred.totp else {
                return Ok(result("challenge", Some("otp_required_no_seed"), &steps, &url));
            };
            let code = totp_now(seed).await.map_err(|e| (-32000, e))?;
            fill(session, id, o, &code).await?;
            steps.push("otp".into());
            anchor = o;
        } else {
            if let Some(u) = fields.user {
                fill(session, id, u, &cred.username).await?;
                steps.push("username".into());
            }
            if let Some(p) = fields.pass {
                fill(session, id, p, &cred.password).await?;
                steps.push("password".into());
            }
            anchor = fields.pass.or(fields.user).unwrap_or_default();
        }
        if std::env::var_os("WEBFOLD_LOGIN_DEBUG").is_some() {
            let dump = read_doc(session, id, |d| {
                d.get_elements_by_tag_name("input")
                    .into_iter()
                    .map(|i| format!("#{i} name={} type={} value_len={}", attr(d, i, "name"), attr(d, i, "type"), attr(d, i, "value").len()))
                    .collect::<Vec<_>>()
            })
            .await?;
            eprintln!("login: fields {fields:?} anchor {anchor}; inputs {dump:?}");
        }
        implicit_submit(session, id, anchor).await?;
        steps.push("submit".into());
    }
    let (url, _) = page_state(session, id).await;
    Ok(result("failed", Some("too many steps"), &steps, &url))
}

/// The current code for `seed`, waiting out the last seconds of a period so it is still valid when the
/// server checks it.
async fn totp_now(seed: &str) -> Result<String, String> {
    let secret = hashtrinity_totp::totp::Secret::parse(seed).map_err(|e| format!("totp seed: {e:?}"))?;
    let now = || std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
    let left = secret.seconds_remaining(now());
    if left < 3 {
        tokio::time::sleep(std::time::Duration::from_secs(left + 1)).await;
    }
    Ok(secret.code(now()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(html: &str) -> Document {
        crate::headless::build_dom_tree(&format!("<html><body>{html}</body></html>"), "https://x.test/")
    }
    fn found(html: &str, url: &str) -> Fields {
        let d = parse(html);
        let page = d.inner_text(d.document_element.unwrap_or(0)).to_ascii_lowercase();
        detect(&d, &page, url)
    }

    #[test]
    fn password_form_with_odd_names() {
        let f = found(r#"<form><input name="acct_handle" type="text"><input name="pw" type="password"><button>Go</button></form>"#, "https://x.test/");
        assert!(f.user.is_some() && f.pass.is_some() && f.otp.is_none());
    }

    #[test]
    fn identifier_first_page_needs_a_loginish_page() {
        let html = r#"<form><input type="email" name="identifier"><button type="submit">Next</button></form>"#;
        assert!(found(html, "https://x.test/signin").user.is_some());
        assert!(found(html, "https://x.test/pricing").user.is_none(), "a newsletter box is not a login");
    }

    #[test]
    fn otp_by_autocomplete_by_label_and_by_shape() {
        assert!(found(r#"<form><input autocomplete="one-time-code" name="x1"></form>"#, "https://x.test/v").otp.is_some());
        assert!(found(r#"<form><label for="c">Authenticator code</label><input id="c" name="q"></form>"#, "https://x.test/v").otp.is_some());
        assert!(found(r#"<p>Enter the 6-digit verification code</p><form><input type="tel" maxlength="6" name="z"></form>"#, "https://x.test/v").otp.is_some());
        assert!(found(r#"<form><input name="zipcode" maxlength="5"></form>"#, "https://x.test/v").otp.is_none());
    }

    #[test]
    fn hidden_and_disabled_fields_are_ignored() {
        let f = found(r#"<form><input type="hidden" name="user"><input name="u" style="display:none"><input type="password" disabled></form>"#, "https://x.test/login");
        assert_eq!(f, Fields::default());
    }

    #[test]
    fn challenges_are_named_and_authenticator_pages_are_not_challenges() {
        let d = parse("<p>x</p>");
        assert_eq!(challenge(&d, "we sent a text message to your phone", true), Some("sms_code"));
        assert_eq!(challenge(&d, "we emailed you a code", false), Some("email_code"));
        assert_eq!(challenge(&d, "open your authenticator app", true), None);
        assert_eq!(challenge(&d, "approve this sign-in on your phone", true), Some("push_approval"));
        assert_eq!(challenge(&d, "use your passkey", true), Some("passkey"));
        assert_eq!(challenge(&d, "verify you are human", true), Some("captcha"));
    }

    #[test]
    fn origins_normalise_default_ports_and_userinfo() {
        assert_eq!(origin("https://Example.com:443/a?b").as_deref(), Some("https://example.com"));
        assert_eq!(origin("http://u:p@h:8080/").as_deref(), Some("http://h:8080"));
        assert_eq!(origin("about:blank"), None);
    }
}

/// `webfold.login {credential, url?}`: sign in on the current page target with the kleis credential `login/<credential>`
/// (see `secrets::login_get`). `url` replaces the credential's own start URL but not its origin allowlist.
pub(super) async fn webfold_login(session: &mut Session, params: &Value) -> Result<Value, (i64, String)> {
    let name = params["credential"].as_str().ok_or((-32602, "missing credential".to_string()))?;
    let mut cred = crate::secrets::login_get(name).map_err(|e| (-32000, e))?;
    if let Some(url) = params["url"].as_str() {
        cred.url = url.to_string();
    }
    let out = login(session, &cred).await?;
    session.sync_profile();
    Ok(out)
}
