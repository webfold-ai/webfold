//! Account-existence checks: does a username have a profile page on a site?
//!
//! The site database is the community format used by Maigret (MIT) and similar tools: per site a
//! profile URL template, a check type, and strings that appear on a found or missing profile.
//! webfold does not bundle that database; the operator supplies it (`--db`), so its accuracy and
//! licence are the supplier's. A site entry is evidence about a page, not about a person: a
//! `Found` means "a page that looks like a profile exists at this URL", and name collisions are
//! normal. Use only where you have a lawful basis to look the username up.
//!
//! Scope kept deliberately small: one username, plain GET probes through webfold's fetcher (so
//! its destination guard and politeness apply), no bot-evasion. Sites that declare a bot
//! protection are reported `unknown`, not bypassed.

use serde_json::Value;
use std::collections::BTreeMap;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CheckType {
    StatusCode,
    Message,
    ResponseUrl,
}

#[derive(Debug, Clone)]
pub struct Site {
    pub name: String,
    pub url: String,
    pub probe_url: Option<String>,
    pub check: CheckType,
    pub presence: Vec<String>,
    pub absence: Vec<String>,
    pub errors: Vec<(String, String)>,
    pub regex: Option<String>,
    pub tags: Vec<String>,
    pub disabled: bool,
    pub protection: Vec<String>,
    pub ignore403: bool,
    /// `GET` is the only method this module issues.
    pub method_supported: bool,
    pub claimed: Option<String>,
    pub unclaimed: Option<String>,
}

/// What one probe returned.
#[derive(Debug, Clone)]
pub struct Probe {
    pub status: u16,
    pub final_url: Option<String>,
    pub body: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    Found,
    NotFound,
    /// The site could not answer this question (blocked, rate-limited, unsupported, error text).
    Unknown(String),
}

fn strings(v: &Value, key: &str) -> Vec<String> {
    v.get(key)
        .and_then(Value::as_array)
        .map(|a| {
            a.iter()
                .filter_map(|x| x.as_str().map(str::to_string))
                .collect()
        })
        .unwrap_or_default()
}

/// Parse a Maigret-format `data.json`. Engine templates (`engines.<name>.site`) supply defaults
/// that a site's own fields override; `{urlMain}` and `{urlSubpath}` are substituted in `url`.
pub fn parse_db(json: &str) -> Result<Vec<Site>, String> {
    let root: Value =
        serde_json::from_str(json).map_err(|e| format!("site database is not JSON: {e}"))?;
    let sites = root
        .get("sites")
        .and_then(Value::as_object)
        .ok_or("site database has no \"sites\" object")?;
    let engines = root.get("engines").and_then(Value::as_object);
    let mut out = Vec::with_capacity(sites.len());
    for (name, site) in sites {
        let mut merged: BTreeMap<String, Value> = BTreeMap::new();
        if let Some(engine) = site.get("engine").and_then(Value::as_str) {
            if let Some(tpl) = engines
                .and_then(|e| e.get(engine))
                .and_then(|e| e.get("site"))
                .and_then(Value::as_object)
            {
                merged.extend(tpl.iter().map(|(k, v)| (k.clone(), v.clone())));
            }
        }
        if let Some(obj) = site.as_object() {
            merged.extend(obj.iter().map(|(k, v)| (k.clone(), v.clone())));
        }
        let merged = Value::Object(merged.into_iter().collect());
        let subst = |t: &str| {
            t.replace(
                "{urlMain}",
                merged.get("urlMain").and_then(Value::as_str).unwrap_or(""),
            )
            .replace(
                "{urlSubpath}",
                merged
                    .get("urlSubpath")
                    .and_then(Value::as_str)
                    .unwrap_or(""),
            )
        };
        let Some(url) = merged.get("url").and_then(Value::as_str).map(subst) else {
            continue;
        };
        if !url.contains("{username}") {
            continue;
        }
        let check = match merged.get("checkType").and_then(Value::as_str) {
            Some("status_code") => CheckType::StatusCode,
            Some("response_url") => CheckType::ResponseUrl,
            _ => CheckType::Message,
        };
        let errors = merged
            .get("errors")
            .and_then(Value::as_object)
            .map(|o| {
                o.iter()
                    .filter_map(|(k, v)| v.as_str().map(|r| (k.clone(), r.to_string())))
                    .collect()
            })
            .unwrap_or_default();
        out.push(Site {
            name: name.clone(),
            url,
            probe_url: merged.get("urlProbe").and_then(Value::as_str).map(subst),
            check,
            presence: strings(&merged, "presenseStrs"),
            absence: strings(&merged, "absenceStrs"),
            errors,
            regex: merged
                .get("regexCheck")
                .and_then(Value::as_str)
                .map(str::to_string),
            tags: strings(&merged, "tags"),
            disabled: merged
                .get("disabled")
                .and_then(Value::as_bool)
                .unwrap_or(false),
            protection: strings(&merged, "protection"),
            ignore403: merged
                .get("ignore403")
                .and_then(Value::as_bool)
                .unwrap_or(false),
            method_supported: merged
                .get("requestMethod")
                .and_then(Value::as_str)
                .map_or(true, |m| m.eq_ignore_ascii_case("GET")),
            claimed: merged
                .get("usernameClaimed")
                .and_then(Value::as_str)
                .map(str::to_string),
            unclaimed: merged
                .get("usernameUnclaimed")
                .and_then(Value::as_str)
                .map(str::to_string),
        });
    }
    Ok(out)
}

/// Unreserved characters only (RFC 3986); everything else is percent-encoded, so a username can
/// never add path segments, query parameters or a new host to the template.
pub fn encode_username(u: &str) -> String {
    let mut s = String::with_capacity(u.len());
    for b in u.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'.' | b'_' | b'~') {
            s.push(b as char);
        } else {
            s.push_str(&format!("%{b:02X}"));
        }
    }
    s
}

/// Why this site is not probed at all, or `None` when it is.
pub fn skip_reason(site: &Site, username: &str, include_disabled: bool) -> Option<String> {
    if site.disabled && !include_disabled {
        return Some("disabled in the database".into());
    }
    if !site.method_supported {
        return Some("needs a non-GET request".into());
    }
    if !site.protection.is_empty() {
        return Some(format!(
            "bot protection ({}); not bypassed",
            site.protection.join(", ")
        ));
    }
    if let Some(re) = &site.regex {
        match regex::Regex::new(re) {
            Ok(r) if !r.is_match(username) => {
                return Some("username is not valid for this site".into())
            }
            Err(_) => return Some("site's username pattern is not supported".into()),
            _ => {}
        }
    }
    None
}

pub fn probe_url(site: &Site, username: &str) -> String {
    site.probe_url
        .as_deref()
        .unwrap_or(&site.url)
        .replace("{username}", &encode_username(username))
}

fn trim_url(u: &str) -> &str {
    u.split('#').next().unwrap_or(u).trim_end_matches('/')
}

/// Decide from one probe. Stricter than the database's own convention in one place: a `message`
/// check also needs a non-error status (2xx, or 403 when `ignore403`), so an error page whose text
/// lacks the site's "not found" string is not reported as a profile.
pub fn decide(site: &Site, requested: &str, p: &Probe) -> Outcome {
    for (needle, reason) in &site.errors {
        if p.body.contains(needle.as_str()) {
            return Outcome::Unknown(reason.clone());
        }
    }
    if p.status == 429 {
        return Outcome::Unknown("rate limited".into());
    }
    let ok_status = (200..300).contains(&p.status) || (p.status == 403 && site.ignore403);
    match site.check {
        CheckType::StatusCode => {
            if ok_status {
                Outcome::Found
            } else if p.status >= 500 {
                Outcome::Unknown(format!("server error {}", p.status))
            } else {
                Outcome::NotFound
            }
        }
        CheckType::Message => {
            if p.status >= 500 {
                return Outcome::Unknown(format!("server error {}", p.status));
            }
            if site.absence.iter().any(|a| p.body.contains(a.as_str())) {
                return Outcome::NotFound;
            }
            let present = site.presence.is_empty()
                || site.presence.iter().any(|s| p.body.contains(s.as_str()));
            if ok_status && present {
                Outcome::Found
            } else {
                Outcome::NotFound
            }
        }
        CheckType::ResponseUrl => {
            if !ok_status {
                return Outcome::NotFound;
            }
            match &p.final_url {
                Some(f) if trim_url(f) == trim_url(requested) => Outcome::Found,
                Some(_) => Outcome::NotFound,
                None => Outcome::Unknown("the transport did not report the final URL".into()),
            }
        }
    }
}

#[derive(Debug, Clone, serde::Serialize)]
pub struct Finding {
    pub site: String,
    pub url: String,
    pub outcome: &'static str,
    pub reason: Option<String>,
    pub tags: Vec<String>,
}

fn finding(site: &Site, url: String, o: Outcome) -> Finding {
    let (outcome, reason) = match o {
        Outcome::Found => ("found", None),
        Outcome::NotFound => ("not_found", None),
        Outcome::Unknown(r) => ("unknown", Some(r)),
    };
    Finding {
        site: site.name.clone(),
        url,
        outcome,
        reason,
        tags: site.tags.clone(),
    }
}

async fn fetch_probe(
    f: &crate::fetch::native::NativeFetcher,
    url: &str,
    timeout_ms: u64,
) -> Result<Probe, String> {
    use crate::fetch::{FetchBackend, FetchOptions};
    let opts = FetchOptions {
        follow_redirects: true,
        max_redirects: 5,
        timeout_ms,
        ..Default::default()
    };
    let r = f.fetch_with_metadata(url, &opts).await?;
    Ok(Probe {
        status: r.response.status,
        final_url: r.effective_url,
        body: String::from_utf8_lossy(&r.response.body).into_owned(),
    })
}

/// A name no one should hold: the entry's own unclaimed username when it has one, otherwise a
/// long fixed-prefix token. Used only to catch entries that report a profile for any name.
pub fn control_username(site: &Site, username: &str) -> String {
    match &site.unclaimed {
        Some(u) if u != username => u.clone(),
        _ => "wfcontrol0zq9xk4vd7".to_string(),
    }
}

/// Check `username` on every site, at most `concurrency` at a time. With `control`, a site that
/// reports `Found` is probed once more with a control username and demoted to `Unknown` if it
/// reports a profile there too: such an entry cannot tell present from absent today.
pub async fn run(
    sites: Vec<Site>,
    username: &str,
    include_disabled: bool,
    control: bool,
    concurrency: usize,
    timeout_ms: u64,
) -> Vec<Finding> {
    use crate::fetch::native::NativeFetcher;
    use std::sync::Arc;
    let fetcher = Arc::new(NativeFetcher::new());
    let gate = Arc::new(tokio::sync::Semaphore::new(concurrency.max(1)));
    let mut tasks = Vec::new();
    let mut out = Vec::new();
    for site in sites {
        let url = probe_url(&site, username);
        if let Some(reason) = skip_reason(&site, username, include_disabled) {
            out.push(finding(&site, url, Outcome::Unknown(reason)));
            continue;
        }
        let (fetcher, gate) = (fetcher.clone(), gate.clone());
        let uname = username.to_string();
        tasks.push(tokio::spawn(async move {
            let _permit = gate.acquire_owned().await.ok();
            let mut o = match fetch_probe(&fetcher, &url, timeout_ms).await {
                Ok(p) => decide(&site, &url, &p),
                Err(e) => Outcome::Unknown(format!("fetch failed: {e}")),
            };
            if control && o == Outcome::Found {
                let name = control_username(&site, &uname);
                if skip_reason(&site, &name, true).is_none() {
                    let curl = probe_url(&site, &name);
                    if let Ok(p) = fetch_probe(&fetcher, &curl, timeout_ms).await {
                        if decide(&site, &curl, &p) == Outcome::Found {
                            o = Outcome::Unknown(
                                "control username is also reported as found".into(),
                            );
                        }
                    }
                }
            }
            finding(&site, url, o)
        }));
    }
    for t in tasks {
        if let Ok(f) = t.await {
            out.push(f);
        }
    }
    out
}

/// Probe a site's own claimed (must be found) and unclaimed (must be missing) usernames.
/// `true` only when both answers match: the entry is then known to tell the two cases apart today.
pub async fn self_check(site: &Site, timeout_ms: u64) -> Result<bool, String> {
    use crate::fetch::native::NativeFetcher;
    let (Some(c), Some(u)) = (&site.claimed, &site.unclaimed) else {
        return Err("entry has no claimed/unclaimed pair".into());
    };
    if let Some(r) = skip_reason(site, c, false) {
        return Err(r);
    }
    let f = NativeFetcher::new();
    let (cu, uu) = (probe_url(site, c), probe_url(site, u));
    let cp = fetch_probe(&f, &cu, timeout_ms).await?;
    let up = fetch_probe(&f, &uu, timeout_ms).await?;
    Ok(decide(site, &cu, &cp) == Outcome::Found && decide(site, &uu, &up) == Outcome::NotFound)
}

#[cfg(test)]
mod tests {
    use super::*;

    const DB: &str = r#"{
      "engines": {"Forum": {"name":"Forum","site":{"checkType":"message","absenceStrs":["No such member"],"url":"{urlMain}{urlSubpath}/members/?username={username}"}}},
      "sites": {
        "Plain": {"url":"https://plain.test/{username}","urlMain":"https://plain.test","checkType":"status_code","tags":["coding"],"usernameClaimed":"alex","usernameUnclaimed":"zzzz"},
        "Msg": {"url":"https://msg.test/u/{username}","checkType":"message","presenseStrs":["profile-card"],"absenceStrs":["not found"],"errors":{"captcha":"Captcha"}},
        "Redir": {"url":"https://r.test/{username}","checkType":"response_url"},
        "Boards": {"engine":"Forum","urlMain":"https://boards.test","urlSubpath":"/forum"},
        "Prot": {"url":"https://p.test/{username}","protection":["cf_js_challenge"]},
        "Post": {"url":"https://q.test/{username}","requestMethod":"POST"},
        "Digits": {"url":"https://d.test/{username}","regexCheck":"^[0-9]+$"},
        "NoTemplate": {"url":"https://nt.test/fixed"}
      }}"#;

    fn site(name: &str) -> Site {
        parse_db(DB)
            .unwrap()
            .into_iter()
            .find(|s| s.name == name)
            .unwrap()
    }
    fn probe(status: u16, final_url: Option<&str>, body: &str) -> Probe {
        Probe {
            status,
            final_url: final_url.map(str::to_string),
            body: body.into(),
        }
    }

    #[test]
    fn parse_merges_engine_templates_and_drops_entries_without_a_username_slot() {
        let all = parse_db(DB).unwrap();
        assert!(all.iter().all(|s| s.name != "NoTemplate"));
        let b = site("Boards");
        assert_eq!(
            b.url,
            "https://boards.test/forum/members/?username={username}"
        );
        assert_eq!(b.check, CheckType::Message);
        assert_eq!(b.absence, vec!["No such member".to_string()]);
        assert!(parse_db("not json").is_err());
        assert!(parse_db("{}").is_err());
    }

    #[test]
    fn username_cannot_escape_its_slot() {
        assert_eq!(encode_username("a.b-c_d~e"), "a.b-c_d~e");
        assert_eq!(
            encode_username("x/../y?z=1#w@h"),
            "x%2F..%2Fy%3Fz%3D1%23w%40h"
        );
        assert_eq!(
            probe_url(&site("Plain"), "bad name/"),
            "https://plain.test/bad%20name%2F"
        );
    }

    #[test]
    fn status_code_check() {
        let s = site("Plain");
        assert_eq!(decide(&s, "u", &probe(200, None, "")), Outcome::Found);
        assert_eq!(decide(&s, "u", &probe(404, None, "")), Outcome::NotFound);
        assert!(matches!(
            decide(&s, "u", &probe(503, None, "")),
            Outcome::Unknown(_)
        ));
        assert!(matches!(
            decide(&s, "u", &probe(429, None, "")),
            Outcome::Unknown(_)
        ));
    }

    #[test]
    fn message_check_needs_presence_no_absence_and_a_good_status() {
        let s = site("Msg");
        assert_eq!(
            decide(&s, "u", &probe(200, None, "<div class=profile-card>")),
            Outcome::Found
        );
        assert_eq!(
            decide(&s, "u", &probe(200, None, "profile-card ... not found")),
            Outcome::NotFound,
            "absence wins"
        );
        assert_eq!(
            decide(&s, "u", &probe(200, None, "nothing")),
            Outcome::NotFound,
            "presence string required"
        );
        assert_eq!(
            decide(&s, "u", &probe(404, None, "profile-card")),
            Outcome::NotFound,
            "an error status is not a profile"
        );
        assert_eq!(
            decide(&s, "u", &probe(200, None, "captcha profile-card")),
            Outcome::Unknown("Captcha".into())
        );
    }

    #[test]
    fn response_url_check_needs_no_redirect() {
        let s = site("Redir");
        assert_eq!(
            decide(
                &s,
                "https://r.test/al",
                &probe(200, Some("https://r.test/al/"), "")
            ),
            Outcome::Found
        );
        assert_eq!(
            decide(
                &s,
                "https://r.test/al",
                &probe(200, Some("https://r.test/login"), "")
            ),
            Outcome::NotFound
        );
        assert!(matches!(
            decide(&s, "https://r.test/al", &probe(200, None, "")),
            Outcome::Unknown(_)
        ));
    }

    #[test]
    fn control_username_is_never_the_one_being_checked() {
        let s = site("Plain"); // unclaimed = zzzz
        assert_eq!(control_username(&s, "alex"), "zzzz");
        assert_ne!(control_username(&s, "zzzz"), "zzzz");
        assert!(control_username(&site("Msg"), "alex").starts_with("wfcontrol"));
    }

    #[test]
    fn protected_unsupported_disabled_and_invalid_names_are_skipped_not_probed() {
        assert!(skip_reason(&site("Prot"), "al", false)
            .unwrap()
            .contains("not bypassed"));
        assert!(skip_reason(&site("Post"), "al", false).is_some());
        assert!(skip_reason(&site("Digits"), "alex", false).is_some());
        assert!(skip_reason(&site("Digits"), "123", false).is_none());
        let mut d = site("Plain");
        d.disabled = true;
        assert!(skip_reason(&d, "al", false).is_some());
        assert!(skip_reason(&d, "al", true).is_none());
    }
}
