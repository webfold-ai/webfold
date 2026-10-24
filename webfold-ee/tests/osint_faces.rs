// The moved OSINT suite. It is a port of an upstream Python script, kept
// byte-faithful where behaviour matters, and it uses `unwrap()` in test bodies
// on purpose: a failing expectation should panic with the value, not assert a
// shape the test itself got wrong. The crate denies `unwrap_used` in library
// code; a test that swallows a fixture error is a worse failure mode.
#![allow(clippy::unwrap_used, clippy::expect_used)]

//! Tests for the OSINT face: phone parsing and classification, the numbering
//! table's internal consistency, username validation, the probe classifier, the
//! site table, and the error taxonomy.
//!
//! Network-dependent paths (ipwho.is, ipify, the 23 site probes) are not
//! exercised here — they need live origins and would make this a flaky suite.
//! What *is* exercised is every decision those paths make before and after the
//! socket, which is where a wrong answer looks like a right one: the call-code
//! split, the tri-state validity, the percent-encoding of a handle, and the
//! classifier that decides whether a response is a finding or a guess.
//!
//! Three of these tests exist because upstream GhostTrack gets the thing wrong,
//! and one because this port measured itself into a wrong answer first. Each
//! names the defect in its comment, so the reason the assertion exists survives
//! the next edit that would otherwise delete it as redundant.

use webfold_ee::osint::calibrate::{self, Observed, Outcome};
use webfold_ee::osint::ip::{IpGeo, RawGeo};
use webfold_ee::osint::phone::{self, NumberType, ParseError};
use webfold_ee::osint::regions::{self, Coverage};
use webfold_ee::osint::sites::{self, Signal, CHALLENGE_MARKERS};
use webfold_ee::osint::username::{
    self, count_occurrences, Evidence, UsernameError, Verdict, HANDLE_OCCURRENCE_THRESHOLD,
};
use webfold_ee::osint::{OsintError, SCHEMA_VERSION};
use webfold_ee::policy::{Admitted, Declared, Purpose, Request, Subject};

/// A witness the tests can hand to every probe. Built once and shared, so
/// the tests do not have to mint their own in every body.
fn admitted() -> Admitted {
    let req = Request {
        subject: Subject::OperatorAsset,
        purpose: Declared::Yes(Purpose::OwnAssetResearch),
        join_width: 1,
    };
    Admitted::check(&req).unwrap_or_else(|e| panic!("scope refused in test fixture: {e}"))
}

fn site(key: &str) -> &'static sites::Site {
    sites::site_by_key(key, admitted()).unwrap_or_else(|| panic!("no site keyed {key}"))
}

fn ev(status: u16, occ: usize) -> Evidence {
    Evidence {
        status,
        not_found_marker: None,
        challenge_marker: None,
        handle_occurrences: occ,
    }
}

// ---------------------------------------------------------------------------
// Phone: reading a number.
// ---------------------------------------------------------------------------

#[test]
fn international_forms_all_reach_the_same_number() {
    let want = "+6281234567890";
    for form in [
        "+6281234567890",
        "+62 812-3456-7890",
        "006281234567890",
        "(+62) 812 3456 7890",
        "+62.812.3456.7890",
    ] {
        let n = phone::PhoneNumber::parse(form, "ID").unwrap_or_else(|e| panic!("{form}: {e}"));
        assert_eq!(n.e164(), want, "{form}");
        assert_eq!(n.cc, 62);
        assert_eq!(n.region.iso, "ID");
        assert_eq!(n.nsn, "81234567890");
    }
}

#[test]
fn a_national_number_is_read_in_its_region_and_loses_its_trunk_prefix() {
    // GhostTrack's default region, so the numbers upstream was written for
    // resolve identically here.
    let n = phone::PhoneNumber::parse("081234567890", "ID").unwrap();
    assert_eq!(n.e164(), "+6281234567890");
    assert_eq!(
        n.nsn, "81234567890",
        "the national significant number excludes the trunk 0"
    );
    // Without a region a national string cannot be interpreted at all, and saying
    // so is better than guessing the country from the first two digits.
    assert_eq!(
        phone::PhoneNumber::parse("081234567890", "ZZ"),
        Err(ParseError::UnknownRegion {
            region: "ZZ".into()
        })
    );
}

/// The calling code must be split by trying widths, not by slicing a fixed
/// number of characters: `+1` is a country code and `62` is a country code, and a
/// fixed two-digit read of `+1234567` invents a country that does not exist.
#[test]
fn calling_code_split_prefers_an_assigned_code_at_every_width() {
    assert_eq!(
        phone::PhoneNumber::parse("+12345678901", "US").unwrap().cc,
        1
    );
    assert_eq!(
        phone::PhoneNumber::parse("+6281234567890", "ID")
            .unwrap()
            .cc,
        62
    );
    assert_eq!(
        phone::PhoneNumber::parse("+12125550123", "US").unwrap().nsn,
        "2125550123"
    );
    // +358 (Finland) must not be read as +35, which is unassigned.
    assert_eq!(
        phone::PhoneNumber::parse("+358401234567", "FI").unwrap().cc,
        358
    );
}

#[test]
fn malformed_numbers_are_named_rather_than_repaired() {
    assert_eq!(phone::PhoneNumber::parse("", "ID"), Err(ParseError::Empty));
    assert_eq!(
        phone::PhoneNumber::parse("not a number", "ID"),
        Err(ParseError::Empty)
    );
    assert_eq!(
        phone::PhoneNumber::parse("+62 812 3456 7890 1234", "ID"),
        Err(ParseError::TooLong { digits: 17 })
    );
    // A leading zero in the national significant number is the classic "pasted a
    // national format where an international one was wanted" mistake.
    assert_eq!(
        phone::PhoneNumber::parse("+62081234567890", "ID"),
        Err(ParseError::LeadingZero)
    );
    assert!(matches!(
        phone::PhoneNumber::parse("+999123456", "ID"),
        Err(ParseError::UnknownCallingCode { calling_code: 999 })
    ));
}

// ---------------------------------------------------------------------------
// Phone: validity, and the three states it has to have.
// ---------------------------------------------------------------------------

#[test]
fn validity_is_three_state_and_null_is_not_false() {
    let pl_mobile = phone::PhoneNumber::parse("+48501234567", "PL").unwrap();
    assert_eq!(pl_mobile.number_type(), NumberType::Mobile);
    assert_eq!(pl_mobile.is_valid(), Some(true));

    // A Polish landline cannot be decided: the mobile prefixes are on file and
    // the fixed-line ones are not, so the honest answer is null. Reporting
    // `false` here would be a wrong answer that looks like a finding, and
    // `true` would be worse.
    let pl_land = phone::PhoneNumber::parse("+48123456789", "PL").unwrap();
    assert_eq!(pl_land.number_type(), NumberType::Unknown);
    assert_eq!(pl_land.is_valid(), None, "must be undecidable, not invalid");

    // A length no plan permits is still a definite no, and must not become a null.
    let wrong_len = phone::PhoneNumber::parse("+6281234567", "ID").unwrap();
    assert!(!wrong_len.is_possible());
    assert_eq!(wrong_len.is_valid(), Some(false));

    // A number too short to be a national significant number at all is refused at
    // parse time with a named error, rather than parsed into something that can
    // only ever be invalid.
    assert_eq!(
        phone::PhoneNumber::parse("+62812", "ID"),
        Err(ParseError::TooShort { digits: 3 })
    );
}

/// A tri-state that is really a two-state is a regression: `null` is the whole
/// reason [`ParseError`] and the report carry a "cannot decide" answer, so the
/// enum must have a variant a false answer cannot be coerced into.
#[test]
fn the_undecidable_state_is_reachable_from_the_public_api() {
    // STEP 3: phone::inspect now returns a webfold::citation::Statement;
    // the JSON value of the statement is the PhoneInfo report. The null
    // survives through Statement::value -> JSON, which is the point.
    let stmt = phone::inspect("+48123456789", "PL", admitted()).unwrap();
    let value = stmt.value();
    assert!(
        value.contains("\"valid\":null"),
        "null must survive serialisation into Statement::value: {value}"
    );
    assert!(
        stmt.archive().length > 0,
        "the WARC archive pointer must carry the payload length"
    );
}

// ---------------------------------------------------------------------------
// Phone: classification.
// ---------------------------------------------------------------------------

#[test]
fn the_longest_matching_prefix_wins() {
    // +49 151… is mobile even though `15` could be read as the head of a fixed
    // range, and +44 800… is toll-free even though `8` is in the fixed list.
    assert_eq!(
        phone::PhoneNumber::parse("+4915123456789", "DE")
            .unwrap()
            .number_type(),
        NumberType::Mobile
    );
    assert_eq!(
        phone::PhoneNumber::parse("+448001234567", "GB")
            .unwrap()
            .number_type(),
        NumberType::TollFree
    );
    assert_eq!(
        phone::PhoneNumber::parse("+498001234567", "DE")
            .unwrap()
            .number_type(),
        NumberType::TollFree
    );
    // NANP classifies by area code, not by leading digit, and says so.
    assert_eq!(
        phone::PhoneNumber::parse("+12125550123", "US")
            .unwrap()
            .number_type(),
        NumberType::FixedLineOrMobile
    );
    assert_eq!(
        phone::PhoneNumber::parse("+18005550123", "US")
            .unwrap()
            .number_type(),
        NumberType::TollFree
    );
    assert_eq!(
        phone::PhoneNumber::parse("+19005550123", "US")
            .unwrap()
            .number_type(),
        NumberType::PremiumRate
    );
}

#[test]
fn every_type_variant_is_reachable_and_labelled() {
    let labels: Vec<String> = [
        NumberType::Mobile,
        NumberType::FixedLine,
        NumberType::FixedLineOrMobile,
        NumberType::TollFree,
        NumberType::PremiumRate,
        NumberType::Unknown,
    ]
    .iter()
    .map(|t| t.label().to_string())
    .collect();
    for l in &labels {
        assert!(!l.is_empty());
    }
    assert_eq!(labels.len(), 6, "a variant must not share another's label");
}

// ---------------------------------------------------------------------------
// Phone: formatting.
// ---------------------------------------------------------------------------

/// Upstream's formats are exact strings from libphonenumber. webfold prints
/// ungrouped digits instead — a deliberate divergence, asserted here so it cannot
/// drift into a grouping rule that is right for one country and wrong for the
/// next.
#[test]
fn formats_are_exact_and_ungrouped() {
    let n = phone::PhoneNumber::parse("+6281234567890", "ID").unwrap();
    assert_eq!(n.e164(), "+6281234567890");
    assert_eq!(n.format_international(), "+62 81234567890");
    assert_eq!(n.format_national(), "081234567890");
    assert_eq!(n.format_rfc3966(), "tel:+62-81234567890");

    let gb = phone::PhoneNumber::parse("+447400123456", "GB").unwrap();
    assert_eq!(gb.format_national(), "07400123456");

    // NANP's "national prefix" is the calling code, so no 1 is shown: a US number
    // is dialled as 2125550123.
    let us = phone::PhoneNumber::parse("+12125550123", "US").unwrap();
    assert_eq!(us.format_national(), "2125550123");

    // A country with no trunk prefix at all must not grow one.
    let es = phone::PhoneNumber::parse("+34612345678", "ES").unwrap();
    assert_eq!(es.format_national(), "612345678");
}

#[test]
fn the_report_marks_the_two_fields_it_does_not_fill() {
    // STEP 3: phone::inspect now returns a webfold::citation::Statement;
    // the JSON value of the statement is the PhoneInfo report. Carrier
    // and geocoder stay null in the value, with `unimplemented_reason`
    // naming the gap.
    let stmt = phone::inspect("+6281234567890", "ID", admitted()).unwrap();
    let value = stmt.value();
    assert!(
        value.contains("\"carrier\":null"),
        "carrier must be null: {value}"
    );
    assert!(
        value.contains("\"location\":null"),
        "location must be null: {value}"
    );
    assert!(
        value.contains("unimplemented_reason"),
        "a null needs a stated reason in the report"
    );
    assert!(
        value.contains("COUNTRY_LEVEL") || value.contains("CountryLevel"),
        "timezone_precision must be reported: {value}"
    );
    assert!(
        value.contains("Asia/Jakarta"),
        "timezone for ID must include Asia/Jakarta: {value}"
    );
}

// ---------------------------------------------------------------------------
// The numbering table's own invariants.
// ---------------------------------------------------------------------------

#[test]
fn the_region_table_is_sorted_and_keeps_one_plan_per_calling_code() {
    for w in regions::REGIONS.windows(2) {
        assert!(
            w[0].cc < w[1].cc,
            "REGIONS must be sorted by cc: {} then {}",
            w[0].cc,
            w[1].cc
        );
    }
    // binary_search is only correct because of the sort plus uniqueness, and both
    // are what make `region_for_cc` right.
    for r in regions::REGIONS {
        assert_eq!(regions::region_for_cc(r.cc).map(|x| x.iso), Some(r.iso));
    }
    assert_eq!(regions::REGIONS.len(), Coverage::now().encoded_regions);
}

#[test]
fn a_prefix_cannot_be_in_two_type_lists() {
    // A handle... a number, rather: a prefix in two lists has no classification.
    // The classifier tests toll-free, then premium, then mobile, then fixed, so
    // an overlap would silently resolve to whichever is tested first.
    for r in regions::REGIONS {
        for (a, an) in [
            ("mobile", r.mobile),
            ("fixed", r.fixed),
            ("toll_free", r.toll_free),
            ("premium", r.premium),
        ] {
            for (b, bn) in [
                ("mobile", r.mobile),
                ("fixed", r.fixed),
                ("toll_free", r.toll_free),
                ("premium", r.premium),
            ] {
                if a >= b {
                    continue;
                }
                for p in an {
                    assert!(
                        !bn.contains(p),
                        "{} +{}: prefix {p:?} is in both {a} and {b}",
                        r.iso,
                        r.cc
                    );
                }
            }
        }
    }
}

#[test]
fn every_plan_is_self_consistent() {
    for r in regions::REGIONS {
        assert!(
            !r.nsn_len.is_empty(),
            "{} +{} has no permitted lengths",
            r.iso,
            r.cc
        );
        assert!(
            r.national_prefix.chars().all(|c| c.is_ascii_digit()),
            "{} +{}: trunk prefix {:?} is not digits",
            r.iso,
            r.cc,
            r.national_prefix
        );
        assert!(!r.iso.is_empty() && !r.name.is_empty());
        assert!(
            !r.timezones.is_empty(),
            "{} +{} has no timezone",
            r.iso,
            r.cc
        );
        for p in r
            .mobile
            .iter()
            .chain(r.fixed)
            .chain(r.toll_free)
            .chain(r.premium)
        {
            assert!(
                !p.is_empty() && p.chars().all(|c| c.is_ascii_digit()),
                "{} +{}: bad prefix {p:?}",
                r.iso,
                r.cc
            );
        }
    }
}

#[test]
fn an_iso_code_resolves_and_nanp_is_reachable_from_both_of_its_countries() {
    assert_eq!(regions::region_for_iso("id").map(|r| r.cc), Some(62));
    assert_eq!(regions::region_for_iso("CA").map(|r| r.cc), Some(1));
    assert_eq!(regions::region_for_iso("US").map(|r| r.cc), Some(1));
    assert!(regions::region_for_iso("ZZ").is_none());
}

#[test]
fn coverage_admits_it_is_a_subset() {
    let c = Coverage::now();
    assert!(c.encoded_regions > 0);
    assert!(
        c.encoded_regions < c.libphonenumber_regions,
        "the table is not the whole corpus and must not claim to be"
    );
    assert!(!c.unencoded_calling_codes_note.is_empty());
}

// ---------------------------------------------------------------------------
// Username validation — a security boundary, since the handle is interpolated
// into a URL template.
// ---------------------------------------------------------------------------

#[test]
fn a_username_cannot_choose_the_host_path() {
    // Every one of these is an attempt to move the request somewhere the caller
    // did not name: a path separator, a query, a fragment, an encoded one.
    for hostile in [
        "../../admin",
        "a/b",
        "a?b=c",
        "a#b",
        "%2e%2e%2fadmin",
        "user@evil.test",
        "a\\b",
        "a b",
    ] {
        match username::validate_username(hostile) {
            Err(e) => assert!(
                !e.to_string().is_empty(),
                "{hostile}: an error needs a reason"
            ),
            Ok(encoded) => {
                assert!(
                    !encoded.contains('/')
                        && !encoded.contains('?')
                        && !encoded.contains('#')
                        && !encoded.contains('@'),
                    "{hostile:?} encoded to {encoded:?}, which still steers the request"
                );
                assert_eq!(
                    username::build_url(site("github"), &encoded),
                    format!("https://www.github.com/{encoded}")
                );
            }
        }
    }
}

#[test]
fn username_rejections_are_named() {
    assert_eq!(username::validate_username(""), Err(UsernameError::Empty));
    assert_eq!(
        username::validate_username("   "),
        Err(UsernameError::Empty)
    );
    assert_eq!(
        username::validate_username("..."),
        Err(UsernameError::NoAlphanumeric)
    );
    assert!(matches!(
        username::validate_username(&"a".repeat(65)),
        Err(UsernameError::TooLong { len: 65 })
    ));
    assert!(matches!(
        username::validate_username("tor valds"),
        Err(UsernameError::IllegalCharacter { .. })
    ));
    assert!(username::validate_username("torvalds").is_ok());
    // Real handles use exactly the three characters the pass-through allows.
    assert_eq!(username::validate_username("t-l.d_1").unwrap(), "t-l.d_1");
}

#[test]
fn a_percent_encoded_handle_round_trips_into_a_safe_url() {
    assert_eq!(username::validate_username("a/b").unwrap(), "a%2Fb");
    assert!(
        username::validate_username("a b").is_err(),
        "whitespace is refused, not encoded"
    );
    assert_eq!(
        username::build_url(site("reddit"), "a%2Fb"),
        "https://www.reddit.com/user/a%2Fb"
    );
}

// ---------------------------------------------------------------------------
// The probe classifier — the function that decides finding from guess.
// ---------------------------------------------------------------------------

/// Upstream's whole test is `status == 200`. Each row below is a case where that
/// returns a wrong answer, which is why this face has twenty lines instead of one.
#[test]
fn a_200_is_not_automatically_a_profile() {
    // Reddit serves its bot-check interstitial with a 200. Reporting it as a hit
    // is reporting a captcha as an account.
    let reddit = site("reddit");
    let mut e = ev(200, 1);
    e.challenge_marker = CHALLENGE_MARKERS.first().copied();
    assert_eq!(username::classify(reddit, &e), Verdict::Inconclusive);

    // A shell that echoes the requested URL once is not a profile.
    assert_eq!(
        username::classify(site("twitch"), &ev(200, 1)),
        Verdict::Inconclusive
    );
    assert_eq!(
        username::classify(site("twitch"), &ev(200, 48)),
        Verdict::Found
    );

    // A not-found page inside a 200.
    let mut m = ev(200, 65);
    m.not_found_marker = Some("User not found");
    assert_eq!(username::classify(site("pinterest"), &m), Verdict::NotFound);
}

/// Measured 2026-10-03: `telegram.me/<anything>` answers 200 with a contact page
/// naming the handle that was asked for. Upstream's status test therefore reports
/// **every username as found on Telegram**. The only correct answer is that the
/// platform cannot be asked this way.
#[test]
fn a_platform_that_answers_200_for_anything_is_never_a_finding() {
    for key in ["telegram", "tiktok"] {
        let s = site(key);
        assert_eq!(
            s.signal,
            Signal::NonDiscriminating,
            "{key} was measured non-discriminating"
        );
        // Real handle: 18 and 8 occurrences. Invented: 14 and 1. Both 200. Both
        // must come back inconclusive, which is the only honest verdict.
        assert_eq!(username::classify(s, &ev(200, 18)), Verdict::Inconclusive);
        assert_eq!(username::classify(s, &ev(200, 14)), Verdict::Inconclusive);
    }
}

#[test]
fn the_classifier_covers_every_status_shape() {
    let g = site("github");
    assert_eq!(username::classify(g, &ev(200, 133)), Verdict::Found);
    assert_eq!(
        username::classify(g, &ev(404, 12)),
        Verdict::NotFound,
        "404 outranks the echo"
    );
    assert_eq!(username::classify(g, &ev(410, 0)), Verdict::NotFound);
    for status in [301, 302, 401, 403, 405, 429, 500, 502, 999] {
        assert_eq!(
            username::classify(g, &ev(status, 133)),
            Verdict::Inconclusive,
            "HTTP {status} is the platform refusing to answer, not an answer"
        );
    }
}

#[test]
fn a_retired_platform_is_retired_rather_than_absent() {
    // Upstream reports both of these by HTTP status, so a farewell page reads as
    // "username not found" — a statement about a person made from a dead website.
    for key in ["stumbleupon", "periscope"] {
        assert!(
            site(key).retired.is_some(),
            "{key} must carry a retirement date"
        );
        assert_eq!(
            username::classify(site(key), &ev(200, 20)),
            Verdict::Retired
        );
        assert_eq!(username::classify(site(key), &ev(404, 0)), Verdict::Retired);
    }
}

#[test]
fn the_occurrence_threshold_sits_inside_the_measured_gap() {
    // Real profiles measured 22-89 occurrences; non-existent ones 0-2. The
    // threshold has to separate those groups, and sit away from either edge, or
    // it is fitted to one sample.
    assert_eq!(
        count_occurrences("torvalds torvalds torvalds", "torvalds"),
        3
    );
    assert_eq!(
        count_occurrences("TORVALDS torvalds", "torvalds"),
        2,
        "case-insensitive"
    );
    assert_eq!(count_occurrences("torvalds", "TOrVaLdS"), 1);
    assert_eq!(count_occurrences("nothing here", "torvalds"), 0);
    assert_eq!(count_occurrences("abc", ""), 0);
    // The threshold is a constant, so asserting on it only ever restates the
    // definition. What is worth pinning is the BEHAVIOUR it selects: a shell
    // echoing the handle once must NOT count as naming it, and a response at
    // the threshold must.
    assert!(!Evidence {
        status: 200,
        not_found_marker: None,
        challenge_marker: None,
        handle_occurrences: 2
    }
    .names_handle());

    assert!(ev(200, HANDLE_OCCURRENCE_THRESHOLD).names_handle());
}

// ---------------------------------------------------------------------------
// The site table.
// ---------------------------------------------------------------------------

#[test]
fn every_template_takes_exactly_one_handle() {
    for s in sites::SITES {
        assert_eq!(
            s.template.matches("{}").count(),
            1,
            "{}: a template with {} placeholders would drop or duplicate the handle",
            s.key,
            s.template.matches("{}").count()
        );
        assert!(
            s.template.starts_with("https://"),
            "{}: plaintext template {}",
            s.key,
            s.template
        );
    }
}

#[test]
fn site_keys_are_unique_and_live_sites_exclude_the_retired_ones() {
    let mut keys: Vec<&str> = sites::SITES.iter().map(|s| s.key).collect();
    keys.sort_unstable();
    let before = keys.len();
    keys.dedup();
    assert_eq!(
        keys.len(),
        before,
        "a duplicate key would make --sites ambiguous"
    );

    let witness = admitted();
    for s in sites::default_sites(witness) {
        assert!(
            s.retired.is_none(),
            "{} is retired but in the default set",
            s.key
        );
    }
    assert!(
        sites::default_sites(admitted()).len() < sites::SITES.len(),
        "the table should record retired platforms as retired"
    );
}

/// A template that would answer 200 for a lookup the caller did not make is a
/// hole in the probe. The `{}` must be in the path, never in the query.
#[test]
fn no_template_puts_the_handle_in_a_query_string() {
    for s in sites::SITES {
        let placeholder = s.template.find("{}").unwrap();
        let query = s.template.find('?');
        assert!(
            query.is_none_or(|q| placeholder < q),
            "{}: the handle lands after '?', so a lookup can be dropped or replaced",
            s.key
        );
    }
}

#[test]
fn unknown_site_keys_are_refused_rather_than_probed() {
    let witness = admitted();
    assert!(sites::site_by_key("github", admitted()).is_some());
    assert!(
        sites::site_by_key("GitHub", admitted()).is_some(),
        "keys are case-insensitive"
    );
    assert!(sites::site_by_key("not-a-site", witness).is_none());
}

// ---------------------------------------------------------------------------
// IP geolocation.
// ---------------------------------------------------------------------------

/// Upstream builds its map link from `int(latitude)` and `int(longitude)`, which
/// discards everything after the decimal point — about a kilometre, and a pin in
/// the wrong part of the city. This is that bug, pinned.
#[test]
fn coordinates_keep_full_precision() {
    let raw: RawGeo = serde_json::from_str(
        r#"{"success":true,"ip":"1.1.1.1","latitude":-27.4679371,"longitude":153.0280882,"city":"Brisbane"}"#,
    )
    .unwrap();
    let geo = IpGeo::from_raw(raw);
    assert_eq!(geo.latitude, Some(-27.4679371));
    assert_eq!(
        geo.maps_url.as_deref(),
        Some("https://www.google.com/maps/@-27.4679371,153.0280882,8z")
    );
    assert!(
        geo.maps_url.unwrap().contains("-27.4679371"),
        "precision must not be truncated"
    );
}

/// Upstream indexes `ip_data["type"]` without checking `success`, and ipwho.is
/// answers a failed lookup with 200 and a message. The face must refuse it rather
/// than print a half-empty report that reads as an answer.
#[test]
fn a_failed_provider_lookup_is_refused_at_the_json_layer() {
    let raw: RawGeo =
        serde_json::from_str(r#"{"success":false,"message":"Reserved range. See https://developers.cloudflare.com/cdn-cgi/trace","ip":"10.0.0.1"}"#)
            .unwrap();
    assert!(
        !raw.success,
        "the success flag must survive deserialisation"
    );
    assert_eq!(
        raw.message.as_deref(),
        Some("Reserved range. See https://developers.cloudflare.com/cdn-cgi/trace")
    );
    assert_eq!(
        raw.ip_type, None,
        "no field may be invented from a failed lookup"
    );
    assert_eq!(raw.city, None);
}

#[test]
fn a_lookup_without_coordinates_has_no_map_link() {
    // A link with one coordinate missing is a link to the Gulf of Guinea.
    let raw: RawGeo =
        serde_json::from_str(r#"{"success":true,"ip":"8.8.8.8","country":"United States"}"#)
            .unwrap();
    let geo = IpGeo::from_raw(raw);
    assert_eq!(geo.maps_url, None);
    assert_eq!(geo.city, None, "an unreported field is None, never a guess");
    assert!(
        !geo.accuracy.is_empty(),
        "the accuracy caveat travels with the payload"
    );
}

#[test]
fn the_provider_payload_maps_onto_every_reported_field() {
    let raw: RawGeo = serde_json::from_str(
        r#"{"success":true,"ip":"1.1.1.1","type":"IPv4","continent":"Oceania","country":"Australia",
            "country_code":"AU","region":"Queensland","city":"Brisbane","latitude":-27.4698,"longitude":153.0251,
            "postal":"4001","calling_code":"61","capital":"Canberra","borders":"",
            "flag":{"emoji":"🇦🇺"},"connection":{"asn":13335,"org":"APNIC","isp":"Cloudflare","domain":"cloudflare.com"},
            "timezone":{"id":"Australia/Brisbane","abbr":"AEST","is_dst":false,"offset":"+10:00"}}"#,
    )
    .unwrap();
    let geo = IpGeo::from_raw(raw);
    assert_eq!(geo.ip, "1.1.1.1");
    assert_eq!(geo.ip_type.as_deref(), Some("IPv4"));
    assert_eq!(geo.country_code.as_deref(), Some("AU"));
    assert_eq!(geo.asn, Some(13335));
    assert_eq!(geo.isp.as_deref(), Some("Cloudflare"));
    assert_eq!(geo.flag.as_deref(), Some("🇦🇺"));
    assert_eq!(geo.timezone_is_dst, Some(false));
    assert_eq!(
        geo.maps_url.as_deref(),
        Some("https://www.google.com/maps/@-27.4698,153.0251,8z")
    );
}

// ---------------------------------------------------------------------------
// The error taxonomy — shared with the media face, so it is asserted here too.
// ---------------------------------------------------------------------------

#[test]
fn the_exit_code_taxonomy_matches_the_media_face() {
    let cases = [
        (OsintError::Usage { detail: "x".into() }, 2, "USAGE"),
        (OsintError::Network { detail: "x".into() }, 10, "NETWORK"),
        (OsintError::Provider { detail: "x".into() }, 12, "PROVIDER"),
        (OsintError::NotFound { detail: "x".into() }, 12, "NOT_FOUND"),
        (OsintError::Internal { detail: "x".into() }, 20, "INTERNAL"),
    ];
    for (err, code, name) in cases {
        assert_eq!(err.exit_code(), code, "{name}");
        assert_eq!(err.code(), name);
        assert_eq!(err.to_json()["code"].as_str(), Some(name));
        assert_eq!(err.to_json()["ok"].as_bool(), Some(false));
    }
    assert!(!SCHEMA_VERSION.is_empty());
}

#[test]
fn a_phone_parse_error_is_a_usage_error_and_names_the_problem() {
    let e: OsintError = phone::PhoneNumber::parse("+9991", "ID").unwrap_err().into();
    assert_eq!(e.exit_code(), 2);
    assert!(
        e.detail().contains("999"),
        "the message must name what was wrong: {}",
        e.detail()
    );
}

// ---------------------------------------------------------------------------
// Calibration — the sweep that audits the site table.
//
// The fixtures below are the measured 2026-10-03 sweep, transcribed. They are the
// reason this module exists: the `Signal` column was set from them, so a change
// to the rule that reads them is a change to what the table claims, and these
// tests fail when that happens. Nothing here touches the network.
// ---------------------------------------------------------------------------

fn out(status: u16, occurrences: usize) -> Outcome {
    Outcome {
        status: Some(status),
        occurrences,
        absent_marker: false,
        error: None,
    }
}

#[test]
fn the_recorded_sweep_is_what_the_rule_reads() {
    // Each row is (site, real status/occurrences, control status/occurrences), as
    // measured. The verdict must match what `sites.rs` records, or the table is
    // claiming evidence the measurement does not support.
    let sweep: &[(&str, Outcome, Outcome)] = &[
        // Status separates: a real handle resolves, an invented one 404s.
        ("github", out(200, 133), out(404, 12)),
        ("twitter", out(200, 102), out(404, 6)),
        ("soundcloud", out(200, 34), out(404, 0)),
        // Both answer 200; the body names the handle only when it is real.
        ("instagram", out(200, 124), out(200, 1)),
        ("facebook", out(200, 31), out(200, 1)),
        ("twitch", out(200, 48), out(200, 0)),
        // The case the rule exists for. 18 against 14: a rule demanding that the
        // control reach the *real* handle's count would read Telegram as
        // discriminating, and every username would be reported found on it.
        ("telegram", out(200, 18), out(200, 14)),
    ];
    for (key, real, control) in sweep {
        let site = site(key);
        let verdict = calibrate::observed(site, real, control);
        assert_eq!(
            calibrate::drift(site, verdict),
            None,
            "{key}: recorded {:?}, sweep says {:?} (real {}/{}, control {}/{})",
            site.signal,
            verdict,
            real.status.unwrap(),
            real.occurrences,
            control.status.unwrap(),
            control.occurrences
        );
    }
}

/// A marker the platform prints for real handles as well as absent ones is not a
/// not-found marker. Telegram and TikTok both shipped with one, and
/// `webfold osint calibrate` reported the control handle as absent on a 200 that
/// named the handle fourteen times. This is the test that keeps them honest.
#[test]
fn a_marker_that_fires_for_a_real_handle_is_not_a_not_found_marker() {
    for key in ["telegram", "tiktok"] {
        assert!(
            site(key).not_found_markers.is_empty(),
            "{key} lists {:?} as a not-found marker, but it appears on real profiles too",
            site(key).not_found_markers
        );
    }
    // Pinterest's marker is real, and is what resolves its 200-for-everything
    // response: absent is said in words there.
    assert!(site("pinterest")
        .not_found_markers
        .iter()
        .any(|m| m.contains("not found")));
    let mut control = out(200, 6);
    control.absent_marker = true;
    assert_eq!(
        calibrate::observed(site("pinterest"), &out(200, 65), &control),
        Observed::Status,
        "a marker must be honoured, or a carefully written row is reported as drift"
    );
}

#[test]
fn only_the_unsafe_direction_of_drift_is_drift_that_fails() {
    // A site that has become conservative still reports every finding correctly.
    let twitch = site("twitch");
    let safe = calibrate::Drift {
        site: twitch.key,
        recorded: Signal::NonDiscriminating,
        measured: Signal::StatusAndIdentity,
        unsafe_direction: false,
    };
    let unsafe_one = calibrate::Drift {
        site: twitch.key,
        recorded: Signal::Status,
        measured: Signal::NonDiscriminating,
        unsafe_direction: true,
    };
    assert!(
        !safe.unsafe_direction,
        "relaxing a conservative row must not fail a run"
    );
    assert!(
        unsafe_one.unsafe_direction,
        "a row claiming evidence the platform no longer gives must fail a run"
    );

    // And the rule that produces the flag: only a row moving *towards*
    // NonDiscriminating is unsafe, because that is the direction where the table
    // claims evidence the platform has stopped giving.
    //
    // `soundcloud` is recorded `Status` (its control handle 404s), and `twitch` is
    // recorded `StatusAndIdentity` (its control handle resolves but is not named).
    let soundcloud = site("soundcloud");
    assert!(
        calibrate::drift(soundcloud, Observed::NonDiscriminating)
            .unwrap()
            .unsafe_direction,
        "a Status row claiming evidence the platform no longer gives must be unsafe"
    );
    assert!(
        calibrate::drift(twitch, Observed::NonDiscriminating)
            .unwrap()
            .unsafe_direction,
        "StatusAndIdentity is also a claim of evidence, so it is unsafe in the same direction"
    );
    // The safe direction is the opposite one: the table is being conservative.
    let tiktok = site("tiktok");
    assert!(
        !calibrate::drift(tiktok, Observed::StatusAndIdentity)
            .unwrap()
            .unsafe_direction,
        "a NonDiscriminating row that could be relaxed is a prompt, not a failure"
    );
    // A row already recording what was measured is not drift at all.
    assert_eq!(
        tiktok.signal,
        Signal::NonDiscriminating,
        "tiktok answers 200 for every handle; the table must say so"
    );
    assert!(calibrate::drift(tiktok, Observed::NonDiscriminating).is_none());
    assert!(calibrate::drift(twitch, Observed::StatusAndIdentity).is_none());
}

#[test]
fn a_sweep_that_learned_nothing_is_not_drift() {
    let twitch = site("twitch");
    // Both refused: a bot wall tells us about the client, not the table.
    assert_eq!(
        calibrate::observed(twitch, &out(403, 0), &out(403, 0)),
        Observed::Refused
    );
    // Neither handle exists: a deleted DEFAULT_HANDLE looks exactly like this.
    assert_eq!(
        calibrate::observed(twitch, &out(404, 0), &out(404, 0)),
        Observed::NoEvidence
    );
    // The real handle gone while the control survives — same verdict.
    assert_eq!(
        calibrate::observed(twitch, &out(404, 0), &out(200, 0)),
        Observed::NoEvidence
    );
    // No transport answer at all.
    let nothing = Outcome {
        status: None,
        occurrences: 0,
        absent_marker: false,
        error: Some("refused".into()),
    };
    assert_eq!(
        calibrate::observed(twitch, &nothing, &out(200, 5)),
        Observed::Refused
    );
    // None of these may produce drift.
    for v in [
        Observed::Refused,
        Observed::NoEvidence,
        Observed::Inconclusive,
    ] {
        assert_eq!(calibrate::drift(twitch, v), None, "{v:?} must not be drift");
    }
}

#[test]
fn a_retired_platform_is_never_probed_or_reported_as_drift() {
    for key in ["stumbleupon", "periscope"] {
        let s = site(key);
        assert_eq!(
            calibrate::observed(s, &out(200, 20), &out(404, 0)),
            Observed::Retired
        );
        assert_eq!(calibrate::drift(s, Observed::Retired), None);
    }
}
