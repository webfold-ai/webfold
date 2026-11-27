//! Paper identifiers: a DOI or an arXiv id, in every form people paste.
//!
//! Accepted: `10.1073/pnas.2624491123`, `doi:10.1073/...`, `https://doi.org/10.1073/...`,
//! `https://dx.doi.org/...`, a publisher URL that carries the DOI after `/doi/` (for example
//! `https://pnas.org/doi/10.1073/...` or `/doi/full/10...`), and everything
//! [`crate::arxiv::query::normalize_id`] accepts (`2607.15832`, `2607.15832v1`, `arXiv:2607.15832`,
//! `hep-th/9901001`, arxiv.org abs/pdf/html URLs).
//!
//! Parsing is pure. A string that is neither is an error that names the accepted forms; it is
//! never guessed into a search query.

use std::fmt;

use crate::arxiv::query::normalize_id;

/// The DOI prefix arXiv registers for every preprint (DataCite): `10.48550/arXiv.<id>`.
pub const ARXIV_DOI_PREFIX: &str = "10.48550/arxiv.";

/// One paper, named the way the caller named it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PaperId {
    /// A DOI, lowercased (DOIs are case-insensitive), without any `doi:` or URL prefix.
    Doi(String),
    /// An arXiv id without its version, and the version the caller wrote, if any.
    Arxiv { id: String, version: Option<u32> },
}

/// Why a string is not a paper identifier.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum IdError {
    Empty,
    /// A URL whose host is neither doi.org nor arXiv and whose path carries no DOI.
    ForeignUrl {
        host: String,
    },
    Unrecognised(String),
}

impl fmt::Display for IdError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        const FORMS: &str = "expected a DOI (10.1073/pnas.2624491123, doi:..., https://doi.org/...), \
                             or an arXiv id (2607.15832, 2607.15832v1, arXiv:2607.15832, hep-th/9901001, \
                             an arxiv.org URL)";
        match self {
            Self::Empty => write!(f, "no identifier given: {FORMS}"),
            Self::ForeignUrl { host } => write!(
                f,
                "{host} is not doi.org or arxiv.org and its path carries no DOI: {FORMS}"
            ),
            Self::Unrecognised(s) => write!(f, "{s:?} is not a paper identifier: {FORMS}"),
        }
    }
}

impl std::error::Error for IdError {}

impl PaperId {
    /// Parses one identifier.
    ///
    /// # Errors
    ///
    /// `Empty` for blank input, `ForeignUrl` for a URL that names no DOI and is not arXiv, and
    /// `Unrecognised` for anything else.
    pub fn parse(raw: &str) -> Result<Self, IdError> {
        let s = raw.trim().trim_matches(|c| c == '<' || c == '>');
        if s.is_empty() {
            return Err(IdError::Empty);
        }
        let lower = s.to_ascii_lowercase();
        if let Some(rest) = lower.strip_prefix("doi:") {
            return doi_from(rest.trim()).ok_or_else(|| IdError::Unrecognised(raw.to_owned()));
        }
        if lower.starts_with("http://") || lower.starts_with("https://") {
            return Self::from_url(s, &lower, raw);
        }
        if lower.starts_with("10.") {
            return doi_from(&lower).ok_or_else(|| IdError::Unrecognised(raw.to_owned()));
        }
        match normalize_id(s) {
            Ok(a) => Ok(Self::Arxiv {
                id: a.id,
                version: a.version,
            }),
            Err(_) => Err(IdError::Unrecognised(raw.to_owned())),
        }
    }

    fn from_url(original: &str, lower: &str, raw: &str) -> Result<Self, IdError> {
        let after_scheme = lower.split_once("://").map_or(lower, |(_, r)| r);
        let (host, path) = after_scheme
            .split_once('/')
            .map_or((after_scheme, ""), |(h, p)| (h, p));
        let host = host.split(':').next().unwrap_or(host);
        let path = path.split(['?', '#']).next().unwrap_or("");
        if host == "doi.org" || host.ends_with(".doi.org") {
            return doi_from(&percent_decode(path))
                .ok_or_else(|| IdError::Unrecognised(raw.to_owned()));
        }
        if host == "arxiv.org" || host.ends_with(".arxiv.org") {
            return normalize_id(original)
                .map(|a| Self::Arxiv {
                    id: a.id,
                    version: a.version,
                })
                .map_err(|_| IdError::Unrecognised(raw.to_owned()));
        }
        // A publisher page: `/doi/10.xxxx/...`, `/doi/full/10.xxxx/...`, `/doi/pdf/10...`.
        if let Some(i) = path
            .find("/10.")
            .map(|i| i + 1)
            .or_else(|| path.starts_with("10.").then_some(0))
        {
            if path[..i].contains("doi") {
                if let Some(d) = doi_from(&percent_decode(&path[i..])) {
                    return Ok(d);
                }
            }
        }
        Err(IdError::ForeignUrl {
            host: host.to_owned(),
        })
    }

    /// The DOI to ask a metadata service for: the DOI itself, or the DataCite DOI arXiv
    /// registers for the preprint.
    #[must_use]
    pub fn lookup_doi(&self) -> String {
        match self {
            Self::Doi(d) => d.clone(),
            Self::Arxiv { id, .. } => format!("{ARXIV_DOI_PREFIX}{}", id.to_ascii_lowercase()),
        }
    }

    /// The identifier in its canonical written form.
    #[must_use]
    pub fn label(&self) -> String {
        match self {
            Self::Doi(d) => format!("doi:{d}"),
            Self::Arxiv { id, version } => match version {
                Some(v) => format!("arXiv:{id}v{v}"),
                None => format!("arXiv:{id}"),
            },
        }
    }
}

/// A DOI is `10.` + a 4–9 digit registrant code + `/` + a non-empty suffix with no whitespace.
fn doi_from(s: &str) -> Option<PaperId> {
    let s = s.trim().trim_end_matches(['.', ',', ';']);
    let rest = s.strip_prefix("10.")?;
    let (code, suffix) = rest.split_once('/')?;
    let code_ok = (4..=9).contains(&code.len()) && code.bytes().all(|b| b.is_ascii_digit());
    let suffix_ok = !suffix.is_empty() && !suffix.chars().any(char::is_whitespace);
    (code_ok && suffix_ok).then(|| PaperId::Doi(format!("10.{code}/{suffix}")))
}

fn percent_decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' && i + 2 < b.len() {
            if let (Some(h), Some(l)) = (hex(b[i + 1]), hex(b[i + 2])) {
                out.push(h * 16 + l);
                i += 3;
                continue;
            }
        }
        out.push(b[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn hex(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn doi(s: &str) -> PaperId {
        PaperId::Doi(s.to_owned())
    }

    fn arxiv(id: &str, v: Option<u32>) -> PaperId {
        PaperId::Arxiv {
            id: id.to_owned(),
            version: v,
        }
    }

    #[test]
    fn every_doi_form_reaches_the_same_doi() {
        let want = doi("10.1073/pnas.2624491123");
        for form in [
            "10.1073/pnas.2624491123",
            "10.1073/PNAS.2624491123",
            "doi:10.1073/pnas.2624491123",
            "DOI: 10.1073/pnas.2624491123",
            "https://doi.org/10.1073/pnas.2624491123",
            "http://dx.doi.org/10.1073/pnas.2624491123",
            "https://doi.org/10.1073%2Fpnas.2624491123",
            "https://pnas.org/doi/10.1073/pnas.2624491123",
            "https://www.pnas.org/doi/full/10.1073/pnas.2624491123?utm=x#frag",
            "  <https://doi.org/10.1073/pnas.2624491123>  ",
        ] {
            assert_eq!(PaperId::parse(form).as_ref(), Ok(&want), "{form}");
        }
    }

    #[test]
    fn every_arxiv_form_reaches_the_same_id() {
        for form in [
            "2607.15832",
            "arXiv:2607.15832",
            "arxiv:2607.15832",
            "https://arxiv.org/abs/2607.15832",
            "https://arxiv.org/pdf/2607.15832.pdf",
        ] {
            assert_eq!(
                PaperId::parse(form),
                Ok(arxiv("2607.15832", None)),
                "{form}"
            );
        }
        assert_eq!(
            PaperId::parse("2607.15832v2"),
            Ok(arxiv("2607.15832", Some(2)))
        );
        assert_eq!(
            PaperId::parse("hep-th/9901001"),
            Ok(arxiv("hep-th/9901001", None))
        );
    }

    #[test]
    fn an_arxiv_id_that_starts_with_ten_is_not_a_doi() {
        // 1005.1234 begins "10" but not "10.": it is an arXiv id.
        assert_eq!(PaperId::parse("1005.1234"), Ok(arxiv("1005.1234", None)));
    }

    #[test]
    fn arxiv_looks_up_through_its_datacite_doi() {
        assert_eq!(
            arxiv("2607.15832", Some(1)).lookup_doi(),
            "10.48550/arxiv.2607.15832"
        );
        assert_eq!(
            arxiv("hep-th/9901001", None).lookup_doi(),
            "10.48550/arxiv.hep-th/9901001"
        );
        assert_eq!(doi("10.1/x").lookup_doi(), "10.1/x");
    }

    #[test]
    fn refusals_name_the_accepted_forms() {
        for bad in [
            "",
            "   ",
            "hello world",
            "10.12/short",
            "10.1073/",
            "10.1073/a b",
        ] {
            let e = PaperId::parse(bad).expect_err(bad);
            assert!(e.to_string().contains("expected a DOI"), "{bad}: {e}");
        }
        let e = PaperId::parse("https://example.com/some/page").expect_err("foreign");
        assert_eq!(
            e,
            IdError::ForeignUrl {
                host: "example.com".into()
            }
        );
        assert!(e.to_string().contains("example.com"));
    }

    #[test]
    fn a_trailing_sentence_period_is_not_part_of_the_doi() {
        assert_eq!(
            PaperId::parse("doi:10.1073/pnas.2624491123."),
            Ok(doi("10.1073/pnas.2624491123"))
        );
    }
}
