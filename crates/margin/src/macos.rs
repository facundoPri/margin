//! AppKit boundary: window show/hide, status item. Main thread only.
//!
//! GPUI opens the window as `WindowKind::PopUp`: a non-activating `NSPanel` at
//! pop-up level that joins all Spaces as a full-screen auxiliary, so it floats
//! over other apps' full-screen Spaces. Here we only order it in and out.

use gpui_kit::{ActivationPolicy, App, Window};

/// No Dock icon, no app switcher entry; call once at startup.
pub fn configure_app(cx: &mut App) {
    cx.set_activation_policy(ActivationPolicy::Accessory);
}

/// GPUI's own Metal-backed view (it takes keyboard input).
#[cfg(target_os = "macos")]
fn gpui_view(window: &Window) -> Option<objc2::rc::Retained<objc2_app_kit::NSView>> {
    use objc2_app_kit::NSView;
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    let handle = HasWindowHandle::window_handle(window).ok()?;
    let RawWindowHandle::AppKit(handle) = handle.as_raw() else {
        return None;
    };
    // SAFETY: GPUI exposes its live NSView through the handle; we are on the
    // main thread, and retaining it keeps it alive while we use it.
    let view: &NSView = unsafe { handle.ns_view.cast::<NSView>().as_ref() };
    Some(objc2::Message::retain(view))
}

#[cfg(target_os = "macos")]
fn ns_window(window: &Window) -> Option<objc2::rc::Retained<objc2_app_kit::NSWindow>> {
    gpui_view(window)?.window()
}

/// One-time panel setup after the window opens: no show/hide animation
/// (GPUI asks for the utility-window zoom-fade), only the red traffic
/// light (it hides the panel; minimize and zoom are hidden, not drawn), and
/// no tiling: the panel is never placed into a tile. (Edge-drag tiling on
/// macOS 15+ is driven by the system window drag, which Margin does not
/// use: see [`begin_window_drag`].)
pub fn configure_window(window: &Window) {
    #[cfg(target_os = "macos")]
    if let Some(ns) = ns_window(window) {
        use objc2_app_kit::{NSWindowAnimationBehavior, NSWindowCollectionBehavior};
        ns.setAnimationBehavior(NSWindowAnimationBehavior::None);
        ns.setCollectionBehavior(
            ns.collectionBehavior() | NSWindowCollectionBehavior::FullScreenDisallowsTiling,
        );
        hide_extra_buttons(&ns);
    }
    let _ = window;
}

/// Hides miniaturize and zoom (AppKit may recreate them on a titlebar
/// re-layout, so this runs with every placement).
#[cfg(target_os = "macos")]
fn hide_extra_buttons(ns: &objc2_app_kit::NSWindow) {
    use objc2_app_kit::NSWindowButton;
    for kind in [
        NSWindowButton::MiniaturizeButton,
        NSWindowButton::ZoomButton,
    ] {
        if let Some(button) = ns.standardWindowButton(kind)
            && !button.isHidden()
        {
            button.setHidden(true);
        }
    }
}

/// Whether [`configure_window`] turned the show/hide animation off.
pub fn window_animates(window: &Window) -> Option<bool> {
    #[cfg(target_os = "macos")]
    if let Some(ns) = ns_window(window) {
        use objc2_app_kit::NSWindowAnimationBehavior;
        return Some(ns.animationBehavior() != NSWindowAnimationBehavior::None);
    }
    let _ = window;
    None
}

/// Lays the close button out like Raycast (its center on the title bar's
/// center line, `TRAFFIC_LIGHT_POSITION.0` from the left) and shows or hides it
/// (`hidden`, so a hidden button takes no clicks; alpha does not reach it on
/// macOS 26). Miniaturize and zoom stay hidden.
///
/// AppKit lays the titlebar out again on resize, key changes, ordering in and
/// unhiding, and GPUI moves the buttons itself on the same events, so call
/// this every frame (it only writes what changed). GPUI's own placement is
/// kept on the same spot: its position is set from the button's real
/// height ([`traffic_light_offset`]). Each call runs AppKit's pending
/// titlebar layout first and places the button after it, so it is never
/// displayed at AppKit's default spot.
pub fn layout_traffic_lights(window: &Window, visible: bool) {
    #[cfg(target_os = "macos")]
    if let Some(ns) = ns_window(window) {
        use objc2_app_kit::NSWindowButton;
        if let Some(close) = ns.standardWindowButton(NSWindowButton::CloseButton) {
            let height = close.frame().size.height as f32;
            let y = traffic_light_offset(crate::theme::TITLE_BAR_HEIGHT, height);
            let position = gpui_kit::point(
                gpui_kit::px(crate::theme::TRAFFIC_LIGHT_POSITION.0),
                gpui_kit::px(y),
            );
            if LIGHT_POSITION.get() != Some(position) {
                LIGHT_POSITION.set(Some(position));
                window.set_traffic_light_position(position);
            }
        }
        place_traffic_lights(&ns, Some(visible));
    }
    let _ = (window, visible);
}

#[cfg(target_os = "macos")]
thread_local! {
    /// The position last handed to GPUI (one note window).
    static LIGHT_POSITION: std::cell::Cell<Option<gpui_kit::Point<gpui_kit::Pixels>>> =
        const { std::cell::Cell::new(None) };
}

/// Offset of a `button`-tall traffic light from the bottom of a `bar`-tall
/// titlebar container (and, the same, from the window top, which is how
/// GPUI's position counts), so its center sits on the bar's center line.
pub fn traffic_light_offset(bar: f32, button: f32) -> f32 {
    (bar - button) / 2.
}

/// Positions the close button; `visible` also shows or hides it.
///
/// Unhiding the button makes AppKit lay the titlebar out again, and that
/// pass resets the titlebar container to its default height at the top of
/// the window, carrying the button ~20 pt up for a frame. So the container
/// and the button are placed, the button unhidden, AppKit's pending layout
/// of the frame view run at once, and both placed again: the first frame
/// that shows the button already has it in place.
#[cfg(target_os = "macos")]
fn place_traffic_lights(ns: &objc2_app_kit::NSWindow, visible: Option<bool>) {
    use objc2_app_kit::NSWindowButton;
    use objc2_foundation::{NSPoint, NSRect, NSSize};
    let bar = f64::from(crate::theme::TITLE_BAR_HEIGHT);
    hide_extra_buttons(ns);
    let Some(close) = ns.standardWindowButton(NSWindowButton::CloseButton) else {
        return;
    };
    // SAFETY: AppKit returns retained superviews of a live button:
    // NSTitlebarView inside NSTitlebarContainerView, inside the frame view.
    let container =
        unsafe { close.superview() }.and_then(|titlebar| unsafe { titlebar.superview() });
    // Returns whether anything had moved (AppKit laid the titlebar out).
    let place = || {
        let mut moved = false;
        if let Some(container) = &container {
            let size = ns.frame().size;
            let frame = NSRect::new(
                NSPoint::new(0., size.height - bar),
                NSSize::new(size.width, bar),
            );
            if container.frame() != frame {
                container.setFrame(frame);
                moved = true;
            }
        }
        // The container is not flipped: y counts from the bar's bottom.
        let height = close.frame().size.height as f32;
        let origin = NSPoint::new(
            f64::from(crate::theme::TRAFFIC_LIGHT_POSITION.0),
            f64::from(traffic_light_offset(bar as f32, height)),
        );
        if close.frame().origin != origin {
            close.setFrameOrigin(origin);
            moved = true;
        }
        moved
    };
    let mut changed = place();
    if let Some(visible) = visible
        && close.isHidden() == visible
    {
        close.setHidden(!visible);
        changed = true;
    }
    // Only after a change (unhiding, or a layout AppKit ran on resize or a
    // key change): flush AppKit's queued layout from the frame view down, so
    // it cannot run after us, then place again. Steady frames touch nothing.
    // SAFETY: the superview of a live titlebar container, on the main thread.
    if changed && let Some(frame_view) = container.as_ref().and_then(|c| unsafe { c.superview() }) {
        frame_view.layoutSubtreeIfNeeded();
        place();
    }
}

/// What a popup over `parent` is placed against: the note's AppKit frame
/// and the visible frame of its screen; `None` without an AppKit window
/// (tests).
pub fn popup_screen(parent: &Window) -> Option<([f32; 4], [f32; 4])> {
    #[cfg(target_os = "macos")]
    if let Some(ns) = ns_window(parent) {
        let visible = ns
            .screen()
            .map(|screen| rect_of(screen.visibleFrame()))
            .or_else(|| visible_frames().first().copied())?;
        return Some((rect_of(ns.frame()), visible));
    }
    let _ = parent;
    None
}

/// Shows a popup over `parent`: with no animation, at `frame`, its first
/// frame drawn while still ordered out, then attached as a child of the
/// note (it follows the note's moves) and made key. Runs from a foreground
/// task, like [`show_window_fresh`], unless the popup was closed before it
/// ran. Returns false without AppKit windows (tests), where nothing happens.
pub fn show_popup(parent: &Window, popup: &Window, frame: Option<[f32; 4]>, cx: &App) -> bool {
    #[cfg(target_os = "macos")]
    if let (Some(parent), Some(ns), Some(view)) =
        (ns_window(parent), ns_window(popup), gpui_view(popup))
    {
        use objc2_app_kit::{NSWindowAnimationBehavior, NSWindowOrderingMode};
        ns.setAnimationBehavior(NSWindowAnimationBehavior::None);
        let handle = popup.window_handle();
        cx.spawn(async move |cx| {
            // Opened and closed in one turn (⌘K then Esc, queued): its
            // GPUI window is gone, so it must never show or take key.
            if handle.update(cx, |_, _, _| ()).is_err() {
                return;
            }
            if let Some(frame) = frame {
                ns.setFrame_display(ns_rect(frame), false);
            }
            view.setNeedsDisplay(true);
            ns.displayIfNeeded();
            // SAFETY: both are live windows on the main thread; AppKit keeps
            // the child until `removeChildWindow`.
            unsafe { parent.addChildWindow_ordered(&ns, NSWindowOrderingMode::Above) };
            ns.orderFrontRegardless();
            ns.makeKeyWindow();
            ns.invalidateShadow();
        })
        .detach();
        return true;
    }
    let _ = (parent, popup, frame, cx);
    false
}

/// Moves a shown popup to `frame` (from [`crate::popup::place`]).
pub fn set_popup_frame(popup: &Window, frame: [f32; 4], cx: &App) {
    #[cfg(target_os = "macos")]
    change_frame_later(popup, cx, move |current| {
        (current != frame).then_some(frame)
    });
    let _ = (popup, frame, cx);
}

/// Detaches a popup from `parent` and orders it out, then, when the popup
/// was `key`, makes the note key again if it is on screen. Returns false
/// without AppKit windows.
pub fn close_popup(parent: &Window, popup: &Window, key: bool) -> bool {
    #[cfg(target_os = "macos")]
    if let (Some(parent), Some(ns)) = (ns_window(parent), ns_window(popup)) {
        parent.removeChildWindow(&ns);
        ns.orderOut(None);
        if key && parent.isVisible() {
            parent.makeKeyWindow();
        }
        return true;
    }
    let _ = (parent, popup, key);
    false
}

/// Whether the pointer is over the window's frame right now, from AppKit
/// (not from the event stream); `None` off macOS.
pub fn pointer_in_window(window: &Window) -> Option<bool> {
    #[cfg(target_os = "macos")]
    if let Some(ns) = ns_window(window) {
        let p = ns.mouseLocationOutsideOfEventStream();
        let size = ns.frame().size;
        return Some(p.x >= 0. && p.y >= 0. && p.x < size.width && p.y < size.height);
    }
    let _ = window;
    None
}

#[cfg(target_os = "macos")]
fn rect_of(r: objc2_foundation::NSRect) -> [f32; 4] {
    [
        r.origin.x as f32,
        r.origin.y as f32,
        r.size.width as f32,
        r.size.height as f32,
    ]
}

#[cfg(target_os = "macos")]
fn ns_rect([x, y, w, h]: [f32; 4]) -> objc2_foundation::NSRect {
    use objc2_foundation::{NSPoint, NSRect, NSSize};
    NSRect::new(
        NSPoint::new(x.into(), y.into()),
        NSSize::new(w.into(), h.into()),
    )
}

/// (Full frame, visible frame) of every screen, the primary first.
#[cfg(target_os = "macos")]
fn screen_frames() -> Vec<([f32; 4], [f32; 4])> {
    use objc2_app_kit::NSScreen;
    let Some(mtm) = objc2_foundation::MainThreadMarker::new() else {
        return Vec::new();
    };
    NSScreen::screens(mtm)
        .iter()
        .map(|screen| (rect_of(screen.frame()), rect_of(screen.visibleFrame())))
        .collect()
}

/// Visible frames of every screen, the primary first.
#[cfg(target_os = "macos")]
fn visible_frames() -> Vec<[f32; 4]> {
    use objc2_app_kit::NSScreen;
    let Some(mtm) = objc2_foundation::MainThreadMarker::new() else {
        return Vec::new();
    };
    NSScreen::screens(mtm)
        .iter()
        .map(|screen| rect_of(screen.visibleFrame()))
        .collect()
}

/// Runs a window frame change from a foreground task, never inside an App
/// update. GPUI learns of a new frame through the view's resize and move
/// callbacks, which update the window; from inside an update (a render or
/// paint, a deferred callback, an event handler) they fail on the borrowed
/// App and GPUI keeps the old viewport, painting the old size into the new
/// frame (an unpainted strip after a grow, a clipped pill after a shrink).
/// `frame` computes the new frame from the current one at that time; `None`
/// leaves it.
#[cfg(target_os = "macos")]
fn change_frame_later(
    window: &Window,
    cx: &App,
    frame: impl FnOnce([f32; 4]) -> Option<[f32; 4]> + 'static,
) {
    if let Some(task) = frame_change_task(window, cx, frame) {
        task.detach();
    }
}

/// [`change_frame_later`], returning the task: dropping it before it ran
/// cancels the frame change.
#[cfg(target_os = "macos")]
fn frame_change_task(
    window: &Window,
    cx: &App,
    frame: impl FnOnce([f32; 4]) -> Option<[f32; 4]> + 'static,
) -> Option<gpui_kit::Task<()>> {
    let ns = ns_window(window)?;
    Some(cx.spawn(async move |_| {
        if let Some(rect) = frame(rect_of(ns.frame())) {
            ns.setFrame_display(ns_rect(rect), true);
        }
    }))
}

/// Resizes the window to `height` points tall (clamped to the minimum and
/// the visible height of its screen), keeping its top edge. Applied from a
/// foreground task, so GPUI resizes its viewport with the frame; dropping
/// the returned task before it ran cancels the resize (it is ready at once
/// without AppKit).
pub fn set_window_height(window: &Window, height: f32, cx: &App) -> gpui_kit::Task<()> {
    #[cfg(target_os = "macos")]
    if let Some(screen) = ns_window(window).and_then(|ns| ns.screen()) {
        let screen = rect_of(screen.visibleFrame());
        if let Some(task) = frame_change_task(window, cx, move |frame| {
            resized_frame(frame, height, screen)
        }) {
            return task;
        }
    }
    let _ = (window, height, cx);
    gpui_kit::Task::ready(())
}

/// The visible height of the window's screen (menu bar and Dock excluded),
/// `None` without AppKit.
pub fn screen_height(window: &Window) -> Option<f32> {
    #[cfg(target_os = "macos")]
    if let Some(screen) = ns_window(window).and_then(|ns| ns.screen()) {
        return Some(rect_of(screen.visibleFrame())[3]);
    }
    let _ = window;
    None
}

/// `height` within the window's limits: at least [`MIN_WINDOW_SIZE`] tall,
/// at most `screen` (the visible screen height, when known).
pub fn clamp_height(height: f32, screen: Option<f32>) -> f32 {
    let height = height.max(MIN_WINDOW_SIZE.1);
    match screen {
        Some(screen) => height.min(screen.max(MIN_WINDOW_SIZE.1)),
        None => height,
    }
}

/// Whether the user is resizing the window by its edge or corner right now
/// (AppKit's `inLiveResize`); `None` without AppKit.
pub fn in_live_resize(window: &Window) -> Option<bool> {
    #[cfg(target_os = "macos")]
    if let Some(ns) = ns_window(window) {
        return Some(ns.inLiveResize());
    }
    let _ = window;
    None
}

/// The frame auto-size moves the window to ([`fit_height`]), or `None` when
/// it is already there (within half a point), so an unchanged height never
/// touches the window.
pub fn resized_frame(frame: [f32; 4], height: f32, screen: [f32; 4]) -> Option<[f32; 4]> {
    let fitted = fit_height(frame, height, screen);
    let moved = (fitted[3] - frame[3]).abs() >= 0.5 || (fitted[1] - frame[1]).abs() >= 0.5;
    moved.then_some(fitted)
}

/// Where a title bar drag started: the pointer and the window origin, in
/// AppKit screen points (y up).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DragStart {
    pub pointer: [f32; 2],
    pub origin: [f32; 2],
}

/// Starts moving the window with the pointer (a press on the title bar).
///
/// Margin moves the window itself ([`drag_window`] on each pointer move)
/// instead of handing the drag to the system (`performWindowDrag`): the
/// system drag is what tiles a window dropped at a screen edge on macOS 15+,
/// which shrank the panel to a quarter tile.
pub fn begin_window_drag(window: &Window) -> Option<DragStart> {
    #[cfg(target_os = "macos")]
    if let Some(ns) = ns_window(window) {
        let p = objc2_app_kit::NSEvent::mouseLocation();
        let o = ns.frame().origin;
        return Some(DragStart {
            pointer: [p.x as f32, p.y as f32],
            origin: [o.x as f32, o.y as f32],
        });
    }
    let _ = window;
    None
}

/// Moves the window to follow the pointer since `start`.
pub fn drag_window(window: &Window, start: DragStart, cx: &App) {
    #[cfg(target_os = "macos")]
    change_frame_later(window, cx, move |frame| {
        let p = objc2_app_kit::NSEvent::mouseLocation();
        let [x, y] = dragged_origin(
            start,
            [p.x as f32, p.y as f32],
            [frame[2], frame[3]],
            &screen_frames(),
        );
        ([x, y] != [frame[0], frame[1]]).then_some([x, y, frame[2], frame[3]])
    });
    let _ = (window, start, cx);
}

/// The window origin for a drag from `start` with the pointer now at
/// `pointer`: it follows the pointer, except that the title bar never goes
/// above the visible top (under the menu bar) of the screen under the
/// pointer, or of the nearest screen when the pointer is on none. `size` is
/// the window's; `screens` are (full frame, visible frame) pairs; rects are
/// `[x, y, width, height]`, y up.
pub fn dragged_origin(
    start: DragStart,
    pointer: [f32; 2],
    size: [f32; 2],
    screens: &[([f32; 4], [f32; 4])],
) -> [f32; 2] {
    let x = start.origin[0] + pointer[0] - start.pointer[0];
    let y = start.origin[1] + pointer[1] - start.pointer[1];
    // Distance from the pointer to a screen's full frame (0 inside it).
    let distance = |[sx, sy, sw, sh]: [f32; 4]| {
        let dx = (sx - pointer[0]).max(pointer[0] - (sx + sw)).max(0.);
        let dy = (sy - pointer[1]).max(pointer[1] - (sy + sh)).max(0.);
        dx.hypot(dy)
    };
    match screens
        .iter()
        .min_by(|a, b| distance(a.0).total_cmp(&distance(b.0)))
    {
        Some((_, [_, vy, _, vh])) => [x, y.min(vy + vh - size[1])],
        None => [x, y],
    }
}

/// `frame` resized to `height` (within `[MIN_WINDOW_SIZE.1, screen height]`)
/// keeping its top edge, then moved down only as far as needed to stay above
/// the screen's bottom. Rects are `[x, y, width, height]`, y up.
pub fn fit_height(frame: [f32; 4], height: f32, screen: [f32; 4]) -> [f32; 4] {
    let [x, y, w, h] = frame;
    let [_, sy, _, sh] = screen;
    let height = clamp_height(height, Some(sh));
    let top = (y + h).min(sy + sh);
    let y = (top - height).max(sy);
    [x, y, w, height]
}

/// Orders the panel in with a frame drawn for the current state, never a
/// stale or blank one: GPUI's view is marked for display and the window
/// displayed while still ordered out, which makes GPUI draw and present
/// synchronously (its `displayLayer:` path), and only then is it ordered in.
///
/// GPUI draws re-entrantly there, so this runs from a foreground task, outside
/// any entity update; the caller notifies its views first.
pub fn show_window_fresh(window: &Window, cx: &App) {
    #[cfg(target_os = "macos")]
    if let (Some(ns), Some(view)) = (ns_window(window), gpui_view(window)) {
        cx.spawn(async move |_| {
            view.setNeedsDisplay(true);
            ns.displayIfNeeded();
            ns.orderFrontRegardless();
            ns.makeKeyWindow();
            // Ordering in and becoming key re-lay the titlebar out.
            place_traffic_lights(&ns, None);
        })
        .detach();
    }
    let _ = (window, cx);
}

/// Brings the panel to the front and makes it key, over full-screen Spaces
/// too (e.g. to take key status back after a system modal).
pub fn show_window(window: &Window) {
    #[cfg(target_os = "macos")]
    if let Some(ns) = ns_window(window) {
        ns.orderFrontRegardless();
        ns.makeKeyWindow();
        place_traffic_lights(&ns, None);
    }
}

/// Applies a theme's material to the window: on macOS 26 an
/// `NSGlassEffectView` becomes the window's content view and hosts GPUI's
/// transparent view, with the theme's
/// style (Clear or Regular) and tint; Solid removes the glass and GPUI paints
/// the opaque material (`theme::window_tint`). Older systems keep GPUI's
/// `NSVisualEffectView` blur. The window appearance follows the palette
/// (`dark`) so the glass and traffic lights match the text. Returns whether
/// native glass is active. Safe to call again on every theme change.
///
/// A popup ([`crate::popup`]) always gets Regular glass with no tint (its
/// content paints `theme::popover_bg`), whatever the theme's mode, and is
/// opaque only under Reduce Transparency. It is told apart by having no
/// close button (GPUI opens it without a titlebar): its material is applied
/// before it is attached to the note, so its first frame is already right.
pub fn apply_material(window: &mut Window, spec: &crate::material::ThemeSpec, dark: bool) -> bool {
    #[cfg(target_os = "macos")]
    {
        use crate::material::MaterialMode;
        use gpui_kit::WindowBackgroundAppearance;
        use objc2::{MainThreadMarker, MainThreadOnly, rc::Retained, runtime::AnyClass};
        use objc2_app_kit::{
            NSAppearance, NSAppearanceCustomization, NSAppearanceNameAqua,
            NSAppearanceNameDarkAqua, NSAutoresizingMaskOptions, NSColor, NSGlassEffectView,
            NSGlassEffectViewStyle, NSWindowStyleMask,
        };
        let (Some(mtm), Some(ns)) = (MainThreadMarker::new(), ns_window(window)) else {
            return false;
        };
        let popup = !ns.styleMask().contains(NSWindowStyleMask::Closable);
        let glass_on = if popup {
            !crate::theme::reduce_transparency()
        } else {
            spec.glass()
        };
        // SAFETY: framework constants, read on the main thread.
        let name = unsafe {
            if dark {
                NSAppearanceNameDarkAqua
            } else {
                NSAppearanceNameAqua
            }
        };
        ns.setAppearance(NSAppearance::appearanceNamed(name).as_deref());
        let bare = if popup {
            WindowBackgroundAppearance::Opaque
        } else {
            WindowBackgroundAppearance::Transparent
        };
        if AnyClass::get(c"NSGlassEffectView").is_none() {
            window.set_background_appearance(if glass_on {
                WindowBackgroundAppearance::Blurred
            } else {
                bare
            });
            return false;
        }
        window.set_background_appearance(if glass_on {
            WindowBackgroundAppearance::Transparent
        } else {
            bare
        });
        let Some(content) = ns.contentView() else {
            return false;
        };
        let installed: Option<Retained<NSGlassEffectView>> = content.clone().downcast().ok();
        let glass = match (installed, glass_on) {
            (Some(glass), true) => glass,
            (None, false) => return false,
            (Some(glass), false) => {
                // Unwrap GPUI's view back into the window.
                let Some(inner) = glass.contentView() else {
                    return false;
                };
                glass.setContentView(None);
                ns.setContentView(Some(&inner));
                restore_first_responder(window, &ns);
                return false;
            }
            (None, true) => {
                let glass = NSGlassEffectView::initWithFrame(
                    NSGlassEffectView::alloc(mtm),
                    content.frame(),
                );
                glass.setAutoresizingMask(
                    NSAutoresizingMaskOptions::ViewWidthSizable
                        | NSAutoresizingMaskOptions::ViewHeightSizable,
                );
                glass.setCornerRadius(0.);
                ns.setContentView(Some(&glass));
                glass.setContentView(Some(&content));
                restore_first_responder(window, &ns);
                glass
            }
        };
        glass.setStyle(if spec.mode == MaterialMode::Clear && !popup {
            NSGlassEffectViewStyle::Clear
        } else {
            NSGlassEffectViewStyle::Regular
        });
        let tint = spec.glass_tint().filter(|_| !popup).map(|tint| {
            let c = tint.to_rgb();
            NSColor::colorWithSRGBRed_green_blue_alpha(
                c.r as f64, c.g as f64, c.b as f64, c.a as f64,
            )
        });
        glass.setTintColor(tint.as_deref());
        true
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = (window, spec, dark);
        false
    }
}

/// Re-parenting drops the first responder: give it back to GPUI's view
/// (which may not be the content view itself) so typing works at once.
#[cfg(target_os = "macos")]
fn restore_first_responder(window: &Window, ns: &objc2_app_kit::NSWindow) {
    if let Some(view) = gpui_view(window) {
        ns.makeFirstResponder(Some(&view));
    }
    ns.invalidateShadow();
}

pub fn hide_window(window: &Window) {
    #[cfg(target_os = "macos")]
    if let Some(ns) = ns_window(window) {
        ns.orderOut(None);
    }
}

pub fn is_window_visible(window: &Window) -> bool {
    #[cfg(target_os = "macos")]
    if let Some(ns) = ns_window(window) {
        return ns.isVisible();
    }
    false
}

// Focus loss: GPUI already reports `windowDidResignKey` as a window
// deactivation, so views use `cx.observe_window_activation` plus
// `window.is_window_active()` (e.g. for `Settings::hide_on_blur`) instead of an
// extra AppKit observer here.

/// The window's frame as `[x, y, width, height]` in AppKit screen points
/// (origin at the bottom-left of the primary screen, y up). Pass it back to
/// [`set_window_frame`] to restore the window.
pub fn window_frame(window: &Window) -> Option<[f32; 4]> {
    #[cfg(target_os = "macos")]
    if let Some(ns) = ns_window(window) {
        let f = ns.frame();
        return Some([
            f.origin.x as f32,
            f.origin.y as f32,
            f.size.width as f32,
            f.size.height as f32,
        ]);
    }
    let _ = window;
    None
}

/// Moves and resizes the window to `frame` (from [`window_frame`]), clamped to
/// the visible area of the screen it overlaps most, or the primary screen when
/// it overlaps none (e.g. it was saved on a now-disconnected monitor).
/// Applied from a foreground task, like [`set_window_height`]: the returned
/// task is done once the frame is set (ready at once without AppKit).
pub fn set_window_frame(window: &Window, frame: [f32; 4], cx: &App) -> gpui_kit::Task<()> {
    #[cfg(target_os = "macos")]
    if let Some(task) = frame_change_task(window, cx, move |_| {
        Some(clamp_frame(frame, &visible_frames()))
    }) {
        return task;
    }
    let _ = (window, frame, cx);
    gpui_kit::Task::ready(())
}

/// Smallest frame [`clamp_frame`] produces (unless the screen is smaller).
pub const MIN_WINDOW_SIZE: (f32, f32) = (320., 200.);

/// Fits `frame` inside the visible frame of the screen it overlaps most
/// (`screens[0]`, the primary screen, when it overlaps none). The size is
/// clamped to `[MIN_WINDOW_SIZE, screen size]`, then the origin is moved so the
/// whole window is on that screen. All rects are `[x, y, width, height]`.
pub fn clamp_frame(frame: [f32; 4], screens: &[[f32; 4]]) -> [f32; 4] {
    let [x, y, w, h] = frame;
    if !frame.iter().all(|v| v.is_finite()) {
        return screens
            .first()
            .map(|s| centered(*s, crate::theme::DEFAULT_WINDOW_SIZE))
            .unwrap_or(frame);
    }
    let overlap = |s: &[f32; 4]| {
        let ow = (x + w).min(s[0] + s[2]) - x.max(s[0]);
        let oh = (y + h).min(s[1] + s[3]) - y.max(s[1]);
        if ow > 0. && oh > 0. { ow * oh } else { 0. }
    };
    let Some(screen) = screens
        .iter()
        .filter(|s| overlap(s) > 0.)
        .max_by(|a, b| overlap(a).total_cmp(&overlap(b)))
        .or(screens.first())
    else {
        return frame;
    };
    let [sx, sy, sw, sh] = *screen;
    let w = w.max(MIN_WINDOW_SIZE.0).min(sw);
    let h = h.max(MIN_WINDOW_SIZE.1).min(sh);
    let x = x.min(sx + sw - w).max(sx);
    let y = y.min(sy + sh - h).max(sy);
    [x, y, w, h]
}

fn centered(screen: [f32; 4], (w, h): (f32, f32)) -> [f32; 4] {
    let [sx, sy, sw, sh] = screen;
    let (w, h) = (w.min(sw), h.min(sh));
    [sx + (sw - w) / 2., sy + (sh - h) / 2., w, h]
}

/// Menu bar item actions, delivered to the `install_status_item` callback.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StatusAction {
    Toggle,
    NewNote,
    OpenSettings,
    CheckForUpdates,
    Quit,
}

/// Menu bar item; `on_action` runs on the main thread. `updates` adds "Check
/// for Updates…", enabled while [`crate::updater::can_check`].
///
/// The item lives for the rest of the app's lifetime; calling this again
/// replaces it. Use [`set_status_hotkey`] to show the global shortcut next to
/// "Show/Hide Margin".
pub fn install_status_item(
    cx: &mut App,
    updates: bool,
    on_action: impl Fn(StatusAction, &mut App) + 'static,
) {
    let (tx, rx) = async_channel::unbounded::<StatusAction>();
    #[cfg(target_os = "macos")]
    status::install(tx, updates);
    #[cfg(not(target_os = "macos"))]
    let _ = updates;
    #[cfg(not(target_os = "macos"))]
    drop(tx);
    // AppKit calls the menu target outside of any GPUI context; forward its
    // actions to the foreground executor, like hotkey.rs does.
    cx.spawn(async move |cx| {
        while let Ok(action) = rx.recv().await {
            cx.update(|cx| on_action(action, cx));
        }
    })
    .detach();
}

/// Shows `spec` (a `global-hotkey` spec, e.g. `"ctrl+cmd+KeyN"`) as the key
/// equivalent of the status menu's "Show/Hide Margin" item; an invalid spec
/// clears it. No-op before [`install_status_item`].
pub fn set_status_hotkey(spec: &str) {
    #[cfg(target_os = "macos")]
    status::set_toggle_shortcut(crate::hotkey::menu_shortcut(spec));
    #[cfg(not(target_os = "macos"))]
    let _ = spec;
}

#[cfg(target_os = "macos")]
mod status {
    use std::cell::RefCell;

    use async_channel::Sender;
    use objc2::rc::Retained;
    use objc2::runtime::{AnyObject, NSObject, Sel};
    use objc2::{AnyThread, DefinedClass, MainThreadOnly, define_class, msg_send, sel};
    use objc2_app_kit::{
        NSBitmapImageRep, NSEventModifierFlags, NSImage, NSMenu, NSMenuItem, NSStatusBar,
        NSStatusItem, NSVariableStatusItemLength,
    };
    use objc2_foundation::{
        MainThreadMarker, NSData, NSObjectProtocol, NSSize, NSString, ns_string,
    };

    use super::StatusAction;
    use crate::hotkey::MenuShortcut;

    define_class!(
        // SAFETY: NSObject has no subclassing requirements and `MenuTarget`
        // does not implement `Drop`.
        #[unsafe(super = NSObject)]
        #[thread_kind = MainThreadOnly]
        #[ivars = Sender<StatusAction>]
        struct MenuTarget;

        unsafe impl NSObjectProtocol for MenuTarget {}

        impl MenuTarget {
            // SAFETY (all methods): `action:` selectors take one object argument
            // (the sender) and return void.
            #[unsafe(method(toggle:))]
            fn toggle(&self, _sender: Option<&AnyObject>) {
                self.send(StatusAction::Toggle);
            }

            #[unsafe(method(newNote:))]
            fn new_note(&self, _sender: Option<&AnyObject>) {
                self.send(StatusAction::NewNote);
            }

            #[unsafe(method(openSettings:))]
            fn open_settings(&self, _sender: Option<&AnyObject>) {
                self.send(StatusAction::OpenSettings);
            }

            #[unsafe(method(checkForUpdates:))]
            fn check_for_updates(&self, _sender: Option<&AnyObject>) {
                self.send(StatusAction::CheckForUpdates);
            }

            #[unsafe(method(quit:))]
            fn quit(&self, _sender: Option<&AnyObject>) {
                self.send(StatusAction::Quit);
            }

            // SAFETY: `NSMenuItemValidation` declares
            // `- (BOOL)validateMenuItem:(NSMenuItem *)menuItem`.
            #[unsafe(method(validateMenuItem:))]
            fn validate_menu_item(&self, item: &NSMenuItem) -> bool {
                item.action() != Some(sel!(checkForUpdates:)) || crate::updater::can_check()
            }
        }
    );

    impl MenuTarget {
        fn new(mtm: MainThreadMarker, tx: Sender<StatusAction>) -> Retained<Self> {
            let this = Self::alloc(mtm).set_ivars(tx);
            // SAFETY: NSObject's designated initializer.
            unsafe { msg_send![super(this), init] }
        }

        fn send(&self, action: StatusAction) {
            // Unbounded channel: only fails once the draining task is gone.
            let _ = self.ivars().try_send(action);
        }
    }

    struct StatusItem {
        item: Retained<NSStatusItem>,
        toggle: Retained<NSMenuItem>,
        // NSMenuItem.target is weak; keep the target alive here.
        _target: Retained<MenuTarget>,
    }

    thread_local! {
        static STATUS: RefCell<Option<StatusItem>> = const { RefCell::new(None) };
    }

    /// Menu bar template glyph (rendered from `assets/menubar.svg`), embedded
    /// so it also works outside the app bundle. One 18 pt image carrying the
    /// 1x and 2x bitmaps; AppKit picks the one matching the screen.
    fn glyph() -> Option<Retained<NSImage>> {
        const PNGS: [&[u8]; 2] = [
            include_bytes!("../../../assets/MenuBarTemplate.png"),
            include_bytes!("../../../assets/MenuBarTemplate@2x.png"),
        ];
        let size = NSSize::new(18.0, 18.0);
        let image = NSImage::initWithSize(NSImage::alloc(), size);
        for png in PNGS {
            let rep = NSBitmapImageRep::imageRepWithData(&NSData::with_bytes(png))?;
            rep.setSize(size);
            image.addRepresentation(&rep);
        }
        image.setTemplate(true);
        image.setAccessibilityDescription(Some(ns_string!("Margin")));
        Some(image)
    }

    pub(super) fn install(tx: Sender<StatusAction>, updates: bool) {
        let Some(mtm) = MainThreadMarker::new() else {
            return;
        };
        let target = MenuTarget::new(mtm, tx);
        let bar = NSStatusBar::systemStatusBar();
        let item = bar.statusItemWithLength(NSVariableStatusItemLength);

        if let Some(button) = item.button(mtm) {
            match glyph() {
                Some(image) => button.setImage(Some(&image)),
                None => button.setTitle(ns_string!("✎")),
            }
            button.setToolTip(Some(ns_string!("Margin")));
        }

        let menu = NSMenu::initWithTitle(NSMenu::alloc(mtm), ns_string!("Margin"));
        let add = |title: &NSString, action: Sel, key: &NSString| {
            // SAFETY: each selector is implemented by `MenuTarget` with the
            // `action:` signature.
            let entry = unsafe {
                NSMenuItem::initWithTitle_action_keyEquivalent(
                    NSMenuItem::alloc(mtm),
                    title,
                    Some(action),
                    key,
                )
            };
            // SAFETY: `target` outlives the menu (both live in `STATUS`).
            unsafe { entry.setTarget(Some(&target)) };
            menu.addItem(&entry);
            entry
        };
        let toggle = add(
            ns_string!("Show/Hide Margin"),
            sel!(toggle:),
            ns_string!(""),
        );
        add(ns_string!("New Note"), sel!(newNote:), ns_string!("n"));
        add(
            ns_string!("Settings…"),
            sel!(openSettings:),
            ns_string!(","),
        );
        if updates {
            add(
                ns_string!("Check for Updates…"),
                sel!(checkForUpdates:),
                ns_string!(""),
            );
        }
        menu.addItem(&NSMenuItem::separatorItem(mtm));
        add(ns_string!("Quit Margin"), sel!(quit:), ns_string!("q"));
        item.setMenu(Some(&menu));

        let previous = STATUS.with_borrow_mut(|status| {
            status.replace(StatusItem {
                item,
                toggle,
                _target: target,
            })
        });
        if let Some(previous) = previous {
            bar.removeStatusItem(&previous.item);
        }
    }

    pub(super) fn set_toggle_shortcut(shortcut: Option<MenuShortcut>) {
        STATUS.with_borrow(|status| {
            let Some(status) = status else {
                return;
            };
            let Some(s) = shortcut else {
                status.toggle.setKeyEquivalent(ns_string!(""));
                status
                    .toggle
                    .setKeyEquivalentModifierMask(NSEventModifierFlags::empty());
                return;
            };
            let mut mask = NSEventModifierFlags::empty();
            for (on, flag) in [
                (s.control, NSEventModifierFlags::Control),
                (s.option, NSEventModifierFlags::Option),
                (s.shift, NSEventModifierFlags::Shift),
                (s.command, NSEventModifierFlags::Command),
            ] {
                if on {
                    mask |= flag;
                }
            }
            status
                .toggle
                .setKeyEquivalent(&NSString::from_str(&s.key_equivalent));
            status.toggle.setKeyEquivalentModifierMask(mask);
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const LAPTOP: [f32; 4] = [0., 0., 1512., 944.];
    const EXTERNAL_LEFT: [f32; 4] = [-2560., -200., 2560., 1415.];

    #[test]
    fn frame_inside_screen_is_unchanged() {
        let f = [100., 200., 720., 440.];
        assert_eq!(clamp_frame(f, &[LAPTOP]), f);
        let g = [-2000., 300., 900., 600.];
        assert_eq!(clamp_frame(g, &[LAPTOP, EXTERNAL_LEFT]), g);
    }

    #[test]
    fn frame_on_disconnected_monitor_lands_on_primary_screen() {
        // Saved on the external monitor, which is gone now.
        let f = [-2000., 300., 720., 440.];
        let [x, y, w, h] = clamp_frame(f, &[LAPTOP]);
        assert_eq!((w, h), (720., 440.));
        assert!(x >= 0. && x + w <= LAPTOP[2], "{x}");
        assert!(y >= 0. && y + h <= LAPTOP[3], "{y}");
    }

    #[test]
    fn partially_offscreen_frame_is_pulled_in() {
        let [x, y, w, h] = clamp_frame([1300., 800., 720., 440.], &[LAPTOP]);
        assert_eq!([x + w, y + h], [LAPTOP[2], LAPTOP[3]]);
        assert_eq!((w, h), (720., 440.));
    }

    #[test]
    fn frame_picks_screen_with_most_overlap() {
        // Mostly on the external monitor, a sliver on the laptop.
        let [x, ..] = clamp_frame([-700., 100., 720., 440.], &[LAPTOP, EXTERNAL_LEFT]);
        assert_eq!(x, -720.);
    }

    #[test]
    fn oversized_or_tiny_frames_are_resized() {
        assert_eq!(clamp_frame([0., 0., 5000., 3000.], &[LAPTOP]), LAPTOP);
        let [_, _, w, h] = clamp_frame([10., 10., 5., 0.], &[LAPTOP]);
        assert_eq!((w, h), MIN_WINDOW_SIZE);
    }

    #[test]
    fn non_finite_frame_is_centered_on_primary_screen() {
        let [x, y, w, h] = clamp_frame([f32::NAN, 0., 720., 440.], &[LAPTOP, EXTERNAL_LEFT]);
        assert_eq!((w, h), crate::theme::DEFAULT_WINDOW_SIZE);
        assert_eq!((x, y), ((1512. - 720.) / 2., (944. - 440.) / 2.));
    }

    #[test]
    fn smallest_frame_restores_exactly() {
        // A window resized down to the minimum comes back at that size.
        let f = [100., 100., MIN_WINDOW_SIZE.0, MIN_WINDOW_SIZE.1];
        assert_eq!(clamp_frame(f, &[LAPTOP]), f);
        assert_eq!(MIN_WINDOW_SIZE, (320., 200.));
    }

    #[test]
    fn no_screens_leaves_frame_alone() {
        let f = [1., 2., 3., 4.];
        assert_eq!(clamp_frame(f, &[]), f);
    }

    #[test]
    fn auto_size_keeps_the_top_edge_within_min_and_screen_height() {
        // Top edge at y = 800.
        let f = [100., 400., 500., 400.];
        assert_eq!(fit_height(f, 600., LAPTOP), [100., 200., 500., 600.]);
        assert_eq!(fit_height(f, 50., LAPTOP)[3], MIN_WINDOW_SIZE.1);
        assert_eq!(fit_height(f, 50., LAPTOP)[1], 800. - MIN_WINDOW_SIZE.1);
        // Taller than fits below the top: it reaches the screen's bottom,
        // then the top moves up, capped at the screen's height.
        assert_eq!(fit_height(f, 900., LAPTOP), [100., 0., 500., 900.]);
        assert_eq!(fit_height(f, 5000., LAPTOP), [100., 0., 500., 944.]);
    }

    #[test]
    fn auto_size_leaves_a_window_already_at_its_height() {
        let f = [100., 400., 500., 400.];
        assert_eq!(resized_frame(f, 400., LAPTOP), None);
        assert_eq!(resized_frame(f, 400.3, LAPTOP), None, "sub-point noise");
        assert_eq!(
            resized_frame(f, 300., LAPTOP),
            Some([100., 500., 500., 300.]),
            "a shrink keeps the top edge"
        );
        // Below the minimum height: already there, nothing to do.
        let small = [100., 600., 500., MIN_WINDOW_SIZE.1];
        assert_eq!(resized_frame(small, 120., LAPTOP), None);
    }

    #[test]
    fn the_close_button_centers_on_the_bar_whatever_its_height() {
        // 14 pt lights (macOS 15) and 16 pt ones: center on the 26 pt line.
        for button in [14., 16., 15.5] {
            let y = traffic_light_offset(52., button);
            assert_eq!(y + button / 2., 26.);
        }
        // GPUI's container is `button + 2 * y` tall: the same 52 pt bar.
        assert_eq!(16. + 2. * traffic_light_offset(52., 16.), 52.);
    }

    #[test]
    fn a_dragged_window_follows_the_pointer_below_the_menu_bar() {
        // (Full frame with the menu bar, visible frame.)
        let laptop = ([0., 0., 1512., 982.], LAPTOP);
        let external = ([-2560., -200., 2560., 1440.], EXTERNAL_LEFT);
        let start = DragStart {
            pointer: [300., 700.],
            origin: [100., 400.],
        };
        let size = [500., 400.];
        let top = LAPTOP[1] + LAPTOP[3] - 400.;
        assert_eq!(
            dragged_origin(start, [250., 650.], size, &[laptop]),
            [50., 350.]
        );
        // Dragged to the left screen edge and past it: it just moves, no
        // resize or tile.
        assert_eq!(
            dragged_origin(start, [0., 650.], size, &[laptop]),
            [-200., 350.]
        );
        // Dragged up to, then into, the menu bar: the title bar stays below it.
        assert_eq!(
            dragged_origin(start, [300., 940.], size, &[laptop]),
            [100., top]
        );
        assert_eq!(
            dragged_origin(start, [300., 950.], size, &[laptop]),
            [100., top]
        );
        // Off every screen (above the laptop): the nearest screen's top.
        assert_eq!(
            dragged_origin(start, [300., 1100.], size, &[laptop, external]),
            [100., top]
        );
        // On the external screen to the left, its top applies.
        let [_, y] = dragged_origin(start, [-300., 1230.], size, &[laptop, external]);
        assert_eq!(y, EXTERNAL_LEFT[1] + EXTERNAL_LEFT[3] - 400.);
    }
}
