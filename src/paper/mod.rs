//! `webfold paper`: resolve a DOI or an arXiv id straight to the paper, with its references, the
//! works that cite it, and similar work.
//!
//! The paper and its graph come from OpenAlex, which merges a preprint and its journal version
//! into one work (an arXiv id is looked up through the DOI arXiv registers for it). When OpenAlex
//! is unreachable or holds no record, the paper's metadata comes from the arXiv API (arXiv ids) or
//! Crossref (DOIs), and the graph lists are not returned: the response says so in `notes`, with the
//! reason. Nothing is guessed and nothing is dropped quietly: a list longer than `max` is flagged
//! `truncated` with its true `total`, and ids OpenAlex could not return are counted in `unresolved`.
//!
//! The identifier and the services' responses are parsed by pure code in [`id`] and [`sources`];
//! this file is the client over webfold's [`FetchBackend`].

pub mod id;
pub mod sources;

use std::fmt;
use std::sync::Arc;

use serde::Serialize;

use crate::arxiv::atom::Paper as ArxivPaper;
use crate::arxiv::{ArxivClient, ClientConfig as ArxivConfig};
use crate::fetch::{FetchBackend, FetchOptions, FetchResponse};
use id::{IdError, PaperId};
use sources::{Brief, Paper, ParseError, CROSSREF_HOST, OPENALEX_HOST};

/// Default most items returned per list. OpenAlex lists can run to hundreds of thousands.
pub const DEFAULT_MAX: usize = 500;

/// Client settings.
#[derive(Debug, Clone)]
pub struct PaperConfig {
    pub timeout_ms: u64,
    pub user_agent: String,
    /// An OpenAlex API key (`OPENALEX_API_KEY`). Without one OpenAlex serves a small shared
    /// anonymous daily budget.
    pub api_key: Option<String>,
}

impl Default for PaperConfig {
    fn default() -> Self {
        Self {
            timeout_ms: 30_000,
            user_agent: format!("webfold/{} (paper resolver)", env!("CARGO_PKG_VERSION")),
            api_key: None,
        }
    }
}

/// What to resolve and which lists to return with it.
#[derive(Debug, Clone)]
pub struct Request {
    pub id: PaperId,
    /// Works this paper cites.
    pub references: bool,
    /// Works that cite this paper.
    pub cited_by: bool,
    /// Work OpenAlex computes as related.
    pub similar: bool,
    /// Most items per list.
    pub max: usize,
}

impl Request {
    #[must_use]
    pub fn new(id: PaperId) -> Self {
        Self {
            id,
            references: false,
            cited_by: false,
            similar: false,
            max: DEFAULT_MAX,
        }
    }
}

/// One list of papers, with how much of it this is.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Listing {
    /// How many the service says exist.
    pub total: u64,
    pub returned: usize,
    /// More exist than were returned.
    pub truncated: bool,
    /// Ids the service listed but could not return a record for.
    pub unresolved: usize,
    pub items: Vec<Brief>,
}

/// The answer.
#[derive(Debug, Clone, Serialize)]
pub struct Resolution {
    /// The identifier as understood.
    pub id: String,
    pub paper: Paper,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub references: Option<Listing>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cited_by: Option<Listing>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub similar: Option<Listing>,
    /// Everything the caller should know that is not in the data: a fallback taken, a list not
    /// returned, a page that failed.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub notes: Vec<String>,
}

/// Why a resolution failed. Every variant names the host that failed.
#[derive(Debug)]
pub enum PaperError {
    Id(IdError),
    /// A service answered, but not with a success status.
    Status {
        host: &'static str,
        status: u16,
        detail: String,
        challenge: bool,
    },
    /// The request did not complete.
    Transport {
        host: &'static str,
        message: String,
    },
    /// A service answered with something that is not the expected JSON.
    Parse {
        host: &'static str,
        error: ParseError,
    },
    /// Nothing holds this paper. `tried` lists every service asked and why each did not answer.
    NotFound {
        id: String,
        tried: Vec<String>,
    },
}

impl PaperError {
    fn status_hint(host: &str, status: u16, challenge: bool) -> &'static str {
        if challenge {
            " (a Cloudflare challenge: no plain HTTP client passes it)"
        } else if host == OPENALEX_HOST && matches!(status, 402 | 429) {
            " (OpenAlex's request budget is spent: set OPENALEX_API_KEY, or retry later)"
        } else {
            ""
        }
    }
}

impl fmt::Display for PaperError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Id(e) => write!(f, "{e}"),
            Self::Status {
                host,
                status,
                detail,
                challenge,
            } => write!(
                f,
                "{host} returned HTTP {status}{}: {detail}",
                Self::status_hint(host, *status, *challenge)
            ),
            Self::Transport { host, message } => write!(f, "{host}: request failed: {message}"),
            Self::Parse { host, error } => write!(f, "{host}: {error}"),
            Self::NotFound { id, tried } => {
                write!(f, "{id} was not found; tried {}", tried.join("; "))
            }
        }
    }
}

impl std::error::Error for PaperError {}

impl From<IdError> for PaperError {
    fn from(e: IdError) -> Self {
        Self::Id(e)
    }
}

/// First 160 characters of a body, whitespace collapsed; HTML is named as such.
fn snippet(body: &str) -> String {
    let head = body.trim_start();
    if head.starts_with('<') {
        return "an HTML page, not the API's JSON".to_owned();
    }
    let flat: String = head.split_whitespace().collect::<Vec<_>>().join(" ");
    flat.chars().take(160).collect()
}

/// Resolves papers over a fetch backend.
pub struct PaperClient<B: FetchBackend + ?Sized> {
    backend: Arc<B>,
    cfg: PaperConfig,
}

impl<B: FetchBackend + ?Sized> PaperClient<B> {
    #[must_use]
    pub fn new(backend: Arc<B>, cfg: PaperConfig) -> Self {
        Self { backend, cfg }
    }

    fn key(&self) -> Option<&str> {
        self.cfg.api_key.as_deref()
    }

    async fn get(&self, host: &'static str, url: &str) -> Result<String, PaperError> {
        let opts = FetchOptions {
            user_agent: Some(self.cfg.user_agent.clone()),
            follow_redirects: true,
            max_redirects: 3,
            timeout_ms: self.cfg.timeout_ms,
            extra_headers: Some(vec![("Accept".to_owned(), "application/json".to_owned())]),
            ..Default::default()
        };
        let resp: FetchResponse = self
            .backend
            .fetch(url, &opts)
            .await
            .map_err(|message| PaperError::Transport { host, message })?;
        let body = String::from_utf8_lossy(&resp.body).into_owned();
        if resp.status == 200 {
            return Ok(body);
        }
        let challenge = resp.headers.iter().any(|(k, v)| {
            k.eq_ignore_ascii_case("cf-mitigated") && v.eq_ignore_ascii_case("challenge")
        });
        Err(PaperError::Status {
            host,
            status: resp.status,
            detail: snippet(&body),
            challenge,
        })
    }

    /// Resolves one paper and the lists asked for.
    ///
    /// # Errors
    ///
    /// `NotFound` when no service holds the paper, naming each service tried and why it did not
    /// answer; the other variants when the only service reachable failed.
    pub async fn resolve(&self, req: &Request) -> Result<Resolution, PaperError> {
        let mut notes = Vec::new();
        let paper = self.paper(&req.id, &mut notes).await?;
        let mut out = Resolution {
            id: req.id.label(),
            paper,
            references: None,
            cited_by: None,
            similar: None,
            notes,
        };
        let graph = out.paper.source == "openalex" && out.paper.openalex_id.is_some();
        let wants = [
            ("references", req.references),
            ("cited-by", req.cited_by),
            ("similar", req.similar),
        ];
        if !graph {
            for (name, asked) in wants {
                if asked {
                    out.notes.push(format!(
                        "{name} not returned: the citation graph comes from OpenAlex and this record came from {}",
                        out.paper.source
                    ));
                }
            }
            return Ok(out);
        }
        if req.references {
            let ids = out.paper.referenced_works.clone();
            let total = out.paper.references_count.unwrap_or(ids.len() as u64);
            out.references = Some(
                self.listed(&ids, total, req.max, "references", &mut out.notes)
                    .await,
            );
        }
        if req.similar {
            let ids = out.paper.related_works.clone();
            let total = ids.len() as u64;
            out.similar = Some(
                self.listed(&ids, total, req.max, "similar", &mut out.notes)
                    .await,
            );
        }
        if req.cited_by {
            let wid = out.paper.openalex_id.clone().unwrap_or_default();
            let known = out.paper.cited_by_count.unwrap_or(0);
            out.cited_by = Some(self.cited_by(&wid, req.max, known, &mut out.notes).await);
        }
        Ok(out)
    }

    /// The paper itself: OpenAlex first, then the fallback for the identifier's kind.
    async fn paper(&self, id: &PaperId, notes: &mut Vec<String>) -> Result<Paper, PaperError> {
        let doi = id.lookup_doi();
        let first = match self
            .get(OPENALEX_HOST, &sources::work_url(&doi, self.key()))
            .await
        {
            Ok(body) => {
                return sources::parse_work(&body).map_err(|error| PaperError::Parse {
                    host: OPENALEX_HOST,
                    error,
                })
            }
            Err(e) => e,
        };
        let mut tried = vec![first.to_string()];
        let fallback = match id {
            PaperId::Arxiv { id: a, version } => {
                let v = version.map_or_else(String::new, |v| format!("v{v}"));
                self.arxiv_paper(a, &format!("{a}{v}"))
                    .await
                    .map_err(|e| format!("arxiv.org: {e}"))
            }
            PaperId::Doi(d) => match self.get(CROSSREF_HOST, &sources::crossref_url(d)).await {
                Ok(body) => sources::parse_crossref(&body).map_err(|error| {
                    PaperError::Parse {
                        host: CROSSREF_HOST,
                        error,
                    }
                    .to_string()
                }),
                Err(e) => Err(e.to_string()),
            },
        };
        match fallback {
            Ok(p) => {
                notes.push(format!(
                    "OpenAlex gave no record ({first}); metadata is from {}",
                    p.source
                ));
                Ok(p)
            }
            Err(why) => {
                tried.push(why);
                Err(PaperError::NotFound {
                    id: id.label(),
                    tried,
                })
            }
        }
    }

    async fn arxiv_paper(&self, canonical: &str, raw: &str) -> Result<Paper, String> {
        let client = ArxivClient::new(Arc::clone(&self.backend), ArxivConfig::default());
        let papers: Vec<ArxivPaper> = client
            .lookup(&[raw.to_owned()])
            .await
            .map_err(|e| e.to_string())?;
        let p = papers
            .into_iter()
            .find(|p| p.id == canonical)
            .ok_or_else(|| format!("arXiv returned no record for {canonical}"))?;
        Ok(Paper {
            source: "arxiv",
            doi: p.doi.map(|d| d.to_ascii_lowercase()),
            arxiv: Some(p.id),
            title: p.title,
            authors: p.authors.into_iter().map(|a| a.name).collect(),
            year: p.published.get(..4).and_then(|y| y.parse().ok()),
            date: p.published.get(..10).map(str::to_owned),
            venue: p.journal_ref,
            abstract_text: (!p.abstract_text.is_empty()).then_some(p.abstract_text),
            pdf_url: Some(p.pdf_url),
            ..Paper::default()
        })
    }

    /// A list given as OpenAlex ids: the first `max`, looked up in batches, in the order given.
    async fn listed(
        &self,
        ids: &[String],
        total: u64,
        max: usize,
        name: &str,
        notes: &mut Vec<String>,
    ) -> Listing {
        let wanted = &ids[..ids.len().min(max)];
        let mut found: Vec<Brief> = Vec::new();
        for chunk in wanted.chunks(sources::BATCH) {
            let url = sources::batch_url(chunk, self.key());
            match self.get(OPENALEX_HOST, &url).await {
                Ok(body) => match sources::parse_page(&body) {
                    Ok(page) => found.extend(page.items),
                    Err(error) => {
                        notes.push(format!("{name}: a batch could not be read: {error}"));
                    }
                },
                Err(e) => notes.push(format!("{name}: a batch failed: {e}")),
            }
        }
        // OpenAlex answers a batch in its own order; the list keeps the order the paper gave.
        let mut ordered: Vec<Brief> = Vec::with_capacity(found.len());
        for id in wanted {
            if let Some(i) = found
                .iter()
                .position(|b| b.openalex_id.as_deref() == Some(id.as_str()))
            {
                ordered.push(found.swap_remove(i));
            }
        }
        let unresolved = wanted.len() - ordered.len();
        if unresolved > 0 {
            notes.push(format!(
                "{name}: {unresolved} of {} ids returned no record",
                wanted.len()
            ));
        }
        Listing {
            total,
            returned: ordered.len(),
            truncated: (ordered.len() as u64) < total,
            unresolved,
            items: ordered,
        }
    }

    /// The works citing `openalex_id`, paged until `max` or the end. A page that fails ends the
    /// list with what was read and a note, not with an error that discards it.
    async fn cited_by(
        &self,
        openalex_id: &str,
        max: usize,
        known_total: u64,
        notes: &mut Vec<String>,
    ) -> Listing {
        let mut items: Vec<Brief> = Vec::new();
        let mut total = known_total;
        let mut cursor = "*".to_owned();
        let mut pages = 0_usize;
        let page_limit = max.div_ceil(sources::PAGE) + 1;
        while items.len() < max && pages < page_limit {
            pages += 1;
            let want = (max - items.len()).min(sources::PAGE);
            let url = sources::cited_by_url(openalex_id, &cursor, want, self.key());
            let page = match self.get(OPENALEX_HOST, &url).await {
                Ok(body) => match sources::parse_page(&body) {
                    Ok(p) => p,
                    Err(error) => {
                        notes.push(format!(
                            "cited-by stopped after {} items: {error}",
                            items.len()
                        ));
                        break;
                    }
                },
                Err(e) => {
                    notes.push(format!("cited-by stopped after {} items: {e}", items.len()));
                    break;
                }
            };
            total = page.total;
            let empty = page.items.is_empty();
            items.extend(page.items);
            match page.next_cursor {
                Some(next) if !empty && next != cursor => cursor = next,
                _ => break,
            }
        }
        items.truncate(max);
        Listing {
            total,
            returned: items.len(),
            truncated: (items.len() as u64) < total,
            unresolved: 0,
            items,
        }
    }
}

#[cfg(test)]
mod tests;
