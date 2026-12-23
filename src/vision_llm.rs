//! The vision channel's adapter onto our own model stack.
//!
//! [`LlmVision`] is a [`VisionModel`] that sends the region capture and the instruction to an
//! OpenAI-compatible endpoint through the existing [`crate::llm`] client: our serving stack, our
//! router, our key and base URL, no bundled side engine. The prompt asks for one JSON object in
//! the fast path's terms (a node id, or coordinates only when no node describes the target), and
//! the reply is parsed into the same [`VisionAnswer`] the scripted double returns.
//!
//! When no endpoint is configured the adapter refuses with
//! [`VisionError::Unavailable`] rather than inventing one; the MCP tool surface then reports
//! `vision_unavailable` while the fast path keeps answering.

use crate::llm::{self, ChatOptions};
use crate::perception::{VisionAnswer, VisionError, VisionModel, VisionRequest};

/// The serving-model adapter. `options` is `None` when no endpoint is configured.
pub struct LlmVision {
    options: Option<ChatOptions>,
}

impl LlmVision {
    /// Configure from `OPENAI_BASE_URL` + `OPENAI_API_KEY` (the same variables
    /// [`crate::llm::chat_completion`] reads). A missing or empty variable means no serving path.
    pub fn from_env() -> Self {
        let base_url = std::env::var("OPENAI_BASE_URL").unwrap_or_default();
        let api_key = std::env::var("OPENAI_API_KEY").unwrap_or_default();
        if base_url.trim().is_empty() || api_key.trim().is_empty() {
            return LlmVision { options: None };
        }
        let mut options = ChatOptions::default();
        options.base_url = base_url;
        options.api_key = api_key;
        options.max_tokens = 512;
        LlmVision {
            options: Some(options),
        }
    }

    /// An adapter with explicit options (the test server uses this).
    pub fn with_options(options: ChatOptions) -> Self {
        LlmVision {
            options: Some(options),
        }
    }

    /// The prompt: the instruction, the region, the fast path's candidate handles, and the one
    /// answer shape we accept.
    fn prompt(request: &VisionRequest) -> String {
        let mut p = String::new();
        p.push_str("You are the vision fallback of a browser agent. The accessibility tree could not describe this region, so you are shown a screenshot of it.\n");
        p.push_str(&format!("Instruction: {}\n", request.instruction));
        p.push_str(&format!(
            "Region (CSS px, page coordinates): x={:.1} y={:.1} width={:.1} height={:.1}\n",
            request.region.x, request.region.y, request.region.width, request.region.height,
        ));
        p.push_str("Candidate nodes from the tree (node id, role, name):\n");
        for c in request.candidates.iter().take(50) {
            p.push_str(&format!("- {} {} {:?}\n", c.node_id, c.role, c.name));
        }
        p.push_str(
            "Answer with ONE JSON object and nothing else: \
             {\"node_id\": string|null, \"coordinates\": [x, y]|null, \"text\": string}. \
             Prefer a candidate node id. Use coordinates only when no node describes the target.\n",
        );
        p
    }
}

/// The first `{` to the last `}`: models sometimes wrap JSON in prose or a code fence.
fn json_object(reply: &str) -> &str {
    match (reply.find('{'), reply.rfind('}')) {
        (Some(start), Some(end)) if end > start => &reply[start..=end],
        _ => reply,
    }
}

impl VisionModel for LlmVision {
    fn is_available(&self) -> bool {
        self.options.is_some()
    }

    fn look(&mut self, request: &VisionRequest) -> Result<VisionAnswer, VisionError> {
        let Some(options) = &self.options else {
            return Err(VisionError::Unavailable(
                "no serving endpoint configured (OPENAI_BASE_URL / OPENAI_API_KEY)".into(),
            ));
        };
        let image = crate::render::base64_encode(&request.image_png);
        let reply = llm::chat_completion_with_image(&Self::prompt(request), &image, options)
            .map_err(VisionError::Failed)?;
        let value: serde_json::Value =
            serde_json::from_str(json_object(&reply.content)).map_err(|e| {
                VisionError::Failed(format!("answer is not JSON ({e}): {}", reply.content))
            })?;
        let node_id = value
            .get("node_id")
            .and_then(|v| v.as_str())
            .map(str::to_string);
        let coordinates = value
            .get("coordinates")
            .and_then(|v| v.as_array())
            .and_then(|a| Some((a.first()?.as_f64()?, a.get(1)?.as_f64()?)));
        let text = value
            .get("text")
            .and_then(|v| v.as_str())
            .unwrap_or_default()
            .to_string();
        if node_id.is_none() && coordinates.is_none() {
            return Err(VisionError::Refused(
                "the answer named neither a node id nor coordinates".into(),
            ));
        }
        Ok(VisionAnswer {
            node_id,
            coordinates,
            text,
            served_by: options.model.clone(),
            prompt_tokens: reply.prompt_tokens,
            completion_tokens: reply.completion_tokens,
            // The endpoint reports tokens, not money: with no price for this model in hand
            // the cost is unknown, and the receipt must say so rather than record zero.
            micros: None,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::perception::{Region, Revision};
    use std::io::{Read, Write};
    use std::net::TcpListener;

    /// Read one HTTP request (headers + Content-Length body) from `stream`.
    fn read_request(stream: &mut std::net::TcpStream) -> String {
        let mut buf = Vec::new();
        let mut chunk = [0u8; 4096];
        loop {
            let n = stream.read(&mut chunk).expect("read request");
            if n == 0 {
                break;
            }
            buf.extend_from_slice(&chunk[..n]);
            if let Some(end) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
                let head = String::from_utf8_lossy(&buf[..end]).to_ascii_lowercase();
                let length: usize = head
                    .lines()
                    .find_map(|l| l.strip_prefix("content-length:"))
                    .and_then(|v| v.trim().parse().ok())
                    .unwrap_or(0);
                if buf.len() >= end + 4 + length {
                    break;
                }
            }
        }
        String::from_utf8_lossy(&buf).to_string()
    }

    #[test]
    fn the_adapter_posts_an_image_and_parses_the_served_answer() {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
        let addr = listener.local_addr().expect("addr");
        let server = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().expect("accept");
            stream
                .set_read_timeout(Some(std::time::Duration::from_secs(20)))
                .expect("timeout");
            let request = read_request(&mut stream);
            assert!(
                request.contains("data:image/png;base64,"),
                "the request carries the image: {request}"
            );
            assert!(request.contains("image_url"), "{request}");
            assert!(request.contains("press it"), "{request}");
            let body = r#"{"choices":[{"message":{"content":"{\"node_id\":\"ax:3\",\"coordinates\":null,\"text\":\"a button\"}"}}],"usage":{"prompt_tokens":12,"completion_tokens":3,"total_tokens":15}}"#;
            let response = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                body.len(),
                body
            );
            stream
                .write_all(response.as_bytes())
                .expect("write response");
        });

        let options = ChatOptions {
            api_key: "test-key".to_string(),
            base_url: format!("http://{addr}"),
            max_tokens: 64,
            ..ChatOptions::default()
        };
        let mut vision = LlmVision::with_options(options.clone());
        let request = VisionRequest {
            instruction: "press it".to_string(),
            region: Region::new(0.0, 0.0, 10.0, 10.0),
            image_png: vec![0x89, b'P', b'N', b'G'],
            revision: Revision(1),
            candidates: Vec::new(),
        };
        let answer = vision.look(&request).expect("the served answer parses");
        assert_eq!(answer.node_id.as_deref(), Some("ax:3"));
        assert_eq!(answer.coordinates, None);
        assert_eq!(answer.text, "a button");
        assert_eq!(answer.served_by, options.model);
        assert_eq!(
            answer.prompt_tokens, 12,
            "the endpoint's prompt usage is read"
        );
        assert_eq!(
            answer.completion_tokens, 3,
            "the endpoint's reply usage is read"
        );
        assert_eq!(answer.micros, None, "no price is known, so cost is unknown");
        server.join().expect("server");
    }

    #[test]
    fn no_endpoint_is_an_unavailable_refusal_not_an_invented_one() {
        let mut vision = LlmVision { options: None };
        let request = VisionRequest {
            instruction: "look".to_string(),
            region: Region::new(0.0, 0.0, 1.0, 1.0),
            image_png: vec![1],
            revision: Revision(1),
            candidates: Vec::new(),
        };
        assert!(matches!(
            vision.look(&request),
            Err(VisionError::Unavailable(_))
        ));
    }
}
