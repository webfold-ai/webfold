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
    Attach {
        session: String,
        resume: bool,
    },
    Login,
    Detach,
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
    let mut binding = None;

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
        let mut authenticated = false;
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
            Action::Attach { session, resume } if page.is_none() => {
                // A trusted Cubicle supervisor grants this worker a private volume
                // for exactly one approved binding. No caller-supplied path or seed.
                if session.len() != 24
                    || !session.bytes().all(|b| b.is_ascii_hexdigit())
                    || std::env::var("WEBFOLD_VIEW_SESSION").as_deref() != Ok(session.as_str())
                    || std::env::var("WEBFOLD_VIEW_HOST").as_deref() != Ok(host)
                    || std::env::var_os("WEBFOLD_PROFILE_SEED_FILE").is_none()
                {
                    return Err("unbound sandbox".into());
                }
                let dir = std::env::var_os("WEBFOLD_PROFILE_DIR")
                    .map(std::path::PathBuf::from)
                    .filter(|p| p.is_absolute())
                    .ok_or("missing sandbox profile")?;
                let profile = std::sync::Arc::new(webfold::profile::Profile::open(&dir)?);
                let marker = dir.join("view-binding-v1");
                if marker
                    .with_extension("closed")
                    .try_exists()
                    .map_err(|_| "profile unavailable")?
                {
                    return Err("profile closed".into());
                }
                let identity = format!("{session}\n{host}\n");
                if resume {
                    if std::fs::read_to_string(&marker).ok().as_deref() != Some(identity.as_str()) {
                        return Err("profile unavailable".into());
                    }
                } else {
                    if !profile.cookies().is_empty()
                        || !profile.local_storage().is_empty()
                        || !profile.service_workers().is_empty()
                    {
                        return Err("profile already populated".into());
                    }
                    let mut file =
                        std::fs::File::create_new(&marker).map_err(|_| "profile already bound")?;
                    file.write_all(identity.as_bytes())
                        .and_then(|_| file.sync_all())
                        .map_err(|_| "binding failed")?;
                }
                binding = Some(marker);
                page = Some(LivePage::open_with_profile(origin, false, Some(profile)).await?);
            }
            Action::Attach { .. } => return Err("duplicate attach".into()),
            Action::Login => {
                if binding.is_none() {
                    return Err("sandbox approval required".into());
                }
                #[cfg(feature = "secrets")]
                {
                    let name =
                        std::env::var("WEBFOLD_VIEW_LOGIN").map_err(|_| "login not provisioned")?;
                    let current = page.as_mut().ok_or("no page")?;
                    let result = current.login_here(&name, None).await?;
                    if result["state"] != "authenticated" || result["evidence"]["check"] != "passed"
                    {
                        return Err("login requires human review".into());
                    }
                    authenticated = true;
                }
                #[cfg(not(feature = "secrets"))]
                return Err("login unavailable".into());
            }
            Action::Detach | Action::Close if binding.is_some() => {
                let closing = matches!(action, Action::Close);
                if closing {
                    let path = binding.take().ok_or("no binding")?;
                    std::fs::rename(&path, path.with_extension("closed"))
                        .map_err(|_| "close failed")?;
                }
                drop(page.take());
                writeln!(
                    output,
                    "{}",
                    json!({"domain":host,"closed":closing,"detached":!closing})
                )
                .map_err(|_| "write")?;
                output.flush().map_err(|_| "flush")?;
                return Ok(());
            }
            Action::Detach => return Err("no binding".into()),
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
        if binding.is_some() {
            page.as_mut().ok_or("no page")?.checkpoint_profile().await?;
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
        if authenticated {
            out["login"] = json!("verified");
        }
        if binding.is_some() {
            out["profile"] = json!("bound");
        }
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
        output.flush().map_err(|_| "flush")?;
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

    #[test]
    #[cfg(feature = "secrets")]
    fn registrations_are_sealed_and_exclusive() {
        use webfold::profile::Profile;
        let dir = std::env::temp_dir().join(format!(
            "view-reg-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let seed = Some(vec![9; 32]);
        let profile = Profile::open_with_seed(&dir, seed.clone()).unwrap();
        let entries = vec![("https://fixture.example/".into(), "fixture-script".into())];
        profile.store_service_workers(entries.clone()).unwrap();
        assert!(Profile::open_with_seed(&dir, seed.clone()).is_err());
        drop(profile);
        let body = std::fs::read_to_string(dir.join("serviceworkers.json")).unwrap();
        assert!(!body.contains("fixture"));
        assert!(Profile::open_with_seed(&dir, None).is_err());
        assert!(Profile::open_with_seed(&dir, Some(vec![8; 32])).is_err());
        assert_eq!(
            Profile::open_with_seed(&dir, seed)
                .unwrap()
                .service_workers(),
            entries
        );
        std::fs::remove_dir_all(dir).unwrap();
    }
}
