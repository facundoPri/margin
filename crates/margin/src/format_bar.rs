//! The formatting bar: a floating, translucent pill anchored to the
//! bottom-right corner of the note, growing leftward. An "Aa" toggle that
//! folds it down to itself, then the heading menu, inline styles menu, link,
//! image, code │ code block, quote │ list menu, the note's word count, and
//! last the slot of the [`corner_button`]: one button at one fixed spot in
//! the corner that shows the hidden pill ("T") and hides the shown one
//! ("×"), so two clicks in place open and close it. Each button dispatches
//! an editor action, so the pill and the keyboard shortcuts share one code
//! path. The menus open in a popup panel of their own ([`FormatMenu`],
//! hosted by the workspace). The editor keeps [`PILL_CLEARANCE`] of room
//! below the note, shown or not, so the pill never moves the text.

use std::rc::Rc;

use gpui_kit::{
    Action, AnyView, App, AppContext as _, Bounds, BoxShadow, ClickEvent, Context, Div, Entity,
    EventEmitter, FocusHandle, Focusable, InteractiveElement, IntoElement, KeyBinding, MouseButton,
    ParentElement, Pixels, Render, SharedString, Stateful, StatefulInteractiveElement, Styled,
    TestSupportExt as _, Window, actions, canvas, div, point, prelude::FluentBuilder as _, px,
};

use crate::editor::{self, Editor, FormatState, ListStyle};
use crate::icons::{Icon, icon};
use crate::theme;

/// A dropdown of the bar; at most one is open.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Menu {
    Heading,
    Style,
    List,
}

/// One menu row or button: what it shows and the action it dispatches.
struct Command {
    label: &'static str,
    keys: &'static str,
    icon: Icon,
    action: fn() -> Box<dyn Action>,
    active: fn(&FormatState) -> bool,
}

fn boxed<A: Action + Default>() -> Box<dyn Action> {
    Box::new(A::default())
}

const HEADING_MENU: &[Command] = &[
    Command {
        label: "Heading 1",
        keys: "⌥⌘1",
        icon: Icon::Heading,
        action: boxed::<editor::Heading1>,
        active: |s| s.heading == Some(1),
    },
    Command {
        label: "Heading 2",
        keys: "⌥⌘2",
        icon: Icon::Heading,
        action: boxed::<editor::Heading2>,
        active: |s| s.heading == Some(2),
    },
    Command {
        label: "Heading 3",
        keys: "⌥⌘3",
        icon: Icon::Heading,
        action: boxed::<editor::Heading3>,
        active: |s| s.heading == Some(3),
    },
    Command {
        label: "Body",
        keys: "⌥⌘0",
        icon: Icon::TextCursor,
        action: boxed::<editor::BodyText>,
        active: |s| s.heading.is_none(),
    },
];

const STYLE_MENU: &[Command] = &[
    Command {
        label: "Bold",
        keys: "⌘B",
        icon: Icon::Bold,
        action: boxed::<editor::Bold>,
        active: |s| s.bold,
    },
    Command {
        label: "Italic",
        keys: "⌘I",
        icon: Icon::Italic,
        action: boxed::<editor::Italic>,
        active: |s| s.italic,
    },
    Command {
        label: "Strikethrough",
        keys: "⇧⌘X",
        icon: Icon::Strikethrough,
        action: boxed::<editor::Strike>,
        active: |s| s.strike,
    },
    Command {
        label: "Inline Code",
        keys: "⌘E",
        icon: Icon::Code,
        action: boxed::<editor::Code>,
        active: |s| s.code,
    },
];

const LIST_MENU: &[Command] = &[
    Command {
        label: "Bulleted List",
        keys: "⇧⌘8",
        icon: Icon::List,
        action: boxed::<editor::BulletList>,
        active: |s| s.list == Some(ListStyle::Bullet),
    },
    Command {
        label: "Numbered List",
        keys: "⇧⌘7",
        icon: Icon::ListOrdered,
        action: boxed::<editor::OrderedList>,
        active: |s| s.list == Some(ListStyle::Numbered),
    },
    Command {
        label: "Task List",
        keys: "⇧⌘9",
        icon: Icon::ListTodo,
        action: boxed::<editor::TaskList>,
        active: |s| s.list == Some(ListStyle::Task),
    },
];

const LINK: Command = Command {
    label: "Link",
    keys: "⌘L",
    icon: Icon::Link,
    action: boxed::<editor::Link>,
    active: |s| s.link,
};
const IMAGE: Command = Command {
    label: "Image",
    keys: "⇧⌘I",
    icon: Icon::Image,
    action: boxed::<editor::InsertImage>,
    active: |_| false,
};
const CODE: Command = Command {
    label: "Inline Code",
    keys: "⌘E",
    icon: Icon::Code,
    action: boxed::<editor::Code>,
    active: |s| s.code,
};
const CODE_BLOCK: Command = Command {
    label: "Code Block",
    keys: "⌥⌘C",
    icon: Icon::CodeBlock,
    action: boxed::<editor::CodeBlock>,
    active: |s| s.code_block,
};
const QUOTE: Command = Command {
    label: "Quote",
    keys: "⇧⌘.",
    icon: Icon::Quote,
    action: boxed::<editor::Quote>,
    active: |s| s.quote,
};

fn menu_commands(menu: Menu) -> &'static [Command] {
    match menu {
        Menu::Heading => HEADING_MENU,
        Menu::Style => STYLE_MENU,
        Menu::List => LIST_MENU,
    }
}

/// Room between the pill and the window's bottom edge.
pub const PILL_INSET: f32 = 12.;
/// Room the editor keeps below the note for the pill (its bottom inset), the
/// same whether the pill shows, is collapsed or hidden: toggling it never
/// moves the text, the scroll offset or the auto-sized window height.
pub const PILL_CLEARANCE: f32 = theme::FORMAT_BAR_HEIGHT + 2. * PILL_INSET;
const PILL_PADDING: f32 = 4.;
const PILL_BORDER: f32 = 1.;
/// Distance of the [`corner_button`]'s center from the window's right edge
/// and from its bottom edge: the pill's vertical center, so the "T" and the
/// pill's "×" are one spot.
pub const CORNER_CENTER: f32 = PILL_INSET + theme::FORMAT_BAR_HEIGHT / 2.;
/// The corner button's side: its hit target, whatever its glyph.
pub const CORNER_SIZE: f32 = 26.;
const CORNER_GROUP: &str = "format-bar-corner";
/// Room between the pill and the window's right edge that puts the pill's
/// last slot (the corner button's) at [`CORNER_CENTER`].
pub const PILL_RIGHT: f32 = CORNER_CENTER - PILL_BORDER - PILL_PADDING - CORNER_SIZE / 2.;
const MENU_WIDTH: f32 = 200.;
const MENU_PADDING: f32 = 4.;
const MENU_ROW_HEIGHT: f32 = 28.;

actions!(format_menu, [Dismiss]);

const MENU_KEY_CONTEXT: &str = "FormatMenu";

/// Registers the menu's key bindings; call once at startup.
pub fn init(cx: &mut App) {
    cx.bind_keys([KeyBinding::new("escape", Dismiss, Some(MENU_KEY_CONTEXT))]);
}

/// What a pill menu button tells the workspace, with its window bounds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MenuButton {
    /// Pressed: open or close its menu.
    Pressed(Menu),
    /// The open menu's button was painted (it may have moved: the menu
    /// follows it).
    Painted,
}

/// Handles a [`MenuButton`] event.
pub type OnMenuButton = Rc<dyn Fn(MenuButton, Bounds<Pixels>, &mut Window, &mut App)>;

/// Closes the panel open over the note (⌘K, ⌘P, Settings).
pub type OnDismiss = Rc<dyn Fn(&mut Window, &mut App)>;

/// The popup size of `menu`: (width, height) in points.
pub fn menu_size(menu: Menu) -> (f32, f32) {
    let rows = menu_commands(menu).len() as f32;
    (MENU_WIDTH, rows * MENU_ROW_HEIGHT + 2. * MENU_PADDING)
}

/// Narrowest window whose expanded pill also has room for the word count
/// (the buttons take ≈290 pt; the count, up to "99999 words", ≈80 pt more).
/// Narrower windows drop the count so the buttons keep their size. Guarded
/// by `the_word_count_shows_with_room_and_never_pushes_the_pill_out`: grow
/// the pill and that test fails until this grows too.
pub const WORD_COUNT_MIN_WINDOW_WIDTH: f32 = 420.;

/// Whether the pill shows the word count in a `window_width`-wide window:
/// always when collapsed (the pill is short), else only with room for it.
pub fn shows_word_count(collapsed: bool, window_width: f32) -> bool {
    collapsed || window_width >= WORD_COUNT_MIN_WINDOW_WIDTH
}

/// "1 word", "42 words". Markdown markers (`-`, `[x]`, `##`) are not words.
pub fn words_label(text: &str) -> String {
    let words = text
        .split_whitespace()
        .filter(|word| !matches!(*word, "[x]" | "[X]") && word.chars().any(char::is_alphanumeric))
        .count();
    match words {
        1 => "1 word".into(),
        n => format!("{n} words"),
    }
}

/// The floating, translucent pill in the bottom-right corner of the note: a
/// leading "Aa" toggle, then the buttons unless `collapsed` (`open` is the
/// menu showing, `on_menu` opens or closes one), the word count when
/// `show_words`, then an empty slot under the [`corner_button`], which
/// hides it. With `dismiss` (a panel is open over the note), a press on any
/// button but the menu buttons only calls it, like a press anywhere on the
/// note; the menu buttons still open their menu in one press.
#[allow(clippy::too_many_arguments)]
pub fn format_pill<F>(
    editor: &Entity<Editor>,
    collapsed: bool,
    show_words: bool,
    open: Option<Menu>,
    on_menu: OnMenuButton,
    on_toggle: F,
    dismiss: Option<OnDismiss>,
    cx: &App,
) -> impl IntoElement + use<F>
where
    F: Fn(&mut Window, &mut App) + 'static,
{
    let label = if collapsed {
        "Show Formatting"
    } else {
        "Collapse Formatting"
    };
    pill()
        .child(
            button("format-toggle", false, label, "")
                .child(
                    div()
                        .text_size(px(12.5))
                        .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                        .text_color(theme::format_icon())
                        .child("Aa"),
                )
                .on_click(move |_, window, cx| on_toggle(window, cx))
                .map(|b| or_dismiss(b, &dismiss))
                .test_support(),
        )
        .when(!collapsed, |pill| {
            pill.child(divider())
                .child(buttons(editor, open, on_menu, &dismiss, cx))
        })
        .when(show_words, |pill| {
            pill.child(divider()).child(
                div()
                    .id("format-word-count")
                    .flex_none()
                    .px(px(6.))
                    .whitespace_nowrap()
                    .text_size(px(theme::FORMAT_META_TEXT))
                    .text_color(theme::format_meta())
                    .child(words_label(editor.read(cx).text()))
                    .test_support(),
            )
        })
        .child(div().flex_none().w(px(CORNER_SIZE)))
        .test_support()
}

/// With `dismiss`, a press on `button` only calls it: captured, so the
/// button's own click never starts.
fn or_dismiss(button: Stateful<Div>, dismiss: &Option<OnDismiss>) -> Stateful<Div> {
    let Some(dismiss) = dismiss.clone() else {
        return button;
    };
    button.capture_any_mouse_down(move |event, window, cx| {
        if event.button == MouseButton::Left {
            cx.stop_propagation();
            dismiss(window, cx);
        }
    })
}

/// The one button at a fixed spot in the bottom-right corner that shows and
/// hides the pill: a round "T" on its own while the pill is hidden, the "×"
/// in the pill's last slot while it shows (`pill_shown`). `on_toggle` gets
/// whether the keyboard pressed it (Space or Enter on its `focus`, a tab
/// stop). While the pill is hidden it shows with the rest of the chrome
/// (`chrome`) and is transparent otherwise, but always there: a click on
/// its spot right as the pointer comes back, before a frame has shown it,
/// still shows the pill and never reaches the note. With `dismiss` and the
/// pill shown, a press only calls it, like the pill's other buttons.
pub fn corner_button<F: Fn(bool, &mut Window, &mut App) + 'static>(
    pill_shown: bool,
    chrome: bool,
    focus: &FocusHandle,
    dismiss: Option<OnDismiss>,
    on_toggle: F,
) -> impl IntoElement + use<F> {
    let label = if pill_shown {
        "Hide Formatting Bar"
    } else {
        "Show Formatting Bar"
    };
    let glyph = if pill_shown {
        bar_icon(Icon::X, theme::FORMAT_ICON)
    } else {
        bar_icon(Icon::Type, 14.)
    };
    div()
        .id("format-bar-corner")
        .group(CORNER_GROUP)
        .track_focus(focus)
        .block_mouse_except_scroll()
        .absolute()
        .right(px(CORNER_CENTER - CORNER_SIZE / 2.))
        .bottom(px(CORNER_CENTER - CORNER_SIZE / 2.))
        .size(px(CORNER_SIZE))
        .flex()
        .items_center()
        .justify_center()
        .cursor_pointer()
        .map(|button| {
            if pill_shown {
                // Drawn as one of the pill's buttons, over its last slot.
                button.rounded(px(6.)).child(
                    div()
                        .id("format-bar-corner-wash")
                        .w(px(theme::FORMAT_BUTTON_WIDTH))
                        .h(px(theme::FORMAT_BUTTON_HEIGHT))
                        .flex()
                        .items_center()
                        .justify_center()
                        .rounded(px(6.))
                        .group_hover(CORNER_GROUP, |style| style.bg(theme::hover()))
                        .group_active(CORNER_GROUP, |style| style.bg(theme::pressed()))
                        .child(glyph),
                )
            } else {
                button
                    .when(!chrome, |button| button.opacity(0.))
                    .rounded_full()
                    .bg(theme::popover_bg())
                    .border_1()
                    .border_color(theme::popover_border())
                    .shadow(vec![BoxShadow {
                        color: theme::popover_shadow().into(),
                        offset: point(px(0.), px(2.)),
                        blur_radius: px(8.),
                        spread_radius: px(0.),
                        inset: false,
                    }])
                    .hover(|style| style.bg(theme::hover()))
                    .active(|style| style.bg(theme::pressed()))
                    .child(glyph)
            }
        })
        .focus_visible(|style| style.border_1().border_color(theme::accent()))
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .on_click(move |event: &ClickEvent, window, cx| on_toggle(event.is_keyboard(), window, cx))
        .when(pill_shown, |button| or_dismiss(button, &dismiss))
        .tooltip(move |_, cx| -> AnyView {
            cx.new(|_| Tip {
                label: label.into(),
                keys: "⇧⌘F".into(),
            })
            .into()
        })
        .test_support()
}

fn pill() -> Stateful<Div> {
    div()
        .id("format-bar")
        // Clicks stop at the pill; the wheel scrolls the note under it.
        .block_mouse_except_scroll()
        .absolute()
        .right(px(PILL_RIGHT))
        .bottom(px(PILL_INSET))
        .flex_none()
        .h(px(theme::FORMAT_BAR_HEIGHT))
        .px(px(PILL_PADDING))
        .flex()
        .items_center()
        .gap(px(theme::FORMAT_BUTTON_GAP))
        .rounded(px(theme::FORMAT_BAR_HEIGHT / 2.))
        .bg(theme::popover_bg())
        .border(px(PILL_BORDER))
        .border_color(theme::popover_border())
        .shadow(vec![BoxShadow {
            color: theme::popover_shadow().into(),
            offset: point(px(0.), px(4.)),
            blur_radius: px(16.),
            spread_radius: px(0.),
            inset: false,
        }])
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
}

fn divider() -> Div {
    div()
        .flex_none()
        .mx(px(2.))
        .w(px(1.))
        .h(px(16.))
        .bg(theme::hairline())
}

/// The heading, style, inline and list buttons in their groups.
fn buttons(
    editor: &Entity<Editor>,
    open: Option<Menu>,
    on_menu: OnMenuButton,
    dismiss: &Option<OnDismiss>,
    cx: &App,
) -> Div {
    let view = editor.read(cx);
    let state = view.format_state();
    let focus = view.focus_handle(cx);
    let menu_button = |menu: Menu, id: &'static str, glyph: Icon, label: &'static str| {
        let commands = menu_commands(menu);
        let active = match menu {
            // Body is the default, not a style.
            Menu::Heading => state.heading.is_some(),
            _ => commands.iter().any(|c| (c.active)(&state)),
        };
        let on_menu = on_menu.clone();
        let on_painted = (open == Some(menu)).then(|| on_menu.clone());
        // The button's window bounds, known once painted: the menu opens over it.
        let bounds = Rc::new(std::cell::Cell::new(Bounds::default()));
        let painted = bounds.clone();
        button(id, active || open == Some(menu), label, "")
            .relative()
            .child(bar_icon(glyph, theme::FORMAT_ICON))
            .child(
                canvas(
                    move |b, window, cx| {
                        painted.set(b);
                        if let Some(on_painted) = on_painted {
                            window.defer(cx, move |window, cx| {
                                on_painted(MenuButton::Painted, b, window, cx)
                            });
                        }
                    },
                    |_, _, _, _| {},
                )
                .absolute()
                .size_full(),
            )
            // Opens on press, like a native pop-up button.
            .capture_any_mouse_down(move |event, window, cx| {
                if event.button != MouseButton::Left {
                    return;
                }
                cx.stop_propagation();
                on_menu(MenuButton::Pressed(menu), bounds.get(), window, cx);
            })
            .test_support()
    };
    let command_button = |id: &'static str, command: &'static Command| {
        let focus = focus.clone();
        button(id, (command.active)(&state), command.label, command.keys)
            .child(bar_icon(command.icon, theme::FORMAT_ICON))
            .on_click(move |_, window, cx| run(command, &focus, window, cx))
            .map(|b| or_dismiss(b, dismiss))
            .test_support()
    };
    div()
        .flex()
        .items_center()
        .gap(px(theme::FORMAT_BUTTON_GAP))
        .child(menu_button(
            Menu::Heading,
            "format-heading",
            Icon::Heading,
            "Heading",
        ))
        .child(menu_button(
            Menu::Style,
            "format-style",
            Icon::TextCursor,
            "Text Style",
        ))
        .child(command_button("format-link", &LINK))
        .child(command_button("format-image", &IMAGE))
        .child(command_button("format-code", &CODE))
        .child(divider())
        .child(command_button("format-code-block", &CODE_BLOCK))
        .child(command_button("format-quote", &QUOTE))
        .child(divider())
        .child(menu_button(Menu::List, "format-list", Icon::List, "List"))
}

/// Focuses the editor and dispatches the command's action to it.
fn run(command: &Command, focus: &FocusHandle, window: &mut Window, cx: &mut App) {
    window.focus(focus, cx);
    window.dispatch_action((command.action)(), cx);
}

/// What a pill menu asks of the workspace hosting it.
pub enum FormatMenuEvent {
    /// Run this editor action on the note (the menu closes first).
    Run(Box<dyn Action>),
    Dismiss,
}

/// A pill menu (headings, styles, lists) as the root of its popup panel:
/// the theme's popover tint over the panel's blur, one row per command.
pub struct FormatMenu {
    menu: Menu,
    state: FormatState,
    focus_handle: FocusHandle,
}

impl EventEmitter<FormatMenuEvent> for FormatMenu {}

impl Focusable for FormatMenu {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl FormatMenu {
    /// `state` is the note's formatting at the caret (marks active rows).
    pub fn new(menu: Menu, state: FormatState, cx: &mut Context<Self>) -> Self {
        Self {
            menu,
            state,
            focus_handle: cx.focus_handle(),
        }
    }

    pub fn menu(&self) -> Menu {
        self.menu
    }
}

impl Render for FormatMenu {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .id("format-menu")
            .key_context(MENU_KEY_CONTEXT)
            .track_focus(&self.focus_handle)
            .on_action(cx.listener(|_, _: &Dismiss, _, cx| cx.emit(FormatMenuEvent::Dismiss)))
            .size_full()
            .p(px(MENU_PADDING))
            .flex()
            .flex_col()
            .bg(theme::popover_bg())
            .text_size(px(13.))
            .children(menu_commands(self.menu).iter().map(|command| {
                let active = (command.active)(&self.state);
                div()
                    .id(command.label)
                    .flex_none()
                    .h(px(MENU_ROW_HEIGHT))
                    .px(px(8.))
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .rounded(px(6.))
                    .cursor_pointer()
                    .hover(|style| style.bg(theme::hover()))
                    .on_click(cx.listener(move |_, _, _, cx| {
                        cx.emit(FormatMenuEvent::Run((command.action)()))
                    }))
                    .child(bar_icon(command.icon, 14.))
                    .child(
                        div()
                            .flex_1()
                            .text_color(if active {
                                theme::accent()
                            } else {
                                theme::text()
                            })
                            .child(command.label),
                    )
                    .child(div().text_color(theme::text_dim()).child(command.keys))
                    .test_support()
            }))
            .test_support()
    }
}

fn bar_icon(glyph: Icon, side: f32) -> impl IntoElement {
    icon(glyph)
        .size(px(side))
        .flex_none()
        .text_color(theme::format_icon())
}

fn button(
    id: &'static str,
    active: bool,
    label: &'static str,
    keys: &'static str,
) -> Stateful<Div> {
    div()
        .id(id)
        .flex_none()
        .w(px(theme::FORMAT_BUTTON_WIDTH))
        .h(px(theme::FORMAT_BUTTON_HEIGHT))
        .flex()
        .items_center()
        .justify_center()
        .rounded(px(6.))
        .cursor_pointer()
        .when(active, |el| el.bg(theme::accent_wash()))
        .hover(|style| style.bg(theme::hover()))
        .active(|style| style.bg(theme::pressed()))
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .tooltip(move |_, cx| -> AnyView {
            cx.new(|_| Tip {
                label: label.into(),
                keys: keys.into(),
            })
            .into()
        })
}

struct Tip {
    label: SharedString,
    keys: SharedString,
}

impl Render for Tip {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .flex()
            .items_center()
            .gap(px(6.))
            .px(px(8.))
            .py(px(4.))
            .rounded(px(6.))
            .bg(theme::surface())
            .border_1()
            .border_color(theme::border())
            .text_size(px(11.))
            .text_color(theme::text())
            .child(self.label.clone())
            .when(!self.keys.is_empty(), |el| {
                el.child(div().text_color(theme::text_dim()).child(self.keys.clone()))
            })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn words_label_counts_words_not_markers() {
        assert_eq!(words_label(""), "0 words");
        assert_eq!(words_label("  one  "), "1 word");
        assert_eq!(words_label("- [ ] buy milk\n\n## Two"), "3 words");
        assert_eq!(words_label("[x] — -- ##"), "0 words");
        assert_eq!(words_label("héllo 世界"), "2 words");
    }

    #[test]
    fn the_word_count_gives_way_to_the_buttons_in_a_narrow_window() {
        let narrowest = crate::macos::MIN_WINDOW_SIZE.0;
        assert!(!shows_word_count(false, narrowest));
        assert!(!shows_word_count(false, WORD_COUNT_MIN_WINDOW_WIDTH - 1.));
        assert!(shows_word_count(false, WORD_COUNT_MIN_WINDOW_WIDTH));
        // The collapsed pill is short enough for it at any width.
        assert!(shows_word_count(true, narrowest));
    }
}
