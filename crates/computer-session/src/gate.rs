//! Wires the agent handle into `atspi-perception::x11`'s input gate.

use crate::computer::AgentHandle;

impl atspi_perception::x11::InputGate for AgentHandle {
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
