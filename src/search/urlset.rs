//! URL canonicalisation, de-duplication and a durable manifest.
//!
//! A bibliography of a thousand links names the same page many ways (`utm_` tails, `www.`-less
//! mirrors, `arxiv.org/pdf/1706.03762v7.pdf` against `/abs/1706.03762`, a DOI as `doi.org` or a
//! publisher URL). [`canonicalize`] folds those to one key; [`UrlSet`] keeps one entry per key and
//! remembers every block that mentioned it.
//!
//! Membership is two-level: a [`Bloom`] filter answers "definitely new" in a handful of bit probes
//! with no allocation, and only a "maybe" is confirmed against the exact table (a hashtrinity
//! `Table` keyed by the 64-bit hash of the canonical string, with the string compared on a hit, so
//! a Bloom false positive or a 64-bit collision never merges two different URLs).

use apeiron::map::hashtrinity::Table;
use serde::{Deserialize, Serialize};

/// Query parameters that identify the visitor or campaign, not the page.
const TRACKING: &[&str] = &[
    "fbclid", "gclid", "dclid", "msclkid", "yclid", "mc_cid", "mc_eid", "igshid", "_hsenc",
    "_hsmi", "ref_src", "ref",
];

fn is_tracking(key: &str) -> bool {
    let k = key.to_ascii_lowercase();
    k.starts_with("utm_") || TRACKING.contains(&k.as_str())
}

/// 64-bit FNV-1a of `s` mixed with `salt`.
fn hash64(s: &str, salt: u64) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325 ^ salt.wrapping_mul(0x9E37_79B9_7F4A_7C15);
    for b in s.bytes() {
        h ^= u64::from(b);
        h = h.wrapping_mul(0x0000_0100_0000_01b3);
    }
    // finaliser (splitmix64) so low bits are usable for bit indexing
    h ^= h >> 30;
    h = h.wrapping_mul(0xbf58_476d_1ce4_e5b9);
    h ^= h >> 27;
    h = h.wrapping_mul(0x94d0_49bb_1331_11eb);
    h ^ (h >> 31)
}

/// A DOI inside a path or string: `10.` + 4-9 digits + `/` + suffix, up to whitespace or a query.
fn find_doi(s: &str) -> Option<String> {
    let i = s.find("10.")?;
    let rest = &s[i..];
    let slash = rest.find('/')?;
    let (reg, suffix) = (&rest[3..slash], &rest[slash + 1..]);
    if !(4..=9).contains(&reg.len())
        || !reg.bytes().all(|b| b.is_ascii_digit())
        || suffix.is_empty()
    {
        return None;
    }
    let end = suffix.find(['?', '#', ' ']).unwrap_or(suffix.len());
    let suffix = suffix[..end].trim_end_matches(['.', ',', ';', ')']);
    (!suffix.is_empty()).then(|| format!("10.{reg}/{}", suffix.to_ascii_lowercase()))
}

/// `1706.03762v7` → `1706.03762`.
fn strip_version(id: &str) -> &str {
    match id.rsplit_once('v') {
        Some((base, ver)) if !ver.is_empty() && ver.bytes().all(|b| b.is_ascii_digit()) => base,
        _ => id,
    }
}

/// Fold `raw` to its canonical key, or `None` for anything that is not a fetchable http(s) URL.
#[must_use]
pub fn canonicalize(raw: &str) -> Option<String> {
    let raw = raw
        .trim()
        .trim_matches(|c| matches!(c, '<' | '>' | '"' | '\''));
    let mut url = url::Url::parse(raw).ok()?;
    if !matches!(url.scheme(), "http" | "https") {
        return None;
    }
    let host = url.host_str()?.to_ascii_lowercase();
    if host.is_empty() {
        return None;
    }
    let path = url.path().to_string();
    // DOIs: doi.org / dx.doi.org / a publisher URL that embeds one.
    if host == "doi.org" || host == "dx.doi.org" {
        let doi = find_doi(&path[1..])?;
        // arXiv's own DOIs name the arXiv record, not a DataCite page
        if let Some(id) = doi.strip_prefix("10.48550/arxiv.") {
            return Some(format!("https://arxiv.org/abs/{}", strip_version(id)));
        }
        return Some(format!("https://doi.org/{doi}"));
    }
    if host == "arxiv.org" || host.ends_with(".arxiv.org") {
        let id = path
            .trim_start_matches('/')
            .trim_start_matches("abs/")
            .trim_start_matches("pdf/")
            .trim_end_matches(".pdf");
        let id = strip_version(id);
        if !id.is_empty() && path != "/" {
            return Some(format!("https://arxiv.org/abs/{id}"));
        }
    }
    if host == "pubmed.ncbi.nlm.nih.gov"
        || (host == "www.ncbi.nlm.nih.gov" && path.starts_with("/pubmed/"))
    {
        let id = path.trim_matches('/').trim_start_matches("pubmed/");
        if !id.is_empty() && id.bytes().all(|b| b.is_ascii_digit()) {
            return Some(format!("https://pubmed.ncbi.nlm.nih.gov/{id}/"));
        }
    }
    if host == "pmc.ncbi.nlm.nih.gov"
        || (host == "www.ncbi.nlm.nih.gov" && path.starts_with("/pmc/articles/"))
    {
        let tail = path
            .trim_matches('/')
            .trim_start_matches("pmc/")
            .trim_start_matches("articles/");
        let id = tail.split('/').next().unwrap_or("");
        if id.len() > 3 && id[..3].eq_ignore_ascii_case("PMC") {
            return Some(format!(
                "https://pmc.ncbi.nlm.nih.gov/articles/{}/",
                id.to_ascii_uppercase()
            ));
        }
    }
    url.set_fragment(None);
    let mut pairs: Vec<(String, String)> = url
        .query_pairs()
        .filter(|(k, _)| !is_tracking(k))
        .map(|(k, v)| (k.into_owned(), v.into_owned()))
        .collect();
    pairs.sort();
    if pairs.is_empty() {
        url.set_query(None);
    } else {
        url.query_pairs_mut().clear().extend_pairs(pairs);
    }
    let mut out = url.to_string();
    if url.path() != "/" {
        // a trailing slash on a path is not a different page
        if let Some(q) = out.find('?') {
            let (p, rest) = out.split_at(q);
            out = format!("{}{rest}", p.trim_end_matches('/'));
        } else {
            out = out.trim_end_matches('/').to_string();
        }
    } else if url.query().is_none() {
        out = out.trim_end_matches('/').to_string();
    }
    Some(out)
}

/// A Bloom filter over 64-bit hashes (Kirsch-Mitzenmacher double hashing). No false negatives;
/// the false-positive rate is about the `fp_rate` asked for while no more than `capacity` items
/// have been added.
#[derive(Debug, Clone)]
pub struct Bloom {
    bits: Vec<u64>,
    m: u64,
    k: u32,
    items: usize,
}

impl Bloom {
    #[must_use]
    pub fn with_capacity(capacity: usize, fp_rate: f64) -> Self {
        let n = capacity.max(1) as f64;
        let p = fp_rate.clamp(1e-9, 0.5);
        let m = ((-n * p.ln()) / (std::f64::consts::LN_2.powi(2)))
            .ceil()
            .max(64.0) as u64;
        let k = ((m as f64 / n) * std::f64::consts::LN_2)
            .round()
            .clamp(1.0, 24.0) as u32;
        Self {
            bits: vec![0; m.div_ceil(64) as usize],
            m,
            k,
            items: 0,
        }
    }

    #[inline]
    fn probes(&self, h: u64) -> impl Iterator<Item = u64> + '_ {
        let h2 = (h.rotate_left(32) ^ 0x9E37_79B9_7F4A_7C15) | 1;
        (0..u64::from(self.k)).map(move |i| h.wrapping_add(i.wrapping_mul(h2)) % self.m)
    }

    /// Add a hash; `true` when at least one bit was newly set (the item was probably new).
    pub fn insert(&mut self, h: u64) -> bool {
        let mut fresh = false;
        let probes: Vec<u64> = self.probes(h).collect();
        for b in probes {
            let (w, bit) = ((b / 64) as usize, 1u64 << (b % 64));
            fresh |= self.bits[w] & bit == 0;
            self.bits[w] |= bit;
        }
        self.items += 1;
        fresh
    }

    #[must_use]
    pub fn maybe_contains(&self, h: u64) -> bool {
        self.probes(h)
            .all(|b| self.bits[(b / 64) as usize] & (1u64 << (b % 64)) != 0)
    }

    #[must_use]
    pub fn bits(&self) -> u64 {
        self.m
    }

    #[must_use]
    pub fn hashes(&self) -> u32 {
        self.k
    }
}

/// One distinct URL and where it was mentioned.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct Entry {
    pub id: u32,
    pub canonical: String,
    /// The first spelling seen.
    pub original: String,
    /// Every block that mentioned it, ascending.
    pub blocks: Vec<u32>,
}

/// Result of [`UrlSet::insert`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Inserted {
    New(u32),
    Duplicate(u32),
}

/// De-duplicating set of canonical URLs.
#[derive(Debug)]
pub struct UrlSet {
    bloom: Bloom,
    exact: Table<u64, u32>,
    entries: Vec<Entry>,
    /// Lookups the Bloom filter answered "maybe" for that the exact table then refuted.
    pub bloom_false_positives: usize,
}

impl UrlSet {
    #[must_use]
    pub fn with_capacity(capacity: usize) -> Self {
        Self {
            bloom: Bloom::with_capacity(capacity, 0.01),
            exact: Table::with_capacity(capacity * 2),
            entries: Vec::with_capacity(capacity),
            bloom_false_positives: 0,
        }
    }

    /// Add `raw` as mentioned in `block`. `None` when it is not a fetchable URL.
    pub fn insert(&mut self, raw: &str, block: u32) -> Option<Inserted> {
        let canonical = canonicalize(raw)?;
        let base = hash64(&canonical, 0);
        if self.bloom.maybe_contains(base) {
            // confirm against the exact table; probe salted keys past any 64-bit collision
            let mut salt = 0u64;
            loop {
                match self.exact.get(&hash64(&canonical, salt)) {
                    Some(&id) if self.entries[id as usize].canonical == canonical => {
                        let blocks = &mut self.entries[id as usize].blocks;
                        if let Err(pos) = blocks.binary_search(&block) {
                            blocks.insert(pos, block);
                        }
                        return Some(Inserted::Duplicate(id));
                    }
                    Some(_) => salt += 1,
                    None => break,
                }
            }
            self.bloom_false_positives += 1;
        }
        let mut salt = 0u64;
        while self.exact.get(&hash64(&canonical, salt)).is_some() {
            salt += 1;
        }
        let id = self.entries.len() as u32;
        self.exact.put(hash64(&canonical, salt), id);
        self.bloom.insert(base);
        self.entries.push(Entry {
            id,
            canonical,
            original: raw.trim().to_string(),
            blocks: vec![block],
        });
        Some(Inserted::New(id))
    }

    #[must_use]
    pub fn entries(&self) -> &[Entry] {
        &self.entries
    }

    #[must_use]
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    #[must_use]
    pub fn bloom(&self) -> &Bloom {
        &self.bloom
    }
}

/// One manifest line: the entry plus what happened when it was fetched. Written as JSON Lines so a
/// run that stops can resume, and so a second run reads what the first decided.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct ManifestRecord {
    #[serde(flatten)]
    pub entry: Entry,
    pub host: String,
    pub group: String,
    pub outcome: crate::search::fetch_policy::Outcome,
    pub attempts: u32,
    /// What the last attempt used, e.g. `http/direct`.
    pub route: String,
    pub detail: Option<String>,
    /// Every attempt as `route:outcome`, in order.
    #[serde(default)]
    pub trail: Vec<String>,
    /// Wall time from first request to the final outcome.
    #[serde(default)]
    pub ms: u64,
    /// Summed [`Route::cost`](crate::search::fetch_policy::Route::cost) of the attempts.
    #[serde(default)]
    pub cost: f64,
    /// Extracted text, when the outcome is usable; stored beside the manifest, not in it.
    #[serde(skip)]
    pub text: Option<String>,
}

pub fn write_manifest(path: &std::path::Path, records: &[ManifestRecord]) -> std::io::Result<()> {
    use std::io::Write;
    // write to a sibling then rename, so a crash never leaves a half-written manifest
    let tmp = path.with_extension("jsonl.tmp");
    {
        let mut f = std::io::BufWriter::new(std::fs::File::create(&tmp)?);
        for r in records {
            writeln!(
                f,
                "{}",
                serde_json::to_string(r).map_err(std::io::Error::other)?
            )?;
        }
        f.flush()?;
    }
    std::fs::rename(tmp, path)
}

pub fn read_manifest(path: &std::path::Path) -> std::io::Result<Vec<ManifestRecord>> {
    let text = std::fs::read_to_string(path)?;
    text.lines()
        .filter(|l| !l.trim().is_empty())
        .map(|l| serde_json::from_str(l).map_err(std::io::Error::other))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spellings_of_one_page_fold_to_one_key() {
        let same = [
            "https://Example.com/a/b/?utm_source=x&b=2&a=1#frag",
            "https://example.com/a/b?a=1&b=2",
            "http://example.com:80/a/b?fbclid=zzz&a=1&b=2",
        ];
        let keys: Vec<_> = same.iter().map(|u| canonicalize(u)).collect();
        assert_eq!(keys[0], keys[1]);
        assert_eq!(keys[1].as_deref(), Some("https://example.com/a/b?a=1&b=2"));
        // scheme is kept: http and https are different origins
        assert_ne!(
            canonicalize("http://example.com/x"),
            canonicalize("https://example.com/x")
        );
        assert_eq!(
            canonicalize("https://example.com/"),
            Some("https://example.com".into())
        );
    }

    #[test]
    fn identifiers_fold_across_hosts_and_forms() {
        assert_eq!(
            canonicalize("https://arxiv.org/pdf/1706.03762v7.pdf"),
            Some("https://arxiv.org/abs/1706.03762".into())
        );
        assert_eq!(
            canonicalize("https://arxiv.org/abs/1706.03762v1"),
            canonicalize("https://arxiv.org/pdf/1706.03762")
        );
        assert_eq!(
            canonicalize("https://doi.org/10.48550/arXiv.2202.06709"),
            Some("https://arxiv.org/abs/2202.06709".into())
        );
        assert_eq!(
            canonicalize("https://dx.doi.org/10.1038/S41586-020-2649-2"),
            Some("https://doi.org/10.1038/s41586-020-2649-2".into())
        );
        assert_eq!(
            canonicalize("https://pubmed.ncbi.nlm.nih.gov/12345678/"),
            canonicalize("https://www.ncbi.nlm.nih.gov/pubmed/12345678")
        );
        assert_eq!(
            canonicalize("https://www.ncbi.nlm.nih.gov/pmc/articles/pmc123456/"),
            Some("https://pmc.ncbi.nlm.nih.gov/articles/PMC123456/".into())
        );
        // an old-style arXiv id with a slash
        assert_eq!(
            canonicalize("https://arxiv.org/abs/hep-th/9901001v2"),
            Some("https://arxiv.org/abs/hep-th/9901001".into())
        );
    }

    #[test]
    fn things_that_are_not_fetchable_urls_are_refused() {
        for bad in [
            "mailto:a@b.c",
            "javascript:void(0)",
            "ftp://x.test/a",
            "not a url",
            "",
            "#frag",
            "/relative/path",
        ] {
            assert_eq!(canonicalize(bad), None, "{bad}");
        }
        assert_eq!(
            canonicalize("<https://example.com/a>"),
            Some("https://example.com/a".into())
        );
    }

    #[test]
    fn bloom_has_no_false_negatives_and_about_the_asked_false_positive_rate() {
        let mut b = Bloom::with_capacity(20_000, 0.01);
        for i in 0..20_000u64 {
            b.insert(hash64(&format!("https://x.test/{i}"), 0));
        }
        assert!((0..20_000u64).all(|i| b.maybe_contains(hash64(&format!("https://x.test/{i}"), 0))));
        let fp = (0..50_000u64)
            .filter(|i| b.maybe_contains(hash64(&format!("https://other.test/{i}"), 0)))
            .count() as f64
            / 50_000.0;
        assert!(fp < 0.02, "false-positive rate {fp} against a 1% target");
        assert!(b.hashes() >= 5 && b.bits() > 20_000 * 8);
    }

    #[test]
    fn the_set_keeps_one_entry_per_page_and_every_block_that_mentioned_it() {
        let mut s = UrlSet::with_capacity(16);
        assert_eq!(
            s.insert("https://arxiv.org/abs/1706.03762v3", 0),
            Some(Inserted::New(0))
        );
        assert_eq!(
            s.insert("https://arxiv.org/pdf/1706.03762.pdf", 2),
            Some(Inserted::Duplicate(0))
        );
        assert_eq!(
            s.insert("https://arxiv.org/abs/1706.03762", 0),
            Some(Inserted::Duplicate(0))
        );
        assert_eq!(s.insert("https://example.com/a", 1), Some(Inserted::New(1)));
        assert_eq!(s.insert("nonsense", 1), None);
        assert_eq!(s.len(), 2);
        assert_eq!(s.entries()[0].blocks, vec![0, 2]);
        assert_eq!(
            s.entries()[0].original,
            "https://arxiv.org/abs/1706.03762v3"
        );
    }

    #[test]
    fn a_bloom_false_positive_never_merges_two_different_urls() {
        // a tiny filter saturates quickly, so most lookups are "maybe"; the exact table must still separate them
        let mut s = UrlSet {
            bloom: Bloom::with_capacity(4, 0.5),
            exact: Table::with_capacity(64),
            entries: Vec::new(),
            bloom_false_positives: 0,
        };
        for i in 0..500 {
            assert!(matches!(
                s.insert(&format!("https://x.test/p{i}"), 0),
                Some(Inserted::New(_))
            ));
        }
        assert_eq!(s.len(), 500);
        assert!(
            s.bloom_false_positives > 100,
            "saturated filter should refute many maybes: {}",
            s.bloom_false_positives
        );
        for i in 0..500 {
            assert!(matches!(
                s.insert(&format!("https://x.test/p{i}"), 1),
                Some(Inserted::Duplicate(_))
            ));
        }
        assert_eq!(s.len(), 500);
    }

    #[test]
    fn manifest_round_trips_through_jsonl() {
        let mut s = UrlSet::with_capacity(4);
        s.insert("https://example.com/a?x=1", 0);
        let rec = ManifestRecord {
            entry: s.entries()[0].clone(),
            host: "example.com".into(),
            group: "other".into(),
            outcome: crate::search::fetch_policy::Outcome::ResolvedFulltext,
            attempts: 1,
            route: "http/direct".into(),
            detail: None,
            trail: vec!["http/direct:resolved_fulltext".into()],
            ms: 12,
            cost: 1.0,
            text: None,
        };
        let dir = std::env::temp_dir().join(format!("wf-manifest-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("m.jsonl");
        write_manifest(&path, &[rec.clone()]).unwrap();
        assert_eq!(read_manifest(&path).unwrap(), vec![rec]);
        std::fs::remove_dir_all(dir).ok();
    }
}
