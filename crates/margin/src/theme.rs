//! Colors and metrics shared by every view.
//!
//! Colors come from the active theme ([`set_active`]); the default, "Margin",
//! is dark glass with one mint accent ("margin green", the family of the math
//! results) marking what is live: the caret, the selection, checkboxes,
//! bullets, links, the selected row of a popover and active formatting.
//! Everything else is near-greyscale on the glass.

use std::cell::RefCell;

use gpui_kit::{App, Hsla, Rgba};

use crate::material::ThemeSpec;
use crate::tone::Palette;

// ---- Active theme ----------------------------------------------------------------

struct Active {
    spec: ThemeSpec,
    palette: Palette,
    generation: u64,
}

thread_local! {
    // GPUI renders on one thread; tests each get their own default theme.
    static ACTIVE: RefCell<Active> = RefCell::new({
        let spec = ThemeSpec::default();
        Active { palette: Palette::derive(&spec), spec, generation: 0 }
    });
}

fn palette<T>(read: impl FnOnce(&Palette) -> T) -> T {
    ACTIVE.with_borrow(|active| read(&active.palette))
}

/// Makes `spec` the active theme: derives the palette every color function
/// below reads at once, then re-tints every window's glass and refreshes
/// them. Live.
///
/// The windows are updated on the next effect cycle: a window cannot be
/// updated from inside its own update, so the caller's window (the
/// Settings panel) would otherwise be skipped.
pub fn set_active(spec: &ThemeSpec, cx: &mut App) {
    install(spec);
    cx.defer(|cx| {
        let (spec, dark) = ACTIVE.with_borrow(|active| (active.spec.clone(), active.palette.dark));
        for window in cx.windows() {
            window
                .update(cx, |_, window, _| {
                    crate::macos::apply_material(window, &spec, dark)
                })
                .ok();
        }
        cx.refresh_windows();
    });
}

/// Reduce Transparency is on (macOS Accessibility, live): the resolved theme
/// is then Solid, and popups are opaque too.
pub fn reduce_transparency() -> bool {
    crate::appearance::system().reduce_transparency
}

/// Makes `spec` the palette source without touching any window (startup,
/// before the window opens; tests).
pub fn install(spec: &ThemeSpec) -> Palette {
    let palette = Palette::derive(spec);
    ACTIVE.with_borrow_mut(|active| {
        active.spec = spec.clone();
        active.palette = palette;
        active.generation += 1;
    });
    palette
}

/// The active theme spec (the default theme before `set_active`).
pub fn active_spec() -> ThemeSpec {
    ACTIVE.with_borrow(|active| active.spec.clone())
}

/// The active palette is dark (light text).
pub fn is_dark() -> bool {
    palette(|p| p.dark)
}

/// Bumped on every theme change: caches holding colors key on it.
pub fn generation() -> u64 {
    ACTIVE.with_borrow(|active| active.generation)
}

// ---- Colors ------------------------------------------------------------------

pub fn text() -> Rgba {
    palette(|p| p.text)
}
pub fn text_dim() -> Rgba {
    palette(|p| p.text_dim)
}
pub fn text_disabled() -> Rgba {
    palette(|p| p.text_disabled)
}
pub fn marker() -> Rgba {
    palette(|p| p.marker)
}
/// The theme accent (margin green in the default theme): ≥3:1 on the glass.
pub fn accent() -> Rgba {
    palette(|p| p.accent)
}
/// The accent at rest: open checkbox strokes.
pub fn checkbox_stroke() -> Rgba {
    palette(|p| p.checkbox_stroke)
}
/// Dark ink drawn on a filled accent shape (the check mark).
pub fn check_mark() -> Rgba {
    palette(|p| p.check_mark)
}
/// Bullet dots: dim, with a hint of the accent.
pub fn bullet() -> Rgba {
    palette(|p| p.bullet)
}
/// A faint accent wash: selected popover rows, active formatting buttons.
pub fn accent_wash() -> Rgba {
    palette(|p| p.accent_wash)
}
pub fn selection() -> Rgba {
    palette(|p| p.selection)
}
pub fn cursor() -> Hsla {
    Hsla::from(accent())
}
pub fn result() -> Rgba {
    palette(|p| p.result)
}
pub fn code_bg() -> Rgba {
    palette(|p| p.code_bg)
}
pub fn code_text() -> Rgba {
    palette(|p| p.code_text)
}
pub fn inline_code_bg() -> Rgba {
    palette(|p| p.inline_code_bg)
}
pub fn code_border() -> Rgba {
    palette(|p| p.code_border)
}
/// Rules and tooltip borders.
pub fn border() -> Rgba {
    palette(|p| p.border)
}
/// Separators drawn over the glass (formatting bar top edge, popover lines).
pub fn hairline() -> Rgba {
    palette(|p| p.hairline)
}
/// Hover wash for buttons.
pub fn hover() -> Rgba {
    palette(|p| p.hover)
}
/// Pressed wash for buttons.
pub fn pressed() -> Rgba {
    palette(|p| p.pressed)
}
/// Drop shadow under popovers.
pub fn popover_shadow() -> Rgba {
    palette(|p| p.popover_shadow)
}
/// Tooltips and formatting menus.
pub fn surface() -> Rgba {
    palette(|p| p.surface)
}
/// The estimated opaque color behind the text (the veil over nominal glass).
pub fn surface_estimate() -> Rgba {
    palette(|p| p.surface_estimate)
}
/// The task checkbox color (the accent unless the theme sets one): the
/// checked box's fill at [`CHECKED_OPACITY`].
pub fn checkbox() -> Rgba {
    palette(|p| p.checkbox)
}
/// The material veil GPUI paints over the native glass (opaque in Solid).
pub fn window_tint() -> Rgba {
    palette(|p| p.window_tint)
}

pub const DEFAULT_WINDOW_SIZE: (f32, f32) = (720., 440.);
/// Slide between notes.
pub const SLIDE_MS: u64 = 180;
/// Autosave delay after the last edit.
pub const AUTOSAVE_MS: u64 = 400;

// ---- Text ----------------------------------------------------------------------
// Every length is in points at the default body size and scales with the
// zoom (`size / BODY_FONT_SIZE`).

/// Monospace face of code (blocks, inline code, the theme preview).
pub const MONO_FONT: &str = "Menlo";
/// Body text size; the default zoom.
pub const BODY_FONT_SIZE: f32 = 15.;
/// Line pitch as a multiple of the font size: 15 pt text → 20.25 pt rows.
pub const LINE_HEIGHT: f32 = 1.35;
/// Line pitch of headings, a touch looser than body text (19 pt → 26.6 pt).
pub const HEADING_LINE_HEIGHT: f32 = 1.4;
/// Left and right padding of the editor's text column.
pub const EDITOR_PADDING_X: f32 = 24.;
/// Padding above the first line and below the last.
pub const EDITOR_PADDING_Y: f32 = 8.;
/// Height of an empty line, between blocks (a paragraph break).
pub const BLANK_LINE_HEIGHT: f32 = 16.5;
/// Space above and below every list item (8 pt between two items).
pub const LIST_ITEM_GAP: f32 = 4.;
/// Space below a heading.
pub const HEADING_GAP: f32 = 6.;
/// Indent per nesting level of a list.
pub const LIST_INDENT: f32 = 22.;
/// Side of the task checkbox; bullets and numbers use the same column.
pub const CHECKBOX_SIZE: f32 = 14.;
/// Gap between the checkbox column and the item text.
pub const LIST_MARKER_GAP: f32 = 8.5;
pub const CHECKBOX_RADIUS: f32 = 4.5;
/// Stroke of an open box (in [`checkbox_stroke`]).
pub const CHECKBOX_STROKE: f32 = 1.5;
/// The check mark inside a done box: a polyline in a 14 pt box's
/// coordinates (scaled with the box), stroked in [`check_mark`].
pub const CHECK_MARK: [(f32, f32); 3] = [(3.8, 7.3), (6.1, 9.6), (10.3, 4.6)];
pub const CHECK_MARK_STROKE: f32 = 1.75;
/// Opacity of a done task's row (filled box and text).
pub const CHECKED_OPACITY: f32 = 0.55;
/// Tallest an inline image is drawn, in multiples of the body size
/// (22 × 15 pt = 330 pt); wider images shrink to the text column.
pub const IMAGE_MAX_HEIGHT: f32 = 22.;
pub const IMAGE_RADIUS: f32 = 6.;

/// Heading size relative to the body size (15 pt body: 22 / 19 / 17 pt;
/// Raycast's H2 measures 19 pt from its cap height and width).
pub fn heading_scale(level: u8) -> f32 {
    match level {
        1 => 22. / 15.,
        2 => 19. / 15.,
        3 => 17. / 15.,
        _ => 1.0,
    }
}

// ---- Formatting bar --------------------------------------------------------------
// A floating pill centred above the bottom edge, over the text.

pub const FORMAT_BAR_HEIGHT: f32 = 30.;
pub const FORMAT_BUTTON_WIDTH: f32 = 24.;
pub const FORMAT_BUTTON_HEIGHT: f32 = 22.;
pub const FORMAT_BUTTON_GAP: f32 = 2.;
pub const FORMAT_ICON: f32 = 16.;
/// The word count at the end of the pill.
pub const FORMAT_META_TEXT: f32 = 11.5;
pub fn format_meta() -> Rgba {
    palette(|p| p.pill_meta)
}
pub fn format_icon() -> Rgba {
    palette(|p| p.format_icon)
}

// ---- Window chrome -----------------------------------------------------------------

/// Title bar height: the one metric the bar's center line comes from. The
/// close button, the title's line box and the buttons all center on it.
pub const TITLE_BAR_HEIGHT: f32 = 52.;
/// Close button origin from the top-left for GPUI at startup; the y is
/// re-derived from the button's real height every frame
/// (`macos::traffic_light_offset`), so only the x is a free choice.
pub const TRAFFIC_LIGHT_POSITION: (f32, f32) = (19., 19.);
/// Left edge of the note title: just past the close button (the only
/// traffic light, ≤16 pt wide from x = 19), whether it shows or not.
pub const TITLE_X: f32 = 47.;
pub const TITLE_TEXT: f32 = 13.;
/// The title: quiet at rest, clearer while the pointer is in the window.
pub fn title_rest() -> Rgba {
    palette(|p| p.title_rest)
}
pub fn title_hover() -> Rgba {
    palette(|p| p.title_hover)
}
/// Title bar buttons (actions, notes, new note) at the right.
pub const TITLE_BUTTON: f32 = 28.;
pub const TITLE_ICON: f32 = 16.;
pub const TITLE_BUTTON_RADIUS: f32 = 8.;
pub const TITLE_BUTTON_GAP: f32 = 2.;
/// Right margin of the last button (its center sits where the text column ends).
pub const TITLE_BUTTONS_INSET: f32 = 12.;
pub fn title_icon() -> Rgba {
    palette(|p| p.title_icon)
}

// ---- Popovers (action panel, notes browser, pill menus) ----------------------------
// Panels of their own over the note (`popup.rs`), centered on it and hanging
// from the title bar.

/// The panel's top edge, from the note's top: just under the title bar.
pub const POPOVER_TOP: f32 = 46.;
/// Least room between a panel and its screen's visible edges.
pub const POPOVER_MARGIN: f32 = 8.;
/// The ⌘K panel's width; it shows [`ACTIONS_ROWS`] rows before scrolling.
pub const ACTIONS_WIDTH: f32 = 320.;
pub const ACTIONS_ROWS: f32 = 8.;
/// The ⌘P notes browser: its width, and its height at most (it is as tall
/// as its content up to that, then its list scrolls).
pub const BROWSER_SIZE: (f32, f32) = (360., 440.);
pub const POPOVER_FIELD_HEIGHT: f32 = 42.;
pub const POPOVER_FIELD_TEXT: f32 = 14.;
pub const POPOVER_FIELD_ICON: f32 = 15.;
pub const POPOVER_TEXT: f32 = 13.5;
pub const POPOVER_SHORTCUT_TEXT: f32 = 12.;
/// Horizontal inset of rows inside the popover, and the list's vertical padding.
pub const POPOVER_ROW_INSET: f32 = 6.;
/// Text inset inside a row (past the selection indicator).
pub const POPOVER_ROW_PADDING: f32 = 12.;
pub const POPOVER_ROW_HEIGHT: f32 = 32.;
pub const POPOVER_ROW_RADIUS: f32 = 6.;
/// The selected row's accent bar at its left edge.
pub const POPOVER_INDICATOR_WIDTH: f32 = 3.;
pub const POPOVER_INDICATOR_HEIGHT: f32 = 16.;
pub const POPOVER_HEADER_HEIGHT: f32 = 28.;
pub const POPOVER_HEADER_TEXT: f32 = 10.5;
/// Notes browser rows: title line + meta line.
pub const NOTE_ROW_HEIGHT: f32 = 48.;
/// Translucent over glass so the window material shows through (text
/// contrast is held over the surface estimate); opaque in Solid mode.
pub fn popover_bg() -> Rgba {
    palette(|p| p.popover_bg)
}
/// The Settings panel's fill over its glass: denser than a popover, so many
/// controls stay readable; opaque in Solid and under Reduce Transparency.
pub fn sheet_bg() -> Rgba {
    palette(|p| p.sheet_bg)
}
pub fn popover_border() -> Rgba {
    palette(|p| p.popover_border)
}
pub fn popover_placeholder() -> Rgba {
    palette(|p| p.popover_placeholder)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::material::find_theme;
    use gpui_kit::TestAppContext;

    #[gpui_kit::test]
    fn set_active_switches_every_color_and_the_spec(cx: &mut TestAppContext) {
        let default = accent();
        let before = generation();
        let midnight = find_theme("Midnight", &[]);
        cx.update(|cx| set_active(&midnight, cx));
        let expected = Palette::derive(&midnight);
        assert_ne!(accent(), default);
        assert_eq!(accent(), expected.accent);
        assert_eq!(text(), expected.text);
        assert_eq!(window_tint(), expected.window_tint);
        assert_eq!(active_spec(), midnight);
        assert!(generation() > before, "caches holding colors must rebuild");
    }
}
