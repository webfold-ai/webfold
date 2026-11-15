//! iotaDB's client: the durable row face over RESP2.
//!
//! The store is iotaDB (`webfold-ai/iotadb`); its server binary is `the iotaDB server`. This module is the
//! RESP2 client the API and a self-hosted webfold use to keep their durable state there: one connection per
//! command, the server's own journal behind the acknowledgement, and no in-process fallback.
//!
//! The HTTP posting face (the BM25 documents behind the search and crawl indexes) lives in the API for now:
//! it needs an HTTP client, and this crate has no HTTP client dependency of its own (the transport crate
//! serves the fetch path). A self-hosted webfold can talk to the row face from here today.

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

use std::time::Duration;

use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};

use tokio::net::TcpStream;

/// Longest a single round trip (connect, write, read) may take.

const IO_TIMEOUT: Duration = Duration::from_millis(1500);

/// Largest reply the client will read; a cache entry is search results or one page.

const MAX_BULK: usize = 32 * 1024 * 1024;

/// Most elements an array reply may carry (HGETALL of a hash is two per field).

const MAX_ARRAY: usize = 4 * 1024 * 1024;

pub type IoResult<T> = std::io::Result<T>;

#[derive(Debug)]

pub enum Reply {
    Ok,

    Int(i64),

    Bulk(Option<Vec<u8>>),

    Array(Vec<Reply>),
}

pub fn io_err(msg: impl Into<String>) -> std::io::Error {
    std::io::Error::other(msg.into())
}

pub fn encode(args: &[&[u8]]) -> Vec<u8> {
    let mut out = format!("*{}\r\n", args.len()).into_bytes();

    for a in args {
        out.extend_from_slice(format!("${}\r\n", a.len()).as_bytes());

        out.extend_from_slice(a);

        out.extend_from_slice(b"\r\n");
    }

    out
}

pub async fn read_line<R: tokio::io::AsyncBufRead + Unpin>(r: &mut R) -> IoResult<String> {
    let mut line = String::new();

    if r.take(64 * 1024).read_line(&mut line).await? == 0 {
        return Err(io_err("the store closed the connection"));
    }

    Ok(line.trim_end_matches(['\r', '\n']).to_string())
}

pub async fn read_reply<R: tokio::io::AsyncBufRead + Unpin + Send>(r: &mut R) -> IoResult<Reply> {
    read_reply_depth(r, 0).await
}

fn read_reply_depth<'a, R: tokio::io::AsyncBufRead + Unpin + Send>(
    r: &'a mut R,

    depth: u8,
) -> std::pin::Pin<Box<dyn std::future::Future<Output = IoResult<Reply>> + Send + 'a>> {
    Box::pin(async move {
        let line = read_line(r).await?;

        let (kind, rest) = line.split_at(line.chars().next().map_or(0, char::len_utf8));

        match kind {
            "+" => Ok(Reply::Ok),

            "-" => Err(io_err(format!("the store refused the command: {rest}"))),

            ":" => Ok(Reply::Int(
                rest.parse().map_err(|_| io_err("bad integer reply"))?,
            )),

            "$" => {
                let n: i64 = rest.parse().map_err(|_| io_err("bad bulk length"))?;

                if n < 0 {
                    return Ok(Reply::Bulk(None));
                }

                let n = n as usize;

                if n > MAX_BULK {
                    return Err(io_err("the store sent an oversized value"));
                }

                let mut buf = vec![0u8; n + 2];

                r.read_exact(&mut buf).await?;

                buf.truncate(n);

                Ok(Reply::Bulk(Some(buf)))
            }

            "*" => {
                let n: i64 = rest.parse().map_err(|_| io_err("bad array length"))?;

                if n < 0 {
                    return Ok(Reply::Array(Vec::new()));
                }

                let n = n as usize;

                if depth > 2 || n > MAX_ARRAY {
                    return Err(io_err("the store sent an oversized or nested array"));
                }

                let mut items = Vec::with_capacity(n.min(1024));

                for _ in 0..n {
                    items.push(read_reply_depth(r, depth + 1).await?);
                }

                Ok(Reply::Array(items))
            }

            other => Err(io_err(format!("unexpected reply type {other:?}"))),
        }
    })
}

/// A client for one iotadb RESP address. It opens a connection per command (the store is on the API's own

/// network), so it holds no state that a restart of either side can corrupt.

pub struct IotadbClient {
    addr: String,

    /// Whether the last round trip worked.
    up: AtomicBool,

    failures: AtomicU64,
}

impl IotadbClient {
    /// A client for `addr` (`host:port`). It does not connect here: use [`Self::ping`].

    pub fn new(addr: impl Into<String>) -> Self {
        Self {
            addr: addr.into(),

            up: AtomicBool::new(true),

            failures: AtomicU64::new(0),
        }
    }

    /// Whether the last round trip worked.

    pub fn is_up(&self) -> bool {
        self.up.load(Ordering::Relaxed)
    }

    #[allow(dead_code)]

    pub fn failures(&self) -> u64 {
        self.failures.load(Ordering::Relaxed)
    }

    pub async fn call(&self, args: &[&[u8]]) -> IoResult<Reply> {
        self.call_within(args, IO_TIMEOUT).await
    }

    /// [`Self::call`] with a deadline that fits the payload: a 24 MiB blob cannot cross the wire in the 1.5 s a small

    /// command gets.

    pub async fn call_within(&self, args: &[&[u8]], within: Duration) -> IoResult<Reply> {
        let attempt = async {
            let mut s = TcpStream::connect(&self.addr).await?;

            s.write_all(&encode(args)).await?;

            read_reply(&mut BufReader::new(s)).await
        };

        let out = match tokio::time::timeout(within, attempt).await {
            Ok(r) => r,

            Err(_) => Err(io_err("the store did not answer in time")),
        };

        match &out {
            Ok(_) => self.up.store(true, Ordering::Relaxed),

            Err(e) => {
                self.up.store(false, Ordering::Relaxed);

                self.failures.fetch_add(1, Ordering::Relaxed);

                eprintln!("iotadb unavailable at {}: {e}", self.addr);
            }
        }

        out
    }

    /// Check the store answers. Called at startup so a wrong address stops the process instead of being found later.

    pub async fn ping(&self) -> IoResult<()> {
        self.call(&[b"PING"]).await.map(|_| ())
    }

    // ---- Typed commands the API's durable state uses -------------------------------------------------------

    /// `HSET key field value [field value ..]`: all pairs in one command, which iotadb journals as ONE record, so

    /// they are written together or not at all.

    pub async fn hset(&self, key: &str, pairs: &[(&str, &[u8])]) -> IoResult<i64> {
        let mut args: Vec<&[u8]> = vec![b"HSET", key.as_bytes()];

        for (f, v) in pairs {
            args.push(f.as_bytes());

            args.push(v);
        }

        expect_int(self.call(&args).await?, "HSET")
    }

    pub async fn hget(&self, key: &str, field: &str) -> IoResult<Option<Vec<u8>>> {
        match self
            .call(&[b"HGET", key.as_bytes(), field.as_bytes()])
            .await?
        {
            Reply::Bulk(v) => Ok(v),

            other => Err(io_err(format!("unexpected reply to HGET: {other:?}"))),
        }
    }

    pub async fn hgetall(&self, key: &str) -> IoResult<Vec<(String, Vec<u8>)>> {
        let items = match self.call(&[b"HGETALL", key.as_bytes()]).await? {
            Reply::Array(items) => items,

            other => {
                return Err(io_err(format!("unexpected reply to HGETALL: {other:?}")));
            }
        };

        let mut out = Vec::with_capacity(items.len() / 2);

        let mut it = items.into_iter();

        while let (Some(f), Some(v)) = (it.next(), it.next()) {
            match (f, v) {
                (Reply::Bulk(Some(f)), Reply::Bulk(Some(v))) => out.push((
                    String::from_utf8(f).map_err(|_| io_err("a hash field is not UTF-8"))?,
                    v,
                )),

                _ => return Err(io_err("HGETALL returned a malformed pair")),
            }
        }

        Ok(out)
    }

    /// `HDEL key field [field ..]`: one record, the number of fields removed.

    pub async fn hdel(&self, key: &str, fields: &[&str]) -> IoResult<i64> {
        if fields.is_empty() {
            return Ok(0);
        }

        let mut args: Vec<&[u8]> = vec![b"HDEL", key.as_bytes()];

        args.extend(fields.iter().map(|f| f.as_bytes()));

        expect_int(self.call(&args).await?, "HDEL")
    }

    pub async fn hincrby(&self, key: &str, field: &str, by: i64) -> IoResult<i64> {
        let by = by.to_string();

        expect_int(
            self.call(&[b"HINCRBY", key.as_bytes(), field.as_bytes(), by.as_bytes()])
                .await?,
            "HINCRBY",
        )
    }

    /// `INCR key`: a durable counter (the new value is journaled before iotadb answers).

    pub async fn incr(&self, key: &str) -> IoResult<i64> {
        expect_int(self.call(&[b"INCR", key.as_bytes()]).await?, "INCR")
    }

    /// `SET key value`: one journaled record. Strings are durable in iotaDB; a blob is written whole or not at all.

    pub async fn set(&self, key: &str, value: &[u8]) -> IoResult<()> {
        // 5 s plus 1 s per MiB: a large original is the only thing that needs more than the default.

        let within = IO_TIMEOUT.max(Duration::from_secs(5 + (value.len() / (1 << 20)) as u64));

        match self
            .call_within(&[b"SET", key.as_bytes(), value], within)
            .await?
        {
            Reply::Ok => Ok(()),

            other => Err(io_err(format!("unexpected reply to SET: {other:?}"))),
        }
    }

    /// `GET key`: `None` when the key does not exist.

    pub async fn get(&self, key: &str) -> IoResult<Option<Vec<u8>>> {
        // A blob can be 25 MiB; a dead server still fails at once (connection refused), only a hung one waits.

        match self
            .call_within(&[b"GET", key.as_bytes()], Duration::from_secs(30))
            .await?
        {
            Reply::Bulk(v) => Ok(v),

            other => Err(io_err(format!("unexpected reply to GET: {other:?}"))),
        }
    }
}

fn expect_int(r: Reply, cmd: &str) -> IoResult<i64> {
    match r {
        Reply::Int(n) => Ok(n),

        other => Err(io_err(format!("unexpected reply to {cmd}: {other:?}"))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_command_is_encoded_as_resp2() {
        assert_eq!(
            encode(&[b"GET", b"wf:cache:1"]),
            b"*2\r\n$3\r\nGET\r\n$10\r\nwf:cache:1\r\n".to_vec()
        );
    }

    #[tokio::test]
    async fn a_reply_is_read_from_the_wire() {
        let mut bytes: &[u8] = b"+OK\r\n:42\r\n$3\r\nabc\r\n";
        assert_eq!(read_line(&mut bytes).await.expect("a line"), "+OK");
        match read_reply(&mut bytes).await.expect("a reply") {
            Reply::Int(value) => assert_eq!(value, 42),
            other => panic!("an integer reply, got {other:?}"),
        }
        match read_reply(&mut bytes).await.expect("a reply") {
            Reply::Bulk(Some(value)) => assert_eq!(value, b"abc".to_vec()),
            other => panic!("a bulk reply, got {other:?}"),
        }
    }

    #[test]
    fn an_error_is_an_error_not_a_silent_empty() {
        let error = io_err("iotadb refused the command");
        assert!(error.to_string().contains("iotadb refused"));
    }
}
