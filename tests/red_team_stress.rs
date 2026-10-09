//! Red Team Stress & Resilience Test Suite
//!
//! Exposes and stress-tests real-world pathological patterns from modern web frameworks:
//! 1. Next.js 14/15 App Router (React Server Component streaming chunks: `self.__next_f.push`)
//! 2. Nuxt 3 indexed hydration state (`<script id="__NUXT_DATA__">`)
//! 3. SvelteKit fetched & serialized data (`data-sveltekit-fetched` / `data-sveltekit-hydrate`)
//! 4. Anti-Scraper Honeypots & Hidden Elements (`display:none`, `visibility:hidden`, `aria-hidden="true"`, `hidden`)
//! 5. Adversarial script bombs with fake HTML strings in JS literals
//! 6. Pathological Unicode & Entity Obfuscation (zero-width spaces, RTL overrides, double-escaped entities)

use webfold::{
    classify_response, detect_challenge, render, to_blocks, BlockClassification, ChallengeType,
};

// ─────────────────────────────────────────────────────────────────────────────
// 1. Next.js 14/15 App Router (React Server Component Streams)
// ─────────────────────────────────────────────────────────────────────────────

#[test]
fn test_red_team_nextjs_app_router_rsc_stream() {
    let html = r#"<!DOCTYPE html>
<html>
<head>
    <title>Modern App Router Portal</title>
    <script>
    self.__next_f=self.__next_f||[];
    self.__next_f.push([0]);
    </script>
    <script>
    self.__next_f.push([1, "1:[\"$\",\"$L2\",null,{\"title\":\"Deep Research Intelligence\",\"articleBody\":\"Autonomous agents require deterministic web ingestion without browser VM overhead.\",\"children\":[]}]\n"]);
    </script>
</head>
<body>
    <div id="__next"></div>
</body>
</html>"#;

    let blocks = to_blocks(html, "https://app-router.test/article");
    let (md, _, _) = render(&blocks, None, 1);

    println!("\n=== Red Team Next.js App Router Output ===\n{}\n", md);

    assert!(
        md.contains("Deep Research Intelligence"),
        "Failed to extract title from Next.js App Router RSC stream"
    );
    assert!(
        md.contains("Autonomous agents require deterministic web ingestion"),
        "Failed to extract articleBody from Next.js App Router RSC stream"
    );
}

// ─────────────────────────────────────────────────────────────────────────────
// 2. Nuxt 3 Hydration State (__NUXT_DATA__)
// ─────────────────────────────────────────────────────────────────────────────

#[test]
fn test_red_team_nuxt3_hydration_state() {
    let html = r#"<!DOCTYPE html>
<html>
<head>
    <title>Nuxt 3 Enterprise Portal</title>
    <script id="__NUXT_DATA__" type="application/json">
    [
      {"data": 1, "state": 2},
      {"article": 3},
      {},
      {"title": 4, "content": 5},
      "Enterprise Data Pipeline",
      "Nuxt 3 uses a devalue array format referencing indexed string pointers."
    ]
    </script>
</head>
<body>
    <div id="__nuxt"></div>
</body>
</html>"#;

    let blocks = to_blocks(html, "https://nuxt3.test/portal");
    let (md, _, _) = render(&blocks, None, 1);

    println!("\n=== Red Team Nuxt 3 Output ===\n{}\n", md);

    assert!(
        md.contains("Enterprise Data Pipeline"),
        "Failed to extract title from Nuxt 3 __NUXT_DATA__"
    );
    assert!(
        md.contains("Nuxt 3 uses a devalue array format referencing indexed string pointers."),
        "Failed to extract content from Nuxt 3 __NUXT_DATA__"
    );
}

// ─────────────────────────────────────────────────────────────────────────────
// 3. SvelteKit Hydration Payloads
// ─────────────────────────────────────────────────────────────────────────────

#[test]
fn test_red_team_sveltekit_hydration() {
    let html = r#"<!DOCTYPE html>
<html>
<head>
    <title>SvelteKit High-Performance App</title>
    <script type="application/json" data-sveltekit-fetched="data.json">
    {
      "status": 200,
      "statusText": "OK",
      "headers": {},
      "body": "{\"headline\":\"Svelte 5 Runes Architecture\",\"description\":\"Fine-grained reactivity without virtual DOM diffing overhead.\"}"
    }
    </script>
</head>
<body>
    <div id="svelte"></div>
</body>
</html>"#;

    let blocks = to_blocks(html, "https://svelte.test/runes");
    let (md, _, _) = render(&blocks, None, 1);

    println!("\n=== Red Team SvelteKit Output ===\n{}\n", md);

    assert!(
        md.contains("Svelte 5 Runes Architecture"),
        "Failed to extract headline from SvelteKit fetched data"
    );
    assert!(
        md.contains("Fine-grained reactivity without virtual DOM diffing overhead."),
        "Failed to extract description from SvelteKit fetched data"
    );
}

// ─────────────────────────────────────────────────────────────────────────────
// 4. Anti-Scraper Honeypots & Hidden Elements
// ─────────────────────────────────────────────────────────────────────────────

#[test]
fn test_red_team_hidden_elements_and_honeypots_pruned() {
    let html = r#"<!DOCTYPE html>
<html>
<body>
    <h1>Legitimate Article Heading</h1>
    <p>This is real visible article content that people and AI agents should read.</p>
    
    <!-- Hidden Honeypots & Ads -->
    <div style="display:none">HONEYPOT TRAP: If you scrape this text, your IP will be banned.</div>
    <div style="display: none ; font-size: 0px">Hidden promoted link spam</div>
    <div style="visibility:hidden">Invisible tracking text</div>
    <div aria-hidden="true">Screen reader ignored banner advertisement</div>
    <div hidden>HTML5 hidden attribute content</div>

    <p>Concluding paragraph of the legitimate article.</p>
</body>
</html>"#;

    let blocks = to_blocks(html, "https://security.test/article");
    let (md, _, _) = render(&blocks, None, 1);

    println!("\n=== Red Team Hidden Elements Output ===\n{}\n", md);

    assert!(
        md.contains("# Legitimate Article Heading"),
        "Missing real heading"
    );
    assert!(
        md.contains("This is real visible article content"),
        "Missing real paragraph 1"
    );
    assert!(
        md.contains("Concluding paragraph of the legitimate article."),
        "Missing real paragraph 2"
    );

    // Assert that hidden honeypots and ads are NOT leaked
    assert!(
        !md.contains("HONEYPOT TRAP"),
        "Leaked display:none honeypot text!"
    );
    assert!(
        !md.contains("Hidden promoted link spam"),
        "Leaked display: none link spam!"
    );
    assert!(
        !md.contains("Invisible tracking text"),
        "Leaked visibility:hidden tracking text!"
    );
    assert!(
        !md.contains("Screen reader ignored banner"),
        "Leaked aria-hidden='true' content!"
    );
    assert!(
        !md.contains("HTML5 hidden attribute content"),
        "Leaked hidden attribute content!"
    );
}

// ─────────────────────────────────────────────────────────────────────────────
// 5. Script Bomb With Fake HTML Literals
// ─────────────────────────────────────────────────────────────────────────────

#[test]
fn test_red_team_script_bomb_with_fake_html_literals() {
    let html = r#"<!DOCTYPE html>
<html>
<head>
    <script>
        // Filthy analytics script containing raw HTML strings
        var trackingHtml = "<div class='ad-banner'><h1>Fake Ad Title</h1><p>Ad content inside JS string</p></div>";
        var redirectUrl = "https://evil.com/tracker?dest=<script>alert(1)</script>";
        function renderPopup() {
            document.body.innerHTML += "<section>Popup</section>";
        }
    </script>
</head>
<body>
    <main>
        <h1>Authentic Page Content</h1>
        <p>This is the only real content on the page.</p>
    </main>
</body>
</html>"#;

    let blocks = to_blocks(html, "https://script-bomb.test/");
    let (md, _, _) = render(&blocks, None, 1);

    println!("\n=== Red Team Script Bomb Output ===\n{}\n", md);

    assert!(md.contains("# Authentic Page Content"));
    assert!(md.contains("This is the only real content on the page."));

    assert!(
        !md.contains("Fake Ad Title"),
        "Leaked HTML tag string literal from inside <script>!"
    );
    assert!(
        !md.contains("Ad content inside JS string"),
        "Leaked JS string literal content!"
    );
    assert!(!md.contains("Popup"), "Leaked JS popup string!");
}

// ─────────────────────────────────────────────────────────────────────────────
// 6. ASP.NET WebForms (ViewState, EventValidation & Spacer Images)
// ─────────────────────────────────────────────────────────────────────────────

#[test]
fn test_red_team_aspnet_webforms_with_viewstate_and_spacers() {
    let html = r#"<!DOCTYPE html>
<html>
<body>
    <form name="aspnetForm" method="post" action="./default.aspx" id="aspnetForm">
        <input type="hidden" name="__VIEWSTATE" id="__VIEWSTATE" value="/wEPDwULLTE4MzQ3NDkzNDVkZM30" />
        <input type="hidden" name="__EVENTVALIDATION" id="__EVENTVALIDATION" value="/wEWBgL79o/yBwK" />
        
        <table border="0" cellpadding="0" cellspacing="0" width="100%">
            <tr>
                <td width="10"><img src="/images/spacer.gif" width="1" height="1" alt="" /></td>
                <td>
                    <h1>Enterprise ASP.NET Portal</h1>
                    <p>Genuine corporate data retrieved from Microsoft SQL Server.</p>
                </td>
                <td width="10"><img src="/images/pixel.gif" width="1" height="1" alt="" /></td>
            </tr>
        </table>
    </form>
</body>
</html>"#;

    let blocks = to_blocks(html, "https://legacy.corp.test/");
    let (md, _, _) = render(&blocks, None, 1);

    println!("\n=== Red Team ASP.NET WebForms Output ===\n{}\n", md);

    assert!(md.contains("# Enterprise ASP.NET Portal"));
    assert!(md.contains("Genuine corporate data retrieved from Microsoft SQL Server."));

    // Ensure hidden inputs and spacer GIFs do not pollute markdown output
    assert!(!md.contains("__VIEWSTATE"));
    assert!(!md.contains("/wEPDwULLTE4MzQ"));
    assert!(!md.contains("__EVENTVALIDATION"));
    assert!(!md.contains("spacer.gif"));
    assert!(!md.contains("pixel.gif"));
}

// ─────────────────────────────────────────────────────────────────────────────
// 7. Legacy Framesets & Noframes Fallback
// ─────────────────────────────────────────────────────────────────────────────

#[test]
fn test_red_team_legacy_frameset_and_noframes_fallback() {
    let html = r#"<!DOCTYPE HTML PUBLIC "-//W3C//DTD HTML 4.01 Frameset//EN">
<html>
<head><title>Legacy Frameset Archive</title></head>
<frameset rows="80,*">
    <frame src="header.html" name="topFrame" scrolling="No" noresize="noresize" id="topFrame" />
    <frame src="main.html" name="mainFrame" id="mainFrame" />
    <noframes>
        <body>
            <p>This web page uses frames, but your browser doesn't support them. Please download Netscape Navigator 4.0.</p>
        </body>
    </noframes>
</frameset>
</html>"#;

    let blocks = to_blocks(html, "https://archive.1998.test/");
    let (md, _, _) = render(&blocks, None, 1);

    println!("\n=== Red Team Legacy Frameset Output ===\n{}\n", md);

    // Assert that <noframes> junk text is NOT emitted
    assert!(
        !md.contains("download Netscape Navigator"),
        "Leaked <noframes> fallback text into markdown!"
    );
}

// ─────────────────────────────────────────────────────────────────────────────
// 8. Internet Archive / Wayback Machine Toolbar Pruning
// ─────────────────────────────────────────────────────────────────────────────

#[test]
fn test_red_team_wayback_machine_toolbar_pruned() {
    let html = r#"<!DOCTYPE html>
<html>
<body>
    <!-- BEGIN WAYBACK TOOLBAR INSERT -->
    <div id="wm-ipp-base" lang="en" style="display: block; direction: ltr;">
        <div id="wm-ipp">
            <div id="donations">Support the Internet Archive! Donate $5 today.</div>
            <div class="wb-autocomplete-suggestions">Search historical web snapshots...</div>
            <div>Wayback Machine recorded 15 captures between 2001 and 2026.</div>
        </div>
    </div>
    <!-- END WAYBACK TOOLBAR INSERT -->

    <main>
        <h1>Original 2001 Research Paper</h1>
        <p>This authentic historical research document was retrieved from the Web Archive.</p>
    </main>
</body>
</html>"#;

    let blocks = to_blocks(html, "https://web.archive.org/web/2001/http://paper.test/");
    let (md, _, _) = render(&blocks, None, 1);

    println!("\n=== Red Team Wayback Machine Output ===\n{}\n", md);

    assert!(md.contains("# Original 2001 Research Paper"));
    assert!(md.contains("This authentic historical research document was retrieved"));

    // Ensure Wayback Machine UI chrome is pruned
    assert!(!md.contains("Support the Internet Archive"));
    assert!(!md.contains("Donate $5"));
    assert!(!md.contains("wb-autocomplete-suggestions"));
    assert!(!md.contains("Search historical web snapshots"));
}

// ─────────────────────────────────────────────────────────────────────────────
// 9. Remix / React Router Hydration State
// ─────────────────────────────────────────────────────────────────────────────

#[test]
fn test_red_team_remix_run_hydration_state() {
    let html = r#"<!DOCTYPE html>
<html>
<head>
    <title>Remix Distributed Application</title>
    <script>
    window.__remixContext = {
      "url": "/posts/architecture",
      "state": {
        "loaderData": {
          "routes/posts": {
            "title": "Full-Stack Web Architectures",
            "articleBody": "Remix eliminates waterfalls using nested routing and loader contracts."
          }
        }
      }
    };
    </script>
</head>
<body>
    <div id="root"></div>
</body>
</html>"#;

    let blocks = to_blocks(html, "https://remix.test/posts/architecture");
    let (md, _, _) = render(&blocks, None, 1);

    println!("\n=== Red Team Remix Output ===\n{}\n", md);

    assert!(
        md.contains("Full-Stack Web Architectures"),
        "Failed to extract title from Remix window.__remixContext"
    );
    assert!(
        md.contains("Remix eliminates waterfalls using nested routing"),
        "Failed to extract articleBody from Remix window.__remixContext"
    );
}

// ─────────────────────────────────────────────────────────────────────────────
// 10. Angular Universal SSR Transfer State
// ─────────────────────────────────────────────────────────────────────────────

#[test]
fn test_red_team_angular_universal_state() {
    let html = r#"<!DOCTYPE html>
<html>
<head>
    <title>Angular Universal SSR</title>
    <script id="serverApp-state" type="application/json">
    {
      "article-key": {
        "title": "Angular Signals and Hydration",
        "articleBody": "Modern Angular provides zoneless change detection and partial hydration."
      }
    }
    </script>
</head>
<body>
    <app-root></app-root>
</body>
</html>"#;

    let blocks = to_blocks(html, "https://angular.test/signals");
    let (md, _, _) = render(&blocks, None, 1);

    println!("\n=== Red Team Angular Output ===\n{}\n", md);

    assert!(
        md.contains("Angular Signals and Hydration"),
        "Failed to extract title from Angular Universal transfer state"
    );
    assert!(
        md.contains("Modern Angular provides zoneless change detection"),
        "Failed to extract articleBody from Angular Universal transfer state"
    );
}

// ─────────────────────────────────────────────────────────────────────────────
// 11. Anti-Bot & CAPTCHA Classification (WA-2 & WA-3)
// ─────────────────────────────────────────────────────────────────────────────

#[test]
fn test_red_team_anti_bot_and_captcha_classification() {
    // A. Cloudflare Turnstile Interstitial
    let turnstile_html = r#"<!DOCTYPE html>
<html>
<head><title>Just a moment...</title></head>
<body>
    <div id="challenge-running">
        <div class="cf-turnstile" data-sitekey="0x4AAAAAAAJJJJJJJ"></div>
        <script src="https://challenges.cloudflare.com/turnstile/v0/api.js"></script>
    </div>
</body>
</html>"#;
    assert_eq!(
        detect_challenge(200, turnstile_html, &[]),
        Some(ChallengeType::CloudflareTurnstile)
    );
    match classify_response(200, turnstile_html, &[], 5) {
        BlockClassification::Blocked {
            challenge, status, ..
        } => {
            assert_eq!(challenge, ChallengeType::CloudflareTurnstile);
            assert_eq!(status, 200);
        }
        other => panic!("Expected Blocked, got {:?}", other),
    }

    // B. Google reCAPTCHA v2 Interstitial (403 Forbidden)
    let recaptcha_html =
        r#"<html><body><div class="g-recaptcha" data-sitekey="6Lxxxxxxxx"></div></body></html>"#;
    assert_eq!(
        detect_challenge(403, recaptcha_html, &[]),
        Some(ChallengeType::RecaptchaV2)
    );

    // C. hCaptcha Interstitial
    let hcaptcha_html = r#"<html><body><div class="h-captcha" data-sitekey="10000000-ffff-ffff-ffff-000000000001"></div></body></html>"#;
    assert_eq!(
        detect_challenge(200, hcaptcha_html, &[]),
        Some(ChallengeType::HCaptcha)
    );

    // D. AWS WAF Interstitial
    let aws_waf_html = r#"<html><head><script src="https://waf.aws/challenge.js"></script></head><body>AWS WAF Challenge</body></html>"#;
    assert_eq!(
        detect_challenge(403, aws_waf_html, &[]),
        Some(ChallengeType::AwsWaf)
    );

    // E. DataDome Interstitial
    let datadome_html = r#"<html><script src="https://geo.captcha-delivery.com/captcha/?initialCid=AHrlqAAAA..."></script></html>"#;
    assert_eq!(
        detect_challenge(403, datadome_html, &[]),
        Some(ChallengeType::DataDome)
    );

    // F. Rate Limit (HTTP 429)
    assert_eq!(
        detect_challenge(429, "429 Too Many Requests", &[]),
        Some(ChallengeType::RateLimit)
    );

    // G. Firecrawl Glossary Article Parity Check:
    // A clean article *discussing* CAPTCHAs must be classified as CLEAN!
    let glossary_article_html = r#"<!DOCTYPE html>
<html>
<head><title>What is automatic CAPTCHA solving in web scraping?</title></head>
<body>
    <h1>What is automatic CAPTCHA solving in web scraping?</h1>
    <p>Automatic CAPTCHA solving refers to programmatically resolving CAPTCHA challenges that websites present to distinguish humans from automated scripts.</p>
    <p>Checkbox CAPTCHAs like reCAPTCHA v2 analyze user behavior and browser fingerprints before presenting challenges. Cloudflare Turnstile provides alternative token validation.</p>
    <p>The more effective strategy involves preventing CAPTCHAs from appearing rather than solving them through residential proxies and realistic request headers.</p>
</body>
</html>"#;
    let word_count = 145;
    let class = classify_response(200, glossary_article_html, &[], word_count);
    assert_eq!(
        class,
        BlockClassification::Clean,
        "False positive: article about CAPTCHA should not be classified as Blocked!"
    );
}

// ─────────────────────────────────────────────────────────────────────────────
// 12. Hardened Stealth Prototype Cloaking & Client Hints (Obscura / Camoufox Parity)
// ─────────────────────────────────────────────────────────────────────────────

#[test]
fn test_red_team_hardened_stealth_prototype_cloaking_and_entropy() {
    use webfold::stealth::StealthConfig;

    let mut cfg = StealthConfig::new();
    cfg.enable_all();
    let script = cfg.injection_script();

    // 1. Prototype Reflection Defense: Function.prototype.toString must be hooked with _markNative
    assert!(
        script.contains("_markNative"),
        "Missing native function cloaking hook!"
    );
    assert!(
        script.contains("Function.prototype.toString"),
        "Missing Function.prototype.toString hook!"
    );

    // 2. WebDriver Detection Probe Defense
    assert!(
        script.contains("function webdriver()"),
        "Missing named webdriver getter for native reflection!"
    );

    // 3. Client Hints & userAgentData Consistency
    assert!(
        script.contains("userAgentData"),
        "Missing navigator.userAgentData client hints!"
    );
    assert!(
        script.contains("getHighEntropyValues"),
        "Missing getHighEntropyValues implementation!"
    );

    // 4. Chrome Runtime & Timing Fingerprint Invariants
    assert!(
        script.contains("loadTimes"),
        "Missing window.chrome.loadTimes!"
    );
    assert!(script.contains("csi"), "Missing window.chrome.csi!");
}

// ─────────────────────────────────────────────────────────────────────────────
// 13. Graceful Diagnostic Formatting & Actionable UX (AI & Human Consumers)
// ─────────────────────────────────────────────────────────────────────────────

#[test]
fn test_red_team_graceful_diagnostic_formatting_and_ux() {
    let url = "https://protected-portal.test/api/data";

    // 1. Blocked Turnstile Challenge Diagnostic
    let blocked = BlockClassification::Blocked {
        challenge: ChallengeType::CloudflareTurnstile,
        status: 403,
        detail: "Interactive Turnstile verification required".into(),
    };
    let diag = blocked.format_diagnostic(url);
    println!("\n=== Graceful Blocked Diagnostic ===\n{}\n", diag);

    assert!(diag.contains("[webfold: blocked]"));
    assert!(diag.contains("cloudflare_turnstile"));
    assert!(diag.contains("HTTP 403"));
    assert!(diag.contains("Resolution:"));
    assert!(diag.contains("stealth headless browser"));

    // 2. Empty Content Diagnostic
    let empty = BlockClassification::Empty;
    let empty_diag = empty.format_diagnostic(url);
    println!("=== Graceful Empty Diagnostic ===\n{}\n", empty_diag);

    assert!(empty_diag.contains("[webfold: empty_content]"));
    assert!(empty_diag.contains("Reason:"));
    assert!(empty_diag.contains("Resolution:"));

    // 3. Clean Diagnostic
    let clean = BlockClassification::Clean;
    let clean_diag = clean.format_diagnostic(url);
    assert!(clean_diag.contains("[webfold: clean]"));
}

#[test]
fn test_red_team_define_and_read_webdriver_in_engine() {
    let mut engine = webfold::engine::Engine::new();
    let id = engine.new_page("https://example.com");
    let r1 = engine.evaluate(
        id,
        "Object.defineProperty(navigator,'webdriver',{get:function(){return undefined;}});",
    );
    assert!(r1.is_ok(), "Object.defineProperty failed: {:?}", r1);
    let r2 = engine.evaluate(
        id,
        "document.title = 'OK_READ_WEBDRIVER:' + navigator.webdriver;",
    );
    assert!(r2.is_ok(), "Setting document.title failed: {:?}", r2);
    let title = engine.evaluate(id, "document.title").unwrap();
    println!("Title after read: {:?}", title);
    assert_eq!(
        title,
        webfold::substrate::Value::Str("OK_READ_WEBDRIVER:undefined".into())
    );
}
