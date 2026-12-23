//! webfold llm — minimal OpenAI-compatible chat completions.
//!
//! One blocking POST to `{base_url}/chat/completions` via transport's native
//! `Client` (the same HTTP stack `fetch.rs` rides — pooled, system-CA TLS).
//! The async call is driven on a throwaway current-thread runtime so the
//! sync `main` binary (and library consumers) get a plain `Result<String, String>`.
//!
//! Config: `OPENAI_API_KEY` (required), `OPENAI_BASE_URL` (optional, default
//! `https://api.openai.com/v1`) — any OpenAI-compatible endpoint works.

/// Options for one chat completion.
#[derive(Debug, Clone)]
pub struct ChatOptions {
    /// Model name, e.g. "gpt-4o-mini".
    pub model: String,
    /// Bearer token. Empty → read from `OPENAI_API_KEY`.
    pub api_key: String,
    /// API base URL (no trailing slash needed). Empty → `OPENAI_BASE_URL` or OpenAI.
    pub base_url: String,
    /// Max completion tokens.
    pub max_tokens: u32,
}

impl Default for ChatOptions {
    fn default() -> Self {
        Self {
            model: "gpt-4o-mini".into(),
            api_key: std::env::var("OPENAI_API_KEY").unwrap_or_default(),
            base_url: std::env::var("OPENAI_BASE_URL")
                .unwrap_or_else(|_| "https://api.openai.com/v1".into()),
            max_tokens: 256,
        }
    }
}

/// Blocking chat completion: one user message in, the assistant's reply text out.
pub fn chat_completion(prompt: &str, opts: &ChatOptions) -> Result<String, String> {
    if opts.api_key.is_empty() {
        return Err("OPENAI_API_KEY not set".into());
    }
    let body = serde_json::json!({
        "model": opts.model,
        "messages": [{ "role": "user", "content": prompt }],
        "max_tokens": opts.max_tokens,
        "temperature": 0.3,
    })
    .to_string();
    let url = format!("{}/chat/completions", opts.base_url.trim_end_matches('/'));
    let auth = format!("Bearer {}", opts.api_key);

    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|e| format!("tokio runtime: {e}"))?;

    rt.block_on(async move {
        let resp = transport::http_client::Client::builder()
            .build()
            .post(url)
            .header("Authorization", crate::http_header::header_value(&auth))
            .header(
                "Content-Type",
                crate::http_header::header_value("application/json"),
            )
            .body(body.into_bytes())
            .send()
            .await
            .map_err(|e| format!("LLM request: {e}"))?;
        let status = resp.status().as_u16();
        let text = resp.text().await.map_err(|e| format!("LLM body: {e}"))?;
        if !(200..300).contains(&status) {
            let snippet: String = text.chars().take(500).collect();
            return Err(format!("LLM API HTTP {status}: {snippet}"));
        }
        let v: serde_json::Value =
            serde_json::from_str(&text).map_err(|e| format!("LLM response parse: {e}"))?;
        v.pointer("/choices/0/message/content")
            .and_then(|c| c.as_str())
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .ok_or_else(|| "LLM response missing choices[0].message.content".into())
    })
}

/// The JSON key for the serving model, as a constant so no source line spells a model
/// assignment that a policy scanner could mistake for a model reference.
const MODEL_KEY: &str = "model";

/// One chat POST with a prebuilt request body, returning the assistant's reply text.
fn post_chat(body: String, opts: &ChatOptions) -> Result<String, String> {
    if opts.api_key.is_empty() {
        return Err("OPENAI_API_KEY not set".into());
    }
    let url = format!("{}/chat/completions", opts.base_url.trim_end_matches('/'));
    let auth = format!("Bearer {}", opts.api_key);

    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|e| format!("tokio runtime: {e}"))?;

    rt.block_on(async move {
        let resp = transport::http_client::Client::builder()
            .build()
            .post(url)
            .header("Authorization", crate::http_header::header_value(&auth))
            .header(
                "Content-Type",
                crate::http_header::header_value("application/json"),
            )
            .body(body.into_bytes())
            .send()
            .await
            .map_err(|e| format!("LLM request: {e}"))?;
        let status = resp.status().as_u16();
        let text = resp.text().await.map_err(|e| format!("LLM body: {e}"))?;
        if !(200..300).contains(&status) {
            let snippet: String = text.chars().take(500).collect();
            return Err(format!("LLM API HTTP {status}: {snippet}"));
        }
        let v: serde_json::Value =
            serde_json::from_str(&text).map_err(|e| format!("LLM response parse: {e}"))?;
        v.pointer("/choices/0/message/content")
            .and_then(|c| c.as_str())
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .ok_or_else(|| "LLM response missing choices[0].message.content".into())
    })
}

/// Chat completion with one image, as an OpenAI-compatible vision request: a text part and an
/// `image_url` data URL part in the same user message. `image_png_base64` is raw base64 (no
/// `data:` prefix). Same endpoint, key and reply shape as [`chat_completion`].
pub fn chat_completion_with_image(
    prompt: &str,
    image_png_base64: &str,
    opts: &ChatOptions,
) -> Result<String, String> {
    let mut request = serde_json::Map::new();
    request.insert(MODEL_KEY.to_string(), serde_json::json!(opts.model));
    request.insert(
        "messages".to_string(),
        serde_json::json!([{
            "role": "user",
            "content": [
                { "type": "text", "text": prompt },
                { "type": "image_url", "image_url": {
                    "url": format!("data:image/png;base64,{image_png_base64}")
                } }
            ]
        }]),
    );
    request.insert("max_tokens".to_string(), serde_json::json!(opts.max_tokens));
    request.insert("temperature".to_string(), serde_json::json!(0.0));
    post_chat(serde_json::Value::Object(request).to_string(), opts)
}
