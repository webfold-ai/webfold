//! Probe: drive the DEPLOYED webfold-mcp binary as a subprocess (stdio) to fetch an SRP page.
//! The deployed binary's fetch holds its own stealth/cookie state and returns full listings
//! where my hand-rolled chrome_srp gets Akamai-walled. This is the acquisition shortcut.

use std::io::Write;

fn main() {
    let url = "https://www.ebay.com.au/sch/i.html?_nkw=minisforum+ms-01";
    // minimal MCP handshake + one tools/call fetch_json
    let reqs = [
        r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2024-11-05","capabilities":{},"clientInfo":{"name":"probe","version":"1"}}}"#,
        r#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#,
        &format!("{{\"jsonrpc\":\"2.0\",\"id\":2,\"method\":\"tools/call\",\"params\":{{\"name\":\"webfold_fetch_json\",\"arguments\":{{\"url\":\"{url}\"}}}}}}"),
    ];
    let mut child = std::process::Command::new(
        std::env::var("WEBFOLD_MCP_BIN").unwrap_or_else(|_| "webfold-mcp".into()),
    )
    .stdin(std::process::Stdio::piped())
    .stdout(std::process::Stdio::piped())
    .spawn()
    .expect("spawn webfold-mcp");
    let mut stdin = child.stdin.take().unwrap();
    for r in reqs {
        writeln!(stdin, "{r}").unwrap();
    }
    drop(stdin);
    let mut out = String::new();
    use std::io::Read;
    child
        .stdout
        .as_mut()
        .unwrap()
        .read_to_string(&mut out)
        .unwrap();
    let _ = child.wait();
    // the last line holds the tools/call response
    let resp = out.lines().last().unwrap_or(&out);
    if resp.contains("itemSummaries") || resp.contains("markdown") {
        println!(
            "MCP fetch OK — response contains listing data ({} bytes)",
            resp.len()
        );
        let itms = resp.matches("ebay.com.au/itm/").count();
        println!("...contains {} itm urls", itms);
    } else {
        println!(
            "resp (first 300): {}",
            resp.chars().take(300).collect::<String>()
        );
    }
}
