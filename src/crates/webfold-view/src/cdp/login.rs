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

use super::dom::styled_visible;
use super::input::{
    ancestors_or_self, click_default_action, fire, implicit_submit, insert_into, read_doc,
    set_control_value, write_doc,
};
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
    /// A page that only a signed-in visitor can see. When set, it is visited after the sign-in and the login only
    /// counts if it does not send the visitor back to a sign-in form.
    pub check_url: Option<String>,
}

/// How a call to [`login`] is driven.
#[derive(Default)]
pub struct LoginOpts {
    /// A code a person or another system supplied (SMS, email, an authenticator the seed cannot reproduce), typed into
    /// the one-time-code field instead of a generated one.
    pub code: Option<String>,
    /// Continue on the page the target is already on instead of navigating to the credential's URL. A call that
    /// supplies a `code` resumes by default, since the code answers the challenge that page is showing.
    pub resume: bool,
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
const SUBMIT: &[&str] = &[
    "button[type=submit]",
    "input[type=submit]",
    "button:not([type])",
];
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
    doc.elements
        .get(i)
        .and_then(|e| e.attr(n))
        .unwrap_or("")
        .to_string()
}

fn tag(doc: &Document, i: usize) -> String {
    doc.elements
        .get(i)
        .map(|e| e.tag_name.to_ascii_lowercase())
        .unwrap_or_default()
}

fn usable(doc: &Document, i: usize) -> bool {
    let Some(e) = doc.elements.get(i) else {
        return false;
    };
    e.attr("disabled").is_none()
        && e.attr("readonly").is_none()
        && !attr(doc, i, "type").eq_ignore_ascii_case("hidden")
        && styled_visible(doc, i)
}

fn form_of(doc: &Document, i: usize) -> Option<usize> {
    ancestors_or_self(doc, i)
        .into_iter()
        .skip(1)
        .find(|&a| tag(doc, a) == "form")
}

/// Text that names a field: its attributes plus the label that points at it or wraps it.
fn hints(doc: &Document, i: usize) -> String {
    let mut h = [
        "name",
        "id",
        "autocomplete",
        "placeholder",
        "aria-label",
        "inputmode",
        "title",
    ]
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
    if !matches!(
        ty.as_str(),
        "" | "text" | "tel" | "number" | "password" | "numeric"
    ) {
        return false;
    }
    if attr(doc, i, "autocomplete")
        .to_ascii_lowercase()
        .contains("one-time-code")
    {
        return true;
    }
    let h = hints(doc, i);
    const OFF: &[&str] = &[
        "zip", "postal", "promo", "coupon", "country", "area", "discount", "captcha", "gift",
        "email", "user",
    ];
    if OFF.iter().any(|w| h.contains(w)) {
        return false;
    }
    const STRONG: &[&str] = &[
        "otp",
        "totp",
        "2fa",
        "mfa",
        "one-time",
        "one time",
        "onetime",
        "verification",
        "authenticator",
        "passcode",
        "security code",
        "security_code",
        "securitycode",
        "6-digit",
        "6 digit",
        "authentication code",
    ];
    if STRONG.iter().any(|w| h.contains(w)) {
        return true;
    }
    // A short numeric box on a page that is plainly asking for a code.
    let maxlen = attr(doc, i, "maxlength").parse::<usize>().unwrap_or(0);
    let numeric = h.contains("numeric")
        || ty == "tel"
        || ty == "number"
        || attr(doc, i, "pattern").contains("\\d")
        || attr(doc, i, "pattern").contains("0-9");
    let asks = [
        "verification code",
        "security code",
        "authentication code",
        "enter the code",
        "6-digit",
        "two-factor",
        "2-step",
        "two-step",
    ]
    .iter()
    .any(|w| page.contains(w));
    (4..=8).contains(&maxlen) && numeric && asks
        || (h.contains("code") && asks && (maxlen == 0 || (4..=8).contains(&maxlen)))
}

/// The sign-in controls of `doc`. `page` is its lower-cased visible text.
pub(super) fn detect(doc: &Document, page: &str, url: &str) -> Fields {
    let inputs = doc.get_elements_by_tag_name("input");
    let pass = inputs.iter().copied().find(|&i| {
        attr(doc, i, "type").eq_ignore_ascii_case("password")
            && usable(doc, i)
            && !is_otp(doc, i, page)
    });
    let otp = if pass.is_some() {
        None
    } else {
        inputs.iter().copied().find(|&i| is_otp(doc, i, page))
    };
    let scope = pass.or(otp).and_then(|f| form_of(doc, f));
    let in_scope = |i: usize| scope.is_none() || form_of(doc, i) == scope;
    let loginish = {
        let u = url.to_ascii_lowercase();
        [
            "login",
            "signin",
            "sign-in",
            "sign_in",
            "log-in",
            "auth",
            "sso",
            "session",
            "identifier",
            "account",
            "oauth",
        ]
        .iter()
        .any(|w| u.contains(w))
            || ["sign in", "log in", "login", "sign-in"]
                .iter()
                .any(|w| page.contains(w))
    };
    let mut user = None;
    if otp.is_none() && (pass.is_some() || loginish) {
        for sel in USER_PREFERRED.iter().chain(USER_FALLBACK) {
            user = crate::css::select_all(doc, sel).into_iter().find(|&i| {
                usable(doc, i) && in_scope(i) && Some(i) != pass && !is_otp(doc, i, page)
            });
            if user.is_some() {
                break;
            }
        }
    }
    let anchor = pass.or(otp).or(user);
    let submit = anchor.and_then(|a| {
        let form = form_of(doc, a);
        SUBMIT
            .iter()
            .find_map(|sel| {
                crate::css::select_all(doc, sel)
                    .into_iter()
                    .find(|&i| usable(doc, i) && (form.is_none() || form_of(doc, i) == form))
            })
            // not a <form>, or a button that only runs script: go by what the control says
            .or_else(|| submit_by_text(doc, a))
    });
    Fields {
        user,
        pass,
        otp,
        submit,
    }
}

/// Words on a control that submits a sign-in step.
const SUBMIT_WORDS: &[&str] = &[
    "sign in",
    "sign-in",
    "signin",
    "log in",
    "log-in",
    "login",
    "continue",
    "next",
    "verify",
    "submit",
    "confirm",
    "go",
    "enter",
    "send",
    "unlock",
    "authenticate",
];

/// A button-like control whose own words say it submits, near `anchor` (same form, else same container, else page).
fn submit_by_text(doc: &Document, anchor: usize) -> Option<usize> {
    let scope = form_of(doc, anchor).or_else(|| {
        // the smallest ancestor that holds a button
        ancestors_or_self(doc, anchor)
            .into_iter()
            .skip(1)
            .find(|&a| {
                crate::css::select_all(
                    doc,
                    "button, [role=button], input[type=button], input[type=submit], a[role=button]",
                )
                .into_iter()
                .any(|b| ancestors_or_self(doc, b).contains(&a))
            })
    });
    crate::css::select_all(
        doc,
        "button, [role=button], input[type=button], input[type=submit], a[role=button]",
    )
    .into_iter()
    .filter(|&b| usable(doc, b) && scope.map_or(true, |s| ancestors_or_self(doc, b).contains(&s)))
    .find(|&b| {
        let label = if tag(doc, b) == "input" {
            attr(doc, b, "value")
        } else {
            doc.inner_text(b)
        };
        let label = format!("{} {}", label, attr(doc, b, "aria-label")).to_ascii_lowercase();
        let label = label.split_whitespace().collect::<Vec<_>>().join(" ");
        !label.trim().is_empty()
            && ![
                "cancel",
                "back",
                "forgot",
                "resend",
                "create",
                "register",
                "sign up",
                "signup",
                "google",
                "apple",
                "facebook",
                "github",
                "microsoft",
            ]
            .iter()
            .any(|w| label.contains(w))
            && SUBMIT_WORDS.iter().any(|w| {
                label
                    .split(|c: char| !c.is_alphanumeric() && c != '-')
                    .any(|t| t == *w)
                    || label.contains(w) && w.contains(' ')
            })
    })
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
    if captcha_frame
        || captcha_class
        || has(&[
            "i'm not a robot",
            "i am not a robot",
            "complete the captcha",
            "verify you are human",
        ])
    {
        return Some("captcha");
    }
    if has(&[
        "passkey",
        "security key",
        "webauthn",
        "touch your security key",
    ]) {
        return Some("passkey");
    }
    // A page that says "check your phone" but also shows a code box and says the code came by text or email is
    // asking for that code, not for a tap on a push prompt. Only the code can be supplied, so name it correctly.
    let code_box = doc
        .get_elements_by_tag_name("input")
        .into_iter()
        .any(|i| is_otp(doc, i, page));
    let by_text = has(&[
        "text message",
        "sent to your phone",
        "sms",
        "sent a code to +",
        "sent you a code by text",
    ]);
    let by_email = has(&[
        "check your email",
        "sent to your email",
        "emailed you",
        "code to your email",
        "email you a code",
        "we emailed",
    ]);
    if code_box && !(has(&["authenticator", "authentication app", "totp"]) && has_totp) {
        if by_text {
            return Some("sms_code");
        }
        if by_email {
            return Some("email_code");
        }
    }
    if has(&[
        "push notification",
        "check your phone",
        "approve the sign-in",
        "approve this sign-in",
        "approve this request",
        "open the app on your",
    ]) {
        return Some("push_approval");
    }
    let authenticator = has(&["authenticator", "authentication app", "totp"]);
    if !authenticator || !has_totp {
        if has(&[
            "text message",
            "sent to your phone",
            "sms",
            "sent a code to +",
            "sent you a code by text",
        ]) {
            return Some("sms_code");
        }
        if has(&[
            "check your email",
            "sent to your email",
            "emailed you",
            "code to your email",
            "email you a code",
            "we emailed",
        ]) {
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
    for sel in [
        "[role=alert]",
        ".error",
        ".errors",
        ".alert",
        ".invalid",
        "[class*=error i]",
        "[class*=invalid i]",
    ] {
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

/// A fingerprint of what the page shows, to tell whether a step did anything.
async fn page_sig(session: &Session, id: u64) -> (String, usize, u64) {
    let (url, text) = page_state(session, id).await;
    let mut h: u64 = 1469598103934665603;
    for b in text.bytes() {
        h = (h ^ b as u64).wrapping_mul(1099511628211);
    }
    (url, text.len(), h)
}

/// Wait (briefly) for a script-driven step to change the page.
async fn settle(session: &mut Session, id: u64, before: &(String, usize, u64)) {
    for _ in 0..25 {
        // The login call owns the command loop. Progress fetch/XHR callbacks
        // and commit their cookies before following a script's navigation.
        super::pw::glue::run_due_work(session, id).await;
        if session.engine.lock().await.has_navigation_request(id) {
            super::pw::glue::net_end(session, id).await;
            super::pw::glue::net_begin(session, id).await;
            super::pw::glue::run_pending_navigation(session, id).await;
        }
        if &page_sig(session, id).await != before {
            return;
        }
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    }
}

/// Click `idx` the way a pointer does: the events, then the default action.
async fn click(session: &mut Session, id: u64, idx: usize) -> Result<(), (i64, String)> {
    for ev in ["mousedown", "mouseup", "click"] {
        fire(session, id, idx, ev, true, Vec::new()).await?;
    }
    click_default_action(session, id, idx).await
}

/// Press Enter in `idx`.
async fn press_enter(session: &mut Session, id: u64, idx: usize) -> Result<(), (i64, String)> {
    session
        .engine
        .lock()
        .await
        .set_focused_element(id, Some(idx));
    for kind in ["keyDown", "keyUp"] {
        super::input::input_dispatch_key_event(
            session,
            &json!({"type": kind, "key": "Enter", "code": "Enter", "windowsVirtualKeyCode": 13, "text": if kind == "keyDown" { "\r" } else { "" }}),
        )
        .await?;
    }
    Ok(())
}

/// Submit the step the page is showing: a native form submission when the control is one, otherwise a click on the
/// control that says it submits, otherwise Enter in the field. Script-driven submissions get time to take effect.
async fn submit_step(
    session: &mut Session,
    id: u64,
    anchor: usize,
    submit: Option<usize>,
) -> Result<&'static str, (i64, String)> {
    let before = page_sig(session, id).await;
    let (in_form, native) = read_doc(session, id, |d| {
        let native = submit.is_some_and(|b| {
            form_of(d, b).is_some()
                && (attr(d, b, "type").eq_ignore_ascii_case("submit")
                    || (tag(d, b) == "button" && attr(d, b, "type").is_empty()))
        });
        (form_of(d, anchor).is_some(), native)
    })
    .await?;
    let how = if in_form && (native || submit.is_none()) {
        implicit_submit(session, id, anchor).await?;
        "submit"
    } else if let Some(b) = submit {
        click(session, id, b).await?;
        "click"
    } else {
        press_enter(session, id, anchor).await?;
        "enter"
    };
    settle(session, id, &before).await;
    Ok(how)
}

fn cookie_count(session: &Session) -> usize {
    session
        .contexts
        .get("default")
        .map_or(0, |c| c.cookies.all().len())
}

/// Sign in with `cred` on the current page target. Returns `{state, steps, url, evidence, detail?}` where `state`
/// is `authenticated`, `challenge` (a person is needed; `detail` is the kind) or `failed`.
pub(super) async fn login(
    session: &mut Session,
    cred: &LoginCredential,
    opts: &LoginOpts,
) -> Result<Value, (i64, String)> {
    let id = target_id(session)?;
    let mut allowed: Vec<String> = cred.origins.iter().filter_map(|u| origin(u)).collect();
    let home = origin(&cred.url).ok_or((-32602, "credential url is not http(s)".to_string()))?;
    allowed.push(home);
    let mut steps: Vec<String> = Vec::new();
    let resume = opts.resume || opts.code.is_some();
    let cookies_before = cookie_count(session);
    let mut code = opts.code.clone();

    if resume {
        steps.push("resume".into());
    } else {
        page::run_navigation(session, &cred.url, None, None).await?;
        steps.push("navigate".into());
    }

    let mut last_sig: Option<(String, String)> = None;
    let mut idle = 0;
    let started_signed_in;
    for _round in 0..MAX_STEPS {
        let (url, page) = page_state(session, id).await;
        let here = origin(&url).unwrap_or_default();
        if !allowed.contains(&here) {
            return Ok(result(
                "failed",
                Some(&format!(
                    "page origin {here} is not the credential's; nothing was typed there"
                )),
                &steps,
                &url,
            ));
        }
        let totp = cred.totp.is_some() || code.is_some();
        let (fields, chal, err) = read_doc(session, id, |d| {
            (
                detect(d, &page, &url),
                challenge(d, &page, totp),
                visible_error(d),
            )
        })
        .await?;
        let sig = (url.clone(), format!("{fields:?}"));
        if fields == Fields::default() {
            // Nothing to fill. A page that is still drawing gets a moment; one that is done is signed in.
            if idle < 3 && steps.len() == 1 && !resume {
                idle += 1;
                super::pw::glue::run_deferred(session, id).await;
                tokio::time::sleep(std::time::Duration::from_millis(200)).await;
                continue;
            }
            // Already signed in means no sign-in step was ever taken. (`round == 0` was wrong: a page that is still
            // drawing costs a couple of waiting rounds before it is judged to have nothing to fill.)
            started_signed_in = !steps.iter().any(|s| {
                matches!(
                    s.as_str(),
                    "username" | "password" | "otp" | "submit" | "click" | "enter"
                )
            });
            // After a submit, a page with no sign-in controls that is showing an error is a
            // rejected sign-in, not a successful one.
            let submitted = steps
                .iter()
                .any(|s| matches!(s.as_str(), "submit" | "click" | "enter"));
            return match (chal, err) {
                (Some(kind), _) => Ok(result("challenge", Some(kind), &steps, &url)),
                (None, Some(why)) if submitted => Ok(result("failed", Some(&why), &steps, &url)),
                (None, _) => {
                    finish(
                        session,
                        cred,
                        id,
                        steps,
                        &url,
                        cookies_before,
                        started_signed_in,
                    )
                    .await
                }
            };
        }
        if let Some(kind) = chal {
            // A supplied code answers the challenge the page is showing.
            let answerable = fields.otp.is_some() && code.is_some();
            if !answerable && (fields.otp.is_some() || fields.pass.is_none()) {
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
            let (value, label) = match (code.take(), &cred.totp) {
                (Some(c), _) => (c, "otp_supplied"),
                (None, Some(seed)) => (totp_now(seed).await.map_err(|e| (-32000, e))?, "otp"),
                (None, None) => {
                    return Ok(result(
                        "challenge",
                        Some("otp_required_no_seed"),
                        &steps,
                        &url,
                    ))
                }
            };
            fill(session, id, o, &value).await?;
            steps.push(label.into());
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
            eprintln!("login: fields {fields:?} anchor {anchor}");
        }
        let how = submit_step(session, id, anchor, fields.submit).await?;
        steps.push(how.into());
    }
    let (url, _) = page_state(session, id).await;
    Ok(result("failed", Some("too many steps"), &steps, &url))
}

/// The sign-in looks complete. Collect what supports that, and (when the credential names a signed-in-only page) check
/// that page does not send the visitor back to a sign-in form.
async fn finish(
    session: &mut Session,
    cred: &LoginCredential,
    id: u64,
    steps: Vec<String>,
    url: &str,
    cookies_before: usize,
    already_signed_in: bool,
) -> Result<Value, (i64, String)> {
    let cookies_added = cookie_count(session).saturating_sub(cookies_before);
    let left_sign_in_page = origin(url) != origin(&cred.url)
        || url.split(['?', '#']).next() != cred.url.split(['?', '#']).next();
    let mut check = "none";
    if let Some(check_url) = &cred.check_url {
        let allowed_origin = origin(check_url);
        if allowed_origin.is_none() {
            return Ok(result(
                "failed",
                Some("check_url is not http(s)"),
                &steps,
                url,
            ));
        }
        page::run_navigation(session, check_url, None, None).await?;
        let (landed, page) = page_state(session, id).await;
        let successful = session
            .engine
            .lock()
            .await
            .page_status(id)
            .is_some_and(|status| (200..300).contains(&status));
        if !successful || origin(&landed) != allowed_origin {
            let mut v = result(
                "failed",
                Some("check_url did not commit a successful same-origin page"),
                &steps,
                &landed,
            );
            v["evidence"] = json!({"cookies_added":cookies_added,"check":"failed"});
            return Ok(v);
        }
        let back = read_doc(session, id, |d| {
            detect(d, &page, &landed) != Fields::default()
        })
        .await?;
        if back {
            let mut v = result(
                "failed",
                Some("the signed-in page sent the visitor back to a sign-in form"),
                &steps,
                &landed,
            );
            v["evidence"] = json!({"cookies_added": cookies_added, "check": "failed"});
            return Ok(v);
        }
        check = "passed";
    }
    let mut v = result("authenticated", None, &steps, url);
    v["evidence"] = json!({
        "cookies_added": cookies_added,
        "left_sign_in_page": left_sign_in_page,
        "already_signed_in": already_signed_in,
        "check": check,
    });
    Ok(v)
}

/// The current code for `seed`, waiting out the last seconds of a period so it is still valid when the
/// server checks it.
async fn totp_now(seed: &str) -> Result<String, String> {
    let secret = crate::totp::Secret::parse(seed).map_err(|e| format!("totp seed: {e:?}"))?;
    let now = || {
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0)
    };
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
        crate::headless::build_dom_tree(
            &format!("<html><body>{html}</body></html>"),
            "https://x.test/",
        )
    }
    fn found(html: &str, url: &str) -> Fields {
        let d = parse(html);
        let page = d
            .inner_text(d.document_element.unwrap_or(0))
            .to_ascii_lowercase();
        detect(&d, &page, url)
    }

    #[test]
    fn password_form_with_odd_names() {
        let f = found(
            r#"<form><input name="acct_handle" type="text"><input name="pw" type="password"><button>Go</button></form>"#,
            "https://x.test/",
        );
        assert!(f.user.is_some() && f.pass.is_some() && f.otp.is_none());
    }

    #[test]
    fn identifier_first_page_needs_a_loginish_page() {
        let html = r#"<form><input type="email" name="identifier"><button type="submit">Next</button></form>"#;
        assert!(found(html, "https://x.test/signin").user.is_some());
        assert!(
            found(html, "https://x.test/pricing").user.is_none(),
            "a newsletter box is not a login"
        );
    }

    #[test]
    fn otp_by_autocomplete_by_label_and_by_shape() {
        assert!(found(
            r#"<form><input autocomplete="one-time-code" name="x1"></form>"#,
            "https://x.test/v"
        )
        .otp
        .is_some());
        assert!(found(
            r#"<form><label for="c">Authenticator code</label><input id="c" name="q"></form>"#,
            "https://x.test/v"
        )
        .otp
        .is_some());
        assert!(found(r#"<p>Enter the 6-digit verification code</p><form><input type="tel" maxlength="6" name="z"></form>"#, "https://x.test/v").otp.is_some());
        assert!(found(
            r#"<form><input name="zipcode" maxlength="5"></form>"#,
            "https://x.test/v"
        )
        .otp
        .is_none());
    }

    #[test]
    fn hidden_and_disabled_fields_are_ignored() {
        let f = found(
            r#"<form><input type="hidden" name="user"><input name="u" style="display:none"><input type="password" disabled></form>"#,
            "https://x.test/login",
        );
        assert_eq!(f, Fields::default());
    }

    #[test]
    fn challenges_are_named_and_authenticator_pages_are_not_challenges() {
        let d = parse("<p>x</p>");
        assert_eq!(
            challenge(&d, "we sent a text message to your phone", true),
            Some("sms_code")
        );
        assert_eq!(
            challenge(&d, "we emailed you a code", false),
            Some("email_code")
        );
        assert_eq!(challenge(&d, "open your authenticator app", true), None);
        assert_eq!(
            challenge(&d, "approve this sign-in on your phone", true),
            Some("push_approval")
        );
        assert_eq!(challenge(&d, "use your passkey", true), Some("passkey"));
        // "Check your phone" with a code box and a text-message code is an SMS challenge, not a push prompt.
        let sms = parse(
            r#"<p>We sent a text message to your phone with a verification code</p><form><input name="code" autocomplete="one-time-code" maxlength="6"></form>"#,
        );
        assert_eq!(
            challenge(
                &sms,
                "check your phone. we sent a text message to your phone with a verification code",
                false
            ),
            Some("sms_code")
        );
        // The same words with no code box to type into are still a push prompt.
        assert_eq!(
            challenge(&d, "check your phone to approve this sign-in", false),
            Some("push_approval")
        );
        assert_eq!(challenge(&d, "verify you are human", true), Some("captcha"));
    }

    #[test]
    fn origins_normalise_default_ports_and_userinfo() {
        assert_eq!(
            origin("https://Example.com:443/a?b").as_deref(),
            Some("https://example.com")
        );
        assert_eq!(
            origin("http://u:p@h:8080/").as_deref(),
            Some("http://h:8080")
        );
        assert_eq!(origin("about:blank"), None);
    }
}

/// `webfold.login {credential, url?, code?, resume?}`: sign in on the current page target with the kleis credential
/// `login/<credential>` (see `secrets::login_get`). `url` replaces the credential's own start URL but not its origin allowlist.
/// `code` answers a challenge the page is showing (and resumes there); `resume` continues without navigating.
pub(super) async fn webfold_login(
    session: &mut Session,
    params: &Value,
) -> Result<Value, (i64, String)> {
    let name = params["credential"]
        .as_str()
        .ok_or((-32602, "missing credential".to_string()))?;
    let mut cred = crate::secrets::login_get(name).map_err(|e| (-32000, e))?;
    if let Some(url) = params["url"].as_str() {
        cred.url = url.to_string();
    }
    let opts = LoginOpts {
        code: params["code"]
            .as_str()
            .filter(|c| !c.is_empty())
            .map(str::to_string),
        resume: params["resume"].as_bool().unwrap_or(false),
    };
    let out = login(session, &cred, &opts).await?;
    session.push_shared().await;
    Ok(out)
}
