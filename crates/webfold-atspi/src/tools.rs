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
          "handle":{"type":"string"},"action":{"type":"object","additionalProperties":false,"required":["kind"],
          "properties":{"kind":{"type":"string","enum":["click","fill","select","expand","setvalue","perform","focus"]},"data":{},"verify":{"type":"string","enum":["final","strict"]}}}}}}
    ])
}

fn parse(args: Value) -> Result<ActRequest, &'static str> {
    if args.as_object().map(|obj| obj.len()) != Some(4) {
        return Err("invalid action fields");
    }
    let action = args
        .get("action")
        .and_then(Value::as_object)
        .ok_or("missing action")?;
    if action
        .keys()
        .any(|key| !matches!(key.as_str(), "kind" | "verify" | "data"))
    {
        return Err("invalid action fields");
    }
    let req: ActRequest = serde_json::from_value(args).map_err(|_| "invalid action")?;
    use crate::agent::{ActionKind, Verify};
    if matches!(
        req.action.kind,
        ActionKind::Key | ActionKind::Scroll | ActionKind::Drag
    ) || req.action.verify == Verify::None
    {
        return Err("raw input and disabled verification are unavailable");
    }
    req.validate_data().map_err(|_| "invalid action data")?;
    Ok(req)
}

// A PID plus a sequence can recur after a worker or namespace restart.
fn host_identity() -> Result<String, &'static str> {
    use std::io::Read;
    let mut bytes = [0u8; 16];
    std::fs::File::open("/dev/urandom")
        .and_then(|mut f| f.read_exact(&mut bytes))
        .map_err(|_| "session entropy unavailable")?;
    Ok(format!("atspi2-{:032x}", u128::from_be_bytes(bytes)))
}

impl DesktopTools {
    pub async fn bind(
        address: &str,
        apps: Vec<String>,
        gate: Arc<dyn ActGate>,
        journal: AuditJournal,
    ) -> Result<Self, &'static str> {
        validate(address, &apps)?;
        let mut session = tokio::time::timeout(
            Duration::from_secs(4),
            DesktopSession::connect_address(address, Duration::from_secs(2), apps, 8, false),
        )
        .await
        .map_err(|_| "desktop connection timed out")?
        .map_err(|_| "desktop unavailable")?
        .with_gate(gate)
        .with_journal(journal);
        session.assign_host_identity(host_identity()?);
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
                self.observed = false;
                let req = parse(args).map_err(Value::from)?;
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
    fn session_ids_do_not_recur() {
        assert_ne!(host_identity().unwrap(), host_identity().unwrap());
    }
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
    fn refuses_raw_input_unverified_and_unknown_options() {
        for action in [
            json!({"kind":"key"}),
            json!({"kind":"click","verify":"none"}),
            json!({"kind":"perform","bus":"other"}),
        ] {
            assert!(
                parse(json!({"session_id":"s","revision":1,"handle":"h","action":action})).is_err()
            );
        }
    }
    #[test]
    fn refuses_authority_in_arguments() {
        let mut req = json!({"session_id":"s","revision":1,"handle":"h","action":{"kind":"click"}});
        assert!(parse(req.clone()).is_ok());
        req["address"] = json!("unix:path=/other");
        assert!(parse(req).is_err());
    }
}
