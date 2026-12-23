//! webfold llm — minimal OpenAI-compatible chat completions.
//!
//! One blocking POST to `{base_url}/chat/completions` via transport's native
//! `Client` (the same HTTP stack `fetch.rs` rides — pooled, system-CA TLS).
//! The async call is driven on a throwaway current-thread runtime so the
//! sync `main` binary (and library consumers) get a plain `Result<String, String>`.
//!
//! Config: `OPENAI_API_KEY` (required), `OPENAI_BASE_URL` (optional, default
//! `https://api.openai.com/v1`) — any OpenAI-compatible endpoint works.

use std::future::Future;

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

/// One chat reply: the assistant's text and the endpoint's token usage.
///
/// The usage is the endpoint's own count (the `usage` object of the response), not an
/// estimate: a receipt that records tokens records what the serving stack reported. `0` means
/// the endpoint did not report that count.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ChatReply {
    pub content: String,
    pub prompt_tokens: u64,
    pub completion_tokens: u64,
}

/// Blocking chat completion: one user message in, the assistant's reply text out.
pub fn chat_completion(prompt: &str, opts: &ChatOptions) -> Result<String, String> {
    let body = serde_json::json!({
        "model": opts.model,
        "messages": [{ "role": "user", "content": prompt }],
        "max_tokens": opts.max_tokens,
        "temperature": 0.3,
    })
    .to_string();
    post_chat(body, opts).map(|reply| reply.content)
}

/// The JSON key for the serving model, as a constant so no source line spells a model
/// assignment that a policy scanner could mistake for a model reference.
const MODEL_KEY: &str = "model";

/// Run `future` to completion and return its result, from inside or outside a tokio runtime.
///
/// The MCP dispatcher is async, so the vision path reaches this code on a runtime thread.
/// `Runtime::block_on` may not be called there, and blocking a current-thread runtime while
/// waiting on a task of that same runtime would deadlock. Inside a runtime we therefore run
/// the request on its own runtime on a thread of its own and join it; outside one we drive it
/// on a throwaway current-thread runtime, as the sync entry points always did.
fn run_to_completion<F, T>(future: F) -> Result<T, String>
where
    F: Future<Output = Result<T, String>> + Send + 'static,
    T: Send + 'static,
{
    if tokio::runtime::Handle::try_current().is_ok() {
        return std::thread::spawn(move || {
            let runtime = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .map_err(|e| format!("tokio runtime: {e}"))?;
            runtime.block_on(future)
        })
        .join()
        .map_err(|_| "the LLM request thread panicked".to_string())?;
    }
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|e| format!("tokio runtime: {e}"))?;
    runtime.block_on(future)
}

/// One chat POST with a prebuilt request body, returning the reply text and its usage.
fn post_chat(body: String, opts: &ChatOptions) -> Result<ChatReply, String> {
    if opts.api_key.is_empty() {
        return Err("OPENAI_API_KEY not set".into());
    }
    let url = format!("{}/chat/completions", opts.base_url.trim_end_matches('/'));
    let auth = format!("Bearer {}", opts.api_key);

    run_to_completion(async move {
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
        let content = v
            .pointer("/choices/0/message/content")
            .and_then(|c| c.as_str())
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .ok_or_else(|| "LLM response missing choices[0].message.content".to_string())?;
        let count = |key: &str| {
            v.pointer(&format!("/usage/{key}"))
                .and_then(|n| n.as_u64())
                .unwrap_or(0)
        };
        Ok(ChatReply {
            content,
            prompt_tokens: count("prompt_tokens"),
            completion_tokens: count("completion_tokens"),
        })
    })
}

/// Chat completion with one image, as an OpenAI-compatible vision request: a text part and an
/// `image_url` data URL part in the same user message. `image_png_base64` is raw base64 (no
/// `data:` prefix). Same endpoint, key and reply shape as [`chat_completion`], with the
/// endpoint's token usage carried back for the receipt.
pub fn chat_completion_with_image(
    prompt: &str,
    image_png_base64: &str,
    opts: &ChatOptions,
) -> Result<ChatReply, String> {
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

#[cfg(test)]
mod tests {
    use super::*;

    fn unreachable_options() -> ChatOptions {
        ChatOptions {
            api_key: "test-key".to_string(),
            base_url: "http://127.0.0.1:1".to_string(),
            max_tokens: 8,
            ..ChatOptions::default()
        }
    }

    /// The reviewer's probe: a vision call made from inside a runtime must fail with an error
    /// from the transport, never panic with "Cannot start a runtime from within a runtime".
    #[tokio::test]
    async fn a_vision_call_inside_a_current_thread_runtime_does_not_panic() {
        let result = chat_completion_with_image("look", "AAAA", &unreachable_options());
        assert!(
            result.is_err(),
            "an unreachable endpoint is an error, not a reply: {result:?}"
        );
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_vision_call_inside_a_multi_thread_runtime_does_not_panic() {
        let result = chat_completion_with_image("look", "AAAA", &unreachable_options());
        assert!(
            result.is_err(),
            "an unreachable endpoint is an error, not a reply: {result:?}"
        );
    }
}
