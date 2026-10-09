//! Small scalar action-budget kernels shared with extraction tooling.

/// Whether one authorized acquisition action can be performed with this budget.
pub fn action_eligible(remaining: u32, authorized: bool) -> bool {
    remaining > 0 && authorized
}

/// Reserve one action when authorized and available; otherwise leave the budget unchanged.
pub fn reserve_action(remaining: u32, authorized: bool) -> u32 {
    if action_eligible(remaining, authorized) {
        remaining - 1
    } else {
        remaining
    }
}
