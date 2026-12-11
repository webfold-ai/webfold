//! Model-judged content quality (`squirrelscan:content/quality`). Off by default. It runs only
//! when the audit is given `llm_quality` (CLI `--llm-quality`) and a model provider is configured
//! (`OPENAI_API_KEY`, see `crate::llm`). Each judged page's main text, capped at 6000 characters,
//! goes to the model with a fixed rubric and nothing else: no URL, no other page data. At most 10
//! pages are judged per run. Scores are 1 to 5 on helpfulness, originality, depth and clarity.
//! The finding is unpenalised and every message says the figure is model-judged.

use crate::seo::SignalSeverity;
use crate::seo_audit::{CrawledPage, Finding, SiteInputs};
use crate::seo_rules::{finding, info, is_ok, page_index};

/// Pages judged per run.
pub const MAX_JUDGED_PAGES: usize = 10;
/// Characters of main text sent per page.
pub const MAX_TEXT_CHARS: usize = 6000;
/// A page whose mean score is under this is reported.
pub const LOW_MEAN: f64 = 3.0;

/// The fixed rubric. It names no page and carries no audit data.
const RUBRIC: &str = "You are judging the quality of one web page's main text. Score each criterion from 1 (poor) to 5 (excellent): helpfulness (does it answer what a reader needs), originality (does it offer more than common copy), depth (is the subject covered in substance), clarity (is it easy to follow). Answer with only a JSON object with the keys helpfulness, originality, depth and clarity, each an integer from 1 to 5.\n\nText:\n";

/// The model's judgement of one page.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct QualityScore {
    pub helpfulness: u8,
    pub originality: u8,
    pub depth: u8,
    pub clarity: u8,
}

impl QualityScore {
    pub fn mean(&self) -> f64 {
        (f64::from(self.helpfulness)
            + f64::from(self.originality)
            + f64::from(self.depth)
            + f64::from(self.clarity))
            / 4.0
    }
}

/// A model that judges text. Tests inject a fake; the audit uses `ChatJudge`.
pub trait QualityJudge {
    /// Whether a provider is configured. False makes the rule say the judge did not run.
    fn configured(&self) -> bool;
    /// One completion: the model's reply to `prompt`.
    fn complete(&self, prompt: &str) -> Result<String, String>;
}

/// The judge's facts for one audit. Index-aligned with the pages.
#[derive(Debug, Clone, Default)]
pub struct QualityFacts {
    /// True when the audit asked for the judge (`llm_quality`).
    pub enabled: bool,
    /// True when the judge was enabled but no provider is configured.
    pub not_configured: bool,
    /// Score per page; `None` when the page was not judged.
    pub scores: Vec<Option<QualityScore>>,
}

/// The main text sent to the model for one page: the block Markdown, capped.
pub fn main_text(page: &CrawledPage) -> String {
    let blocks = crate::html_extract::to_blocks(&page.html, &page.url);
    let joined: String = blocks
        .iter()
        .map(|b| b.md.as_str())
        .collect::<Vec<_>>()
        .join("\n");
    joined.chars().take(MAX_TEXT_CHARS).collect()
}

/// Reads the model's JSON reply. Every key must be an integer from 1 to 5.
pub fn parse_reply(reply: &str) -> Result<QualityScore, String> {
    let start = reply.find('{').ok_or("reply holds no JSON object")?;
    let end = reply.rfind('}').ok_or("reply holds no JSON object")?;
    let v: serde_json::Value =
        serde_json::from_str(&reply[start..=end]).map_err(|e| format!("reply is not JSON: {e}"))?;
    let key = |name: &str| -> Result<u8, String> {
        let n = v
            .get(name)
            .and_then(|x| x.as_u64())
            .ok_or_else(|| format!("reply lacks {name}"))?;
        if (1..=5).contains(&n) {
            Ok(n as u8)
        } else {
            Err(format!("{name} is {n}, not 1 to 5"))
        }
    };
    Ok(QualityScore {
        helpfulness: key("helpfulness")?,
        originality: key("originality")?,
        depth: key("depth")?,
        clarity: key("clarity")?,
    })
}

/// Judges up to `MAX_JUDGED_PAGES` pages with non-empty main text. `enabled` false returns the
/// empty facts, so the judge is never called.
pub fn collect(judge: &dyn QualityJudge, pages: &[CrawledPage], enabled: bool) -> QualityFacts {
    let mut facts = QualityFacts {
        enabled,
        scores: vec![None; pages.len()],
        ..Default::default()
    };
    if !enabled {
        return facts;
    }
    if !judge.configured() {
        facts.not_configured = true;
        return facts;
    }
    let mut judged = 0usize;
    for (i, page) in pages.iter().enumerate() {
        if judged >= MAX_JUDGED_PAGES {
            break;
        }
        if !is_ok(page) {
            continue;
        }
        let text = main_text(page);
        if text.trim().is_empty() {
            continue;
        }
        judged += 1;
        let prompt = format!("{RUBRIC}{text}");
        facts.scores[i] = judge
            .complete(&prompt)
            .and_then(|reply| parse_reply(&reply))
            .ok();
    }
    facts
}

/// The chat-completion judge. It runs the blocking client on a scoped thread, so it works from
/// inside or outside a tokio runtime.
pub struct ChatJudge;

impl QualityJudge for ChatJudge {
    fn configured(&self) -> bool {
        !crate::llm::ChatOptions::default().api_key.is_empty()
    }

    fn complete(&self, prompt: &str) -> Result<String, String> {
        std::thread::scope(|scope| {
            scope
                .spawn(|| crate::llm::chat_completion(prompt, &crate::llm::ChatOptions::default()))
                .join()
                .unwrap_or_else(|_| Err("the judge thread panicked".to_string()))
        })
    }
}

/// The page's finding, when its mean score is under `LOW_MEAN`.
pub(super) fn page_findings(inputs: &SiteInputs, page: &CrawledPage) -> Vec<Finding> {
    let Some(score) = page_index(inputs, page)
        .and_then(|i| inputs.probes.quality.scores.get(i))
        .copied()
        .flatten()
    else {
        return Vec::new();
    };
    if score.mean() >= LOW_MEAN {
        return Vec::new();
    }
    vec![finding(
        "content",
        "CONTENT_QUALITY_LOW",
        SignalSeverity::Warn,
        format!(
            "Model-judged: the main text averages {:.1} of 5 (helpfulness {}, originality {}, depth {}, clarity {}); low when the mean is under {LOW_MEAN:.0}",
            score.mean(),
            score.helpfulness,
            score.originality,
            score.depth,
            score.clarity
        ),
        Some(&page.url),
        false,
    )]
}

/// The site-level note when the judge was asked for but no provider is configured.
pub(super) fn site_findings(inputs: &SiteInputs) -> Vec<Finding> {
    if !(inputs.probes.quality.enabled && inputs.probes.quality.not_configured) {
        return Vec::new();
    }
    vec![info(
        "content",
        "CONTENT_QUALITY_NOT_CONFIGURED",
        "Model-judged content quality was requested, but no model provider is configured (OPENAI_API_KEY is not set), so the judge did not run",
        None,
    )]
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;

    /// A judge that returns a fixed reply and records every prompt.
    struct Fake {
        configured: bool,
        reply: String,
        prompts: RefCell<Vec<String>>,
    }

    impl QualityJudge for Fake {
        fn configured(&self) -> bool {
            self.configured
        }
        fn complete(&self, prompt: &str) -> Result<String, String> {
            self.prompts.borrow_mut().push(prompt.to_string());
            Ok(self.reply.clone())
        }
    }

    fn page(path: &str, body: &str) -> CrawledPage {
        CrawledPage {
            url: format!("https://ex.test{path}"),
            status: 200,
            html: format!("<html><body><main><p>{body}</p></main></body></html>"),
            ..Default::default()
        }
    }

    fn fake(configured: bool, reply: &str) -> Fake {
        Fake {
            configured,
            reply: reply.to_string(),
            prompts: RefCell::new(Vec::new()),
        }
    }

    #[test]
    fn low_mean_warns_unpenalised_with_model_label() {
        let pages = vec![page("/a", "Some substantive text about widgets.")];
        let judge = fake(
            true,
            r#"{"helpfulness":2,"originality":2,"depth":3,"clarity":2}"#,
        );
        let facts = collect(&judge, &pages, true);
        let i = SiteInputs {
            pages: pages.clone(),
            probes: crate::seo_rules::Probes {
                quality: facts,
                ..Default::default()
            },
            ..Default::default()
        };
        let f = page_findings(&i, &pages[0]);
        assert_eq!(f.len(), 1);
        assert_eq!(f[0].code, "CONTENT_QUALITY_LOW");
        assert!(!f[0].penalized);
        assert!(f[0].message.starts_with("Model-judged:"));
    }

    #[test]
    fn good_scores_are_silent() {
        let pages = vec![page("/a", "Text.")];
        let judge = fake(
            true,
            r#"{"helpfulness":4,"originality":3,"depth":4,"clarity":5}"#,
        );
        let facts = collect(&judge, &pages, true);
        assert_eq!(facts.scores[0].map(|s| s.mean()), Some(4.0));
    }

    #[test]
    fn prompt_carries_text_but_not_the_url() {
        let pages = vec![page("/secret-path-xyz", "Plain words here.")];
        let judge = fake(
            true,
            r#"{"helpfulness":4,"originality":4,"depth":4,"clarity":4}"#,
        );
        collect(&judge, &pages, true);
        let prompts = judge.prompts.borrow();
        assert_eq!(prompts.len(), 1);
        assert!(prompts[0].contains("Plain words here."));
        assert!(!prompts[0].contains("secret-path-xyz"));
        assert!(!prompts[0].contains("ex.test"));
    }

    #[test]
    fn at_most_ten_pages_are_judged() {
        let pages: Vec<CrawledPage> = (0..15).map(|i| page(&format!("/p{i}"), "Words.")).collect();
        let judge = fake(
            true,
            r#"{"helpfulness":4,"originality":4,"depth":4,"clarity":4}"#,
        );
        let facts = collect(&judge, &pages, true);
        assert_eq!(judge.prompts.borrow().len(), MAX_JUDGED_PAGES);
        assert_eq!(
            facts.scores.iter().filter(|s| s.is_some()).count(),
            MAX_JUDGED_PAGES
        );
    }

    #[test]
    fn disabled_never_calls_the_judge() {
        let pages = vec![page("/a", "Words.")];
        let judge = fake(true, "{}");
        let facts = collect(&judge, &pages, false);
        assert!(judge.prompts.borrow().is_empty());
        assert!(!facts.enabled && !facts.not_configured);
    }

    #[test]
    fn missing_provider_is_reported_once_at_site_level() {
        let pages = vec![page("/a", "Words.")];
        let judge = fake(false, "");
        let facts = collect(&judge, &pages, true);
        assert!(judge.prompts.borrow().is_empty());
        let i = SiteInputs {
            pages,
            probes: crate::seo_rules::Probes {
                quality: facts,
                ..Default::default()
            },
            ..Default::default()
        };
        let f = site_findings(&i);
        assert_eq!(f.len(), 1);
        assert_eq!(f[0].code, "CONTENT_QUALITY_NOT_CONFIGURED");
    }

    #[test]
    fn malformed_reply_is_not_scored() {
        assert!(parse_reply("no json").is_err());
        assert!(parse_reply(r#"{"helpfulness":9,"originality":1,"depth":1,"clarity":1}"#).is_err());
        assert!(parse_reply(r#"{"helpfulness":1}"#).is_err());
    }
}
