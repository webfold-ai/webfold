//! iotaDB's HTTP posting face. The address is operator configuration, never request input.
//! No redirects, no retry of writes, and no in-process storage fallback.
use super::{io_err, IoResult};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;
use transport::{
    http_client::{Client, RequestBuilder},
    http_types::Response,
};

pub struct PostingDoc {
    pub id: u64,
    pub text: String,
    pub payload: String,
}
#[derive(Debug, Clone, PartialEq)]
pub struct PostingHit {
    pub id: u64,
    pub score: f64,
    pub payload: String,
}
pub struct PostingClient {
    base: String,
    http: Client,
    up: AtomicBool,
}
pub fn valid_table(t: &str) -> bool {
    !t.is_empty()
        && t.len() <= 64
        && t.bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
}
impl PostingClient {
    pub fn new(addr: impl AsRef<str>) -> Self {
        let a = addr.as_ref().trim().trim_end_matches('/');
        let base = if a.starts_with("http://") || a.starts_with("https://") {
            a.to_string()
        } else {
            format!("http://{a}")
        };
        Self {
            base,
            http: Client::builder().redirect(false).build(),
            up: AtomicBool::new(true),
        }
    }
    pub fn is_up(&self) -> bool {
        self.up.load(Ordering::Relaxed)
    }
    fn note<T>(&self, r: IoResult<T>) -> IoResult<T> {
        self.up.store(r.is_ok(), Ordering::Relaxed);
        r
    }
    async fn send(&self, req: RequestBuilder) -> IoResult<Response> {
        tokio::time::timeout(Duration::from_secs(5), req.send())
            .await
            .map_err(|_| io_err("posting face timed out"))?
            .map_err(|_| io_err("posting face unreachable"))
    }
    pub async fn ping(&self) -> IoResult<()> {
        let r = match self
            .send(
                self.http
                    .get(format!("{}/ping-probe/bm25?q=x&k=1", self.base)),
            )
            .await
        {
            Ok(r) if r.status().as_u16() == 404 || r.status().is_success() => Ok(()),
            Ok(r) => Err(io_err(format!("posting face answered {}", r.status()))),
            Err(e) => Err(e),
        };
        self.note(r)
    }
    async fn post_lines(&self, table: &str, op: &str, body: String) -> IoResult<serde_json::Value> {
        if !valid_table(table) {
            return Err(io_err("invalid posting table name"));
        }
        let r = match self
            .send(
                self.http
                    .post(format!("{}/{table}/posting/{op}", self.base))
                    .header("content-type", "application/x-ndjson")
                    .body(body),
            )
            .await
        {
            Ok(r) if r.status().is_success() => match r.text().await {
                Ok(text) => serde_json::from_str(&text).map_err(|_| io_err("bad posting reply")),
                Err(_) => Err(io_err("bad posting reply")),
            },
            Ok(r) => Err(io_err(format!("posting {op} refused: {}", r.status()))),
            Err(e) => Err(e),
        };
        self.note(r)
    }
    pub async fn ingest(&self, table: &str, docs: &[PostingDoc]) -> IoResult<u64> {
        let mut body = String::new();
        for d in docs {
            body.push_str(
                &serde_json::json!({"id": d.id, "text": d.text, "payload": d.payload}).to_string(),
            );
            body.push('\n');
        }
        let v = self.post_lines(table, "ingest", body).await?;
        v["docs"]
            .as_u64()
            .ok_or_else(|| io_err("posting ingest reply has no document count"))
    }
    pub async fn delete(&self, table: &str, ids: &[u64]) -> IoResult<u64> {
        let body = ids.iter().map(|i| format!("{{\"id\":{i}}}\n")).collect();
        let v = self.post_lines(table, "delete", body).await?;
        v["docs"]
            .as_u64()
            .ok_or_else(|| io_err("posting delete reply has no document count"))
    }
    pub async fn count(&self, table: &str) -> IoResult<u64> {
        self.ingest(table, &[]).await
    }
    pub async fn bm25(
        &self,
        table: &str,
        q: &str,
        k: usize,
        all_terms: bool,
    ) -> IoResult<Vec<PostingHit>> {
        if !valid_table(table) {
            return Err(io_err("invalid posting table name"));
        }
        let query = url::form_urlencoded::Serializer::new(String::new())
            .append_pair("q", q)
            .append_pair("k", &k.clamp(1, 1000).to_string())
            .append_pair("mode", if all_terms { "and" } else { "or" })
            .finish();
        let r = match self
            .send(self.http.get(format!("{}/{table}/bm25?{query}", self.base)))
            .await
        {
            Ok(r) if r.status().as_u16() == 404 => Ok(Vec::new()),
            Ok(r) if r.status().is_success() => match r.text().await {
                Ok(text) => parse_hits(&text),
                Err(_) => Err(io_err("bad posting reply")),
            },
            Ok(r) => Err(io_err(format!("posting search refused: {}", r.status()))),
            Err(e) => Err(e),
        };
        self.note(r)
    }
}
fn parse_hits(text: &str) -> IoResult<Vec<PostingHit>> {
    text.lines()
        .filter(|l| !l.trim().is_empty())
        .map(|line| {
            let v: serde_json::Value =
                serde_json::from_str(line).map_err(|_| io_err("bad hit line"))?;
            Ok(PostingHit {
                id: v["id"].as_u64().ok_or_else(|| io_err("hit has no id"))?,
                score: v["score"]
                    .as_f64()
                    .ok_or_else(|| io_err("hit has no score"))?,
                payload: v["payload"].as_str().unwrap_or("").to_string(),
            })
        })
        .collect()
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn table_names_cannot_escape_their_path() {
        for bad in ["", "../a", "tenant_a", "A", "x?q=1"] {
            assert!(!valid_table(bad));
        }
        assert!(valid_table("crawl-t-0123"));
        assert!(!valid_table(&"a".repeat(65)));
    }
    #[test]
    fn damaged_hits_are_not_empty_success() {
        assert!(parse_hits("not-json").is_err());
        assert!(parse_hits("{\"id\":1}").is_err());
        assert_eq!(parse_hits("").unwrap().len(), 0);
    }
}
