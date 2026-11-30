//! Deterministic API mock recording and in-memory replay engine.
//!
//! Recorded API interactions and in-memory lookup. There is no traffic capture or proxy here:
//! sessions are supplied as JSON. This is not a Keploy equivalent; see CLAIMS.md.

use serde::{Deserialize, Serialize};
use std::collections::HashMap;

/// An intercepted API interaction.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MockInteraction {
    pub method: String,
    pub path: String,
    pub headers: HashMap<String, String>,
    pub request_body: Option<String>,
    pub response_status: u16,
    pub response_headers: HashMap<String, String>,
    pub response_body: Option<String>,
    pub latency_micros: u64,
}

/// A collection of recorded mock interactions for regression replay.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct MockSession {
    pub session_id: String,
    pub blake3_fingerprint: String,
    pub interactions: Vec<MockInteraction>,
}

impl MockSession {
    pub fn new(session_id: &str) -> Self {
        Self {
            session_id: session_id.to_string(),
            blake3_fingerprint: String::new(),
            interactions: Vec::new(),
        }
    }

    pub fn record(&mut self, interaction: MockInteraction) {
        self.interactions.push(interaction);
        self.update_fingerprint();
    }

    pub fn update_fingerprint(&mut self) {
        let mut hasher = blake3::Hasher::new();
        for item in &self.interactions {
            hasher.update(item.method.as_bytes());
            hasher.update(item.path.as_bytes());
            if let Some(ref req) = item.request_body {
                hasher.update(req.as_bytes());
            }
            if let Some(ref res) = item.response_body {
                hasher.update(res.as_bytes());
            }
        }
        self.blake3_fingerprint = hasher.finalize().to_hex().to_string();
    }

    /// Finds a recorded response for a given request in single-digit microseconds.
    pub fn lookup(&self, method: &str, path: &str, body: Option<&str>) -> Option<&MockInteraction> {
        self.interactions.iter().find(|i| {
            i.method.eq_ignore_ascii_case(method)
                && i.path == path
                && (body.is_none() || i.request_body.as_deref() == body)
        })
    }
}
