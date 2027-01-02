//! Versioned case designs and a local, replayable browser-to-claim evaluation.
//! Catalogue membership is never a passing result.
use crate::promotion::digest;
use serde_json::{json, Value};
mod lexbench;
mod score;
pub use lexbench::lexbench;
pub use score::{diff, score};

const CASES: &str = include_str!("catalogue.jsonl");
const MENU: &str = "Soup | Small | AUD 8.00 | available\nSoup | Large | AUD 12.50 | available\nPie | Large | AUD 12.50 | sold out";
const FIXTURE: &str = include_str!("menu.html");

pub fn catalogue(operation: &str, query: &str) -> Result<Vec<Value>, String> {
    let query = query.to_lowercase();
    if !matches!(operation, "search" | "show" | "gaps") {
        return Err("expected search, show or gaps".into());
    }
    let mut rows = Vec::new();
    for line in CASES.lines() {
        let row: Value = serde_json::from_str(line).map_err(|e| e.to_string())?;
        let matched = match operation {
            "show" => row["id"]
                .as_str()
                .is_some_and(|s| s.eq_ignore_ascii_case(&query)),
            "gaps" => {
                row["status"] == "design"
                    && (query.is_empty()
                        || row["family"]
                            .as_str()
                            .is_some_and(|s| s.eq_ignore_ascii_case(&query)))
            }
            _ => query
                .split_whitespace()
                .all(|term| line.to_lowercase().contains(term)),
        };
        if matched {
            rows.push(row)
        }
    }
    if operation == "show" && rows.is_empty() {
        return Err("unknown case ID".into());
    }
    Ok(rows)
}

fn extract(text: &str) -> Result<Value, String> {
    let parts: Vec<_> = text.split('|').map(str::trim).collect();
    let [item, variant, price, status] = parts.as_slice() else {
        return Err("extraction: incomplete row".into());
    };
    let (currency, amount) = price.split_once(' ').ok_or("missing currency")?;
    let (major, minor) = amount.split_once('.').ok_or("missing minor units")?;
    if minor.len() != 2
        || !minor.bytes().all(|c| c.is_ascii_digit())
        || !major.bytes().all(|c| c.is_ascii_digit())
    {
        return Err("invalid price".into());
    }
    let amount = format!("{major}{minor}")
        .parse::<u64>()
        .map_err(|_| "invalid amount")?;
    let available = match *status {
        "available" => true,
        "sold out" => false,
        _ => return Err("unknown availability".into()),
    };
    Ok(
        json!({"item":item,"variant":variant,"price_minor":amount,"currency":currency,"available":available}),
    )
}

fn read_row(html: &str, url: &str) -> Result<String, String> {
    let (doc, deep) = crate::headless::build_dom_tree_checked(html, url);
    if deep {
        return Err("document truncated".into());
    }
    let rows = crate::css::select_all(&doc, "#large-soup");
    if rows.len() != 1 {
        return Err("grounding: missing or ambiguous row".into());
    }
    Ok(doc.inner_text(rows[0]).trim().to_owned())
}

/// Recompute the projection, retaining the identity of the fixture revision.
/// Neither the stored answer nor a matching price in another row is an oracle.
pub fn replay(receipt: &Value) -> Result<Value, String> {
    let html = receipt["html"].as_str().ok_or("missing DOM")?;
    let url = receipt["source"].as_str().ok_or("missing source")?;
    if receipt["schema"] != "webfold.menu-eval.v1"
        || receipt["fixture"] != digest(FIXTURE.as_bytes())
        || receipt["menu"] != digest(MENU.as_bytes())
        || receipt["catalogue"] != digest(CASES.as_bytes())
        || receipt["revision"] != 2
        || receipt["row"] != "#large-soup"
        || receipt["digest"] != digest(html.as_bytes())
        || receipt["capture"] != digest(format!("{url}\n2\n{html}").as_bytes())
    {
        return Err("replay: capture or version mismatch".into());
    }
    let quote = read_row(html, url)?;
    let claim = extract(&quote)?;
    if quote != "Soup | Large | AUD 12.50 | available"
        || receipt["quote"] != quote
        || claim
            != json!({"item":"Soup","variant":"Large","currency":"AUD","price_minor":1250,"available":true})
        || receipt["claim"] != claim
    {
        return Err("citation: mismatched variant, price, availability or quote".into());
    }
    Ok(claim)
}

/// A controlled page and its own single-use fixture server. No external inputs.
pub async fn run_menu() -> Result<Value, String> {
    use crate::cdp::{Interaction, LivePage};
    use std::io::{Read, Write};
    use std::sync::{
        atomic::{AtomicUsize, Ordering},
        Arc,
    };
    let listener = std::net::TcpListener::bind("127.0.0.1:0").map_err(|e| e.to_string())?;
    listener.set_nonblocking(true).map_err(|e| e.to_string())?;
    let url = format!(
        "http://{}/",
        listener.local_addr().map_err(|e| e.to_string())?
    );
    let requests = Arc::new(AtomicUsize::new(0));
    let count = requests.clone();
    let (stop, rx) = std::sync::mpsc::channel::<()>();
    let server = std::thread::spawn(move || {
        while matches!(rx.try_recv(), Err(std::sync::mpsc::TryRecvError::Empty)) {
            let Ok((mut stream, _)) = listener.accept() else {
                std::thread::sleep(std::time::Duration::from_millis(3));
                continue;
            };
            let _ = stream.set_read_timeout(Some(std::time::Duration::from_secs(1)));
            let mut buf = [0; 4096];
            let Ok(n) = stream.read(&mut buf) else {
                continue;
            };
            let (kind, body) = if buf[..n].starts_with(b"GET /menu ") {
                count.fetch_add(1, Ordering::SeqCst);
                ("text/plain", MENU)
            } else if buf[..n].starts_with(b"GET / ") {
                ("text/html", FIXTURE)
            } else {
                continue;
            };
            let _=write!(stream,"HTTP/1.1 200 OK\r\nContent-Type: {kind}; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",body.len());
        }
    });
    let mut page = LivePage::open(&url, false)
        .await
        .map_err(|e| format!("reachability: {e}"))?;
    page.wait_visible("#ready", 5000)
        .await
        .map_err(|e| format!("rendering: {e}"))?;
    let before = page.observe(0).await?;
    if before.status != 200 || !before.markdown.contains("Dinner menu") {
        return Err("readability: shell".into());
    }
    page.interact(Interaction::ClickElement {
        selector: "#go".into(),
    })
    .await
    .map_err(|e| format!("interaction: {e}"))?;
    page.wait_visible("#large-soup", 3000).await?;
    let after = page.observe(0).await?;
    drop(stop);
    server.join().map_err(|_| "fixture failed")?;
    if requests.load(Ordering::SeqCst) != 1 || after.final_url != url || after.status != 200 {
        return Err("unexpected acquisition".into());
    }
    let quote = read_row(&after.html, &url)?;
    if !after.markdown.contains(&quote) {
        return Err("readability: lost row".into());
    }
    let receipt = json!({"schema":"webfold.menu-eval.v1","cases":["WF-004","WF-023","WF-029"],
        "source":url,"captured_at":chrono::Utc::now().to_rfc3339(),"row":"#large-soup","revision":2,
        "fixture":digest(FIXTURE.as_bytes()),"menu":digest(MENU.as_bytes()),"catalogue":digest(CASES.as_bytes()),
        "parent":digest(before.html.as_bytes()),"capture":digest(format!("{url}\n2\n{}",after.html).as_bytes()),
        "html":after.html,"digest":digest(after.html.as_bytes()),"quote":quote,"claim":extract(&quote)?});
    replay(&receipt)?;
    Ok(receipt)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn registry_and_money() {
        let all = catalogue("search", "").unwrap();
        assert_eq!(all.len(), 32);
        assert_eq!(all.iter().filter(|r| r["priority"] == "P0").count(), 19);
        for i in 1..=32 {
            assert_eq!(catalogue("show", &format!("WF-{i:03}")).unwrap().len(), 1);
        }
        assert_eq!(
            extract("Soup | Large | AUD 12.50 | available").unwrap()["price_minor"],
            1250
        );
        assert!(extract("Soup | Large | AUD 12.5 | available").is_err());
    }
}

/// Inline, offline operations shared by the operator API and MCP. No caller paths.
pub fn inline(args: &Value) -> Result<Value, String> {
    let field = |key: &str| args[key].as_str().ok_or_else(|| format!("missing {key}"));
    let op = field("operation")?;
    match op {
        "score" => score(field("left")?, field("right")?).map(Value::Array),
        "diff" => diff(field("left")?, field("right")?).map(Value::Array),
        "replay" | "cite" => {
            let v = &args["receipt"];
            let claim = replay(v)?;
            Ok(if op == "cite" {
                json!({"claim":claim,"source":v["source"],"capture":v["capture"],"row":v["row"],"quote":v["quote"]})
            } else {
                claim
            })
        }
        _ => catalogue(op, args["query"].as_str().unwrap_or("")).map(Value::Array),
    }
}
