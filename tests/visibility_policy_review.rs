//! E2 visibility: the content policy excludes stylesheet-hidden component states and
//! overlay chrome, keeps a block whose page state class exposes it, suppresses inline
//! `display:none`/`visibility:hidden`, retains the byline class, and reconciles the
//! recorded case 865 overlay evidence with the converter output.
//!
//! Cases: 39 (`repairs/empty-fresh1/root/frames/0039/`, the stylesheet-hidden
//! `No Preview` block) and 865 (`repairs/empty-fresh1/root/late/0865/`, the currency
//! overlay over the aria-hidden catalogue cards).
//!
//! The negative control for this target is the bounded state-toggle suppression in
//! `src/css.rs::state_toggle_hidden`: disabling it leaks `No Preview` back into the
//! case 39 conversion and reddens
//! `visibility_case_39_stylesheet_hidden_message_is_excluded` at its own diagnostic.

use webfold::html_extract::{
    render, to_blocks, to_blocks_with_options, AriaHiddenPolicy, ExtractionOptions,
    FormContentPolicy,
};

const ROOT: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/review");

fn recorded(path: &str) -> String {
    std::fs::read_to_string(format!("{ROOT}/{path}")).expect("recorded evidence is readable")
}

fn markdown(html: &str) -> String {
    render(&to_blocks(html, "https://example.test/"), None, 1).0
}

fn markdown_with(
    html: &str,
    aria_hidden: AriaHiddenPolicy,
    form_content: FormContentPolicy,
) -> String {
    let options = ExtractionOptions {
        aria_hidden,
        form_content,
    };
    render(
        &to_blocks_with_options(html, "https://example.test/", &options),
        None,
        1,
    )
    .0
}

/// The case 39 frame capture carries its own stylesheet rule; the conversion must
/// exclude the block the rule hides while retaining every contract literal.
#[test]
fn visibility_case_39_stylesheet_hidden_message_is_excluded() {
    let html = recorded("repairs/empty-fresh1/root/frames/0039/after.html");

    // Bind the exclusion to the fixture's own rule and hidden node, so the test
    // fails if the evidence no longer carries the CSS it claims.
    assert!(
        html.contains(":not(.sb-show-nopreview) > .sb-nopreview"),
        "case 39 evidence no longer carries the stylesheet rule this policy mirrors"
    );
    assert!(
        html.contains(">No Preview<"),
        "case 39 evidence no longer carries the hidden block"
    );
    assert!(
        html.contains("sb-show-main"),
        "case 39 evidence no longer carries the body state class"
    );

    let output = markdown(&html);
    for hidden in [
        "No Preview",
        "Sorry, but you either have no stories or none are selected somehow.",
        "Please check the Storybook config.",
    ] {
        assert!(
            !output.contains(hidden),
            "stylesheet-hidden case 39 content leaked: {hidden:?}\n{output}"
        );
    }
    for required in [
        "Timepicker component that allows you to select time.",
        "timeChange",
        "Timepicker.scss",
        "Import the SCSS",
        "@use",
    ] {
        assert!(
            output.contains(required),
            "case 39 conversion lost required {required:?}:\n{output}"
        );
    }
}

/// The state-toggle rule is a child pattern, not an unconditional block. Setting the
/// paired `sb-show-*` class on the parent must expose the block again; clearing it must
/// hide it. This is the non-vacuity witness for the suppression.
#[test]
fn visibility_state_toggle_retains_a_block_whose_show_state_is_set() {
    let shown = markdown(
        "<body class='sb-show-main sb-show-nopreview'><div class='sb-nopreview'><h2>Exposed status</h2></div></body>",
    );
    assert!(shown.contains("Exposed status"), "{shown}");

    let hidden = markdown(
        "<body class='sb-show-main'><div class='sb-nopreview'><h2>Suppressed status</h2></div><p>Body tail</p></body>",
    );
    assert!(!hidden.contains("Suppressed status"), "{hidden}");
    assert!(hidden.contains("Body tail"), "{hidden}");
}

/// Case 865 reconciliation: the recorded capture is blocked by the currency overlay,
/// the recorded visible text carries both the consent overlay and the catalogue facts,
/// the default conversion omits the aria-hidden catalogue cards, and the recovery
/// policies recover the three product/price pairs while the overlay chrome stays out.
#[test]
fn visibility_case_865_overlay_evidence_is_reconciled() {
    let html = recorded("repairs/empty-fresh1/root/late/0865/rendered.html");
    let visible = recorded("repairs/empty-fresh1/root/late/0865/after-visible.txt");

    // The evidence: the overlay chrome and the catalogue facts are both recorded, and
    // the currency overlay's class vocabulary is in the DOM that was converted.
    for overlay in [
        "COOKIES NOTICE",
        "Select your preferred currency",
        "ACCEPT ALL",
    ] {
        assert!(
            visible.contains(overlay),
            "recorded case 865 visible text lost the overlay evidence {overlay:?}"
        );
    }
    assert!(html.contains("currency-modal"));
    assert!(html.contains("cookieconsent-overlay-banner-bottom"));
    for fact in [
        "KOLDER KADDY 4CP NEOPRENE",
        "$2.15",
        "MAGNETIC KOLDER KADDY",
        "$6.33",
        "LIAM NEOPRENE CAN INSULATOR",
        "$2.82",
    ] {
        assert!(
            visible.contains(fact),
            "recorded case 865 visible text lost the catalogue fact {fact:?}"
        );
    }

    // The default read omits the aria-hidden catalogue cards; the recorded conflict.
    let default = markdown(&html);
    assert!(
        !default.contains("KOLDER KADDY 4CP NEOPRENE"),
        "the recorded aria-hidden exclusion no longer reproduces:\n{default}"
    );

    // The reconciliation: the recovery policies recover the catalogue facts and the
    // overlay chrome is not presented as requested content.
    let recovered = markdown_with(
        &html,
        AriaHiddenPolicy::IncludeSubtree,
        FormContentPolicy::IncludeNonControlText,
    );
    for fact in [
        "KOLDER KADDY 4CP NEOPRENE",
        "$2.15",
        "MAGNETIC KOLDER KADDY",
        "$6.33",
        "LIAM NEOPRENE CAN INSULATOR",
        "$2.82",
        "372 Products",
    ] {
        assert!(
            recovered.contains(fact),
            "case 865 recovery lost {fact:?}:\n{recovered}"
        );
    }
    assert!(
        !recovered.contains("Select your preferred currency"),
        "the currency overlay leaked into the recovered catalogue output:\n{recovered}"
    );
}

/// Consent and currency overlay chrome is excluded by class vocabulary, outside the
/// header drop the case 865 capture also happens to apply.
#[test]
fn visibility_consent_and_currency_overlay_chrome_is_excluded() {
    let output = markdown(
        "<main><h1>Neoprene catalogue</h1>\
         <div class='cookieconsent-overlay-dark'></div>\
         <div class='cookieconsent-overlay-banner-bottom'><h2>Cookies Notice</h2><p>Consent sentinel.</p></div>\
         <div class='modal-backdrop fade in'></div>\
         <div class='currency-modal fade in'><p>Currency sentinel.</p></div>\
         <p>Visible tail.</p></main>",
    );
    assert!(output.contains("Neoprene catalogue"), "{output}");
    assert!(output.contains("Visible tail."), "{output}");
    for leaked in ["Consent sentinel.", "Currency sentinel."] {
        assert!(
            !output.contains(leaked),
            "overlay chrome leaked: {leaked:?}\n{output}"
        );
    }
}

/// The inline-CSS suppression the policy already applies stays active alongside the
/// state-toggle rule.
#[test]
fn visibility_inline_css_suppression_remains_active() {
    let output = markdown(
        "<main><p>Visible inline prose.</p>\
         <div style='display:none'><p>DISPLAY SUPPRESSED SENTINEL</p></div>\
         <p style='visibility:hidden'>VISIBILITY SUPPRESSED SENTINEL</p></main>",
    );
    assert!(output.contains("Visible inline prose."), "{output}");
    assert!(!output.contains("DISPLAY SUPPRESSED SENTINEL"), "{output}");
    assert!(
        !output.contains("VISIBILITY SUPPRESSED SENTINEL"),
        "{output}"
    );
}

/// The byline policy, at `RETAINED_CLASS_TOKENS` in `src/html_extract/content.rs`: an
/// author/byline line is requested content, so the class exclusion set does not take it.
/// The reference extraction (`html-extractor`, revision `0a2b7432…`) removes `p.byline`
/// as chrome in the ten `articles/*_001.html` fixtures of the 54-fixture corpus, and that
/// removal is the only failing checkpoint in nine of the ten; webfold keeps the line and
/// passes 785/785 on the same 54. The divergence is stated here rather than left to the
/// comparator's score.
///
/// The first assertion is the retention; the second pins the veto's scope, so a retained
/// token cannot be used to smuggle a real excluded token through the same element.
#[test]
fn visibility_byline_class_is_retained() {
    let article = "<article><h1>Headline</h1>\
         <p class='byline'>By A. Reporter and B. Editor</p>\
         <p>Body prose.</p>\
         <div class='cookieconsent-overlay-banner-bottom'><p>Consent sentinel.</p></div></article>";
    assert_eq!(
        markdown(article),
        "# Headline\n\nBy A. Reporter and B. Editor\n\nBody prose.",
        "the retained byline policy no longer retains `p.byline`"
    );

    let mixed = markdown(
        "<main><p>Visible tail.</p>\
         <div class='byline cookie-consent'><p>MIXED CLASS SENTINEL</p></div></main>",
    );
    assert!(mixed.contains("Visible tail."), "{mixed}");
    assert!(
        !mixed.contains("MIXED CLASS SENTINEL"),
        "a retained token vetoed a real excluded token on the same element:\n{mixed}"
    );
}
