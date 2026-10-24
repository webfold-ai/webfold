use anyhow::Result;
use mcp_server::protocol::Server;
use mcp_server::tools::{BusBinding, Toolbox};

/// Set to an accessibility bus address (a sandbox Computer's `a11y_address`) to serve that bus
/// read-only instead of the local desktop. Acting on a Computer needs the Computer's takeover
/// arbiter, which lives in the process that owns the Computer: embed `Toolbox::for_bus` there.
const COMPUTER_BUS_ENV: &str = "ATSPI_COMPUTER_A11Y_ADDRESS";

#[tokio::main]
async fn main() -> Result<()> {
    tracing_subscriber::fmt()
        .with_writer(std::io::stderr)
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("info")),
        )
        .init();

    let toolbox = match std::env::var(COMPUTER_BUS_ENV) {
        Ok(address) if !address.is_empty() => {
            Toolbox::for_bus(BusBinding {
                label: "computer".to_string(),
                address,
                method_timeout: std::time::Duration::from_secs(5),
                gate: None,
                actuator: None,
            })
            .await?
        }
        _ => Toolbox::new().await?,
    };
    Server::new(toolbox).run_stdio().await
}
