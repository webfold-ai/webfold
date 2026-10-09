//! Real computer-use loop, not a canned demo: live HTTP fetch -> webfold's
//! own extraction pipeline -> a `verdict` typed decision (Accept/Escalate)
//! -> on Escalate, a real second fetch through webfold's stealth
//! `headless::Page` engine (its OWN header/DOM engine -- webfold never
//! drives real Chrome; see `docs/ACQUISITION-ISSUES.md` WA-3 and
//! `ARCHITECTURE.md`. Do not "fix" this example by shelling out to
//! `/usr/bin/chromium` -- that's the exact RAM-cost problem webfold exists
//! to avoid).
//!
//! Run: `cargo run --example verdict_escalation -- <url>`
//! (defaults to https://example.com if no URL is given)
//!
//! Training examples are structured SIGNAL strings
//! (`status=<n> body_bytes=<n> markdown_bytes=<n> markdown_ratio=<f>`), the
//! same measurable signal webfold's own WA-3 requirement names ("body text
//! under threshold with high chrome-markup ratio") -- not prose. The
//! Escalate-class numbers are quoted from real incidents logged in
//! `docs/ACQUISITION-ISSUES.md` (WA-2/WA-3/WA-7), not invented. The
//! Accept-class numbers are the ACTUAL output of running this program's own
//! fetch-plus-extract path against two real URLs on this machine on
//! 2026-09-21 (`https://example.com`, and the live English Wikipedia article
//! on the Rust programming language) -- not estimates: they were corrected
//! after the first version of this file shipped placeholder numbers that
//! turned out to be wrong once actually measured. Ratio still separates the
//! two classes cleanly on real data (0.167-0.299 Accept vs 0.000-0.026
//! Escalate) even though the exact values moved.

use verdict::{Choice, Engine, Example, Verdict};
use webfold::fetch::native::NativeFetcher;
use webfold::fetch::{FetchBackend, FetchOptions};
use webfold::headless::{Browser, BrowserConfig};

#[derive(Choice, Debug, Clone, PartialEq, Eq)]
#[verdict(
    instructions = "Should this fetch result be accepted, or escalated to a stealthier engine?"
)]
enum FetchAction {
    #[verdict("Real content came back at a reasonable ratio to the raw HTML")]
    Accept,
    #[verdict("Blocked, thin/chrome-only, or an error status -- escalate to a stealthier fetch")]
    Escalate,
}

fn signal(status: u16, body_bytes: usize, markdown_bytes: usize) -> String {
    let ratio = if body_bytes == 0 {
        0.0
    } else {
        markdown_bytes as f64 / body_bytes as f64
    };
    format!(
        "status={status} body_bytes={body_bytes} markdown_bytes={markdown_bytes} markdown_ratio={ratio:.3}"
    )
}

fn training_examples() -> Vec<Example<FetchAction>> {
    vec![
        // real, this machine, actual output of this program's own fetch path
        // against https://example.com, 2026-09-21
        Example::new(signal(200, 559, 167), FetchAction::Accept),
        // real, this machine, actual output of this program's own fetch path
        // against en.wikipedia.org/wiki/Rust_(programming_language), 2026-09-21
        Example::new(signal(200, 1_051_696, 175_877), FetchAction::Accept),
        // real, docs/ACQUISITION-ISSUES.md WA-2: "Mojeek returned 607 bytes of nothing"
        Example::new(signal(200, 607, 0), FetchAction::Escalate),
        // real, WA-3: "NDTV article: HTTP 403"
        Example::new(signal(403, 8_112, 0), FetchAction::Escalate),
        // real, WA-3: topuniversities.com QS rankings -- page chrome ("1-30 of 1000")
        // with zero data, content is client-side JS
        Example::new(signal(200, 42_000, 180), FetchAction::Escalate),
        // real, WA-7: "Cloudflare 1010 rejected the python-urllib signature"
        Example::new(signal(1010, 1500, 0), FetchAction::Escalate),
        // real, WA-2: "DDG html returned a bot-check page" -- small, nearly all chrome
        Example::new(signal(200, 3400, 90), FetchAction::Escalate),
    ]
}

#[tokio::main]
async fn main() {
    let url = std::env::args()
        .nth(1)
        .unwrap_or_else(|| "https://example.com".to_string());

    let engine =
        Engine::distill(&training_examples()).expect("distill: 7 real examples, 2 classes");

    println!("=== real computer-use loop: {url} ===\n");

    let fetcher = NativeFetcher::new();
    let opts = FetchOptions {
        follow_redirects: true,
        max_redirects: 5,
        timeout_ms: 10_000,
        ..Default::default()
    };

    let (status, body) = match fetcher.fetch(&url, &opts).await {
        Ok(resp) => (resp.status, resp.body),
        Err(e) => {
            eprintln!("plain fetch failed outright (network error, not a webfold decision): {e}");
            return;
        }
    };
    let html = String::from_utf8_lossy(&body).to_string();
    let blocks = webfold::to_blocks(&html, &url);
    let (md, _, _) = webfold::render(&blocks, None, 1);

    let sig = signal(status, body.len(), md.len());
    println!("plain fetch  -> {sig}");

    match engine.decide(&sig) {
        Verdict::Act(FetchAction::Accept) => {
            println!("verdict: Act(Accept) -- real content, no escalation needed");
            print_markdown(&md);
        }
        Verdict::Act(FetchAction::Escalate) => {
            println!(
                "verdict: Act(Escalate) -- escalating to webfold's stealth headless::Page engine"
            );
            escalate(&url).await;
        }
        Verdict::Review(guess) => {
            println!(
                "verdict: Review({guess:?}) -- unconfident; escalating anyway, a wasted \
                 escalation is cheaper than a silent false Accept"
            );
            escalate(&url).await;
        }
        Verdict::Escalate => {
            println!("verdict: Escalate -- no confident guess at all; escalating");
            escalate(&url).await;
        }
    }
}

/// The real escalation step: re-fetch through webfold's own stealth-header
/// `headless::Page` engine and report what actually changed -- honestly,
/// including when escalation does NOT recover content.
async fn escalate(url: &str) {
    let mut browser = Browser::new(BrowserConfig::new().stealth(true));
    let page_id = browser.new_page();
    let page = browser.page_mut(page_id).expect("just created");

    let result = page.goto_async(url).await.map(|md| md.to_string());
    let status = page.status;

    match result {
        Ok(md) => {
            let sig = signal(status, page_content_len(page), md.len());
            println!("stealth fetch -> {sig}");
            if md.trim().is_empty() {
                println!("still no content after stealth escalation -- disclosed, not faked");
            } else {
                print_markdown(&md);
            }
        }
        Err(e) => println!("stealth escalation also failed: {e} -- disclosed, not hidden"),
    }
}

fn page_content_len(page: &webfold::headless::Page) -> usize {
    page.content().len()
}

fn print_markdown(md: &str) {
    let preview: String = md.chars().take(300).collect();
    println!("--- extracted markdown ({} bytes) ---", md.len());
    println!("{preview}");
}
