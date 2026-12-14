//! Security rule family. Covers transport, security headers, cookies, forms, mixed content,
//! subresource integrity, exposed files, leaked credentials, and a few legal and analytics
//! checks. Every check reads data the audit already holds: crawled HTML and headers, the start
//! page's scripts, and the probes (`/.well-known/security.txt`, the http:// root, the exposed
//! path list). Nothing here makes a request.
//!
//! Heuristic checks say so in their message and are not penalised. Incumbent ids that need a
//! TLS handshake, active probing, a rendered DOM, a second user-agent fetch or external
//! reputation data are not listed in `COVERAGE`.

use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::time::{SystemTime, UNIX_EPOCH};

use super::{finding, header_of, info, AssetKind, Probe};
use crate::crawl_plan::{host_of, normalize, resolve};
use crate::seo::SignalSeverity;
use crate::seo_audit::{CrawledPage, Finding, SiteInputs};

pub mod aliases;
mod api;
mod api_probes;
mod console;
mod coverage;
#[cfg(test)]
mod defect_tests;
mod headers;
mod integrity;
mod legal;
mod markup;
mod meta;
mod redirects;
#[cfg(test)]
mod tests;
pub mod threat_list;
mod tls;

use api::api_findings;
use api_probes::{admin_path_findings, graphql_mutation_findings};
use console::{console_error_finding, deprecation_finding};
use integrity::{
    brand_findings, chrome_outlier_findings, cloaking_findings, doorway_findings,
    fake_auth_overlay_finding, kit_signature_finding, template_findings,
};
use legal::subprocessor_findings;
use redirects::{http_url_findings, open_redirect_findings};
use tls::tls_findings;

use headers::*;
use markup::*;

pub use coverage::COVERAGE;
/// HSTS max-age below this (six months, in seconds) is reported as too short.
const HSTS_MIN_MAX_AGE: u64 = 15_768_000;
/// Cookie lifetimes beyond the 400-day browser cap.
const COOKIE_MAX_LIFETIME_SECS: i64 = 400 * 86_400;
/// Upper bound on markup elements parsed from one page.
const MAX_ELEMS: usize = 60_000;
/// Upper bound on matches inspected for one pattern in one text.
const MAX_MATCHES: usize = 1_000;
/// Longest cookie or header value echoed into a message.
const MESSAGE_VALUE_CHARS: usize = 120;

/// Resource-loading elements whose `rel` values make the browser fetch something.
const FETCH_RELS: [&str; 6] = [
    "stylesheet",
    "modulepreload",
    "preload",
    "prefetch",
    "manifest",
    "icon",
];

/// Response headers that advertise a software version.
const VERSION_HEADERS: [(&str, &str); 5] = [
    ("server", "Server"),
    ("x-powered-by", "X-Powered-By"),
    ("x-aspnet-version", "X-AspNet-Version"),
    ("x-aspnetmvc-version", "X-AspNetMvc-Version"),
    ("x-generator", "X-Generator"),
];

/// Hosts that are known to run tracking (partial list, heuristic).
const TRACKER_HOSTS: [&str; 19] = [
    "google-analytics.com",
    "googletagmanager.com",
    "doubleclick.net",
    "facebook.net",
    "hotjar.com",
    "clarity.ms",
    "bat.bing.com",
    "analytics.tiktok.com",
    "snap.licdn.com",
    "px.ads.linkedin.com",
    "criteo.com",
    "mixpanel.com",
    "segment.com",
    "amplitude.com",
    "heap.io",
    "fullstory.com",
    "crazyegg.com",
    "mouseflow.com",
    "static.hotjar.com",
];

/// Markup that shows a page loads tracking code, for the consent heuristic.
const TRACKER_MARKERS: [&str; 8] = [
    "googletagmanager.com",
    "google-analytics.com",
    "gtag(",
    "connect.facebook.net",
    "static.hotjar.com",
    "clarity.ms",
    "doubleclick.net",
    "fbq(",
];

/// Consent platforms and banner markers, for the consent heuristic.
const CONSENT_MARKERS: [&str; 15] = [
    "cookiebot",
    "onetrust",
    "usercentrics",
    "cookieyes",
    "iubenda",
    "didomi",
    "osano",
    "termly",
    "trustarc",
    "axeptio",
    "complianz",
    "klaro",
    "sourcepoint",
    "quantcast choice",
    "cookie-consent",
];

/// Captcha providers loaded anywhere on a page.
const CAPTCHA_PROVIDERS: [&str; 4] = [
    "google.com/recaptcha",
    "recaptcha/api",
    "hcaptcha.com",
    "challenges.cloudflare.com",
];

/// Words in a form's markup that mark it as a login, search or checkout form.
const EXCLUDED_FORM_WORDS: [&str; 7] = [
    "search", "login", "signin", "sign-in", "admin", "checkout", "cart",
];

/// Words in a form's markup that mark it as a public submission form.
const PUBLIC_FORM_WORDS: [&str; 14] = [
    "contact",
    "comment",
    "feedback",
    "newsletter",
    "subscribe",
    "register",
    "signup",
    "sign-up",
    "inquiry",
    "enquiry",
    "request",
    "support",
    "message",
    "email",
];

/// Key-name fragments that suggest an auth token written to web storage.
const TOKEN_KEY_WORDS: [&str; 5] = ["token", "jwt", "auth", "bearer", "refresh"];

/// Literal secret prefixes: (kind, prefix, minimum tail length, allowed tail bytes).
const SECRET_RULES: [(&str, &str, usize, fn(u8) -> bool); 9] = [
    ("AWS access key ID", "AKIA", 16, is_upper_or_digit),
    ("AWS access key ID", "ASIA", 16, is_upper_or_digit),
    ("GitHub token", "ghp_", 36, is_alnum),
    ("GitHub token", "gho_", 36, is_alnum),
    (
        "GitHub fine-grained token",
        "github_pat_",
        22,
        is_token_byte,
    ),
    ("Stripe live secret key", "sk_live_", 16, is_alnum),
    ("Stripe live restricted key", "rk_live_", 16, is_alnum),
    ("Slack token", "xoxb-", 10, is_token_byte),
    ("Slack token", "xoxp-", 10, is_token_byte),
];

type Attrs = Vec<(String, String)>;

/// Run the page-level checks for one crawled page.
pub fn page_checks(inputs: &SiteInputs, page: &CrawledPage, is_start: bool) -> Vec<Finding> {
    let mut out = Vec::new();
    let url = Some(page.url.as_str());
    let scheme = scheme_of(&page.url);
    let page_host = host_of(&page.url);
    let public = !is_local_host(&page_host);
    let doc = Doc::parse(&page.html);
    let forms = forms(&doc);
    let resources = resources(&doc);

    // Transport.
    if scheme != "https" && public {
        out.push(finding(
            "security",
            "SECURITY_HTTPS",
            SignalSeverity::Fail,
            format!("Page not served over HTTPS ({scheme}:)"),
            url,
            true,
        ));
    }
    if scheme == "http" && public && password_field_count(&doc) > 0 {
        out.push(finding(
            "security",
            "SECURITY_PASSWORD_HTTP",
            SignalSeverity::Fail,
            "Login form (password field) served over plain HTTP",
            url,
            true,
        ));
    }
    if scheme == "https" {
        let mixed: Vec<String> = resources
            .iter()
            .filter(|r| starts_with_ci(&r.url, "http://"))
            .map(|r| format!("{} {}", r.tag, r.url))
            .collect();
        if !mixed.is_empty() {
            out.push(finding(
                "security",
                "SECURITY_MIXED_CONTENT",
                SignalSeverity::Fail,
                format!(
                    "{} HTTP resource(s) on HTTPS page: {}",
                    mixed.len(),
                    list(&mixed)
                ),
                url,
                true,
            ));
        }
    }
    let relative: Vec<String> = resources
        .iter()
        .filter(|r| r.url.starts_with("//"))
        .map(|r| format!("{} {}", r.tag, r.url))
        .collect();
    if !relative.is_empty() {
        out.push(finding(
            "security",
            "SECURITY_PROTOCOL_RELATIVE",
            SignalSeverity::Warn,
            format!(
                "{} protocol-relative URL(s): {}",
                relative.len(),
                list(&relative)
            ),
            url,
            true,
        ));
    }

    // Forms.
    let http_actions = http_form_actions(&forms);
    if !http_actions.is_empty() {
        let (severity, lead) = if scheme == "https" {
            (SignalSeverity::Fail, "submit to HTTP over an HTTPS page")
        } else {
            (SignalSeverity::Warn, "submit to HTTP")
        };
        out.push(finding(
            "security",
            "SECURITY_FORM_HTTP",
            severity,
            format!(
                "{} form action(s) {lead}: {}",
                http_actions.len(),
                list(&http_actions)
            ),
            url,
            true,
        ));
    }
    if scheme == "http" && public && http_actions.is_empty() && password_field_count(&doc) == 0 {
        let with_forms = forms.len();
        if with_forms > 0 {
            out.push(finding(
                "security",
                "SECURITY_FORM_HTTP",
                SignalSeverity::Warn,
                format!("{with_forms} form(s) on a page served over plain HTTP (form data is sent unencrypted)"),
                url,
                true,
            ));
        }
    }
    out.extend(password_form_findings(&forms, url));
    out.extend(captcha_finding(&doc, &forms, url));
    out.extend(paste_finding(&doc, url));
    out.extend(brand_findings(page, &doc, url));
    out.extend(kit_signature_finding(&doc, url));
    let layout =
        crate::seo_rules::page_index(inputs, page).and_then(|i| inputs.probes.layout.get(i));
    out.extend(fake_auth_overlay_finding(page, layout, &doc, url));
    out.extend(console_error_finding(inputs, page, url));
    out.extend(deprecation_finding(inputs, page, url));
    if let Some(list) = &inputs.probes.threat_list {
        out.extend(threat_list::page_findings(list, page));
    }

    // Subresources.
    let sri: Vec<String> = resources
        .iter()
        .filter(|r| r.kind != Kind::Other && !r.integrity)
        .filter(|r| resolve(&page.url, &r.url).is_some_and(|abs| cross_origin(&page_host, &abs)))
        .map(|r| format!("{} {}", r.tag, r.url))
        .collect();
    if !sri.is_empty() {
        out.push(finding(
            "security",
            "SECURITY_SRI",
            SignalSeverity::Warn,
            format!(
                "{} cross-origin resource(s) without Subresource Integrity: {}",
                sri.len(),
                list(&sri)
            ),
            url,
            true,
        ));
    }
    out.extend(third_party_tracker_finding(
        &resources, &page.url, &page_host, url,
    ));

    // Cookies set by this page.
    out.extend(cookie_findings(page, scheme == "https", url));

    // Links that open new tabs.
    out.extend(new_tab_findings(&doc, &page.url, &page_host, url));

    // Scripts: inline ones always, the start page's external scripts too.
    let mut scripts: Vec<(&str, &str)> = doc
        .elems
        .iter()
        .filter(|e| e.name == "script" && attr(&attrs(&e.raw), "src").is_none())
        .map(|e| (page.url.as_str(), e.body.as_str()))
        .collect();
    if is_start {
        scripts.extend(
            inputs
                .probes
                .assets
                .iter()
                .filter(|a| a.kind == AssetKind::Script && (200..300).contains(&a.probe.status))
                .map(|a| (a.probe.url.as_str(), a.probe.body.as_str())),
        );
    }
    out.extend(token_storage_finding(&scripts, url));
    out.extend(obfuscated_script_finding(&scripts, url));
    out.extend(meta::generator_version_finding(&doc, url));
    out.extend(meta::tag_manager_observed(page));
    out.extend(leaked_secret_findings(page, is_start, inputs, url));

    // Consent and analytics heuristics.
    out.extend(consent_finding(page, &doc.lower, url));
    out.extend(consent_mode_finding(&doc.lower, url));
    out.extend(duplicate_tag_finding(&doc, url));

    // Headers. Skipped when the page was not fetched at all. The start page gets the full set; every
    // other page gets the per-page policy checks (HSTS, CSP, nosniff), which are judged per response.
    if page.status != 0 {
        let all = start_header_findings(page, scheme == "https", url);
        if is_start {
            out.extend(all);
        } else {
            out.extend(
                all.into_iter()
                    .filter(|f| PER_PAGE_HEADER_CODES.contains(&f.code)),
            );
        }
    }

    // CSP that governs this page: does it block resources the page loads?
    if let Some(policy) = header_of(&page.headers, "content-security-policy") {
        let blocked = csp_blocked_hosts(policy, &page.url, &resources);
        if !blocked.is_empty() {
            out.push(finding(
                "security",
                "SECURITY_CSP_BLOCKS_RESOURCES",
                SignalSeverity::Warn,
                format!(
                    "The page's CSP blocks {} cross-origin host(s) it loads: {} (approximate: matched against the CSP header only)",
                    blocked.len(),
                    blocked.join(", ")
                ),
                url,
                true,
            ));
        }
    }

    out
}

/// Run the site-level checks.
pub fn site_checks(inputs: &SiteInputs) -> Vec<Finding> {
    let mut out = Vec::new();
    if let Some(probe) = &inputs.probes.http_root {
        out.extend(http_root_finding(probe));
    }
    out.extend(version_disclosure_findings(inputs));
    out.extend(supabase_rls_finding(inputs));
    if let Some(probe) = &inputs.probes.security_txt {
        out.extend(security_txt_finding(probe));
    }
    for probe in &inputs.probes.exposed {
        out.extend(exposed_file_finding(probe));
    }
    out.extend(legal_findings(inputs));
    out.extend(orphan_findings(inputs));
    out.extend(tls_findings(inputs));
    out.extend(api_findings(inputs));
    if inputs.probes.threat_list.is_none() {
        out.push(info(
            "security",
            "INTEGRITY_THREAT_LIST_NOT_PROVIDED",
            "The known-malicious URL check did not run: no threat list was given (--threat-list FILE)",
            None,
        ));
    }
    out.extend(graphql_mutation_findings(inputs));
    out.extend(admin_path_findings(inputs));
    out.extend(open_redirect_findings(inputs));
    out.extend(http_url_findings(inputs));
    out.extend(cloaking_findings(inputs));
    out.extend(chrome_outlier_findings(inputs));
    out.extend(template_findings(inputs));
    out.extend(doorway_findings(inputs));
    out.extend(subprocessor_findings(inputs));
    out
}

// ---------------------------------------------------------------------------------------------
// Forms, paste, captcha
// ---------------------------------------------------------------------------------------------

fn form_label(f: &Form, index: usize) -> String {
    for key in ["id", "name", "action"] {
        if let Some(v) = attr(&f.attrs, key).filter(|v| !v.is_empty()) {
            return format!("{key} {}", short(v, 80));
        }
    }
    format!("form {}", index + 1)
}

/// Enabled password inputs anywhere on the page, including ones outside a `<form>`.
fn password_field_count(doc: &Doc) -> usize {
    doc.elems
        .iter()
        .filter(|e| e.name == "input")
        .filter(|e| {
            attr(&attrs(&e.raw), "type").is_some_and(|t| t.eq_ignore_ascii_case("password"))
        })
        .count()
}

fn http_form_actions(forms: &[Form]) -> Vec<String> {
    let mut out = Vec::new();
    for f in forms {
        if let Some(a) = attr(&f.attrs, "action").filter(|a| starts_with_ci(a, "http://")) {
            out.push(format!("form action {}", short(a, 120)));
        }
        for c in &f.controls {
            if let Some(a) = attr(c, "formaction").filter(|a| starts_with_ci(a, "http://")) {
                out.push(format!("formaction {}", short(a, 120)));
            }
        }
    }
    out
}

/// Password forms whose data travels in the query string, or that have no method and no action.
fn password_form_findings(forms: &[Form], url: Option<&str>) -> Vec<Finding> {
    let mut fails = Vec::new();
    let mut warns = Vec::new();
    for (index, f) in forms.iter().enumerate() {
        if f.password_inputs == 0 {
            continue;
        }
        let form_method = attr(&f.attrs, "method").map(str::to_ascii_lowercase);
        let action = attr(&f.attrs, "action").unwrap_or("");
        let real_action = !action.is_empty()
            && action != "#"
            && !action.to_ascii_lowercase().starts_with("javascript:");
        let candidates: Vec<Option<String>> = if f.controls.is_empty() {
            vec![form_method.clone()]
        } else {
            f.controls
                .iter()
                .map(|c| {
                    attr(c, "formmethod")
                        .map(str::to_ascii_lowercase)
                        .or_else(|| form_method.clone())
                })
                .collect()
        };
        let by_get = candidates.iter().any(|m| match m {
            Some(m) => m != "post" && m != "dialog",
            None => real_action,
        });
        if by_get {
            fails.push(form_label(f, index));
        } else if candidates.iter().all(Option::is_none)
            && !real_action
            && !f.attrs.iter().any(|(k, _)| k == "onsubmit")
        {
            warns.push(form_label(f, index));
        }
    }
    let mut out = Vec::new();
    if !fails.is_empty() {
        out.push(finding(
            "security",
            "SECURITY_PASSWORD_FORM_GET",
            SignalSeverity::Fail,
            format!(
                "{} form(s) with a password field submit by GET: {}",
                fails.len(),
                list(&fails)
            ),
            url,
            true,
        ));
    }
    if !warns.is_empty() {
        out.push(finding(
            "security",
            "SECURITY_PASSWORD_FORM_GET",
            SignalSeverity::Warn,
            format!(
                "{} password form(s) with no method and no usable action (script-driven, no fallback): {}",
                warns.len(),
                list(&warns)
            ),
            url,
            true,
        ));
    }
    out
}

/// Public forms (contact, comment, sign-up and similar) with no CAPTCHA and no honeypot.
fn captcha_finding(doc: &Doc, forms: &[Form], url: Option<&str>) -> Option<Finding> {
    let page_has_captcha = CAPTCHA_PROVIDERS.iter().any(|p| doc.lower.contains(p));
    let mut missing = Vec::new();
    for (index, f) in forms.iter().enumerate() {
        if f.password_inputs > 0 {
            continue;
        }
        let descriptor = ["id", "class", "name", "action"]
            .iter()
            .filter_map(|k| attr(&f.attrs, k))
            .collect::<Vec<_>>()
            .join(" ")
            .to_ascii_lowercase();
        if EXCLUDED_FORM_WORDS.iter().any(|w| descriptor.contains(w)) {
            continue;
        }
        let public = PUBLIC_FORM_WORDS.iter().any(|w| descriptor.contains(w))
            || f.textareas > 0
            || f.email_inputs > 0;
        if !public {
            continue;
        }
        let has_captcha =
            page_has_captcha || f.inner.contains("captcha") || f.inner.contains("turnstile");
        let honeypot = f.inner.contains("honeypot");
        if !has_captcha && !honeypot {
            missing.push(form_label(f, index));
        }
    }
    if missing.is_empty() {
        return None;
    }
    Some(finding(
        "security",
        "SECURITY_FORM_CAPTCHA",
        SignalSeverity::Warn,
        format!(
            "{} public form(s) without CAPTCHA: {}",
            missing.len(),
            list(&missing)
        ),
        url,
        true,
    ))
}

/// Text inputs and textareas whose paste handler calls preventDefault or returns false.
fn paste_finding(doc: &Doc, url: Option<&str>) -> Option<Finding> {
    const NON_TEXT: [&str; 10] = [
        "hidden", "submit", "button", "checkbox", "radio", "file", "image", "reset", "range",
        "color",
    ];
    let mut count = 0usize;
    for e in &doc.elems {
        let is_input = e.name == "input";
        if !is_input && e.name != "textarea" {
            continue;
        }
        let a = attrs(&e.raw);
        if is_input
            && attr(&a, "type").is_some_and(|t| NON_TEXT.contains(&t.to_ascii_lowercase().as_str()))
        {
            continue;
        }
        let blocks = attr(&a, "onpaste").is_some_and(|h| {
            let h = h.to_ascii_lowercase();
            h.contains("preventdefault") || h.contains("return false")
        });
        if blocks {
            count += 1;
        }
    }
    (count > 0).then(|| {
        finding(
            "security",
            "SECURITY_PASTE_BLOCKING",
            SignalSeverity::Warn,
            format!("{count} input field(s) block pasting"),
            url,
            true,
        )
    })
}

// ---------------------------------------------------------------------------------------------
// Links, trackers, scripts, secrets
// ---------------------------------------------------------------------------------------------

fn new_tab_findings(doc: &Doc, page_url: &str, page_host: &str, url: Option<&str>) -> Vec<Finding> {
    let mut opener = Vec::new();
    let mut no_rel = Vec::new();
    for e in doc.elems.iter().filter(|e| e.name == "a") {
        let a = attrs(&e.raw);
        if !attr(&a, "target").is_some_and(|t| t.eq_ignore_ascii_case("_blank")) {
            continue;
        }
        let Some(href) = attr(&a, "href").and_then(|h| resolve(page_url, h)) else {
            continue;
        };
        if !cross_origin(page_host, &href) {
            continue;
        }
        let rel = attr(&a, "rel").unwrap_or("").to_ascii_lowercase();
        let tokens: Vec<&str> = rel.split_ascii_whitespace().collect();
        let isolated = tokens.contains(&"noopener") || tokens.contains(&"noreferrer");
        if tokens.contains(&"opener") && !isolated {
            opener.push(short(&href, 120));
        }
        if !isolated {
            no_rel.push(short(&href, 120));
        }
    }
    let mut out = Vec::new();
    if !opener.is_empty() {
        out.push(finding(
            "security",
            "SECURITY_NEW_TAB_OPENER",
            SignalSeverity::Warn,
            format!(
                "{} external target=_blank link(s) set rel=\"opener\" without noopener: {}",
                opener.len(),
                list(&opener)
            ),
            url,
            true,
        ));
    }
    if !no_rel.is_empty() {
        out.push(finding(
            "security",
            "SECURITY_EXTERNAL_BLANK_NOREL",
            SignalSeverity::Warn,
            format!(
                "{} external target=_blank link(s) without noopener or noreferrer: {}",
                no_rel.len(),
                list(&no_rel)
            ),
            url,
            false,
        ));
    }
    out
}

fn third_party_tracker_finding(
    resources: &[Resource],
    page_url: &str,
    page_host: &str,
    url: Option<&str>,
) -> Option<Finding> {
    let mut hits: BTreeSet<String> = BTreeSet::new();
    for r in resources
        .iter()
        .filter(|r| matches!(r.tag, "script" | "iframe" | "img"))
    {
        let Some(abs) = resolve(page_url, &r.url) else {
            continue;
        };
        if !cross_origin(page_host, &abs) {
            continue;
        }
        let host = strip_port(&host_of(&abs)).to_string();
        let known = TRACKER_HOSTS
            .iter()
            .any(|d| host == *d || host.ends_with(&format!(".{d}")));
        if known {
            hits.insert(format!("{host} ({})", r.tag));
        }
    }
    if hits.is_empty() {
        return None;
    }
    let hits: Vec<String> = hits.into_iter().collect();
    Some(finding(
        "security",
        "SECURITY_THIRD_PARTY_TRACKERS",
        SignalSeverity::Warn,
        format!(
            "{} known tracking domain(s) loaded (partial known-tracker list, heuristic): {}",
            hits.len(),
            list(&hits)
        ),
        url,
        false,
    ))
}

/// Writes to web storage under token-like key names.
fn token_storage_finding(scripts: &[(&str, &str)], url: Option<&str>) -> Option<Finding> {
    let mut found: Vec<String> = Vec::new();
    for (label, body) in scripts {
        for store in ["localStorage.setItem(", "sessionStorage.setItem("] {
            for (idx, _) in body.match_indices(store).take(MAX_MATCHES) {
                let rest = body.get(idx + store.len()..).unwrap_or("").trim_start();
                let mut chars = rest.chars();
                let Some(quote) = chars.next().filter(|c| matches!(c, '\'' | '"' | '`')) else {
                    continue;
                };
                let key: String = chars.take(128).take_while(|c| *c != quote).collect();
                let lower = key.to_ascii_lowercase();
                if TOKEN_KEY_WORDS.iter().any(|w| lower.contains(w)) {
                    found.push(format!("'{key}' ({label})"));
                }
            }
        }
    }
    if found.is_empty() {
        return None;
    }
    Some(finding(
        "security",
        "SECURITY_TOKEN_STORAGE",
        SignalSeverity::Warn,
        format!(
            "Script writes auth-token-like keys to web storage (key-name match, heuristic): {}",
            list(&found)
        ),
        url,
        true,
    ))
}

/// Scripts (inline, and the start page's external ones) that run decoded or packed code (heuristic).
fn obfuscated_script_finding(scripts: &[(&str, &str)], url: Option<&str>) -> Option<Finding> {
    let hits = scripts
        .iter()
        .filter(|(_, body)| looks_obfuscated(body))
        .count();
    (hits > 0).then(|| {
        finding(
            "integrity",
            "INTEGRITY_OBFUSCATED_SCRIPT",
            SignalSeverity::Warn,
            format!(
                "{hits} script(s) run decoded or packed code: eval, Function or atob on an encoded payload (heuristic)"
            ),
            url,
            false,
        )
    })
}

fn looks_obfuscated(body: &str) -> bool {
    if decodes_and_runs(body) {
        return true;
    }
    if body.len() < 1_000 {
        return false;
    }
    if !["eval(", "Function(", "atob("]
        .iter()
        .any(|p| body.contains(p))
    {
        return false;
    }
    let escapes = body.matches("\\x").count() + body.matches("\\u").count();
    let longest = body.lines().map(str::len).max().unwrap_or(0);
    let whitespace = body.bytes().filter(u8::is_ascii_whitespace).count();
    escapes >= 20 || (longest >= 500 && whitespace * 50 < body.len())
}

/// Header findings that are judged on every crawled page, not only the start page.
const PER_PAGE_HEADER_CODES: [&str; 3] = [
    "SECURITY_HSTS",
    "SECURITY_CSP_MISSING",
    "SECURITY_X_CONTENT_TYPE",
];

/// Size-independent signatures: a packer header, or an eval/Function sink fed by a decoder and an
/// encoded literal (base64 or hex with digits, at least 8 characters).
fn decodes_and_runs(body: &str) -> bool {
    if body.contains("eval(function(p,a,c,k,e") || body.contains("eval(function(p, a, c, k, e") {
        return true;
    }
    let runs = body.contains("eval(") || body.contains("Function(");
    let decodes = ["atob(", "unescape(", "fromCharCode(", "decodeURIComponent("]
        .iter()
        .any(|p| body.contains(p));
    runs && decodes && has_encoded_literal(body, 8)
}

/// A quoted run of at least `min` base64 or hex characters that contains a digit, `+`, `/` or `=`
/// (so that a plain word in quotes does not count).
fn has_encoded_literal(body: &str, min: usize) -> bool {
    body.split(['"', '\'', '`']).any(|s| {
        s.len() >= min
            && s.bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'+' | b'/' | b'='))
            && s.bytes()
                .any(|b| b.is_ascii_digit() || matches!(b, b'+' | b'/' | b'='))
    })
}

/// Literal secret prefixes in the page HTML, and in the start page's external scripts.
fn leaked_secret_findings(
    page: &CrawledPage,
    is_start: bool,
    inputs: &SiteInputs,
    url: Option<&str>,
) -> Vec<Finding> {
    let mut texts: Vec<(&str, &str)> = vec![(page.url.as_str(), page.html.as_str())];
    if is_start {
        texts.extend(
            inputs
                .probes
                .assets
                .iter()
                .filter(|a| a.kind == AssetKind::Script && (200..300).contains(&a.probe.status))
                .map(|a| (a.probe.url.as_str(), a.probe.body.as_str())),
        );
    }
    let mut out = Vec::new();
    for (label, text) in texts {
        for kind in secret_kinds(text) {
            out.push(finding(
                "security",
                "SECURITY_LEAKED_SECRETS",
                SignalSeverity::Fail,
                format!(
                    "Possible {kind} in {label} (value masked; subset of known literal patterns)"
                ),
                url,
                true,
            ));
        }
    }
    out
}

fn secret_kinds(text: &str) -> Vec<&'static str> {
    let mut kinds: Vec<&'static str> = Vec::new();
    let pem = text
        .match_indices("-----BEGIN ")
        .take(MAX_MATCHES)
        .any(|(idx, _)| window(text, idx, 80).contains("PRIVATE KEY-----"));
    if pem {
        kinds.push("private key block");
    }
    for (kind, prefix, min_tail, allowed) in SECRET_RULES {
        if prefix_hit(text, prefix, min_tail, allowed) && !kinds.contains(&kind) {
            kinds.push(kind);
        }
    }
    kinds
}

fn prefix_hit(text: &str, prefix: &str, min_tail: usize, allowed: fn(u8) -> bool) -> bool {
    let bytes = text.as_bytes();
    text.match_indices(prefix)
        .take(MAX_MATCHES)
        .any(|(idx, _)| {
            let boundary = match idx.checked_sub(1).and_then(|p| bytes.get(p)) {
                None => true,
                Some(c) => !(c.is_ascii_alphanumeric() || *c == b'_'),
            };
            let tail = bytes
                .get(idx + prefix.len()..)
                .unwrap_or(&[])
                .iter()
                .take_while(|c| allowed(**c))
                .count();
            boundary && tail >= min_tail
        })
}

// ---------------------------------------------------------------------------------------------
// Consent, analytics, tag duplication
// ---------------------------------------------------------------------------------------------

/// Pages that load tracking code but show no consent mechanism (heuristic).
fn consent_finding(page: &CrawledPage, lower: &str, url: Option<&str>) -> Option<Finding> {
    let tracked = TRACKER_MARKERS.iter().any(|m| lower.contains(m))
        || page_cookie_lines(page).iter().any(|c| {
            let name = c.split('=').next().unwrap_or("").trim();
            ["_ga", "_fbp", "_gcl", "_hj"]
                .iter()
                .any(|p| name.starts_with(p))
        });
    let consent = CONSENT_MARKERS.iter().any(|m| lower.contains(m));
    if !tracked || consent {
        return None;
    }
    Some(finding(
        "legal",
        "LEGAL_COOKIE_CONSENT",
        SignalSeverity::Warn,
        "Tracking is loaded but no cookie consent mechanism was found (heuristic: consent platform markers; required depends on jurisdiction)",
        url,
        false,
    ))
}

fn consent_mode_finding(lower: &str, url: Option<&str>) -> Option<Finding> {
    let google = [
        "googletagmanager",
        "gtag",
        "google-analytics",
        "googlesyndication",
        "googleadservices",
    ]
    .iter()
    .any(|m| lower.contains(m));
    if !google {
        return None;
    }
    let message = if !gtag_consent_call(lower) {
        "Google tags without a Consent Mode default (gtag('consent', 'default', ...))"
    } else if !(lower.contains("ad_user_data") && lower.contains("ad_personalization")) {
        "Consent Mode present without ad_user_data and ad_personalization (v2 signals)"
    } else {
        return None;
    };
    Some(finding(
        "analytics",
        "ANALYTICS_CONSENT_MODE",
        SignalSeverity::Warn,
        message,
        url,
        false,
    ))
}

fn gtag_consent_call(lower: &str) -> bool {
    lower
        .match_indices("gtag(")
        .take(MAX_MATCHES)
        .any(|(idx, _)| {
            let rest = lower.get(idx + 5..).unwrap_or("").trim_start();
            let rest = rest
                .strip_prefix('\'')
                .or_else(|| rest.strip_prefix('"'))
                .unwrap_or(rest);
            rest.starts_with("consent")
        })
}

/// G- measurement ids quoted in a script body.
fn ga4_ids(text: &str) -> Vec<String> {
    let bytes = text.as_bytes();
    let mut out: Vec<String> = Vec::new();
    for (idx, _) in text.match_indices("G-").take(MAX_MATCHES) {
        let quoted = idx
            .checked_sub(1)
            .and_then(|p| bytes.get(p))
            .is_some_and(|c| matches!(c, b'\'' | b'"'));
        if !quoted {
            continue;
        }
        let id: String = text
            .get(idx..)
            .unwrap_or("")
            .chars()
            .take(12)
            .take_while(|c| c.is_ascii_alphanumeric() || *c == '-')
            .collect();
        if id.len() >= 6 && !out.contains(&id) {
            out.push(id);
        }
    }
    out
}

fn duplicate_tag_finding(doc: &Doc, url: Option<&str>) -> Option<Finding> {
    let mut gtm: BTreeMap<String, usize> = BTreeMap::new();
    let mut ga_loader: BTreeMap<String, usize> = BTreeMap::new();
    let mut ga_config: BTreeMap<String, usize> = BTreeMap::new();
    for e in doc.elems.iter().filter(|e| e.name == "script") {
        let a = attrs(&e.raw);
        match attr(&a, "src") {
            Some(src) => {
                let lower = src.to_ascii_lowercase();
                if lower.contains("googletagmanager.com/gtm.js") {
                    if let Some(id) = query_param(src, "id") {
                        *gtm.entry(id).or_default() += 1;
                    }
                } else if lower.contains("googletagmanager.com/gtag/js") {
                    if let Some(id) = query_param(src, "id") {
                        *ga_loader.entry(id).or_default() += 1;
                    }
                }
            }
            None => {
                for id in ga4_ids(&e.body) {
                    *ga_config.entry(id).or_default() += 1;
                }
            }
        }
    }
    let mut msgs = Vec::new();
    for (id, n) in gtm.iter().filter(|(_, n)| **n >= 2) {
        msgs.push(format!(
            "Google Tag Manager container {id} is installed {n} times"
        ));
    }
    for (id, n) in ga_loader.iter().filter(|(_, n)| **n >= 2) {
        msgs.push(format!(
            "Google Analytics 4 loader for {id} is installed {n} times"
        ));
    }
    for (id, n) in ga_config.iter().filter(|(_, n)| **n >= 2) {
        msgs.push(format!(
            "Google Analytics 4 config {id} appears in {n} inline scripts"
        ));
    }
    if msgs.is_empty() {
        return None;
    }
    Some(finding(
        "analytics",
        "ANALYTICS_DUPLICATE_TAGS",
        SignalSeverity::Warn,
        msgs.join("; "),
        url,
        true,
    ))
}

// ---------------------------------------------------------------------------------------------
// Site-level: probes, versions, legal, orphans
// ---------------------------------------------------------------------------------------------

fn http_root_finding(probe: &Probe) -> Option<Finding> {
    let url = Some(probe.url.as_str());
    match probe.status {
        200..=299 => Some(finding(
            "security",
            "SECURITY_HTTP_NO_REDIRECT",
            SignalSeverity::Fail,
            "The http:// root serves content without redirecting to HTTPS",
            url,
            true,
        )),
        300..=399 => {
            let location = probe.header("location").unwrap_or("").trim().to_string();
            if location.to_ascii_lowercase().starts_with("https://") {
                None
            } else {
                Some(finding(
                    "security",
                    "SECURITY_HTTP_NO_REDIRECT",
                    SignalSeverity::Warn,
                    format!(
                        "The http:// root redirects to a non-HTTPS location: {}",
                        short(&location, MESSAGE_VALUE_CHARS)
                    ),
                    url,
                    true,
                ))
            }
        }
        _ => None,
    }
}

/// A Supabase table that answered an anonymous request with rows: row-level security is off for it.
fn supabase_rls_finding(inputs: &SiteInputs) -> Option<Finding> {
    let sb = inputs.probes.net.supabase.as_ref()?;
    let open: Vec<&str> = sb
        .tables_probed
        .iter()
        .filter(|(_, status, has_row)| (200..300).contains(status) && *has_row)
        .map(|(table, _, _)| table.as_str())
        .collect();
    (!open.is_empty()).then(|| {
        finding(
            "security",
            "SECURITY_SUPABASE_RLS_OPEN",
            SignalSeverity::Warn,
            format!(
                "Supabase project {} returns rows to an anonymous request for {}: row-level security may be off",
                sb.project_url,
                open.join(", ")
            ),
            None,
            true,
        )
    })
}

fn version_disclosure_findings(inputs: &SiteInputs) -> Vec<Finding> {
    let mut seen: BTreeMap<(&'static str, String), String> = BTreeMap::new();
    for page in &inputs.pages {
        for (k, v) in &page.headers {
            let lower = k.to_ascii_lowercase();
            let Some(&(_, canonical)) = VERSION_HEADERS.iter().find(|(h, _)| *h == lower) else {
                continue;
            };
            if has_dotted_version(v) {
                seen.entry((canonical, v.clone()))
                    .or_insert_with(|| page.url.clone());
            }
        }
    }
    seen.into_iter()
        .map(|((name, value), first_url)| {
            finding(
                "security",
                "SECURITY_VERSION_DISCLOSURE",
                SignalSeverity::Warn,
                format!(
                    "{name} header reveals a software version: {}",
                    short(&value, MESSAGE_VALUE_CHARS)
                ),
                Some(first_url.as_str()),
                true,
            )
        })
        .collect()
}

/// A digit run followed by `.` and a digit: at least major.minor.
fn has_dotted_version(value: &str) -> bool {
    let b = value.as_bytes();
    let mut i = 0usize;
    while i < b.len() {
        if !b[i].is_ascii_digit() {
            i += 1;
            continue;
        }
        let mut j = i;
        while j < b.len() && b[j].is_ascii_digit() {
            j += 1;
        }
        if j + 1 < b.len() && b[j] == b'.' && b[j + 1].is_ascii_digit() {
            return true;
        }
        i = j;
    }
    false
}

fn security_txt_finding(probe: &Probe) -> Option<Finding> {
    let mut problems: Vec<&str> = Vec::new();
    if !(200..300).contains(&probe.status) {
        problems.push("no security.txt at /.well-known/security.txt (RFC 9116 vulnerability-disclosure contact)");
    } else if probe.body.trim_start().starts_with('<') {
        problems.push(
            "/.well-known/security.txt returns HTML (catch-all page), not a security.txt file",
        );
    } else {
        let has = |field: &str| {
            probe
                .body
                .lines()
                .any(|l| l.trim_start().to_ascii_lowercase().starts_with(field))
        };
        if !has("contact:") {
            problems.push("security.txt has no Contact field");
        }
        if !has("expires:") {
            problems.push("security.txt has no Expires field");
        }
    }
    if problems.is_empty() {
        return None;
    }
    Some(finding(
        "security",
        "SECURITY_TXT",
        SignalSeverity::Warn,
        problems.join("; "),
        None,
        false,
    ))
}

/// A sensitive path that answered with content matching its known signature.
fn exposed_file_finding(probe: &Probe) -> Option<Finding> {
    if !(200..300).contains(&probe.status) {
        return None;
    }
    let body = probe.body.as_str();
    let lower = body.to_ascii_lowercase();
    let (severity, what) = if probe.url.ends_with("/.git/HEAD") && body.contains("ref: refs/") {
        (SignalSeverity::Fail, "git repository metadata (HEAD)")
    } else if probe.url.ends_with("/.env") && has_env_line(body) {
        (
            SignalSeverity::Fail,
            "environment file with KEY=value lines",
        )
    } else if probe.url.ends_with("/phpinfo.php")
        && (body.contains("phpinfo()") || body.contains("PHP Version"))
    {
        (SignalSeverity::Fail, "phpinfo() output")
    } else if probe.url.ends_with("/.DS_Store") && body.contains("Bud1") {
        (SignalSeverity::Warn, ".DS_Store metadata")
    } else if probe.url.ends_with("/.htaccess")
        && ["RewriteEngine", "AuthType", "Require all"]
            .iter()
            .any(|m| body.contains(m))
    {
        (SignalSeverity::Warn, "server configuration (.htaccess)")
    } else if probe.url.ends_with("/server-status") && body.contains("Apache Server Status") {
        (SignalSeverity::Warn, "Apache server-status page")
    } else if probe.url.ends_with("/config.json")
        && body.trim_start().starts_with('{')
        && ["password", "secret", "api_key", "apikey", "private_key"]
            .iter()
            .any(|k| lower.contains(k))
    {
        (
            SignalSeverity::Warn,
            "JSON config with credential-like keys",
        )
    } else {
        return None;
    };
    Some(finding(
        "security",
        "SECURITY_EXPOSED_FILES",
        severity,
        format!("Exposed {what} at {}", probe.url),
        Some(probe.url.as_str()),
        true,
    ))
}

fn has_env_line(body: &str) -> bool {
    if body.trim_start().starts_with('<') {
        return false;
    }
    body.lines()
        .take(200)
        .any(|line| match line.split_once('=') {
            Some((key, _)) => {
                let key = key.trim();
                key.starts_with(|c: char| c.is_ascii_uppercase() || c == '_')
                    && key
                        .chars()
                        .all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || c == '_')
            }
            None => false,
        })
}

/// Privacy policy, terms of service (both links across the crawl).
fn legal_findings(inputs: &SiteInputs) -> Vec<Finding> {
    let mut out = Vec::new();
    if inputs.pages.is_empty() {
        return out;
    }
    let links = || {
        inputs.pages.iter().flat_map(|p| {
            p.analysis
                .links
                .iter()
                .map(|l| (l.href.to_ascii_lowercase(), l.text.to_ascii_lowercase()))
        })
    };
    let privacy_url = inputs
        .pages
        .iter()
        .any(|p| p.url.to_ascii_lowercase().contains("privacy"));
    let privacy_link = links().any(|(href, text)| {
        ["privacy", "datenschutz"]
            .iter()
            .any(|w| href.contains(w) || text.contains(w))
    });
    if !privacy_url && !privacy_link {
        out.push(finding(
            "legal",
            "LEGAL_PRIVACY_POLICY",
            SignalSeverity::Warn,
            "No privacy policy link found across the crawled pages",
            None,
            true,
        ));
    }

    let terms_link = links().any(|(href, text)| {
        [
            "terms",
            "/tos",
            "nutzungsbedingungen",
            "agb",
            "conditions-generales",
            "condiciones",
        ]
        .iter()
        .any(|w| href.contains(w))
            || [
                "terms of service",
                "terms of use",
                "terms and conditions",
                "terms & conditions",
            ]
            .iter()
            .any(|w| text.contains(w))
            || (text.contains("terms") && text.len() < 30)
    });
    if !terms_link {
        out.push(finding(
            "legal",
            "LEGAL_TERMS_OF_SERVICE",
            SignalSeverity::Warn,
            "No terms of service link found across the crawled pages",
            None,
            false,
        ));
    }
    out
}

/// Crawled pages (other than the start page) that no other crawled page links to.
fn orphan_findings(inputs: &SiteInputs) -> Vec<Finding> {
    let mut out = Vec::new();
    if inputs.pages.len() < 2 {
        return out;
    }
    let mut linked: HashSet<String> = HashSet::new();
    for page in &inputs.pages {
        let source = normalize(&page.url);
        for link in &page.analysis.links {
            let Some(target) = resolve(&page.url, &link.href).and_then(|a| normalize(&a)) else {
                continue;
            };
            if Some(&target) != source.as_ref() {
                linked.insert(target);
            }
        }
    }
    for page in inputs.pages.iter().skip(1) {
        let Some(target) = normalize(&page.url) else {
            continue;
        };
        if !linked.contains(&target) {
            out.push(finding(
                "integrity",
                "INTEGRITY_ORPHAN_PAGE",
                SignalSeverity::Warn,
                "Crawled page has no internal link from another crawled page (heuristic: crawl-scoped; may be a redirect target or sitemap-only)",
                Some(page.url.as_str()),
                false,
            ));
        }
    }
    out
}
