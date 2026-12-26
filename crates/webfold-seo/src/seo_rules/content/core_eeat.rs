//! The mechanized subset of the CORE-EEAT rubric on a text page: twenty machine-judgeable checks
//! in eight groups, scored as the source suite's `core_eeat.py` scores them (a behavioral port of
//! the method and its test expectations; see ATTRIBUTION.md). The items a machine cannot judge
//! (query-variant coverage, for one) are left out rather than marked failed.
//!
//! - **C clarity**: C1 the first 150 words carry a number or a conclusion marker; C3 a term is
//!   defined at first use (a quoted definition, "`X` means", "所谓"); C4 half or more of the
//!   paragraphs hold 3 to 5 sentences (not applicable under two paragraphs).
//! - **O organisation**: O1 exactly one H1; O2 a comparison table; O3 one or two list blocks per
//!   500 words.
//! - **R citability**: R1 five or more numbers with units; R2 a citation marker per thousand
//!   words.
//! - **E exclusivity**: E1 first-hand data words ("we surveyed", "our test"); E2 an original
//!   figure.
//! - **Exp experience**: first person with an action verb; a timestamp; before-and-after words.
//! - **Ept expertise**: a byline line; an author bio.
//! - **A authority**: an award, a feature or a media mention.
//! - **T trust**: privacy or terms wording; every link https (not applicable without links);
//!   contact information.
//!
//! GEO is the mean of the C, O, R and E pass rates, SEO the mean of Exp, Ept, A and T, and the
//! total their mean. Bands: A 80+, B 60-79, C 40-59, D below 40. Three vetoes guard the score
//! (`auditor-runbook.md` §2, as the source cites it): V1 an undisclosed conflict of interest
//! (sponsored, affiliate), V2 a title that promises what the first paragraph does not deliver,
//! V3 the same figure quoted twice with different values. One veto caps the score at 60
//! (`CONTENT_EEAT_CAPPED`); two or more block it, and no score is shown (`CONTENT_EEAT_BLOCKED`).
//! The score itself is an observation (`CONTENT_CORE_EEAT_SCORE`), reported and never scored.

use std::sync::OnceLock;

use regex::Regex;

use super::{push, Ctx};
use crate::seo::SignalSeverity;
use crate::seo_audit::Finding;

/// Pages with fewer visible words than this are not text pages (a contact card, a login form).
const MIN_WORDS: usize = 250;
/// A single veto caps the total at this value.
const VETO_CAP: f64 = 60.0;

/// One machine-judgeable item: `pass`, `fail`, or `None` when not applicable.
type Item = (&'static str, &'static str, Option<bool>);

fn re(cell: &'static OnceLock<Regex>, pattern: &str) -> &'static Regex {
    cell.get_or_init(|| Regex::new(&format!("(?i){pattern}")).expect("core-eeat pattern"))
}

fn unit_number() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    re(&RE, r"\d+(?:\.\d+)?\s?(?:%|万|亿|元|\$|€|£|ms|s|倍)")
}

fn conclusion() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    re(
        &RE,
        r"因此|总之|结论|答案是|简而言之|一句话|i recommend|we recommend|bottom line|in short|the answer",
    )
}

fn definition() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    re(
        &RE,
        r#"[「『"'“«]([^」』"'”»\n]{2,20})[」』"'”»]\s*(?:是指|指的是|means|is defined as)|([\w\x{4e00}-\x{9fff}]{2,12})(?:是指|指的是)|(?:所谓|defined as|definition of)"#,
    )
}

fn first_person() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    re(&RE, r"我们|笔者|亲身|我个人|\b(?:I|we)\b")
}

fn action_verb() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    re(
        &RE,
        r"测试|试用|实测|部署|搭建|安装|跑了|采集|used|tested|tried|deployed|built|installed|measured",
    )
}

fn timestamp() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    re(
        &RE,
        r"\d{4}[-/年.]\s?\d{1,2}|上周|上个月|上季度|last week|last month",
    )
}

fn before_after() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    re(
        &RE,
        r"之前|之后|以前|原先|相比|提升|下降|翻倍|before|after|improved from|went from",
    )
}

fn first_party() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    re(
        &RE,
        r"我们的实测|实测|亲自测试|我们的调查|我们调研|问卷|受访|样本量|our survey|we surveyed|our own data|our research|first-party|第一手",
    )
}

fn byline() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    re(
        &RE,
        r"(?m)^\s*(?:作者|撰文|文|By|Written by|Author)s?\s*[::]?\s*(?:\w|[\x{4e00}-\x{9fff}])",
    )
}

fn bio() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    re(&RE, r"作者简介|个人简介|about the author|\bbio\b")
}

fn authority() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    re(
        &RE,
        r"award|获奖|殊荣|featured in|as seen in|mentioned in|被.{0,8}报道|forbes|techcrunch|纽约时报|华尔街日报|36氪|wikipedia|维基百科",
    )
}

fn privacy_terms() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    re(
        &RE,
        r"隐私|privacy|服务条款|terms of (?:service|use)|用户协议|免责声明",
    )
}

fn contact() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    re(
        &RE,
        r"contact|联系我们|联系方式|邮箱|电子邮箱|mailto|[\w.+-]+@[\w-]+\.[\w.]+",
    )
}

fn conflict_of_interest() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    re(
        &RE,
        r"赞助|sponsored|广告合作|affiliate|联盟营销|联盟计划|paid partnership|promoted by|本内容由.{0,12}(?:赞助|赞助商)",
    )
}

fn promise() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    re(
        &RE,
        r"最好|最佳|终极|全攻略|完全指南|彻底|top\s*\d+|best|\d+\s*(?:个|种|条|steps?|ways?|方法|技巧|秘诀)",
    )
}

fn citation_mark() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    re(
        &RE,
        r"\[\d+\]|【\d+】|https?://|(?:来源|出处|source|参考)\s*[::]",
    )
}

/// The facts a page gives the rubric.
struct Facts<'a> {
    text: String,
    words: usize,
    paragraphs: Vec<String>,
    h1: usize,
    any_header: bool,
    tables: usize,
    list_blocks: usize,
    images: usize,
    links: Vec<&'a str>,
    title: String,
}

/// The rubric's verdict on a page.
#[derive(Debug, Clone, PartialEq)]
pub struct CoreEeat {
    pub items: Vec<Item>,
    pub vetoes: Vec<String>,
    pub words: usize,
    /// Mean pass rate of C, O, R and E; `None` when no item of those groups applied.
    pub geo: Option<f64>,
    pub seo: Option<f64>,
    /// The total before any veto.
    pub raw_total: Option<f64>,
    /// The total after the veto rule; `None` when blocked or when nothing applied.
    pub total: Option<f64>,
    pub capped: bool,
    pub blocked: bool,
    /// `A`, `B`, `C` or `D`; `None` when blocked.
    pub band: Option<&'static str>,
}

impl CoreEeat {
    pub fn band_of(total: f64) -> &'static str {
        match total {
            80.0..=100.0 => "A",
            60.0..=79.999 => "B",
            40.0..=59.999 => "C",
            _ => "D",
        }
    }
}

/// Count sentences: a terminal punctuation mark followed (after any closing quotes) by a space
/// or the end. A text with no terminal mark is one sentence.
fn sentences(text: &str) -> usize {
    let chars: Vec<char> = text.chars().collect();
    let mut n = 0usize;
    let mut i = 0;
    while i < chars.len() {
        if matches!(chars[i], '.' | '!' | '?' | '。' | '！' | '？') {
            let mut j = i + 1;
            while j < chars.len() && matches!(chars[j], '"' | '\'' | '’' | '”' | ')' | ']') {
                j += 1;
            }
            if j == chars.len() || chars[j].is_whitespace() {
                n += 1;
            }
            i = j;
        } else {
            i += 1;
        }
    }
    n.max(1)
}

/// The first `n` words of a text.
fn first_words(text: &str, n: usize) -> String {
    text.split_whitespace()
        .take(n)
        .collect::<Vec<_>>()
        .join(" ")
}

/// The words of a text as lowercase tokens (Latin words, or each CJK character).
fn word_set(text: &str) -> std::collections::BTreeSet<String> {
    let mut out = std::collections::BTreeSet::new();
    let mut latin = String::new();
    for c in text.to_lowercase().chars() {
        if c.is_ascii_alphanumeric() {
            latin.push(c);
        } else {
            if !latin.is_empty() {
                out.insert(std::mem::take(&mut latin));
            }
            if ('\u{4e00}'..='\u{9fff}').contains(&c) {
                out.insert(c.to_string());
            }
        }
    }
    if !latin.is_empty() {
        out.insert(latin);
    }
    out
}

/// Judge a page against the rubric.
fn analyze(f: &Facts) -> CoreEeat {
    let text = &f.text;
    let mut items: Vec<Item> = Vec::new();
    let first_para = f
        .paragraphs
        .first()
        .map_or_else(|| first_words(text, 150), Clone::clone);
    let first_zone = first_words(&first_para, 150);

    // C clarity
    let has_digit = first_zone.chars().any(|c| c.is_ascii_digit());
    let c1 = has_digit || conclusion().is_match(&first_zone);
    items.push((
        "C1",
        "the first 150 words give a direct answer (a number or a conclusion marker)",
        Some(c1),
    ));
    items.push((
        "C3",
        "a term is defined at first use",
        Some(definition().is_match(text)),
    ));
    if f.paragraphs.len() < 2 {
        items.push(("C4", "paragraphs of 3 to 5 sentences", None));
    } else {
        let in_range = f
            .paragraphs
            .iter()
            .filter(|p| {
                let n = sentences(p);
                (3..=5).contains(&n)
            })
            .count();
        items.push((
            "C4",
            "half or more of the paragraphs hold 3 to 5 sentences",
            Some(in_range * 2 >= f.paragraphs.len()),
        ));
    }
    // O organisation
    if f.h1 == 0 && !f.any_header {
        items.push(("O1", "exactly one H1", None));
    } else {
        items.push(("O1", "exactly one H1", Some(f.h1 == 1)));
    }
    items.push(("O2", "a comparison table", Some(f.tables >= 1)));
    if f.words == 0 {
        items.push(("O3", "one or two list blocks per 500 words", None));
    } else {
        let per500 = f.list_blocks as f64 * 500.0 / f.words as f64;
        items.push((
            "O3",
            "one or two list blocks per 500 words",
            Some((1.0..=2.0).contains(&per500)),
        ));
    }
    // R citability
    items.push((
        "R1",
        "five or more numbers with units",
        Some(unit_number().find_iter(text).count() >= 5),
    ));
    let cites = citation_mark().find_iter(text).count() as f64;
    let per_1k = cites * 1000.0 / f.words.max(1) as f64;
    items.push((
        "R2",
        "a citation marker per thousand words",
        Some(per_1k >= 1.0),
    ));
    // E exclusivity
    items.push((
        "E1",
        "first-hand data (a survey, a test of our own)",
        Some(first_party().is_match(text)),
    ));
    items.push(("E2", "an original figure", Some(f.images >= 1)));
    // Exp experience
    items.push((
        "Exp1",
        "first person with an action verb",
        Some(first_person().is_match(text) && action_verb().is_match(text)),
    ));
    items.push(("Exp2", "a timestamp", Some(timestamp().is_match(text))));
    items.push((
        "Exp3",
        "before-and-after wording",
        Some(before_after().is_match(text)),
    ));
    // Ept expertise
    items.push(("Ept1", "a byline line", Some(byline().is_match(text))));
    items.push(("Ept2", "an author bio", Some(bio().is_match(text))));
    // A authority
    items.push((
        "A1",
        "an award, a feature or a media mention",
        Some(authority().is_match(text)),
    ));
    // T trust
    items.push((
        "T1",
        "privacy or terms wording",
        Some(privacy_terms().is_match(text)),
    ));
    if f.links.is_empty() {
        items.push(("T2", "every link is https", None));
    } else {
        items.push((
            "T2",
            "every link is https",
            Some(!f.links.iter().any(|l| l.starts_with("http://"))),
        ));
    }
    items.push(("T3", "contact information", Some(contact().is_match(text))));

    // Vetoes
    let mut vetoes = Vec::new();
    if let Some(m) = conflict_of_interest().find(text) {
        vetoes.push(format!("V1 conflict of interest: {}", m.as_str()));
    }
    if !f.title.is_empty() && promise().is_match(&f.title) {
        let title_words = word_set(&f.title);
        let para_words = word_set(&first_para);
        let overlap = title_words
            .iter()
            .filter(|w| para_words.contains(*w))
            .count() as f64
            / title_words.len().max(1) as f64;
        if overlap < 0.2 {
            vetoes.push(format!(
                "V2 the title promises what the first paragraph does not deliver (overlap {:.0}% < 20%)",
                overlap * 100.0
            ));
        }
    }
    let mut seen: std::collections::BTreeMap<(String, String), std::collections::BTreeSet<String>> =
        Default::default();
    for m in unit_number().find_iter(text) {
        let raw = m.as_str();
        let value: String = raw
            .chars()
            .take_while(|c| c.is_ascii_digit() || *c == '.')
            .collect();
        let unit: String = raw[value.len()..].trim_start().to_string();
        let start = m.start();
        let end = m.end();
        let before: String = text[..start]
            .chars()
            .rev()
            .take(15)
            .collect::<Vec<_>>()
            .into_iter()
            .rev()
            .collect();
        let after: String = text[end..].chars().take(15).collect();
        seen.entry((unit, format!("{before}#{after}")))
            .or_default()
            .insert(value);
    }
    for ((unit, _), values) in &seen {
        if values.len() > 1 {
            let mut v: Vec<&str> = values.iter().map(String::as_str).collect();
            v.sort();
            vetoes.push(format!(
                "V3 the same figure is quoted twice with different values: {} {unit}",
                v.join(" vs ")
            ));
            break;
        }
    }

    // Score
    let rate = |group: &[&str]| -> Option<f64> {
        let mut passed = 0usize;
        let mut judged = 0usize;
        for (code, _, verdict) in &items {
            if group.contains(
                &code
                    .strip_suffix(|c: char| c.is_ascii_digit())
                    .unwrap_or(code),
            ) {
                if let Some(v) = verdict {
                    judged += 1;
                    passed += usize::from(*v);
                }
            }
        }
        (judged > 0).then(|| 100.0 * passed as f64 / judged as f64)
    };
    let geo = mean(&[rate(&["C"]), rate(&["O"]), rate(&["R"]), rate(&["E"])]);
    let seo = mean(&[rate(&["Exp"]), rate(&["Ept"]), rate(&["A"]), rate(&["T"])]);
    let raw_total = mean(&[geo, seo]);
    let (total, capped, blocked, band) = match vetoes.len() {
        0 => (raw_total, false, false, raw_total.map(CoreEeat::band_of)),
        1 if raw_total.is_some_and(|t| t > VETO_CAP) => (
            Some(VETO_CAP),
            true,
            false,
            Some(CoreEeat::band_of(VETO_CAP)),
        ),
        1 => (raw_total, false, false, raw_total.map(CoreEeat::band_of)),
        _ => (None, false, true, None),
    };
    CoreEeat {
        items,
        vetoes,
        words: f.words,
        geo,
        seo,
        raw_total,
        total,
        capped,
        blocked,
        band,
    }
}

fn mean(values: &[Option<f64>]) -> Option<f64> {
    let judged: Vec<f64> = values.iter().flatten().copied().collect();
    (!judged.is_empty()).then(|| judged.iter().sum::<f64>() / judged.len() as f64)
}

/// Judge a text page: at least `MIN_WORDS` visible words.
pub(super) fn run(ctx: &Ctx, out: &mut Vec<Finding>) {
    let doc = &ctx.doc;
    // One line per visible block, so a byline that sits in its own element starts a line.
    let text = doc.visible_blocks().join("\n");
    let words = super::text::word_count(&text);
    if words < MIN_WORDS {
        return;
    }
    let paragraphs: Vec<String> = doc
        .opens("p")
        .into_iter()
        .map(|(idx, _)| doc.text_inside(idx))
        .filter(|p| !p.trim().is_empty())
        .collect();
    let links: Vec<&str> = doc
        .opens("a")
        .into_iter()
        .filter_map(|(_, t)| t.attr("href"))
        .collect();
    let title = doc
        .titles()
        .first()
        .map(|(_, text)| text.trim().to_string())
        .unwrap_or_default();
    let facts = Facts {
        text,
        words,
        paragraphs,
        h1: doc.count_opens("h1"),
        any_header: (1..=6).any(|n| doc.count_opens(&format!("h{n}")) > 0),
        tables: doc.count_opens("table"),
        list_blocks: doc.count_opens("ul") + doc.count_opens("ol"),
        images: doc.count_opens("img"),
        links,
        title,
    };
    let result = analyze(&facts);
    let url = ctx.page.url.as_str();
    let passed = result
        .items
        .iter()
        .filter(|(_, _, v)| *v == Some(true))
        .count();
    let judged = result.items.iter().filter(|(_, _, v)| v.is_some()).count();
    let failed: Vec<&str> = result
        .items
        .iter()
        .filter(|(_, _, v)| *v == Some(false))
        .map(|(code, _, _)| *code)
        .collect();
    let dimensions = format!("GEO {}, SEO {}", opt(result.geo), opt(result.seo));
    if result.blocked {
        push(
            out,
            SignalSeverity::Warn,
            "content",
            "CONTENT_EEAT_BLOCKED",
            format!(
                "CORE-EEAT subset: {} vetoes, so no score is shown and a person reviews the page (the raw score was {}): {}. {dimensions}; {passed} of {judged} checks passed (failed: {})",
                result.vetoes.len(),
                opt(result.raw_total),
                result.vetoes.join("; "),
                failed.join(", ")
            ),
            Some(url),
            false,
        );
        return;
    }
    if result.capped {
        push(
            out,
            SignalSeverity::Warn,
            "content",
            "CONTENT_EEAT_CAPPED",
            format!(
                "CORE-EEAT subset: {} of 100 (band {}), capped at 60 by a veto (the raw score was {}): {}. {dimensions}; {passed} of {judged} checks passed (failed: {})",
                opt(result.total),
                result.band.unwrap_or("-"),
                opt(result.raw_total),
                result.vetoes.join("; "),
                failed.join(", ")
            ),
            Some(url),
            false,
        );
        return;
    }
    push(
        out,
        SignalSeverity::Pass,
        "content",
        "CONTENT_CORE_EEAT_SCORE",
        format!(
            "CORE-EEAT subset: {} of 100 (band {}). {dimensions}; {passed} of {judged} checks passed (failed: {})",
            opt(result.total),
            result.band.unwrap_or("-"),
            failed.join(", ")
        ),
        Some(url),
        false,
    );
}

fn opt(v: Option<f64>) -> String {
    v.map_or("n/a".to_string(), |x| format!("{}", x.round()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn facts(text: &str, title: &str) -> Facts<'static> {
        Facts {
            text: text.to_string(),
            words: text.split_whitespace().count(),
            paragraphs: text.split("\n\n").map(str::to_string).collect(),
            h1: 1,
            any_header: true,
            tables: 1,
            list_blocks: 2,
            images: 1,
            links: Vec::new(),
            title: title.to_string(),
        }
    }

    /// A document that passes every item, as the source's GOOD_DOC does.
    fn good_text() -> String {
        let mut paras = Vec::new();
        for _ in 0..6 {
            paras.push(
                "In our survey of 120 gardens the yield rose 25%. We tested raised beds and measured 40 ms lower latency. Beds held 3.2 kg per square metre, which is 1.5 倍 the row crop. [1] Source: our own data."
                    .to_string(),
            );
        }
        paras.push(
            "A \"raised bed\" means a bed of soil raised above ground level. 所谓 mulch is defined as a covering."
                .to_string(),
        );
        paras.push("In 2024/05 after last month we compared beds: before 2 kg, after 4 kg, yields improved from 2 kg.".to_string());
        paras.push("By Ana".to_string());
        paras.push("About the author: a short bio.".to_string());
        paras.push("Award winner, featured in Forbes.".to_string());
        paras.push("Privacy policy. Contact us at ana@example.com.".to_string());
        paras.join("\n\n")
    }

    // ── The source's veto tests (test_s3_core_eeat_cap.py) ─────────────────────────────

    #[test]
    fn a_single_veto_caps_the_total_at_60() {
        let good = analyze(&facts(&good_text(), "Raised beds for small yards"));
        assert!(good.vetoes.is_empty(), "{:?}", good.vetoes);
        assert!(good.raw_total.unwrap() > 60.0, "{:?}", good.raw_total);
        assert_eq!(good.total, good.raw_total);
        assert!(!good.capped);
        let sponsored = analyze(&facts(
            &format!("{}\n\n本内容由 Acme 赞助。", good_text()),
            "Raised beds for small yards",
        ));
        assert_eq!(sponsored.vetoes.len(), 1);
        assert!(sponsored.vetoes[0].starts_with("V1"));
        assert_eq!(sponsored.total, Some(60.0));
        assert!(sponsored.capped);
        assert!(!sponsored.blocked);
        assert_eq!(sponsored.band, Some("B"));
        // the cap is a ceiling, not a floor: a weak document stays below it
        let weak = analyze(&facts("Sponsored post. Buy now.", "Buy"));
        assert_eq!(weak.total, weak.raw_total);
        assert!(weak.total.unwrap() <= 60.0);
    }

    #[test]
    fn two_vetoes_block_the_score() {
        // V1 (affiliate), V3 (the same figure quoted with two values) and a promising title
        // the first paragraph does not deliver (V2)
        // the two prices share their 15-character context on both sides
        let text = "Affiliate link inside. Cost shown here: 40 元 each. Cost shown here: 45 元 each. Cost shown here.";
        let bad = analyze(&facts(text, "The 10 best ultimate guides"));
        assert!(bad.vetoes.len() >= 2, "{:?}", bad.vetoes);
        assert!(bad.blocked);
        assert_eq!(bad.total, None);
        assert_eq!(bad.band, None);
        assert!(!bad.capped);
        assert!(bad.raw_total.is_some());
    }

    // ── The items themselves ───────────────────────────────────────────────────────────

    #[test]
    fn items_judge_what_they_name() {
        let f = facts(
            "Therefore the answer is 42%. A \"mulch\" means a cover. We tested it and measured 3 kg, 5 ms, 2 s, 7 元 and 9 倍. [1] Source: our own data. We surveyed 90 gardeners in 2024/05 after last month; before, yields were lower, after they improved from 2 kg.\n\nBy Ana\n\nAbout the author: bio. Award winner, featured in Forbes. Privacy policy. Contact us at ana@example.com.",
            "A plain title",
        );
        let r = analyze(&f);
        let verdict = |code: &str| r.items.iter().find(|(c, _, _)| *c == code).unwrap().2;
        for code in [
            "C1", "C3", "R1", "R2", "E1", "E2", "Exp1", "Exp2", "Exp3", "Ept1", "Ept2", "A1", "T1",
            "T3",
        ] {
            assert_eq!(verdict(code), Some(true), "{code}");
        }
        // three paragraphs: C4 is judged; no links: T2 is not applicable
        assert!(verdict("C4").is_some());
        assert_eq!(verdict("T2"), None);
        assert!(r.vetoes.is_empty(), "{:?}", r.vetoes);
        assert!(r.total.unwrap() >= 80.0, "{:?}", r);
    }

    #[test]
    fn a_thin_page_fails_most_items_and_the_links_are_judged() {
        let mut f = facts("Short text. Nothing else here.", "Title");
        f.tables = 0;
        f.list_blocks = 0;
        f.images = 0;
        f.links = vec!["http://insecure.test/", "https://ok.test/"];
        let r = analyze(&f);
        let verdict = |code: &str| r.items.iter().find(|(c, _, _)| *c == code).unwrap().2;
        assert_eq!(verdict("C1"), Some(false));
        assert_eq!(verdict("R1"), Some(false));
        assert_eq!(verdict("T2"), Some(false));
        assert_eq!(verdict("O1"), Some(true));
        // C 0 of 2, O 1 of 3, R 0 of 2, E 0 of 2: GEO 8.3; SEO 0; the total is their mean
        assert!((r.total.unwrap() - 4.17).abs() < 0.01, "{:?}", r.items);
        assert_eq!(r.band, Some("D"));
    }

    #[test]
    fn helpers() {
        assert_eq!(sentences("One. Two! Three? Four."), 4);
        assert_eq!(sentences("One two three"), 1);
        assert_eq!(sentences("He said \"wait.\" Then left."), 2);
        assert_eq!(
            word_set("Raised Beds, raised beds! 苗"),
            ["beds", "raised", "苗"]
                .into_iter()
                .map(str::to_string)
                .collect()
        );
        assert_eq!(CoreEeat::band_of(80.0), "A");
        assert_eq!(CoreEeat::band_of(79.9), "B");
        assert_eq!(CoreEeat::band_of(60.0), "B");
        assert_eq!(CoreEeat::band_of(40.0), "C");
        assert_eq!(CoreEeat::band_of(39.9), "D");
    }
}
