use webfold::html_extract::{
    render, to_blocks, to_blocks_with_options, AriaHiddenPolicy, ExtractionOptions,
};

const BASE: &str = "https://example.test/";
fn include_aria_hidden_options() -> ExtractionOptions {
    ExtractionOptions {
        aria_hidden: AriaHiddenPolicy::IncludeSubtree,
        ..ExtractionOptions::default()
    }
}

fn markdown(html: &str) -> String {
    render(&to_blocks(html, BASE), None, 1).0
}

fn markdown_with_options(html: &str, options: &ExtractionOptions) -> String {
    render(&to_blocks_with_options(html, BASE, options), None, 1).0
}

#[test]
fn default_option_preserves_aria_hidden_subtree_exclusion() {
    let html = "<main aria-hidden='TRUE'><h1>Hidden title</h1><p>Hidden prose.</p></main>";

    assert!(markdown(html).is_empty());
    assert!(markdown_with_options(html, &ExtractionOptions::default()).is_empty());
}

#[test]
fn include_policy_extracts_text_and_code_under_aria_hidden_ancestor() {
    let html = r#"<main aria-hidden="true"><h1>Article heading</h1><p>Article prose.</p><pre><code>let answer = 42;</code></pre></main>"#;

    let output = markdown_with_options(html, &include_aria_hidden_options());

    assert!(output.contains("# Article heading"), "{output}");
    assert!(output.contains("Article prose."), "{output}");
    assert!(output.contains("let answer = 42;"), "{output}");
    assert!(markdown(html).is_empty());
}

#[test]
fn include_policy_does_not_disable_other_hidden_or_chrome_guards() {
    let html = r#"
        <main aria-hidden="true">
            <p>ARIA policy content.</p>
            <div hidden>HIDDEN ATTRIBUTE SECRET</div>
            <div style="display:none">DISPLAY SECRET</div>
            <div style="visibility:hidden">VISIBILITY SECRET</div>
            <input type="hidden" value="INPUT SECRET">
            <nav>NAV SECRET</nav>
            <form><p>FORM SECRET</p></form>
            <script> SCRIPT SECRET </script>
            <style>.private { color: red }</style>
        </main>
        <p aria-hidden="false">Explicitly exposed prose.</p>
    "#;

    let output = markdown_with_options(html, &include_aria_hidden_options());

    assert!(output.contains("ARIA policy content."), "{output}");
    assert!(output.contains("Explicitly exposed prose."), "{output}");
    for secret in [
        "HIDDEN ATTRIBUTE SECRET",
        "DISPLAY SECRET",
        "VISIBILITY SECRET",
        "INPUT SECRET",
        "NAV SECRET",
        "FORM SECRET",
        "SCRIPT SECRET",
        ".private",
    ] {
        assert!(!output.contains(secret), "leaked {secret:?}: {output}");
    }
}

#[test]
fn include_policy_keeps_hydration_excluded_under_aria_hidden_ancestry() {
    let html = r#"<main aria-hidden="true"><script id="__NEXT_DATA__" type="application/json">{"props":{"pageProps":{"title":"PRIVATE HYDRATION TITLE","content":"PRIVATE HYDRATION BODY"}}}</script></main>"#;

    assert!(markdown_with_options(html, &include_aria_hidden_options()).is_empty());
}

#[test]
fn include_policy_keeps_aria_hidden_hydration_script_guard_strict() {
    let html = r#"<main><script id="__NEXT_DATA__" type="application/json" aria-hidden="true">{"props":{"pageProps":{"title":"PRIVATE SCRIPT TITLE","content":"PRIVATE SCRIPT BODY"}}}</script></main>"#;

    assert!(markdown_with_options(html, &include_aria_hidden_options()).is_empty());
}

#[test]
fn full_late_terraform_capture_is_default_excluded_and_opt_in_recovered() {
    let html =
        include_str!("../tests/fixtures/review/repairs/empty-fresh1/root/late/0295/after.html");

    assert!(markdown(html).is_empty());

    let output = markdown_with_options(html, &include_aria_hidden_options());
    assert!(
        output.contains("# ecloud_floatingip Data Source"),
        "{output}"
    );
    assert!(
        output.contains("This resource represents an eCloud Floating IP."),
        "{output}"
    );
    assert!(output.contains("availability zone"), "{output}");
    assert!(output.contains("data \"ecloud_floatingip\""), "{output}");
}
