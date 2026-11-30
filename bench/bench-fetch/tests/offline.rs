//! Offline tests: a loopback HTTP server stands in for the original source. No external network.
use bench_fetch::*;
use std::fs;
use std::io::{Read, Write};
use std::net::TcpListener;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

struct Srv {
    url: String,
    ranges: Arc<Mutex<Vec<String>>>,
}

fn serve(body: Vec<u8>) -> Srv {
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}/blob", l.local_addr().unwrap());
    let ranges = Arc::new(Mutex::new(vec![]));
    let r2 = ranges.clone();
    std::thread::spawn(move || {
        for s in l.incoming() {
            let mut s = s.unwrap();
            let mut buf = [0u8; 4096];
            let n = s.read(&mut buf).unwrap();
            let req = String::from_utf8_lossy(&buf[..n]).to_string();
            let range = req.lines().find_map(|l| {
                l.to_ascii_lowercase()
                    .strip_prefix("range: bytes=")
                    .map(|x| x.to_string())
            });
            let (status, slice) = match &range {
                Some(r) => {
                    r2.lock().unwrap().push(r.clone());
                    let (a, b) = r.split_once('-').unwrap();
                    let a: usize = a.parse().unwrap();
                    let b: usize = if b.is_empty() {
                        body.len() - 1
                    } else {
                        b.parse().unwrap()
                    };
                    ("206 Partial Content", &body[a..=b.min(body.len() - 1)])
                }
                None => ("200 OK", &body[..]),
            };
            let _ = write!(
                s,
                "HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                slice.len()
            );
            let _ = s.write_all(slice);
        }
    });
    Srv { url, ranges }
}

fn tmp(name: &str) -> PathBuf {
    let p = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(name);
    fs::remove_dir_all(&p).ok();
    fs::create_dir_all(&p).unwrap();
    // Each test uses its own bench/.cache/fetch; an inherited override would make them share one.
    std::env::remove_var("BENCH_FETCH_CACHE");
    p
}

fn http_src(id: &str, url: &str, body: &[u8], range: Option<&str>) -> String {
    let r = range
        .map(|r| format!("range = \"{r}\"\n"))
        .unwrap_or_default();
    format!(
        "[[source]]\nid = \"{id}\"\nkind = \"http\"\nurl = \"{url}\"\n{r}sha256 = \"{}\"\nsize = {}\nlocal = \"data/{id}.bin\"\n",
        sha256_bytes(body),
        body.len()
    )
}

#[test]
fn fetch_installs_and_check_goes_red_on_a_flipped_byte() {
    let b = tmp("flip");
    let body: Vec<u8> = (0..50_000u32).map(|i| (i % 251) as u8).collect();
    let srv = serve(body.clone());
    fs::write(
        b.join("SOURCES.toml"),
        http_src("one", &srv.url, &body, None),
    )
    .unwrap();
    assert!(
        !cmd_check(&b, &[], false).unwrap()
            || local_state(&b, &load_sources(&b).unwrap()[0])
                .unwrap()
                .state
                == State::Missing
    );
    assert!(cmd_fetch(&b, &[]).unwrap());
    assert!(cmd_check(&b, &[], false).unwrap(), "clean copy is green");
    assert!(
        cmd_check(&b, &[], true).unwrap(),
        "remote re-verification is green"
    );
    // negative control: one flipped byte turns the gate red
    let f = b.join("data/one.bin");
    let mut x = fs::read(&f).unwrap();
    x[100] ^= 1;
    fs::write(&f, x).unwrap();
    assert!(!cmd_check(&b, &[], false).unwrap(), "mutant must be red");
}

#[test]
fn served_bytes_that_changed_are_refused_and_not_installed() {
    let b = tmp("changed");
    let body = vec![7u8; 10_000];
    let mut other = body.clone();
    other[5] = 8;
    let srv = serve(other);
    fs::write(
        b.join("SOURCES.toml"),
        http_src("one", &srv.url, &body, None),
    )
    .unwrap();
    assert!(!cmd_fetch(&b, &[]).unwrap());
    assert!(!b.join("data/one.bin").exists());
    let e = fetch_source(&b, &load_sources(&b).unwrap()[0], true).unwrap_err();
    assert!(e.contains("source moved or changed"), "{e}");
}

#[test]
fn range_entries_fetch_only_their_bytes_and_resume() {
    let b = tmp("range");
    let body: Vec<u8> = (0..30_000u32).map(|i| (i * 7 % 256) as u8).collect();
    let want = body[1000..=20_999].to_vec();
    let srv = serve(body);
    fs::write(
        b.join("SOURCES.toml"),
        http_src("r", &srv.url, &want, Some("1000-20999")),
    )
    .unwrap();
    // pre-seed a partial download: 5000 of the 20000 bytes
    let cache = b.join(".cache").join("fetch");
    fs::create_dir_all(&cache).unwrap();
    fs::write(cache.join("r.part"), &want[..5000]).unwrap();
    assert!(cmd_fetch(&b, &[]).unwrap());
    assert_eq!(fs::read(b.join("data/r.bin")).unwrap(), want);
    assert_eq!(
        srv.ranges.lock().unwrap().as_slice(),
        ["6000-20999"],
        "resumed after the 5000 bytes already on disk"
    );
}

#[test]
fn git_files_verify_each_file_and_never_overwrite_a_local_overlay() {
    let b = tmp("git");
    let files: Vec<(&str, &[u8])> = vec![
        ("a.txt", b"alpha"),
        ("sub/b.txt", b"beta"),
        ("kept.txt", b"upstream-kept"),
    ];
    let mut tarbuf = vec![];
    {
        let gz = flate2::write::GzEncoder::new(&mut tarbuf, flate2::Compression::fast());
        let mut t = tar::Builder::new(gz);
        for (p, c) in &files {
            let mut h = tar::Header::new_gnu();
            h.set_size(c.len() as u64);
            h.set_mode(0o644);
            h.set_cksum();
            t.append_data(&mut h, format!("repo-abc/{p}"), *c).unwrap();
        }
        t.into_inner().unwrap().finish().unwrap();
    }
    let srv = serve(tarbuf);
    fs::write(
        b.join("SOURCES.toml"),
        format!("[[source]]\nid = \"g\"\nkind = \"git-files\"\nrepo = \"o/r\"\ncommit = \"abc\"\narchive_url = \"{}\"\nlocal = \"vend\"\nmanifest = \"g.sha256\"\n", srv.url),
    )
    .unwrap();
    let man: String = files
        .iter()
        .map(|(p, c)| format!("{}\t{}\t{}\n", sha256_bytes(c), c.len(), p))
        .collect();
    fs::write(b.join("g.sha256"), &man).unwrap();
    fs::create_dir_all(b.join("vend")).unwrap();
    fs::write(b.join("vend/kept.txt"), b"our local edit").unwrap(); // overlay
    assert!(cmd_fetch(&b, &[]).unwrap());
    assert_eq!(fs::read(b.join("vend/a.txt")).unwrap(), b"alpha");
    assert_eq!(fs::read(b.join("vend/sub/b.txt")).unwrap(), b"beta");
    assert_eq!(
        fs::read(b.join("vend/kept.txt")).unwrap(),
        b"our local edit",
        "overlay untouched"
    );
    // a manifest digest that the original does not satisfy is red
    let bad = man.replacen(&sha256_bytes(b"alpha"), &sha256_bytes(b"not alpha"), 1);
    fs::write(b.join("g.sha256"), bad).unwrap();
    fs::remove_file(b.join("vend/a.txt")).unwrap();
    assert!(!cmd_fetch(&b, &[]).unwrap());
}

#[test]
fn bad_manifest_and_unknown_kind_are_rejected() {
    let b = tmp("bad");
    fs::write(
        b.join("SOURCES.toml"),
        "[[source]]\nid = \"x\"\nkind = \"nope\"\n",
    )
    .unwrap();
    assert!(load_sources(&b).unwrap_err().contains("unknown kind"));
    fs::write(
        b.join("SOURCES.toml"),
        "[[source]]\nid = \"x\"\nkind = \"http\"\n",
    )
    .unwrap();
    assert!(load_sources(&b).unwrap_err().contains("needs `url`"));
}
