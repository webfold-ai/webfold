//! Wires the agent handle into `x11-action`'s input gate.

use crate::computer::AgentHandle;

impl x11_action::InputGate for AgentHandle {
    fn permit_and_run(
        &self,
        inject: &mut dyn FnMut() -> Result<String, String>,
    ) -> Result<String, String> {
        match AgentHandle::guarded(self, inject) {
            Ok(result) => result,
            Err(refusal) => Err(format!(
                "agent input refused by the takeover arbiter: {refusal} (re-observe, then resume)"
            )),
        }
    }
}
