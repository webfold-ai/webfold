//! The lookup.disclose.io answer: the fields read from it, and which of its contacts are routes.
//!
//! A route is a verified contact that belongs to the owner, its authorized agent or a related
//! party. A guess (`inferred`, such as `security@` by convention) and a coordinator (`CERT/CC`)
//! are never routes: the first is unverified, the second is not the owner's contact. The API's
//! recommended contact comes first and a value appears once.
//!
//! Text from the API is made safe to print before it reaches a row: control characters are
//! replaced, whitespace is collapsed and length is bounded. Every field is optional, so an
//! answer that lacks one yields a shorter row rather than an error.

use serde::{Deserialize, Serialize};
use serde_json::Value;

/// Longest piece of text (an owner, a label) kept from the API.
const MAX_TEXT: usize = 120;
/// Longest contact value (a URL or an address) kept from the API.
const MAX_VALUE: usize = 512;
/// Route classes that are never a route to the owner.
const NOT_A_ROUTE: [&str; 3] = ["inferred", "coordinator", "none"];

/// The fields read from a `LookupResult`. Nested objects are read leniently: a contact or a
/// summary the shapes below do not fit is dropped, not fatal to the answer.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Answer {
    pub input: Option<String>,
    pub asset_type: Option<String>,
    pub status: Option<String>,
    pub request_id: Option<String>,
    pub attribution: Option<Value>,
    pub contacts: Option<Vec<Value>>,
    pub route_summary: Option<Value>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Attribution {
    organization: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Contact {
    #[serde(rename = "type")]
    kind: Option<String>,
    value: Option<String>,
    confidence: Option<String>,
    source: Option<String>,
    label: Option<String>,
    verified: Option<bool>,
    route_class: Option<String>,
    delivery_agent: Option<String>,
    purpose: Option<String>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
struct RouteSummary {
    route_class: Option<String>,
    recommended_contact_index: Option<u32>,
}

/// One reporting route, ready for a row.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Route {
    /// The channel's type as the API names it (`bug_bounty`, `security_txt`, `psirt`, ...).
    pub kind: String,
    /// How it routes a report: `first_party`, `authorized_agent`, `responsible_operator` or
    /// `related_party`.
    pub route_class: String,
    /// Where the report goes: a URL or an address.
    pub value: String,
    pub confidence: String,
    pub source: String,
    pub label: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub delivery_agent: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub purpose: Option<String>,
    /// The API's recommended contact, first in the list.
    pub recommended: bool,
}

/// Parse a 200 body. `None` when it is not a JSON object.
pub fn parse_answer(body: &str) -> Option<Answer> {
    let value: Value = serde_json::from_str(body).ok()?;
    if !value.is_object() {
        return None;
    }
    serde_json::from_value(value).ok()
}

impl Answer {
    /// The lookup status as reported (`complete`, `partial`, `failed`), or `unknown`.
    pub fn status(&self) -> &str {
        self.status.as_deref().unwrap_or("unknown")
    }

    /// The organization lookup.disclose.io attributes the domain to, if it names one.
    pub fn owner(&self) -> Option<String> {
        let attribution: Attribution = read(&self.attribution)?;
        attribution
            .organization
            .and_then(|o| clean_text(&o, MAX_TEXT))
    }

    /// The verified routes, the API's recommendation first, each value once.
    pub fn routes(&self) -> Vec<Route> {
        let contacts: Vec<Contact> = self
            .contacts
            .as_deref()
            .unwrap_or_default()
            .iter()
            .filter_map(|c| serde_json::from_value(c.clone()).ok())
            .collect();
        let summary: RouteSummary = read(&self.route_summary).unwrap_or_default();
        let mut ordered: Vec<Contact> = contacts;
        if let Some(i) = summary.recommended_contact_index {
            let i = i as usize;
            if i < ordered.len() {
                let recommended = ordered.remove(i);
                ordered.insert(0, recommended);
            }
        }
        let mut routes: Vec<Route> = Vec::new();
        for contact in ordered {
            if contact.verified != Some(true) {
                continue;
            }
            let Some(value) = contact.value.as_deref().and_then(clean_value) else {
                continue;
            };
            let route_class = contact.route_class.as_deref().unwrap_or_default();
            if NOT_A_ROUTE.contains(&route_class) || route_class.is_empty() {
                continue;
            }
            if routes.iter().any(|r| r.value.eq_ignore_ascii_case(&value)) {
                continue;
            }
            routes.push(Route {
                kind: contact
                    .kind
                    .as_deref()
                    .and_then(|k| clean_text(k, 40))
                    .unwrap_or_default(),
                route_class: clean_text(route_class, 40).unwrap_or_default(),
                value,
                confidence: contact
                    .confidence
                    .as_deref()
                    .and_then(|c| clean_text(c, 20))
                    .unwrap_or_default(),
                source: contact
                    .source
                    .as_deref()
                    .and_then(|s| clean_text(s, 80))
                    .unwrap_or_default(),
                label: contact
                    .label
                    .as_deref()
                    .and_then(|l| clean_text(l, MAX_TEXT))
                    .unwrap_or_default(),
                delivery_agent: contact
                    .delivery_agent
                    .and_then(|a| clean_text(&a, MAX_TEXT)),
                purpose: contact.purpose.and_then(|p| clean_text(&p, 20)),
                recommended: routes.is_empty(),
            });
        }
        routes
    }

    /// The route class the API summarises the answer with: the summary's, else the best
    /// route's, else `none`.
    pub fn route_class(&self) -> String {
        let summary: RouteSummary = read(&self.route_summary).unwrap_or_default();
        if let Some(class) = summary.route_class.and_then(|c| clean_text(&c, 40)) {
            return class;
        }
        let routes = self.routes();
        routes
            .first()
            .map(|r| r.route_class.clone())
            .unwrap_or_else(|| "none".to_string())
    }

    /// A coordinator that can be asked when there is no direct route (CERT/CC, a national
    /// CERT): never presented as the owner's contact.
    pub fn coordinator(&self) -> Option<String> {
        self.contacts
            .as_deref()?
            .iter()
            .filter_map(|c| serde_json::from_value::<Contact>(c.clone()).ok())
            .find(|c| c.verified == Some(true) && c.route_class.as_deref() == Some("coordinator"))
            .and_then(|c| c.value.and_then(|v| clean_value(&v)))
    }
}

/// Read a nested object leniently: anything that does not fit is absent.
fn read<T: for<'de> Deserialize<'de>>(value: &Option<Value>) -> Option<T> {
    serde_json::from_value(value.clone()?).ok()
}

/// Text from the API, made safe to print: no control characters, single spaces, at most
/// `limit` characters. `None` when nothing is left.
fn clean_text(s: &str, limit: usize) -> Option<String> {
    let cleaned: String = s
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect();
    let collapsed: Vec<&str> = cleaned.split_whitespace().collect();
    (!collapsed.is_empty()).then(|| collapsed.join(" ").chars().take(limit).collect())
}

/// A contact value from the API: one plain token, no whitespace or control characters, at most
/// `MAX_VALUE` characters. Anything else is not a value.
fn clean_value(s: &str) -> Option<String> {
    let s = s.trim();
    if s.is_empty() || s.len() > MAX_VALUE || s.chars().any(|c| c.is_whitespace() || c.is_control())
    {
        None
    } else {
        Some(s.to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn answer(json: &str) -> Answer {
        parse_answer(json).expect("parses")
    }

    #[test]
    fn missing_fields_are_absent_not_fatal() {
        let a = answer("{}");
        assert_eq!(a.status(), "unknown");
        assert_eq!(a.owner(), None);
        assert_eq!(a.routes(), Vec::<Route>::new());
        assert_eq!(a.route_class(), "none");
        assert_eq!(a.coordinator(), None);
    }

    #[test]
    fn not_an_object_is_not_an_answer() {
        assert!(parse_answer("[]").is_none());
        assert!(parse_answer("null").is_none());
        assert!(parse_answer("<html>").is_none());
        assert!(parse_answer("").is_none());
    }

    #[test]
    fn a_malformed_contact_is_dropped_not_fatal() {
        let a = answer(
            r#"{"status":"complete","contacts":[
                {"type":"security_txt","value":"https://x.example/.well-known/security.txt","verified":true,"routeClass":"first_party"},
                {"type":"email","value":"security@x.example","verified":"yes","routeClass":"first_party"},
                "garbage"],
              "routeSummary":{"recommendedContactIndex":true,"routeClass":"oops"}}"#,
        );
        assert_eq!(a.status(), "complete");
        assert_eq!(a.routes().len(), 1);
        assert_eq!(a.route_class(), "first_party");
    }

    #[test]
    fn text_is_made_safe_to_print() {
        assert_eq!(
            clean_text("Evil\u{1b}[2J\t Corp\n", MAX_TEXT).as_deref(),
            Some("Evil [2J Corp")
        );
        assert_eq!(clean_text("  ", 10), None);
        assert_eq!(
            clean_text(&"A".repeat(5000), 120).map(|s| s.len()),
            Some(120)
        );
        assert_eq!(
            clean_value(" https://example.com/x "),
            Some("https://example.com/x".into())
        );
        assert_eq!(clean_value(""), None);
        assert_eq!(clean_value("a b"), None);
        assert_eq!(clean_value("security@x\u{7f}"), None);
        assert_eq!(clean_value(&"a".repeat(513)), None);
    }

    #[test]
    fn a_route_is_verified_and_not_a_guess_or_a_coordinator() {
        let a = answer(
            r#"{"status":"complete","contacts":[
                {"type":"convention","value":"security@example.com","verified":false,"routeClass":"inferred"},
                {"type":"cert","value":"https://www.kb.cert.org/vuls/report/","verified":true,"routeClass":"coordinator"},
                {"type":"email","value":"security@example.com","verified":true,"routeClass":"inferred"},
                {"type":"psirt","value":"security@example.com","verified":true},
                {"type":"web_form","value":"https://example.com/report","verified":true,"routeClass":"responsible_operator"}]}"#,
        );
        let routes = a.routes();
        assert_eq!(routes.len(), 1, "{routes:?}");
        assert_eq!(routes[0].route_class, "responsible_operator");
        assert_eq!(
            a.coordinator().as_deref(),
            Some("https://www.kb.cert.org/vuls/report/")
        );
        assert_eq!(a.route_class(), "responsible_operator");
    }

    #[test]
    fn the_recommendation_comes_first_and_a_value_appears_once() {
        let a = answer(
            r#"{"status":"complete","contacts":[
                {"type":"email","value":"Security@Example.com","verified":true,"routeClass":"related_party"},
                {"type":"bug_bounty","value":"https://hackerone.com/example","verified":true,"routeClass":"authorized_agent","deliveryAgent":"HackerOne","purpose":"intake"},
                {"type":"security_txt","value":"security@example.com","verified":true,"routeClass":"first_party"}],
              "routeSummary":{"recommendedContactIndex":1,"routeClass":"authorized_agent"}}"#,
        );
        let routes = a.routes();
        assert_eq!(routes.len(), 2, "{routes:?}");
        assert_eq!(routes[0].value, "https://hackerone.com/example");
        assert!(routes[0].recommended);
        assert_eq!(routes[0].delivery_agent.as_deref(), Some("HackerOne"));
        assert_eq!(routes[0].purpose.as_deref(), Some("intake"));
        assert_eq!(routes[1].value, "Security@Example.com");
        assert_eq!(routes[1].route_class, "related_party");
        assert!(!routes[1].recommended);
        assert_eq!(a.route_class(), "authorized_agent");
    }

    #[test]
    fn a_recommendation_out_of_range_is_ignored() {
        let a = answer(
            r#"{"contacts":[{"type":"email","value":"a@example.com","verified":true,"routeClass":"first_party"}],
              "routeSummary":{"recommendedContactIndex":7}}"#,
        );
        assert_eq!(a.routes()[0].value, "a@example.com");
        assert_eq!(a.route_class(), "first_party");
    }

    #[test]
    fn the_owner_is_read_leniently() {
        assert_eq!(
            answer(r#"{"attribution":{"organization":"GitHub"}}"#)
                .owner()
                .as_deref(),
            Some("GitHub")
        );
        assert_eq!(
            answer(r#"{"attribution":{"confidence":"low"}}"#).owner(),
            None
        );
        assert_eq!(answer(r#"{"attribution":"GitHub"}"#).owner(), None);
        assert_eq!(
            answer(r#"{"attribution":{"organization":"  "}}"#).owner(),
            None
        );
    }
}
