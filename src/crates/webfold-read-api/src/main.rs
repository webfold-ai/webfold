use std::{sync::Arc, time::Duration};
use tokio::{net::TcpListener, sync::Semaphore};
async fn run() -> Result<(), String> {
    let a = std::env::args().collect::<Vec<_>>();
    if matches!(
        a.get(1).map(String::as_str),
        Some("--child-read" | "--child-audit")
    ) && a.len() == 3
    {
        let r = webfold_read_api::read_public(&a[2], a[1] == "--child-audit")
            .await
            .map_err(str::to_owned)?;
        println!("{}", serde_json::to_string(&r).map_err(|e| e.to_string())?);
        return Ok(());
    }
    if a.len() != 1 {
        return Err("invalid mode".into());
    }
    if std::env::var("WEBFOLD_NATIVE_READ_MODE").as_deref() != Ok("operator-exact-homepage") {
        return Err("native read service is disabled".into());
    }
    let secret =
        std::env::var("WEBFOLD_NATIVE_READ_TOKEN").map_err(|_| "missing dedicated token")?;
    let targets = serde_json::from_str::<Vec<String>>(
        &std::env::var("WEBFOLD_NATIVE_READ_TARGETS")
            .map_err(|_| "missing explicit target list")?,
    )
    .map_err(|_| "invalid target list")?;
    let app = webfold_read_api::production_router(
        webfold_read_api::Config::new(&secret, targets).map_err(str::to_owned)?,
    );
    // Loopback only; a private authenticated ingress may relay to it. No public bind flag.
    let port = std::env::var("WEBFOLD_NATIVE_READ_PORT")
        .unwrap_or_else(|_| "8789".into())
        .parse::<u16>()
        .map_err(|_| "invalid port")?;
    if port == 0 {
        return Err("invalid port".into());
    }
    let listener = TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, port))
        .await
        .map_err(|e| e.to_string())?;
    let slots = Arc::new(Semaphore::new(16));
    let limits = servelet_h1::RequestLimits {
        max_request_line_bytes: 1024,
        max_header_bytes: 8192,
        max_header_count: 32,
        max_body_bytes: webfold_read_api::REQUEST_CAP,
        read_timeout: Duration::from_secs(5),
    };
    eprintln!("native read private loopback listening");
    loop {
        let (stream, peer) = listener.accept().await.map_err(|e| e.to_string())?;
        let Ok(permit) = slots.clone().try_acquire_owned() else {
            drop(stream);
            continue;
        };
        let app = app.clone();
        tokio::spawn(async move {
            let _permit = permit;
            let _ = tokio::time::timeout(
                Duration::from_secs(24),
                servelet_h1::serve_connection_with_limits(stream, app, Some(peer), limits),
            )
            .await;
        });
    }
}
#[tokio::main]
async fn main() {
    if let Err(e) = run().await {
        eprintln!("native read: {e}");
        std::process::exit(2)
    }
}
