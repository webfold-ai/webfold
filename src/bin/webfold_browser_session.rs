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
    Click { x: u16, y: u16 },
    Close,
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
    let mut page: Option<LivePage> = None;
    let mut input = io::stdin().lock();
    for _ in 0..128 {
        let mut line = String::new();
        if input
            .by_ref()
            .take(1025)
            .read_line(&mut line)
            .map_err(|_| "read")?
            == 0
        {
            return Ok(());
        }
        if line.len() > 1024 || !line.ends_with('\n') {
            return Err("invalid frame".into());
        }
        match serde_json::from_str(&line).map_err(|_| "invalid action")? {
            Action::Open if page.is_none() => page = Some(LivePage::open(&origin, false).await?),
            Action::Open => return Err("duplicate open".into()),
            Action::Click { x, y } => page.as_mut().ok_or("no page")?.click(x, y).await?,
            Action::Observe => {}
            Action::Close => return Ok(()),
        }
        let result = page.as_mut().ok_or("no page")?.observe(350).await?;
        if !result.final_url.starts_with(&origin) || !(200..300).contains(&result.status) {
            return Err("unqualified origin or status".into());
        }
        let mut markdown = result.markdown;
        let truncated = markdown.len() > 12000;
        if truncated {
            markdown.truncate(markdown.floor_char_boundary(12000));
        }
        let out =
            json!({"domain":host,"status":result.status,"markdown":markdown,"truncated":truncated});
        writeln!(io::stdout().lock(), "{out}").map_err(|_| "write")?;
    }
    Ok(())
}
