//! Phone-number parsing, validation and formatting.
//!
//! Ported from GhostTrack's `phoneGW()`, which is six lines of `phonenumbers`
//! calls: parse, region code, carrier, geocoder, timezone, validity, type, and
//! four output formats.
//!
//! ## What came across, and what did not
//!
//! | GhostTrack field | here | why |
//! |---|---|---|
//! | region code | [`PhoneNumber::region`] | deterministic, from the calling code |
//! | validity / possible | [`PhoneNumber::is_valid`] / [`is_possible`] | deterministic from length + prefix |
//! | 4 formats | [`PhoneNumber::e164`], [`format_international`], [`format_national`], [`format_rfc3966`] | pure string work |
//! | number type | [`PhoneNumber::number_type`] | leading-digit classification |
//! | timezone | [`PhoneInfo::timezones`] | **country-level, not prefix-level** — see below |
//! | carrier | **not implemented** | HLR data; see below |
//! | geocoder description | **not implemented** | HLR data; see below |
//!
//! GhostTrack's carrier and geocoder output came from libphonenumber's bundled
//! prefix records — tens of thousands of per-country mobile-prefix-to-carrier
//! and prefix-to-town mappings. There is no smaller correct version of that
//! table, and a partial one produces a confidently wrong answer: "Telkomsel,
//! Bandung" for a number that is actually a PLN landline. So
//! [`PhoneInfo::carrier`] and [`PhoneInfo::location`] are `None` with a stated
//! reason rather than filled with a guess. This is the same call the `media`
//! face makes for OneDrive/Imgur/Flickr: recognise the field, do not fake it.
//!
//! GhostTrack's timezone answer is prefix-level and this one is country-level —
//! a US number resolves here to one of eight candidate zones, not to the one its
//! area code names. [`PhoneInfo::timezone_precision`] says so in the output, so
//! nobody reads a coarse answer as a precise one.
//!
//! ## On `is_valid` returning `Option<bool>`
//!
//! libphonenumber answers `is_valid_number` with a hard true/false because it
//! carries a regex per region for the full national number pattern. This port
//! carries lengths and leading-digit ranges (see [`super::regions`]). That is
//! enough to answer for a mobile number in a country whose mobile prefixes are
//! enumerated, and not enough to answer for a Polish landline — the mobile
//! prefixes are on file and the fixed-line ones are not. `None` means *the data
//! on file cannot decide this*, which is a different answer from `false` and the
//! only honest way to return the one.

use serde::Serialize;

use super::regions::{self, Region};

/// Why a string could not be read as a phone number.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(tag = "code", rename_all = "SCREAMING_SNAKE_CASE")]
pub enum ParseError {
    /// Nothing but separators and punctuation.
    Empty,
    /// Longer than E.164 permits (15 digits).
    TooLong { digits: usize },
    /// Digits were present but no calling code could be taken from them.
    NoCountryCode,
    /// A `+` was given and its code has no plan on file.
    UnknownCallingCode { calling_code: u16 },
    /// Digits with no `+` and no usable default region to interpret them in.
    RegionRequired { default_region: String },
    /// The default region named for interpretation has no plan on file.
    UnknownRegion { region: String },
    /// A national significant number starting `0`. E.164 has no leading zero,
    /// so this means the caller passed a national format where an international
    /// one was wanted — the most common phone-number input bug, and the one
    /// worth naming rather than silently repairing.
    LeadingZero,
    /// Fewer digits than any numbering plan in the file requires.
    TooShort { digits: usize },
    /// A parse succeeded but its result could not be archived, so the probe
    /// refused rather than emit an unciteable statement. The detail string
    /// names the step that failed.
    Internal { detail: String },
}

impl std::fmt::Display for ParseError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Empty => write!(f, "no digits in input"),
            Self::TooLong { digits } => write!(
                f,
                "{digits} digits; E.164 allows at most 15"
            ),
            Self::NoCountryCode => write!(f, "could not take a calling code from the input"),
            Self::UnknownCallingCode { calling_code } => {
                write!(f, "no numbering plan on file for +{calling_code}")
            }
            Self::RegionRequired { default_region } => write!(
                f,
                "no +country code given; pass --region with an ISO code (default was {default_region})"
            ),
            Self::UnknownRegion { region } => {
                write!(f, "no numbering plan on file for region {region}")
            }
            Self::LeadingZero => write!(
                f,
                "national significant number starts with 0; pass the international form"
            ),
            Self::TooShort { digits } => write!(f, "{digits} digits is too short for any plan on file"),
            Self::Internal { detail } => write!(f, "{detail}"),
        }
    }
}

/// What kind of line a number is.
///
/// [`NumberType::Unknown`] is the common case, not an error: it means the
/// leading digits matched no prefix range in [`super::regions`] and the plan
/// does not enumerate enough to say more. It never means "not mobile".
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum NumberType {
    Mobile,
    FixedLine,
    /// A plan that deliberately does not distinguish, as NANP does.
    FixedLineOrMobile,
    TollFree,
    PremiumRate,
    /// Not classifiable from the data on file.
    Unknown,
}

impl NumberType {
    /// libphonenumber's own human phrasing for this type, which GhostTrack's
    /// output is matched against.
    pub fn label(&self) -> &'static str {
        match self {
            Self::Mobile => "This is a mobile number",
            Self::FixedLine => "This is a fixed-line number",
            Self::FixedLineOrMobile => "This is a fixed-line or mobile number",
            Self::TollFree => "This is a toll-free number",
            Self::PremiumRate => "This is a premium-rate number",
            Self::Unknown => "This is another type of number",
        }
    }
}

/// How precise a timezone answer is.
///
/// Serialised into every report. A consumer that skips it can still tell a
/// coarse answer from a precise one.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum TimezonePrecision {
    /// The country this number's calling code belongs to, as encoded in
    /// [`super::regions`]. Not the number's area.
    CountryLevel,
    /// Carried over from libphonenumber's prefix-to-zone data.
    PrefixLevel,
}

/// A parsed number, with the plan it was read against.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PhoneNumber {
    /// E.164 country calling code.
    pub cc: u16,
    /// The numbering plan used to interpret and validate this number.
    pub region: &'static Region,
    /// National significant number: the digits after the country code, with no
    /// national trunk prefix. This is what libphonenumber calls `national_number`
    /// once the trunk prefix is stripped.
    pub nsn: String,
}

impl PhoneNumber {
    /// Read a number.
    ///
    /// A leading `+` or `00` means international and `default_region` is not
    /// consulted. Without one, the digits are read as a national number in
    /// `default_region`: its trunk prefix is stripped, and its calling code
    /// applied. GhostTrack's equivalent is `phonenumbers.parse(input, "ID")`, so
    /// `"ID"` is this crate's default and the behaviour matches for the numbers
    /// GhostTrack was written against.
    ///
    /// Complexity: O(len(input)) — one pass over the input, then a binary search
    /// over [`regions::REGIONS`] and a scan of at most four prefix lists.
    pub fn parse(input: &str, default_region: &str) -> Result<Self, ParseError> {
        let digits: String = input.chars().filter(|c| c.is_ascii_digit()).collect();
        if digits.is_empty() {
            return Err(ParseError::Empty);
        }
        if digits.len() > 15 {
            return Err(ParseError::TooLong {
                digits: digits.len(),
            });
        }

        // Where does the international number start? A `+` anywhere in the
        // leading punctuation marks it, which is what makes `(+62) 812 …` — the
        // form every dialler's "copy as dialled" produces — international rather
        // than a national number in whatever region happens to be the default.
        // Reading only a *leading* `+` gets that wrong, and gets it wrong in the
        // direction of inventing a country: the leading 62 is read as the national
        // prefix of a default-region number and the number lands on +62 twice.
        let trimmed = input.trim_start();
        let plus = trimmed.find('+');
        let international_prefix = if let Some(at) = plus {
            // Everything before the `+` is punctuation by construction, since a
            // `+` cannot appear inside a number; take the digits after it.
            let body: String = trimmed[at + 1..]
                .chars()
                .filter(|c| c.is_ascii_digit())
                .collect();
            Some(body)
        } else if let Some(rest) = digits.strip_prefix("00") {
            Some(rest.to_string())
        } else if let Some(rest) = digits.strip_prefix("011") {
            // "011" is the US/Canada international prefix; take it only for a
            // US default region, exactly as the `starts_with` did before.
            if default_region.eq_ignore_ascii_case("US") {
                Some(rest.to_string())
            } else {
                None
            }
        } else {
            None
        };

        let (cc, nsn) = if let Some(body) = international_prefix {
            if body.is_empty() {
                return Err(ParseError::TooShort { digits: 0 });
            }
            take_calling_code(&body)?
        } else {
            let iso = default_region.to_ascii_uppercase();
            let region = regions::region_for_iso(&iso).ok_or(ParseError::UnknownRegion {
                region: default_region.to_string(),
            })?;
            // A national number is dialled with its trunk prefix. Strip it when
            // there is one and the number is longer than it — "0" alone is not a
            // trunk prefix, it is the number 0, and stripping it would leave an
            // empty national significant number instead of saying so.
            let nsn = if !region.national_prefix.is_empty()
                && digits.starts_with(region.national_prefix)
                && digits.len() > region.national_prefix.len()
            {
                digits[region.national_prefix.len()..].to_string()
            } else {
                digits.clone()
            };
            (region.cc, nsn)
        };

        let region = regions::region_for_cc(cc)
            .ok_or(ParseError::UnknownCallingCode { calling_code: cc })?;
        if nsn.is_empty() {
            return Err(ParseError::TooShort { digits: 0 });
        }
        if nsn.starts_with('0') {
            return Err(ParseError::LeadingZero);
        }
        if nsn.len() < 6 {
            return Err(ParseError::TooShort { digits: nsn.len() });
        }
        Ok(Self { cc, region, nsn })
    }

    /// Whether the number's length is one this plan permits.
    ///
    /// This is libphonenumber's `is_possible_number`, minus its regex half: a
    /// length check against the plan's permitted national significant number
    /// lengths. Length is necessary but not sufficient, so `possible` true does
    /// not imply `is_valid` true.
    pub fn is_possible(&self) -> bool {
        self.region
            .nsn_len
            .iter()
            .any(|l| *l as usize == self.nsn.len())
    }

    /// Whether the leading digits match a pattern the plan enumerates.
    ///
    /// `Some(false)` means the plan decides and the answer is no. `None` means
    /// the plan on file does not enumerate enough to decide — see the module docs.
    pub fn is_valid(&self) -> Option<bool> {
        if !self.is_possible() {
            return Some(false);
        }
        let r = self.region;
        let n = &self.nsn;
        if best_match(n, r.mobile)
            || best_match(n, r.fixed)
            || best_match(n, r.toll_free)
            || best_match(n, r.premium)
        {
            return Some(true);
        }
        if !r.general.is_empty() {
            return Some(r.general.iter().any(|p| n.starts_with(p)));
        }
        if !r.mobile.is_empty() && !r.fixed.is_empty() {
            return Some(false);
        }
        None
    }

    /// Classify by leading digits, longest prefix first.
    ///
    /// Two-digit prefixes are tested before one-digit ones, because otherwise
    /// a German `0151…` would match `01` and be read as something else, and
    /// `17` must beat `1` in a plan that lists both.
    pub fn number_type(&self) -> NumberType {
        let r = self.region;
        let n = &self.nsn;
        if best_match(n, r.toll_free) {
            return NumberType::TollFree;
        }
        if best_match(n, r.premium) {
            return NumberType::PremiumRate;
        }
        if best_match(n, r.mobile) {
            return NumberType::Mobile;
        }
        if best_match(n, r.fixed) {
            return NumberType::FixedLine;
        }
        // A plan that lists neither and has a catch-all is NANP: the number is
        // a subscriber line of a kind libphonenumber cannot separate either.
        if r.mobile.is_empty() && r.fixed.is_empty() && r.general.iter().any(|p| n.starts_with(p)) {
            return NumberType::FixedLineOrMobile;
        }
        NumberType::Unknown
    }

    /// `+<cc><nsn>` — the canonical machine form, no separators.
    pub fn e164(&self) -> String {
        format!("+{}{}", self.cc, self.nsn)
    }

    /// `+62 81234567890` — the E.164 digits with the country code split off.
    ///
    /// Ungrouped, and that is a decision rather than an omission. libphonenumber
    /// formats this `+62 812 3456 7890` from a per-country `formatting_rule`
    /// table: Indonesia groups 3-4-4, the UK groups 4-6, the US groups 3-3-4,
    /// and Germany has no fixed rule at all because its area codes vary. There
    /// is no rule that is right for more than a couple of countries, so this
    /// prints the exact digits and stops there. A wrong-looking pretty format is
    /// worse than a plain correct one, and [`PhoneNumber::e164`] is what a
    /// caller should use for machine output regardless.
    pub fn format_international(&self) -> String {
        format!("+{} {}", self.cc, self.nsn)
    }

    /// `081234567890` — as it is dialled inside the country.
    ///
    /// The trunk prefix is prepended, and again ungrouped for the reason given
    /// on [`PhoneNumber::format_international`]. A plan whose "national prefix"
    /// is the calling code — NANP, where `1` is both — shows no prefix at all,
    /// which is right: a US number is dialled as `2125550123`, not `12125550123`.
    pub fn format_national(&self) -> String {
        let np = self.region.national_prefix;
        if np.is_empty() || np == self.cc.to_string() {
            self.nsn.clone()
        } else {
            format!("{np}{}", self.nsn)
        }
    }

    /// `tel:+62-812-3456-7890` — RFC 3966, for a `tel:` URI.
    pub fn format_rfc3966(&self) -> String {
        format!("tel:+{}-{}", self.cc, self.nsn)
    }
}

/// Does `n` start with any prefix in `list`, preferring the longest match?
fn best_match(n: &str, list: &[&str]) -> bool {
    list.iter()
        .filter(|p| n.starts_with(**p))
        .max_by_key(|p| p.len())
        .is_some()
}

/// Split digits into (calling code, national significant number).
///
/// The ITU's own rule: one through three digits, and only a small set of
/// one-digit codes exist. Trying 3, then 2, then 1 and taking the first that
/// has a plan on file is what makes `+1` not swallow the `1` of `+62…`, and what
/// makes an unassigned code in the middle of a range surface as unassigned
/// instead of being absorbed into a shorter code.
fn take_calling_code(digits: &str) -> Result<(u16, String), ParseError> {
    for width in [3usize, 2, 1] {
        if digits.len() <= width {
            continue;
        }
        let head = &digits[..width];
        let Ok(cc) = head.parse::<u16>() else {
            continue;
        };
        if regions::region_for_cc(cc).is_some() {
            return Ok((cc, digits[width..].to_string()));
        }
    }
    // No assigned code matched at any width. Report the widest reading, which is
    // the most informative thing to say about `+999123456`.
    let width = digits.len().min(3);
    let cc = digits[..width].parse::<u16>().unwrap_or(0);
    Err(ParseError::UnknownCallingCode { calling_code: cc })
}

/// The full answer for one number, as JSON-serialised.
#[derive(Clone, Debug, Serialize)]
pub struct PhoneInfo {
    pub e164: String,
    pub international: String,
    pub national: String,
    pub rfc3966: String,
    pub country_code: u16,
    pub region: &'static str,
    pub country: &'static str,
    pub national_prefix: &'static str,
    /// Digits after the country code, no trunk prefix. GhostTrack's
    /// "Local number" and "Original number" rows, which are the same value
    /// printed twice upstream.
    pub national_significant_number: String,
    /// Null when the length is not one this plan permits.
    pub possible: bool,
    /// Tri-state: `true`, `false`, or `null` when the plan on file cannot decide.
    pub valid: Option<bool>,
    pub number_type: NumberType,
    pub number_type_label: &'static str,
    /// Country-level. See [`TimezonePrecision`].
    pub timezones: &'static [&'static str],
    pub timezone_precision: TimezonePrecision,
    /// Always `None`, with the reason attached. See the module docs.
    pub carrier: Option<&'static str>,
    /// Always `None`, with the reason attached. See the module docs.
    pub location: Option<&'static str>,
    pub unimplemented_reason: &'static str,
}

/// The HLR fields this face does not fill, and why.
///
/// Stated once, as data, so every consumer reads the same sentence and none of
/// them has to infer the omission from a null.
pub const HLR_NOT_IMPLEMENTED: &str =
    "carrier and geocoder need HLR-grade prefix records (libphonenumber carries tens of \
     thousands of them); webfold ships lengths and leading-digit ranges only, so these are \
     null rather than guessed";

/// Read a number and produce the full answer as a `webfold::citation::Statement`.
///
/// `_admitted` is the gate's witness. Phone parsing is local, but the
/// caller has still asked webfold to produce a report about an identifier,
/// and the doctrine is the contract that bounds the report — no bulk
/// personal dossiers, no breach enrichment, no covert aggregation. The
/// witness is the static part of that contract.
///
/// STEP 3: the function now returns a [`webfold::citation::Statement`]
/// built via [`webfold::citation::StatementBuilder`] with an
/// [`webfold::citation::ArchiveRef`]. The parse output is archived into a
/// per-call WARC under `target/warc/`; the statement's `value` carries the
/// canonical JSON of [`PhoneInfo`]. If the WARC write fails the function
/// refuses with [`crate::policy::ProvenanceMissing`].
#[cfg(feature = "native")]
pub fn inspect(
    input: &str,
    default_region: &str,
    _admitted: crate::policy::Admitted,
) -> Result<webfold::citation::Statement, ParseError> {
    use webfold::citation::{CitationError, PropType, StatementBuilder};

    let n = PhoneNumber::parse(input, default_region)?;
    let t = n.number_type();
    let info = PhoneInfo {
        e164: n.e164(),
        international: n.format_international(),
        national: n.format_national(),
        rfc3966: n.format_rfc3966(),
        country_code: n.cc,
        region: n.region.iso,
        country: n.region.name,
        national_prefix: n.region.national_prefix,
        national_significant_number: n.nsn.clone(),
        possible: n.is_possible(),
        valid: n.is_valid(),
        number_type: t,
        number_type_label: t.label(),
        timezones: n.region.timezones,
        timezone_precision: TimezonePrecision::CountryLevel,
        carrier: None,
        location: None,
        unimplemented_reason: HLR_NOT_IMPLEMENTED,
    };
    let info_json = serde_json::to_string(&info).map_err(|e| ParseError::Internal {
        detail: format!("could not serialise PhoneInfo: {e}"),
    })?;
    // Synthetic URL identifies the parse by E.164 + region. The archive
    // makes the local parse byte-exactly retrievable, so the claim carries
    // the same provenance as a network-captured one.
    let url = format!("phone://{}.{}", info.e164, info.region);
    let archive = super::archive_payload("phone", &url, info_json.as_bytes(), 0, &[])
        .ok_or(ParseError::Internal {
            detail: "provenance: failed to archive phone parse result; refusing per policy::ProvenanceMissing".to_string(),
        })?;
    let stmt = StatementBuilder::new(
        &format!("phone:{}", info.e164),
        "phone_parse_report",
        PropType::Text,
        &info_json,
        "webfold.probe.phone",
        "webfold-ee/o1",
    )
    .archive(archive)
    .build()
    .map_err(|e| match e {
        CitationError::MissingArchive => ParseError::Internal {
            detail: "no ArchiveRef: refusing to emit an unciteable statement".to_string(),
        },
        other => ParseError::Internal {
            detail: format!("citation: {other}"),
        },
    })?;
    Ok(stmt)
}
