//! Both iotaDB clients authenticate: `AUTH <key>` first on every RESP connection, `Authorization: Bearer <key>` on
//! every HTTP request, the key read from the file named by `IOTADB_KEY_FILE`, and a loud, specific error when the server
//! wants a key and none is configured. The first group runs against scripted stand-ins; the `#[ignore]` group runs
//! against the REAL authenticating `iotadb-server` (iotaDB#79 and its follow-up) as a child process:
//! `IOTADB_SERVER_BIN=... IOTADB_MINT_KEY_BIN=... cargo test -p webfold --lib iotadb::auth_tests -- --ignored`.

use std::sync::{Arc, Mutex};
use std::time::Duration;

use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

use super::{read_key_file, IotadbClient, PostingClient};

fn dir(tag: &str) -> std::path::PathBuf {
    let d = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join(".test-data")
        .join(format!("iotadb-auth-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

/// A one-connection stand-in that records what the client sent and answers with `reply`.
async fn scripted(reply: &'static [u8]) -> (String, Arc<Mutex<Vec<u8>>>) {
    let l = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = l.local_addr().unwrap().to_string();
    let seen = Arc::new(Mutex::new(Vec::new()));
    let seen2 = seen.clone();
    tokio::spawn(async move {
        // The client may retry a safe command once: serve every connection.
        loop {
            let Ok((mut s, _)) = l.accept().await else {
                return;
            };
            let mut buf = [0u8; 8192];
            let n = s.read(&mut buf).await.unwrap_or(0);
            seen2.lock().unwrap().extend_from_slice(&buf[..n]);
            let _ = s.write_all(reply).await;
        }
    });
    (addr, seen)
}

#[test]
fn read_key_file_trims_and_refuses_a_missing_or_empty_file_naming_the_variable() {
    let d = dir("keyfile");
    let f = d.join("k");
    std::fs::write(&f, "tc_abc\n").unwrap();
    assert_eq!(read_key_file(f.to_str().unwrap()).unwrap(), "tc_abc");
    std::fs::write(&f, " \n").unwrap();
    let e = read_key_file(f.to_str().unwrap()).unwrap_err().to_string();
    assert!(e.contains("IOTADB_KEY_FILE") && e.contains("empty"), "{e}");
    let e = read_key_file("/no/such/key").unwrap_err().to_string();
    assert!(
        e.contains("IOTADB_KEY_FILE") && e.contains("/no/such/key"),
        "{e}"
    );
    let _ = std::fs::remove_dir_all(&d);
}

#[tokio::test]
async fn resp_sends_auth_first_in_the_same_write_as_the_command() {
    // +OK answers AUTH; the command's own reply never comes (the stand-in sends one reply), which is fine: only the
    // request bytes are asserted. Two replies in one write so the client can finish.
    let (addr, seen) = scripted(b"+OK\r\n$1\r\nv\r\n").await;
    let c = IotadbClient::new(addr).with_key("tc_k");
    let _ = c.call(&[b"GET", b"k"]).await;
    let sent = String::from_utf8(seen.lock().unwrap().clone()).unwrap();
    assert!(
        sent.starts_with("*2\r\n$4\r\nAUTH\r\n$4\r\ntc_k\r\n*2\r\n$3\r\nGET\r\n$1\r\nk\r\n"),
        "AUTH, then the command: {sent:?}"
    );
}

#[tokio::test]
async fn resp_without_a_key_sends_only_the_command_and_noauth_names_the_key_file() {
    let (addr, seen) = scripted(b"-NOAUTH Authentication required.\r\n").await;
    let c = IotadbClient::new(addr).with_timeouts(
        Duration::from_millis(500),
        Duration::from_millis(200),
        Duration::from_millis(50),
    );
    let e = c.call(&[b"GET", b"k"]).await.unwrap_err().to_string();
    assert!(
        e.contains("requires authentication") && e.contains("IOTADB_KEY_FILE"),
        "{e}"
    );
    assert!(!String::from_utf8(seen.lock().unwrap().clone())
        .unwrap()
        .contains("AUTH"));
}

#[tokio::test]
async fn resp_a_refused_key_is_reported_as_such_and_never_echoed() {
    let (addr, _) =
        scripted(b"-WRONGPASS invalid username-password pair or user is disabled.\r\n").await;
    let c = IotadbClient::new(addr)
        .with_key("tc_secret_value")
        .with_timeouts(
            Duration::from_millis(500),
            Duration::from_millis(200),
            Duration::from_millis(50),
        );
    let e = c.call(&[b"GET", b"k"]).await.unwrap_err().to_string();
    assert!(
        e.contains("refused this client's key") && e.contains("IOTADB_KEY_FILE"),
        "{e}"
    );
    assert!(!e.contains("tc_secret_value"), "{e}");
}

#[tokio::test]
async fn http_sends_the_bearer_on_the_request_and_401_403_say_what_to_do() {
    let (addr, seen) = scripted(b"HTTP/1.1 200 OK\r\ncontent-length: 10\r\ncontent-type: application/json\r\nconnection: close\r\n\r\n{\"docs\":0}").await;
    let c = PostingClient::new(&addr).with_key("tc_k");
    let _ = c.count("t").await;
    let sent = String::from_utf8(seen.lock().unwrap().clone())
        .unwrap()
        .to_ascii_lowercase();
    assert!(sent.contains("authorization: bearer tc_k"), "{sent}");

    let (addr, seen) =
        scripted(b"HTTP/1.1 401 Unauthorized\r\ncontent-length: 0\r\nconnection: close\r\n\r\n")
            .await;
    let e = PostingClient::new(&addr)
        .count("t")
        .await
        .unwrap_err()
        .to_string();
    assert!(e.contains("401") && e.contains("IOTADB_KEY_FILE"), "{e}");
    assert!(!String::from_utf8(seen.lock().unwrap().clone())
        .unwrap()
        .to_ascii_lowercase()
        .contains("authorization"));

    let (addr, _) =
        scripted(b"HTTP/1.1 403 Forbidden\r\ncontent-length: 0\r\nconnection: close\r\n\r\n").await;
    let e = PostingClient::new(&addr)
        .with_key("tc_k")
        .count("t")
        .await
        .unwrap_err()
        .to_string();
    assert!(e.contains("403") && e.contains("iotadb:access"), "{e}");
}

/// A real authenticating server with one minted key; returns it, the good key file and an unknown-key file.
async fn real_server(tag: &str) -> (super::test_server::Server, String, String) {
    let server_bin = std::env::var("IOTADB_SERVER_BIN").expect("IOTADB_SERVER_BIN");
    let mint_bin = std::env::var("IOTADB_MINT_KEY_BIN").expect("IOTADB_MINT_KEY_BIN");
    let d = dir(tag);
    std::fs::create_dir_all(d.join("kleis")).unwrap();
    let good = d.join("good.key");
    let out = std::process::Command::new(&mint_bin)
        .args([
            d.join("kleis").to_str().unwrap(),
            "acme",
            "webfold",
            good.to_str().unwrap(),
        ])
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "mint: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let bad = d.join("bad.key");
    std::fs::write(&bad, "tc_00000000000000000000000000000000").unwrap();
    let free = || {
        std::net::TcpListener::bind("127.0.0.1:0")
            .unwrap()
            .local_addr()
            .unwrap()
            .port()
    };
    let ports = (free(), free(), free());
    let mut cmd = std::process::Command::new(&server_bin);
    cmd.args([
        ports.0.to_string(),
        ports.1.to_string(),
        ports.2.to_string(),
    ])
    .env_clear()
    .env("IOTADB_DATA_DIR", d.join("data"))
    .env("IOTADB_KLEIS_DIR", d.join("kleis"))
    .env("IOTADB_AUTH_TENANT", "acme")
    .stdout(std::process::Stdio::null())
    .stderr(std::process::Stdio::null());
    let s =
        super::test_server::Server::from_child(cmd.spawn().expect("spawn iotadb-server"), ports);
    for _ in 0..200 {
        if std::net::TcpStream::connect(&s.addr).is_ok() {
            return (
                s,
                good.to_str().unwrap().into(),
                bad.to_str().unwrap().into(),
            );
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    panic!("server did not listen");
}

#[tokio::test]
#[ignore = "needs IOTADB_SERVER_BIN and IOTADB_MINT_KEY_BIN"]
async fn real_server_resp_no_key_fails_loudly_unknown_key_is_refused_and_the_file_key_works() {
    let (s, good, bad) = real_server("resp").await;
    let anon = IotadbClient::new(s.addr.clone());
    let e = anon.ping().await.unwrap_err().to_string();
    assert!(
        e.contains("requires authentication") && e.contains("IOTADB_KEY_FILE"),
        "{e}"
    );

    let wrong = IotadbClient::new(s.addr.clone()).with_key(read_key_file(&bad).unwrap());
    let e = wrong.ping().await.unwrap_err().to_string();
    assert!(e.contains("refused this client's key"), "{e}");

    let ok = IotadbClient::new(s.addr.clone()).with_key(read_key_file(&good).unwrap());
    ok.ping().await.expect("authenticated ping");
    ok.hset("auth:h", &[("f", b"v".as_slice())])
        .await
        .expect("authenticated hset");
    let all = ok
        .call(&[b"HGETALL", b"auth:h"])
        .await
        .expect("authenticated hgetall");
    assert!(
        format!("{all:?}").contains("118"),
        "the field value v (byte 118) reads back: {all:?}"
    );
}

#[tokio::test]
#[ignore = "needs IOTADB_SERVER_BIN and IOTADB_MINT_KEY_BIN"]
async fn real_server_http_no_key_is_401_naming_the_key_file_and_the_file_key_ingests_and_searches()
{
    let (s, good, bad) = real_server("http").await;
    let anon = PostingClient::new(&s.http_addr);
    let e = anon.ping().await.unwrap_err().to_string();
    assert!(e.contains("401") && e.contains("IOTADB_KEY_FILE"), "{e}");

    let wrong = PostingClient::new(&s.http_addr).with_key(read_key_file(&bad).unwrap());
    assert!(wrong.ping().await.unwrap_err().to_string().contains("401"));

    let ok = PostingClient::new(&s.http_addr).with_key(read_key_file(&good).unwrap());
    ok.ping().await.expect("authenticated ping");
    let docs = [super::PostingDoc {
        id: 1,
        text: "severe tropical cyclone warning".into(),
        payload: "p1".into(),
    }];
    assert_eq!(
        ok.ingest("auth-t", &docs)
            .await
            .expect("authenticated ingest"),
        1
    );
    let hits = ok
        .bm25("auth-t", "cyclone", 5, false)
        .await
        .expect("authenticated search");
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0].payload, "p1");
}
