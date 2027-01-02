//! Test-only isolated process for the SaaS contract fixture. Serves only a
//! fixed document generated here. Never configure this example in production.
#[path = "../src/bin/webfold_browser_session.rs"]
#[allow(dead_code)]
mod worker;
use std::io::{self, Read, Write};
use webfold::fetch::hop_guard::{set_destination_policy, DestinationPolicy};

#[tokio::main(flavor = "current_thread")]
async fn main() -> Result<(), String> {
    if std::env::args().nth(1).as_deref() != Some("view.example.com") {
        return Err("fixture host required".into());
    }
    set_destination_policy(DestinationPolicy { loopback: true });
    // Only the contract example can use the owned loopback login fixture.
    if let Ok(port) = std::env::var("VIEW_FIXTURE_PORT") {
        let port = port.parse::<u16>().map_err(|_| "bad fixture port")?;
        return worker::drive(
            "view.example.com",
            &format!("http://127.0.0.1:{port}/"),
            io::stdin().lock(),
            io::stdout().lock(),
        )
        .await;
    }
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let origin = format!("http://{}/", listener.local_addr().unwrap());
    std::thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        let mut buf = [0; 4096];
        assert!(stream.read(&mut buf).unwrap() > 0);
        let body = r#"<!doctype html><html lang="en"><title>Native View</title>
        <style>#bar{display:flex;justify-content:flex-end;width:320px}</style>
        <div id="bar"><button id="go">Open</button></div><p id="out">Waiting</p>
        <script>setTimeout(function(){
          document.getElementById('go').addEventListener('click',function(){
            document.getElementById('ready').textContent='Verified'
          });document.getElementById('out').id='ready'
        },600)</script></html>"#;
        write!(stream,"HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",body.len()).unwrap();
    });
    worker::drive(
        "view.example.com",
        &origin,
        io::stdin().lock(),
        io::stdout().lock(),
    )
    .await
}
