//! The ⌘K action panel: every command with its shortcut, fuzzy-filtered.
//!
//! [`ACTIONS`] is the single table the panel lists; a new command is one
//! entry. The top level lists the note, view and app commands; "Format…"
//! opens a nested list of the formatting commands (Inline / Block), and a
//! top-level search also finds those under a "Format" header. Filtering
//! ([`filter`]) and shortcut labels ([`shortcut_label`]) are pure.
//! [`ActionList`] is the [`PickerDelegate`] that renders it.

use gpui_kit::prelude::*;
use gpui_kit::{Action, AnyElement, Context, div, px};
use margin_notes::{SearchItem, search};

use crate::editor;
use crate::icons::{Icon, icon};
use crate::picker::{Entry, Picker, PickerDelegate, row_frame, shortcut};
use crate::theme;
use crate::workspace;

/// Rows of one group sit together: separated at the top level, under a
/// header in the Format list.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Group {
    Note,
    Format,
    View,
    Navigate,
    App,
    /// Format list: styles within a line.
    Inline,
    /// Format list: what a whole line is.
    Block,
}

impl Group {
    /// Rows of the nested Format list rather than the top level.
    pub fn is_format(self) -> bool {
        matches!(self, Group::Inline | Group::Block)
    }

    pub fn title(self) -> &'static str {
        match self {
            Group::Note => "Note",
            Group::Format => "Format",
            Group::View => "View",
            Group::Navigate => "Navigate",
            Group::App => "Margin",
            Group::Inline => "Inline",
            Group::Block => "Block",
        }
    }
}

/// Which list the panel shows.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Level {
    #[default]
    Top,
    /// The nested "Format…" list.
    Format,
}

/// State a two-way action flips; its row shows the alternate label (and
/// icon) while the state is on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Toggle {
    /// The current note is pinned.
    Pinned,
    /// The formatting bar is hidden.
    FormatBarHidden,
    /// The window height follows the note.
    AutoSize,
}

/// When a row is enabled.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum When {
    Always,
    /// There is a note before the current one.
    HasPrevious,
    /// There is a note after the current one.
    HasNext,
}

/// What a row does when chosen.
#[derive(Clone, Copy)]
pub enum Command {
    /// Dispatches the action, as if its shortcut was pressed.
    Run(fn() -> Box<dyn Action>),
    /// Opens the nested Format list.
    OpenFormat,
}

pub struct ActionSpec {
    pub label: &'static str,
    /// Label and icon while the toggle's state is on.
    pub toggled: Option<(Toggle, &'static str, Icon)>,
    pub icon: Icon,
    /// GPUI keystroke the action is bound to, e.g. `"cmd-shift-p"`.
    pub keystroke: Option<&'static str>,
    pub group: Group,
    pub when: When,
    pub command: Command,
}

const fn spec(
    label: &'static str,
    icon: Icon,
    keystroke: Option<&'static str>,
    group: Group,
    action: fn() -> Box<dyn Action>,
) -> ActionSpec {
    ActionSpec {
        label,
        toggled: None,
        icon,
        keystroke,
        group,
        when: When::Always,
        command: Command::Run(action),
    }
}

use Group::*;

/// Every command, in panel order (groups are contiguous).
pub static ACTIONS: &[ActionSpec] = &[
    spec("New Note", Icon::Plus, Some("cmd-n"), Note, || {
        Box::new(workspace::NewNote)
    }),
    spec(
        "Duplicate Note",
        Icon::Duplicate,
        Some("cmd-d"),
        Note,
        || Box::new(workspace::DuplicateNote),
    ),
    ActionSpec {
        toggled: Some((Toggle::Pinned, "Unpin Note", Icon::PinOff)),
        ..spec("Pin Note", Icon::Pin, Some("cmd-shift-p"), Note, || {
            Box::new(workspace::TogglePin)
        })
    },
    spec("Browse Notes", Icon::Notes, Some("cmd-p"), Note, || {
        Box::new(workspace::ToggleSwitcher)
    }),
    spec("Settings", Icon::Settings, Some("cmd-,"), Note, || {
        Box::new(workspace::OpenSettings)
    }),
    ActionSpec {
        label: "Format…",
        toggled: None,
        icon: Icon::Type,
        keystroke: None,
        group: Format,
        when: When::Always,
        command: Command::OpenFormat,
    },
    ActionSpec {
        toggled: Some((
            Toggle::FormatBarHidden,
            "Show Formatting Bar",
            Icon::PanelBottom,
        )),
        ..spec(
            "Hide Formatting Bar",
            Icon::PanelBottom,
            Some("cmd-shift-f"),
            Format,
            || Box::new(workspace::ToggleFormatBar),
        )
    },
    ActionSpec {
        toggled: Some((
            Toggle::AutoSize,
            "Disable Fit to Content",
            Icon::MoveVertical,
        )),
        ..spec(
            "Enable Fit to Content",
            Icon::MoveVertical,
            Some("cmd-shift-/"),
            Format,
            || Box::new(workspace::ToggleAutoSize),
        )
    },
    spec("Zoom In", Icon::ZoomIn, Some("cmd-="), View, || {
        Box::new(workspace::ZoomIn)
    }),
    spec("Zoom Out", Icon::ZoomOut, Some("cmd--"), View, || {
        Box::new(workspace::ZoomOut)
    }),
    spec("Actual Size", Icon::RotateCcw, Some("cmd-0"), View, || {
        Box::new(workspace::ZoomReset)
    }),
    spec(
        "Delete Note",
        Icon::Trash,
        Some("cmd-shift-backspace"),
        Navigate,
        || Box::new(workspace::DeleteNote),
    ),
    ActionSpec {
        when: When::HasPrevious,
        ..spec(
            "Previous Note",
            Icon::ArrowLeft,
            Some("cmd-["),
            Navigate,
            || Box::new(workspace::PreviousNote),
        )
    },
    ActionSpec {
        when: When::HasNext,
        ..spec(
            "Next Note",
            Icon::ArrowRight,
            Some("cmd-]"),
            Navigate,
            || Box::new(workspace::NextNote),
        )
    },
    spec("Open settings.json", Icon::Notes, None, App, || {
        Box::new(workspace::OpenSettingsFile)
    }),
    spec("Hide Margin", Icon::EyeOff, Some("escape"), App, || {
        Box::new(workspace::Hide)
    }),
    spec("Quit Margin", Icon::Power, Some("cmd-q"), App, || {
        Box::new(workspace::Quit)
    }),
    spec("Bold", Icon::Bold, Some("cmd-b"), Inline, || {
        Box::new(editor::Bold)
    }),
    spec("Italic", Icon::Italic, Some("cmd-i"), Inline, || {
        Box::new(editor::Italic)
    }),
    spec(
        "Strikethrough",
        Icon::Strikethrough,
        Some("cmd-shift-x"),
        Inline,
        || Box::new(editor::Strike),
    ),
    spec("Inline Code", Icon::Code, Some("cmd-e"), Inline, || {
        Box::new(editor::Code)
    }),
    spec("Add Link", Icon::Link, Some("cmd-l"), Inline, || {
        Box::new(editor::Link)
    }),
    spec(
        "Heading 1",
        Icon::Heading1,
        Some("cmd-alt-1"),
        Block,
        || Box::new(editor::Heading1),
    ),
    spec(
        "Heading 2",
        Icon::Heading2,
        Some("cmd-alt-2"),
        Block,
        || Box::new(editor::Heading2),
    ),
    spec(
        "Heading 3",
        Icon::Heading3,
        Some("cmd-alt-3"),
        Block,
        || Box::new(editor::Heading3),
    ),
    spec(
        "Body Text",
        Icon::TextCursor,
        Some("cmd-alt-0"),
        Block,
        || Box::new(editor::BodyText),
    ),
    spec(
        "Bulleted List",
        Icon::List,
        Some("cmd-shift-8"),
        Block,
        || Box::new(editor::BulletList),
    ),
    spec(
        "Numbered List",
        Icon::ListOrdered,
        Some("cmd-shift-7"),
        Block,
        || Box::new(editor::OrderedList),
    ),
    spec(
        "Task List",
        Icon::ListTodo,
        Some("cmd-shift-9"),
        Block,
        || Box::new(editor::TaskList),
    ),
    spec(
        "Toggle Task",
        Icon::SquareCheck,
        Some("cmd-enter"),
        Block,
        || Box::new(editor::ToggleTask),
    ),
    spec("Quote", Icon::Quote, Some("cmd-shift-."), Block, || {
        Box::new(editor::Quote)
    }),
    spec(
        "Code Block",
        Icon::CodeBlock,
        Some("cmd-alt-c"),
        Block,
        || Box::new(editor::CodeBlock),
    ),
    spec(
        "Insert Image…",
        Icon::Image,
        Some("cmd-shift-i"),
        Block,
        || Box::new(editor::InsertImage),
    ),
];

/// What the rows depend on.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ActionState {
    pub pinned: bool,
    pub format_bar_hidden: bool,
    pub auto_size: bool,
    pub has_previous: bool,
    pub has_next: bool,
}

impl ActionState {
    fn is_on(self, toggle: Toggle) -> bool {
        match toggle {
            Toggle::Pinned => self.pinned,
            Toggle::FormatBarHidden => self.format_bar_hidden,
            Toggle::AutoSize => self.auto_size,
        }
    }
}

impl ActionSpec {
    pub fn label(&self, state: ActionState) -> &'static str {
        match self.toggled {
            Some((toggle, label, _)) if state.is_on(toggle) => label,
            _ => self.label,
        }
    }

    pub fn icon(&self, state: ActionState) -> Icon {
        match self.toggled {
            Some((toggle, _, icon)) if state.is_on(toggle) => icon,
            _ => self.icon,
        }
    }

    pub fn enabled(&self, state: ActionState) -> bool {
        match self.when {
            When::Always => true,
            When::HasPrevious => state.has_previous,
            When::HasNext => state.has_next,
        }
    }

    fn opens_list(&self) -> bool {
        matches!(self.command, Command::OpenFormat)
    }
}

/// Entries of `level` for `query` (rows are [`ACTIONS`] indices).
///
/// Empty query: the level's rows in table order, groups separated at the top
/// level and under headers in the Format list. Otherwise the fuzzy matches,
/// best first; at the top level the format commands match too, listed after
/// the others under a "Format" header.
pub fn filter(query: &str, state: ActionState, level: Level) -> Vec<Entry> {
    let query = query.trim();
    let in_level = |spec: &ActionSpec| spec.group.is_format() == (level == Level::Format);
    if query.is_empty() {
        let mut entries = Vec::with_capacity(ACTIONS.len());
        let mut previous: Option<Group> = None;
        for (ix, spec) in ACTIONS.iter().enumerate().filter(|(_, s)| in_level(s)) {
            if previous != Some(spec.group) {
                match level {
                    Level::Top if previous.is_some() => entries.push(Entry::Separator),
                    Level::Top => {}
                    Level::Format => entries.push(Entry::Header(spec.group.title().into())),
                }
                previous = Some(spec.group);
            }
            entries.push(Entry::Row(ix));
        }
        return entries;
    }
    let matches = |keep: &dyn Fn(&ActionSpec) -> bool| -> Vec<Entry> {
        let rows: Vec<usize> = (0..ACTIONS.len())
            .filter(|&ix| keep(&ACTIONS[ix]))
            .collect();
        let items: Vec<SearchItem<'_>> = rows
            .iter()
            .map(|&ix| SearchItem {
                title: ACTIONS[ix].label(state),
                body: "",
            })
            .collect();
        search(query, &items)
            .into_iter()
            .map(|hit| Entry::Row(rows[hit.index]))
            .collect()
    };
    let mut entries = matches(&in_level);
    if level == Level::Top {
        let format = matches(&|spec| spec.group.is_format());
        if !format.is_empty() {
            entries.push(Entry::Header(Group::Format.title().into()));
            entries.extend(format);
        }
    }
    entries
}

/// `"cmd-shift-p"` → `"⇧⌘P"`, modifiers in macOS order (⌃⌥⇧⌘).
pub fn shortcut_label(keystroke: &str) -> String {
    // A trailing "-" is the minus key itself ("cmd--").
    let (mods, key) = match keystroke.strip_suffix("--") {
        Some(mods) => (mods, "-"),
        None => keystroke.rsplit_once('-').unwrap_or(("", keystroke)),
    };
    let mut label = String::new();
    for (name, symbol) in [("ctrl", '⌃'), ("alt", '⌥'), ("shift", '⇧'), ("cmd", '⌘')] {
        if mods.split('-').any(|m| m == name) {
            label.push(symbol);
        }
    }
    match key {
        "backspace" => label.push('⌫'),
        "enter" => label.push('↩'),
        "escape" => label.push_str("Esc"),
        "space" => label.push_str("Space"),
        "tab" => label.push('⇥'),
        "up" => label.push('↑'),
        "down" => label.push('↓'),
        "left" => label.push('←'),
        "right" => label.push('→'),
        key => label.push_str(&key.to_uppercase()),
    }
    label
}

pub enum ActionPanelEvent {
    Run(Box<dyn Action>),
    Dismiss,
}

/// The panel's [`PickerDelegate`].
pub struct ActionList {
    state: ActionState,
    level: Level,
}

impl ActionList {
    pub fn new(state: ActionState) -> Self {
        Self {
            state,
            level: Level::Top,
        }
    }

    pub fn level(&self) -> Level {
        self.level
    }

    /// Labels of the listed rows, in order.
    pub fn labels(&self, entries: &[Entry]) -> Vec<&'static str> {
        entries
            .iter()
            .filter_map(|entry| match entry {
                Entry::Row(ix) => Some(ACTIONS[*ix].label(self.state)),
                _ => None,
            })
            .collect()
    }
}

impl PickerDelegate for ActionList {
    type Event = ActionPanelEvent;
    const KEY_CONTEXT: &'static str = "ActionPanel";
    const PLACEHOLDER: &'static str = "Search for actions…";
    const EMPTY_TEXT: &'static str = "No matching actions";

    fn placeholder(&self) -> &'static str {
        match self.level {
            Level::Top => Self::PLACEHOLDER,
            Level::Format => "Format as…",
        }
    }

    fn update_matches(&mut self, query: &str) -> Vec<Entry> {
        filter(query, self.state, self.level)
    }

    fn is_enabled(&self, row: usize) -> bool {
        ACTIONS[row].enabled(self.state)
    }

    fn render_row(&self, row: usize, selected: bool, _: &mut Context<Picker<Self>>) -> AnyElement {
        let spec = &ACTIONS[row];
        let enabled = spec.enabled(self.state);
        let color = if enabled {
            theme::text()
        } else {
            theme::text_disabled()
        };
        row_frame(selected, theme::POPOVER_ROW_HEIGHT)
            .gap(px(10.))
            .child(
                icon(spec.icon(self.state))
                    .flex_none()
                    .size(px(15.))
                    .text_color(if selected { theme::accent() } else { color }),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_size(px(theme::POPOVER_TEXT))
                    .text_color(color)
                    .child(spec.label(self.state)),
            )
            .children(
                spec.keystroke
                    .map(|keys| shortcut(shortcut_label(keys), enabled)),
            )
            .when(spec.opens_list(), |row| {
                row.child(
                    icon(Icon::ChevronRight)
                        .flex_none()
                        .size(px(14.))
                        .text_color(theme::text_dim()),
                )
            })
            .into_any_element()
    }

    fn open(&mut self, row: usize) -> bool {
        if self.level == Level::Top && ACTIONS[row].opens_list() {
            self.level = Level::Format;
            return true;
        }
        false
    }

    fn back(&mut self) -> bool {
        let nested = self.level != Level::Top;
        self.level = Level::Top;
        nested
    }

    fn confirm(&self, row: usize) -> Option<ActionPanelEvent> {
        match ACTIONS[row].command {
            Command::Run(action) => Some(ActionPanelEvent::Run(action())),
            Command::OpenFormat => None,
        }
    }

    fn dismissed(&self) -> ActionPanelEvent {
        ActionPanelEvent::Dismiss
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn labels(entries: &[Entry], state: ActionState) -> Vec<&'static str> {
        ActionList::new(state).labels(entries)
    }

    fn top(query: &str, state: ActionState) -> Vec<&'static str> {
        labels(&filter(query, state, Level::Top), state)
    }

    fn headers(entries: &[Entry]) -> Vec<String> {
        entries
            .iter()
            .filter_map(|e| match e {
                Entry::Header(title) => Some(title.to_string()),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn top_level_lists_the_commands_without_the_format_rows() {
        let state = ActionState::default();
        let entries = filter("", state, Level::Top);
        assert_eq!(
            labels(&entries, state)[..7],
            [
                "New Note",
                "Duplicate Note",
                "Pin Note",
                "Browse Notes",
                "Settings",
                "Format…",
                "Hide Formatting Bar",
            ]
        );
        assert!(
            headers(&entries).is_empty(),
            "groups are separated, not titled"
        );
        assert!(entries.contains(&Entry::Separator));
        assert!(!top("", state).contains(&"Bold"));
        assert!(matches!(entries.first(), Some(Entry::Row(0))));
        assert!(matches!(entries.last(), Some(Entry::Row(_))));
        let rows = entries
            .iter()
            .filter(|e| matches!(e, Entry::Row(_)))
            .count();
        let format = filter("", state, Level::Format);
        let format_rows = format.iter().filter(|e| matches!(e, Entry::Row(_))).count();
        assert_eq!(
            rows + format_rows,
            ACTIONS.len(),
            "every action is reachable"
        );
        assert_eq!(headers(&format), ["Inline", "Block"]);
    }

    #[test]
    fn top_level_search_also_finds_format_commands_under_a_header() {
        let state = ActionState::default();
        let entries = filter("bold", state, Level::Top);
        assert_eq!(headers(&entries), ["Format"]);
        assert_eq!(labels(&entries, state), ["Bold"]);
        // Top-level hits come first, format hits after the header.
        let entries = filter("note", state, Level::Top);
        let header = entries.iter().position(|e| matches!(e, Entry::Header(_)));
        if let Some(header) = header {
            assert!(
                entries[..header]
                    .iter()
                    .all(|e| matches!(e, Entry::Row(ix) if !ACTIONS[*ix].group.is_format()))
            );
        }
        // The nested list only searches format commands.
        let nested = filter("note", state, Level::Format);
        assert!(
            labels(&nested, state)
                .iter()
                .all(|label| *label != "New Note")
        );
    }

    #[test]
    fn query_filters_fuzzily_best_first() {
        let state = ActionState::default();
        assert_eq!(top("dup", state), ["Duplicate Note"]);
        let zoom = top("zoom", state);
        assert_eq!(zoom[..2], ["Zoom In", "Zoom Out"]);
        // Subsequence over word starts.
        assert_eq!(top("nn", state)[0], "New Note");
        assert!(filter("xyzzy", state, Level::Top).is_empty());
    }

    #[test]
    fn pin_row_follows_the_current_note() {
        let pinned = ActionState {
            pinned: true,
            ..Default::default()
        };
        assert!(top("", pinned).contains(&"Unpin Note"));
        assert_eq!(top("unpin", pinned), ["Unpin Note"]);
        assert!(top("", ActionState::default()).contains(&"Pin Note"));
    }

    #[test]
    fn toggle_rows_offer_the_opposite_of_their_state() {
        let shown = ActionState::default();
        assert!(top("", shown).contains(&"Hide Formatting Bar"));
        assert!(top("", shown).contains(&"Enable Fit to Content"));
        let hidden = ActionState {
            format_bar_hidden: true,
            auto_size: true,
            ..Default::default()
        };
        assert_eq!(top("formatting", hidden), ["Show Formatting Bar"]);
        assert_eq!(top("fit to", hidden), ["Disable Fit to Content"]);
    }

    #[test]
    fn format_opens_the_nested_list_and_back_returns() {
        let mut list = ActionList::new(ActionState::default());
        let format = ACTIONS.iter().position(|s| s.label == "Format…").unwrap();
        assert!(
            list.confirm(format).is_none(),
            "it opens a list, runs nothing"
        );
        assert!(list.open(format));
        assert_eq!(list.level(), Level::Format);
        let bold = ACTIONS.iter().position(|s| s.label == "Bold").unwrap();
        assert!(!list.open(bold), "a command row is confirmed, not opened");
        assert!(list.back());
        assert_eq!(list.level(), Level::Top);
        assert!(!list.back(), "nothing above the top level");
    }

    #[test]
    fn navigation_rows_are_disabled_at_the_ends() {
        let row = |label| ACTIONS.iter().find(|s| s.label == label).unwrap();
        let first = ActionState {
            has_next: true,
            ..Default::default()
        };
        assert!(!row("Previous Note").enabled(first));
        assert!(row("Next Note").enabled(first));
        assert!(row("New Note").enabled(first));
    }

    #[test]
    fn shortcut_labels_use_mac_symbols_in_order() {
        assert_eq!(shortcut_label("cmd-shift-p"), "⇧⌘P");
        assert_eq!(shortcut_label("cmd-shift-backspace"), "⇧⌘⌫");
        assert_eq!(shortcut_label("cmd-alt-1"), "⌥⌘1");
        assert_eq!(shortcut_label("cmd-["), "⌘[");
        assert_eq!(shortcut_label("cmd--"), "⌘-");
        assert_eq!(shortcut_label("cmd-enter"), "⌘↩");
        assert_eq!(shortcut_label("cmd-shift-/"), "⇧⌘/");
        assert_eq!(shortcut_label("escape"), "Esc");
    }

    #[test]
    fn every_action_has_a_unique_label_and_groups_are_contiguous() {
        let mut labels: Vec<_> = ACTIONS.iter().map(|s| s.label).collect();
        labels.sort();
        labels.dedup();
        assert_eq!(labels.len(), ACTIONS.len());
        for (ix, spec) in ACTIONS.iter().enumerate() {
            assert!(
                !ACTIONS[..ix.saturating_sub(1)]
                    .iter()
                    .any(|s| s.group == spec.group && ACTIONS[ix - 1].group != spec.group),
                "{} is split from its group",
                spec.label
            );
        }
    }
}
