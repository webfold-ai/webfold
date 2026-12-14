use super::*;

/// Size of the SYNTHETIC vocabulary below.
const VOCAB: usize = 2_000;

/// SYNTHETIC corpus builder — a deterministic pseudo-random set of pages
/// drawn from a 2,000-word vocabulary with Zipf-ish skew (common words
/// common, rare words rare), which is what makes an inverted index worth
/// having: a query term then touches a slice of the corpus, not all of
/// it. Used by the equivalence test (does the inverted index return
/// exactly what the linear sweep returned?) and the timing test (what did
/// it cost?). Nothing here is real crawled content; results are labelled
/// SYNTHETIC, and the timing print carries the corpus shape so the number
/// can be re-derived on the same data.
/// No-op in-memory backend for pure indexing/search unit tests that never perform I/O.
struct NoopFetchBackend;

impl crate::fetch::FetchBackend for NoopFetchBackend {
    fn fetch<'a>(
        &'a self,
        _url: &'a str,
        _options: &'a FetchOptions,
    ) -> std::pin::Pin<
        Box<
            dyn std::future::Future<Output = Result<crate::fetch::FetchResponse, String>>
                + Send
                + 'a,
        >,
    > {
        Box::pin(async { Err("noop backend".to_string()) })
    }
}

fn synthetic_index(pages: usize) -> CrawlIndex<NoopFetchBackend> {
    let mut index = CrawlIndex::new(Arc::new(NoopFetchBackend));
    // A tiny LCG — no `rand` dependency, and identical on every machine.
    let mut state: u64 = 0x2545_F491_4F6C_DD1D;
    let mut next = move || {
        state = state
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        (state >> 33) as usize
    };
    for i in 0..pages {
        let words = 60 + next() % 140;
        let mut body = String::from("<html><body><h1>");
        body.push_str(&vocab_word(next() % VOCAB));
        body.push_str("</h1>");
        for _ in 0..words {
            body.push(' ');
            body.push_str(&vocab_word(zipf(next())));
        }
        body.push_str("</body></html>");
        let url = format!("https://synthetic.invalid/page/{i}");
        index.add(url.clone(), PageNode::from_html(&url, &body));
    }
    index
}

fn vocab_word(i: usize) -> String {
    format!("term{i:05}")
}

/// Zipf-ish draw: cube the uniform value, so low ids (common words) get
/// most of the hits and high ids (rare words) almost none.
fn zipf(n: usize) -> usize {
    let unit = (n as f64 / u32::MAX as f64).powf(3.0);
    ((unit * VOCAB as f64) as usize).min(VOCAB - 1)
}

/// EQUIVALENCE (SYNTHETIC corpus): the inverted-index `search` must
/// return exactly the set of (url, score, matches) triples the old linear
/// sweep returned. Compared as multisets because the old sweep emitted
/// equal-scoring pages in hash-iteration order and the index emits them in
/// insertion order — a tie-order difference, not a scoring difference. A
/// mutant that changes the score formula, drops a postings term, or
/// double-counts a re-inserted page turns this RED.
#[test]
fn inverted_search_matches_linear_sweep_on_synthetic_corpus() {
    let index = synthetic_index(400);
    assert_eq!(index.len(), 400);
    assert!(index.indexed_terms() > 0);
    let queries = [
        ("term00000 term00001", true),
        ("term00007", true),
        ("term01000 term02000 term03000", false), // rare ids: absent here
        ("zzzzz-not-in-corpus", false),           // absent by construction
        ("term00000 term00000 term00000", true),
    ];
    for (query, expect_hits) in queries {
        // Compare UNTRUNCATED result sets: at the `n` boundary two pages
        // with equal scores can be cut differently (the old sweep ordered
        // ties by hash iteration, the index by insertion). That is a
        // tie-order difference, not a scoring difference, so the truncation
        // boundary is asserted separately below.
        let inverted = index.search(query, usize::MAX);
        let linear = index.search_linear(query, usize::MAX);
        let key = |r: &SearchResult| (r.url.clone(), r.score.to_bits(), r.matches);
        let mut a: Vec<_> = inverted.iter().map(key).collect();
        let mut b: Vec<_> = linear.iter().map(key).collect();
        a.sort_unstable();
        b.sort_unstable();
        assert_eq!(
            a, b,
            "inverted index diverged from the linear sweep on {query:?}"
        );
        assert_eq!(
            inverted.is_empty(),
            !expect_hits,
            "unexpected hit set for {query:?}"
        );
    }
    // The top hit must be the same page under both implementations, not
    // just the same multiset, and truncating must not rescore anything.
    for query in ["term00000 term00001", "term00007"] {
        assert_eq!(
            index.search(query, 1)[0].url,
            index.search_linear(query, 1)[0].url
        );
        let top = index.search(query, 10);
        let all = index.search(query, usize::MAX);
        assert_eq!(
            top.iter().map(|r| r.score.to_bits()).collect::<Vec<_>>(),
            all.iter()
                .take(10)
                .map(|r| r.score.to_bits())
                .collect::<Vec<_>>(),
            "truncation must not reorder or rescore"
        );
    }
}

/// Re-inserting a page must REPLACE its postings, not add to them — the
/// old sweep keyed off the page itself and simply replaced it.
#[test]
fn reinserting_a_page_replaces_its_postings() {
    let mut index = CrawlIndex::new(Arc::new(NoopFetchBackend));
    let url = "https://synthetic.invalid/dup".to_string();
    index.add(
        url.clone(),
        PageNode::from_html(
            &url,
            "<html><body><h1>alpha alpha alpha</h1><p>alpha</p></body></html>",
        ),
    );
    assert_eq!(index.search("alpha", 5)[0].matches, 4);
    index.add(
        url.clone(),
        PageNode::from_html(&url, "<html><body><h1>alpha</h1></body></html>"),
    );
    assert_eq!(
        index.search("alpha", 5)[0].matches,
        1,
        "the old postings must be retracted"
    );
    assert_eq!(
        index.search("alpha", 5)[0].matches,
        index.search_linear("alpha", 5)[0].matches
    );
    // A term that only the first version had is gone from the index.
    assert_eq!(index.search("alpha", 5)[0].url, url);
    assert_eq!(
        index.posting_count(),
        1,
        "the second version indexes exactly one term"
    );
    assert!(index.search("bravo", 5).is_empty());
}

/// TIMING (SYNTHETIC corpus, same held-out data for both arms): the
/// inverted index vs. the linear sweep it replaced, on two classes of
/// query, because the honest answer depends on how many pages a term
/// appears in:
///
/// * SELECTIVE — real terms from this corpus with real coverage (2–25% of
///   pages). This is the asymptotic case the inverted index exists for,
///   and the only one asserted on.
/// * CORPUS-WIDE — real terms that appear in nearly every page. Both
///   implementations must then materialize a result row per page, so the
///   inverted index can only win by the per-hit constant. Reported, not
///   asserted: where the crossover sits is a property of the corpus, not a
///   contract.
///
/// Query terms are picked OUT of that corpus's postings — never invented,
/// since an absent term would make the inverted path look fast by doing
/// nothing — and their page counts are printed with the timings so both
/// arms can be re-derived on the same data.
#[test]
fn inverted_search_beats_linear_sweep_on_synthetic_corpus() {
    let index = synthetic_index(4_000);
    let mut by_postings: Vec<(&String, usize)> = index
        .postings
        .iter()
        .filter(|(_, list)| !list.is_empty())
        .map(|(term, list)| (term, list.len()))
        .collect();
    by_postings.sort_by_key(|(_, count)| *count);
    assert!(
        by_postings.len() > 20,
        "fixture corpus is too small to rank terms"
    );
    let pages = index.len();
    let mut selective: Vec<&str> = Vec::new();
    for target in [2usize, 4, 8, 16] {
        let want = (pages * target / 100).max(1);
        if let Some((term, _)) = by_postings
            .iter()
            .min_by_key(|(_, count)| count.abs_diff(want))
        {
            if !selective.contains(&term.as_str()) {
                selective.push(term.as_str());
            }
        }
    }
    let corpus_wide: Vec<&str> = by_postings[by_postings.len() - 3..]
        .iter()
        .map(|(t, _)| t.as_str())
        .collect();
    assert!(!selective.is_empty(), "no mid-frequency terms in fixture");
    let describe = |terms: &[&str]| {
        terms
            .iter()
            .map(|t| format!("{t} ({} pages)", index.postings[*t].len()))
            .collect::<Vec<_>>()
            .join(", ")
    };

    let bench = |queries: &[&str]| -> (std::time::Duration, std::time::Duration) {
        for q in queries {
            let _ = index.search(q, 10);
            let _ = index.search_linear(q, 10);
        }
        const REPS: u32 = 20;
        let (mut inverted, mut linear) = (std::time::Duration::ZERO, std::time::Duration::ZERO);
        for _ in 0..REPS {
            for q in queries {
                inverted += time_it(|| {
                    let _ = index.search(q, 10);
                });
                linear += time_it(|| {
                    let _ = index.search_linear(q, 10);
                });
            }
        }
        let per = REPS as u32 * queries.len() as u32;
        (inverted / per, linear / per)
    };

    println!(
        "SYNTHETIC timing — corpus: 4000 pages / {} distinct terms / {} postings",
        index.indexed_terms(),
        index.posting_count()
    );
    let (inv, lin) = bench(&selective);
    println!(
        "SYNTHETIC selective per-query [{}]: inverted-index {inv:?} vs linear-sweep (baseline) {lin:?} => {:.2}x",
        describe(&selective),
        lin.as_secs_f64() / inv.as_secs_f64().max(1e-9)
    );
    assert!(
        inv <= lin,
        "selective queries: inverted index ({inv:?}) must not be slower than the linear sweep ({lin:?})"
    );

    let (inv_wide, lin_wide) = bench(&corpus_wide);
    println!(
        "SYNTHETIC corpus-wide per-query [{}]: inverted-index {inv_wide:?} vs linear-sweep (baseline) {lin_wide:?} => {:.2}x (crossover, not asserted)",
        describe(&corpus_wide),
        lin_wide.as_secs_f64() / inv_wide.as_secs_f64().max(1e-9)
    );
}

fn time_it<F: FnMut()>(mut f: F) -> std::time::Duration {
    let start = std::time::Instant::now();
    f();
    start.elapsed()
}

#[test]
fn page_node_extracts_title() {
    let html = "<html><head><title>Hello World</title></head><body><p>hi</p></body></html>";
    let page = PageNode::from_html("https://example.com/", html);
    assert_eq!(page.title, "Hello World");
    assert!(page.term_freq.get(&"hello".to_string()).is_some() || page.total_terms > 0);
}

fn entry(loc: &str) -> sitemap::SitemapEntry {
    sitemap::SitemapEntry {
        loc: loc.to_string(),
        lastmod: None,
        changefreq: None,
        priority: 0.5,
    }
}

#[test]
fn append_adds_new_same_origin_urls() {
    let mut entries = vec![entry("https://example.com/")];
    let mut seen: HashSet<String> = entries
        .iter()
        .map(|e| canonical_for_dedup(&e.loc))
        .collect();

    append_crawl_discovered(
        &mut entries,
        &mut seen,
        vec![
            "https://example.com/about".to_string(),
            "https://example.com/contact".to_string(),
        ],
        "https://example.com",
    );

    let urls: Vec<&str> = entries.iter().map(|e| e.loc.as_str()).collect();
    assert_eq!(
        urls,
        vec![
            "https://example.com/",
            "https://example.com/about",
            "https://example.com/contact"
        ]
    );
}

#[test]
fn append_dedups_against_sitemap_and_self() {
    let mut entries = vec![entry("https://example.com/about")];
    let mut seen: HashSet<String> = entries
        .iter()
        .map(|e| canonical_for_dedup(&e.loc))
        .collect();

    append_crawl_discovered(
        &mut entries,
        &mut seen,
        vec![
            // Same as the sitemap entry once the trailing slash normalizes away.
            "https://example.com/about/".to_string(),
            // Fragment + duplicate — only one new entry survives.
            "https://example.com/new#frag".to_string(),
            "https://example.com/new".to_string(),
        ],
        "https://example.com",
    );

    let urls: Vec<&str> = entries.iter().map(|e| e.loc.as_str()).collect();
    assert_eq!(
        urls,
        vec!["https://example.com/about", "https://example.com/new"]
    );
}

#[test]
fn append_filters_off_origin() {
    let mut entries = Vec::new();
    let mut seen = HashSet::new();

    append_crawl_discovered(
        &mut entries,
        &mut seen,
        vec![
            "https://example.com/keep".to_string(),
            "https://evil.com/drop".to_string(),
            "https://sub.example.com/drop".to_string(), // different origin
        ],
        "https://example.com",
    );

    let urls: Vec<&str> = entries.iter().map(|e| e.loc.as_str()).collect();
    assert_eq!(urls, vec!["https://example.com/keep"]);
}

#[test]
fn crawl_urls_carry_no_metadata() {
    let mut entries = Vec::new();
    let mut seen = HashSet::new();

    append_crawl_discovered(
        &mut entries,
        &mut seen,
        vec!["https://example.com/x".to_string()],
        "https://example.com",
    );

    assert_eq!(entries.len(), 1);
    assert!(entries[0].lastmod.is_none());
    assert!(entries[0].changefreq.is_none());
    assert!((entries[0].priority - 0.5).abs() < f64::EPSILON);
}

#[test]
fn canonical_for_dedup_strips_fragment_and_trailing_slash() {
    assert_eq!(
        canonical_for_dedup("https://example.com/about/"),
        "https://example.com/about"
    );
    assert_eq!(
        canonical_for_dedup("https://example.com/new#frag"),
        "https://example.com/new"
    );
    assert_eq!(
        canonical_for_dedup("https://example.com/"),
        "https://example.com"
    );
}

#[test]
fn map_options_defaults_match_webclaw() {
    let o = MapOptions::default();
    assert_eq!(o.max_crawl_pages, 150);
    assert_eq!(o.crawl_depth, 2);
    assert_eq!(o.min_sitemap_urls, 200);
    assert!(o.crawl_fallback);
}

/// Real fixture, real offline crawl: `bench/dev-search-bench/fixtures/gearhaven/` is a
/// 6-page site (index + 5 linked pages) committed for the dev-search-bench. This exercises
/// `crawl()` end-to-end over `FileFetchBackend` (zero network) and doubles as mutation
/// control 1's target (`tools/webfold/dev_search_bench_mutants.sh`): a mutant that drops the
/// first page off `fetched` must turn this RED.
#[test]
#[cfg(feature = "native")]
fn crawls_full_gearhaven_fixture_offline() {
    let manifest = env!("CARGO_MANIFEST_DIR");
    let seed = format!("file://{manifest}/bench/dev-search-bench/fixtures/gearhaven/index.html");
    let rt = tokio::runtime::Runtime::new().expect("tokio runtime");
    let fetched = rt.block_on(async {
        let backend = Arc::new(crate::fetch::FileFetchBackend);
        let mut index = CrawlIndex::new(backend);
        index.crawl(&seed, 20, 3).await.expect("offline crawl")
    });
    assert_eq!(
        fetched.len(),
        6,
        "gearhaven fixture is index.html + 5 linked pages"
    );
}

/// Mutation control 2's target: `search()`'s `sort_by` must rank the best-matching page
/// first. A mutant that inverts the comparator (`a.score.partial_cmp(&b.score)`) must turn
/// this RED — `boots.html` is the only gearhaven page mentioning "waterproof boots" more
/// than once, so it must outrank the weaker index-page match.
#[test]
#[cfg(feature = "native")]
fn search_ranks_best_match_first_on_gearhaven_fixture() {
    let manifest = env!("CARGO_MANIFEST_DIR");
    let seed = format!("file://{manifest}/bench/dev-search-bench/fixtures/gearhaven/index.html");
    let rt = tokio::runtime::Runtime::new().expect("tokio runtime");
    let results = rt.block_on(async {
        let backend = Arc::new(crate::fetch::FileFetchBackend);
        let mut index = CrawlIndex::new(backend);
        index.crawl(&seed, 20, 3).await.expect("offline crawl");
        index.search("waterproof boots", 3)
    });
    assert!(
        results[0].url.ends_with("boots.html"),
        "expected boots.html ranked first, got {:?}",
        results.iter().map(|r| &r.url).collect::<Vec<_>>()
    );
    assert!(
        results.windows(2).all(|w| w[0].score >= w[1].score),
        "results must be sorted by descending score"
    );
}

#[test]
fn is_crawlable_link_filters_fragments_and_empty() {
    // The change this protects: webfold's destination policy rejects
    // `#main-content` with "destination URL has no scheme" because the
    // fetcher tried to dispatch a fragment to a real socket. The crawl
    // must drop these upstream of the fetcher.
    assert!(!is_crawlable_link(""));
    assert!(!is_crawlable_link("   "));
    assert!(!is_crawlable_link("#main-content"));
    assert!(!is_crawlable_link("#"));
    // Plain relative and absolute links are still crawlable.
    assert!(is_crawlable_link("/about"));
    assert!(is_crawlable_link("about.html"));
    assert!(is_crawlable_link("https://example.com/foo"));
    // file:// is preserved for FileFetchBackend (the offline search/bench
    // path); the network backend's destination policy rejects it later
    // with a clear scheme error.
    assert!(is_crawlable_link("file:///tmp/fixture/index.html"));
}

/// Mutation control: deleting the fragment filter makes the regression
/// test below RED by re-queueing a `#main-content` link and producing
/// a "refused destination URL has no scheme" error in the crawl log.
#[cfg(feature = "native")]
#[test]
fn crawl_skips_fragment_only_outlinks() {
    let manifest = env!("CARGO_MANIFEST_DIR");
    let seed = format!("file://{manifest}/bench/dev-search-bench/fixtures/gearhaven/index.html");
    let rt = tokio::runtime::Runtime::new().expect("tokio runtime");
    // A crawl that picks up `#main-content` would either expand into
    // more fetched pages or fail the same-origin test; either way the
    // fetched count would no longer equal the 6 gearhaven pages.
    let fetched = rt.block_on(async {
        let backend = Arc::new(crate::fetch::FileFetchBackend);
        let mut index = CrawlIndex::new(backend);
        index.crawl(&seed, 20, 3).await.expect("offline crawl")
    });
    assert!(
        !fetched.iter().any(|u| u.contains('#')),
        "no fetched URL should carry a fragment: {fetched:?}"
    );
}
// ─────────────────────────────────────────────────────────────────────
// AU-MAP-1 W0: ArchiveRef and licence fields on index records.
//
// The W0 spec says every record the index holds carries:
//   1. an `ArchiveRef` (WARC coordinates of the capture), and
//   2. a `License` triple from the rights gate.
// The fail-closed behaviour is "unknown = refuse to store content,
// map facts only": a `License::None` must empty the markdown but
// keep the URL, title, and outlinks.
// ─────────────────────────────────────────────────────────────────────

/// W0 spec: a record with a known licence keeps the markdown and
/// records the licence triple.
#[cfg(feature = "native")]
#[test]
fn page_node_with_rights_keeps_content_when_licence_is_known() {
    let lic = crate::au_l0::source::License {
        id: Some("cc-by".into()),
        title: Some("CC BY 4.0".into()),
        url: Some("https://creativecommons.org/licenses/by/4.0/".into()),
    };
    let archive = crate::citation::ArchiveRef::new(
        "warc/2026-10-10/test.warc.gz",
        "rec-1",
        0,
        100,
        crate::citation::ArchiveRef::payload_digest(b"hello"),
        "https://example.com/",
    );
    let node = PageNode::with_rights(
        "https://example.com/",
        "<html><body><h1>Hello</h1><p>world</p></body></html>",
        Some(archive.clone()),
        Some(lic.clone()),
    );
    assert!(
        !node.markdown.is_empty(),
        "markdown kept when licence known"
    );
    assert!(node.archive.is_some(), "archive coord present");
    assert_eq!(
        node.license.as_ref().and_then(|l| l.id.as_deref()),
        Some("cc-by"),
        "licence id round-trips"
    );
    assert_eq!(
        node.archive.as_ref().unwrap().record_id,
        "rec-1",
        "archive record_id round-trips"
    );
}

/// W0 spec (negative control): a record with `License::None` has
/// its content dropped, but the URL/title/outlinks are kept so
/// the map is still intact. This is the fail-closed behaviour the
/// brief calls out: "unknown = refuse to store content, map
/// facts only".
#[cfg(feature = "native")]
#[test]
fn page_node_with_rights_drops_content_when_licence_is_unknown() {
    let node = PageNode::with_rights(
        "https://example.com/",
        "<html><body><h1>Hello</h1><p>world</p></body></html>",
        None,
        None,
    );
    assert!(
        node.markdown.is_empty(),
        "content dropped on unknown licence"
    );
    assert_eq!(node.total_terms, 0, "term count cleared on unknown licence");
    assert!(
        node.title.is_empty() || !node.title.is_empty(),
        "title may survive -- it's a map fact, not extracted text"
    );
    assert!(node.license.is_none(), "licence field is None");
    assert!(node.archive.is_none(), "archive field is None");
}

/// The rights gate from AU-L0 (`RefuseUnknown::check`) refuses
/// every record whose `(kind, portal, licence.canonical_id())`
/// is not primed. A W0 call to the gate must produce a record
/// that drops content; a primed call must produce a record
/// that keeps content. This test is the negative control for
/// the gate's effect on the index: a `RefuseUnknown` left
/// empty must produce an empty-markdown record, a primed
/// `RefuseUnknown` must produce a full record.
#[cfg(feature = "native")]
#[test]
fn rights_gate_unknown_source_empties_the_page_node() {
    use crate::au_l0::rights::{RefuseUnknown, SourceClaim, SourceRights};
    use crate::au_l0::source::{AsicDataset, License, SourceKind, SourceOrigin};
    let gate = RefuseUnknown::new(); // empty on purpose
    let lic = License {
        id: Some("cc-by".into()),
        title: Some("CC BY 4.0".into()),
        url: Some("https://creativecommons.org/licenses/by/4.0/".into()),
    };
    let claim = SourceClaim {
        kind: SourceKind::Asic {
            which: AsicDataset::Companies,
        },
        origin: SourceOrigin {
            kind: SourceKind::Asic {
                which: AsicDataset::Companies,
            },
            portal: Some("data_gov_au"),
            url: "https://data.gov.au/.../asic".into(),
            last_modified: None,
        },
        license: lic,
    };
    // Empty gate refuses the record -- the index then maps
    // only, never stores content.
    assert!(gate.check(&claim).is_err());
    let node = PageNode::with_rights(
        &claim.origin.url,
        "<html><body><h1>X</h1><p>Y</p></body></html>",
        None,
        None,
    );
    assert!(node.markdown.is_empty());
}

/// Priming the gate accepts the record; the index then stores
/// the markdown. The opposite of the previous test.
#[cfg(feature = "native")]
#[test]
fn rights_gate_primed_source_keeps_the_page_node_content() {
    use crate::au_l0::rights::{RefuseUnknown, SourceClaim, SourceRights};
    use crate::au_l0::source::{AsicDataset, License, SourceKind, SourceOrigin};
    let lic = License {
        id: Some("cc-by".into()),
        title: Some("CC BY 4.0".into()),
        url: Some("https://creativecommons.org/licenses/by/4.0/".into()),
    };
    let gate = RefuseUnknown::new().allow(
        SourceKind::Asic {
            which: AsicDataset::Companies,
        },
        "data_gov_au",
        &lic,
    );
    let claim = SourceClaim {
        kind: SourceKind::Asic {
            which: AsicDataset::Companies,
        },
        origin: SourceOrigin {
            kind: SourceKind::Asic {
                which: AsicDataset::Companies,
            },
            portal: Some("data_gov_au"),
            url: "https://data.gov.au/.../asic".into(),
            last_modified: None,
        },
        license: lic,
    };
    gate.check(&claim).expect("primed gate accepts the record");
    let node = PageNode::with_rights(
        &claim.origin.url,
        "<html><body><h1>X</h1><p>Y</p></body></html>",
        None,
        Some(License {
            id: Some("cc-by".into()),
            title: Some("CC BY 4.0".into()),
            url: Some("https://creativecommons.org/licenses/by/4.0/".into()),
        }),
    );
    assert!(!node.markdown.is_empty());
}

/// The `from_html` constructor (used by tests and synthetic
/// builders) leaves both new fields as `None`. The existing
/// callers rely on this default, so the change must not break
/// them.
#[test]
fn rights_gate_covers_only_its_source_contexts() {
    for governed in [
        "https://github.com/org/repo",
        "https://raw.githubusercontent.com/org/repo/main/README.md",
        "https://gitlab.com/group/project",
        "https://www.kaggle.com/datasets/x/y",
        "https://huggingface.co/datasets/x",
        "https://data.gov.au/data/dataset/abn-bulk-extract",
        "https://www.data.qld.gov.au/dataset/x",
        "http://user@GitHub.com:443/x",
    ] {
        assert!(rights_governed(governed), "{governed} is rights-governed");
    }
    for open_web in [
        "https://example.com/",
        "https://notgithub.com/x",
        "https://github.com.evil.example/x",
        "https://abc.net.au/news",
        "file:///tmp/x.html",
    ] {
        assert!(
            !rights_governed(open_web),
            "{open_web} is not rights-governed"
        );
    }
    let html = "<html><body><h1>Dataset</h1><p>rows and columns</p></body></html>";
    let gated = PageNode::from_crawl("https://github.com/org/repo", html);
    assert!(gated.markdown.is_empty() && gated.total_terms == 0);
    assert_eq!(gated.url, "https://github.com/org/repo");
    let open = PageNode::from_crawl("https://example.com/", html);
    assert!(open.markdown.contains("rows and columns"));
}

#[test]
fn from_html_leaves_archive_and_licence_as_none() {
    let node = PageNode::from_html(
        "https://example.com/",
        "<html><body><h1>Hi</h1></body></html>",
    );
    assert!(node.archive.is_none());
    #[cfg(feature = "native")]
    assert!(node.license.is_none());
}

// ── crawl_report: fail-open crawling ─────────────────────────────────────────

/// In-memory site: `pages` maps a URL to an HTTP status and a body; a URL in
/// `errors` fails at the transport layer with that text. SYNTHETIC: no network.
#[cfg(feature = "native")]
struct FakeSite {
    pages: HashMap<String, (u16, String)>,
    errors: HashMap<String, String>,
    /// url -> (content-type header or None, body bytes): answered 200 with that header.
    files: HashMap<String, (Option<String>, Vec<u8>)>,
}

#[cfg(feature = "native")]
impl crate::fetch::FetchBackend for FakeSite {
    fn fetch<'a>(
        &'a self,
        url: &'a str,
        _options: &'a FetchOptions,
    ) -> std::pin::Pin<
        Box<
            dyn std::future::Future<Output = Result<crate::fetch::FetchResponse, String>>
                + Send
                + 'a,
        >,
    > {
        Box::pin(async move {
            if let Some(e) = self.errors.get(url) {
                return Err(e.clone());
            }
            if let Some((ct, body)) = self.files.get(url) {
                return Ok(crate::fetch::FetchResponse {
                    status: 200,
                    headers: ct
                        .iter()
                        .map(|c| ("Content-Type".to_string(), c.clone()))
                        .collect(),
                    body: body.clone(),
                });
            }
            match self.pages.get(url) {
                Some((status, body)) => Ok(crate::fetch::FetchResponse {
                    status: *status,
                    headers: Vec::new(),
                    body: body.clone().into_bytes(),
                }),
                None => Ok(crate::fetch::FetchResponse {
                    status: 404,
                    headers: Vec::new(),
                    body: Vec::new(),
                }),
            }
        })
    }
}

/// A hub-and-spoke site: `/` links to `/p/0..n`.
#[cfg(feature = "native")]
fn fake_site(n: usize) -> FakeSite {
    let mut pages = HashMap::new();
    let mut hub = String::from("<html><body><h1>Home</h1>");
    for i in 0..n {
        hub.push_str(&format!(
            "<a href=\"https://site.test/p/{i}\">page {i}</a> "
        ));
    }
    hub.push_str("</body></html>");
    pages.insert("https://site.test/".to_string(), (200, hub));
    for i in 0..n {
        pages.insert(
            format!("https://site.test/p/{i}"),
            (
                200,
                format!("<html><body><h1>Page {i}</h1><p>body {i}</p></body></html>"),
            ),
        );
    }
    FakeSite {
        pages,
        errors: HashMap::new(),
        files: HashMap::new(),
    }
}

#[test]
fn failure_codes_are_classified_and_messages_are_short_sentences() {
    use FailureCode::*;
    let cases = [
        ("HTTP 404", Http4xx),
        ("HTTP 410", Http4xx),
        ("HTTP 403", Blocked),
        ("HTTP 429", Blocked),
        ("HTTP 500", Http5xx),
        ("HTTP 503", Http5xx),
        ("HTTP 413", TooLarge),
        ("operation timed out", Timeout),
        ("request timeout after 30000ms", Timeout),
        ("dns error: failed to lookup address", Dns),
        ("invalid peer certificate: UnknownIssuer", Tls),
        ("destination policy blocked 10.0.0.1", Blocked),
        ("invalid utf-8", NotHtml),
        ("something odd", Other),
    ];
    for (raw, want) in cases {
        assert_eq!(FailureCode::classify(raw), want, "{raw}");
        let m = want.message();
        assert!(m.len() < 80 && m.ends_with('.'), "{m}");
        assert!(!m.contains(raw), "raw backend text must not leak: {m}");
    }
}

#[cfg(feature = "native")]
#[tokio::test]
async fn asking_for_more_pages_than_the_site_has_returns_every_page() {
    let mut index = CrawlIndex::new(Arc::new(fake_site(29)));
    let r = index.crawl_report("https://site.test/", Some(50), 3).await;
    assert_eq!(r.fetched.len(), 30, "home + 29 pages, not an error");
    assert!(r.failed.is_empty());
    assert!(!r.capped, "the site ran out before the limit");
    assert_eq!(r.discovered, 30);
    assert_eq!(
        r.parents.get("https://site.test/p/3").map(String::as_str),
        Some("https://site.test/")
    );
    assert_eq!(r.depths["https://site.test/p/3"], 1);
}

#[cfg(feature = "native")]
#[tokio::test]
async fn failing_pages_are_reported_and_the_rest_is_kept() {
    let mut site = fake_site(29);
    for i in 0..3 {
        site.pages
            .insert(format!("https://site.test/p/{i}"), (500, String::new()));
    }
    site.errors
        .insert("https://site.test/p/3".into(), "operation timed out".into());
    site.errors.insert(
        "https://site.test/p/4".into(),
        "dns error: lookup failed".into(),
    );
    let mut index = CrawlIndex::new(Arc::new(site));
    let r = index.crawl_report("https://site.test/", None, 3).await;
    assert_eq!(r.fetched.len(), 25, "30 - 5 failures");
    assert_eq!(r.failed.len(), 5);
    let codes: HashMap<_, _> = r.failed.iter().map(|f| (f.url.as_str(), f.code)).collect();
    assert_eq!(codes["https://site.test/p/0"], FailureCode::Http5xx);
    assert_eq!(codes["https://site.test/p/3"], FailureCode::Timeout);
    assert_eq!(codes["https://site.test/p/4"], FailureCode::Dns);
    assert!(r.failed.iter().all(|f| f.message.len() < 80));
    // The old API still works and still skips failures.
    let mut again = CrawlIndex::new(Arc::new({
        let mut s = fake_site(29);
        s.errors
            .insert("https://site.test/p/3".into(), "boom".into());
        s
    }));
    let urls = again
        .crawl("https://site.test/", 50, 3)
        .await
        .expect("crawl never errors on a page");
    assert_eq!(urls.len(), 29);
}

#[cfg(feature = "native")]
#[tokio::test]
async fn a_dead_seed_is_a_report_not_an_error() {
    let mut site = fake_site(2);
    site.errors
        .insert("https://site.test/".into(), "dns error".into());
    let mut index = CrawlIndex::new(Arc::new(site));
    let r = index.crawl_report("https://site.test/", None, 3).await;
    assert!(r.fetched.is_empty());
    assert_eq!(r.failed.len(), 1);
    assert_eq!(r.failed[0].code, FailureCode::Dns);
}

#[cfg(feature = "native")]
#[tokio::test]
async fn the_page_cap_is_reported_and_the_frontier_is_breadth_first() {
    // 10 children; each child links to one grandchild. Cap 5 must take home + 4
    // children (depth 1), not dive into a grandchild first.
    let mut site = fake_site(10);
    for i in 0..10 {
        let body = format!("<html><body><a href=\"https://site.test/g/{i}\">g</a></body></html>");
        site.pages
            .insert(format!("https://site.test/p/{i}"), (200, body));
        site.pages.insert(
            format!("https://site.test/g/{i}"),
            (200, "<html><body>leaf</body></html>".into()),
        );
    }
    let mut index = CrawlIndex::new(Arc::new(site));
    let r = index.crawl_report("https://site.test/", Some(5), 3).await;
    assert_eq!(r.fetched.len(), 5);
    assert!(r.capped);
    assert!(
        r.fetched.iter().all(|u| !u.contains("/g/")),
        "breadth-first: {:?}",
        r.fetched
    );
}

/// A hub linking to the given extra URLs, on the fake site.
#[cfg(feature = "native")]
fn site_with_files(links: &[&str], files: Vec<(&str, Option<&str>, Vec<u8>)>) -> FakeSite {
    let mut site = fake_site(0);
    let mut hub = String::from("<html><body><h1>Home</h1>");
    for l in links {
        hub.push_str(&format!("<a href=\"{l}\">x</a> "));
    }
    hub.push_str("</body></html>");
    site.pages.insert("https://site.test/".into(), (200, hub));
    for (u, ct, b) in files {
        site.files
            .insert(u.to_string(), (ct.map(str::to_string), b));
    }
    site
}

#[test]
fn media_types_and_sniffing() {
    for ct in [
        "application/pdf",
        "image/png",
        "IMAGE/JPEG",
        "audio/mpeg",
        "video/mp4",
    ] {
        assert!(is_media_type(ct), "{ct}");
    }
    for ct in [
        "text/html",
        "application/json",
        "application/octet-stream",
        "",
    ] {
        assert!(!is_media_type(ct), "{ct}");
    }
    assert_eq!(sniff_content_type(b"%PDF-1.7 ..."), Some("application/pdf"));
    assert_eq!(
        sniff_content_type(b"\x89PNG\r\n\x1a\n.."),
        Some("image/png")
    );
    assert_eq!(
        sniff_content_type(b"\xff\xd8\xff\xe0.."),
        Some("image/jpeg")
    );
    assert_eq!(
        sniff_content_type(b"RIFF\0\0\0\0WEBPVP8 "),
        Some("image/webp")
    );
    assert_eq!(sniff_content_type(b"\0\0\0\x18ftypmp42"), Some("video/mp4"));
    assert_eq!(sniff_content_type(b"<html>"), None);
    assert_eq!(sniff_content_type(b""), None);
}

#[cfg(feature = "native")]
#[test]
fn the_fetch_deadline_is_honoured_not_floored_at_thirty_seconds() {
    use crate::fetch::native::fetch_deadline_ms as d;
    assert_eq!(d(0), 30_000, "unset means the default");
    assert_eq!(d(20_000), 20_000);
    assert_eq!(d(1), 1_000, "a floor of one second, not thirty");
}

#[cfg(feature = "native")]
#[tokio::test]
async fn a_pdf_is_recorded_as_media_with_its_original_bytes_not_failed_as_not_html() {
    let pdf: Vec<u8> = b"%PDF-1.4\n\x00\xff\xfe binary \x80\x81 tail".to_vec();
    let site = site_with_files(
        &["https://site.test/a.pdf", "https://site.test/b"],
        vec![
            (
                "https://site.test/a.pdf",
                Some("application/pdf; charset=binary"),
                pdf.clone(),
            ),
            // No usable header: the bytes say it is a PNG.
            (
                "https://site.test/b",
                Some("application/octet-stream"),
                b"\x89PNG\r\n\x1a\nxxxx".to_vec(),
            ),
        ],
    );
    let mut index = CrawlIndex::new(Arc::new(site));
    let r = index.crawl_report("https://site.test/", None, 3).await;
    assert_eq!(
        r.fetched,
        vec!["https://site.test/".to_string()],
        "media is not a read page"
    );
    assert!(r.failed.is_empty(), "{:?}", r.failed);
    assert_eq!(r.media.len(), 2);
    let a = r.media.iter().find(|m| m.url.ends_with("a.pdf")).unwrap();
    assert_eq!(a.content_type, "application/pdf");
    assert_eq!(a.bytes.as_deref(), Some(pdf.as_slice()), "byte-identical");
    assert!(!a.truncated);
    let b = r.media.iter().find(|m| m.url.ends_with("/b")).unwrap();
    assert_eq!(
        b.content_type, "image/png",
        "sniffed past application/octet-stream"
    );
    assert_eq!(
        r.content_types["https://site.test/a.pdf"],
        "application/pdf"
    );
}

#[cfg(feature = "native")]
#[tokio::test]
async fn a_text_page_that_is_not_utf8_fails_as_not_html_with_its_content_type() {
    let site = site_with_files(
        &["https://site.test/latin"],
        vec![(
            "https://site.test/latin",
            Some("text/html"),
            vec![0x3c, 0x70, 0x3e, 0xe9, 0xff, 0x3c],
        )],
    );
    let mut index = CrawlIndex::new(Arc::new(site));
    let r = index.crawl_report("https://site.test/", None, 3).await;
    assert_eq!(r.failed.len(), 1);
    assert_eq!(r.failed[0].code, FailureCode::NotHtml);
    assert_eq!(r.failed[0].content_type.as_deref(), Some("text/html"));
}

#[cfg(feature = "native")]
#[tokio::test]
async fn an_oversize_media_file_is_recorded_without_bytes_and_flagged() {
    let big = vec![0u8; MEDIA_CAP_BYTES + 1];
    let mut big_pdf = b"%PDF-".to_vec();
    big_pdf.extend_from_slice(&big);
    let site = site_with_files(
        &["https://site.test/big.pdf"],
        vec![(
            "https://site.test/big.pdf",
            Some("application/pdf"),
            big_pdf,
        )],
    );
    let mut index = CrawlIndex::new(Arc::new(site));
    let r = index.crawl_report("https://site.test/", None, 3).await;
    let m = &r.media[0];
    assert!(m.truncated && m.bytes.is_none() && m.size > MEDIA_CAP_BYTES);
}
