//! A search field over a filtered list: the popup panel shared by the
//! action panel (⌘K) and the notes browser (⌘P). It fills its panel with
//! the theme's popover tint over the panel's blur.
//!
//! The [`Picker`] owns the query field (caret, ⌘A, IME), the selection and
//! the scrolling; a [`PickerDelegate`] owns the items, filtering and rows.

use std::ops::Range;

use gpui_kit::prelude::*;
use gpui_kit::{
    AnyElement, App, Bounds, Context, Div, ElementInputHandler, EntityInputHandler, EventEmitter,
    FocusHandle, Focusable, HighlightStyle, KeyBinding, KeyContext, Pixels, Render, ScrollHandle,
    SharedString, Stateful, StyledText, TestSupportExt as _, UTF16Selection, Window, actions,
    canvas, div, px,
};

use crate::icons::{Icon, icon};
use crate::theme;

actions!(
    picker,
    [
        SelectPrevious,
        SelectNext,
        Confirm,
        Dismiss,
        Backspace,
        DeleteForward,
        DeleteWordBackward,
        DeleteToStart,
        MoveLeft,
        MoveRight,
        MoveToStart,
        MoveToEnd,
        SelectAll,
    ]
);

pub const KEY_CONTEXT: &str = "Picker";

/// Registers the field and list key bindings; call once at startup.
pub fn init(cx: &mut App) {
    let c = Some(KEY_CONTEXT);
    cx.bind_keys([
        KeyBinding::new("up", SelectPrevious, c),
        KeyBinding::new("ctrl-p", SelectPrevious, c),
        KeyBinding::new("down", SelectNext, c),
        KeyBinding::new("ctrl-n", SelectNext, c),
        KeyBinding::new("enter", Confirm, c),
        KeyBinding::new("escape", Dismiss, c),
        KeyBinding::new("backspace", Backspace, c),
        KeyBinding::new("delete", DeleteForward, c),
        KeyBinding::new("alt-backspace", DeleteWordBackward, c),
        KeyBinding::new("ctrl-u", DeleteToStart, c),
        KeyBinding::new("left", MoveLeft, c),
        KeyBinding::new("right", MoveRight, c),
        KeyBinding::new("cmd-left", MoveToStart, c),
        KeyBinding::new("cmd-right", MoveToEnd, c),
        KeyBinding::new("cmd-a", SelectAll, c),
    ]);
}

/// One line of the list.
#[derive(Clone, Debug, PartialEq)]
pub enum Entry {
    /// A section title ("Pinned", "Notes"), drawn as small capitals.
    Header(SharedString),
    /// A hairline between groups.
    Separator,
    /// A selectable row; the delegate's own row index.
    Row(usize),
}

pub trait PickerDelegate: Sized + 'static {
    type Event: 'static;

    /// Extra key context for delegate-specific bindings.
    const KEY_CONTEXT: &'static str;
    const PLACEHOLDER: &'static str;
    const EMPTY_TEXT: &'static str;

    /// The field's placeholder (it may follow a nested list).
    fn placeholder(&self) -> &'static str {
        Self::PLACEHOLDER
    }
    /// Refilters for `query` and returns the entries to show.
    fn update_matches(&mut self, query: &str) -> Vec<Entry>;
    /// Disabled rows are dimmed, skipped by the arrow keys and not confirmable.
    fn is_enabled(&self, row: usize) -> bool;
    /// Row preselected when the picker opens (default: the first enabled one).
    fn initial_row(&self) -> Option<usize> {
        None
    }
    fn render_row(&self, row: usize, selected: bool, cx: &mut Context<Picker<Self>>) -> AnyElement;
    fn confirm(&self, row: usize) -> Option<Self::Event>;
    /// Enter (or a click) on `row` opens a nested list instead of
    /// confirming it; true when the delegate switched lists.
    fn open(&mut self, _row: usize) -> bool {
        false
    }
    /// ⌫ or ← in an empty field, or Esc, leaves a nested list; true when it
    /// did.
    fn back(&mut self) -> bool {
        false
    }
    fn dismissed(&self) -> Self::Event;
    /// Hook for delegate actions on the picker root.
    fn decorate(root: Stateful<Div>, _cx: &mut Context<Picker<Self>>) -> Stateful<Div> {
        root
    }
}

pub struct Picker<D: PickerDelegate> {
    pub delegate: D,
    focus_handle: FocusHandle,
    entries: Vec<Entry>,
    /// The selected entry (always an enabled `Entry::Row`) if any.
    selected: Option<usize>,
    query: String,
    /// Byte offset of the caret in `query`.
    cursor: usize,
    /// The whole query is selected (⌘A): the next edit replaces it.
    all_selected: bool,
    /// IME composition range (bytes) inside `query`.
    marked: Option<Range<usize>>,
    scroll: ScrollHandle,
}

impl<D: PickerDelegate> EventEmitter<D::Event> for Picker<D> {}

impl<D: PickerDelegate> Focusable for Picker<D> {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl<D: PickerDelegate> Picker<D> {
    pub fn new(mut delegate: D, cx: &mut Context<Self>) -> Self {
        let entries = delegate.update_matches("");
        let mut this = Self {
            delegate,
            focus_handle: cx.focus_handle(),
            entries,
            selected: None,
            query: String::new(),
            cursor: 0,
            all_selected: false,
            marked: None,
            scroll: ScrollHandle::new(),
        };
        let initial = this
            .delegate
            .initial_row()
            .and_then(|row| this.entry_of(row))
            .filter(|&ix| this.selectable(ix));
        this.selected = initial.or_else(|| this.step_from(None, 1));
        this
    }

    pub fn query(&self) -> &str {
        &self.query
    }

    pub fn set_query(&mut self, query: &str, cx: &mut Context<Self>) {
        self.query = query.to_owned();
        self.cursor = self.query.len();
        self.all_selected = false;
        self.marked = None;
        self.query_changed(cx);
    }

    pub fn entries(&self) -> &[Entry] {
        &self.entries
    }

    /// The delegate row under the selection.
    pub fn selected_row(&self) -> Option<usize> {
        match self.entries.get(self.selected?) {
            Some(Entry::Row(row)) => Some(*row),
            _ => None,
        }
    }

    /// Re-runs the filter (the delegate's items changed), keeping the query
    /// and, when it is still listed, the selected row.
    pub fn refresh(&mut self, cx: &mut Context<Self>) {
        let row = self.selected_row();
        let at = self.selected;
        self.entries = self.delegate.update_matches(&self.query);
        self.selected = row
            .and_then(|row| self.entry_of(row))
            .filter(|&ix| self.selectable(ix))
            .or_else(|| {
                // The row is gone: the one now at its place, else the last.
                let from = at.unwrap_or(0).min(self.entries.len());
                self.step_from(from.checked_sub(1), 1)
                    .or_else(|| self.step_from(None, -1))
            });
        cx.notify();
    }

    fn entry_of(&self, row: usize) -> Option<usize> {
        self.entries.iter().position(|e| *e == Entry::Row(row))
    }

    fn selectable(&self, ix: usize) -> bool {
        matches!(self.entries.get(ix), Some(Entry::Row(row)) if self.delegate.is_enabled(*row))
    }

    /// The next selectable entry after `from` (before, for `dir < 0`); `None`
    /// starts from the respective end.
    fn step_from(&self, from: Option<usize>, dir: isize) -> Option<usize> {
        let len = self.entries.len() as isize;
        let mut ix = match from {
            Some(ix) => ix as isize + dir,
            None if dir > 0 => 0,
            None => len - 1,
        };
        while (0..len).contains(&ix) {
            if self.selectable(ix as usize) {
                return Some(ix as usize);
            }
            ix += dir;
        }
        None
    }

    fn select_entry(&mut self, ix: usize, cx: &mut Context<Self>) {
        if self.selected != Some(ix) && self.selectable(ix) {
            self.selected = Some(ix);
            self.scroll.scroll_to_item(ix);
            cx.notify();
        }
    }

    /// Selects `row` (e.g. the row under the mouse).
    pub fn select_row(&mut self, row: usize, cx: &mut Context<Self>) {
        if let Some(ix) = self.entry_of(row) {
            self.select_entry(ix, cx);
        }
    }

    fn query_changed(&mut self, cx: &mut Context<Self>) {
        self.entries = self.delegate.update_matches(self.query.trim());
        self.selected = self.step_from(None, 1);
        self.scroll.scroll_to_item(0);
        cx.notify();
    }

    fn select_previous(&mut self, _: &SelectPrevious, _: &mut Window, cx: &mut Context<Self>) {
        if let Some(ix) = self.step_from(self.selected, -1) {
            self.select_entry(ix, cx);
        }
    }

    fn select_next(&mut self, _: &SelectNext, _: &mut Window, cx: &mut Context<Self>) {
        if let Some(ix) = self.step_from(self.selected, 1) {
            self.select_entry(ix, cx);
        }
    }

    fn confirm(&mut self, _: &Confirm, _: &mut Window, cx: &mut Context<Self>) {
        if let Some(row) = self.selected_row() {
            self.confirm_row(row, cx);
        }
    }

    /// Runs `row` (Enter or a click) if it is enabled, or opens its list.
    pub fn confirm_row(&mut self, row: usize, cx: &mut Context<Self>) {
        if !self.delegate.is_enabled(row) {
            return;
        }
        if self.delegate.open(row) {
            self.clear_query(cx);
        } else if let Some(event) = self.delegate.confirm(row) {
            cx.emit(event);
        }
    }

    /// Leaves a nested list (⌫ or ← in an empty field); true when it did.
    pub fn back(&mut self, cx: &mut Context<Self>) -> bool {
        if !self.query.is_empty() || !self.delegate.back() {
            return false;
        }
        self.clear_query(cx);
        true
    }

    fn clear_query(&mut self, cx: &mut Context<Self>) {
        self.query.clear();
        self.cursor = 0;
        self.all_selected = false;
        self.marked = None;
        self.query_changed(cx);
    }

    fn dismiss(&mut self, _: &Dismiss, window: &mut Window, cx: &mut Context<Self>) {
        if self.marked.is_some() {
            // Escape first cancels an IME composition.
            self.unmark_text(window, cx);
            return;
        }
        // In a nested list it goes back up, whatever the query; only the
        // top level dismisses.
        if self.delegate.back() {
            self.clear_query(cx);
            return;
        }
        cx.emit(self.delegate.dismissed());
    }

    // ---- Query editing ----------------------------------------------------

    /// Deletes `range` of the query (or the whole query when it is selected).
    fn delete_range(&mut self, range: Range<usize>, cx: &mut Context<Self>) {
        let range = if self.all_selected {
            0..self.query.len()
        } else {
            range
        };
        self.all_selected = false;
        if range.is_empty() {
            return;
        }
        self.query.replace_range(range.clone(), "");
        self.cursor = range.start;
        self.query_changed(cx);
    }

    fn backspace(&mut self, _: &Backspace, _: &mut Window, cx: &mut Context<Self>) {
        if self.back(cx) {
            return;
        }
        self.delete_range(self.previous_boundary(self.cursor)..self.cursor, cx);
    }

    fn delete_forward(&mut self, _: &DeleteForward, _: &mut Window, cx: &mut Context<Self>) {
        self.delete_range(self.cursor..self.next_boundary(self.cursor), cx);
    }

    fn delete_word_backward(
        &mut self,
        _: &DeleteWordBackward,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let head = &self.query[..self.cursor];
        let trimmed = head.trim_end();
        let start = trimmed
            .char_indices()
            .rev()
            .find(|(_, c)| c.is_whitespace())
            .map_or(0, |(i, c)| i + c.len_utf8());
        self.delete_range(start..self.cursor, cx);
    }

    fn delete_to_start(&mut self, _: &DeleteToStart, _: &mut Window, cx: &mut Context<Self>) {
        self.delete_range(0..self.cursor, cx);
    }

    fn move_caret(&mut self, offset: usize, cx: &mut Context<Self>) {
        self.cursor = offset;
        self.all_selected = false;
        cx.notify();
    }

    fn move_left(&mut self, _: &MoveLeft, _: &mut Window, cx: &mut Context<Self>) {
        if self.back(cx) {
            return;
        }
        let to = if self.all_selected {
            0
        } else {
            self.previous_boundary(self.cursor)
        };
        self.move_caret(to, cx);
    }

    fn move_right(&mut self, _: &MoveRight, _: &mut Window, cx: &mut Context<Self>) {
        let to = if self.all_selected {
            self.query.len()
        } else {
            self.next_boundary(self.cursor)
        };
        self.move_caret(to, cx);
    }

    fn move_to_start(&mut self, _: &MoveToStart, _: &mut Window, cx: &mut Context<Self>) {
        self.move_caret(0, cx);
    }

    fn move_to_end(&mut self, _: &MoveToEnd, _: &mut Window, cx: &mut Context<Self>) {
        self.move_caret(self.query.len(), cx);
    }

    fn select_all(&mut self, _: &SelectAll, _: &mut Window, cx: &mut Context<Self>) {
        self.all_selected = !self.query.is_empty();
        self.cursor = self.query.len();
        cx.notify();
    }

    fn previous_boundary(&self, offset: usize) -> usize {
        self.query[..offset]
            .char_indices()
            .next_back()
            .map_or(0, |(i, _)| i)
    }

    fn next_boundary(&self, offset: usize) -> usize {
        self.query[offset..]
            .chars()
            .next()
            .map_or(offset, |c| offset + c.len_utf8())
    }

    fn selection_bytes(&self) -> Range<usize> {
        if self.all_selected {
            0..self.query.len()
        } else {
            self.cursor..self.cursor
        }
    }

    fn offset_from_utf16(&self, offset: usize) -> usize {
        let mut utf16 = 0;
        for (ix, c) in self.query.char_indices() {
            if utf16 >= offset {
                return ix;
            }
            utf16 += c.len_utf16();
        }
        self.query.len()
    }

    fn offset_to_utf16(&self, offset: usize) -> usize {
        self.query[..offset].chars().map(char::len_utf16).sum()
    }

    fn range_from_utf16(&self, range: &Range<usize>) -> Range<usize> {
        self.offset_from_utf16(range.start)..self.offset_from_utf16(range.end)
    }

    fn range_to_utf16(&self, range: &Range<usize>) -> Range<usize> {
        self.offset_to_utf16(range.start)..self.offset_to_utf16(range.end)
    }

    // ---- Rendering --------------------------------------------------------

    fn render_field(&self, window: &Window, cx: &mut Context<Self>) -> impl IntoElement {
        let focused = self.focus_handle.is_focused(window);
        let caret = div()
            .flex_none()
            .w(px(2.))
            .h(px(17.))
            .rounded(px(1.))
            .when(focused, |caret| caret.bg(theme::accent()));
        let text = if self.query.is_empty() {
            div().flex().items_center().child(caret).child(
                div()
                    .ml(px(1.))
                    .text_color(theme::popover_placeholder())
                    .child(self.delegate.placeholder()),
            )
        } else {
            let (before, after) = self.query.split_at(self.cursor);
            let mut highlights = Vec::new();
            if let Some(marked) = &self.marked {
                highlights.push((
                    marked.clone(),
                    HighlightStyle {
                        underline: Some(gpui_kit::UnderlineStyle {
                            thickness: px(1.),
                            color: Some(theme::text_dim().into()),
                            wavy: false,
                        }),
                        ..Default::default()
                    },
                ));
            }
            let field = div().flex().items_center().whitespace_nowrap();
            if self.all_selected {
                field.child(
                    div()
                        .rounded(px(3.))
                        .bg(theme::selection())
                        .child(self.query.clone()),
                )
            } else {
                // Split the styled query around the caret; highlight ranges are
                // re-based onto each half.
                let half = |text: &str, base: usize| {
                    let len = text.len();
                    StyledText::new(SharedString::from(text.to_owned())).with_highlights(
                        highlights.iter().filter_map(move |(range, style)| {
                            let start = range.start.max(base);
                            let end = range.end.min(base + len);
                            (start < end).then(|| (start - base..end - base, *style))
                        }),
                    )
                };
                field
                    .child(half(before, 0))
                    .child(caret)
                    .child(half(after, self.cursor))
            }
        };
        let entity = cx.entity();
        let focus = self.focus_handle.clone();
        div()
            .id("picker-field")
            .relative()
            .flex_none()
            .h(px(theme::POPOVER_FIELD_HEIGHT))
            .px(px(theme::POPOVER_ROW_INSET + theme::POPOVER_ROW_PADDING))
            .flex()
            .items_center()
            .gap(px(10.))
            .border_b_1()
            .border_color(theme::hairline())
            .text_size(px(theme::POPOVER_FIELD_TEXT))
            .text_color(theme::text())
            .child(
                icon(Icon::Search)
                    .flex_none()
                    .size(px(theme::POPOVER_FIELD_ICON))
                    .text_color(if focused {
                        theme::accent()
                    } else {
                        theme::popover_placeholder()
                    }),
            )
            .child(text)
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

    fn render_entries(&self, cx: &mut Context<Self>) -> AnyElement {
        if self.entries.is_empty() {
            return div()
                .flex_none()
                .h(px(EMPTY_HEIGHT))
                .flex()
                .items_center()
                .justify_center()
                .text_size(px(13.))
                .text_color(theme::text_dim())
                .child(D::EMPTY_TEXT)
                .into_any_element();
        }
        let mut list = div()
            .id("picker-list")
            .flex()
            .flex_col()
            .min_h_0()
            .flex_shrink(1.)
            .overflow_y_scroll()
            .track_scroll(&self.scroll)
            .py(px(theme::POPOVER_ROW_INSET));
        for (ix, entry) in self.entries.iter().enumerate() {
            let child = match entry {
                Entry::Header(title) => div()
                    .flex_none()
                    .h(px(theme::POPOVER_HEADER_HEIGHT))
                    .px(px(theme::POPOVER_ROW_INSET + theme::POPOVER_ROW_PADDING))
                    .flex()
                    .items_end()
                    .pb(px(6.))
                    .text_size(px(theme::POPOVER_HEADER_TEXT))
                    .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                    .text_color(theme::text_dim())
                    .child(title.to_uppercase())
                    .into_any_element(),
                Entry::Separator => div()
                    .flex_none()
                    .mx(px(theme::POPOVER_ROW_INSET + theme::POPOVER_ROW_PADDING))
                    .my(px((SEPARATOR_HEIGHT - 1.) / 2.))
                    .h(px(1.))
                    .bg(theme::hairline())
                    .into_any_element(),
                Entry::Row(row) => {
                    let row = *row;
                    let selected = self.selected == Some(ix);
                    div()
                        .id(("picker-row", ix))
                        .flex_none()
                        .px(px(theme::POPOVER_ROW_INSET))
                        .child(self.delegate.render_row(row, selected, cx))
                        .on_mouse_move(cx.listener(move |this, _, _, cx| this.select_row(row, cx)))
                        .on_click(cx.listener(move |this, _, _, cx| this.confirm_row(row, cx)))
                        .test_support()
                        .into_any_element()
                }
            };
            list = list.child(child);
        }
        list.test_support().into_any_element()
    }
}

impl<D: PickerDelegate> Render for Picker<D> {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let mut context = KeyContext::new_with_defaults();
        context.add(KEY_CONTEXT);
        context.add(D::KEY_CONTEXT);
        let root = div()
            .id("picker")
            .key_context(context)
            .track_focus(&self.focus_handle)
            .on_action(cx.listener(Self::select_previous))
            .on_action(cx.listener(Self::select_next))
            .on_action(cx.listener(Self::confirm))
            .on_action(cx.listener(Self::dismiss))
            .on_action(cx.listener(Self::backspace))
            .on_action(cx.listener(Self::delete_forward))
            .on_action(cx.listener(Self::delete_word_backward))
            .on_action(cx.listener(Self::delete_to_start))
            .on_action(cx.listener(Self::move_left))
            .on_action(cx.listener(Self::move_right))
            .on_action(cx.listener(Self::move_to_start))
            .on_action(cx.listener(Self::move_to_end))
            .on_action(cx.listener(Self::select_all));
        D::decorate(root, cx)
            .size_full()
            .bg(theme::popover_bg())
            .flex()
            .flex_col()
            .child(self.render_field(window, cx))
            .child(self.render_entries(cx))
    }
}

impl<D: PickerDelegate> EntityInputHandler for Picker<D> {
    fn text_for_range(
        &mut self,
        range_utf16: Range<usize>,
        adjusted_range: &mut Option<Range<usize>>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<String> {
        let range = self.range_from_utf16(&range_utf16);
        adjusted_range.replace(self.range_to_utf16(&range));
        Some(self.query[range].to_owned())
    }

    fn selected_text_range(
        &mut self,
        _ignore_disabled_input: bool,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<UTF16Selection> {
        Some(UTF16Selection {
            range: self.range_to_utf16(&self.selection_bytes()),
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
            .unwrap_or_else(|| self.selection_bytes());
        // A single-line field: newlines and tabs never enter the query.
        let text = text.replace(['\n', '\r', '\t'], " ");
        self.query.replace_range(range.clone(), &text);
        self.cursor = range.start + text.len();
        self.marked = None;
        self.all_selected = false;
        self.query_changed(cx);
    }

    fn replace_and_mark_text_in_range(
        &mut self,
        range_utf16: Option<Range<usize>>,
        new_text: &str,
        new_selected_range_utf16: Option<Range<usize>>,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let range = range_utf16
            .map(|r| self.range_from_utf16(&r))
            .or(self.marked.clone())
            .unwrap_or_else(|| self.selection_bytes());
        self.query.replace_range(range.clone(), new_text);
        self.marked = (!new_text.is_empty()).then(|| range.start..range.start + new_text.len());
        self.cursor = match new_selected_range_utf16 {
            Some(selected) => {
                // The selection is relative to the marked text.
                let marked = &self.query[range.start..range.start + new_text.len()];
                let mut utf16 = 0;
                let mut at = marked.len();
                for (ix, c) in marked.char_indices() {
                    if utf16 >= selected.end {
                        at = ix;
                        break;
                    }
                    utf16 += c.len_utf16();
                }
                range.start + at
            }
            None => range.start + new_text.len(),
        };
        self.all_selected = false;
        self.query_changed(cx);
    }

    fn bounds_for_range(
        &mut self,
        _range_utf16: Range<usize>,
        element_bounds: Bounds<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<Bounds<Pixels>> {
        // The IME candidate window anchors below the field.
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

/// The height a picker's content takes: the field, then the list's
/// `entries` (rows `row_height` tall) with its padding, or the
/// "no matches" line when there are none. The popup sized to it shows
/// everything with no blank space and no scrolling.
pub fn content_height(entries: &[Entry], row_height: f32) -> f32 {
    if entries.is_empty() {
        return theme::POPOVER_FIELD_HEIGHT + EMPTY_HEIGHT;
    }
    let list: f32 = entries
        .iter()
        .map(|entry| match entry {
            Entry::Header(_) => theme::POPOVER_HEADER_HEIGHT,
            Entry::Separator => SEPARATOR_HEIGHT,
            Entry::Row(_) => row_height,
        })
        .sum();
    theme::POPOVER_FIELD_HEIGHT + 2. * theme::POPOVER_ROW_INSET + list
}

/// The "no matches" line under the field.
const EMPTY_HEIGHT: f32 = theme::POPOVER_ROW_HEIGHT * 2.;
/// A separator's hairline with its margins.
const SEPARATOR_HEIGHT: f32 = 1. + theme::POPOVER_ROW_INSET;

/// A row's frame: `height` tall, content inset past the selection
/// indicator. Selected: a faint accent wash and an accent bar at the left.
pub fn row_frame(selected: bool, height: f32) -> Div {
    div()
        .relative()
        .h(px(height))
        .pl(px(theme::POPOVER_ROW_PADDING))
        .pr(px(theme::POPOVER_ROW_PADDING - 2.))
        .flex()
        .items_center()
        .rounded(px(theme::POPOVER_ROW_RADIUS))
        .when(selected, |row| {
            row.bg(theme::accent_wash()).child(
                div()
                    .absolute()
                    .left_0()
                    .top(px((height - theme::POPOVER_INDICATOR_HEIGHT) / 2.))
                    .w(px(theme::POPOVER_INDICATOR_WIDTH))
                    .h(px(theme::POPOVER_INDICATOR_HEIGHT))
                    .rounded_r(px(theme::POPOVER_INDICATOR_WIDTH))
                    .bg(theme::accent()),
            )
        })
}

/// A row's shortcut as plain dim text, e.g. `⇧⌘P`.
pub fn shortcut(label: String, enabled: bool) -> impl IntoElement {
    div()
        .flex_none()
        .text_size(px(theme::POPOVER_SHORTCUT_TEXT))
        .text_color(if enabled {
            theme::text_dim()
        } else {
            theme::text_disabled()
        })
        .child(label)
}
