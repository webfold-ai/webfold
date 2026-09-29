//! Red Team Stress & Resilience Test Suite
//!
//! Exposes and stress-tests real-world pathological patterns from modern web frameworks:
//! 1. Next.js 14/15 App Router (React Server Component streaming chunks: `self.__next_f.push`)
//! 2. Nuxt 3 indexed hydration state (`<script id="__NUXT_DATA__">`)
//! 3. SvelteKit fetched & serialized data (`data-sveltekit-fetched` / `data-sveltekit-hydrate`)
//! 4. Anti-Scraper Honeypots & Hidden Elements (`display:none`, `visibility:hidden`, `aria-hidden="true"`, `hidden`)
//! 5. Adversarial script bombs with fake HTML strings in JS literals
//! 6. Pathological Unicode & Entity Obfuscation (zero-width spaces, RTL overrides, double-escaped entities)

use webfold::{render, to_blocks};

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
