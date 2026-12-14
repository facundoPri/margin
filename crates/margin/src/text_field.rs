//! A one-line text field (theme names and hex colors in Settings): typing
//! and IME, caret movement, ⌘A, Enter to submit and Esc to cancel. A click
//! focuses it with everything selected.

use std::ops::Range;

use gpui_kit::prelude::*;
use gpui_kit::{
    App, Bounds, Context, ElementInputHandler, EntityInputHandler, EventEmitter, FocusHandle,
    Focusable, KeyBinding, MouseButton, Pixels, Render, SharedString, UTF16Selection, Window,
    actions, canvas, div, px,
};

use crate::theme;

actions!(
    text_field,
    [
        Submit,
        Cancel,
        Backspace,
        DeleteForward,
        MoveLeft,
        MoveRight,
        MoveToStart,
        MoveToEnd,
        SelectAll,
    ]
);

pub const KEY_CONTEXT: &str = "TextField";

/// Registers the field's key bindings; call once at startup.
pub fn init(cx: &mut App) {
    let c = Some(KEY_CONTEXT);
    cx.bind_keys([
        KeyBinding::new("enter", Submit, c),
        KeyBinding::new("escape", Cancel, c),
        KeyBinding::new("backspace", Backspace, c),
        KeyBinding::new("delete", DeleteForward, c),
        KeyBinding::new("left", MoveLeft, c),
        KeyBinding::new("right", MoveRight, c),
        KeyBinding::new("cmd-left", MoveToStart, c),
        KeyBinding::new("cmd-right", MoveToEnd, c),
        KeyBinding::new("cmd-a", SelectAll, c),
    ]);
}

pub enum TextFieldEvent {
    /// Every edit: the text now.
    Changed(String),
    /// Enter: the text as typed.
    Submit(String),
    /// Esc.
    Cancel,
}

pub struct TextField {
    text: String,
    /// Byte offset of the caret.
    cursor: usize,
    /// Everything is selected (⌘A, or just opened): typing replaces it.
    all_selected: bool,
    /// IME composition range (bytes).
    marked: Option<Range<usize>>,
    focus_handle: FocusHandle,
}

impl EventEmitter<TextFieldEvent> for TextField {}

impl Focusable for TextField {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl TextField {
    /// A field holding `text`, all selected.
    pub fn new(text: &str, cx: &mut Context<Self>) -> Self {
        Self {
            text: text.to_owned(),
            cursor: text.len(),
            all_selected: !text.is_empty(),
            marked: None,
            focus_handle: cx.focus_handle().tab_stop(true),
        }
    }

    pub fn text(&self) -> &str {
        &self.text
    }

    /// Replaces the whole text (no [`TextFieldEvent::Changed`]): the value
    /// changed elsewhere.
    pub fn set_text(&mut self, text: &str, cx: &mut Context<Self>) {
        if self.text != text {
            self.text = text.to_owned();
            self.cursor = text.len();
            self.all_selected = false;
            self.marked = None;
            cx.notify();
        }
    }

    fn selection(&self) -> Range<usize> {
        if self.all_selected {
            0..self.text.len()
        } else {
            self.cursor..self.cursor
        }
    }

    fn replace(&mut self, range: Range<usize>, text: &str, cx: &mut Context<Self>) {
        let text = text.replace(['\n', '\r', '\t'], " ");
        self.text.replace_range(range.clone(), &text);
        self.cursor = range.start + text.len();
        self.all_selected = false;
        self.marked = None;
        cx.emit(TextFieldEvent::Changed(self.text.clone()));
        cx.notify();
    }

    fn previous_boundary(&self, offset: usize) -> usize {
        self.text[..offset]
            .char_indices()
            .next_back()
            .map_or(0, |(i, _)| i)
    }

    fn next_boundary(&self, offset: usize) -> usize {
        self.text[offset..]
            .chars()
            .next()
            .map_or(offset, |c| offset + c.len_utf8())
    }

    fn move_caret(&mut self, offset: usize, cx: &mut Context<Self>) {
        self.cursor = offset;
        self.all_selected = false;
        cx.notify();
    }

    fn submit(&mut self, _: &Submit, _: &mut Window, cx: &mut Context<Self>) {
        cx.emit(TextFieldEvent::Submit(self.text.clone()));
    }

    fn cancel(&mut self, _: &Cancel, window: &mut Window, cx: &mut Context<Self>) {
        if self.marked.is_some() {
            self.unmark_text(window, cx);
            return;
        }
        cx.emit(TextFieldEvent::Cancel);
    }

    fn backspace(&mut self, _: &Backspace, _: &mut Window, cx: &mut Context<Self>) {
        let range = if self.all_selected {
            self.selection()
        } else {
            self.previous_boundary(self.cursor)..self.cursor
        };
        self.replace(range, "", cx);
    }

    fn delete_forward(&mut self, _: &DeleteForward, _: &mut Window, cx: &mut Context<Self>) {
        let range = if self.all_selected {
            self.selection()
        } else {
            self.cursor..self.next_boundary(self.cursor)
        };
        self.replace(range, "", cx);
    }

    fn move_left(&mut self, _: &MoveLeft, _: &mut Window, cx: &mut Context<Self>) {
        let to = if self.all_selected {
            0
        } else {
            self.previous_boundary(self.cursor)
        };
        self.move_caret(to, cx);
    }

    fn move_right(&mut self, _: &MoveRight, _: &mut Window, cx: &mut Context<Self>) {
        let to = if self.all_selected {
            self.text.len()
        } else {
            self.next_boundary(self.cursor)
        };
        self.move_caret(to, cx);
    }

    fn move_to_start(&mut self, _: &MoveToStart, _: &mut Window, cx: &mut Context<Self>) {
        self.move_caret(0, cx);
    }

    fn move_to_end(&mut self, _: &MoveToEnd, _: &mut Window, cx: &mut Context<Self>) {
        self.move_caret(self.text.len(), cx);
    }

    fn select_all(&mut self, _: &SelectAll, _: &mut Window, cx: &mut Context<Self>) {
        self.all_selected = !self.text.is_empty();
        self.cursor = self.text.len();
        cx.notify();
    }

    fn offset_from_utf16(&self, offset: usize) -> usize {
        let mut utf16 = 0;
        for (ix, c) in self.text.char_indices() {
            if utf16 >= offset {
                return ix;
            }
            utf16 += c.len_utf16();
        }
        self.text.len()
    }

    fn offset_to_utf16(&self, offset: usize) -> usize {
        self.text[..offset].chars().map(char::len_utf16).sum()
    }

    fn range_from_utf16(&self, range: &Range<usize>) -> Range<usize> {
        self.offset_from_utf16(range.start)..self.offset_from_utf16(range.end)
    }

    fn range_to_utf16(&self, range: &Range<usize>) -> Range<usize> {
        self.offset_to_utf16(range.start)..self.offset_to_utf16(range.end)
    }
}

impl Render for TextField {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let focused = self.focus_handle.is_focused(window);
        let caret = div()
            .flex_none()
            .w(px(1.5))
            .h(px(15.))
            .when(focused, |caret| caret.bg(theme::accent()));
        let content = if self.all_selected {
            div().child(
                div()
                    .rounded(px(3.))
                    .bg(theme::selection())
                    .child(self.text.clone()),
            )
        } else {
            let (before, after) = self.text.split_at(self.cursor);
            div()
                .flex()
                .items_center()
                .child(SharedString::from(before.to_owned()))
                .child(caret)
                .child(SharedString::from(after.to_owned()))
        };
        let entity = cx.entity();
        let focus = self.focus_handle.clone();
        div()
            .id("text-field")
            .key_context(KEY_CONTEXT)
            .track_focus(&self.focus_handle)
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, window, cx| {
                    if !this.focus_handle.is_focused(window) {
                        window.focus(&this.focus_handle, cx);
                        this.all_selected = !this.text.is_empty();
                        this.cursor = this.text.len();
                        cx.notify();
                    }
                }),
            )
            .on_action(cx.listener(Self::submit))
            .on_action(cx.listener(Self::cancel))
            .on_action(cx.listener(Self::backspace))
            .on_action(cx.listener(Self::delete_forward))
            .on_action(cx.listener(Self::move_left))
            .on_action(cx.listener(Self::move_right))
            .on_action(cx.listener(Self::move_to_start))
            .on_action(cx.listener(Self::move_to_end))
            .on_action(cx.listener(Self::select_all))
            .relative()
            .h(px(26.))
            .min_w_0()
            .flex_1()
            .px(px(8.))
            .flex()
            .items_center()
            .overflow_hidden()
            .whitespace_nowrap()
            .rounded(px(6.))
            .bg(theme::hover())
            .border_1()
            .border_color(if focused {
                theme::accent()
            } else {
                theme::hairline()
            })
            .text_size(px(13.))
            .text_color(theme::text())
            .child(content)
            .child(
                canvas(
                    |_, _, _| (),
                    move |bounds, _, window, cx| {
                        window.handle_input(&focus, ElementInputHandler::new(bounds, entity), cx);
                    },
                )
                .absolute()
                .size_full(),
            )
    }
}

impl EntityInputHandler for TextField {
    fn text_for_range(
        &mut self,
        range_utf16: Range<usize>,
        adjusted_range: &mut Option<Range<usize>>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<String> {
        let range = self.range_from_utf16(&range_utf16);
        adjusted_range.replace(self.range_to_utf16(&range));
        Some(self.text[range].to_owned())
    }

    fn selected_text_range(
        &mut self,
        _ignore_disabled_input: bool,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<UTF16Selection> {
        Some(UTF16Selection {
            range: self.range_to_utf16(&self.selection()),
            reversed: false,
        })
    }

    fn marked_text_range(&self, _: &mut Window, _: &mut Context<Self>) -> Option<Range<usize>> {
        self.marked.as_ref().map(|r| self.range_to_utf16(r))
    }

    fn unmark_text(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        self.marked = None;
        cx.notify();
    }

    fn replace_text_in_range(
        &mut self,
        range_utf16: Option<Range<usize>>,
        text: &str,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let range = range_utf16
            .map(|r| self.range_from_utf16(&r))
            .or(self.marked.clone())
            .unwrap_or_else(|| self.selection());
        self.replace(range, text, cx);
    }

    fn replace_and_mark_text_in_range(
        &mut self,
        range_utf16: Option<Range<usize>>,
        new_text: &str,
        _new_selected_range_utf16: Option<Range<usize>>,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let range = range_utf16
            .map(|r| self.range_from_utf16(&r))
            .or(self.marked.clone())
            .unwrap_or_else(|| self.selection());
        self.text.replace_range(range.clone(), new_text);
        self.marked = (!new_text.is_empty()).then(|| range.start..range.start + new_text.len());
        self.cursor = range.start + new_text.len();
        self.all_selected = false;
        cx.notify();
    }

    fn bounds_for_range(
        &mut self,
        _range_utf16: Range<usize>,
        element_bounds: Bounds<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<Bounds<Pixels>> {
        Some(element_bounds)
    }

    fn character_index_for_point(
        &mut self,
        _point: gpui_kit::Point<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<usize> {
        None
    }
}
