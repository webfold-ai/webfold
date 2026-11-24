//! **catalogue.rs — typed items from a page** (the saved-item catalogue: product, listing, job, event, ...).
//!
//! A saved page becomes a typed item: a [`Template`] (Product, Real estate listing, Company, Article, Event, Job
//! posting, Recipe, Software tool, Venue) and a list of [`Field`]s, each carrying the value, where it came from
//! (`source`, e.g. `jsonld:Product.offers.price`) and how sure we are (`confidence`). The structured data comes from
//! the page itself through the existing readers in [`crate::dataset::markup`] (JSON-LD blocks, microdata items,
//! `<meta>` tags); nothing here fetches.
//!
//! Precedence per field: JSON-LD (0.95) > microdata (0.9) > `<meta>` tags such as `product:price:amount` and
//! OpenGraph (0.75) > a text fallback (0.35, only for a product's price and stock, only when nothing structured gave
//! one). A field that no source provides is absent, never guessed. The caller (the API) lets a user edit any field;
//! that is not modelled here.

use crate::dataset::markup::{jsonld_blocks, meta_tags, microdata_items, title_text};
use serde_json::Value;

/// The kinds of item the catalogue knows, with their fields.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Template {
    Product,
    RealEstate,
    Company,
    Article,
    Event,
    JobPosting,
    Recipe,
    SoftwareTool,
    Venue,
}

/// How a field's value is shaped (the GUI uses it to render and sort).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FieldKind {
    Text,
    /// A number with a currency (`Field::number` + `Field::currency`).
    Money,
    Number,
    /// ISO date (`YYYY-MM-DD`) or date-time as published.
    Date,
    Url,
    Bool,
    /// Several values joined with `, `.
    List,
}

/// One field a template defines.
#[derive(Debug, Clone, Copy)]
pub struct FieldSpec {
    pub key: &'static str,
    pub label: &'static str,
    pub kind: FieldKind,
}

const fn f(key: &'static str, label: &'static str, kind: FieldKind) -> FieldSpec {
    FieldSpec { key, label, kind }
}

use FieldKind::*;

const PRODUCT: &[FieldSpec] = &[
    f("name", "Name", Text),
    f("brand", "Brand", Text),
    f("price", "Price", Money),
    f("availability", "Availability", Text),
    f("rating", "Rating", Number),
    f("review_count", "Reviews", Number),
    f("sku", "SKU", Text),
    f("shop", "Shop", Text),
    f("image", "Image", Url),
];
const REAL_ESTATE: &[FieldSpec] = &[
    f("name", "Listing", Text),
    f("price", "Price", Money),
    f("bedrooms", "Bedrooms", Number),
    f("bathrooms", "Bathrooms", Number),
    f("floor_area", "Floor area", Text),
    f("property_type", "Type", Text),
    f("address", "Address", Text),
    f("features", "Features", List),
];
const COMPANY: &[FieldSpec] = &[
    f("name", "Name", Text),
    f("sector", "Sector", Text),
    f("headquarters", "Headquarters", Text),
    f("founding_year", "Founded", Number),
    f("funding_stage", "Funding stage", Text),
];
const ARTICLE: &[FieldSpec] = &[
    f("name", "Headline", Text),
    f("outlet", "Outlet", Text),
    f("author", "Author", Text),
    f("date", "Published", Date),
    f("reading_time", "Reading time (min)", Number),
    f("topic", "Topic", Text),
];
const EVENT: &[FieldSpec] = &[
    f("name", "Event", Text),
    f("date", "Date", Date),
    f("time", "Time", Text),
    f("format", "Format", Text),
    f("city", "City", Text),
    f("price", "Ticket price", Money),
    f("free", "Free", Bool),
];
const JOB_POSTING: &[FieldSpec] = &[
    f("name", "Title", Text),
    f("company", "Company", Text),
    f("workplace_type", "Workplace", Text),
    f("salary", "Salary", Text),
    f("salary_min", "Salary from", Money),
    f("salary_max", "Salary to", Money),
    f("date", "Posted", Date),
    f("apply_link", "Apply", Url),
];
const RECIPE: &[FieldSpec] = &[
    f("name", "Recipe", Text),
    f("cuisine", "Cuisine", Text),
    f("cook_time", "Total time (min)", Number),
    f("difficulty", "Difficulty", Text),
    f("diet", "Diet", List),
];
const SOFTWARE_TOOL: &[FieldSpec] = &[
    f("name", "Tool", Text),
    f("free_plan", "Free plan", Bool),
    f("starting_price", "Starting price", Money),
    f("license", "License", Text),
    f("platform", "Platform", Text),
];
const VENUE: &[FieldSpec] = &[
    f("name", "Venue", Text),
    f("venue_type", "Type", Text),
    f("price", "Price range", Text),
    f("capacity", "Capacity", Number),
    f("city", "City", Text),
];

impl Template {
    pub const ALL: [Template; 9] = [
        Template::Product,
        Template::RealEstate,
        Template::Company,
        Template::Article,
        Template::Event,
        Template::JobPosting,
        Template::Recipe,
        Template::SoftwareTool,
        Template::Venue,
    ];

    pub fn slug(self) -> &'static str {
        match self {
            Template::Product => "product",
            Template::RealEstate => "real_estate",
            Template::Company => "company",
            Template::Article => "article",
            Template::Event => "event",
            Template::JobPosting => "job_posting",
            Template::Recipe => "recipe",
            Template::SoftwareTool => "software_tool",
            Template::Venue => "venue",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Template::Product => "Product",
            Template::RealEstate => "Real estate listing",
            Template::Company => "Company",
            Template::Article => "Article",
            Template::Event => "Event",
            Template::JobPosting => "Job posting",
            Template::Recipe => "Recipe",
            Template::SoftwareTool => "Software tool",
            Template::Venue => "Venue",
        }
    }

    pub fn from_slug(s: &str) -> Option<Template> {
        Template::ALL.into_iter().find(|t| t.slug() == s)
    }

    pub fn fields(self) -> &'static [FieldSpec] {
        match self {
            Template::Product => PRODUCT,
            Template::RealEstate => REAL_ESTATE,
            Template::Company => COMPANY,
            Template::Article => ARTICLE,
            Template::Event => EVENT,
            Template::JobPosting => JOB_POSTING,
            Template::Recipe => RECIPE,
            Template::SoftwareTool => SOFTWARE_TOOL,
            Template::Venue => VENUE,
        }
    }

    /// The template a schema.org type belongs to (`@type` may be a full URL, as microdata gives it).
    pub fn for_schema_type(t: &str) -> Option<Template> {
        let t = t.rsplit(['/', '#']).next().unwrap_or(t);
        Some(match t {
            "Product" | "ProductGroup" | "ProductModel" | "IndividualProduct" | "Vehicle"
            | "Car" => Template::Product,
            "RealEstateListing"
            | "Residence"
            | "House"
            | "Apartment"
            | "SingleFamilyResidence"
            | "Accommodation"
            | "ApartmentComplex" => Template::RealEstate,
            "Organization" | "Corporation" | "LocalBusiness" | "OnlineBusiness" => {
                Template::Company
            }
            "Article"
            | "NewsArticle"
            | "BlogPosting"
            | "Report"
            | "ScholarlyArticle"
            | "TechArticle"
            | "AnalysisNewsArticle" => Template::Article,
            "Event" | "MusicEvent" | "BusinessEvent" | "EducationEvent" | "SocialEvent"
            | "TheaterEvent" | "ComedyEvent" | "SportsEvent" | "Festival" | "ExhibitionEvent" => {
                Template::Event
            }
            "JobPosting" => Template::JobPosting,
            "Recipe" => Template::Recipe,
            "SoftwareApplication" | "WebApplication" | "MobileApplication" | "VideoGame" => {
                Template::SoftwareTool
            }
            "Place" | "EventVenue" | "Hotel" | "LodgingBusiness" | "Resort" | "BedAndBreakfast"
            | "Hostel" | "MeetingRoom" | "CivicStructure" => Template::Venue,
            _ => return None,
        })
    }

    /// How specific a type is, so a page that publishes both an `Organization` (the shop) and a `Product` (the
    /// thing on the page) is read as the product.
    fn rank(self) -> u8 {
        match self {
            Template::Company => 1,
            Template::Venue => 2,
            _ => 3,
        }
    }
}

/// One extracted value.
#[derive(Debug, Clone, PartialEq)]
pub struct Field {
    pub key: String,
    /// The value as text (what a user sees and edits).
    pub value: String,
    /// The value as a number when it is one (price, rating, bedrooms, minutes ...).
    pub number: Option<f64>,
    /// ISO 4217 code for money fields when the page says it.
    pub currency: Option<String>,
    /// Where it came from: `jsonld:<Type>.<path>`, `microdata:<Type>.<path>`, `meta:<key>`, `text:<rule>`.
    pub source: String,
    /// 0..1; see the module docs for the scale.
    pub confidence: f32,
}

/// The result of reading one page.
#[derive(Debug, Clone, Default)]
pub struct Extraction {
    pub template: Option<Template>,
    /// The schema.org type the template was chosen from, when there was one.
    pub detected_type: Option<String>,
    pub fields: Vec<Field>,
    /// Which readers found something (`jsonld`, `microdata`, `meta`, `text`), in that order.
    pub sources: Vec<String>,
    /// Structured data the page has but we could not read (an oversized or invalid JSON-LD block).
    pub problems: Vec<String>,
}

impl Extraction {
    pub fn field(&self, key: &str) -> Option<&Field> {
        self.fields.iter().find(|f| f.key == key)
    }

    fn set(&mut self, field: Field) {
        match self.fields.iter_mut().find(|f| f.key == field.key) {
            Some(old) if old.confidence >= field.confidence => {}
            Some(old) => *old = field,
            None => self.fields.push(field),
        }
    }
}

const JSONLD: f32 = 0.95;
const MICRODATA: f32 = 0.9;
const META: f32 = 0.75;
const TEXT: f32 = 0.35;

/// Read `html` (served at `url`) as a typed item. `hint` forces the template (a collection's template); without it
/// the most specific schema.org type on the page decides, and a page with none is read as a product only if it
/// shows a price.
pub fn extract(html: &str, url: &str, hint: Option<Template>) -> Extraction {
    let mut out = Extraction::default();

    let mut ld_items: Vec<Value> = Vec::new();
    for block in jsonld_blocks(html) {
        match block {
            Ok(body) => match serde_json::from_str::<Value>(&body) {
                Ok(v) => flatten_items(v, &mut ld_items),
                Err(e) => out
                    .problems
                    .push(format!("JSON-LD block is not valid JSON: {e}")),
            },
            Err(e) => out.problems.push(e),
        }
    }
    let md_items = microdata_items(html);

    // Choose the template and the item that carries it.
    // Score each typed item: matching the hint beats everything, then the more specific type; the first item wins
    // a tie (pages put the main item first).
    let pick = |items: &[Value]| -> Option<(Template, String, Value)> {
        let mut best: Option<(u8, Template, String, Value)> = None;
        for it in items {
            for ty in types_of(it) {
                if let Some(t) = Template::for_schema_type(&ty) {
                    let score = if hint == Some(t) { 10 } else { 0 } + t.rank();
                    if best.as_ref().map_or(true, |b| score > b.0) {
                        best = Some((score, t, ty.clone(), it.clone()));
                    }
                }
            }
        }
        best.map(|(_, t, ty, it)| (t, ty, it))
    };
    let ld = pick(&ld_items);
    let md = pick(&md_items);

    let chosen = hint
        .or(ld.as_ref().map(|x| x.0))
        .or(md.as_ref().map(|x| x.0));
    out.detected_type = ld
        .as_ref()
        .or(md.as_ref())
        .map(|(_, ty, _)| ty.rsplit(['/', '#']).next().unwrap_or(ty).to_string());

    let template = match chosen {
        Some(t) => t,
        None => {
            // No structured type: a product only if the text shows a price.
            if text_price(html).is_some() {
                Template::Product
            } else {
                out.template = None;
                read_meta(html, url, Template::Article, &mut out, true);
                return out;
            }
        }
    };
    out.template = Some(template);

    if let Some((t, ty, item)) = &ld {
        if *t == template || hint.is_some() {
            read_item(item, template, &short(ty), "jsonld", JSONLD, &mut out);
            out.sources.push("jsonld".into());
        }
    }
    if let Some((t, ty, item)) = &md {
        if *t == template || hint.is_some() {
            read_item(item, template, &short(ty), "microdata", MICRODATA, &mut out);
            out.sources.push("microdata".into());
        }
    }
    read_meta(html, url, template, &mut out, false);
    if template == Template::Product {
        text_fallback(html, &mut out);
    }
    out
}

fn short(ty: &str) -> String {
    ty.rsplit(['/', '#']).next().unwrap_or(ty).to_string()
}

/// JSON-LD may be one object, an array, or `{"@graph": [...]}`; nested `@graph`s too.
fn flatten_items(v: Value, out: &mut Vec<Value>) {
    match v {
        Value::Array(a) => a.into_iter().for_each(|x| flatten_items(x, out)),
        Value::Object(mut m) => {
            if let Some(g) = m.remove("@graph") {
                flatten_items(g, out);
            }
            if m.contains_key("@type") {
                out.push(Value::Object(m));
            }
        }
        _ => {}
    }
}

fn types_of(v: &Value) -> Vec<String> {
    match v.get("@type") {
        Some(Value::String(s)) => vec![s.clone()],
        Some(Value::Array(a)) => a
            .iter()
            .filter_map(|x| x.as_str().map(String::from))
            .collect(),
        _ => Vec::new(),
    }
}

/// A value as text: strings as-is, numbers formatted, `{name}`/`{@value}` objects by their name/value, arrays
/// joined.
fn text(v: &Value) -> Option<String> {
    let s = match v {
        Value::String(s) => s.trim().to_string(),
        Value::Number(n) => n.to_string(),
        Value::Bool(b) => b.to_string(),
        Value::Object(m) => {
            return m
                .get("name")
                .or_else(|| m.get("@value"))
                .or_else(|| m.get("value"))
                .and_then(text)
        }
        Value::Array(a) => {
            let parts: Vec<String> = a.iter().filter_map(text).collect();
            parts.join(", ")
        }
        Value::Null => String::new(),
    };
    (!s.is_empty()).then_some(s)
}

fn number(v: &Value) -> Option<f64> {
    match v {
        Value::Number(n) => n.as_f64(),
        Value::String(s) => parse_number(s),
        Value::Object(m) => m.get("@value").or_else(|| m.get("value")).and_then(number),
        Value::Array(a) => a.iter().find_map(number),
        _ => None,
    }
}

/// `"1,299.00"`, `"283.85"`, `"$12"` -> number. Thousands separators are dropped; a lone comma before 1-2 final
/// digits (`"12,50"`) is read as a decimal comma.
pub fn parse_number(s: &str) -> Option<f64> {
    let s: String = s
        .trim()
        .chars()
        .filter(|c| c.is_ascii_digit() || matches!(c, '.' | ',' | '-'))
        .collect();
    if s.is_empty() {
        return None;
    }
    let cleaned = match (s.rfind(','), s.rfind('.')) {
        (Some(c), None) if s.len() - c - 1 <= 2 && s.matches(',').count() == 1 => {
            s.replacen(',', ".", 1)
        }
        _ => s.replace(',', ""),
    };
    cleaned.parse::<f64>().ok()
}

/// Follow a dotted path through objects and the first element of arrays.
fn at<'a>(v: &'a Value, path: &str) -> Option<&'a Value> {
    let mut cur = v;
    for seg in path.split('.') {
        cur = match cur {
            Value::Array(a) => a.first()?.get(seg)?,
            _ => cur.get(seg)?,
        };
        if let Value::Array(a) = cur {
            if a.is_empty() {
                return None;
            }
        }
    }
    Some(cur)
}

struct Ctx<'a> {
    item: &'a Value,
    ty: &'a str,
    reader: &'a str,
    conf: f32,
}

impl Ctx<'_> {
    fn src(&self, path: &str) -> String {
        format!("{}:{}.{}", self.reader, self.ty, path)
    }

    fn text_field(&self, out: &mut Extraction, key: &str, paths: &[&str]) {
        for p in paths {
            if let Some(v) = at(self.item, p).and_then(text) {
                out.set(Field {
                    key: key.into(),
                    number: parse_number(&v)
                        .filter(|_| v.chars().any(|c| c.is_ascii_digit()) && v.len() < 24),
                    value: v,
                    currency: None,
                    source: self.src(p),
                    confidence: self.conf,
                });
                return;
            }
        }
    }

    fn number_field(&self, out: &mut Extraction, key: &str, paths: &[&str]) {
        for p in paths {
            if let Some(n) = at(self.item, p).and_then(number) {
                out.set(Field {
                    key: key.into(),
                    value: fmt_num(n),
                    number: Some(n),
                    currency: None,
                    source: self.src(p),
                    confidence: self.conf,
                });
                return;
            }
        }
    }

    /// A money field from an `offers`-style object (`price`/`lowPrice` + `priceCurrency`).
    fn money_field(&self, out: &mut Extraction, key: &str, base: &str) {
        for leaf in ["price", "lowPrice", "priceSpecification.price", "minPrice"] {
            let p = if base.is_empty() {
                leaf.to_string()
            } else {
                format!("{base}.{leaf}")
            };
            if let Some(n) = at(self.item, &p).and_then(number) {
                let cur_path = if base.is_empty() {
                    "priceCurrency".to_string()
                } else {
                    format!("{base}.priceCurrency")
                };
                let currency = at(self.item, &cur_path)
                    .or_else(|| {
                        at(
                            self.item,
                            &format!("{base}.priceSpecification.priceCurrency"),
                        )
                    })
                    .and_then(text)
                    .map(|c| c.to_ascii_uppercase());
                out.set(Field {
                    key: key.into(),
                    value: money_text(n, currency.as_deref()),
                    number: Some(n),
                    currency,
                    source: self.src(&p),
                    confidence: self.conf,
                });
                return;
            }
        }
    }
}

fn fmt_num(n: f64) -> String {
    if n.fract() == 0.0 && n.abs() < 1e15 {
        format!("{}", n as i64)
    } else {
        format!("{n}")
    }
}

fn money_text(n: f64, currency: Option<&str>) -> String {
    match currency {
        Some(c) => format!("{} {}", format!("{n:.2}").trim_end_matches(".00"), c),
        None => format!("{n:.2}").trim_end_matches(".00").to_string(),
    }
}

/// `https://schema.org/InStock` -> `in_stock`.
pub fn availability_slug(s: &str) -> String {
    let tail = s.rsplit(['/', '#']).next().unwrap_or(s);
    let mut out = String::new();
    for (i, c) in tail.chars().enumerate() {
        if c.is_ascii_uppercase() {
            if i > 0 {
                out.push('_');
            }
            out.push(c.to_ascii_lowercase());
        } else if c.is_ascii_alphanumeric() {
            out.push(c);
        } else if !out.ends_with('_') && !out.is_empty() {
            out.push('_');
        }
    }
    match out.as_str() {
        "instock" | "in_stock" | "in" => "in_stock".into(),
        "outofstock" | "out_of_stock" | "oos" | "sold_out" | "soldout" => "out_of_stock".into(),
        _ => out,
    }
}

/// ISO-8601 duration (`PT1H20M`, `P0DT45M`) -> minutes.
pub fn duration_minutes(s: &str) -> Option<f64> {
    let s = s.trim();
    let rest = s.strip_prefix('P')?;
    let (days, time) = match rest.split_once('T') {
        Some((d, t)) => (d, t),
        None => (rest, ""),
    };
    let mut mins = 0.0;
    let mut num = String::new();
    for c in days.chars() {
        if c.is_ascii_digit() || c == '.' {
            num.push(c);
        } else {
            let n: f64 = num.parse().ok()?;
            num.clear();
            match c {
                'D' => mins += n * 1440.0,
                'W' => mins += n * 10080.0,
                _ => return None,
            }
        }
    }
    for c in time.chars() {
        if c.is_ascii_digit() || c == '.' {
            num.push(c);
        } else {
            let n: f64 = num.parse().ok()?;
            num.clear();
            match c {
                'H' => mins += n * 60.0,
                'M' => mins += n,
                'S' => mins += n / 60.0,
                _ => return None,
            }
        }
    }
    Some(mins)
}

fn read_item(
    item: &Value,
    template: Template,
    ty: &str,
    reader: &str,
    conf: f32,
    out: &mut Extraction,
) {
    let c = Ctx {
        item,
        ty,
        reader,
        conf,
    };
    c.text_field(out, "name", &["name", "headline", "title"]);
    match template {
        Template::Product => {
            c.text_field(out, "brand", &["brand", "manufacturer"]);
            c.money_field(out, "price", "offers");
            if out.field("price").is_none() {
                c.money_field(out, "price", "offers.offers");
            }
            for p in ["offers.availability", "offers.offers.availability"] {
                if let Some(a) = at(item, p).and_then(text) {
                    out.set(Field {
                        key: "availability".into(),
                        value: availability_slug(&a),
                        number: None,
                        currency: None,
                        source: c.src(p),
                        confidence: conf,
                    });
                    break;
                }
            }
            c.number_field(out, "rating", &["aggregateRating.ratingValue"]);
            c.number_field(
                out,
                "review_count",
                &["aggregateRating.reviewCount", "aggregateRating.ratingCount"],
            );
            c.text_field(out, "sku", &["sku", "mpn", "gtin13", "gtin"]);
            c.text_field(out, "shop", &["offers.seller", "offers.seller.name"]);
            c.text_field(out, "image", &["image.url", "image"]);
        }
        Template::RealEstate => {
            c.money_field(out, "price", "offers");
            c.number_field(
                out,
                "bedrooms",
                &[
                    "numberOfBedrooms",
                    "numberOfRooms",
                    "about.numberOfBedrooms",
                ],
            );
            c.number_field(
                out,
                "bathrooms",
                &["numberOfBathroomsTotal", "numberOfFullBathrooms"],
            );
            if let Some(v) = at(item, "floorSize.value").and_then(number) {
                let unit = at(item, "floorSize.unitText")
                    .or_else(|| at(item, "floorSize.unitCode"))
                    .and_then(text)
                    .map(|u| if u == "MTK" { "m²".to_string() } else { u })
                    .unwrap_or_default();
                out.set(Field {
                    key: "floor_area".into(),
                    value: format!("{} {unit}", fmt_num(v)).trim().to_string(),
                    number: Some(v),
                    currency: None,
                    source: c.src("floorSize.value"),
                    confidence: conf,
                });
            }
            out.set(Field {
                key: "property_type".into(),
                value: ty.to_string(),
                number: None,
                currency: None,
                source: c.src("@type"),
                confidence: conf,
            });
            address_field(&c, out, "address", "address");
            c.text_field(out, "features", &["amenityFeature"]);
        }
        Template::Company => {
            c.text_field(out, "sector", &["industry", "knowsAbout", "naics"]);
            c.text_field(
                out,
                "headquarters",
                &[
                    "address.addressLocality",
                    "location.address.addressLocality",
                    "location",
                ],
            );
            if let Some(d) = at(item, "foundingDate").and_then(text) {
                if let Some(y) = d.get(..4).and_then(|y| y.parse::<f64>().ok()) {
                    out.set(Field {
                        key: "founding_year".into(),
                        value: fmt_num(y),
                        number: Some(y),
                        currency: None,
                        source: c.src("foundingDate"),
                        confidence: conf,
                    });
                }
            }
        }
        Template::Article => {
            c.text_field(out, "outlet", &["publisher"]);
            c.text_field(out, "author", &["author"]);
            c.text_field(out, "date", &["datePublished", "dateCreated"]);
            if let Some(m) = at(item, "timeRequired")
                .and_then(text)
                .and_then(|t| duration_minutes(&t))
            {
                out.set(Field {
                    key: "reading_time".into(),
                    value: fmt_num(m.round()),
                    number: Some(m.round()),
                    currency: None,
                    source: c.src("timeRequired"),
                    confidence: conf,
                });
            } else if let Some(w) = at(item, "wordCount").and_then(number) {
                let m = (w / 230.0).ceil().max(1.0);
                out.set(Field {
                    key: "reading_time".into(),
                    value: fmt_num(m),
                    number: Some(m),
                    currency: None,
                    source: c.src("wordCount"),
                    confidence: conf * 0.9,
                });
            }
            c.text_field(out, "topic", &["articleSection", "keywords", "about"]);
        }
        Template::Event => {
            if let Some(start) = at(item, "startDate").and_then(text) {
                let (date, time) = start.split_once('T').unwrap_or((&start, ""));
                out.set(Field {
                    key: "date".into(),
                    value: date.to_string(),
                    number: None,
                    currency: None,
                    source: c.src("startDate"),
                    confidence: conf,
                });
                if !time.is_empty() {
                    out.set(Field {
                        key: "time".into(),
                        value: time.get(..5).unwrap_or(time).to_string(),
                        number: None,
                        currency: None,
                        source: c.src("startDate"),
                        confidence: conf,
                    });
                }
            }
            if let Some(m) = at(item, "eventAttendanceMode").and_then(text) {
                let fmt = if m.contains("Mixed") {
                    "hybrid"
                } else if m.contains("Online") {
                    "online"
                } else {
                    "in person"
                };
                out.set(Field {
                    key: "format".into(),
                    value: fmt.into(),
                    number: None,
                    currency: None,
                    source: c.src("eventAttendanceMode"),
                    confidence: conf,
                });
            }
            c.text_field(
                out,
                "city",
                &["location.address.addressLocality", "location.name"],
            );
            c.money_field(out, "price", "offers");
            let free = at(item, "isAccessibleForFree")
                .and_then(|v| {
                    v.as_bool()
                        .or_else(|| v.as_str().map(|s| s.eq_ignore_ascii_case("true")))
                })
                .or_else(|| out.field("price").and_then(|p| p.number).map(|n| n == 0.0));
            if let Some(b) = free {
                out.set(Field {
                    key: "free".into(),
                    value: b.to_string(),
                    number: None,
                    currency: None,
                    source: c.src("isAccessibleForFree"),
                    confidence: conf,
                });
            }
        }
        Template::JobPosting => {
            c.text_field(out, "name", &["title", "name"]);
            c.text_field(out, "company", &["hiringOrganization"]);
            let remote = at(item, "jobLocationType")
                .and_then(text)
                .map(|t| t.eq_ignore_ascii_case("TELECOMMUTE"))
                .unwrap_or(false);
            let has_place = at(item, "jobLocation").is_some();
            if remote || has_place {
                out.set(Field {
                    key: "workplace_type".into(),
                    value: match (remote, has_place) {
                        (true, true) => "hybrid",
                        (true, false) => "remote",
                        _ => "on-site",
                    }
                    .into(),
                    number: None,
                    currency: None,
                    source: c.src("jobLocationType"),
                    confidence: conf * 0.9,
                });
            }
            let cur = at(item, "baseSalary.currency")
                .and_then(text)
                .map(|s| s.to_ascii_uppercase());
            let unit = at(item, "baseSalary.value.unitText")
                .and_then(text)
                .map(|u| u.to_lowercase());
            let lo = at(item, "baseSalary.value.minValue").and_then(number);
            let hi = at(item, "baseSalary.value.maxValue").and_then(number);
            let single = at(item, "baseSalary.value.value").and_then(number);
            for (k, v) in [("salary_min", lo.or(single)), ("salary_max", hi.or(single))] {
                if let Some(n) = v {
                    out.set(Field {
                        key: k.into(),
                        value: money_text(n, cur.as_deref()),
                        number: Some(n),
                        currency: cur.clone(),
                        source: c.src("baseSalary.value"),
                        confidence: conf,
                    });
                }
            }
            if lo.or(single).is_some() {
                let range = match (lo, hi, single) {
                    (Some(a), Some(b), _) if a != b => format!("{}–{}", fmt_num(a), fmt_num(b)),
                    (_, _, Some(s)) => fmt_num(s),
                    (Some(a), _, _) => fmt_num(a),
                    _ => String::new(),
                };
                let mut s = range;
                if let Some(c) = &cur {
                    s = format!("{s} {c}");
                }
                if let Some(u) = &unit {
                    s = format!("{s} per {u}");
                }
                out.set(Field {
                    key: "salary".into(),
                    value: s,
                    number: lo.or(single),
                    currency: cur.clone(),
                    source: c.src("baseSalary"),
                    confidence: conf,
                });
            }
            c.text_field(out, "date", &["datePosted"]);
            c.text_field(out, "apply_link", &["url", "applicationContact.url"]);
        }
        Template::Recipe => {
            c.text_field(out, "cuisine", &["recipeCuisine"]);
            for p in ["totalTime", "cookTime"] {
                if let Some(m) = at(item, p)
                    .and_then(text)
                    .and_then(|t| duration_minutes(&t))
                {
                    out.set(Field {
                        key: "cook_time".into(),
                        value: fmt_num(m.round()),
                        number: Some(m.round()),
                        currency: None,
                        source: c.src(p),
                        confidence: conf,
                    });
                    break;
                }
            }
            if let Some(d) = at(item, "suitableForDiet").and_then(text) {
                let diets: Vec<String> = d
                    .split(", ")
                    .map(|x| {
                        x.rsplit('/')
                            .next()
                            .unwrap_or(x)
                            .trim_end_matches("Diet")
                            .to_lowercase()
                    })
                    .collect();
                out.set(Field {
                    key: "diet".into(),
                    value: diets.join(", "),
                    number: None,
                    currency: None,
                    source: c.src("suitableForDiet"),
                    confidence: conf,
                });
            }
        }
        Template::SoftwareTool => {
            let offers: Vec<&Value> = match item.get("offers") {
                Some(Value::Array(a)) => a.iter().collect(),
                Some(o) => vec![o],
                None => Vec::new(),
            };
            let prices: Vec<(f64, Option<String>)> = offers
                .iter()
                .filter_map(|o| {
                    o.get("price").and_then(number).map(|n| {
                        (
                            n,
                            o.get("priceCurrency")
                                .and_then(text)
                                .map(|c| c.to_ascii_uppercase()),
                        )
                    })
                })
                .collect();
            if !prices.is_empty() {
                let free = prices.iter().any(|(n, _)| *n == 0.0);
                out.set(Field {
                    key: "free_plan".into(),
                    value: free.to_string(),
                    number: None,
                    currency: None,
                    source: c.src("offers.price"),
                    confidence: conf,
                });
                if let Some((n, cur)) = prices
                    .iter()
                    .filter(|(n, _)| *n > 0.0)
                    .min_by(|a, b| a.0.partial_cmp(&b.0).unwrap_or(std::cmp::Ordering::Equal))
                {
                    out.set(Field {
                        key: "starting_price".into(),
                        value: money_text(*n, cur.as_deref()),
                        number: Some(*n),
                        currency: cur.clone(),
                        source: c.src("offers.price"),
                        confidence: conf,
                    });
                }
            }
            c.text_field(out, "license", &["license"]);
            c.text_field(
                out,
                "platform",
                &["operatingSystem", "applicationCategory", "gamePlatform"],
            );
        }
        Template::Venue => {
            out.set(Field {
                key: "venue_type".into(),
                value: ty.to_string(),
                number: None,
                currency: None,
                source: c.src("@type"),
                confidence: conf,
            });
            c.text_field(out, "price", &["priceRange"]);
            c.number_field(
                out,
                "capacity",
                &["maximumAttendeeCapacity", "maximumOccupancy"],
            );
            c.text_field(
                out,
                "city",
                &[
                    "address.addressLocality",
                    "location.address.addressLocality",
                ],
            );
        }
    }
}

fn address_field(c: &Ctx, out: &mut Extraction, key: &str, base: &str) {
    let parts: Vec<String> = [
        "streetAddress",
        "addressLocality",
        "addressRegion",
        "postalCode",
    ]
    .iter()
    .filter_map(|p| at(c.item, &format!("{base}.{p}")).and_then(text))
    .collect();
    if !parts.is_empty() {
        out.set(Field {
            key: key.into(),
            value: parts.join(", "),
            number: None,
            currency: None,
            source: c.src(base),
            confidence: c.conf,
        });
    } else {
        c.text_field(out, key, &[base]);
    }
}

/// `<meta>` tags: OpenGraph name/image and the product price/availability tags shops publish.
fn read_meta(html: &str, url: &str, template: Template, out: &mut Extraction, title_only: bool) {
    let metas = meta_tags(html);
    let get = |k: &str| {
        metas
            .iter()
            .find(|(key, _)| key == k)
            .map(|(_, v)| v.clone())
    };
    let before = out.fields.len();
    let set_text = |out: &mut Extraction, key: &str, mk: &str| {
        if let Some(v) = get(mk) {
            out.set(Field {
                key: key.into(),
                value: v,
                number: None,
                currency: None,
                source: format!("meta:{mk}"),
                confidence: META,
            });
        }
    };
    set_text(out, "name", "og:title");
    if out.field("name").is_none() {
        if let Some(t) = title_text(html) {
            out.set(Field {
                key: "name".into(),
                value: t,
                number: None,
                currency: None,
                source: "meta:title".into(),
                confidence: META * 0.8,
            });
        }
    }
    if title_only {
        if out.fields.len() > before {
            out.sources.push("meta".into());
        }
        return;
    }
    if template == Template::Product {
        set_text(out, "image", "og:image");
        set_text(out, "brand", "product:brand");
        for (amount, currency) in [
            ("product:price:amount", "product:price:currency"),
            ("og:price:amount", "og:price:currency"),
            ("product:sale_price:amount", "product:sale_price:currency"),
        ] {
            if let Some(n) = get(amount).and_then(|a| parse_number(&a)) {
                let cur = get(currency).map(|c| c.to_ascii_uppercase());
                out.set(Field {
                    key: "price".into(),
                    value: money_text(n, cur.as_deref()),
                    number: Some(n),
                    currency: cur,
                    source: format!("meta:{amount}"),
                    confidence: META,
                });
                break;
            }
        }
        for k in ["product:availability", "og:availability"] {
            if let Some(a) = get(k) {
                out.set(Field {
                    key: "availability".into(),
                    value: availability_slug(&a),
                    number: None,
                    currency: None,
                    source: format!("meta:{k}"),
                    confidence: META,
                });
                break;
            }
        }
        if out.field("shop").is_none() {
            let shop = get("og:site_name").or_else(|| host_of(url));
            if let Some(s) = shop {
                out.set(Field {
                    key: "shop".into(),
                    value: s,
                    number: None,
                    currency: None,
                    source: "meta:og:site_name".into(),
                    confidence: META * 0.8,
                });
            }
        }
    }
    if out.fields.len() > before {
        out.sources.push("meta".into());
    }
}

fn host_of(url: &str) -> Option<String> {
    let rest = url.split_once("://").map(|(_, r)| r).unwrap_or(url);
    let host = rest
        .split(['/', '?', '#'])
        .next()?
        .trim_start_matches("www.");
    (!host.is_empty()).then(|| host.to_string())
}

/// A visible price in the page text: a currency sign or code next to a number. Returns (amount, ISO code when the
/// sign is unambiguous, the matched text).
pub fn text_price(html: &str) -> Option<(f64, Option<&'static str>, String)> {
    const SIGNS: [(&str, Option<&str>); 9] = [
        ("£", Some("GBP")),
        ("€", Some("EUR")),
        ("A$", Some("AUD")),
        ("AU$", Some("AUD")),
        ("US$", Some("USD")),
        ("NZ$", Some("NZD")),
        ("¥", None),
        ("₹", Some("INR")),
        ("$", None),
    ];
    let txt = visible_text(html);
    let mut best: Option<(usize, f64, Option<&'static str>, String)> = None;
    for (sign, code) in SIGNS {
        if let Some(i) = txt.find(sign) {
            let tail = &txt[i + sign.len()..];
            let num: String = tail
                .trim_start()
                .chars()
                .take_while(|c| c.is_ascii_digit() || matches!(c, '.' | ','))
                .collect();
            if let Some(n) = parse_number(&num).filter(|n| *n > 0.0) {
                if best.as_ref().map_or(true, |b| i < b.0) {
                    best = Some((i, n, code, format!("{sign}{num}")));
                }
            }
        }
    }
    best.map(|(_, n, c, s)| (n, c, s))
}

fn visible_text(html: &str) -> String {
    // Drop tags and the bodies of script/style (the fixture trimming already removed most of them).
    let mut out = String::with_capacity(html.len() / 2);
    let lower = html.to_ascii_lowercase();
    let mut i = 0;
    let b = html.as_bytes();
    while i < b.len() {
        if b[i] == b'<' {
            for skip in ["<script", "<style"] {
                if lower[i..].starts_with(skip) {
                    let close = if skip == "<script" {
                        "</script>"
                    } else {
                        "</style>"
                    };
                    if let Some(e) = lower[i..].find(close) {
                        i += e + close.len();
                        continue;
                    }
                }
            }
            match html[i..].find('>') {
                Some(e) => {
                    i += e + 1;
                    out.push(' ');
                }
                None => break,
            }
        } else {
            let next = html[i..].find('<').map_or(b.len(), |e| i + e);
            out.push_str(&html[i..next]);
            i = next;
        }
    }
    crate::dataset::markup::decode_entities(&out)
}

/// The low-confidence fallback for a product page with no structured price or stock.
fn text_fallback(html: &str, out: &mut Extraction) {
    let mut used = false;
    if out.field("price").is_none() {
        if let Some((n, code, matched)) = text_price(html) {
            out.set(Field {
                key: "price".into(),
                value: money_text(n, code),
                number: Some(n),
                currency: code.map(String::from),
                source: format!("text:first-price \"{matched}\""),
                confidence: TEXT,
            });
            used = true;
        }
    }
    if out.field("availability").is_none() {
        let txt = visible_text(html).to_lowercase();
        let v = if txt.contains("out of stock") || txt.contains("sold out") {
            Some("out_of_stock")
        } else if txt.contains("in stock") {
            Some("in_stock")
        } else {
            None
        };
        if let Some(v) = v {
            out.set(Field {
                key: "availability".into(),
                value: v.into(),
                number: None,
                currency: None,
                source: "text:stock-phrase".into(),
                confidence: TEXT,
            });
            used = true;
        }
    }
    if used {
        out.sources.push("text".into());
    }
}

#[cfg(test)]
mod tests;
