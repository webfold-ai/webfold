//! Numbering-plan data — the country calling codes webfold can answer for.
//!
//! ## Why this table is bounded, and why that is stated rather than hidden
//!
//! GhostTrack gets its region, carrier and geocoder fields from the Python
//! `phonenumbers` package, which ships libphonenumber's complete metadata: every
//! one of the ~246 assigned country calling codes, with per-region national
//! number lengths, mobile/fixed-line/toll-free/premium prefix patterns and
//! carrier prefix records.
//!
//! That corpus is not reproducible here and this table does not pretend to be it.
//! What is in it is a hand-checked subset: [`REGIONS`] below, and nothing else.
//! [`region_coverage`] reports the size of that subset, and the face reports a
//! calling code with no entry as [`webfold::osint::phone::RegionSupport::Unencoded`]
//! rather than guessing a length range. A wrong "this is a valid German number"
//! is worse than an honest "no plan on file for +49's sub-range".
//!
//! So the rule throughout this module: **encoded data is asserted, absent data is
//! `None`.** [`super::phone::NumberType`] has an explicit [`NumberType::Unknown`]
//! for the same reason — most of the world encodes a mobile prefix range but no
//! complete fixed-line range, and a partial fixed-line list would misclassify every
//! number it fails to match.
//!
//! Fields are as libphonenumber names them, so the correspondence is checkable
//! against upstream rather than invented here.

/// One country calling code's numbering plan.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Region {
    /// E.164 country calling code, without the `+`.
    pub cc: u16,
    /// ISO 3166-1 alpha-2 region code. The one exception is NANP, which spans
    /// `US` and `CA` under a single code; that entry uses `US` and says so in
    /// [`Region::name`].
    pub iso: &'static str,
    /// Human-readable name. Not a unique key — [`Region::iso`] is, per calling code.
    pub name: &'static str,
    /// The national trunk prefix, dialled domestically but NOT part of the
    /// national significant number. Empty where a country has no such prefix
    /// (Spain, Italy, Portugal, Denmark, and others).
    pub national_prefix: &'static str,
    /// Permitted lengths of the national significant number, in digits. This is
    /// the whole basis of `is_possible`; libphonenumber's own test is length
    /// plus a per-region pattern, and the pattern half is what this table omits.
    pub nsn_len: &'static [u8],
    /// Leading-digit prefixes that make a number mobile.
    pub mobile: &'static [&'static str],
    /// Leading-digit prefixes that make a number a fixed line. Empty means
    /// "not enumerated", which reads as [`super::phone::NumberType::Unknown`] —
    /// never as "not mobile".
    pub fixed: &'static [&'static str],
    /// Leading-digit prefixes that make a number toll-free.
    pub toll_free: &'static [&'static str],
    /// Leading-digit prefixes that make a number premium-rate.
    pub premium: &'static [&'static str],
    /// Leading-digit prefixes that are acceptable when no type list matches —
    /// the "some kind of valid subscriber number" fallback. NANP is the case
    /// that needs it: libphonenumber classifies US/CA numbers by *area code*,
    /// not by leading digit, so no prefix pattern applies and the answer is
    /// simply "10 digits that do not begin 0 or 1".
    pub general: &'static [&'static str],
    /// IANA timezones the country spans.
    ///
    /// **Country-level, not prefix-level.** libphonenumber resolves a number to
    /// the timezone of its *area*; a US number gets `America/Denver` because its
    /// area code says so. This list is the union for the whole country, so a
    /// caller gets "somewhere in the US" where GhostTrack got a city. The field
    /// is named and documented for that reason — see [`super::phone::PhoneInfo`].
    pub timezones: &'static [&'static str],
}

// Two rules rather than one optional arm: an optional `$(…)?` repetition cannot
// be forwarded into another repetition at a different depth, so `general` is
// spelled out in the rule that uses it and defaulted to empty in the other. Rules
// are tried in order, so the `general` spelling is matched by the first.
macro_rules! region {
    (
        $cc:literal, $iso:literal, $name:literal, $np:literal,
        $len:expr,
        mobile = [$($m:literal),* $(,)?],
        fixed  = [$($f:literal),* $(,)?],
        free   = [$($t:literal),* $(,)?],
        prem   = [$($p:literal),* $(,)?],
        general = [$($g:literal),* $(,)?],
        tz     = [$($z:literal),* $(,)?] $(,)?
    ) => {
        Region {
            cc: $cc,
            iso: $iso,
            name: $name,
            national_prefix: $np,
            nsn_len: &$len,
            mobile: &[$($m),*],
            fixed: &[$($f),*],
            toll_free: &[$($t),*],
            premium: &[$($p),*],
            general: &[$($g),*],
            timezones: &[$($z),*],
        }
    };
    (
        $cc:literal, $iso:literal, $name:literal, $np:literal,
        $len:expr,
        mobile = [$($m:literal),* $(,)?],
        fixed  = [$($f:literal),* $(,)?],
        free   = [$($t:literal),* $(,)?],
        prem   = [$($p:literal),* $(,)?],
        tz     = [$($z:literal),* $(,)?] $(,)?
    ) => {
        Region {
            cc: $cc,
            iso: $iso,
            name: $name,
            national_prefix: $np,
            nsn_len: &$len,
            mobile: &[$($m),*],
            fixed: &[$($f),*],
            toll_free: &[$($t),*],
            premium: &[$($p),*],
            general: &[],
            timezones: &[$($z),*],
        }
    };
}

/// Every calling code webfold can answer a number question about.
///
/// Sorted by `cc` so a binary search is meaningful and so a reviewer can see at a
/// glance that an entry is missing rather than assuming one exists.
pub static REGIONS: &[Region] = &[
    region!(
        1,
        "US",
        "United States / Canada (NANP)",
        "1",
        [10],
        mobile = [],
        fixed = [],
        free = ["800", "833", "844", "855", "866", "877", "888"],
        prem = ["900"],
        general = ["2", "3", "4", "5", "6", "7", "8", "9"],
        tz = [
            "America/New_York",
            "America/Chicago",
            "America/Denver",
            "America/Los_Angeles",
            "America/Anchorage",
            "America/Toronto",
            "America/Vancouver",
            "America/Halifax"
        ]
    ),
    region!(
        7,
        "RU",
        "Russia",
        "8",
        [10],
        mobile = ["9"],
        fixed = ["3", "4", "5"],
        free = [],
        prem = [],
        tz = [
            "Europe/Moscow",
            "Asia/Yekaterinburg",
            "Asia/Novosibirsk",
            "Asia/Vladivostok"
        ]
    ),
    region!(
        20,
        "EG",
        "Egypt",
        "0",
        [8, 9, 10],
        mobile = ["1", "10", "11"],
        fixed = ["2", "3", "4", "5"],
        free = [],
        prem = [],
        tz = ["Africa/Cairo"]
    ),
    region!(
        27,
        "ZA",
        "South Africa",
        "0",
        [9],
        mobile = ["6", "7", "8"],
        fixed = ["1", "2", "3", "4"],
        free = [],
        prem = ["086"],
        tz = ["Africa/Johannesburg"]
    ),
    region!(
        30,
        "GR",
        "Greece",
        "",
        [10],
        mobile = ["6"],
        fixed = ["2"],
        free = [],
        prem = ["90"],
        tz = ["Europe/Athens"]
    ),
    region!(
        31,
        "NL",
        "Netherlands",
        "0",
        [9],
        mobile = ["6"],
        fixed = ["1", "2", "3", "4", "5", "7", "8"],
        free = ["800"],
        prem = ["90"],
        tz = ["Europe/Amsterdam"]
    ),
    region!(
        32,
        "BE",
        "Belgium",
        "0",
        [9],
        mobile = ["4"],
        fixed = ["2", "3"],
        free = ["800"],
        prem = ["90"],
        tz = ["Europe/Brussels"]
    ),
    region!(
        33,
        "FR",
        "France",
        "0",
        [9],
        mobile = ["6", "7"],
        fixed = ["1", "2", "3", "4", "5"],
        free = ["800"],
        prem = [],
        tz = ["Europe/Paris"]
    ),
    region!(
        34,
        "ES",
        "Spain",
        "",
        [9],
        mobile = ["6", "7"],
        fixed = ["8", "9"],
        free = ["800", "900"],
        prem = ["80"],
        tz = ["Europe/Madrid", "Atlantic/Canary"]
    ),
    region!(
        39,
        "IT",
        "Italy",
        "",
        [9, 10],
        mobile = ["3"],
        fixed = ["0"],
        free = ["800"],
        prem = [],
        tz = ["Europe/Rome"]
    ),
    region!(
        40,
        "RO",
        "Romania",
        "0",
        [9],
        mobile = ["7"],
        fixed = ["2", "3"],
        free = [],
        prem = ["90"],
        tz = ["Europe/Bucharest"]
    ),
    region!(
        41,
        "CH",
        "Switzerland",
        "0",
        [9],
        mobile = ["7"],
        fixed = ["2", "3", "4", "5", "6", "8", "9"],
        free = ["800"],
        prem = ["90"],
        tz = ["Europe/Zurich"]
    ),
    region!(
        43,
        "AT",
        "Austria",
        "0",
        [10, 11, 13],
        mobile = ["6"],
        fixed = ["1"],
        free = ["800"],
        prem = ["90"],
        tz = ["Europe/Vienna"]
    ),
    region!(
        44,
        "GB",
        "United Kingdom",
        "0",
        [9, 10],
        mobile = ["7"],
        fixed = ["1", "2"],
        free = ["800", "808", "845", "870", "878", "881"],
        prem = ["9"],
        tz = ["Europe/London"]
    ),
    region!(
        45,
        "DK",
        "Denmark",
        "",
        [8],
        mobile = [],
        fixed = ["1", "2", "3", "4", "5", "6", "7", "8", "9"],
        free = ["80"],
        prem = [],
        tz = ["Europe/Copenhagen"]
    ),
    region!(
        46,
        "SE",
        "Sweden",
        "0",
        [9],
        mobile = ["7"],
        fixed = ["8", "9"],
        free = ["20"],
        prem = [],
        tz = ["Europe/Stockholm"]
    ),
    region!(
        47,
        "NO",
        "Norway",
        "",
        [8],
        mobile = ["4", "9"],
        fixed = ["2", "3", "5", "6", "7"],
        free = ["80"],
        prem = [],
        tz = ["Europe/Oslo"]
    ),
    region!(
        48,
        "PL",
        "Poland",
        "",
        [9],
        mobile = ["4", "5", "6", "7", "8"],
        fixed = [],
        free = ["800"],
        prem = [],
        tz = ["Europe/Warsaw"]
    ),
    region!(
        49,
        "DE",
        "Germany",
        "0",
        [9, 10, 11],
        mobile = ["15", "16", "17"],
        fixed = [],
        free = ["800"],
        prem = ["137", "900"],
        tz = ["Europe/Berlin"]
    ),
    region!(
        52,
        "MX",
        "Mexico",
        "01",
        [10],
        mobile = ["1"],
        fixed = ["2", "3", "4", "5", "6", "7", "8", "9"],
        free = ["800"],
        prem = ["900"],
        tz = [
            "America/Mexico_City",
            "America/Monterrey",
            "America/Tijuana"
        ]
    ),
    region!(
        55,
        "BR",
        "Brazil",
        "0",
        [10, 11],
        mobile = ["9"],
        fixed = ["1", "2", "3", "4", "5"],
        free = ["800"],
        prem = [],
        tz = ["America/Sao_Paulo", "America/Manaus", "America/Belem"]
    ),
    region!(
        60,
        "MY",
        "Malaysia",
        "0",
        [9, 10],
        mobile = ["1"],
        fixed = ["3", "4", "5", "6", "7", "8", "9"],
        free = [],
        prem = [],
        // Malaysian toll-free numbers share the 1 prefix with every mobile
        // number, so no free-range prefix can be listed without colliding. An
        // empty list reads as Unknown, which is the honest answer; a colliding
        // one would resolve to whichever list the classifier tested first.
        tz = ["Asia/Kuala_Lumpur", "Asia/Kuching"]
    ),
    region!(
        61,
        "AU",
        "Australia",
        "0",
        [9],
        mobile = ["4"],
        fixed = ["2", "3", "7", "8"],
        free = ["1800"],
        prem = ["1900"],
        tz = [
            "Australia/Sydney",
            "Australia/Melbourne",
            "Australia/Brisbane",
            "Australia/Perth"
        ]
    ),
    region!(
        62,
        "ID",
        "Indonesia",
        "0",
        [9, 10, 11, 12],
        mobile = ["8"],
        fixed = ["2", "3"],
        free = ["800"],
        prem = ["809"],
        tz = ["Asia/Jakarta", "Asia/Makassar", "Asia/Jayapura"]
    ),
    region!(
        63,
        "PH",
        "Philippines",
        "0",
        [10],
        mobile = ["9"],
        fixed = ["2"],
        free = [],
        prem = ["90"],
        tz = ["Asia/Manila"]
    ),
    region!(
        64,
        "NZ",
        "New Zealand",
        "0",
        [8, 9, 10],
        mobile = ["2"],
        fixed = ["3", "4", "6", "7", "9"],
        free = ["508"],
        prem = ["900"],
        tz = ["Pacific/Auckland"]
    ),
    region!(
        65,
        "SG",
        "Singapore",
        "",
        [8],
        mobile = ["8", "9"],
        fixed = ["6"],
        free = ["1800"],
        prem = [],
        tz = ["Asia/Singapore"]
    ),
    region!(
        66,
        "TH",
        "Thailand",
        "0",
        [9],
        mobile = ["6", "8", "9"],
        fixed = ["2"],
        free = [],
        prem = [],
        tz = ["Asia/Bangkok"]
    ),
    region!(
        81,
        "JP",
        "Japan",
        "0",
        [9, 10],
        mobile = ["70", "80", "90"],
        fixed = ["3", "4", "5", "6"],
        free = ["120"],
        prem = ["990"],
        tz = ["Asia/Tokyo"]
    ),
    region!(
        82,
        "KR",
        "South Korea",
        "0",
        [9, 10],
        mobile = ["10"],
        fixed = ["2"],
        free = ["80"],
        prem = ["60"],
        tz = ["Asia/Seoul"]
    ),
    region!(
        84,
        "VN",
        "Vietnam",
        "0",
        [9, 10],
        mobile = ["3", "5", "7", "8", "9"],
        fixed = ["2"],
        free = ["1800"],
        prem = [],
        tz = ["Asia/Ho_Chi_Minh"]
    ),
    region!(
        86,
        "CN",
        "China",
        "0",
        [11],
        mobile = ["13", "14", "15", "16", "17", "18", "19"],
        fixed = ["10"],
        free = ["95", "96", "98"],
        prem = [],
        // `10` is deliberately absent from the toll-free list: in China's plan it
        // is both the Beijing area code and the 100xx service prefix, and
        // libphonenumber separates the two by length rather than by prefix. This
        // table separates by prefix, so the honest outcome is that a 100xx number
        // is reported as a Beijing fixed line rather than as toll-free.
        tz = ["Asia/Shanghai", "Asia/Urumqi", "Asia/Hong_Kong"]
    ),
    region!(
        90,
        "TR",
        "Türkiye",
        "0",
        [10],
        mobile = ["5"],
        fixed = ["2", "3", "4"],
        free = ["800"],
        prem = ["900"],
        tz = ["Europe/Istanbul"]
    ),
    region!(
        91,
        "IN",
        "India",
        "0",
        [10],
        mobile = ["6", "7", "8", "9"],
        fixed = ["1", "2", "3", "4", "5"],
        free = ["1800"],
        prem = [],
        tz = ["Asia/Kolkata"]
    ),
    region!(
        92,
        "PK",
        "Pakistan",
        "0",
        [10],
        mobile = ["3"],
        fixed = ["2"],
        free = [],
        prem = [],
        tz = ["Asia/Karachi"]
    ),
    region!(
        94,
        "LK",
        "Sri Lanka",
        "0",
        [9],
        mobile = ["7"],
        fixed = ["2", "3", "4", "5", "6", "8"],
        free = [],
        prem = [],
        tz = ["Asia/Colombo"]
    ),
    region!(
        95,
        "MM",
        "Myanmar",
        "0",
        [8, 9, 10],
        mobile = ["9"],
        fixed = ["1", "2"],
        free = [],
        prem = [],
        tz = ["Asia/Yangon"]
    ),
    region!(
        212,
        "MA",
        "Morocco",
        "0",
        [9],
        mobile = ["6", "7"],
        fixed = ["5"],
        free = [],
        prem = [],
        tz = ["Africa/Casablanca"]
    ),
    region!(
        213,
        "DZ",
        "Algeria",
        "0",
        [9],
        mobile = ["5", "6", "7"],
        fixed = ["1", "2", "3", "4"],
        free = [],
        prem = [],
        tz = ["Africa/Algiers"]
    ),
    region!(
        220,
        "GM",
        "Gambia",
        "",
        [7],
        mobile = ["2", "3", "5", "6", "7", "9"],
        fixed = ["4"],
        free = [],
        prem = [],
        tz = ["Africa/Banjul"]
    ),
    region!(
        234,
        "NG",
        "Nigeria",
        "0",
        [10],
        mobile = ["70", "80", "81", "90", "91"],
        fixed = ["1", "2"],
        free = [],
        prem = [],
        tz = ["Africa/Lagos"]
    ),
    region!(
        254,
        "KE",
        "Kenya",
        "0",
        [9],
        mobile = ["1", "7"],
        fixed = ["2", "3", "4", "5", "6"],
        free = [],
        prem = [],
        tz = ["Africa/Nairobi"]
    ),
    region!(
        351,
        "PT",
        "Portugal",
        "",
        [9],
        mobile = ["9"],
        fixed = ["2"],
        free = ["800"],
        prem = ["76"],
        tz = ["Europe/Lisbon", "Atlantic/Madeira"]
    ),
    region!(
        358,
        "FI",
        "Finland",
        "0",
        [9, 10],
        mobile = ["4", "5"],
        fixed = ["1", "2", "3"],
        free = ["800"],
        prem = [],
        tz = ["Europe/Helsinki"]
    ),
    region!(
        374,
        "AM",
        "Armenia",
        "0",
        [8],
        mobile = ["4", "5", "7", "9"],
        fixed = ["1", "2", "3"],
        free = [],
        prem = [],
        tz = ["Asia/Yerevan"]
    ),
    region!(
        380,
        "UA",
        "Ukraine",
        "0",
        [9],
        mobile = ["39", "50", "6", "7", "9"],
        fixed = ["3"],
        free = [],
        prem = [],
        tz = ["Europe/Kyiv"]
    ),
    region!(
        420,
        "CZ",
        "Czechia",
        "",
        [9],
        mobile = ["6", "7"],
        fixed = ["2", "3", "4", "5"],
        free = ["800"],
        prem = ["90"],
        tz = ["Europe/Prague"]
    ),
    region!(
        673,
        "BN",
        "Brunei",
        "",
        [7],
        mobile = ["7", "8"],
        fixed = ["2", "3"],
        free = [],
        prem = [],
        tz = ["Asia/Brunei"]
    ),
    region!(
        852,
        "HK",
        "Hong Kong",
        "",
        [8],
        mobile = ["5", "6", "9"],
        fixed = ["2", "3"],
        free = [],
        prem = [],
        tz = ["Asia/Hong_Kong"]
    ),
    region!(
        853,
        "MO",
        "Macau",
        "",
        [8],
        mobile = ["6"],
        fixed = ["2", "3"],
        free = [],
        prem = [],
        tz = ["Asia/Macau"]
    ),
    region!(
        880,
        "BD",
        "Bangladesh",
        "0",
        [10],
        mobile = ["1"],
        fixed = ["2"],
        free = [],
        prem = [],
        tz = ["Asia/Dhaka"]
    ),
    region!(
        886,
        "TW",
        "Taiwan",
        "0",
        [9],
        mobile = ["9"],
        fixed = ["2"],
        free = ["800"],
        prem = [],
        tz = ["Asia/Taipei"]
    ),
    region!(
        961,
        "LB",
        "Lebanon",
        "0",
        [7, 8],
        mobile = ["3", "7"],
        fixed = ["1"],
        free = [],
        prem = [],
        tz = ["Asia/Beirut"]
    ),
    region!(
        962,
        "JO",
        "Jordan",
        "0",
        [9],
        mobile = ["7"],
        fixed = ["2", "3", "5", "6"],
        free = [],
        prem = [],
        tz = ["Asia/Amman"]
    ),
    region!(
        965,
        "KW",
        "Kuwait",
        "0",
        [8],
        mobile = ["5", "6", "9"],
        fixed = ["1", "2"],
        free = [],
        prem = [],
        tz = ["Asia/Kuwait"]
    ),
    region!(
        966,
        "SA",
        "Saudi Arabia",
        "0",
        [9],
        mobile = ["5"],
        fixed = ["1", "2", "3", "4"],
        free = ["800"],
        prem = [],
        tz = ["Asia/Riyadh"]
    ),
    region!(
        968,
        "OM",
        "Oman",
        "",
        [8],
        mobile = ["7", "9"],
        fixed = ["2"],
        free = [],
        prem = [],
        tz = ["Asia/Muscat"]
    ),
    region!(
        971,
        "AE",
        "United Arab Emirates",
        "0",
        [9],
        mobile = ["5"],
        fixed = ["2", "3", "4", "6", "7", "8", "9"],
        free = ["800"],
        prem = ["900"],
        tz = ["Asia/Dubai"]
    ),
    region!(
        973,
        "BH",
        "Bahrain",
        "",
        [8],
        mobile = ["3"],
        fixed = [],
        free = ["80"],
        prem = [],
        tz = ["Asia/Bahrain"]
    ),
    region!(
        974,
        "QA",
        "Qatar",
        "0",
        [8],
        mobile = ["3", "5", "6", "7"],
        fixed = ["2"],
        free = ["800"],
        prem = [],
        tz = ["Asia/Qatar"]
    ),
    region!(
        977,
        "NP",
        "Nepal",
        "0",
        [10],
        mobile = ["9"],
        fixed = ["1"],
        free = [],
        prem = [],
        tz = ["Asia/Kathmandu"]
    ),
    region!(
        994,
        "AZ",
        "Azerbaijan",
        "0",
        [9],
        mobile = ["4", "5", "6", "7"],
        fixed = ["1", "2", "3"],
        free = [],
        prem = [],
        tz = ["Asia/Baku"]
    ),
    region!(
        995,
        "GE",
        "Georgia",
        "0",
        [9],
        mobile = ["5"],
        fixed = ["3", "4", "7"],
        free = [],
        prem = [],
        tz = ["Asia/Tbilisi"]
    ),
    region!(
        996,
        "KG",
        "Kyrgyzstan",
        "0",
        [9],
        mobile = ["5", "7", "9"],
        fixed = ["3", "6"],
        free = [],
        prem = [],
        tz = ["Asia/Bishkek"]
    ),
    region!(
        998,
        "UZ",
        "Uzbekistan",
        "8",
        [9],
        mobile = ["33", "88", "9"],
        fixed = ["71", "72"],
        free = [],
        prem = [],
        tz = ["Asia/Tashkent"]
    ),
];

/// The numbering plan for a calling code, if one is on file.
pub fn region_for_cc(cc: u16) -> Option<&'static Region> {
    // REGIONS is sorted by cc and has no duplicate cc, so this is a binary search
    // rather than a linear scan. Asserted by `regions_are_sorted_and_unique`.
    REGIONS
        .binary_search_by_key(&cc, |r| r.cc)
        .ok()
        .map(|i| &REGIONS[i])
}

/// The numbering plan for an ISO 3166-1 alpha-2 region code, if one is on file.
///
/// Returns the first entry with that `iso`. NANP is stored once under `US`, so
/// `CA` resolves to the shared plan rather than to nothing — a Canadian number
/// has the same numbering plan as a US one, and reporting "unencoded" for it
/// would be its own kind of wrong answer.
pub fn region_for_iso(iso: &str) -> Option<&'static Region> {
    let want = iso.to_ascii_uppercase();
    REGIONS.iter().find(|r| r.iso == want).or_else(|| {
        if want == "CA" {
            region_for_iso("US")
        } else {
            None
        }
    })
}

/// How much of the world's numbering plan is on file.
///
/// Returned in every report so a consumer can see the ceiling on the answer they
/// just got. `libphonenumber_regions` is the size of the corpus GhostTrack
/// actually had; it is stated as a constant because that is what the Python
/// package ships, not because webfold has verified it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize)]
pub struct Coverage {
    /// Regions webfold can answer for.
    pub encoded_regions: usize,
    /// Regions libphonenumber covers. GhostTrack's ceiling, not webfold's.
    pub libphonenumber_regions: usize,
    /// Country calling codes assigned by the ITU that webfold has no plan for.
    pub unencoded_calling_codes_note: &'static str,
}

impl Coverage {
    /// Report current coverage.
    pub fn now() -> Self {
        Self {
            encoded_regions: REGIONS.len(),
            libphonenumber_regions: 246,
            unencoded_calling_codes_note:
                "a calling code with no plan on file is reported as unencoded, never guessed",
        }
    }
}
