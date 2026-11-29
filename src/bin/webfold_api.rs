//! Self-hostable data plane. Cloud billing/provisioning is not linked or required.
use std::sync::Arc;
use webfold::{
    fetch::native::NativeFetcher,
    iotadb::{IotadbClient, PostingClient},
    search::service::{host::HostService, http, meta},
};
fn required(name: &str) -> Result<String, String> {
    std::env::var(name)
        .ok()
        .filter(|v| !v.trim().is_empty())
        .ok_or_else(|| format!("{name} is required"))
}
#[tokio::main]
async fn main() {
    if let Err(e) = run().await {
        eprintln!("webfold-api: {e}");
        std::process::exit(1);
    }
}
async fn run() -> Result<(), String> {
    let token = required("WEBFOLD_API_TOKEN")?;
    let service = Arc::new(
        HostService::new(
            Arc::new(NativeFetcher::new()),
            Arc::new(
                PostingClient::new(required("IOTADB_HTTP_ADDR")?)
                    .with_key_from_env()
                    .map_err(|e| e.to_string())?,
            ),
            Arc::new(
                IotadbClient::new(required("IOTADB_RESP_ADDR")?)
                    .with_key_from_env()
                    .map_err(|e| e.to_string())?,
            ),
            std::env::var("WEBFOLD_SCOPE").unwrap_or_else(|_| "selfhost".into()),
            meta::configured_engines(),
            &std::env::var("WEBFOLD_SEARCH_FAMILY_WEIGHTS").unwrap_or_default(),
        )
        .map_err(|e| e.to_string())?,
    );
    let router = http::router(service.clone(), token)?;
    service
        .ready()
        .await
        .map_err(|_| "iotadb is unavailable; refusing startup".to_string())?;
    let addr = std::env::var("WEBFOLD_LISTEN").unwrap_or_else(|_| "127.0.0.1:8080".into());
    eprintln!("webfold-api listening on {addr}");
    webfold::router::serve(addr, router).await
}
