//! Gestures as timed touch-frame sequences.
//!
//! Pure: a [`Gesture`] is a list of `(at_ms, TouchFrame)`. Whoever runs it (`computer-mobile::action`) sends
//! each frame through the gate at its time; nothing here talks to a device. Moves are generated at
//! [`FRAME_HZ`] with optional easing, so the device sees a believable touch stream rather than one
//! jump (which scroll views read as a fling or ignore).

use computer_takeover::input::{Phase, Pointer, TouchFrame};
use std::fmt;

/// Frame rate of generated move streams.
pub const FRAME_HZ: u32 = 60;
/// Longest gesture.
pub const MAX_DURATION_MS: u32 = 10_000;
/// How long a tap holds the finger down.
pub const TAP_HOLD_MS: u32 = 40;
/// Shortest long-press (Android's long-press timeout is 400 ms).
pub const MIN_LONG_PRESS_MS: u32 = 450;

/// A point as fractions of the display.
pub type Pt = (f32, f32);

/// One frame and when to send it, in milliseconds from the start of the gesture.
#[derive(Clone, Debug, PartialEq)]
pub struct TimedFrame {
    /// Milliseconds from the first frame.
    pub at_ms: u32,
    /// The frame.
    pub frame: TouchFrame,
}

/// A whole gesture.
#[derive(Clone, Debug, PartialEq)]
pub struct Gesture {
    /// Frames in send order, `at_ms` non-decreasing, first all `Down`, last all `Up`.
    pub frames: Vec<TimedFrame>,
}

impl Gesture {
    /// Total duration in milliseconds.
    pub fn duration_ms(&self) -> u32 {
        self.frames.last().map_or(0, |f| f.at_ms)
    }
}

/// How a move accelerates.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Easing {
    /// Constant speed.
    Linear,
    /// Slow start and end (smoothstep).
    EaseInOut,
}

impl Easing {
    fn apply(self, t: f32) -> f32 {
        match self {
            Easing::Linear => t,
            Easing::EaseInOut => t * t * (3.0 - 2.0 * t),
        }
    }
}

/// Scroll direction, named for what the user sees: `Down` reveals content further down the page.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Direction {
    /// Reveal content above.
    Up,
    /// Reveal content below.
    Down,
    /// Reveal content to the left.
    Left,
    /// Reveal content to the right.
    Right,
}

/// A parameter is out of range.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GestureError(pub &'static str);

impl fmt::Display for GestureError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "invalid gesture: {}", self.0)
    }
}

impl std::error::Error for GestureError {}

fn check_pt(p: Pt) -> Result<(), GestureError> {
    let ok = |v: f32| v.is_finite() && (0.0..=1.0).contains(&v);
    if ok(p.0) && ok(p.1) {
        Ok(())
    } else {
        Err(GestureError("point outside 0..1"))
    }
}

fn check_ms(ms: u32, min: u32) -> Result<(), GestureError> {
    if ms < min || ms > MAX_DURATION_MS {
        Err(GestureError("duration out of range"))
    } else {
        Ok(())
    }
}

struct Builder {
    frames: Vec<TimedFrame>,
    seq: u32,
}

impl Builder {
    fn new() -> Self {
        Self {
            frames: Vec::new(),
            seq: 0,
        }
    }
    fn push(&mut self, at_ms: u32, pointers: Vec<Pointer>) {
        self.frames.push(TimedFrame {
            at_ms,
            frame: TouchFrame::new(self.seq, pointers),
        });
        self.seq += 1;
    }
    fn done(self) -> Gesture {
        Gesture {
            frames: self.frames,
        }
    }
}

fn lerp(a: Pt, b: Pt, t: f32) -> Pt {
    let c = |x: f32| x.clamp(0.0, 1.0);
    (c(a.0 + (b.0 - a.0) * t), c(a.1 + (b.1 - a.1) * t))
}

/// Number of move steps for a travel of `ms`.
fn steps(ms: u32) -> u32 {
    (ms * FRAME_HZ / 1000).max(1)
}

/// Emits the Move frames from `a` to `b` over `ms`, starting at `t0`; returns the time of the last.
fn travel(b: &mut Builder, id: u8, a: Pt, to: Pt, t0: u32, ms: u32, easing: Easing) -> u32 {
    let n = steps(ms);
    let mut last = t0;
    for i in 1..=n {
        let t = easing.apply(i as f32 / n as f32);
        let at = t0 + (i * ms) / n;
        let p = lerp(a, to, t);
        b.push(at, vec![Pointer::new(id, p.0, p.1, Phase::Move)]);
        last = at;
    }
    last
}

/// A tap.
pub fn tap(at: Pt) -> Result<Gesture, GestureError> {
    check_pt(at)?;
    let mut b = Builder::new();
    b.push(0, vec![Pointer::new(0, at.0, at.1, Phase::Down)]);
    b.push(TAP_HOLD_MS, vec![Pointer::new(0, at.0, at.1, Phase::Up)]);
    Ok(b.done())
}

/// A long press of `hold_ms` (at least [`MIN_LONG_PRESS_MS`]).
pub fn long_press(at: Pt, hold_ms: u32) -> Result<Gesture, GestureError> {
    check_pt(at)?;
    check_ms(hold_ms, MIN_LONG_PRESS_MS)?;
    let mut b = Builder::new();
    b.push(0, vec![Pointer::new(0, at.0, at.1, Phase::Down)]);
    b.push(hold_ms, vec![Pointer::new(0, at.0, at.1, Phase::Up)]);
    Ok(b.done())
}

/// A swipe from `from` to `to` over `duration_ms` (at least 50).
pub fn swipe(from: Pt, to: Pt, duration_ms: u32, easing: Easing) -> Result<Gesture, GestureError> {
    check_pt(from)?;
    check_pt(to)?;
    check_ms(duration_ms, 50)?;
    let mut b = Builder::new();
    b.push(0, vec![Pointer::new(0, from.0, from.1, Phase::Down)]);
    let end = travel(&mut b, 0, from, to, 0, duration_ms, easing);
    b.push(end, vec![Pointer::new(0, to.0, to.1, Phase::Up)]);
    Ok(b.done())
}

/// A scroll of `amount` (fraction of the display's extent along the axis, `0.05..=0.9`) from the
/// middle of the display in `direction`.
pub fn scroll(direction: Direction, amount: f32) -> Result<Gesture, GestureError> {
    if !amount.is_finite() || !(0.05..=0.9).contains(&amount) {
        return Err(GestureError("scroll amount outside 0.05..0.9"));
    }
    let half = amount / 2.0;
    // The finger moves opposite to the direction the content is revealed in.
    let (from, to) = match direction {
        Direction::Down => ((0.5, 0.5 + half), (0.5, 0.5 - half)),
        Direction::Up => ((0.5, 0.5 - half), (0.5, 0.5 + half)),
        Direction::Right => ((0.5 + half, 0.5), (0.5 - half, 0.5)),
        Direction::Left => ((0.5 - half, 0.5), (0.5 + half, 0.5)),
    };
    swipe(from, to, 350, Easing::EaseInOut)
}

/// A press-and-drag: the finger rests for `hold_ms` (at least [`MIN_LONG_PRESS_MS`], so the
/// target picks the drag up), then moves to `to` over `duration_ms`.
pub fn drag(from: Pt, to: Pt, hold_ms: u32, duration_ms: u32) -> Result<Gesture, GestureError> {
    check_pt(from)?;
    check_pt(to)?;
    check_ms(hold_ms, MIN_LONG_PRESS_MS)?;
    check_ms(duration_ms, 50)?;
    if hold_ms + duration_ms > MAX_DURATION_MS {
        return Err(GestureError("duration out of range"));
    }
    let mut b = Builder::new();
    b.push(0, vec![Pointer::new(0, from.0, from.1, Phase::Down)]);
    // Keep the contact alive while it rests, as a real finger's jitter does.
    let mut t = 100;
    while t < hold_ms {
        b.push(t, vec![Pointer::new(0, from.0, from.1, Phase::Move)]);
        t += 100;
    }
    let end = travel(&mut b, 0, from, to, hold_ms, duration_ms, Easing::EaseInOut);
    b.push(end, vec![Pointer::new(0, to.0, to.1, Phase::Up)]);
    Ok(b.done())
}

/// A two-finger pinch about `center`: the fingers sit on a horizontal line, `from_span` apart,
/// and end `to_span` apart (`to_span < from_span` pinches in). Spans are fractions of the display
/// width, `0.02..=1.0`, and both fingers must stay on the display.
pub fn pinch(
    center: Pt,
    from_span: f32,
    to_span: f32,
    duration_ms: u32,
) -> Result<Gesture, GestureError> {
    check_pt(center)?;
    check_ms(duration_ms, 100)?;
    for s in [from_span, to_span] {
        if !s.is_finite() || !(0.02..=1.0).contains(&s) {
            return Err(GestureError("span outside 0.02..1"));
        }
        if center.0 - s / 2.0 < 0.0 || center.0 + s / 2.0 > 1.0 {
            return Err(GestureError("pinch leaves the display"));
        }
    }
    let at = |span: f32| {
        (
            (center.0 - span / 2.0, center.1),
            (center.0 + span / 2.0, center.1),
        )
    };
    let (a0, b0) = at(from_span);
    let (a1, b1) = at(to_span);
    let mut b = Builder::new();
    b.push(
        0,
        vec![
            Pointer::new(0, a0.0, a0.1, Phase::Down),
            Pointer::new(1, b0.0, b0.1, Phase::Down),
        ],
    );
    let n = steps(duration_ms);
    let mut last = 0;
    for i in 1..=n {
        let t = Easing::EaseInOut.apply(i as f32 / n as f32);
        let t_ms = (i * duration_ms) / n;
        let (pa, pb) = (lerp(a0, a1, t), lerp(b0, b1, t));
        b.push(
            t_ms,
            vec![
                Pointer::new(0, pa.0, pa.1, Phase::Move),
                Pointer::new(1, pb.0, pb.1, Phase::Move),
            ],
        );
        last = t_ms;
    }
    b.push(
        last,
        vec![
            Pointer::new(0, a1.0, a1.1, Phase::Up),
            Pointer::new(1, b1.0, b1.1, Phase::Up),
        ],
    );
    Ok(b.done())
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;

    /// A gesture is well formed: frames validate, time never goes back, the first frame puts
    /// fingers down, every Move follows a Down, and every finger that went down comes up.
    fn assert_well_formed(g: &Gesture) {
        assert!(g.frames.len() >= 2);
        let mut down: Vec<u8> = vec![];
        let mut prev = 0;
        for (i, tf) in g.frames.iter().enumerate() {
            tf.frame.validate().unwrap();
            assert!(tf.at_ms >= prev, "time went back at frame {i}");
            prev = tf.at_ms;
            assert_eq!(tf.frame.seq as usize, i);
            for p in &tf.frame.pointers {
                match p.phase {
                    Phase::Down => {
                        assert!(!down.contains(&p.id));
                        down.push(p.id);
                    }
                    Phase::Move => assert!(down.contains(&p.id), "move before down"),
                    Phase::Up | Phase::Cancel => {
                        assert!(down.contains(&p.id), "up before down");
                        down.retain(|d| *d != p.id);
                    }
                }
            }
        }
        assert!(down.is_empty(), "a finger never came up");
        assert!(g.frames[0]
            .frame
            .pointers
            .iter()
            .all(|p| p.phase == Phase::Down));
        assert!(g.frames.len() <= (MAX_DURATION_MS * FRAME_HZ / 1000 + 200) as usize);
    }

    #[test]
    fn tap_is_down_then_up() {
        let g = tap((0.5, 0.25)).unwrap();
        assert_well_formed(&g);
        assert_eq!(g.frames.len(), 2);
        assert_eq!(g.duration_ms(), TAP_HOLD_MS);
    }

    #[test]
    fn long_press_holds() {
        let g = long_press((0.5, 0.5), 800).unwrap();
        assert_well_formed(&g);
        assert_eq!(g.duration_ms(), 800);
        assert!(long_press((0.5, 0.5), 100).is_err());
    }

    #[test]
    fn swipe_moves_at_sixty_hertz_and_lands_on_target() {
        let g = swipe((0.5, 0.8), (0.5, 0.2), 300, Easing::EaseInOut).unwrap();
        assert_well_formed(&g);
        let moves: Vec<_> = g
            .frames
            .iter()
            .filter(|f| f.frame.pointers[0].phase == Phase::Move)
            .collect();
        assert_eq!(moves.len(), 18);
        let last = g.frames.last().unwrap().frame.pointers[0];
        assert_eq!((last.x, last.y), (0.5, 0.2));
        // Eased: the first step covers less than a linear step would.
        let first = moves[0].frame.pointers[0].y;
        assert!(0.8 - first < 0.6 / 18.0);
        // Monotone toward the target.
        let ys: Vec<f32> = moves.iter().map(|f| f.frame.pointers[0].y).collect();
        assert!(ys.windows(2).all(|w| w[1] <= w[0]));
        // Spacing is about 1/60 s.
        let gaps: Vec<u32> = moves.windows(2).map(|w| w[1].at_ms - w[0].at_ms).collect();
        assert!(gaps.iter().all(|g| (15..=18).contains(g)), "{gaps:?}");
    }

    #[test]
    fn scroll_moves_the_finger_against_the_content() {
        let g = scroll(Direction::Down, 0.4).unwrap();
        assert_well_formed(&g);
        let (a, b) = (
            g.frames[0].frame.pointers[0],
            g.frames.last().unwrap().frame.pointers[0],
        );
        assert!(b.y < a.y);
        let g = scroll(Direction::Right, 0.4).unwrap();
        let (a, b) = (
            g.frames[0].frame.pointers[0],
            g.frames.last().unwrap().frame.pointers[0],
        );
        assert!(b.x < a.x);
        assert!(scroll(Direction::Up, 0.0).is_err());
        assert!(scroll(Direction::Up, f32::NAN).is_err());
    }

    #[test]
    fn drag_rests_then_moves() {
        let g = drag((0.2, 0.2), (0.8, 0.6), 500, 400).unwrap();
        assert_well_formed(&g);
        let at_rest = g
            .frames
            .iter()
            .filter(|f| f.at_ms < 500 && f.frame.pointers[0].phase == Phase::Move)
            .all(|f| (f.frame.pointers[0].x, f.frame.pointers[0].y) == (0.2, 0.2));
        assert!(at_rest);
        assert_eq!(g.duration_ms(), 900);
        assert!(drag((0.2, 0.2), (0.8, 0.6), 100, 400).is_err());
        assert!(drag((0.2, 0.2), (0.8, 0.6), 9000, 2000).is_err());
    }

    #[test]
    fn pinch_uses_two_fingers_and_keeps_them_on_screen() {
        let g = pinch((0.5, 0.5), 0.2, 0.6, 400).unwrap();
        assert_well_formed(&g);
        assert_eq!(g.frames[0].frame.pointers.len(), 2);
        let last = &g.frames.last().unwrap().frame.pointers;
        assert!((last[1].x - last[0].x - 0.6).abs() < 1e-5);
        assert!(pinch((0.1, 0.5), 0.5, 0.6, 400).is_err());
        assert!(pinch((0.5, 0.5), 0.0, 0.6, 400).is_err());
        assert!(pinch((0.5, 1.5), 0.2, 0.6, 400).is_err());
    }

    #[test]
    fn out_of_range_inputs_are_refused_not_clamped() {
        for p in [
            (-0.1, 0.5),
            (0.5, 1.1),
            (f32::NAN, 0.5),
            (0.5, f32::INFINITY),
        ] {
            assert!(tap(p).is_err(), "{p:?}");
            assert!(swipe(p, (0.5, 0.5), 300, Easing::Linear).is_err());
        }
        assert!(swipe((0.5, 0.5), (0.1, 0.1), 10, Easing::Linear).is_err());
        assert!(swipe((0.5, 0.5), (0.1, 0.1), 20_000, Easing::Linear).is_err());
    }

    #[test]
    fn every_generated_gesture_validates_over_a_grid() {
        let pts = [0.0f32, 0.13, 0.5, 0.87, 1.0];
        for &x in &pts {
            for &y in &pts {
                for &u in &pts {
                    let g = swipe((x, y), (u, 1.0 - y), 120, Easing::EaseInOut).unwrap();
                    assert_well_formed(&g);
                }
            }
        }
    }
}
