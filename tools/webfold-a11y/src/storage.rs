//! Existing scoped credentials only. No redirects, no raw report publishing via the API.
use crate::monitor::Blob;
use crate::*;
use reqwest::blocking::{Client, Response};
use reqwest::{Method, StatusCode};
use url::Url;
fn client() -> Result<Client> {
    Ok(Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .timeout(Duration::from_secs(30))
        .build()?)
}
fn body(r: Response) -> Result<Vec<u8>> {
    let mut b = Vec::new();
    r.take((MAX + 1) as u64).read_to_end(&mut b)?;
    if b.len() > MAX {
        return Err("storage response limit".into());
    }
    Ok(b)
}
fn hmac(key: &[u8], msg: &[u8]) -> Vec<u8> {
    let mut k = [0u8; 64];
    if key.len() > 64 {
        k[..32].copy_from_slice(&Sha256::digest(key));
    } else {
        k[..key.len()].copy_from_slice(key);
    }
    let mut inner = Sha256::new();
    inner.update(k.map(|v| v ^ 0x36));
    inner.update(msg);
    let mut outer = Sha256::new();
    outer.update(k.map(|v| v ^ 0x5c));
    outer.update(inner.finalize());
    outer.finalize().to_vec()
}
fn safe_key(key: &str) -> bool {
    !key.is_empty()
        && key.split('/').all(|p| {
            !p.is_empty()
                && p != "."
                && p != ".."
                && p.bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"-_.".contains(&b))
        })
}
fn env(k: &str) -> Result<String> {
    let v = std::env::var(k).map_err(|_| "required storage binding missing")?;
    if v.is_empty() {
        return Err("empty storage binding".into());
    }
    Ok(v)
}
pub struct R2 {
    client: Client,
    endpoint: Url,
    bucket: String,
    access: String,
    secret: String,
    token: Option<String>,
}
impl R2 {
    pub fn from_env() -> Result<Self> {
        let endpoint = Url::parse(&env("WEBFOLD_AUDIT_R2_ENDPOINT")?)?;
        let host = endpoint.host_str().ok_or("missing R2 host")?;
        let account = host
            .strip_suffix(".r2.cloudflarestorage.com")
            .ok_or("unexpected R2 endpoint")?;
        if !is_hex(account, 32)
            || endpoint.scheme() != "https"
            || endpoint.port().is_some()
            || endpoint.path() != "/"
            || endpoint.query().is_some()
            || endpoint.fragment().is_some()
            || !endpoint.username().is_empty()
            || endpoint.password().is_some()
        {
            return Err("invalid R2 endpoint".into());
        }
        let bucket = env("WEBFOLD_AUDIT_R2_BUCKET")?;
        if bucket.len() < 3
            || bucket.len() > 63
            || !bucket
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
            || bucket.starts_with('-')
            || bucket.ends_with('-')
        {
            return Err("invalid bucket".into());
        }
        Ok(Self {
            client: client()?,
            endpoint,
            bucket,
            access: env("AWS_ACCESS_KEY_ID")?,
            secret: env("AWS_SECRET_ACCESS_KEY")?,
            token: std::env::var("AWS_SESSION_TOKEN")
                .ok()
                .filter(|x| !x.is_empty()),
        })
    }
    fn request(&self, method: Method, key: &str, data: &[u8]) -> Result<Response> {
        if !safe_key(key) {
            return Err("invalid key".into());
        }
        let path = format!("/{}/{key}", self.bucket);
        let url = self.endpoint.join(&path)?;
        let date = Utc::now();
        let timestamp = date.format("%Y%m%dT%H%M%SZ").to_string();
        let day = date.format("%Y%m%d").to_string();
        let hash = sha(data);
        let mut headers = BTreeMap::from([
            ("host", self.endpoint.host_str().unwrap().to_owned()),
            ("x-amz-content-sha256", hash.clone()),
            ("x-amz-date", timestamp.clone()),
        ]);
        if let Some(token) = &self.token {
            headers.insert("x-amz-security-token", token.clone());
        }
        if method == Method::PUT {
            headers.insert("if-none-match", "*".into());
            headers.insert("content-type", "application/json".into());
        }
        let signed = headers.keys().copied().collect::<Vec<_>>().join(";");
        let canonical = headers
            .iter()
            .map(|(k, v)| format!("{k}:{}\n", v.trim()))
            .collect::<String>();
        let request = format!(
            "{}\n{path}\n\n{canonical}\n{signed}\n{hash}",
            method.as_str()
        );
        let scope = format!("{day}/auto/s3/aws4_request");
        let to_sign = format!(
            "AWS4-HMAC-SHA256\n{timestamp}\n{scope}\n{}",
            sha(request.as_bytes())
        );
        let k = hmac(format!("AWS4{}", self.secret).as_bytes(), day.as_bytes());
        let k = hmac(&k, b"auto");
        let k = hmac(&k, b"s3");
        let k = hmac(&k, b"aws4_request");
        let sig = hex::encode(hmac(&k, to_sign.as_bytes()));
        let auth = format!(
            "AWS4-HMAC-SHA256 Credential={}/{scope}, SignedHeaders={signed}, Signature={sig}",
            self.access
        );
        let mut r = self
            .client
            .request(method, url)
            .header("authorization", auth);
        for (k, v) in headers {
            r = r.header(k, v);
        }
        if !data.is_empty() {
            r = r.body(data.to_vec());
        }
        r.send().map_err(|_| "R2 transport failed".into())
    }
}
impl Blob for R2 {
    fn get(&self, key: &str) -> Result<Option<Vec<u8>>> {
        let r = self.request(Method::GET, key, &[])?;
        if r.status() == StatusCode::NOT_FOUND {
            return Ok(None);
        }
        if !r.status().is_success() {
            return Err("R2 read failed".into());
        }
        Ok(Some(body(r)?))
    }
    fn put_once(&self, key: &str, data: &[u8]) -> Result<()> {
        let r = self.request(Method::PUT, key, data)?;
        if !r.status().is_success() && r.status() != StatusCode::PRECONDITION_FAILED {
            return Err("R2 write failed".into());
        }
        if self.get(key)?.as_deref() != Some(data) {
            return Err("R2 readback conflict".into());
        }
        Ok(())
    }
}
pub struct Iota {
    client: Client,
    base: Url,
    token: String,
}
impl Iota {
    pub fn from_env() -> Result<Self> {
        let base = Url::parse(&env("WEBFOLD_AUDIT_IOTA_URL")?)?;
        if !(base.scheme() == "https"
            || base.scheme() == "http"
                && matches!(base.host_str(), Some("localhost" | "127.0.0.1")))
            || base.host_str().is_none()
            || base.path() != "/"
            || base.query().is_some()
            || base.fragment().is_some()
            || !base.username().is_empty()
            || base.password().is_some()
        {
            return Err("invalid Iota endpoint".into());
        }
        Ok(Self {
            client: client()?,
            base,
            token: env("WEBFOLD_AUDIT_IOTA_TOKEN")?,
        })
    }
    fn request(&self, m: Method, key: &str, data: &[u8]) -> Result<Response> {
        if !safe_key(key) {
            return Err("invalid key".into());
        }
        let create = m == Method::PUT;
        let mut r = self
            .client
            .request(
                m,
                self.base
                    .join(&format!("/s3/webfold-accessibility/{key}"))?,
            )
            .bearer_auth(&self.token)
            .header("content-type", "application/json");
        if create {
            // iotaDB's S3 gateway supports atomic create (If-None-Match: *).
            // A separate GET then unconditional PUT permits concurrent overwrites.
            r = r.header("if-none-match", "*");
        }
        if !data.is_empty() {
            r = r.body(data.to_vec());
        }
        r.send().map_err(|_| "Iota transport failed".into())
    }
}
impl Blob for Iota {
    fn get(&self, key: &str) -> Result<Option<Vec<u8>>> {
        let r = self.request(Method::GET, key, &[])?;
        if r.status() == StatusCode::NOT_FOUND {
            return Ok(None);
        }
        if !r.status().is_success() {
            return Err("Iota read failed".into());
        }
        Ok(Some(body(r)?))
    }
    fn put_once(&self, key: &str, data: &[u8]) -> Result<()> {
        let response = self.request(Method::PUT, key, data)?;
        if !response.status().is_success() && response.status() != StatusCode::PRECONDITION_FAILED {
            return Err("Iota write failed".into());
        }
        // A 412 is only an idempotent retry if the existing bytes match exactly.
        if self.get(key)?.as_deref() != Some(data) {
            return Err("Iota readback conflict".into());
        }
        Ok(())
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn hmac_vector() {
        assert_eq!(
            hex::encode(hmac(&[0x0b; 20], b"Hi There")),
            "b0344c61d8db38535ca8afceaf0bf12b881dc200c9833da726e9376c2e32cff7"
        );
    }
    #[test]
    fn iota_conditional_create_and_readback() {
        use std::io::{BufRead, BufReader, Write};
        use std::net::TcpListener;
        use std::thread;
        use std::time::{Duration, Instant};

        for (status, stored, expected) in [
            ("201 Created", b"receipt".as_slice(), true),
            ("412 Precondition Failed", b"receipt".as_slice(), true),
            ("412 Precondition Failed", b"different".as_slice(), false),
        ] {
            let listener = TcpListener::bind("127.0.0.1:0").unwrap();
            listener.set_nonblocking(true).unwrap();
            let base = Url::parse(&format!("http://{}/", listener.local_addr().unwrap())).unwrap();
            let server = thread::spawn(move || {
                for method in ["PUT", "GET"] {
                    let until = Instant::now() + Duration::from_secs(5);
                    let mut stream = loop {
                        match listener.accept() {
                            Ok((stream, _)) => break stream,
                            Err(e)
                                if e.kind() == std::io::ErrorKind::WouldBlock
                                    && Instant::now() < until =>
                            {
                                thread::sleep(Duration::from_millis(5));
                            }
                            Err(e) => panic!("mock accept: {e}"),
                        }
                    };
                    stream
                        .set_read_timeout(Some(Duration::from_secs(3)))
                        .unwrap();
                    stream
                        .set_write_timeout(Some(Duration::from_secs(3)))
                        .unwrap();
                    let mut reader = BufReader::new(&mut stream);
                    let mut line = String::new();
                    reader.read_line(&mut line).unwrap();
                    assert!(line
                        .starts_with(&format!("{method} /s3/webfold-accessibility/receipt.json ")));
                    let mut headers = BTreeMap::new();
                    loop {
                        line.clear();
                        assert!(reader.read_line(&mut line).unwrap() > 0);
                        if line == "\r\n" {
                            break;
                        }
                        let (k, v) = line.split_once(':').unwrap();
                        headers.insert(k.to_ascii_lowercase(), v.trim().to_string());
                    }
                    assert_eq!(headers["authorization"], "Bearer fixture-only");
                    let size = headers
                        .get("content-length")
                        .and_then(|v| v.parse::<usize>().ok())
                        .unwrap_or(0);
                    assert!(size <= 32);
                    let mut data = vec![0; size];
                    reader.read_exact(&mut data).unwrap();
                    let (code, body): (&str, &[u8]) = if method == "PUT" {
                        assert_eq!(headers["if-none-match"], "*");
                        assert_eq!(data, b"receipt");
                        (status, b"")
                    } else {
                        assert!(!headers.contains_key("if-none-match"));
                        ("200 OK", stored)
                    };
                    write!(
                        stream,
                        "HTTP/1.1 {code}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                        body.len()
                    )
                    .unwrap();
                    stream.write_all(body).unwrap();
                }
            });
            let iota = Iota {
                client: Client::builder()
                    .no_proxy()
                    .timeout(Duration::from_secs(3))
                    .build()
                    .unwrap(),
                base,
                token: "fixture-only".into(),
            };
            let result = iota.put_once("receipt.json", b"receipt");
            server.join().unwrap();
            assert_eq!(result.is_ok(), expected);
        }
    }
    #[test]
    fn key_validation() {
        assert!(!safe_key("../x"));
        assert!(!safe_key("x?y"));
        assert!(safe_key("receipts/test/abc.json"));
    }
}
