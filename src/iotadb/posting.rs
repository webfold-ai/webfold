//! iotaDB's HTTP posting face. The address is operator configuration, never request input.
//! No redirects, no retry of writes, and no in-process storage fallback.
use super::{io_err, key_from_env, IoResult};
use crate::http_header::header_value;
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
    /// Sent as `Authorization: Bearer <key>` on every request. Never printed.
    key: Option<String>,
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
            key: None,
        }
    }
    /// Send `Authorization: Bearer <key>` on every request.
    #[must_use]
    pub fn with_key(mut self, key: impl Into<String>) -> Self {
        self.key = Some(key.into());
        self
    }
    /// Use the key in the file named by `IOTADB_KEY_FILE`, if that variable is set.
    pub fn with_key_from_env(self) -> IoResult<Self> {
        Ok(match key_from_env()? {
            Some(k) => self.with_key(k),
            None => self,
        })
    }
    fn authed(&self, req: RequestBuilder) -> RequestBuilder {
        match &self.key {
            Some(k) => req.header("authorization", header_value(&format!("Bearer {k}"))),
            None => req,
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
        tokio::time::timeout(Duration::from_secs(5), self.authed(req).send())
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
            Ok(r) => Err(refused("ping", r.status().as_u16())),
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
                    .header("content-type", header_value("application/x-ndjson"))
                    .body(body),
            )
            .await
        {
            Ok(r) if r.status().is_success() => match r.text().await {
                Ok(text) => serde_json::from_str(&text).map_err(|_| io_err("bad posting reply")),
                Err(_) => Err(io_err("bad posting reply")),
            },
            Ok(r) => Err(refused(op, r.status().as_u16())),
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
    /// Drop the whole table (`DELETE /<t>/posting`, journaled as one `DROP` record). Dropping a table that never
    /// existed is not an error. The name is checked before any request, like every other call here.
    pub async fn drop_table(&self, table: &str) -> IoResult<()> {
        if !valid_table(table) {
            return Err(io_err("invalid posting table name"));
        }
        let r = match self
            .send(self.http.delete(format!("{}/{table}/posting", self.base)))
            .await
        {
            Ok(r) if r.status().is_success() || r.status().as_u16() == 404 => Ok(()),
            Ok(r) => Err(refused("drop", r.status().as_u16())),
            Err(e) => Err(e),
        };
        self.note(r)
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
            Ok(r) => Err(refused("search", r.status().as_u16())),
            Err(e) => Err(e),
        };
        self.note(r)
    }
}
/// The error for a non-success answer. 401 and 403 are the authentication outcomes and say what to do about them.
fn refused(what: &str, status: u16) -> std::io::Error {
    match status {
        401 => io_err(format!(
            "posting {what}: the store requires a key and none (or an unknown one) was sent (401): set IOTADB_KEY_FILE to a file holding an iotaDB key with scope iotadb:access"
        )),
        403 => io_err(format!(
            "posting {what}: the key lacks the scope iotadb:access (403): check the file named by IOTADB_KEY_FILE"
        )),
        other => io_err(format!("posting {what} refused: {other}")),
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

    #[tokio::test]
    async fn drop_checks_the_name_before_any_request_and_reports_an_unreachable_face() {
        let c = PostingClient::new("127.0.0.1:1");
        for bad in ["", "../a", "tenant_a", "A", "x?q=1"] {
            let e = c.drop_table(bad).await.unwrap_err();
            assert!(
                e.to_string().contains("invalid posting table name"),
                "{bad:?}: {e}"
            );
        }
        assert!(
            c.is_up(),
            "a refused name never touched the network, so the face is not marked down"
        );
        let e = c.drop_table("crawl-t-0001").await.unwrap_err();
        assert!(e.to_string().contains("unreachable"), "{e}");
        assert!(!c.is_up());
    }

    fn doc(id: u64, text: &str) -> PostingDoc {
        PostingDoc {
            id,
            text: text.into(),
            payload: format!("p{id}"),
        }
    }

    /// Against a REAL iotaDB server (`IOTADB_SERVER_BIN`, run with `--ignored`): a dropped table is gone, a table that
    /// was not dropped is untouched (the negative control), dropping an unknown or already-dropped table is not an
    /// error, and the drop is journaled: it stays dropped after `kill -9` and a restart.
    #[tokio::test]
    #[ignore]
    async fn drop_table_removes_only_that_table_and_survives_kill_9() {
        use crate::iotadb::test_server::{live_dir, Server};
        let dir = live_dir("posting-drop");
        let s = Server::start(Some(&dir)).await;
        let c = PostingClient::new(&s.http_addr);
        c.ingest(
            "crawl-t-a",
            &[doc(1, "tasmanian devil"), doc(2, "tasmanian tiger")],
        )
        .await
        .unwrap();
        c.ingest("crawl-t-b", &[doc(1, "tasmanian wombat")])
            .await
            .unwrap();
        assert_eq!(
            (
                c.count("crawl-t-a").await.unwrap(),
                c.count("crawl-t-b").await.unwrap()
            ),
            (2, 1)
        );
        assert_eq!(
            c.bm25("crawl-t-a", "tasmanian", 10, false)
                .await
                .unwrap()
                .len(),
            2
        );

        c.drop_table("crawl-t-a").await.unwrap();
        assert_eq!(
            c.count("crawl-t-a").await.unwrap(),
            0,
            "the dropped table holds nothing"
        );
        assert!(c
            .bm25("crawl-t-a", "tasmanian", 10, false)
            .await
            .unwrap()
            .is_empty());
        // Negative control: the table that was NOT dropped is intact, so the zero above is the drop and not a broken read.
        assert_eq!(c.count("crawl-t-b").await.unwrap(), 1);
        assert_eq!(
            c.bm25("crawl-t-b", "wombat", 10, false)
                .await
                .unwrap()
                .len(),
            1
        );

        c.drop_table("crawl-t-a")
            .await
            .expect("a second drop of the same table is not an error");
        c.drop_table("crawl-t-never-existed")
            .await
            .expect("an unknown table is not an error");

        let ports = s.ports;
        s.crash();
        let s2 = Server::start_on(Some(&dir), Some(ports)).await;
        let c2 = PostingClient::new(&s2.http_addr);
        assert_eq!(
            c2.count("crawl-t-a").await.unwrap(),
            0,
            "the drop was journaled: it stays dropped after kill -9"
        );
        assert_eq!(
            c2.count("crawl-t-b").await.unwrap(),
            1,
            "and the other table survived the restart"
        );
        s2.crash();
        let _ = std::fs::remove_dir_all(&dir);
    }
}
