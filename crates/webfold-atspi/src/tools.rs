//! Host-owned AT-SPI tools. The caller supplies a per-Computer bus and takeover gate.
//! No bus, allowlist or authority can be selected through tool arguments.
use crate::{ActGate, ActRequest, AuditJournal, DesktopSession, WireError};
use serde_json::{json, Value};
use std::{sync::Arc, time::Duration};

pub struct DesktopTools {
    session: DesktopSession,
    observed: bool,
}

fn validate(address: &str, apps: &[String]) -> Result<(), &'static str> {
    if !address.starts_with("unix:path=/") || address.contains([',', ';', '%', '\0']) {
        return Err("expected one private Unix bus path");
    }
    if apps.is_empty() || apps.iter().any(|s| s.trim().is_empty()) {
        return Err("missing application scope");
    }
    Ok(())
}

pub fn definitions() -> Value {
    json!([
        {"name":"desktop_observe","description":"Read the bound desktop accessibility tree and current action offers.",
         "inputSchema":{"type":"object","properties":{},"additionalProperties":false}},
        {"name":"desktop_act","description":"Use one current offer. On any error observe again before deciding whether to retry.",
         "inputSchema":{"type":"object","additionalProperties":false,
         "required":["session_id","revision","handle","action"],"properties":{
          "session_id":{"type":"string"},"revision":{"type":"integer","minimum":1},
          "handle":{"type":"string"},"action":{"type":"object","required":["kind"],
          "properties":{"kind":{"type":"string"},"data":{},"verify":{"type":"string"}}}}}}
    ])
}

fn parse(args: Value) -> Result<ActRequest, &'static str> {
    if args.as_object().map(|obj| obj.len()) != Some(4) {
        return Err("invalid action fields");
    }
    let req: ActRequest = serde_json::from_value(args).map_err(|_| "invalid action")?;
    req.validate_data().map_err(|_| "invalid action data")?;
    Ok(req)
}

impl DesktopTools {
    pub async fn bind(
        address: &str,
        apps: Vec<String>,
        gate: Arc<dyn ActGate>,
        journal: AuditJournal,
    ) -> Result<Self, &'static str> {
        validate(address, &apps)?;
        let session = tokio::time::timeout(
            Duration::from_secs(4),
            DesktopSession::connect_address(address, Duration::from_secs(2), apps, 8, false),
        )
        .await
        .map_err(|_| "desktop connection timed out")?
        .map_err(|_| "desktop unavailable")?
        .with_gate(gate)
        .with_journal(journal);
        Ok(Self {
            session,
            observed: false,
        })
    }

    /// The host owns this instance for one authorised session. Drop it on revocation.
    pub async fn call(&mut self, name: &str, args: Value) -> Result<Value, Value> {
        match name {
            "desktop_observe" if args == json!({}) => {
                self.observed = false;
                let observation =
                    tokio::time::timeout(Duration::from_secs(8), self.session.observe())
                        .await
                        .map_err(|_| json!("observation timed out"))?
                        .map_err(|_| json!("desktop unavailable"))?;
                self.observed = true;
                Ok(json!(observation))
            }
            "desktop_act" if self.observed => {
                let req = parse(args).map_err(Value::from)?;
                self.observed = false;
                let response = self
                    .session
                    .act_with_wallclock(&req, None, Duration::from_secs(8))
                    .await
                    .map_err(|e| json!(WireError::from(&e)))?;
                self.observed = true;
                Ok(json!(response))
            }
            "desktop_act" => Err(json!("observe first")),
            _ => Err(json!("unknown tool or invalid arguments")),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn host_selects_one_local_bus_and_nonempty_scope() {
        let apps = vec!["Fixture".into()];
        for bad in [
            "",
            "unix:abstract=x",
            "tcp:host=x",
            "unix:path=/a;unix:path=/b",
            "unix:path=/a,guid=b",
        ] {
            assert!(validate(bad, &apps).is_err());
        }
        assert!(validate("unix:path=/bus", &[]).is_err());
        assert!(validate("unix:path=/bus", &[" ".into()]).is_err());
        assert!(validate("unix:path=/bus", &apps).is_ok());
    }
    #[test]
    fn refuses_authority_in_arguments() {
        let mut req = json!({"session_id":"s","revision":1,"handle":"h","action":{"kind":"click"}});
        assert!(parse(req.clone()).is_ok());
        req["address"] = json!("unix:path=/other");
        assert!(parse(req).is_err());
    }
}
