//! The ⌘P notes browser: a popover over the current note listing every note
//! (pinned first) with fuzzy search over titles and content.

use std::ops::Range;
use std::time::{Duration, SystemTime};

use gpui_kit::prelude::*;
use gpui_kit::{
    AnyElement, App, Context, Div, FontWeight, HighlightStyle, KeyBinding, MouseButton,
    SharedString, Stateful, StyledText, actions, div, px,
};
use margin_notes::{NoteId, SearchHit, SearchItem, search};

use crate::icons::{Icon, icon};
use crate::picker::{Entry, Picker, PickerDelegate, content_height, row_frame};
use crate::theme;

actions!(notes_browser, [DeleteSelected, TogglePinSelected]);

pub const KEY_CONTEXT: &str = "NotesBrowser";

/// Registers the browser's key bindings; call once at startup.
pub fn init(cx: &mut App) {
    let c = Some(KEY_CONTEXT);
    cx.bind_keys([
        KeyBinding::new("cmd-backspace", DeleteSelected, c),
        // The editor's delete-note chord deletes the selected row here too.
        KeyBinding::new("cmd-shift-backspace", DeleteSelected, c),
        KeyBinding::new("cmd-shift-p", TogglePinSelected, c),
    ]);
}

pub enum SwitcherEvent {
    Open(NoteId),
    Dismiss,
    /// ⌘⌫ (or the trash button) on a row: move that note to the trash.
    Delete(NoteId),
    /// ⇧⌘P (or the pin button) on a row.
    TogglePin(NoteId),
}

/// One note as the browser lists it.
#[derive(Clone, Debug)]
pub struct SwitcherItem {
    pub id: NoteId,
    pub title: String,
    pub body: String,
    pub modified: SystemTime,
    pub current: bool,
    pub pinned: bool,
}

/// The browser's [`PickerDelegate`]; rows are indices into its items.
pub struct NotesBrowser {
    items: Vec<SwitcherItem>,
    /// Character count per item.
    chars: Vec<usize>,
    /// The search hit per item, for title highlights (none for an empty query).
    hits: Vec<Option<SearchHit>>,
    /// Listed rows in order.
    order: Vec<usize>,
    now: SystemTime,
}

impl NotesBrowser {
    /// `items` in store order (pinned first).
    pub fn new(items: Vec<SwitcherItem>) -> Self {
        let mut this = Self {
            items: Vec::new(),
            chars: Vec::new(),
            hits: Vec::new(),
            order: Vec::new(),
            now: SystemTime::now(),
        };
        this.set_items(items);
        this
    }

    /// Replaces the listed notes; follow with [`Picker::refresh`].
    pub fn set_items(&mut self, items: Vec<SwitcherItem>) {
        self.chars = items.iter().map(|item| item.body.chars().count()).collect();
        self.items = items;
        self.now = SystemTime::now();
    }

    /// Ids of the listed notes, in order (best first while searching).
    pub fn matches(&self) -> Vec<NoteId> {
        self.order
            .iter()
            .map(|&ix| self.items[ix].id.clone())
            .collect()
    }

    pub fn item(&self, row: usize) -> &SwitcherItem {
        &self.items[row]
    }

    pub fn row_of(&self, id: &NoteId) -> Option<usize> {
        self.items.iter().position(|item| item.id == *id)
    }
}

/// Entries for the browser: "Pinned" and "Notes" sections for an empty
/// query, the hits (best first) otherwise. `pinned[i]` flags item `i`.
pub fn browser_entries(pinned: &[bool], hits: Option<&[SearchHit]>) -> Vec<Entry> {
    match hits {
        Some(hits) => hits.iter().map(|hit| Entry::Row(hit.index)).collect(),
        None => {
            let mut entries = Vec::with_capacity(pinned.len() + 2);
            let pins = pinned.iter().filter(|p| **p).count();
            if pins > 0 {
                entries.push(Entry::Header("Pinned".into()));
                entries.extend((0..pinned.len()).filter(|&i| pinned[i]).map(Entry::Row));
            }
            if pins < pinned.len() {
                entries.push(Entry::Header("Notes".into()));
                entries.extend((0..pinned.len()).filter(|&i| !pinned[i]).map(Entry::Row));
            }
            entries
        }
    }
}

/// The browser's height for `entries`: what they take, up to
/// [`theme::BROWSER_SIZE`]'s height, past which the list scrolls.
pub fn browser_height(entries: &[Entry]) -> f32 {
    content_height(entries, theme::NOTE_ROW_HEIGHT).min(theme::BROWSER_SIZE.1)
}

impl PickerDelegate for NotesBrowser {
    type Event = SwitcherEvent;
    const KEY_CONTEXT: &'static str = KEY_CONTEXT;
    const PLACEHOLDER: &'static str = "Search for notes…";
    const EMPTY_TEXT: &'static str = "No matching notes";

    fn update_matches(&mut self, query: &str) -> Vec<Entry> {
        self.hits = vec![None; self.items.len()];
        let pinned: Vec<bool> = self.items.iter().map(|item| item.pinned).collect();
        let entries = if query.is_empty() {
            browser_entries(&pinned, None)
        } else {
            let search_items: Vec<SearchItem<'_>> = self
                .items
                .iter()
                .map(|item| SearchItem {
                    title: &item.title,
                    body: &item.body,
                })
                .collect();
            let hits = search(query, &search_items);
            let entries = browser_entries(&pinned, Some(&hits));
            for hit in hits {
                let ix = hit.index;
                self.hits[ix] = Some(hit);
            }
            entries
        };
        self.order = entries
            .iter()
            .filter_map(|entry| match entry {
                Entry::Row(ix) => Some(*ix),
                _ => None,
            })
            .collect();
        entries
    }

    fn is_enabled(&self, _: usize) -> bool {
        true
    }

    fn initial_row(&self) -> Option<usize> {
        self.items.iter().position(|item| item.current)
    }

    fn render_row(&self, row: usize, selected: bool, cx: &mut Context<Picker<Self>>) -> AnyElement {
        let item = &self.items[row];
        let title: SharedString = if item.title.trim().is_empty() {
            "Untitled".into()
        } else {
            item.title.clone().into()
        };
        let matched = self
            .hits
            .get(row)
            .and_then(Option::as_ref)
            .map(|hit| char_ranges(&title, &hit.title_matches))
            .unwrap_or_default();
        let title = StyledText::new(title.clone()).with_highlights(matched.into_iter().map(|r| {
            (
                r,
                HighlightStyle {
                    color: Some(theme::accent().into()),
                    font_weight: Some(FontWeight::MEDIUM),
                    ..Default::default()
                },
            )
        }));
        let chars = characters_label(self.chars[row]);
        let meta = if item.current {
            div()
                .flex()
                .items_center()
                .gap(px(5.))
                .child(div().size(px(5.)).rounded_full().bg(theme::accent()))
                .child(format!("Current • {chars}"))
        } else {
            div().child(format!(
                "{} • {chars}",
                edited_label(item.modified, self.now)
            ))
        };

        let pin_id = item.id.clone();
        let delete_id = item.id.clone();
        let (pin_icon, pin_label) = if item.pinned {
            (Icon::PinOff, "Unpin Note")
        } else {
            (Icon::Pin, "Pin Note")
        };
        row_frame(selected, theme::NOTE_ROW_HEIGHT)
            .gap(px(8.))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .child(
                        div()
                            .h(px(19.))
                            .flex()
                            .items_center()
                            .gap(px(5.))
                            .text_size(px(theme::POPOVER_TEXT))
                            .text_color(theme::text())
                            .when(item.pinned, |line| {
                                line.child(
                                    icon(Icon::Pin)
                                        .flex_none()
                                        .size(px(12.))
                                        .text_color(theme::text_dim()),
                                )
                            })
                            .child(div().min_w_0().truncate().child(title)),
                    )
                    .child(
                        div()
                            .h(px(17.))
                            .flex()
                            .items_center()
                            .truncate()
                            .text_size(px(theme::POPOVER_SHORTCUT_TEXT))
                            .text_color(theme::text_dim())
                            .child(meta),
                    ),
            )
            .when(selected, |row| {
                row.child(
                    row_button("browser-pin", pin_icon, pin_label).on_click(cx.listener(
                        move |_, _, _, cx| {
                            cx.stop_propagation();
                            cx.emit(SwitcherEvent::TogglePin(pin_id.clone()));
                        },
                    )),
                )
                .child(
                    row_button("browser-delete", Icon::Trash, "Delete Note").on_click(cx.listener(
                        move |_, _, _, cx| {
                            cx.stop_propagation();
                            cx.emit(SwitcherEvent::Delete(delete_id.clone()));
                        },
                    )),
                )
            })
            .into_any_element()
    }

    fn confirm(&self, row: usize) -> Option<SwitcherEvent> {
        Some(SwitcherEvent::Open(self.items[row].id.clone()))
    }

    fn dismissed(&self) -> SwitcherEvent {
        SwitcherEvent::Dismiss
    }

    fn decorate(root: Stateful<Div>, cx: &mut Context<Picker<Self>>) -> Stateful<Div> {
        root.on_action(cx.listener(|picker, _: &DeleteSelected, _, cx| {
            if let Some(row) = picker.selected_row() {
                let id = picker.delegate.items[row].id.clone();
                cx.emit(SwitcherEvent::Delete(id));
            }
        }))
        .on_action(cx.listener(|picker, _: &TogglePinSelected, _, cx| {
            if let Some(row) = picker.selected_row() {
                let id = picker.delegate.items[row].id.clone();
                cx.emit(SwitcherEvent::TogglePin(id));
            }
        }))
    }
}

/// A small icon button on the selected row.
fn row_button(id: &'static str, glyph: Icon, label: &'static str) -> Stateful<Div> {
    crate::workspace::icon_button(id, glyph, label, None)
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
}

/// Byte ranges for the given char indices, merged when adjacent.
fn char_ranges(text: &str, chars: &[usize]) -> Vec<Range<usize>> {
    let mut ranges: Vec<Range<usize>> = Vec::new();
    for (char_ix, (byte_ix, c)) in text.char_indices().enumerate() {
        if !chars.contains(&char_ix) {
            continue;
        }
        let end = byte_ix + c.len_utf8();
        match ranges.last_mut() {
            Some(last) if last.end == byte_ix => last.end = end,
            _ => ranges.push(byte_ix..end),
        }
    }
    ranges
}

/// "1 character", "226 characters".
pub fn characters_label(count: usize) -> String {
    match count {
        1 => "1 character".into(),
        n => format!("{n} characters"),
    }
}

/// "Edited 2 hours ago" style label.
pub fn edited_label(modified: SystemTime, now: SystemTime) -> String {
    let secs = now
        .duration_since(modified)
        .unwrap_or(Duration::ZERO)
        .as_secs();
    const MIN: u64 = 60;
    const HOUR: u64 = 60 * MIN;
    const DAY: u64 = 24 * HOUR;
    const WEEK: u64 = 7 * DAY;
    const MONTH: u64 = 30 * DAY;
    const YEAR: u64 = 365 * DAY;
    let (n, unit) = match secs {
        s if s < MIN => return "Edited just now".into(),
        s if s < HOUR => (s / MIN, "minute"),
        s if s < DAY => (s / HOUR, "hour"),
        s if s < 2 * DAY => return "Edited yesterday".into(),
        s if s < WEEK => (s / DAY, "day"),
        s if s < MONTH => (s / WEEK, "week"),
        s if s < YEAR => (s / MONTH, "month"),
        s => (s / YEAR, "year"),
    };
    let plural = if n == 1 { "" } else { "s" };
    format!("Edited {n} {unit}{plural} ago")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn char_ranges_merge_adjacent_and_respect_utf8() {
        assert_eq!(char_ranges("hello", &[0, 1, 3]), vec![0..2, 3..4]);
        // 'é' is two bytes: char 1 spans bytes 1..3.
        assert_eq!(char_ranges("café x", &[3, 5]), vec![3..5, 6..7]);
        assert!(char_ranges("abc", &[7]).is_empty());
    }

    #[test]
    fn edited_label_buckets() {
        let now = SystemTime::UNIX_EPOCH + Duration::from_secs(400 * 86_400);
        let ago = |secs| edited_label(now - Duration::from_secs(secs), now);
        assert_eq!(ago(5), "Edited just now");
        assert_eq!(ago(60), "Edited 1 minute ago");
        assert_eq!(ago(3 * 60), "Edited 3 minutes ago");
        assert_eq!(ago(2 * 3600), "Edited 2 hours ago");
        assert_eq!(ago(30 * 3600), "Edited yesterday");
        assert_eq!(ago(3 * 86_400), "Edited 3 days ago");
        assert_eq!(ago(21 * 86_400), "Edited 3 weeks ago");
        assert_eq!(ago(90 * 86_400), "Edited 3 months ago");
        assert_eq!(ago(370 * 86_400), "Edited 1 year ago");
        // A clock skew (modified in the future) is not "-1 minutes ago".
        assert_eq!(
            edited_label(now + Duration::from_secs(60), now),
            "Edited just now"
        );
    }

    #[test]
    fn characters_label_pluralizes() {
        assert_eq!(characters_label(0), "0 characters");
        assert_eq!(characters_label(1), "1 character");
        assert_eq!(characters_label(226), "226 characters");
    }

    #[test]
    fn sections_split_pinned_from_the_rest() {
        let h = |s: &str| Entry::Header(s.to_owned().into());
        assert_eq!(
            browser_entries(&[true, false, false], None),
            [
                h("Pinned"),
                Entry::Row(0),
                h("Notes"),
                Entry::Row(1),
                Entry::Row(2)
            ]
        );
        assert_eq!(
            browser_entries(&[false, false], None),
            [h("Notes"), Entry::Row(0), Entry::Row(1)]
        );
        assert_eq!(browser_entries(&[true], None), [h("Pinned"), Entry::Row(0)]);
    }

    #[test]
    fn the_browser_is_as_tall_as_its_content_up_to_the_cap() {
        use theme::{
            BROWSER_SIZE, NOTE_ROW_HEIGHT, POPOVER_FIELD_HEIGHT, POPOVER_HEADER_HEIGHT,
            POPOVER_ROW_HEIGHT, POPOVER_ROW_INSET,
        };
        let pad = 2. * POPOVER_ROW_INSET;
        // No results: the field and the compact "no matching notes" line.
        assert_eq!(
            browser_height(&[]),
            POPOVER_FIELD_HEIGHT + 2. * POPOVER_ROW_HEIGHT
        );
        // One note, one section.
        assert_eq!(
            browser_height(&browser_entries(&[false], None)),
            POPOVER_FIELD_HEIGHT + pad + POPOVER_HEADER_HEIGHT + NOTE_ROW_HEIGHT
        );
        // One pinned note and two others: two headers, 254 pt, not 440.
        let three = browser_height(&browser_entries(&[true, false, false], None));
        assert_eq!(
            three,
            POPOVER_FIELD_HEIGHT + pad + 2. * POPOVER_HEADER_HEIGHT + 3. * NOTE_ROW_HEIGHT
        );
        assert_eq!(three, 254.);
        // Search hits have no headers.
        let hits = [Entry::Row(2), Entry::Row(0)];
        assert_eq!(
            browser_height(&hits),
            POPOVER_FIELD_HEIGHT + pad + 2. * NOTE_ROW_HEIGHT
        );
        // Many notes: capped at today's height.
        assert_eq!(
            browser_height(&browser_entries(&[false; 40], None)),
            BROWSER_SIZE.1
        );
        // A separator counts its hairline and margins.
        let separated = [Entry::Row(0), Entry::Separator, Entry::Row(1)];
        assert_eq!(
            content_height(&separated, POPOVER_ROW_HEIGHT),
            POPOVER_FIELD_HEIGHT + pad + 2. * POPOVER_ROW_HEIGHT + 1. + POPOVER_ROW_INSET
        );
    }

    #[test]
    fn search_hits_are_listed_flat_best_first() {
        let hit = |index| SearchHit {
            index,
            score: 0,
            title_matches: Vec::new(),
            snippet: None,
        };
        assert_eq!(
            browser_entries(&[true, false], Some(&[hit(1), hit(0)])),
            [Entry::Row(1), Entry::Row(0)]
        );
    }
}
