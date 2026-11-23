//! API exposure checks. Every input is a read-only GET response from `probes.net.api_probes`
//! (no credentials, redirects not followed). Each check looks only at the first 2 KiB of the body
//! (`body_prefix`), so a field found there is real, but a missing field proves nothing.

use super::*;

/// Paths that serve the current user or session. Their credential fields are an auth disclosure.
const AUTH_PATHS: [&str; 4] = ["/api/me", "/api/session", "/api/auth/session", "/api/user"];

/// JSON keys that carry credentials or secrets.
const CREDENTIAL_KEYS: [&str; 11] = [
    "\"password\"",
    "\"password_hash\"",
    "\"passwordhash\"",
    "\"hashed_password\"",
    "\"reset_token\"",
    "\"refresh_token\"",
    "\"client_secret\"",
    "\"service_role\"",
    "\"api_key\"",
    "\"apikey\"",
    "\"private_key\"",
];

/// Distinct e-mail addresses in one body prefix that count as bulk personal data.
const BULK_EMAIL_COUNT: usize = 5;

/// Site-level API exposure checks over the probe responses.
pub(super) fn api_findings(inputs: &SiteInputs) -> Vec<Finding> {
    let mut out = Vec::new();
    for fact in &inputs.probes.net.api_probes {
        // The GraphQL mutation probe answers `__typename` only; api_probes.rs judges it.
        if fact.probe == "graphql-get-mutation"
            || fact.error.is_some()
            || !(200..300).contains(&fact.status)
        {
            continue;
        }
        let json = fact.looks_like_json
            || fact
                .content_type
                .as_deref()
                .is_some_and(|c| c.to_ascii_lowercase().contains("json"));
        if !json {
            continue;
        }
        let path = path_of(&fact.url);
        let body = fact.body_prefix.as_str();
        let lower_path = path.to_ascii_lowercase();

        if lower_path.contains("graphql") && body.contains("__schema") {
            out.push(finding(
                "security",
                "SECURITY_GRAPHQL_INTROSPECTION",
                SignalSeverity::Fail,
                format!("GraphQL schema returned to an anonymous GET on {path} (__schema in the first 2 KiB)"),
                None,
                true,
            ));
        }

        if lower_path.contains("/actuator") {
            if body.contains("propertySources") || body.contains("activeProfiles") {
                out.push(finding(
                    "security",
                    "SECURITY_EXPOSED_ACTUATOR",
                    SignalSeverity::Fail,
                    format!("Spring Boot actuator on {path} returns environment or configuration properties"),
                    None,
                    true,
                ));
            } else if body.contains("_links") || body.contains("\"status\"") {
                out.push(finding(
                    "security",
                    "SECURITY_EXPOSED_ACTUATOR",
                    SignalSeverity::Warn,
                    format!("Spring Boot actuator endpoint {path} answers anonymous GET requests"),
                    None,
                    true,
                ));
            }
        }

        let credential = CREDENTIAL_KEYS.iter().find(|k| body.contains(*k));
        if AUTH_PATHS.contains(&lower_path.as_str()) {
            if let Some(key) = credential {
                out.push(finding(
                    "security",
                    "SECURITY_AUTH_ENDPOINT_DISCLOSURE",
                    SignalSeverity::Fail,
                    format!("Anonymous GET on {path} returns credential field {key}"),
                    None,
                    true,
                ));
            }
            continue;
        }
        if lower_path.contains("graphql") || lower_path.contains("/actuator") {
            continue;
        }
        if let Some(key) = credential {
            out.push(finding(
                "security",
                "SECURITY_JSON_SENSITIVE_FIELDS",
                SignalSeverity::Fail,
                format!("Anonymous GET on {path} returns credential field {key}"),
                None,
                true,
            ));
            continue;
        }
        let emails = distinct_emails(body);
        if emails >= BULK_EMAIL_COUNT {
            out.push(finding(
                "security",
                "SECURITY_JSON_SENSITIVE_FIELDS",
                SignalSeverity::Warn,
                format!("Anonymous GET on {path} returns {emails} distinct e-mail addresses (first 2 KiB)"),
                None,
                true,
            ));
            continue;
        }
        if returns_records(body) && !body.contains("\"openapi\"") && !body.contains("\"swagger\"") {
            out.push(finding(
                "security",
                "SECURITY_UNAUTHENTICATED_API",
                SignalSeverity::Warn,
                format!("Anonymous GET on {path} returns a list of records (first 2 KiB; field sensitivity not judged)"),
                None,
                true,
            ));
        }
    }
    out
}

/// The path of an absolute URL, without query or fragment.
pub(super) fn path_of(url: &str) -> String {
    let rest = url.split_once("://").map_or(url, |(_, r)| r);
    let path = rest.find('/').map_or("/", |i| &rest[i..]);
    path.split(['?', '#']).next().unwrap_or("/").to_string()
}

/// Distinct e-mail-shaped tokens in a body prefix.
fn distinct_emails(body: &str) -> usize {
    let mut seen = BTreeSet::new();
    for token in body.split(|c: char| !(c.is_ascii_alphanumeric() || "._%+-@".contains(c))) {
        let mut parts = token.split('@');
        let (Some(local), Some(domain), None) = (parts.next(), parts.next(), parts.next()) else {
            continue;
        };
        if !local.is_empty() && domain.contains('.') && !domain.starts_with('.') {
            seen.insert(token.to_ascii_lowercase());
        }
    }
    seen.len()
}

/// True when a JSON body opens with an array of objects, or wraps one in a common list key.
fn returns_records(body: &str) -> bool {
    let trimmed = body.trim_start();
    trimmed.starts_with("[{")
        || [
            "\"data\":[{",
            "\"items\":[{",
            "\"results\":[{",
            "\"records\":[{",
        ]
        .iter()
        .any(|k| trimmed.contains(k))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::seo_probe::net::{ApiProbeFact, NetFacts};
    use crate::seo_rules::Probes;

    fn probe(url: &str, status: u16, body: &str) -> ApiProbeFact {
        ApiProbeFact {
            url: url.to_string(),
            status,
            content_type: Some("application/json".to_string()),
            body_prefix: body.to_string(),
            looks_like_json: true,
            error: None,
            ..Default::default()
        }
    }

    fn run(probes: Vec<ApiProbeFact>) -> Vec<Finding> {
        let inputs = SiteInputs {
            probes: Probes {
                net: NetFacts {
                    api_probes: probes,
                    ..Default::default()
                },
                ..Default::default()
            },
            ..Default::default()
        };
        api_findings(&inputs)
    }

    #[test]
    fn graphql_schema_over_get_fails() {
        let f = run(vec![probe(
            "https://ex.test/graphql?query=x",
            200,
            r#"{"data":{"__schema":{"types":[]}}}"#,
        )]);
        assert_eq!(f[0].code, "SECURITY_GRAPHQL_INTROSPECTION");
        assert_eq!(f[0].severity, SignalSeverity::Fail);
    }

    #[test]
    fn non_json_or_error_bodies_are_ignored() {
        let mut html = probe("https://ex.test/api", 200, "<html>password</html>");
        html.looks_like_json = false;
        html.content_type = Some("text/html".into());
        assert!(run(vec![html]).is_empty());
        assert!(run(vec![probe(
            "https://ex.test/api",
            404,
            r#"[{"password":"x"}]"#
        )])
        .is_empty());
    }

    #[test]
    fn actuator_env_fails_and_health_warns() {
        let f = run(vec![probe(
            "https://ex.test/actuator/env",
            200,
            r#"{"activeProfiles":[],"propertySources":[]}"#,
        )]);
        assert_eq!(f[0].severity, SignalSeverity::Fail);
        let w = run(vec![probe(
            "https://ex.test/actuator",
            200,
            r#"{"_links":{"self":{}}}"#,
        )]);
        assert_eq!(w[0].severity, SignalSeverity::Warn);
    }

    #[test]
    fn auth_endpoint_with_password_field_fails() {
        let f = run(vec![probe(
            "https://ex.test/api/me",
            200,
            r#"{"id":1,"password_hash":"$2b$"}"#,
        )]);
        assert_eq!(f[0].code, "SECURITY_AUTH_ENDPOINT_DISCLOSURE");
    }

    #[test]
    fn generic_endpoint_with_credential_fails_and_bulk_email_warns() {
        let f = run(vec![probe(
            "https://ex.test/api/users",
            200,
            r#"[{"api_key":"abc"}]"#,
        )]);
        assert_eq!(f[0].code, "SECURITY_JSON_SENSITIVE_FIELDS");
        assert_eq!(f[0].severity, SignalSeverity::Fail);
        let emails = r#"[{"e":"a@x.test"},{"e":"b@x.test"},{"e":"c@x.test"},{"e":"d@x.test"},{"e":"e@x.test"}]"#;
        let w = run(vec![probe("https://ex.test/api/users", 200, emails)]);
        assert_eq!(w[0].severity, SignalSeverity::Warn);
    }

    #[test]
    fn anonymous_record_list_warns_once() {
        let f = run(vec![probe(
            "https://ex.test/api/v1",
            200,
            r#"[{"id":1,"title":"x"}]"#,
        )]);
        assert_eq!(f.len(), 1);
        assert_eq!(f[0].code, "SECURITY_UNAUTHENTICATED_API");
        assert!(run(vec![probe(
            "https://ex.test/api/v1",
            200,
            r#"{"version":"1"}"#
        )])
        .is_empty());
    }

    #[test]
    fn path_of_strips_origin_and_query() {
        assert_eq!(path_of("https://ex.test/api/me?x=1"), "/api/me");
        assert_eq!(path_of("https://ex.test"), "/");
    }
}
