//! Pure text model for the editor: a `String` plus a selection (byte offsets
//! on char boundaries), markdown editing commands, UTF-16 mapping for the
//! platform input handler, and grouped undo/redo. No GPUI types here.
//!
//! Lines are `\n`-separated; line `i` is `line_range(i)` (excluding the `\n`).

use std::collections::HashSet;
use std::ops::Range;

use unicode_segmentation::GraphemeCursor;

/// Where a dragged list item lands (see [`Buffer::resolve_drop`]). Indents
/// are in leading bytes (spaces).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ItemDrop {
    /// As the first child of list item `under`, at `indent`.
    Nest { under: usize, indent: usize },
    /// Before line `before` (the line count appends), at `indent`.
    Sibling { before: usize, indent: usize },
}

impl ItemDrop {
    /// The line the moved item lands before.
    pub fn before(self) -> usize {
        match self {
            ItemDrop::Nest { under, .. } => under + 1,
            ItemDrop::Sibling { before, .. } => before,
        }
    }

    pub fn indent(self) -> usize {
        match self {
            ItemDrop::Nest { indent, .. } | ItemDrop::Sibling { indent, .. } => indent,
        }
    }
}

/// Block-level formatting commands (⌥⌘1-3, ⇧⌘7/8/9, quote).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BlockCommand {
    /// Toggle heading level n (1-3); applying the same level again removes it.
    Heading(u8),
    Bullet,
    Ordered,
    Task,
    Quote,
}

/// Inline formatting commands (⌘B, ⌘I, ⌘E, ⇧⌘X).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InlineCommand {
    Bold,
    Italic,
    Code,
    Strike,
}

impl InlineCommand {
    fn marker(self) -> &'static str {
        match self {
            InlineCommand::Bold => "**",
            InlineCommand::Italic => "*",
            InlineCommand::Code => "`",
            InlineCommand::Strike => "~~",
        }
    }
}

/// How an edit may coalesce with the previous one in the same undo group.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum EditKind {
    /// A single typed character.
    Insert,
    /// Backspace over one grapheme.
    DeleteBackward,
    /// Forward delete of one grapheme.
    DeleteForward,
    /// IME composition (marked text updates and their commit).
    Compose,
    /// Anything else: always its own group.
    Other,
}

#[derive(Clone, Debug)]
struct Edit {
    start: usize,
    deleted: String,
    inserted: String,
}

#[derive(Clone, Debug)]
struct UndoGroup {
    edits: Vec<Edit>,
    /// (anchor, head) before the first edit.
    before: (usize, usize),
    /// (anchor, head) after the last edit.
    after: (usize, usize),
}

/// The group that may still absorb the next edit.
#[derive(Clone, Copy, Debug)]
struct OpenGroup {
    kind: EditKind,
    /// Where a coalescing edit must happen: end of the last insert, start of
    /// the last backward delete, or the position of the last forward delete.
    position: usize,
    /// The last inserted character was whitespace.
    last_was_space: bool,
}

#[derive(Clone, Debug)]
pub struct Buffer {
    text: String,
    /// Selection anchor and head; `head` is the caret.
    anchor: usize,
    head: usize,
    version: u64,
    /// Byte offset of the start of every line (always starts with 0).
    line_starts: Vec<usize>,
    marked: Option<Range<usize>>,
    undo_stack: Vec<UndoGroup>,
    redo_stack: Vec<UndoGroup>,
    open_group: Option<OpenGroup>,
    /// Inside a compound command: every edit joins one group.
    transaction: Option<bool>,
    /// Image paths the view draws as pictures (see [`Self::block_line`]).
    shown_images: HashSet<String>,
}

impl Default for Buffer {
    fn default() -> Self {
        Self::new("")
    }
}

impl Buffer {
    pub fn new(text: &str) -> Self {
        let mut buffer = Self {
            text: text.to_owned(),
            anchor: 0,
            head: 0,
            version: 0,
            line_starts: Vec::new(),
            marked: None,
            undo_stack: Vec::new(),
            redo_stack: Vec::new(),
            open_group: None,
            transaction: None,
            shown_images: HashSet::new(),
        };
        buffer.reindex_lines();
        buffer
    }

    pub fn text(&self) -> &str {
        &self.text
    }

    pub fn is_empty(&self) -> bool {
        self.text.is_empty()
    }

    pub fn len(&self) -> usize {
        self.text.len()
    }

    /// Replaces everything, clears undo history, caret at the end.
    pub fn set_text(&mut self, text: &str) {
        self.text.clear();
        self.text.push_str(text);
        self.reindex_lines();
        self.anchor = self.text.len();
        self.head = self.text.len();
        self.marked = None;
        self.undo_stack.clear();
        self.redo_stack.clear();
        self.open_group = None;
        self.version += 1;
    }

    /// Increments on every text change (for re-parse/re-evaluate caching).
    pub fn version(&self) -> u64 {
        self.version
    }

    // ---- selection -------------------------------------------------------

    /// Ordered selection range (empty when there is only a caret).
    pub fn selection(&self) -> Range<usize> {
        self.anchor.min(self.head)..self.anchor.max(self.head)
    }
    pub fn cursor(&self) -> usize {
        self.head
    }
    pub fn anchor(&self) -> usize {
        self.anchor
    }
    pub fn selected_text(&self) -> &str {
        &self.text[self.selection()]
    }
    /// Clamps to the text and snaps to char boundaries (and out of image
    /// lines, to their nearer edge).
    pub fn set_selection(&mut self, anchor: usize, head: usize) {
        self.anchor = self.snap_block(self.snap(anchor));
        self.head = self.snap_block(self.snap(head));
        self.open_group = None;
    }
    /// Moves the caret; `extend` keeps the anchor (shift-selection). An
    /// offset inside an image line goes to its nearer edge.
    pub fn move_to(&mut self, offset: usize, extend: bool) {
        let offset = self.snap_block(self.snap(offset));
        self.head = offset;
        if !extend {
            self.anchor = offset;
        }
        self.open_group = None;
    }
    pub fn select_all(&mut self) {
        self.set_selection(0, self.text.len());
    }
    /// Word (or whitespace/punctuation run) around `offset`, for double-click.
    pub fn word_range_at(&self, offset: usize) -> Range<usize> {
        let offset = self.snap(offset);
        let after = self.text[offset..].chars().next();
        let before = self.text[..offset].chars().next_back();
        let class = match (before, after) {
            (_, Some(c)) if c != '\n' => char_class(c),
            (Some(c), _) if c != '\n' => char_class(c),
            _ => return offset..offset,
        };
        let start = self.text[..offset]
            .char_indices()
            .rev()
            .take_while(|&(_, c)| char_class(c) == class)
            .last()
            .map_or(offset, |(i, _)| i);
        let end = self.text[offset..]
            .char_indices()
            .find(|&(_, c)| char_class(c) != class)
            .map_or(self.text.len(), |(i, _)| offset + i);
        start..end
    }

    // ---- motions (vertical motion needs layout and lives in the view) ----

    pub fn move_left(&mut self, extend: bool) {
        let selection = self.selection();
        if !extend && !selection.is_empty() {
            self.move_to(selection.start, false);
        } else {
            self.move_to(self.prev_stop(self.head), extend);
        }
    }
    pub fn move_right(&mut self, extend: bool) {
        let selection = self.selection();
        if !extend && !selection.is_empty() {
            self.move_to(selection.end, false);
        } else {
            self.move_to(self.next_stop(self.head), extend);
        }
    }
    /// ⌥← / ⌥→: macOS word motion. An image line is one word.
    pub fn move_word_left(&mut self, extend: bool) {
        let target = match self.block_line(self.head) {
            Some(line) if self.head > self.line_range(line).start => self.line_range(line).start,
            _ => self.word_left(self.head),
        };
        // Into an image line from below: stop at its right edge.
        let target = match self.block_line(target) {
            Some(line) if target > self.line_range(line).start => self.line_range(line).end,
            _ => target,
        };
        self.move_to(target, extend);
    }
    pub fn move_word_right(&mut self, extend: bool) {
        let target = match self.block_line(self.head) {
            Some(line) if self.head < self.line_range(line).end => self.line_range(line).end,
            _ => self.word_right(self.head),
        };
        // Into an image line from above: stop at its left edge.
        let target = match self.block_line(target) {
            Some(line) if target < self.line_range(line).end => self.line_range(line).start,
            _ => target,
        };
        self.move_to(target, extend);
    }

    /// The image line holding `offset`. An image line (only `![](path)`,
    /// with a path the view draws, see [`Self::set_shown_images`]) shows its
    /// picture and never its source: the caret sits at its start (left of
    /// the picture) or its end (right of it), moves over it as one unit, and
    /// typing or deleting there acts on the whole line. A reference whose
    /// file is missing is ordinary text, so its path can be fixed.
    pub fn block_line(&self, offset: usize) -> Option<usize> {
        let line = self.line_of(offset);
        let text = self.line_text(line);
        margin_markdown::image_ref(text)
            .filter(|path| self.shown_images.contains(&text[path.clone()]))
            .map(|_| line)
    }

    /// The image paths (as written in the note) the view draws as pictures.
    pub fn set_shown_images(&mut self, paths: HashSet<String>) {
        self.shown_images = paths;
    }

    /// `offset`, or the nearer edge of the image line it is inside.
    fn snap_block(&self, offset: usize) -> usize {
        let Some(line) = self.block_line(offset) else {
            return offset;
        };
        let range = self.line_range(line);
        if offset - range.start <= range.end - offset {
            range.start
        } else {
            range.end
        }
    }

    /// Where ← goes from `offset`: an image line is a single step.
    fn prev_stop(&self, offset: usize) -> usize {
        match self.block_line(offset) {
            Some(line) if offset > self.line_range(line).start => self.line_range(line).start,
            _ => self.prev_grapheme(offset),
        }
    }

    /// Where → goes from `offset`: an image line is a single step.
    fn next_stop(&self, offset: usize) -> usize {
        match self.block_line(offset) {
            Some(line) if offset < self.line_range(line).end => self.line_range(line).end,
            _ => self.next_grapheme(offset),
        }
    }

    /// Line `line` with one of its newlines: the one before it when
    /// `before` (or when it is the last line), else the one after it.
    fn whole_line(&self, line: usize, before: bool) -> Range<usize> {
        let range = self.line_range(line);
        let last = line + 1 == self.line_count();
        if line > 0 && (before || last) {
            range.start - 1..range.end
        } else if !last {
            range.start..range.end + 1
        } else {
            range
        }
    }

    /// What ⌫ deletes at the caret when an image line is involved: the
    /// whole image line from either of its edges, or from the start of the
    /// non-empty line below it. `None`: an ordinary backspace.
    fn block_backspace(&self) -> Option<Range<usize>> {
        let line = self.line_of(self.head);
        let range = self.line_range(line);
        if self.block_line(self.head).is_some() {
            if self.head > range.start {
                return Some(self.whole_line(line, true));
            }
            // Left of the picture: an empty line above just goes away.
            let above_empty = line > 0 && self.line_range(line - 1).is_empty();
            return (line > 0 && !above_empty).then(|| self.whole_line(line, true));
        }
        let below_image =
            line > 0 && self.head == range.start && self.block_line(range.start - 1).is_some();
        (below_image && !range.is_empty()).then(|| self.whole_line(line - 1, false))
    }

    /// What ⌦ deletes at the caret when an image line is involved (the
    /// mirror of [`Self::block_backspace`]).
    fn block_delete_forward(&self) -> Option<Range<usize>> {
        let line = self.line_of(self.head);
        let range = self.line_range(line);
        let has_next = line + 1 < self.line_count();
        if self.block_line(self.head).is_some() {
            if self.head < range.end {
                return Some(self.whole_line(line, false));
            }
            // Right of the picture: an empty line below just goes away.
            let below_empty = has_next && self.line_range(line + 1).is_empty();
            return (has_next && !below_empty).then(|| self.whole_line(line, true));
        }
        let above_image =
            has_next && self.head == range.end && self.block_line(range.end + 1).is_some();
        (above_image && !range.is_empty()).then(|| self.whole_line(line + 1, true))
    }

    /// With the caret on an image line, opens an empty line beside it (before
    /// it from its left edge, after it from its right edge) and moves the
    /// caret there, so typing never edits the image's source.
    fn leave_block(&mut self) -> bool {
        if !self.selection().is_empty() || self.marked.is_some() {
            return false;
        }
        let Some(line) = self.block_line(self.head) else {
            return false;
        };
        let at = self.head;
        let caret = if at == self.line_range(line).start {
            at
        } else {
            at + 1
        };
        self.edit(at..at, "\n", EditKind::Other, Some((caret, caret)));
        true
    }
    /// ⌘← / ⌘→ (logical line; the view handles visual soft-wrapped rows).
    pub fn move_line_start(&mut self, extend: bool) {
        let start = self.line_range(self.line_of(self.head)).start;
        self.move_to(start, extend);
    }
    pub fn move_line_end(&mut self, extend: bool) {
        let end = self.line_range(self.line_of(self.head)).end;
        self.move_to(end, extend);
    }
    pub fn move_doc_start(&mut self, extend: bool) {
        self.move_to(0, extend);
    }
    pub fn move_doc_end(&mut self, extend: bool) {
        self.move_to(self.text.len(), extend);
    }

    /// Start of the grapheme before `offset` (0 at the start).
    pub fn prev_grapheme(&self, offset: usize) -> usize {
        let offset = self.snap(offset);
        GraphemeCursor::new(offset, self.text.len(), true)
            .prev_boundary(&self.text, 0)
            .ok()
            .flatten()
            .unwrap_or(0)
    }

    /// End of the grapheme after `offset` (the text length at the end).
    pub fn next_grapheme(&self, offset: usize) -> usize {
        let offset = self.snap(offset);
        GraphemeCursor::new(offset, self.text.len(), true)
            .next_boundary(&self.text, 0)
            .ok()
            .flatten()
            .unwrap_or(self.text.len())
    }

    // ---- edits (all recorded for undo) ------------------------------------

    /// Replaces `range` with `text`, caret after the inserted text.
    pub fn replace_range(&mut self, range: Range<usize>, text: &str) {
        let range = self.snap_range(range);
        let kind = if self.marked.is_some() {
            EditKind::Compose
        } else if range.is_empty() && is_single_typed_char(text) {
            EditKind::Insert
        } else {
            EditKind::Other
        };
        self.edit(range, text, kind, None);
        if kind == EditKind::Compose {
            // The composition is committed: the next keystroke starts afresh.
            self.marked = None;
            self.open_group = None;
        }
    }
    /// Typing / paste: replaces the selection. On an image line the text
    /// goes on a new line beside it (one undo step).
    pub fn insert(&mut self, text: &str) {
        if self.marked.is_none()
            && self.selection().is_empty()
            && self.block_line(self.head).is_some()
        {
            return self.transact(|b| {
                b.leave_block();
                b.replace_range(b.selection(), text);
            });
        }
        let range = self.marked.clone().unwrap_or_else(|| self.selection());
        self.replace_range(range, text);
    }
    /// Enter: continues lists/tasks/quotes (`margin_markdown::continuation`),
    /// ends an empty list item, otherwise a plain newline.
    pub fn newline(&mut self) {
        self.transact(|buffer| {
            let selection = buffer.selection();
            if !selection.is_empty() {
                buffer.edit(selection, "", EditKind::Other, None);
            }
            let cursor = buffer.head;
            let line = buffer.line_of(cursor);
            let line_range = buffer.line_range(line);
            if cursor == line_range.start {
                buffer.edit(cursor..cursor, "\n", EditKind::Other, None);
                return;
            }
            match margin_markdown::continuation(&buffer.text[line_range.clone()]) {
                margin_markdown::Continuation::Continue(prefix) => {
                    let inserted = format!("\n{prefix}");
                    buffer.edit(cursor..cursor, &inserted, EditKind::Other, None);
                }
                margin_markdown::Continuation::EndList => {
                    buffer.edit(line_range, "", EditKind::Other, None);
                }
                margin_markdown::Continuation::None => {
                    buffer.edit(cursor..cursor, "\n", EditKind::Other, None);
                }
            }
        });
    }
    pub fn backspace(&mut self) {
        let selection = self.selection();
        if !selection.is_empty() {
            self.edit(selection, "", EditKind::Other, None);
        } else if let Some(range) = self.block_backspace() {
            self.edit(range, "", EditKind::Other, None);
        } else if self.head > 0 {
            let start = self.prev_grapheme(self.head);
            self.edit(start..self.head, "", EditKind::DeleteBackward, None);
        }
    }
    pub fn delete_forward(&mut self) {
        let selection = self.selection();
        if !selection.is_empty() {
            self.edit(selection, "", EditKind::Other, None);
        } else if let Some(range) = self.block_delete_forward() {
            self.edit(range, "", EditKind::Other, None);
        } else if self.head < self.text.len() {
            let end = self.next_grapheme(self.head);
            self.edit(self.head..end, "", EditKind::DeleteForward, None);
        }
    }
    /// ⌥⌫ (an image line is one word)
    pub fn delete_word_backward(&mut self) {
        let selection = self.selection();
        if !selection.is_empty() {
            self.edit(selection, "", EditKind::Other, None);
        } else if self.block_backspace().is_some() {
            self.backspace();
        } else {
            let start = self.word_left(self.head);
            self.edit(start..self.head, "", EditKind::Other, None);
        }
    }
    /// ⌘⌫
    pub fn delete_to_line_start(&mut self) {
        let selection = self.selection();
        if !selection.is_empty() {
            self.edit(selection, "", EditKind::Other, None);
            return;
        }
        if self.block_backspace().is_some() {
            return self.backspace();
        }
        let start = self.line_range(self.line_of(self.head)).start;
        if start == self.head {
            // At the start of a line ⌘⌫ joins it with the previous line.
            let prev = self.prev_grapheme(self.head);
            self.edit(prev..self.head, "", EditKind::Other, None);
        } else {
            self.edit(start..self.head, "", EditKind::Other, None);
        }
    }
    /// Tab: indents the selected list lines by 2 spaces; elsewhere inserts 4 spaces.
    pub fn indent(&mut self) {
        let lines = self.selected_lines();
        let is_list = |buffer: &Self, line: usize| {
            matches!(
                parse_prefix(buffer.line_text(line)).kind,
                PrefixKind::Bullet | PrefixKind::Ordered | PrefixKind::Task
            )
        };
        let list_lines: Vec<usize> = lines.clone().filter(|&l| is_list(self, l)).collect();
        if lines.len() == 1 && list_lines.is_empty() {
            if self.block_line(self.head).is_some() {
                // Spaces would go into the image's source.
                return;
            }
            let range = self.selection();
            self.edit(range, "    ", EditKind::Other, None);
            return;
        }
        let edits: Vec<(Range<usize>, String)> = if list_lines.is_empty() {
            lines
                .filter(|&l| !self.line_text(l).trim().is_empty())
                .map(|l| {
                    let start = self.line_range(l).start;
                    (start..start, "    ".to_owned())
                })
                .collect()
        } else {
            list_lines
                .into_iter()
                .map(|l| {
                    let start = self.line_range(l).start;
                    (start..start, "  ".to_owned())
                })
                .collect()
        };
        self.apply_edits(edits);
    }
    /// ⇧Tab: removes up to 2 leading spaces from the selected lines.
    pub fn outdent(&mut self) {
        let edits: Vec<(Range<usize>, String)> = self
            .selected_lines()
            .filter_map(|l| {
                let range = self.line_range(l);
                let line = &self.text[range.clone()];
                let n = if line.starts_with('\t') {
                    1
                } else {
                    line.bytes().take(2).take_while(|&b| b == b' ').count()
                };
                (n > 0).then(|| (range.start..range.start + n, String::new()))
            })
            .collect();
        self.apply_edits(edits);
    }
    /// Wraps the selection (or the word at the caret) in the marker; unwraps when already wrapped.
    pub fn toggle_inline(&mut self, command: InlineCommand) {
        let marker = command.marker();
        let m = marker.len();
        let selection = self.selection();
        let caret_only = selection.is_empty();
        let reversed = self.head < self.anchor;
        let range = if caret_only {
            let word = self.word_range_at(self.head);
            let is_word = self.text[word.clone()]
                .chars()
                .next()
                .is_some_and(|c| char_class(c) == CharClass::Word);
            if is_word { word } else { selection.clone() }
        } else {
            selection.clone()
        };

        if range.is_empty() {
            let c = range.start;
            if self.wrapped_by(c..c, marker) {
                // Caret between an empty pair: remove it.
                self.apply_edits(vec![(c - m..c + m, String::new())]);
            } else {
                let pair = format!("{marker}{marker}");
                self.transact(|b| b.edit(c..c, &pair, EditKind::Other, Some((c + m, c + m))));
            }
            return;
        }

        let (edits, new_range): (Vec<(Range<usize>, String)>, Range<usize>) =
            if self.wrapped_by(range.clone(), marker) {
                (
                    vec![
                        (range.start - m..range.start, String::new()),
                        (range.end..range.end + m, String::new()),
                    ],
                    range.start - m..range.end - m,
                )
            } else if range.len() >= 2 * m && self.contains_wrapped(range.clone(), marker) {
                (
                    vec![
                        (range.start..range.start + m, String::new()),
                        (range.end - m..range.end, String::new()),
                    ],
                    range.start..range.end - 2 * m,
                )
            } else {
                (
                    vec![
                        (range.start..range.start, marker.to_owned()),
                        (range.end..range.end, marker.to_owned()),
                    ],
                    range.start + m..range.end + m,
                )
            };
        let caret_delta = self.head as isize - range.start as isize;
        self.apply_edits(edits);
        if caret_only {
            let caret = (new_range.start as isize + caret_delta)
                .clamp(new_range.start as isize, new_range.end as isize)
                as usize;
            self.set_selection(caret, caret);
        } else if reversed {
            self.set_selection(new_range.end, new_range.start);
        } else {
            self.set_selection(new_range.start, new_range.end);
        }
        if let Some(group) = self.undo_stack.last_mut() {
            group.after = (self.anchor, self.head);
        }
    }
    /// Applies/removes a block prefix on every selected line.
    pub fn toggle_block(&mut self, command: BlockCommand) {
        let all_lines: Vec<usize> = self.selected_lines().collect();
        let lines: Vec<usize> = if all_lines.len() == 1 {
            all_lines
        } else {
            all_lines
                .into_iter()
                .filter(|&l| !self.line_text(l).trim().is_empty())
                .collect()
        };
        if lines.is_empty() {
            return;
        }
        let prefixes: Vec<Prefix> = lines
            .iter()
            .map(|&l| parse_prefix(self.line_text(l)))
            .collect();
        let target = match command {
            BlockCommand::Heading(n) => PrefixKind::Heading(n.clamp(1, 6)),
            BlockCommand::Bullet => PrefixKind::Bullet,
            BlockCommand::Ordered => PrefixKind::Ordered,
            BlockCommand::Task => PrefixKind::Task,
            BlockCommand::Quote => PrefixKind::Quote,
        };
        let remove = prefixes.iter().all(|p| p.kind == target);
        let mut number = 0;
        let edits = lines
            .iter()
            .zip(&prefixes)
            .map(|(&l, prefix)| {
                let start = self.line_range(l).start + prefix.indent;
                // Quote nests around other markers; every other command replaces them.
                let replaced = if target == PrefixKind::Quote && !remove {
                    start..start
                } else if target == PrefixKind::Quote {
                    start..start + prefix.len
                } else if prefix.kind == PrefixKind::Quote {
                    start..start
                } else {
                    start..start + prefix.len
                };
                let new = if remove {
                    String::new()
                } else {
                    match target {
                        PrefixKind::Heading(n) => format!("{} ", "#".repeat(n as usize)),
                        PrefixKind::Bullet => "- ".to_owned(),
                        PrefixKind::Task => "- [ ] ".to_owned(),
                        PrefixKind::Quote => "> ".to_owned(),
                        PrefixKind::Ordered => {
                            number += 1;
                            format!("{number}. ")
                        }
                        PrefixKind::None => String::new(),
                    }
                };
                (replaced, new)
            })
            .filter(|(range, new)| self.text[range.clone()] != **new)
            .collect();
        self.apply_edits(edits);
    }
    /// `- [ ]` <-> `- [x]` on `line`; returns false when the line is not a task.
    pub fn toggle_task(&mut self, line: usize) -> bool {
        if line >= self.line_count() {
            return false;
        }
        let range = self.line_range(line);
        let Some(new) = margin_markdown::toggle_task(&self.text[range.clone()]) else {
            return false;
        };
        let old = &self.text[range.clone()];
        let prefix = common_prefix(old, &new);
        let suffix = common_suffix(&old[prefix..], &new[prefix..]);
        let edit = (
            range.start + prefix..range.end - suffix,
            new[prefix..new.len() - suffix].to_owned(),
        );
        self.apply_edits(vec![edit]);
        true
    }

    /// Stores `width` (points) on the image line `line` as `{width=N}`,
    /// keeping the selection; false when `line` is not an image line or
    /// already has that width.
    pub fn set_image_width(&mut self, line: usize, width: u32) -> bool {
        if line >= self.line_count() {
            return false;
        }
        let range = self.line_range(line);
        let old = &self.text[range.clone()];
        let Some(new) = margin_markdown::set_image_width(old, width) else {
            return false;
        };
        if *old == new {
            return false;
        }
        let prefix = common_prefix(old, &new);
        let suffix = common_suffix(&old[prefix..], &new[prefix..]);
        let edit = (
            range.start + prefix..range.end - suffix,
            new[prefix..new.len() - suffix].to_owned(),
        );
        self.apply_edits(vec![edit]);
        true
    }

    /// ⌘L: wraps the selection (or the word at the caret) as `[text]()`
    /// with the caret in the url. A selected url becomes `[](url)` with the
    /// caret in the label.
    pub fn insert_link(&mut self) {
        let selection = self.selection();
        let range = if selection.is_empty() {
            let word = self.word_range_at(self.head);
            let is_word = self.text[word.clone()]
                .chars()
                .next()
                .is_some_and(|c| char_class(c) == CharClass::Word);
            if is_word { word } else { selection }
        } else {
            selection
        };
        let label = &self.text[range.clone()];
        let is_url = (label.starts_with("https://") || label.starts_with("http://"))
            && !label.contains(char::is_whitespace);
        let (new, caret) = if is_url {
            (format!("[]({label})"), range.start + 1)
        } else {
            (format!("[{label}]()"), range.start + label.len() + 3)
        };
        self.transact(|b| b.edit(range, &new, EditKind::Other, Some((caret, caret))));
    }

    /// ⌥⌘C: wraps the selected lines in a ``` fence, or removes the fence
    /// lines right around them. On an empty line it opens an empty block with
    /// the caret inside.
    pub fn toggle_code_block(&mut self) {
        let lines = self.selected_lines();
        let (first, last) = (lines.start, lines.end - 1);
        let is_fence = |b: &Self, line: usize| b.line_text(line).trim_start().starts_with("```");
        // Line `first - 1` opens a block only after an even number of fences;
        // otherwise it closes one and the line after `last` opens the next.
        if first > 0
            && last + 1 < self.line_count()
            && is_fence(self, first - 1)
            && self.line_text(last + 1).trim() == "```"
            && (0..first - 1).filter(|&l| is_fence(self, l)).count() % 2 == 0
        {
            let close = self.line_range(last + 1);
            let open_start = self.line_range(first - 1).start;
            let first_start = self.line_range(first).start;
            self.apply_edits(vec![
                (open_start..first_start, String::new()),
                (close.start - 1..close.end, String::new()),
            ]);
            return;
        }
        let start = self.line_range(first).start;
        let end = self.line_range(last).end;
        if first == last && self.text[start..end].trim().is_empty() {
            let caret = start + 4;
            self.transact(|b| {
                b.edit(
                    start..end,
                    "```\n\n```",
                    EditKind::Other,
                    Some((caret, caret)),
                )
            });
            return;
        }
        // An offset at `start` moves inside the block, one at `end` stays
        // before the closing fence, and later ones move past both fences.
        let map = |offset: usize| {
            offset + if offset >= start { 4 } else { 0 } + if offset > end { 4 } else { 0 }
        };
        let (anchor, head) = (map(self.anchor), map(self.head));
        self.apply_edits(vec![
            (start..start, "```\n".to_owned()),
            (end..end, "\n```".to_owned()),
        ]);
        self.set_selection(anchor, head);
        if let Some(group) = self.undo_stack.last_mut() {
            group.after = (self.anchor, self.head);
        }
    }

    /// Heading menu "Body": removes heading markers from the selected lines.
    pub fn clear_heading(&mut self) {
        let edits = self
            .selected_lines()
            .filter_map(|line| {
                let prefix = parse_prefix(self.line_text(line));
                let start = self.line_range(line).start + prefix.indent;
                matches!(prefix.kind, PrefixKind::Heading(_))
                    .then(|| (start..start + prefix.len, String::new()))
            })
            .collect();
        self.apply_edits(edits);
    }

    /// Puts `line` (e.g. an image reference) on a line of its own: it
    /// replaces the selection's line when that is empty, otherwise it goes
    /// after it. The caret moves to the start of the next line (created when
    /// needed), so the new line renders as a block right away. One undo step.
    pub fn insert_line(&mut self, line: &str) {
        self.transact(|b| {
            let selection = b.selection();
            if !selection.is_empty() {
                b.edit(selection, "", EditKind::Other, None);
            }
            let current = b.line_of(b.head);
            let range = b.line_range(current);
            let at = if b.text[range.clone()].trim().is_empty() {
                b.edit(range.clone(), line, EditKind::Other, None);
                range.start
            } else {
                b.edit(
                    range.end..range.end,
                    &format!("\n{line}"),
                    EditKind::Other,
                    None,
                );
                range.end + 1
            };
            let end = at + line.len();
            if end == b.text.len() {
                b.edit(end..end, "\n", EditKind::Other, None);
            }
            let caret = end + 1;
            b.set_selection(caret, caret);
            if let Some(group) = b.undo_stack.last_mut() {
                group.after = (caret, caret);
            }
        });
    }

    /// Lines of the list item at `line` with its nested children: the
    /// following non-blank lines indented deeper than it. `None` when `line`
    /// is not a list item.
    pub fn list_block(&self, line: usize) -> Option<Range<usize>> {
        let item = parse_prefix(self.line_text(line));
        if !matches!(
            item.kind,
            PrefixKind::Bullet | PrefixKind::Ordered | PrefixKind::Task
        ) || line >= self.line_count()
        {
            return None;
        }
        let end = (line + 1..self.line_count())
            .find(|&l| {
                let text = self.line_text(l);
                text.trim().is_empty() || parse_prefix(text).indent <= item.indent
            })
            .unwrap_or(self.line_count());
        Some(line..end)
    }

    /// One past the last non-blank line: trailing blank lines stay at the
    /// end of the note when items move.
    fn content_end(&self) -> usize {
        (0..self.line_count())
            .rev()
            .find(|&l| !self.line_text(l).trim().is_empty())
            .map_or(0, |l| l + 1)
    }

    /// Where the list item `dragged` (with its children) lands for a pointer
    /// over line `target` (`line_count()` or more: below the text), at
    /// `y_fraction` (0 = top, 1 = bottom) of that line's height.
    ///
    /// On a list item, the middle third nests the dragged item as its first
    /// child; so does the bottom two thirds when `x_past_text` (the pointer
    /// is right of the item's text start). The top third places it as a
    /// sibling before the item, the bottom third as a sibling after it (as
    /// its first child's sibling when it has children, which is where that
    /// gap is). Elsewhere it lands before or after the line at the top
    /// level. `None` when `dragged` is not a list item, the pointer is over
    /// its own subtree, the target line or the landing spot is inside one of
    /// the fenced `code_blocks` (code that looks like a list is not one), or
    /// the drop changes nothing.
    pub fn resolve_drop(
        &self,
        dragged: usize,
        target: usize,
        y_fraction: f32,
        x_past_text: bool,
        code_blocks: &[margin_markdown::CodeBlock],
    ) -> Option<ItemDrop> {
        let line_count = self.line_count();
        let in_code = |line: usize| {
            code_blocks
                .iter()
                .any(|code| code.lines(line_count).contains(&line))
        };
        if in_code(dragged) || (target < line_count && in_code(target)) {
            return None;
        }
        let block = self.list_block(dragged)?;
        let content_end = self.content_end();
        let drop = if target >= content_end {
            ItemDrop::Sibling {
                before: content_end,
                indent: 0,
            }
        } else if block.contains(&target) {
            return None;
        } else if let Some(item) = self.list_block(target) {
            let indent = parse_prefix(self.line_text(target)).indent;
            let child_indent =
                (item.len() > 1).then(|| parse_prefix(self.line_text(target + 1)).indent);
            let third = 1. / 3.;
            if y_fraction < third {
                ItemDrop::Sibling {
                    before: target,
                    indent,
                }
            } else if y_fraction <= 2. * third || x_past_text {
                ItemDrop::Nest {
                    under: target,
                    indent: child_indent.unwrap_or(indent + 2),
                }
            } else {
                ItemDrop::Sibling {
                    before: target + 1,
                    indent: child_indent.unwrap_or(indent),
                }
            }
        } else {
            ItemDrop::Sibling {
                before: if y_fraction < 0.5 { target } else { target + 1 },
                indent: 0,
            }
        };
        // Landing between a block's fences puts the item in the code.
        let before = drop.before();
        if code_blocks
            .iter()
            .any(|code| code.open < before && before <= code.close.unwrap_or(line_count))
        {
            return None;
        }
        self.drop_moves(block, drop).then_some(drop)
    }

    /// Whether dropping `block` at `drop` changes the text: it lands
    /// outside its own subtree, or at its own place with a new indent.
    fn drop_moves(&self, block: Range<usize>, drop: ItemDrop) -> bool {
        if let ItemDrop::Nest { under, .. } = drop
            && block.contains(&under)
        {
            return false;
        }
        let before = drop.before().min(self.content_end());
        if block.start < before && before < block.end {
            return false;
        }
        if before == block.start || before == block.end {
            return parse_prefix(self.line_text(block.start)).indent != drop.indent();
        }
        true
    }

    /// Drag to reorder: moves the list item at `line` with its children to
    /// `drop` (see [`Buffer::resolve_drop`]), re-indenting the moved lines so
    /// the item sits at the drop's indent and its children keep theirs
    /// relative to it. The caret keeps its place in the moved text. One undo
    /// step; false when nothing moves.
    pub fn move_list_item(&mut self, line: usize, drop: ItemDrop) -> bool {
        let Some(block) = self.list_block(line) else {
            return false;
        };
        if !self.drop_moves(block.clone(), drop) {
            return false;
        }
        let to = drop.before().min(self.content_end());
        let (first, last, order): (usize, usize, Vec<usize>) = if to < block.start {
            (
                to,
                block.end,
                block.clone().chain(to..block.start).collect(),
            )
        } else if to > block.end {
            (
                block.start,
                to,
                (block.end..to).chain(block.clone()).collect(),
            )
        } else {
            (block.start, block.end, block.clone().collect())
        };
        let base = parse_prefix(self.line_text(line)).indent;
        let indent = " ".repeat(drop.indent());
        let region = self.line_range(first).start..self.line_range(last - 1).end;
        let mut new = String::with_capacity(region.len() + block.len() * indent.len());
        // Per old line: where it starts in the new text, the leading bytes
        // it lost and the indent bytes that replace them.
        let mut starts = vec![(0, 0, 0); last - first];
        for (i, &l) in order.iter().enumerate() {
            if i > 0 {
                new.push('\n');
            }
            let text = self.line_text(l);
            let (cut, added) = if block.contains(&l) {
                (base.min(parse_prefix(text).indent), indent.len())
            } else {
                (0, 0)
            };
            starts[l - first] = (region.start + new.len(), cut, added);
            new.push_str(&indent[..added]);
            new.push_str(&text[cut..]);
        }
        let map = |offset: usize| {
            if !region.contains(&offset) && offset != region.end {
                return offset;
            }
            let l = self.line_of(offset);
            let (start, cut, added) = starts[l - first];
            let column = offset - self.line_range(l).start;
            if column >= cut {
                start + added + column - cut
            } else {
                start + column.min(added)
            }
        };
        let (anchor, head) = (map(self.anchor), map(self.head));
        self.transact(|b| b.edit(region, &new, EditKind::Other, Some((anchor, head))));
        true
    }

    // ---- undo -----------------------------------------------------------

    /// Ends the current undo group (the view calls this on pauses and clicks).
    /// Consecutive single-character inserts/deletes otherwise coalesce,
    /// breaking at whitespace after a word.
    pub fn break_undo_group(&mut self) {
        self.open_group = None;
    }
    /// Restores text and selection; false when there is nothing to undo.
    pub fn undo(&mut self) -> bool {
        let Some(group) = self.undo_stack.pop() else {
            return false;
        };
        for edit in group.edits.iter().rev() {
            self.text
                .replace_range(edit.start..edit.start + edit.inserted.len(), &edit.deleted);
        }
        self.after_history_change(group.before);
        self.redo_stack.push(group);
        true
    }
    pub fn redo(&mut self) -> bool {
        let Some(group) = self.redo_stack.pop() else {
            return false;
        };
        for edit in &group.edits {
            self.text
                .replace_range(edit.start..edit.start + edit.deleted.len(), &edit.inserted);
        }
        self.after_history_change(group.after);
        self.undo_stack.push(group);
        true
    }

    pub fn can_undo(&self) -> bool {
        !self.undo_stack.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        !self.redo_stack.is_empty()
    }

    // ---- lines ------------------------------------------------------------

    pub fn line_count(&self) -> usize {
        self.line_starts.len()
    }
    /// Byte range of line `line` without its trailing `\n`.
    pub fn line_range(&self, line: usize) -> Range<usize> {
        let Some(&start) = self.line_starts.get(line) else {
            return self.text.len()..self.text.len();
        };
        let end = self
            .line_starts
            .get(line + 1)
            .map_or(self.text.len(), |next| next - 1);
        start..end
    }
    pub fn line_of(&self, offset: usize) -> usize {
        self.line_starts
            .partition_point(|&start| start <= offset)
            .saturating_sub(1)
    }
    /// Text of line `line` without its trailing `\n`.
    pub fn line_text(&self, line: usize) -> &str {
        &self.text[self.line_range(line)]
    }

    // ---- IME / platform input (UTF-16 code units) -------------------------

    pub fn offset_to_utf16(&self, offset: usize) -> usize {
        let offset = self.snap(offset);
        self.text[..offset].chars().map(char::len_utf16).sum()
    }
    pub fn offset_from_utf16(&self, utf16: usize) -> usize {
        let mut units = 0;
        for (offset, c) in self.text.char_indices() {
            if units + c.len_utf16() > utf16 {
                return offset;
            }
            units += c.len_utf16();
        }
        self.text.len()
    }
    pub fn range_to_utf16(&self, range: &Range<usize>) -> Range<usize> {
        self.offset_to_utf16(range.start)..self.offset_to_utf16(range.end)
    }
    pub fn range_from_utf16(&self, range: &Range<usize>) -> Range<usize> {
        self.offset_from_utf16(range.start)..self.offset_from_utf16(range.end)
    }
    /// IME composition range (byte offsets), if any.
    pub fn marked_range(&self) -> Option<Range<usize>> {
        self.marked.clone()
    }
    /// Replaces `range` (or the marked range / selection) with `text` and marks it;
    /// `selected` is relative to `text` (byte offsets).
    pub fn replace_and_mark(
        &mut self,
        range: Option<Range<usize>>,
        text: &str,
        selected: Option<Range<usize>>,
    ) {
        // Beside an image the composition starts on a new line, in the
        // same undo step as that line.
        let opened = range.is_none() && self.leave_block();
        let range = range
            .map(|r| self.snap_range(r))
            .or_else(|| self.marked.clone())
            .unwrap_or_else(|| self.selection());
        let start = range.start;
        let clamp = |o: usize| start + floor_char_boundary(text, o.min(text.len()));
        let (anchor, head) = selected
            .map(|s| (clamp(s.start), clamp(s.end)))
            .unwrap_or((start + text.len(), start + text.len()));
        if opened {
            self.transaction = Some(true);
        }
        self.edit(range, text, EditKind::Compose, Some((anchor, head)));
        self.transaction = None;
        self.anchor = anchor;
        self.head = head;
        self.marked = (!text.is_empty()).then(|| start..start + text.len());
    }
    pub fn unmark(&mut self) {
        self.marked = None;
        self.open_group = None;
    }

    // ---- internals ------------------------------------------------------

    fn reindex_lines(&mut self) {
        self.line_starts.clear();
        self.line_starts.push(0);
        self.line_starts.extend(
            self.text
                .bytes()
                .enumerate()
                .filter(|&(_, b)| b == b'\n')
                .map(|(i, _)| i + 1),
        );
    }

    fn snap(&self, offset: usize) -> usize {
        floor_char_boundary(&self.text, offset.min(self.text.len()))
    }

    fn snap_range(&self, range: Range<usize>) -> Range<usize> {
        let start = self.snap(range.start);
        let end = self.snap(range.end).max(start);
        start..end
    }

    /// Lines touched by the selection; a selection ending at column 0 of a
    /// following line does not include that line.
    fn selected_lines(&self) -> Range<usize> {
        let selection = self.selection();
        let first = self.line_of(selection.start);
        let mut last = self.line_of(selection.end);
        if last > first && self.line_range(last).start == selection.end {
            last -= 1;
        }
        first..last + 1
    }

    fn word_left(&self, offset: usize) -> usize {
        let before = &self.text[..offset];
        let mut chars = before.char_indices().rev().peekable();
        while chars
            .peek()
            .is_some_and(|&(_, c)| char_class(c) != CharClass::Word)
        {
            chars.next();
        }
        let mut position = chars.peek().map_or(0, |&(i, c)| i + c.len_utf8());
        while let Some(&(i, c)) = chars.peek() {
            if char_class(c) != CharClass::Word {
                break;
            }
            position = i;
            chars.next();
        }
        position
    }

    fn word_right(&self, offset: usize) -> usize {
        let after = &self.text[offset..];
        let mut chars = after.char_indices().peekable();
        while chars
            .peek()
            .is_some_and(|&(_, c)| char_class(c) != CharClass::Word)
        {
            chars.next();
        }
        while chars
            .peek()
            .is_some_and(|&(_, c)| char_class(c) == CharClass::Word)
        {
            chars.next();
        }
        chars.peek().map_or(self.text.len(), |&(i, _)| offset + i)
    }

    /// `range` sits directly between two copies of `marker` (for `*`, not
    /// inside `**` unless it is `***`).
    fn wrapped_by(&self, range: Range<usize>, marker: &str) -> bool {
        let before = &self.text[..range.start];
        let after = &self.text[range.end..];
        if !before.ends_with(marker) || !after.starts_with(marker) {
            return false;
        }
        if marker == "*" {
            let double = before.ends_with("**") && after.starts_with("**");
            let triple = before.ends_with("***") && after.starts_with("***");
            return !double || triple;
        }
        true
    }

    /// The text of `range` itself starts and ends with `marker`.
    fn contains_wrapped(&self, range: Range<usize>, marker: &str) -> bool {
        let inner = &self.text[range];
        if !inner.starts_with(marker) || !inner.ends_with(marker) {
            return false;
        }
        if marker == "*" {
            let double = inner.starts_with("**") && inner.ends_with("**");
            let triple = inner.starts_with("***") && inner.ends_with("***");
            return !double || triple;
        }
        true
    }

    /// Runs `f` with every edit joining a single undo group.
    fn transact(&mut self, f: impl FnOnce(&mut Self)) {
        self.open_group = None;
        self.transaction = Some(false);
        f(self);
        self.transaction = None;
        self.open_group = None;
    }

    /// Applies non-overlapping edits (any order) as one undo group, mapping
    /// the selection through them.
    fn apply_edits(&mut self, mut edits: Vec<(Range<usize>, String)>) {
        if edits.is_empty() {
            return;
        }
        edits.sort_by_key(|(range, _)| range.start);
        let anchor = map_offset(self.anchor, &edits);
        let head = map_offset(self.head, &edits);
        self.transact(|buffer| {
            for (range, text) in edits.iter().rev() {
                buffer.edit(range.clone(), text, EditKind::Other, None);
            }
            let (anchor, head) = (buffer.snap_block(anchor), buffer.snap_block(head));
            buffer.anchor = anchor;
            buffer.head = head;
            if let Some(group) = buffer.undo_stack.last_mut() {
                group.after = (anchor, head);
            }
        });
    }

    fn can_merge(&self, kind: EditKind, range: &Range<usize>, text: &str) -> bool {
        let Some(open) = self.open_group else {
            return false;
        };
        if self.undo_stack.is_empty() || open.kind != kind {
            return false;
        }
        match kind {
            EditKind::Compose => true,
            EditKind::Insert => {
                let is_space = text.chars().all(char::is_whitespace);
                range.start == open.position && !(is_space && !open.last_was_space)
            }
            EditKind::DeleteBackward => range.end == open.position,
            EditKind::DeleteForward => range.start == open.position,
            EditKind::Other => false,
        }
    }

    /// The single mutation point: replaces `range` with `text`, records undo,
    /// bumps the version and places the selection (caret after the insert by default).
    fn edit(
        &mut self,
        range: Range<usize>,
        text: &str,
        kind: EditKind,
        selection: Option<(usize, usize)>,
    ) {
        if range.is_empty() && text.is_empty() {
            return;
        }
        let before = (self.anchor, self.head);
        let record = Edit {
            start: range.start,
            deleted: self.text[range.clone()].to_owned(),
            inserted: text.to_owned(),
        };
        let merge = match self.transaction {
            Some(started) => started,
            None => self.can_merge(kind, &range, text),
        };
        if let Some(started) = self.transaction.as_mut() {
            *started = true;
        }

        self.text.replace_range(range.clone(), text);
        self.reindex_lines();
        self.version += 1;
        self.redo_stack.clear();
        self.marked = None;
        let (anchor, head) = selection.unwrap_or_else(|| {
            let caret = range.start + text.len();
            (caret, caret)
        });
        self.anchor = anchor;
        self.head = head;

        match self.undo_stack.last_mut() {
            Some(group) if merge => {
                group.edits.push(record);
                group.after = (anchor, head);
            }
            _ => self.undo_stack.push(UndoGroup {
                edits: vec![record],
                before,
                after: (anchor, head),
            }),
        }

        self.open_group = match kind {
            EditKind::Other => None,
            EditKind::Insert => Some(OpenGroup {
                kind,
                position: range.start + text.len(),
                last_was_space: text.chars().all(char::is_whitespace),
            }),
            EditKind::DeleteBackward | EditKind::DeleteForward => Some(OpenGroup {
                kind,
                position: range.start,
                last_was_space: false,
            }),
            EditKind::Compose => Some(OpenGroup {
                kind,
                position: range.start + text.len(),
                last_was_space: false,
            }),
        };
    }

    fn after_history_change(&mut self, (anchor, head): (usize, usize)) {
        self.reindex_lines();
        self.version += 1;
        self.marked = None;
        self.open_group = None;
        self.anchor = self.snap_block(self.snap(anchor));
        self.head = self.snap_block(self.snap(head));
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum CharClass {
    Word,
    Space,
    Punct,
    Newline,
}

fn char_class(c: char) -> CharClass {
    if c == '\n' {
        CharClass::Newline
    } else if c.is_whitespace() {
        CharClass::Space
    } else if c.is_alphanumeric() || c == '_' {
        CharClass::Word
    } else {
        CharClass::Punct
    }
}

fn is_single_typed_char(text: &str) -> bool {
    let mut chars = text.chars();
    matches!((chars.next(), chars.next()), (Some(c), None) if c != '\n')
}

fn floor_char_boundary(text: &str, mut offset: usize) -> usize {
    while !text.is_char_boundary(offset) {
        offset -= 1;
    }
    offset
}

fn common_prefix(a: &str, b: &str) -> usize {
    a.char_indices()
        .zip(b.chars())
        .find(|&((_, x), y)| x != y)
        .map_or(a.len().min(b.len()), |((i, _), _)| i)
}

fn common_suffix(a: &str, b: &str) -> usize {
    a.chars()
        .rev()
        .zip(b.chars().rev())
        .take_while(|(x, y)| x == y)
        .map(|(x, _)| x.len_utf8())
        .sum()
}

/// Maps `offset` through sorted, non-overlapping edits. Insertions at the
/// offset push it forward; an offset inside a replaced range is clamped into
/// the replacement.
fn map_offset(offset: usize, edits: &[(Range<usize>, String)]) -> usize {
    let mut delta: isize = 0;
    for (range, text) in edits {
        if offset < range.start {
            break;
        }
        if range.is_empty() || offset >= range.end {
            delta += text.len() as isize - range.len() as isize;
        } else {
            let inside = (offset - range.start).min(text.len());
            return (range.start as isize + delta) as usize + inside;
        }
    }
    (offset as isize + delta) as usize
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum PrefixKind {
    None,
    Heading(u8),
    Bullet,
    Ordered,
    Task,
    Quote,
}

/// The block marker at the start of a line: `indent` bytes of leading
/// whitespace followed by `len` bytes of marker.
#[derive(Clone, Copy, Debug)]
struct Prefix {
    indent: usize,
    len: usize,
    kind: PrefixKind,
}

fn parse_prefix(line: &str) -> Prefix {
    let indent = line.len() - line.trim_start_matches([' ', '\t']).len();
    let rest = &line[indent..];
    let bytes = rest.as_bytes();
    let none = Prefix {
        indent,
        len: 0,
        kind: PrefixKind::None,
    };
    let (len, kind) = if let Some(level) = heading_level(rest) {
        (level as usize + 1, PrefixKind::Heading(level))
    } else if matches!(bytes.first(), Some(b'-' | b'*' | b'+')) && bytes.get(1) == Some(&b' ') {
        let task = bytes.len() >= 5
            && bytes[2] == b'['
            && matches!(bytes[3], b' ' | b'x' | b'X')
            && bytes[4] == b']'
            && matches!(bytes.get(5), None | Some(b' '));
        if task {
            (if bytes.len() > 5 { 6 } else { 5 }, PrefixKind::Task)
        } else {
            (2, PrefixKind::Bullet)
        }
    } else if bytes.first() == Some(&b'>') {
        (
            if bytes.get(1) == Some(&b' ') { 2 } else { 1 },
            PrefixKind::Quote,
        )
    } else {
        let digits = bytes.iter().take_while(|b| b.is_ascii_digit()).count();
        if (1..=9).contains(&digits)
            && matches!(bytes.get(digits), Some(b'.' | b')'))
            && bytes.get(digits + 1) == Some(&b' ')
        {
            (digits + 2, PrefixKind::Ordered)
        } else {
            return none;
        }
    };
    Prefix { indent, len, kind }
}

fn heading_level(rest: &str) -> Option<u8> {
    let hashes = rest.bytes().take_while(|&b| b == b'#').count();
    ((1..=6).contains(&hashes) && rest.as_bytes().get(hashes) == Some(&b' '))
        .then_some(hashes as u8)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Builds a buffer from text with `|` marking the caret, or `«` `»`
    /// marking anchor and head of a selection.
    fn buf(spec: &str) -> Buffer {
        let mut text = String::new();
        let (mut caret, mut open, mut close) = (None, None, None);
        for c in spec.chars() {
            match c {
                '|' => caret = Some(text.len()),
                '«' => open = Some(text.len()),
                '»' => close = Some(text.len()),
                c => text.push(c),
            }
        }
        let mut b = Buffer::new(&text);
        match (caret, open, close) {
            (Some(c), _, _) => b.set_selection(c, c),
            (None, Some(a), Some(h)) => b.set_selection(a, h),
            _ => b.set_selection(text.len(), text.len()),
        }
        b
    }

    /// Renders the buffer back into the `buf` notation.
    fn show(b: &Buffer) -> String {
        let mut out = b.text().to_owned();
        let sel = b.selection();
        if sel.is_empty() {
            out.insert(b.cursor(), '|');
        } else {
            out.insert(sel.end, '»');
            out.insert(sel.start, '«');
        }
        out
    }

    fn type_text(b: &mut Buffer, text: &str) {
        for c in text.chars() {
            b.insert(&c.to_string());
        }
    }

    // ---- formatting bar commands ----

    #[test]
    fn link_wraps_the_selection_with_the_caret_in_the_url() {
        let mut b = buf("see «docs» here");
        b.insert_link();
        assert_eq!(show(&b), "see [docs](|) here");
        b.undo();
        assert_eq!(b.text(), "see docs here");

        let mut b = buf("wo|rd");
        b.insert_link();
        assert_eq!(show(&b), "[word](|)");

        let mut b = buf("a | b");
        b.insert_link();
        assert_eq!(show(&b), "a [](|) b");

        // A selected url goes in the parentheses; the caret goes to the label.
        let mut b = buf("«https://x.y/z»");
        b.insert_link();
        assert_eq!(show(&b), "[|](https://x.y/z)");
    }

    #[test]
    fn code_block_wraps_lines_and_unwraps_them() {
        let mut b = buf("intro\n«a\nb»\nend");
        b.toggle_code_block();
        assert_eq!(show(&b), "intro\n```\n«a\nb»\n```\nend");
        b.toggle_code_block();
        assert_eq!(show(&b), "intro\n«a\nb»\nend");
        b.undo();
        b.undo();
        assert_eq!(b.text(), "intro\na\nb\nend");

        let mut b = buf("x\n|");
        b.toggle_code_block();
        assert_eq!(show(&b), "x\n```\n|\n```");
        b.undo();
        assert_eq!(b.text(), "x\n");
    }

    #[test]
    fn code_block_keeps_a_selection_ending_at_the_next_line() {
        let mut b = buf("«a\nb\n»c");
        b.toggle_code_block();
        assert_eq!(show(&b), "```\n«a\nb\n```\n»c");
        b.undo();
        assert_eq!(show(&b), "«a\nb\n»c");
    }

    #[test]
    fn code_block_between_two_blocks_wraps_instead_of_merging_them() {
        let mut b = buf("```\nx\n```\n|y\n```\nz\n```");
        b.toggle_code_block();
        assert_eq!(b.text(), "```\nx\n```\n```\ny\n```\n```\nz\n```");
    }

    #[test]
    fn quote_toggles_on_selected_lines() {
        let mut b = buf("«a\nb»");
        b.toggle_block(BlockCommand::Quote);
        assert_eq!(b.text(), "> a\n> b");
        b.toggle_block(BlockCommand::Quote);
        assert_eq!(b.text(), "a\nb");
    }

    #[test]
    fn clear_heading_turns_headings_into_body_text() {
        let mut b = buf("«## Title\n- item\n# Top»");
        b.clear_heading();
        assert_eq!(b.text(), "Title\n- item\nTop");
        b.undo();
        assert_eq!(b.text(), "## Title\n- item\n# Top");
    }

    #[test]
    fn insert_line_puts_an_image_on_its_own_line() {
        let mut b = buf("text|");
        b.insert_line("![](n.assets/a.png)");
        assert_eq!(show(&b), "text\n![](n.assets/a.png)\n|");
        b.undo();
        assert_eq!(show(&b), "text|");

        // An empty line is reused, and an existing next line is kept.
        let mut b = buf("a\n|\nb");
        b.insert_line("![](x.png)");
        assert_eq!(show(&b), "a\n![](x.png)\n|b");

        // Mid-line: the image goes after the line, the text is not split.
        let mut b = buf("ab|cd\nnext");
        b.insert_line("![](x.png)");
        assert_eq!(show(&b), "abcd\n![](x.png)\n|next");
    }

    // ---- image lines: one unit for the caret and for edits ----
    /// [`buf`] where `a.png` is drawn as a picture.
    fn img(spec: &str) -> Buffer {
        let mut b = buf(spec);
        b.set_shown_images(HashSet::from(["a.png".to_owned()]));
        b
    }

    #[test]
    fn a_reference_to_a_missing_file_edits_as_text() {
        // `b.png` is not drawn (missing file, typo): its path can be fixed.
        let mut b = img("![](b.pn|g)\nnext");
        b.move_left(false);
        assert_eq!(show(&b), "![](b.p|ng)\nnext");
        b.backspace();
        type_text(&mut b, "x");
        assert_eq!(show(&b), "![](b.x|ng)\nnext");
        b.move_to(b.text().find(')').unwrap() + 1, false);
        b.delete_forward();
        assert_eq!(show(&b), "![](b.xng)|next");
    }

    #[test]
    fn arrows_step_over_an_image_line_as_one_unit() {
        let mut b = img("ab\n|![](a.png){width=300}\ncd");
        b.move_right(false);
        assert_eq!(show(&b), "ab\n![](a.png){width=300}|\ncd");
        b.move_right(false);
        assert_eq!(show(&b), "ab\n![](a.png){width=300}\n|cd");
        b.move_left(false);
        assert_eq!(show(&b), "ab\n![](a.png){width=300}|\ncd");
        b.move_left(false);
        assert_eq!(show(&b), "ab\n|![](a.png){width=300}\ncd");
        b.move_left(false);
        assert_eq!(show(&b), "ab|\n![](a.png){width=300}\ncd");
        b.move_right(true);
        b.move_right(true);
        assert_eq!(show(&b), "ab«\n![](a.png){width=300}»\ncd");
    }

    #[test]
    fn word_motion_treats_an_image_line_as_one_word() {
        let mut b = img("ab|\n![](a.png)\ncd");
        b.move_word_right(false);
        assert_eq!(show(&b), "ab\n|![](a.png)\ncd");
        b.move_word_right(false);
        assert_eq!(show(&b), "ab\n![](a.png)|\ncd");
        b.move_word_right(false);
        assert_eq!(show(&b), "ab\n![](a.png)\ncd|");
        let mut b = img("ab\n![](a.png)\n|cd");
        b.move_word_left(false);
        assert_eq!(show(&b), "ab\n![](a.png)|\ncd");
        b.move_word_left(false);
        assert_eq!(show(&b), "ab\n|![](a.png)\ncd");
    }

    #[test]
    fn the_caret_never_lands_inside_an_image_source() {
        let mut b = img("![](a.png){width=300}");
        b.move_to(3, false);
        assert_eq!(b.cursor(), 0);
        b.move_to(18, false);
        assert_eq!(b.cursor(), b.len());
        b.set_selection(2, 19);
        assert_eq!(b.selection(), 0..b.len());
        // A missing piece of the reference is ordinary text.
        let mut b = img("![](a.png");
        b.move_to(3, false);
        assert_eq!(b.cursor(), 3);
    }

    #[test]
    fn backspace_deletes_a_whole_image_line_from_its_edges() {
        let cases = [
            ("ab\n![](a.png)|\ncd", "ab|\ncd"),
            ("ab\n|![](a.png)\ncd", "ab|\ncd"),
            ("![](a.png)\n|cd", "|cd"),
            ("![](a.png)|", "|"),
            // Empty lines around it go away first.
            ("\n|![](a.png)", "|![](a.png)"),
            ("![](a.png)\n|", "![](a.png)|"),
            ("|![](a.png)", "|![](a.png)"),
        ];
        for (before, after) in cases {
            let mut b = img(before);
            b.backspace();
            assert_eq!(show(&b), after, "from {before:?}");
        }
        let mut b = img("ab\n![](a.png)|\ncd");
        b.delete_word_backward();
        assert_eq!(show(&b), "ab|\ncd", "⌥⌫");
        let mut b = img("ab\n![](a.png)|\ncd");
        b.delete_to_line_start();
        assert_eq!(show(&b), "ab|\ncd", "⌘⌫");
        b.undo();
        assert_eq!(b.text(), "ab\n![](a.png)\ncd");
    }

    #[test]
    fn delete_forward_deletes_a_whole_image_line_from_its_edges() {
        let cases = [
            ("ab\n|![](a.png)\ncd", "ab\n|cd"),
            ("ab\n![](a.png)|\ncd", "ab|\ncd"),
            ("ab|\n![](a.png)", "ab|"),
            ("|![](a.png)", "|"),
            ("![](a.png)|\n\ncd", "![](a.png)|\ncd"),
            ("|\n![](a.png)", "|![](a.png)"),
            ("![](a.png)|", "![](a.png)|"),
        ];
        for (before, after) in cases {
            let mut b = img(before);
            b.delete_forward();
            assert_eq!(show(&b), after, "from {before:?}");
        }
    }

    #[test]
    fn typing_on_an_image_line_opens_a_line_beside_it() {
        let mut b = img("ab\n![](a.png)|\ncd");
        type_text(&mut b, "xy");
        assert_eq!(show(&b), "ab\n![](a.png)\nxy|\ncd");
        b.undo();
        b.undo();
        assert_eq!(b.text(), "ab\n![](a.png)\ncd");

        let mut b = img("|![](a.png)");
        type_text(&mut b, "x");
        assert_eq!(show(&b), "x|\n![](a.png)");
        b.undo();
        assert_eq!(b.text(), "![](a.png)", "one undo step");

        let mut b = img("![](a.png)|");
        b.newline();
        assert_eq!(show(&b), "![](a.png)\n|");
        let mut b = img("|![](a.png)");
        b.newline();
        assert_eq!(show(&b), "\n|![](a.png)");

        let mut b = img("![](a.png)|");
        b.indent();
        assert_eq!(show(&b), "![](a.png)|", "Tab leaves the source alone");

        let mut b = img("![](a.png)|");
        b.replace_and_mark(None, "か", None);
        assert_eq!(show(&b), "![](a.png)\nか|");
        assert_eq!(b.marked_range(), Some(11..14));
        b.replace_and_mark(None, "かな", None);
        b.unmark();
        assert_eq!(show(&b), "![](a.png)\nかな|");
        b.undo();
        assert_eq!(
            show(&b),
            "![](a.png)|",
            "the composition and its line: one step"
        );
    }

    // ---- drag to reorder ----

    #[test]
    fn list_block_includes_nested_children() {
        let b = buf("- a\n  - a1\n    - a2\n- b\n\n- c\npara");
        assert_eq!(b.list_block(0), Some(0..3));
        assert_eq!(b.list_block(1), Some(1..3));
        assert_eq!(b.list_block(3), Some(3..4), "a blank line ends the item");
        assert_eq!(b.list_block(5), Some(5..6));
        assert_eq!(b.list_block(6), None, "not a list item");
    }

    use ItemDrop::{Nest, Sibling};

    #[test]
    fn move_list_item_carries_children_in_one_undo_step() {
        let mut b = buf("- [ ] a\n  - [ ] a1\n- [ ] b\n- [ ] c|");
        assert!(b.move_list_item(
            0,
            Sibling {
                before: 4,
                indent: 0
            }
        ));
        assert_eq!(show(&b), "- [ ] b\n- [ ] c|\n- [ ] a\n  - [ ] a1");
        b.undo();
        assert_eq!(show(&b), "- [ ] a\n  - [ ] a1\n- [ ] b\n- [ ] c|");

        // Upwards, with the caret inside the moved item.
        let mut b = buf("- a\n- b\n- c|\n  - c1");
        assert!(b.move_list_item(
            2,
            Sibling {
                before: 0,
                indent: 0
            }
        ));
        assert_eq!(show(&b), "- c|\n  - c1\n- a\n- b");

        // Moving onto itself or into its own children does nothing.
        let mut b = buf("- a\n  - a1\n- b");
        for before in 0..3 {
            assert!(!b.move_list_item(0, Sibling { before, indent: 0 }));
        }
        assert!(!b.move_list_item(
            0,
            Nest {
                under: 1,
                indent: 4
            }
        ));
        assert!(
            !b.move_list_item(
                3,
                Sibling {
                    before: 0,
                    indent: 0
                }
            ),
            "not a list item"
        );
        assert_eq!(b.text(), "- a\n  - a1\n- b");
        assert!(!b.can_undo());

        // Lines outside the moved region keep the caret.
        let mut b = buf("intro|\n- a\n- b\n- c");
        assert!(b.move_list_item(
            3,
            Sibling {
                before: 1,
                indent: 0
            }
        ));
        assert_eq!(show(&b), "intro|\n- c\n- a\n- b");
    }

    #[test]
    fn moving_an_item_to_the_end_keeps_the_trailing_newline() {
        let mut b = buf("- a\n- b\n|");
        assert!(b.move_list_item(
            0,
            Sibling {
                before: 3,
                indent: 0
            }
        ));
        assert_eq!(b.text(), "- b\n- a\n");
        let mut b = buf("- a\n- b\n\n\n|");
        assert!(b.move_list_item(
            0,
            Sibling {
                before: 5,
                indent: 0
            }
        ));
        assert_eq!(b.text(), "- b\n- a\n\n\n");
        // Already last: nothing moves.
        let mut b = buf("- a\n- b\n|");
        assert!(!b.move_list_item(
            1,
            Sibling {
                before: 3,
                indent: 0
            }
        ));
    }

    #[test]
    fn nesting_reindents_the_item_and_its_children() {
        let mut b = buf("- a\n- b|\n  - b1\n- c");
        // Under `c`: its first child, one level deeper, `b1` still below `b`.
        assert!(b.move_list_item(
            1,
            Nest {
                under: 3,
                indent: 2
            }
        ));
        assert_eq!(show(&b), "- a\n- c\n  - b|\n    - b1");
        b.undo();
        assert_eq!(show(&b), "- a\n- b|\n  - b1\n- c");
        // In place: `b` becomes `a`'s child and takes `b1` along.
        assert!(b.move_list_item(
            1,
            Nest {
                under: 0,
                indent: 2
            }
        ));
        assert_eq!(show(&b), "- a\n  - b|\n    - b1\n- c");
        // Back out to the top level as a sibling.
        assert!(b.move_list_item(
            1,
            Sibling {
                before: 3,
                indent: 0
            }
        ));
        assert_eq!(show(&b), "- a\n- b|\n  - b1\n- c");

        // A caret inside the removed indent stays at the line start.
        let mut b = buf("- a\n|  - b");
        assert!(b.move_list_item(
            1,
            Sibling {
                before: 2,
                indent: 0
            }
        ));
        assert_eq!(show(&b), "- a\n|- b");
    }

    #[test]
    fn resolve_drop_picks_nest_or_sibling_by_thirds_and_x() {
        let b = buf("- a\n  - a1\n- b\n- c\n\npara");
        let drop = |dragged, target, y, x| b.resolve_drop(dragged, target, y, x, &[]);
        // `a` has a child: nesting lands at the child's indent.
        assert_eq!(
            drop(3, 0, 0.1, false),
            Some(Sibling {
                before: 0,
                indent: 0
            })
        );
        assert_eq!(
            drop(3, 0, 0.1, true),
            Some(Sibling {
                before: 0,
                indent: 0
            }),
            "top third ignores x"
        );
        assert_eq!(
            drop(3, 0, 1. / 3., false),
            Some(Nest {
                under: 0,
                indent: 2
            })
        );
        assert_eq!(
            drop(3, 0, 0.5, false),
            Some(Nest {
                under: 0,
                indent: 2
            })
        );
        assert_eq!(
            drop(3, 0, 2. / 3., false),
            Some(Nest {
                under: 0,
                indent: 2
            })
        );
        // The gap below a parent is above its first child: that child's sibling.
        assert_eq!(
            drop(3, 0, 0.9, false),
            Some(Sibling {
                before: 1,
                indent: 2
            })
        );
        assert_eq!(
            drop(3, 0, 0.9, true),
            Some(Nest {
                under: 0,
                indent: 2
            }),
            "x past the text nests"
        );
        // A leaf: nesting goes one level (2 spaces) deeper.
        assert_eq!(
            drop(3, 1, 0.1, false),
            Some(Sibling {
                before: 1,
                indent: 2
            })
        );
        assert_eq!(
            drop(3, 1, 0.5, false),
            Some(Nest {
                under: 1,
                indent: 4
            })
        );
        assert_eq!(
            drop(3, 1, 0.9, false),
            Some(Sibling {
                before: 2,
                indent: 2
            })
        );
        // Right above itself: only a change of level moves it.
        assert_eq!(drop(3, 2, 0.9, false), None);
        assert_eq!(
            drop(3, 2, 0.5, false),
            Some(Nest {
                under: 2,
                indent: 2
            })
        );
        assert_eq!(
            drop(3, 2, 0.1, false),
            Some(Sibling {
                before: 2,
                indent: 0
            })
        );
        // Over itself, its own subtree, or the blank line right after it.
        assert_eq!(drop(3, 3, 0.5, false), None);
        assert_eq!(drop(0, 1, 0.5, false), None);
        assert_eq!(drop(0, 0, 0.9, true), None);
        assert_eq!(drop(3, 4, 0.2, false), None);
        // Other lines: before or after them, at the top level.
        assert_eq!(
            drop(3, 5, 0.2, false),
            Some(Sibling {
                before: 5,
                indent: 0
            })
        );
        assert_eq!(
            drop(3, 5, 0.8, true),
            Some(Sibling {
                before: 6,
                indent: 0
            })
        );
        // Below the text: after the last non-blank line.
        assert_eq!(
            drop(0, 9, 0., false),
            Some(Sibling {
                before: 6,
                indent: 0
            })
        );
        assert_eq!(
            drop(0, 3, 0.5, false),
            Some(Nest {
                under: 3,
                indent: 2
            })
        );
        // Only list items drag.
        assert_eq!(drop(5, 0, 0.5, false), None);
    }

    #[test]
    fn set_image_width_rewrites_only_the_suffix() {
        let mut b = buf("a|\n![](x.png)\n![](y.png){width=90}");
        assert!(b.set_image_width(1, 240));
        assert_eq!(show(&b), "a|\n![](x.png){width=240}\n![](y.png){width=90}");
        assert!(b.set_image_width(2, 120));
        assert_eq!(b.line_text(2), "![](y.png){width=120}");
        assert!(!b.set_image_width(2, 120), "unchanged");
        assert!(!b.set_image_width(0, 120), "not an image");
        b.undo();
        assert_eq!(b.line_text(2), "![](y.png){width=90}");
    }

    #[test]
    fn drops_never_land_inside_a_code_block() {
        let b = buf("- a\n```\n- x\n1. y\n```\n- b");
        let blocks = margin_markdown::code_blocks(&margin_markdown::parse_document(b.text()));
        let drop = |target, y, x| b.resolve_drop(5, target, y, x, &blocks);
        assert_eq!(drop(2, 0.5, false), None, "a code line is not an item");
        assert_eq!(drop(3, 0.9, true), None);
        assert_eq!(drop(1, 0.1, false), None, "the opening fence");
        assert_eq!(drop(4, 0.9, false), None, "the closing fence");
        // Below `a`: the gap before the opening fence is outside the code.
        assert_eq!(
            drop(0, 0.9, false),
            Some(Sibling {
                before: 1,
                indent: 0
            })
        );
        assert_eq!(
            b.resolve_drop(2, 0, 0.1, false, &blocks),
            None,
            "code is not dragged"
        );

        // An unclosed fence runs to the end: nothing lands after it.
        let b = buf("- a\n- b\n```\n- x");
        let blocks = margin_markdown::code_blocks(&margin_markdown::parse_document(b.text()));
        assert_eq!(b.resolve_drop(0, 9, 0., false, &blocks), None);
    }

    #[test]
    fn resolved_drops_apply_where_they_point() {
        let mut b = buf("- a\n  - a1\n- b\n- c|");
        let drop = b
            .resolve_drop(3, 1, 0.5, false, &[])
            .expect("a1 takes a child");
        assert!(b.move_list_item(3, drop));
        assert_eq!(show(&b), "- a\n  - a1\n    - c|\n- b");
        let drop = b.resolve_drop(3, 0, 0.9, false, &[]).expect("above a1");
        assert!(b.move_list_item(3, drop));
        assert_eq!(show(&b), "- a\n  - b\n  - a1\n    - c|");
    }

    // ---- basics ----

    #[test]
    fn new_buffer_has_caret_at_start() {
        let b = Buffer::new("hello");
        assert_eq!(b.cursor(), 0);
        assert_eq!(b.selection(), 0..0);
        assert_eq!(b.text(), "hello");
    }

    #[test]
    fn default_buffer_is_empty_with_one_line() {
        let b = Buffer::default();
        assert_eq!(b.text(), "");
        assert_eq!(b.line_count(), 1);
        assert_eq!(b.line_range(0), 0..0);
    }

    #[test]
    fn set_text_moves_caret_to_end_and_clears_history() {
        let mut b = Buffer::new("a");
        b.move_doc_end(false);
        b.insert("b");
        b.set_text("xyz");
        assert_eq!(show(&b), "xyz|");
        assert!(!b.undo());
    }

    #[test]
    fn version_increments_on_every_change_only() {
        let mut b = Buffer::new("ab");
        let v0 = b.version();
        b.move_right(false);
        assert_eq!(b.version(), v0);
        b.insert("x");
        let v1 = b.version();
        assert!(v1 > v0);
        b.undo();
        assert!(b.version() > v1);
        let v2 = b.version();
        b.set_text("q");
        assert!(b.version() > v2);
    }

    #[test]
    fn empty_edit_is_a_noop() {
        let mut b = Buffer::new("ab");
        let v = b.version();
        b.insert("");
        assert_eq!(b.version(), v);
        assert!(!b.undo());
    }

    // ---- selection ----

    #[test]
    fn set_selection_clamps_and_snaps_to_char_boundaries() {
        let mut b = Buffer::new("é!");
        b.set_selection(1, 99);
        assert_eq!(b.anchor(), 0);
        assert_eq!(b.cursor(), 3);
    }

    #[test]
    fn selection_is_ordered_and_selected_text_matches() {
        let mut b = Buffer::new("hello world");
        b.set_selection(8, 2);
        assert_eq!(b.selection(), 2..8);
        assert_eq!(b.selected_text(), "llo wo");
        assert_eq!(b.cursor(), 2);
        assert_eq!(b.anchor(), 8);
    }

    #[test]
    fn move_to_with_extend_keeps_anchor() {
        let mut b = buf("ab|cd");
        b.move_to(4, true);
        assert_eq!(show(&b), "ab«cd»");
        b.move_to(0, false);
        assert_eq!(show(&b), "|abcd");
    }

    #[test]
    fn select_all_selects_everything() {
        let mut b = buf("a|b\nc");
        b.select_all();
        assert_eq!(b.selection(), 0..4);
    }

    #[test]
    fn word_range_at_selects_word() {
        let b = Buffer::new("hello brave world");
        assert_eq!(b.word_range_at(8), 6..11);
        assert_eq!(b.word_range_at(6), 6..11);
    }

    #[test]
    fn word_range_at_word_end_selects_word_before() {
        let b = Buffer::new("hello");
        assert_eq!(b.word_range_at(5), 0..5);
    }

    #[test]
    fn word_range_at_whitespace_selects_run() {
        let b = Buffer::new("a   b");
        assert_eq!(b.word_range_at(2), 1..4);
    }

    #[test]
    fn word_range_at_punctuation_selects_run() {
        let b = Buffer::new("x --> y");
        assert_eq!(b.word_range_at(3), 2..5);
    }

    #[test]
    fn word_range_at_empty_line_is_empty() {
        let b = Buffer::new("a\n\nb");
        assert_eq!(b.word_range_at(2), 2..2);
    }

    #[test]
    fn word_range_does_not_cross_lines() {
        let b = Buffer::new("foo\nbar");
        assert_eq!(b.word_range_at(4), 4..7);
        assert_eq!(b.word_range_at(3), 0..3);
    }

    #[test]
    fn word_range_handles_unicode_words() {
        let b = Buffer::new("über café");
        assert_eq!(b.word_range_at(1), 0..5);
    }

    // ---- horizontal motion ----

    #[test]
    fn move_left_right_by_char() {
        let mut b = buf("ab|c");
        b.move_left(false);
        assert_eq!(show(&b), "a|bc");
        b.move_right(false);
        b.move_right(false);
        assert_eq!(show(&b), "abc|");
        b.move_right(false);
        assert_eq!(show(&b), "abc|");
    }

    #[test]
    fn move_left_at_start_stays() {
        let mut b = buf("|abc");
        b.move_left(false);
        assert_eq!(show(&b), "|abc");
    }

    #[test]
    fn move_left_collapses_selection_to_start() {
        let mut b = buf("a«bc»d");
        b.move_left(false);
        assert_eq!(show(&b), "a|bcd");
    }

    #[test]
    fn move_right_collapses_selection_to_end() {
        let mut b = buf("a«bc»d");
        b.move_right(false);
        assert_eq!(show(&b), "abc|d");
    }

    #[test]
    fn shift_motion_extends_selection() {
        let mut b = buf("ab|cd");
        b.move_right(true);
        b.move_right(true);
        assert_eq!(show(&b), "ab«cd»");
        b.move_left(true);
        assert_eq!(show(&b), "ab«c»d");
    }

    #[test]
    fn move_by_grapheme_over_emoji_and_combining_marks() {
        let mut b = Buffer::new("👍🏽e\u{301}x");
        b.move_right(false);
        assert_eq!(b.cursor(), "👍🏽".len());
        b.move_right(false);
        assert_eq!(b.cursor(), "👍🏽e\u{301}".len());
        b.move_left(false);
        b.move_left(false);
        assert_eq!(b.cursor(), 0);
    }

    #[test]
    fn move_right_crosses_newline() {
        let mut b = buf("a|\nb");
        b.move_right(false);
        assert_eq!(show(&b), "a\n|b");
    }

    #[test]
    fn word_right_skips_to_end_of_next_word() {
        let mut b = buf("|hello world");
        b.move_word_right(false);
        assert_eq!(show(&b), "hello| world");
        b.move_word_right(false);
        assert_eq!(show(&b), "hello world|");
    }

    #[test]
    fn word_right_skips_punctuation_and_newlines() {
        let mut b = buf("foo|, (bar)\nbaz");
        b.move_word_right(false);
        assert_eq!(show(&b), "foo, (bar|)\nbaz");
        b.move_word_right(false);
        assert_eq!(show(&b), "foo, (bar)\nbaz|");
    }

    #[test]
    fn word_left_skips_to_start_of_previous_word() {
        let mut b = buf("hello world|");
        b.move_word_left(false);
        assert_eq!(show(&b), "hello |world");
        b.move_word_left(false);
        assert_eq!(show(&b), "|hello world");
        b.move_word_left(false);
        assert_eq!(show(&b), "|hello world");
    }

    #[test]
    fn word_left_from_inside_word_goes_to_its_start() {
        let mut b = buf("one tw|o");
        b.move_word_left(false);
        assert_eq!(show(&b), "one |two");
    }

    #[test]
    fn word_left_skips_punctuation() {
        let mut b = buf("a.b -- |c");
        b.move_word_left(false);
        assert_eq!(show(&b), "a.|b -- c");
    }

    #[test]
    fn word_motion_extends_selection() {
        let mut b = buf("|ab cd");
        b.move_word_right(true);
        assert_eq!(show(&b), "«ab» cd");
    }

    #[test]
    fn line_start_and_end_are_logical() {
        let mut b = buf("one\ntw|o\nthree");
        b.move_line_start(false);
        assert_eq!(show(&b), "one\n|two\nthree");
        b.move_line_end(false);
        assert_eq!(show(&b), "one\ntwo|\nthree");
    }

    #[test]
    fn line_end_with_extend_selects() {
        let mut b = buf("a|bc\nd");
        b.move_line_end(true);
        assert_eq!(show(&b), "a«bc»\nd");
    }

    #[test]
    fn doc_start_and_end() {
        let mut b = buf("a\nb|\nc");
        b.move_doc_end(false);
        assert_eq!(show(&b), "a\nb\nc|");
        b.move_doc_start(true);
        assert_eq!(b.selection(), 0..5);
        assert_eq!(b.cursor(), 0);
    }

    // ---- editing ----

    #[test]
    fn insert_replaces_selection() {
        let mut b = buf("a«bc»d");
        b.insert("X");
        assert_eq!(show(&b), "aX|d");
    }

    #[test]
    fn insert_multiline_text_updates_lines() {
        let mut b = buf("ab|");
        b.insert("1\n2\n3");
        assert_eq!(b.line_count(), 3);
        assert_eq!(b.line_text(2), "3");
        assert_eq!(show(&b), "ab1\n2\n3|");
    }

    #[test]
    fn replace_range_places_caret_after_insert() {
        let mut b = buf("|hello");
        b.replace_range(1..3, "EY");
        assert_eq!(show(&b), "hEY|lo");
    }

    #[test]
    fn replace_range_clamps_out_of_bounds() {
        let mut b = Buffer::new("ab");
        b.replace_range(1..10, "Z");
        assert_eq!(b.text(), "aZ");
    }

    #[test]
    fn backspace_deletes_previous_grapheme() {
        let mut b = Buffer::new("a👍🏽");
        b.move_doc_end(false);
        b.backspace();
        assert_eq!(show(&b), "a|");
        b.backspace();
        b.backspace();
        assert_eq!(show(&b), "|");
    }

    #[test]
    fn backspace_deletes_selection() {
        let mut b = buf("a«bc»d");
        b.backspace();
        assert_eq!(show(&b), "a|d");
    }

    #[test]
    fn backspace_joins_lines() {
        let mut b = buf("a\n|b");
        b.backspace();
        assert_eq!(show(&b), "a|b");
        assert_eq!(b.line_count(), 1);
    }

    #[test]
    fn delete_forward_deletes_next_grapheme() {
        let mut b = buf("a|e\u{301}b");
        b.delete_forward();
        assert_eq!(show(&b), "a|b");
        b.move_doc_end(false);
        b.delete_forward();
        assert_eq!(show(&b), "ab|");
    }

    #[test]
    fn delete_forward_deletes_selection() {
        let mut b = buf("«ab»c");
        b.delete_forward();
        assert_eq!(show(&b), "|c");
    }

    #[test]
    fn delete_word_backward_removes_word_and_space() {
        let mut b = buf("hello world|");
        b.delete_word_backward();
        assert_eq!(show(&b), "hello |");
        b.delete_word_backward();
        assert_eq!(show(&b), "|");
    }

    #[test]
    fn delete_word_backward_with_selection_deletes_selection() {
        let mut b = buf("a «bc» d");
        b.delete_word_backward();
        assert_eq!(show(&b), "a | d");
    }

    #[test]
    fn delete_to_line_start_removes_line_prefix() {
        let mut b = buf("keep\nremove th|is");
        b.delete_to_line_start();
        assert_eq!(show(&b), "keep\n|is");
    }

    #[test]
    fn delete_to_line_start_at_column_zero_joins_lines() {
        let mut b = buf("a\n|b");
        b.delete_to_line_start();
        assert_eq!(show(&b), "a|b");
    }

    // ---- lines ----

    #[test]
    fn line_ranges_exclude_newlines() {
        let b = Buffer::new("ab\n\ncde\n");
        assert_eq!(b.line_count(), 4);
        assert_eq!(b.line_range(0), 0..2);
        assert_eq!(b.line_range(1), 3..3);
        assert_eq!(b.line_range(2), 4..7);
        assert_eq!(b.line_range(3), 8..8);
        assert_eq!(b.line_range(9), 8..8);
    }

    #[test]
    fn line_of_maps_offsets_including_newline_position() {
        let b = Buffer::new("ab\ncd");
        assert_eq!(b.line_of(0), 0);
        assert_eq!(b.line_of(2), 0);
        assert_eq!(b.line_of(3), 1);
        assert_eq!(b.line_of(5), 1);
        assert_eq!(b.line_of(100), 1);
    }

    #[test]
    fn line_index_stays_correct_after_edits() {
        let mut b = buf("a\nb|\nc");
        b.insert("\nx");
        assert_eq!(b.line_count(), 4);
        assert_eq!(b.line_text(2), "x");
        b.undo();
        assert_eq!(b.line_count(), 3);
        assert_eq!(b.line_text(2), "c");
    }

    // ---- undo ----

    #[test]
    fn typing_a_word_undoes_as_one_group() {
        let mut b = Buffer::new("");
        type_text(&mut b, "hello");
        assert!(b.undo());
        assert_eq!(show(&b), "|");
        assert!(!b.undo());
    }

    #[test]
    fn undo_groups_break_at_whitespace_after_a_word() {
        let mut b = Buffer::new("");
        type_text(&mut b, "hello world");
        b.undo();
        assert_eq!(show(&b), "hello|");
        b.undo();
        assert_eq!(show(&b), "|");
    }

    #[test]
    fn break_undo_group_splits_typing() {
        let mut b = Buffer::new("");
        type_text(&mut b, "ab");
        b.break_undo_group();
        type_text(&mut b, "cd");
        b.undo();
        assert_eq!(show(&b), "ab|");
    }

    #[test]
    fn caret_motion_breaks_undo_group() {
        let mut b = Buffer::new("");
        type_text(&mut b, "ab");
        b.move_left(false);
        b.move_right(false);
        type_text(&mut b, "c");
        b.undo();
        assert_eq!(b.text(), "ab");
    }

    #[test]
    fn consecutive_backspaces_coalesce() {
        let mut b = Buffer::new("hello");
        b.move_doc_end(false);
        b.backspace();
        b.backspace();
        b.backspace();
        assert_eq!(b.text(), "he");
        b.undo();
        assert_eq!(show(&b), "hello|");
    }

    #[test]
    fn consecutive_forward_deletes_coalesce() {
        let mut b = buf("|abcd");
        b.delete_forward();
        b.delete_forward();
        b.undo();
        assert_eq!(show(&b), "|abcd");
    }

    #[test]
    fn typing_then_deleting_are_separate_groups() {
        let mut b = Buffer::new("");
        type_text(&mut b, "abc");
        b.backspace();
        b.undo();
        assert_eq!(show(&b), "abc|");
        b.undo();
        assert_eq!(show(&b), "|");
    }

    #[test]
    fn paste_is_its_own_group() {
        let mut b = Buffer::new("");
        type_text(&mut b, "ab");
        b.insert("PASTED");
        b.undo();
        assert_eq!(show(&b), "ab|");
    }

    #[test]
    fn undo_restores_selection() {
        let mut b = buf("a«bc»d");
        b.insert("X");
        b.undo();
        assert_eq!(show(&b), "a«bc»d");
    }

    #[test]
    fn redo_reapplies_and_restores_caret() {
        let mut b = Buffer::new("");
        type_text(&mut b, "abc");
        b.undo();
        assert!(b.redo());
        assert_eq!(show(&b), "abc|");
        assert!(!b.redo());
    }

    #[test]
    fn new_edit_clears_redo() {
        let mut b = Buffer::new("");
        type_text(&mut b, "abc");
        b.undo();
        b.insert("x");
        assert!(!b.redo());
        assert_eq!(b.text(), "x");
    }

    #[test]
    fn undo_redo_multiple_groups_roundtrip() {
        let mut b = Buffer::new("");
        type_text(&mut b, "one two three");
        while b.undo() {}
        assert_eq!(b.text(), "");
        while b.redo() {}
        assert_eq!(show(&b), "one two three|");
    }

    #[test]
    fn undo_of_multi_line_command_is_one_step() {
        let mut b = buf("«a\nb\nc»");
        b.toggle_block(BlockCommand::Bullet);
        assert_eq!(b.text(), "- a\n- b\n- c");
        b.undo();
        assert_eq!(b.text(), "a\nb\nc");
        b.redo();
        assert_eq!(b.text(), "- a\n- b\n- c");
    }

    #[test]
    fn can_undo_and_redo_report_state() {
        let mut b = Buffer::new("");
        assert!(!b.can_undo());
        b.insert("a");
        assert!(b.can_undo());
        b.undo();
        assert!(b.can_redo());
    }

    // ---- utf-16 ----

    #[test]
    fn utf16_mapping_ascii_is_identity() {
        let b = Buffer::new("hello");
        assert_eq!(b.offset_to_utf16(3), 3);
        assert_eq!(b.offset_from_utf16(3), 3);
    }

    #[test]
    fn utf16_mapping_multibyte_and_astral() {
        let b = Buffer::new("é😀x");
        // é: 2 bytes / 1 unit; 😀: 4 bytes / 2 units.
        assert_eq!(b.offset_to_utf16(2), 1);
        assert_eq!(b.offset_to_utf16(6), 3);
        assert_eq!(b.offset_to_utf16(7), 4);
        assert_eq!(b.offset_from_utf16(1), 2);
        assert_eq!(b.offset_from_utf16(3), 6);
        assert_eq!(b.offset_from_utf16(4), 7);
    }

    #[test]
    fn utf16_inside_surrogate_pair_snaps_to_char_start() {
        let b = Buffer::new("😀");
        assert_eq!(b.offset_from_utf16(1), 0);
    }

    #[test]
    fn utf16_out_of_range_clamps() {
        let b = Buffer::new("ab");
        assert_eq!(b.offset_from_utf16(10), 2);
        assert_eq!(b.offset_to_utf16(10), 2);
    }

    #[test]
    fn utf16_range_roundtrip() {
        let b = Buffer::new("a😀b");
        let r = b.range_to_utf16(&(1..5));
        assert_eq!(r, 1..3);
        assert_eq!(b.range_from_utf16(&r), 1..5);
    }

    // ---- IME ----

    #[test]
    fn replace_and_mark_marks_inserted_text() {
        let mut b = buf("a|");
        b.replace_and_mark(None, "か", None);
        assert_eq!(b.text(), "aか");
        assert_eq!(b.marked_range(), Some(1..4));
        assert_eq!(b.cursor(), 4);
    }

    #[test]
    fn replace_and_mark_replaces_previous_marked_text() {
        let mut b = buf("|");
        b.replace_and_mark(None, "k", None);
        b.replace_and_mark(None, "か", None);
        assert_eq!(b.text(), "か");
        assert_eq!(b.marked_range(), Some(0..3));
    }

    #[test]
    fn replace_and_mark_selected_range_is_relative() {
        let mut b = buf("x|");
        b.replace_and_mark(None, "abc", Some(1..2));
        assert_eq!(b.selection(), 2..3);
    }

    #[test]
    fn committing_marked_text_unmarks_and_is_one_undo_step() {
        let mut b = buf("x|");
        b.replace_and_mark(None, "n", None);
        b.replace_and_mark(None, "に", None);
        b.insert("日");
        assert_eq!(b.text(), "x日");
        assert_eq!(b.marked_range(), None);
        b.undo();
        assert_eq!(show(&b), "x|");
    }

    #[test]
    fn dead_key_composition_commits_accented_char() {
        let mut b = buf("caf|");
        b.replace_and_mark(None, "´", None);
        b.replace_range(b.marked_range().unwrap(), "é");
        assert_eq!(show(&b), "café|");
        assert_eq!(b.marked_range(), None);
    }

    #[test]
    fn empty_mark_clears_marked_text() {
        let mut b = buf("a|");
        b.replace_and_mark(None, "k", None);
        b.replace_and_mark(None, "", None);
        assert_eq!(show(&b), "a|");
        assert_eq!(b.marked_range(), None);
    }

    #[test]
    fn unmark_keeps_text() {
        let mut b = buf("|");
        b.replace_and_mark(None, "ab", None);
        b.unmark();
        assert_eq!(b.text(), "ab");
        assert_eq!(b.marked_range(), None);
    }

    // ---- indent / outdent ----

    #[test]
    fn tab_on_plain_line_inserts_four_spaces() {
        let mut b = buf("ab|c");
        b.indent();
        assert_eq!(show(&b), "ab    |c");
    }

    #[test]
    fn tab_on_list_line_indents_by_two() {
        let mut b = buf("- item|");
        b.indent();
        assert_eq!(show(&b), "  - item|");
    }

    #[test]
    fn tab_indents_only_selected_list_lines() {
        let mut b = buf("«- a\ntext\n1. b»");
        b.indent();
        assert_eq!(b.text(), "  - a\ntext\n  1. b");
    }

    #[test]
    fn tab_on_multiline_plain_selection_indents_non_blank_lines() {
        let mut b = buf("«a\n\nb»");
        b.indent();
        assert_eq!(b.text(), "    a\n\n    b");
    }

    #[test]
    fn shift_tab_removes_up_to_two_spaces() {
        let mut b = buf("«   - a\n - b\nc»");
        b.outdent();
        assert_eq!(b.text(), " - a\n- b\nc");
    }

    #[test]
    fn shift_tab_moves_caret_with_text() {
        let mut b = buf("  - it|em");
        b.outdent();
        assert_eq!(show(&b), "- it|em");
    }

    #[test]
    fn selection_ending_at_column_zero_excludes_that_line() {
        let mut b = buf("«- a\n»- b");
        b.indent();
        assert_eq!(b.text(), "  - a\n- b");
    }

    // ---- inline formatting ----

    #[test]
    fn bold_wraps_selection_and_keeps_it_selected() {
        let mut b = buf("a «word» b");
        b.toggle_inline(InlineCommand::Bold);
        assert_eq!(show(&b), "a **«word»** b");
    }

    #[test]
    fn bold_unwraps_when_surrounded() {
        let mut b = buf("a **«word»** b");
        b.toggle_inline(InlineCommand::Bold);
        assert_eq!(show(&b), "a «word» b");
    }

    #[test]
    fn bold_unwraps_when_selection_includes_markers() {
        let mut b = buf("«**word**»");
        b.toggle_inline(InlineCommand::Bold);
        assert_eq!(show(&b), "«word»");
    }

    #[test]
    fn italic_on_caret_wraps_word_and_keeps_caret_in_word() {
        let mut b = buf("say he|llo now");
        b.toggle_inline(InlineCommand::Italic);
        assert_eq!(show(&b), "say *he|llo* now");
    }

    #[test]
    fn italic_does_not_unwrap_bold() {
        let mut b = buf("**«x»**");
        b.toggle_inline(InlineCommand::Italic);
        assert_eq!(b.text(), "***x***");
    }

    #[test]
    fn code_and_strike_markers() {
        let mut b = buf("«x»");
        b.toggle_inline(InlineCommand::Code);
        assert_eq!(show(&b), "`«x»`");
        let mut b = buf("«x»");
        b.toggle_inline(InlineCommand::Strike);
        assert_eq!(show(&b), "~~«x»~~");
    }

    #[test]
    fn inline_on_empty_caret_inserts_pair() {
        let mut b = buf("a |");
        b.toggle_inline(InlineCommand::Bold);
        assert_eq!(show(&b), "a **|**");
        b.toggle_inline(InlineCommand::Bold);
        assert_eq!(show(&b), "a |");
    }

    #[test]
    fn inline_toggle_is_one_undo_step() {
        let mut b = buf("«x»");
        b.toggle_inline(InlineCommand::Bold);
        b.undo();
        assert_eq!(show(&b), "«x»");
    }

    #[test]
    fn reversed_selection_stays_reversed_after_wrap() {
        let mut b = Buffer::new("ab");
        b.set_selection(2, 0);
        b.toggle_inline(InlineCommand::Code);
        assert_eq!(b.text(), "`ab`");
        assert_eq!((b.anchor(), b.cursor()), (3, 1));
    }

    // ---- block formatting ----

    #[test]
    fn heading_toggles_on_and_off() {
        let mut b = buf("Ti|tle");
        b.toggle_block(BlockCommand::Heading(1));
        assert_eq!(show(&b), "# Ti|tle");
        b.toggle_block(BlockCommand::Heading(1));
        assert_eq!(show(&b), "Ti|tle");
    }

    #[test]
    fn heading_level_change_replaces_marker() {
        let mut b = buf("## Title|");
        b.toggle_block(BlockCommand::Heading(3));
        assert_eq!(show(&b), "### Title|");
    }

    #[test]
    fn bullet_on_empty_line_puts_caret_after_marker() {
        let mut b = buf("|");
        b.toggle_block(BlockCommand::Bullet);
        assert_eq!(show(&b), "- |");
    }

    #[test]
    fn bullet_replaces_ordered_marker() {
        let mut b = buf("1. it|em");
        b.toggle_block(BlockCommand::Bullet);
        assert_eq!(show(&b), "- it|em");
    }

    #[test]
    fn ordered_numbers_selected_lines_skipping_blanks() {
        let mut b = buf("«a\n\nb\nc»");
        b.toggle_block(BlockCommand::Ordered);
        assert_eq!(b.text(), "1. a\n\n2. b\n3. c");
    }

    #[test]
    fn ordered_removed_when_all_lines_ordered() {
        let mut b = buf("«1. a\n2) b»");
        b.toggle_block(BlockCommand::Ordered);
        assert_eq!(b.text(), "a\nb");
    }

    #[test]
    fn mixed_lines_get_the_marker_instead_of_removal() {
        let mut b = buf("«- a\nb»");
        b.toggle_block(BlockCommand::Bullet);
        assert_eq!(b.text(), "- a\n- b");
    }

    #[test]
    fn task_command_converts_bullet_and_toggles_off() {
        let mut b = buf("- buy milk|");
        b.toggle_block(BlockCommand::Task);
        assert_eq!(show(&b), "- [ ] buy milk|");
        b.toggle_block(BlockCommand::Task);
        assert_eq!(show(&b), "buy milk|");
    }

    #[test]
    fn task_command_recognises_checked_tasks() {
        let mut b = buf("«- [x] a\n- [ ] b»");
        b.toggle_block(BlockCommand::Task);
        assert_eq!(b.text(), "a\nb");
    }

    #[test]
    fn quote_nests_and_unnests() {
        let mut b = buf("- it|em");
        b.toggle_block(BlockCommand::Quote);
        assert_eq!(show(&b), "> - it|em");
        b.toggle_block(BlockCommand::Quote);
        assert_eq!(show(&b), "- it|em");
    }

    #[test]
    fn block_command_keeps_indentation() {
        let mut b = buf("  - it|em");
        b.toggle_block(BlockCommand::Ordered);
        assert_eq!(show(&b), "  1. it|em");
    }

    #[test]
    fn heading_replaces_list_marker() {
        let mut b = buf("- [ ] x|");
        b.toggle_block(BlockCommand::Heading(2));
        assert_eq!(show(&b), "## x|");
    }

    #[test]
    fn caret_inside_marker_is_clamped() {
        let mut b = buf("#|# x");
        b.toggle_block(BlockCommand::Heading(2));
        assert_eq!(b.text(), "x");
        assert_eq!(b.cursor(), 0);
    }

    #[test]
    fn separator_is_not_mistaken_for_a_bullet() {
        let mut b = buf("---|");
        b.toggle_block(BlockCommand::Bullet);
        assert_eq!(show(&b), "- ---|");
    }

    // ---- helpers ----

    #[test]
    fn map_offset_through_edits() {
        let edits = vec![(0..0, "- ".to_owned()), (5..7, "x".to_owned())];
        assert_eq!(map_offset(0, &edits), 2);
        assert_eq!(map_offset(3, &edits), 5);
        assert_eq!(map_offset(6, &edits), 8);
        assert_eq!(map_offset(9, &edits), 10);
    }

    #[test]
    fn parse_prefix_kinds() {
        assert_eq!(parse_prefix("# a").kind, PrefixKind::Heading(1));
        assert_eq!(parse_prefix("#a").kind, PrefixKind::None);
        assert_eq!(parse_prefix("* a").kind, PrefixKind::Bullet);
        assert_eq!(parse_prefix("- [X] a").kind, PrefixKind::Task);
        assert_eq!(parse_prefix("- [ ]").kind, PrefixKind::Task);
        assert_eq!(parse_prefix("12) a").kind, PrefixKind::Ordered);
        assert_eq!(parse_prefix(">a").kind, PrefixKind::Quote);
        assert_eq!(parse_prefix("  - a").indent, 2);
        assert_eq!(parse_prefix("1.5 apples").kind, PrefixKind::None);
    }

    // ---- markdown-crate dependent ----

    #[test]
    fn enter_continues_bullet_list() {
        let mut b = buf("- one|");
        b.newline();
        assert_eq!(show(&b), "- one\n- |");
    }

    #[test]
    fn enter_continues_task_list_unchecked() {
        let mut b = buf("- [x] done|");
        b.newline();
        assert_eq!(show(&b), "- [x] done\n- [ ] |");
    }

    #[test]
    fn enter_increments_ordered_list() {
        let mut b = buf("3. three|");
        b.newline();
        assert_eq!(show(&b), "3. three\n4. |");
    }

    #[test]
    fn enter_on_empty_item_ends_list() {
        let mut b = buf("- a\n- |");
        b.newline();
        assert_eq!(show(&b), "- a\n|");
    }

    #[test]
    fn enter_continuation_is_one_undo_step() {
        let mut b = buf("- one|");
        b.newline();
        b.undo();
        assert_eq!(show(&b), "- one|");
    }

    #[test]
    fn toggle_task_flips_checkbox_without_moving_caret() {
        let mut b = buf("- [ ] bu|y\nx");
        assert!(b.toggle_task(0));
        assert_eq!(show(&b), "- [x] bu|y\nx");
        assert!(b.toggle_task(0));
        assert_eq!(show(&b), "- [ ] bu|y\nx");
    }

    #[test]
    fn toggle_task_is_undoable() {
        let mut b = buf("- [ ] a|");
        b.toggle_task(0);
        b.undo();
        assert_eq!(b.text(), "- [ ] a");
    }

    #[test]
    fn enter_on_plain_line_inserts_newline() {
        let mut b = buf("plain|");
        b.newline();
        assert_eq!(show(&b), "plain\n|");
    }

    #[test]
    fn enter_at_line_start_inserts_plain_newline() {
        let mut b = buf("|- item");
        b.newline();
        assert_eq!(show(&b), "\n|- item");
    }

    #[test]
    fn enter_replaces_selection() {
        let mut b = buf("a«bc»d");
        b.newline();
        assert_eq!(show(&b), "a\n|d");
        b.undo();
        assert_eq!(show(&b), "a«bc»d");
    }

    #[test]
    fn toggle_task_on_non_task_line_is_noop() {
        let mut b = buf("plain|");
        assert!(!b.toggle_task(0));
        assert!(!b.toggle_task(7));
        assert_eq!(b.text(), "plain");
        assert!(!b.can_undo());
    }
}
