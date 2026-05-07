mod protocol;
mod tools;

use anyhow::Result;
use protocol::Server;
use tools::Toolbox;

#[tokio::main]
async fn main() -> Result<()> {
    tracing_subscriber::fmt()
        .with_writer(std::io::stderr)
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("info")),
        )
        .init();

    let toolbox = Toolbox::new().await?;
    Server::new(toolbox).run_stdio().await
}
