//! **extract.rs — LLM → structured JSON extraction**.
//!
//! Takes markdown content and a JSON Schema (supplied by the caller) and returns
//! typed JSON that conforms to the schema. Built on webfold's own `llm.rs`
//! (OpenAI-compatible), so any provider that speaks the chat completions API works.
//!
//! Used for: product data extraction, contact cards, article metadata, any
//! structured data pipeline that needs typed output from arbitrary web pages.

use crate::llm::{chat_completion, ChatOptions};

/// Options for [`extract_json`].
#[derive(Debug, Clone)]
pub struct ExtractOptions {
    /// Model name (default `gpt-4o-mini`).
    pub model: String,
    /// JSON Schema describing the desired output shape (Rust JSON Schema string).
    pub schema: String,
    /// Base URL for link resolution during extraction.
    pub base_url: String,
    /// Cap on markdown chars fed to the LLM.
    pub max_content_chars: usize,
    /// Max completion tokens for the extraction.
    pub max_tokens: u32,
}

impl Default for ExtractOptions {
    fn default() -> Self {
        Self {
            model: "gpt-4o-mini".into(),
            schema: "{}".into(),
            base_url: String::new(),
            max_content_chars: 24_000,
            max_tokens: 1024,
        }
    }
}

/// Extract structured JSON from `markdown` conforming to `schema`.
///
// Returns the raw JSON string on success, or an error if extraction failed.
pub fn extract_json(markdown: &str, opts: &ExtractOptions) -> Result<String, String> {
    let content = markdown
        .chars()
        .take(opts.max_content_chars)
        .collect::<String>();

    let schema_hint = if !opts.schema.is_empty() && opts.schema != "{}" {
        format!(
            "\n\nReturn valid JSON that conforms to this schema:\n{}",
            opts.schema
        )
    } else {
        String::new()
    };

    let prompt = format!(
        "You are a data extraction assistant. Given the following web page content, \
         extract structured information and return ONLY valid JSON — no markdown, no explanation, \
         no text outside the JSON object.{}\n\nPage content:\n{}",
        schema_hint, content
    );

    let llm_opts = ChatOptions {
        model: opts.model.clone(),
        max_tokens: opts.max_tokens,
        ..Default::default()
    };

    chat_completion(&prompt, &llm_opts)
}

/// Options for [`summarize_page`].
#[derive(Debug, Clone)]
pub struct SummarizeOpts {
    /// Model name (default `gpt-4o-mini`).
    pub model: String,
    /// Cap on markdown chars fed to the LLM.
    pub max_content_chars: usize,
    /// Max completion tokens.
    pub max_tokens: u32,
}

impl Default for SummarizeOpts {
    fn default() -> Self {
        Self {
            model: "gpt-4o-mini".into(),
            max_content_chars: 16_000,
            max_tokens: 256,
        }
    }
}

/// Summarize `markdown` in 2–3 sentences via the LLM.
pub fn summarize_page(markdown: &str, opts: &SummarizeOpts) -> Result<String, String> {
    let content = markdown
        .chars()
        .take(opts.max_content_chars)
        .collect::<String>();
    let prompt = format!(
        "Summarize the following web page content in 2-3 sentences:\n{}",
        content
    );
    let llm_opts = ChatOptions {
        model: opts.model.clone(),
        max_tokens: opts.max_tokens,
        ..Default::default()
    };
    chat_completion(&prompt, &llm_opts)
}
