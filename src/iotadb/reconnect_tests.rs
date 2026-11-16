//! What the client does when the store restarts, stalls, or drops a connection.
//!
//! The fake servers below script exactly one misbehaviour each, so the rules in `sangdb_client::Retry` are checked
//! against a server that can say how many times it received a command: the guarantee that matters is that an
//! `INCR` is never applied twice. The live test restarts a REAL `sangdb-server` (`SANGDB_SERVER_BIN`, `--ignored`).

use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use tokio::io::{AsyncWriteExt, BufReader};
use tokio::net::TcpListener;

use crate::iotadb::test_server::{live_dir, Server};
use crate::iotadb::{read_reply, IotadbClient as SangdbClient, Reply};

/// The fake-server tests free a port and rebind it to simulate a restart; run alone, another test's listener cannot
/// take the port in the gap.
static SERIAL: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

#[derive(Clone, Copy)]
enum Act {
    /// Apply the command, then close the connection without answering (the answer was lost).
    ApplyThenDrop,
    /// Apply the command and answer.
    ApplyAndReply,
    /// Apply the command, wait this long, then answer.
    ApplyStallReply(Duration),
}

struct Fake {
    task: tokio::task::JoinHandle<()>,
    addr: String,
    /// Command names in the order they were received (one entry per received command).
    seen: Arc<Mutex<Vec<String>>>,
    /// The counter `INCR` applies, so double application is visible as a value, not just a log line.
    counter: Arc<AtomicU64>,
}

/// A server that handles connection number `n` with `script(n)`.
async fn fake_on(
    listener: TcpListener,
    script: impl Fn(usize) -> Act + Send + Sync + 'static,
) -> Fake {
    let addr = listener.local_addr().unwrap().to_string();
    let seen = Arc::new(Mutex::new(Vec::new()));
    let counter = Arc::new(AtomicU64::new(0));
    let conns = Arc::new(AtomicUsize::new(0));
    let (seen2, counter2) = (seen.clone(), counter.clone());
    let task = tokio::spawn(async move {
        loop {
            let Ok((s, _)) = listener.accept().await else {
                return;
            };
            let n = conns.fetch_add(1, Ordering::SeqCst);
            let act = script(n);
            let (seen, counter) = (seen2.clone(), counter2.clone());
            tokio::spawn(async move {
                let mut r = BufReader::new(s);
                let Ok(Reply::Array(items)) = read_reply(&mut r).await else {
                    return;
                };
                let name = match items.first() {
                    Some(Reply::Bulk(Some(b))) => String::from_utf8_lossy(b).to_uppercase(),
                    _ => return,
                };
                seen.lock().unwrap().push(name.clone());
                let reply: Vec<u8> = if name == "INCR" {
                    format!(":{}\r\n", counter.fetch_add(1, Ordering::SeqCst) + 1).into_bytes()
                } else {
                    b":1\r\n".to_vec()
                };
                match act {
                    Act::ApplyThenDrop => drop(r),
                    Act::ApplyAndReply => {
                        let _ = r.get_mut().write_all(&reply).await;
                    }
                    Act::ApplyStallReply(d) => {
                        tokio::time::sleep(d).await;
                        let _ = r.get_mut().write_all(&reply).await;
                    }
                }
            });
        }
    });
    Fake {
        task,
        addr,
        seen,
        counter,
    }
}

impl Fake {
    /// Stop accepting and release the port (the accept task owns the listener).
    async fn stop(&mut self) {
        self.task.abort();
        let _ = (&mut self.task).await;
    }
}

async fn fake(script: impl Fn(usize) -> Act + Send + Sync + 'static) -> Fake {
    fake_on(TcpListener::bind("127.0.0.1:0").await.unwrap(), script).await
}

fn count(f: &Fake, cmd: &str) -> usize {
    f.seen
        .lock()
        .unwrap()
        .iter()
        .filter(|c| c.as_str() == cmd)
        .count()
}

#[tokio::test]
async fn a_safe_command_is_sent_again_once_when_the_connection_dies_after_it_was_sent() {
    let _serial = SERIAL.lock().await;
    let f = fake(|n| {
        if n == 0 {
            Act::ApplyThenDrop
        } else {
            Act::ApplyAndReply
        }
    })
    .await;
    let c = SangdbClient::new(f.addr.clone());
    c.hset("k", &[("f", b"v".as_slice())])
        .await
        .expect("the retry on a fresh connection succeeds");
    assert_eq!(
        count(&f, "HSET"),
        2,
        "HSET is state-idempotent, so the one retry is allowed"
    );
}

#[tokio::test]
async fn incr_is_never_sent_twice_even_when_its_answer_was_lost() {
    let _serial = SERIAL.lock().await;
    let f = fake(|n| {
        if n == 0 {
            Act::ApplyThenDrop
        } else {
            Act::ApplyAndReply
        }
    })
    .await;
    let c = SangdbClient::new(f.addr.clone());
    let err = c
        .incr("seq")
        .await
        .expect_err("the answer was lost, so the caller is told (an id may be skipped)");
    assert!(!err.to_string().is_empty());
    assert_eq!(count(&f, "INCR"), 1, "the command was sent exactly once");
    assert_eq!(
        f.counter.load(Ordering::SeqCst),
        1,
        "so the counter moved exactly once: no double application"
    );
    // The next call is a new allocation and works: a skipped number is fine, a reused or doubled one would not be.
    assert_eq!(c.incr("seq").await.unwrap(), 2);
}

#[tokio::test]
async fn hdel_is_not_resent_either() {
    let _serial = SERIAL.lock().await;
    let f = fake(|n| {
        if n == 0 {
            Act::ApplyThenDrop
        } else {
            Act::ApplyAndReply
        }
    })
    .await;
    let c = SangdbClient::new(f.addr.clone());
    assert!(c.hdel("h", &["a"]).await.is_err());
    assert_eq!(
        count(&f, "HDEL"),
        1,
        "a retried HDEL would answer 0 for a field the first one removed"
    );
}

#[tokio::test]
async fn a_refused_connection_is_waited_out_for_every_command_including_incr_and_applies_once() {
    let _serial = SERIAL.lock().await;
    // A store that answers, goes away, and comes back on the same address 500 ms later.
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap().to_string();
    let mut first = fake_on(listener, |_| Act::ApplyAndReply).await;
    let c = SangdbClient::new(addr.clone());
    assert_eq!(
        c.incr("seq").await.unwrap(),
        1,
        "the client has now seen the store answer"
    );
    first.stop().await;

    let again = addr.clone();
    let restarted = tokio::spawn(async move {
        tokio::time::sleep(Duration::from_millis(500)).await;
        let l = TcpListener::bind(&again).await.unwrap();
        fake_on(l, |_| Act::ApplyAndReply).await
    });
    let t = Instant::now();
    let n = c
        .incr("seq")
        .await
        .expect("INCR while the store restarts waits for it instead of failing");
    assert!(
        t.elapsed() >= Duration::from_millis(400),
        "it did wait: {:?}",
        t.elapsed()
    );
    let second = restarted.await.unwrap();
    assert_eq!(n, 1, "the restarted store's counter answered");
    assert_eq!(
        count(&second, "INCR"),
        1,
        "nothing was sent while it was refusing, so exactly one INCR arrived"
    );
    assert_eq!(second.counter.load(Ordering::SeqCst), 1);
}

#[tokio::test]
async fn a_store_known_to_be_down_waits_the_window_once_then_fails_fast() {
    let _serial = SERIAL.lock().await;
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap().to_string();
    let mut f = fake_on(listener, |_| Act::ApplyAndReply).await;
    let c = SangdbClient::new(addr).with_timeouts(
        Duration::from_secs(8),
        Duration::from_millis(1500),
        Duration::from_millis(600),
    );
    c.hset("k", &[("f", b"v".as_slice())]).await.unwrap();
    f.stop().await;
    let t = Instant::now();
    assert!(c.hset("k", &[("f", b"v".as_slice())]).await.is_err());
    assert!(
        t.elapsed() >= Duration::from_millis(400),
        "the first failure waited for a restart: {:?}",
        t.elapsed()
    );
    assert!(!c.is_up());
    let t = Instant::now();
    assert!(c.hset("k", &[("f", b"v".as_slice())]).await.is_err());
    assert!(
        t.elapsed() < Duration::from_millis(300),
        "once marked down, the next call fails fast: {:?}",
        t.elapsed()
    );
}
#[tokio::test]
async fn the_deadline_is_long_enough_for_a_slow_first_write() {
    let _serial = SERIAL.lock().await;
    // 2.2 s: past the old fixed 1.5 s, the kind of stall a compaction on the first write after a restart causes.
    let f = fake(|_| Act::ApplyStallReply(Duration::from_millis(2200))).await;
    let c = SangdbClient::new(f.addr.clone());
    let t = Instant::now();
    c.hset("k", &[("f", b"v".as_slice())])
        .await
        .expect("a slow answer inside the deadline is not an error");
    assert!(t.elapsed() >= Duration::from_millis(2000));
    assert_eq!(count(&f, "HSET"), 1, "and it was not sent twice");
}

#[tokio::test]
async fn a_client_that_never_reached_the_store_fails_at_once() {
    let _serial = SERIAL.lock().await;
    let closed = {
        let l = TcpListener::bind("127.0.0.1:0").await.unwrap();
        l.local_addr().unwrap().to_string()
    };
    let c = SangdbClient::new(closed);
    let t = Instant::now();
    assert!(c.incr("seq").await.is_err());
    assert!(
        t.elapsed() < Duration::from_millis(500),
        "a wrong address must not wait: {:?}",
        t.elapsed()
    );
}

#[tokio::test]
#[ignore = "needs SANGDB_SERVER_BIN"]
async fn live_writes_straight_after_a_sangdb_restart_succeed_without_a_retry_by_the_caller_and_incr_applies_once(
) {
    let dir = live_dir("reconnect");
    let s1 = Server::start(Some(&dir)).await;
    let ports = s1.ports;
    let c = Arc::new(SangdbClient::new(s1.addr.clone()));
    for want in 1..=3 {
        assert_eq!(c.incr("wf:test:seq").await.unwrap(), want);
    }
    c.hset("wf:test:h", &[("a", b"1".as_slice())])
        .await
        .unwrap();

    // Kill -9 the store, and bring it back on the SAME address 600 ms later, like a restart does.
    s1.crash();
    let dir2 = dir.clone();
    let starter = tokio::spawn(async move {
        tokio::time::sleep(Duration::from_millis(600)).await;
        Server::start_on(Some(&dir2), Some(ports)).await
    });
    // The very next calls must succeed: no 503, no retry by the caller.
    assert_eq!(
        c.incr("wf:test:seq")
            .await
            .expect("INCR right after the restart"),
        4
    );
    c.hset("wf:test:h", &[("b", b"2".as_slice())])
        .await
        .expect("HSET right after the restart");
    let s2 = starter.await.unwrap();

    assert_eq!(
        c.get("wf:test:seq").await.unwrap().as_deref(),
        Some(b"4".as_slice()),
        "the counter moved exactly once across the restart"
    );
    let h = c.hgetall("wf:test:h").await.unwrap();
    assert_eq!(
        h.len(),
        2,
        "the pre-restart write survived and the post-restart write landed: {h:?}"
    );
    s2.crash();
    let _ = std::fs::remove_dir_all(dir);
}

#[tokio::test]
async fn another_callers_failure_during_the_restart_does_not_stop_the_wait() {
    let _serial = SERIAL.lock().await;
    // The live bug: the API's own background writes fail while sangdb is down and clear the up flag, so the request
    // that arrived just after saw a store "known down" and got a 503 in 1 ms instead of waiting for the restart.
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap().to_string();
    let mut first = fake_on(listener, |_| Act::ApplyAndReply).await;
    let c = SangdbClient::new(addr.clone());
    c.hset("k", &[("f", b"v".as_slice())]).await.unwrap();
    first.stop().await;
    c.clear_up_flag();
    assert!(!c.is_up());
    let again = addr.clone();
    let restarted = tokio::spawn(async move {
        tokio::time::sleep(Duration::from_millis(500)).await;
        fake_on(TcpListener::bind(&again).await.unwrap(), |_| {
            Act::ApplyAndReply
        })
        .await
    });
    c.hset("k", &[("f", b"v".as_slice())])
        .await
        .expect("it waited for the restart despite the cleared flag");
    let second = restarted.await.unwrap();
    assert_eq!(count(&second, "HSET"), 1);
}
