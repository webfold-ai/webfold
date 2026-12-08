//! Robust stress-testing integration suite for `webfold`.
//!
//! Tests realistic web page structures across various domains (docs, news,
//! e-commerce, wiki, forum) and pathological edge cases:
//! - Deep nesting at the configured bound and refusal beyond it
//! - Complete 5MB documents; release-only timing acceptance
//! - Pathological entities and malformed HTML
//! - Sequential crawl simulation with `Template` chrome pruning

use std::time::Instant;
use webfold::{links, render, to_blocks, Template};

// ─────────────────────────────────────────────────────────────────────────────
// 1. DOMAIN FIXTURES
// ─────────────────────────────────────────────────────────────────────────────

#[test]
fn test_documentation_site_extraction() {
    let mut sidebar_links = String::new();
    for i in 1..=50 {
        sidebar_links.push_str(&format!(
            "<li><a href=\"/docs/v2/module_{i}\">Sidebar Guide Module {i}</a></li>\n"
        ));
    }

    let html = format!(
        r##"<!DOCTYPE html>
<html lang="en">
<head>
    <meta charset="UTF-8">
    <title>WebFold API Reference & Architecture</title>
    <style>
        body {{ font-family: sans-serif; }}
        .sidebar {{ width: 250px; position: fixed; }}
        .content {{ margin-left: 260px; }}
    </style>
    <script>
        window.analytics = {{ track: function(event) {{ console.log(event); }} }};
        analytics.track("pageview");
    </script>
</head>
<body>
    <header class="top-banner">
        <div class="banner-notice">Notice: WebFold v2.0 is officially released!</div>
        <form role="search" action="/search" method="get">
            <input type="search" name="q" placeholder="Search documentation...">
            <button type="submit">Search</button>
        </form>
    </header>

    <nav aria-label="Breadcrumb" class="breadcrumbs">
        <ol>
            <li><a href="/">Home</a></li>
            <li><a href="/docs">Documentation</a></li>
            <li><a href="/docs/api">API Reference</a></li>
            <li aria-current="page">to_blocks</li>
        </ol>
    </nav>

    <nav class="sidebar" aria-label="Documentation Sidebar">
        <h2>Documentation Index</h2>
        <ul>
            {sidebar_links}
        </ul>
    </nav>

    <main class="content">
        <h1>Function webfold::to_blocks</h1>
        <p>
            The <code>to_blocks</code> function executes the fundamental B/U chrome-content split
            over an HTML string, producing an ordered sequence of semantic content blocks.
        </p>

        <h2>Function Signature</h2>
        <pre><code>pub fn to_blocks(html: &amp;str, base: &amp;str) -&gt; Vec&lt;Block&gt;</code></pre>

        <h2>Parameters</h2>
        <table>
            <thead>
                <tr>
                    <th>Parameter</th>
                    <th>Type</th>
                    <th>Description</th>
                </tr>
            </thead>
            <tbody>
                <tr>
                    <td><code>html</code></td>
                    <td><code>&amp;str</code></td>
                    <td>The raw HTML source string to be parsed and filtered.</td>
                </tr>
                <tr>
                    <td><code>base</code></td>
                    <td><code>&amp;str</code></td>
                    <td>The base URI used to resolve relative links and assets.</td>
                </tr>
            </tbody>
        </table>

        <h2>Return Value</h2>
        <p>
            Returns a vector of <code>Block</code> structs, each carrying rendered markdown,
            an FNV-1a normalized content signature, and all resolved links.
        </p>

        <h2>Usage Example</h2>
        <pre><code>let html = "&lt;p&gt;Hello world&lt;/p&gt;";
let blocks = to_blocks(html, "https://example.com");
let (markdown, kept, dropped) = render(&amp;blocks, None, 1);
assert_eq!(markdown, "Hello world");</code></pre>

        <section class="notes">
            <h3>Performance Characteristics</h3>
            <p>
                The one-pass byte scanner operates with zero regex overhead and ignores
                irrelevant subtrees such as scripts, stylesheets, and navigation bars.
            </p>
        </section>
    </main>

    <footer class="docs-footer">
        <div class="repo-links">
            <a href="https://github.com/webfold-ai/webfold/edit/main/docs/api/to_blocks.md">
                Edit this page on GitHub
            </a>
        </div>
        <p>&copy; 2026 WebFold Documentation Project. Licensed under Apache-2.0.</p>
    </footer>
</body>
</html>"##
    );

    let base_url = "https://example.com/docs/api/";
    let blocks = to_blocks(&html, base_url);
    let (md, kept, dropped) = render(&blocks, None, 1);

    // 1. Falsifiable property: core documentation content is preserved
    assert!(
        md.contains("# Function webfold::to_blocks"),
        "Heading missing: {md}"
    );
    assert!(
        md.contains("The `to_blocks` function executes the fundamental B/U chrome-content split")
    );
    assert!(md.contains("pub fn to_blocks(html: &str, base: &str) -> Vec<Block>"));
    assert!(md.contains("Parameter"));
    assert!(md.contains("The raw HTML source string to be parsed and filtered."));
    assert!(md.contains("Performance Characteristics"));

    // 2. Falsifiable property: boilerplate elements are stripped
    assert!(
        !md.contains("Sidebar Guide Module 1"),
        "Sidebar links should be stripped"
    );
    assert!(
        !md.contains("Sidebar Guide Module 50"),
        "Sidebar links should be stripped"
    );
    assert!(
        !md.contains("Search documentation..."),
        "Search form should be stripped"
    );
    assert!(
        !md.contains("Notice: WebFold v2.0 is officially released!"),
        "Header banner should be stripped"
    );
    assert!(
        !md.contains("Edit this page on GitHub"),
        "Footer edit link should be stripped"
    );
    assert!(
        !md.contains("window.analytics"),
        "Script code should be stripped"
    );
    assert!(
        !md.contains("font-family: sans-serif"),
        "Style content should be stripped"
    );

    // 3. Falsifiable property: links inside content blocks are resolved and extractable
    let extracted_links = links(&blocks);
    assert!(kept > 0);
    assert_eq!(dropped, 0); // No template passed, nothing dropped at render level
    assert!(
        !extracted_links.contains(
            &"https://github.com/webfold-ai/webfold/edit/main/docs/api/to_blocks.md".to_string()
        ),
        "Footer links should have been dropped during HTML tree filtering"
    );
}

#[test]
fn test_news_media_article_extraction() {
    let html = r##"<!DOCTYPE html>
<html lang="en">
<head>
    <meta charset="UTF-8">
    <title>Deep Ocean Geothermal Biosphere Discovered - Daily Chronicle</title>
    <style>
        .ad-container { display: flex; justify-content: center; background: #eee; }
        .cookie-banner { position: fixed; bottom: 0; width: 100%; background: #222; color: #fff; }
    </style>
    <script>
        function acceptCookies() { document.cookie = "accepted=1; path=/"; }
    </script>
</head>
<body>
    <aside class="cookie-banner" id="cookie-consent">
        <p>We use cookies and telemetry trackers to deliver targeted advertising and optimize your experience.</p>
        <button onclick="acceptCookies()">Accept All Cookies</button>
    </aside>

    <header class="site-header">
        <div class="logo">Daily Chronicle</div>
        <nav class="sticky-nav" aria-label="Main Navigation">
            <ul>
                <li><a href="/world">World News</a></li>
                <li><a href="/science">Science &amp; Nature</a></li>
                <li><a href="/tech">Technology</a></li>
                <li><a href="/opinion">Opinion</a></li>
            </ul>
        </nav>
    </header>

    <main>
        <article class="news-article">
            <div class="article-header">
                <h1>Deep Ocean Geothermal Biosphere Unveils Ancient Metabolic Pathways</h1>
                <h3>Scientists operating robotic submersibles in the Kermadec Trench discover thriving chemoautotrophic ecosystems.</h3>
                <div class="author-bio">
                    <p>By <strong>Dr. Elena Rostova</strong>, Senior Oceanographic Correspondent</p>
                    <time datetime="2026-03-29">Published March 29, 2026</time>
                </div>
            </div>

            <aside class="social-share" aria-label="Share this story">
                <button class="btn-twitter">Share to X</button>
                <button class="btn-facebook">Share to Facebook</button>
                <button class="btn-linkedin">Share to LinkedIn</button>
            </aside>

            <div class="article-body">
                <p>
                    KERMADEC RIDGE — Deploying deep-sea titanium probes to depths exceeding seven kilometers,
                    an international expedition has documented an expansive biological community sustained entirely
                    by subterranean serpentinization and superheated methane vents.
                </p>

                <aside class="ad-slot" id="inline-ad-1">
                    <div class="ad-label">Advertisement</div>
                    <p>Luxury Swiss Timepieces - Spring Sale 40% Off</p>
                    <a href="https://ads.example.com/click/watch">Shop Now</a>
                </aside>

                <p>
                    Initial spectroscopy confirms novel metalloenzymes capable of synthesizing ATP directly
                    from dissolved nickel-iron sulfides without photosynthetic or solar inputs.
                </p>

                <blockquote>
                    "The metabolic efficiency of these barophilic microbes fundamentally alters our model for prebiotic chemistry on terrestrial worlds."
                </blockquote>

                <p>
                    Dr. Rostova and the team spent eighteen months mapping the seafloor anomalies before securing
                    direct physical samples via vacuum-sealed isobaric chambers.
                </p>

                <iframe src="https://ads.example.com/iframe_banner" width="300" height="250">
                    <p>Ad banner iframe fallback</p>
                </iframe>

                <p>
                    Further genomic sequencing will determine whether these organisms branched from the Last Universal
                    Common Ancestor or represent an independent biological genesis event.
                </p>
            </div>

            <aside class="recommended-widget" aria-label="Recommended Reading">
                <h3>Recommended for You</h3>
                <ul>
                    <li><a href="/science/antarctic-ice-drilling">Antarctic Subglacial Lake Drilled to Bedrock</a></li>
                    <li><a href="/tech/quantum-gravimetry">Quantum Gravimetry Deployed in Mineral Exploration</a></li>
                </ul>
            </aside>
        </article>
    </main>

    <footer class="site-footer">
        <p>&copy; 2026 Global Chronicle Media Holdings. All rights reserved.</p>
        <p><a href="/privacy">Privacy Policy</a> | <a href="/terms">Terms of Service</a></p>
    </footer>
</body>
</html>"##;

    let blocks = to_blocks(
        html,
        "https://dailychronicle.example.com/science/deep-ocean",
    );
    let (md, kept, dropped) = render(&blocks, None, 1);

    // 1. Falsifiable property: article text, headline, pullquote, and author bio are extracted
    assert!(md.contains("# Deep Ocean Geothermal Biosphere Unveils Ancient Metabolic Pathways"));
    assert!(md.contains("### Scientists operating robotic submersibles in the Kermadec Trench"));
    assert!(md.contains("By **Dr. Elena Rostova**, Senior Oceanographic Correspondent"));
    assert!(md.contains("Deploying deep-sea titanium probes to depths exceeding seven kilometers"));
    assert!(md.contains("Initial spectroscopy confirms novel metalloenzymes"));
    assert!(md.contains(
        "> \"The metabolic efficiency of these barophilic microbes fundamentally alters our model"
    ));
    assert!(md.contains("represent an independent biological genesis event."));

    // 2. Falsifiable property: boilerplate elements (cookie banner, sticky nav, ads, social buttons, footer) are pruned
    assert!(
        !md.contains("We use cookies and telemetry trackers"),
        "Cookie banner should be stripped"
    );
    assert!(
        !md.contains("Accept All Cookies"),
        "Cookie button should be stripped"
    );
    assert!(!md.contains("World News"), "Nav links should be stripped");
    assert!(
        !md.contains("Share to X"),
        "Social buttons should be stripped"
    );
    assert!(
        !md.contains("Luxury Swiss Timepieces"),
        "Ad block in aside should be stripped"
    );
    assert!(
        !md.contains("Ad banner iframe fallback"),
        "Iframe ad should be stripped"
    );
    assert!(
        !md.contains("Recommended for You"),
        "Recommended reading widget in aside should be stripped"
    );
    assert!(
        !md.contains("All rights reserved"),
        "Footer copyright should be stripped"
    );

    assert!(kept > 0);
    assert_eq!(dropped, 0);
}

#[test]
fn test_wikipedia_style_article_extraction() {
    let html = r##"<!DOCTYPE html>
<html lang="en">
<head>
    <meta charset="UTF-8">
    <title>Ada Lovelace - The Free Knowledge Base</title>
</head>
<body>
    <header class="vector-header">
        <div class="vector-searchbox">
            <input type="search" placeholder="Search knowledge base">
        </div>
    </header>

    <nav id="toc" class="vector-toc" aria-label="Contents">
        <h2>Contents</h2>
        <ul>
            <li><a href="#early_life">1. Early life</a></li>
            <li><a href="#analytical_engine">2. Work on Analytical Engine</a></li>
            <li><a href="#legacy">3. Legacy</a></li>
            <li><a href="#references">4. References</a></li>
            <li><a href="#external_links">5. External links</a></li>
        </ul>
    </nav>

    <main id="content">
        <h1>Ada Lovelace</h1>

        <table class="infobox vcard">
            <tbody>
                <tr><th colspan="2" class="fn">Augusta Ada King, Countess of Lovelace</th></tr>
                <tr><th>Born</th><td>10 December 1815, London, England</td></tr>
                <tr><th>Died</th><td>27 November 1852 (aged 36), Marylebone, London</td></tr>
                <tr><th>Scientific work</th><td>Analytical Engine algorithm</td></tr>
                <tr><th>Spouse</th><td>William King-Noel, 1st Earl of Lovelace</td></tr>
            </tbody>
        </table>

        <p>
            Augusta Ada King, Countess of Lovelace was an English mathematician and writer, chiefly known
            for her work on Charles Babbage's proposed mechanical general-purpose computer, the Analytical Engine.
        </p>

        <h2>Early life</h2>
        <p>
            Lovelace was born on 10 December 1815 as the only child of poet Lord Byron and his wife
            Anne Isabella Noel Byron. Her educational training focused strictly on mathematics and logic.
        </p>

        <h2>Work on Analytical Engine</h2>
        <p>
            Between 1842 and 1843, Lovelace translated an article by Italian military engineer Luigi Menabrea
            on the Analytical Engine, supplementing it with an elaborate set of notes labeled Note A through G.
        </p>
        <p>
            Note G contains an algorithm for calculating Bernoulli numbers, widely cited as the first computer program.
            <sup class="reference"><a href="#cite_note-1">[1]</a></sup>
        </p>

        <h2>Legacy</h2>
        <p>
            The computing language Ada, created on behalf of the United States Department of Defense,
            was named in honor of Lovelace in 1980.
        </p>

        <div class="references-list">
            <h2>References</h2>
            <ol>
                <li>
                    <span class="reference-text">
                        Fuegi, J. and Francis, J. "Lovelace &amp; Babbage and the creation of the 1843 notes".
                        Annals of the History of Computing, 2003.
                    </span>
                </li>
            </ol>
        </div>

        <div class="external-links">
            <h2>External links</h2>
            <ul>
                <li><a href="https://example.org/lovelace-papers">The Lovelace Manuscripts at Oxford Digital Archives</a></li>
            </ul>
        </div>
    </main>

    <footer class="vector-footer">
        <p>Text is available under the Creative Commons Attribution-ShareAlike License 4.0.</p>
    </footer>
</body>
</html>"##;

    let blocks = to_blocks(html, "https://wiki.example.org/wiki/Ada_Lovelace");
    let (md, _, _) = render(&blocks, None, 1);

    // 1. Falsifiable property: headings formatted as markdown headings
    assert!(md.contains("# Ada Lovelace"));
    assert!(md.contains("## Early life"));
    assert!(md.contains("## Work on Analytical Engine"));
    assert!(md.contains("## Legacy"));
    assert!(md.contains("## References"));
    assert!(md.contains("## External links"));

    // 2. Falsifiable property: Infobox table keys and values are retained
    assert!(md.contains("10 December 1815, London, England"));
    assert!(md.contains("Analytical Engine algorithm"));
    assert!(md.contains("William King-Noel, 1st Earl of Lovelace"));

    // 3. Falsifiable property: core body and references are extracted
    assert!(md.contains("chiefly known for her work on Charles Babbage's proposed mechanical general-purpose computer"));
    assert!(md.contains("Note G contains an algorithm for calculating Bernoulli numbers"));
    assert!(md.contains(
        "The computing language Ada, created on behalf of the United States Department of Defense"
    ));
    assert!(md.contains(
        "Fuegi, J. and Francis, J. \"Lovelace & Babbage and the creation of the 1843 notes\""
    ));

    // 4. Falsifiable property: external link target preserved
    assert!(md.contains("[The Lovelace Manuscripts at Oxford Digital Archives](https://example.org/lovelace-papers)"));

    // 5. Falsifiable property: TOC and vector search/footer are stripped
    assert!(
        !md.contains("Contents\n\n1. Early life"),
        "TOC nav should be stripped"
    );
    assert!(
        !md.contains("Search knowledge base"),
        "Search bar in header should be stripped"
    );
    assert!(
        !md.contains("Creative Commons Attribution-ShareAlike License 4.0"),
        "Footer should be stripped"
    );
}

#[test]
fn test_ecommerce_catalog_extraction() {
    let html = r##"<!DOCTYPE html>
<html lang="en">
<head>
    <meta charset="UTF-8">
    <title>AudioPro Studio Master 990 Headphones - Apex Sound Store</title>
</head>
<body>
    <header class="store-header">
        <div class="logo">Apex Sound Store</div>
        <nav class="mega-menu" aria-label="Product Categories">
            <ul>
                <li><a href="/cat/headphones">Studio Headphones</a></li>
                <li><a href="/cat/microphones">Condenser Microphones</a></li>
                <li><a href="/cat/audio-interfaces">Audio Interfaces</a></li>
                <li><a href="/cat/monitors">Studio Monitors</a></li>
            </ul>
        </nav>
    </header>

    <main class="product-page">
        <div class="product-gallery">
            <img src="/images/products/ap990-front.jpg" alt="AudioPro 990 Studio Master Front View">
            <img src="/images/products/ap990-angle.jpg" alt="AudioPro 990 Studio Master Angled Profile">
        </div>

        <div class="product-details">
            <h1>AudioPro Studio Master 990 Reference Headphones</h1>
            <div class="pricing-panel">
                <span class="currency">$</span><span class="sale-price">249.99</span>
                <span class="original-price">$349.99</span>
                <span class="discount-badge">Save 28%</span>
                <span class="stock-status">In Stock - Ready to Ship</span>
            </div>

            <p class="summary">
                Engineered for critical studio mixing and spatial audio mastering, featuring custom 45mm
                neodymium drivers with beryllium diaphragm coating.
            </p>

            <h2>Technical Specifications</h2>
            <table class="specs-table">
                <thead>
                    <tr><th>Specification</th><th>Measurement</th></tr>
                </thead>
                <tbody>
                    <tr><td>Transducer Principle</td><td>Dynamic, Open-back</td></tr>
                    <tr><td>Frequency Response</td><td>5 Hz – 42,000 Hz</td></tr>
                    <tr><td>Nominal Impedance</td><td>250 Ohms</td></tr>
                    <tr><td>Total Harmonic Distortion</td><td>&lt; 0.05% at 1 kHz</td></tr>
                    <tr><td>Weight (without cable)</td><td>295 grams</td></tr>
                </tbody>
            </table>

            <div class="customer-reviews">
                <h2>Verified Customer Reviews</h2>

                <div class="review-entry">
                    <strong>Julian Vance</strong> - <em>Mixing Engineer</em>
                    <p>The stereo imaging and transient response are remarkably accurate. Bass extension is flat down to 20Hz.</p>
                </div>

                <div class="review-entry">
                    <strong>Clara Zhao</strong> - <em>Composer</em>
                    <p>Wore them through a 12-hour film scoring session without any clamping fatigue. Highs are smooth and unhyped.</p>
                </div>
            </div>
        </div>

        <aside class="cross-sell" aria-label="Customers Also Bought">
            <h3>Frequently Bought Together</h3>
            <ul>
                <li><a href="/p/hard-case">Custom EVA Hard Travel Case - $39.99</a></li>
                <li><a href="/p/balanced-cable">4.4mm Pentaconn Balanced Cable - $49.99</a></li>
            </ul>
        </aside>
    </main>

    <footer class="store-footer">
        <p>&copy; 2026 Apex Sound Store Inc. Fast shipping worldwide.</p>
    </footer>
</body>
</html>"##;

    let blocks = to_blocks(html, "https://apexsound.example.com/p/ap990");
    let (md, _, _) = render(&blocks, None, 1);

    // 1. Falsifiable property: product title, price, badges, and description are extracted
    assert!(md.contains("# AudioPro Studio Master 990 Reference Headphones"));
    assert!(md.contains("249.99"));
    assert!(md.contains("Save 28%"));
    assert!(md.contains("In Stock - Ready to Ship"));
    assert!(md.contains("Engineered for critical studio mixing and spatial audio mastering"));

    // 2. Falsifiable property: images resolved with markdown syntax
    assert!(md.contains("![AudioPro 990 Studio Master Front View](https://apexsound.example.com/images/products/ap990-front.jpg)"));
    assert!(md.contains("![AudioPro 990 Studio Master Angled Profile](https://apexsound.example.com/images/products/ap990-angle.jpg)"));

    // 3. Falsifiable property: spec table keys and values are retained
    assert!(md.contains("Dynamic, Open-back"));
    assert!(md.contains("5 Hz – 42,000 Hz"));
    assert!(md.contains("250 Ohms"));
    assert!(md.contains("< 0.05% at 1 kHz"));
    assert!(md.contains("295 grams"));

    // 4. Falsifiable property: customer reviews preserved
    assert!(md.contains("**Julian Vance** - *Mixing Engineer*"));
    assert!(md.contains("The stereo imaging and transient response are remarkably accurate"));
    assert!(md.contains("**Clara Zhao** - *Composer*"));
    assert!(md.contains("Wore them through a 12-hour film scoring session"));

    // 5. Falsifiable property: mega-menu header and cross-sell carousel in aside are pruned
    assert!(
        !md.contains("Studio Monitors"),
        "Mega-menu nav should be stripped"
    );
    assert!(
        !md.contains("Frequently Bought Together"),
        "Cross-sell in aside should be stripped"
    );
    assert!(
        !md.contains("Fast shipping worldwide"),
        "Footer should be stripped"
    );
}

#[test]
fn test_forum_thread_extraction() {
    let html = r##"<!DOCTYPE html>
<html lang="en">
<head>
    <meta charset="UTF-8">
    <title>RFC: SPSC Lock-free Queue Cacheline Optimization - Systems Forum</title>
</head>
<body>
    <header class="forum-header">
        <div class="forum-title">Systems Programming Forum</div>
        <nav class="forum-nav" aria-label="Forum navigation">
            <a href="/login">Log In</a>
            <a href="/register">Register</a>
        </nav>
    </header>

    <nav class="forum-breadcrumbs" aria-label="Breadcrumb">
        <a href="/">Index</a> &gt; <a href="/c/concurrency">Concurrency &amp; Multicore</a>
    </nav>

    <main class="thread-container">
        <article class="thread-op" id="post-1001">
            <div class="op-meta">
                <span class="username"><strong>AlexR</strong></span>
                <span class="user-badge">Moderator</span>
                <time datetime="2026-03-28T14:22:00Z">2026-03-28 14:22 UTC</time>
            </div>
            <h1>RFC: SPSC Lock-free Queue Cacheline Optimization</h1>
            <p>
                When profiling our zero-copy packet ingress pipeline on 64-core AMD EPYC nodes,
                we observed significant cache coherence traffic on the consumer side. Here is our proposed layout:
            </p>
            <pre><code>#[repr(align(64))]
pub struct ProducerSlot&lt;T&gt; {
    head: AtomicUsize,
    _pad: [u8; 56],
}</code></pre>
            <p>Any thoughts on whether explicit 128-byte alignment is warranted for Apple M-series chips?</p>
        </article>

        <section class="replies-list">
            <div class="reply-card" id="post-1002">
                <div class="reply-meta">
                    <span class="username"><strong>David_K</strong></span>
                    <span class="user-badge">Senior Contributor</span>
                    <time datetime="2026-03-28T15:05:00Z">2026-03-28 15:05 UTC</time>
                </div>
                <blockquote>
                    Any thoughts on whether explicit 128-byte alignment is warranted for Apple M-series chips?
                </blockquote>
                <p>
                    Yes, Apple Silicon utilizes 128-byte L2 cachelines. Aligning only to 64 bytes results in
                    adjacent-line false sharing between the producer and consumer cores.
                </p>
            </div>

            <div class="reply-card" id="post-1003">
                <div class="reply-meta">
                    <span class="username"><strong>Maya_Dev</strong></span>
                    <span class="user-badge">Member</span>
                    <time datetime="2026-03-28T15:40:00Z">2026-03-28 15:40 UTC</time>
                </div>
                <blockquote>
                    &gt; Any thoughts on whether explicit 128-byte alignment is warranted for Apple M-series chips?
                    <br>
                    Yes, Apple Silicon utilizes 128-byte L2 cachelines.
                </blockquote>
                <p>
                    Confirmed. We benchmarked this in a ringbuffer and saw a 3.1x throughput improvement
                    by switching from <code>#[repr(align(64))]</code> to <code>#[repr(align(128))]</code>.
                </p>
            </div>
        </section>

        <nav class="pagination" aria-label="Page navigation">
            <span class="current">1</span>
            <a href="?page=2">2</a>
            <a href="?page=3">3</a>
            <a href="?page=2" class="next">Next &gt;</a>
        </nav>
    </main>

    <footer class="forum-footer">
        <p>Powered by RustForum Engine v4.8</p>
    </footer>
</body>
</html>"##;

    let blocks = to_blocks(html, "https://systemsforum.example.com/threads/spsc-rfc");
    let (md, _, _) = render(&blocks, None, 1);

    // 1. Falsifiable property: OP title, author, badge, timestamp, code, text
    assert!(md.contains("# RFC: SPSC Lock-free Queue Cacheline Optimization"));
    assert!(md.contains("**AlexR**"));
    assert!(md.contains("Moderator"));
    assert!(md.contains("2026-03-28 14:22 UTC"));
    assert!(md.contains("pub struct ProducerSlot<T>"));
    assert!(md.contains("Any thoughts on whether explicit 128-byte alignment is warranted"));

    // 2. Falsifiable property: replies with authors, badges, timestamps, nested quotes, code
    assert!(md.contains("**David_K**"));
    assert!(md.contains("Senior Contributor"));
    assert!(md.contains("> Any thoughts on whether explicit 128-byte alignment"));
    assert!(md.contains("Yes, Apple Silicon utilizes 128-byte L2 cachelines."));
    assert!(md.contains("**Maya_Dev**"));
    assert!(md.contains(
        "Confirmed. We benchmarked this in a ringbuffer and saw a 3.1x throughput improvement"
    ));
    assert!(md.contains("`#[repr(align(128))]`"));

    // 3. Falsifiable property: pagination and header/footer chrome pruned
    assert!(!md.contains("Next >"), "Pagination should be stripped");
    assert!(
        !md.contains("Powered by RustForum Engine"),
        "Footer should be stripped"
    );
    assert!(
        !md.contains("Log In"),
        "Forum header auth links should be stripped"
    );
}

// ─────────────────────────────────────────────────────────────────────────────
// 2. PATHOLOGICAL & STRESS CASES
// ─────────────────────────────────────────────────────────────────────────────

#[test]
fn test_deeply_nested_tags() {
    // Leave room for html, body and the payload paragraph at the configured bound.
    let depth = webfold::html_extract::extraction_state::DEFAULT_MAX_DEPTH - 3;
    let mut html = String::with_capacity(depth * 30 + 100);
    html.push_str("<html><body>");
    for i in 0..depth {
        html.push_str(&format!("<div id=\"nest-{i}\">"));
    }
    html.push_str("<p>Deeply nested pearl of wisdom within the configured bound.</p>");
    for _ in 0..depth {
        html.push_str("</div>");
    }
    html.push_str("</body></html>");

    let t0 = Instant::now();
    let blocks = to_blocks(&html, "https://example.com/nested");
    let elapsed = t0.elapsed();

    let (md, _, _) = render(&blocks, None, 1);
    assert!(
        md.contains("Deeply nested pearl of wisdom within the configured bound."),
        "Failed to extract inner text: {md}"
    );
    assert!(
        elapsed.as_millis() < 50,
        "Deeply nested walk took {:?}, exceeding 50ms threshold",
        elapsed
    );

    // Mixed nested tags (div, section, article, span)
    let mut mixed = String::with_capacity(depth * 40 + 100);
    mixed.push_str("<html><body>");
    let tags = ["div", "section", "article", "span"];
    for i in 0..depth {
        let tag = tags[i % tags.len()];
        mixed.push_str(&format!("<{tag} class=\"lvl-{i}\">"));
    }
    mixed.push_str("Core insight inside heterogeneous tag ladder.");
    for i in (0..depth).rev() {
        let tag = tags[i % tags.len()];
        mixed.push_str(&format!("</{tag}>"));
    }
    mixed.push_str("</body></html>");

    let blocks_mixed = to_blocks(&mixed, "https://example.com/mixed");
    let (md_mixed, _, _) = render(&blocks_mixed, None, 1);
    assert!(md_mixed.contains("Core insight inside heterogeneous tag ladder."));

    // A 500-level source exceeds the production bound. It must stop before
    // the deep payload instead of leaking text or exhausting the process stack.
    for closing in [true, false] {
        let mut excessive =
            "<p>Prefix must not become an accepted partial document.</p>".to_string();
        excessive.push_str(&"<div>".repeat(500));
        excessive.push_str("Beyond the admitted nesting domain.");
        if closing {
            excessive.push_str(&"</div>".repeat(500));
        }
        let (markdown, _, _) = render(
            &to_blocks(&excessive, "https://example.com/excess"),
            None,
            1,
        );
        assert!(
            markdown.is_empty(),
            "depth refusal returned a partial document: {markdown}"
        );
    }
    for tag in ["script", "style"] {
        let excessive = format!(
            "<p>Prefix must not be accepted.</p>{}<{tag}>raw text</{tag}>{}",
            "<div>".repeat(webfold::html_extract::extraction_state::DEFAULT_MAX_DEPTH),
            "</div>".repeat(webfold::html_extract::extraction_state::DEFAULT_MAX_DEPTH)
        );
        assert!(
            to_blocks(&excessive, "https://example.com/rawtext-depth").is_empty(),
            "raw-text depth refusal returned a partial document"
        );
    }
}

#[test]
fn test_massive_document_throughput_and_scaling() {
    // Named repetitive-table workload. Debug builds check completeness; only
    // optimized builds carry the release timing acceptance.
    let row_template = "<tr><td>A1</td><td>B2</td><td>C3</td><td>D4</td></tr>\n";

    // 1MB document
    let mut html_1mb = String::with_capacity(1_100_000);
    html_1mb.push_str("<table><tbody>\n");
    while html_1mb.len() + row_template.len() < 1_000_050 {
        html_1mb.push_str(row_template);
    }
    html_1mb.push_str("</tbody></table>\n");
    assert!(html_1mb.len() >= 1_000_000);

    // 5MB document
    let mut html_5mb = String::with_capacity(5_200_000);
    html_5mb.push_str("<table><tbody>\n");
    while html_5mb.len() + row_template.len() < 5_000_050 {
        html_5mb.push_str(row_template);
    }
    html_5mb.push_str("</tbody></table>\n");
    assert!(
        html_5mb.len() >= 5_000_000,
        "Must be >= 5MB, actual: {}",
        html_5mb.len()
    );

    // Measure 1MB
    let t_1mb = Instant::now();
    let blocks_1mb = to_blocks(&html_1mb, "https://example.com/1mb");
    let d_1mb = t_1mb.elapsed();
    assert!(!blocks_1mb.is_empty());

    // Measure 5MB
    let t_5mb = Instant::now();
    let blocks_5mb = to_blocks(&html_5mb, "https://example.com/5mb");
    let d_5mb = t_5mb.elapsed();
    assert!(!blocks_5mb.is_empty());

    for (html, blocks) in [(&html_1mb, &blocks_1mb), (&html_5mb, &blocks_5mb)] {
        let expected_rows = html.matches(row_template).count();
        let (markdown, _, _) = render(blocks, None, 1);
        assert_eq!(
            markdown.matches("A1").count(),
            expected_rows,
            "table rows were lost"
        );
        assert_eq!(
            markdown.matches("D4").count(),
            expected_rows,
            "table cells were lost"
        );
    }
    eprintln!(
        "repetitive-table bytes={} 1mb={d_1mb:?} 5mb={d_5mb:?}",
        html_5mb.len()
    );
    if !cfg!(debug_assertions) {
        assert!(
            d_5mb.as_millis() < 100,
            "release 5MB extraction took {d_5mb:?}, exceeding 100ms"
        );
        let ratio = d_5mb.as_secs_f64() / d_1mb.as_secs_f64().max(0.001);
        assert!(
            ratio < 12.0,
            "scaling degraded: 1MB={d_1mb:?}, 5MB={d_5mb:?}, ratio={ratio:.2}"
        );
    }
}

#[test]
fn test_pathological_entities_and_malformed_html() {
    // 1. Endless `<` without `>`
    let endless_lt = format!("{}Hello World{}", "<".repeat(50_000), "<p>Valid text</p>");
    let b1 = to_blocks(&endless_lt, "https://example.com");
    let (md1, _, _) = render(&b1, None, 1);
    assert!(md1.contains("Valid text"));

    // 2. Unclosed comments: `<!--` without `-->`
    let unclosed_comment = "<!-- This comment never closes, running off EOF\n<p>Hidden?</p>";
    let b2 = to_blocks(unclosed_comment, "https://example.com");
    let (md2, _, _) = render(&b2, None, 1);
    assert_eq!(md2, "", "Content inside unclosed comment should be ignored");

    // 3. Weird comment boundaries
    let tricky_comments =
        "<!-->one<!--->two<!-- -- -->three<!--<!---->four<!--<!--nested-->five<p>Post comment</p>";
    let b3 = to_blocks(tricky_comments, "https://example.com");
    let (md3, _, _) = render(&b3, None, 1);
    assert!(md3.contains("Post comment"));

    // 4. Broken unicode and null bytes
    let malformed_bytes = "<html><body>\0<p>Null\0separated\0text\0with\u{FFFF}valid\u{FEFF}chars</p>\0</body></html>";
    let b4 = to_blocks(malformed_bytes, "https://example.com");
    let (md4, _, _) = render(&b4, None, 1);
    assert!(md4.contains("Null\0separated\0text") || md4.contains("Null"));
    assert!(md4.contains("valid"));

    // 5. Truncated tags and unclosed attribute quotes
    let broken_tags =
        "<div class=\"unclosed<a href=\"http://test.com/path?a=1&b=2<p>Survived text</p>";
    let b5 = to_blocks(broken_tags, "https://example.com");
    let (md5, _, _) = render(&b5, None, 1);
    assert!(md5.contains("Survived text"));

    // 6. Pathological entity sequences
    let entities = "<p>& &amp &amp; &# &#x &#xZZ; &#99999999999999999; &#xD800; &thisentityiswaytoolongtoeverbevalid; &quot;quoted&quot; &lt;brackets&gt;</p>";
    let b6 = to_blocks(entities, "https://example.com");
    let (md6, _, _) = render(&b6, None, 1);
    assert!(md6.contains("\"quoted\" <brackets>"));
}

#[test]
fn test_rapid_sequential_crawl_simulation() {
    const NUM_PAGES: usize = 20;

    let shared_header_html = r##"
        <div class="network-brand-header">
            <h2>Acme Global Enterprise Network</h2>
            <p>Unified Data Transport Subsystem v5.4 - Node 42 Cluster</p>
        </div>
    "##;

    let shared_footer_html = r##"
        <div class="network-brand-footer">
            <p>Confidential and Proprietary. All packet telemetry monitored under ISO-27001 compliance standards.</p>
        </div>
    "##;

    struct CrawlPage {
        url: String,
        unique_token: String,
        blocks: Vec<webfold::Block>,
    }

    let mut pages = Vec::with_capacity(NUM_PAGES);
    let mut template = Template::new();

    // 1. Synthesize 20 pages sharing common headers/footers, each with unique article payload
    for i in 0..NUM_PAGES {
        let url = format!("https://portal.acme.corp/articles/report_{i}");
        let unique_token = format!("UNIQUE-PAYLOAD-TOKEN-UUID-{}", i * 7919 + 17);
        let html = format!(
            r##"<!DOCTYPE html>
<html>
<head><title>Report {i}</title></head>
<body>
    {shared_header_html}
    <main>
        <article>
            <h1>Investigation Dossier #{i}</h1>
            <p>This is unique operational telemetry for sector {i}. Verification token: {unique_token}.</p>
            <p>Performance status for module {i} is strictly nominal across all shards.</p>
        </article>
    </main>
    {shared_footer_html}
</body>
</html>"##
        );

        let blocks = to_blocks(&html, &url);
        // Fold into template accumulator
        template.fold(&blocks);
        pages.push(CrawlPage {
            url,
            unique_token,
            blocks,
        });
    }

    assert_eq!(template.pages, NUM_PAGES as u32);

    // 2. Render each page using the template with min_pages = 2
    for page in &pages {
        let (md, kept, dropped) = render(&page.blocks, Some(&template), 2);

        // Falsifiable property: common chrome is stripped
        assert!(
            !md.contains("Acme Global Enterprise Network"),
            "Shared header was not pruned from {}: \n{}",
            page.url,
            md
        );
        assert!(
            !md.contains("Confidential and Proprietary. All packet telemetry monitored"),
            "Shared footer was not pruned from {}: \n{}",
            page.url,
            md
        );

        // Falsifiable property: 100% of unique per-page content is preserved
        assert!(
            md.contains(&page.unique_token),
            "Unique token {} missing from extracted markdown on page {}",
            page.unique_token,
            page.url
        );
        assert!(
            md.contains("Investigation Dossier #"),
            "Article title missing on page {}",
            page.url
        );

        // Falsifiable property: at least header and footer blocks were dropped
        assert!(
            dropped >= 2,
            "Expected at least 2 chrome blocks dropped, got {dropped}"
        );
        assert!(
            kept >= 1,
            "Expected at least 1 unique content block kept, got {kept}"
        );
    }
}
