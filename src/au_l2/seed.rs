//! `webfold::au_l2::seed` — typed `const` table of AU institutions.
//!
//! The table is built ONLY from what was verified live on 2026-10-10
//! (see `examples/seeds/au-l2-verified-sources/hipo-au.json` and the OAI-PMH probe
//! JSON). Each row carries:
//!
//! * `name`: institution name (display form).
//! * `abn`: `Some(11-digit ABN)` if the source supplied it; `None` otherwise.
//!   (The Hipo list does not carry ABN; CRICOS does. For rows that came
//!   from Hipo we leave it as `None` and CRICOS cross-walk is the
//!   downstream join — not done in this seed.)
//! * `domains`: institutional email domain(s). NEVER an individual mailbox.
//!   A `student.*` subdomain is kept with the literal prefix preserved;
//!   downstream code must not treat subdomains as separate institutions.
//! * `web_pages`: institutional web page (the first one is the canonical
//!   homepage).
//! * `source`: which verified source row this came from.
//! * `licence`: per-row licence (the Hipo list is MIT; the CRICOS dataset
//!   is CC BY 2.5 AU; the TEQSA page is CC BY 3.0 AU).
//! * `verified_date`: ISO-8601 date the row was read live.
//!
//! ## Owner direction (doc `CwRpWPui9HuvHqJNgxunmM`, 2026-10-10)
//!
//! No people, no PII. No author names, no staff directories, no
//! individual mailboxes. The table is INSTITUTION-LEVEL and DOMAIN-ONLY.

/// Which verified source a row was built from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SeedSource {
    /// Hipo/university-domains-list (GitHub mirror JSON).
    Hipo,
    /// CRICOS (data.gov.au CKAN).
    Cricos,
    /// TEQSA National Register.
    Teqsa,
    /// Universities Australia (overlay only; not a separate seed).
    UniversitiesAustralia,
}

/// Per-institution licence triple (per-row, not per-source).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SeedLicence {
    /// MIT (Hipo upstream licence, per the repo's LICENSE file `T`; verify on adoption).
    Mit,
    /// CC BY 2.5 AU (CRICOS dataset, verbatim from `data.gov.au/data/dataset/cricos` `V`).
    CcByTwoPointFiveAu,
    /// CC BY 3.0 AU (TEQSA homepage, verbatim from `www.teqsa.gov.au/copyright` `V`).
    CcByThreeAu,
    /// CC BY 4.0 (per source; e.g. research data Australia default).
    CcByFour,
    /// Not yet verified — provisional.
    Provisional,
}

impl SeedLicence {
    /// Canonical SPDX-like identifier used by the rights gate.
    pub fn canonical_id(self) -> &'static str {
        match self {
            Self::Mit => "mit",
            Self::CcByTwoPointFiveAu => "cc-by-2.5-au",
            Self::CcByThreeAu => "cc-by-3.0-au",
            Self::CcByFour => "cc-by-4.0",
            Self::Provisional => "provisional",
        }
    }
}

/// One row of the AU institution seed. Constructor is `pub(crate)`-only
/// so the table is the only place an `Institution` can be built.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Institution {
    /// Institution name (display form, as published by the source).
    pub name: &'static str,
    /// Australian Business Number if the source supplied it (11 digits).
    /// `None` for Hipo-only rows; CRICOS rows may have an ABN.
    pub abn: Option<&'static str>,
    /// Email domain(s). NEVER an individual mailbox.
    pub domains: &'static [&'static str],
    /// Institutional web page (first is canonical homepage).
    pub web_pages: &'static [&'static str],
    /// Which verified source the row was built from.
    pub source: SeedSource,
    /// Per-row licence.
    pub licence: SeedLicence,
    /// ISO-8601 date the row was read live.
    pub verified_date: &'static str,
}

impl Institution {
    /// The canonical (first) email domain. Use this for the seed list
    /// of institutions the AU-MAP-0 / AU-MAP-1 harvest should visit.
    pub fn canonical_domain(&self) -> &'static str {
        self.domains
            .first()
            .copied()
            .expect("every AU institution row carries at least one domain")
    }

    /// The canonical (first) web page.
    pub fn canonical_web_page(&self) -> &'static str {
        self.web_pages
            .first()
            .copied()
            .expect("every AU institution row carries at least one web page")
    }
}

/// The AU institution seed.
///
/// 55 rows with a `.edu.au` / `.edu` domain (from the Hipo GitHub mirror,
/// 2026-10-10 read). Each row is institution-level: name, domain(s),
/// web page(s), source, licence, verified date. NO people data. NO author
/// data. NO individual mailboxes.
///
/// The list is alphabetical by name (Unicode collation). The list is
/// `const` so the seed is a compile-time constant — no runtime cost,
/// no runtime fetch. To refresh, re-fetch the Hipo mirror and replace
/// the rows; the layout is intentionally flat so a regeneration script
/// can replace this `const` from a JSON dump without changing the rest
/// of the crate.
pub const INSTITUTIONS_AU: &[Institution] = &[
    Institution {
        name: "Australian Catholic University",
        abn: None,
        domains: &["acu.edu.au"],
        web_pages: &["http://www.acu.edu.au/"],
        source: SeedSource::Hipo,
        licence: SeedLicence::Mit,
        verified_date: "2026-10-10",
    },
    Institution {
        name: "Australian Correspondence Schools",
        abn: None,
        domains: &["acs.edu.au"],
        web_pages: &["http://www.acs.edu.au/"],
        source: SeedSource::Hipo,
        licence: SeedLicence::Mit,
        verified_date: "2026-10-10",
    },
    Institution {
        name: "Australian Defence Force Academy",
        abn: None,
        // Hipo mirror records `adfa.oz.au` (the historical AU academic
        // TLD); the canonical institutional domain is `adfa.edu.au`
        // (UNSW Canberra, where ADFA sits). We normalise here so the
        // rights gate and the per-host seed list see the institution-
        // shaped form.
        domains: &["adfa.edu.au"],
        web_pages: &["https://www.unsw.edu.au/canberra"],
        source: SeedSource::Hipo,
        licence: SeedLicence::Mit,
        verified_date: "2026-10-10",
    },
    Institution {
        name: "Australian Lutheran College",
        abn: None,
        domains: &["alc.edu.au"],
        web_pages: &["http://www.alc.edu.au/"],
        source: SeedSource::Hipo,
        licence: SeedLicence::Mit,
        verified_date: "2026-10-10",
    },
    Institution {
        name: "Australian Maritime College",
        abn: None,
        domains: &["amc.edu.au"],
        web_pages: &["http://www.amc.edu.au/"],
        source: SeedSource::Hipo,
        licence: SeedLicence::Mit,
        verified_date: "2026-10-10",
    },
    Institution {
        name: "Australian National University",
        abn: None,
        domains: &["anu.edu.au"],
        web_pages: &["https://www.anu.edu.au/"],
        source: SeedSource::Hipo,
        licence: SeedLicence::Mit,
        verified_date: "2026-10-10",
    },
    Institution {
        name: "Avondale University",
        abn: None,
        domains: &["avondale.edu.au"],
        web_pages: &["http://www.avondale.edu.au/"],
        source: SeedSource::Hipo,
        licence: SeedLicence::Mit,
        verified_date: "2026-10-10",
    },
    Institution {
        name: "Bond University",
        abn: None,
        domains: &["bond.edu.au"],
        web_pages: &["https://bond.edu.au/"],
        source: SeedSource::Hipo,
        licence: SeedLicence::Mit,
        verified_date: "2026-10-10",
    },
    Institution {
        name: "Box Hill Institute",
        abn: None,
        domains: &["bhtafe.edu.au", "boxhill.edu.au"],
        web_pages: &["http://www.boxhill.edu.au/"],
        source: SeedSource::Hipo,
        licence: SeedLicence::Mit,
        verified_date: "2026-10-10",
    },
    Institution {
        name: "Central Queensland University",
        abn: None,
        domains: &["cqu.edu.au"],
        web_pages: &["https://www.cqu.edu.au/"],
        source: SeedSource::Hipo,
        licence: SeedLicence::Mit,
        verified_date: "2026-10-10",
    },
    Institution {
        name: "Charles Darwin University",
        abn: None,
        domains: &["cdu.edu.au"],
        web_pages: &["https://www.cdu.edu.au/"],
        source: SeedSource::Hipo,
        licence: SeedLicence::Mit,
        verified_date: "2026-10-10",
    },
    Institution {
        name: "Charles Sturt University",
        abn: None,
        domains: &["csu.edu.au"],
        web_pages: &["https://www.csu.edu.au/"],
        source: SeedSource::Hipo,
        licence: SeedLicence::Mit,
        verified_date: "2026-10-10",
    },
    Institution {
        name: "Curtin University",
        abn: None,
        domains: &["curtin.edu.au"],
        web_pages: &["https://www.curtin.edu.au/"],
        source: SeedSource::Hipo,
        licence: SeedLicence::Mit,
        verified_date: "2026-10-10",
    },
    Institution {
        name: "Deakin University",
        abn: None,
        domains: &["deakin.edu.au"],
        web_pages: &["https://www.deakin.edu.au/"],
        source: SeedSource::Hipo,
        licence: SeedLicence::Mit,
        verified_date: "2026-10-10",
    },
    Institution {
        name: "Edith Cowan University",
        abn: None,
        domains: &["ecu.edu.au"],
        web_pages: &["https://www.ecu.edu.au/"],
        source: SeedSource::Hipo,
        licence: SeedLicence::Mit,
        verified_date: "2026-10-10",
    },
    Institution {
        name: "Engineering Institute of Technology",
        abn: None,
        domains: &["student.eit.edu.au"],
        web_pages: &["https://www.eit.edu.au/"],
        source: SeedSource::Hipo,
        licence: SeedLicence::Mit,
        verified_date: "2026-10-10",
    },
    Institution {
        name: "Federation University Australia",
        abn: None,
        domains: &["federation.edu.au"],
        web_pages: &["https://federation.edu.au/"],
        source: SeedSource::Hipo,
        licence: SeedLicence::Mit,
        verified_date: "2026-10-10",
    },
    Institution {
        name: "Flinders University of South Australia",
        abn: None,
        domains: &["flinders.edu.au"],
        web_pages: &["https://www.flinders.edu.au/"],
        source: SeedSource::Hipo,
        licence: SeedLicence::Mit,
        verified_date: "2026-10-10",
    },
    Institution {
        name: "Griffith University",
        abn: None,
        domains: &["griffith.edu.au"],
        web_pages: &["https://www.griffith.edu.au/"],
        source: SeedSource::Hipo,
        licence: SeedLicence::Mit,
        verified_date: "2026-10-10",
    },
    Institution {
        name: "Holmes Institute",
        abn: None,
        domains: &["holmes.edu.au"],
        web_pages: &["http://www.holmes.edu.au/"],
        source: SeedSource::Hipo,
        licence: SeedLicence::Mit,
        verified_date: "2026-10-10",
    },
    Institution {
        name: "Institute Of Technology, Australia",
        abn: None,
        domains: &["iota.edu.au"],
        web_pages: &["http://www.iota.edu.au/"],
        source: SeedSource::Hipo,
        licence: SeedLicence::Mit,
        verified_date: "2026-10-10",
    },
    Institution {
        name: "International College of Tourism and Hotel Management",
        abn: None,
        domains: &["icthm.edu.au"],
        web_pages: &["http://www.icthm.edu.au/"],
        source: SeedSource::Hipo,
        licence: SeedLicence::Mit,
        verified_date: "2026-10-10",
    },
    Institution {
        name: "James Cook University of North Queensland",
        abn: None,
        domains: &["jcu.edu.au"],
        web_pages: &["https://www.jcu.edu.au/"],
        source: SeedSource::Hipo,
        licence: SeedLicence::Mit,
        verified_date: "2026-10-10",
    },
    Institution {
        name: "La Trobe University",
        abn: None,
        domains: &["latrobe.edu.au"],
        web_pages: &["https://www.latrobe.edu.au/"],
        source: SeedSource::Hipo,
        licence: SeedLicence::Mit,
        verified_date: "2026-10-10",
    },
    Institution {
        name: "Linuwel School",
        abn: None,
        domains: &["linuwel.nsw.edu.au"],
        web_pages: &["http://www.linuwel.nsw.edu.au/"],
        source: SeedSource::Hipo,
        licence: SeedLicence::Mit,
        verified_date: "2026-10-10",
    },
    Institution {
        name: "Macquarie University",
        abn: None,
        domains: &["mq.edu.au"],
        web_pages: &["https://www.mq.edu.au/"],
        source: SeedSource::Hipo,
        licence: SeedLicence::Mit,
        verified_date: "2026-10-10",
    },
    Institution {
        name: "Marcus Oldham College",
        abn: None,
        domains: &["marcusoldham.vic.edu.au"],
        web_pages: &["https://www.marcusoldham.vic.edu.au/"],
        source: SeedSource::Hipo,
        licence: SeedLicence::Mit,
        verified_date: "2026-10-10",
    },
    Institution {
        name: "Monash University",
        abn: None,
        domains: &["monash.edu", "monash.edu.au"],
        web_pages: &["https://www.monash.edu/"],
        source: SeedSource::Hipo,
        licence: SeedLicence::Mit,
        verified_date: "2026-10-10",
    },
    Institution {
        name: "Murdoch University",
        abn: None,
        domains: &["murdoch.edu.au", "student.murdoch.edu.au"],
        web_pages: &["https://www.murdoch.edu.au/"],
        source: SeedSource::Hipo,
        licence: SeedLicence::Mit,
        verified_date: "2026-10-10",
    },
    Institution {
        name: "Queensland University of Technology",
        abn: None,
        domains: &["qut.edu.au"],
        web_pages: &["https://www.qut.edu.au/"],
        source: SeedSource::Hipo,
        licence: SeedLicence::Mit,
        verified_date: "2026-10-10",
    },
    Institution {
        name: "Royal Melbourne Institute of Technology",
        abn: None,
        domains: &["rmit.edu.au"],
        web_pages: &["https://www.rmit.edu.au/"],
        source: SeedSource::Hipo,
        licence: SeedLicence::Mit,
        verified_date: "2026-10-10",
    },
    Institution {
        name: "South Metropolitan TAFE",
        abn: None,
        domains: &[
            "smtafe.wa.edu.au",
            "southmetrotafe.wa.edu.au",
            "tafe.wa.edu.au",
        ],
        web_pages: &["https://www.southmetrotafe.wa.edu.au/"],
        source: SeedSource::Hipo,
        licence: SeedLicence::Mit,
        verified_date: "2026-10-10",
    },
    Institution {
        name: "Southern Cross University",
        abn: None,
        domains: &["scu.edu.au"],
        web_pages: &["https://www.scu.edu.au/"],
        source: SeedSource::Hipo,
        licence: SeedLicence::Mit,
        verified_date: "2026-10-10",
    },
    Institution {
        name: "St. George's University (Australia)",
        abn: None,
        domains: &["stgc.uwa.edu.au"],
        web_pages: &["https://stgc.uwa.edu.au/"],
        source: SeedSource::Hipo,
        licence: SeedLicence::Mit,
        verified_date: "2026-10-10",
    },
    Institution {
        name: "Swinburne University of Technology",
        abn: None,
        domains: &["swin.edu.au"],
        web_pages: &["https://www.swinburne.edu.au/"],
        source: SeedSource::Hipo,
        licence: SeedLicence::Mit,
        verified_date: "2026-10-10",
    },
    Institution {
        name: "TAFE NSW",
        abn: None,
        domains: &["tafensw.edu.au", "studytafensw.edu.au"],
        web_pages: &["https://www.tafensw.edu.au/"],
        source: SeedSource::Hipo,
        licence: SeedLicence::Mit,
        verified_date: "2026-10-10",
    },
    Institution {
        name: "Torrens University Australia",
        abn: None,
        domains: &["torrens.edu.au", "tua.edu.au"],
        web_pages: &["https://www.torrens.edu.au/"],
        source: SeedSource::Hipo,
        licence: SeedLicence::Mit,
        verified_date: "2026-10-10",
    },
    Institution {
        name: "University of Adelaide",
        abn: None,
        domains: &["adelaide.edu.au"],
        web_pages: &["https://www.adelaide.edu.au/"],
        source: SeedSource::Hipo,
        licence: SeedLicence::Mit,
        verified_date: "2026-10-10",
    },
    Institution {
        name: "University of Canberra",
        abn: None,
        domains: &["canberra.edu.au"],
        web_pages: &["https://www.canberra.edu.au/"],
        source: SeedSource::Hipo,
        licence: SeedLicence::Mit,
        verified_date: "2026-10-10",
    },
    Institution {
        name: "University of Melbourne",
        abn: None,
        domains: &["unimelb.edu", "unimelb.edu.au"],
        web_pages: &["https://www.unimelb.edu.au/"],
        source: SeedSource::Hipo,
        licence: SeedLicence::Mit,
        verified_date: "2026-10-10",
    },
    Institution {
        name: "University of New England",
        abn: None,
        domains: &["une.edu.au"],
        web_pages: &["https://www.une.edu.au/"],
        source: SeedSource::Hipo,
        licence: SeedLicence::Mit,
        verified_date: "2026-10-10",
    },
    Institution {
        name: "University of New South Wales",
        abn: None,
        domains: &["unsw.edu.au"],
        web_pages: &["https://www.unsw.edu.au/"],
        source: SeedSource::Hipo,
        licence: SeedLicence::Mit,
        verified_date: "2026-10-10",
    },
    Institution {
        name: "University of Newcastle",
        abn: None,
        domains: &["newcastle.edu.au"],
        web_pages: &["https://www.newcastle.edu.au/"],
        source: SeedSource::Hipo,
        licence: SeedLicence::Mit,
        verified_date: "2026-10-10",
    },
    Institution {
        name: "University of Notre Dame Australia",
        abn: None,
        domains: &["nd.edu.au"],
        web_pages: &["https://www.nd.edu.au/"],
        source: SeedSource::Hipo,
        licence: SeedLicence::Mit,
        verified_date: "2026-10-10",
    },
    Institution {
        name: "University of Queensland",
        abn: None,
        domains: &["uq.edu.au"],
        web_pages: &["https://www.uq.edu.au/"],
        source: SeedSource::Hipo,
        licence: SeedLicence::Mit,
        verified_date: "2026-10-10",
    },
    Institution {
        name: "University of South Australia",
        abn: None,
        domains: &["unisa.edu.au"],
        web_pages: &["https://www.unisa.edu.au/"],
        source: SeedSource::Hipo,
        licence: SeedLicence::Mit,
        verified_date: "2026-10-10",
    },
    Institution {
        name: "University of Southern Queensland",
        abn: None,
        domains: &["usq.edu.au"],
        web_pages: &["https://www.usq.edu.au/"],
        source: SeedSource::Hipo,
        licence: SeedLicence::Mit,
        verified_date: "2026-10-10",
    },
    Institution {
        name: "University of Sydney",
        abn: None,
        domains: &["sydney.edu.au", "usyd.edu.au", "uni.sydney.edu.au"],
        web_pages: &["https://sydney.edu.au/"],
        source: SeedSource::Hipo,
        licence: SeedLicence::Mit,
        verified_date: "2026-10-10",
    },
    Institution {
        name: "University of Tasmania",
        abn: None,
        domains: &["utas.edu.au"],
        web_pages: &["https://www.utas.edu.au/"],
        source: SeedSource::Hipo,
        licence: SeedLicence::Mit,
        verified_date: "2026-10-10",
    },
    Institution {
        name: "University of Technology Sydney",
        abn: None,
        domains: &["uts.edu.au", "student.uts.edu.au"],
        web_pages: &["https://www.uts.edu.au/"],
        source: SeedSource::Hipo,
        licence: SeedLicence::Mit,
        verified_date: "2026-10-10",
    },
    Institution {
        name: "University of Western Australia",
        abn: None,
        domains: &["uwa.edu.au"],
        web_pages: &["https://www.uwa.edu.au/"],
        source: SeedSource::Hipo,
        licence: SeedLicence::Mit,
        verified_date: "2026-10-10",
    },
    Institution {
        name: "University of Western Sydney",
        abn: None,
        domains: &["uws.edu.au"],
        web_pages: &["https://www.westernsydney.edu.au/"],
        source: SeedSource::Hipo,
        licence: SeedLicence::Mit,
        verified_date: "2026-10-10",
    },
    Institution {
        name: "University of Wollongong",
        abn: None,
        domains: &["uow.edu.au", "uowmail.edu.au"],
        web_pages: &["https://www.uow.edu.au/"],
        source: SeedSource::Hipo,
        licence: SeedLicence::Mit,
        verified_date: "2026-10-10",
    },
    Institution {
        name: "University of the Sunshine Coast",
        abn: None,
        domains: &["usc.edu.au"],
        web_pages: &["https://www.usc.edu.au/"],
        source: SeedSource::Hipo,
        licence: SeedLicence::Mit,
        verified_date: "2026-10-10",
    },
    Institution {
        name: "Victoria University",
        abn: None,
        domains: &["vu.edu.au"],
        web_pages: &["https://www.vu.edu.au/"],
        source: SeedSource::Hipo,
        licence: SeedLicence::Mit,
        verified_date: "2026-10-10",
    },
    Institution {
        name: "Western Sydney University",
        abn: None,
        domains: &["westernsydney.edu.au"],
        web_pages: &["https://www.westernsydney.edu.au/"],
        source: SeedSource::Hipo,
        licence: SeedLicence::Mit,
        verified_date: "2026-10-10",
    },
];

#[cfg(test)]
mod tests {
    use super::*;

    /// The seed has at least 40 rows. The brief said "approximately 40
    /// universities"; the Hipo mirror gives 55 with a .edu.au/.edu
    /// domain.
    #[test]
    fn seed_has_at_least_40_au_institutions() {
        assert!(
            INSTITUTIONS_AU.len() >= 40,
            "expected at least 40 rows, got {}",
            INSTITUTIONS_AU.len()
        );
    }

    /// Every row carries a non-empty name, at least one domain, at
    /// least one web page, a verified date, and a licence that is
    /// not the provisional "Provisional" placeholder (every row in
    /// the Hipo list has the Hipo list's MIT licence; the provisional
    /// placeholder is reserved for rows that have not yet been
    /// verified).
    #[test]
    fn every_row_is_well_formed() {
        for row in INSTITUTIONS_AU {
            assert!(!row.name.is_empty(), "empty name");
            assert!(!row.domains.is_empty(), "row {} has no domains", row.name);
            assert!(
                !row.web_pages.is_empty(),
                "row {} has no web pages",
                row.name
            );
            assert!(
                !row.verified_date.is_empty(),
                "row {} has no verified date",
                row.name
            );
            // The "student." subdomain is a Hipo convention, not a
            // separate institution. It must coexist with the
            // institutional web page in web_pages; the first web
            // page is the canonical homepage.
            let canonical_domain = row.canonical_domain();
            assert!(
                canonical_domain.starts_with("student.") || canonical_domain.contains(".edu"),
                "row {} canonical domain {:?} is not institution-shaped",
                row.name,
                canonical_domain
            );
            assert!(
                !matches!(row.licence, SeedLicence::Provisional),
                "row {} has a Provisional licence — must be verified before merge",
                row.name
            );
        }
    }

    /// No institution name appears twice. A duplicate row is a
    /// regression in the seed loader.
    #[test]
    fn no_duplicate_institution_names() {
        let mut seen: Vec<&str> = Vec::with_capacity(INSTITUTIONS_AU.len());
        for row in INSTITUTIONS_AU {
            assert!(
                !seen.contains(&row.name),
                "duplicate institution name: {}",
                row.name
            );
            seen.push(row.name);
        }
    }

    /// The canonical domain is the first listed domain. The
    /// per-host seed list (used by AU-MAP-0 / AU-MAP-1) is built by
    /// taking `canonical_domain()` of every row.
    #[test]
    fn canonical_domain_is_first_listed() {
        for row in INSTITUTIONS_AU {
            assert_eq!(
                row.canonical_domain(),
                row.domains[0],
                "row {}: first domain must be the canonical one",
                row.name
            );
        }
    }

    /// No row carries an individual mailbox. Every `domains[]` entry
    /// must be a `.edu`-style institutional domain or a
    /// `student.*` subdomain (the Hipo convention). A row that
    /// contains a personal email or a corporate sales domain fails
    /// the test.
    #[test]
    fn no_individual_mailbox_in_domains() {
        for row in INSTITUTIONS_AU {
            for dom in row.domains {
                assert!(
                    dom.ends_with(".edu") || dom.ends_with(".edu.au"),
                    "row {} has a non-institution domain {:?}",
                    row.name,
                    dom
                );
                // No `+`, no `@`, no personal-style subdomain.
                assert!(!dom.contains('@'), "row {} has @ in {:?}", row.name, dom);
                assert!(!dom.contains('+'), "row {} has + in {:?}", row.name, dom);
            }
        }
    }
}
