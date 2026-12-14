//! When the window chrome shows: the close button, the title bar buttons and
//! the formatting pill's "T" show button, as one state. It follows the
//! pointer at once (no delay timer), and is held while something needs it.
//! AppKit may never report an exit (a scroll, then a fast move out), so
//! while the pointer alone shows the chrome its location is checked against
//! AppKit every [`POINTER_CHECK`]. Pure: the workspace feeds it the state
//! of the frame and what AppKit says.

use std::time::Duration;

/// How often AppKit is asked where the pointer is while [`checks_pointer`].
pub const POINTER_CHECK: Duration = Duration::from_millis(60);

/// What the chrome's visibility depends on.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ChromeInputs {
    /// The pointer is over the window (confirmed by AppKit on exits).
    pub pointer_inside: bool,
    /// A popup (⌘K, ⌘P, a pill menu, Settings) is open over the note.
    pub popup_open: bool,
    /// A chrome control (the "T" show button) has keyboard focus.
    pub chrome_focused: bool,
    /// A title bar drag is moving the window.
    pub dragging: bool,
}

/// Whether the chrome shows for `inputs`.
pub fn visible(inputs: ChromeInputs) -> bool {
    let ChromeInputs {
        pointer_inside,
        popup_open,
        chrome_focused,
        dragging,
    } = inputs;
    pointer_inside || popup_open || chrome_focused || dragging
}

/// Whether the pointer being inside should be checked against AppKit: it
/// is, as far as events go, and neither a popup (a pointer over an
/// overhanging popup is outside the note) nor a window drag (the window
/// moves with the pointer) holds the chrome.
pub fn checks_pointer(inputs: ChromeInputs) -> bool {
    inputs.pointer_inside && !inputs.popup_open && !inputs.dragging
}

/// Whether the pointer is inside after a check: `appkit` is where AppKit
/// has it now (`None`: unknown, no AppKit). AppKit only ever takes it out;
/// entering comes from mouse moves.
pub fn pointer_inside_after_check(inside: bool, appkit: Option<bool>) -> bool {
    inside && appkit != Some(false)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn follows_the_pointer_at_once() {
        let mut inputs = ChromeInputs::default();
        assert!(!visible(inputs), "starts hidden");
        inputs.pointer_inside = true;
        assert!(visible(inputs), "entry shows it");
        inputs.pointer_inside = false;
        assert!(!visible(inputs), "exit hides it, no delay");
    }

    #[test]
    fn a_popup_focus_or_drag_holds_it_with_the_pointer_outside() {
        for hold in [
            ChromeInputs {
                popup_open: true,
                ..Default::default()
            },
            ChromeInputs {
                chrome_focused: true,
                ..Default::default()
            },
            ChromeInputs {
                dragging: true,
                ..Default::default()
            },
        ] {
            assert!(visible(hold), "{hold:?}");
        }
    }

    #[test]
    fn appkit_is_asked_only_while_the_pointer_alone_shows_the_chrome() {
        let inside = ChromeInputs {
            pointer_inside: true,
            ..Default::default()
        };
        assert!(checks_pointer(inside));
        assert!(checks_pointer(ChromeInputs {
            chrome_focused: true,
            ..inside
        }));
        assert!(!checks_pointer(ChromeInputs::default()), "hidden: no check");
        for held in [
            ChromeInputs {
                popup_open: true,
                ..inside
            },
            ChromeInputs {
                dragging: true,
                ..inside
            },
        ] {
            assert!(!checks_pointer(held), "{held:?}");
        }
    }

    #[test]
    fn a_missed_exit_hides_the_chrome_on_the_next_check() {
        let mut inputs = ChromeInputs {
            pointer_inside: true,
            ..Default::default()
        };
        // No exit event came; AppKit has the pointer outside.
        inputs.pointer_inside = pointer_inside_after_check(inputs.pointer_inside, Some(false));
        assert!(!visible(inputs), "hidden at once");
        // Still inside, or no AppKit (tests): unchanged.
        assert!(pointer_inside_after_check(true, Some(true)));
        assert!(pointer_inside_after_check(true, None));
        // A check never shows it: entry comes from mouse moves.
        assert!(!pointer_inside_after_check(false, Some(true)));
    }
}
