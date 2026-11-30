//! The stdio MCP server over the AT-SPI toolbox. The protocol itself (framing, lifecycle, dispatch, error codes) is
//! `conduit-mcp`; this file only feeds it the toolbox's descriptors and runs the one async `tools/call`.

use anyhow::Result;
use conduit_mcp::{call_response, route, CallError, Describe, Routed, ServerInfo, Tool, ToolResult};
use serde_json::{json, Value};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};

use crate::tools::Toolbox;

const SERVER_NAME: &str = "atspi-kbm-mcp";

/// What `initialize` and `tools/list` report: the toolbox's descriptors, read once.
struct Described {
    tools: Vec<Tool>,
}

impl Described {
    fn from_descriptors(descriptors: &Value) -> Self {
        let tools = descriptors
            .as_array()
            .map(|a| a.iter().filter_map(Tool::from_json).collect())
            .unwrap_or_default();
        Self { tools }
    }

    fn knows(&self, name: &str) -> bool {
        self.tools.iter().any(|t| t.name == name)
    }
}

impl Describe for Described {
    fn info(&self) -> ServerInfo {
        ServerInfo::new(SERVER_NAME, env!("CARGO_PKG_VERSION"))
    }

    fn tools(&self) -> Vec<Tool> {
        self.tools.clone()
    }
}

/// A toolbox answer as the protocol core wants it: a name the toolbox does not list never reaches it (a protocol
/// error, not a tool failure), a toolbox error is an internal error, and a result without `content` is reported as one.
fn outcome(known: bool, name: &str, called: Option<Result<Value>>) -> Result<ToolResult, CallError> {
    if !known {
        return Err(CallError::UnknownTool(name.to_string()));
    }
    match called {
        None => Err(CallError::Internal("the toolbox was not called".into())),
        Some(Err(e)) => Err(CallError::Internal(e.to_string())),
        Some(Ok(v)) => ToolResult::from_json(&v).map_err(CallError::Internal),
    }
}

pub struct Server {
    toolbox: Toolbox,
    described: Described,
}

impl Server {
    pub fn new(toolbox: Toolbox) -> Self {
        let described = Described::from_descriptors(&toolbox.descriptors());
        Self { toolbox, described }
    }

    pub async fn run_stdio(self) -> Result<()> {
        let stdin = tokio::io::stdin();
        let mut stdout = tokio::io::stdout();
        let mut reader = BufReader::new(stdin).lines();

        while let Some(line) = reader.next_line().await? {
            if line.trim().is_empty() {
                continue;
            }
            let reply = match route(&self.described, &line) {
                Routed::Silent => continue,
                Routed::Reply(v) => v,
                Routed::Call { id, name, arguments } => {
                    let known = self.described.knows(&name);
                    let called = if known {
                        Some(self.toolbox.call(json!({"name": name, "arguments": arguments})).await)
                    } else {
                        None
                    };
                    call_response(id, outcome(known, &name, called))
                }
            };
            let mut bytes = serde_json::to_vec(&reply)?;
            bytes.push(b'\n');
            stdout.write_all(&bytes).await?;
            stdout.flush().await?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tools::descriptors;
    use anyhow::anyhow;

    fn described() -> Described {
        Described::from_descriptors(&descriptors())
    }

    #[test]
    fn every_toolbox_descriptor_is_adopted_and_nothing_is_lost() {
        let d = described();
        let raw = descriptors();
        let raw = raw.as_array().unwrap();
        assert_eq!(d.tools.len(), raw.len(), "a descriptor that does not convert would vanish from tools/list");
        let Routed::Reply(r) = route(&d, r#"{"jsonrpc":"2.0","id":1,"method":"tools/list"}"#) else { panic!() };
        assert_eq!(r["result"]["tools"].as_array().unwrap(), raw, "tools/list is the toolbox's own list, unchanged");
    }

    #[test]
    fn initialize_names_this_server_and_negotiates_the_protocol_version() {
        let d = described();
        let Routed::Reply(r) = route(&d, r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-03-26"}}"#) else { panic!() };
        assert_eq!(r["result"]["serverInfo"]["name"], SERVER_NAME);
        assert_eq!(r["result"]["protocolVersion"], "2025-03-26");
    }

    #[test]
    fn only_listed_tools_are_known() {
        let d = described();
        assert!(d.knows("get_ui_tree") && d.knows("session_log"));
        assert!(!d.knows("rm_rf") && !d.knows(""));
    }

    #[test]
    fn the_failures_this_server_used_to_flatten_to_minus_32000_now_have_their_own_codes() {
        let d = described();
        let code = |line: &str| match route(&d, line) {
            Routed::Reply(r) => r["error"]["code"].as_i64().unwrap(),
            other => panic!("{other:?}"),
        };
        assert_eq!(code(r#"{"jsonrpc":"2.0","id":1,"method":"nope"}"#), -32601);
        assert_eq!(code("{broken"), -32700, "malformed input is answered, not dropped");
        assert_eq!(code(r#"{"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"arguments":{}}}"#), -32602);
    }

    #[test]
    fn an_unlisted_tool_never_reaches_the_toolbox_and_a_toolbox_failure_is_not_a_tool_result() {
        assert_eq!(outcome(false, "x", None), Err(CallError::UnknownTool("x".into())));
        assert!(matches!(outcome(true, "x", Some(Err(anyhow!("desktop gone")))), Err(CallError::Internal(m)) if m == "desktop gone"));
        let ok = outcome(true, "x", Some(Ok(json!({"content": [{"type": "text", "text": "ok"}], "isError": false})))).unwrap();
        assert!(!ok.is_error);
        let failed = outcome(true, "x", Some(Ok(json!({"content": [], "isError": true})))).unwrap();
        assert!(failed.is_error, "a tool that ran and failed stays a result the model can read");
        assert!(matches!(outcome(true, "x", Some(Ok(json!({"nope": 1})))), Err(CallError::Internal(_))));
    }
}
