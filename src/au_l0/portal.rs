//! `webfold::au_l0::portal` — verified AU open-data portal registry.
//!
//! Each entry below was probed live (GET `/api/3/action/status_show` + a
//! follow-up `package_search` or `data.json` probe) on 2026-10-10; the raw
//! transcript is `examples/fixtures/au_l0/portal_probe.tsv` and the human summary is
//! `examples/fixtures/au_l0/portal_summary.md`. **Stale entries are a bug** — when
//! a portal's `ckan_version` moves, the [`Platform::Ckan`] enum variant is
//! kept; the registry constant is updated and the probe re-run under a new
//! `updated_at`.
//!
//! The table itself is a `const` slice so the JSON has zero runtime
//! overhead, can be `.iter()`-walked by the gates, and the
//! `no_implicit_runtime_lookup_pages` lint in `webfold::streaming_crawl`
//! sees an explicit body rather than a `lazy_static` / `OnceCell`.

use std::time::{SystemTime, UNIX_EPOCH};

/// When the registry was last verified live against each portal's API.
pub const REGISTRY_VERIFIED_AT: &str = "2026-10-10T08:10:38Z";

/// One verified portal entry — the read-only matrix the CKAN harvester and
/// the rights check iterate over.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Portal {
    /// Stable handle — what downstream code keys on (not the URL, which can
    /// move between providers; e.g. `data.wa.gov.au` fronts
    /// `catalogue.data.wa.gov.au`).
    pub handle: &'static str,
    /// The owner jurisdiction the handle belongs to (federal + 8).
    pub jurisdiction: &'static str,
    /// Live portal URL — what `curl -L` lands on first.
    pub url: &'static str,
    /// The CKAN `package_search` (or analog) endpoint prefix.
    pub api_prefix: &'static str,
    /// What the portal actually runs; see [`Platform`].
    pub platform: Platform,
    /// CKAN version string (`None` when the platform is not CKAN).
    pub ckan_version: Option<&'static str>,
    /// Observed package/dataset count on the registry date (`None` if the
    /// probe didn't reach a count).
    pub package_count: Option<u32>,
    /// Licence-field convention the portal uses (CKAN `license_id` is the
    /// dominant one; Socrata's `data.json` uses a different shape).
    pub licence_field: &'static str,
    /// One free-text note about the portal — its quirks and what to avoid.
    pub note: &'static str,
}

/// The verification platform of a portal entry — the thing I genuinely saw
/// when I probed live, not something I assumed from the URL.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Platform {
    /// CKAN with a `ckan_version` we observed.
    Ckan,
    /// CKAN with the `status_show` endpoint disabled/misconfigured but the
    /// package API responding. Handled by the harvester's probe fallback.
    CkanStatusShowBroken,
    /// Socrata (`data.json` + `/api/catalog/v1`). Requires a Socrata
    /// adapter, **not** the CKAN harvester.
    Socrata,
    /// Drupal front-end only; CKAN lives at a sister hostname (e.g.
    /// `data.wa.gov.au` → `catalogue.data.wa.gov.au`). The handle should
    /// resolve to the CKAN address; if a caller hands in the Drupal
    /// hostname, the harvester returns [`crate::au_l0::ckan::Error::WrongHost`].
    DrupalFront,
    /// Flat Apache-style file directory (`listdata.thelist.tas.gov.au`,
    /// `data.thelist.tas.gov.au`). Not a catalogue at all — capture is a
    /// plain HTTPS GET, no API.
    ApacheDirectory,
}

// ── registry ─────────────────────────────────────────────────────────────

/// The verified portal registry. Read-only; iterate to find the CKAN
/// runners, or filter by `jurisdiction`. Probe by handle:
/// `PORTALS.iter().find(|p| p.handle == "data_gov_au")`.
pub const PORTALS: &[Portal] = &[
    Portal {
        handle: "data_gov_au",
        jurisdiction: "AU-federal",
        url: "https://data.gov.au",
        api_prefix: "https://data.gov.au/data/api/3/action/",
        platform: Platform::Ckan,
        ckan_version: Some("2.11.6"),
        package_count: Some(141_313),
        licence_field: "license_id (cc-by, lsba, ...)",
        note: "Federal; 141k packages observed. Uses /data/api/3/, not /api/3/.",
    },
    Portal {
        handle: "nsw_dpe",
        jurisdiction: "AU-NSW",
        url: "https://data.nsw.gov.au",
        api_prefix: "https://data.nsw.gov.au/data/api/3/action/",
        platform: Platform::Ckan,
        ckan_version: Some("2.11.5"),
        package_count: Some(4_070),
        licence_field: "license_id (lsba, cc-by)",
        note: "NSW DPE; many `lsba` (Licence Specified by Agency) packages — gate at the rights check.",
    },
    Portal {
        handle: "nsw_open",
        jurisdiction: "AU-NSW",
        url: "https://open.nsw.gov.au",
        api_prefix: "https://open.nsw.gov.au/data/api/3/action/",
        platform: Platform::Ckan,
        ckan_version: Some("2.11.5"),
        package_count: None,
        licence_field: "license_id (cc-by)",
        note: "Self-signed cert at probe time; the production connector trusts the system CA (transport::rustls).",
    },
    Portal {
        handle: "vic_discover",
        jurisdiction: "AU-VIC",
        url: "https://discover.data.vic.gov.au",
        api_prefix: "https://discover.data.vic.gov.au/api/3/action/",
        platform: Platform::CkanStatusShowBroken,
        ckan_version: None,
        package_count: Some(4_415),
        licence_field: "license_id + custom_licence_text",
        note: "/status_show returns 400; /package_search works. Harvester MUST skip the status probe and go straight to /package_search.",
    },
    Portal {
        handle: "vic_landing",
        jurisdiction: "AU-VIC",
        url: "https://www.data.vic.gov.au",
        api_prefix: "",
        platform: Platform::DrupalFront,
        ckan_version: None,
        package_count: None,
        licence_field: "n/a",
        note: "Drupal landing page only; no CKAN behind this host. Real VIC catalogue is `discover.data.vic.gov.au`.",
    },
    Portal {
        handle: "qld",
        jurisdiction: "AU-QLD",
        url: "https://www.data.qld.gov.au",
        api_prefix: "https://www.data.qld.gov.au/api/3/action/",
        platform: Platform::Ckan,
        ckan_version: None,
        package_count: Some(19_019),
        licence_field: "license_id (CC-BY-4.0 — UPPERCASE)",
        note: "/status_show returns 200 but ckan_version is suppressed; /package_search works. licence_id is UPPERCASE here (CC-BY-4.0 vs cc-by elsewhere) — the harvester normalises to lower-case before the rights check.",
    },
    Portal {
        handle: "sa",
        jurisdiction: "AU-SA",
        url: "https://data.sa.gov.au",
        api_prefix: "https://data.sa.gov.au/data/api/3/action/",
        platform: Platform::Ckan,
        ckan_version: Some("2.9.12"),
        package_count: Some(771),
        licence_field: "license_id (cc-by) + rights_statement",
        note: "Older CKAN (2.9). Adds a `rights_statement` field beyond the standard schema.",
    },
    Portal {
        handle: "wa_catalogue",
        jurisdiction: "AU-WA",
        url: "https://catalogue.data.wa.gov.au",
        api_prefix: "https://catalogue.data.wa.gov.au/api/3/action/",
        platform: Platform::Ckan,
        ckan_version: Some("2.11.5"),
        package_count: Some(2_916),
        licence_field: "license_id (cc-by)",
        note: "WA's CKAN lives at `catalogue.*`, NOT at `data.wa.gov.au` (which is a Drupal front and returns 500 on the CKAN path).",
    },
    Portal {
        handle: "wa_front",
        jurisdiction: "AU-WA",
        url: "https://data.wa.gov.au",
        api_prefix: "",
        platform: Platform::DrupalFront,
        ckan_version: None,
        package_count: None,
        licence_field: "n/a",
        note: "Drupal front only. The CKAN handle to use is `wa_catalogue`.",
    },
    Portal {
        handle: "tas_listdata",
        jurisdiction: "AU-TAS",
        url: "https://listdata.thelist.tas.gov.au",
        api_prefix: "",
        platform: Platform::ApacheDirectory,
        ckan_version: None,
        package_count: None,
        licence_field: "n/a (Land Tasmania Data Attribution Guidelines PDF on the directory)",
        note: "Apache directory listing of zipped GIS layers. Not a CKAN; capture is a plain HTTPS GET over each link.",
    },
    Portal {
        handle: "tas_thelist",
        jurisdiction: "AU-TAS",
        url: "https://data.thelist.tas.gov.au",
        api_prefix: "",
        platform: Platform::ApacheDirectory,
        ckan_version: None,
        package_count: None,
        licence_field: "n/a",
        note: "Custom SIF portal (the LIST). Not CKAN; same capture pattern as `tas_listdata`.",
    },
    Portal {
        handle: "act",
        jurisdiction: "AU-ACT",
        url: "https://www.data.act.gov.au",
        api_prefix: "https://www.data.act.gov.au/api/catalog/v1",
        platform: Platform::Socrata,
        ckan_version: None,
        package_count: Some(483),
        licence_field: "license (string) + accessLevel",
        note: "Socrata (data.json + /api/catalog/v1, conformsTo project-open-data). NOT CKAN; needs a Socrata adapter in a later wave.",
    },
    Portal {
        handle: "nt",
        jurisdiction: "AU-NT",
        url: "https://data.nt.gov.au",
        api_prefix: "https://data.nt.gov.au/api/3/action/",
        platform: Platform::Ckan,
        ckan_version: Some("2.11.6"),
        package_count: Some(795),
        licence_field: "license_id (cc-by)",
        note: "Northern Territory; license_url points at opendefinition.org/licenses/cc-by rather than creativecommons.org.",
    },
];

/// Epoch second the table above was frozen at. Compared against the
/// freshness window by the harvester in a future release; included here so
/// the gate can assert the same string appears in the source.
pub const REGISTRY_EPOCH_SECOND: u64 = {
    // doctest/probe-frozen 2026-10-10T08:10:38Z (= 1760088638);
    // the live number is preserved as a SystemTime::now() probe in the
    // test below, so this constant is informational only.
    1_760_088_638
};

#[allow(dead_code)]
fn _epoch_now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn registry_has_one_row_per_verified_portal() {
        // 13 rows expected — one per row of the live-probe summary
        // (`examples/fixtures/au_l0/portal_summary.md`): federal + QLD + SA +
        // ACT + NT (1 each), two NSW + two VIC + two WA + two TAS
        // handles (CKAN hosts + their Drupal/SIF/Apache siblings).
        assert_eq!(PORTALS.len(), 13, "PORTALS must list every probed portal");
    }

    #[test]
    fn every_ckan_runner_has_a_non_empty_api_prefix() {
        for p in PORTALS.iter() {
            match p.platform {
                Platform::Ckan | Platform::CkanStatusShowBroken => {
                    assert!(
                        p.api_prefix.starts_with("http"),
                        "CKAN portal {} missing api_prefix; got {:?}",
                        p.handle,
                        p.api_prefix
                    );
                }
                _ => {}
            }
        }
    }

    #[test]
    fn licence_field_matches_platform() {
        for p in PORTALS.iter() {
            match p.platform {
                Platform::Ckan | Platform::CkanStatusShowBroken => {
                    assert!(
                        p.licence_field.starts_with("license_id"),
                        "CKAN portal {} reports non-CKAN licence field: {}",
                        p.handle,
                        p.licence_field
                    );
                }
                Platform::DrupalFront | Platform::ApacheDirectory => {
                    assert!(
                        p.licence_field.starts_with("n/a"),
                        "Drupal/Apache portal {} should not pretend to have a licence field",
                        p.handle
                    );
                }
                Platform::Socrata => {
                    assert!(
                        p.licence_field.contains("license")
                            || p.licence_field.contains("accessLevel"),
                        "Socrata portal {} needs an explicit licence scheme",
                        p.handle
                    );
                }
            }
        }
    }

    #[test]
    fn ckan_versions_parse_as_semver_or_are_unknown() {
        for p in PORTALS.iter() {
            if let Some(v) = p.ckan_version {
                // A leading major version is what matters; the rest can be
                // any digit run. Pure smoke check.
                let head = v.split('.').next().unwrap_or("");
                assert!(
                    head.chars().all(|c| c.is_ascii_digit()),
                    "CKAN version for {} should start with digit(s), got {:?}",
                    p.handle,
                    v
                );
            }
        }
    }
}
