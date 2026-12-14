//! Two-finger horizontal trackpad swipe detection from scroll-wheel events.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SwipeDirection {
    /// Fingers move left: go to the next note.
    Next,
    /// Fingers move right: go to the previous note.
    Previous,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Phase {
    Started,
    Moved,
    Ended,
}

/// Movement (px) after which the gesture commits to one axis.
pub const AXIS_LOCK_DISTANCE: f32 = 12.;
/// Horizontal travel (px) that turns a horizontal gesture into a swipe.
pub const TRIGGER_DISTANCE: f32 = 120.;
/// Largest live hint offset (px), approached asymptotically.
const MAX_HINT: f32 = 48.;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Axis {
    #[default]
    Undecided,
    Horizontal,
    Vertical,
}

#[derive(Default)]
pub struct SwipeTracker {
    /// A `Started` was seen and the gesture has not ended.
    active: bool,
    dx: f32,
    dy: f32,
    axis: Axis,
    fired: bool,
}

impl SwipeTracker {
    /// Feed one scroll event (pixel delta, positive x = content moves right).
    /// Returns a direction at most once per gesture.
    pub fn on_scroll(&mut self, dx: f32, dy: f32, phase: Phase) -> Option<SwipeDirection> {
        match phase {
            Phase::Started => {
                // macOS reports both "may begin" and "began" as a start; a start
                // always opens a fresh gesture.
                *self = Self {
                    active: true,
                    ..Self::default()
                };
                self.accumulate(dx, dy)
            }
            Phase::Moved if self.active => self.accumulate(dx, dy),
            Phase::Moved => None,
            Phase::Ended => {
                let direction = if self.active {
                    self.accumulate(dx, dy)
                } else {
                    None
                };
                *self = Self::default();
                direction
            }
        }
    }

    /// Live horizontal offset for an interactive drag hint (0 when idle/locked vertical).
    pub fn offset(&self) -> f32 {
        if !self.is_horizontal() {
            return 0.;
        }
        // Rubber-band: follows the fingers at first, then resists.
        MAX_HINT * (self.dx / (MAX_HINT * 3.)).tanh()
    }

    /// The running gesture is locked to the horizontal axis and has not fired
    /// yet: scroll events belong to the swipe, not to the content below.
    pub fn is_horizontal(&self) -> bool {
        self.active && !self.fired && self.axis == Axis::Horizontal
    }

    /// The running gesture already fired; its remaining events are swallowed.
    pub fn has_fired(&self) -> bool {
        self.active && self.fired
    }

    fn accumulate(&mut self, dx: f32, dy: f32) -> Option<SwipeDirection> {
        if self.fired {
            return None;
        }
        self.dx += dx;
        self.dy += dy;
        if self.axis == Axis::Undecided && self.dx.hypot(self.dy) >= AXIS_LOCK_DISTANCE {
            // Only a clearly sideways start is a swipe; anything else scrolls,
            // the default, so a diagonal drag never hijacks scrolling.
            self.axis = if self.dx.abs() > 2. * self.dy.abs() {
                Axis::Horizontal
            } else {
                Axis::Vertical
            };
        }
        if self.axis != Axis::Horizontal
            || self.dx.abs() < TRIGGER_DISTANCE
            || self.dx.abs() <= 2. * self.dy.abs()
        {
            return None;
        }
        self.fired = true;
        Some(if self.dx < 0. {
            SwipeDirection::Next
        } else {
            SwipeDirection::Previous
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Feeds a whole gesture: `Started`, then `steps` moves of (dx, dy), then `Ended`.
    fn gesture(tracker: &mut SwipeTracker, steps: usize, dx: f32, dy: f32) -> Vec<SwipeDirection> {
        let mut out = Vec::new();
        out.extend(tracker.on_scroll(0., 0., Phase::Started));
        for _ in 0..steps {
            out.extend(tracker.on_scroll(dx, dy, Phase::Moved));
        }
        out.extend(tracker.on_scroll(0., 0., Phase::Ended));
        out
    }

    #[test]
    fn fingers_left_is_next_and_right_is_previous() {
        let mut t = SwipeTracker::default();
        assert_eq!(gesture(&mut t, 20, -10., 0.), vec![SwipeDirection::Next]);
        assert_eq!(gesture(&mut t, 20, 10., 0.), vec![SwipeDirection::Previous]);
    }

    #[test]
    fn triggers_exactly_at_threshold_not_before() {
        let mut t = SwipeTracker::default();
        t.on_scroll(0., 0., Phase::Started);
        assert_eq!(t.on_scroll(-119., 0., Phase::Moved), None);
        assert_eq!(
            t.on_scroll(-1., 0., Phase::Moved),
            Some(SwipeDirection::Next)
        );
    }

    #[test]
    fn vertical_scroll_never_triggers() {
        let mut t = SwipeTracker::default();
        assert!(gesture(&mut t, 100, 0., -15.).is_empty());
        // Locked vertical early, sideways drift afterwards still does not swipe.
        t.on_scroll(0., 0., Phase::Started);
        assert_eq!(t.on_scroll(0., 20., Phase::Moved), None);
        assert_eq!(t.on_scroll(-400., 0., Phase::Moved), None);
        assert_eq!(t.offset(), 0.);
    }

    #[test]
    fn diagonal_noise_does_not_trigger() {
        let mut t = SwipeTracker::default();
        // Pure diagonal locks vertical.
        assert!(gesture(&mut t, 50, -10., 10.).is_empty());
        // Mostly horizontal start, but dy grows so |dx| <= 2|dy| at every step.
        t.on_scroll(0., 0., Phase::Started);
        assert_eq!(t.on_scroll(-13., 0., Phase::Moved), None);
        for _ in 0..30 {
            assert_eq!(t.on_scroll(-10., 6., Phase::Moved), None);
        }
    }

    #[test]
    fn a_diagonal_start_locks_vertical() {
        let mut t = SwipeTracker::default();
        t.on_scroll(0., 0., Phase::Started);
        // Past the lock distance with |dx| > |dy| but not > 2|dy|.
        assert_eq!(t.on_scroll(9., 8., Phase::Moved), None);
        assert!(!t.is_horizontal());
        assert_eq!(t.offset(), 0.);
        // Locked vertical: a long sideways run afterwards never swipes.
        for _ in 0..30 {
            assert_eq!(t.on_scroll(20., 0., Phase::Moved), None);
        }
        assert!(!t.has_fired());
        assert_eq!(t.offset(), 0.);
    }

    #[test]
    fn wheel_events_without_phases_never_trigger() {
        let mut t = SwipeTracker::default();
        for _ in 0..100 {
            assert_eq!(t.on_scroll(-50., 0., Phase::Moved), None);
        }
        assert_eq!(t.offset(), 0.);
        // A stray end without a start does nothing either, nor do momentum
        // events that arrive after the gesture ended.
        assert_eq!(t.on_scroll(-500., 0., Phase::Ended), None);
        gesture(&mut t, 2, -1., 0.);
        assert_eq!(t.on_scroll(-500., 0., Phase::Moved), None);
    }

    #[test]
    fn fires_once_per_gesture_and_resets_on_end() {
        let mut t = SwipeTracker::default();
        assert_eq!(gesture(&mut t, 200, -10., 0.), vec![SwipeDirection::Next]);
        // Reversing within one gesture after firing does not fire again.
        t.on_scroll(0., 0., Phase::Started);
        assert_eq!(
            t.on_scroll(-130., 0., Phase::Moved),
            Some(SwipeDirection::Next)
        );
        assert!(t.has_fired());
        assert_eq!(t.on_scroll(500., 0., Phase::Moved), None);
        assert_eq!(t.on_scroll(0., 0., Phase::Ended), None);
        assert!(!t.has_fired());
        // The next gesture fires again.
        assert_eq!(gesture(&mut t, 20, 10., 0.), vec![SwipeDirection::Previous]);
    }

    #[test]
    fn offset_follows_fingers_damped_and_clears() {
        let mut t = SwipeTracker::default();
        t.on_scroll(0., 0., Phase::Started);
        t.on_scroll(-20., 0., Phase::Moved);
        let small = t.offset();
        assert!(small < 0. && small > -20., "{small}");
        t.on_scroll(-80., 0., Phase::Moved);
        let large = t.offset();
        assert!(large < small && large > -MAX_HINT, "{large}");
        t.on_scroll(0., 0., Phase::Ended);
        assert_eq!(t.offset(), 0.);
    }

    #[test]
    fn restart_mid_gesture_starts_fresh() {
        let mut t = SwipeTracker::default();
        t.on_scroll(0., 0., Phase::Started);
        t.on_scroll(-100., 0., Phase::Moved);
        // "may begin" followed by "began" both map to Started.
        t.on_scroll(0., 0., Phase::Started);
        assert_eq!(t.on_scroll(-100., 0., Phase::Moved), None);
    }
}
