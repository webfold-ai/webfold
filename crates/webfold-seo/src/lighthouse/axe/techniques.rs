//! Additional technique-level checks motivated by HTML_CodeSniffer's WCAG 2.1 catalogue.
//! A departure from a sufficient technique is not by itself a WCAG failure. Keep these
//! findings separate from the versioned axe catalogue and the Lighthouse score.
use super::structure::util::{all_elements, attr, attr_nonblank, node, parent_of, tag_of, View};
use super::AxeCx;
use crate::lighthouse::artifacts::TechniqueObservation;

pub const IDS: &[&str] = &["H67.1", "H71.3", "H85.2"];

pub fn run(cx: &AxeCx<'_>) -> Vec<TechniqueObservation> {
    let doc = cx.doc;
    let view = View::new(cx);
    let elements = all_elements(doc);
    let mut legend_parents = std::collections::HashSet::new();
    let mut optgroup_parents = std::collections::HashSet::new();
    for &el in &elements {
        let tag = tag_of(doc, el);
        if !matches!(tag.as_str(), "legend" | "optgroup") || view.hidden(el) {
            continue;
        }
        if let Some(parent) = parent_of(doc, el) {
            match tag.as_str() {
                "legend" if !view.visible_text(el).trim().is_empty() => {
                    legend_parents.insert(parent);
                }
                "optgroup" => {
                    optgroup_parents.insert(parent);
                }
                _ => {}
            }
        }
    }
    let mut out = vec![];
    for el in elements {
        let tag = tag_of(doc, el);
        if !matches!(tag.as_str(), "img" | "fieldset" | "select") || view.hidden(el) {
            continue;
        }
        let hit = match tag.as_str() {
            "img" if attr(doc, el, "alt").is_some_and(|s| s.is_empty())
                && attr_nonblank(doc, el, "title").is_some() =>
                Some(("H67.1", "1.1.1", "Empty alt with a nonempty title; verify whether the image is decorative or needs a text alternative.")),
            "fieldset" if !legend_parents.contains(&el) =>
                Some(("H71.3", "1.3.1", "No visible nonempty legend; verify that the group has a meaningful accessible name.")),
            "select" if !optgroup_parents.contains(&el) =>
                Some(("H85.2", "1.3.1", "No optgroup; review only if related options need grouping.")),
            _ => None,
        };
        if let Some((id, criterion, message)) = hit {
            if out
                .iter()
                .filter(|x: &&TechniqueObservation| x.id == id)
                .count()
                < 100
            {
                out.push(TechniqueObservation {
                    id,
                    criterion,
                    node: node(doc, el, message),
                });
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lighthouse::axe::aria::support::test_util::doc;

    fn findings(html: &str) -> Vec<TechniqueObservation> {
        let doc = doc(html);
        let sheet = crate::css::collect_stylesheet(&doc);
        run(&AxeCx {
            doc: &doc,
            sheet: &sheet,
            rects: &[],
            viewport_width: 1350,
            viewport_height: 940,
        })
    }

    #[test]
    fn technique_candidates_and_negative_controls() {
        let bad = findings(
            r#"<img alt="" title="Photo"><fieldset><input></fieldset><select><option>A</option></select>"#,
        );
        for id in IDS {
            assert!(bad.iter().any(|x| x.id == *id), "missing {id}");
        }
        let good = findings(
            r#"<img alt="" title=""><fieldset><legend>Details</legend><input></fieldset><select><optgroup label="Group"><option>A</option></optgroup></select>"#,
        );
        assert!(good.is_empty());
        let hidden =
            findings(r#"<div hidden><fieldset><input></fieldset><img alt="" title="Photo"></div>"#);
        assert!(hidden.is_empty());
    }
}
