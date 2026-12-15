//! Text embeddings from an operator-configured, OpenAI-compatible endpoint (HuggingFace TEI, vLLM, LiteLLM, …).
//!
//! The endpoint is *operator* configuration, read from the environment or built by the caller. It is never taken from
//! a request argument, so an MCP caller cannot point webfold at an arbitrary host through it; for that reason this
//! client does not apply the fetch layer's destination policy (an inference service is usually on an internal
//! address, and refusing loopback/private targets would defeat it).
//!
//! `WEBFOLD_EMBED_BASE_URL` (e.g. `http://127.0.0.1:8082/v1`), `WEBFOLD_EMBED_MODEL` (default `default`), and an
//! optional `WEBFOLD_EMBED_API_KEY`.

/// A source of embedding vectors.
pub trait Embedder {
    /// Stable identity of the model behind this embedder; a saved index is only reused with the same id.
    fn id(&self) -> String;
    /// One vector per input text, in order. All vectors have the same length.
    fn embed(&self, texts: &[String]) -> Result<Vec<Vec<f32>>, String>;
}

/// `POST {base_url}/embeddings` with `{"model", "input": [...]}`.
#[derive(Debug, Clone)]
pub struct HttpEmbedder {
    pub base_url: String,
    pub model: String,
    pub api_key: Option<String>,
}

/// Texts per request.
pub const BATCH: usize = 32;

impl HttpEmbedder {
    /// The embedder configured in the environment, or `None` when `WEBFOLD_EMBED_BASE_URL` is unset.
    pub fn from_env() -> Option<Self> {
        let base_url = std::env::var("WEBFOLD_EMBED_BASE_URL")
            .ok()
            .filter(|s| !s.is_empty())?;
        Some(Self {
            base_url,
            model: std::env::var("WEBFOLD_EMBED_MODEL").unwrap_or_else(|_| "default".into()),
            api_key: std::env::var("WEBFOLD_EMBED_API_KEY")
                .ok()
                .filter(|s| !s.is_empty()),
        })
    }

    fn post(&self, texts: &[String]) -> Result<Vec<Vec<f32>>, String> {
        let body = serde_json::json!({ "model": self.model, "input": texts }).to_string();
        let url = format!("{}/embeddings", self.base_url.trim_end_matches('/'));
        let key = self.api_key.clone();
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .map_err(|e| format!("tokio runtime: {e}"))?;
        let (status, text) = rt.block_on(async move {
            let mut req = transport::http_client::Client::builder()
                .build()
                .post(url)
                .header(
                    "Content-Type",
                    crate::http_header::header_value("application/json"),
                );
            if let Some(k) = key {
                req = req.header(
                    "Authorization",
                    crate::http_header::header_value(&format!("Bearer {k}")),
                );
            }
            let resp = req
                .body(body.into_bytes())
                .send()
                .await
                .map_err(|e| format!("embedding request: {e}"))?;
            let status = resp.status().as_u16();
            let text = resp
                .text()
                .await
                .map_err(|e| format!("embedding body: {e}"))?;
            Ok::<_, String>((status, text))
        })?;
        if !(200..300).contains(&status) {
            let snippet: String = text.chars().take(300).collect();
            return Err(format!("embedding API HTTP {status}: {snippet}"));
        }
        parse_response(&text, texts.len())
    }
}

/// Parse an OpenAI-style embeddings response and check it answers `expected` inputs with equal-length vectors.
pub fn parse_response(text: &str, expected: usize) -> Result<Vec<Vec<f32>>, String> {
    let v: serde_json::Value =
        serde_json::from_str(text).map_err(|e| format!("embedding response parse: {e}"))?;
    let data = v
        .get("data")
        .and_then(|d| d.as_array())
        .ok_or("embedding response has no data array")?;
    let mut rows: Vec<(usize, Vec<f32>)> = Vec::with_capacity(data.len());
    for (i, item) in data.iter().enumerate() {
        let idx = item
            .get("index")
            .and_then(|x| x.as_u64())
            .map_or(i, |x| x as usize);
        let vec = item
            .get("embedding")
            .and_then(|e| e.as_array())
            .ok_or("embedding item has no embedding array")?
            .iter()
            .map(|n| {
                n.as_f64()
                    .map(|f| f as f32)
                    .ok_or("non-numeric embedding value")
            })
            .collect::<Result<Vec<f32>, _>>()?;
        rows.push((idx, vec));
    }
    rows.sort_by_key(|(i, _)| *i);
    if rows.len() != expected {
        return Err(format!(
            "asked for {expected} embeddings, got {}",
            rows.len()
        ));
    }
    let dim = rows.first().map_or(0, |(_, v)| v.len());
    if dim == 0 || rows.iter().any(|(_, v)| v.len() != dim) {
        return Err("embeddings are empty or of unequal length".into());
    }
    Ok(rows.into_iter().map(|(_, v)| v).collect())
}

impl Embedder for HttpEmbedder {
    fn id(&self) -> String {
        format!("{}@{}", self.model, self.base_url.trim_end_matches('/'))
    }

    fn embed(&self, texts: &[String]) -> Result<Vec<Vec<f32>>, String> {
        let mut out = Vec::with_capacity(texts.len());
        for batch in texts.chunks(BATCH) {
            out.extend(self.post(batch)?);
        }
        Ok(out)
    }
}

/// Cosine similarity; 0 for a zero vector or mismatched lengths.
pub fn cosine(a: &[f32], b: &[f32]) -> f32 {
    if a.len() != b.len() {
        return 0.0;
    }
    let (mut dot, mut na, mut nb) = (0f32, 0f32, 0f32);
    for (x, y) in a.iter().zip(b) {
        dot += x * y;
        na += x * x;
        nb += y * y;
    }
    if na == 0.0 || nb == 0.0 {
        0.0
    } else {
        dot / (na.sqrt() * nb.sqrt())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_an_openai_response_in_index_order() {
        let r = r#"{"data":[{"index":1,"embedding":[0,1]},{"index":0,"embedding":[1,0]}]}"#;
        assert_eq!(
            parse_response(r, 2).unwrap(),
            vec![vec![1.0, 0.0], vec![0.0, 1.0]]
        );
    }

    #[test]
    fn rejects_a_short_or_ragged_response() {
        assert!(parse_response(r#"{"data":[{"embedding":[1]}]}"#, 2).is_err());
        assert!(parse_response(r#"{"data":[{"embedding":[1]},{"embedding":[1,2]}]}"#, 2).is_err());
        assert!(parse_response(r#"{"error":"x"}"#, 1).is_err());
    }

    #[test]
    fn cosine_of_parallel_orthogonal_and_zero_vectors() {
        assert!((cosine(&[1.0, 1.0], &[2.0, 2.0]) - 1.0).abs() < 1e-6);
        assert_eq!(cosine(&[1.0, 0.0], &[0.0, 1.0]), 0.0);
        assert_eq!(cosine(&[0.0, 0.0], &[1.0, 1.0]), 0.0);
        assert_eq!(cosine(&[1.0], &[1.0, 2.0]), 0.0);
    }
}
