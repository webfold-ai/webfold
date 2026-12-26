//! The trust signals of a page that sells: a four-dimension score of the visible text, in the
//! shape of the source suite's `trust_signals.py` (a behavioral port of the method and its test
//! expectations; see ATTRIBUTION.md):
//!
//! - **Testimonials** (35): three or more quotes of 40 characters or more, as `<blockquote>`
//!   elements or quoted spans of the visible text, score 25; a number and an attribution among
//!   them add 10.
//! - **Social proof** (30): customer or user counts, a "trusted by" or "served more than" claim,
//!   result numbers, percentage results; three or four classes score 30, two 20, one 10.
//! - **Risk reversal** (25): a free trial or tier, no card required, cancel any time, a
//!   guarantee, pay-for-success wording (not charged for failed calls), a refund rule; three or
//!   more classes score 25, two 15, one 8.
//! - **Authority** (10): certifications, awards, media or review mentions, customer cases; two
//!   or more classes score 10, one 5.
//!
//! 75 or more is strong, 50 to 74 medium, below 50 weak (`EEAT_TRUST_SIGNALS_WEAK`); a medium
//! page is noted without a score change (`EEAT_TRUST_SIGNALS_PARTIAL`). The advice repeats the
//! source's rule B32: it names the risk-reversal classes it recognised and asks for the ones the
//! business truly offers, and never suggests writing "no credit card required", "cancel
//! anytime" or "guarantee" as such.
//!
//! Which pages are judged is a heuristic: a page that sells by its path (pricing, plans, product,
//! service, demo, trial, sign-up, shop, offer) or by its markup (Product, Offer, Service,
//! SoftwareApplication). A content site's articles and its home page are not sales pages and are
//! left alone. A page the crawl reached through a redirect is judged by the address it landed on.

use std::sync::OnceLock;

use regex::Regex;

use super::scan::{collapse, path_of, strip_tags, warn, PageFacts};
use crate::seo::SignalSeverity;
use crate::seo_audit::Finding;
use crate::seo_rules::finding;

/// Path segments (first segment, or the page's own last segment) that mark a page that sells.
const SELLING_SEGMENTS: &[&str] = &[
    "pricing",
    "plans",
    "pricing-plans",
    "product",
    "products",
    "services",
    "service",
    "buy",
    "purchase",
    "order",
    "signup",
    "sign-up",
    "register",
    "demo",
    "trial",
    "offer",
    "offers",
    "sale",
    "deals",
    "checkout",
    "cart",
    "shop",
    "store",
];

/// JSON-LD types that mark a page that sells whatever its path.
const SELLING_TYPES: &[&str] = &["Product", "Offer", "Service", "SoftwareApplication"];

/// A quote of this many characters or more counts as a testimonial.
const QUOTE_MIN_CHARS: usize = 40;

/// `(class, pattern)` for the three keyword-scored dimensions. English and Chinese wordings
/// as the source's vocabulary lists them.
fn risk_patterns() -> &'static Vec<(&'static str, Regex)> {
    static RISK: OnceLock<Vec<(&'static str, Regex)>> = OnceLock::new();
    RISK.get_or_init(|| {
        let build = |pattern: &str| Regex::new(&format!("(?i){pattern}")).expect("risk pattern");
        vec![
            (
                "free trial or tier",
                build(r"free trial|start(?:ing)? for free|\d+[- ]day free|免费试用|免费体验"),
            ),
            (
                "no card required",
                build(r"no credit card(?: required)?|without credit card|无需信用卡|不用信用卡|免信用卡"),
            ),
            (
                "cancel any time",
                build(r"cancel (?:anytime|at any time)|随时取消|随时退订|随时停用"),
            ),
            (
                "guarantee",
                build(r"guarantee[ds]?|money[- ]back|退款保证|保证退款|无条件退款|\d+\s*天无理由|担保"),
            ),
            (
                "pay for success",
                build(concat!(
                    r#"(?:not|never|won't be|aren't|are not|isn't|is not)\s+(?:be\s+)?(?:charged|billed)\s+for\s+(?:any\s+)?(?:failed|unsuccessful|errored)"#,
                    "|no charge for (?:failed|unsuccessful)|failed (?:calls|requests|tasks|jobs) (?:are|is) (?:free|not (?:charged|billed))",
                    "|(?:pay|charged|billed) only (?:for|on) success|only pay for success|pay per success",
                    "|失败不(?:扣费|收费|计费|扣款)|按成功(?:计费|收费|扣费)|成功才(?:计费|收费|扣费)|只为成功.{0,6}付费"
                )),
            ),
            (
                "refund rule",
                build(r"refund(?:s|ed|able)?|退款|退费|可退回|原路退回"),
            ),
        ]
    })
}

fn social_patterns() -> &'static Vec<(&'static str, Regex)> {
    static SOCIAL: OnceLock<Vec<(&'static str, Regex)>> = OnceLock::new();
    SOCIAL.get_or_init(|| {
        let build = |pattern: &str| Regex::new(&format!("(?i){pattern}")).expect("social pattern");
        vec![
            (
                "customer or user counts",
                build(
                    r"\d[\d,.\x{FF0C}]*\s*(?:万|亿|[kKmM]\+?|\+)?\s*(?:customers|users|clients|companies|teams|brands|businesses|developers|stores|sites|人|家|名|企业|客户|用户|商户|开发者)",
                ),
            ),
            (
                "trusted by or served more than",
                build(r"trusted by|used by|服务(?:过|超过)|超过\s*\d|被.{0,12}(?:使用|信赖)"),
            ),
            (
                "result numbers",
                build(r"(?:increas|boost|grew|improv|reduc|sav|提升|增长|提高|降低|节省)[^.\n]{0,50}?\d[\d.,]*\s*%?"),
            ),
            ("percentage results", build(r"\d[\d.,]*\s*%")),
        ]
    })
}

fn authority_patterns() -> &'static Vec<(&'static str, Regex)> {
    static AUTHORITY: OnceLock<Vec<(&'static str, Regex)>> = OnceLock::new();
    AUTHORITY.get_or_init(|| {
        let build = |pattern: &str| Regex::new(&format!("(?i){pattern}")).expect("authority pattern");
        vec![
            (
                "certifications",
                build(r"certified|certification|ISO\s?\d{4,}|SOC\s?2|GDPR|HIPAA|认证|资质|合规"),
            ),
            (
                "awards",
                build(r"award|winner|won (?:the )?best|top\s?\d+|获奖|奖项|冠军"),
            ),
            (
                "media or review mentions",
                build(
                    r"(?:as seen in|featured in|mentioned in|reviewed by)|\b(?:TechCrunch|Forbes|Wired|Gartner|CNET|PCMag|Bloomberg)\b|媒体报道|权威媒体|上榜",
                ),
            ),
            (
                "customer cases",
                build(r"case stud|customer stor|成功案例|客户案例|合作伙伴"),
            ),
        ]
    })
}

fn attribution_pattern() -> &'static Regex {
    static ATTRIBUTION: OnceLock<Regex> = OnceLock::new();
    ATTRIBUTION.get_or_init(|| {
        Regex::new(&format!(
            "(?i){}",
            r"—|──|——|–|\bby\b|\bCEO\b|\bCTO\b|\bCFO\b|co[- ]?founder|founder|director|创始人|联合创始人|首席执行官|总裁|总监|经理|负责人|作者"
        ))
        .expect("attribution pattern")
    })
}

fn quote_span_pattern() -> &'static Regex {
    static QUOTE: OnceLock<Regex> = OnceLock::new();
    QUOTE.get_or_init(|| Regex::new(r#"“([^”]{40,})”|"([^"]{40,})""#).expect("quote pattern"))
}

/// The four sub-scores of one page.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TrustScore {
    pub testimonials: u8,
    pub social: u8,
    pub risk: u8,
    pub authority: u8,
    /// The social-proof classes the text hits.
    pub social_hits: Vec<&'static str>,
    /// The risk-reversal classes the text hits.
    pub risk_hits: Vec<&'static str>,
    /// The authority classes the text hits.
    pub authority_hits: Vec<&'static str>,
    /// Quotes of 40 characters or more, as `<blockquote>` text or quoted spans.
    pub quotes: usize,
}

impl TrustScore {
    pub fn total(&self) -> u16 {
        u16::from(self.testimonials)
            + u16::from(self.social)
            + u16::from(self.risk)
            + u16::from(self.authority)
    }

    /// `strong` (75+), `medium` (50-74) or `weak`.
    pub fn grade(&self) -> &'static str {
        match self.total() {
            75..=100 => "strong",
            50..=74 => "medium",
            _ => "weak",
        }
    }
}

/// Score a page from its visible text and its `<blockquote>` elements.
pub fn score(text: &str, blockquotes: &[String]) -> TrustScore {
    // Testimonials: blockquotes and quoted spans of the visible text, 40 characters or more. One
    // testimonial counts once: a quotation marked up inside a blockquote is the blockquote's, not
    // a second one found again in the visible text, and the same text repeated is one testimonial
    // (the source counts both again; Orca item 782 review).
    let mut candidates: Vec<String> = Vec::new();
    for quote in blockquotes {
        let quote = collapse(quote);
        if quote.chars().count() >= QUOTE_MIN_CHARS && !candidates.contains(&quote) {
            candidates.push(quote);
        }
    }
    let blockquote_count = candidates.len();
    for caps in quote_span_pattern().captures_iter(text) {
        let span = caps
            .get(1)
            .or_else(|| caps.get(2))
            .map_or("", |m| m.as_str());
        let span = collapse(span);
        if span.chars().count() < QUOTE_MIN_CHARS {
            continue;
        }
        let inside_a_blockquote = candidates[..blockquote_count]
            .iter()
            .any(|quote| quote.contains(&span));
        if !inside_a_blockquote && !candidates.contains(&span) {
            candidates.push(span);
        }
    }
    let quotes = candidates.len();
    let testimonials = if quotes < 3 {
        0
    } else {
        let has_digit = candidates
            .iter()
            .any(|c| c.chars().any(|ch| ch.is_ascii_digit()));
        let has_attribution = candidates.iter().any(|c| attribution_pattern().is_match(c));
        if has_digit && has_attribution {
            35
        } else {
            25
        }
    };

    let hits = |patterns: &[(&'static str, Regex)]| -> Vec<&'static str> {
        patterns
            .iter()
            .filter(|(_, re)| re.is_match(text))
            .map(|(name, _)| *name)
            .collect()
    };
    let social_hits = hits(social_patterns());
    let social = match social_hits.len() {
        0 => 0,
        1 => 10,
        2 => 20,
        _ => 30,
    };
    let risk_hits = hits(risk_patterns());
    let risk = match risk_hits.len() {
        0 => 0,
        1 => 8,
        2 => 15,
        _ => 25,
    };
    let authority_hits = hits(authority_patterns());
    let authority = match authority_hits.len() {
        0 => 0,
        1 => 5,
        _ => 10,
    };
    TrustScore {
        testimonials,
        social,
        risk,
        authority,
        social_hits,
        risk_hits,
        authority_hits,
        quotes,
    }
}

/// The text of every `<blockquote>` on the page, tags removed.
fn blockquotes(html: &str) -> Vec<String> {
    let lower = html.to_ascii_lowercase();
    let mut out = Vec::new();
    let mut from = 0;
    while let Some(i) = lower[from..].find("<blockquote") {
        let start = from + i;
        let Some(open_end) = lower[start..].find('>') else {
            break;
        };
        let inner_from = start + open_end + 1;
        let Some(close) = lower[inner_from..].find("</blockquote>") else {
            break;
        };
        out.push(strip_tags(&html[inner_from..inner_from + close]));
        from = inner_from + close;
    }
    out
}

/// Whether the page is one that sells: by its path or by its markup. A page the crawl reached
/// through a redirect is the page it landed on, so the landing address decides, not the address
/// that redirected (`/offer` landing on `/about.html` is an about page).
fn sells(f: &PageFacts) -> bool {
    let landed = f.page.final_url.as_deref().map_or(f.path.clone(), path_of);
    let segments: Vec<&str> = landed
        .trim_matches('/')
        .split('/')
        .filter(|s| !s.is_empty())
        .collect();
    let by_path = segments
        .first()
        .into_iter()
        .chain(segments.last().filter(|_| segments.len() > 1))
        .any(|s| SELLING_SEGMENTS.contains(s));
    let by_markup = f.types.iter().any(|t| SELLING_TYPES.contains(&t.as_str()));
    by_path || by_markup
}

/// The advice for a page, one line per dimension below its maximum. Risk reversal names what was
/// recognised and asks for what the business truly offers (the source's rule B32).
fn advice(s: &TrustScore) -> Vec<String> {
    let mut tips = Vec::new();
    if s.testimonials < 25 {
        tips.push(format!(
            "testimonials: add three or more quotes of {QUOTE_MIN_CHARS}+ characters; a number and an attribution among them earn the full 35"
        ));
    } else if s.testimonials < 35 {
        tips.push("testimonials: a number and an attribution (a name, a role) among the quotes earn the full 35".to_string());
    }
    if s.social < 30 {
        tips.push(
            "social proof: add customer or user counts, result percentages, or a \"trusted by\" statement"
                .to_string(),
        );
    }
    if s.risk < 25 {
        tips.push(format!(
            "risk reversal: write the risk reversal you truly offer (a free tier or trial, no charge for failed calls, pay-for-success, the refund rule) near the price; do not write promises you cannot keep (recognised: {})",
            if s.risk_hits.is_empty() {
                "none".to_string()
            } else {
                s.risk_hits.join(", ")
            }
        ));
    }
    if s.authority < 10 {
        tips.push(
            "authority: add any two of certifications, awards, media or review mentions, customer cases"
                .to_string(),
        );
    }
    tips
}

/// The trust-signal findings for one page, when it is a page that sells.
pub fn page(f: &PageFacts, out: &mut Vec<Finding>) {
    if !sells(f) {
        return;
    }
    let s = score(&f.text, &blockquotes(&f.page.html));
    let url = f.page.url.as_str();
    let detail = format!(
        "testimonials {} of 35 ({} qualifying quote(s)), social proof {} of 30 ({} of 4 classes), risk reversal {} of 25 ({} of 6 classes), authority {} of 10 ({} of 4 classes)",
        s.testimonials,
        s.quotes,
        s.social,
        s.social_hits.len(),
        s.risk,
        s.risk_hits.len(),
        s.authority,
        s.authority_hits.len()
    );
    match s.grade() {
        "strong" => {}
        "medium" => out.push(warn(
            "EEAT_TRUST_SIGNALS_PARTIAL",
            format!(
                "Trust signals on this page score {} of 100 (medium): {detail}",
                s.total()
            ),
            Some(url),
            false,
        )),
        _ => out.push(finding(
            "eeat",
            "EEAT_TRUST_SIGNALS_WEAK",
            SignalSeverity::Fail,
            format!(
                "Trust signals on this page score {} of 100 (weak): {detail}. {}",
                s.total(),
                advice(&s).join("; ")
            ),
            Some(url),
            true,
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn facts(url: &str, html: &str) -> PageFacts<'static> {
        let leaked: &'static crate::seo_audit::CrawledPage =
            Box::leak(Box::new(crate::seo_audit::CrawledPage {
                url: url.to_string(),
                status: 200,
                html: html.to_string(),
                analysis: crate::seo::analyze(url, url, "", html),
                ..Default::default()
            }));
        PageFacts::new(leaked)
    }

    fn codes(f: &PageFacts) -> Vec<&'static str> {
        let mut out = Vec::new();
        page(f, &mut out);
        out.iter().map(|x| x.code).collect()
    }

    /// `facts` for a page the crawl reached through a redirect: requested at `url`, landed on
    /// `final_url`, with the landing page's HTML.
    fn landed(url: &str, final_url: &str, html: &str) -> Vec<&'static str> {
        let leaked: &'static crate::seo_audit::CrawledPage =
            Box::leak(Box::new(crate::seo_audit::CrawledPage {
                url: url.to_string(),
                final_url: Some(final_url.to_string()),
                status: 200,
                html: html.to_string(),
                analysis: crate::seo::analyze(final_url, final_url, "", html),
                ..Default::default()
            }));
        codes(&PageFacts::new(leaked))
    }

    /// A page reached through a redirect is judged by where it landed, not by the address that
    /// redirected: `/offer` landing on `/about.html` is not a page that sells, and `/go`
    /// landing on `/pricing` is.
    #[test]
    fn a_redirected_page_is_judged_by_its_landing_address() {
        let plain = "<html><body><p>Nothing to sell here, just a guide.</p></body></html>";
        assert!(landed("https://ex.test/offer", "https://ex.test/about.html", plain).is_empty());
        assert_eq!(
            landed("https://ex.test/go", "https://ex.test/pricing", plain),
            vec!["EEAT_TRUST_SIGNALS_WEAK"]
        );
    }

    /// A quotation inside a blockquote is one testimonial, not two: the source's score counts the
    /// blockquote and then the same words again as a quoted span of the visible text, so two
    /// testimonials reached the three-quote minimum and earned 25 or 35 (Orca item 782 review).
    #[test]
    fn a_quotation_inside_a_blockquote_counts_once() {
        let one =
            "Reliable service and honest pricing; the team answered every question the same day.";
        let two =
            "The rollout took an afternoon and the support line knew our account; nothing broke.";
        let html = format!(
            "<blockquote>\"{one}\"</blockquote><blockquote>{two}</blockquote><p>Customers say \"{one}\" often.</p>"
        );
        let found = blockquotes(&html);
        assert_eq!(found.len(), 2);
        let s = score(&strip_tags(&html), &found);
        assert_eq!(s.quotes, 2, "{:?}", s.quotes);
        assert_eq!(s.testimonials, 0, "two testimonials do not reach three");
        // the same quotation repeated in the prose is still one testimonial
        let text = format!("\"{one}\" and again \"{one}\"");
        assert_eq!(score(&text, &[]).quotes, 1);
        // three distinct quotations still count as three
        let three = "After a year the numbers held: 40 percent fewer failed calls than before.";
        let text = format!("\"{one}\" \"{two}\" \"{three}\"");
        let s = score(&text, &[]);
        assert_eq!(s.quotes, 3);
        assert_eq!(s.testimonials, 25);
    }

    // ── The source's B32 vocabulary tests ──────────────────────────────────────────────

    #[test]
    fn english_pay_for_success_phrases_are_risk_reversal() {
        let text = "You are not charged for failed calls. Pay only for successful requests. Unused balance can be refunded on request.";
        let s = score(text, &[]);
        assert!(s.risk_hits.len() >= 2, "{:?}", s.risk_hits);
        assert!(s.risk > 0);
        assert!(s.risk_hits.contains(&"pay for success"));
        assert!(s.risk_hits.contains(&"refund rule"));
    }

    #[test]
    fn chinese_pay_for_success_phrases_are_risk_reversal() {
        let s = score("调用失败不扣费,按成功计费;余额可申请退款。", &[]);
        assert!(s.risk_hits.len() >= 2, "{:?}", s.risk_hits);
        assert!(s.risk_hits.contains(&"pay for success"));
    }

    #[test]
    fn the_advice_never_pushes_promises_the_business_may_not_keep() {
        let html = "<html><body><h1>Example API</h1><p>Plain page.</p></body></html>";
        let f = facts("https://ex.test/pricing", html);
        let findings = {
            let mut out = Vec::new();
            page(&f, &mut out);
            out
        };
        let weak = findings
            .iter()
            .find(|x| x.code == "EEAT_TRUST_SIGNALS_WEAK")
            .expect("a plain pricing page is weak");
        assert_eq!(weak.severity, SignalSeverity::Fail);
        assert!(weak.penalized);
        for bad in [
            "no credit card",
            "cancel anytime",
            "guarantee",
            "无需信用卡",
            "随时取消",
            "保证",
        ] {
            assert!(!weak.message.contains(bad), "{bad}: {}", weak.message);
        }
        assert!(weak.message.contains("truly offer"));
    }

    // ── The score itself ───────────────────────────────────────────────────────────────

    #[test]
    fn the_four_dimensions_score_as_the_source_does() {
        let quotes = [
            "<blockquote>We cut our processing time by 40% in the first month. — Dana Lee, COO, Harbor Freight</blockquote>",
            "<blockquote>Setup took an afternoon and the support team answered within the hour.</blockquote>",
            "<blockquote>Reliable, plain pricing, and the failed calls are free.</blockquote>",
        ]
        .join("");
        let html = format!(
            r#"<html><body><h1>Plans</h1>{quotes}<p>Trusted by 2,400 customers. Start for free with a 14-day free trial: no credit card required, cancel anytime.</p><p>ISO 27001 certified; winner of the 2025 API Award; featured in TechCrunch.</p></body></html>"#
        );
        let s = score(
            &super::super::scan::visible_text(&html),
            &blockquotes(&html),
        );
        assert_eq!(s.quotes, 3);
        assert_eq!(
            s.testimonials, 35,
            "a number and an attribution among the quotes"
        );
        assert_eq!(s.social, 30, "{:?}", s.social_hits);
        assert_eq!(s.risk, 25, "{:?}", s.risk_hits);
        assert_eq!(s.authority, 10, "{:?}", s.authority_hits);
        assert_eq!((s.total(), s.grade()), (100, "strong"));
    }

    #[test]
    fn partial_dimensions_score_by_the_class_count() {
        let s = score(
            "Over 3,000 users trust us and wait times improved for 25 teams.",
            &[],
        );
        assert_eq!(s.social, 20);
        assert_eq!(
            s.social_hits,
            vec!["customer or user counts", "result numbers"]
        );
        assert_eq!(s.risk, 0);
        assert_eq!(s.authority, 0);
        assert_eq!(s.testimonials, 0);
        assert_eq!((s.total(), s.grade()), (20, "weak"));
        let s = score("30-day money-back guarantee. Refunds within 30 days.", &[]);
        assert_eq!(s.risk, 15);
        let s = score("GDPR compliant.", &[]);
        assert_eq!(s.authority, 5);
    }

    #[test]
    fn two_quotes_are_not_testimonials_and_short_quotes_do_not_count() {
        let text = "“This one is long enough to count as a testimonial quote, surely yes it is!” and “Another long enough quote to count here, with plenty of characters to spare.” plus “Short.”";
        let s = score(text, &[]);
        assert_eq!(s.quotes, 2);
        assert_eq!(s.testimonials, 0);
        let three = format!("{text} “And a third quote that is also long enough to be counted as one more testimonial, fine.”");
        assert_eq!(score(&three, &[]).testimonials, 25);
    }

    // ── Which pages are judged ─────────────────────────────────────────────────────────

    #[test]
    fn only_pages_that_sell_are_judged() {
        let plain = "<html><body><p>Nothing to sell here, just a guide.</p></body></html>";
        for url in [
            "https://ex.test/",
            "https://ex.test/blog/a-guide",
            "https://ex.test/about",
            "https://ex.test/articles/3",
        ] {
            assert!(codes(&facts(url, plain)).is_empty(), "{url}");
        }
        for url in [
            "https://ex.test/pricing",
            "https://ex.test/plans",
            "https://ex.test/product/widget",
            "https://ex.test/shop/widget",
            "https://ex.test/signup",
        ] {
            assert_eq!(
                codes(&facts(url, plain)),
                vec!["EEAT_TRUST_SIGNALS_WEAK"],
                "{url}"
            );
        }
        // by markup, whatever the path
        let product = r#"<html><head><script type="application/ld+json">{"@context":"https://schema.org","@type":"Product","name":"Widget"}</script></head><body><p>Widget</p></body></html>"#;
        assert_eq!(
            codes(&facts("https://ex.test/widget", product)),
            vec!["EEAT_TRUST_SIGNALS_WEAK"]
        );
    }

    #[test]
    fn a_medium_page_is_noted_without_a_score_change() {
        let html = r#"<html><body><p>Trusted by 1,200 teams. Results improved 30% for our customers. Start for free with a 30-day money-back guarantee; refunds on request.</p></body></html>"#;
        let f = facts("https://ex.test/pricing", html);
        let findings = {
            let mut out = Vec::new();
            page(&f, &mut out);
            out
        };
        assert_eq!(findings.len(), 1);
        assert_eq!(findings[0].code, "EEAT_TRUST_SIGNALS_PARTIAL");
        assert!(!findings[0].penalized);
        assert!(findings[0].message.contains("(medium)"));
    }
}
