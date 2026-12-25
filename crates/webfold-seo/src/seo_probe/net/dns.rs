//! Agent discovery records in DNS: the `_agents` SVCB records a site publishes, read through
//! DNS-over-HTTPS JSON resolvers.
//!
//! The DNS-AID draft publishes agent surfaces as SVCB (RFC 9460) records under `_agents.<host>`:
//! `_index`, `_mcp`, `_a2a` and `_entries`. An alias record (priority 0) points at another name;
//! a service record carries the target host, an `alpn` (the protocols the surface speaks, `mcp`
//! among them) and a `port`. A TXT record on the service owner carries hints such as `proto=mcp`
//! and `path=/mcp`.
//!
//! This module holds the facts and the DoH JSON presentation parser. The collection lives in
//! `super::probes::agent_dns`; the records-versus-site cross-check lives in
//! `crate::seo_rules::geo::discovery`.
//!
//! Attribution: the check's behaviour (entry points, alias chains, TXT hints and the
//! records-versus-site cross-check) is a clean-room reimplementation of the `--dns` check of
//! is-agent-ready onto webfold's probe and finding model; the upstream code is not copied.
//! See the root NOTICE.

use std::collections::BTreeMap;

/// The record labels the collector asks for under `_agents.<host>`.
pub const ENTRY_POINTS: [&str; 4] = ["_index", "_mcp", "_a2a", "_entries"];
/// SVCB and TXT RDATA types in a DoH JSON answer.
pub const SVCB_TYPE: u16 = 64;
pub const TXT_TYPE: u16 = 16;
/// DNS response codes a resolver answers with: NOERROR (0) and NXDOMAIN (3) are definitive.
pub const NXDOMAIN: i64 = 3;
/// The public DoH JSON endpoints the collector asks, in order. Two resolvers, so a stale cache
/// at one does not decide the verdict alone.
pub const RESOLVERS: [(&str, &str); 2] = [
    ("cloudflare", "https://cloudflare-dns.com/dns-query"),
    ("google", "https://dns.google/resolve"),
];

/// One SVCB record of the answer, in the shape the site cross-check reads.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SvcbRecord {
    /// The entry point the record was found under, without the host (`_mcp`).
    pub entry_point: String,
    /// The owner name the chain resolved to (after alias hops), lowercase, no trailing dot.
    pub owner: String,
    /// 0 marks an alias record; service records carry a positive priority.
    pub priority: u16,
    /// The record's target name, lowercase, no trailing dot; empty when the record targets its
    /// own owner (`.`).
    pub target: String,
    /// The `alpn` service parameter values, in record order.
    pub alpn: Vec<String>,
    /// The `port` service parameter, when present.
    pub port: Option<u16>,
    /// The TXT hints of the service owner (`proto`, `path`, ...), lowercase keys.
    pub hints: BTreeMap<String, String>,
}

impl SvcbRecord {
    /// The host a client would connect to: the record's target, or its owner when the record
    /// targets the owner itself.
    pub fn connect_host(&self) -> &str {
        if self.target.is_empty() {
            &self.owner
        } else {
            &self.target
        }
    }
}

/// What the collector learned about the `_agents` records of one origin host. `None` on the
/// whole field means the host has no name the check applies to (an IP address, a reserved or
/// fixture name): the records were never asked for. Every other gap is inside the facts.
#[derive(Debug, Clone, Default)]
pub struct AgentDnsFacts {
    /// The host the records were asked for (lowercase, no trailing dot).
    pub host: String,
    /// The service records resolved, entry point by entry point. Empty when no record resolves.
    pub records: Vec<SvcbRecord>,
    /// Whether the two resolvers returned the same record set. None when a resolver failed.
    pub resolvers_agree: Option<bool>,
    /// What went wrong per resolver or per chain, when something did: a failed query, a resolver
    /// disagreement, an alias that points nowhere. Empty when everything resolved cleanly.
    pub notes: Vec<String>,
    /// Why collection stopped early, when it did: the request budget, or every resolver failing.
    pub error: Option<String>,
}

/// One whitespace-separated token run of an SVCB presentation string, honouring quoted values.
fn tokens(data: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let mut start = None;
    let mut quoted = false;
    let mut escaped = false;
    for (i, c) in data.char_indices() {
        if escaped {
            escaped = false;
            continue;
        }
        match c {
            '\\' if quoted => escaped = true,
            '"' => quoted = !quoted,
            _ if !quoted && c.is_ascii_whitespace() => {
                if let Some(s) = start.take() {
                    out.push(&data[s..i]);
                }
            }
            _ => {
                start.get_or_insert(i);
            }
        }
    }
    if let Some(s) = start {
        out.push(&data[s..]);
    }
    out
}

/// The `value` of `key=value` with its quotes and escapes removed.
fn unquote(value: &str) -> String {
    let v = value.strip_prefix('"').unwrap_or(value);
    let v = v.strip_suffix('"').unwrap_or(v);
    v.replace("\\\"", "\"").replace("\\\\", "\\")
}

/// Parses one SVCB record's RDATA in presentation form: `priority target [params...]`.
/// Returns (priority, target without the trailing dot, alpn values, port).
pub fn parse_svcb(data: &str) -> Option<(u16, String, Vec<String>, Option<u16>)> {
    let parts = tokens(data);
    let priority: u16 = parts.first()?.parse().ok()?;
    let target = parts.get(1)?;
    let target = target
        .strip_suffix('.')
        .unwrap_or(target)
        .to_ascii_lowercase();
    let mut alpn = Vec::new();
    let mut port = None;
    for token in &parts[2..] {
        let Some((key, value)) = token.split_once('=') else {
            continue;
        };
        match key.to_ascii_lowercase().as_str() {
            "alpn" => {
                alpn.extend(
                    unquote(value)
                        .split(',')
                        .map(|a| a.trim().to_ascii_lowercase()),
                );
                alpn.retain(|a| !a.is_empty());
            }
            "port" => port = unquote(value).trim().parse().ok(),
            _ => {}
        }
    }
    Some((priority, target, alpn, port))
}

/// Parses one TXT record's RDATA in presentation form (a character string, possibly quoted).
pub fn parse_txt(data: &str) -> String {
    unquote(data)
}

/// Parses a DoH JSON answer body. Returns the response code and, for the asked type, the
/// presentation-form RDATA of every answer whose owner name matches `name`. A code the resolver
/// answers without an `Answer` array (NXDOMAIN) comes back with no data.
pub fn parse_doh_json(body: &str, name: &str, rdata_type: u16) -> Option<(i64, Vec<String>)> {
    let doc: serde_json::Value = serde_json::from_str(body).ok()?;
    let status = doc.get("Status")?.as_i64()?;
    let mut out = Vec::new();
    let wanted = format!("{}.", name.trim_end_matches('.').to_ascii_lowercase());
    let answers = doc.get("Answer").and_then(|a| a.as_array());
    for answer in answers.into_iter().flatten() {
        let owner = answer.get("name")?.as_str()?.to_ascii_lowercase();
        let kind = answer.get("type")?.as_u64()? as u16;
        if kind == rdata_type && owner == wanted {
            if let Some(data) = answer.get("data").and_then(|d| d.as_str()) {
                out.push(data.to_string());
            }
        }
    }
    Some((status, out))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn svcb_presentation_parses() {
        let (priority, target, alpn, port) =
            parse_svcb("1 target.example. alpn=h3,h2 port=\"8443\"").unwrap();
        assert_eq!(
            (priority, target.as_str(), port),
            (1, "target.example", Some(8443))
        );
        assert_eq!(alpn, vec!["h3", "h2"]);

        let (priority, target, alpn, port) = parse_svcb("0 public-mcp.example.").unwrap();
        assert_eq!(
            (priority, target.as_str(), port),
            (0, "public-mcp.example", None)
        );
        assert!(alpn.is_empty());

        let (_, _, alpn, _) = parse_svcb("1 . alpn=\"mcp\"").unwrap();
        assert_eq!(alpn, vec!["mcp"]);
        // The owner-itself target is the empty string.
        assert_eq!(parse_svcb("1 .").unwrap().1, "");
    }

    #[test]
    fn doh_json_answers_are_read_by_name_and_type() {
        let body = r#"{"Status":0,"Answer":[
            {"name":"_mcp._agents.example.com.","type":64,"TTL":300,"data":"1 . alpn=h2,mcp"},
            {"name":"_mcp._agents.example.com.","type":16,"TTL":300,"data":"\"proto=mcp\""},
            {"name":"other.example.com.","type":64,"TTL":300,"data":"9 wrong.owner. alpn=h2"}]}"#;
        let (status, data) = parse_doh_json(body, "_mcp._agents.example.com", SVCB_TYPE).unwrap();
        assert_eq!(status, 0);
        assert_eq!(data, vec!["1 . alpn=h2,mcp"]);
        let (_, txt) = parse_doh_json(body, "_mcp._agents.example.com", TXT_TYPE).unwrap();
        assert_eq!(txt, vec!["\"proto=mcp\""]);
        assert!(parse_doh_json("{\"Status\":3}", "x", SVCB_TYPE).unwrap().0 == NXDOMAIN);
    }

    #[test]
    fn txt_hints_are_unquoted_and_split() {
        assert_eq!(parse_txt("\"proto=mcp\""), "proto=mcp");
        assert_eq!(parse_txt("path=/mcp"), "path=/mcp");
    }
}
