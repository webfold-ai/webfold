//! SPF lookup counting (RFC 7208 §4.6.4). It follows `include`, `redirect`, and the `a`, `mx`,
//! `ptr` and `exists` terms recursively, counts each DNS-querying term, and counts void lookups
//! (queries with no answer). Receivers return a permanent error when the count passes 10 or the
//! void count passes 2.
//!
//! This counts every term in every reached record, so it is the worst-case count. A real receiver
//! stops at the first matching term, which can lower the count for a given sender.

use std::collections::{HashSet, VecDeque};
use std::net::SocketAddr;

use super::audit::{classify_spf, SpfStatus};
use super::RecordType;

const LOOKUP_LIMIT: usize = 10;
const VOID_LIMIT: usize = 2;
const MAX_DEPTH: usize = 10;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SpfLookupReport {
    pub domain: String,
    pub lookups: usize,
    pub void_lookups: usize,
    /// `pass_limits` (within both limits), `exceeds_lookup_limit`, `exceeds_void_limit`,
    /// `permerror` (more than one SPF record, or a loop), `temperror` (a lookup failed), or
    /// `no_spf_record`.
    pub verdict: &'static str,
    /// One line per term or record, in the order it was reached.
    pub trace: Vec<String>,
    pub errors: Vec<String>,
}

/// The mechanism or modifier name, its argument, and the domain it queries, if any.
fn parse_term(term: &str, current: &str) -> Option<(&'static str, String)> {
    let body = term
        .trim_start_matches(['+', '-', '~', '?'])
        .to_ascii_lowercase();
    let arg_after = |prefix: &str| body.strip_prefix(prefix).map(str::to_string);
    if let Some(d) = arg_after("include:") {
        return Some(("include", d));
    }
    if let Some(d) = arg_after("redirect=") {
        return Some(("redirect", d));
    }
    if let Some(d) = arg_after("exists:") {
        return Some(("exists", d));
    }
    for name in ["a", "mx"] {
        if body == name {
            return Some((if name == "a" { "a" } else { "mx" }, current.to_string()));
        }
        if let Some(rest) = body.strip_prefix(name) {
            if let Some(target) = rest
                .strip_prefix(':')
                .or_else(|| rest.strip_prefix('/').map(|_| ""))
            {
                let target = target.split('/').next().unwrap_or("");
                let target = if target.is_empty() { current } else { target };
                return Some((if name == "a" { "a" } else { "mx" }, target.to_string()));
            }
        }
    }
    if body == "ptr" || body.starts_with("ptr:") {
        return Some(("ptr", current.to_string()));
    }
    None
}

/// True when the answer set for `name` is empty, which RFC 7208 §4.6.4 counts as a void lookup.
async fn is_void(server: SocketAddr, name: &str, kind: RecordType) -> Result<bool, String> {
    let reply = super::query_at(server, name, kind).await?;
    Ok(!reply.answers.iter().any(|a| a.rtype == kind as u16))
}

/// Counts the SPF lookups that `domain`'s policy can cause.
pub async fn count_at(server: SocketAddr, domain: &str) -> SpfLookupReport {
    let mut report = SpfLookupReport {
        domain: domain.to_string(),
        lookups: 0,
        void_lookups: 0,
        verdict: "pass_limits",
        trace: Vec::new(),
        errors: Vec::new(),
    };
    let mut queue: VecDeque<(String, usize)> = VecDeque::from([(domain.to_string(), 0)]);
    let mut visited: HashSet<String> = HashSet::new();

    while let Some((current, depth)) = queue.pop_front() {
        if depth > MAX_DEPTH {
            report.verdict = "permerror";
            report.errors.push(format!(
                "include/redirect nesting exceeds {MAX_DEPTH} at {current}"
            ));
            continue;
        }
        if !visited.insert(current.clone()) {
            report.verdict = "permerror";
            report
                .errors
                .push(format!("loop: {current} is reached again"));
            continue;
        }
        let txt = match super::txt_at(server, &current).await {
            Ok(txt) => txt,
            Err(e) => {
                if report.verdict == "pass_limits" {
                    report.verdict = "temperror";
                }
                report.errors.push(format!("TXT {current}: {e}"));
                continue;
            }
        };
        let record = match classify_spf(&txt) {
            SpfStatus::Found(record) => record,
            SpfStatus::Multiple(n) => {
                report.verdict = "permerror";
                report.errors.push(format!("{current} has {n} SPF records"));
                continue;
            }
            SpfStatus::Missing | SpfStatus::Unavailable(_) => {
                if depth == 0 {
                    report.verdict = "no_spf_record";
                } else {
                    report.errors.push(format!("{current} has no SPF record"));
                    if report.verdict == "pass_limits" {
                        report.verdict = "permerror";
                    }
                }
                continue;
            }
        };
        report.trace.push(format!("{current}: {record}"));

        for term in record.split_whitespace().skip(1) {
            let Some((kind, target)) = parse_term(term, &current) else {
                continue;
            };
            match kind {
                "include" | "redirect" => {
                    report.lookups += 1;
                    report
                        .trace
                        .push(format!("  {kind} -> {target} (lookup {})", report.lookups));
                    queue.push_back((target, depth + 1));
                }
                "ptr" => {
                    report.lookups += 1;
                    report
                        .trace
                        .push(format!("  ptr (lookup {})", report.lookups));
                }
                "a" | "mx" | "exists" => {
                    report.lookups += 1;
                    let query_kind = match kind {
                        "a" | "exists" => RecordType::A,
                        _ => RecordType::Mx,
                    };
                    match is_void(server, &target, query_kind).await {
                        Ok(true) => {
                            report.void_lookups += 1;
                            report.trace.push(format!(
                                "  {kind} {target}: void (lookup {})",
                                report.lookups
                            ));
                        }
                        Ok(false) => report
                            .trace
                            .push(format!("  {kind} {target} (lookup {})", report.lookups)),
                        Err(e) => {
                            if report.verdict == "pass_limits" {
                                report.verdict = "temperror";
                            }
                            report.errors.push(format!("{kind} {target}: {e}"));
                        }
                    }
                }
                _ => {}
            }
        }
    }

    if report.verdict == "pass_limits" {
        if report.lookups > LOOKUP_LIMIT {
            report.verdict = "exceeds_lookup_limit";
        } else if report.void_lookups > VOID_LIMIT {
            report.verdict = "exceeds_void_limit";
        }
    }
    report
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_term_reads_each_lookup_term_and_its_target() {
        assert_eq!(
            parse_term("include:_spf.example.test", "x.test"),
            Some(("include", "_spf.example.test".to_string()))
        );
        assert_eq!(
            parse_term("-redirect=other.test", "x.test"),
            Some(("redirect", "other.test".to_string()))
        );
        assert_eq!(parse_term("a", "x.test"), Some(("a", "x.test".to_string())));
        assert_eq!(
            parse_term("a:hosts.test/24", "x.test"),
            Some(("a", "hosts.test".to_string()))
        );
        assert_eq!(
            parse_term("mx/28", "x.test"),
            Some(("mx", "x.test".to_string()))
        );
        assert_eq!(
            parse_term("exists:%{i}.test", "x.test"),
            Some(("exists", "%{i}.test".to_string()))
        );
        assert_eq!(
            parse_term("ptr", "x.test"),
            Some(("ptr", "x.test".to_string()))
        );
        assert_eq!(parse_term("ip4:192.0.2.1", "x.test"), None);
        assert_eq!(parse_term("all", "x.test"), None);
        assert_eq!(
            parse_term("amazon", "x.test"),
            None,
            "a bare word starting with a is not the a mechanism"
        );
    }

    #[tokio::test]
    async fn counts_includes_and_mechanisms_through_the_resolver() {
        use super::super::fake::{example_zone, spawn_resolver, txt_rdata, ZoneReply};
        let mut zone = example_zone();
        zone.push((
            "_spf.example.test",
            16,
            ZoneReply::Records(vec![(16, txt_rdata("v=spf1 ip4:192.0.2.0/24 a mx -all"))]),
        ));
        zone.push((
            "_spf.example.test",
            1,
            ZoneReply::Records(vec![(1, vec![192, 0, 2, 9])]),
        ));
        zone.push((
            "_spf.example.test",
            15,
            ZoneReply::Records(vec![(15, vec![0, 10, 0xc0, 12])]),
        ));
        // Replace the apex SPF record with one that has an include, a void a: term, and an mx.
        zone.retain(|(name, t, _)| !(*name == "example.test" && *t == 16));
        zone.push((
            "example.test",
            16,
            ZoneReply::Records(vec![(
                16,
                txt_rdata("v=spf1 include:_spf.example.test a:nohost.example.test mx -all"),
            )]),
        ));
        zone.push(("nohost.example.test", 1, ZoneReply::Records(vec![])));
        let server = spawn_resolver(zone).await;

        let report = count_at(server, "example.test").await;
        // include (1), a:nohost (2, void), mx (3), then the nested include's a and mx (4 and 5).
        assert_eq!(report.lookups, 5, "trace: {:#?}", report.trace);
        assert_eq!(report.void_lookups, 1);
        assert_eq!(report.verdict, "pass_limits", "trace: {:#?}", report.trace);
        assert!(report.errors.is_empty(), "got {:?}", report.errors);
    }

    #[tokio::test]
    async fn reports_no_record_and_loops_without_hanging() {
        use super::super::fake::{example_zone, spawn_resolver, txt_rdata, ZoneReply};
        let mut zone = example_zone();
        zone.push((
            "loop-a.test",
            16,
            ZoneReply::Records(vec![(16, txt_rdata("v=spf1 include:loop-b.test -all"))]),
        ));
        zone.push((
            "loop-b.test",
            16,
            ZoneReply::Records(vec![(16, txt_rdata("v=spf1 include:loop-a.test -all"))]),
        ));
        let server = spawn_resolver(zone).await;

        let none = count_at(server, "no-spf.test").await;
        assert_eq!(none.verdict, "no_spf_record");

        let looped = count_at(server, "loop-a.test").await;
        assert_eq!(looped.verdict, "permerror");
        assert!(looped.errors.iter().any(|e| e.starts_with("loop:")));
    }

    #[tokio::test]
    async fn flags_more_than_ten_lookups_at_the_top_level() {
        use super::super::fake::{example_zone, spawn_resolver, txt_rdata, ZoneReply};
        let mut zone = example_zone();
        let terms: String = (0..11).map(|i| format!("include:h{i}.big.test ")).collect();
        zone.push((
            "big.test",
            16,
            ZoneReply::Records(vec![(16, txt_rdata(&format!("v=spf1 {terms}-all")))]),
        ));
        for i in 0..11 {
            let name: &'static str = Box::leak(format!("h{i}.big.test").into_boxed_str());
            zone.push((
                name,
                16,
                ZoneReply::Records(vec![(16, txt_rdata("v=spf1 -all"))]),
            ));
        }
        let server = spawn_resolver(zone).await;
        let report = count_at(server, "big.test").await;
        assert_eq!(report.lookups, 11);
        assert_eq!(report.verdict, "exceeds_lookup_limit");
    }

    #[tokio::test]
    async fn flags_more_than_two_void_lookups() {
        use super::super::fake::{example_zone, spawn_resolver, txt_rdata, ZoneReply};
        let mut zone = example_zone();
        // Three a: terms whose names do not exist. Each is a void lookup, and three is over the
        // RFC 7208 limit of two, even though the lookup count (3) is under 10.
        zone.push((
            "void.test",
            16,
            ZoneReply::Records(vec![(
                16,
                txt_rdata("v=spf1 a:v1.test a:v2.test a:v3.test -all"),
            )]),
        ));
        let server = spawn_resolver(zone).await;
        let report = count_at(server, "void.test").await;
        assert_eq!(report.lookups, 3);
        assert_eq!(report.void_lookups, 3);
        assert_eq!(report.verdict, "exceeds_void_limit");
    }
}
