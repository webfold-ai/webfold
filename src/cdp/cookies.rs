//! A real cookie jar: `Set-Cookie` parsing, RFC 6265 domain/path/secure/expiry matching, the
//! Cookie header, and the Network / Storage cookie methods. Each browser context owns one jar.

use super::*;

#[derive(Clone, Debug, PartialEq)]
pub(super) struct Cookie {
    pub name: String,
    pub value: String,
    /// Lower-case host; for domain cookies it keeps the leading dot (`.example.com`).
    pub domain: String,
    pub path: String,
    /// Seconds since the epoch; `-1` for a session cookie.
    pub expires: f64,
    pub http_only: bool,
    pub secure: bool,
    pub same_site: Option<String>,
}

fn now_secs() -> f64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs_f64())
        .unwrap_or(0.0)
}

/// `(scheme, host, path)` of an http(s) URL, host lower-cased and without port.
pub(super) fn url_parts(url: &str) -> Option<(String, String, String)> {
    let (scheme, rest) = url.split_once("://")?;
    let end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    let authority = &rest[..end];
    let host_port = authority.rsplit_once('@').map_or(authority, |(_, h)| h);
    let host = if host_port.starts_with('[') {
        host_port
            .split(']')
            .next()
            .map_or("", |h| h.trim_start_matches('['))
    } else {
        host_port.split(':').next().unwrap_or("")
    };
    let path_q = &rest[end..];
    let path = path_q.split(['?', '#']).next().unwrap_or("");
    Some((
        scheme.to_ascii_lowercase(),
        host.to_ascii_lowercase(),
        if path.is_empty() {
            "/".to_string()
        } else {
            path.to_string()
        },
    ))
}

fn default_path(request_path: &str) -> String {
    match request_path.rfind('/') {
        Some(0) | None => "/".to_string(),
        Some(i) => request_path[..i].to_string(),
    }
}

fn is_secure_context(scheme: &str, host: &str) -> bool {
    scheme == "https" || host == "localhost" || host == "127.0.0.1" || host == "::1"
}

impl Cookie {
    pub(super) fn domain_matches(&self, host: &str) -> bool {
        if let Some(d) = self.domain.strip_prefix('.') {
            host == d || host.ends_with(&format!(".{d}"))
        } else {
            host == self.domain
        }
    }

    fn path_matches(&self, request_path: &str) -> bool {
        request_path == self.path
            || (request_path.starts_with(&self.path)
                && (self.path.ends_with('/') || request_path[self.path.len()..].starts_with('/')))
    }

    fn expired(&self) -> bool {
        self.expires >= 0.0 && self.expires <= now_secs()
    }

    /// Does this cookie accompany a request to `url`?
    pub(super) fn applies_to(&self, url: &str) -> bool {
        let Some((scheme, host, path)) = url_parts(url) else {
            return false;
        };
        !self.expired()
            && self.domain_matches(&host)
            && self.path_matches(&path)
            && (!self.secure || is_secure_context(&scheme, &host))
    }

    pub(super) fn to_json(&self) -> Value {
        let mut v = json!({
            "name": self.name,
            "value": self.value,
            "domain": self.domain,
            "path": self.path,
            "expires": self.expires,
            "size": self.name.len() + self.value.len(),
            "httpOnly": self.http_only,
            "secure": self.secure,
            "session": self.expires < 0.0,
            "priority": "Medium",
            "sameParty": false,
            "sourceScheme": if self.secure { "Secure" } else { "NonSecure" },
            "sourcePort": if self.secure { 443 } else { 80 },
        });
        if let Some(s) = &self.same_site {
            v["sameSite"] = json!(s);
        }
        v
    }
}

/// Parse an `Expires=` date (`Wdy, DD Mon YYYY HH:MM:SS GMT`) to epoch seconds.
fn parse_http_date(s: &str) -> Option<f64> {
    let parts: Vec<&str> = s
        .split(|c: char| c == ' ' || c == ',' || c == '-')
        .filter(|p| !p.is_empty())
        .collect();
    // [Wdy, DD, Mon, YYYY, HH:MM:SS, GMT]
    let (d, mon, y, t) = match parts.as_slice() {
        [_, d, mon, y, t, ..] => (d, mon, y, t),
        _ => return None,
    };
    let months = [
        "jan", "feb", "mar", "apr", "may", "jun", "jul", "aug", "sep", "oct", "nov", "dec",
    ];
    let m = months
        .iter()
        .position(|x| mon.to_ascii_lowercase().starts_with(x))? as i64
        + 1;
    let mut year: i64 = y.parse().ok()?;
    if year < 100 {
        year += if year < 70 { 2000 } else { 1900 };
    }
    let day: i64 = d.parse().ok()?;
    let mut hms = t.split(':').map(|x| x.parse::<i64>().ok());
    let (hh, mm, ss) = (hms.next()??, hms.next()??, hms.next()??);
    // days from civil (Howard Hinnant)
    let yy = if m <= 2 { year - 1 } else { year };
    let era = yy.div_euclid(400);
    let yoe = yy - era * 400;
    let doy = (153 * (m + if m > 2 { -3 } else { 9 }) + 2) / 5 + day - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146_097 + doe - 719_468;
    Some((days * 86_400 + hh * 3600 + mm * 60 + ss) as f64)
}

/// Parse one `Set-Cookie` header received for `request_url`. `None` for a malformed header or a
/// cookie the origin may not set (a `Domain` that does not cover the host). A cookie that is
/// already expired (`Max-Age<=0`) comes back with `expires` in the past: the caller removes it.
pub(super) fn parse_set_cookie(header: &str, request_url: &str) -> Option<Cookie> {
    let (_, host, req_path) = url_parts(request_url)?;
    let mut parts = header.split(';');
    let (name, value) = parts.next()?.split_once('=')?;
    let name = name.trim();
    if name.is_empty() {
        return None;
    }
    let mut c = Cookie {
        name: name.to_string(),
        value: value.trim().to_string(),
        domain: host.clone(),
        path: default_path(&req_path),
        expires: -1.0,
        http_only: false,
        secure: false,
        same_site: None,
    };
    let mut max_age: Option<f64> = None;
    for attr in parts {
        let (k, v) = attr
            .split_once('=')
            .map_or((attr.trim(), ""), |(k, v)| (k.trim(), v.trim()));
        match k.to_ascii_lowercase().as_str() {
            "domain" => {
                let d = v.trim_start_matches('.').to_ascii_lowercase();
                if d.is_empty() || !(host == d || host.ends_with(&format!(".{d}"))) {
                    return None;
                }
                c.domain = format!(".{d}");
            }
            "path" if v.starts_with('/') => c.path = v.to_string(),
            "expires" => {
                if let Some(t) = parse_http_date(v) {
                    c.expires = t;
                }
            }
            "max-age" => max_age = v.parse::<f64>().ok(),
            "secure" => c.secure = true,
            "httponly" => c.http_only = true,
            "samesite" => {
                c.same_site = match v.to_ascii_lowercase().as_str() {
                    "strict" => Some("Strict".into()),
                    "lax" => Some("Lax".into()),
                    "none" => Some("None".into()),
                    _ => None,
                }
            }
            _ => {}
        }
    }
    if let Some(m) = max_age {
        c.expires = if m <= 0.0 { 0.0 } else { now_secs() + m };
    }
    Some(c)
}

/// One browser context's cookies.
#[derive(Default, Clone, PartialEq)]
pub(super) struct CookieJar {
    cookies: Vec<Cookie>,
}

impl CookieJar {
    /// Insert or replace (same name, domain and path); an expired cookie removes its match.
    pub(super) fn set(&mut self, c: Cookie) {
        self.cookies
            .retain(|x| !(x.name == c.name && x.domain == c.domain && x.path == c.path));
        if !c.expired() {
            self.cookies.push(c);
        }
    }

    /// Bring `self` in line with what one holder changed: `mine` against the `base` it started from. Cookies it added or
    /// changed are set and ones it removed are deleted; cookies other holders changed in the meantime stay.
    pub(super) fn apply_delta(&mut self, base: &CookieJar, mine: &CookieJar) {
        let key = |c: &Cookie| (c.name.clone(), c.domain.clone(), c.path.clone());
        for c in &mine.cookies {
            if !base.cookies.iter().any(|b| b == c) {
                self.set(c.clone());
            }
        }
        for b in &base.cookies {
            if !mine.cookies.iter().any(|m| key(m) == key(b)) {
                let k = key(b);
                self.cookies.retain(|x| key(x) != k);
            }
        }
    }

    pub(super) fn all(&self) -> Vec<Cookie> {
        self.cookies
            .iter()
            .filter(|c| !c.expired())
            .cloned()
            .collect()
    }

    pub(super) fn for_url(&self, url: &str) -> Vec<Cookie> {
        let mut v: Vec<Cookie> = self
            .cookies
            .iter()
            .filter(|c| c.applies_to(url))
            .cloned()
            .collect();
        // longer paths first, then older first (insertion order), per RFC 6265 5.4
        v.sort_by(|a, b| b.path.len().cmp(&a.path.len()));
        v
    }

    /// The `Cookie:` header value for a request to `url`.
    pub(super) fn header_for(&self, url: &str) -> Option<String> {
        let v = self.for_url(url);
        (!v.is_empty()).then(|| {
            v.iter()
                .map(|c| format!("{}={}", c.name, c.value))
                .collect::<Vec<_>>()
                .join("; ")
        })
    }

    /// What `document.cookie` shows for `url`: applicable, non-HttpOnly cookies.
    pub(super) fn document_visible(&self, url: &str) -> Vec<(String, String)> {
        self.for_url(url)
            .into_iter()
            .filter(|c| !c.http_only)
            .map(|c| (c.name, c.value))
            .collect()
    }

    pub(super) fn delete_matching(
        &mut self,
        name: &str,
        url: Option<&str>,
        domain: Option<&str>,
        path: Option<&str>,
    ) -> usize {
        let before = self.cookies.len();
        self.cookies.retain(|c| {
            let hit = c.name == name
                && url.map_or(true, |u| c.applies_to(u))
                && domain.map_or(true, |d| {
                    let d = d.to_ascii_lowercase();
                    c.domain == d || c.domain == format!(".{}", d.trim_start_matches('.'))
                })
                && path.map_or(true, |p| c.path == p);
            !hit
        });
        before - self.cookies.len()
    }

    pub(super) fn clear(&mut self) {
        self.cookies.clear();
    }
}

/// Build a cookie from a CDP `CookieParam`.
pub(super) fn cookie_from_param(p: &Value) -> Result<Cookie, (i64, String)> {
    let name = p["name"]
        .as_str()
        .filter(|n| !n.is_empty())
        .ok_or((-32602, "Invalid cookie fields".to_string()))?;
    let value = p["value"]
        .as_str()
        .ok_or((-32602, "Invalid cookie fields".to_string()))?;
    let url_parts_ = p["url"].as_str().and_then(url_parts);
    let domain = match (p["domain"].as_str().filter(|d| !d.is_empty()), &url_parts_) {
        (Some(d), _) => d.to_ascii_lowercase(),
        (None, Some((_, host, _))) => host.clone(),
        (None, None) => {
            return Err((
                -32602,
                "At least one of the url and domain needs to be specified".to_string(),
            ))
        }
    };
    let path = p["path"]
        .as_str()
        .filter(|s| !s.is_empty())
        .map(ToString::to_string)
        .or_else(|| url_parts_.as_ref().map(|(_, _, path)| default_path(path)))
        .unwrap_or_else(|| "/".to_string());
    let secure = p["secure"].as_bool().unwrap_or_else(|| {
        url_parts_.as_ref().is_some_and(|(s, _, _)| s == "https") && p["domain"].is_null()
    });
    Ok(Cookie {
        name: name.to_string(),
        value: value.to_string(),
        domain,
        path,
        expires: p["expires"].as_f64().filter(|e| *e > 0.0).unwrap_or(-1.0),
        http_only: p["httpOnly"].as_bool().unwrap_or(false),
        secure,
        same_site: p["sameSite"].as_str().map(ToString::to_string),
    })
}

fn jar_of<'a>(
    session: &'a mut Session,
    params: &Value,
) -> Result<&'a mut CookieJar, (i64, String)> {
    let ctx = match params["browserContextId"].as_str() {
        Some(c) => c.to_string(),
        None => target_id(session)
            .ok()
            .map(|id| session.context_of(id))
            .unwrap_or_else(|| "default".to_string()),
    };
    session
        .contexts
        .get_mut(&ctx)
        .map(|c| &mut c.cookies)
        .ok_or((-32602, "Failed to find browser context with id".to_string()))
}

pub(super) async fn network_get_cookies(
    session: &mut Session,
    params: &Value,
) -> Result<Value, (i64, String)> {
    let urls: Vec<String> = match params["urls"].as_array() {
        Some(a) => a
            .iter()
            .filter_map(|u| u.as_str().map(ToString::to_string))
            .collect(),
        None => match target_id(session) {
            Ok(id) => vec![session_url(session, id).await],
            Err(_) => Vec::new(),
        },
    };
    let jar = jar_of(session, params)?;
    let mut out: Vec<Cookie> = Vec::new();
    for u in &urls {
        for c in jar.for_url(u) {
            if !out.contains(&c) {
                out.push(c);
            }
        }
    }
    Ok(json!({"cookies": out.iter().map(Cookie::to_json).collect::<Vec<_>>()}))
}

pub(super) fn network_get_all_cookies(
    session: &mut Session,
    params: &Value,
) -> Result<Value, (i64, String)> {
    let jar = jar_of(session, params)?;
    Ok(json!({"cookies": jar.all().iter().map(Cookie::to_json).collect::<Vec<_>>()}))
}

/// Store a cookie a page or client sets for `origin_url`, unless the cookie rules exclude it
/// (`held::cookie_verdict`): a SameSite=None cookie without Secure, or a Secure cookie from an
/// insecure origin. Returns the verdict, `0` when stored.
pub(super) fn set_checked(jar: &mut CookieJar, c: Cookie, origin_url: &str) -> u8 {
    let same_site_none = c.same_site.as_deref() == Some("None");
    let verdict = held::cookie_verdict(
        c.secure,
        same_site_none,
        origin_url.is_empty() || held::origin_is_secure(origin_url),
    );
    if verdict == 0 {
        jar.set(c);
    }
    verdict
}

pub(super) fn network_set_cookie(
    session: &mut Session,
    params: &Value,
) -> Result<Value, (i64, String)> {
    let c = cookie_from_param(params)?;
    let origin = params["url"].as_str().unwrap_or("").to_string();
    let stored = set_checked(jar_of(session, params)?, c, &origin) == 0;
    Ok(json!({"success": stored}))
}

pub(super) fn network_set_cookies(
    session: &mut Session,
    params: &Value,
) -> Result<Value, (i64, String)> {
    let list = params["cookies"]
        .as_array()
        .ok_or((-32602, "missing cookies".to_string()))?;
    // all-or-nothing, like Chrome: one invalid cookie rejects the batch
    // Each `CookieParam` carries its own `url`: the cookie rules are checked against it.
    let parsed: Vec<(Cookie, String)> = list
        .iter()
        .map(|p| {
            Ok((
                cookie_from_param(p)?,
                p["url"].as_str().unwrap_or("").to_string(),
            ))
        })
        .collect::<Result<_, (i64, String)>>()?;
    let jar = jar_of(session, params)?;
    for (c, origin) in parsed {
        set_checked(jar, c, &origin);
    }
    Ok(empty())
}

pub(super) fn network_delete_cookies(
    session: &mut Session,
    params: &Value,
) -> Result<Value, (i64, String)> {
    let name = params["name"]
        .as_str()
        .ok_or((-32602, "missing name".to_string()))?
        .to_string();
    let url = params["url"].as_str().map(ToString::to_string);
    let domain = params["domain"].as_str().map(ToString::to_string);
    let path = params["path"].as_str().map(ToString::to_string);
    if url.is_none() && domain.is_none() {
        return Err((
            -32602,
            "At least one of the url and domain needs to be specified".to_string(),
        ));
    }
    jar_of(session, params)?.delete_matching(
        &name,
        url.as_deref(),
        domain.as_deref(),
        path.as_deref(),
    );
    Ok(empty())
}

pub(super) fn network_clear_cookies(
    session: &mut Session,
    params: &Value,
) -> Result<Value, (i64, String)> {
    jar_of(session, params)?.clear();
    Ok(empty())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn set_cookie_attributes_and_matching() {
        let url = "https://app.example.com/a/b/page";
        let c = parse_set_cookie(
            "sid=1; Domain=example.com; Path=/a; Secure; HttpOnly; SameSite=Lax",
            url,
        )
        .unwrap();
        assert_eq!((c.domain.as_str(), c.path.as_str()), (".example.com", "/a"));
        assert!(c.secure && c.http_only && c.same_site.as_deref() == Some("Lax"));
        assert!(c.applies_to("https://x.example.com/a/z"));
        assert!(c.applies_to("https://example.com/a"));
        assert!(
            !c.applies_to("https://example.com/abc"),
            "path prefix needs a segment boundary"
        );
        assert!(!c.applies_to("https://evil.com/a"));
        assert!(
            !c.applies_to("http://x.example.com/a/z"),
            "Secure needs https"
        );
        // a Domain that does not cover the request host is rejected
        assert!(parse_set_cookie("a=b; Domain=other.com", url).is_none());
        // host-only default and default path
        let h = parse_set_cookie("k=v", url).unwrap();
        assert_eq!(
            (h.domain.as_str(), h.path.as_str()),
            ("app.example.com", "/a/b")
        );
        assert!(
            !h.applies_to("https://x.app.example.com/a/b/c"),
            "host-only cookie"
        );
    }

    #[test]
    fn expiry_and_deletion() {
        let url = "http://127.0.0.1:1/";
        let mut jar = CookieJar::default();
        jar.set(parse_set_cookie("a=1; Max-Age=3600", url).unwrap());
        jar.set(parse_set_cookie("b=2; Expires=Thu, 01 Jan 1970 00:00:10 GMT", url).unwrap());
        assert_eq!(jar.header_for(url).as_deref(), Some("a=1"));
        jar.set(parse_set_cookie("a=; Max-Age=0", url).unwrap());
        assert!(jar.header_for(url).is_none());
        assert_eq!(parse_http_date("Thu, 01 Jan 1970 00:00:10 GMT"), Some(10.0));
        assert_eq!(
            parse_http_date("Sun, 06 Nov 1994 08:49:37 GMT"),
            Some(784_111_777.0)
        );
    }
}
