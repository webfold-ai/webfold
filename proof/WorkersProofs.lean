import WorkersMath
open WebfoldModel WebfoldModel.Std Result workers

namespace WorkersProofs

theorem timer_closed (current scheduled : U32) (pending : Bool) (now due : U64) :
    session.timer_eligible false current scheduled pending now due = ok false := by rfl

theorem timer_stale (current scheduled : U32) (pending : Bool) (now due : U64)
    (stale : (current != scheduled) = true) :
    session.timer_eligible true current scheduled pending now due = ok false := by
  change (if current != scheduled then ok false else _) = _
  rw [stale]
  rfl

theorem timer_not_pending (current scheduled : U32) (now due : U64) :
    session.timer_eligible true current scheduled false now due = ok false := by
  change (if current != scheduled then ok false else ok false) = _
  cases (current != scheduled) <;> rfl

theorem timer_early (current scheduled : U32) (now due : U64)
    (matching : (current != scheduled) = false) (early : now < due) :
    session.timer_eligible true current scheduled true now due = ok false := by
  change (if current != scheduled then ok false else if now < due then ok false else ok true) = _
  rw [matching]
  change (if now < due then ok false else ok true) = _
  rw [if_pos early]

theorem timer_due (current scheduled : U32) (now due : U64)
    (matching : (current != scheduled) = false) (due_now : ¬ now < due) :
    session.timer_eligible true current scheduled true now due = ok true := by
  change (if current != scheduled then ok false else if now < due then ok false else ok true) = _
  rw [matching]
  change (if now < due then ok false else ok true) = _
  rw [if_neg due_now]

theorem recording_closed (recording : Bool) (current supplied : U32) :
    session.record_eligible false recording current supplied = ok false := by rfl

theorem recording_disabled (current supplied : U32) :
    session.record_eligible true false current supplied = ok false := by rfl

theorem recording_scope (current supplied : U32) :
    session.record_eligible true true current supplied = ok (decide (current = supplied)) := by rfl

theorem cancelled_not_pending (pending consumed : Bool) :
    session.pending_after pending true consumed = ok false := by rfl

theorem consumed_not_pending (pending : Bool) :
    session.pending_after pending false true = ok false := by rfl

theorem pending_identity (pending : Bool) :
    session.pending_after pending false false = ok pending := by rfl

theorem counter_exhaustion_refused :
    session.next_counter 4294967295#u32 = ok 4294967295#u32 := by rfl

theorem counter_increment (current : U32) (bounded : current.toNat + 1 < 2 ^ 32) :
    session.next_counter current = ok (BitVec.ofNat 32 (current.toNat + 1) : U32) := by
  have not_max : current ≠ (4294967295#u32 : U32) := by
    intro equal
    rw [equal] at bounded
    change 4294967296 < 4294967296 at bounded
    exact Nat.lt_irrefl _ bounded
  change (if current = (4294967295#u32 : U32) then ok current
    else WebfoldModel.Std.checkedAdd current 1#u32) = _
  rw [if_neg not_max]
  unfold WebfoldModel.Std.checkedAdd
  have one_nat : (1#u32 : U32).toNat = 1 := by rfl
  rw [one_nat, if_pos bounded]

theorem session_closed (now deadline idle : U64) :
    session.session_alive false now deadline idle = ok false := by rfl

theorem absolute_expired (now deadline idle : U64) (expired : now ≥ deadline) :
    session.session_alive true now deadline idle = ok false := by
  change (if now ≥ deadline then ok false else _) = _
  rw [if_pos expired]

theorem idle_expired (now deadline idle : U64) (absolute_live : ¬ now ≥ deadline)
    (expired : now ≥ idle) :
    session.session_alive true now deadline idle = ok false := by
  change (if now ≥ deadline then ok false else if now ≥ idle then ok false else ok true) = _
  rw [if_neg absolute_live, if_pos expired]

theorem session_before_limits (now deadline idle : U64) (absolute_live : ¬ now ≥ deadline)
    (idle_live : ¬ now ≥ idle) :
    session.session_alive true now deadline idle = ok true := by
  change (if now ≥ deadline then ok false else if now ≥ idle then ok false else ok true) = _
  rw [if_neg absolute_live, if_neg idle_live]

theorem nonvacuous :
    session.timer_eligible true 1#u32 1#u32 true 10#u64 10#u64 = ok true ∧
    session.record_eligible true true 1#u32 1#u32 = ok true ∧
    session.next_counter 0#u32 = ok 1#u32 ∧
    session.session_alive true 9#u64 10#u64 10#u64 = ok true := by
  exact ⟨rfl, rfl, rfl, rfl⟩

end WorkersProofs
