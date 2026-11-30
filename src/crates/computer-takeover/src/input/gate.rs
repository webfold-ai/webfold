/// Decides whether the bridge may inject input right now, and runs the injection under that
/// decision. The Computer takeover arbiter (`computer-session`) implements this so an agent action
/// is refused while a human holds the desktop. `inject` must be called at most once, and only if
/// the gate permits; whatever it returns is handed back.
pub trait InputGate: Send + Sync {
    /// Runs `inject` if permitted, otherwise returns the refusal reason.
    fn permit_and_run(
        &self,
        inject: &mut dyn FnMut() -> Result<String, String>,
    ) -> Result<String, String>;
}
