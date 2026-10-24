//! IP geolocation and self-address discovery.
//!
//! Ported from GhostTrack's `IP_Track()` and `showIP()`, which call
//! `ipwho.is/{ip}` and `api.ipify.org` and print the fields they find.
//!
//! Four defects in the upstream version are fixed here, and each is a case where
//! upstream's output looks right and is not:
//!
//! **1. Truncated coordinates.** Upstream builds the map link with
//! `int(latitude)` / `int(longitude)`, which throws away everything after the
//! decimal point — roughly a kilometre of precision, and a pin in the wrong part
//! of the city. [`IpGeo::maps_url`] uses the coordinates as given.
//!
//! **2. No check that the lookup succeeded.** ipwho.is answers a failed lookup
//! with `{"success": false, "message": "…"}` and HTTP 200. Upstream indexes
//! `ip_data["type"]` unconditionally, so a failed lookup is a `KeyError` — or, on
//! a partial response, a *populated report with blanks*. [`lookup`] reads
//! `success` first and refuses the rest.
//!
//! **3. Undefined locals.** Upstream interpolates `ip_data['latitude']` into
//! `int()` before checking it exists, so a response without coordinates raises
//! `NameError` after the report has already been half-printed. Every field here
//! is an `Option` and the report says which are missing.
//!
//! **4. No address validation.** Upstream accepts any string and hands it to the
//! API. A private address is refused here, with [`webfold::net_policy::classify`]
//! naming the class — not because the lookup is dangerous (the address travels as
//! a query parameter, never as a connection target) but because no public
//! geolocation of `192.168.1.1` exists, and returning a confident empty report
//! for one would be the same overclaim the rest of this face refuses to make.
//!
//! ## Where the data comes from, and what it is not
//!
//! Geolocation here is an **anycast-network edge estimate** — the region and city
//! a BGP-advertised prefix is announced from, not a device location. It is wrong
//! for a mobile IP, often wrong for a VPN or proxy exit, and always wrong about a
//! person rather than about an address. [`IpGeo`] carries `accuracy` as an
//! explicit field so that caveat travels with the numbers instead of living only
//! in a doc comment.

use serde::{Deserialize, Serialize};
use std::net::IpAddr;

use super::{OsintError, WEBFOLD_UA};

/// The ipwho.is endpoint. HTTPS, unlike upstream's `http://`.
pub const IPGEO_ENDPOINT: &str = "https://ipwho.is/";

/// The public-IP echo endpoint.
pub const SELF_IP_ENDPOINT: &str = "https://api.ipify.org/";

/// Default deadline in seconds.
pub const DEFAULT_TIMEOUT_SECS: u64 = 20;

/// What a geolocation answer is allowed to be taken as.
pub const ACCURACY_NOTE: &str =
    "IP geolocation is the location an address's network announces from, not the location \
     of a device or a person; a VPN, a mobile network and any residential proxy move it";

/// The subset of ipwho.is's response webfold reads.
///
/// Every field is optional. ipwho.is returns `success: false` with a `message` and
/// nothing else when a lookup fails, and omits `connection` and `timezone` for
/// some reserved ranges — so this type has to be able to say "not reported"
/// rather than reaching for a key that may not be there. That is fix 2 and 3
/// above, expressed as a type.
#[derive(Clone, Debug, Default, Deserialize)]
pub struct RawGeo {
    #[serde(default)]
    pub success: bool,
    #[serde(default)]
    pub message: Option<String>,
    #[serde(rename = "ip", default)]
    pub ip: Option<String>,
    #[serde(rename = "type", default)]
    pub ip_type: Option<String>,
    #[serde(default)]
    pub continent: Option<String>,
    #[serde(default)]
    pub country: Option<String>,
    #[serde(default)]
    pub country_code: Option<String>,
    #[serde(default)]
    pub region: Option<String>,
    #[serde(default)]
    pub city: Option<String>,
    #[serde(default)]
    pub latitude: Option<f64>,
    #[serde(default)]
    pub longitude: Option<f64>,
    #[serde(default)]
    pub postal: Option<String>,
    #[serde(default)]
    pub calling_code: Option<String>,
    #[serde(default)]
    pub capital: Option<String>,
    #[serde(default)]
    pub borders: Option<String>,
    #[serde(default)]
    pub flag: Option<Flag>,
    #[serde(default)]
    pub connection: Option<Connection>,
    #[serde(default)]
    pub timezone: Option<TimeZone>,
}

#[derive(Clone, Debug, Default, Deserialize)]
pub struct Flag {
    #[serde(default)]
    pub emoji: Option<String>,
}

#[derive(Clone, Debug, Default, Deserialize)]
pub struct Connection {
    #[serde(default)]
    pub asn: Option<u32>,
    #[serde(default)]
    pub org: Option<String>,
    #[serde(default)]
    pub isp: Option<String>,
    #[serde(default)]
    pub domain: Option<String>,
}

#[derive(Clone, Debug, Default, Deserialize)]
pub struct TimeZone {
    #[serde(default)]
    pub id: Option<String>,
    #[serde(default)]
    pub abbr: Option<String>,
    #[serde(default)]
    pub is_dst: Option<bool>,
    #[serde(default)]
    pub utc_offset: Option<String>,
}

/// A geolocation answer, in the shape the face reports.
#[derive(Clone, Debug, Serialize)]
pub struct IpGeo {
    pub ip: String,
    pub ip_type: Option<String>,
    pub continent: Option<String>,
    pub country: Option<String>,
    pub country_code: Option<String>,
    pub region: Option<String>,
    pub city: Option<String>,
    /// Full float precision, unlike upstream's `int()`.
    pub latitude: Option<f64>,
    pub longitude: Option<f64>,
    /// A map link built from the full-precision coordinates, or `None` when the
    /// provider reported no coordinates at all.
    pub maps_url: Option<String>,
    pub postal: Option<String>,
    pub calling_code: Option<String>,
    pub capital: Option<String>,
    pub borders: Option<String>,
    pub flag: Option<String>,
    pub asn: Option<u32>,
    pub org: Option<String>,
    pub isp: Option<String>,
    pub domain: Option<String>,
    pub timezone_id: Option<String>,
    pub timezone_abbr: Option<String>,
    pub timezone_is_dst: Option<bool>,
    pub timezone_utc_offset: Option<String>,
    /// [`ACCURACY_NOTE`], carried in the payload rather than left in this file.
    pub accuracy: &'static str,
}

impl IpGeo {
    /// Build the report from a provider response.
    ///
    /// `maps_url` is built only when both coordinates are present. A link with
    /// one coordinate missing would be a link to the Gulf of Guinea or the null
    /// island, which is exactly the kind of plausible-looking wrong answer this
    /// face is written to avoid.
    pub fn from_raw(raw: RawGeo) -> Self {
        let maps_url = match (raw.latitude, raw.longitude) {
            (Some(lat), Some(lon)) => Some(format!("https://www.google.com/maps/@{lat},{lon},8z")),
            _ => None,
        };
        let (asn, org, isp, domain) = match raw.connection {
            Some(c) => (c.asn, c.org, c.isp, c.domain),
            None => (None, None, None, None),
        };
        let (tz_id, tz_abbr, tz_dst, tz_off) = match raw.timezone {
            Some(t) => (t.id, t.abbr, t.is_dst, t.utc_offset),
            None => (None, None, None, None),
        };
        Self {
            ip: raw.ip.unwrap_or_default(),
            ip_type: raw.ip_type,
            continent: raw.continent,
            country: raw.country,
            country_code: raw.country_code,
            region: raw.region,
            city: raw.city,
            latitude: raw.latitude,
            longitude: raw.longitude,
            maps_url,
            postal: raw.postal,
            calling_code: raw.calling_code,
            capital: raw.capital,
            borders: raw.borders,
            flag: raw.flag.and_then(|f| f.emoji),
            asn,
            org,
            isp,
            domain,
            timezone_id: tz_id,
            timezone_abbr: tz_abbr,
            timezone_is_dst: tz_dst,
            timezone_utc_offset: tz_off,
            accuracy: ACCURACY_NOTE,
        }
    }
}

/// Refuse an address that has no public geolocation, naming the class.
///
/// Uses [`webfold::net_policy::classify`], the one destination classifier in the
/// crate, so this face cannot grow a second, disagreeing answer about what a
/// private address is. See module doc, fix 4.
fn refuse_non_public(ip: &IpAddr) -> Result<(), OsintError> {
    let class = webfold::net_policy::classify(*ip);
    if class.is_public() {
        return Ok(());
    }
    Err(OsintError::Usage {
        detail: format!("{ip} is not a public address ({class:?}); it has no public geolocation"),
    })
}

/// Look up one address.
///
/// `_admitted` is the gate's witness: the function takes it by value so a
/// probe that skipped `policy::admit` does not compile. The witness carries
/// no data; its presence is the check.
#[cfg(feature = "native")]
pub async fn lookup(
    ip: &str,
    timeout_secs: u64,
    _admitted: crate::policy::Admitted,
) -> Result<webfold::citation::Statement, OsintError> {
    use webfold::citation::{CitationError, PropType, StatementBuilder};
    let parsed: IpAddr = ip.trim().parse().map_err(|_| OsintError::Usage {
        detail: format!("{ip:?} is not an IPv4 or IPv6 address"),
    })?;
    refuse_non_public(&parsed)?;

    let url = format!("{IPGEO_ENDPOINT}{}", parsed);
    let (body, archive) = super::get_text_with_archive(&url, timeout_secs).await?;
    let raw: RawGeo = serde_json::from_str(&body).map_err(|e| OsintError::Provider {
        detail: format!("provider response was not JSON: {e}"),
    })?;
    if !raw.success {
        return Err(OsintError::Provider {
            detail: raw
                .message
                .unwrap_or_else(|| "provider reported the lookup as unsuccessful".into()),
        });
    }
    let geo = IpGeo::from_raw(raw);
    let geo_json = serde_json::to_string(&geo).map_err(|e| OsintError::Internal {
        detail: format!("could not serialise IpGeo: {e}"),
    })?;
    StatementBuilder::new(
        &format!("ip:{parsed}"),
        "ip_geolocation_report",
        PropType::Text,
        &geo_json,
        "webfold.probe.ip",
        "webfold-ee/o1",
    )
    .archive(archive)
    .build()
    .map_err(|e| match e {
        CitationError::MissingArchive => crate::policy::ProvenanceMissing.into(),
        other => OsintError::Internal {
            detail: format!("citation: {other}"),
        },
    })
}

/// Discover this host's own public address, then geolocate it.
///
/// Two requests, because ipify returns only the address and the useful answer is
/// the geolocation. GhostTrack's `showIP` stopped at the address; the second
/// request is what makes the command worth running.
#[cfg(feature = "native")]
pub async fn self_report(
    timeout_secs: u64,
    _admitted: crate::policy::Admitted,
) -> Result<webfold::citation::Statement, OsintError> {
    let body = super::get_text(SELF_IP_ENDPOINT, timeout_secs).await?;
    let ip = body.trim().to_string();
    if ip.is_empty() {
        return Err(OsintError::Provider {
            detail: "ipify returned an empty body".into(),
        });
    }
    // The witness mints one — call admit again on the same scope the caller
    // used; if the caller's request was admissible, the inner one is too.
    lookup(&ip, timeout_secs, _admitted).await
}

/// The user agent these lookups present.
///
/// webfold identifies itself rather than impersonating a browser, for the reason
/// stated in [`webfold::media::share`]: a provider that refuses a non-browser
/// client is telling the operator something true, and a spoofed UA hides it.
pub const IPGEO_UA: &str = WEBFOLD_UA;
