//! The one RESP2 client the API uses to talk to iotaDB's application server (`iotadb-server`, webfold-ai/iotadb).
//!
//! It was part of `iotadb_cache.rs`; it is shared now so the result cache and the bookmark/collection store, the
//! usage totals and the gateway registry all speak to the same durable row face through one piece of wire code.
//! iotadb journals each write before it answers (`iotadb::resp_durable`, strings, lists, sorted sets and
//! hashes), so an acknowledged command survives a restart of the server.
//!
//! There is no in-process fallback here or in any caller: when the store cannot be reached, a call returns an
//! error and `degraded()` says so.

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::{Duration, Instant};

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

/// The environment variable naming the file that holds the iotaDB key (scope `iotadb:access`). iotaDB servers authenticate
/// every face; both clients here send that key on every connection (RESP `AUTH`, HTTP `Authorization: Bearer`).
pub const ENV_KEY_FILE: &str = "IOTADB_KEY_FILE";

/// Read an iotaDB key from `path`: the file's trimmed content, which must not be empty. The key is never echoed.
pub fn read_key_file(path: &str) -> IoResult<String> {
    let raw = std::fs::read_to_string(path)
        .map_err(|e| io_err(format!("{ENV_KEY_FILE}: cannot read {path}: {}", e.kind())))?;
    let key = raw.trim();
    if key.is_empty() {
        return Err(io_err(format!("{ENV_KEY_FILE}: {path} is empty")));
    }
    Ok(key.to_string())
}

/// The key named by `IOTADB_KEY_FILE`: `Ok(None)` when unset or empty, `Err` when it names a file that cannot be read or
/// is empty (a misconfiguration must stop startup, not run unauthenticated).
pub fn key_from_env() -> IoResult<Option<String>> {
    match std::env::var(ENV_KEY_FILE) {
        Ok(p) if !p.trim().is_empty() => read_key_file(p.trim()).map(Some),
        _ => Ok(None),
    }
}

/// What a `-NOAUTH` reply means to an operator.
const NOAUTH_HELP: &str = "the store requires authentication but no key is configured: set IOTADB_KEY_FILE to a file holding an iotaDB key with scope iotadb:access";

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
            "-" if rest.starts_with("NOAUTH") => Err(io_err(NOAUTH_HELP)),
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

/// How long a command may take while the store has been answering. iotadb compacts its journal inside the first
/// write after a restart, which was measured at 1.3 s with 10 MB of data (and more on a loaded machine), so the old
/// fixed 1.5 s turned that one slow write into a `503`.
const CMD_TIMEOUT: Duration = Duration::from_secs(8);
/// How long a connection refusal is retried, once the store has been answering. A restart of iotadb refuses
/// connections for a moment; waiting that out is safe for every command because nothing has been sent yet.
const CONNECT_RETRY_WINDOW: Duration = Duration::from_secs(3);
/// After a connect-retry window fails, calls fail fast for this long.
const CONNECT_COOLDOWN: Duration = Duration::from_secs(5);
/// How long after its last answer the store is still expected to come back after a refusal.
const RECENT_ANSWER: Duration = Duration::from_secs(60);
const BACKOFF_START: Duration = Duration::from_millis(25);
const BACKOFF_MAX: Duration = Duration::from_millis(400);

/// What may be done when a command fails.
///
/// * [`Retry::BeforeSend`]: a failed *connect* is retried (nothing was sent, so no command can have been applied),
///   but once the command bytes may have reached the server the error is returned and the command is never sent
///   again. Used for `INCR`, `HINCRBY` and `HDEL`, whose effect or answer would change if applied twice.
/// * [`Retry::Safe`]: additionally, ONE retry on a fresh connection after a failure that may have happened after the
///   server received the command. Only for commands where applying them twice leaves the same state: the reads,
///   `HSET` and `SET` (same fields, same values). A retried `HSET` can answer 0 new fields where the first would have
///   answered 1; no caller uses that number.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Retry {
    BeforeSend,
    Safe,
}

fn retry_for(cmd: &[u8]) -> Retry {
    match cmd {
        b"PING" | b"GET" | b"HGET" | b"HGETALL" | b"HSET" | b"SET" => Retry::Safe,
        _ => Retry::BeforeSend,
    }
}

/// Where a failed attempt stopped: before the command could have reached the server, or after.
enum Failed {
    Connect(std::io::Error),
    Sent(std::io::Error),
}

/// A client for one iotadb RESP address. It opens a connection per command (the store is on the API's own
/// network), so there is no pooled connection to go stale: a restart of either side leaves nothing behind that a
/// later command could trip over. Failures are retried only as described on [`Retry`].
pub struct IotadbClient {
    addr: String,
    /// Whether the last round trip worked.
    up: AtomicBool,
    /// When (unix ms) a round trip last worked; 0 = never. A client that never reached the store does not wait for it,
    /// and one that has not heard from it for a minute is treated as talking to a dead store.
    last_ok_ms: AtomicU64,
    /// Until when (unix ms) calls fail fast, set after a full connect-retry window failed.
    cooldown_until_ms: AtomicU64,
    failures: AtomicU64,
    cmd_timeout: Duration,
    down_timeout: Duration,
    connect_window: Duration,
    /// Sent as `AUTH <key>` first on every connection. Never printed.
    key: Option<String>,
}

impl IotadbClient {
    /// A client for `addr` (`host:port`). It does not connect here: use [`Self::ping`].
    pub fn new(addr: impl Into<String>) -> Self {
        Self {
            addr: addr.into(),
            up: AtomicBool::new(true),
            last_ok_ms: AtomicU64::new(0),
            cooldown_until_ms: AtomicU64::new(0),
            failures: AtomicU64::new(0),
            cmd_timeout: CMD_TIMEOUT,
            down_timeout: IO_TIMEOUT,
            connect_window: CONNECT_RETRY_WINDOW,
            key: None,
        }
    }

    /// Authenticate every connection with `key` (`AUTH <key>` first).
    #[must_use]
    pub fn with_key(mut self, key: impl Into<String>) -> Self {
        self.key = Some(key.into());
        self
    }

    /// Use the key in the file named by `IOTADB_KEY_FILE`, if that variable is set (see [`key_from_env`]).
    pub fn with_key_from_env(self) -> IoResult<Self> {
        Ok(match key_from_env()? {
            Some(k) => self.with_key(k),
            None => self,
        })
    }

    /// Whether the last round trip worked.
    pub fn is_up(&self) -> bool {
        self.up.load(Ordering::Relaxed)
    }

    #[allow(dead_code)]
    pub fn failures(&self) -> u64 {
        self.failures.load(Ordering::Relaxed)
    }

    /// Test hook: what another caller's failure leaves behind (`is_up()` false) while a restart is being waited out.
    #[cfg(test)]
    pub fn clear_up_flag(&self) {
        self.up.store(false, Ordering::Relaxed);
    }

    /// Test hook: shorter deadlines so a test of the "store is down" path does not take seconds.
    #[cfg(test)]
    pub fn with_timeouts(
        mut self,
        cmd: Duration,
        down: Duration,
        connect_window: Duration,
    ) -> Self {
        self.cmd_timeout = cmd;
        self.down_timeout = down;
        self.connect_window = connect_window;
        self
    }

    /// A wait for the store just ran out: calls fail fast until the cooldown ends.
    fn cooling_down(&self) -> bool {
        now_ms() < self.cooldown_until_ms.load(Ordering::Relaxed)
    }

    /// Heard from the store within the last minute and not cooling down after a failed wait.
    fn expects_answer(&self) -> bool {
        let (last, cool, now) = (
            self.last_ok_ms.load(Ordering::Relaxed),
            self.cooldown_until_ms.load(Ordering::Relaxed),
            now_ms(),
        );
        last != 0 && now.saturating_sub(last) < RECENT_ANSWER.as_millis() as u64 && now >= cool
    }

    /// A command's deadline: generous while the store has been answering (a slow first write after a restart is not
    /// an outage), short once it is known to be down (so a dead store fails at once, not after 8 s per request).
    pub async fn call(&self, args: &[&[u8]]) -> IoResult<Reply> {
        let within = if self.cooling_down() {
            self.down_timeout
        } else {
            self.cmd_timeout
        };
        self.call_within(args, within).await
    }

    /// [`Self::call`] with a deadline that fits the payload: a 24 MiB blob cannot cross the wire in a few seconds.
    pub async fn call_within(&self, args: &[&[u8]], within: Duration) -> IoResult<Reply> {
        let retry = args.first().map_or(Retry::BeforeSend, |c| retry_for(c));
        let out = self.exchange(args, within, retry).await;
        match &out {
            Ok(_) => {
                self.up.store(true, Ordering::Relaxed);
                self.last_ok_ms.store(now_ms(), Ordering::Relaxed);
                self.cooldown_until_ms.store(0, Ordering::Relaxed);
            }
            Err(e) => {
                self.up.store(false, Ordering::Relaxed);
                self.failures.fetch_add(1, Ordering::Relaxed);
                eprintln!("iotadb unavailable: {e}");
            }
        }
        out
    }

    async fn once(&self, args: &[&[u8]]) -> Result<Reply, Failed> {
        let mut s = TcpStream::connect(&self.addr)
            .await
            .map_err(Failed::Connect)?;
        // With a key, `AUTH <key>` goes first in the same write: an authenticating server hears nothing else from a
        // new connection.
        let mut out = Vec::new();
        if let Some(key) = &self.key {
            out.extend_from_slice(&encode(&[b"AUTH", key.as_bytes()]));
        }
        out.extend_from_slice(&encode(args));
        s.write_all(&out).await.map_err(Failed::Sent)?;
        let mut rd = BufReader::new(s);
        if self.key.is_some() {
            if let Err(e) = read_reply(&mut rd).await {
                return Err(Failed::Sent(
                    if e.to_string().contains("refused the command") {
                        io_err("the store refused this client's key: check the file named by IOTADB_KEY_FILE (tenant, scope iotadb:access, not revoked)")
                    } else {
                        e
                    },
                ));
            }
        }
        read_reply(&mut rd).await.map_err(Failed::Sent)
    }

    async fn exchange(&self, args: &[&[u8]], within: Duration, retry: Retry) -> IoResult<Reply> {
        let started = Instant::now();
        let deadline = started + within;
        // Only a client that heard from the store recently, and has not just given up on it, waits for it to come back.
        // (Not the `up` flag: another caller's failure during the very restart being waited out would clear it.)
        let waits_for_restart = self.expects_answer();
        let connect_until = started + self.connect_window.min(within);
        let mut backoff = BACKOFF_START;
        let mut retried_after_send = false;
        loop {
            let now = Instant::now();
            if now >= deadline {
                return Err(io_err("the store did not answer in time"));
            }
            match tokio::time::timeout(deadline - now, self.once(args)).await {
                Ok(Ok(reply)) => return Ok(reply),
                Ok(Err(Failed::Connect(e))) => {
                    // Nothing was sent: waiting for the server to come back cannot apply anything twice.
                    let now = Instant::now();
                    if !waits_for_restart {
                        return Err(e);
                    }
                    if now >= connect_until {
                        // The window is spent: stop waiting for a while, so a store that is really down fails fast.
                        self.cooldown_until_ms.store(
                            now_ms() + CONNECT_COOLDOWN.as_millis() as u64,
                            Ordering::Relaxed,
                        );
                        return Err(e);
                    }
                    // Use the whole window: the last sleep is clipped to it, then one final attempt at its end.
                    tokio::time::sleep(backoff.min(connect_until - now)).await;
                    backoff = (backoff * 2).min(BACKOFF_MAX);
                }
                Ok(Err(Failed::Sent(e))) => {
                    if retry == Retry::Safe && !retried_after_send && Instant::now() < deadline {
                        retried_after_send = true;
                        continue;
                    }
                    return Err(e);
                }
                // The whole budget is spent: a command that was sent and not answered is not sent again.
                Err(_) => return Err(io_err("the store did not answer in time")),
            }
        }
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

fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as u64)
}

#[cfg(test)]
mod auth_tests;
pub mod posting;
#[cfg(test)]
mod reconnect_tests;
#[cfg(test)]
pub(crate) mod test_server;
pub use posting::{valid_table, PostingClient, PostingDoc, PostingHit};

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
