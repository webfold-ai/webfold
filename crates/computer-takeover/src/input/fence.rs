use crate::input::touch::{
    InputOutcome, Phase, Pointer, SinkError, TouchFrame, TouchSink, MAX_POINTERS,
};

/// Who is injecting. The fence only needs to tell two holders apart; the arbiter that knows what
/// they are lives elsewhere.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Holder {
    /// The AI agent.
    Agent,
    /// A human, keyed by the numeric id of their token (any stable per-holder number).
    Human(u64),
}

/// The arbiter's answer for one frame, taken under the same lock as the injection.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Verdict {
    /// The sender may inject now, under this fencing epoch.
    Permit {
        /// The arbiter's current epoch.
        epoch: u64,
    },
    /// The sender may not inject now.
    Deny,
}

#[derive(Clone, Copy, Debug)]
struct Down {
    id: u8,
    x: f32,
    y: f32,
}

#[derive(Clone, Copy, Debug)]
struct Gesture {
    holder: Holder,
    epoch: u64,
}

/// Tracks which pointers are down and under which grant, and cancels them when the grant ends.
///
/// The rules, all of them tested (see `tests/fence_model.rs` for the oracle):
///
/// 1. A gesture starts at a frame carrying a `Down` that the arbiter permits; the fence records
///    `(holder, epoch)`. A frame with no `Down` while nothing is down injects nothing
///    ([`InputOutcome::NoGesture`]).
/// 2. Every later frame must be permitted under the **same holder and epoch**. If not, the fence
///    sends one `Cancel` frame for every pointer it holds down, calls [`TouchSink::release_all`],
///    forgets the gesture, and refuses the frame. The rest of that gesture then finds nothing down
///    and is dropped as `NoGesture`.
/// 3. A refusal of a frame from someone who does not own the gesture never touches it.
/// 4. The fence's idea of "down" changes only when the sink reports `Delivered`: a frame that
///    failed to go out does not make a pointer down, and an `Up` that failed to go out does not
///    make it up (so the next cancel still tries to release it).
#[derive(Debug, Default)]
pub struct TouchFence {
    down: Vec<Down>,
    gesture: Option<Gesture>,
    last_seq: u32,
    cancelled: u64,
}

impl TouchFence {
    /// A fence with nothing down.
    pub fn new() -> Self {
        Self::default()
    }

    /// True while any pointer is down.
    pub fn is_active(&self) -> bool {
        !self.down.is_empty()
    }

    /// The epoch the active gesture runs under.
    pub fn epoch(&self) -> Option<u64> {
        self.gesture.map(|g| g.epoch)
    }

    /// Who owns the active gesture.
    pub fn holder(&self) -> Option<Holder> {
        self.gesture.map(|g| g.holder)
    }

    /// Ids of the pointers currently down, ascending.
    pub fn down_ids(&self) -> Vec<u8> {
        let mut ids: Vec<u8> = self.down.iter().map(|d| d.id).collect();
        ids.sort_unstable();
        ids
    }

    /// How many gestures this fence has cancelled.
    pub fn cancelled(&self) -> u64 {
        self.cancelled
    }

    /// Injects `frame` from `holder` if the verdict and the gesture state allow it.
    pub fn apply(
        &mut self,
        sink: &mut dyn TouchSink,
        frame: &TouchFrame,
        holder: Holder,
        verdict: Verdict,
    ) -> Result<InputOutcome, SinkError> {
        frame.validate()?;
        self.last_seq = frame.seq;
        let epoch = match verdict {
            Verdict::Deny => {
                if self.gesture.is_some_and(|g| g.holder == holder) {
                    self.cancel_all(sink);
                }
                return Err(SinkError::Refused);
            }
            Verdict::Permit { epoch } => epoch,
        };
        if self
            .gesture
            .is_some_and(|g| g.holder != holder || g.epoch != epoch)
        {
            // The grant this gesture ran under is over (or another holder is sending).
            self.cancel_all(sink);
        }
        // Consistency with what is down, checked for the whole frame before anything is sent.
        let mut starts = 0usize;
        for p in &frame.pointers {
            let held = self.down.iter().any(|d| d.id == p.id);
            match (p.phase, held) {
                (Phase::Down, true) => {
                    return Err(SinkError::Invalid(
                        "down for a pointer that is already down",
                    ))
                }
                (Phase::Down, false) => starts += 1,
                (_, false) => return Ok(InputOutcome::NoGesture),
                (_, true) => {}
            }
        }
        if self.down.len() + starts > MAX_POINTERS {
            return Err(SinkError::Invalid("too many pointers down"));
        }
        let outcome = sink.touch(frame)?;
        if outcome == InputOutcome::Delivered {
            for p in &frame.pointers {
                self.record(p);
            }
            if self.down.is_empty() {
                self.gesture = None;
            } else if self.gesture.is_none() {
                self.gesture = Some(Gesture { holder, epoch });
            }
        }
        Ok(outcome)
    }

    fn record(&mut self, p: &Pointer) {
        match p.phase {
            Phase::Down => self.down.push(Down {
                id: p.id,
                x: p.x,
                y: p.y,
            }),
            Phase::Move => {
                if let Some(d) = self.down.iter_mut().find(|d| d.id == p.id) {
                    d.x = p.x;
                    d.y = p.y;
                }
            }
            Phase::Up | Phase::Cancel => self.down.retain(|d| d.id != p.id),
        }
    }

    /// Cancels every pointer that is down and forgets the gesture. The sink is told twice, on
    /// purpose: a `Cancel` frame with the last positions, then [`TouchSink::release_all`], so a
    /// sink that lost the frame still lets go. Nothing is retained if the sink fails: the caller
    /// is about to hand control to someone else and must not keep a gesture alive.
    pub fn cancel_all(&mut self, sink: &mut dyn TouchSink) {
        if !self.down.is_empty() {
            let pointers: Vec<Pointer> = self
                .down
                .iter()
                .map(|d| Pointer::new(d.id, d.x, d.y, Phase::Cancel))
                .collect();
            let frame = TouchFrame::new(self.last_seq.wrapping_add(1), pointers);
            let _ = sink.touch(&frame);
            self.cancelled = self.cancelled.saturating_add(1);
        }
        sink.release_all();
        self.down.clear();
        self.gesture = None;
    }

    /// Called after anything that may have moved the arbiter: cancels the gesture if the arbiter's
    /// epoch is no longer the one it runs under. Returns whether it cancelled.
    pub fn cancel_if_stale(&mut self, sink: &mut dyn TouchSink, current_epoch: u64) -> bool {
        match self.gesture {
            Some(g) if g.epoch != current_epoch => {
                self.cancel_all(sink);
                true
            }
            _ => false,
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;

    /// Records everything the device would see.
    #[derive(Default)]
    struct Rec {
        frames: Vec<TouchFrame>,
        releases: u32,
        outcome: Option<InputOutcome>,
    }
    impl TouchSink for Rec {
        fn touch(&mut self, f: &TouchFrame) -> Result<InputOutcome, SinkError> {
            self.frames.push(f.clone());
            Ok(self.outcome.unwrap_or(InputOutcome::Delivered))
        }
        fn release_all(&mut self) {
            self.releases += 1;
        }
    }

    fn fr(seq: u32, p: &[(u8, Phase)]) -> TouchFrame {
        TouchFrame::new(
            seq,
            p.iter()
                .map(|&(id, ph)| Pointer::new(id, 0.5, 0.5, ph))
                .collect(),
        )
    }

    const A: Holder = Holder::Agent;
    const P: fn(u64) -> Verdict = |epoch| Verdict::Permit { epoch };

    #[test]
    fn a_gesture_runs_under_one_epoch_and_ends_cleanly() {
        let (mut f, mut s) = (TouchFence::new(), Rec::default());
        assert_eq!(
            f.apply(&mut s, &fr(1, &[(0, Phase::Down)]), A, P(3)),
            Ok(InputOutcome::Delivered)
        );
        assert_eq!(f.epoch(), Some(3));
        assert_eq!(
            f.apply(&mut s, &fr(2, &[(0, Phase::Move)]), A, P(3)),
            Ok(InputOutcome::Delivered)
        );
        assert_eq!(
            f.apply(&mut s, &fr(3, &[(0, Phase::Up)]), A, P(3)),
            Ok(InputOutcome::Delivered)
        );
        assert!(!f.is_active());
        assert_eq!(f.epoch(), None);
        assert_eq!(s.frames.len(), 3);
        assert_eq!(s.releases, 0);
    }

    #[test]
    fn a_frame_with_nothing_down_injects_nothing() {
        let (mut f, mut s) = (TouchFence::new(), Rec::default());
        for ph in [Phase::Move, Phase::Up, Phase::Cancel] {
            assert_eq!(
                f.apply(&mut s, &fr(1, &[(0, ph)]), A, P(1)),
                Ok(InputOutcome::NoGesture)
            );
        }
        assert!(s.frames.is_empty());
    }

    #[test]
    fn a_denied_down_starts_nothing() {
        let (mut f, mut s) = (TouchFence::new(), Rec::default());
        assert_eq!(
            f.apply(&mut s, &fr(1, &[(0, Phase::Down)]), A, Verdict::Deny),
            Err(SinkError::Refused)
        );
        assert!(s.frames.is_empty() && !f.is_active());
    }

    #[test]
    fn a_moved_epoch_cancels_what_is_down_and_drops_the_rest() {
        let (mut f, mut s) = (TouchFence::new(), Rec::default());
        f.apply(
            &mut s,
            &fr(1, &[(0, Phase::Down), (1, Phase::Down)]),
            A,
            P(3),
        )
        .unwrap();
        // The arbiter moved to epoch 4: the next frame carries the new verdict or a denial.
        assert_eq!(
            f.apply(&mut s, &fr(2, &[(0, Phase::Move)]), A, Verdict::Deny),
            Err(SinkError::Refused)
        );
        let last = s.frames.last().unwrap();
        assert!(last.pointers.iter().all(|p| p.phase == Phase::Cancel));
        let mut ids: Vec<u8> = last.pointers.iter().map(|p| p.id).collect();
        ids.sort_unstable();
        assert_eq!(ids, vec![0, 1]);
        assert_eq!(s.releases, 1);
        assert!(!f.is_active());
        // The remainder of the swipe is dropped, not injected.
        let n = s.frames.len();
        assert_eq!(
            f.apply(&mut s, &fr(3, &[(0, Phase::Move)]), A, P(4)),
            Ok(InputOutcome::NoGesture)
        );
        assert_eq!(
            f.apply(&mut s, &fr(4, &[(0, Phase::Up)]), A, P(4)),
            Ok(InputOutcome::NoGesture)
        );
        assert_eq!(s.frames.len(), n);
    }

    #[test]
    fn a_permit_under_another_epoch_also_cancels() {
        let (mut f, mut s) = (TouchFence::new(), Rec::default());
        f.apply(&mut s, &fr(1, &[(0, Phase::Down)]), A, P(3))
            .unwrap();
        assert_eq!(
            f.apply(&mut s, &fr(2, &[(0, Phase::Move)]), A, P(5)),
            Ok(InputOutcome::NoGesture)
        );
        assert!(s.frames.last().unwrap().pointers[0].phase == Phase::Cancel);
        assert!(!f.is_active());
    }

    #[test]
    fn a_refused_stranger_cannot_cancel_the_holders_gesture() {
        let (mut f, mut s) = (TouchFence::new(), Rec::default());
        let human = Holder::Human(7);
        f.apply(&mut s, &fr(1, &[(0, Phase::Down)]), human, P(2))
            .unwrap();
        assert_eq!(
            f.apply(&mut s, &fr(2, &[(0, Phase::Down)]), A, Verdict::Deny),
            Err(SinkError::Refused)
        );
        assert!(f.is_active());
        assert_eq!(s.frames.len(), 1);
        assert_eq!(s.releases, 0);
    }

    #[test]
    fn a_failed_down_does_not_make_a_pointer_down() {
        let (mut f, mut s) = (TouchFence::new(), Rec::default());
        s.outcome = Some(InputOutcome::ChannelDown);
        assert_eq!(
            f.apply(&mut s, &fr(1, &[(0, Phase::Down)]), A, P(1)),
            Ok(InputOutcome::ChannelDown)
        );
        assert!(!f.is_active() && f.epoch().is_none());
    }

    #[test]
    fn a_failed_up_keeps_the_pointer_so_the_cancel_still_tries() {
        let (mut f, mut s) = (TouchFence::new(), Rec::default());
        f.apply(&mut s, &fr(1, &[(0, Phase::Down)]), A, P(1))
            .unwrap();
        s.outcome = Some(InputOutcome::Failed);
        f.apply(&mut s, &fr(2, &[(0, Phase::Up)]), A, P(1)).unwrap();
        assert!(f.is_active());
        f.cancel_all(&mut s);
        assert!(!f.is_active());
        assert_eq!(s.frames.last().unwrap().pointers[0].phase, Phase::Cancel);
    }

    #[test]
    fn inconsistent_frames_are_rejected_whole() {
        let (mut f, mut s) = (TouchFence::new(), Rec::default());
        f.apply(&mut s, &fr(1, &[(0, Phase::Down)]), A, P(1))
            .unwrap();
        assert!(matches!(
            f.apply(&mut s, &fr(2, &[(0, Phase::Down)]), A, P(1)),
            Err(SinkError::Invalid(_))
        ));
        // A Move for a pointer that is not down drops the whole frame, including the valid part.
        let before = s.frames.len();
        assert_eq!(
            f.apply(
                &mut s,
                &fr(3, &[(0, Phase::Move), (4, Phase::Move)]),
                A,
                P(1)
            ),
            Ok(InputOutcome::NoGesture)
        );
        assert_eq!(s.frames.len(), before);
        assert!(f.is_active());
    }

    #[test]
    fn at_most_five_pointers_are_ever_down() {
        let (mut f, mut s) = (TouchFence::new(), Rec::default());
        for id in 0..5u8 {
            f.apply(&mut s, &fr(u32::from(id), &[(id, Phase::Down)]), A, P(1))
                .unwrap();
        }
        assert!(matches!(
            f.apply(&mut s, &fr(9, &[(5, Phase::Down)]), A, P(1)),
            Err(SinkError::Invalid(_))
        ));
        assert_eq!(f.down_ids(), vec![0, 1, 2, 3, 4]);
    }

    #[test]
    fn cancel_if_stale_only_cancels_a_gesture_from_an_older_epoch() {
        let (mut f, mut s) = (TouchFence::new(), Rec::default());
        f.apply(&mut s, &fr(1, &[(0, Phase::Down)]), A, P(3))
            .unwrap();
        assert!(!f.cancel_if_stale(&mut s, 3));
        assert!(f.is_active());
        assert!(f.cancel_if_stale(&mut s, 4));
        assert!(!f.is_active());
        assert!(!f.cancel_if_stale(&mut s, 5));
        assert_eq!(f.cancelled(), 1);
    }

    #[test]
    fn malformed_frames_never_reach_the_sink() {
        let (mut f, mut s) = (TouchFence::new(), Rec::default());
        let bad = [
            TouchFrame::new(0, vec![]),
            TouchFrame::new(0, vec![Pointer::new(0, 1.5, 0.5, Phase::Down)]),
            TouchFrame::new(0, vec![Pointer::new(0, f32::NAN, 0.5, Phase::Down)]),
            TouchFrame::new(0, vec![Pointer::new(10, 0.5, 0.5, Phase::Down)]),
            TouchFrame::new(
                0,
                vec![
                    Pointer::new(1, 0.5, 0.5, Phase::Down),
                    Pointer::new(1, 0.5, 0.5, Phase::Down),
                ],
            ),
            TouchFrame::new(
                0,
                (0..6)
                    .map(|i| Pointer::new(i, 0.5, 0.5, Phase::Down))
                    .collect(),
            ),
        ];
        for b in &bad {
            assert!(matches!(
                f.apply(&mut s, b, A, P(1)),
                Err(SinkError::Invalid(_))
            ));
        }
        assert!(s.frames.is_empty());
    }
}
