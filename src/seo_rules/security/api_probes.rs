//! Read-only API probes that test whether a state-changing or internal endpoint answers an
//! anonymous GET. Inputs are the `probes.net.api_probes` facts with `probe` set to
//! `graphql-get-mutation` (GET `?query=mutation{__typename}`, which asks for `__typename` only and
//! changes nothing) and `admin-path` (an admin-looking or internal path found in the page).

use super::api::path_of;
use super::*;

/// True when the body prefix holds a JSON `"data"` key whose value is an object. A
/// `{"data":null,"errors":[...]}` answer and an errors-only answer do not match. The check reads
/// text, because the prefix is at most 2 KiB and may cut the JSON short.
fn has_data_object(body: &str) -> bool {
    let mut rest = body;
    while let Some(at) = rest.find("\"data\"") {
        let after = rest[at + "\"data\"".len()..].trim_start();
        if let Some(value) = after.strip_prefix(':') {
            if value.trim_start().starts_with('{') {
                return true;
            }
        }
        rest = &rest[at + "\"data\"".len()..];
    }
    false
}

fn is_json(fact: &crate::seo_probe::net::ApiProbeFact) -> bool {
    fact.looks_like_json
        || fact
            .content_type
            .as_deref()
            .is_some_and(|c| c.to_ascii_lowercase().contains("json"))
}

/// A GraphQL endpoint that runs a mutation sent as a GET. Mutations over GET can be triggered from
/// a link or an image tag, so the endpoint is forgeable. Fails when the anonymous GET answers 200
/// with a JSON `data` object.
pub(super) fn graphql_mutation_findings(inputs: &SiteInputs) -> Vec<Finding> {
    let mut out = Vec::new();
    for fact in &inputs.probes.net.api_probes {
        if fact.probe != "graphql-get-mutation"
            || fact.error.is_some()
            || fact.status != 200
            || !is_json(fact)
            || !has_data_object(&fact.body_prefix)
        {
            continue;
        }
        out.push(finding(
            "security",
            "SECURITY_GRAPHQL_GET_MUTATION",
            SignalSeverity::Fail,
            format!(
                "GraphQL endpoint {} accepts a mutation sent as a GET and returns a data object (it asked only for __typename)",
                path_of(&fact.url)
            ),
            None,
            true,
        ));
    }
    out
}

/// An admin-looking or internal API path, linked from the site, that answers an anonymous GET
/// with JSON data. Client-side checks cannot hide such a path, so the server must refuse it. A
/// heuristic: the path name alone does not prove the data is sensitive, so it is a warning and not
/// penalised. The body is never quoted.
pub(super) fn admin_path_findings(inputs: &SiteInputs) -> Vec<Finding> {
    let mut out = Vec::new();
    for fact in &inputs.probes.net.api_probes {
        if fact.probe != "admin-path"
            || fact.error.is_some()
            || fact.status != 200
            || !is_json(fact)
            || fact.body_prefix.trim().is_empty()
        {
            continue;
        }
        let path = path_of(&fact.url);
        out.push(finding(
            "security",
            "SECURITY_CLIENT_SIDE_AUTHZ",
            SignalSeverity::Warn,
            format!(
                "Heuristic: the admin-looking path {path} answers an anonymous GET with JSON data; access control may live only in the client"
            ),
            None,
            false,
        ));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::seo_probe::net::{ApiProbeFact, NetFacts};
    use crate::seo_rules::Probes;

    fn fact(probe: &'static str, url: &str, status: u16, body: &str) -> ApiProbeFact {
        ApiProbeFact {
            probe,
            url: url.to_string(),
            status,
            content_type: Some("application/json".to_string()),
            body_prefix: body.to_string(),
            looks_like_json: true,
            error: None,
        }
    }

    fn inputs(facts: Vec<ApiProbeFact>) -> SiteInputs {
        SiteInputs {
            probes: Probes {
                net: NetFacts {
                    api_probes: facts,
                    ..Default::default()
                },
                ..Default::default()
            },
            ..Default::default()
        }
    }

    #[test]
    fn graphql_get_mutation_with_data_object_fails() {
        let i = inputs(vec![fact(
            "graphql-get-mutation",
            "https://site.test/graphql?query=mutation%7B__typename%7D",
            200,
            r#"{"data":{"__typename":"Mutation"}}"#,
        )]);
        let f = graphql_mutation_findings(&i);
        assert_eq!(f.len(), 1);
        assert_eq!(f[0].code, "SECURITY_GRAPHQL_GET_MUTATION");
        assert!(f[0].penalized);
    }

    #[test]
    fn null_data_or_errors_only_does_not_fire() {
        let i = inputs(vec![
            fact(
                "graphql-get-mutation",
                "https://site.test/graphql",
                200,
                r#"{"data":null,"errors":[{"message":"GET not allowed"}]}"#,
            ),
            fact(
                "graphql-get-mutation",
                "https://site.test/graphql",
                200,
                r#"{"errors":[{"message":"Must POST"}]}"#,
            ),
            fact(
                "graphql-get-mutation",
                "https://site.test/graphql",
                405,
                r#"{"data":{"x":1}}"#,
            ),
        ]);
        assert!(graphql_mutation_findings(&i).is_empty());
    }

    #[test]
    fn admin_path_with_json_warns_unpenalized_without_body() {
        let body = "[{\"secret\":\"x\"}]";
        let i = inputs(vec![fact(
            "admin-path",
            "https://site.test/api/admin/users?x=1",
            200,
            body,
        )]);
        let f = admin_path_findings(&i);
        assert_eq!(f.len(), 1);
        assert_eq!(f[0].code, "SECURITY_CLIENT_SIDE_AUTHZ");
        assert!(!f[0].penalized);
        assert!(f[0].message.contains("/api/admin/users"));
        assert!(!f[0].message.contains("secret"));
    }

    #[test]
    fn admin_path_refused_or_html_is_silent() {
        let i = inputs(vec![
            fact("admin-path", "https://site.test/admin", 401, "{}"),
            ApiProbeFact {
                content_type: Some("text/html".into()),
                looks_like_json: false,
                ..fact("admin-path", "https://site.test/internal", 200, "<html>")
            },
        ]);
        assert!(admin_path_findings(&i).is_empty());
    }
}
