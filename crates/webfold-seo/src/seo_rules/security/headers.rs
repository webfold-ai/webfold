//! Response-header checks for the start page (HSTS, CSP, framing, referrer,
//! permissions, COOP) and cookie checks (flags and lifetime), plus the CSP parser.

use super::*;

// ---------------------------------------------------------------------------------------------
// Cookies
// ---------------------------------------------------------------------------------------------

pub(super) struct CookieAttrs {
    pub(super) name: String,
    pub(super) secure: bool,
    pub(super) httponly: bool,
    pub(super) samesite: Option<String>,
    pub(super) max_age: Option<i64>,
    pub(super) expires: Option<i64>,
}

pub(super) fn parse_cookie(line: &str) -> Option<CookieAttrs> {
    let mut parts = line.split(';');
    let (name, _) = parts.next()?.split_once('=')?;
    let name = name.trim();
    if name.is_empty() {
        return None;
    }
    let mut cookie = CookieAttrs {
        name: name.to_string(),
        secure: false,
        httponly: false,
        samesite: None,
        max_age: None,
        expires: None,
    };
    for part in parts {
        let (key, value) = part.split_once('=').unwrap_or((part, ""));
        let key = key.trim().to_ascii_lowercase();
        let value = value.trim();
        match key.as_str() {
            "secure" => cookie.secure = true,
            "httponly" => cookie.httponly = true,
            "samesite" => cookie.samesite = Some(value.to_ascii_lowercase()),
            "max-age" => cookie.max_age = value.parse::<i64>().ok(),
            "expires" => cookie.expires = parse_http_date(value),
            _ => {}
        }
    }
    Some(cookie)
}

pub(super) fn set_cookie_lines(page: &CrawledPage) -> Vec<CookieAttrs> {
    page.headers
        .iter()
        .filter(|(k, _)| k.eq_ignore_ascii_case("set-cookie"))
        .filter_map(|(_, v)| parse_cookie(v))
        .collect()
}

pub(super) fn cookie_findings(page: &CrawledPage, https: bool, url: Option<&str>) -> Vec<Finding> {
    let cookies = set_cookie_lines(page);
    let mut out = Vec::new();
    if cookies.is_empty() {
        return out;
    }
    let mut samesite_none = Vec::new();
    let mut no_secure = Vec::new();
    let mut no_httponly = Vec::new();
    let mut no_samesite = Vec::new();
    for c in &cookies {
        let none = c.samesite.as_deref() == Some("none");
        if none && !c.secure {
            samesite_none.push(c.name.clone());
        } else if https && !c.secure {
            no_secure.push(c.name.clone());
        }
        if !c.httponly {
            no_httponly.push(c.name.clone());
        }
        if c.samesite.is_none() {
            no_samesite.push(c.name.clone());
        }
    }
    let mut problems = Vec::new();
    if !samesite_none.is_empty() {
        problems.push(format!(
            "SameSite=None without Secure: {}",
            list(&samesite_none)
        ));
    }
    if !no_secure.is_empty() {
        problems.push(format!("missing Secure: {}", list(&no_secure)));
    }
    if !no_httponly.is_empty() {
        problems.push(format!("missing HttpOnly: {}", list(&no_httponly)));
    }
    if !no_samesite.is_empty() {
        problems.push(format!("missing SameSite: {}", list(&no_samesite)));
    }
    if !problems.is_empty() {
        let severity = if samesite_none.is_empty() {
            SignalSeverity::Warn
        } else {
            SignalSeverity::Fail
        };
        out.push(finding(
            "security",
            "SECURITY_COOKIE_FLAGS",
            severity,
            format!("Cookie flags: {}", problems.join("; ")),
            url,
            true,
        ));
    }
    let now = unix_now();
    let long = cookie_lifetime_names(&page_cookie_lines(page), now);
    if !long.is_empty() {
        out.push(finding(
            "security",
            "SECURITY_COOKIE_LIFETIME",
            SignalSeverity::Warn,
            format!("Cookies outlive the 400-day browser cap: {}", list(&long)),
            url,
            true,
        ));
    }
    out
}

pub(super) fn page_cookie_lines(page: &CrawledPage) -> Vec<&str> {
    page.headers
        .iter()
        .filter(|(k, _)| k.eq_ignore_ascii_case("set-cookie"))
        .map(|(_, v)| v.as_str())
        .collect()
}

/// Names of cookies whose Max-Age, or else Expires, runs past the 400-day cap at `now`.
pub(super) fn cookie_lifetime_names(lines: &[&str], now: i64) -> Vec<String> {
    lines
        .iter()
        .filter_map(|line| parse_cookie(line))
        .filter(|c| match (c.max_age, c.expires) {
            (Some(max_age), _) => max_age > COOKIE_MAX_LIFETIME_SECS,
            (None, Some(expires)) => expires - now > COOKIE_MAX_LIFETIME_SECS,
            (None, None) => false,
        })
        .map(|c| c.name)
        .collect()
}

pub(super) fn unix_now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .ok()
        .and_then(|d| i64::try_from(d.as_secs()).ok())
        .unwrap_or(0)
}

/// Parses an RFC 1123 or RFC 850 style date ("Wed, 21 Oct 2026 07:28:00 GMT") to Unix seconds.
pub(super) fn parse_http_date(s: &str) -> Option<i64> {
    const MONTHS: [&str; 12] = [
        "jan", "feb", "mar", "apr", "may", "jun", "jul", "aug", "sep", "oct", "nov", "dec",
    ];
    let (mut day, mut month, mut year, mut time) = (None, None, None, None);
    for tok in s.split(|c: char| c.is_whitespace() || c == '-' || c == ',') {
        if tok.is_empty() {
            continue;
        }
        let t = tok.to_ascii_lowercase();
        if t.contains(':') {
            let parts: Vec<i64> = t.split(':').filter_map(|p| p.parse().ok()).collect();
            if parts.len() == 3 {
                time = Some((parts[0], parts[1], parts[2]));
            }
        } else if let Some(idx) = MONTHS.iter().position(|m| t.starts_with(m)) {
            month = Some(idx as i64 + 1);
        } else if let Ok(n) = t.parse::<i64>() {
            if n >= 100 {
                year = Some(n);
            } else if day.is_none() {
                day = Some(n);
            }
        }
    }
    let (day, month, year) = (day?, month?, year?);
    let (h, m, sec) = time?;
    Some(days_from_civil(year, month, day) * 86_400 + h * 3_600 + m * 60 + sec)
}

/// Days since 1970-01-01 for a proleptic Gregorian date.
pub(super) fn days_from_civil(year: i64, month: i64, day: i64) -> i64 {
    let y = if month <= 2 { year - 1 } else { year };
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = y - era * 400;
    let mp = (month + 9) % 12;
    let doy = (153 * mp + 2) / 5 + day - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

// ---------------------------------------------------------------------------------------------
// Start-page headers
// ---------------------------------------------------------------------------------------------

pub(super) fn start_header_findings(
    page: &CrawledPage,
    https: bool,
    url: Option<&str>,
) -> Vec<Finding> {
    let mut out = Vec::new();
    let headers = &page.headers;
    let warn = |code: &'static str, msg: String, penalized: bool| {
        finding("security", code, SignalSeverity::Warn, msg, url, penalized)
    };

    // HSTS: only meaningful over HTTPS.
    if https {
        match header_of(headers, "strict-transport-security") {
            None => out.push(warn(
                "SECURITY_HSTS",
                "Missing Strict-Transport-Security header (add max-age=31536000)".into(),
                true,
            )),
            Some(value) => {
                let max_age = value.split(';').map(str::trim).find_map(|d| {
                    d.to_ascii_lowercase()
                        .strip_prefix("max-age=")
                        .map(str::to_string)
                });
                match max_age.as_deref().map(str::parse::<u64>) {
                    Some(Ok(0)) => out.push(warn(
                        "SECURITY_HSTS",
                        "HSTS disabled: max-age=0 tells browsers to stop enforcing HTTPS".into(),
                        true,
                    )),
                    Some(Ok(age)) if age < HSTS_MIN_MAX_AGE => out.push(warn(
                        "SECURITY_HSTS",
                        format!(
                            "HSTS max-age too short ({} days, below six months)",
                            age / 86_400
                        ),
                        true,
                    )),
                    Some(Ok(_)) => {}
                    _ => out.push(warn(
                        "SECURITY_HSTS",
                        "Malformed HSTS header: no valid max-age directive".into(),
                        true,
                    )),
                }
            }
        }
    }

    // Content-Security-Policy.
    let enforced = header_of(headers, "content-security-policy");
    match (
        enforced,
        header_of(headers, "content-security-policy-report-only"),
    ) {
        (None, None) => out.push(warn(
            "SECURITY_CSP_MISSING",
            "No Content-Security-Policy header".into(),
            true,
        )),
        (None, Some(_)) => out.push(warn(
            "SECURITY_CSP_MISSING",
            "CSP in report-only mode (not enforced)".into(),
            true,
        )),
        (Some(policy), _) => {
            let dirs = csp_directives(policy);
            let problems = csp_weak_problems(&dirs);
            if !problems.is_empty() {
                out.push(warn("SECURITY_CSP_WEAK", problems.join("; "), true));
            }
            if !dirs.iter().any(|(n, _)| n == "require-trusted-types-for") {
                out.push(warn(
                    "SECURITY_TRUSTED_TYPES",
                    "CSP does not require Trusted Types (require-trusted-types-for)".into(),
                    false,
                ));
            }
        }
    }

    // Clickjacking. A valid X-Frame-Options or a CSP frame-ancestors both count.
    let frame_ancestors = enforced.is_some_and(|p| has_directive(p, "frame-ancestors"));
    match header_of(headers, "x-frame-options") {
        None if !frame_ancestors => out.push(warn(
            "SECURITY_X_FRAME_OPTIONS",
            "Missing X-Frame-Options header and no CSP frame-ancestors".into(),
            true,
        )),
        None => {}
        Some(value) => {
            let values: HashSet<String> = value
                .split(',')
                .map(|v| v.trim().to_ascii_lowercase())
                .filter(|v| !v.is_empty())
                .collect();
            let valid =
                values.len() == 1 && (values.contains("deny") || values.contains("sameorigin"));
            if !valid && !frame_ancestors {
                let msg = if values.contains("allow-from") {
                    "ALLOW-FROM is deprecated: use CSP frame-ancestors instead".to_string()
                } else {
                    format!(
                        "Unrecognised X-Frame-Options value: {} (browsers ignore it)",
                        short(value, MESSAGE_VALUE_CHARS)
                    )
                };
                out.push(warn("SECURITY_X_FRAME_OPTIONS", msg, true));
            }
        }
    }

    match header_of(headers, "x-content-type-options") {
        None => out.push(warn(
            "SECURITY_X_CONTENT_TYPE",
            "Missing X-Content-Type-Options header (add nosniff)".into(),
            true,
        )),
        Some(v) if !v.trim().eq_ignore_ascii_case("nosniff") => out.push(warn(
            "SECURITY_X_CONTENT_TYPE",
            format!(
                "X-Content-Type-Options has unexpected value: {}",
                short(v, MESSAGE_VALUE_CHARS)
            ),
            true,
        )),
        Some(_) => {}
    }

    match header_of(headers, "referrer-policy") {
        None => out.push(warn(
            "SECURITY_REFERRER_POLICY",
            "No Referrer-Policy header".into(),
            true,
        )),
        Some(v) => {
            let unsafe_url = v
                .split(',')
                .any(|t| t.trim().eq_ignore_ascii_case("unsafe-url"));
            if unsafe_url {
                out.push(warn(
                    "SECURITY_REFERRER_POLICY",
                    "Referrer-Policy includes unsafe-url, which leaks full URLs cross-origin"
                        .into(),
                    true,
                ));
            }
        }
    }

    if header_of(headers, "permissions-policy").is_none() {
        let msg = if header_of(headers, "feature-policy").is_some() {
            "Using deprecated Feature-Policy header: migrate to Permissions-Policy".to_string()
        } else {
            "No Permissions-Policy header".to_string()
        };
        out.push(warn("SECURITY_PERMISSIONS_POLICY", msg, false));
    }

    if header_of(headers, "cross-origin-opener-policy").is_none() {
        out.push(warn(
            "SECURITY_COOP",
            "No Cross-Origin-Opener-Policy header".into(),
            false,
        ));
    }
    out
}

/// A CSP directive list as (lowercase name, source tokens). The first occurrence of a name wins.
pub(super) fn csp_directives(policy: &str) -> Vec<(String, Vec<String>)> {
    let mut out: Vec<(String, Vec<String>)> = Vec::new();
    for part in policy.split(';').take(256) {
        let mut tokens = part.split_ascii_whitespace();
        let Some(name) = tokens.next() else { continue };
        let name = name.to_ascii_lowercase();
        if out.iter().any(|(n, _)| *n == name) {
            continue;
        }
        out.push((name, tokens.map(str::to_string).collect()));
    }
    out
}

/// The sources governing `primary`, falling back to `default-src`.
pub(super) fn effective<'a>(
    dirs: &'a [(String, Vec<String>)],
    primary: &str,
) -> Option<&'a [String]> {
    dirs.iter()
        .find(|(n, _)| n == primary)
        .or_else(|| dirs.iter().find(|(n, _)| n == "default-src"))
        .map(|(_, s)| s.as_slice())
}

pub(super) fn csp_weak_problems(dirs: &[(String, Vec<String>)]) -> Vec<String> {
    let mut problems = Vec::new();
    match effective(dirs, "script-src") {
        None => problems.push("CSP has no script-src or default-src directive".to_string()),
        Some(sources) => {
            if sources.iter().any(|s| s == "'unsafe-eval'") {
                problems.push("CSP allows 'unsafe-eval' for scripts".to_string());
            }
            let constrained = sources.iter().any(|s| {
                s.starts_with("'nonce-")
                    || s.starts_with("'sha256-")
                    || s.starts_with("'sha384-")
                    || s.starts_with("'sha512-")
                    || s == "'strict-dynamic'"
            });
            if sources.iter().any(|s| s == "'unsafe-inline'") && !constrained {
                problems
                    .push("CSP allows 'unsafe-inline' scripts with no nonce or hash".to_string());
            }
            if sources
                .iter()
                .any(|s| s == "*" || s.starts_with("*:") || s.ends_with("://*"))
            {
                problems.push("CSP script sources include a bare wildcard".to_string());
            }
        }
    }
    problems
}

/// Whether a source expression admits an absolute cross-origin URL.
pub(super) fn source_allows(
    sources: &[String],
    page_host: &str,
    page_scheme: &str,
    abs: &str,
) -> bool {
    let res_scheme = scheme_of(abs);
    let res_host_full = host_of(abs);
    let res_host = strip_port(&res_host_full);
    let page_host = strip_port(page_host);
    sources.iter().any(|src| {
        let s = src.as_str();
        if s.starts_with('\'') {
            return s == "'self'" && res_host == page_host && res_scheme == page_scheme;
        }
        if s == "*" {
            return res_scheme == "http" || res_scheme == "https";
        }
        if let Some(scheme) = s.strip_suffix(':') {
            return !s.contains('/') && res_scheme == scheme.to_ascii_lowercase();
        }
        let (scheme_part, rest) = match s.split_once("://") {
            Some((sc, r)) => (Some(sc.to_ascii_lowercase()), r),
            None => (None, s),
        };
        if scheme_part.is_some_and(|sc| sc != res_scheme) {
            return false;
        }
        let host_part = strip_port(rest.split('/').next().unwrap_or("")).to_ascii_lowercase();
        match host_part.strip_prefix("*.") {
            Some(suffix) => {
                res_host.len() > suffix.len() && res_host.ends_with(&format!(".{suffix}"))
            }
            None => res_host == host_part,
        }
    })
}

/// Cross-origin script and stylesheet hosts that the page's own CSP does not admit.
pub(super) fn csp_blocked_hosts(
    policy: &str,
    page_url: &str,
    resources: &[Resource],
) -> Vec<String> {
    let dirs = csp_directives(policy);
    let scripts = effective(&dirs, "script-src");
    let styles = effective(&dirs, "style-src");
    let strict = scripts.is_some_and(|s| s.iter().any(|t| t == "'strict-dynamic'"));
    let page_host_full = host_of(page_url);
    let page_host = strip_port(&page_host_full);
    let page_scheme = scheme_of(page_url);
    let mut blocked = BTreeSet::new();
    for r in resources {
        let sources = match r.kind {
            Kind::Script if strict => continue,
            Kind::Script => scripts,
            Kind::Style => styles,
            Kind::Other => continue,
        };
        let Some(sources) = sources else { continue };
        let Some(abs) = resolve(page_url, &r.url) else {
            continue;
        };
        if !cross_origin(page_host, &abs) {
            continue;
        }
        if r.nonce && sources.iter().any(|s| s.starts_with("'nonce-")) {
            continue;
        }
        if !source_allows(sources, page_host, &page_scheme, &abs) {
            blocked.insert(strip_port(&host_of(&abs)).to_string());
        }
    }
    blocked.into_iter().collect()
}
