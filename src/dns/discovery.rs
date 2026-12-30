//! Independent domain discovery input normalization. No network or storage side effects.
//! Source approval and registrable-domain classification are supplied by the trusted
//! acquisition caller (e.g. the source-rights registry and pinned public suffix data).
//! A candidate is not a DNS result, proof of ownership, or an Australian business.
use std::collections::BTreeSet;

const MAX_ROWS: usize = 10_000;
const MAX_TIME: u64 = 253_402_300_799;

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub enum DiscoverySource {
    CommonCrawl,
    WebfoldCrawl,
    CertificateTransparency,
    OrganisationCatalogue,
    RegistryWebsite,
    AuthorisedZoneExport,
}

#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub struct Provenance {
    pub source: DiscoverySource,
    /// Opaque source/review IDs resolved by the trusted caller; not a signed URL.
    pub source_ref: String,
    pub review_ref: String,
    pub artifact_sha256: String,
    pub observed_at: u64,
}

#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub struct Candidate {
    pub host: String,
    pub registrable_domain: String,
    pub provenance: Provenance,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Refusal {
    InvalidHost,
    InvalidProvenance,
    OutsideDomain,
    UnreviewedSource,
    BatchLimit,
}

/// The caller must apply an actual source-rights decision; this trait is not a
/// means to infer approval from an input file or discover a missing source.
pub trait DiscoveryPolicy {
    fn permits(&self, provenance: &Provenance) -> bool;
    /// Return the registrable domain using a pinned PSL with private suffixes.
    /// An unknown/public-suffix-only/unroutable name must return None.
    fn registrable_domain(&self, host: &str) -> Option<String>;
}

fn opaque_ref(s: &str) -> bool {
    !s.is_empty() && s.len() <= 128 && s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}
fn sha256(s: &str) -> bool {
    s.len() == 64 && s.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

/// Accept a bare DNS host (ASCII/IDNA A-label), not a URL, IP, wildcard, or service
/// label. Upstream URL parsers and IDNA normalization must run before this boundary.
pub fn canonical_host(input: &str) -> Result<String, Refusal> {
    if !input.is_ascii() || input.len() > 254 || input.trim() != input {
        return Err(Refusal::InvalidHost);
    }
    let host = input.strip_suffix('.').unwrap_or(input).to_ascii_lowercase();
    if host.len() > 253 || !host.contains('.') || host.parse::<std::net::IpAddr>().is_ok() {
        return Err(Refusal::InvalidHost);
    }
    let mut labels = host.split('.');
    if !labels.all(|label| {
        !label.is_empty() && label.len() <= 63 && !label.starts_with('-') && !label.ends_with('-')
            && label.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
    }) {
        return Err(Refusal::InvalidHost);
    }
    let tld = host.rsplit('.').next().ok_or(Refusal::InvalidHost)?;
    if !tld.bytes().any(|b| b.is_ascii_alphabetic())
        || matches!(tld, "local" | "localhost" | "test" | "invalid" | "example" | "onion" | "internal")
    {
        return Err(Refusal::InvalidHost);
    }
    Ok(host)
}

pub fn candidate(
    host: &str,
    provenance: &Provenance,
    policy: &impl DiscoveryPolicy,
    now: u64,
) -> Result<Candidate, Refusal> {
    let host = canonical_host(host)?;
    if !opaque_ref(&provenance.source_ref) || !opaque_ref(&provenance.review_ref)
        || !sha256(&provenance.artifact_sha256) || provenance.observed_at == 0
        || provenance.observed_at > now || now > MAX_TIME
        || provenance.source_ref.to_ascii_lowercase().contains("activedns")
        || provenance.review_ref.to_ascii_lowercase().contains("activedns")
    {
        return Err(Refusal::InvalidProvenance);
    }
    if !policy.permits(provenance) {
        return Err(Refusal::UnreviewedSource);
    }
    let domain = policy.registrable_domain(&host).ok_or(Refusal::InvalidHost)?;
    if canonical_host(&domain)? != domain
        || (host != domain && !host.strip_suffix(&domain).is_some_and(|prefix| prefix.ends_with('.')))
    {
        return Err(Refusal::OutsideDomain);
    }
    Ok(Candidate { host, registrable_domain: domain, provenance: provenance.clone() })
}

/// Bounded deterministic deduplication per input shard. Retain distinct source
/// observations even for the same hostname. Global deduplication belongs to the
/// durable index, not a RAM set of every Australian domain.
pub fn collect_batch<'a>(
    rows: impl IntoIterator<Item = (&'a str, &'a Provenance)>,
    policy: &impl DiscoveryPolicy,
    now: u64,
) -> Result<Vec<Candidate>, Refusal> {
    let mut records = BTreeSet::new();
    for (i, (host, proof)) in rows.into_iter().enumerate() {
        if i >= MAX_ROWS {
            return Err(Refusal::BatchLimit);
        }
        records.insert(candidate(host, proof, policy, now)?);
    }
    Ok(records.into_iter().collect())
}

/// A result from the existing resolver is separate from the discovery claim.
/// Current Webfold bulk DNS reports collapse NXDOMAIN and NODATA: never infer
/// either from an empty report. New typed resolver receipts may distinguish them.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DnsOutcome {
    Answer,
    NoRecordsUnclassified,
    NxDomain,
    NoData,
    Timeout,
    ServFail,
    Refused,
    Unavailable,
}

pub fn legacy_dns_outcome(has_records: bool, lookup_failed: bool) -> DnsOutcome {
    if lookup_failed {
        DnsOutcome::Unavailable
    } else if has_records {
        DnsOutcome::Answer
    } else {
        DnsOutcome::NoRecordsUnclassified
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    struct FixturePolicy;
    impl DiscoveryPolicy for FixturePolicy {
        fn permits(&self, p: &Provenance) -> bool { p.review_ref == "approved-fixture" }
        fn registrable_domain(&self, host: &str) -> Option<String> {
            if host == "sample.com.au" || host.ends_with(".sample.com.au") { Some("sample.com.au".into()) }
            else if host == "sample.com" || host.ends_with(".sample.com") { Some("sample.com".into()) }
            else { None }
        }
    }
    fn proof(source: DiscoverySource) -> Provenance {
        Provenance { source, source_ref: "fixture".into(), review_ref: "approved-fixture".into(),
            artifact_sha256: "a".repeat(64), observed_at: 50 }
    }
    #[test]
    fn strict_hosts_and_suffix_boundaries() {
        let p=proof(DiscoverySource::CommonCrawl);
        assert_eq!(candidate("WWW.Sample.COM.AU.",&p,&FixturePolicy,100).unwrap().registrable_domain,"sample.com.au");
        for bad in ["*.sample.com","127.0.0.1","x.sample.com.evil.com","https://sample.com",
            "sample.com..","sample.com@evil.com","_acme.sample.com","bad-.sample.com","sample.local"] {
            assert!(candidate(bad,&p,&FixturePolicy,100).is_err(),"{bad}");
        }
    }
    #[test]
    fn dedup_keeps_independent_provenance_and_com() {
        let a=proof(DiscoverySource::CommonCrawl);
        let b=proof(DiscoverySource::WebfoldCrawl);
        let batch=collect_batch([("sample.com",&a),("SAMPLE.COM.",&a),("sample.com",&b)],
            &FixturePolicy,100).unwrap();
        assert_eq!(batch.len(),2);
        assert!(batch.iter().all(|x| x.registrable_domain=="sample.com"));
    }
    #[test]
    fn source_review_and_time_required() {
        let mut p=proof(DiscoverySource::CommonCrawl);
        p.review_ref="unknown".into();
        assert_eq!(candidate("sample.com",&p,&FixturePolicy,100),Err(Refusal::UnreviewedSource));
        p.review_ref="approved-fixture".into();p.source_ref="activedns-copy".into();
        assert_eq!(candidate("sample.com",&p,&FixturePolicy,100),Err(Refusal::InvalidProvenance));
        p.source_ref="fixture".into();p.observed_at=101;
        assert_eq!(candidate("sample.com",&p,&FixturePolicy,100),Err(Refusal::InvalidProvenance));
    }
    #[test]
    fn bounded_even_when_every_row_is_a_duplicate() {
        let p=proof(DiscoverySource::CommonCrawl);
        assert_eq!(collect_batch(std::iter::repeat(("sample.com",&p)).take(MAX_ROWS+1),
            &FixturePolicy,100),Err(Refusal::BatchLimit));
    }
    #[test]
    fn resolver_unknown_is_not_negative() {
        assert_eq!(legacy_dns_outcome(false,false),DnsOutcome::NoRecordsUnclassified);
        assert_eq!(legacy_dns_outcome(true,true),DnsOutcome::Unavailable);
        assert_eq!(legacy_dns_outcome(true,false),DnsOutcome::Answer);
    }
}
