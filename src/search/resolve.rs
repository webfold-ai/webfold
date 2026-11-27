//! Source-specific resolvers: turn one canonical URL into the candidate fetches worth trying, in
//! order, and read the lookup responses (Crossref, Unpaywall, PMC id converter) that lead to more.
//!
//! Resolution is separate from execution and egress. Nothing here touches the network; the router
//! runs the candidates under the host's policy. A publisher page that sits behind a bot wall is
//! reached through its DOI → open-access copy, not through a heavier route to the same page.

use serde_json::Value;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// A document whose text is the answer; extraction must verify it.
    Fulltext,
    /// An API response carrying bibliographic metadata (title, abstract).
    Metadata,
    /// An API response that only names further candidates (Unpaywall, PMC id converter).
    Lookup,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Candidate {
    pub url: String,
    pub kind: Kind,
    /// Which resolver produced it, for the manifest.
    pub via: &'static str,
}

fn cand(url: impl Into<String>, kind: Kind, via: &'static str) -> Candidate {
    Candidate {
        url: url.into(),
        kind,
        via,
    }
}

/// Percent-encode a DOI for use inside a path or query (slashes stay; they are part of a DOI path).
pub(crate) fn enc(s: &str) -> String {
    s.bytes()
        .map(|b| match b {
            b'A'..=b'Z'
            | b'a'..=b'z'
            | b'0'..=b'9'
            | b'-'
            | b'_'
            | b'.'
            | b'~'
            | b'/'
            | b':'
            | b'('
            | b')'
            | b';' => (b as char).to_string(),
            _ => format!("%{b:02X}"),
        })
        .collect()
}

/// The DOI a publisher URL implies, when its scheme is mechanical.
fn publisher_doi(host: &str, path: &str) -> Option<String> {
    let seg = path.trim_matches('/');
    match host {
        "www.nature.com" | "nature.com" => seg.strip_prefix("articles/").map(|id| {
            format!(
                "10.1038/{}",
                id.split('/').next().unwrap_or(id).to_ascii_lowercase()
            )
        }),
        "link.springer.com" => seg
            .strip_prefix("article/")
            .filter(|d| d.starts_with("10."))
            .map(str::to_ascii_lowercase),
        _ => None,
    }
}

/// Candidate fetches for `canonical`, best first. Always non-empty for an http(s) URL.
#[must_use]
pub fn plan(canonical: &str, contact_email: Option<&str>) -> Vec<Candidate> {
    let Ok(u) = url::Url::parse(canonical) else {
        return vec![];
    };
    let host = u.host_str().unwrap_or("").to_ascii_lowercase();
    let path = u.path().to_string();
    let mut out = Vec::new();
    let doi_plan = |doi: &str, out: &mut Vec<Candidate>| {
        out.push(cand(
            format!("https://api.crossref.org/works/{}", enc(doi)),
            Kind::Metadata,
            "crossref",
        ));
        if let Some(mail) = contact_email {
            out.push(cand(
                format!(
                    "https://api.unpaywall.org/v2/{}?email={}",
                    enc(doi),
                    enc(mail)
                ),
                Kind::Lookup,
                "unpaywall",
            ));
        }
    };
    if host == "doi.org" {
        let doi = path.trim_start_matches('/');
        doi_plan(doi, &mut out);
        out.push(cand(canonical, Kind::Fulltext, "doi-redirect"));
    } else if let Some(doi) = publisher_doi(&host, &path) {
        doi_plan(&doi, &mut out);
        out.push(cand(canonical, Kind::Fulltext, "publisher"));
    } else if host == "arxiv.org" {
        let id = path.trim_start_matches("/abs/");
        out.push(cand(
            format!("https://arxiv.org/pdf/{id}"),
            Kind::Fulltext,
            "arxiv-pdf",
        ));
        out.push(cand(
            format!("https://export.arxiv.org/api/query?id_list={id}"),
            Kind::Metadata,
            "arxiv-api",
        ));
    } else if host == "pubmed.ncbi.nlm.nih.gov" {
        let id = path.trim_matches('/');
        out.push(cand(
            format!(
                "https://pmc.ncbi.nlm.nih.gov/tools/idconv/api/v1/articles/?ids={id}&format=json"
            ),
            Kind::Lookup,
            "pmc-idconv",
        ));
        out.push(cand(format!("https://eutils.ncbi.nlm.nih.gov/entrez/eutils/efetch.fcgi?db=pubmed&id={id}&retmode=xml"), Kind::Metadata, "pubmed-efetch"));
    } else if host == "pmc.ncbi.nlm.nih.gov" {
        out.push(cand(canonical, Kind::Fulltext, "pmc"));
    } else if host == "github.com" {
        let parts: Vec<&str> = path.trim_matches('/').split('/').collect();
        match parts.as_slice() {
            [owner, repo] => {
                out.push(cand(
                    format!("https://raw.githubusercontent.com/{owner}/{repo}/HEAD/README.md"),
                    Kind::Fulltext,
                    "github-readme",
                ));
                out.push(cand(
                    format!("https://api.github.com/repos/{owner}/{repo}"),
                    Kind::Metadata,
                    "github-api",
                ));
            }
            [owner, repo, "blob", rest @ ..] if !rest.is_empty() => {
                out.push(cand(
                    format!(
                        "https://raw.githubusercontent.com/{owner}/{repo}/{}",
                        rest.join("/")
                    ),
                    Kind::Fulltext,
                    "github-raw",
                ));
            }
            _ => out.push(cand(canonical, Kind::Fulltext, "direct")),
        }
    } else if host == "aclanthology.org" {
        let id = path.trim_matches('/').trim_end_matches(".pdf");
        out.push(cand(
            format!("https://aclanthology.org/{id}.pdf"),
            Kind::Fulltext,
            "acl-pdf",
        ));
        out.push(cand(
            format!("https://aclanthology.org/{id}/"),
            Kind::Fulltext,
            "acl-page",
        ));
    } else {
        out.push(cand(canonical, Kind::Fulltext, "direct"));
    }
    out
}

/// Strip JATS/HTML tags from a Crossref abstract and collapse whitespace.
fn strip_tags(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut in_tag = false;
    for c in s.chars() {
        match c {
            '<' => in_tag = true,
            '>' => in_tag = false,
            c if !in_tag => out.push(c),
            _ => {}
        }
    }
    out.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Title and abstract of a Crossref `works/{doi}` response, as text. `None` when it has no title.
#[must_use]
pub fn crossref_text(body: &str) -> Option<String> {
    let v: Value = serde_json::from_str(body).ok()?;
    let m = v.get("message")?;
    let title = m.get("title")?.as_array()?.first()?.as_str()?.trim();
    if title.is_empty() {
        return None;
    }
    let mut text = format!("# {title}\n");
    if let Some(a) = m.get("abstract").and_then(Value::as_str) {
        text.push('\n');
        text.push_str(&strip_tags(a));
        text.push('\n');
    }
    Some(text)
}

/// Full-text links Crossref lists (`link[]` with a text/html or pdf content type).
#[must_use]
pub fn crossref_links(body: &str) -> Vec<Candidate> {
    let Ok(v) = serde_json::from_str::<Value>(body) else {
        return vec![];
    };
    v["message"]["link"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|l| {
            let url = l.get("URL")?.as_str()?;
            let ct = l.get("content-type").and_then(Value::as_str).unwrap_or("");
            (ct.contains("html") || ct.contains("pdf") || ct == "unspecified")
                .then(|| cand(url, Kind::Fulltext, "crossref-link"))
        })
        .collect()
}

/// Open-access locations from an Unpaywall response, PDF first, repository copies before publisher pages.
#[must_use]
pub fn unpaywall_links(body: &str) -> Vec<Candidate> {
    let Ok(v) = serde_json::from_str::<Value>(body) else {
        return vec![];
    };
    let mut locs: Vec<&Value> = v["oa_locations"].as_array().into_iter().flatten().collect();
    // repositories are open copies; publisher locations are the ones most likely to be walled
    locs.sort_by_key(|l| l["host_type"].as_str() != Some("repository"));
    let mut out = Vec::new();
    for l in locs {
        for key in ["url_for_pdf", "url"] {
            if let Some(u) = l.get(key).and_then(Value::as_str) {
                if !out.iter().any(|c: &Candidate| c.url == u) {
                    out.push(cand(u, Kind::Fulltext, "unpaywall"));
                }
            }
        }
    }
    out
}

/// The PMC article page for a PMID, from the PMC id converter.
#[must_use]
pub fn idconv_links(body: &str) -> Vec<Candidate> {
    let Ok(v) = serde_json::from_str::<Value>(body) else {
        return vec![];
    };
    v["records"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|r| r.get("pmcid").and_then(Value::as_str))
        .map(|id| {
            cand(
                format!("https://pmc.ncbi.nlm.nih.gov/articles/{id}/"),
                Kind::Fulltext,
                "pmc-idconv",
            )
        })
        .collect()
}

/// Follow-up candidates a Lookup (or a Crossref metadata response) yields.
#[must_use]
pub fn follow_ups(c: &Candidate, body: &str) -> Vec<Candidate> {
    match c.via {
        "unpaywall" => unpaywall_links(body),
        "pmc-idconv" => idconv_links(body),
        "crossref" => crossref_links(body),
        _ => vec![],
    }
}

/// Text of a Metadata candidate's response (title and abstract), or `None` if unreadable.
#[must_use]
pub fn metadata_text(c: &Candidate, body: &str) -> Option<String> {
    match c.via {
        "crossref" => crossref_text(body),
        "arxiv-api" => {
            let title = between(body, "<title>", "</title>", 1)?;
            let summary = between(body, "<summary>", "</summary>", 0)?;
            Some(format!(
                "# {}\n\n{}\n",
                title.trim(),
                summary.split_whitespace().collect::<Vec<_>>().join(" ")
            ))
        }
        "pubmed-efetch" => {
            let title = between(body, "<ArticleTitle>", "</ArticleTitle>", 0)?;
            let abs = between(body, "<AbstractText", "</AbstractText>", 0)
                .map(|a| a.split_once('>').map_or(a.clone(), |(_, t)| t.to_string()))
                .unwrap_or_default();
            Some(format!(
                "# {}\n\n{}\n",
                strip_tags(&title),
                strip_tags(&abs)
            ))
        }
        "github-api" => {
            let v: Value = serde_json::from_str(body).ok()?;
            let name = v.get("full_name")?.as_str()?;
            Some(format!(
                "# {name}\n\n{}\n",
                v.get("description").and_then(Value::as_str).unwrap_or("")
            ))
        }
        _ => None,
    }
}

/// The text between the `skip`+1-th `open` and the next `close`.
fn between(s: &str, open: &str, close: &str, skip: usize) -> Option<String> {
    let mut rest = s;
    for _ in 0..=skip {
        let i = rest.find(open)?;
        rest = &rest[i + open.len()..];
    }
    let j = rest.find(close)?;
    Some(rest[..j].to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn urls(v: &[Candidate]) -> Vec<&str> {
        v.iter().map(|c| c.url.as_str()).collect()
    }

    #[test]
    fn doi_plans_go_through_the_apis_before_the_publisher_page() {
        let p = plan(
            "https://doi.org/10.1038/s41586-020-2649-2",
            Some("me@example.org"),
        );
        assert_eq!(p[0].via, "crossref");
        assert_eq!(
            p[0].url,
            "https://api.crossref.org/works/10.1038/s41586-020-2649-2"
        );
        assert_eq!(p[1].via, "unpaywall");
        assert!(p[1].url.ends_with("?email=me%40example.org"));
        assert_eq!(p.last().unwrap().via, "doi-redirect");
        // without a contact address Unpaywall is not called at all
        assert!(plan("https://doi.org/10.1038/x", None)
            .iter()
            .all(|c| c.via != "unpaywall"));
    }

    #[test]
    fn nature_and_springer_resolve_by_doi_not_by_hammering_the_page() {
        let n = plan("https://www.nature.com/articles/s41586-020-2649-2", None);
        assert_eq!(
            n[0].url,
            "https://api.crossref.org/works/10.1038/s41586-020-2649-2"
        );
        assert_eq!(n.last().unwrap().via, "publisher");
        let s = plan(
            "https://link.springer.com/article/10.1007/s00521-020-05123-4",
            None,
        );
        assert_eq!(
            s[0].url,
            "https://api.crossref.org/works/10.1007/s00521-020-05123-4"
        );
    }

    #[test]
    fn arxiv_pubmed_pmc_github_acl_and_plain_sources() {
        assert_eq!(
            urls(&plan("https://arxiv.org/abs/1706.03762", None)),
            [
                "https://arxiv.org/pdf/1706.03762",
                "https://export.arxiv.org/api/query?id_list=1706.03762"
            ]
        );
        let pm = plan("https://pubmed.ncbi.nlm.nih.gov/12345678/", None);
        assert_eq!(pm[0].kind, Kind::Lookup);
        assert!(pm[1].url.contains("efetch.fcgi?db=pubmed&id=12345678"));
        assert_eq!(
            plan("https://pmc.ncbi.nlm.nih.gov/articles/PMC123456/", None)[0].via,
            "pmc"
        );
        let gh = plan("https://github.com/rust-lang/rust", None);
        assert_eq!(
            gh[0].url,
            "https://raw.githubusercontent.com/rust-lang/rust/HEAD/README.md"
        );
        assert_eq!(gh[1].via, "github-api");
        assert_eq!(
            plan("https://github.com/o/r/blob/main/src/lib.rs", None)[0].url,
            "https://raw.githubusercontent.com/o/r/main/src/lib.rs"
        );
        assert_eq!(
            urls(&plan("https://aclanthology.org/2020.acl-main.1/", None)),
            [
                "https://aclanthology.org/2020.acl-main.1.pdf",
                "https://aclanthology.org/2020.acl-main.1/"
            ]
        );
        assert_eq!(
            urls(&plan("https://www.anthropic.com/news/x", None)),
            ["https://www.anthropic.com/news/x"]
        );
        assert!(plan("not a url", None).is_empty());
    }

    #[test]
    fn crossref_response_yields_text_and_links() {
        let body = r#"{"message":{"title":["Attention Is All You Need"],"abstract":"<jats:p>The dominant   sequence <jats:italic>models</jats:italic>.</jats:p>","link":[{"URL":"https://example.org/p.pdf","content-type":"application/pdf"},{"URL":"https://example.org/x.xml","content-type":"application/xml"}]}}"#;
        assert_eq!(
            crossref_text(body).unwrap(),
            "# Attention Is All You Need\n\nThe dominant sequence models.\n"
        );
        assert_eq!(urls(&crossref_links(body)), ["https://example.org/p.pdf"]);
        assert_eq!(crossref_text(r#"{"message":{"title":[]}}"#), None);
        assert_eq!(crossref_text("<html>"), None);
    }

    #[test]
    fn unpaywall_prefers_repository_copies_and_pdfs() {
        let body = r#"{"oa_locations":[{"host_type":"publisher","url_for_pdf":null,"url":"https://pub.example/a"},{"host_type":"repository","url_for_pdf":"https://repo.example/a.pdf","url":"https://repo.example/a"}]}"#;
        assert_eq!(
            urls(&unpaywall_links(body)),
            [
                "https://repo.example/a.pdf",
                "https://repo.example/a",
                "https://pub.example/a"
            ]
        );
        assert!(unpaywall_links("{}").is_empty());
    }

    #[test]
    fn idconv_and_metadata_parsers() {
        let c = plan("https://pubmed.ncbi.nlm.nih.gov/12345678/", None)[0].clone();
        assert_eq!(
            urls(&follow_ups(
                &c,
                r#"{"records":[{"pmid":"12345678","pmcid":"PMC999"}]}"#
            )),
            ["https://pmc.ncbi.nlm.nih.gov/articles/PMC999/"]
        );
        assert!(follow_ups(&c, r#"{"records":[{"pmid":"1","status":"error"}]}"#).is_empty());
        let a = plan("https://arxiv.org/abs/1706.03762", None)[1].clone();
        let feed = "<feed><title>ArXiv Query</title><entry><title>Attention Is All You Need</title><summary>  The dominant\n sequence models. </summary></entry></feed>";
        assert_eq!(
            metadata_text(&a, feed).unwrap(),
            "# ArXiv Query\n\nThe dominant sequence models.\n"
                .replace("ArXiv Query", "Attention Is All You Need")
        );
        let pm = plan("https://pubmed.ncbi.nlm.nih.gov/1/", None)[1].clone();
        assert_eq!(metadata_text(&pm, "<ArticleTitle>T <i>x</i></ArticleTitle><AbstractText Label=\"A\">Body.</AbstractText>").unwrap(), "# T x\n\nBody.\n");
        let gh = plan("https://github.com/o/r", None)[1].clone();
        assert_eq!(
            metadata_text(&gh, r#"{"full_name":"o/r","description":"d"}"#).unwrap(),
            "# o/r\n\nd\n"
        );
    }
}
