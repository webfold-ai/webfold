//! arXiv HTML (LaTeXML) preparation around webfold's own HTML-to-markdown renderer.
//!
//! Port of the reference crate's `html.rs` helpers: `<article>` extraction, in-page citation
//! link unwrapping, TeX formula preservation through the converter (each `<math>` becomes a
//! placeholder and is restored from its `alttext`), and cleanup of MathJax rendering residue.
//! The conversion itself is webfold's `html_extract::render`, called from `arxiv::client`.

/// Placeholder marker. Plain alphanumerics, so no markdown renderer escapes it.
const MATH_PLACEHOLDER: &str = "ARXIVMATHPLACEHOLDER";

/// HTML ready for conversion, plus the TeX of every formula it had.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Prepared {
    pub html: String,
    /// `$...$` / `$$...$$` strings, indexed by the placeholder number.
    pub formulas: Vec<String>,
}

/// Extracts the article body, unwraps internal `#` links and swaps `<math>` for placeholders.
#[must_use]
pub fn prepare(html: &str) -> Prepared {
    let article = extract_article(html).unwrap_or(html);
    let unwrapped = unwrap_internal_links(article);
    let (html, formulas) = extract_math(&unwrapped);
    Prepared { html, formulas }
}

/// Puts formulas back in place of their placeholders and cleans rendering residue.
#[must_use]
pub fn finish(markdown: &str, formulas: &[String]) -> String {
    clean_latex_artifacts(&restore_math(markdown, formulas))
}

fn extract_article(html: &str) -> Option<&str> {
    let start = html.find("<article")?;
    let end = html.rfind("</article>")?;
    (end >= start).then(|| &html[start..end + "</article>".len()])
}

/// Replaces each `<math alttext="...">...</math>` with a placeholder and returns its TeX.
/// LaTeXML emits MathML plus a TeX annotation; without this the converter renders both.
fn extract_math(html: &str) -> (String, Vec<String>) {
    let mut out = String::with_capacity(html.len());
    let mut formulas = Vec::new();
    let mut rest = html;
    while let Some(start) = rest.find("<math") {
        let after = &rest[start..];
        let (Some(open_end), Some(close)) = (after.find('>'), after.find("</math>")) else {
            break;
        };
        if close < open_end {
            break;
        }
        let open_tag = &after[..open_end];
        let Some(tex) = attr(open_tag, "alttext") else {
            // No TeX source: keep the element as it is.
            out.push_str(&rest[..start + open_end + 1]);
            rest = &rest[start + open_end + 1..];
            continue;
        };
        let delim = if open_tag.contains("display=\"block\"") {
            "$$"
        } else {
            "$"
        };
        out.push_str(&rest[..start]);
        out.push_str(MATH_PLACEHOLDER);
        out.push_str(&formulas.len().to_string());
        out.push('X');
        formulas.push(format!("{delim}{}{delim}", decode_entities(tex).trim()));
        rest = &after[close + "</math>".len()..];
    }
    out.push_str(rest);
    (out, formulas)
}

fn restore_math(md: &str, formulas: &[String]) -> String {
    if formulas.is_empty() {
        return md.to_owned();
    }
    let mut out = String::with_capacity(md.len());
    let mut rest = md;
    while let Some(pos) = rest.find(MATH_PLACEHOLDER) {
        out.push_str(&rest[..pos]);
        let after = &rest[pos + MATH_PLACEHOLDER.len()..];
        let digits = after.bytes().take_while(u8::is_ascii_digit).count();
        let formula = after[..digits]
            .parse::<usize>()
            .ok()
            .and_then(|i| formulas.get(i))
            .filter(|_| after[digits..].starts_with('X'));
        if let Some(formula) = formula {
            out.push_str(formula);
            rest = &after[digits + 1..];
        } else {
            // A stray marker that matches no formula is left as written.
            out.push_str(MATH_PLACEHOLDER);
            rest = after;
        }
    }
    out.push_str(rest);
    out
}

/// `<a href="#...">text</a>` becomes `text`: in-page anchors (citations, figure and section
/// cross-references) mean nothing outside the page and cost many tokens as link residue.
fn unwrap_internal_links(html: &str) -> String {
    let mut out = String::with_capacity(html.len());
    let mut rest = html;
    while let Some(start) = rest.find("<a ") {
        let after = &rest[start..];
        let Some(open_end) = after.find('>') else {
            break;
        };
        let internal = attr(&after[..open_end], "href").is_some_and(|h| h.starts_with('#'));
        out.push_str(&rest[..start]);
        if internal {
            let body = &after[open_end + 1..];
            if let Some(close) = body.find("</a>") {
                out.push_str(&body[..close]);
                rest = &body[close + "</a>".len()..];
                continue;
            }
        }
        out.push_str(&after[..=open_end]);
        rest = &after[open_end + 1..];
    }
    out.push_str(rest);
    out
}

/// Value of a double-quoted attribute in an opening tag.
fn attr<'a>(tag: &'a str, name: &str) -> Option<&'a str> {
    let needle = format!(" {name}=\"");
    let start = tag.find(&needle)? + needle.len();
    let len = tag[start..].find('"')?;
    Some(&tag[start..start + len])
}

fn decode_entities(s: &str) -> String {
    s.replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
        .replace("&amp;", "&")
}

/// Removes MathJax and LaTeXML residue that survives conversion (`POSTSUBSCRIPT`, `start_{`).
fn clean_latex_artifacts(text: &str) -> String {
    text.replace("\\\\", "\\")
        .replace("italic\\_", "_")
        .replace("italic_", "_")
        .replace("POSTSUBSCRIPT", "")
        .replace("POSTSUPERSCRIPT", "")
        .replace("startsubscript", "")
        .replace("endsubscript", "")
        .replace("start_SUP", "")
        .replace("end_SUP", "")
        .replace("start_POST", "")
        .replace("end_POST", "")
        .replace("start^{", "{")
        .replace("end^{", "}")
        .replace("start_{", "{")
        .replace("end_{", "}")
        .replace("\\ \\ ", " ")
        .replace("  ", " ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn article_is_extracted_when_present() {
        let p = prepare(
            "<html><nav>Nav noise</nav><article><p>Body.</p></article><footer>F</footer></html>",
        );
        assert!(p.html.contains("Body."));
        assert!(!p.html.contains("Nav noise"));
        assert!(!p.html.contains("Footer") && !p.html.contains("<footer>"));
        assert_eq!(prepare("<p>plain</p>").html, "<p>plain</p>");
    }

    #[test]
    fn math_becomes_placeholder_and_is_restored_once() {
        let html = r#"<p>Let <math alttext="W_{0}\in\mathbb{R}^{d\times k}" display="inline"><mi>W</mi></math> hold.</p><math alttext="a&lt;b" display="block"><mi>a</mi></math>"#;
        let p = prepare(html);
        assert_eq!(
            p.formulas,
            vec![r"$W_{0}\in\mathbb{R}^{d\times k}$", "$$a<b$$"]
        );
        assert!(
            !p.html.contains("mathbb"),
            "TeX must not reach the converter"
        );
        let md = format!("Let {MATH_PLACEHOLDER}0X hold.\n\n{MATH_PLACEHOLDER}1X");
        let out = finish(&md, &p.formulas);
        assert_eq!(out.matches("mathbb").count(), 1);
        assert!(out.contains("$$a<b$$"));
    }

    #[test]
    fn math_without_alttext_is_kept() {
        let p = prepare("<p><math><mi>x</mi></math></p>");
        assert!(p.formulas.is_empty());
        assert!(p.html.contains("<math><mi>x</mi></math>"));
    }

    #[test]
    fn stray_placeholder_is_left_alone() {
        assert_eq!(
            restore_math("ARXIVMATHPLACEHOLDER9X", &["$x$".into()]),
            "ARXIVMATHPLACEHOLDER9X"
        );
    }

    #[test]
    fn internal_links_are_unwrapped_external_kept() {
        let html = r##"<p>See <a href="#bib.bib1" title="">Smith (2020)</a> and <a href="https://example.com">site</a>.</p>"##;
        let out = unwrap_internal_links(html);
        assert!(out.contains("See Smith (2020) and"), "{out}");
        assert!(!out.contains("#bib"), "{out}");
        assert!(
            out.contains(r#"<a href="https://example.com">site</a>"#),
            "{out}"
        );
    }

    #[test]
    fn unclosed_internal_link_does_not_panic() {
        let out = unwrap_internal_links(r##"<a href="#x">dangling"##);
        assert!(out.contains("dangling"));
    }

    #[test]
    fn latex_residue_is_removed() {
        assert!(!clean_latex_artifacts("E = mc{POSTSUPERSCRIPT}2{end_POST}").contains("POST"));
        assert_eq!(clean_latex_artifacts("a  b"), "a b");
    }

    #[test]
    fn non_ascii_html_does_not_break_slicing() {
        let p = prepare("<article><p>α β 🙂 <math alttext=\"γ\"><mi>g</mi></math></p></article>");
        assert_eq!(p.formulas, vec!["$γ$"]);
        assert!(p.html.contains("α β 🙂"));
    }
}
