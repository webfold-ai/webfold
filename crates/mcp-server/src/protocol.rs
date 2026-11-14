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
                    error: Some(RpcError {
                        code: -32000,
                        message: e.to_string(),
                    }),
                },
            };

            let mut bytes = serde_json::to_vec(&payload)?;
            bytes.push(b'\n');
            stdout.write_all(&bytes).await?;
            stdout.flush().await?;
        }

        Ok(())
    }

    /// Dispatch one transport-framed JSON-RPC message using the same tools as stdio.
    /// Notifications produce no response; transport owners enforce message size and authority.
    pub async fn handle_json(&mut self, message: Value) -> Result<Option<Value>> {
        let req: Request = serde_json::from_value(message)?;
        if req.jsonrpc != "2.0" {
            anyhow::bail!("jsonrpc must be 2.0");
        }
        let Some(id) = req.id.clone() else {
            // Initialized notifications do not invoke tools or create side effects.
            return Ok(None);
        };
        let payload = match self.dispatch(req).await {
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
                error: Some(RpcError {
                    code: -32000,
                    message: e.to_string(),
                }),
            },
        };
        Ok(Some(serde_json::to_value(payload)?))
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn request_parses_with_explicit_params() {
        let line = r#"{"jsonrpc":"2.0","id":1,"method":"tools/list","params":{}}"#;
        let req: Request = serde_json::from_str(line).unwrap();
        assert_eq!(req.jsonrpc, "2.0");
        assert_eq!(req.method, "tools/list");
        assert_eq!(req.id, Some(json!(1)));
    }

    #[test]
    fn request_treats_missing_params_as_null() {
        let line = r#"{"jsonrpc":"2.0","id":"abc","method":"ping"}"#;
        let req: Request = serde_json::from_str(line).unwrap();
        assert!(req.params.is_null());
    }

    #[test]
    fn notification_has_no_id() {
        let line = r#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#;
        let req: Request = serde_json::from_str(line).unwrap();
        assert!(req.id.is_none());
    }

    #[test]
    fn response_omits_error_when_result_present() {
        let r = Response {
            jsonrpc: "2.0",
            id: json!(1),
            result: Some(json!({"ok": true})),
            error: None,
        };
        let s = serde_json::to_string(&r).unwrap();
        assert!(s.contains("\"result\""));
        assert!(!s.contains("\"error\""));
    }
}
