//! `webfold folder-search serve`, end to end through the real binary: a socket with two concurrent clients and
//! standard input, against a folder whose files change while the server runs; and the one-shot command on the same
//! folder agreeing with what the server answers.

use std::fs;
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

fn scratch(tag: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("webfold-serve-it-{tag}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&d);
    fs::create_dir_all(&d).unwrap();
    d
}

fn webfold(cache: &Path) -> Command {
    let mut c = Command::new(env!("CARGO_BIN_EXE_webfold"));
    c.env("WEBFOLD_CACHE_DIR", cache);
    c
}

struct Server(Child);
impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

#[cfg(unix)]
mod unix {
    use super::*;
    use std::os::unix::net::UnixStream;

    fn ask(conn: &mut BufReader<UnixStream>, line: &str) -> serde_json::Value {
        writeln!(conn.get_mut(), "{line}").unwrap();
        let mut answer = String::new();
        conn.read_line(&mut answer).unwrap();
        serde_json::from_str(&answer).unwrap_or_else(|e| panic!("not JSON ({e}): {answer:?}"))
    }

    fn connect(sock: &Path) -> BufReader<UnixStream> {
        let t = Instant::now();
        loop {
            if let Ok(s) = UnixStream::connect(sock) {
                return BufReader::new(s);
            }
            assert!(
                t.elapsed() < Duration::from_secs(60),
                "serve did not come up"
            );
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    fn first_path(answer: &serde_json::Value) -> String {
        answer["hits"][0]["path"].as_str().unwrap_or("").to_string()
    }

    #[test]
    fn the_socket_serves_concurrent_clients_ranks_phrases_and_sees_new_files() {
        let dir = scratch("sock");
        let cache = scratch("sock-cache");
        let docs = dir.join("docs");
        fs::create_dir_all(&docs).unwrap();
        fs::write(
            docs.join("a_bag.txt"),
            "fox fox fox\nbrown brown brown\nquick quick quick\nover over jumps jumps\n",
        )
        .unwrap();
        fs::write(
            docs.join("b_phrase.txt"),
            "intro line\nthe quick brown fox jumps over\n",
        )
        .unwrap();
        let sock = cache.join("s.sock");
        let child = webfold(&cache)
            .args(["folder-search", "serve"])
            .arg(&docs)
            .args(["--socket"])
            .arg(&sock)
            .args(["--refresh-ms", "0"])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        let _server = Server(child);

        let mut one = connect(&sock);
        let mut two = connect(&sock);
        // The exact phrase beats the bag of the same words, on both connections.
        let q = r#"{"q": "quick brown fox jumps over", "n": 3}"#;
        for conn in [&mut one, &mut two] {
            let a = ask(conn, q);
            assert!(first_path(&a).ends_with("b_phrase.txt"), "{a}");
            assert_eq!(a["hits"][0]["first_line"], 1);
            assert!(a["us"].as_u64().is_some());
        }
        // A bad line is an error object and the connection carries on.
        let bad = ask(&mut one, "{bad json");
        assert!(bad["error"].as_str().is_some(), "{bad}");
        assert!(first_path(&ask(&mut one, "quick brown fox")).ends_with("b_phrase.txt"));

        // A file written while the server runs is found by the next query (refresh before every query).
        assert!(ask(&mut two, "zyzzyva")["hits"]
            .as_array()
            .unwrap()
            .is_empty());
        std::thread::sleep(Duration::from_millis(20));
        fs::write(docs.join("c_new.txt"), "a zyzzyva appears\n").unwrap();
        assert!(first_path(&ask(&mut two, "zyzzyva")).ends_with("c_new.txt"));
        assert!(first_path(&ask(&mut one, "zyzzyva")).ends_with("c_new.txt"));

        // The saved index is the one-shot command's too: same top passage for the same words.
        let out = webfold(&cache)
            .args(["folder-search"])
            .arg(&docs)
            .args(["quick brown fox jumps over", "-n", "1"])
            .output()
            .unwrap();
        assert!(out.status.success());
        let line = String::from_utf8_lossy(&out.stdout);
        assert!(line.contains("b_phrase.txt:1-"), "{line}");
        let _ = fs::remove_dir_all(&dir);
        let _ = fs::remove_dir_all(&cache);
    }

    #[test]
    fn a_path_that_is_not_a_socket_is_left_alone() {
        let dir = scratch("notsock");
        let cache = scratch("notsock-cache");
        fs::write(dir.join("a.txt"), "alpha\n").unwrap();
        let precious = cache.join("precious");
        fs::write(&precious, "keep me").unwrap();
        let out = webfold(&cache)
            .args(["folder-search", "serve"])
            .arg(&dir)
            .arg("--socket")
            .arg(&precious)
            .stdin(Stdio::null())
            .output()
            .unwrap();
        assert!(!out.status.success());
        assert_eq!(fs::read_to_string(&precious).unwrap(), "keep me");
        let _ = fs::remove_dir_all(&dir);
        let _ = fs::remove_dir_all(&cache);
    }
}

#[test]
fn standard_input_serves_json_and_plain_lines_until_it_closes() {
    let dir = scratch("stdio");
    let cache = scratch("stdio-cache");
    fs::write(dir.join("a.txt"), "alpha beta gamma\n").unwrap();
    fs::write(dir.join("b.txt"), "omega\n").unwrap();
    let mut child = webfold(&cache)
        .args(["folder-search", "serve"])
        .arg(&dir)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let mut stdin = child.stdin.take().unwrap();
    writeln!(stdin, r#"{{"q": "beta gamma", "n": 1}}"#).unwrap();
    writeln!(stdin, "omega").unwrap();
    drop(stdin);
    let out = child.wait_with_output().unwrap();
    assert!(out.status.success());
    let lines: Vec<serde_json::Value> = String::from_utf8(out.stdout)
        .unwrap()
        .lines()
        .map(|l| serde_json::from_str(l).unwrap())
        .collect();
    assert_eq!(lines.len(), 2);
    assert!(lines[0]["hits"][0]["path"]
        .as_str()
        .unwrap()
        .ends_with("a.txt"));
    assert_eq!(lines[0]["hits"].as_array().unwrap().len(), 1);
    assert!(lines[1]["hits"][0]["path"]
        .as_str()
        .unwrap()
        .ends_with("b.txt"));
    let _ = fs::remove_dir_all(&dir);
    let _ = fs::remove_dir_all(&cache);
}
