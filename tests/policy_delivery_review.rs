//! E1 policy delivery: the coordinator routes one request's explicit extraction
//! policies to the conversion that applies them, and the CLI adapter either carries
//! them on the rendered route or refuses them by name on the tiered route.
//!
//! Cases 295 (visible article under `aria-hidden="true"`) and 651 (public product
//! text inside ordinary form markup) are the named captures. Both must convert
//! under the requested policy; the defaults and the other extraction guards stay
//! active; a dropped option changes the recorded name and the converted output.

use webfold::acquisition::coordinator::{select_policy, PolicyOutcome, PolicyRefusal, PolicyRoute};
use webfold::html_extract::{
    render, to_blocks_with_options, AriaHiddenPolicy, ExtractionOptions, FormContentPolicy,
};

const CASE_295_URL: &str = "https://registry.terraform.io/providers/ukfast/ecloud/latest/docs/data-sources/ecloud_floatingip";
const CASE_295_CAPTURE: &str =
    include_str!("../tests/fixtures/review/repairs/empty-fresh1/root/late/0295/after.html");
const CASE_651_URL: &str = "https://arlingtonbakery.square.site/product/biscotello-chocolate/32";
const CASE_651_CAPTURE: &str =
    include_str!("../tests/fixtures/review/repairs/empty-fresh1/root/late/0651/after.html");

fn options(aria_hidden: AriaHiddenPolicy, form_content: FormContentPolicy) -> ExtractionOptions {
    ExtractionOptions {
        aria_hidden,
        form_content,
    }
}

fn markdown(html: &str, base: &str, options: &ExtractionOptions) -> String {
    render(&to_blocks_with_options(html, base, options), None, 1).0
}

fn carried(outcome: PolicyOutcome) -> ExtractionOptions {
    outcome
        .carried_options()
        .unwrap_or_else(|| panic!("policy request was refused: {}", outcome.name()))
}

#[test]
fn policy_default_requests_are_carried_unchanged_on_both_routes() {
    let default = ExtractionOptions::default();
    for route in [PolicyRoute::Tiered, PolicyRoute::Rendered] {
        let outcome = select_policy(route, &default);
        assert_eq!(outcome.refusal(), None, "{}", outcome.name());
        assert_eq!(
            outcome.carried_options(),
            Some(default),
            "{}",
            outcome.name()
        );
    }
    assert_eq!(
        select_policy(PolicyRoute::Tiered, &default).name(),
        "policy_carried_tiered_aria_hidden_default_form_content_default"
    );
    assert_eq!(
        select_policy(PolicyRoute::Rendered, &default).name(),
        "policy_carried_rendered_aria_hidden_default_form_content_default"
    );
}

#[test]
fn policy_rendered_route_carries_case_295_explicit_aria_policy() {
    let request = options(
        AriaHiddenPolicy::IncludeSubtree,
        FormContentPolicy::ExcludeOrdinaryFormText,
    );
    let outcome = select_policy(PolicyRoute::Rendered, &request);

    assert_eq!(
        outcome.name(),
        "policy_carried_rendered_aria_hidden_include_subtree_form_content_default",
        "case 295 must be carried with exactly the requested ARIA axis"
    );
    assert_eq!(outcome.carried_options(), Some(request));

    let converted = markdown(CASE_295_CAPTURE, CASE_295_URL, &carried(outcome));
    for expected in [
        "# ecloud_floatingip Data Source",
        "This resource represents an eCloud Floating IP.",
        "availability zone",
        "data \"ecloud_floatingip\"",
    ] {
        assert!(
            converted.contains(expected),
            "missing {expected:?}: {converted}"
        );
    }

    let default_converted = markdown(
        CASE_295_CAPTURE,
        CASE_295_URL,
        &ExtractionOptions::default(),
    );
    assert!(
        default_converted.is_empty(),
        "the default policy must keep the ARIA-hidden exclusion: {default_converted}"
    );
}

#[test]
fn policy_rendered_route_carries_case_651_explicit_form_policy() {
    let request = options(
        AriaHiddenPolicy::ExcludeSubtree,
        FormContentPolicy::IncludeNonControlText,
    );
    let outcome = select_policy(PolicyRoute::Rendered, &request);

    assert_eq!(
        outcome.name(),
        "policy_carried_rendered_aria_hidden_default_form_content_include_non_control_text",
        "case 651 must be carried with exactly the requested form axis"
    );
    assert_eq!(outcome.carried_options(), Some(request));

    let converted = markdown(CASE_651_CAPTURE, CASE_651_URL, &carried(outcome));
    for expected in ["Pappadopoulos Chocolate", "3.99", "Store pickup"] {
        assert!(
            converted.contains(expected),
            "missing {expected:?}: {converted}"
        );
    }

    let default_converted = markdown(
        CASE_651_CAPTURE,
        CASE_651_URL,
        &ExtractionOptions::default(),
    );
    assert!(
        !default_converted.contains("# Pappadopoulos Chocolate")
            && !default_converted.contains("Store pickup"),
        "the default policy must keep the form product heading and pickup text excluded: {default_converted}"
    );
}

#[test]
fn policy_tiered_route_refuses_explicit_request_by_name() {
    let explicit = [
        options(
            AriaHiddenPolicy::IncludeSubtree,
            FormContentPolicy::ExcludeOrdinaryFormText,
        ),
        options(
            AriaHiddenPolicy::ExcludeSubtree,
            FormContentPolicy::IncludeNonControlText,
        ),
        options(
            AriaHiddenPolicy::IncludeSubtree,
            FormContentPolicy::IncludeNonControlText,
        ),
    ];
    for request in explicit {
        let outcome = select_policy(PolicyRoute::Tiered, &request);
        assert_eq!(outcome.refusal(), Some(PolicyRefusal::RouteDefaultsOnly));
        assert!(outcome.carried_options().is_none());
        assert_eq!(
            outcome.name(),
            "policy_refused_tiered_route_defaults_only",
            "a refusal must name the dropped route, not the option"
        );
    }
    let dropped = select_policy(PolicyRoute::Tiered, &extract_aria_only());
    let kept_default = select_policy(PolicyRoute::Tiered, &ExtractionOptions::default());
    assert_ne!(
        dropped.name(),
        kept_default.name(),
        "a dropped option must change the recorded outcome"
    );
}

fn extract_aria_only() -> ExtractionOptions {
    options(
        AriaHiddenPolicy::IncludeSubtree,
        FormContentPolicy::ExcludeOrdinaryFormText,
    )
}

#[test]
fn policy_carried_options_keep_the_other_guards_active() {
    let guarded = r#"
        <main aria-hidden="true">
            <p>POLICY ARIA CONTENT</p>
            <div hidden>HIDDEN ATTRIBUTE SECRET</div>
            <div style="display:none">DISPLAY SECRET</div>
            <div style="visibility:hidden">VISIBILITY SECRET</div>
            <nav>NAV SECRET</nav>
            <form><p>FORM SECRET</p></form>
            <script>SCRIPT SECRET</script>
        </main>
    "#;
    let outcome = select_policy(PolicyRoute::Rendered, &extract_aria_only());
    let converted = markdown(guarded, "https://example.test/", &carried(outcome));

    assert!(converted.contains("POLICY ARIA CONTENT"), "{converted}");
    for secret in [
        "HIDDEN ATTRIBUTE SECRET",
        "DISPLAY SECRET",
        "VISIBILITY SECRET",
        "NAV SECRET",
        "FORM SECRET",
        "SCRIPT SECRET",
    ] {
        assert!(
            !converted.contains(secret),
            "leaked {secret:?}: {converted}"
        );
    }
}

mod cli {
    use std::process::{Command, Output};

    fn cli(args: &[&str]) -> Output {
        let mut command = Command::new(env!("CARGO_BIN_EXE_webfold"));
        command.args(args);
        for proxy in [
            "ALL_PROXY",
            "HTTP_PROXY",
            "HTTPS_PROXY",
            "all_proxy",
            "http_proxy",
            "https_proxy",
        ] {
            command.env_remove(proxy);
        }
        command.output().expect("run real webfold CLI")
    }

    #[test]
    fn policy_cli_refuses_explicit_flags_without_render() {
        for flag in ["--include-aria-hidden", "--include-form-text"] {
            let output = cli(&["scrape", "http://127.0.0.1:0/", "--timeout", "1", flag]);
            assert_eq!(output.status.code(), Some(1), "{flag}");
            assert!(output.stdout.is_empty(), "{flag}");
            let stderr = String::from_utf8_lossy(&output.stderr);
            assert!(
                stderr.contains("route_defaults_only"),
                "{flag} was dropped without a named refusal: {stderr}"
            );
        }
    }

    #[test]
    fn policy_cli_default_request_keeps_the_existing_tiered_route() {
        let output = cli(&["scrape", "http://127.0.0.1:0/", "--timeout", "1"]);
        assert_eq!(output.status.code(), Some(1));
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(
            !stderr.contains("route_defaults_only"),
            "the default request must not be refused by the policy route: {stderr}"
        );
        assert!(stderr.contains("fetch error:"), "{stderr}");
    }
}
