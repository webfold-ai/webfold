//! Content Security Policy: the policies a page sends (headers and `<meta http-equiv>`), a parser,
//! and the checks of Lighthouse's csp-evaluator wrapper for `csp-xss`.
//!
//! The evaluator library itself is not on disk, so its rules are written here from what the
//! source's wrapper reports: missing `script-src`, `object-src` and `base-uri`; `unsafe-inline`
//! without a nonce or hash; plain wildcards and plain URL schemes in script sources; weak nonces;
//! host allowlists without `strict-dynamic`; the fallbacks `strict-dynamic` needs; reporting
//! destinations; deprecated directives; and syntax errors. Severities are the source's: bypasses
//! are high, warnings medium, syntax errors "Syntax". The exact wording of the library's checks may
//! differ at the edges.

use serde_json::{json, Value};

use crate::lighthouse::artifacts::Artifacts;
use crate::lighthouse::{AuditCx, AuditResult, ScoreDisplayMode};

use super::common::{base, header_values, list_gap, not_applicable, scored, table};

/// Directive names the evaluator knows (CSP Level 3 and the names it reports as deprecated).
const KNOWN_DIRECTIVES: &[&str] = &[
    "base-uri",
    "block-all-mixed-content",
    "child-src",
    "connect-src",
    "default-src",
    "disown-opener",
    "font-src",
    "form-action",
    "frame-ancestors",
    "frame-src",
    "img-src",
    "manifest-src",
    "media-src",
    "navigate-to",
    "object-src",
    "plugin-types",
    "prefetch-src",
    "referrer",
    "report-to",
    "report-uri",
    "reflected-xss",
    "require-sri-for",
    "require-trusted-types-for",
    "sandbox",
    "script-src",
    "script-src-attr",
    "script-src-elem",
    "style-src",
    "style-src-attr",
    "style-src-elem",
    "trusted-types",
    "upgrade-insecure-requests",
    "worker-src",
];

/// Quoted keywords a source list may use.
const KNOWN_KEYWORDS: &[&str] = &[
    "'self'",
    "'none'",
    "'unsafe-inline'",
    "'unsafe-eval'",
    "'unsafe-hashes'",
    "'strict-dynamic'",
    "'report-sample'",
    "'unsafe-allow-redirects'",
    "'wasm-unsafe-eval'",
    "'inline-speculation-rules'",
    "'script'",
    "'allow-duplicates'",
];

/// Directives that are deprecated, with the header that replaces them.
const DEPRECATED: &[&str] = &["reflected-xss", "referrer", "disown-opener"];

/// The URL schemes that allow any source of that scheme (plain schemes).
const PLAIN_SCHEMES: &[&str] = &["data:", "http:", "https:", "blob:", "filesystem:"];

/// Severity of one finding, as Lighthouse labels it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Severity {
    High,
    Medium,
    Syntax,
}

impl Severity {
    /// The label shown in the table.
    pub(super) fn label(self) -> &'static str {
        match self {
            Self::High => "High",
            Self::Medium => "Medium",
            Self::Syntax => "Syntax",
        }
    }
}

/// One finding about a policy.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Finding {
    pub severity: Severity,
    /// The directive the finding is about, when there is one.
    pub directive: Option<String>,
    pub text: String,
}

/// A parsed policy: directive names (lower-cased) and their source tokens, the first occurrence of
/// each name kept.
#[derive(Debug, Clone, Default)]
pub(super) struct Policy {
    directives: Vec<(String, Vec<String>)>,
}

impl Policy {
    pub(super) fn parse(raw: &str) -> Self {
        let mut directives: Vec<(String, Vec<String>)> = Vec::new();
        for part in raw.split(';') {
            let mut tokens = part.split_whitespace();
            let Some(name) = tokens.next() else {
                continue;
            };
            let name = name.to_lowercase();
            if directives.iter().any(|(n, _)| *n == name) {
                continue;
            }
            directives.push((name, tokens.map(str::to_string).collect()));
        }
        Self { directives }
    }

    /// The sources of directive `name`, when it is present.
    pub(super) fn values(&self, name: &str) -> Option<&[String]> {
        self.directives
            .iter()
            .find(|(n, _)| n == name)
            .map(|(_, v)| v.as_slice())
    }

    /// The directive names, in order.
    fn names(&self) -> impl Iterator<Item = &str> {
        self.directives.iter().map(|(n, _)| n.as_str())
    }

    /// The sources that apply to scripts: `script-src`, else `default-src`.
    fn script_sources(&self) -> Option<&[String]> {
        self.values("script-src")
            .or_else(|| self.values("default-src"))
    }

    /// The sources that apply to plugins: `object-src`, else `default-src`.
    fn object_sources(&self) -> Option<&[String]> {
        self.values("object-src")
            .or_else(|| self.values("default-src"))
    }
}

/// The raw policies a page sends: each `Content-Security-Policy` header and each
/// `<meta http-equiv>` value, split on commas as the source splits them. Blank pieces are dropped.
pub(super) fn raw_policies(artifacts: &Artifacts) -> (Vec<String>, Vec<String>) {
    let headers: Vec<String> =
        header_values(&artifacts.main_document_headers, "content-security-policy")
            .into_iter()
            .flat_map(|v| v.split(',').map(str::to_string).collect::<Vec<_>>())
            .filter(|s| !s.trim().is_empty())
            .collect();
    let metas: Vec<String> = artifacts
        .meta_elements
        .iter()
        .filter(|m| {
            m.http_equiv
                .as_deref()
                .is_some_and(|h| h.eq_ignore_ascii_case("content-security-policy"))
        })
        .flat_map(|m| {
            m.content
                .as_deref()
                .unwrap_or("")
                .split(',')
                .map(str::to_string)
                .collect::<Vec<_>>()
        })
        .filter(|s| !s.trim().is_empty())
        .collect();
    (headers, metas)
}

/// Whether a source token is a nonce or a hash.
fn is_nonce_or_hash(token: &str) -> bool {
    token.starts_with("'nonce-")
        || token.starts_with("'sha256-")
        || token.starts_with("'sha384-")
        || token.starts_with("'sha512-")
}

/// A host or scheme source: anything that is not a keyword, a nonce, a hash or `*`.
fn is_host_source(token: &str) -> bool {
    !token.starts_with('\'') && token != "*" && !token.ends_with(':')
}

/// Runs the checks over every policy. Returns `(bypasses, warnings, syntax)`.
pub(super) fn evaluate(policies: &[Policy]) -> (Vec<Finding>, Vec<Finding>, Vec<Finding>) {
    let mut bypasses = Vec::new();
    let mut warnings = Vec::new();
    let mut syntax = Vec::new();
    for policy in policies {
        check_missing(policy, &mut bypasses);
        check_script_sources(policy, &mut bypasses, &mut warnings);
        check_object_sources(policy, &mut bypasses);
        check_nonces(policy, &mut warnings);
        check_fallbacks(policy, &mut warnings);
        check_deprecated_and_syntax(policy, &mut warnings, &mut syntax);
    }
    if !policies.is_empty()
        && policies
            .iter()
            .all(|p| p.values("report-uri").is_none() && p.values("report-to").is_none())
    {
        warnings.push(Finding {
            severity: Severity::Medium,
            directive: None,
            text:
                "No policy configures a reporting destination, so violations cannot be collected."
                    .to_string(),
        });
    }
    for policy in policies {
        if policy.values("report-to").is_some() && policy.values("report-uri").is_none() {
            warnings.push(Finding {
                severity: Severity::Medium,
                directive: Some("report-to".to_string()),
                text: "The reporting destination is set only with report-to, which some browsers ignore; also set report-uri."
                    .to_string(),
            });
        }
    }
    (bypasses, warnings, syntax)
}

fn check_missing(policy: &Policy, bypasses: &mut Vec<Finding>) {
    let has_default = policy.values("default-src").is_some();
    if policy.script_sources().is_none() {
        bypasses.push(missing(
            "script-src",
            "script-src is missing, so scripts from any source can run.",
        ));
    }
    if policy.object_sources().is_none() && !has_default {
        bypasses.push(missing(
            "object-src",
            "object-src is missing, which allows plugins that run unsafe scripts.",
        ));
    }
    if policy.values("base-uri").is_none() {
        bypasses.push(missing(
            "base-uri",
            "base-uri is missing, so an injected base tag can redirect relative script URLs.",
        ));
    }
}

fn missing(directive: &str, text: &str) -> Finding {
    Finding {
        severity: Severity::High,
        directive: Some(directive.to_string()),
        text: text.to_string(),
    }
}

fn check_script_sources(policy: &Policy, bypasses: &mut Vec<Finding>, warnings: &mut Vec<Finding>) {
    let Some(sources) = policy.script_sources() else {
        return;
    };
    let directive = if policy.values("script-src").is_some() {
        "script-src"
    } else {
        "default-src"
    };
    let has_hash_or_nonce = sources.iter().any(|s| is_nonce_or_hash(s));
    if sources.iter().any(|s| s == "'unsafe-inline'") && !has_hash_or_nonce {
        bypasses.push(Finding {
            severity: Severity::High,
            directive: Some(directive.to_string()),
            text: "'unsafe-inline' allows inline scripts and event handlers to run; use nonces or hashes instead."
                .to_string(),
        });
    }
    for s in sources {
        if s == "*" {
            bypasses.push(plain_wildcard(directive));
        } else if PLAIN_SCHEMES.contains(&s.as_str()) {
            bypasses.push(Finding {
                severity: Severity::High,
                directive: Some(directive.to_string()),
                text: format!("Avoid the plain URL scheme {s} in this directive; it allows scripts from any host of that scheme."),
            });
        }
    }
    let has_strict_dynamic = sources.iter().any(|s| s == "'strict-dynamic'");
    let has_host = sources.iter().any(|s| is_host_source(s));
    if has_host && !has_strict_dynamic && !has_hash_or_nonce {
        warnings.push(Finding {
            severity: Severity::Medium,
            directive: Some(directive.to_string()),
            text: "Host allowlists are often bypassed; prefer nonces or hashes, with 'strict-dynamic' where needed."
                .to_string(),
        });
    }
}

fn plain_wildcard(directive: &str) -> Finding {
    Finding {
        severity: Severity::High,
        directive: Some(directive.to_string()),
        text: "Avoid a plain wildcard (*) in this directive; it allows sources from any host."
            .to_string(),
    }
}

fn check_object_sources(policy: &Policy, bypasses: &mut Vec<Finding>) {
    let Some(sources) = policy.object_sources() else {
        return;
    };
    let directive = if policy.values("object-src").is_some() {
        "object-src"
    } else {
        "default-src"
    };
    if sources.iter().any(|s| s == "*") {
        bypasses.push(plain_wildcard(directive));
    }
}

/// Nonces must be at least 8 characters from the base64 alphabet.
fn check_nonces(policy: &Policy, warnings: &mut Vec<Finding>) {
    let Some(sources) = policy.script_sources() else {
        return;
    };
    for s in sources {
        let Some(nonce) = s.strip_prefix("'nonce-").and_then(|n| n.strip_suffix('\'')) else {
            continue;
        };
        if nonce.chars().count() < 8 {
            warnings.push(Finding {
                severity: Severity::Medium,
                directive: Some("script-src".to_string()),
                text: "Nonces should be at least 8 characters long.".to_string(),
            });
        }
        if !nonce
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '/' | '=' | '-' | '_'))
        {
            warnings.push(Finding {
                severity: Severity::Medium,
                directive: Some("script-src".to_string()),
                text: "Nonces should use the base64 character set.".to_string(),
            });
        }
    }
}

/// The fallbacks that keep older browsers working alongside `strict-dynamic` and nonces.
fn check_fallbacks(policy: &Policy, warnings: &mut Vec<Finding>) {
    let Some(sources) = policy.script_sources() else {
        return;
    };
    let has_hash_or_nonce = sources.iter().any(|s| is_nonce_or_hash(s));
    let has_strict_dynamic = sources.iter().any(|s| s == "'strict-dynamic'");
    if has_hash_or_nonce && has_strict_dynamic && !sources.iter().any(|s| s == "'unsafe-inline'") {
        warnings.push(Finding {
            severity: Severity::Medium,
            directive: Some("script-src".to_string()),
            text: "Add 'unsafe-inline' as a fallback; browsers that support nonces and hashes ignore it.".to_string(),
        });
    }
    if has_strict_dynamic && !sources.iter().any(|s| s == "https:" || s == "http:") {
        warnings.push(Finding {
            severity: Severity::Medium,
            directive: Some("script-src".to_string()),
            text: "Add the https: and http: schemes as a fallback; browsers that support 'strict-dynamic' ignore them.".to_string(),
        });
    }
}

/// Deprecated directives (warnings) and unknown directives, bad keywords and a missing semicolon
/// (syntax).
fn check_deprecated_and_syntax(
    policy: &Policy,
    warnings: &mut Vec<Finding>,
    syntax: &mut Vec<Finding>,
) {
    for name in policy.names() {
        if DEPRECATED.contains(&name) {
            warnings.push(Finding {
                severity: Severity::Medium,
                directive: Some(name.to_string()),
                text: format!("{name} is deprecated; use the header that replaces it."),
            });
        } else if !KNOWN_DIRECTIVES.contains(&name) {
            syntax.push(Finding {
                severity: Severity::Syntax,
                directive: Some(name.to_string()),
                text: "Unknown CSP directive.".to_string(),
            });
        }
    }
    for name in policy.names() {
        let Some(values) = policy.values(name) else {
            continue;
        };
        for value in values {
            if value.starts_with('\'')
                && !KNOWN_KEYWORDS.contains(&value.as_str())
                && !is_nonce_or_hash(value)
            {
                syntax.push(Finding {
                    severity: Severity::Syntax,
                    directive: Some(name.to_string()),
                    text: format!("{value} seems to be an invalid keyword."),
                });
            }
            if KNOWN_DIRECTIVES.contains(&value.as_str()) {
                syntax.push(Finding {
                    severity: Severity::Syntax,
                    directive: Some(name.to_string()),
                    text: format!("Did you forget the semicolon? {value} seems to be a directive, not a keyword."),
                });
            }
        }
    }
}

/// `csp-xss`, after `core/audits/csp-xss.js`. Informative: the table lists what to fix, and the
/// score is shown as 1 whatever the findings.
pub fn csp_xss(cx: &AuditCx<'_>) -> AuditResult {
    let mut out = base(
        "csp-xss",
        ScoreDisplayMode::Informative,
        "Content Security Policy mitigates XSS",
        "A strict Content Security Policy limits which scripts can run, which reduces the damage of cross-site scripting.",
    );
    if let Some(reason) = list_gap(cx.artifacts, &cx.artifacts.meta_elements, "MetaElements") {
        return super::common::error(out, reason);
    }
    let (headers, metas) = raw_policies(cx.artifacts);
    let mut results: Vec<Finding>;
    let mut bypass_count = 0;
    if headers.is_empty() && metas.is_empty() {
        results = vec![Finding {
            severity: Severity::High,
            directive: None,
            text: "No Content Security Policy found in enforcement mode.".to_string(),
        }];
    } else {
        let policies: Vec<Policy> = headers
            .iter()
            .chain(metas.iter())
            .map(|r| Policy::parse(r))
            .collect();
        let (bypasses, warnings, syntax) = evaluate(&policies);
        bypass_count = bypasses.len();
        results = syntax;
        results.extend(bypasses);
        results.extend(warnings);
        let header_policies: Vec<Policy> = headers.iter().map(|r| Policy::parse(r)).collect();
        let header_insecure = !evaluate(&header_policies).0.is_empty() || headers.is_empty();
        if !metas.is_empty() && header_insecure {
            results.push(Finding {
                severity: Severity::Medium,
                directive: None,
                text: "The page sets its CSP in a meta tag. Consider moving it to an HTTP header, or add a strict policy in a header.".to_string(),
            });
        }
    }
    if results.is_empty() {
        return not_applicable(out);
    }
    let items: Vec<Value> = results
        .iter()
        .map(|f| {
            json!({
                "description": f.text,
                "directive": f.directive.clone().unwrap_or_default(),
                "severity": f.severity.label(),
            })
        })
        .collect();
    out.details = Some(table(
        &[
            ("description", "text", "Description"),
            ("directive", "code", "Directive"),
            ("severity", "text", "Severity"),
        ],
        items,
    ));
    scored(out, if bypass_count == 0 { 1.0 } else { 0.0 })
}
