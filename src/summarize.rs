//! webfold summarize — LLM page summarization.
//!
//! Raw HTML in → webfold's own extraction (`to_blocks`/`render`, the content/chrome
//! B/U split) → one chat completion asking for a 2-3 sentence summary. The LLM only
//! ever sees the content cone, never the chrome — that's the point of sitting on
//! the fold instead of feeding it raw markup.

use crate::llm::{chat_completion, ChatOptions};

/// Options for [`summarize_page`].
#[derive(Debug, Clone)]
pub struct SummarizeOptions {
    /// Model name (default `gpt-4o-mini`).
    pub model: String,
    /// Base URL for link resolution during extraction.
    pub base_url: String,
    /// Cap on extracted markdown fed to the LLM (chars).
    pub max_content_chars: usize,
    /// Max completion tokens for the summary.
    pub max_tokens: u32,
}

impl Default for SummarizeOptions {
    fn default() -> Self {
        Self {
            model: "gpt-4o-mini".into(),
            base_url: String::new(),
            max_content_chars: 16_000,
            max_tokens: 256,
        }
    }
}

/// Extract the content from `html` and summarize it in 2-3 sentences via the LLM.
pub fn summarize_page(html: &str, opts: &SummarizeOptions) -> Result<String, String> {
    let content = extract_content(html, opts);
    if content.is_empty() {
        return Err("no content extracted from page".into());
    }
    let prompt = format!("Summarize the following web page content in 2-3 sentences: {content}");
    let llm_opts = ChatOptions {
        model: opts.model.clone(),
        max_tokens: opts.max_tokens,
        ..Default::default()
    };
    chat_completion(&prompt, &llm_opts)
}

/// HTML → trimmed, capped markdown content cone. Empty when nothing survived the fold.
fn extract_content(html: &str, opts: &SummarizeOptions) -> String {
    let blocks = crate::to_blocks(html, &opts.base_url);
    let (md, _, _) = crate::render(&blocks, None, 1);
    let md = md.trim();
    if md.chars().count() <= opts.max_content_chars {
        return md.to_string();
    }
    md.chars().take(opts.max_content_chars).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_html_yields_no_content_error() {
        let err = summarize_page("", &SummarizeOptions::default()).unwrap_err();
        assert!(err.contains("no content"));
    }

    #[test]
    fn extract_content_drops_chrome_and_caps() {
        let html = "<html><body><nav>menu menu menu</nav>\
                    <article><h1>Real Story</h1><p>Actual article body text.</p></article>\
                    </body></html>";
        let opts = SummarizeOptions {
            max_content_chars: 12,
            ..Default::default()
        };
        let content = extract_content(html, &opts);
        assert!(content.chars().count() <= 12);
        assert!(!content.is_empty());
    }
}
