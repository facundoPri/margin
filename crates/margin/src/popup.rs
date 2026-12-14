//! The popup host: a panel of its own floating over the note (⌘K actions,
//! the ⌘P notes browser, the formatting pill's menus, Settings), so it can
//! leave the note's bounds and gets the system's blur, shadow and corners.
//!
//! A [`Popup`] owns one child GPUI window (`WindowKind::PopUp`, no titlebar,
//! transparent) whose root hosts one view built inside it. On macOS it opens
//! hidden, gets its material, draws its first frame, and only then is
//! attached to the note with `addChildWindow` (so it follows the note's
//! moves) and made key; see [`crate::macos::show_popup`]. Where it goes is
//! the pure [`place`].

use std::cell::Cell;
use std::rc::Rc;

use gpui_kit::prelude::*;
use gpui_kit::{
    Action, AnyView, AnyWindowHandle, App, Bounds, Context, Entity, Focusable, Pixels, Render,
    Size, Subscription, Window, WindowBackgroundAppearance, WindowBounds, WindowHandle, WindowKind,
    WindowOptions, div, px,
};

use crate::{macos, theme};

/// Where a popup sits relative to the note window.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Placement {
    /// Centered on the note horizontally, its top [`theme::POPOVER_TOP`]
    /// below the note's top (just under the title bar); it may hang past
    /// the note's bottom.
    Below,
    /// A pill menu over its button, `[x, y, width, height]` in points with
    /// `x`, `y` its top-left measured from the note's bottom-right corner
    /// (y down, so both are negative), where the pill is anchored: the menu
    /// follows the button on any resize. Above the button, centered on it,
    /// flipped below it when there is no room above.
    Around { button: [f32; 4] },
}

/// Gap between a pill menu and its button.
const BUTTON_GAP: f32 = 6.;

/// The frame of a `size` popup with `placement` over a note whose frame is
/// `parent`, kept [`theme::POPOVER_MARGIN`] inside `visible` (the visible
/// frame of the note's screen): shrunk to fit it, then moved onto it. Rects
/// are AppKit screen rects `[x, y, width, height]`, y up.
pub fn place(
    parent: [f32; 4],
    size: [f32; 2],
    placement: Placement,
    visible: [f32; 4],
) -> [f32; 4] {
    let [x0, y0, w0, h0] = parent;
    let [vx, vy, vw, vh] = visible;
    let margin = theme::POPOVER_MARGIN;
    let w = size[0].min(vw - 2. * margin).max(0.);
    let h = size[1].min(vh - 2. * margin).max(0.);
    let parent_top = y0 + h0;
    let (x, y) = match placement {
        Placement::Below => (x0 + (w0 - w) / 2., parent_top - theme::POPOVER_TOP - h),
        Placement::Around {
            button: [bx, by, bw, bh],
        } => {
            let top = y0 - by;
            let above = top + BUTTON_GAP;
            let y = if above + h <= vy + vh - margin {
                above
            } else {
                top - bh - BUTTON_GAP - h
            };
            (x0 + w0 + bx + (bw - w) / 2., y)
        }
    };
    [
        x.min(vx + vw - margin - w).max(vx + margin),
        y.min(vy + vh - margin - h).max(vy + margin),
        w,
        h,
    ]
}

/// `frame`, a placed popup, made `height` tall with its top kept (it grows
/// and shrinks downwards), or `None` when that would run past
/// [`theme::POPOVER_MARGIN`] above the bottom of `visible`: the popup is
/// then placed from scratch ([`place`]), pushed up to stay whole. A stale
/// `frame` from another screen gives `None` too. AppKit rects, y up.
pub fn resize_keeping_top(frame: [f32; 4], height: f32, visible: [f32; 4]) -> Option<[f32; 4]> {
    let [x, y, w, h] = frame;
    let top = y + h;
    let fits = top - height >= visible[1] + theme::POPOVER_MARGIN
        && top <= visible[1] + visible[3]
        && height > 0.;
    fits.then_some([x, top - height, w, height])
}

/// One popup window hosting `view`.
pub struct Popup<V: 'static> {
    host: PopupHost,
    view: Entity<V>,
}

impl<V: 'static> std::ops::Deref for Popup<V> {
    type Target = PopupHost;

    fn deref(&self) -> &PopupHost {
        &self.host
    }
}

impl<V: 'static> std::ops::DerefMut for Popup<V> {
    fn deref_mut(&mut self) -> &mut PopupHost {
        &mut self.host
    }
}

/// The window side of a [`Popup`], whatever view it hosts.
pub struct PopupHost {
    window: WindowHandle<PopupRoot>,
    placement: Placement,
    size: Size<Pixels>,
    /// The AppKit frame it was last placed at (none in tests).
    frame: Cell<Option<[f32; 4]>>,
}

impl<V: Render + Focusable> Popup<V> {
    /// Opens a `size` popup over `parent` at `placement`, with the view
    /// `build` makes inside it focused, and makes it the key window.
    pub fn open(
        parent: &mut Window,
        placement: Placement,
        size: Size<Pixels>,
        build: impl FnOnce(&mut Window, &mut App) -> Entity<V>,
        cx: &mut App,
    ) -> Self {
        let frame = macos::popup_screen(parent).map(|(note, visible)| {
            place(
                note,
                [size.width.as_f32(), size.height.as_f32()],
                placement,
                visible,
            )
        });
        let bounds = Bounds {
            origin: parent.bounds().origin,
            size: frame.map_or(size, |[_, _, w, h]| gpui_kit::size(px(w), px(h))),
        };
        let parent_handle = parent.window_handle();
        let mut built = None;
        let window = cx
            .open_window(
                WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(bounds)),
                    titlebar: None,
                    focus: false,
                    show: false,
                    kind: WindowKind::PopUp,
                    is_movable: false,
                    app_owns_titlebar_drag: true,
                    is_resizable: false,
                    is_minimizable: false,
                    window_background: WindowBackgroundAppearance::Transparent,
                    ..Default::default()
                },
                |window, cx| {
                    let view = build(window, cx);
                    window.focus(&view.focus_handle(cx), cx);
                    built = Some(view.clone());
                    cx.new(|cx| PopupRoot::new(view.into(), parent_handle, window, cx))
                },
            )
            .expect("open a popup window");
        window
            .update(cx, |_, window, cx| {
                macos::apply_material(window, &theme::active_spec(), theme::is_dark());
                if !macos::show_popup(parent, window, frame, cx) {
                    // No AppKit window (tests): key status through GPUI.
                    window.activate_window();
                }
            })
            .ok();
        Self {
            host: PopupHost {
                window,
                placement,
                size,
                frame: Cell::new(frame),
            },
            view: built.expect("open_window ran its build closure"),
        }
    }

    pub fn view(&self) -> &Entity<V> {
        &self.view
    }
}

impl PopupHost {
    /// The popup's window (tests drive keys into it).
    pub fn window(&self) -> AnyWindowHandle {
        self.window.into()
    }

    pub fn placement(&self) -> Placement {
        self.placement
    }

    /// Whether the popup has the keyboard, as GPUI last heard: it is the key
    /// window, or it has not become key yet since it opened (key status
    /// arrives a turn later, so a just-opened popup is not "blurred").
    pub fn holds_key(&self, cx: &mut App) -> bool {
        self.window
            .update(cx, |root, window, _| {
                window.is_window_active() || !root.was_key
            })
            .unwrap_or(false)
    }

    /// Makes the popup the key window again (after a system modal).
    pub fn make_key(&self, cx: &mut App) {
        self.window
            .update(cx, |_, window, _| window.activate_window())
            .ok();
    }

    /// Calls `f` whenever the popup gains or loses key status.
    pub fn on_key_change(&self, cx: &mut App, f: impl Fn(&mut App) + 'static) {
        self.window
            .update(cx, |root, _, _| root.on_key = Some(Rc::new(f)))
            .ok();
    }

    /// Moves the popup to `placement` over `parent`.
    pub fn set_placement(&mut self, placement: Placement, parent: &Window, cx: &mut App) {
        self.placement = placement;
        self.reposition(parent, cx);
    }

    /// The size asked for (the window's may be smaller on a small screen).
    pub fn size(&self) -> Size<Pixels> {
        self.size
    }

    /// Resizes the popup to `size` over `parent`. A height-only change of a
    /// popup [`Placement::Below`] keeps its top (see [`resize_keeping_top`]),
    /// so filtering never makes it jump; anything else places it again.
    pub fn set_size(&mut self, size: Size<Pixels>, parent: &Window, cx: &mut App) {
        if self.size == size {
            return;
        }
        let height_only = size.width == self.size.width && self.placement == Placement::Below;
        self.size = size;
        let kept = match (height_only, self.frame.get(), macos::popup_screen(parent)) {
            (true, Some(frame), Some((_, visible))) => {
                resize_keeping_top(frame, size.height.as_f32(), visible)
            }
            _ => None,
        };
        match kept {
            Some(frame) => self.apply(frame, cx),
            None => {
                if !self.reposition(parent, cx) {
                    // No AppKit window (tests): the GPUI window's own frame.
                    self.window
                        .update(cx, |_, window, _| window.resize(size))
                        .ok();
                }
            }
        }
    }

    /// Places the popup again over `parent` (the note moved or was resized);
    /// false without AppKit windows (tests), where nothing happens.
    pub fn reposition(&self, parent: &Window, cx: &mut App) -> bool {
        let Some((note, visible)) = macos::popup_screen(parent) else {
            return false;
        };
        let size = [self.size.width.as_f32(), self.size.height.as_f32()];
        self.apply(place(note, size, self.placement, visible), cx);
        true
    }

    /// Moves the popup's AppKit window to `frame`.
    fn apply(&self, frame: [f32; 4], cx: &mut App) {
        self.frame.set(Some(frame));
        self.window
            .update(cx, |_, window, cx| {
                macos::set_popup_frame(window, frame, cx)
            })
            .ok();
    }

    /// Detaches and removes the popup. Key status goes back to `parent` when
    /// the popup had it (not when another app took it).
    pub fn close(&self, parent: &mut Window, cx: &mut App) {
        self.window
            .update(cx, |_, window, _| {
                let key = window.is_window_active();
                // The fallback runs in tests only: AppKit closing gives key
                // back itself.
                if !macos::close_popup(parent, window, key) && key {
                    parent.activate_window();
                }
                window.remove_window();
            })
            .ok();
    }
}

/// Called when the popup gains or loses key status.
type KeyListener = Rc<dyn Fn(&mut App)>;

/// The popup window's root: the hosted view under the workspace's key
/// context, so the note's shortcuts (⌘K, ⌘P, ⌘N…) work while the popup has
/// the keyboard; they run on the note.
pub struct PopupRoot {
    content: AnyView,
    parent: AnyWindowHandle,
    on_key: Option<KeyListener>,
    /// The popup has been the key window since it opened.
    was_key: bool,
    _activation: Subscription,
}

impl PopupRoot {
    fn new(
        content: AnyView,
        parent: AnyWindowHandle,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let activation = cx.observe_window_activation(window, |this, window, cx| {
            this.was_key |= window.is_window_active();
            if let Some(on_key) = this.on_key.clone() {
                on_key(cx);
            }
        });
        Self {
            content,
            parent,
            on_key: None,
            was_key: false,
            _activation: activation,
        }
    }
}

impl Render for PopupRoot {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let parent = self.parent;
        crate::workspace::note_actions().into_iter().fold(
            div()
                .id("popup")
                .key_context(crate::workspace::KEY_CONTEXT)
                .size_full()
                .flex()
                .flex_col()
                .text_color(theme::text())
                .child(self.content.clone()),
            move |root, action| {
                root.on_boxed_action(&*action, move |action: &dyn Action, _, cx| {
                    let action = action.boxed_clone();
                    parent
                        .update(cx, |_, window, cx| window.dispatch_action(action, cx))
                        .ok();
                })
            },
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A 1512×944 laptop screen (visible frame below the menu bar).
    const SCREEN: [f32; 4] = [0., 0., 1512., 944.];
    const M: f32 = theme::POPOVER_MARGIN;

    #[test]
    fn below_centers_on_the_note_under_the_title_bar_and_may_overhang() {
        // A short 320 pt note: the panel hangs far past its bottom.
        let note = [400., 500., 320., 200.];
        let [x, y, w, h] = place(note, [320., 420.], Placement::Below, SCREEN);
        assert_eq!((w, h), (320., 420.));
        assert_eq!(x, 400.);
        assert_eq!(y + h, 700. - theme::POPOVER_TOP, "top under the bar");
        assert!(y < note[1], "overhangs the note");
        // Wider than the note: still centered on it.
        let [x, ..] = place(note, [400., 300.], Placement::Below, SCREEN);
        assert_eq!(x + 200., 400. + 160.);
    }

    #[test]
    fn below_is_clamped_to_the_visible_frame_on_every_edge() {
        let size = [360., 440.];
        // Note near the bottom: pushed up, still on screen.
        let [_, y, ..] = place([500., 10., 400., 300.], size, Placement::Below, SCREEN);
        assert_eq!(y, M);
        // Near the left and right edges.
        let [x, ..] = place([-100., 400., 320., 300.], size, Placement::Below, SCREEN);
        assert_eq!(x, M);
        let [x, _, w, _] = place([1400., 400., 320., 300.], size, Placement::Below, SCREEN);
        assert_eq!(x + w, 1512. - M);
        // A note dragged above the visible top (under the menu bar).
        let [_, y, _, h] = place([500., 900., 320., 300.], size, Placement::Below, SCREEN);
        assert_eq!(y + h, 944. - M);
    }

    #[test]
    fn a_below_popup_keeps_its_top_when_its_height_changes() {
        let note = [400., 300., 320., 400.];
        let top = |h: f32| {
            let [x, y, w, h] = place(note, [360., h], Placement::Below, SCREEN);
            (x, w, y + h)
        };
        assert_eq!(top(254.), top(440.), "grows and shrinks downwards");
        assert_eq!(top(106.), top(440.));

        // A note low on the screen: opened short, the panel hangs from the
        // bar; filtering grows and shrinks it from that same top while it
        // fits above the screen's bottom margin.
        let low = [400., 20., 320., 300.];
        let bar = 320. - theme::POPOVER_TOP;
        let opened = place(low, [360., 106.], Placement::Below, SCREEN);
        assert_eq!(opened[1] + opened[3], bar);
        let mut frame = opened;
        for height in [254., 106., bar - M, 180.] {
            frame = resize_keeping_top(frame, height, SCREEN).expect("fits");
            assert_eq!(frame[1] + frame[3], bar, "same top at {height}");
            assert_eq!((frame[0], frame[2]), (opened[0], opened[2]));
            assert_eq!(frame[3], height);
        }
        // Taller than the room below: placed from scratch instead (never
        // cut short, never zero high); so is a frame from another screen.
        assert_eq!(resize_keeping_top(frame, 440., SCREEN), None);
        assert_eq!(
            resize_keeping_top([0., -500., 360., 200.], 106., SCREEN),
            None
        );
        assert_eq!(resize_keeping_top(frame, 0., SCREEN), None);

        // The note moving or resizing places it from scratch: the tall
        // panel is then pushed up to stay whole on screen.
        let [_, y, _, h] = place(low, [360., 440.], Placement::Below, SCREEN);
        assert_eq!((y, h), (M, 440.));
        assert!(y + h > bar);
        let moved = [400., 400., 320., 300.];
        let [_, y, _, h] = place(moved, [360., 440.], Placement::Below, SCREEN);
        assert_eq!(y + h, 700. - theme::POPOVER_TOP);
    }

    #[test]
    fn a_popup_larger_than_the_screen_shrinks_to_fit() {
        let small = [0., 0., 800., 500.];
        let frame = place(
            [100., 100., 400., 300.],
            [440., 560.],
            Placement::Below,
            small,
        );
        assert_eq!(frame[3], 500. - 2. * M);
        assert_eq!(frame[1], M);
    }

    #[test]
    fn around_sits_above_its_button_and_flips_below_without_room() {
        // A 320×400 note at (200, 300); the button's top-left is 100 pt in
        // from its left and 360 pt down from its top, i.e. (-220, -40) from
        // its bottom-right corner.
        let note = [200., 300., 320., 400.];
        let button = [-220., -40., 26., 22.];
        let [x, y, w, _] = place(note, [200., 120.], Placement::Around { button }, SCREEN);
        assert_eq!(x + w / 2., 200. + 113., "centered on the button");
        assert_eq!(y, 700. - 360. + BUTTON_GAP, "just above the button");
        // A note at the top of the screen with the button near its top:
        // no room above, so the menu opens below the button.
        let high = [200., 544., 320., 400.];
        let button = [-220., -390., 26., 22.];
        let [_, y, _, h] = place(high, [200., 120.], Placement::Around { button }, SCREEN);
        assert_eq!(y + h, 944. - 10. - 22. - BUTTON_GAP);
    }

    #[test]
    fn around_follows_its_button_in_the_corner_when_the_note_resizes() {
        let button = [-60., -40., 24., 22.];
        let size = [200., 120.];
        let small = place(
            [200., 300., 320., 400.],
            size,
            Placement::Around { button },
            SCREEN,
        );
        // Wider to the right and taller downwards (auto-size keeps the top).
        let large = place(
            [200., 200., 900., 500.],
            size,
            Placement::Around { button },
            SCREEN,
        );
        assert_eq!(
            large[0] - small[0],
            900. - 320.,
            "moved right with the corner"
        );
        assert_eq!(
            large[1] - small[1],
            200. - 300.,
            "moved down with the bottom"
        );
        assert_eq!(&large[2..], &small[2..]);
    }

    #[test]
    fn placement_uses_the_notes_own_screen() {
        // A second screen left of the laptop, lower origin.
        let external = [-2560., -200., 2560., 1415.];
        let note = [-2500., 0., 320., 300.];
        let [x, y, w, h] = place(note, [320., 420.], Placement::Below, external);
        assert_eq!(x, -2500., "centered on the note, inside its screen");
        assert!(y >= -200. + M && y + h <= 300. - theme::POPOVER_TOP + 0.01);
        assert_eq!(w, 320.);
        // Right at that screen's left edge: clamped to it, not the laptop.
        let [x, ..] = place(
            [-2600., 0., 320., 300.],
            [360., 420.],
            Placement::Below,
            external,
        );
        assert_eq!(x, -2560. + M);
    }
}
