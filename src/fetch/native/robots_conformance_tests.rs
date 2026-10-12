// Test cases adapted from lexmount/moli (MIT OR Apache-2.0). Original copyright Moli contributors.
//
// Conformance cases for the robots.txt parser and matcher in `fetch::native`.
// Ported from moli-robots `src/tests.rs`, adapted to webfold's API: webfold
// matches against a path-and-query string and takes the user agent per call.

use super::*;

const AGENT: &str = "MoliBot/1.0";

fn allows(robots: &str, request_target: &str) -> bool {
    parse_robots_txt(robots).allows(AGENT, request_target)
}

#[test]
fn empty_document_allows_everything() {
    assert!(allows("", "/"));
    assert!(allows("", "/anything/at/all?q=1"));
}

#[test]
fn wildcard_group_applies_when_no_named_group_matches() {
    let robots = "User-agent: *\nDisallow: /private\n";
    assert!(!allows(robots, "/private"));
    assert!(allows(robots, "/public"));
}

#[test]
fn empty_disallow_places_no_restriction() {
    let robots = "User-agent: *\nDisallow:\n";
    assert!(allows(robots, "/"));
    assert!(allows(robots, "/anything"));
}

#[test]
fn disallow_root_blocks_every_request_target() {
    let robots = "User-agent: *\nDisallow: /\n";
    assert!(!allows(robots, "/"));
    assert!(!allows(robots, "/deep/path?q=1"));
}

#[test]
fn rules_before_any_user_agent_line_bind_nobody() {
    let robots = "Disallow: /\nUser-agent: *\nAllow: /\n";
    assert!(allows(robots, "/orphaned-rule-must-not-apply"));
}

#[test]
fn comments_blank_lines_and_bom_are_tolerated() {
    let robots = "\u{feff}# leading comment\r\n\r\nUser-agent: *   # trailing comment\r\nDisallow: /private   # why\r\n";
    assert!(!allows(robots, "/private"));
    assert!(allows(robots, "/public"));
}

#[test]
fn comment_lines_containing_rule_text_are_ignored() {
    let robots = "User-agent: *\n# Disallow: /private\nDisallow: /other\n";
    assert!(allows(robots, "/private"));
    assert!(!allows(robots, "/other"));
}

#[test]
fn field_names_are_case_insensitive() {
    let robots = "USER-AGENT: *\nDISALLOW: /private\n";
    assert!(!allows(robots, "/private"));
}

#[test]
fn useragent_spelling_without_hyphen_is_accepted() {
    let robots = "Useragent: *\nDisallow: /private\n";
    assert!(!allows(robots, "/private"));
}

#[test]
fn consecutive_user_agent_lines_share_one_group() {
    let robots = "User-agent: alpha\nUser-agent: molibot\nDisallow: /shared\n";
    assert!(!allows(robots, "/shared"));
}

#[test]
fn a_user_agent_line_after_a_rule_starts_a_new_group() {
    let robots = "User-agent: molibot\nDisallow: /mine\nUser-agent: other\nDisallow: /theirs\n";
    assert!(!allows(robots, "/mine"));
    assert!(allows(robots, "/theirs"));
}

#[test]
fn named_group_wins_over_wildcard_group() {
    let robots = "User-agent: *\nDisallow: /\n\nUser-agent: molibot\nDisallow: /private\n";
    assert!(allows(robots, "/public"));
    assert!(!allows(robots, "/private"));
}

#[test]
fn longest_matching_user_agent_wins() {
    let robots = "User-agent: moli\nDisallow: /\n\nUser-agent: molibot\nDisallow: /private\n";
    assert!(allows(robots, "/public"));
    assert!(!allows(robots, "/private"));
}

#[test]
fn user_agent_matching_is_case_insensitive() {
    let robots = "User-agent: MOLIBOT\nDisallow: /private\n";
    assert!(!allows(robots, "/private"));
}

#[test]
fn a_product_token_is_found_anywhere_in_the_user_agent() {
    let robots = "User-agent: ExampleBot\nDisallow: /private\n";
    let agent = "Mozilla/5.0 (compatible; ExampleBot/1.0; +http://example.test/bot)";
    assert!(!parse_robots_txt(robots).allows(agent, "/private"));
    assert!(parse_robots_txt(robots).allows(agent, "/public"));
}

#[test]
fn webfold_default_user_agent_selects_its_named_group() {
    // webfold's default UA is `webfold/<version>`; a group naming `webfold` must apply.
    let robots = "User-agent: webfold\nDisallow: /private\n";
    let agent = concat!("webfold/", env!("CARGO_PKG_VERSION"));
    assert!(!parse_robots_txt(robots).allows(agent, "/private"));
}

#[test]
fn repeated_groups_for_one_agent_are_merged() {
    let robots =
        "User-agent: molibot\nDisallow: /first\n\nUser-agent: molibot\nDisallow: /second\n";
    assert!(!allows(robots, "/first"));
    assert!(!allows(robots, "/second"));
    assert!(allows(robots, "/third"));
}

#[test]
fn unknown_fields_are_ignored() {
    let robots = "Sitemap: https://example.test/sitemap.xml\nUser-agent: *\nCrawl-delay: 10\nHost: example.test\nDisallow: /private\n";
    assert!(!allows(robots, "/private"));
    assert!(allows(robots, "/public"));
}

#[test]
fn lines_without_a_separator_are_dropped() {
    let robots = "User-agent: *\nthis line is nonsense\nDisallow: /private\n";
    assert!(!allows(robots, "/private"));
}

#[test]
fn prefix_patterns_follow_the_reference_examples() {
    let robots = "User-agent: *\nDisallow: /fish\n";
    for blocked in [
        "/fish",
        "/fish.html",
        "/fish/salmon.html",
        "/fishheads",
        "/fishheads/yummy.html",
        "/fish.php?id=anything",
    ] {
        assert!(!allows(robots, blocked), "{blocked} should be disallowed");
    }
    for permitted in ["/Fish.asp", "/catfish", "/?id=fish", "/desert/fish"] {
        assert!(allows(robots, permitted), "{permitted} should be allowed");
    }
}

#[test]
fn a_trailing_slash_pattern_matches_only_the_directory() {
    let robots = "User-agent: *\nDisallow: /fish/\n";
    for blocked in ["/fish/", "/fish/?id=anything", "/fish/salmon.htm"] {
        assert!(!allows(robots, blocked), "{blocked} should be disallowed");
    }
    for permitted in ["/fish", "/fish.html", "/Fish/Salmon.asp"] {
        assert!(allows(robots, permitted), "{permitted} should be allowed");
    }
}

#[test]
fn wildcards_match_any_run_of_characters() {
    let robots = "User-agent: *\nDisallow: /*.php\n";
    for blocked in [
        "/index.php",
        "/filename.php",
        "/folder/filename.php",
        "/folder/filename.php?parameters",
        "/folder/any.php.file.html",
        "/filename.php/",
    ] {
        assert!(!allows(robots, blocked), "{blocked} should be disallowed");
    }
    for permitted in ["/", "/windows.PHP"] {
        assert!(allows(robots, permitted), "{permitted} should be allowed");
    }
}

#[test]
fn a_trailing_dollar_anchors_the_pattern_to_the_end() {
    let robots = "User-agent: *\nDisallow: /*.php$\n";
    for blocked in ["/filename.php", "/folder/filename.php"] {
        assert!(!allows(robots, blocked), "{blocked} should be disallowed");
    }
    for permitted in [
        "/filename.php?parameters",
        "/filename.php/",
        "/filename.php5",
        "/windows.PHP",
    ] {
        assert!(allows(robots, permitted), "{permitted} should be allowed");
    }
}

#[test]
fn wildcards_combine_with_literal_tails() {
    let robots = "User-agent: *\nDisallow: /fish*.php\n";
    for blocked in ["/fish.php", "/fishheads/catfish.php?parameters"] {
        assert!(!allows(robots, blocked), "{blocked} should be disallowed");
    }
    assert!(allows(robots, "/Fish.PHP"));
}

#[test]
fn a_bare_dollar_pattern_matches_only_the_site_root() {
    let robots = "User-agent: *\nDisallow: /\nAllow: /$\n";
    assert!(allows(robots, "/"));
    assert!(!allows(robots, "/page.htm"));
}

#[test]
fn the_longest_matching_rule_wins() {
    let robots = "User-agent: *\nAllow: /p\nDisallow: /\n";
    assert!(allows(robots, "/page"));
}

#[test]
fn allow_wins_a_tie_against_disallow() {
    let robots = "User-agent: *\nAllow: /folder\nDisallow: /folder\n";
    assert!(allows(robots, "/folder/page"));
}

#[test]
fn rule_order_does_not_change_the_outcome() {
    let forward = "User-agent: *\nDisallow: /folder\nAllow: /folder\n";
    let reverse = "User-agent: *\nAllow: /folder\nDisallow: /folder\n";
    assert_eq!(
        allows(forward, "/folder/page"),
        allows(reverse, "/folder/page")
    );
    assert!(allows(forward, "/folder/page"));
}

#[test]
fn a_narrow_allow_reopens_a_broad_disallow() {
    let robots = "User-agent: *\nDisallow: /admin\nAllow: /admin/public\n";
    assert!(!allows(robots, "/admin/secret"));
    assert!(allows(robots, "/admin/public/page"));
}

#[test]
fn patterns_that_do_not_start_at_the_root_never_match() {
    let robots = "User-agent: *\nDisallow: private/\n";
    assert!(allows(robots, "/private/"));
}

#[test]
fn the_query_string_is_part_of_the_match() {
    let robots = "User-agent: *\nDisallow: /*?session=\n";
    assert!(!allows(robots, "/page?session=abc"));
    assert!(allows(robots, "/page?other=abc"));
}

#[test]
fn percent_encoding_case_does_not_change_the_match() {
    let robots = "User-agent: *\nDisallow: /caf%c3%a9\n";
    assert!(!allows(robots, "/caf%C3%A9"));
    assert!(!allows(robots, "/caf%c3%a9"));
}

#[test]
fn an_unescaped_pattern_matches_an_escaped_request_target() {
    let robots = "User-agent: *\nDisallow: /café\n";
    assert!(!allows(robots, "/caf%C3%A9"));
}

#[test]
fn a_lone_percent_sign_is_left_alone() {
    let robots = "User-agent: *\nDisallow: /100%discount\n";
    assert!(!allows(robots, "/100%discount"));
}

#[test]
fn full_url_is_reduced_to_path_and_query_before_matching() {
    // Regression: rules were matched against the absolute URL, so `/private` never
    // matched `https://example.test/private`.
    assert_eq!(
        robots_request_target("https://example.test/a/b?c=d#e").as_deref(),
        Some("/a/b?c=d")
    );
    assert_eq!(
        robots_request_target("https://example.test/a/b").as_deref(),
        Some("/a/b")
    );
    assert_eq!(
        robots_request_target("https://example.test").as_deref(),
        Some("/")
    );
    let robots = "User-agent: *\nDisallow: /private\n";
    let target = robots_request_target("https://example.test/private/page").unwrap();
    assert!(!allows(robots, &target));
}
