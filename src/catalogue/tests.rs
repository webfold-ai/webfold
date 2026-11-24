//! Real pages (tests/fixtures/catalogue, provenance in SOURCES.md) with the expected values written down from the
//! raw markup before the extractor existed, plus SYNTHETIC inline samples for the non-product templates.

use super::*;

fn fixture(name: &str) -> String {
    let path = format!(
        "{}/tests/fixtures/catalogue/{name}",
        env!("CARGO_MANIFEST_DIR")
    );
    std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{path}: {e}"))
}

fn num(x: &Extraction, key: &str) -> Option<f64> {
    x.field(key).and_then(|f| f.number)
}

fn val<'a>(x: &'a Extraction, key: &str) -> Option<&'a str> {
    x.field(key).map(|f| f.value.as_str())
}

#[test]
fn adafruit_jsonld_product() {
    let x = extract(
        &fixture("adafruit-4296.html"),
        "https://www.adafruit.com/product/4296",
        None,
    );
    assert_eq!(x.template, Some(Template::Product));
    assert_eq!(val(&x, "name"), Some("Raspberry Pi 4 Model B - 4 GB RAM"));
    assert_eq!(num(&x, "price"), Some(120.0));
    assert_eq!(x.field("price").unwrap().currency.as_deref(), Some("USD"));
    assert_eq!(
        x.field("price").unwrap().source,
        "jsonld:Product.offers.price"
    );
    assert!((x.field("price").unwrap().confidence - 0.95).abs() < 1e-6);
    assert_eq!(val(&x, "availability"), Some("in_stock"));
    assert_eq!(val(&x, "sku"), Some("4296"));
    assert_eq!(x.sources.first().map(String::as_str), Some("jsonld"));
}

#[test]
fn sparkfun_jsonld_product_without_availability() {
    let x = extract(
        &fixture("sparkfun-15096.html"),
        "https://www.sparkfun.com/products/15096",
        None,
    );
    assert_eq!(x.template, Some(Template::Product));
    assert_eq!(num(&x, "price"), Some(10.5));
    assert_eq!(x.field("price").unwrap().currency.as_deref(), Some("USD"));
    assert_eq!(val(&x, "sku"), Some("DEV-15096"));
    // The JSON-LD offer has no availability; whatever we report must not claim the JSON-LD said it.
    if let Some(a) = x.field("availability") {
        assert!(!a.source.starts_with("jsonld:"), "{a:?}");
    }
}

#[test]
fn pishop_jsonld_with_rating_and_brand() {
    let x = extract(
        &fixture("pishop-pi5-8gb.html"),
        "https://www.pishop.us/product/raspberry-pi-5-8gb/",
        None,
    );
    assert_eq!(x.template, Some(Template::Product));
    assert_eq!(num(&x, "price"), Some(175.0));
    assert_eq!(val(&x, "brand"), Some("Raspberry Pi"));
    assert_eq!(num(&x, "rating"), Some(5.0));
    assert_eq!(num(&x, "review_count"), Some(2.0));
    assert_eq!(val(&x, "availability"), Some("in_stock"));
}

#[test]
fn core_electronics_jsonld_beats_its_microdata() {
    let x = extract(
        &fixture("core-electronics-pi5-8gb.html"),
        "https://core-electronics.com.au/raspberry-pi-5-model-b-8gb.html",
        None,
    );
    assert_eq!(x.template, Some(Template::Product));
    assert_eq!(num(&x, "price"), Some(283.85));
    assert_eq!(x.field("price").unwrap().currency.as_deref(), Some("AUD"));
    assert_eq!(num(&x, "review_count"), Some(126.0));
    assert!(x.field("price").unwrap().source.starts_with("jsonld:"));
}

#[test]
fn steam_microdata_only() {
    let x = extract(
        &fixture("steam-portal2.html"),
        "https://store.steampowered.com/app/620/Portal_2/",
        None,
    );
    assert_eq!(x.template, Some(Template::Product));
    assert_eq!(val(&x, "name"), Some("Portal 2"));
    assert_eq!(num(&x, "price"), Some(14.15));
    assert_eq!(x.field("price").unwrap().currency.as_deref(), Some("AUD"));
    assert!(x.field("price").unwrap().source.starts_with("microdata:"));
    assert_eq!(num(&x, "rating"), Some(10.0));
    assert_eq!(num(&x, "review_count"), Some(175038.0));
}

#[test]
fn page_without_structured_data_falls_back_with_low_confidence() {
    let x = extract(
        &fixture("books-toscrape-light-in-the-attic.html"),
        "https://books.toscrape.com/catalogue/a-light-in-the-attic_1000/index.html",
        None,
    );
    assert_eq!(x.template, Some(Template::Product));
    let p = x.field("price").expect("text price");
    assert_eq!(p.number, Some(51.77));
    assert_eq!(p.currency.as_deref(), Some("GBP"));
    assert!(p.source.starts_with("text:"));
    assert!(p.confidence < 0.5, "{p:?}");
    assert_eq!(val(&x, "availability"), Some("in_stock"));
    assert!(x.sources.iter().any(|s| s == "text"));
}

#[test]
fn a_page_with_no_price_and_no_type_is_not_called_a_product() {
    let html =
        "<html><head><title>About us</title></head><body><p>We make things.</p></body></html>";
    let x = extract(html, "https://example.org/about", None);
    assert_eq!(x.template, None);
    assert_eq!(val(&x, "name"), Some("About us"));
}

#[test]
fn hint_forces_the_template() {
    let html = r#"<script type="application/ld+json">{"@context":"https://schema.org","@type":"Organization","name":"Shop"}</script>
        <script type="application/ld+json">{"@type":"Product","name":"Widget","offers":{"price":"9.99","priceCurrency":"eur"}}</script>"#;
    let x = extract(html, "https://shop.example", None);
    assert_eq!(
        x.template,
        Some(Template::Product),
        "Product outranks Organization"
    );
    assert_eq!(x.field("price").unwrap().currency.as_deref(), Some("EUR"));
    let c = extract(html, "https://shop.example", Some(Template::Company));
    assert_eq!(c.template, Some(Template::Company));
    assert_eq!(val(&c, "name"), Some("Shop"));
}

#[test]
fn invalid_jsonld_is_reported_not_silently_dropped() {
    let html =
        r#"<script type="application/ld+json">{"@type":"Product", oops}</script><p>$5.00</p>"#;
    let x = extract(html, "https://x.example", None);
    assert_eq!(x.problems.len(), 1, "{:?}", x.problems);
    assert_eq!(
        x.field("price").unwrap().source.split(' ').next(),
        Some("text:first-price")
    );
}

#[test]
fn meta_tags_give_price_when_no_schema() {
    let html = r#"<meta content="19.95" property="product:price:amount"><meta property="product:price:currency" content="NZD">
        <meta property="og:title" content="Mug"><meta property="product:availability" content="out of stock">"#;
    let x = extract(html, "https://mugs.example/m", Some(Template::Product));
    assert_eq!(num(&x, "price"), Some(19.95));
    assert_eq!(
        x.field("price").unwrap().source,
        "meta:product:price:amount"
    );
    assert_eq!(val(&x, "availability"), Some("out_of_stock"));
    assert_eq!(val(&x, "shop"), Some("mugs.example"));
}

// ---- SYNTHETIC samples for the other templates -----------------------------------------------------------------

fn ld(body: &str) -> String {
    format!(r#"<script type="application/ld+json">{body}</script>"#)
}

#[test]
fn synthetic_job_posting() {
    let x = extract(
        &ld(
            r#"{"@type":"JobPosting","title":"Rust engineer","hiringOrganization":{"@type":"Organization","name":"Acme"},
        "jobLocationType":"TELECOMMUTE","datePosted":"2026-11-01","baseSalary":{"@type":"MonetaryAmount","currency":"AUD",
        "value":{"@type":"QuantitativeValue","minValue":150000,"maxValue":180000,"unitText":"YEAR"}},"url":"https://acme.example/jobs/1"}"#,
        ),
        "https://acme.example/jobs/1",
        None,
    );
    assert_eq!(x.template, Some(Template::JobPosting));
    assert_eq!(val(&x, "name"), Some("Rust engineer"));
    assert_eq!(val(&x, "company"), Some("Acme"));
    assert_eq!(val(&x, "workplace_type"), Some("remote"));
    assert_eq!(num(&x, "salary_min"), Some(150000.0));
    assert_eq!(num(&x, "salary_max"), Some(180000.0));
    assert_eq!(val(&x, "salary"), Some("150000–180000 AUD per year"));
    assert_eq!(val(&x, "date"), Some("2026-11-01"));
}

#[test]
fn synthetic_recipe_event_software_estate_venue_company_article() {
    let r = extract(
        &ld(
            r#"{"@type":"Recipe","name":"Dal","recipeCuisine":"Indian","totalTime":"PT20M","suitableForDiet":"https://schema.org/VegetarianDiet"}"#,
        ),
        "u",
        None,
    );
    assert_eq!(r.template, Some(Template::Recipe));
    assert_eq!(num(&r, "cook_time"), Some(20.0));
    assert_eq!(val(&r, "diet"), Some("vegetarian"));

    let e = extract(
        &ld(
            r#"{"@type":"MusicEvent","name":"Gig","startDate":"2026-12-05T19:30:00+11:00","eventAttendanceMode":"https://schema.org/OfflineEventAttendanceMode","location":{"@type":"Place","address":{"addressLocality":"Hobart"}},"isAccessibleForFree":true}"#,
        ),
        "u",
        None,
    );
    assert_eq!(e.template, Some(Template::Event));
    assert_eq!(val(&e, "date"), Some("2026-12-05"));
    assert_eq!(val(&e, "time"), Some("19:30"));
    assert_eq!(val(&e, "format"), Some("in person"));
    assert_eq!(val(&e, "city"), Some("Hobart"));
    assert_eq!(val(&e, "free"), Some("true"));

    let s = extract(
        &ld(
            r#"{"@type":"SoftwareApplication","name":"Tool","license":"MIT","operatingSystem":"Linux","offers":[{"price":0,"priceCurrency":"USD"},{"price":"12","priceCurrency":"USD"}]}"#,
        ),
        "u",
        None,
    );
    assert_eq!(s.template, Some(Template::SoftwareTool));
    assert_eq!(val(&s, "free_plan"), Some("true"));
    assert_eq!(num(&s, "starting_price"), Some(12.0));

    let h = extract(
        &ld(
            r#"{"@type":"Apartment","name":"2br flat","numberOfBedrooms":2,"numberOfBathroomsTotal":1,"floorSize":{"value":72,"unitCode":"MTK"},"address":{"streetAddress":"1 Main St","addressLocality":"Hobart"},"offers":{"price":650000,"priceCurrency":"AUD"}}"#,
        ),
        "u",
        None,
    );
    assert_eq!(h.template, Some(Template::RealEstate));
    assert_eq!(num(&h, "bedrooms"), Some(2.0));
    assert_eq!(val(&h, "floor_area"), Some("72 m²"));
    assert_eq!(val(&h, "address"), Some("1 Main St, Hobart"));
    assert_eq!(num(&h, "price"), Some(650000.0));

    let v = extract(
        &ld(
            r#"{"@type":"EventVenue","name":"Hall","maximumAttendeeCapacity":400,"priceRange":"$$"}"#,
        ),
        "u",
        None,
    );
    assert_eq!(v.template, Some(Template::Venue));
    assert_eq!(num(&v, "capacity"), Some(400.0));

    let c = extract(
        &ld(
            r#"{"@type":"Corporation","name":"Co","industry":"Software","foundingDate":"2019-03-01","address":{"addressLocality":"Sydney"}}"#,
        ),
        "u",
        None,
    );
    assert_eq!(c.template, Some(Template::Company));
    assert_eq!(num(&c, "founding_year"), Some(2019.0));
    assert_eq!(val(&c, "headquarters"), Some("Sydney"));

    let a = extract(
        &ld(
            r#"{"@type":"NewsArticle","headline":"News","publisher":{"name":"Paper"},"author":[{"name":"A"},{"name":"B"}],"datePublished":"2026-11-10","wordCount":900}"#,
        ),
        "u",
        None,
    );
    assert_eq!(a.template, Some(Template::Article));
    assert_eq!(val(&a, "author"), Some("A, B"));
    assert_eq!(num(&a, "reading_time"), Some(4.0));
}

#[test]
fn helpers() {
    assert_eq!(parse_number("1,299.00"), Some(1299.0));
    assert_eq!(parse_number("12,50"), Some(12.5));
    assert_eq!(parse_number("AU $283.85"), Some(283.85));
    assert_eq!(availability_slug("https://schema.org/InStock"), "in_stock");
    assert_eq!(
        availability_slug("http://schema.org/OutOfStock"),
        "out_of_stock"
    );
    assert_eq!(availability_slug("PreOrder"), "pre_order");
    assert_eq!(duration_minutes("PT1H20M"), Some(80.0));
    assert_eq!(duration_minutes("P1DT30M"), Some(1470.0));
    assert_eq!(duration_minutes("20 minutes"), None);
    for t in Template::ALL {
        assert_eq!(Template::from_slug(t.slug()), Some(t));
        assert!(t.fields().iter().any(|f| f.key == "name"));
    }
}
