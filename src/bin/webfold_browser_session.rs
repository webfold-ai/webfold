//! One disposable process per authenticated session. Only an isolated operator
//! launcher may expose this stdio protocol to the hosted API.
use serde::Deserialize;
use serde_json::json;
use std::io::{self, BufRead, Read, Write};
use webfold::cdp::LivePage;

#[derive(Deserialize)]
#[serde(tag = "action", rename_all = "snake_case", deny_unknown_fields)]
enum Action {
    Open,
    Observe,
    Audit,
    Render {
        path: String,
    },
    Close,
    #[serde(untagged)]
    Interact(webfold::cdp::Interaction),
}

#[tokio::main(flavor = "current_thread")]
async fn main() -> Result<(), String> {
    let host = std::env::args().nth(1).ok_or("missing host")?;
    if !host.contains('.')
        || host.len() > 253
        || !host
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || b".-".contains(&c))
    {
        return Err("invalid host".into());
    }
    let origin = format!("https://{host}/");
    drive(&host, &origin, io::stdin().lock(), io::stdout().lock()).await
}

pub(crate) async fn drive(
    host: &str,
    origin: &str,
    mut input: impl BufRead,
    mut output: impl Write,
) -> Result<(), String> {
    let mut page: Option<LivePage> = None;
    for _ in 0..128 {
        let mut line = String::new();
        if input
            .by_ref()
            .take(4097)
            .read_line(&mut line)
            .map_err(|_| "read")?
            == 0
        {
            return Ok(());
        }
        if line.len() > 4096 || !line.ends_with('\n') {
            return Err("invalid frame".into());
        }
        let action: Action = serde_json::from_str(&line).map_err(|_| "invalid action")?;
        let audit = matches!(action, Action::Audit);
        let once = matches!(action, Action::Render { .. });
        let mut payload = serde_json::Value::Null;
        match action {
            Action::Render { path } => {
                if page.is_some()
                    || !path.starts_with('/')
                    || path.starts_with("//")
                    || path.contains('\\')
                    || path.chars().any(char::is_control)
                {
                    return Err("invalid render path".into());
                }
                let url = format!("https://{host}{path}");
                page = Some(LivePage::open(&url, false).await?);
            }
            Action::Open if page.is_none() => page = Some(LivePage::open(origin, false).await?),
            Action::Open => return Err("duplicate open".into()),
            Action::Interact(op) => {
                payload = page.as_mut().ok_or("no page")?.interact(op).await?;
            }
            Action::Observe | Action::Audit => {}
            Action::Close => return Ok(()),
        }
        let result = page.as_mut().ok_or("no page")?.observe(350).await?;
        if !result.final_url.starts_with(origin) || !(200..300).contains(&result.status) {
            return Err("unqualified origin or status".into());
        }
        let mut markdown = result.markdown;
        let truncated = markdown.len() > 12000;
        if truncated {
            let mut end = 12000;
            while !markdown.is_char_boundary(end) {
                end -= 1;
            }
            markdown.truncate(end);
        }
        let mut out =
            json!({"domain":host,"status":result.status,"markdown":markdown,"truncated":truncated});
        if let Some(data) = payload["data"].as_str() {
            if data.len() > 64000 {
                return Err("screenshot exceeds inline limit".into());
            }
            out["png_base64"] = json!(data);
        }
        if audit {
            out["accessibility"] = page.as_ref().ok_or("no page")?.accessibility().await?;
        }
        writeln!(output, "{out}").map_err(|_| "write")?;
        if once {
            return Ok(());
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[tokio::test]
    async fn hosted_frames_reuse_the_rendered_target() {
        use webfold::fetch::hop_guard::{set_destination_policy, DestinationPolicy};
        set_destination_policy(DestinationPolicy { loopback: true });
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let origin = format!("http://{}/", listener.local_addr().unwrap());
        let server = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut buf = [0; 4096];
            assert!(stream.read(&mut buf).unwrap() > 0);
            let body = r#"<!doctype html><button id="go">Open</button><p id="out">Waiting</p>
                <script>document.getElementById('go').addEventListener('click',function(){
                document.getElementById('out').textContent='Verified'})</script>"#;
            write!(stream,"HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",body.len()).unwrap();
        });
        let frames = br##"{"action":"open"}
{"action":"wait","selector":"#go","timeout_ms":3000}
{"action":"click_element","selector":"#go"}
{"action":"observe"}
{"action":"audit"}
{"action":"close"}
"##;
        let mut output = vec![];
        drive("fixture.test", &origin, &frames[..], &mut output)
            .await
            .unwrap();
        server.join().unwrap();
        let rows: Vec<serde_json::Value> = std::str::from_utf8(&output)
            .unwrap()
            .lines()
            .map(|v| serde_json::from_str(v).unwrap())
            .collect();
        assert_eq!(rows.len(), 5);
        assert!(rows[0]["markdown"].as_str().unwrap().contains("Waiting"));
        for row in &rows[2..] {
            assert!(row["markdown"].as_str().unwrap().contains("Verified"));
        }
        assert!(!rows[4]["accessibility"].is_null());
    }
}
