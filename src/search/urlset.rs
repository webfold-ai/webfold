//! URL canonicalisation, de-duplication and a durable manifest.
//!
//! A bibliography of a thousand links names the same page many ways (`utm_` tails, `www.`-less
//! mirrors, `arxiv.org/pdf/1706.03762v7.pdf` against `/abs/1706.03762`, a DOI as `doi.org` or a
//! publisher URL). [`canonicalize`] folds those to one key; [`UrlSet`] keeps one entry per key and
//! remembers every block that mentioned it.
//!
//! Membership is one exact hashtrinity `Table<String, u32>` keyed by the canonical string: no hash
//! of our own, no collision handling, no false positives. A Bloom filter in front was built first
//! and removed: on hashtrinity-bench's protocol (4M stream, 1M distinct) it added about 90 ns/item
//! to the table it was meant to shield (366 against 279 ns with a bare table), which matches
//! hashtrinity's own finding that a Bloom filter is 4.5x slower than the table for dedup. It only
//! wins on RAM (about 1 MB per million at 1% against tens of MB), which does not matter at the
//! hundreds-to-millions of URLs an answer or crawl frontier holds.

use hashtrinity::Table;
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
    ids: Table<String, u32>,
    entries: Vec<Entry>,
}

impl UrlSet {
    #[must_use]
    pub fn with_capacity(capacity: usize) -> Self {
        Self {
            ids: Table::with_capacity(capacity * 2),
            entries: Vec::with_capacity(capacity),
        }
    }

    /// Add `raw` as mentioned in `block`. `None` when it is not a fetchable URL.
    pub fn insert(&mut self, raw: &str, block: u32) -> Option<Inserted> {
        let canonical = canonicalize(raw)?;
        if let Some(&id) = self.ids.get(&canonical) {
            let blocks = &mut self.entries[id as usize].blocks;
            if let Err(pos) = blocks.binary_search(&block) {
                blocks.insert(pos, block);
            }
            return Some(Inserted::Duplicate(id));
        }
        let id = self.entries.len() as u32;
        self.ids.put(canonical.clone(), id);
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
    fn many_distinct_urls_stay_distinct_and_repeats_merge() {
        let mut s = UrlSet::with_capacity(8);
        for i in 0..5000 {
            assert!(matches!(
                s.insert(&format!("https://x.test/p{i}"), 0),
                Some(Inserted::New(_))
            ));
        }
        for i in 0..5000 {
            assert!(matches!(
                s.insert(&format!("https://x.test/p{i}?utm_source=z"), 1),
                Some(Inserted::Duplicate(_))
            ));
        }
        assert_eq!(s.len(), 5000);
        assert!(s.entries().iter().all(|e| e.blocks == vec![0, 1]));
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

/// Membership-structure comparison on the hashtrinity-bench protocol (stream of 4M, 1M distinct,
/// ns/item), plus the canonicaliser. Run: `cargo test --release --lib urlset::bench -- --ignored --nocapture`.
#[cfg(test)]
mod bench {
    use super::*;
    use std::time::Instant;

    #[test]
    #[ignore = "benchmark; run in release with --nocapture"]
    fn membership_bench() {
        let (n, distinct) = (4_000_000usize, 1_000_000usize);
        let urls: Vec<String> = (0..distinct)
            .map(|i| {
                format!(
                    "https://host{}.example.org/articles/{}/page-{}",
                    i % 5000,
                    i / 7,
                    i
                )
            })
            .collect();
        let stream: Vec<&String> = (0..n)
            .map(|i| &urls[(i.wrapping_mul(2654435761)) % distinct])
            .collect();
        let time = |name: &str, f: &mut dyn FnMut() -> usize| {
            let t = Instant::now();
            let found = f();
            println!(
                "{name:<44} {:>7.1} ns/item  distinct={found}",
                t.elapsed().as_nanos() as f64 / n as f64
            );
        };
        time("Table<String,u32> (what UrlSet uses)", &mut || {
            let mut t: Table<String, u32> = Table::with_capacity(distinct * 2);
            let mut c = 0;
            for u in &stream {
                if t.get(*u).is_none() {
                    t.put((*u).clone(), c as u32);
                    c += 1;
                }
            }
            c as usize
        });
        time("Table<&str,u32> (borrowed key)", &mut || {
            let mut t: Table<&str, u32> = Table::with_capacity(distinct * 2);
            let mut c = 0;
            for u in &stream {
                let k = u.as_str();
                if t.get(&k).is_none() {
                    t.put(k, c as u32);
                    c += 1;
                }
            }
            c as usize
        });
        time("std HashSet<String> (owning)", &mut || {
            let mut s = std::collections::HashSet::new();
            for u in &stream {
                if !s.contains(*u) {
                    s.insert((*u).clone());
                }
            }
            s.len()
        });
        let t = Instant::now();
        let ok = urls
            .iter()
            .take(200_000)
            .filter_map(|u| canonicalize(u))
            .count();
        println!(
            "canonicalize                                 {:>7.1} ns/url   ok={ok}",
            t.elapsed().as_nanos() as f64 / 200_000.0
        );
    }
}
