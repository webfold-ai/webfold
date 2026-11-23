//! Site-level entity checks. Entities (Organization, WebSite, Person, LocalBusiness and any
//! absolute `@id`) are compared across every 2xx page of the crawl. Findings here are about
//! the site, so they carry no URL; per-page findings name the page they came from.

use super::graph::{
    self, family, is_absolute, is_entity, is_type, scalar, text, Doc, Obj, ARTICLE, LOCAL, ORG,
    PERSON, WEBSITE,
};
use super::{fail_site, warn, warn_site};
use crate::crawl_plan::host_of;
use crate::seo_audit::Finding;
use std::collections::{BTreeMap, BTreeSet};

/// Absolute `@id` declarations across the crawl: id to (page, node).
type Decls<'a> = BTreeMap<&'a str, Vec<(&'a Doc, &'a Obj)>>;

/// Examples shown in a message before "and more" is implied.
const SAMPLE: usize = 3;

pub fn site(start_url: &str, docs: &[Doc], out: &mut Vec<Finding>) {
    let host = host_of(start_url);
    let mut decls: Decls<'_> = BTreeMap::new();
    let mut refs: BTreeSet<&str> = BTreeSet::new();
    for doc in docs {
        for m in &doc.nodes {
            if let Some(id) = text(m, "@id").filter(|id| is_absolute(id)) {
                decls.entry(id).or_default().push((doc, m));
            }
        }
        refs.extend(doc.refs.iter().map(|(_, id)| id.as_str()));
    }
    conflicts(&decls, out);
    type_drift(&decls, out);
    name_conflicts(&decls, out);
    splits(docs, out);
    dangling(docs, &decls, &host, out);
    orphans(docs, &decls, &refs, out);
    unidentified(docs, out);
    publishers(docs, out);
    website_missing(docs, out);
    organization(docs, out);
    local_repeated(docs, out);
    rating_sitewide(docs, out);
    coverage_outlier(docs, out);
}

/// Two or more distinct values of one property across an id's declarations.
fn differs(decl: &[(&Doc, &Obj)], field: &str) -> bool {
    let values: BTreeSet<String> = decl
        .iter()
        .filter_map(|(_, m)| scalar(m.get(field)))
        .collect();
    values.len() > 1
}

/// Up to `SAMPLE` items of a set, joined.
fn sample<I, S>(items: I) -> String
where
    I: IntoIterator<Item = S>,
    S: AsRef<str>,
{
    items
        .into_iter()
        .take(SAMPLE)
        .map(|s| s.as_ref().to_string())
        .collect::<Vec<_>>()
        .join(", ")
}

/// Logo or telephone differing across the declarations of one id.
fn conflicts(decls: &Decls<'_>, out: &mut Vec<Finding>) {
    for (id, decl) in decls.iter().filter(|(_, d)| d.len() > 1) {
        let fields: Vec<&str> = ["logo", "telephone"]
            .into_iter()
            .filter(|f| differs(decl, f))
            .collect();
        if !fields.is_empty() {
            let msg = format!(
                "{id} is declared on {} pages with different {}",
                decl.len(),
                fields.join(" and ")
            );
            out.push(warn_site("SCHEMA_ENTITY_CONFLICT", msg, true));
        }
    }
}

/// Name differing across the declarations of one id.
fn name_conflicts(decls: &Decls<'_>, out: &mut Vec<Finding>) {
    for (id, decl) in decls.iter().filter(|(_, d)| d.len() > 1) {
        if differs(decl, "name") {
            let msg = format!(
                "{id} is declared on {} pages with different names",
                decl.len()
            );
            out.push(warn_site("SCHEMA_ENTITY_NAME_CONFLICT", msg, true));
        }
    }
}

/// An id declared in different entity families (Organization, LocalBusiness, Person, WebSite)
/// on different pages, or else with different `@type` sets inside one family. The two codes
/// split the drift, so one change is never reported under both.
fn type_drift(decls: &Decls<'_>, out: &mut Vec<Finding>) {
    for (id, decl) in decls.iter().filter(|(_, d)| d.len() > 1) {
        let families: BTreeSet<&str> = decl
            .iter()
            .map(|(_, m)| family(m))
            .filter(|f| *f != "other")
            .collect();
        if families.len() > 1 {
            let names: Vec<&str> = families.iter().copied().collect();
            let msg = format!(
                "{id} is declared as {} on different pages",
                names.join(" and ")
            );
            out.push(warn_site("SCHEMA_ENTITY_FAMILY_DRIFT", msg, true));
            continue;
        }
        let sets: BTreeSet<Vec<String>> = decl
            .iter()
            .map(|(_, m)| {
                let mut t: Vec<String> = graph::types(m).iter().map(|s| s.to_string()).collect();
                t.sort();
                t
            })
            .collect();
        if sets.len() > 1 {
            let msg = format!(
                "{id} keeps {} different @type sets across pages",
                sets.len()
            );
            out.push(warn_site("SCHEMA_ENTITY_TYPE_DRIFT", msg, true));
        }
    }
}

/// The same name published under two or more absolute ids: organizations and persons.
fn splits(docs: &[Doc], out: &mut Vec<Finding>) {
    // (kind, code, label, severity): squirrelscan rates the person split an error.
    let kinds: [(&[&str], &'static str, &str, bool); 2] = [
        (ORG, "SCHEMA_ENTITY_SPLIT", "organization", false),
        (PERSON, "SCHEMA_PERSON_SPLIT", "person", true),
    ];
    for (kind, code, label, error) in kinds {
        let mut ids: BTreeMap<String, BTreeSet<&str>> = BTreeMap::new();
        for m in docs
            .iter()
            .flat_map(|d| d.nodes.iter())
            .filter(|m| is_type(m, kind))
        {
            if let (Some(name), Some(id)) =
                (text(m, "name"), text(m, "@id").filter(|i| is_absolute(i)))
            {
                ids.entry(name.to_ascii_lowercase()).or_default().insert(id);
            }
        }
        for (name, set) in ids.iter().filter(|(_, s)| s.len() > 1) {
            let msg = format!(
                "{label} \"{name}\" is published under {} @ids: {}",
                set.len(),
                sample(set)
            );
            out.push(if error {
                fail_site(code, msg, true)
            } else {
                warn_site(code, msg, true)
            });
        }
    }
}

/// Publisher, author or isPartOf references, and other entity references, to absolute `@id`s
/// that no crawled page declares. Only same-host ids with a fragment are judged.
fn dangling(docs: &[Doc], decls: &Decls<'_>, host: &str, out: &mut Vec<Finding>) {
    let mut by_property: BTreeSet<&str> = BTreeSet::new();
    let mut other: BTreeSet<&str> = BTreeSet::new();
    for doc in docs {
        for (prop, id) in &doc.refs {
            if !is_absolute(id) || !id.contains('#') || host_of(id) != host {
                continue;
            }
            if decls.contains_key(id.as_str()) {
                continue;
            }
            if matches!(prop.as_str(), "publisher" | "author" | "isPartOf") {
                by_property.insert(id.as_str());
            } else {
                other.insert(id.as_str());
            }
        }
    }
    if !by_property.is_empty() {
        let msg = format!(
            "publisher, author or isPartOf refers to {} @id(s) no crawled page declares: {}",
            by_property.len(),
            sample(&by_property)
        );
        out.push(warn_site("SCHEMA_ENTITY_DANGLING", msg, true));
    }
    if !other.is_empty() {
        let msg = format!(
            "{} other @id reference(s) are declared on no crawled page: {}",
            other.len(),
            sample(&other)
        );
        out.push(fail_site("SCHEMA_ENTITY_REF_UNDECLARED", msg, true));
    }
}

/// An entity declared on exactly one page that nothing refers to, when the crawl has more
/// than one page to compare against.
fn orphans(docs: &[Doc], decls: &Decls<'_>, refs: &BTreeSet<&str>, out: &mut Vec<Finding>) {
    if docs.len() < 2 {
        return;
    }
    let orphaned: Vec<&str> = decls
        .iter()
        .filter(|(id, decl)| decl.len() == 1 && is_entity(decl[0].1) && !refs.contains(**id))
        .map(|(id, _)| *id)
        .collect();
    if !orphaned.is_empty() {
        let msg = format!(
            "{} entity @id(s) appear on one page and nothing refers to them: {}",
            orphaned.len(),
            sample(&orphaned)
        );
        out.push(warn_site("SCHEMA_ENTITY_ORPHAN", msg, false));
    }
}

/// Organization or WebSite declared without an `@id` on two or more pages, so the crawl sees
/// one organization as many.
fn unidentified(docs: &[Doc], out: &mut Vec<Finding>) {
    let pages = docs
        .iter()
        .filter(|d| {
            d.nodes
                .iter()
                .any(|m| (is_type(m, ORG) || is_type(m, WEBSITE)) && !m.contains_key("@id"))
        })
        .count();
    if pages >= 2 {
        let msg = format!("{pages} pages declare an Organization or WebSite without an @id");
        out.push(fail_site("SCHEMA_ENTITY_UNIDENTIFIED", msg, true));
    }
}

/// Articles naming different publishers.
fn publishers(docs: &[Doc], out: &mut Vec<Finding>) {
    let seen: BTreeSet<String> = docs
        .iter()
        .flat_map(|d| d.nodes.iter())
        .filter(|m| is_type(m, ARTICLE))
        .filter_map(|m| scalar(m.get("publisher")))
        .collect();
    if seen.len() > 1 {
        let msg = format!(
            "Articles name {} different publishers: {}",
            seen.len(),
            sample(&seen)
        );
        out.push(warn_site("SCHEMA_PUBLISHER_MISMATCH", msg, true));
    }
}

fn website_missing(docs: &[Doc], out: &mut Vec<Finding>) {
    if !docs
        .iter()
        .any(|d| d.nodes.iter().any(|m| is_type(m, WEBSITE)))
    {
        let msg = "No crawled page declares a WebSite entity".to_string();
        out.push(warn_site("SCHEMA_WEBSITE_MISSING", msg, false));
    }
}

/// No organization or business entity anywhere, on a site that has about or contact pages.
fn organization(docs: &[Doc], out: &mut Vec<Finding>) {
    let has_entity = docs
        .iter()
        .any(|d| d.nodes.iter().any(|m| is_type(m, ORG) || is_type(m, LOCAL)));
    let business_pages = docs.iter().any(|d| {
        let p = graph::path_of(&d.url);
        p.contains("/about") || p.contains("/contact")
    });
    if !has_entity && business_pages {
        let msg = "Site has about or contact pages and no Organization or LocalBusiness entity"
            .to_string();
        out.push(warn_site("SCHEMA_ORGANIZATION_MISSING", msg, false));
    }
    let orgs: Vec<&Obj> = docs
        .iter()
        .flat_map(|d| d.nodes.iter())
        .filter(|m| is_type(m, ORG))
        .collect();
    if !orgs.is_empty() && orgs.iter().all(|m| !m.contains_key("sameAs")) {
        let msg = "Organization has no sameAs links to corroborate it".to_string();
        out.push(warn_site("SCHEMA_ORGANIZATION_SAMEAS_MISSING", msg, false));
    }
}

/// A full LocalBusiness block repeated on most pages.
fn local_repeated(docs: &[Doc], out: &mut Vec<Finding>) {
    let n = docs
        .iter()
        .filter(|d| d.nodes.iter().any(|m| is_type(m, LOCAL)))
        .count();
    if n >= 3 && n * 2 > docs.len() {
        let msg = format!(
            "LocalBusiness is declared in full on {n} of {} pages",
            docs.len()
        );
        out.push(warn_site("SCHEMA_LOCAL_BUSINESS_REPEATED", msg, true));
    }
}

/// The same AggregateRating on most pages of the site.
fn rating_sitewide(docs: &[Doc], out: &mut Vec<Finding>) {
    let mut counts: BTreeMap<String, usize> = BTreeMap::new();
    for d in docs {
        let keys: BTreeSet<String> = d
            .nodes
            .iter()
            .filter(|m| is_type(m, &["AggregateRating"]))
            .filter_map(|m| serde_json::to_string(m).ok())
            .collect();
        for k in keys {
            *counts.entry(k).or_insert(0) += 1;
        }
    }
    if counts.values().any(|&c| c >= 3 && c * 2 > docs.len()) {
        let msg = format!(
            "The same AggregateRating is on most of the {} crawled pages",
            docs.len()
        );
        out.push(warn_site("SCHEMA_RATING_SITEWIDE", msg, true));
    }
}

/// Sibling pages (same first path segment, at least four) where most carry a type that one
/// page lacks.
fn coverage_outlier(docs: &[Doc], out: &mut Vec<Finding>) {
    let mut groups: BTreeMap<&str, Vec<&Doc>> = BTreeMap::new();
    for d in docs {
        // A section's own index page (/blog/) is a listing, not one of its siblings.
        let path = graph::path_of(&d.url).trim_matches('/');
        let segment = graph::first_segment(&d.url);
        if path == segment {
            continue;
        }
        groups.entry(segment).or_default().push(d);
    }
    for (segment, group) in groups.iter().filter(|(_, g)| g.len() >= 4) {
        // Only the page's own entities count, not nested helpers such as offers or list items.
        let sets: Vec<BTreeSet<&str>> = group
            .iter()
            .map(|d| d.top.iter().flat_map(|m| graph::types(m)).collect())
            .collect();
        let mut counts: BTreeMap<&str, usize> = BTreeMap::new();
        for set in &sets {
            for t in set {
                *counts.entry(t).or_insert(0) += 1;
            }
        }
        let n = group.len();
        let dominant: Vec<&str> = counts
            .iter()
            .filter(|(_, &c)| c < n && c * 4 >= n * 3)
            .map(|(t, _)| *t)
            .collect();
        for (d, set) in group.iter().zip(&sets) {
            let lacking: Vec<&str> = dominant
                .iter()
                .copied()
                .filter(|t| !set.contains(t))
                .collect();
            if !lacking.is_empty() {
                let msg = format!(
                    "Page lacks {} that most of the {n} pages in /{segment}/ carry",
                    lacking.join(", ")
                );
                out.push(warn("SCHEMA_COVERAGE_OUTLIER", &d.url, msg, true));
            }
        }
    }
}
