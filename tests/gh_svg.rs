//! Tests for the badge and card SVG generators.
//!
//! The load-bearing test here is [`svg_is_well_formed_xml`]: it parses the
//! output rather than grepping it. Grepping `&lt;` would have passed the
//! original bug, where the *attributes* were escaped and the *text nodes* were
//! not — the document still contained an escaped sequence, and it was still
//! malformed.

use webfold::gh::card::{card, format_score, mini_card, score_badge, score_response, tier_color, xml_escape};
use webfold::gh::{score, RawMetrics, Tier, SUBSCORE_MAX};

fn sample() -> (RawMetrics, webfold::gh::Scoring) {
    let m: RawMetrics = serde_json::from_str(
        r#"{"username":"octocat","account_age_years":9,"contribution_years_active":6,
            "nonempty_original_repo_count":12,"original_repo_count":14,"fork_repo_count":3,
            "total_stars":4200,"max_stars":1800,"best_original_repo_quality_score":0.8,
            "top_starred_original_repo_quality_score":0.75,"top_repo_engagement_ratio":0.06,
            "merged_pr_count":65,"total_pr_count":74,"issues_created":45,
            "max_impact_repo_stars":26000,"impact_depth_raw":5,"core_impact_pr_count":6,
            "followers":1400,"following":180,"last_year_contributions":900,
            "activity_type_count":4,"days_since_last_activity":12,"bio":"building things",
            "fetched_repo_count":14,"public_repos":14,"empty_original_repo_count":1,
            "recent_merged_pr_sample":30,"external_trivial_pr_count":1}"#,
    )
    .expect("metrics parse");
    let s = score(&m);
    (m, s)
}

/// Minimal well-formedness check: tags balance, and every `<` either opens a
/// real tag or is an escaped sequence in text content.
///
/// Deliberately hand-rolled rather than pulling an XML parser into the crate's
/// dev-dependencies for one assertion. The unescaped-`<` detection is the point:
/// a bare `<` in text is exactly the injection this guards, and it is invisible
/// to a grep for `&lt;` because the *attributes* may be escaped while the *text
/// nodes* are not — which is the bug this replaced.
fn assert_well_formed_xml(svg: &str, what: &str) {
    let chars: Vec<char> = svg.chars().collect();
    let mut i = 0usize;
    let mut depth: i32 = 0;
    while i < chars.len() {
        if chars[i] != '<' {
            i += 1;
            continue;
        }
        // A `<` in text content must be followed by something that can start a
        // tag: a name, `/`, `!`, or `?`. Anything else is a bare `<`.
        let opener = chars.get(i + 1).copied();
        let valid_open = matches!(opener, Some(c) if c.is_ascii_alphabetic() || c == '/' || c == '!' || c == '?');
        assert!(
            valid_open,
            "{what}: bare `<` at offset {i} followed by {:?} — unescaped text",
            opener
        );

        // Scan to this tag's closing `>`, respecting quoted attribute values so
        // a `>` inside an attribute does not end the tag early.
        let mut j = i + 1;
        let mut quote: Option<char> = None;
        let close = loop {
            let Some(c) = chars.get(j) else {
                panic!("{what}: unterminated tag at offset {i}");
            };
            match quote {
                Some(q) if *c == q => quote = None,
                Some(_) => {}
                None if *c == '"' || *c == '\'' => quote = Some(*c),
                None if *c == '>' => break j,
                None => {}
            }
            j += 1;
        };
        let tag: String = chars[i + 1..close].iter().collect();
        let name = tag.trim_start_matches('/').trim();
        if name.starts_with('?') || name.starts_with('!') {
            // XML declaration, comment or doctype.
        } else if tag.starts_with('/') {
            depth -= 1;
            assert!(depth >= 0, "{what}: closing tag with nothing open at offset {i}");
        } else if !tag.ends_with('/') {
            depth += 1;
        }
        i = close + 1;
    }
    assert_eq!(depth, 0, "{what}: {depth} unclosed tag(s)");
}

#[test]
fn badge_card_and_mini_are_well_formed_xml() {
    let (m, s) = sample();
    for (name, svg) in [
        ("badge", score_badge(&m.username, &s)),
        ("card", card(&m.username, &s, &s.sub_scores)),
        ("mini", mini_card(&m.username, &s)),
    ] {
        assert_well_formed_xml(&svg, name);
        assert!(svg.starts_with("<svg "), "{name}: must open with an <svg> element");
        assert!(svg.contains("xmlns=\"http://www.w3.org/2000/svg\""), "{name}: missing xmlns");
        assert!(svg.trim_end().ends_with("</svg>"), "{name}: must close the svg element");
        // Every embedded SVG needs a title or an aria-label to be accessible.
        assert!(
            svg.contains("aria-label="),
            "{name}: an image rendered in a README needs an accessible name"
        );
    }
}

/// The bug this test exists for: a login containing `<` must not be able to
/// inject an element, in the text nodes *or* the attributes.
#[test]
fn hostile_usernames_cannot_inject_markup() {
    let hostile = r#"a<b>&"c"'d</text><script>alert(1)</script>"#;
    let m = RawMetrics { username: hostile.to_string(), ..RawMetrics::default() };
    let s = score(&m);
    for (name, svg) in [
        ("badge", score_badge(&m.username, &s)),
        ("card", card(&m.username, &s, &s.sub_scores)),
        ("mini", mini_card(&m.username, &s)),
    ] {
        assert_well_formed_xml(&svg, name);
        assert!(!svg.contains("<script>"), "{name}: injected a script element");
        assert!(!svg.contains("</text><"), "{name}: broke out of the text node");
    }
}

#[test]
fn escaping_covers_the_five_xml_entities() {
    assert_eq!(xml_escape("a&b"), "a&amp;b");
    assert_eq!(xml_escape("<b>"), "&lt;b&gt;");
    assert_eq!(xml_escape("\"q\""), "&quot;q&quot;");
    assert_eq!(xml_escape("it's"), "it&apos;s");
    // Nothing else is touched — a badge must not mangle ordinary text.
    assert_eq!(xml_escape("octocat 99"), "octocat 99");
    assert_eq!(xml_escape("日本語"), "日本語");
}

#[test]
fn badge_width_grows_with_the_username() {
    let short = RawMetrics { username: "ab".into(), ..RawMetrics::default() };
    let long = RawMetrics { username: "a-considerably-longer-login".into(), ..RawMetrics::default() };
    let w = |m: &RawMetrics| -> usize {
        let svg = score_badge(&m.username, &score(m));
        let marker = "width=\"";
        let start = svg.find(marker).unwrap() + marker.len();
        svg[start..].split('"').next().unwrap().parse().unwrap()
    };
    assert!(w(&long) > w(&short), "a longer login must produce a wider badge");
}

#[test]
fn every_tier_has_a_colour_and_the_svgs_differ() {
    let mut seen = std::collections::BTreeSet::new();
    for (score_value, tier) in [
        (95.0, Tier::God),
        (85.0, Tier::Elite),
        (75.0, Tier::Solid),
        (50.0, Tier::Npc),
        (10.0, Tier::Trash),
    ] {
        assert_eq!(tier_for_score(score_value), tier);
        let c = tier_color(tier);
        assert!(c.starts_with('#') && c.len() == 7, "{tier:?} colour {c} is not a hex triple");
        seen.insert(c);
    }
    assert_eq!(seen.len(), 5, "each tier must be visually distinct");
}

fn tier_for_score(v: f64) -> Tier {
    webfold::gh::tier_for(v)
}

#[test]
fn score_formatting_drops_trailing_zeroes() {
    assert_eq!(format_score(86.4), "86.40");
    assert_eq!(format_score(86.0), "86");
    assert_eq!(format_score(100.0), "100");
    assert_eq!(format_score(0.0), "0");
    assert_eq!(format_score(19.15), "19.15");
}

#[test]
fn card_lists_every_sub_dimension() {
    let (m, s) = sample();
    let svg = card(&m.username, &s, &s.sub_scores);
    for label in [
        "Account maturity",
        "Original project quality",
        "Contribution quality",
        "Ecosystem impact",
        "Community influence",
        "Activity authenticity",
    ] {
        assert!(svg.contains(label), "card is missing the {label} row");
    }
    // A card that shows no red flags must say so, rather than looking truncated.
    let plain = score(&RawMetrics { username: "clean".into(), account_age_years: 6.0, ..RawMetrics::default() });
    assert!(plain.red_flags.is_empty());
    assert!(card("clean", &plain, &plain.sub_scores).contains("No penalizing red flags"));
}

#[test]
fn score_response_is_stable_json() {
    let (m, s) = sample();
    let j = score_response(&m.username, &s);
    assert_eq!(j["username"], "octocat");
    assert_eq!(j["final_score"], s.final_score);
    assert_eq!(j["tier"], s.tier.key());
    // The upstream token travels alongside the slug so an existing ghfind
    // consumer keeps working against stored values.
    assert_eq!(j["tier_token"], s.tier.upstream_token());
    assert_eq!(j["risk"]["version"], "v10");
    assert!(j["sub_scores"].is_object());
}

#[test]
fn subscore_ceilings_sum_to_one_hundred_and_base_score_is_their_total() {
    // The ceilings are the contract: they normalize every dimension to 100.
    assert!((SUBSCORE_MAX.total() - 100.0).abs() < 1e-9, "sub-score ceilings must sum to 100");

    let (_, s) = sample();
    let total = s.sub_scores.total();
    assert!(
        (s.base_score - total).abs() < 1e-9,
        "base_score must be the sub-score total: base={} subs={total}",
        s.base_score
    );
    // Every dimension respects its own ceiling — a cap that leaks would inflate
    // the total past 100 and silently break the normalization.
    for (name, value, ceiling) in [
        ("account_maturity", s.sub_scores.account_maturity, SUBSCORE_MAX.account_maturity),
        ("original_project_quality", s.sub_scores.original_project_quality, SUBSCORE_MAX.original_project_quality),
        ("contribution_quality", s.sub_scores.contribution_quality, SUBSCORE_MAX.contribution_quality),
        ("ecosystem_impact", s.sub_scores.ecosystem_impact, SUBSCORE_MAX.ecosystem_impact),
        ("community_influence", s.sub_scores.community_influence, SUBSCORE_MAX.community_influence),
        ("activity_authenticity", s.sub_scores.activity_authenticity, SUBSCORE_MAX.activity_authenticity),
    ] {
        assert!(value >= 0.0 && value <= ceiling, "{name} = {value} exceeds its ceiling {ceiling}");
    }
}
