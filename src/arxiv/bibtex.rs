//! A BibTeX entry for a paper from its arXiv metadata.
//!
//! This is the paper's own citation (title, authors, year, identifier), built from the API
//! record. It is not the bibliography the paper cites; that lives in the paper's LaTeX source.
//! The shape follows what arXiv's own export writes: an `@misc` with `eprint`, `archivePrefix`
//! and `primaryClass`.

use super::atom::Paper;

/// Words skipped when picking the title word for the citation key.
const STOP: &[&str] = &[
    "a", "an", "the", "on", "of", "for", "and", "in", "to", "with", "from", "by", "is", "are",
];

/// The BibTeX entry for `paper`. `version` is added to `eprint` when the caller asked for one.
#[must_use]
pub fn entry(paper: &Paper, version: Option<u32>) -> String {
    let eprint = match version {
        Some(v) => format!("{}v{v}", paper.id),
        None => paper.id.clone(),
    };
    let mut fields: Vec<(&str, String)> = Vec::new();
    if !paper.title.trim().is_empty() {
        fields.push(("title", value(&paper.title)));
    }
    if !paper.authors.is_empty() {
        let names: Vec<String> = paper.authors.iter().map(|a| value(&a.name)).collect();
        fields.push(("author", names.join(" and ")));
    }
    if let Some(year) = year(paper) {
        fields.push(("year", year.to_owned()));
    }
    fields.push(("eprint", eprint));
    fields.push(("archivePrefix", "arXiv".to_owned()));
    if let Some(class) = primary_class(paper) {
        fields.push(("primaryClass", class));
    }
    fields.push(("url", paper.url.clone()));
    if let Some(doi) = paper.doi.as_deref().filter(|d| !d.trim().is_empty()) {
        fields.push(("doi", value(doi)));
    }
    if let Some(j) = paper
        .journal_ref
        .as_deref()
        .filter(|j| !j.trim().is_empty())
    {
        fields.push(("note", value(j)));
    }
    let body: Vec<String> = fields
        .into_iter()
        .map(|(k, v)| format!("  {k} = {{{v}}}"))
        .collect();
    format!("@misc{{{},\n{}\n}}", key(paper), body.join(",\n"))
}

fn year(paper: &Paper) -> Option<&str> {
    let y = paper.published.get(..4)?;
    y.bytes().all(|b| b.is_ascii_digit()).then_some(y)
}

/// The listed primary category, or for an old-style id the archive before the slash.
fn primary_class(paper: &Paper) -> Option<String> {
    paper
        .categories
        .first()
        .cloned()
        .or_else(|| paper.id.split_once('/').map(|(a, _)| a.to_owned()))
}

/// `surname` + `year` + first significant title word, ASCII lowercase; the id when those are empty.
fn key(paper: &Paper) -> String {
    let surname = paper
        .authors
        .first()
        .and_then(|a| a.name.split_whitespace().last())
        .map(ascii_alnum)
        .unwrap_or_default();
    let word = paper
        .title
        .split(|c: char| !c.is_alphanumeric())
        .map(ascii_alnum)
        .find(|w| w.len() > 1 && !STOP.contains(&w.as_str()))
        .unwrap_or_default();
    let year = year(paper).unwrap_or("");
    let k = format!("{surname}{year}{word}");
    if k.is_empty() {
        format!("arxiv_{}", paper.id.replace(['/', '.'], "_"))
    } else {
        k
    }
}

fn ascii_alnum(s: &str) -> String {
    s.chars()
        .filter(char::is_ascii_alphanumeric)
        .collect::<String>()
        .to_ascii_lowercase()
}

/// A field value: whitespace collapsed, `& % #` escaped, and braces dropped if they do not balance
/// (an unbalanced brace would break the entry). TeX in titles, such as `$\alpha$`, is kept.
fn value(raw: &str) -> String {
    let collapsed = raw.split_whitespace().collect::<Vec<_>>().join(" ");
    let mut depth = 0i32;
    let mut balanced = true;
    for c in collapsed.chars() {
        match c {
            '{' => depth += 1,
            '}' => {
                depth -= 1;
                if depth < 0 {
                    balanced = false;
                }
            }
            _ => {}
        }
    }
    balanced &= depth == 0;
    let mut out = String::with_capacity(collapsed.len());
    let mut prev = ' ';
    for c in collapsed.chars() {
        match c {
            '{' | '}' if !balanced => {}
            '&' | '%' | '#' if prev != '\\' => {
                out.push('\\');
                out.push(c);
            }
            _ => out.push(c),
        }
        prev = c;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::arxiv::atom::Author;

    fn paper() -> Paper {
        let mut p = Paper::bare("2103.12345");
        p.title = "Attention  Is\nAll You Need & More".into();
        p.authors = vec![
            Author {
                name: "Ada Lovelace".into(),
                affiliations: vec![],
            },
            Author {
                name: "Charles Babbage".into(),
                affiliations: vec![],
            },
        ];
        p.published = "2021-03-23T00:00:00Z".into();
        p.categories = vec!["cs.LG".into(), "stat.ML".into()];
        p
    }

    #[test]
    fn writes_an_arxiv_style_misc_entry() {
        let e = entry(&paper(), None);
        assert!(e.starts_with("@misc{lovelace2021attention,\n"), "{e}");
        assert!(
            e.contains("title = {Attention Is All You Need \\& More}"),
            "{e}"
        );
        assert!(
            e.contains("author = {Ada Lovelace and Charles Babbage}"),
            "{e}"
        );
        assert!(e.contains("year = {2021}"));
        assert!(e.contains("eprint = {2103.12345}"));
        assert!(e.contains("archivePrefix = {arXiv}"));
        assert!(e.contains("primaryClass = {cs.LG}"));
        assert!(e.contains("url = {https://arxiv.org/abs/2103.12345}"));
        assert!(e.ends_with("\n}"));
    }

    #[test]
    fn a_requested_version_goes_into_eprint() {
        assert!(entry(&paper(), Some(2)).contains("eprint = {2103.12345v2}"));
    }

    #[test]
    fn doi_and_journal_reference_are_kept() {
        let mut p = paper();
        p.doi = Some("10.1000/xyz".into());
        p.journal_ref = Some("Nature 1, 2 (2021)".into());
        let e = entry(&p, None);
        assert!(e.contains("doi = {10.1000/xyz}"));
        assert!(e.contains("note = {Nature 1, 2 (2021)}"));
    }

    #[test]
    fn old_style_ids_take_the_archive_as_primary_class() {
        let mut p = Paper::bare("hep-th/9901001");
        p.title = "Strings".into();
        let e = entry(&p, None);
        assert!(e.contains("primaryClass = {hep-th}"), "{e}");
        assert!(e.contains("eprint = {hep-th/9901001}"));
    }

    #[test]
    fn tex_in_a_title_survives_and_unbalanced_braces_do_not() {
        let mut p = paper();
        p.title = r"On $\alpha$-stable {laws".into();
        let e = entry(&p, None);
        assert!(e.contains(r"title = {On $\alpha$-stable laws}"), "{e}");
        p.title = r"Already \& escaped, {kept} 100%".into();
        let e = entry(&p, None);
        assert!(
            e.contains(r"title = {Already \& escaped, {kept} 100\%}"),
            "{e}"
        );
    }

    #[test]
    fn with_no_metadata_the_key_falls_back_to_the_id() {
        let e = entry(&Paper::bare("hep-th/9901001"), None);
        assert!(e.starts_with("@misc{arxiv_hep-th_9901001"), "{e}");
    }
}
