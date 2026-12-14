//! Unit tests for the security rule family.

use super::*;

use crate::seo_rules::{AssetProbe, Probes};

fn page(url: &str, html: &str, headers: &[(&str, &str)]) -> CrawledPage {
    CrawledPage {
        url: url.to_string(),
        status: 200,
        html: html.to_string(),
        headers: headers
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect(),
        ..Default::default()
    }
}

fn inputs(pages: Vec<CrawledPage>) -> SiteInputs {
    SiteInputs {
        start_url: pages.first().map(|p| p.url.clone()).unwrap_or_default(),
        pages,
        ..Default::default()
    }
}

/// Start-page findings for one page with no other pages.
fn start(url: &str, html: &str, headers: &[(&str, &str)]) -> Vec<Finding> {
    let i = inputs(vec![page(url, html, headers)]);
    page_checks(&i, &i.pages[0], true)
}

fn codes(findings: &[Finding]) -> Vec<&'static str> {
    findings.iter().map(|f| f.code).collect()
}

const GOOD_HEADERS: [(&str, &str); 6] = [
    ("strict-transport-security", "max-age=31536000"),
    ("content-security-policy", "default-src 'self'"),
    ("x-frame-options", "DENY"),
    ("x-content-type-options", "nosniff"),
    ("referrer-policy", "strict-origin-when-cross-origin"),
    ("permissions-policy", "geolocation=()"),
];

/// The good headers, with any header named in `extra` replaced by the `extra` value.
fn with_good(extra: &[(&'static str, &'static str)]) -> Vec<(&'static str, &'static str)> {
    let mut out: Vec<(&'static str, &'static str)> = GOOD_HEADERS
        .iter()
        .filter(|(k, _)| !extra.iter().any(|(e, _)| e == k))
        .copied()
        .collect();
    out.extend(extra.iter().copied());
    out
}

#[test]
fn coverage_pairs_are_unique_and_prefixed() {
    let mut seen = HashSet::new();
    for (id, code) in COVERAGE {
        assert!(seen.insert((*id, *code)), "duplicate pair {id}");
        assert!(
            ["SECURITY_", "INTEGRITY_", "LEGAL_", "ANALYTICS_"]
                .iter()
                .any(|p| code.starts_with(p)),
            "bad prefix on {code}"
        );
    }
}

#[test]
fn only_warn_and_fail_are_emitted() {
    let html = r#"<form action="http://x/a"><input type=password></form>
        <a href="https://other.example/" target="_blank">x</a>"#;
    let f = start(
        "http://site.example/",
        html,
        &[("set-cookie", "a=1; SameSite=None")],
    );
    assert!(!f.is_empty());
    assert!(f.iter().all(|f| f.severity != SignalSeverity::Pass));
}

#[test]
fn https_fails_on_http_pages_but_not_local_hosts() {
    assert!(codes(&start("http://site.example/", "", &[])).contains(&"SECURITY_HTTPS"));
    assert!(!codes(&start("https://site.example/", "", &GOOD_HEADERS)).contains(&"SECURITY_HTTPS"));
    assert!(!codes(&start("http://localhost:3000/", "", &[])).contains(&"SECURITY_HTTPS"));
}

#[test]
fn hsts_states() {
    let base = |v: Option<&str>| {
        let mut h = vec![("content-security-policy", "default-src 'self'")];
        if let Some(v) = v {
            h.push(("strict-transport-security", v));
        }
        start("https://site.example/", "", &h)
    };
    let has = |f: &[Finding]| f.iter().any(|f| f.code == "SECURITY_HSTS");
    assert!(has(&base(None)));
    assert!(has(&base(Some("includeSubDomains"))));
    assert!(has(&base(Some("max-age=0"))));
    assert!(has(&base(Some("max-age=86400"))));
    assert!(!has(&base(Some("max-age=31536000"))));
}

#[test]
fn csp_missing_report_only_and_weak() {
    let c = |h: &[(&str, &str)]| codes(&start("https://site.example/", "", h));
    assert!(c(&[]).contains(&"SECURITY_CSP_MISSING"));
    assert!(
        c(&[("content-security-policy-report-only", "default-src 'self'")])
            .contains(&"SECURITY_CSP_MISSING")
    );
    assert!(
        c(&[("content-security-policy", "script-src 'unsafe-inline'")])
            .contains(&"SECURITY_CSP_WEAK")
    );
    assert!(
        !c(&[("content-security-policy", "script-src 'self' 'nonce-abc'")])
            .contains(&"SECURITY_CSP_WEAK")
    );
    assert!(c(&[("content-security-policy", "script-src *")]).contains(&"SECURITY_CSP_WEAK"));
}

#[test]
fn x_frame_options_and_content_type() {
    let none = start("https://s.example/", "", &[]);
    assert!(codes(&none).contains(&"SECURITY_X_FRAME_OPTIONS"));
    assert!(codes(&none).contains(&"SECURITY_X_CONTENT_TYPE"));
    let ok = start("https://s.example/", "", &&with_good(&[]));
    assert!(!codes(&ok).contains(&"SECURITY_X_FRAME_OPTIONS"));
    assert!(!codes(&ok).contains(&"SECURITY_X_CONTENT_TYPE"));
    let bad = start(
        "https://s.example/",
        "",
        &&with_good(&[("x-frame-options", "ALLOWALL")]),
    );
    assert!(codes(&bad).contains(&"SECURITY_X_FRAME_OPTIONS"));
    let fa = start(
        "https://s.example/",
        "",
        &&with_good(&[
            ("x-frame-options", "ALLOWALL"),
            ("content-security-policy", "frame-ancestors 'none'"),
        ]),
    );
    assert!(!codes(&fa).contains(&"SECURITY_X_FRAME_OPTIONS"));
}

#[test]
fn referrer_policy_unsafe_url_and_permissions_policy() {
    let unsafe_ref = start(
        "https://s.example/",
        "",
        &with_good(&[("referrer-policy", "no-referrer, unsafe-url")]),
    );
    assert!(codes(&unsafe_ref).contains(&"SECURITY_REFERRER_POLICY"));
    let no_pp = [
        ("strict-transport-security", "max-age=31536000"),
        ("content-security-policy", "default-src 'self'"),
        ("x-frame-options", "DENY"),
        ("x-content-type-options", "nosniff"),
        ("referrer-policy", "strict-origin-when-cross-origin"),
    ];
    let missing = start("https://s.example/", "", &no_pp);
    let pp = missing
        .iter()
        .find(|f| f.code == "SECURITY_PERMISSIONS_POLICY");
    assert!(pp.is_some_and(|f| !f.penalized));
}

#[test]
fn mixed_content_and_protocol_relative() {
    let f = start(
        "https://s.example/",
        r#"<img src="http://cdn.example/a.png"><script src="//cdn.example/x.js"></script>"#,
        &GOOD_HEADERS,
    );
    assert!(codes(&f).contains(&"SECURITY_MIXED_CONTENT"));
    assert!(codes(&f).contains(&"SECURITY_PROTOCOL_RELATIVE"));
    let clean = start(
        "https://s.example/",
        r#"<link rel="canonical" href="http://old.example/"><img src="https://cdn.example/a.png">"#,
        &GOOD_HEADERS,
    );
    assert!(!codes(&clean).contains(&"SECURITY_MIXED_CONTENT"));
}

#[test]
fn form_actions_and_password_forms() {
    let on_https = start(
        "https://s.example/",
        r#"<form action="http://api.example/x"><input name=q></form>"#,
        &GOOD_HEADERS,
    );
    let form_fail = on_https.iter().find(|f| f.code == "SECURITY_FORM_HTTP");
    assert!(form_fail.is_some_and(|f| f.severity == SignalSeverity::Fail));

    let get_login = start(
        "https://s.example/",
        r#"<form method="get" action="/login"><input type="password" name="p"></form>"#,
        &GOOD_HEADERS,
    );
    assert!(codes(&get_login).contains(&"SECURITY_PASSWORD_FORM_GET"));
    let post_login = start(
        "https://s.example/",
        r#"<form method="post" action="/login"><input type="password" name="p"></form>"#,
        &GOOD_HEADERS,
    );
    assert!(!codes(&post_login).contains(&"SECURITY_PASSWORD_FORM_GET"));
    let http_login = start("http://s.example/", r#"<input type="password">"#, &[]);
    assert!(codes(&http_login).contains(&"SECURITY_PASSWORD_HTTP"));
    let https_login = start(
        "https://s.example/",
        r#"<input type="password">"#,
        &GOOD_HEADERS,
    );
    assert!(!codes(&https_login).contains(&"SECURITY_PASSWORD_HTTP"));
}

#[test]
fn form_captcha_requires_no_captcha_or_honeypot() {
    let bare = start(
        "https://s.example/",
        r#"<form id="contact"><textarea name="m"></textarea></form>"#,
        &GOOD_HEADERS,
    );
    assert!(codes(&bare).contains(&"SECURITY_FORM_CAPTCHA"));
    let covered = start(
        "https://s.example/",
        r#"<form id="contact"><textarea></textarea><div class="g-recaptcha"></div></form>"#,
        &GOOD_HEADERS,
    );
    assert!(!codes(&covered).contains(&"SECURITY_FORM_CAPTCHA"));
    let search = start(
        "https://s.example/",
        r#"<form id="search"><input type="email"></form>"#,
        &GOOD_HEADERS,
    );
    assert!(!codes(&search).contains(&"SECURITY_FORM_CAPTCHA"));
}

#[test]
fn paste_blocking_is_flagged() {
    let f = start(
        "https://s.example/",
        r#"<input type="text" onpaste="return false"><input type="text">"#,
        &GOOD_HEADERS,
    );
    assert!(codes(&f).contains(&"SECURITY_PASTE_BLOCKING"));
}

#[test]
fn sri_on_cross_origin_scripts() {
    let f = start(
        "https://s.example/",
        r#"<script src="https://cdn.example/x.js"></script>
           <script src="https://cdn.example/y.js" integrity="sha384-abc"></script>
           <script src="/local.js"></script>"#,
        &GOOD_HEADERS,
    );
    let sri = f.iter().find(|f| f.code == "SECURITY_SRI");
    assert!(sri.is_some_and(|f| f.message.contains("1 cross-origin")));
    let none = start(
        "https://s.example/",
        r#"<script src="/a.js"></script>"#,
        &GOOD_HEADERS,
    );
    assert!(!codes(&none).contains(&"SECURITY_SRI"));
}

#[test]
fn cookie_flags_and_lifetime() {
    let bad = start(
        "https://s.example/",
        "",
        &&with_good(&[("set-cookie", "sid=1; Path=/; SameSite=None")]),
    );
    let flags = bad.iter().find(|f| f.code == "SECURITY_COOKIE_FLAGS");
    assert!(flags.is_some_and(|f| f.severity == SignalSeverity::Fail));
    let good = start(
        "https://s.example/",
        "",
        &&with_good(&[("set-cookie", "sid=1; Secure; HttpOnly; SameSite=Lax")]),
    );
    assert!(!codes(&good).contains(&"SECURITY_COOKIE_FLAGS"));

    let now = 1_800_000_000;
    let long = ["a=1; Max-Age=63072000", "b=1; Max-Age=3600"];
    assert_eq!(cookie_lifetime_names(&long, now), vec!["a".to_string()]);
    let expires_far = ["c=1; Expires=Wed, 21 Oct 2099 07:28:00 GMT"];
    assert_eq!(
        cookie_lifetime_names(&expires_far, now),
        vec!["c".to_string()]
    );
    let expires_soon = ["d=1; Expires=Wed, 21 Oct 2027 07:28:00 GMT"];
    assert!(cookie_lifetime_names(&expires_soon, now).is_empty());
}

#[test]
fn days_from_civil_matches_known_dates() {
    assert_eq!(days_from_civil(1970, 1, 1), 0);
    assert_eq!(days_from_civil(2000, 3, 1), 11_017);
    assert_eq!(parse_http_date("Thu, 01 Jan 1970 00:00:10 GMT"), Some(10));
    assert_eq!(parse_http_date("garbage"), None);
}

#[test]
fn new_tab_opener_and_missing_noopener() {
    let f = start(
        "https://s.example/",
        r#"<a href="https://x.example/" target="_blank" rel="opener">a</a>
           <a href="https://y.example/" target="_blank">b</a>
           <a href="https://z.example/" target="_blank" rel="noopener">c</a>"#,
        &GOOD_HEADERS,
    );
    assert!(codes(&f).contains(&"SECURITY_NEW_TAB_OPENER"));
    let noopener = f.iter().find(|f| f.code == "SECURITY_EXTERNAL_BLANK_NOREL");
    assert!(noopener.is_some_and(|f| !f.penalized && f.message.starts_with("2 ")));
}

#[test]
fn leaked_secrets_are_masked() {
    let key = "AKIAIOSFODNN7EXAMPLE";
    let html = format!(r#"<script>const k = "{key}";</script>"#);
    let f = start("https://s.example/", &html, &GOOD_HEADERS);
    let leak = f.iter().find(|f| f.code == "SECURITY_LEAKED_SECRETS");
    assert!(leak.is_some_and(|f| f.severity == SignalSeverity::Fail));
    assert!(!f.iter().any(|f| f.message.contains(key)));
    let clean = start("https://s.example/", "<p>AKIA is a word</p>", &GOOD_HEADERS);
    assert!(!codes(&clean).contains(&"SECURITY_LEAKED_SECRETS"));
}

#[test]
fn token_storage_flags_token_keys() {
    let f = start(
        "https://s.example/",
        r#"<script>localStorage.setItem("access_token", t); localStorage.setItem("theme", "dark");</script>"#,
        &GOOD_HEADERS,
    );
    let ts = f.iter().find(|f| f.code == "SECURITY_TOKEN_STORAGE");
    assert!(ts.is_some_and(|f| f.message.contains("access_token") && !f.message.contains("theme")));
}

#[test]
fn obfuscated_inline_script_is_heuristic_and_unpenalised() {
    let payload = "\\x41".repeat(60);
    let body = format!(
        "<script>eval(atob('{payload}'));{}</script>",
        " ".repeat(1_000)
    );
    let f = start("https://s.example/", &body, &GOOD_HEADERS);
    let o = f.iter().find(|f| f.code == "INTEGRITY_OBFUSCATED_SCRIPT");
    assert!(o.is_some_and(|f| !f.penalized && f.message.contains("heuristic")));
    let small = start(
        "https://s.example/",
        "<script>eval(x)</script>",
        &GOOD_HEADERS,
    );
    assert!(!codes(&small).contains(&"INTEGRITY_OBFUSCATED_SCRIPT"));
}

#[test]
fn csp_blocks_own_resources() {
    let f = start(
        "https://s.example/",
        r#"<script src="https://vendor.example/a.js"></script>
           <script src="https://www.allowed.example/b.js"></script>"#,
        &&with_good(&[(
            "content-security-policy",
            "script-src 'self' https://*.allowed.example",
        )]),
    );
    let blocked = f.iter().find(|f| f.code == "SECURITY_CSP_BLOCKS_RESOURCES");
    assert!(blocked.is_some_and(
        |f| f.message.contains("vendor.example") && !f.message.contains("allowed.example")
    ));
}

#[test]
fn third_party_trackers_are_listed_unpenalised() {
    let f = start(
        "https://s.example/",
        r#"<script src="https://www.googletagmanager.com/gtm.js?id=GTM-ABC"></script>"#,
        &GOOD_HEADERS,
    );
    let t = f.iter().find(|f| f.code == "SECURITY_THIRD_PARTY_TRACKERS");
    assert!(t.is_some_and(|f| !f.penalized));
}

#[test]
fn duplicate_tags_and_consent_mode() {
    let dup = start(
        "https://s.example/",
        r#"<script src="https://www.googletagmanager.com/gtm.js?id=GTM-AAA1"></script>
           <script src="https://www.googletagmanager.com/gtm.js?id=GTM-AAA1"></script>"#,
        &GOOD_HEADERS,
    );
    assert!(codes(&dup).contains(&"ANALYTICS_DUPLICATE_TAGS"));
    let single = start(
        "https://s.example/",
        r#"<script src="https://www.googletagmanager.com/gtag/js?id=G-ABC1234"></script>
           <script>gtag('config', 'G-ABC1234');</script>"#,
        &GOOD_HEADERS,
    );
    assert!(!codes(&single).contains(&"ANALYTICS_DUPLICATE_TAGS"));
    assert!(codes(&single).contains(&"ANALYTICS_CONSENT_MODE"));
    let consent = start(
        "https://s.example/",
        r#"<script>gtag('consent','default',{ad_user_data:'denied',ad_personalization:'denied'});</script>
           <script src="https://www.googletagmanager.com/gtag/js"></script>"#,
        &GOOD_HEADERS,
    );
    assert!(!codes(&consent).contains(&"ANALYTICS_CONSENT_MODE"));
}

#[test]
fn cookie_consent_heuristic() {
    let tracked = start(
        "https://s.example/",
        r#"<script src="https://www.googletagmanager.com/gtag/js"></script>"#,
        &GOOD_HEADERS,
    );
    assert!(codes(&tracked).contains(&"LEGAL_COOKIE_CONSENT"));
    let banner = start(
        "https://s.example/",
        r#"<script src="https://cdn.cookiebot.com/x.js"></script><script src="https://www.googletagmanager.com/gtag/js"></script>"#,
        &GOOD_HEADERS,
    );
    assert!(!codes(&banner).contains(&"LEGAL_COOKIE_CONSENT"));
}

#[test]
fn version_disclosure_and_http_root() {
    let i = inputs(vec![page(
        "https://s.example/",
        "",
        &[("server", "nginx/1.18.0"), ("x-powered-by", "Express")],
    )]);
    let f = site_checks(&i);
    assert_eq!(
        f.iter()
            .filter(|f| f.code == "SECURITY_VERSION_DISCLOSURE")
            .count(),
        1
    );

    let redirect = Probe {
        url: "http://s.example/".into(),
        status: 301,
        headers: vec![("Location".into(), "https://s.example/".into())],
        body: String::new(),
    };
    assert!(http_root_finding(&redirect).is_none());
    let served = Probe {
        status: 200,
        ..redirect.clone()
    };
    assert!(http_root_finding(&served).is_some_and(|f| f.severity == SignalSeverity::Fail));
}

#[test]
fn security_txt_and_exposed_files() {
    let missing = Probe {
        url: "https://s.example/.well-known/security.txt".into(),
        status: 404,
        ..Default::default()
    };
    assert!(security_txt_finding(&missing).is_some());
    let good = Probe {
        status: 200,
        body: "Contact: mailto:a@b.example\nExpires: 2099-01-01T00:00:00Z\n".into(),
        ..missing.clone()
    };
    assert!(security_txt_finding(&good).is_none());

    let git = Probe {
        url: "https://s.example/.git/HEAD".into(),
        status: 200,
        body: "ref: refs/heads/main\n".into(),
        ..Default::default()
    };
    assert!(exposed_file_finding(&git).is_some_and(|f| f.severity == SignalSeverity::Fail));
    let spa = Probe {
        url: "https://s.example/.env".into(),
        status: 200,
        body: "<!doctype html>".into(),
        ..Default::default()
    };
    assert!(exposed_file_finding(&spa).is_none());
    let env = Probe {
        url: "https://s.example/.env".into(),
        status: 200,
        body: "DB_HOST=db\n".into(),
        ..Default::default()
    };
    assert!(exposed_file_finding(&env).is_some());
}

#[test]
fn legal_links_and_orphans() {
    let mut home = page("https://s.example/", "", &[]);
    home.analysis.links = vec![crate::seo::Link {
        href: "/privacy".into(),
        text: "Privacy".into(),
        internal: true,
    }];
    let about = page("https://s.example/about", "", &[]);
    let i = inputs(vec![home, about]);
    let f = site_checks(&i);
    assert!(!f.iter().any(|f| f.code == "LEGAL_PRIVACY_POLICY"));
    assert!(f.iter().any(|f| f.code == "LEGAL_TERMS_OF_SERVICE"));
    let orphan = f.iter().find(|f| f.code == "INTEGRITY_ORPHAN_PAGE");
    assert!(orphan.is_some_and(|f| f.url.as_deref() == Some("https://s.example/about")));
}

#[test]
fn probes_are_read_without_panicking_on_empty_input() {
    let i = SiteInputs {
        probes: Probes {
            assets: vec![AssetProbe {
                kind: AssetKind::Script,
                probe: Probe {
                    url: "https://s.example/a.js".into(),
                    status: 200,
                    body: "localStorage.setItem('jwt', x)".into(),
                    ..Default::default()
                },
            }],
            ..Default::default()
        },
        ..Default::default()
    };
    assert!(page_checks(&i, &CrawledPage::default(), true)
        .iter()
        .all(|f| f.severity != SignalSeverity::Pass));
    // The only site-level note allowed is the threat-list notice (no list was given).
    assert!(site_checks(&i)
        .iter()
        .all(|f| f.code == "INTEGRITY_THREAT_LIST_NOT_PROVIDED"));
}
