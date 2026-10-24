use webfold::html_extract::{
    render, to_blocks, to_blocks_with_options, AriaHiddenPolicy, ExtractionOptions,
    FormContentPolicy,
};

const BASE: &str = "https://example.test/";

fn options(form_content: FormContentPolicy, aria_hidden: AriaHiddenPolicy) -> ExtractionOptions {
    ExtractionOptions {
        aria_hidden,
        form_content,
    }
}

fn markdown(html: &str) -> String {
    render(&to_blocks(html, BASE), None, 1).0
}

fn markdown_with(html: &str, options: &ExtractionOptions) -> String {
    render(&to_blocks_with_options(html, BASE, options), None, 1).0
}

#[test]
fn default_excludes_ordinary_form_text_and_matches_explicit_default() {
    let html = "<main><p>Outside before.</p><form><h1>PRIVATE FORM TITLE</h1><p>PRIVATE FORM BODY</p></form><p>Outside after.</p></main>";

    let via_default = markdown(html);
    let via_options = markdown_with(html, &ExtractionOptions::default());

    assert_eq!(via_default, via_options);
    assert!(via_default.contains("Outside before."));
    assert!(via_default.contains("Outside after."));
    assert!(!via_default.contains("PRIVATE FORM"));
}

#[test]
fn include_non_control_text_extracts_prose_but_not_controls_or_attributes() {
    let html = r#"
        <main><form>
            <h1>Form product title</h1>
            <p>Public price $19.99.</p>
            <label>Store pickup<input type="radio" value="PRIVATE_RADIO_VALUE"></label>
            <input type="text" value="PRIVATE_INPUT_VALUE" placeholder="PRIVATE_PLACEHOLDER">
            <textarea>PRIVATE_TEXTAREA_CONTENT</textarea>
            <select><option>PRIVATE_OPTION_CONTENT</option></select>
            <a href="/continue"><button>PRIVATE_BUTTON_LABEL</button></a>
        </form></main>
    "#;
    let include = options(
        FormContentPolicy::IncludeNonControlText,
        AriaHiddenPolicy::ExcludeSubtree,
    );

    let output = markdown_with(html, &include);

    for expected in ["Form product title", "Public price $19.99.", "Store pickup"] {
        assert!(output.contains(expected), "missing {expected:?}: {output}");
    }
    for forbidden in [
        "PRIVATE_RADIO_VALUE",
        "PRIVATE_INPUT_VALUE",
        "PRIVATE_PLACEHOLDER",
        "PRIVATE_TEXTAREA_CONTENT",
        "PRIVATE_OPTION_CONTENT",
        "PRIVATE_BUTTON_LABEL",
    ] {
        assert!(
            !output.contains(forbidden),
            "leaked {forbidden:?}: {output}"
        );
    }
}

#[test]
fn form_and_aria_options_are_independent() {
    let html = r#"<main><form><p>ORDINARY FORM TEXT</p><div aria-hidden="true"><p>ARIA HIDDEN FORM TEXT</p></div></form></main>"#;
    let form_only = options(
        FormContentPolicy::IncludeNonControlText,
        AriaHiddenPolicy::ExcludeSubtree,
    );
    let aria_only = options(
        FormContentPolicy::ExcludeOrdinaryFormText,
        AriaHiddenPolicy::IncludeSubtree,
    );
    let both = options(
        FormContentPolicy::IncludeNonControlText,
        AriaHiddenPolicy::IncludeSubtree,
    );

    let form_only_output = markdown_with(html, &form_only);
    let aria_only_output = markdown_with(html, &aria_only);
    let both_output = markdown_with(html, &both);

    assert!(form_only_output.contains("ORDINARY FORM TEXT"));
    assert!(!form_only_output.contains("ARIA HIDDEN FORM TEXT"));
    assert!(aria_only_output.is_empty());
    assert!(both_output.contains("ORDINARY FORM TEXT"));
    assert!(both_output.contains("ARIA HIDDEN FORM TEXT"));
}

#[test]
fn hidden_css_and_hard_chrome_guards_win_inside_included_forms() {
    let html = r#"
        <main><form>
            <p>Included form prose.</p>
            <div hidden>HIDDEN ATTRIBUTE SECRET</div>
            <div style="display:none">DISPLAY SECRET</div>
            <div style="visibility:hidden">VISIBILITY SECRET</div>
            <nav>NAV SECRET</nav>
            <script> SCRIPT SECRET </script>
            <style>.private { color: red }</style>
        </form></main>
    "#;
    let include = options(
        FormContentPolicy::IncludeNonControlText,
        AriaHiddenPolicy::ExcludeSubtree,
    );

    let output = markdown_with(html, &include);

    assert!(output.contains("Included form prose."), "{output}");
    for forbidden in [
        "HIDDEN ATTRIBUTE SECRET",
        "DISPLAY SECRET",
        "VISIBILITY SECRET",
        "NAV SECRET",
        "SCRIPT SECRET",
        ".private",
    ] {
        assert!(
            !output.contains(forbidden),
            "leaked {forbidden:?}: {output}"
        );
    }
}

#[test]
fn unmatched_closes_do_not_release_form_or_hydration_containment() {
    let html = r#"<main><form><p>PRIVATE FORM TEXT</p></div><script id="__NEXT_DATA__" type="application/json">{"props":{"pageProps":{"title":"PRIVATE HYDRATION TITLE","content":"PRIVATE HYDRATION BODY"}}}</script><p>PRIVATE TAIL</p></form><p>Outside text.</p></main>"#;
    let exclude = options(
        FormContentPolicy::ExcludeOrdinaryFormText,
        AriaHiddenPolicy::ExcludeSubtree,
    );
    let include = options(
        FormContentPolicy::IncludeNonControlText,
        AriaHiddenPolicy::IncludeSubtree,
    );

    let excluded = markdown_with(html, &exclude);
    assert!(excluded.contains("Outside text."), "{excluded}");
    assert!(!excluded.contains("PRIVATE FORM TEXT"), "{excluded}");
    assert!(!excluded.contains("PRIVATE TAIL"), "{excluded}");

    let included = markdown_with(html, &include);
    assert!(included.contains("Outside text."), "{included}");
    assert!(included.contains("PRIVATE FORM TEXT"), "{included}");
    assert!(included.contains("PRIVATE TAIL"), "{included}");
    for forbidden in ["PRIVATE HYDRATION TITLE", "PRIVATE HYDRATION BODY"] {
        assert!(
            !included.contains(forbidden),
            "leaked {forbidden:?}: {included}"
        );
    }
}

#[test]
fn legacy_aspnet_form_content_remains_included_by_default() {
    let html = r#"<main><form id="Form" method="post" enctype="multipart/form-data"><h1>Legacy ASP.NET heading</h1><p>Legacy ASP.NET body.</p></form></main>"#;

    let output = markdown(html);

    assert!(output.contains("Legacy ASP.NET heading"), "{output}");
    assert!(output.contains("Legacy ASP.NET body."), "{output}");
}

#[test]
fn full_late_product_capture_is_default_excluded_and_opt_in_recovers_form_text() {
    let html =
        include_str!("../tests/fixtures/review/repairs/empty-fresh1/root/late/0651/after.html");
    let default_output = markdown(html);
    let include = options(
        FormContentPolicy::IncludeNonControlText,
        AriaHiddenPolicy::ExcludeSubtree,
    );

    assert!(!default_output.contains("# Pappadopoulos Chocolate"));
    assert!(!default_output.contains("Store pickup"));

    let output = markdown_with(html, &include);
    for expected in ["Pappadopoulos Chocolate", "3.99", "Store pickup"] {
        assert!(output.contains(expected), "missing {expected:?}: {output}");
    }
}
