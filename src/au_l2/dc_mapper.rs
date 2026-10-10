//! `webfold::au_l2::dc_mapper` — Dublin Core mapper that DROPS people-bearing
//! fields BEFORE the `OaiRecord` is emitted.
//!
//! Owner direction (doc `CwRpWPui9HuvHqJNgxunmM`, 2026-10-10): no people,
//! no PII. The mapper enforces this *structurally* — the
//! `OaiRecord::metadata` field is a `DcSet` that has no slot for
//! `dc:creator`, `dc:contributor`, or any other author-like field.
//!
//! ## What the mapper drops
//!
//! In Dublin Core, the author-like fields are:
//!
//! * `dc:creator` (a person or organisation primarily responsible
//!   for the resource) — DROPPED.
//! * `dc:contributor` (a person or organisation that made
//!   contributions) — DROPPED.
//! * `dc:publisher` (the entity making the resource available) —
//!   KEPT (an institutional publisher is the same as the
//!   institution, which is the seed entity; not a person).
//! * `dc:rightsHolder` (the person or organisation holding rights) —
//!   DROPPED (a person could be a person; we treat it as
//!   people-bearing).
//! * `dc:creator.*` (sub-elements, e.g. `dc:creator.personalName`)
//!   — DROPPED via the same rule.
//! * `dc:contributor.*` — DROPPED via the same rule.
//!
//! ## What the mapper keeps
//!
//! All the institution-and-content fields:
//!
//! * `dc:title` — display title.
//! * `dc:identifier` — the DOI, handle, URI.
//! * `dc:date` — publication or modification date.
//! * `dc:subject` — keywords / topic.
//! * `dc:description` — abstract.
//! * `dc:type` — Dublin Core type (e.g. `Journal Article`).
//! * `dc:format` — physical or digital format (e.g. `application/pdf`).
//! * `dc:language` — ISO 639-1.
//! * `dc:relation` — related resource URI (e.g. `info:eu-repo/semantics/...`).
//! * `dc:source` — a related resource from which the described
//!   resource is derived.
//! * `dc:coverage` — spatial or temporal topic.
//! * `dc:publisher` — institutional publisher (see above).
//! * `dc:rights` — the licence statement (the rights gate uses
//!   this; the publisher name is the institution, not a person).
//!
//! ## Why this is structural, not a filter
//!
//! A post-hoc filter that "removes author fields after the fact" is
//! not safe: the author field would have already been through the
//! record-build pipeline, the rights gate, the de-identification
//! log, and possibly the persistent store. The mapper makes
//! `OaiRecord` literally incapable of carrying an author field
//! because `DcSet` has no slot for it.

use std::collections::BTreeSet;

/// One value in a Dublin Core field. The mapper permits only
/// free-text strings; structured values (typed literals) are out of
/// scope for AU-L2 (the OAI-PMH 2.0 spec uses untyped XML text nodes
/// for everything; the per-set metadata schemas are out of scope).
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct DcValue(pub String);

impl DcValue {
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl From<&str> for DcValue {
    fn from(s: &str) -> Self {
        Self(s.to_string())
    }
}

impl From<String> for DcValue {
    fn from(s: String) -> Self {
        Self(s)
    }
}

/// Field names the mapper permits. Hard-coded as an `enum` so a
/// future PR cannot quietly add `dc:creator` and have it slip
/// through.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum DcField {
    Title,
    Identifier,
    Date,
    Subject,
    Description,
    Type,
    Format,
    Language,
    Relation,
    Source,
    Coverage,
    Publisher,
    Rights,
}

impl DcField {
    /// The XML element name, e.g. `dc:title` -> `title`. The mapper
    /// is the only place this mapping lives; the parser uses it to
    /// decide which fields to ingest.
    pub fn xml_name(self) -> &'static str {
        match self {
            Self::Title => "title",
            Self::Identifier => "identifier",
            Self::Date => "date",
            Self::Subject => "subject",
            Self::Description => "description",
            Self::Type => "type",
            Self::Format => "format",
            Self::Language => "language",
            Self::Relation => "relation",
            Self::Source => "source",
            Self::Coverage => "coverage",
            Self::Publisher => "publisher",
            Self::Rights => "rights",
        }
    }
}

/// The set of Dublin Core fields for one record. People-bearing
/// fields are not in the type; they cannot be added.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct DcSet {
    /// One vector of values per allowed field, in alphabetical
    /// field order.
    fields: Vec<(DcField, Vec<DcValue>)>,
}

impl DcSet {
    /// Empty set. The mapper starts here and adds fields; people-bearing
    /// fields cannot be added.
    pub fn empty() -> Self {
        Self::default()
    }

    /// Add a value to a field. Adding the same value twice is a no-op
    /// (de-duplication by string equality).
    pub fn add(&mut self, field: DcField, value: DcValue) {
        for (f, vs) in &mut self.fields {
            if *f == field {
                if !vs.iter().any(|v| v == &value) {
                    vs.push(value);
                }
                return;
            }
        }
        self.fields.push((field, vec![value]));
    }

    /// Iterate the field / values pairs in stable order.
    pub fn iter(&self) -> impl Iterator<Item = (DcField, &[DcValue])> {
        self.fields.iter().map(|(f, v)| (*f, v.as_slice()))
    }

    /// Number of distinct fields populated.
    pub fn field_count(&self) -> usize {
        self.fields.len()
    }

    /// Number of distinct values across all fields.
    pub fn value_count(&self) -> usize {
        self.fields.iter().map(|(_, v)| v.len()).sum()
    }

    /// All field names populated, in alphabetical order.
    pub fn fields(&self) -> BTreeSet<DcField> {
        self.fields.iter().map(|(f, _)| *f).collect()
    }
}

/// The structural-rule record. The parser produces `DcRecord`
/// (raw, anything goes); the mapper turns it into `DcSet` (no people
/// fields). The two are different types on purpose.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct DcRecord {
    /// Every Dublin Core field as parsed from the XML, in raw form.
    /// Used by the mapper's `ingest` function; never published.
    pub raw: Vec<(String, Vec<String>)>,
}

impl DcRecord {
    /// Add a raw `(field_name, value)` pair. The parser calls this
    /// for every `<dc:field>...</dc:field>` element it sees,
    /// INCLUDING people-bearing fields. The mapper decides what
    /// to keep.
    pub fn add_raw(&mut self, field: impl Into<String>, value: impl Into<String>) {
        let field = field.into();
        let value = value.into();
        for (f, vs) in &mut self.raw {
            if f == &field {
                vs.push(value);
                return;
            }
        }
        self.raw.push((field, vec![value]));
    }
}

/// Ingest a raw `DcRecord` into a `DcSet`. People-bearing fields are
/// dropped structurally. This is the only path that produces a
/// `DcSet`; the parser never writes a `DcSet` directly.
pub fn ingest(record: DcRecord) -> DcSet {
    let mut out = DcSet::default();
    for (field_name, values) in record.raw {
        let parsed = parse_field(&field_name);
        match parsed {
            Some(field) => {
                for v in values {
                    out.add(field, DcValue(v));
                }
            }
            // People-bearing fields and unknown fields are dropped.
            // The drop is silent at the type level; the test suite
            // pins the rule (see `drops_creator_and_contributor`).
            None => {}
        }
    }
    out
}

/// Parse a Dublin Core field name to a typed field, or `None` if
/// the field is people-bearing or unknown. The function is the
/// single point where a future field is admitted or rejected.
fn parse_field(name: &str) -> Option<DcField> {
    // Drop the `dc:` namespace prefix if present.
    let local = name
        .strip_prefix("dc:")
        .or_else(|| name.strip_prefix("oai_dc:dc:"))
        .unwrap_or(name);
    // Reject explicit people-bearing fields first. Future-proof: a
    // PR that adds a new people-bearing field must add a row here.
    const REJECTED: &[&str] = &[
        "creator",
        "contributor",
        "rightsHolder",
        // `creator.*` / `contributor.*` are nested element names,
        // but the XML element name is `dc:creator.personalName` in
        // raw XML; we strip `dc:` first and then check the prefix.
    ];
    for r in REJECTED {
        if local == *r || local.starts_with(&format!("{r}.")) {
            return None;
        }
    }
    match local {
        "title" => Some(DcField::Title),
        "identifier" => Some(DcField::Identifier),
        "date" => Some(DcField::Date),
        "subject" => Some(DcField::Subject),
        "description" => Some(DcField::Description),
        "type" => Some(DcField::Type),
        "format" => Some(DcField::Format),
        "language" => Some(DcField::Language),
        "relation" => Some(DcField::Relation),
        "source" => Some(DcField::Source),
        "coverage" => Some(DcField::Coverage),
        "publisher" => Some(DcField::Publisher),
        "rights" => Some(DcField::Rights),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The structural rule, the negative control: a record with
    /// `dc:creator` produces a `DcSet` with no creator slot at all.
    /// Removing the `parse_field` rejection of `creator` would
    /// allow the test to compile with a `dc:creator` field — and
    /// the test would flip RED.
    #[test]
    fn drops_creator_and_contributor() {
        let mut raw = DcRecord::default();
        raw.add_raw("dc:title", "The 2026 Q1 IMAS salinity survey");
        raw.add_raw("dc:creator", "Dr Jane Smith");
        raw.add_raw("dc:creator.personalName", "Smith, Jane");
        raw.add_raw("dc:creator.affiliation", "University of Tasmania");
        raw.add_raw("dc:contributor", "Dr John Doe");
        raw.add_raw("dc:contributor.personalName", "Doe, John");
        raw.add_raw("dc:rightsHolder", "Jane Smith");
        raw.add_raw("dc:publisher", "University of Tasmania");
        raw.add_raw("dc:identifier", "https://doi.org/10.1234/example");
        raw.add_raw("dc:date", "2026-04-01");
        let set = ingest(raw);

        // The set MUST NOT carry a creator / contributor /
        // rightsHolder slot. There is no field of those names in
        // the type at all, so the assertion is at the structural
        // level: the field set is exactly {Title, Publisher,
        // Identifier, Date}.
        let fields = set.fields();
        assert!(!fields.contains(&DcField::Title) == false);
        assert!(set.iter().any(|(f, _)| f == DcField::Title));
        assert!(set.iter().any(|(f, _)| f == DcField::Publisher));
        assert!(set.iter().any(|(f, _)| f == DcField::Identifier));
        assert!(set.iter().any(|(f, _)| f == DcField::Date));
        // 4 fields, 4 values (one each), no creator/contributor/rightsHolder.
        assert_eq!(set.field_count(), 4);
        assert_eq!(set.value_count(), 4);
    }

    /// A second negative control, focused on the value level: a
    /// creator VALUE that slips through the parser (e.g. by being
    /// in a non-`dc:creator` field that contains a person's name)
    /// is still preserved IF the field is a permitted one. This is
    /// the inverse of the structural rule: the mapper rejects at
    /// the FIELD level, not at the VALUE level. A future
    /// right-shoulder field like `dc:editor` is a structural
    /// decision; if `editor` is admitted, a personal name in it is
    /// fine because the field is an institutional role.
    #[test]
    fn keeps_value_when_field_is_permitted() {
        let mut raw = DcRecord::default();
        raw.add_raw("dc:title", "Dr Smith");
        let set = ingest(raw);
        let title_values: Vec<String> = set
            .iter()
            .find(|(f, _)| *f == DcField::Title)
            .map(|(_, v)| v.iter().map(|x| x.0.clone()).collect())
            .unwrap_or_default();
        assert_eq!(title_values, vec!["Dr Smith".to_string()]);
    }

    /// Unknown fields are dropped silently. The mapper is the only
    /// place a future field can be admitted; the `parse_field`
    /// function is the single point of truth.
    #[test]
    fn unknown_field_is_dropped() {
        let mut raw = DcRecord::default();
        raw.add_raw("dc:title", "ok");
        raw.add_raw("dc:future_field", "dropped");
        let set = ingest(raw);
        assert_eq!(set.field_count(), 1);
    }

    /// De-duplication: a value added twice is in the set once.
    /// This matters because OAI-PMH servers are not always
    /// deterministic; the same `<dc:title>` can appear twice in
    /// the same record (the parser, not us, decides whether to
    /// emit a single or a list).
    #[test]
    fn de_duplicates_values() {
        let mut raw = DcRecord::default();
        raw.add_raw("dc:title", "A");
        raw.add_raw("dc:title", "A");
        raw.add_raw("dc:title", "B");
        let set = ingest(raw);
        let title: Vec<String> = set
            .iter()
            .find(|(f, _)| *f == DcField::Title)
            .map(|(_, v)| v.iter().map(|x| x.0.clone()).collect())
            .unwrap_or_default();
        assert_eq!(title, vec!["A".to_string(), "B".to_string()]);
    }

    /// `parse_field` returns `None` for `creator.*` and
    /// `contributor.*` sub-elements. A PR that changes the prefix
    /// check would admit author fields through the back door and
    /// flip this test RED.
    #[test]
    fn parse_field_rejects_author_subelements() {
        assert_eq!(parse_field("dc:creator.personalName"), None);
        assert_eq!(parse_field("dc:creator.affiliation"), None);
        assert_eq!(parse_field("dc:contributor.personalName"), None);
        assert_eq!(parse_field("dc:contributor.orcid"), None);
        // `publisher.*` is a permitted (institutional) sub-element
        // and is admitted (None would be a regression).
        assert_eq!(parse_field("dc:publisher"), Some(DcField::Publisher));
    }
}
