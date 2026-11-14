//! Scalar admission rules shared by the Workers session and the extracted lifecycle proofs.
//! O(1) time/space per decision; clock, WebSocket and DOM effects remain outside these kernels.

/// A callback may affect only its still-open document generation, while pending and due.
pub fn timer_eligible(
    open: bool,
    current: u32,
    scheduled: u32,
    pending: bool,
    now: u64,
    due: u64,
) -> bool {
    if !open {
        return false;
    }
    if current != scheduled {
        return false;
    }
    if !pending {
        return false;
    }
    if now < due {
        return false;
    }
    true
}

/// Recording belongs to an open, explicitly recording document generation.
pub fn record_eligible(open: bool, recording: bool, current: u32, supplied: u32) -> bool {
    if !open {
        return false;
    }
    if !recording {
        return false;
    }
    current == supplied
}

/// Refuse exhaustion instead of wrapping an epoch or recording sequence to an old identity.
pub fn next_counter(current: u32) -> u32 {
    if current == 4_294_967_295 {
        current
    } else {
        current + 1
    }
}

/// A cancellation or consumed callback cannot stay pending.
pub fn pending_after(pending: bool, cancelled: bool, consumed: bool) -> bool {
    if cancelled {
        return false;
    }
    if consumed {
        return false;
    }
    pending
}

/// Neither new input nor a ready timer may revive an expired or closed session.
pub fn session_alive(open: bool, now: u64, deadline: u64, idle_deadline: u64) -> bool {
    if !open {
        return false;
    }
    if now >= deadline {
        return false;
    }
    if now >= idle_deadline {
        return false;
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn closed_stale_early_and_cancelled_callbacks_are_refused() {
        assert!(!timer_eligible(false, 1, 1, true, 10, 10));
        assert!(!timer_eligible(true, 2, 1, true, 10, 10));
        assert!(!timer_eligible(true, 1, 1, true, 9, 10));
        assert!(!timer_eligible(true, 1, 1, false, 10, 10));
        assert!(timer_eligible(true, 1, 1, true, 10, 10));
        assert!(!pending_after(true, true, false));
        assert!(!pending_after(true, false, true));
    }
    #[test]
    fn recording_admission_and_counters_are_nonvacuous_and_fail_closed() {
        assert!(record_eligible(true, true, 1, 1));
        assert!(!record_eligible(false, true, 1, 1));
        assert!(!record_eligible(true, false, 1, 1));
        assert!(!record_eligible(true, true, 2, 1));
        assert_eq!(next_counter(0), 1);
        assert_eq!(next_counter(u32::MAX - 1), u32::MAX);
        assert_eq!(next_counter(u32::MAX), u32::MAX);
        assert!(session_alive(true, 9, 10, 10));
        assert!(!session_alive(false, 9, 10, 10));
        assert!(!session_alive(true, 10, 10, 20));
        assert!(!session_alive(true, 10, 20, 10));
    }
}
