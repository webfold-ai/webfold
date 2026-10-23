use super::*;
use crate::search::fetch_policy::{Egress, Execution, HostPolicy};
use std::sync::atomic::{AtomicUsize, Ordering};

/// Scripted executor: replies by URL substring and route, counting calls.
struct Mock {
    rules: Vec<(&'static str, Option<Route>, Raw)>,
    calls: Mutex<Vec<(String, Route)>>,
    inflight: AtomicUsize,
    peak: AtomicUsize,
    delay_ms: u64,
    supported: Vec<Route>,
}

impl Mock {
    fn new(rules: Vec<(&'static str, Option<Route>, Raw)>) -> Self {
        Self {
            rules,
            calls: Mutex::new(vec![]),
            inflight: AtomicUsize::new(0),
            peak: AtomicUsize::new(0),
            delay_ms: 0,
            supported: vec![],
        }
    }
}

fn raw(status: u16, ct: &str, body: &str) -> Raw {
    Raw {
        status,
        content_type: Some(ct.into()),
        retry_after: None,
        body: body.as_bytes().to_vec(),
    }
}

impl Executor for Mock {
    fn supports(&self, r: Route) -> bool {
        r == Route::DIRECT || self.supported.contains(&r)
    }
    fn run<'a>(&'a self, url: &'a str, route: Route) -> ExecFuture<'a> {
        Box::pin(async move {
            self.calls.lock().unwrap().push((url.to_string(), route));
            let now = self.inflight.fetch_add(1, Ordering::SeqCst) + 1;
            self.peak.fetch_max(now, Ordering::SeqCst);
            if self.delay_ms > 0 {
                tokio::time::sleep(Duration::from_millis(self.delay_ms)).await;
            }
            self.inflight.fetch_sub(1, Ordering::SeqCst);
            for (needle, only, reply) in &self.rules {
                if url.contains(needle) && only.is_none_or(|r| r == route) {
                    return Ok(reply.clone());
                }
            }
            Ok(raw(404, "text/html", "nope"))
        })
    }
}

fn long_page() -> String {
    format!(
        "<html><body><article><h1>Title</h1><p>{}</p></article></body></html>",
        "word ".repeat(300)
    )
}

fn extractor() -> Arc<Extractor> {
    Arc::new(|_url, r: &Raw| {
        let t = String::from_utf8_lossy(&r.body).replace(['<', '>'], " ");
        let ok = t.split_whitespace().count() >= 100;
        (t, ok)
    })
}

fn fast_policy() -> PolicyTable {
    PolicyTable {
        default: HostPolicy {
            min_interval_ms: 0,
            max_concurrency: 4,
            ..HostPolicy::default()
        },
        hosts: Default::default(),
    }
}

#[test]
fn links_are_found_in_markdown_angle_brackets_bare_urls_and_dois() {
    let l = extract_links("See [paper](https://arxiv.org/abs/1706.03762), <https://example.com/a>, https://example.org/b. And doi:10.1038/s41586-020-2649-2; (https://x.test/p_(q)) end");
    assert_eq!(
        l,
        vec![
            "https://arxiv.org/abs/1706.03762",
            "https://example.com/a",
            "https://example.org/b",
            "https://doi.org/10.1038/s41586-020-2649-2",
            "https://x.test/p_(q)"
        ]
    );
    assert!(extract_links("no links, just 10.5 and http").is_empty());
}

#[test]
fn urlset_from_blocks_reconciles_mentions_with_unique_urls() {
    let blocks = vec![
        "[a](https://arxiv.org/abs/1706.03762) [b](https://example.com/x?utm_source=q)".to_string(),
        "https://arxiv.org/pdf/1706.03762v2.pdf and https://example.com/x and https://example.com/y".to_string(),
        "nothing here".to_string(),
    ];
    let (set, mentions) = build_urlset(&blocks);
    assert_eq!(mentions, vec![2, 3, 0]);
    assert_eq!(set.len(), 3);
    let m = metrics(&[], &mentions);
    assert_eq!(m["reconciliation"]["total_mentions"], 5);
    let dup = mentions.iter().sum::<usize>() - set.len();
    assert_eq!(dup, 2);
    assert_eq!(set.entries()[0].blocks, vec![0, 1]);
}

#[tokio::test]
async fn arxiv_resolves_to_fulltext_through_the_pdf_candidate() {
    let mock = Arc::new(Mock::new(vec![(
        "arxiv.org/pdf/1706.03762",
        None,
        raw(200, "text/html", &long_page()),
    )]));
    let router = Arc::new(Router::new(fast_policy(), mock.clone(), extractor(), 8));
    let (set, _) = build_urlset(&["https://arxiv.org/abs/1706.03762v7".to_string()]);
    let recs = router.run(&set).await;
    assert_eq!(recs[0].outcome, Outcome::ResolvedFulltext);
    assert!(recs[0].text.as_deref().unwrap().contains("word"));
    assert_eq!(
        mock.calls.lock().unwrap().len(),
        1,
        "stops at the first full text; the metadata API is not called"
    );
}

#[tokio::test]
async fn a_forbidden_host_is_not_escalated_even_when_stronger_routes_exist() {
    let mut mock = Mock::new(vec![(
        "walled.test",
        None,
        raw(403, "text/html", "Access denied"),
    )]);
    mock.supported = vec![Route {
        exec: Execution::Http,
        egress: Egress::Residential,
    }];
    let mock = Arc::new(mock);
    let mut pol = fast_policy();
    pol.hosts.insert(
        "walled.test".into(),
        HostPolicy {
            egresses: vec![Egress::Direct, Egress::Residential],
            min_interval_ms: 0,
            ..HostPolicy::default()
        },
    );
    let router = Arc::new(Router::new(pol, mock.clone(), extractor(), 4));
    let (set, _) = build_urlset(&["https://walled.test/paper".to_string()]);
    let recs = router.run(&set).await;
    assert_eq!(recs[0].outcome, Outcome::Forbidden);
    let calls = mock.calls.lock().unwrap();
    assert_eq!(calls.len(), 1);
    assert_eq!(calls[0].1, Route::DIRECT);
}

#[tokio::test]
async fn a_challenge_escalates_only_to_the_route_the_host_policy_allows() {
    let flare = Route {
        exec: Execution::FlareSolverr,
        egress: Egress::Direct,
    };
    let mut mock = Mock::new(vec![
        (
            "cf.test",
            Some(Route::DIRECT),
            raw(403, "text/html", "<title>Just a moment...</title>"),
        ),
        ("cf.test", Some(flare), raw(200, "text/html", &long_page())),
    ]);
    mock.supported = vec![flare];
    let mock = Arc::new(mock);
    let mut pol = fast_policy();
    pol.hosts.insert(
        "cf.test".into(),
        HostPolicy {
            executions: vec![Execution::Http, Execution::FlareSolverr],
            min_interval_ms: 0,
            ..HostPolicy::default()
        },
    );
    let router = Arc::new(Router::new(pol, mock.clone(), extractor(), 4));
    let (set, _) = build_urlset(&[
        "https://cf.test/a".to_string(),
        "https://plain.test/b".to_string(),
    ]);
    let recs = router.run(&set).await;
    let cf = recs.iter().find(|r| r.host == "cf.test").unwrap();
    assert_eq!(cf.outcome, Outcome::ResolvedFulltext);
    assert_eq!(
        cf.trail,
        vec![
            "http/direct:challenge@direct",
            "flare_solverr/direct:resolved_fulltext@direct"
        ]
    );
    // the host without an opt-in never saw FlareSolverr
    assert!(mock
        .calls
        .lock()
        .unwrap()
        .iter()
        .filter(|(u, _)| u.contains("plain.test"))
        .all(|(_, r)| *r == Route::DIRECT));
}

#[tokio::test]
async fn a_200_that_extracts_to_nothing_is_not_success() {
    let mock = Arc::new(Mock::new(vec![(
        "shell.test",
        None,
        raw(200, "text/html", "<html><div id=app></div></html>"),
    )]));
    let router = Arc::new(Router::new(fast_policy(), mock, extractor(), 4));
    let (set, _) = build_urlset(&["https://shell.test/x".to_string()]);
    let recs = router.run(&set).await;
    assert_eq!(recs[0].outcome, Outcome::ExtractionInvalid);
    assert!(!recs[0].outcome.is_usable());
}

#[tokio::test]
async fn doi_resolves_via_crossref_and_unpaywall_to_an_open_copy() {
    let crossref = r#"{"message":{"title":["A Paper"],"abstract":"<p>Abstract.</p>","link":[]}}"#;
    let unpaywall = r#"{"oa_locations":[{"host_type":"repository","url_for_pdf":null,"url":"https://repo.test/a"}]}"#;
    let mock = Arc::new(Mock::new(vec![
        (
            "api.crossref.org",
            None,
            raw(200, "application/json", crossref),
        ),
        (
            "api.unpaywall.org",
            None,
            raw(200, "application/json", unpaywall),
        ),
        ("repo.test/a", None, raw(200, "text/html", &long_page())),
    ]));
    let mut router = Router::new(fast_policy(), mock.clone(), extractor(), 4);
    router.contact_email = Some("me@example.org".into());
    let router = Arc::new(router);
    let (set, _) = build_urlset(&["doi:10.1234/abc".to_string()]);
    let recs = router.run(&set).await;
    assert_eq!(
        recs[0].outcome,
        Outcome::ResolvedFulltext,
        "{:?}",
        recs[0].trail
    );
    assert!(recs[0].route.starts_with("unpaywall"));
    // the publisher page itself (doi.org redirect) was never hit
    assert!(mock
        .calls
        .lock()
        .unwrap()
        .iter()
        .all(|(u, _)| !u.starts_with("https://doi.org")));
}

#[tokio::test]
async fn metadata_only_is_reported_as_metadata_not_fulltext() {
    let crossref = r#"{"message":{"title":["A Paper"],"abstract":"Abstract."}}"#;
    let mock = Arc::new(Mock::new(vec![
        (
            "api.crossref.org",
            None,
            raw(200, "application/json", crossref),
        ),
        ("doi.org", None, raw(403, "text/html", "denied")),
    ]));
    let router = Arc::new(Router::new(fast_policy(), mock, extractor(), 4));
    let (set, _) = build_urlset(&["https://doi.org/10.1234/abc".to_string()]);
    let recs = router.run(&set).await;
    assert_eq!(recs[0].outcome, Outcome::ResolvedMetadata);
    assert!(recs[0].text.as_deref().unwrap().starts_with("# A Paper"));
    let m = metrics(&recs, &[1]);
    assert_eq!(m["metadata_coverage"], 1.0);
    assert_eq!(m["fulltext_coverage"], 0.0);
}

#[tokio::test]
async fn rate_limit_pauses_then_retries_the_same_route() {
    struct Once(AtomicUsize);
    impl Executor for Once {
        fn supports(&self, r: Route) -> bool {
            r == Route::DIRECT
        }
        fn run<'a>(&'a self, _u: &'a str, _r: Route) -> ExecFuture<'a> {
            Box::pin(async move {
                if self.0.fetch_add(1, Ordering::SeqCst) == 0 {
                    Ok(Raw {
                        status: 429,
                        content_type: None,
                        retry_after: Some(1),
                        body: vec![],
                    })
                } else {
                    Ok(raw(200, "text/html", &long_page()))
                }
            })
        }
    }
    let router = Arc::new(Router::new(
        fast_policy(),
        Arc::new(Once(AtomicUsize::new(0))),
        extractor(),
        2,
    ));
    let (set, _) = build_urlset(&["https://slow.test/a".to_string()]);
    let t0 = Instant::now();
    let recs = router.run(&set).await;
    assert_eq!(recs[0].outcome, Outcome::ResolvedFulltext);
    assert!(
        t0.elapsed() >= Duration::from_millis(900),
        "honoured Retry-After: {:?}",
        t0.elapsed()
    );
    assert_eq!(recs[0].trail.len(), 2);
}

#[tokio::test]
async fn per_host_concurrency_is_bounded_while_other_hosts_proceed() {
    let mut mock = Mock::new(vec![("", None, raw(200, "text/html", &long_page()))]);
    mock.delay_ms = 60;
    let mock = Arc::new(mock);
    let mut pol = fast_policy();
    pol.hosts.insert(
        "one.test".into(),
        HostPolicy {
            max_concurrency: 2,
            min_interval_ms: 0,
            ..HostPolicy::default()
        },
    );
    let router = Arc::new(Router::new(pol, mock.clone(), extractor(), 64));
    let blocks: Vec<String> = (0..8).map(|i| format!("https://one.test/p{i}")).collect();
    let (set, _) = build_urlset(&blocks);
    let t0 = Instant::now();
    let recs = router.run(&set).await;
    assert!(recs.iter().all(|r| r.outcome.is_success()));
    assert!(
        mock.peak.load(Ordering::SeqCst) <= 2,
        "peak {}",
        mock.peak.load(Ordering::SeqCst)
    );
    assert!(
        t0.elapsed() >= Duration::from_millis(230),
        "8 requests, 2 at a time, 60ms each"
    );

    // distinct hosts run in parallel
    let mut mock2 = Mock::new(vec![("", None, raw(200, "text/html", &long_page()))]);
    mock2.delay_ms = 60;
    let mock2 = Arc::new(mock2);
    let router2 = Arc::new(Router::new(fast_policy(), mock2.clone(), extractor(), 64));
    let blocks2: Vec<String> = (0..8).map(|i| format!("https://h{i}.test/p")).collect();
    let (set2, _) = build_urlset(&blocks2);
    let t1 = Instant::now();
    router2.run(&set2).await;
    assert!(
        t1.elapsed() < Duration::from_millis(230),
        "{:?}",
        t1.elapsed()
    );
    assert!(mock2.peak.load(Ordering::SeqCst) >= 4);
}

#[test]
fn metrics_report_cost_latency_failures_and_escalation_value() {
    use crate::search::urlset::Entry;
    let mk = |host: &str, outcome: Outcome, trail: &[&str], ms: u64, cost: f64| ManifestRecord {
        entry: Entry {
            id: 0,
            canonical: format!("https://{host}/x"),
            original: String::new(),
            blocks: vec![0],
        },
        host: host.into(),
        group: group_of(host).into(),
        outcome,
        attempts: trail.len() as u32,
        route: "http/direct".into(),
        detail: None,
        trail: trail.iter().map(|s| s.to_string()).collect(),
        ms,
        cost,
        text: None,
    };
    let recs = vec![
        mk(
            "arxiv.org",
            Outcome::ResolvedFulltext,
            &["http/direct:resolved_fulltext@arxiv-pdf"],
            100,
            1.0,
        ),
        mk(
            "cf.test",
            Outcome::ResolvedFulltext,
            &[
                "http/direct:challenge@direct",
                "flare_solverr/direct:resolved_fulltext@direct",
            ],
            900,
            11.0,
        ),
        mk(
            "wall.test",
            Outcome::Forbidden,
            &["http/direct:forbidden@direct"],
            50,
            1.0,
        ),
        mk(
            "pubmed.ncbi.nlm.nih.gov",
            Outcome::ResolvedMetadata,
            &["http/direct:resolved_metadata@pubmed-efetch"],
            300,
            1.0,
        ),
    ];
    let m = metrics(&recs, &[3, 2]);
    assert_eq!(m["fulltext_coverage"], 0.5);
    assert_eq!(m["metadata_coverage"], 0.75);
    assert_eq!(m["failure_reason_by_host"]["wall.test"]["forbidden"], 1);
    assert_eq!(m["browser_fallback"]["attempts"], 1);
    assert_eq!(m["browser_fallback"]["successes"], 1);
    assert_eq!(m["reconciliation"]["duplicate_mentions"], 1);
    assert!((m["cost_per_usable_document"].as_f64().unwrap() - 14.0 / 3.0).abs() < 1e-9);
    assert_eq!(m["latency_ms"]["p50"], 300);
    assert_eq!(m["by_source"]["arxiv"]["fulltext"], 1);
}

#[tokio::test]
async fn entries_that_resolve_to_the_same_copy_share_one_fetch() {
    let crossref = r#"{"message":{"title":["A Paper"]}}"#;
    let unpaywall = r#"{"oa_locations":[{"host_type":"repository","url_for_pdf":null,"url":"https://repo.test/a"}]}"#;
    let mut mock = Mock::new(vec![
        (
            "api.crossref.org",
            None,
            raw(200, "application/json", crossref),
        ),
        (
            "api.unpaywall.org",
            None,
            raw(200, "application/json", unpaywall),
        ),
        ("repo.test/a", None, raw(200, "text/html", &long_page())),
    ]);
    mock.delay_ms = 30;
    let mock = Arc::new(mock);
    let mut router = Router::new(fast_policy(), mock.clone(), extractor(), 8);
    router.contact_email = Some("me@example.org".into());
    let router = Arc::new(router);
    let (set2, _) = build_urlset(&[
        "https://doi.org/10.1234/abc".to_string(),
        "https://dx.doi.org/10.1234/ABC".to_string(),
    ]);
    assert_eq!(set2.len(), 1);
    let recs = router.run(&set2).await;
    assert!(recs[0].outcome.is_success());
    let repo_calls = mock
        .calls
        .lock()
        .unwrap()
        .iter()
        .filter(|(u, _)| u.contains("repo.test"))
        .count();
    assert_eq!(repo_calls, 1);

    // two distinct canonical URLs that share a candidate: a publisher page and its DOI
    let mock = Arc::new(Mock::new(vec![
        (
            "api.crossref.org",
            None,
            raw(200, "application/json", crossref),
        ),
        (
            "api.unpaywall.org",
            None,
            raw(200, "application/json", unpaywall),
        ),
        ("repo.test/a", None, raw(200, "text/html", &long_page())),
    ]));
    let mut router = Router::new(fast_policy(), mock.clone(), extractor(), 8);
    router.contact_email = Some("me@example.org".into());
    let router = Arc::new(router);
    let (set3, _) = build_urlset(&[
        "https://doi.org/10.1038/abc".to_string(),
        "https://www.nature.com/articles/abc".to_string(),
    ]);
    assert_eq!(set3.len(), 2);
    let recs = router.run(&set3).await;
    assert!(recs.iter().all(|r| r.outcome.is_success()));
    let c = mock.calls.lock().unwrap();
    assert_eq!(
        c.iter().filter(|(u, _)| u.contains("repo.test")).count(),
        1,
        "one fetch of the shared copy"
    );
    assert_eq!(
        c.iter()
            .filter(|(u, _)| u.contains("api.crossref.org"))
            .count(),
        1
    );
    drop(c);
    assert!(recs
        .iter()
        .any(|r| r.trail.iter().any(|t| t.contains("(cached)"))));
}
