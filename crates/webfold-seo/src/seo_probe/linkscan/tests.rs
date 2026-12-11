//! Offline tests for the link collector: an in-memory backend that answers hop by hop, as the
//! real backend does, plus tiny PNG and GIF files built byte by byte.

use super::*;
use crate::fetch::{FetchBackend, FetchOptions, FetchResponse, FetchedResponse};
use crate::seo::SeoAnalysis;
use crate::seo_probe::{AuditOptions, ProbeCx};
use std::collections::HashMap;
use std::future::Future;
use std::pin::Pin;
use std::sync::Mutex;

const ORIGIN: &str = "https://ex.test";

/// Routes by full URL. Unknown URLs answer 404. Status 0 answers with a transport error.
#[derive(Default)]
struct MockSite {
    routes: HashMap<String, (u16, Vec<(String, String)>, Vec<u8>)>,
    hits: Mutex<HashMap<String, usize>>,
    /// Protocol and time to head the backend reports per URL. Absent URLs report neither.
    meta: HashMap<String, (Option<String>, Option<u64>)>,
}

impl MockSite {
    fn timing(mut self, url: &str, protocol: Option<&str>, ttfb_ms: Option<u64>) -> Self {
        self.meta
            .insert(url.to_string(), (protocol.map(str::to_string), ttfb_ms));
        self
    }

    fn route(mut self, url: &str, status: u16, headers: &[(&str, &str)], body: &[u8]) -> Self {
        let headers = headers
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect();
        self.routes
            .insert(url.to_string(), (status, headers, body.to_vec()));
        self
    }

    fn html(self, url: &str, body: &str) -> Self {
        self.route(url, 200, &[("Content-Type", "text/html")], body.as_bytes())
    }

    fn hits(&self, url: &str) -> usize {
        self.hits
            .lock()
            .map(|h| h.get(url).copied().unwrap_or(0))
            .unwrap_or(0)
    }
}

impl FetchBackend for MockSite {
    fn fetch<'a>(
        &'a self,
        url: &'a str,
        _options: &'a FetchOptions,
    ) -> Pin<Box<dyn Future<Output = Result<FetchResponse, String>> + Send + 'a>> {
        Box::pin(async move {
            if let Ok(mut hits) = self.hits.lock() {
                *hits.entry(url.to_string()).or_insert(0) += 1;
            }
            match self.routes.get(url) {
                Some((0, _, _)) => Err("connection refused".to_string()),
                Some((status, headers, body)) => Ok(FetchResponse {
                    status: *status,
                    headers: headers.clone(),
                    body: body.clone(),
                }),
                None => Ok(FetchResponse {
                    status: 404,
                    headers: Vec::new(),
                    body: Vec::new(),
                }),
            }
        })
    }

    fn fetch_with_metadata<'a>(
        &'a self,
        url: &'a str,
        options: &'a FetchOptions,
    ) -> Pin<Box<dyn Future<Output = Result<FetchedResponse, String>> + Send + 'a>> {
        Box::pin(async move {
            let response = self.fetch(url, options).await?;
            let (protocol, ttfb_ms) = self.meta.get(url).cloned().unwrap_or((None, None));
            Ok(FetchedResponse {
                response,
                effective_url: None,
                protocol,
                ttfb_ms,
            })
        })
    }
}

fn page(url: &str, html: &str) -> CrawledPage {
    CrawledPage {
        final_url: None,
        url: url.to_string(),
        status: 200,
        analysis: SeoAnalysis::default(),
        html: html.to_string(),
        headers: Vec::new(),
        fetch_ms: 0,
        ..Default::default()
    }
}

fn run(
    site: &MockSite,
    start: &str,
    pages: &[CrawledPage],
    options: &AuditOptions,
) -> LinkScanFacts {
    let runtime = tokio::runtime::Runtime::new().expect("runtime");
    let handle = runtime.handle().clone();
    let cx = ProbeCx {
        max_pages: 50,
        rt: &handle,
        backend: site,
        start,
        origin: ORIGIN,
        options,
    };
    collect(&cx, pages)
}

fn run_budget(site: &MockSite, pages: &[CrawledPage], budget: usize) -> LinkScanFacts {
    let runtime = tokio::runtime::Runtime::new().expect("runtime");
    let handle = runtime.handle().clone();
    let options = AuditOptions::offline();
    let cx = ProbeCx {
        max_pages: 50,
        rt: &handle,
        backend: site,
        start: "https://ex.test/",
        origin: ORIGIN,
        options: &options,
    };
    collect_with_budget(&cx, pages, budget)
}

fn chain<'a>(facts: &'a LinkScanFacts, start: &str) -> &'a RedirectChain {
    facts
        .chains
        .iter()
        .find(|c| c.start == start)
        .unwrap_or_else(|| panic!("no chain for {start}: {:?}", facts.chains))
}

fn adler32(data: &[u8]) -> u32 {
    let (mut a, mut b) = (1u32, 0u32);
    for &x in data {
        a = (a + x as u32) % 65521;
        b = (b + a) % 65521;
    }
    (b << 16) | a
}

fn crc32(bytes: &[u8]) -> u32 {
    let mut crc = 0xFFFF_FFFFu32;
    for &byte in bytes {
        crc ^= byte as u32;
        for _ in 0..8 {
            let mask = (crc & 1).wrapping_neg();
            crc = (crc >> 1) ^ (0xEDB8_8320 & mask);
        }
    }
    !crc
}

fn png_chunk(kind: &[u8; 4], data: &[u8]) -> Vec<u8> {
    let mut out = (data.len() as u32).to_be_bytes().to_vec();
    out.extend_from_slice(kind);
    out.extend_from_slice(data);
    let mut covered = kind.to_vec();
    covered.extend_from_slice(data);
    out.extend_from_slice(&crc32(&covered).to_be_bytes());
    out
}

/// A valid w x h RGB PNG with one stored (uncompressed) deflate block.
fn png_bytes(w: u32, h: u32) -> Vec<u8> {
    let mut raw = Vec::new();
    for _ in 0..h {
        raw.push(0u8);
        for _ in 0..w {
            raw.extend_from_slice(&[10, 20, 30]);
        }
    }
    let len = raw.len() as u16;
    let mut z = vec![0x78, 0x01, 0x01];
    z.extend_from_slice(&len.to_le_bytes());
    z.extend_from_slice(&(!len).to_le_bytes());
    z.extend_from_slice(&raw);
    z.extend_from_slice(&adler32(&raw).to_be_bytes());
    let mut ihdr = w.to_be_bytes().to_vec();
    ihdr.extend_from_slice(&h.to_be_bytes());
    ihdr.extend_from_slice(&[8, 2, 0, 0, 0]);
    let mut out = b"\x89PNG\r\n\x1a\n".to_vec();
    out.extend(png_chunk(b"IHDR", &ihdr));
    out.extend(png_chunk(b"IDAT", &z));
    out.extend(png_chunk(b"IEND", &[]));
    out
}

/// A valid w x h GIF with two palette colours. Every pixel is its own clear-coded LZW symbol, so
/// the code width stays at 3 bits.
fn gif_bytes(w: u16, h: u16) -> Vec<u8> {
    let mut g = b"GIF89a".to_vec();
    g.extend_from_slice(&w.to_le_bytes());
    g.extend_from_slice(&h.to_le_bytes());
    g.extend_from_slice(&[0x80, 0, 0]);
    g.extend_from_slice(&[0, 0, 0, 255, 255, 255]);
    g.push(0x2C);
    g.extend_from_slice(&[0, 0, 0, 0]);
    g.extend_from_slice(&w.to_le_bytes());
    g.extend_from_slice(&h.to_le_bytes());
    g.push(0);
    g.push(2);
    let mut codes: Vec<u32> = Vec::new();
    for _ in 0..(w as usize * h as usize) {
        codes.push(4);
        codes.push(0);
    }
    codes.push(5);
    let mut bits: Vec<u8> = Vec::new();
    let (mut acc, mut n) = (0u32, 0u32);
    for c in codes {
        acc |= c << n;
        n += 3;
        while n >= 8 {
            bits.push((acc & 0xFF) as u8);
            acc >>= 8;
            n -= 8;
        }
    }
    if n > 0 {
        bits.push(acc as u8);
    }
    for part in bits.chunks(255) {
        g.push(part.len() as u8);
        g.extend_from_slice(part);
    }
    g.push(0);
    g.push(0x3B);
    g
}

#[test]
fn three_hop_chain_and_a_loop() {
    let site = MockSite::default()
        .route("https://ex.test/c1", 301, &[("Location", "/c2")], b"")
        .route(
            "https://ex.test/c2",
            302,
            &[("Location", "https://ex.test/c3")],
            b"",
        )
        .route("https://ex.test/c3", 301, &[("Location", "/final")], b"")
        .html("https://ex.test/final", "<html><body>ok</body></html>")
        .route("https://ex.test/l1", 301, &[("Location", "/l2")], b"")
        .route("https://ex.test/l2", 301, &[("Location", "/l1")], b"");
    let pages = [page(
        "https://ex.test/",
        "<a href='/c1'>c</a><a href='/l1'>l</a>",
    )];
    let facts = run(&site, "https://ex.test/", &pages, &AuditOptions::offline());

    let c1 = chain(&facts, "https://ex.test/c1");
    assert_eq!(c1.hops.len(), 3, "{c1:?}");
    assert!(c1.hops.iter().all(|h| h.kind == "http"));
    assert_eq!(c1.hops[0].location.as_deref(), Some("/c2"));
    assert_eq!(c1.final_url, "https://ex.test/final");
    assert_eq!(c1.final_status, 200);
    assert!(!c1.loop_detected);

    let l1 = chain(&facts, "https://ex.test/l1");
    assert!(l1.loop_detected, "{l1:?}");
    assert_eq!(l1.hops.len(), 2);
    assert_eq!(l1.final_url, "https://ex.test/l1");
}

#[test]
fn meta_refresh_and_script_hops_are_their_own_kind() {
    let site = MockSite::default()
        .html(
            "https://ex.test/m",
            r#"<meta http-equiv="refresh" content="0; url=/final">"#,
        )
        .html(
            "https://ex.test/j",
            r#"<script>window.location = "/final";</script>"#,
        )
        .html("https://ex.test/final", "<html><body>ok</body></html>");
    let pages = [page(
        "https://ex.test/",
        "<a href='/m'>m</a><a href='/j'>j</a>",
    )];
    let facts = run(&site, "https://ex.test/", &pages, &AuditOptions::offline());

    let m = chain(&facts, "https://ex.test/m");
    assert_eq!(m.hops.len(), 1);
    assert_eq!(m.hops[0].kind, "meta-refresh");
    assert_eq!(m.hops[0].location.as_deref(), Some("https://ex.test/final"));
    assert_eq!(m.final_status, 200);
    let j = chain(&facts, "https://ex.test/j");
    assert_eq!(j.hops.len(), 1);
    assert_eq!(j.hops[0].kind, "js");
}

#[test]
fn external_links_are_traced_and_deduplicated() {
    let site = MockSite::default()
        .html("https://other.test/ok", "<html>ok</html>")
        .route(
            "https://other.test/report.pdf",
            200,
            &[
                ("Content-Type", "application/pdf"),
                ("Content-Length", "1234"),
            ],
            &[0u8; 10],
        );
    let pages = [page(
        "https://ex.test/",
        "<a href='https://other.test/gone'>g</a><a href='https://other.test/ok'>o</a>\
         <a href='https://other.test/ok#frag'>o2</a><a href='/doc.pdf'>d</a>\
         <a href='https://other.test/report.pdf'>p</a>",
    )];
    let facts = run(&site, "https://ex.test/", &pages, &AuditOptions::offline());

    let gone = facts
        .external
        .iter()
        .find(|e| e.url == "https://other.test/gone")
        .expect("gone");
    assert_eq!(gone.status, 404);
    assert_eq!(gone.sources, vec!["https://ex.test/".to_string()]);
    assert_eq!(facts.external.len(), 3);
    assert_eq!(
        facts
            .external
            .iter()
            .filter(|e| e.url.ends_with("/ok"))
            .count(),
        1
    );
    // The internal PDF is not routed (404) so it is left out; the external one reports Content-Length.
    assert_eq!(
        facts.pdfs,
        vec![("https://other.test/report.pdf".to_string(), 1234)]
    );
}

#[test]
fn pdf_links_report_their_size_from_content_length() {
    let site = MockSite::default().route(
        "https://ex.test/doc.pdf",
        200,
        &[
            ("Content-Type", "application/pdf"),
            ("Content-Length", "4321"),
        ],
        b"%PDF-1.4",
    );
    let pages = [page("https://ex.test/", "<a href='/doc.pdf'>d</a>")];
    let facts = run(&site, "https://ex.test/", &pages, &AuditOptions::offline());
    assert_eq!(
        facts.pdfs,
        vec![("https://ex.test/doc.pdf".to_string(), 4321)]
    );
}

#[test]
fn fragments_are_checked_on_same_and_other_pages() {
    let site = MockSite::default();
    let pages = [
        page(
            "https://ex.test/",
            "<h3 id='local'>x</h3><a href='/b#missing'>1</a><a href='/b#there'>2</a><a href='#local'>3</a>",
        ),
        page("https://ex.test/b", "<h2 id='there'>t</h2><a name='old'></a>"),
    ];
    let facts = run(&site, "https://ex.test/", &pages, &AuditOptions::offline());
    let find = |href: &str| {
        facts
            .fragments
            .iter()
            .find(|f| f.href == href)
            .unwrap_or_else(|| panic!("no fragment fact for {href}"))
    };
    assert!(!find("/b#missing").exists);
    assert!(find("/b#there").exists);
    let local = find("#local");
    assert!(local.exists);
    assert_eq!(local.target_page, "https://ex.test/");
}

#[test]
fn asset_behind_a_redirect_reports_its_hop_count() {
    let png = png_bytes(2, 2);
    let site = MockSite::default()
        .route(
            "https://ex.test/img/old.png",
            301,
            &[("Location", "/img/new.png")],
            b"",
        )
        .route(
            "https://ex.test/img/new.png",
            200,
            &[
                ("Content-Type", "image/png"),
                ("ETag", "\"v1\""),
                ("Cache-Control", "max-age=60"),
            ],
            &png,
        );
    let pages = [page("https://ex.test/", "<img src='/img/old.png' alt='x'>")];
    let facts = run(&site, "https://ex.test/", &pages, &AuditOptions::offline());

    let asset = facts
        .assets
        .iter()
        .find(|a| a.url == "https://ex.test/img/old.png")
        .expect("asset");
    assert_eq!(asset.kind, "image");
    assert_eq!(asset.hops, 1);
    assert_eq!(asset.final_url, "https://ex.test/img/new.png");
    assert_eq!(asset.status, 200);
    assert_eq!(asset.content_type.as_deref(), Some("image/png"));
    assert_eq!(asset.body_bytes, png.len() as u64);
    assert!(asset.etag && !asset.last_modified);
    assert_eq!(asset.cache_control.as_deref(), Some("max-age=60"));
    assert!(asset.same_origin);

    let image = facts
        .images
        .iter()
        .find(|i| i.url == "https://ex.test/img/old.png")
        .expect("image");
    assert_eq!(image.format, Some("png"));
    assert_eq!(
        (image.natural_width, image.natural_height),
        (Some(2), Some(2))
    );
    assert_eq!(image.declared.len(), 1);
    assert_eq!(image.declared[0].alt.as_deref(), Some("x"));
}

#[test]
fn png_and_gif_natural_sizes_are_read() {
    use crate::render::images::decode;
    let png = png_bytes(3, 5);
    let gif = gif_bytes(4, 3);
    assert!(decode(&png).is_ok(), "the test PNG must be a valid file");
    assert!(decode(&gif).is_ok(), "the test GIF must be a valid file");

    let site = MockSite::default()
        .route(
            "https://ex.test/a.png",
            200,
            &[("Content-Type", "image/png")],
            &png,
        )
        .route(
            "https://ex.test/b.gif",
            200,
            &[("Content-Type", "image/gif")],
            &gif,
        );
    let pages = [page(
        "https://ex.test/",
        "<img src='/a.png'><img src='/b.gif'>",
    )];
    let facts = run(&site, "https://ex.test/", &pages, &AuditOptions::offline());
    let png_fact = facts
        .images
        .iter()
        .find(|i| i.url.ends_with("a.png"))
        .expect("png");
    assert_eq!(png_fact.format, Some("png"));
    assert_eq!(
        (png_fact.natural_width, png_fact.natural_height),
        (Some(3), Some(5))
    );
    assert_eq!(png_fact.animated, Some(false));
    let gif_fact = facts
        .images
        .iter()
        .find(|i| i.url.ends_with("b.gif"))
        .expect("gif");
    assert_eq!(gif_fact.format, Some("gif"));
    assert_eq!(
        (gif_fact.natural_width, gif_fact.natural_height),
        (Some(4), Some(3))
    );
    assert_eq!(gif_fact.animated, Some(false));
}

#[test]
fn every_srcset_candidate_is_probed() {
    let site = MockSite::default();
    let pages = [page(
        "https://ex.test/",
        "<img src='/a.jpg' srcset='/a-2x.jpg 2x, /a-3x.jpg 3x'>",
    )];
    let facts = run(&site, "https://ex.test/", &pages, &AuditOptions::offline());
    for url in [
        "https://ex.test/a.jpg",
        "https://ex.test/a-2x.jpg",
        "https://ex.test/a-3x.jpg",
    ] {
        assert!(
            facts.assets.iter().any(|a| a.url == url),
            "{url} was not probed: {:?}",
            facts.assets
        );
        assert_eq!(
            facts.images.iter().filter(|i| i.url == url).count(),
            1,
            "{url} has no image fact"
        );
    }
    let two_x = facts
        .images
        .iter()
        .find(|i| i.url.ends_with("a-2x.jpg"))
        .expect("2x");
    assert!(two_x.declared.iter().all(|u| u.srcset));
}

#[test]
fn click_depth_counts_followed_links_from_the_start() {
    let site = MockSite::default();
    let pages = [
        page("https://ex.test/", "<a href='/a'>a</a>"),
        page("https://ex.test/a", "<a href='/b'>b</a>"),
        page(
            "https://ex.test/b",
            "<a href='/c'>c</a><a href='/nf' rel='nofollow'>n</a>",
        ),
        page("https://ex.test/c", "<p>end</p>"),
        page("https://ex.test/nf", "<p>hidden</p>"),
    ];
    let facts = run(&site, "https://ex.test/", &pages, &AuditOptions::offline());
    assert!(facts
        .click_depth
        .contains(&("https://ex.test/c".to_string(), 3)));
    assert!(facts
        .click_depth
        .contains(&("https://ex.test/".to_string(), 0)));
    assert!(!facts.click_depth.iter().any(|(u, _)| u.ends_with("/nf")));
}

#[test]
fn inbound_links_from_navigation_only_are_flagged() {
    let site = MockSite::default();
    let pages = [
        page(
            "https://ex.test/",
            "<nav><a href='/only-nav'>Menu item</a><a href='/both'>Both</a></nav>\
             <main><a href='/both'>Read both</a></main>",
        ),
        page("https://ex.test/only-nav", "<p>x</p>"),
        page("https://ex.test/both", "<p>y</p>"),
    ];
    let facts = run(&site, "https://ex.test/", &pages, &AuditOptions::offline());
    let only = facts
        .inbound
        .iter()
        .find(|i| i.url == "https://ex.test/only-nav")
        .expect("only-nav");
    assert!(only.from_nav_only);
    assert_eq!(only.total, 1);
    assert_eq!(only.anchor_texts, vec!["Menu item".to_string()]);
    let both = facts
        .inbound
        .iter()
        .find(|i| i.url == "https://ex.test/both")
        .expect("both");
    assert!(!both.from_nav_only);
    assert_eq!(both.total, 2);
}

#[test]
fn get_form_action_is_requested_and_post_is_not() {
    let site = MockSite::default();
    let pages = [page(
        "https://ex.test/",
        "<form action='/search' method='get'><input name='q' type='text'></form>\
         <form action='/login' method='post'><input type='password' name='pw'></form>",
    )];
    let facts = run(&site, "https://ex.test/", &pages, &AuditOptions::offline());
    assert_eq!(facts.forms.len(), 2);
    let search = &facts.forms[0];
    assert_eq!(search.method, "get");
    assert_eq!(search.action.as_deref(), Some("https://ex.test/search"));
    assert_eq!(search.action_status, Some(404));
    assert_eq!(search.input_names, vec!["q".to_string()]);
    let login = &facts.forms[1];
    assert_eq!(login.action_status, None);
    assert!(login.has_password);
    assert_eq!(
        site.hits("https://ex.test/login"),
        0,
        "POST actions are never requested"
    );
}

#[test]
fn caps_bound_external_links_and_assets() {
    let site = MockSite::default();
    let pages = [page(
        "https://ex.test/",
        "<a href='https://a.test/'>a</a><a href='https://b.test/'>b</a><a href='https://c.test/'>c</a>\
         <img src='/1.png'><img src='/2.png'><img src='/3.png'><img src='/4.png'>",
    )];
    let mut options = AuditOptions::offline();
    options.max_external_links = 1;
    options.max_assets = 2;
    let facts = run(&site, "https://ex.test/", &pages, &options);
    assert_eq!(facts.external.len(), 1);
    assert_eq!(facts.assets.len(), 2);
    assert_eq!(facts.images.len(), 2);
}

#[test]
fn the_request_budget_stops_collection() {
    let site = MockSite::default();
    let pages = [page(
        "https://ex.test/",
        "<a href='https://a.test/'>a</a><a href='https://b.test/'>b</a><img src='/1.png'>",
    )];
    let facts = run_budget(&site, &pages, 3);
    assert!(facts.budget_exhausted);
    assert!(facts.requests_made <= 3, "{}", facts.requests_made);
    assert!(facts.external.len() < 2);
}

#[test]
fn a_shared_asset_is_requested_once() {
    let site = MockSite::default().route(
        "https://ex.test/shared.css",
        200,
        &[("Content-Type", "text/css")],
        b"body{}",
    );
    let pages = [
        page(
            "https://ex.test/",
            "<link rel='stylesheet' href='/shared.css'>",
        ),
        page(
            "https://ex.test/x",
            "<link rel='stylesheet' href='/shared.css'>",
        ),
    ];
    let facts = run(&site, "https://ex.test/", &pages, &AuditOptions::offline());
    assert_eq!(site.hits("https://ex.test/shared.css"), 1);
    assert_eq!(
        facts
            .assets
            .iter()
            .filter(|a| a.url.ends_with("shared.css"))
            .count(),
        1
    );
    let asset = facts
        .assets
        .iter()
        .find(|a| a.url.ends_with("shared.css"))
        .expect("css");
    assert_eq!(asset.kind, "stylesheet");
    assert_eq!(asset.page, "https://ex.test/");
}

#[test]
fn an_uncrawled_internal_target_marks_the_crawl_capped() {
    let site = MockSite::default();
    let pages = [page("https://ex.test/", "<a href='/deep'>deep</a>")];
    let facts = run(&site, "https://ex.test/", &pages, &AuditOptions::offline());
    assert_eq!(facts.uncrawled_internal_targets, 1);
    assert!(facts.crawl_capped);

    let all = [
        page("https://ex.test/", "<a href='/deep'>deep</a>"),
        page("https://ex.test/deep", "<p>x</p>"),
    ];
    let complete = run(&site, "https://ex.test/", &all, &AuditOptions::offline());
    assert_eq!(complete.uncrawled_internal_targets, 0);
    assert!(!complete.crawl_capped);
}

#[test]
fn open_graph_images_are_probed_with_declared_size() {
    let png = png_bytes(2, 2);
    let site = MockSite::default().route(
        "https://ex.test/og.png",
        200,
        &[("Content-Type", "image/png")],
        &png,
    );
    let pages = [page(
        "https://ex.test/",
        "<meta property='og:image' content='/og.png'><meta property='og:image:width' content='1200'>\
         <meta name='twitter:image' content='https://ex.test/missing.png'>",
    )];
    let facts = run(&site, "https://ex.test/", &pages, &AuditOptions::offline());
    let og = facts
        .og_images
        .iter()
        .find(|o| o.url == "https://ex.test/og.png")
        .expect("og");
    assert_eq!(og.status, 200);
    assert_eq!(og.format, Some("png"));
    assert_eq!((og.natural_width, og.natural_height), (Some(2), Some(2)));
    assert_eq!(og.declared_width, Some(1200));
    assert_eq!(og.declared_height, None);
    let missing = facts
        .og_images
        .iter()
        .find(|o| o.url.ends_with("missing.png"))
        .expect("twitter");
    assert_eq!(missing.status, 404);
    assert_eq!(missing.natural_width, None);
}

#[test]
fn failed_requests_are_recorded_not_fatal() {
    let site = MockSite::default().route("https://ex.test/down", 0, &[], b"");
    let pages = [page(
        "https://ex.test/",
        "<a href='/down'>d</a><a href='https://other.test/x'>x</a>",
    )];
    let facts = run(&site, "https://ex.test/", &pages, &AuditOptions::offline());
    let chain = chain(&facts, "https://ex.test/down");
    assert_eq!(chain.final_status, 0);
    assert!(chain.error.is_some());
    assert!(facts.error.is_none());
}

#[test]
fn malformed_html_does_not_panic() {
    let site = MockSite::default();
    let html = [
        "<a href=\"unterminated",
        "<<<>>> </ <! <?",
        "<form><input name=",
        "<picture><source srcset=\"",
        "<script>location.href = ",
        "<style>body{background:url(",
        "<a href=\"é\">ü</a><img src='ö.png'",
        "</a></form></picture></figure></nav></main>",
        "<!-- never closed <a href='/x'>",
        "<img srcset=',,, , 2x'><video poster=''><a href='mailto:x@y'>m</a>",
    ];
    let pages: Vec<CrawledPage> = html
        .iter()
        .enumerate()
        .map(|(i, h)| page(&format!("https://ex.test/p{i}"), h))
        .collect();
    let facts = run(&site, "https://ex.test/", &pages, &AuditOptions::offline());
    assert!(facts.error.is_none());
    assert!(!facts.anchors.is_empty());
}

#[test]
fn anchors_record_where_they_sit_and_their_target() {
    let site = MockSite::default();
    let pages = [page(
        "https://ex.test/",
        "<header><a href='/h'>H</a></header><main><a href='/m' rel='nofollow'>M</a>\
         <a href='mailto:a@b.test'>mail</a></main><footer><a href='#'>F</a></footer>",
    )];
    let facts = run(&site, "https://ex.test/", &pages, &AuditOptions::offline());
    assert_eq!(facts.anchors.len(), 4);
    let h = &facts.anchors[0];
    assert!(h.in_nav && h.is_internal);
    assert_eq!(h.target.as_deref(), Some("https://ex.test/h"));
    let m = &facts.anchors[1];
    assert!(m.in_main && !m.in_nav);
    assert_eq!(m.rel, vec!["nofollow".to_string()]);
    assert_eq!(facts.anchors[2].target, None);
    let f = &facts.anchors[3];
    assert!(f.in_footer && f.target.is_none());
}

// ---- Wave 3: asset timing, headers, initiators, markup, fonts, hints, alternates, iframes.

const PAGE: &str = "https://ex.test/";

fn asset<'a>(facts: &'a LinkScanFacts, url: &str) -> &'a AssetFact {
    facts
        .assets
        .iter()
        .find(|a| a.url == url)
        .expect("asset probed")
}

#[test]
fn asset_timing_is_filled_for_a_probed_asset() {
    let site = MockSite::default().route(
        "https://ex.test/a.png",
        200,
        &[("Content-Type", "image/png")],
        &png_bytes(2, 2),
    );
    let pages = [page(PAGE, r#"<img src="/a.png">"#)];
    let facts = run(&site, PAGE, &pages, &AuditOptions::offline());
    let a = asset(&facts, "https://ex.test/a.png");
    assert!(
        a.start_ms.is_some_and(|s| s >= 0.0),
        "start {:?}",
        a.start_ms
    );
    assert!(a.duration_ms.is_some_and(|d| d >= 0.0));
    assert!(a.ttfb_ms.is_none(), "the backend reports no first byte");
}

#[test]
fn asset_timing_is_empty_when_the_budget_ends_first() {
    let site = MockSite::default().route(
        "https://ex.test/a.png",
        200,
        &[("Content-Type", "image/png")],
        &png_bytes(2, 2),
    );
    let pages = [page(PAGE, r#"<img src="/a.png">"#)];
    let facts = run_budget(&site, &pages, 1);
    assert!(facts.budget_exhausted);
    assert!(facts.assets.is_empty(), "no asset was probed");
}

#[test]
fn protocol_and_ttfb_are_filled_from_the_backend() {
    let site = MockSite::default()
        .route(
            "https://ex.test/a.png",
            200,
            &[("Content-Type", "image/png")],
            &png_bytes(2, 2),
        )
        .timing("https://ex.test/a.png", Some("http/1.1"), Some(12));
    let pages = [page(PAGE, r#"<img src="/a.png">"#)];
    let facts = run(&site, PAGE, &pages, &AuditOptions::offline());
    let a = asset(&facts, "https://ex.test/a.png");
    assert_eq!(a.protocol.as_deref(), Some("http/1.1"));
    assert_eq!(a.ttfb_ms, Some(12.0));
}

#[test]
fn protocol_and_ttfb_are_none_when_the_backend_reports_none() {
    let site = MockSite::default().route(
        "https://ex.test/a.png",
        200,
        &[("Content-Type", "image/png")],
        &png_bytes(2, 2),
    );
    let pages = [page(PAGE, r#"<img src="/a.png">"#)];
    let facts = run(&site, PAGE, &pages, &AuditOptions::offline());
    let a = asset(&facts, "https://ex.test/a.png");
    assert!(a.protocol.is_none());
    assert!(a.ttfb_ms.is_none());
}

#[test]
fn set_cookie_redaction_keeps_name_and_attributes_only() {
    use super::trace::redact_set_cookie;
    assert_eq!(
        redact_set_cookie("sid=abc123; Path=/; Secure; Foo=bar"),
        "sid=<redacted>; Path=/; Secure"
    );
    assert_eq!(redact_set_cookie("sid=abc123"), "sid=<redacted>");
    assert_eq!(redact_set_cookie("bare-token"), "<redacted>");
}

#[test]
fn response_headers_and_set_cookie_are_kept_and_capped() {
    let long = "x".repeat(400);
    let headers: Vec<(&str, &str)> = vec![
        ("Content-Type", "image/png"),
        ("Set-Cookie", "a=1; Path=/; Secure"),
        ("Set-Cookie", "b=2; HttpOnly"),
        ("X-Long", long.as_str()),
    ];
    let site = MockSite::default().route("https://ex.test/a.png", 200, &headers, &png_bytes(2, 2));
    let pages = [page(PAGE, r#"<img src="/a.png">"#)];
    let facts = run(&site, PAGE, &pages, &AuditOptions::offline());
    let a = asset(&facts, "https://ex.test/a.png");
    assert_eq!(
        a.set_cookie,
        vec![
            "a=<redacted>; Path=/; Secure".to_string(),
            "b=<redacted>; HttpOnly".to_string()
        ]
    );
    assert!(
        a.headers
            .iter()
            .filter(|(k, _)| k == "set-cookie")
            .all(|(_, v)| !v.contains("=1") && !v.contains("=2")),
        "cookie values must not reach the facts: {:?}",
        a.headers
    );
    let long_value = a
        .headers
        .iter()
        .find(|(k, _)| k == "x-long")
        .map(|(_, v)| v.chars().count());
    assert_eq!(long_value, Some(300));
}

#[test]
fn headers_and_set_cookie_are_empty_for_a_failed_asset() {
    let site = MockSite::default();
    let pages = [page(PAGE, r#"<img src="/missing.png">"#)];
    let facts = run(&site, PAGE, &pages, &AuditOptions::offline());
    let a = asset(&facts, "https://ex.test/missing.png");
    assert_eq!(a.status, 404);
    assert!(a.headers.is_empty());
    assert!(a.set_cookie.is_empty());
}

#[test]
fn css_import_carries_the_stylesheet_as_initiator() {
    let site = MockSite::default()
        .route(
            "https://ex.test/main.css",
            200,
            &[("Content-Type", "text/css")],
            br#"@import url("/base.css");"#,
        )
        .route(
            "https://ex.test/base.css",
            200,
            &[("Content-Type", "text/css")],
            b"body{}",
        );
    let pages = [page(PAGE, r#"<link rel="stylesheet" href="/main.css">"#)];
    let facts = run(&site, PAGE, &pages, &AuditOptions::offline());
    let base = asset(&facts, "https://ex.test/base.css");
    assert_eq!(base.kind, "stylesheet");
    assert_eq!(base.initiator.as_deref(), Some("https://ex.test/main.css"));
}

#[test]
fn a_page_reference_has_no_initiator() {
    let site = MockSite::default().route(
        "https://ex.test/main.css",
        200,
        &[("Content-Type", "text/css")],
        b"body{}",
    );
    let pages = [page(PAGE, r#"<link rel="stylesheet" href="/main.css">"#)];
    let facts = run(&site, PAGE, &pages, &AuditOptions::offline());
    assert_eq!(asset(&facts, "https://ex.test/main.css").initiator, None);
}

#[test]
fn font_faces_in_stylesheets_and_inline_styles_are_probed_as_fonts() {
    let site = MockSite::default().route(
        "https://ex.test/s.css",
        200,
        &[("Content-Type", "text/css")],
        br#"@font-face{font-family:A;src:url("/f/ext.woff2") format("woff2")}"#,
    );
    let pages = [page(
        PAGE,
        r#"<style>@font-face{font-family:B;src:url(/f/inline.woff2)}</style>
           <link rel="stylesheet" href="/s.css">"#,
    )];
    let facts = run(&site, PAGE, &pages, &AuditOptions::offline());
    let inline = asset(&facts, "https://ex.test/f/inline.woff2");
    assert_eq!(inline.kind, "font");
    assert_eq!(inline.initiator, None, "inline style is the page's own");
    let ext = asset(&facts, "https://ex.test/f/ext.woff2");
    assert_eq!(ext.kind, "font");
    assert_eq!(ext.initiator.as_deref(), Some("https://ex.test/s.css"));
}

#[test]
fn no_font_asset_without_a_font_face() {
    let pages = [page(PAGE, "<style>body{color:red}</style>")];
    let facts = run(&MockSite::default(), PAGE, &pages, &AuditOptions::offline());
    assert!(facts.assets.iter().all(|a| a.kind != "font"));
}

#[test]
fn markup_facts_are_read_from_the_declaring_element() {
    let site = MockSite::default()
        .route(
            "https://ex.test/p.css",
            200,
            &[("Content-Type", "text/css")],
            b"",
        )
        .route(
            "https://ex.test/f.woff2",
            200,
            &[("Content-Type", "font/woff2")],
            b"",
        )
        .route(
            "https://ex.test/m.js",
            200,
            &[("Content-Type", "text/javascript")],
            b"",
        );
    let html = r#"<head><link rel="stylesheet" media="print" href="/p.css">
        <link rel="preload" as="font" href="/f.woff2" crossorigin fetchpriority="HIGH">
        <script async type="module" src="/m.js"></script></head>"#;
    let facts = run(&site, PAGE, &[page(PAGE, html)], &AuditOptions::offline());
    let css = asset(&facts, "https://ex.test/p.css");
    assert!(css.in_head);
    assert_eq!(css.media.as_deref(), Some("print"));
    assert_eq!(css.rel.as_deref(), Some("stylesheet"));
    let font = asset(&facts, "https://ex.test/f.woff2");
    assert_eq!(font.as_attr.as_deref(), Some("font"));
    assert_eq!(font.crossorigin.as_deref(), Some("anonymous"));
    assert_eq!(font.fetchpriority.as_deref(), Some("high"));
    let js = asset(&facts, "https://ex.test/m.js");
    assert!(js.is_async && js.is_module && !js.is_defer);
    assert!(js.in_head);
}

#[test]
fn markup_facts_are_empty_for_a_body_image() {
    let facts = run(
        &MockSite::default(),
        PAGE,
        &[page(PAGE, r#"<body><img src="/i.png"></body>"#)],
        &AuditOptions::offline(),
    );
    let img = asset(&facts, "https://ex.test/i.png");
    assert!(!img.in_head && !img.is_async && !img.is_defer && !img.is_module);
    assert!(img.media.is_none() && img.rel.is_none() && img.as_attr.is_none());
    assert!(img.crossorigin.is_none() && img.fetchpriority.is_none());
}

#[test]
fn preconnect_and_dns_prefetch_hints_are_recorded_not_fetched() {
    let html = r#"<link rel="preconnect" href="https://cdn.ex.test" crossorigin>
        <link rel="dns-prefetch" href="//img.ex.test">"#;
    let site = MockSite::default();
    let facts = run(&site, PAGE, &[page(PAGE, html)], &AuditOptions::offline());
    assert_eq!(facts.hints.len(), 2);
    let pre = &facts.hints[0];
    assert_eq!(pre.rel, "preconnect");
    assert_eq!(pre.href, "https://cdn.ex.test");
    assert!(pre.crossorigin);
    let dns = &facts.hints[1];
    assert_eq!(dns.rel, "dns-prefetch");
    assert!(dns.href.starts_with("https://img.ex.test"));
    assert!(!dns.crossorigin);
    assert_eq!(
        site.hits("https://cdn.ex.test"),
        0,
        "a hint is never fetched"
    );
}

#[test]
fn no_hints_without_hint_links() {
    let facts = run(
        &MockSite::default(),
        PAGE,
        &[page(PAGE, "<p>no hints</p>")],
        &AuditOptions::offline(),
    );
    assert!(facts.hints.is_empty());
}

#[test]
fn mobile_alternate_is_traced_and_reports_its_canonical() {
    let site = MockSite::default().html(
        "https://ex.test/m/",
        r#"<html><head><link rel="canonical" href="https://ex.test/"></head></html>"#,
    );
    let html = r#"<link rel="alternate" media="only screen and (max-width: 640px)" href="/m/">"#;
    let facts = run(&site, PAGE, &[page(PAGE, html)], &AuditOptions::offline());
    assert_eq!(facts.mobile_alternates.len(), 1);
    let alt = &facts.mobile_alternates[0];
    assert_eq!(alt.page, PAGE);
    assert_eq!(alt.href, "https://ex.test/m/");
    assert_eq!(alt.media, "only screen and (max-width: 640px)");
    assert_eq!(alt.status, 200);
    assert_eq!(alt.final_url, "https://ex.test/m/");
    assert_eq!(alt.canonical_back.as_deref(), Some("https://ex.test/"));
}

#[test]
fn no_mobile_alternates_without_an_alternate_link() {
    let facts = run(
        &MockSite::default(),
        PAGE,
        &[page(PAGE, "<p>none</p>")],
        &AuditOptions::offline(),
    );
    assert!(facts.mobile_alternates.is_empty());
}

#[test]
fn iframe_is_recorded_with_title_and_loading() {
    let html = r#"<iframe src="/embed" title="Map" loading="LAZY"></iframe>"#;
    let facts = run(
        &MockSite::default(),
        PAGE,
        &[page(PAGE, html)],
        &AuditOptions::offline(),
    );
    assert_eq!(facts.iframes.len(), 1);
    let frame = &facts.iframes[0];
    assert_eq!(frame.src, "https://ex.test/embed");
    assert_eq!(frame.title.as_deref(), Some("Map"));
    assert_eq!(frame.loading.as_deref(), Some("lazy"));
}

#[test]
fn no_iframe_fact_without_an_iframe() {
    let facts = run(
        &MockSite::default(),
        PAGE,
        &[page(PAGE, "<p>none</p>")],
        &AuditOptions::offline(),
    );
    assert!(facts.iframes.is_empty());
}
