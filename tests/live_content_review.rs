use webfold::{render, to_blocks};

fn markdown(html: &str) -> String {
    render(&to_blocks(html, "https://example.test/docs/page"), None, 1).0
}

#[test]
fn static_root_cookie_state_preserves_services() {
    let md = markdown(include_str!(
        "../tests/fixtures/review/live-pages/static/page-158/input.html"
    ));
    for term in [
        "# [Leistungen]",
        "Beratung und Entwicklung",
        "Komponenten-Fertigung",
        "Systembau",
    ] {
        assert!(md.contains(term), "missing {term}");
    }
}

#[test]
fn rendered_root_cookie_state_preserves_services() {
    let md = markdown(include_str!(
        "../tests/fixtures/review/live-pages/visual-harsh/0158/rendered.html"
    ));
    assert!(md.contains("# [Leistungen]"));
    assert!(md.contains("Systembau"));
}

#[test]
fn static_main_inside_aside_preserves_services() {
    let md = markdown(include_str!(
        "../tests/fixtures/review/live-pages/static/page-511/input.html"
    ));
    for term in [
        "AI Solutions: Transforming Business",
        "Comprehensive AI Strategy",
        "AI Innovation Workflow",
    ] {
        assert!(md.contains(term), "missing {term}");
    }
}

#[test]
fn rendered_main_inside_aside_preserves_services() {
    let md = markdown(include_str!(
        "../tests/fixtures/review/live-pages/visual-harsh/0511/rendered.html"
    ));
    assert!(md.contains("Comprehensive AI Strategy"));
    assert!(md.contains("AI Innovation Workflow"));
}

#[test]
fn omitted_head_close_preserves_profile_content() {
    let md = markdown(include_str!(
        "../tests/fixtures/review/live-pages/static/page-208/input.html"
    ));
    assert!(md.contains("Senior Scientist Solar Technology Applications"));
}

#[test]
fn enclosing_container_close_releases_unclosed_header() {
    let md = markdown(include_str!(
        "../tests/fixtures/review/live-pages/static/page-258/input.html"
    ));
    assert!(md.contains("# Resources"));
    assert!(md.contains("Does Your Project Need Design Thinking? A Simple Test."));
}

#[test]
fn static_hidden_cards_remain_excluded_and_zero_font_descendants_survive() {
    let md = markdown(include_str!(
        "../tests/fixtures/review/live-pages/static/page-401/input.html"
    ));
    assert!(!md
        .contains("Data consistency for grocers: why it matters, and how to actually achieve it"));
    let visible = markdown(
        "<div style='font-size:0'><h2 style='font-size:20px'>Visible card title</h2></div>",
    );
    assert_eq!(visible, "## Visible card title");
}

#[test]
fn static_oauth_code_retains_identifiers_order_and_indentation() {
    let md = markdown(include_str!(
        "../tests/fixtures/review/live-pages/static/page-28/input.html"
    ));
    assert!(md.contains("supabase.auth.signInWithOAuth({\n  provider: 'google',\n})"));
    assert!(md.contains("await supabase.auth.signInWithOAuth({\n  provider,\n  options: {\n    redirectTo: `http://example.com/auth/callback`,\n  },\n})"));
}

#[test]
fn rendered_oauth_code_retains_identifiers_order_and_indentation() {
    let md = markdown(include_str!(
        "../tests/fixtures/review/live-pages/visual-v4/0028/rendered.html"
    ));
    assert!(md.contains("supabase.auth.signInWithOAuth({\n  provider: 'google',\n})"));
}

#[test]
fn article_header_and_figure_caption_are_content() {
    let md = markdown("<header><nav>Site chrome</nav></header><article><header><h1>Article title</h1></header><figure><img src='/chart.png' alt='Chart'><figcaption>Measured result caption</figcaption></figure></article>");
    assert!(md.contains("# Article title"));
    assert!(md.contains("Measured result caption"));
    assert!(!md.contains("Site chrome"));
}

#[test]
fn exclusions_survive_content_recovery() {
    let md = markdown("<aside>Sidebar<main><h1>Useful</h1><nav><div></header>Nav secret</div></nav><div hidden><main>Hidden secret</main></div><script>Script secret</script><style>Style secret</style></main>Sidebar tail</aside><div class='cookie-consent-banner'>Cookie secret</div><div class='advertisement'>Advert secret</div><p>Visible tail</p>");
    assert!(md.contains("# Useful") && md.contains("Visible tail"));
    for term in [
        "Sidebar",
        "Nav secret",
        "Hidden secret",
        "Script secret",
        "Style secret",
        "Cookie secret",
        "Advert secret",
    ] {
        assert!(!md.contains(term), "leaked {term}");
    }
}

#[test]
fn plain_verbatim_code_preserves_source_whitespace() {
    assert_eq!(
        markdown("<pre><code>\n  one\n    two\n\n</code></pre>"),
        "```\n\n  one\n    two\n\n```"
    );
    assert_eq!(
        markdown("<pre><code><button>name</button>(<span>value</span>)</code></pre>"),
        "```\nname(value)\n```"
    );
}

#[test]
fn hidden_style_uses_declarations_and_their_precedence() {
    let md = markdown("<p style=\"--note:'x;display:none;';display:none;display:block\">Visible declaration</p><p style='display:none!important;display:block'>Hidden important</p><p style='/* display:none; */ color:red'>Visible comment</p><p style='visibility:hidden'>Hidden visibility</p>");
    assert!(md.contains("Visible declaration") && md.contains("Visible comment"));
    assert!(!md.contains("Hidden important") && !md.contains("Hidden visibility"));
}

#[test]
fn excluded_regions_do_not_reenter_through_hydration() {
    let md = markdown("<nav><script type='application/ld+json'>{\"headline\":\"Nav hydration secret\"}</script></nav><div hidden><script id='__NEXT_DATA__'>{\"props\":{\"pageProps\":{\"title\":\"Hidden hydration secret\"}}}</script></div><p>Visible body</p>");
    assert_eq!(md, "Visible body");
}

#[test]
fn advert_banner_tokens_exclude_chrome_without_hiding_state_classes() {
    assert_eq!(
        markdown("<html class='advert-banner-state'><main><div class='advert-banner'>Sponsored content goes here</div><div class='ADVERT-BANNER'>Another banner</div><p>Useful article</p></main></html>"),
        "Useful article"
    );
}
