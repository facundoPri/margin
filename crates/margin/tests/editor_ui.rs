//! GPUI tests for the editor view: real key/mouse dispatch through a test window.

use std::cell::Cell;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use gpui_kit::test::TestWindowExt;
use gpui_kit::{
    AnyWindowHandle, AppContext, Bounds, ClipboardItem, Context, Entity, EntityInputHandler,
    Focusable, InputEvent, InteractiveElement, IntoElement, KeyBinding, Modifiers, MouseButton,
    MouseDownEvent, MouseMoveEvent, MouseUpEvent, ParentElement, Pixels, Point, Render,
    ScrollDelta, Styled, TestAppContext, Window, WindowBounds, WindowOptions, div, point, px, size,
};
use margin::editor::{Editor, EditorEvent, Insets};
use margin_calc::{Calculator, Rates};

gpui_kit::actions!(editor_ui_test, [Hide]);

/// Stands in for the workspace: hides on Esc when the editor lets it through.
struct Host {
    editor: Entity<Editor>,
    hidden: Rc<Cell<bool>>,
}

impl Render for Host {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let hidden = self.hidden.clone();
        div()
            .key_context("Host")
            .size_full()
            .on_action(move |_: &Hide, _, _| hidden.set(true))
            .child(self.editor.clone())
    }
}

fn calculator() -> Arc<Calculator> {
    Arc::new(Calculator::new(Rates {
        base: "EUR".into(),
        date: String::new(),
        rates: Default::default(),
    }))
}

struct Fixture {
    window: AnyWindowHandle,
    editor: Entity<Editor>,
    hidden: Rc<Cell<bool>>,
}

fn open(cx: &mut TestAppContext, text: &str) -> Fixture {
    cx.update(|cx| {
        gpui_kit::init(cx);
        margin::editor::init(cx);
        cx.bind_keys([KeyBinding::new("escape", Hide, Some("Host"))]);
    });
    let hidden = Rc::new(Cell::new(false));
    let text = text.to_owned();
    let (window, editor) = cx.update(|cx| {
        let mut editor = None;
        let (window, _) = gpui_kit::open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(Bounds {
                    origin: Point::default(),
                    size: size(px(720.), px(440.)),
                })),
                ..Default::default()
            },
            cx,
            |window, cx| {
                let e = cx.new(|cx| Editor::new(&text, calculator(), window, cx));
                editor = Some(e.clone());
                cx.new(|_| Host {
                    editor: e,
                    hidden: hidden.clone(),
                })
            },
        )
        .expect("open window");
        (window, editor.expect("editor built"))
    });
    cx.update_window(window, |_, window, cx| {
        window.focus(&editor.focus_handle(cx), cx);
        window.render_frame(cx);
    })
    .unwrap();
    Fixture {
        window,
        editor,
        hidden,
    }
}

impl Fixture {
    fn with<R>(
        &self,
        cx: &mut TestAppContext,
        f: impl FnOnce(&mut Window, &mut gpui_kit::App) -> R,
    ) -> R {
        cx.update_window(self.window, |_, window, cx| f(window, cx))
            .unwrap()
    }

    fn input(&self, cx: &mut TestAppContext, text: &str) {
        self.with(cx, |window, cx| window.input(text, cx));
    }

    fn press(&self, cx: &mut TestAppContext, key: &str) {
        self.with(cx, |window, cx| window.press(key, cx));
    }

    fn text(&self, cx: &mut TestAppContext) -> String {
        self.editor
            .read_with(cx, |editor, _| editor.text().to_owned())
    }

    fn selection(&self, cx: &mut TestAppContext) -> (usize, usize) {
        self.editor.read_with(cx, |editor, _| editor.selection())
    }

    fn set_selection(&self, cx: &mut TestAppContext, anchor: usize, head: usize) {
        self.editor
            .update(cx, |editor, cx| editor.set_selection(anchor, head, cx));
        self.with(cx, |window, cx| window.render_frame(cx));
    }

    /// Top-left of the editor element in window coordinates.
    fn editor_origin(&self, cx: &mut TestAppContext) -> Point<Pixels> {
        self.with(cx, |window, _| window.find("editor").bounds().origin)
    }

    /// Mouse down + up at a window position with a click count and modifiers.
    fn click(
        &self,
        cx: &mut TestAppContext,
        position: Point<Pixels>,
        count: usize,
        modifiers: Modifiers,
    ) {
        self.with(cx, |window, cx| {
            window.render_frame(cx);
            for click_count in 1..=count {
                window.dispatch_event(
                    MouseDownEvent {
                        button: MouseButton::Left,
                        position,
                        modifiers,
                        click_count,
                        first_mouse: false,
                    }
                    .to_platform_input(),
                    cx,
                );
                window.dispatch_event(
                    MouseUpEvent {
                        button: MouseButton::Left,
                        position,
                        modifiers,
                        click_count,
                    }
                    .to_platform_input(),
                    cx,
                );
            }
            window.render_frame(cx);
        });
    }

    /// Window position inside text row `line` of a document of body lines,
    /// `x` pixels from the text column's left edge.
    fn body_line_point(&self, cx: &mut TestAppContext, line: usize, x: f32) -> Point<Pixels> {
        let origin = self.editor_origin(cx);
        // Padding 24 × 8, row height = 15 * 1.35 = 20.25.
        point(
            origin.x + px(24. + x),
            origin.y + px(8. + 20.25 * line as f32 + 10.),
        )
    }
}

// ---- typing -----------------------------------------------------------------

#[gpui_kit::test]
fn typing_updates_text(cx: &mut TestAppContext) {
    let f = open(cx, "");
    f.input(cx, "hello world");
    assert_eq!(f.text(cx), "hello world");
    assert_eq!(f.selection(cx), (11, 11));
}

#[gpui_kit::test]
fn typing_unicode_and_emoji(cx: &mut TestAppContext) {
    let f = open(cx, "");
    f.input(cx, "café 🦀 中文");
    assert_eq!(f.text(cx), "café 🦀 中文");
}

#[gpui_kit::test]
fn typing_emits_changed(cx: &mut TestAppContext) {
    let f = open(cx, "");
    let count = Rc::new(Cell::new(0));
    let seen = count.clone();
    let _subscription = cx.update(|cx| {
        cx.subscribe(&f.editor, move |_, event: &EditorEvent, _| {
            if let EditorEvent::Changed = event {
                seen.set(seen.get() + 1);
            }
        })
    });
    f.input(cx, "ab");
    f.press(cx, "backspace");
    assert_eq!(count.get(), 3);
    f.press(cx, "left");
    assert_eq!(count.get(), 3, "caret motion is not a text change");
}

#[gpui_kit::test]
fn set_text_replaces_and_moves_caret_to_end(cx: &mut TestAppContext) {
    let f = open(cx, "old");
    f.editor
        .update(cx, |editor, cx| editor.set_text("new text", cx));
    assert_eq!(f.text(cx), "new text");
    assert_eq!(f.selection(cx), (8, 8));
    f.press(cx, "cmd-z");
    assert_eq!(f.text(cx), "new text", "set_text leaves no undo entry");
}

#[gpui_kit::test]
fn backspace_and_delete(cx: &mut TestAppContext) {
    let f = open(cx, "abcd");
    f.set_selection(cx, 2, 2);
    f.press(cx, "backspace");
    assert_eq!(f.text(cx), "acd");
    f.press(cx, "delete");
    assert_eq!(f.text(cx), "ad");
}

#[gpui_kit::test]
fn word_and_line_deletion(cx: &mut TestAppContext) {
    let f = open(cx, "one two three");
    f.press(cx, "cmd-down");
    f.press(cx, "alt-backspace");
    assert_eq!(f.text(cx), "one two ");
    f.press(cx, "cmd-backspace");
    assert_eq!(f.text(cx), "");
}

#[gpui_kit::test]
fn select_all_then_type_replaces(cx: &mut TestAppContext) {
    let f = open(cx, "line one\nline two");
    f.press(cx, "cmd-a");
    f.input(cx, "x");
    assert_eq!(f.text(cx), "x");
}

// ---- undo -------------------------------------------------------------------

#[gpui_kit::test]
fn cmd_z_undoes_and_cmd_shift_z_redoes(cx: &mut TestAppContext) {
    let f = open(cx, "");
    f.input(cx, "abc");
    f.press(cx, "cmd-z");
    assert_eq!(f.text(cx), "");
    f.press(cx, "cmd-shift-z");
    assert_eq!(f.text(cx), "abc");
}

#[gpui_kit::test]
fn undo_steps_by_word(cx: &mut TestAppContext) {
    let f = open(cx, "");
    f.input(cx, "hello world");
    f.press(cx, "cmd-z");
    assert_eq!(f.text(cx), "hello");
}

// ---- motion -----------------------------------------------------------------

#[gpui_kit::test]
fn arrows_move_and_extend(cx: &mut TestAppContext) {
    let f = open(cx, "abc");
    f.press(cx, "right");
    f.press(cx, "right");
    assert_eq!(f.selection(cx), (2, 2));
    f.press(cx, "shift-left");
    assert_eq!(f.selection(cx), (2, 1));
    f.press(cx, "cmd-right");
    assert_eq!(f.selection(cx), (3, 3));
    f.press(cx, "cmd-shift-left");
    assert_eq!(f.selection(cx), (3, 0));
}

#[gpui_kit::test]
fn word_motion_with_alt(cx: &mut TestAppContext) {
    let f = open(cx, "hello brave world");
    f.press(cx, "alt-right");
    assert_eq!(f.selection(cx), (5, 5));
    f.press(cx, "alt-shift-right");
    assert_eq!(f.selection(cx), (5, 11));
}

#[gpui_kit::test]
fn up_down_move_between_lines_keeping_column(cx: &mut TestAppContext) {
    let f = open(cx, "abcd\nx\nabcd");
    f.set_selection(cx, 3, 3);
    f.press(cx, "down");
    assert_eq!(f.selection(cx), (6, 6), "clamped to the short line's end");
    f.press(cx, "down");
    assert_eq!(f.selection(cx), (10, 10), "goal column restored");
    f.press(cx, "up");
    f.press(cx, "up");
    assert_eq!(f.selection(cx), (3, 3));
    f.press(cx, "up");
    assert_eq!(
        f.selection(cx),
        (0, 0),
        "up on the first row goes to the start"
    );
}

#[gpui_kit::test]
fn shift_down_extends_selection(cx: &mut TestAppContext) {
    let f = open(cx, "ab\ncd");
    f.press(cx, "shift-down");
    assert_eq!(f.selection(cx), (0, 3));
}

#[gpui_kit::test]
fn cmd_up_down_go_to_document_edges(cx: &mut TestAppContext) {
    let f = open(cx, "a\nb\nc");
    f.press(cx, "cmd-down");
    assert_eq!(f.selection(cx), (5, 5));
    f.press(cx, "cmd-shift-up");
    assert_eq!(f.selection(cx), (5, 0));
}

// ---- markdown commands --------------------------------------------------------

#[gpui_kit::test]
fn enter_on_plain_line_inserts_newline(cx: &mut TestAppContext) {
    let f = open(cx, "plain");
    f.press(cx, "cmd-down");
    f.press(cx, "enter");
    f.input(cx, "next");
    assert_eq!(f.text(cx), "plain\nnext");
}

#[gpui_kit::test]
fn enter_continues_a_bullet_list(cx: &mut TestAppContext) {
    let f = open(cx, "- one");
    f.press(cx, "cmd-down");
    f.press(cx, "enter");
    f.input(cx, "two");
    assert_eq!(f.text(cx), "- one\n- two");
    f.press(cx, "enter");
    f.press(cx, "enter");
    assert_eq!(
        f.text(cx),
        "- one\n- two\n",
        "enter on an empty item ends the list"
    );
}

#[gpui_kit::test]
fn format_shortcuts_wrap_the_word(cx: &mut TestAppContext) {
    let f = open(cx, "word");
    f.press(cx, "cmd-b");
    assert_eq!(f.text(cx), "**word**");
    f.press(cx, "cmd-z");
    f.press(cx, "cmd-shift-x");
    assert_eq!(f.text(cx), "~~word~~");
}

#[gpui_kit::test]
fn block_shortcuts_toggle_prefixes(cx: &mut TestAppContext) {
    let f = open(cx, "item");
    // ⇧⌘8 / ⇧⌘9 / ⇧⌘7 as macOS delivers them (shift folded into the symbol).
    f.press(cx, "cmd-*");
    assert_eq!(f.text(cx), "- item");
    f.press(cx, "cmd-(");
    assert_eq!(f.text(cx), "- [ ] item");
    f.press(cx, "cmd-alt-2");
    assert_eq!(f.text(cx), "## item");
    f.press(cx, "cmd-&");
    assert_eq!(f.text(cx), "1. item");
}

#[gpui_kit::test]
fn tab_indents_list_and_shift_tab_outdents(cx: &mut TestAppContext) {
    let f = open(cx, "- item");
    f.press(cx, "tab");
    assert_eq!(f.text(cx), "  - item");
    f.press(cx, "shift-tab");
    assert_eq!(f.text(cx), "- item");
}

// ---- tasks ------------------------------------------------------------------

#[gpui_kit::test]
fn clicking_a_checkbox_toggles_without_moving_the_caret(cx: &mut TestAppContext) {
    let f = open(cx, "- [ ] buy milk\nnext");
    f.set_selection(cx, 17, 17);
    let checkbox = f
        .editor
        .read_with(cx, |editor, _| editor.task_checkbox_bounds(0))
        .expect("task line has a checkbox");
    let origin = f.editor_origin(cx);
    f.with(cx, |window, cx| {
        window.click_at("editor", checkbox.center() - origin, cx)
    });
    assert_eq!(f.text(cx), "- [x] buy milk\nnext");
    assert_eq!(f.selection(cx), (17, 17));
    f.with(cx, |window, cx| {
        window.click_at("editor", checkbox.center() - origin, cx)
    });
    assert_eq!(f.text(cx), "- [ ] buy milk\nnext");
}

#[gpui_kit::test]
fn cmd_enter_toggles_the_task_on_the_caret_line(cx: &mut TestAppContext) {
    let f = open(cx, "a\n- [ ] task");
    f.press(cx, "cmd-down");
    f.press(cx, "cmd-enter");
    assert_eq!(f.text(cx), "a\n- [x] task");
    f.press(cx, "cmd-z");
    assert_eq!(f.text(cx), "a\n- [ ] task");
}

#[gpui_kit::test]
fn plain_lines_have_no_checkbox(cx: &mut TestAppContext) {
    let f = open(cx, "plain");
    let checkbox = f
        .editor
        .read_with(cx, |editor, _| editor.task_checkbox_bounds(0));
    assert!(checkbox.is_none());
}

// ---- clipboard ----------------------------------------------------------------

#[gpui_kit::test]
fn copy_cut_paste_plain_text(cx: &mut TestAppContext) {
    let f = open(cx, "alpha beta");
    f.set_selection(cx, 0, 5);
    f.press(cx, "cmd-c");
    let copied = cx.update(|cx| cx.read_from_clipboard().and_then(|item| item.text()));
    assert_eq!(copied.as_deref(), Some("alpha"));
    f.press(cx, "cmd-x");
    assert_eq!(f.text(cx), " beta");
    cx.update(|cx| cx.write_to_clipboard(ClipboardItem::new_string("one\r\ntwo".into())));
    f.press(cx, "cmd-v");
    assert_eq!(f.text(cx), "one\ntwo beta");
}

// ---- IME / escape -------------------------------------------------------------

#[gpui_kit::test]
fn escape_cancels_marked_text_and_does_not_hide(cx: &mut TestAppContext) {
    let f = open(cx, "a");
    f.press(cx, "cmd-down");
    let editor = f.editor.clone();
    f.with(cx, |window, cx| {
        editor.update(cx, |editor, cx| {
            editor.replace_and_mark_text_in_range(None, "か", None, window, cx);
            assert_eq!(editor.marked_text_range(window, cx), Some(1..2));
        })
    });
    assert_eq!(f.text(cx), "aか");
    f.press(cx, "escape");
    assert_eq!(f.text(cx), "a");
    assert!(
        !f.hidden.get(),
        "escape with marked text stops at the editor"
    );
    f.press(cx, "escape");
    assert!(f.hidden.get(), "plain escape propagates to the workspace");
}

#[gpui_kit::test]
fn ime_composition_commits_through_the_input_handler(cx: &mut TestAppContext) {
    let f = open(cx, "");
    let editor = f.editor.clone();
    f.with(cx, |window, cx| {
        editor.update(cx, |editor, cx| {
            editor.replace_and_mark_text_in_range(None, "n", None, window, cx);
            editor.replace_and_mark_text_in_range(None, "に", None, window, cx);
            editor.replace_text_in_range(None, "日", window, cx);
            assert_eq!(editor.marked_text_range(window, cx), None);
            let selection = editor.selected_text_range(false, window, cx).unwrap();
            assert_eq!(selection.range, 1..1);
        })
    });
    assert_eq!(f.text(cx), "日");
    f.press(cx, "cmd-z");
    assert_eq!(f.text(cx), "", "a composition undoes as one step");
}

#[gpui_kit::test]
fn a_pause_mid_composition_keeps_one_undo_step(cx: &mut TestAppContext) {
    let f = open(cx, "");
    f.input(cx, "a");
    cx.executor().advance_clock(Duration::from_secs(2));
    let editor = f.editor.clone();
    f.with(cx, |window, cx| {
        editor.update(cx, |editor, cx| {
            editor.replace_and_mark_text_in_range(None, "n", None, window, cx);
        })
    });
    // The user thinks over the candidates for longer than the undo pause.
    cx.executor().advance_clock(Duration::from_secs(2));
    f.with(cx, |window, cx| {
        editor.update(cx, |editor, cx| {
            editor.replace_and_mark_text_in_range(None, "に", None, window, cx);
            editor.replace_text_in_range(None, "日", window, cx);
        })
    });
    assert_eq!(f.text(cx), "a日");
    f.press(cx, "cmd-z");
    assert_eq!(f.text(cx), "a", "the whole composition undoes at once");
    f.press(cx, "cmd-z");
    assert_eq!(f.text(cx), "");
}

#[gpui_kit::test]
fn input_handler_reports_bounds_for_the_caret(cx: &mut TestAppContext) {
    let f = open(cx, "ab\ncd");
    let editor = f.editor.clone();
    let bounds = f.with(cx, |window, cx| {
        editor.update(cx, |editor, cx| {
            editor.bounds_for_range(3..3, Bounds::default(), window, cx)
        })
    });
    let bounds = bounds.expect("laid out");
    let first = f.body_line_point(cx, 0, 0.);
    assert!(
        bounds.top() > first.y - px(10.),
        "second line is below the first"
    );
}

// ---- mouse ------------------------------------------------------------------

#[gpui_kit::test]
fn click_places_caret_and_shift_click_extends(cx: &mut TestAppContext) {
    let f = open(cx, "first line\nsecond line\nthird");
    let line1 = f.body_line_point(cx, 1, 0.);
    f.click(cx, line1, 1, Modifiers::default());
    assert_eq!(f.selection(cx), (11, 11));
    let line2 = f.body_line_point(cx, 2, 0.);
    f.click(cx, line2, 1, Modifiers::shift());
    assert_eq!(f.selection(cx), (11, 23));
}

#[gpui_kit::test]
fn click_below_the_text_goes_to_the_end(cx: &mut TestAppContext) {
    let f = open(cx, "one\ntwo");
    let below = f.body_line_point(cx, 8, 0.);
    f.click(cx, below, 1, Modifiers::default());
    assert_eq!(f.selection(cx), (7, 7));
}

#[gpui_kit::test]
fn double_click_selects_word_and_triple_click_selects_line(cx: &mut TestAppContext) {
    let f = open(cx, "alpha beta\ngamma");
    let start = f.body_line_point(cx, 0, 1.);
    f.click(cx, start, 2, Modifiers::default());
    assert_eq!(f.selection(cx), (0, 5));
    f.click(cx, start, 3, Modifiers::default());
    assert_eq!(f.selection(cx), (0, 11));
}

#[gpui_kit::test]
fn drag_selects_across_lines(cx: &mut TestAppContext) {
    let f = open(cx, "first\nsecond\nthird");
    let from = f.body_line_point(cx, 0, 0.);
    let to = f.body_line_point(cx, 2, 0.);
    f.with(cx, |window, cx| window.drag(from, to, cx));
    assert_eq!(f.selection(cx), (0, 13));
}

#[gpui_kit::test]
fn a_selection_drag_ends_on_mouse_up(cx: &mut TestAppContext) {
    let f = open(cx, "first\nsecond\nthird");
    let start = f.body_line_point(cx, 0, 0.);
    f.click(cx, start, 1, Modifiers::default());
    // A left-button move arriving after the release (the press began
    // elsewhere) does not extend the old selection.
    let later = f.body_line_point(cx, 2, 0.);
    f.with(cx, |window, cx| {
        window.dispatch_event(
            MouseMoveEvent {
                position: later,
                pressed_button: Some(MouseButton::Left),
                modifiers: Modifiers::default(),
            }
            .to_platform_input(),
            cx,
        );
        window.render_frame(cx);
    });
    assert_eq!(f.selection(cx), (0, 0));
}

// ---- scrolling ----------------------------------------------------------------

fn long_doc() -> String {
    (0..200)
        .map(|i| format!("line {i}"))
        .collect::<Vec<_>>()
        .join("\n")
}

#[gpui_kit::test]
fn wheel_scrolls_vertically_and_ignores_horizontal_delta(cx: &mut TestAppContext) {
    let f = open(cx, &long_doc());
    let scroll = |f: &Fixture, cx: &mut TestAppContext| {
        f.editor.read_with(cx, |editor, _| editor.scroll_offset())
    };
    f.with(cx, |window, cx| {
        window.scroll("editor", ScrollDelta::Pixels(point(px(-300.), px(0.))), cx)
    });
    assert_eq!(scroll(&f, cx), px(0.));
    f.with(cx, |window, cx| {
        window.scroll("editor", ScrollDelta::Pixels(point(px(0.), px(-120.))), cx)
    });
    assert_eq!(scroll(&f, cx), px(120.));
    f.with(cx, |window, cx| {
        window.scroll("editor", ScrollDelta::Pixels(point(px(0.), px(500.))), cx)
    });
    assert_eq!(scroll(&f, cx), px(0.), "clamped at the top");
}

#[gpui_kit::test]
fn the_last_line_can_scroll_above_the_bottom_edge(cx: &mut TestAppContext) {
    let f = open(cx, &long_doc());
    f.with(cx, |window, cx| {
        window.scroll("editor", ScrollDelta::Pixels(point(px(0.), px(-9000.))), cx)
    });
    let scroll = f.editor.read_with(cx, |editor, _| editor.scroll_offset());
    // 200 rows of 20.25 px in a 440 px editor with 8 px vertical padding:
    // the last line stops a third of the readable view above the bottom.
    let view = 440. - 16.;
    let flush = 200. * 20.25 - view;
    let expected = flush + view / 3.;
    assert!(
        (f32::from(scroll) - expected).abs() < 0.01,
        "{scroll:?} vs {expected}"
    );

    let short = open(cx, "one\ntwo");
    short.with(cx, |window, cx| {
        window.scroll("editor", ScrollDelta::Pixels(point(px(0.), px(-300.))), cx)
    });
    let scroll = short
        .editor
        .read_with(cx, |editor, _| editor.scroll_offset());
    assert_eq!(scroll, px(0.), "a note that fits does not scroll");
}

#[gpui_kit::test]
fn moving_the_caret_to_the_end_autoscrolls(cx: &mut TestAppContext) {
    let f = open(cx, &long_doc());
    f.press(cx, "cmd-down");
    let scroll = f.editor.read_with(cx, |editor, _| editor.scroll_offset());
    assert!(scroll > px(3000.), "scrolled to the bottom, got {scroll:?}");
    f.press(cx, "cmd-up");
    let scroll = f.editor.read_with(cx, |editor, _| editor.scroll_offset());
    assert_eq!(scroll, px(0.));
}

#[gpui_kit::test]
fn toggling_a_checkbox_does_not_scroll_to_the_caret(cx: &mut TestAppContext) {
    let doc = format!("- [ ] task\n{}", long_doc());
    let f = open(cx, &doc);
    // Caret at the end, then scroll back up to the task.
    f.press(cx, "cmd-down");
    f.with(cx, |window, cx| {
        window.scroll("editor", ScrollDelta::Pixels(point(px(0.), px(9000.))), cx)
    });
    let scroll = |f: &Fixture, cx: &mut TestAppContext| {
        f.editor.read_with(cx, |editor, _| editor.scroll_offset())
    };
    assert_eq!(scroll(&f, cx), px(0.));
    let checkbox = f
        .editor
        .read_with(cx, |editor, _| editor.task_checkbox_bounds(0))
        .expect("task line has a checkbox");
    let origin = f.editor_origin(cx);
    f.with(cx, |window, cx| {
        window.click_at("editor", checkbox.center() - origin, cx);
        window.render_frame(cx);
    });
    assert!(f.text(cx).starts_with("- [x] task"));
    assert_eq!(scroll(&f, cx), px(0.), "the view stays on the task");
    // ⌘↩ toggles in place too.
    f.press(cx, "cmd-enter");
    f.with(cx, |window, cx| window.render_frame(cx));
    assert_eq!(scroll(&f, cx), px(0.));
}

/// The title bar and pill insets of the workspace.
const INSETS: Insets = Insets {
    top: px(52.),
    bottom: px(54.),
};

#[gpui_kit::test]
fn content_height_is_the_text_alone(cx: &mut TestAppContext) {
    let f = open(cx, "one\ntwo");
    let height = |f: &Fixture, cx: &mut TestAppContext| {
        f.editor.read_with(cx, |editor, _| editor.content_height())
    };
    // Two 20.25 px rows plus 8 px of padding above and below.
    let bare = height(&f, cx);
    assert!(
        (f32::from(bare) - (2. * 20.25 + 16.)).abs() < 0.01,
        "{bare:?}"
    );
    f.editor
        .update(cx, |editor, cx| editor.set_insets(INSETS, cx));
    f.with(cx, |window, cx| window.render_frame(cx));
    assert_eq!(height(&f, cx), bare, "insets are not text");
}

#[gpui_kit::test]
fn the_caret_and_the_text_at_rest_stay_clear_of_the_insets(cx: &mut TestAppContext) {
    let f = open(cx, &long_doc());
    f.editor
        .update(cx, |editor, cx| editor.set_insets(INSETS, cx));
    f.set_selection(cx, 0, 0);
    let bounds = f.with(cx, |window, _| window.find("editor").bounds());
    let clear_top = bounds.top() + INSETS.top;
    let clear_bottom = bounds.bottom() - INSETS.bottom;
    let at = |f: &Fixture, cx: &mut TestAppContext, offset: usize| {
        f.editor
            .read_with(cx, |editor, _| editor.offset_bounds(offset))
            .expect("laid out")
    };
    assert!(
        at(&f, cx, 0).top() >= clear_top,
        "the first line starts below the bar"
    );

    // Revealing the caret at the end keeps it above the pill.
    f.press(cx, "cmd-down");
    let caret = f
        .editor
        .read_with(cx, |editor, _| editor.caret_bounds())
        .expect("laid out");
    assert!(caret.bottom() <= clear_bottom, "{caret:?} under the pill");
    // And back at the top, below the bar.
    f.press(cx, "cmd-up");
    let caret = f
        .editor
        .read_with(cx, |editor, _| editor.caret_bounds())
        .expect("laid out");
    assert!(caret.top() >= clear_top, "{caret:?} under the bar");

    // Scrolled to the end, the last line rests fully clear of the pill.
    f.with(cx, |window, cx| {
        window.scroll(
            "editor",
            ScrollDelta::Pixels(point(px(0.), px(-90000.))),
            cx,
        )
    });
    let end = f.text(cx).len();
    let last = at(&f, cx, end);
    assert!(last.bottom() <= clear_bottom, "{last:?}");
}

#[gpui_kit::test]
fn typing_in_a_long_note_keeps_the_text_in_sync(cx: &mut TestAppContext) {
    let doc = long_doc();
    let f = open(cx, &doc);
    f.set_selection(cx, 0, 0);
    f.press(cx, "cmd-down");
    f.input(cx, "!");
    f.press(cx, "enter");
    f.input(cx, "x");
    assert_eq!(f.text(cx), format!("{doc}!\nx"));
    let lines = f
        .editor
        .read_with(cx, |editor, _| editor.line_infos().len());
    assert_eq!(lines, 201);
}

// ---- results ----------------------------------------------------------------

#[gpui_kit::test]
fn results_follow_the_text(cx: &mut TestAppContext) {
    let f = open(cx, "");
    f.input(cx, "2 + 3");
    let display = |f: &Fixture, cx: &mut TestAppContext| {
        f.editor.read_with(cx, |editor, _| {
            editor
                .results()
                .iter()
                .map(|r| r.as_ref().map(|r| r.display.clone()))
                .collect::<Vec<_>>()
        })
    };
    assert_eq!(display(&f, cx), vec![Some("5".to_owned())]);
    f.input(cx, "0");
    assert_eq!(display(&f, cx), vec![Some("32".to_owned())]);
    f.press(cx, "enter");
    f.input(cx, "buy 2 eggs");
    assert_eq!(display(&f, cx), vec![Some("32".to_owned()), None]);
}

#[gpui_kit::test]
fn clicking_a_result_copies_it(cx: &mut TestAppContext) {
    let f = open(cx, "1200 + 34");
    let bounds = f
        .editor
        .read_with(cx, |editor, _| editor.result_bounds(0))
        .expect("result laid out");
    let before = f.selection(cx);
    let origin = f.editor_origin(cx);
    f.with(cx, |window, cx| {
        window.click_at("editor", bounds.center() - origin, cx)
    });
    let copied = cx.update(|cx| cx.read_from_clipboard().and_then(|item| item.text()));
    assert_eq!(copied.as_deref(), Some("1234"));
    assert_eq!(
        f.selection(cx),
        before,
        "copying a result does not move the caret"
    );
}

#[gpui_kit::test]
fn line_infos_follow_the_text(cx: &mut TestAppContext) {
    let f = open(cx, "a\nb");
    assert_eq!(f.editor.read_with(cx, |e, _| e.line_infos().len()), 2);
    assert_eq!(f.editor.read_with(cx, |e, _| e.results().len()), 2);
    f.press(cx, "cmd-down");
    f.press(cx, "enter");
    assert_eq!(f.editor.read_with(cx, |e, _| e.line_infos().len()), 3);
    assert_eq!(f.editor.read_with(cx, |e, _| e.results().len()), 3);
}
