//! Product description opening (`ansvisor:product-description-opening`). On a page with Product or
//! ProductGroup JSON-LD, the first 40 words or 250 characters of the main text should name the
//! product type and at least two key attributes (a material, a size, a colour, a measure with its
//! unit, a fit or use, a compatibility word). Pass when both hold; warn when exactly one holds;
//! fail when neither does. English pages only: other languages are not applicable. The product
//! type comes from the JSON-LD `category` (its last segment), else the last word of the `name`'s
//! first segment. The attribute lexicon is webfold's own and deliberately short.

use std::collections::BTreeSet;

use crate::seo::SignalSeverity;
use crate::seo_audit::{CrawledPage, Finding, SiteInputs};
use crate::seo_rules::finding;

/// The opening: whichever of these ends first.
const OPENING_WORDS: usize = 40;
const OPENING_CHARS: usize = 250;
/// Attributes the opening needs beside the product type.
const MIN_ATTRIBUTES: usize = 2;

const MATERIALS: &[&str] = &[
    "cotton",
    "wool",
    "merino",
    "cashmere",
    "leather",
    "suede",
    "silk",
    "linen",
    "nylon",
    "polyester",
    "denim",
    "canvas",
    "fleece",
    "velvet",
    "acrylic",
    "steel",
    "stainless",
    "aluminium",
    "aluminum",
    "titanium",
    "carbon",
    "plastic",
    "glass",
    "ceramic",
    "porcelain",
    "wood",
    "oak",
    "walnut",
    "bamboo",
    "cork",
    "rubber",
    "silicone",
    "foam",
    "resin",
    "marble",
    "granite",
    "copper",
    "brass",
    "paper",
    "cardboard",
    "mesh",
    "elastane",
    "gore-tex",
];
const COLOURS: &[&str] = &[
    "black",
    "white",
    "red",
    "blue",
    "green",
    "yellow",
    "orange",
    "pink",
    "purple",
    "violet",
    "brown",
    "grey",
    "gray",
    "beige",
    "navy",
    "silver",
    "gold",
    "olive",
    "khaki",
    "cream",
    "ivory",
    "teal",
    "maroon",
    "burgundy",
    "turquoise",
    "coral",
    "tan",
    "charcoal",
    "rose",
];
const SIZES: &[&str] = &[
    "small",
    "medium",
    "large",
    "xs",
    "xl",
    "xxl",
    "xxs",
    "extra-large",
    "one-size",
    "petite",
    "tall",
    "mini",
    "compact",
    "king",
    "queen",
    "twin",
    "full-size",
    "standard",
    "slim",
    "regular",
    "wide",
    "narrow",
];
const FITS_AND_USES: &[&str] = &[
    "slim-fit",
    "regular-fit",
    "relaxed-fit",
    "loose-fit",
    "oversized",
    "tapered",
    "fitted",
    "waterproof",
    "water-resistant",
    "windproof",
    "breathable",
    "lightweight",
    "cushioned",
    "insulated",
    "wireless",
    "rechargeable",
    "portable",
    "running",
    "training",
    "hiking",
    "walking",
    "cycling",
    "swimming",
    "camping",
    "travel",
    "gaming",
    "outdoor",
    "everyday",
    "office",
    "kitchen",
    "garden",
    "winter",
    "summer",
    "yoga",
    "gym",
    "dishwasher-safe",
    "machine-washable",
];
const COMPATIBILITY: &[&str] = &[
    "compatible",
    "universal",
    "fits",
    "adapter",
    "replacement",
    "works-with",
    "bluetooth",
    "usb",
    "usb-c",
    "hdmi",
    "wifi",
    "wi-fi",
    "ios",
    "android",
    "iphone",
    "ipad",
    "macbook",
];
const CAPACITY_WORDS: &[&str] = &[
    "capacity", "litre", "liter", "litres", "liters", "gallon", "quart", "pack", "set", "pieces",
    "piece", "count", "dozen",
];
/// Units that make a number a measure: `268 g`, `6 mm`, `30 L`, `5000 mAh`.
const UNITS: &[&str] = &[
    "mm", "cm", "m", "km", "in", "inch", "inches", "ft", "mg", "g", "kg", "lb", "lbs", "oz", "ml",
    "cl", "l", "w", "kw", "v", "mah", "wh", "gb", "tb", "hz", "ghz", "mp", "pcs",
];
/// Words that can be a product name's noise rather than its type.
const NOISE: &[&str] = &[
    "the", "a", "an", "and", "for", "with", "of", "by", "in", "new", "pack", "set", "size",
];
/// English stop words, to tell English text apart when the page declares no language.
const ENGLISH_STOPS: &[&str] = &[
    "the", "and", "with", "for", "of", "to", "in", "is", "your", "our",
];

/// The product JSON-LD node on the page, if any.
fn product_node(page: &CrawledPage) -> Option<serde_json::Value> {
    fn find(v: &serde_json::Value) -> Option<serde_json::Value> {
        match v {
            serde_json::Value::Object(map) => {
                let types = match map.get("@type") {
                    Some(serde_json::Value::String(t)) => vec![t.clone()],
                    Some(serde_json::Value::Array(a)) => a
                        .iter()
                        .filter_map(|x| x.as_str().map(str::to_string))
                        .collect(),
                    _ => Vec::new(),
                };
                if types.iter().any(|t| t == "Product" || t == "ProductGroup") {
                    return Some(v.clone());
                }
                map.values().find_map(find)
            }
            serde_json::Value::Array(items) => items.iter().find_map(find),
            _ => None,
        }
    }
    page.analysis
        .json_ld
        .iter()
        .filter_map(|b| serde_json::from_str::<serde_json::Value>(&b.raw).ok())
        .find_map(|v| find(&v))
}

/// The product type words: the last segment of `category`, else the last word of the name's
/// first segment that is not noise.
fn type_words(node: &serde_json::Value) -> Vec<String> {
    let category = match node.get("category") {
        Some(serde_json::Value::String(s)) => Some(s.clone()),
        Some(serde_json::Value::Array(a)) => a.first().and_then(|x| x.as_str()).map(str::to_string),
        _ => None,
    };
    if let Some(cat) = category {
        let last = cat.rsplit(['>', '/', '»', '|']).next().unwrap_or("").trim();
        let words: Vec<String> = last
            .split_whitespace()
            .map(stem)
            .filter(|w| !w.is_empty() && !NOISE.contains(&w.as_str()))
            .collect();
        if !words.is_empty() {
            return words;
        }
    }
    let name = node.get("name").and_then(|n| n.as_str()).unwrap_or("");
    let first = name
        .split([',', '|', '(', '–'])
        .next()
        .unwrap_or("")
        .split(" - ")
        .next()
        .unwrap_or("");
    first
        .split_whitespace()
        .map(|w| {
            w.trim_matches(|c: char| !c.is_alphanumeric())
                .to_ascii_lowercase()
        })
        .filter(|w| {
            !w.is_empty() && w.chars().all(char::is_alphabetic) && !NOISE.contains(&w.as_str())
        })
        .last()
        .map(|w| vec![stem(&w)])
        .unwrap_or_default()
}

/// A word's form for matching: lowercase, plural `s` removed.
fn stem(word: &str) -> String {
    let w = word.to_ascii_lowercase();
    if w.len() > 3 && w.ends_with('s') && !w.ends_with("ss") {
        w[..w.len() - 1].to_string()
    } else {
        w
    }
}

/// The opening: the first 40 words or 250 characters of the main text, whichever ends first.
fn opening(text: &str) -> String {
    let mut out = String::new();
    for (i, word) in text.split_whitespace().enumerate() {
        if i >= OPENING_WORDS {
            break;
        }
        let next = if out.is_empty() {
            word.len()
        } else {
            out.len() + 1 + word.len()
        };
        if next > OPENING_CHARS {
            break;
        }
        if !out.is_empty() {
            out.push(' ');
        }
        out.push_str(word);
    }
    out
}

/// Attributes named in the opening: distinct lexicon terms plus distinct measures.
fn attributes(opening: &str) -> BTreeSet<String> {
    let tokens: Vec<String> = opening
        .to_ascii_lowercase()
        .split_whitespace()
        .map(|t| {
            t.trim_matches(|c: char| !(c.is_alphanumeric() || c == '-' || c == '%' || c == '.'))
                .to_string()
        })
        .filter(|t| !t.is_empty())
        .collect();
    let mut found = BTreeSet::new();
    let lexicon = [
        MATERIALS,
        COLOURS,
        SIZES,
        FITS_AND_USES,
        COMPATIBILITY,
        CAPACITY_WORDS,
    ];
    for token in &tokens {
        for list in lexicon {
            if list.contains(&token.as_str()) {
                found.insert(token.clone());
            }
        }
        if token.ends_with('%') && token.trim_end_matches('%').parse::<f64>().is_ok() {
            found.insert(token.clone());
        }
    }
    for pair in tokens.windows(2) {
        let (num, unit) = (&pair[0], &pair[1]);
        let number = num.trim_end_matches(|c: char| c.is_alphabetic());
        if number.chars().any(|c| c.is_ascii_digit()) && UNITS.contains(&unit.as_str()) {
            found.insert(format!("{num} {unit}"));
        }
    }
    // A number glued to its unit ("268g", "15.6in") is one measure too.
    for token in &tokens {
        let split = token.find(|c: char| c.is_alphabetic());
        if let Some(at) = split {
            let (num, unit) = token.split_at(at);
            if !num.is_empty()
                && num.chars().all(|c| c.is_ascii_digit() || c == '.')
                && UNITS.contains(&unit)
            {
                found.insert(token.clone());
            }
        }
    }
    found
}

/// Whether the opening names the product type: any of the type words, in stem form.
fn names_type(opening: &str, type_words: &[String]) -> bool {
    if type_words.is_empty() {
        return false;
    }
    opening
        .split_whitespace()
        .map(|w| stem(w.trim_matches(|c: char| !c.is_alphanumeric() && c != '-')))
        .any(|w| type_words.iter().any(|t| *t == w))
}

/// English text: the declared `lang` starts with `en`, or, when none is declared, the opening has
/// at least three English stop words.
fn is_english(lang: Option<&str>, opening: &str) -> bool {
    match lang.map(str::trim).filter(|l| !l.is_empty()) {
        Some(l) => l.to_ascii_lowercase().starts_with("en"),
        None => {
            let stops = opening
                .split_whitespace()
                .filter(|w| {
                    ENGLISH_STOPS.contains(
                        &w.to_ascii_lowercase()
                            .trim_matches(|c: char| !c.is_alphabetic()),
                    )
                })
                .count();
            stops >= 3
        }
    }
}

pub(super) fn page_findings(_inputs: &SiteInputs, page: &CrawledPage) -> Vec<Finding> {
    if !crate::seo_rules::is_ok(page) {
        return Vec::new();
    }
    let Some(node) = product_node(page) else {
        return Vec::new();
    };
    let text = super::quality::main_text(page);
    let opening = opening(&text);
    if opening.trim().is_empty() {
        return Vec::new();
    }
    if !is_english(page.analysis.lang.as_deref(), &opening) {
        return Vec::new();
    }
    let type_ok = names_type(&opening, &type_words(&node));
    let attrs = attributes(&opening);
    let attrs_ok = attrs.len() >= MIN_ATTRIBUTES;
    let (severity, verdict) = match (type_ok, attrs_ok) {
        (true, true) => return Vec::new(),
        (false, false) => (
            SignalSeverity::Fail,
            "names neither the product type nor two key attributes",
        ),
        (true, false) => (
            SignalSeverity::Warn,
            "names the product type but fewer than two key attributes",
        ),
        (false, true) => (
            SignalSeverity::Warn,
            "names two key attributes but not the product type",
        ),
    };
    vec![finding(
        "content",
        "CONTENT_PRODUCT_DESCRIPTION_OPENING",
        severity,
        format!(
            "The product description's opening (first 40 words or 250 characters) {verdict}; {} attribute(s) found",
            attrs.len()
        ),
        Some(&page.url),
        true,
    )]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn page(lang: Option<&str>, json_ld: &str, body: &str) -> CrawledPage {
        let mut analysis = crate::seo::SeoAnalysis {
            lang: lang.map(str::to_string),
            ..Default::default()
        };
        analysis.json_ld = vec![crate::seo::JsonLdBlock {
            type_name: "Product".into(),
            raw: json_ld.to_string(),
        }];
        CrawledPage {
            url: "https://shop.test/p".into(),
            status: 200,
            html: format!("<html lang=\"en\"><body><main><p>{body}</p></main></body></html>"),
            analysis,
            ..Default::default()
        }
    }

    fn run(p: &CrawledPage) -> Vec<Finding> {
        let inputs = SiteInputs {
            pages: vec![p.clone()],
            ..Default::default()
        };
        page_findings(&inputs, p)
    }

    const SHOE: &str = r#"{"@type":"Product","name":"Acme Trail Running Shoe - Blue","category":"Footwear > Running Shoes"}"#;

    #[test]
    fn type_and_two_attributes_pass() {
        let p = page(
            Some("en"),
            SHOE,
            "The lightweight trail running shoe has a breathable mesh upper, 268 g per shoe and a blue colourway.",
        );
        assert!(run(&p).is_empty());
    }

    #[test]
    fn type_only_warns() {
        let p = page(
            Some("en"),
            SHOE,
            "Our shoe is made for people who love long days out with friends and family.",
        );
        let f = run(&p);
        assert_eq!(f.len(), 1);
        assert_eq!(f[0].severity, SignalSeverity::Warn);
        assert_eq!(f[0].code, "CONTENT_PRODUCT_DESCRIPTION_OPENING");
    }

    #[test]
    fn neither_fails() {
        let p = page(
            Some("en"),
            SHOE,
            "Since 1998 we have believed in good stories told well by a small team of friends.",
        );
        assert_eq!(run(&p)[0].severity, SignalSeverity::Fail);
    }

    #[test]
    fn attributes_after_the_opening_do_not_count() {
        // 'breathable', 'blue' and '268 g' sit past the opening, so only 'running' counts.
        let filler = "word ".repeat(45);
        let p = page(
            Some("en"),
            SHOE,
            &format!("Trail running shoe. {filler} breathable blue 268 g"),
        );
        let f = run(&p);
        assert_eq!(f.len(), 1);
        assert!(f[0].message.contains("1 attribute(s) found"));
    }

    #[test]
    fn non_english_page_is_not_applicable() {
        let p = page(
            Some("de"),
            SHOE,
            "Der leichte Laufschuh aus Mesh, 268 g, in Blau für lange Tage.",
        );
        assert!(run(&p).is_empty());
    }

    #[test]
    fn category_is_preferred_over_name() {
        let node: serde_json::Value = serde_json::from_str(SHOE).unwrap_or_default();
        // The category's last segment ("Running Shoes") wins over the name's "Shoe".
        assert_eq!(
            type_words(&node),
            vec!["running".to_string(), "shoe".to_string()]
        );
    }

    #[test]
    fn no_product_json_ld_is_not_applicable() {
        let mut p = page(
            Some("en"),
            r#"{"@type":"Article","name":"x"}"#,
            "Blue trail shoe, 268 g.",
        );
        p.analysis.json_ld[0].type_name = "Article".into();
        assert!(run(&p).is_empty());
    }
}
