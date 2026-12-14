//! Fit to Content (window auto-size): when the window height follows the note.
//!
//! Only a real text edit (or turning the mode on) resizes the window. Everything
//! else that moves the note's height (a list item dropped, a rewrap, a zoom, an
//! image loading) only becomes the new baseline the next edit compares with.
//! A manual height resize turns the mode off until it is turned on again.

/// The mode and what it last measured and asked for. Heights are window
/// heights that fit the note's content, already clamped to the window's
/// limits (the 200 pt minimum, the screen's visible height).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct AutoSize {
    /// Persisted as `settings.auto_size`.
    pub on: bool,
    /// The fit last measured: what the next edit is compared with.
    baseline: Option<f32>,
    /// The window height last asked for, until the frame reaches it or the
    /// request is cancelled: a frame change to it is never the user's.
    requested: Option<f32>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Event {
    /// ⇧⌘/ or the ⌘K entry "Fit to Content".
    Toggle,
    /// The note measured after a text edit (typing, a line break, deleting,
    /// paste, undo): `fit` is the window height its content needs.
    Edited { fit: f32 },
    /// The note measured after anything else that moved its height: a list
    /// item dropped (reordered, nested) or a drag cancelled, an image
    /// resized or loaded, a rewrap after a width change, a zoom.
    Reflowed { fit: f32 },
    /// A note measured for the first time since it was shown (startup, a
    /// switch to another note).
    Opened { fit: f32 },
    /// A list item drag started.
    DragStarted,
    /// The window was ordered out.
    Hidden,
    /// The user resized the window by its edge or corner.
    UserResized { height_changed: bool },
    /// A frame change Margin or AppKit made (auto-size, the frame restore,
    /// a screen change).
    ProgrammaticResized,
}

/// What the window must do after an event.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Action {
    None,
    /// Ask for this window height (keeping the top edge).
    Resize(f32),
    /// Drop the frame change still queued, if any.
    Cancel,
}

impl AutoSize {
    pub fn new(on: bool) -> Self {
        Self {
            on,
            ..Self::default()
        }
    }

    /// The window height last asked for and not yet reached or cancelled.
    pub fn requested(&self) -> Option<f32> {
        self.requested
    }

    /// The state after `event`, and what the window must do.
    pub fn step(self, event: Event) -> (Self, Action) {
        let mut next = self;
        let action = match event {
            Event::Toggle => {
                next.on = !self.on;
                if next.on {
                    next.resize_to(self.baseline)
                } else {
                    next.requested = None;
                    Action::Cancel
                }
            }
            Event::Edited { fit } => {
                next.baseline = Some(fit);
                if self.on && self.baseline != Some(fit) {
                    next.resize_to(Some(fit))
                } else {
                    Action::None
                }
            }
            Event::Reflowed { fit } => {
                next.baseline = Some(fit);
                Action::None
            }
            Event::Opened { fit } => {
                next.baseline = Some(fit);
                if self.on {
                    next.resize_to(Some(fit))
                } else {
                    Action::None
                }
            }
            Event::DragStarted | Event::Hidden => {
                next.requested = None;
                Action::Cancel
            }
            Event::UserResized {
                height_changed: true,
            } => {
                next.on = false;
                next.requested = None;
                Action::Cancel
            }
            Event::UserResized {
                height_changed: false,
            } => Action::None,
            Event::ProgrammaticResized => {
                next.requested = None;
                Action::None
            }
        };
        (next, action)
    }

    fn resize_to(&mut self, fit: Option<f32>) -> Action {
        match fit {
            Some(fit) => {
                self.requested = Some(fit);
                Action::Resize(fit)
            }
            None => Action::None,
        }
    }
}

/// Classifies a window size change from `prev` to `now` (width, height):
/// the user's when AppKit is in a live resize (`live`, `None` without
/// AppKit) and the height is not the one last asked for (`requested`), a
/// programmatic one otherwise; `None` for a move without a size change.
pub fn classify_resize(
    prev: [f32; 2],
    now: [f32; 2],
    live: Option<bool>,
    requested: Option<f32>,
) -> Option<Event> {
    let differs = |a: f32, b: f32| (a - b).abs() >= 0.5;
    let height_changed = differs(prev[1], now[1]);
    if !height_changed && !differs(prev[0], now[0]) {
        return None;
    }
    let asked = requested.is_some_and(|height| !differs(height, now[1]));
    if live == Some(false) || asked {
        Some(Event::ProgrammaticResized)
    } else {
        Some(Event::UserResized { height_changed })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A state measured at `fit`, with `on`, nothing asked for.
    fn measured(on: bool, fit: f32) -> AutoSize {
        AutoSize::new(on).step(Event::Reflowed { fit }).0
    }

    #[test]
    fn toggling_on_fits_at_once_and_off_cancels() {
        let (on, action) = measured(false, 400.).step(Event::Toggle);
        assert!(on.on);
        assert_eq!(action, Action::Resize(400.));
        assert_eq!(on.requested(), Some(400.));

        let (off, action) = on.step(Event::Toggle);
        assert!(!off.on);
        assert_eq!(action, Action::Cancel);
        assert_eq!(off.requested(), None);

        // Before the first measurement there is nothing to fit to yet: the
        // first measurement (`Opened`) does it.
        let (on, action) = AutoSize::new(false).step(Event::Toggle);
        assert!(on.on);
        assert_eq!(action, Action::None);
        assert_eq!(on.step(Event::Opened { fit: 300. }).1, Action::Resize(300.));
    }

    #[test]
    fn an_edit_that_changes_the_height_resizes_only_when_on() {
        let (next, action) = measured(true, 300.).step(Event::Edited { fit: 330. });
        assert_eq!(action, Action::Resize(330.));
        assert!(next.on);
        // Same height: nothing to do.
        assert_eq!(next.step(Event::Edited { fit: 330. }).1, Action::None);

        let (next, action) = measured(false, 300.).step(Event::Edited { fit: 330. });
        assert_eq!(action, Action::None);
        assert!(!next.on);
        assert_eq!(next.requested(), None);
    }

    #[test]
    fn a_drop_never_resizes_and_becomes_the_baseline() {
        for on in [false, true] {
            let (next, action) = measured(on, 300.).step(Event::Reflowed { fit: 270. });
            assert_eq!(action, Action::None, "on: {on}");
            assert_eq!(next.on, on, "the mode stays");
            // The next edit compares with the drop's height, and follows
            // the mode that was there.
            assert_eq!(next.step(Event::Edited { fit: 270. }).1, Action::None);
            let expected = if on {
                Action::Resize(300.)
            } else {
                Action::None
            };
            assert_eq!(next.step(Event::Edited { fit: 300. }).1, expected);
        }
    }

    #[test]
    fn a_shown_note_fits_only_when_on() {
        assert_eq!(
            measured(true, 300.).step(Event::Opened { fit: 500. }).1,
            Action::Resize(500.)
        );
        assert_eq!(
            measured(false, 300.).step(Event::Opened { fit: 500. }).1,
            Action::None
        );
    }

    #[test]
    fn a_drag_start_or_hiding_cancels_a_queued_resize_and_keeps_the_mode() {
        let (asked, _) = measured(true, 300.).step(Event::Edited { fit: 340. });
        for event in [Event::DragStarted, Event::Hidden] {
            let (next, action) = asked.step(event);
            assert_eq!(action, Action::Cancel);
            assert!(next.on);
            assert_eq!(next.requested(), None);
        }
    }

    #[test]
    fn a_manual_height_resize_turns_off_and_cancels_until_toggled() {
        let (asked, _) = measured(true, 300.).step(Event::Edited { fit: 340. });
        let (off, action) = asked.step(Event::UserResized {
            height_changed: true,
        });
        assert!(!off.on);
        assert_eq!(action, Action::Cancel);
        assert_eq!(off.requested(), None);
        // Edits no longer resize; only Toggle or Fit turn it back on.
        assert_eq!(off.step(Event::Edited { fit: 380. }).1, Action::None);
        let (on, action) = off.step(Event::Edited { fit: 380. }).0.step(Event::Toggle);
        assert!(on.on);
        assert_eq!(action, Action::Resize(380.));
    }

    #[test]
    fn a_width_only_resize_changes_nothing() {
        for on in [false, true] {
            let (asked, _) = measured(on, 300.).step(Event::Edited { fit: 340. });
            let (next, action) = asked.step(Event::UserResized {
                height_changed: false,
            });
            assert_eq!(next, asked);
            assert_eq!(action, Action::None);
        }
    }

    #[test]
    fn a_programmatic_resize_keeps_the_mode_and_settles_the_request() {
        let (asked, _) = measured(true, 300.).step(Event::Edited { fit: 340. });
        let (next, action) = asked.step(Event::ProgrammaticResized);
        assert_eq!(action, Action::None);
        assert!(next.on);
        assert_eq!(next.requested(), None);
    }

    #[test]
    fn live_resize_decides_who_resized() {
        let prev = [400., 300.];
        // AppKit says: the user drags an edge.
        assert_eq!(
            classify_resize(prev, [400., 360.], Some(true), None),
            Some(Event::UserResized {
                height_changed: true
            })
        );
        assert_eq!(
            classify_resize(prev, [460., 300.], Some(true), None),
            Some(Event::UserResized {
                height_changed: false
            })
        );
        // Not in a live resize: a frame change Margin or AppKit made, even
        // to a height nobody asked for (screen clamp, frame restore).
        assert_eq!(
            classify_resize(prev, [400., 360.], Some(false), None),
            Some(Event::ProgrammaticResized)
        );
        // A queued auto-size landing during a live resize is still ours.
        assert_eq!(
            classify_resize(prev, [400., 340.], Some(true), Some(340.)),
            Some(Event::ProgrammaticResized)
        );
        // A move: nothing.
        assert_eq!(
            classify_resize(prev, [400.2, 300.3], Some(true), None),
            None
        );
    }

    #[test]
    fn without_appkit_the_requested_height_decides() {
        let prev = [400., 300.];
        assert_eq!(
            classify_resize(prev, [400., 340.], None, Some(340.)),
            Some(Event::ProgrammaticResized)
        );
        assert_eq!(
            classify_resize(prev, [400., 360.], None, Some(340.)),
            Some(Event::UserResized {
                height_changed: true
            })
        );
        assert_eq!(
            classify_resize(prev, [480., 300.], None, None),
            Some(Event::UserResized {
                height_changed: false
            })
        );
    }
}
