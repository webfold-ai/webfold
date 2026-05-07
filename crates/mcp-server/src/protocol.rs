use anyhow::Result;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};

use crate::tools::Toolbox;

const PROTOCOL_VERSION: &str = "2025-06-18";
const SERVER_NAME: &str = "atspi-kbm-mcp";

#[derive(Debug, Deserialize)]
struct Request {
    jsonrpc: String,
    id: Option<Value>,
    method: String,
    #[serde(default)]
    params: Value,
}

#[derive(Debug, Serialize)]
struct Response {
    jsonrpc: &'static str,
    id: Value,
    #[serde(skip_serializing_if = "Option::is_none")]
    result: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    error: Option<RpcError>,
}

#[derive(Debug, Serialize)]
struct RpcError {
    code: i32,
    message: String,
}

pub struct Server {
    toolbox: Toolbox,
}

impl Server {
    pub fn new(toolbox: Toolbox) -> Self {
        Self { toolbox }
    }

    pub async fn run_stdio(mut self) -> Result<()> {
        let stdin = tokio::io::stdin();
        let mut stdout = tokio::io::stdout();
        let mut reader = BufReader::new(stdin).lines();

        while let Some(line) = reader.next_line().await? {
            if line.trim().is_empty() {
                continue;
            }

            let req: Request = match serde_json::from_str(&line) {
                Ok(r) => r,
                Err(e) => {
                    tracing::warn!(error = %e, "ignoring malformed request");
                    continue;
                }
            };

            if req.jsonrpc != "2.0" {
                continue;
            }

            let is_notification = req.id.is_none();
            let id = req.id.clone().unwrap_or(Value::Null);
            let response = self.dispatch(req).await;

            if is_notification {
                continue;
            }

            let payload = match response {
                Ok(result) => Response {
                    jsonrpc: "2.0",
                    id,
                    result: Some(result),
                    error: None,
                },
                Err(e) => Response {
                    jsonrpc: "2.0",
                    id,
                    result: None,
                    error: Some(RpcError { code: -32000, message: e.to_string() }),
                },
            };

            let mut bytes = serde_json::to_vec(&payload)?;
            bytes.push(b'\n');
            stdout.write_all(&bytes).await?;
            stdout.flush().await?;
        }

        Ok(())
    }

    async fn dispatch(&mut self, req: Request) -> Result<Value> {
        match req.method.as_str() {
            "initialize" => Ok(json!({
                "protocolVersion": PROTOCOL_VERSION,
                "capabilities": { "tools": {} },
                "serverInfo": { "name": SERVER_NAME, "version": env!("CARGO_PKG_VERSION") }
            })),
            "tools/list" => Ok(json!({ "tools": self.toolbox.descriptors() })),
            "tools/call" => self.toolbox.call(req.params).await,
            "ping" => Ok(json!({})),
            other => anyhow::bail!("method not found: {other}"),
        }
    }
}
