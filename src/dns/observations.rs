//! Conservative agreement and change detection for already-collected DNS observations.
//! Inspired by OWASP Amass resolve's multi-resolver corroboration, not a port.
//! No discovery, network I/O, authorization, or DNSSEC verdicts are provided here.

use std::collections::{BTreeMap, BTreeSet};

const MAX_OBSERVERS: usize = 16;
const MAX_RECORDS: usize = 1024;
const MAX_RECORD_BYTES: usize = 8192;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Agreement {
    /// A strict majority of configured observers returned the same record set,
    /// and no successful observer disagrees. Empty is only observed emptiness.
    Agreed { records: Vec<String>, answered: usize, configured: usize },
    Divergent { answered: usize, configured: usize },
    Insufficient { answered: usize, configured: usize },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Observation {
    scope: String,
    name: String,
    qtype: u16,
    observed_unix: u64,
    observers: Vec<String>,
    pub agreement: Agreement,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Change {
    Unchanged,
    /// Record-set difference, not evidence of asset ownership or confirmed deletion.
    Records { added: Vec<String>, removed: Vec<String> },
    Inconclusive,
}

/// Group by sorted, deduplicated *exact* record strings, not wire ordering.
/// Failures never become empty answers. Do not call a split-horizon or CDN
/// response malicious just because resolvers differ.
pub fn summarize(results: &[(&str, Result<Vec<String>, String>)]) -> Result<Agreement, String> {
    if results.len() < 2 || results.len() > MAX_OBSERVERS {
        return Err("DNS evidence: expected 2..=16 configured observers".into());
    }
    let mut ids = BTreeSet::new();
    let mut groups: BTreeMap<Vec<String>, usize> = BTreeMap::new();
    let mut answered = 0;
    for (id, response) in results {
        if id.is_empty() || id.len() > 128 || id.chars().any(char::is_control) || !ids.insert(*id) {
            return Err("DNS evidence: invalid or duplicate observer identity".into());
        }
        if let Ok(records) = response {
            if records.len() > MAX_RECORDS || records.iter().any(|r| r.len() > MAX_RECORD_BYTES) {
                return Err("DNS evidence: record budget exceeded".into());
            }
            let canonical: Vec<_> = records.iter().cloned().collect::<BTreeSet<_>>().into_iter().collect();
            *groups.entry(canonical).or_insert(0) += 1;
            answered += 1;
        }
    }
    let configured = results.len();
    if groups.len() > 1 {
        return Ok(Agreement::Divergent { answered, configured });
    }
    if answered < 2 || answered <= configured / 2 {
        return Ok(Agreement::Insufficient { answered, configured });
    }
    let (records, _) = groups.into_iter().next().ok_or("DNS evidence: missing answer set")?;
    Ok(Agreement::Agreed { records, answered, configured })
}

/// Build a time-stamped observation from trusted caller metadata. Scope is a
/// comparison boundary only, not an ACL or permission to contact an asset.
pub fn observation(scope: &str, name: &str, qtype: u16, observed_unix: u64,
    results: &[(&str, Result<Vec<String>, String>)]) -> Result<Observation, String> {
    let name = name.strip_suffix('.').unwrap_or(name).to_ascii_lowercase();
    if scope.is_empty() || scope.len() > 128 || scope.chars().any(char::is_control) ||
       name.is_empty() || name.len() > 253 || qtype == 0 || observed_unix == 0 ||
       !name.split('.').all(|l| !l.is_empty() && l.len() <= 63 &&
           l.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')) {
        return Err("DNS evidence: invalid scope, name, type or time".into());
    }
    let agreement = summarize(results)?;
    let mut observers: Vec<_> = results.iter().map(|(id, _)| id.to_string()).collect();
    observers.sort();
    Ok(Observation { scope: scope.into(), name, qtype, observed_unix, observers, agreement })
}

pub fn compare(old: &Observation, new: &Observation) -> Result<Change, String> {
    if old.scope != new.scope || old.name != new.name || old.qtype != new.qtype ||
        old.observers != new.observers || old.observed_unix >= new.observed_unix {
        return Err("DNS evidence: incompatible observation identity, cohort or time".into());
    }
    let (Agreement::Agreed { records: a, .. }, Agreement::Agreed { records: b, .. }) =
        (&old.agreement, &new.agreement) else { return Ok(Change::Inconclusive); };
    let a: BTreeSet<_> = a.iter().collect();
    let b: BTreeSet<_> = b.iter().collect();
    if a == b { return Ok(Change::Unchanged); }
    Ok(Change::Records {
        added: b.difference(&a).map(|s| (*s).clone()).collect(),
        removed: a.difference(&b).map(|s| (*s).clone()).collect(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    fn ok(v: &[&str]) -> Result<Vec<String>, String> { Ok(v.iter().map(|x| x.to_string()).collect()) }
    fn failed() -> Result<Vec<String>, String> { Err("timeout".into()) }
    #[test]
    fn ordering_dedup_and_failures() {
        let a = [("a",ok(&["two","one","one"])),("b",ok(&["one","two"])),("c",ok(&["two","one"])),("d",failed())];
        assert_eq!(summarize(&a).unwrap(), Agreement::Agreed { records: vec!["one".into(),"two".into()],answered:3,configured:4 });
        let a = [("a",failed()),("b",failed()),("c",failed()),("d",failed())];
        assert!(matches!(summarize(&a).unwrap(),Agreement::Insufficient{answered:0,..}));
        assert!(summarize(&[("a",ok(&[])),("a",ok(&[]))]).is_err());
    }
    #[test]
    fn empty_and_disagreement() {
        let a=[("a",ok(&[])),("b",ok(&[])),("c",failed()),("d",failed())];
        assert!(matches!(summarize(&a).unwrap(),Agreement::Insufficient{..}));
        let a=[("a",ok(&[])),("b",ok(&["data"])),("c",ok(&["data"])),("d",ok(&["data"]))];
        assert!(matches!(summarize(&a).unwrap(),Agreement::Divergent{..}));
    }
    #[test]
    fn comparable_time_series() {
        let a=[("r1",ok(&["192.0.2.1"])),("r2",ok(&["192.0.2.1"]))];
        let b=[("r1",ok(&["192.0.2.2"])),("r2",ok(&["192.0.2.2"]))];
        let old=observation("fixture","Example.TEST.",1,1,&a).unwrap();
        let new=observation("fixture","example.test",1,2,&b).unwrap();
        assert_eq!(compare(&old,&new).unwrap(),Change::Records{added:vec!["192.0.2.2".into()],removed:vec!["192.0.2.1".into()]});
        let unknown=observation("fixture","example.test",1,3,&[("r1",failed()),("r2",failed())]).unwrap();
        assert_eq!(compare(&new,&unknown).unwrap(),Change::Inconclusive);
        assert!(compare(&new,&old).is_err());
        let cross=observation("other","example.test",1,3,&b).unwrap();
        assert!(compare(&new,&cross).is_err());
    }
}
