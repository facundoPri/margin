//! The note editor: live markdown styling, clickable tasks, results in the right margin.

pub mod buffer;
mod element;
mod layout;

use std::collections::{HashMap, HashSet};
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime};

use gpui_kit::{
    App, Bounds, ClipboardEntry, ClipboardItem, Context, CursorStyle, EntityInputHandler,
    EventEmitter, ExternalPaths, FocusHandle, Focusable, InteractiveElement, IntoElement,
    KeyBinding, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, ParentElement, Pixels,
    Point, Render, ScrollWheelEvent, Size, Styled, Subscription, Task, TestSupportExt as _,
    UTF16Selection, Window, actions, div, point, px, size,
};
use margin_calc::{Calculator, InputKind, LineInput, LineResult};
use margin_markdown::{InlineStyle, LineInfo, LineKind};
use margin_notes::{IMAGE_EXTENSIONS, NoteAssets};

use buffer::{BlockCommand, Buffer, InlineCommand, ItemDrop};
use element::EditorElement;
use layout::{Decoration, LineCache, LineFlags, ShapedText};

use crate::theme;

actions!(
    editor,
    [
        MoveLeft,
        MoveRight,
        MoveUp,
        MoveDown,
        SelectLeft,
        SelectRight,
        SelectUp,
        SelectDown,
        MoveWordLeft,
        MoveWordRight,
        SelectWordLeft,
        SelectWordRight,
        MoveLineStart,
        MoveLineEnd,
        SelectLineStart,
        SelectLineEnd,
        MoveDocStart,
        MoveDocEnd,
        SelectDocStart,
        SelectDocEnd,
        Backspace,
        Delete,
        DeleteWordBackward,
        DeleteToLineStart,
        Newline,
        Indent,
        Outdent,
        SelectAll,
        Copy,
        Cut,
        Paste,
        Undo,
        Redo,
        Bold,
        Italic,
        Code,
        Strike,
        Heading1,
        Heading2,
        Heading3,
        OrderedList,
        BulletList,
        TaskList,
        ToggleTask,
        Cancel,
        ShowCharacterPalette,
        BodyText,
        Link,
        Quote,
        CodeBlock,
        InsertImage,
    ]
);

/// Key context of the editor; bindings registered by [`init`] apply inside it.
pub const KEY_CONTEXT: &str = "Editor";

/// Registers the editor key bindings (context "Editor").
pub fn init(cx: &mut App) {
    let c = Some(KEY_CONTEXT);
    cx.bind_keys([
        KeyBinding::new("left", MoveLeft, c),
        KeyBinding::new("right", MoveRight, c),
        KeyBinding::new("up", MoveUp, c),
        KeyBinding::new("down", MoveDown, c),
        KeyBinding::new("shift-left", SelectLeft, c),
        KeyBinding::new("shift-right", SelectRight, c),
        KeyBinding::new("shift-up", SelectUp, c),
        KeyBinding::new("shift-down", SelectDown, c),
        KeyBinding::new("alt-left", MoveWordLeft, c),
        KeyBinding::new("alt-right", MoveWordRight, c),
        KeyBinding::new("alt-shift-left", SelectWordLeft, c),
        KeyBinding::new("alt-shift-right", SelectWordRight, c),
        KeyBinding::new("cmd-left", MoveLineStart, c),
        KeyBinding::new("cmd-right", MoveLineEnd, c),
        KeyBinding::new("home", MoveLineStart, c),
        KeyBinding::new("end", MoveLineEnd, c),
        KeyBinding::new("ctrl-a", MoveLineStart, c),
        KeyBinding::new("ctrl-e", MoveLineEnd, c),
        KeyBinding::new("cmd-shift-left", SelectLineStart, c),
        KeyBinding::new("cmd-shift-right", SelectLineEnd, c),
        KeyBinding::new("shift-home", SelectLineStart, c),
        KeyBinding::new("shift-end", SelectLineEnd, c),
        KeyBinding::new("cmd-up", MoveDocStart, c),
        KeyBinding::new("cmd-down", MoveDocEnd, c),
        KeyBinding::new("cmd-shift-up", SelectDocStart, c),
        KeyBinding::new("cmd-shift-down", SelectDocEnd, c),
        KeyBinding::new("backspace", Backspace, c),
        KeyBinding::new("shift-backspace", Backspace, c),
        KeyBinding::new("delete", Delete, c),
        KeyBinding::new("ctrl-d", Delete, c),
        KeyBinding::new("alt-backspace", DeleteWordBackward, c),
        KeyBinding::new("cmd-backspace", DeleteToLineStart, c),
        KeyBinding::new("enter", Newline, c),
        KeyBinding::new("shift-enter", Newline, c),
        KeyBinding::new("tab", Indent, c),
        KeyBinding::new("shift-tab", Outdent, c),
        KeyBinding::new("cmd-a", SelectAll, c),
        KeyBinding::new("cmd-c", Copy, c),
        KeyBinding::new("cmd-x", Cut, c),
        KeyBinding::new("cmd-v", Paste, c),
        KeyBinding::new("cmd-z", Undo, c),
        KeyBinding::new("cmd-shift-z", Redo, c),
        KeyBinding::new("cmd-b", Bold, c),
        KeyBinding::new("cmd-i", Italic, c),
        KeyBinding::new("cmd-e", Code, c),
        KeyBinding::new("cmd-shift-x", Strike, c),
        KeyBinding::new("cmd-alt-1", Heading1, c),
        KeyBinding::new("cmd-alt-2", Heading2, c),
        KeyBinding::new("cmd-alt-3", Heading3, c),
        // macOS reports ⇧⌘7/8/9 as the shifted symbol without shift (US layout).
        KeyBinding::new("cmd-&", OrderedList, c),
        KeyBinding::new("cmd-*", BulletList, c),
        KeyBinding::new("cmd-(", TaskList, c),
        KeyBinding::new("cmd-shift-7", OrderedList, c),
        KeyBinding::new("cmd-shift-8", BulletList, c),
        KeyBinding::new("cmd-shift-9", TaskList, c),
        KeyBinding::new("cmd-enter", ToggleTask, c),
        KeyBinding::new("cmd-alt-0", BodyText, c),
        KeyBinding::new("cmd-l", Link, c),
        KeyBinding::new("cmd->", Quote, c),
        KeyBinding::new("cmd-shift-.", Quote, c),
        KeyBinding::new("cmd-alt-c", CodeBlock, c),
        KeyBinding::new("cmd-shift-i", InsertImage, c),
        KeyBinding::new("escape", Cancel, c),
        KeyBinding::new("ctrl-cmd-space", ShowCharacterPalette, c),
    ]);
}

pub enum EditorEvent {
    /// The text changed (typing, paste, task toggle, undo).
    Changed,
    /// The user asked to insert an image from a file (⇧⌘I or the bar's
    /// image button). The owner shows the file picker and calls
    /// [`Editor::insert_image_file`] with the choice.
    PickImage,
    /// A list item drag started (its handle was pressed).
    DragStarted,
}

const BLINK_INTERVAL: Duration = Duration::from_millis(530);
const COPIED_FLASH: Duration = Duration::from_millis(1000);
/// Typing after this pause starts a new undo group.
const UNDO_PAUSE: Duration = Duration::from_millis(1000);
/// Space kept between the caret and the viewport edge when autoscrolling.
const AUTOSCROLL_MARGIN: f32 = 8.;
/// Least room scrollable past the last line of a note taller than the view.
const MIN_OVERSCROLL: f32 = 32.;
const PLACEHOLDER: &str = "Start writing…";
/// Space above and below an inline image.
const IMAGE_PAD: f32 = 4.;
/// Side of a list item's drag handle.
const GRIP_SIZE: f32 = 14.;
/// How long the drag handle takes to fade in on hover.
const GRIP_FADE: Duration = Duration::from_millis(140);
/// How far the wash behind a hovered handle reaches past it: its hit area.
const GRIP_WASH_PAD: f32 = 3.;
/// Side of an image's resize handle (bottom-right corner).
const IMAGE_HANDLE: f32 = 12.;
/// Narrowest an image can be resized to.
const MIN_IMAGE_WIDTH: f32 = 48.;
/// Space between an image and the caret beside it.
const IMAGE_CARET_GAP: f32 = 3.;
/// Scroll distance over which an edge fade comes to full strength as text
/// moves under that edge.
const EDGE_FADE: f32 = 24.;
/// Size of a code block's language label and copy button text.
const CODE_LABEL_SIZE: f32 = 11.5;

/// How a mouse drag extends the selection.
#[derive(Clone, Debug)]
enum DragMode {
    Char,
    /// Double-click: whole words, around the initial word.
    Word(Range<usize>),
    /// Triple-click: whole lines, around the initial line.
    Line(Range<usize>),
    /// Dragging list item `line` by its handle. `grab` is the pointer's
    /// offset from the row's origin when the drag started, `pointer` where
    /// it is now, `drop` where the item would land.
    Item {
        line: usize,
        grab: Point<Pixels>,
        pointer: Point<Pixels>,
        drop: Option<ItemDrop>,
    },
    /// Resizing the image of `line` by its corner handle: `start` is its
    /// width when the drag began, `width` the width so far.
    Image {
        line: usize,
        start: Pixels,
        width: Pixels,
    },
}

/// One logical line, positioned in content coordinates.
pub(crate) struct LineLayout {
    /// Top of the line relative to the first line. Space between lines
    /// (around list items, below headings) is not part of it: `y + height()`
    /// can be less than the next `y`.
    pub y: Pixels,
    pub row_height: Pixels,
    pub font_size: Pixels,
    pub shaped: Rc<ShapedText>,
    pub result: Option<ResultLayout>,
    /// The image a line made only of `![](path)` shows instead of its text.
    pub image: Option<ImageBlock>,
    /// The text rows are collapsed: an image line (its source never shows),
    /// or a code fence while the caret is outside its block.
    pub text_hidden: bool,
}

impl LineLayout {
    fn text_height(&self) -> Pixels {
        if self.text_hidden {
            px(0.)
        } else {
            self.row_height * self.shaped.rows() as f32
        }
    }

    fn height(&self) -> Pixels {
        self.text_height()
            + self
                .image
                .as_ref()
                .map_or(px(0.), |image| image.size.height + px(IMAGE_PAD * 2.))
    }

    /// Top of the image, line-relative.
    fn image_top(&self) -> Pixels {
        self.text_height() + px(IMAGE_PAD)
    }
}

/// An inline image, sized from its file header before it is decoded so the
/// lines below never move when it loads.
pub(crate) struct ImageBlock {
    pub path: Arc<Path>,
    pub size: Size<Pixels>,
}

/// Display size of an image of `pixels` (width, height) at `scale_factor`:
/// its natural size in points, shrunk to fit `max_width` and `max_height`
/// with the aspect ratio kept.
pub(crate) fn fit_image(
    pixels: (u32, u32),
    scale_factor: f32,
    max_width: Pixels,
    max_height: Pixels,
) -> Size<Pixels> {
    let (w, h) = (pixels.0.max(1) as f32, pixels.1.max(1) as f32);
    let natural = size(px(w / scale_factor), px(h / scale_factor));
    let scale = (max_width / natural.width)
        .min(max_height / natural.height)
        .min(1.);
    size(natural.width * scale, natural.height * scale)
}

/// Display size of an image of `pixels` at a chosen `width`, at most
/// `max_width`: the height follows the aspect ratio.
pub(crate) fn image_at_width(pixels: (u32, u32), width: Pixels, max_width: Pixels) -> Size<Pixels> {
    let (w, h) = (pixels.0.max(1) as f32, pixels.1.max(1) as f32);
    let width = width.min(max_width).max(px(1.));
    size(width, width * (h / w))
}

/// Whether a JPEG's EXIF orientation (5-8) turns it a quarter, so its
/// header's width and height swap on screen. `header` is the file's start;
/// anything that is not a JPEG with an orientation tag is `false`.
pub(crate) fn exif_swaps_axes(header: &[u8]) -> bool {
    exif_orientation(header).is_some_and(|o| (5..=8).contains(&o))
}

fn exif_orientation(data: &[u8]) -> Option<u16> {
    if data.get(..2)? != [0xFF, 0xD8] {
        return None;
    }
    let mut at = 2;
    loop {
        if *data.get(at)? != 0xFF {
            return None;
        }
        let marker = *data.get(at + 1)?;
        if marker == 0xDA || marker == 0xD9 {
            return None;
        }
        let len = u16::from_be_bytes([*data.get(at + 2)?, *data.get(at + 3)?]) as usize;
        let segment = data.get(at + 4..at + 2 + len)?;
        if marker == 0xE1 && segment.starts_with(b"Exif\0\0") {
            return tiff_orientation(&segment[6..]);
        }
        at += 2 + len;
    }
}

fn tiff_orientation(tiff: &[u8]) -> Option<u16> {
    let little = match tiff.get(..2)? {
        b"II" => true,
        b"MM" => false,
        _ => return None,
    };
    let u16_at = |at: usize| -> Option<u16> {
        let b = [*tiff.get(at)?, *tiff.get(at + 1)?];
        Some(if little {
            u16::from_le_bytes(b)
        } else {
            u16::from_be_bytes(b)
        })
    };
    let u32_at = |at: usize| -> Option<u32> {
        let b: [u8; 4] = tiff.get(at..at + 4)?.try_into().ok()?;
        Some(if little {
            u32::from_le_bytes(b)
        } else {
            u32::from_be_bytes(b)
        })
    };
    let ifd = u32_at(4)? as usize;
    let entries = u16_at(ifd)? as usize;
    (0..entries)
        .map(|i| ifd + 2 + i * 12)
        .find(|&entry| u16_at(entry) == Some(0x0112))
        .and_then(|entry| u16_at(entry + 8))
}

/// A fenced code block as laid out: its lines, its rectangle (content
/// coordinates, the text column's full width) and its top-right label.
pub(crate) struct CodeBlockLayout {
    pub lines: Range<usize>,
    pub top: Pixels,
    pub bottom: Pixels,
    /// The language named on the opening fence.
    pub label: Option<gpui_kit::ShapedLine>,
    /// "Copy", or "Copied" right after a copy.
    pub copy: gpui_kit::ShapedLine,
}

/// Window-space bounds of a code block (content origin `origin`, text
/// column `text_width` wide).
pub(crate) fn code_block_bounds(
    block: &CodeBlockLayout,
    origin: Point<Pixels>,
    text_width: Pixels,
) -> Bounds<Pixels> {
    Bounds::new(
        point(origin.x, origin.y + block.top),
        size(text_width, block.bottom - block.top),
    )
}

/// Window-space bounds of a code block's copy button, in its top-right corner.
pub(crate) fn copy_button_bounds(
    block: &CodeBlockLayout,
    origin: Point<Pixels>,
    text_width: Pixels,
    base: Pixels,
) -> Bounds<Pixels> {
    let rect = code_block_bounds(block, origin, text_width);
    let inset = layout::scaled(5., base);
    let height = layout::scaled(20., base);
    let width = block.copy.width + layout::scaled(14., base);
    Bounds::new(
        point(rect.right() - inset - width, rect.top() + inset),
        size(width, height),
    )
}

pub(crate) struct ResultLayout {
    pub line: gpui_kit::ShapedLine,
    pub width: Pixels,
}

/// What the layout was computed from; equal keys reuse the layout.
#[derive(Clone, Debug, PartialEq)]
struct LayoutKey {
    version: u64,
    results: u64,
    text_width: Pixels,
    font_size: Pixels,
    marked: Option<Range<usize>>,
    copied: Option<usize>,
    /// Line whose markers show raw: the caret is inside its list marker, or
    /// on a heading line.
    raw_marker: Option<usize>,
    /// Bumped when the asset base changes (image paths resolve differently).
    assets: u64,
    /// Opening fence of the code block holding the caret: its fences show.
    code_open: Option<usize>,
    /// (line, span index) of the inline code span holding the caret.
    code_span: Option<(usize, u16)>,
    /// Opening fence of the code block just copied ("Copied").
    code_copied: Option<usize>,
    /// An image being resized: (line, width so far).
    image_width: Option<(usize, Pixels)>,
    scale_factor: u32,
    /// Colors are baked into shaped lines: a theme change re-lays out.
    theme: u64,
}

/// The positioned document, shared with the element for painting and kept
/// for hit testing between frames.
pub(crate) struct DocLayout {
    key: LayoutKey,
    pub lines: Vec<LineLayout>,
    /// Byte offset of each line start (matches `lines`).
    pub line_starts: Vec<usize>,
    pub content_height: Pixels,
    /// `content_height` without what the caret reveals (the fences of its
    /// code block), so it stays put as the caret moves or focus leaves.
    pub resting_height: Pixels,
    pub text_width: Pixels,
    pub code_blocks: Vec<CodeBlockLayout>,
}

impl DocLayout {
    /// Visual rows the caret moves through: an image line is one.
    fn rows(&self, line: usize) -> usize {
        let layout = &self.lines[line];
        if layout.image.is_some() {
            1
        } else {
            layout.shaped.rows()
        }
    }

    /// Offset on `line` for a caret aiming at line-local `x` on visual
    /// `row`: beside an image, the edge nearer to `x`.
    fn offset_at(&self, line: usize, row: usize, x: Pixels) -> usize {
        let layout = &self.lines[line];
        let start = self.line_starts[line];
        match &layout.image {
            Some(image) if x < image.size.width / 2. => start,
            Some(_) => start + layout.shaped.len(),
            None => start + layout.shaped.index_at(row, x),
        }
    }

    /// Line containing content-relative `y` (clamped to the document).
    fn line_at_y(&self, y: Pixels) -> usize {
        self.lines
            .partition_point(|line| line.y + line.height() <= y)
            .min(self.lines.len().saturating_sub(1))
    }

    /// Lines intersecting the content-relative band `top..bottom`.
    pub fn visible_lines(&self, top: Pixels, bottom: Pixels) -> Range<usize> {
        let start = self
            .lines
            .partition_point(|line| line.y + line.height() <= top);
        let end = self.lines.partition_point(|line| line.y < bottom);
        start..end.max(start)
    }

    /// Line, visual row and caret rectangle (content-relative) for `offset`.
    fn caret_rect(&self, offset: usize) -> (usize, usize, Bounds<Pixels>) {
        let line = self
            .line_starts
            .partition_point(|&start| start <= offset)
            .saturating_sub(1);
        let layout = &self.lines[line];
        let index = (offset - self.line_starts[line]).min(layout.shaped.len());
        if let Some(image) = &layout.image {
            // Beside the picture, as tall as it: left of it at the line's
            // start, right of it anywhere else.
            let x = if index == 0 {
                -px(IMAGE_CARET_GAP) - px(1.)
            } else {
                image.size.width + px(IMAGE_CARET_GAP) + px(1.)
            };
            let top = layout.y + layout.image_top();
            return (
                line,
                0,
                Bounds::new(point(x, top), size(px(2.), image.size.height)),
            );
        }
        let row = layout.shaped.row_of(index);
        let x = layout.shaped.x_in_row(index, row);
        let y = layout.y + layout.row_height * row as f32;
        (
            line,
            row,
            Bounds::new(point(x, y), size(px(2.), layout.row_height)),
        )
    }

    /// Line and drawn caret (content-relative) at `offset`: as tall as the
    /// font's line but never taller than its row (blank rows are short),
    /// vertically centered on the row.
    pub fn caret_bounds(&self, offset: usize) -> (usize, Bounds<Pixels>) {
        let (line, _, rect) = self.caret_rect(offset);
        if self.lines[line].image.is_some() {
            return (line, offset_bounds(rect, point(-px(1.), px(0.))));
        }
        let row_height = rect.size.height;
        let height = (self.lines[line].font_size * 1.3).round().min(row_height);
        (
            line,
            Bounds::new(
                point(
                    rect.left() - px(1.),
                    rect.top() + (row_height - height) / 2.,
                ),
                size(px(2.), height),
            ),
        )
    }
}

/// What the caret reveals (see `Editor::caret_context`).
#[derive(Clone, Copy, Debug, Default)]
struct CaretContext {
    raw_marker: Option<usize>,
    code_open: Option<usize>,
    code_span: Option<(usize, u16)>,
}

/// The caret at `column` of a line sits inside its list marker or the
/// indentation before it (any list kind).
fn caret_in_list_marker(info: &LineInfo, column: usize) -> bool {
    matches!(
        info.kind,
        LineKind::Bullet | LineKind::Ordered(_) | LineKind::Task { .. }
    ) && column < info.content.start
}

/// Which formatting applies at the caret: drives the formatting bar's
/// active highlights.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct FormatState {
    pub heading: Option<u8>,
    pub bold: bool,
    pub italic: bool,
    pub strike: bool,
    pub code: bool,
    pub link: bool,
    pub quote: bool,
    pub code_block: bool,
    pub list: Option<ListStyle>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ListStyle {
    Bullet,
    Numbered,
    Task,
}

/// [`FormatState`] for the caret at `column` of a line described by `info`;
/// an inline style counts when its span contains the caret.
pub fn format_state(info: &LineInfo, column: usize) -> FormatState {
    let mut state = FormatState::default();
    match info.kind {
        LineKind::Heading(level) => state.heading = Some(level),
        LineKind::Quote => state.quote = true,
        LineKind::Code | LineKind::Fence => state.code_block = true,
        LineKind::Bullet => state.list = Some(ListStyle::Bullet),
        LineKind::Ordered(_) => state.list = Some(ListStyle::Numbered),
        LineKind::Task { .. } => state.list = Some(ListStyle::Task),
        _ => {}
    }
    for span in &info.spans {
        if !(span.range.start < column && column < span.range.end) {
            continue;
        }
        match span.style {
            InlineStyle::Bold => state.bold = true,
            InlineStyle::Italic => state.italic = true,
            InlineStyle::BoldItalic => {
                state.bold = true;
                state.italic = true;
            }
            InlineStyle::Strike => state.strike = true,
            InlineStyle::Code => state.code = true,
            InlineStyle::Link => state.link = true,
        }
    }
    state
}

/// Furthest scroll offset. A note taller than the view can scroll its last
/// line up to a third of the view (at least [`MIN_OVERSCROLL`]) above the
/// bottom edge; a note that fits does not scroll.
fn max_scroll(content_height: Pixels, viewport_height: Pixels) -> Pixels {
    if content_height <= viewport_height {
        return px(0.);
    }
    let overscroll = (viewport_height / 3.).max(px(MIN_OVERSCROLL));
    content_height - viewport_height + overscroll
}

/// Element geometry from the last paint, in window coordinates, and the
/// insets of whatever floats over the editor's top and bottom.
#[derive(Clone, Copy, Debug, Default)]
struct Viewport {
    bounds: Bounds<Pixels>,
    insets: Insets,
}

/// Room something floating over the editor covers at its top (the title
/// bar) and bottom (the formatting pill). Text scrolls under it, but rests
/// clear of it: the first line starts below `top`, the caret is never
/// revealed under either, and the last line can scroll above `bottom`.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Insets {
    pub top: Pixels,
    pub bottom: Pixels,
}

impl Viewport {
    /// Window position of the top-left of line 0 at scroll offset `scroll_y`.
    fn content_origin(&self, scroll_y: Pixels) -> Point<Pixels> {
        point(
            self.bounds.left() + px(theme::EDITOR_PADDING_X),
            self.bounds.top() + self.insets.top + px(theme::EDITOR_PADDING_Y) - scroll_y,
        )
    }

    /// Height the text scrolls through: between the insets, inside the
    /// vertical padding.
    fn text_height(&self) -> Pixels {
        (self.bounds.size.height
            - self.insets.top
            - self.insets.bottom
            - px(theme::EDITOR_PADDING_Y * 2.))
        .max(px(0.))
    }
}

pub struct Editor {
    buffer: buffer::Buffer,
    calc: Arc<Calculator>,
    infos: Vec<LineInfo>,
    results: Vec<Option<LineResult>>,
    font_size: f32,
    focus_handle: FocusHandle,
    /// Buffer version `infos`/`results` were computed for.
    synced_version: Option<u64>,
    /// Bumped whenever `results` is recomputed.
    results_generation: u64,
    line_cache: LineCache,
    layout: Option<Rc<DocLayout>>,
    viewport: Viewport,
    scroll_y: Pixels,
    autoscroll: bool,
    goal_x: Option<Pixels>,
    drag: Option<DragMode>,
    hovered_result: Option<usize>,
    /// List item under the pointer: shows its drag handle.
    hovered_item: Option<usize>,
    /// When the pointer reached `hovered_item` (the handle fades in).
    hovered_since: Option<Instant>,
    /// The pointer is on `hovered_item`'s handle: a wash behind it.
    grip_hovered: bool,
    /// Image line under the pointer: shows its resize handle.
    hovered_image: Option<usize>,
    /// Opening fence of the code block under the pointer: shows its copy button.
    hovered_code: Option<usize>,
    /// Opening fence of the code block just copied.
    code_copied: Option<usize>,
    code_copied_task: Option<Task<()>>,
    /// Fenced code blocks of `infos`.
    code_blocks: Vec<margin_markdown::CodeBlock>,
    copied: Option<usize>,
    copied_task: Option<Task<()>>,
    cursor_visible: bool,
    blink_task: Option<Task<()>>,
    /// Mirrors focus so the blink timer only runs while focused.
    focused: bool,
    /// The window is key: the caret shows and blinks only then.
    window_active: bool,
    last_edit: Option<Instant>,
    /// Text edits so far (see [`Self::text_edits`]).
    text_edits: u64,
    /// Where this note's images live; `None` until the owner sets it.
    assets: Option<NoteAssets>,
    assets_generation: u64,
    /// Pixel size from each image file's header (`None`: unreadable), with
    /// the file's modification time it was read at.
    image_sizes: HashMap<PathBuf, (SystemTime, Option<(u32, u32)>)>,
    _subscriptions: Vec<Subscription>,
}

impl EventEmitter<EditorEvent> for Editor {}

impl Focusable for Editor {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl Editor {
    pub fn new(
        text: &str,
        calc: Arc<Calculator>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let focus_handle = cx.focus_handle();
        let subscriptions = vec![
            cx.on_focus(&focus_handle, window, |this, _, cx| {
                this.focused = true;
                this.pause_blinking(cx);
            }),
            cx.on_blur(&focus_handle, window, |this, _, cx| {
                this.focused = false;
                this.blink_task = None;
                this.cursor_visible = true;
                this.drag = None;
                cx.notify();
            }),
            // Another app took the keyboard: no caret, no blinking.
            cx.observe_window_activation(window, |this, window, cx| {
                this.window_active = window.is_window_active();
                this.pause_blinking(cx);
                cx.notify();
            }),
        ];
        let mut editor = Self {
            buffer: buffer::Buffer::new(text),
            calc,
            infos: Vec::new(),
            results: Vec::new(),
            font_size: crate::theme::BODY_FONT_SIZE,
            focus_handle,
            synced_version: None,
            results_generation: 0,
            line_cache: LineCache::default(),
            layout: None,
            viewport: Viewport::default(),
            scroll_y: px(0.),
            autoscroll: false,
            goal_x: None,
            drag: None,
            hovered_result: None,
            hovered_item: None,
            hovered_since: None,
            grip_hovered: false,
            hovered_image: None,
            hovered_code: None,
            code_copied: None,
            code_copied_task: None,
            code_blocks: Vec::new(),
            copied: None,
            copied_task: None,
            cursor_visible: true,
            blink_task: None,
            focused: false,
            window_active: window.is_window_active(),
            last_edit: None,
            text_edits: 0,
            assets: None,
            assets_generation: 0,
            image_sizes: HashMap::new(),
            _subscriptions: subscriptions,
        };
        editor.sync();
        editor
    }

    pub fn text(&self) -> &str {
        self.buffer.text()
    }

    /// Replaces the whole text (no undo entry), cursor to the end.
    /// Programmatic: does not emit [`EditorEvent::Changed`].
    pub fn set_text(&mut self, text: &str, cx: &mut Context<Self>) {
        self.buffer.set_text(text);
        self.scroll_y = px(0.);
        self.goal_x = None;
        self.drag = None;
        self.copied = None;
        self.hovered_result = None;
        self.sync();
        cx.notify();
    }

    /// New rates arrived: re-evaluate.
    pub fn set_calculator(&mut self, calc: Arc<Calculator>, cx: &mut Context<Self>) {
        self.calc = calc;
        self.evaluate();
        cx.notify();
    }

    pub fn results(&self) -> &[Option<LineResult>] {
        &self.results
    }

    pub fn line_infos(&self) -> &[LineInfo] {
        &self.infos
    }

    /// Toggles `- [ ]`/`- [x]` on `line` (0-based); no-op for non-task lines.
    /// The caret does not move, so the view does not scroll to it.
    pub fn toggle_task(&mut self, line: usize, cx: &mut Context<Self>) {
        self.buffer.break_undo_group();
        self.edit_in_place(cx, |buffer| {
            buffer.toggle_task(line);
        });
        self.buffer.break_undo_group();
    }

    /// Height the whole note's text needs: its laid-out lines plus the
    /// vertical padding (not the insets), as if the caret revealed nothing
    /// (code fences collapsed), so it does not change as the caret moves or
    /// focus leaves. Before the first layout, an estimate from the line count.
    pub fn content_height(&self) -> Pixels {
        let padding = px(theme::EDITOR_PADDING_Y * 2.);
        match &self.layout {
            Some(layout) => layout.resting_height + padding,
            None => {
                layout::row_height(px(self.font_size)) * self.buffer.line_count() as f32 + padding
            }
        }
    }

    /// What floats over the editor's top and bottom edges (see [`Insets`]).
    pub fn set_insets(&mut self, insets: Insets, cx: &mut Context<Self>) {
        if self.viewport.insets != insets {
            self.viewport.insets = insets;
            cx.notify();
        }
    }

    /// How many text edits the note had (typing, line breaks, deleting,
    /// paste, a task toggle, undo and redo), not counting the ones that only
    /// rearrange it (a list item dropped, an image resized) or replace it
    /// ([`Self::set_text`]). The window's auto-size follows only these.
    pub fn text_edits(&self) -> u64 {
        self.text_edits
    }

    /// The pointer left the editor (the window, or onto the title bar, the
    /// pill or a popup) or the note scrolled under it: drop the hover state
    /// (drag handle, its wash, image and code buttons) that no mouse-move in
    /// the editor will clear.
    pub fn clear_hover(&mut self, cx: &mut Context<Self>) {
        let hovered = self.hovered_item.take().is_some()
            | self.hovered_image.take().is_some()
            | self.hovered_code.take().is_some()
            | self.hovered_result.take().is_some();
        self.hovered_since = None;
        self.grip_hovered = false;
        if hovered {
            cx.notify();
        }
    }

    pub fn set_font_size(&mut self, size: f32, cx: &mut Context<Self>) {
        self.font_size = size;
        cx.notify();
    }

    /// Where this note's images are saved and resolved. Without it, pasted
    /// images and image files are ignored and image lines show as text.
    pub fn set_assets(&mut self, assets: NoteAssets, cx: &mut Context<Self>) {
        self.assets = Some(assets);
        self.assets_generation += 1;
        self.image_sizes.clear();
        cx.notify();
    }

    /// Copies an image file into the note's assets and inserts a reference
    /// to it on its own line (one undo step).
    pub fn insert_image_file(&mut self, path: &Path, cx: &mut Context<Self>) {
        let Some(assets) = &self.assets else {
            return;
        };
        match assets.import_image(path) {
            Ok(relative) => self.insert_image_line(&relative, cx),
            Err(err) => eprintln!("margin: cannot import {}: {err}", path.display()),
        }
    }

    fn insert_image_line(&mut self, relative: &str, cx: &mut Context<Self>) {
        let line = format!("![]({relative})");
        self.buffer.break_undo_group();
        self.edit(cx, |b| b.insert_line(&line));
        self.buffer.break_undo_group();
    }

    /// The hint shown in an empty note (none while composing with an IME).
    pub fn placeholder(&self) -> Option<&'static str> {
        (self.buffer.is_empty() && self.buffer.marked_range().is_none()).then_some(PLACEHOLDER)
    }

    /// Which formatting applies at the caret (for the formatting bar).
    pub fn format_state(&self) -> FormatState {
        let cursor = self.buffer.cursor();
        let line = self.buffer.line_of(cursor);
        let column = cursor - self.buffer.line_range(line).start;
        self.infos
            .get(line)
            .map(|info| format_state(info, column))
            .unwrap_or_default()
    }

    /// Window-space caret rectangle at byte `offset`, from the last layout.
    /// Tests use it to check that glyphs do not move.
    pub fn offset_bounds(&self, offset: usize) -> Option<Bounds<Pixels>> {
        let layout = self.current_layout()?;
        let (_, _, rect) = layout.caret_rect(offset.min(self.buffer.len()));
        Some(offset_bounds(
            rect,
            self.viewport.content_origin(self.scroll_y),
        ))
    }

    /// Window-space bounds of the caret as drawn, from the last layout.
    pub fn caret_bounds(&self) -> Option<Bounds<Pixels>> {
        let layout = self.current_layout()?;
        let (_, caret) = layout.caret_bounds(self.buffer.cursor());
        Some(offset_bounds(
            caret,
            self.viewport.content_origin(self.scroll_y),
        ))
    }

    /// Window-space bounds of the resize handle of the image on `line`
    /// (its bottom-right corner), from the last layout.
    pub fn image_handle_bounds(&self, line: usize) -> Option<Bounds<Pixels>> {
        let image = self.image_bounds(line)?;
        let side = layout::scaled(IMAGE_HANDLE, px(self.font_size));
        let inset = layout::scaled(5., px(self.font_size));
        Some(Bounds::new(
            point(image.right() - inset - side, image.bottom() - inset - side),
            size(side, side),
        ))
    }

    /// Window-space bounds of the copy button of the code block whose
    /// opening fence is `line`, from the last layout.
    pub fn code_copy_bounds(&self, line: usize) -> Option<Bounds<Pixels>> {
        let layout = self.current_layout()?;
        let block = layout.code_blocks.iter().find(|b| b.lines.start == line)?;
        Some(copy_button_bounds(
            block,
            self.viewport.content_origin(self.scroll_y),
            layout.text_width,
            px(self.font_size),
        ))
    }

    /// Window-space bounds of the image shown for `line`, from the last layout.
    pub fn image_bounds(&self, line: usize) -> Option<Bounds<Pixels>> {
        let layout = self.current_layout()?;
        let line_layout = layout.lines.get(line)?;
        let image = line_layout.image.as_ref()?;
        let origin = self.line_origin(line_layout);
        Some(Bounds::new(
            point(origin.x, origin.y + line_layout.image_top()),
            image.size,
        ))
    }

    /// The selection as byte offsets (`anchor`, `head`); head is the caret.
    pub fn selection(&self) -> (usize, usize) {
        (self.buffer.anchor(), self.buffer.cursor())
    }

    /// Sets the selection (byte offsets, clamped to char boundaries).
    pub fn set_selection(&mut self, anchor: usize, head: usize, cx: &mut Context<Self>) {
        self.buffer.set_selection(anchor, head);
        self.after_motion(cx);
    }

    /// Window-space bounds of the task checkbox on `line`, from the last
    /// layout; `None` when the line is not a task or was never laid out.
    pub fn task_checkbox_bounds(&self, line: usize) -> Option<Bounds<Pixels>> {
        let layout = self.layout.as_ref()?;
        let line_layout = layout.lines.get(line)?;
        let origin = self.line_origin(line_layout);
        line_layout
            .shaped
            .decorations
            .iter()
            .find_map(|decoration| match decoration {
                Decoration::Checkbox { bounds, .. } => Some(offset_bounds(*bounds, origin)),
                _ => None,
            })
    }

    /// Window-space bounds of the result shown for `line`, from the last layout.
    pub fn result_bounds(&self, line: usize) -> Option<Bounds<Pixels>> {
        let layout = self.layout.as_ref()?;
        let line_layout = layout.lines.get(line)?;
        let result = line_layout.result.as_ref()?;
        let origin = self.line_origin(line_layout);
        Some(Bounds::new(
            point(origin.x + layout.text_width - result.width, origin.y),
            size(result.width, line_layout.row_height),
        ))
    }

    /// Vertical scroll offset in pixels.
    pub fn scroll_offset(&self) -> Pixels {
        self.scroll_y
    }

    // ---- model sync ----------------------------------------------------

    /// Re-parses and re-evaluates when the text changed since the last sync.
    fn sync(&mut self) {
        if self.synced_version == Some(self.buffer.version()) {
            return;
        }
        self.synced_version = Some(self.buffer.version());
        self.infos = margin_markdown::parse_document(self.buffer.text());
        self.code_blocks = margin_markdown::code_blocks(&self.infos);
        self.evaluate();
    }

    fn evaluate(&mut self) {
        let text = self.buffer.text();
        let inputs: Vec<LineInput<'_>> = text
            .split('\n')
            .enumerate()
            .map(|(i, line)| match self.infos.get(i) {
                Some(info) => calc_input(line, info),
                None => LineInput {
                    text: line,
                    kind: InputKind::Math,
                },
            })
            .collect();
        self.results = self.calc.evaluate(&inputs);
        self.results_generation += 1;
    }

    /// Runs a buffer edit; on a text change re-syncs, emits `Changed`,
    /// scrolls the caret into view and restarts the caret blink.
    fn edit(&mut self, cx: &mut Context<Self>, f: impl FnOnce(&mut Buffer)) {
        self.apply_edit(cx, true, f);
    }

    /// [`Self::edit`]; `written` counts it in [`Self::text_edits`].
    fn apply_edit(&mut self, cx: &mut Context<Self>, written: bool, f: impl FnOnce(&mut Buffer)) {
        let now = cx.background_executor().now();
        // A pause mid-composition must not split the IME edit into two steps.
        if self.buffer.marked_range().is_none()
            && self
                .last_edit
                .is_some_and(|last| now.duration_since(last) > UNDO_PAUSE)
        {
            self.buffer.break_undo_group();
        }
        let version = self.buffer.version();
        f(&mut self.buffer);
        self.goal_x = None;
        self.autoscroll = true;
        if self.buffer.version() != version {
            self.last_edit = Some(now);
            self.text_edits += u64::from(written);
            self.sync();
            cx.emit(EditorEvent::Changed);
        }
        self.pause_blinking(cx);
        cx.notify();
    }

    /// [`Self::edit`] for edits that leave the caret where it is (a task
    /// toggle, a drag and drop, an image resize): the view stays put.
    fn edit_in_place(&mut self, cx: &mut Context<Self>, f: impl FnOnce(&mut Buffer)) {
        let pending = self.autoscroll;
        self.edit(cx, f);
        self.autoscroll = pending;
    }

    /// [`Self::edit_in_place`] for an edit that only rearranges the note
    /// (a list item dropped, an image resized): one undo step, not a text
    /// edit (see [`Self::text_edits`]).
    fn rearrange(&mut self, cx: &mut Context<Self>, f: impl FnOnce(&mut Buffer)) {
        let pending = self.autoscroll;
        self.buffer.break_undo_group();
        self.apply_edit(cx, false, f);
        self.buffer.break_undo_group();
        self.autoscroll = pending;
    }

    fn after_motion(&mut self, cx: &mut Context<Self>) {
        self.autoscroll = true;
        self.pause_blinking(cx);
        cx.notify();
    }

    fn motion(&mut self, cx: &mut Context<Self>, f: impl FnOnce(&mut Buffer)) {
        f(&mut self.buffer);
        self.goal_x = None;
        self.after_motion(cx);
    }

    fn pause_blinking(&mut self, cx: &mut Context<Self>) {
        self.cursor_visible = true;
        if !self.focused || !self.window_active {
            self.blink_task = None;
            return;
        }
        self.blink_task = Some(cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(BLINK_INTERVAL).await;
                let alive = this.update(cx, |editor, cx| {
                    editor.cursor_visible = !editor.cursor_visible;
                    cx.notify();
                });
                if alive.is_err() {
                    break;
                }
            }
        }));
    }

    // ---- layout ---------------------------------------------------------

    /// Lays out the document for `bounds` (reusing the previous layout when
    /// nothing changed), applies autoscroll and clamps the scroll offset.
    pub(crate) fn prepare_layout(
        &mut self,
        bounds: Bounds<Pixels>,
        window: &mut Window,
    ) -> Rc<DocLayout> {
        self.sync();
        self.viewport.bounds = bounds;
        let text_width = (bounds.size.width - px(theme::EDITOR_PADDING_X * 2.)).max(px(1.));
        let caret = self.caret_context(window);
        let key = LayoutKey {
            version: self.buffer.version(),
            results: self.results_generation,
            text_width,
            font_size: px(self.font_size),
            marked: self.buffer.marked_range(),
            copied: self.copied,
            raw_marker: caret.raw_marker,
            assets: self.assets_generation,
            code_open: caret.code_open,
            code_span: caret.code_span,
            code_copied: self.code_copied,
            image_width: match self.drag {
                Some(DragMode::Image { line, width, .. }) => Some((line, width)),
                _ => None,
            },
            scale_factor: window.scale_factor().to_bits(),
            theme: theme::generation(),
        };
        let layout = match &self.layout {
            Some(layout) if layout.key == key => layout.clone(),
            _ => {
                let layout = Rc::new(self.build_layout(key, window));
                self.layout = Some(layout.clone());
                layout
            }
        };

        let viewport_height = self.scroll_height();
        if self.autoscroll {
            self.autoscroll = false;
            let (_, _, caret) = layout.caret_rect(self.buffer.cursor());
            let margin = px(AUTOSCROLL_MARGIN);
            if caret.top() - margin < self.scroll_y {
                self.scroll_y = caret.top() - margin;
            } else if caret.bottom() + margin > self.scroll_y + viewport_height {
                self.scroll_y = caret.bottom() + margin - viewport_height;
            }
        }
        self.scroll_y = self
            .scroll_y
            .clamp(px(0.), max_scroll(layout.content_height, viewport_height));
        layout
    }

    /// Height the text can scroll through (see [`Viewport::text_height`]).
    fn scroll_height(&self) -> Pixels {
        self.viewport.text_height()
    }

    /// What the caret reveals, while focused (Obsidian-style): the markers
    /// of its line when it is in a list marker or on a heading line, the
    /// fences of its code block, the backticks of its inline code. An image
    /// line never shows its source.
    fn caret_context(&self, window: &Window) -> CaretContext {
        let mut context = CaretContext::default();
        if !self.focus_handle.is_focused(window) {
            return context;
        }
        let cursor = self.buffer.cursor();
        let line = self.buffer.line_of(cursor);
        let column = cursor - self.buffer.line_range(line).start;
        let Some(info) = self.infos.get(line) else {
            return context;
        };
        let raw = caret_in_list_marker(info, column) || matches!(info.kind, LineKind::Heading(_));
        context.raw_marker = raw.then_some(line);
        let line_count = self.buffer.line_count();
        context.code_open = self
            .code_blocks
            .iter()
            .find(|block| block.lines(line_count).contains(&line))
            .map(|block| block.open);
        context.code_span = info
            .spans
            .iter()
            .position(|span| {
                span.style == InlineStyle::Code
                    && span.range.start <= column
                    && column <= span.range.end
            })
            .map(|index| (line, index.min(u16::MAX as usize) as u16));
        context
    }

    /// Pixel size of the image `relative` refers to, read from the file
    /// header and cached until the file changes; `None` when it does not
    /// resolve, exist or read. A missing file is not cached, so an image
    /// that appears later shows on the next layout.
    fn image_size(&mut self, relative: &str) -> Option<(PathBuf, (u32, u32))> {
        let path = self.assets.as_ref()?.resolve(relative)?;
        let Ok(modified) = std::fs::metadata(&path).and_then(|meta| meta.modified()) else {
            self.image_sizes.remove(&path);
            return None;
        };
        let size = match self.image_sizes.get(&path) {
            Some(&(at, size)) if at == modified => size,
            _ => {
                // Photos are often stored sideways with an EXIF rotation,
                // which the decoder applies: swap the header's axes too.
                let rotated = {
                    use std::io::Read as _;
                    let mut header = Vec::with_capacity(64 * 1024);
                    std::fs::File::open(&path)
                        .and_then(|file| file.take(64 * 1024).read_to_end(&mut header))
                        .is_ok()
                        && exif_swaps_axes(&header)
                };
                let size = imagesize::size(&path).ok().map(|s| {
                    let (w, h) = (s.width as u32, s.height as u32);
                    if rotated { (h, w) } else { (w, h) }
                });
                self.image_sizes.insert(path.clone(), (modified, size));
                size
            }
        };
        size.map(|size| (path, size))
    }

    fn build_layout(&mut self, key: LayoutKey, window: &mut Window) -> DocLayout {
        let base_size = key.font_size;
        let text_width = key.text_width;
        let marked = key.marked.clone();
        let scale_factor = f32::from_bits(key.scale_factor);
        let default_info = LineInfo {
            kind: LineKind::Paragraph,
            indent: 0,
            marker: 0..0,
            content: 0..0,
            spans: Vec::new(),
        };
        // Image lines are rare: resolve them before the pass borrows the text.
        let image_refs: Vec<(usize, String, Option<u32>)> = self
            .buffer
            .text()
            .split('\n')
            .enumerate()
            .filter_map(|(i, line)| {
                margin_markdown::image_ref(line)
                    .map(|path| (i, line[path].to_owned(), margin_markdown::image_width(line)))
            })
            .collect();
        let mut images: HashMap<usize, (Arc<Path>, Size<Pixels>)> = HashMap::new();
        // Only references drawn as pictures act as one unit in the buffer.
        let mut shown = HashSet::new();
        for (i, relative, width) in image_refs {
            if let Some((file, pixels)) = self.image_size(&relative) {
                shown.insert(relative);
                let width = match key.image_width {
                    Some((line, width)) if line == i => Some(width),
                    _ => width.map(|width| px(width as f32)),
                };
                let size = match width {
                    Some(width) => image_at_width(pixels, width, text_width),
                    None => {
                        let max_height = base_size * theme::IMAGE_MAX_HEIGHT;
                        fit_image(pixels, scale_factor, text_width, max_height)
                    }
                };
                images.insert(i, (Arc::from(file.as_path()), size));
            }
        }
        self.buffer.set_shown_images(shown);
        let text = self.buffer.text();
        let line_count = self.buffer.line_count();
        let levels = margin_markdown::list_levels(&self.infos);
        let result_color = theme::result().into();
        let code_pad = layout::scaled(layout::CODE_PAD_Y, base_size);
        let code_margin = layout::scaled(layout::CODE_MARGIN, base_size);
        let label_size = layout::scaled(CODE_LABEL_SIZE, base_size);
        let label_color = theme::text_dim().into();
        let mut code_blocks: Vec<CodeBlockLayout> = Vec::with_capacity(self.code_blocks.len());
        let mut next_block = self.code_blocks.iter().peekable();
        // The block being laid out: its lines and its top.
        let mut open_block: Option<(Range<usize>, Pixels)> = None;
        let mut after_block = false;
        let mut pass = self.line_cache.pass();
        let mut lines = Vec::with_capacity(line_count);
        let mut line_starts = Vec::with_capacity(line_count);
        let mut y = px(0.);
        // Height of the rows only the caret reveals.
        let mut revealed = px(0.);
        let mut start = 0;
        let mut previous: Option<LineKind> = None;
        for (i, line_text) in text.split('\n').enumerate() {
            let info = self.infos.get(i).unwrap_or(&default_info);
            let result = self.results.get(i).and_then(Option::as_ref).map(|r| {
                let display = if self.copied == Some(i) {
                    "Copied"
                } else {
                    r.display.as_str()
                };
                let line = layout::shape_plain(
                    display,
                    layout::result_font(),
                    result_color,
                    base_size,
                    window,
                );
                let width = line.width;
                ResultLayout { line, width }
            });
            let wrap_width = match &result {
                Some(result) => text_width - result.width - px(layout::RESULT_GAP),
                None => text_width,
            };
            let line_marked = marked.as_ref().and_then(|m| {
                let end = start + line_text.len();
                (m.start >= start && m.end <= end).then(|| m.start - start..m.end - start)
            });
            let raw = key.raw_marker == Some(i);
            let image = images.remove(&i);
            let is_image_line = margin_markdown::image_ref(line_text).is_some();
            let shaped = pass.get(
                layout::LineRequest {
                    text: line_text,
                    info,
                    base_size,
                    wrap_width,
                    full_width: text_width,
                    marked: line_marked,
                    flags: LineFlags {
                        result: result.is_some(),
                        raw_marker: raw,
                        dimmed: is_image_line && image.is_none(),
                        level: levels.get(i).copied().unwrap_or(0).min(u8::MAX as usize) as u8,
                        open_code_span: key
                            .code_span
                            .filter(|&(line, _)| line == i)
                            .map(|(_, span)| span),
                    },
                },
                window,
            );
            if let Some(previous) = previous {
                y += layout::gap_between(previous, info.kind, base_size);
            }
            if std::mem::take(&mut after_block) {
                y += code_margin;
            }
            previous = Some(info.kind);
            if next_block.peek().is_some_and(|block| block.open == i)
                && let Some(block) = next_block.next()
            {
                if i > 0 {
                    y += code_margin;
                }
                y += code_pad;
                open_block = Some((block.lines(line_count), y - code_pad));
            }
            // A fence outside the caret's block collapses into the padding.
            let block_fence = info.kind == LineKind::Fence && open_block.is_some();
            let collapsed_fence =
                block_fence && key.code_open != open_block.as_ref().map(|(lines, _)| lines.start);
            let line = LineLayout {
                y,
                row_height: layout::line_row_height(info.kind, base_size, i + 1 == line_count),
                font_size: layout::line_font_size(info.kind, base_size),
                shaped,
                result,
                text_hidden: collapsed_fence || image.is_some(),
                image: image.map(|(path, size)| ImageBlock { path, size }),
            };
            if block_fence && !collapsed_fence {
                revealed += line.text_height();
            }
            y += line.height();
            if let Some((block_lines, top)) = open_block.take_if(|(lines, _)| lines.end == i + 1) {
                y += code_pad;
                let open_text = self.buffer.line_text(block_lines.start);
                let label = margin_markdown::fence_language(open_text).map(|language| {
                    layout::shape_plain(
                        language,
                        gpui_kit::font(layout::BODY_FONT),
                        label_color,
                        label_size,
                        window,
                    )
                });
                let copied = key.code_copied == Some(block_lines.start);
                let copy = layout::shape_plain(
                    if copied { "Copied" } else { "Copy" },
                    gpui_kit::font(layout::BODY_FONT),
                    label_color,
                    label_size,
                    window,
                );
                code_blocks.push(CodeBlockLayout {
                    lines: block_lines,
                    top,
                    bottom: y,
                    label,
                    copy,
                });
                after_block = true;
            }
            lines.push(line);
            line_starts.push(start);
            start += line_text.len() + 1;
        }
        DocLayout {
            key,
            lines,
            line_starts,
            content_height: y,
            resting_height: y - revealed,
            text_width,
            code_blocks,
        }
    }

    /// Layout matching the current text, if one exists.
    fn current_layout(&self) -> Option<Rc<DocLayout>> {
        self.layout
            .clone()
            .filter(|layout| layout.key.version == self.buffer.version())
    }

    fn line_origin(&self, line: &LineLayout) -> Point<Pixels> {
        let origin = self.viewport.content_origin(self.scroll_y);
        point(origin.x, origin.y + line.y)
    }

    /// Text offset closest to a window position.
    fn offset_for_position(&self, position: Point<Pixels>) -> usize {
        let Some(layout) = self.current_layout() else {
            return self.buffer.cursor();
        };
        let origin = self.viewport.content_origin(self.scroll_y);
        let local = position - origin;
        if local.y < px(0.) {
            return 0;
        }
        if local.y >= layout.content_height {
            return self.buffer.len();
        }
        let line = layout.line_at_y(local.y);
        let line_layout = &layout.lines[line];
        if line_layout.image.is_none() && local.y - line_layout.y >= line_layout.text_height() {
            // Below a collapsed fence: the end of its line.
            return layout.line_starts[line] + line_layout.shaped.len();
        }
        let row = (((local.y - line_layout.y) / line_layout.row_height).floor() as usize)
            .min(line_layout.shaped.rows() - 1);
        layout.offset_at(line, row, local.x)
    }

    /// Line of the checkbox under a window position.
    fn checkbox_at(&self, position: Point<Pixels>) -> Option<usize> {
        let layout = self.current_layout()?;
        let line = self.line_at_window_y(&layout, position.y)?;
        self.task_checkbox_bounds(line)
            .filter(|bounds| bounds.dilate(px(5.)).contains(&position))
            .map(|_| line)
    }

    /// Line of the margin result under a window position.
    fn result_at(&self, position: Point<Pixels>) -> Option<usize> {
        let layout = self.current_layout()?;
        let line = self.line_at_window_y(&layout, position.y)?;
        self.result_bounds(line)
            .filter(|bounds| bounds.dilate(px(4.)).contains(&position))
            .map(|_| line)
    }

    fn line_at_window_y(&self, layout: &DocLayout, y: Pixels) -> Option<usize> {
        let local = y - self.viewport.content_origin(self.scroll_y).y;
        (local >= px(0.) && local < layout.content_height).then(|| layout.line_at_y(local))
    }

    // ---- motions ----------------------------------------------------------

    /// Up/down by visual row, keeping the goal x.
    fn move_vertically(&mut self, down: bool, extend: bool, cx: &mut Context<Self>) {
        let Some(layout) = self.current_layout() else {
            // Not laid out yet: fall back to logical lines.
            if down {
                self.buffer.move_line_end(extend);
            } else {
                self.buffer.move_line_start(extend);
            }
            return self.after_motion(cx);
        };
        let selection = self.buffer.selection();
        let from = match (extend || selection.is_empty(), down) {
            (true, _) => self.buffer.cursor(),
            (false, true) => selection.end,
            (false, false) => selection.start,
        };
        let (line, row, caret) = layout.caret_rect(from);
        let goal_x = self.goal_x.unwrap_or(caret.left());
        let rows = |line: usize| layout.rows(line);
        let target = if down {
            if row + 1 < rows(line) {
                Some((line, row + 1))
            } else if line + 1 < layout.lines.len() {
                Some((line + 1, 0))
            } else {
                None
            }
        } else if row > 0 {
            Some((line, row - 1))
        } else if line > 0 {
            Some((line - 1, rows(line - 1) - 1))
        } else {
            None
        };
        let offset = match target {
            Some((line, row)) => layout.offset_at(line, row, goal_x),
            None if down => self.buffer.len(),
            None => 0,
        };
        self.buffer.move_to(offset, extend);
        self.goal_x = Some(goal_x);
        self.after_motion(cx);
    }

    /// ⌘← / ⌘→ over the visual (soft-wrapped) row.
    fn move_to_row_edge(&mut self, end: bool, extend: bool, cx: &mut Context<Self>) {
        let Some(layout) = self.current_layout() else {
            return self.motion(cx, |b| {
                if end {
                    b.move_line_end(extend)
                } else {
                    b.move_line_start(extend)
                }
            });
        };
        let (line, row, _) = layout.caret_rect(self.buffer.cursor());
        let shaped = &layout.lines[line].shaped;
        let range = shaped.row_range(row);
        let index = if layout.lines[line].image.is_some() {
            // Beside an image: its left or right edge.
            if end { shaped.len() } else { 0 }
        } else if !end {
            range.start
        } else if row + 1 == shaped.rows() {
            range.end
        } else {
            shaped.index_at(row, px(f32::MAX / 4.))
        };
        let offset = layout.line_starts[line] + index;
        self.motion(cx, |b| b.move_to(offset, extend));
    }

    // ---- actions ------------------------------------------------------------

    fn move_left(&mut self, _: &MoveLeft, _: &mut Window, cx: &mut Context<Self>) {
        self.motion(cx, |b| b.move_left(false));
    }
    fn move_right(&mut self, _: &MoveRight, _: &mut Window, cx: &mut Context<Self>) {
        self.motion(cx, |b| b.move_right(false));
    }
    fn select_left(&mut self, _: &SelectLeft, _: &mut Window, cx: &mut Context<Self>) {
        self.motion(cx, |b| b.move_left(true));
    }
    fn select_right(&mut self, _: &SelectRight, _: &mut Window, cx: &mut Context<Self>) {
        self.motion(cx, |b| b.move_right(true));
    }
    fn move_up(&mut self, _: &MoveUp, _: &mut Window, cx: &mut Context<Self>) {
        self.move_vertically(false, false, cx);
    }
    fn move_down(&mut self, _: &MoveDown, _: &mut Window, cx: &mut Context<Self>) {
        self.move_vertically(true, false, cx);
    }
    fn select_up(&mut self, _: &SelectUp, _: &mut Window, cx: &mut Context<Self>) {
        self.move_vertically(false, true, cx);
    }
    fn select_down(&mut self, _: &SelectDown, _: &mut Window, cx: &mut Context<Self>) {
        self.move_vertically(true, true, cx);
    }
    fn move_word_left(&mut self, _: &MoveWordLeft, _: &mut Window, cx: &mut Context<Self>) {
        self.motion(cx, |b| b.move_word_left(false));
    }
    fn move_word_right(&mut self, _: &MoveWordRight, _: &mut Window, cx: &mut Context<Self>) {
        self.motion(cx, |b| b.move_word_right(false));
    }
    fn select_word_left(&mut self, _: &SelectWordLeft, _: &mut Window, cx: &mut Context<Self>) {
        self.motion(cx, |b| b.move_word_left(true));
    }
    fn select_word_right(&mut self, _: &SelectWordRight, _: &mut Window, cx: &mut Context<Self>) {
        self.motion(cx, |b| b.move_word_right(true));
    }
    fn move_line_start(&mut self, _: &MoveLineStart, _: &mut Window, cx: &mut Context<Self>) {
        self.move_to_row_edge(false, false, cx);
    }
    fn move_line_end(&mut self, _: &MoveLineEnd, _: &mut Window, cx: &mut Context<Self>) {
        self.move_to_row_edge(true, false, cx);
    }
    fn select_line_start(&mut self, _: &SelectLineStart, _: &mut Window, cx: &mut Context<Self>) {
        self.move_to_row_edge(false, true, cx);
    }
    fn select_line_end(&mut self, _: &SelectLineEnd, _: &mut Window, cx: &mut Context<Self>) {
        self.move_to_row_edge(true, true, cx);
    }
    fn move_doc_start(&mut self, _: &MoveDocStart, _: &mut Window, cx: &mut Context<Self>) {
        self.motion(cx, |b| b.move_doc_start(false));
    }
    fn move_doc_end(&mut self, _: &MoveDocEnd, _: &mut Window, cx: &mut Context<Self>) {
        self.motion(cx, |b| b.move_doc_end(false));
    }
    fn select_doc_start(&mut self, _: &SelectDocStart, _: &mut Window, cx: &mut Context<Self>) {
        self.motion(cx, |b| b.move_doc_start(true));
    }
    fn select_doc_end(&mut self, _: &SelectDocEnd, _: &mut Window, cx: &mut Context<Self>) {
        self.motion(cx, |b| b.move_doc_end(true));
    }
    fn select_all(&mut self, _: &SelectAll, _: &mut Window, cx: &mut Context<Self>) {
        self.motion(cx, Buffer::select_all);
    }

    fn backspace(&mut self, _: &Backspace, _: &mut Window, cx: &mut Context<Self>) {
        self.edit(cx, Buffer::backspace);
    }
    fn delete(&mut self, _: &Delete, _: &mut Window, cx: &mut Context<Self>) {
        self.edit(cx, Buffer::delete_forward);
    }
    fn delete_word_backward(
        &mut self,
        _: &DeleteWordBackward,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.edit(cx, Buffer::delete_word_backward);
    }
    fn delete_to_line_start(
        &mut self,
        _: &DeleteToLineStart,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.edit(cx, Buffer::delete_to_line_start);
    }
    fn newline(&mut self, _: &Newline, _: &mut Window, cx: &mut Context<Self>) {
        self.edit(cx, Buffer::newline);
    }
    fn indent(&mut self, _: &Indent, _: &mut Window, cx: &mut Context<Self>) {
        self.edit(cx, Buffer::indent);
    }
    fn outdent(&mut self, _: &Outdent, _: &mut Window, cx: &mut Context<Self>) {
        self.edit(cx, Buffer::outdent);
    }
    fn undo(&mut self, _: &Undo, _: &mut Window, cx: &mut Context<Self>) {
        self.edit(cx, |b| {
            b.undo();
        });
    }
    fn redo(&mut self, _: &Redo, _: &mut Window, cx: &mut Context<Self>) {
        self.edit(cx, |b| {
            b.redo();
        });
    }

    fn copy(&mut self, _: &Copy, _: &mut Window, cx: &mut Context<Self>) {
        let selected = self.buffer.selected_text();
        if !selected.is_empty() {
            cx.write_to_clipboard(ClipboardItem::new_string(selected.to_owned()));
        }
    }
    fn cut(&mut self, _: &Cut, _: &mut Window, cx: &mut Context<Self>) {
        let selected = self.buffer.selected_text();
        if !selected.is_empty() {
            cx.write_to_clipboard(ClipboardItem::new_string(selected.to_owned()));
            self.edit(cx, |b| b.insert(""));
        }
    }
    /// ⌘V: text as typed; image data (a screenshot) is saved beside the note
    /// and inserted as an image line.
    fn paste(&mut self, _: &Paste, _: &mut Window, cx: &mut Context<Self>) {
        let Some(item) = cx.read_from_clipboard() else {
            return;
        };
        let image = item.entries().iter().find_map(|entry| match entry {
            ClipboardEntry::Image(image) => Some(image),
            _ => None,
        });
        if let (Some(image), Some(assets)) = (image, &self.assets) {
            match assets.save_image(image.bytes(), image.format().extension()) {
                Ok(relative) => return self.insert_image_line(&relative, cx),
                Err(err) => eprintln!("margin: cannot save the pasted image: {err}"),
            }
        }
        let Some(text) = item.text() else {
            return;
        };
        let text = text.replace("\r\n", "\n").replace('\r', "\n");
        self.buffer.break_undo_group();
        self.edit(cx, |b| b.insert(&text));
        self.buffer.break_undo_group();
    }

    fn inline(&mut self, command: InlineCommand, cx: &mut Context<Self>) {
        self.edit(cx, |b| b.toggle_inline(command));
    }
    fn block(&mut self, command: BlockCommand, cx: &mut Context<Self>) {
        self.edit(cx, |b| b.toggle_block(command));
    }
    fn bold(&mut self, _: &Bold, _: &mut Window, cx: &mut Context<Self>) {
        self.inline(InlineCommand::Bold, cx);
    }
    fn italic(&mut self, _: &Italic, _: &mut Window, cx: &mut Context<Self>) {
        self.inline(InlineCommand::Italic, cx);
    }
    fn code(&mut self, _: &Code, _: &mut Window, cx: &mut Context<Self>) {
        self.inline(InlineCommand::Code, cx);
    }
    fn strike(&mut self, _: &Strike, _: &mut Window, cx: &mut Context<Self>) {
        self.inline(InlineCommand::Strike, cx);
    }
    fn heading1(&mut self, _: &Heading1, _: &mut Window, cx: &mut Context<Self>) {
        self.block(BlockCommand::Heading(1), cx);
    }
    fn heading2(&mut self, _: &Heading2, _: &mut Window, cx: &mut Context<Self>) {
        self.block(BlockCommand::Heading(2), cx);
    }
    fn heading3(&mut self, _: &Heading3, _: &mut Window, cx: &mut Context<Self>) {
        self.block(BlockCommand::Heading(3), cx);
    }
    fn ordered_list(&mut self, _: &OrderedList, _: &mut Window, cx: &mut Context<Self>) {
        self.block(BlockCommand::Ordered, cx);
    }
    fn bullet_list(&mut self, _: &BulletList, _: &mut Window, cx: &mut Context<Self>) {
        self.block(BlockCommand::Bullet, cx);
    }
    fn task_list(&mut self, _: &TaskList, _: &mut Window, cx: &mut Context<Self>) {
        self.block(BlockCommand::Task, cx);
    }
    fn toggle_task_at_cursor(&mut self, _: &ToggleTask, _: &mut Window, cx: &mut Context<Self>) {
        let line = self.buffer.line_of(self.buffer.cursor());
        self.toggle_task(line, cx);
    }
    fn body_text(&mut self, _: &BodyText, _: &mut Window, cx: &mut Context<Self>) {
        self.edit(cx, Buffer::clear_heading);
    }
    fn link(&mut self, _: &Link, _: &mut Window, cx: &mut Context<Self>) {
        self.edit(cx, Buffer::insert_link);
    }
    fn quote(&mut self, _: &Quote, _: &mut Window, cx: &mut Context<Self>) {
        self.block(BlockCommand::Quote, cx);
    }
    fn code_block(&mut self, _: &CodeBlock, _: &mut Window, cx: &mut Context<Self>) {
        self.edit(cx, Buffer::toggle_code_block);
    }
    fn insert_image(&mut self, _: &InsertImage, _: &mut Window, cx: &mut Context<Self>) {
        cx.emit(EditorEvent::PickImage);
    }

    /// Image files dropped on the editor are imported like picked ones.
    fn drop_paths(&mut self, paths: &ExternalPaths, _: &mut Window, cx: &mut Context<Self>) {
        for path in paths.paths() {
            let is_image = path
                .extension()
                .and_then(|ext| ext.to_str())
                .is_some_and(|ext| IMAGE_EXTENSIONS.contains(&ext.to_ascii_lowercase().as_str()));
            if is_image {
                self.insert_image_file(path, cx);
            }
        }
    }

    /// Esc cancels IME composition; otherwise it propagates (the workspace hides).
    fn cancel(&mut self, _: &Cancel, _: &mut Window, cx: &mut Context<Self>) {
        match self.buffer.marked_range() {
            Some(marked) => self.edit(cx, |b| {
                b.replace_range(marked, "");
                b.unmark();
            }),
            None => cx.propagate(),
        }
    }

    fn show_character_palette(
        &mut self,
        _: &ShowCharacterPalette,
        window: &mut Window,
        _: &mut Context<Self>,
    ) {
        window.show_character_palette();
    }

    // ---- mouse ----------------------------------------------------------

    fn mouse_down(&mut self, event: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        window.focus(&self.focus_handle, cx);
        self.buffer.break_undo_group();
        if let Some(line) = self.checkbox_at(event.position) {
            self.toggle_task(line, cx);
            return;
        }
        if let Some(open) = self.code_copy_at(event.position) {
            self.copy_code_block(open, cx);
            return;
        }
        if let Some(line) = self.image_handle_at(event.position)
            && let Some(image) = self.image_bounds(line)
        {
            self.drag = Some(DragMode::Image {
                line,
                start: image.size.width,
                width: image.size.width,
            });
            return cx.notify();
        }
        if let Some(line) = self.grip_at(event.position)
            && let Some(layout) = self.current_layout()
        {
            let origin = self.line_origin(&layout.lines[line]);
            self.drag = Some(DragMode::Item {
                line,
                grab: event.position - origin,
                pointer: event.position,
                drop: None,
            });
            cx.emit(EditorEvent::DragStarted);
            return cx.notify();
        }
        if let Some(line) = self.result_at(event.position) {
            self.copy_result(line, cx);
            return;
        }
        let offset = self.offset_for_position(event.position);
        self.goal_x = None;
        let before = self.buffer.selection();
        match event.click_count {
            1 => {
                self.buffer.move_to(offset, event.modifiers.shift);
                self.drag = Some(DragMode::Char);
            }
            2 => {
                // An image line is one word.
                let word = match self.buffer.block_line(offset) {
                    Some(line) => self.buffer.line_range(line),
                    None => self.buffer.word_range_at(offset),
                };
                self.buffer.set_selection(word.start, word.end);
                self.drag = Some(DragMode::Word(word));
            }
            _ => {
                let line = self.buffer.line_of(offset);
                let range = self.full_line_range(line);
                self.buffer.set_selection(range.start, range.end);
                self.drag = Some(DragMode::Line(range));
            }
        }
        // Only a click that moves the caret brings it into view.
        if self.buffer.selection() != before {
            self.after_motion(cx);
        } else {
            self.pause_blinking(cx);
            cx.notify();
        }
    }

    fn mouse_move(&mut self, event: &MouseMoveEvent, _: &mut Window, cx: &mut Context<Self>) {
        let hovered = self.result_at(event.position);
        if hovered != self.hovered_result {
            self.hovered_result = hovered;
            cx.notify();
        }
        let item = self.list_item_at(event.position);
        if item != self.hovered_item {
            self.hovered_item = item;
            self.hovered_since = item.map(|_| Instant::now());
            cx.notify();
        }
        let on_grip = self.grip_at(event.position).is_some();
        if on_grip != self.grip_hovered {
            self.grip_hovered = on_grip;
            cx.notify();
        }
        let image = self.image_line_at(event.position);
        if image != self.hovered_image {
            self.hovered_image = image;
            cx.notify();
        }
        let code = self.code_block_at(event.position);
        if code != self.hovered_code {
            self.hovered_code = code;
            cx.notify();
        }
        let Some(drag) = self.drag.clone() else {
            return;
        };
        if event.pressed_button != Some(MouseButton::Left) {
            self.drag = None;
            return cx.notify();
        }
        let offset = self.offset_for_position(event.position);
        match drag {
            DragMode::Item { line, grab, .. } => {
                let drop = self.resolve_item_drop(line, event.position);
                self.drag = Some(DragMode::Item {
                    line,
                    grab,
                    pointer: event.position,
                    drop,
                });
                return cx.notify();
            }
            DragMode::Image { line, start, width } => {
                let Some(image) = self.image_bounds(line) else {
                    return;
                };
                let max = self
                    .layout
                    .as_ref()
                    .map_or(width, |layout| layout.text_width);
                let new = (event.position.x - image.left())
                    .clamp(px(MIN_IMAGE_WIDTH).min(max), max)
                    .round();
                if new != width {
                    self.drag = Some(DragMode::Image {
                        line,
                        start,
                        width: new,
                    });
                    cx.notify();
                }
                return;
            }
            DragMode::Char => self.buffer.move_to(offset, true),
            DragMode::Word(origin) => {
                let word = self.buffer.word_range_at(offset);
                self.extend_by_unit(origin, word);
            }
            DragMode::Line(origin) => {
                let line = self.full_line_range(self.buffer.line_of(offset));
                self.extend_by_unit(origin, line);
            }
        }
        self.after_motion(cx);
    }

    fn mouse_up(&mut self, _: &MouseUpEvent, _: &mut Window, cx: &mut Context<Self>) {
        match self.drag.take() {
            Some(DragMode::Item { line, drop, .. }) => {
                if let Some(drop) = drop {
                    self.rearrange(cx, |b| {
                        b.move_list_item(line, drop);
                    });
                }
                cx.notify();
            }
            Some(DragMode::Image { line, start, width }) => {
                // A click on the handle without a drag leaves the note alone.
                if width != start {
                    self.rearrange(cx, |b| {
                        b.set_image_width(line, f32::from(width).round() as u32);
                    });
                }
                cx.notify();
            }
            _ => {}
        }
    }

    /// Image line whose picture is under a window position.
    fn image_line_at(&self, position: Point<Pixels>) -> Option<usize> {
        let layout = self.current_layout()?;
        let line = self.line_at_window_y(&layout, position.y)?;
        self.image_bounds(line)
            .filter(|bounds| bounds.contains(&position))
            .map(|_| line)
    }

    /// Image line whose resize handle is under a window position.
    fn image_handle_at(&self, position: Point<Pixels>) -> Option<usize> {
        let line = self.image_line_at(position)?;
        self.image_handle_bounds(line)
            .filter(|bounds| bounds.dilate(px(4.)).contains(&position))
            .map(|_| line)
    }

    /// Opening fence of the code block under a window position.
    fn code_block_at(&self, position: Point<Pixels>) -> Option<usize> {
        let layout = self.current_layout()?;
        let origin = self.viewport.content_origin(self.scroll_y);
        layout
            .code_blocks
            .iter()
            .find(|block| code_block_bounds(block, origin, layout.text_width).contains(&position))
            .map(|block| block.lines.start)
    }

    /// Opening fence of the code block whose copy button is under a
    /// window position.
    fn code_copy_at(&self, position: Point<Pixels>) -> Option<usize> {
        let open = self.code_block_at(position)?;
        self.code_copy_bounds(open)
            .filter(|bounds| bounds.contains(&position))
            .map(|_| open)
    }

    /// Copies the body of the code block opening at line `open` (without
    /// its fences) and flashes "Copied" on its button.
    fn copy_code_block(&mut self, open: usize, cx: &mut Context<Self>) {
        let Some(block) = self.code_blocks.iter().find(|b| b.open == open) else {
            return;
        };
        let body = block.body(self.buffer.line_count());
        let text = if body.is_empty() {
            String::new()
        } else {
            let start = self.buffer.line_range(body.start).start;
            let end = self.buffer.line_range(body.end - 1).end;
            self.buffer.text()[start..end].to_owned()
        };
        cx.write_to_clipboard(ClipboardItem::new_string(text));
        self.code_copied = Some(open);
        self.code_copied_task = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(COPIED_FLASH).await;
            this.update(cx, |editor, cx| {
                editor.code_copied = None;
                cx.notify();
            })
            .ok();
        }));
        cx.notify();
    }

    /// List line under a window position (any x), while its markers are
    /// drawn (not raw): the line that shows a drag handle.
    fn list_item_at(&self, position: Point<Pixels>) -> Option<usize> {
        let layout = self.current_layout()?;
        let line = self.line_at_window_y(&layout, position.y)?;
        self.grip_bounds(line).map(|_| line)
    }

    /// Line whose drag handle is under a window position.
    fn grip_at(&self, position: Point<Pixels>) -> Option<usize> {
        let line = self.list_item_at(position)?;
        self.grip_bounds(line)
            .filter(|bounds| bounds.dilate(px(3.)).contains(&position))
            .map(|_| line)
    }

    /// Window-space bounds of the ⠿ handle of list item `line`, left of its
    /// marker column; `None` for other lines and raw markers.
    pub fn grip_bounds(&self, line: usize) -> Option<Bounds<Pixels>> {
        let layout = self.current_layout()?;
        let line_layout = layout.lines.get(line)?;
        if !line_layout.shaped.marker_hidden {
            return None;
        }
        let side = layout::scaled(GRIP_SIZE, px(self.font_size));
        let origin = self.line_origin(line_layout);
        Some(Bounds::new(
            point(
                origin.x + line_layout.shaped.marker_x
                    - side
                    - layout::scaled(4., px(self.font_size)),
                origin.y + (line_layout.row_height - side) / 2.,
            ),
            size(side, side),
        ))
    }

    /// Where dragged item `line` lands for a pointer at `position`: the
    /// line under it, how far down that line it is and whether it is right
    /// of the line's text start, resolved by `Buffer::resolve_drop`.
    fn resolve_item_drop(&self, line: usize, position: Point<Pixels>) -> Option<ItemDrop> {
        let layout = self.current_layout()?;
        let origin = self.viewport.content_origin(self.scroll_y);
        let local = position.y - origin.y;
        if local >= layout.content_height {
            return self.buffer.resolve_drop(
                line,
                layout.lines.len(),
                0.,
                false,
                &self.code_blocks,
            );
        }
        let target = layout.line_at_y(local.max(px(0.)));
        let row = &layout.lines[target];
        let fraction = ((local - row.y) / row.height().max(px(1.))).clamp(0., 1.);
        let past_text = position.x > origin.x + row.shaped.indent;
        self.buffer
            .resolve_drop(line, target, fraction, past_text, &self.code_blocks)
    }

    /// What a pending drop shows, in window coordinates: the row it nests
    /// under, or the line it would be inserted at.
    fn drop_indicator(&self) -> Option<DropIndicator> {
        let Some(DragMode::Item {
            drop: Some(drop), ..
        }) = self.drag
        else {
            return None;
        };
        let layout = self.current_layout()?;
        let base = px(self.font_size);
        let levels = margin_markdown::list_levels(&self.infos);
        let origin = self.viewport.content_origin(self.scroll_y);
        match drop {
            ItemDrop::Nest { under, .. } => {
                let row = layout.lines.get(under)?;
                let x = row.shaped.marker_x - layout::scaled(6., base);
                Some(DropIndicator::Row(Bounds::new(
                    point(origin.x + x, origin.y + row.y - px(3.)),
                    size(layout.text_width - x + px(6.), row.height() + px(6.)),
                )))
            }
            ItemDrop::Sibling { before, indent } => {
                let y = match layout.lines.get(before) {
                    Some(next) if before > 0 => {
                        let prev = &layout.lines[before - 1];
                        (prev.y + prev.height() + next.y) / 2.
                    }
                    Some(next) => next.y,
                    None => layout.content_height,
                };
                // The marker column of the nearest list line at the drop's
                // indent: the line it lands before, else the closest above.
                let is_list_at = |l: usize| {
                    let text = self.buffer.line_text(l);
                    matches!(
                        self.infos.get(l).map(|info| info.kind),
                        Some(LineKind::Bullet | LineKind::Ordered(_) | LineKind::Task { .. })
                    ) && text.len() - text.trim_start_matches([' ', '\t']).len() == indent
                };
                let count = self.infos.len();
                let level = (before < count)
                    .then_some(before)
                    .into_iter()
                    .chain((0..before.min(count)).rev())
                    .find(|&l| is_list_at(l))
                    .map_or(indent / 2, |l| levels[l]);
                let x = layout::marker_x(level.min(u8::MAX as usize) as u8, base);
                Some(DropIndicator::Line(Bounds::new(
                    point(origin.x + x, origin.y + y - px(1.)),
                    size(layout.text_width - x, px(2.)),
                )))
            }
        }
    }

    fn scroll_wheel(&mut self, event: &ScrollWheelEvent, _: &mut Window, cx: &mut Context<Self>) {
        let line_height = layout::row_height(px(self.font_size));
        // Horizontal movement belongs to the workspace swipe.
        let dy = event.delta.pixel_delta(line_height).y;
        if dy == px(0.) {
            return;
        }
        let max_scroll = self.layout.as_ref().map_or(px(0.), |layout| {
            max_scroll(layout.content_height, self.scroll_height())
        });
        let scroll = (self.scroll_y - dy).clamp(px(0.), max_scroll);
        if scroll != self.scroll_y {
            self.scroll_y = scroll;
            // The rows moved under the pointer.
            self.clear_hover(cx);
            cx.notify();
        }
    }

    /// Line `line` including its trailing newline (for triple-click).
    fn full_line_range(&self, line: usize) -> Range<usize> {
        let range = self.buffer.line_range(line);
        let end = if range.end < self.buffer.len() {
            range.end + 1
        } else {
            range.end
        };
        range.start..end
    }

    /// Selects from the unit the drag started in to the unit under the pointer.
    fn extend_by_unit(&mut self, origin: Range<usize>, current: Range<usize>) {
        if current.start < origin.start {
            self.buffer.set_selection(origin.end, current.start);
        } else {
            self.buffer
                .set_selection(origin.start, current.end.max(origin.end));
        }
    }

    fn copy_result(&mut self, line: usize, cx: &mut Context<Self>) {
        let Some(Some(result)) = self.results.get(line) else {
            return;
        };
        cx.write_to_clipboard(ClipboardItem::new_string(result.copy.clone()));
        self.copied = Some(line);
        self.copied_task = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(COPIED_FLASH).await;
            this.update(cx, |editor, cx| {
                editor.copied = None;
                cx.notify();
            })
            .ok();
        }));
        cx.notify();
    }

    // ---- paint state ------------------------------------------------------

    /// What hovering a list item draws: its handle (also while it is
    /// dragged) and, with the pointer on the handle, a wash behind the
    /// handle alone. A row itself is never highlighted.
    pub fn hover_paint(&self) -> HoverPaint {
        let dragging = match self.drag {
            Some(DragMode::Item { line, .. }) => Some(line),
            _ => None,
        };
        let grip = dragging
            .or(self.hovered_item)
            .and_then(|line| self.grip_bounds(line));
        let grip_wash = grip
            .filter(|_| dragging.is_none() && self.grip_hovered)
            .map(|grip| grip.dilate(px(GRIP_WASH_PAD)));
        HoverPaint { grip, grip_wash }
    }

    /// Whether the caret is drawn (blinking aside): the editor has focus in
    /// the key window. With another app active there is no caret.
    pub fn caret_shown(&self, window: &Window) -> bool {
        self.focus_handle.is_focused(window) && self.window_active
    }

    pub(crate) fn paint_state(&self, window: &Window) -> PaintState {
        let dragging = match self.drag {
            Some(DragMode::Item { line, .. }) => Some(line),
            _ => None,
        };
        let HoverPaint { grip, grip_wash } = self.hover_paint();
        let grip_alpha = match (dragging, self.hovered_since) {
            (None, Some(since)) => {
                (since.elapsed().as_secs_f32() / GRIP_FADE.as_secs_f32()).min(1.)
            }
            _ => 1.,
        };
        let ghost = match self.drag {
            Some(DragMode::Item {
                line,
                grab,
                pointer,
                ..
            }) => Some((line, pointer - grab)),
            _ => None,
        };
        let image_handle = match self.drag {
            Some(DragMode::Image { line, .. }) => Some(line),
            _ => self.hovered_image,
        }
        .and_then(|line| self.image_handle_bounds(line));
        let image_resize = match self.drag {
            Some(DragMode::Image { line, width, .. }) => {
                self.image_bounds(line).map(|image| (image, width))
            }
            _ => None,
        };
        // Fade an edge only while text is scrolled past it.
        let engage = px(EDGE_FADE);
        let strength = match &self.layout {
            Some(layout) => {
                let below = layout.content_height - self.scroll_y - self.scroll_height();
                (
                    (self.scroll_y / engage).clamp(0., 1.),
                    (below / engage).clamp(0., 1.),
                )
            }
            None => (0., 0.),
        };
        let Viewport { bounds, insets } = self.viewport;
        let fade = EdgeFade::new(
            bounds.top().as_f32(),
            bounds.bottom().as_f32(),
            (insets.top.as_f32(), insets.bottom.as_f32()),
            strength,
        );
        PaintState {
            selection: self.buffer.selection(),
            cursor: self.buffer.cursor(),
            show_caret: self.caret_shown(window) && self.cursor_visible,
            origin: self.viewport.content_origin(self.scroll_y),
            hovered_result: self.hovered_result,
            copied: self.copied,
            font_size: px(self.font_size),
            grip,
            grip_alpha,
            grip_wash,
            ghost,
            drop: self.drop_indicator(),
            image_handle,
            image_resize,
            hovered_code: self.hovered_code.or(self.code_copied),
            fade,
        }
    }
}

/// The list item hover as drawn, in window coordinates (see
/// [`Editor::hover_paint`]).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct HoverPaint {
    /// The drag handle shown.
    pub grip: Option<Bounds<Pixels>>,
    /// The wash behind the handle while the pointer is on it.
    pub grip_wash: Option<Bounds<Pixels>>,
}

/// Where a dragged list item would land, as drawn.
#[derive(Clone, Copy, Debug)]
pub(crate) enum DropIndicator {
    /// Nesting: a wash over the new parent's row.
    Row(Bounds<Pixels>),
    /// A sibling: an insertion line at the resulting indent.
    Line(Bounds<Pixels>),
}

/// Editor state the element needs while painting.
pub(crate) struct PaintState {
    pub selection: Range<usize>,
    pub cursor: usize,
    pub show_caret: bool,
    pub origin: Point<Pixels>,
    pub hovered_result: Option<usize>,
    pub copied: Option<usize>,
    pub font_size: Pixels,
    /// Window-space drag handle of the hovered (or dragged) list item.
    pub grip: Option<Bounds<Pixels>>,
    /// Opacity of the handle while it fades in.
    pub grip_alpha: f32,
    /// Window-space wash behind the handle under the pointer.
    pub grip_wash: Option<Bounds<Pixels>>,
    /// The dragged list item and the window origin its ghost is drawn at.
    pub ghost: Option<(usize, Point<Pixels>)>,
    pub drop: Option<DropIndicator>,
    /// Window-space resize handle of the hovered (or resized) image.
    pub image_handle: Option<Bounds<Pixels>>,
    /// The image being resized (window space) and its live width.
    pub image_resize: Option<(Bounds<Pixels>, Pixels)>,
    /// Opening fence of the code block showing its copy button.
    pub hovered_code: Option<usize>,
    /// Opacity by window y at the top and bottom edges.
    pub fade: EdgeFade,
}

/// The editor's edge fades: text scrolled under the title bar or the pill
/// stays visible to the physical edge, fading on a smooth ramp, never to 0.
/// Each ramp runs from halfway into its inset (the faintest, kept out to the
/// edge) to [`FADE_PAST_INSET`] past it (opaque), so text at rest, clear of
/// the insets, is never faded.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct EdgeFade {
    /// Window y range of the top ramp: faintest above `.0`, opaque below `.1`.
    pub top: (f32, f32),
    /// Window y range of the bottom ramp: opaque above `.0`, faintest below `.1`.
    pub bottom: (f32, f32),
    /// How strongly each ramp applies (0 while nothing is scrolled under
    /// that edge, so the first and last lines show fully at the extremes).
    pub strength: (f32, f32),
}

/// Opacity at a fully faded physical edge.
pub(crate) const FADE_FLOOR: f32 = 0.15;
/// How far past an inset (into the text) its fade reaches full opacity.
const FADE_PAST_INSET: f32 = 16.;

impl EdgeFade {
    /// The fades of an editor spanning `top..bottom` (window y) with `insets`
    /// (title bar above, pill below) at `strength`.
    pub fn new(top: f32, bottom: f32, insets: (f32, f32), strength: (f32, f32)) -> Self {
        Self {
            top: (top + insets.0 / 2., top + insets.0 + FADE_PAST_INSET),
            bottom: (bottom - insets.1 - FADE_PAST_INSET, bottom - insets.1 / 2.),
            strength,
        }
    }

    /// Opacity of content at window `y`.
    pub fn alpha(&self, y: f32) -> f32 {
        let ramp = |from: f32, to: f32, y: f32| {
            let t = ((y - from) / (to - from).max(f32::EPSILON)).clamp(0., 1.);
            FADE_FLOOR + (1. - FADE_FLOOR) * t * t * (3. - 2. * t)
        };
        let top = 1. - self.strength.0 * (1. - ramp(self.top.0, self.top.1, y));
        // Mirrored: the bottom ramp rises toward smaller y.
        let bottom = 1. - self.strength.1 * (1. - ramp(-self.bottom.1, -self.bottom.0, -y));
        (top * bottom).clamp(0., 1.)
    }
}

/// `top..bottom` cut into bands, each `(top, bottom, opacity)` from
/// [`EdgeFade::alpha`] at its middle: one-device-pixel steps (at `scale`)
/// through each active ramp, one band per run of equal opacity elsewhere.
/// Cuts sit on device pixels, so bands neither overlap nor leave gaps.
pub(crate) fn fade_bands(
    fade: &EdgeFade,
    top: f32,
    bottom: f32,
    scale: f32,
) -> Vec<(f32, f32, f32)> {
    let step = 1. / scale;
    let mut cuts = vec![top, bottom];
    let mut ramp = |(from, to): (f32, f32)| {
        cuts.push(from);
        cuts.extend(
            (1..)
                .map(|i| from + step * i as f32)
                .take_while(|&y| y < to),
        );
        cuts.push(to);
    };
    if fade.strength.0 > 0. {
        ramp(fade.top);
    }
    if fade.strength.1 > 0. {
        ramp(fade.bottom);
    }
    let mut cuts: Vec<f32> = cuts
        .into_iter()
        .map(|y| (y.clamp(top, bottom) * scale).round() / scale)
        .collect();
    cuts.sort_by(f32::total_cmp);
    cuts.dedup();
    let mut bands: Vec<(f32, f32, f32)> = Vec::with_capacity(cuts.len());
    for pair in cuts.windows(2) {
        let (from, to) = (pair[0], pair[1]);
        let alpha = fade.alpha((from + to) / 2.);
        // Within a rounding step of opaque: opaque, painted directly.
        let alpha = if alpha > 0.999 { 1. } else { alpha };
        match bands.last_mut() {
            Some(last) if last.1 == from && last.2 == alpha => last.1 = to,
            _ => bands.push((from, to, alpha)),
        }
    }
    bands
}

fn offset_bounds(bounds: Bounds<Pixels>, by: Point<Pixels>) -> Bounds<Pixels> {
    Bounds::new(bounds.origin + by, bounds.size)
}

/// Maps a line's markdown kind to the calculator input.
fn calc_input<'a>(line: &'a str, info: &LineInfo) -> LineInput<'a> {
    let content = info.content.start.min(line.len())..info.content.end.min(line.len());
    let content = line.get(content).unwrap_or(line);
    match info.kind {
        LineKind::Code | LineKind::Fence | LineKind::Separator => LineInput {
            text: "",
            kind: InputKind::Ignore,
        },
        LineKind::Heading(_) => LineInput {
            text: content,
            kind: InputKind::Heading,
        },
        LineKind::Blank => LineInput {
            text: "",
            kind: InputKind::Math,
        },
        _ => LineInput {
            text: content,
            kind: InputKind::Math,
        },
    }
}

impl EntityInputHandler for Editor {
    fn text_for_range(
        &mut self,
        range_utf16: Range<usize>,
        adjusted_range: &mut Option<Range<usize>>,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<String> {
        let range = self.buffer.range_from_utf16(&range_utf16);
        adjusted_range.replace(self.buffer.range_to_utf16(&range));
        Some(self.buffer.text()[range].to_owned())
    }

    fn selected_text_range(
        &mut self,
        _ignore_disabled_input: bool,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<UTF16Selection> {
        Some(UTF16Selection {
            range: self.buffer.range_to_utf16(&self.buffer.selection()),
            reversed: self.buffer.cursor() < self.buffer.anchor(),
        })
    }

    fn marked_text_range(
        &self,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<Range<usize>> {
        self.buffer
            .marked_range()
            .map(|range| self.buffer.range_to_utf16(&range))
    }

    fn unmark_text(&mut self, _window: &mut Window, cx: &mut Context<Self>) {
        self.buffer.unmark();
        cx.notify();
    }

    fn replace_text_in_range(
        &mut self,
        range_utf16: Option<Range<usize>>,
        text: &str,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let range = range_utf16
            .map(|range| self.buffer.range_from_utf16(&range))
            .or_else(|| self.buffer.marked_range())
            .unwrap_or_else(|| self.buffer.selection());
        // Typing at the caret: `insert` keeps it off an image's source.
        let typed = self.buffer.marked_range().is_none() && range == self.buffer.selection();
        self.edit(cx, |b| {
            if typed {
                b.insert(text);
            } else {
                b.replace_range(range, text);
            }
        });
    }

    fn replace_and_mark_text_in_range(
        &mut self,
        range_utf16: Option<Range<usize>>,
        new_text: &str,
        new_selected_range_utf16: Option<Range<usize>>,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let range = range_utf16.map(|range| self.buffer.range_from_utf16(&range));
        let selected = new_selected_range_utf16
            .map(|range| utf16_to_byte(new_text, range.start)..utf16_to_byte(new_text, range.end));
        self.edit(cx, |b| b.replace_and_mark(range, new_text, selected));
    }

    fn bounds_for_range(
        &mut self,
        range_utf16: Range<usize>,
        _element_bounds: Bounds<Pixels>,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<Bounds<Pixels>> {
        let layout = self.current_layout()?;
        let range = self.buffer.range_from_utf16(&range_utf16);
        let origin = self.viewport.content_origin(self.scroll_y);
        let (start_line, _, start) = layout.caret_rect(range.start);
        let (end_line, _, end) = layout.caret_rect(range.end);
        let width = if start_line == end_line && end.top() == start.top() {
            end.left() - start.left()
        } else {
            px(0.)
        };
        Some(Bounds::new(
            start.origin + origin,
            size(width, start.size.height),
        ))
    }

    fn character_index_for_point(
        &mut self,
        point: Point<Pixels>,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<usize> {
        let offset = self.offset_for_position(point);
        Some(self.buffer.offset_to_utf16(offset))
    }

    fn text_length_utf16(
        &mut self,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<usize> {
        Some(self.buffer.offset_to_utf16(self.buffer.len()))
    }
}

/// Byte offset in `text` of a UTF-16 offset (clamped).
fn utf16_to_byte(text: &str, utf16: usize) -> usize {
    let mut units = 0;
    for (offset, c) in text.char_indices() {
        if units >= utf16 {
            return offset;
        }
        units += c.len_utf16();
    }
    text.len()
}

impl Render for Editor {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .id("editor")
            .test_support()
            .track_focus(&self.focus_handle)
            .key_context(KEY_CONTEXT)
            .size_full()
            .overflow_hidden()
            .cursor(CursorStyle::IBeam)
            .on_action(cx.listener(Self::move_left))
            .on_action(cx.listener(Self::move_right))
            .on_action(cx.listener(Self::move_up))
            .on_action(cx.listener(Self::move_down))
            .on_action(cx.listener(Self::select_left))
            .on_action(cx.listener(Self::select_right))
            .on_action(cx.listener(Self::select_up))
            .on_action(cx.listener(Self::select_down))
            .on_action(cx.listener(Self::move_word_left))
            .on_action(cx.listener(Self::move_word_right))
            .on_action(cx.listener(Self::select_word_left))
            .on_action(cx.listener(Self::select_word_right))
            .on_action(cx.listener(Self::move_line_start))
            .on_action(cx.listener(Self::move_line_end))
            .on_action(cx.listener(Self::select_line_start))
            .on_action(cx.listener(Self::select_line_end))
            .on_action(cx.listener(Self::move_doc_start))
            .on_action(cx.listener(Self::move_doc_end))
            .on_action(cx.listener(Self::select_doc_start))
            .on_action(cx.listener(Self::select_doc_end))
            .on_action(cx.listener(Self::select_all))
            .on_action(cx.listener(Self::backspace))
            .on_action(cx.listener(Self::delete))
            .on_action(cx.listener(Self::delete_word_backward))
            .on_action(cx.listener(Self::delete_to_line_start))
            .on_action(cx.listener(Self::newline))
            .on_action(cx.listener(Self::indent))
            .on_action(cx.listener(Self::outdent))
            .on_action(cx.listener(Self::copy))
            .on_action(cx.listener(Self::cut))
            .on_action(cx.listener(Self::paste))
            .on_action(cx.listener(Self::undo))
            .on_action(cx.listener(Self::redo))
            .on_action(cx.listener(Self::bold))
            .on_action(cx.listener(Self::italic))
            .on_action(cx.listener(Self::code))
            .on_action(cx.listener(Self::strike))
            .on_action(cx.listener(Self::heading1))
            .on_action(cx.listener(Self::heading2))
            .on_action(cx.listener(Self::heading3))
            .on_action(cx.listener(Self::ordered_list))
            .on_action(cx.listener(Self::bullet_list))
            .on_action(cx.listener(Self::task_list))
            .on_action(cx.listener(Self::toggle_task_at_cursor))
            .on_action(cx.listener(Self::body_text))
            .on_action(cx.listener(Self::link))
            .on_action(cx.listener(Self::quote))
            .on_action(cx.listener(Self::code_block))
            .on_action(cx.listener(Self::insert_image))
            .on_drop(cx.listener(Self::drop_paths))
            .on_action(cx.listener(Self::cancel))
            .on_action(cx.listener(Self::show_character_palette))
            .on_mouse_down(MouseButton::Left, cx.listener(Self::mouse_down))
            .on_mouse_move(cx.listener(Self::mouse_move))
            .on_mouse_up(MouseButton::Left, cx.listener(Self::mouse_up))
            .on_mouse_up_out(MouseButton::Left, cx.listener(Self::mouse_up))
            .on_scroll_wheel(cx.listener(Self::scroll_wheel))
            .child(EditorElement::new(cx.entity()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    /// A 400 pt window with the 52 pt bar and the 54 pt pill inset.
    fn fade(strength: (f32, f32)) -> EdgeFade {
        EdgeFade::new(0., 400., (52., 54.), strength)
    }

    #[test]
    fn edge_fades_ramp_softly_to_a_floor_at_the_physical_edges() {
        let full = fade((1., 1.));
        // Faint, never gone, out to both edges.
        for y in [0., 10., 26., 374., 390., 400.] {
            assert!((full.alpha(y) - FADE_FLOOR).abs() < 1e-6, "{y}");
        }
        // Opaque once clear of the bar and the pill.
        assert_eq!(full.alpha(52. + FADE_PAST_INSET), 1.);
        assert_eq!(full.alpha(200.), 1.);
        assert_eq!(full.alpha(400. - 54. - FADE_PAST_INSET), 1.);
        // Under the bar, part way: in between.
        let mid = full.alpha(41.);
        assert!(mid > FADE_FLOOR && mid < 0.6, "{mid}");
        // Smooth: monotonic, no step anywhere along the ramps.
        let ys: Vec<f32> = (0..=800).map(|i| i as f32 * 0.5).collect();
        for pair in ys.windows(2) {
            let (a, b) = (full.alpha(pair[0]), full.alpha(pair[1]));
            assert!((a - b).abs() < 0.03, "step at {}", pair[0]);
            if pair[1] <= 200. {
                assert!(b >= a, "top ramp rises");
            } else {
                assert!(b <= a, "bottom ramp falls");
            }
        }
    }

    #[test]
    fn edge_fades_apply_only_while_text_is_scrolled_under_them() {
        let rest = fade((0., 0.));
        for y in [0., 30., 200., 380., 400.] {
            assert_eq!(rest.alpha(y), 1., "at the scroll top, nothing fades");
        }
        let half = fade((0., 0.5));
        assert_eq!(half.alpha(0.), 1.);
        assert!((half.alpha(400.) - (1. - 0.5 * (1. - FADE_FLOOR))).abs() < 1e-6);
    }

    #[test]
    fn fade_bands_tile_the_whole_editor_on_device_pixels() {
        assert_eq!(
            fade_bands(&fade((0., 0.)), 0., 400., 2.),
            vec![(0., 400., 1.)]
        );
        let bands = fade_bands(&fade((1., 1.)), 0., 400., 2.);
        assert_eq!(bands.first().unwrap().0, 0., "from the physical top");
        assert_eq!(bands.last().unwrap().1, 400., "to the physical bottom");
        for pair in bands.windows(2) {
            assert_eq!(pair[0].1, pair[1].0, "contiguous");
        }
        for &(top, bottom, alpha) in &bands {
            assert!(top < bottom && (FADE_FLOOR - 1e-6..=1.).contains(&alpha));
            assert_eq!((top * 2.).fract(), 0., "on device pixels");
        }
        let full: Vec<_> = bands.iter().filter(|band| band.2 == 1.).collect();
        assert_eq!(full.len(), 1);
        assert!(full[0].0 >= 52. && full[0].1 <= 400. - 54., "{:?}", full[0]);
    }

    #[test]
    fn overscroll_only_for_notes_taller_than_the_view() {
        assert_eq!(max_scroll(px(300.), px(400.)), px(0.));
        assert_eq!(max_scroll(px(1000.), px(300.)), px(800.));
        // Short views still get the minimum room below the last line.
        assert_eq!(max_scroll(px(120.), px(60.)), px(60. + MIN_OVERSCROLL));
    }

    #[test]
    fn caret_in_list_marker_covers_list_markers_and_their_indent() {
        let doc = margin_markdown::parse_document("- item\n  - [ ] task\n## Head\n1. one\npara");
        let bullet = &doc[0];
        assert!(caret_in_list_marker(bullet, 0));
        assert!(caret_in_list_marker(bullet, 1));
        assert!(!caret_in_list_marker(bullet, 2), "at the content start");
        let task = &doc[1];
        assert!(caret_in_list_marker(task, 0), "in the indent");
        assert!(caret_in_list_marker(task, 7));
        assert!(!caret_in_list_marker(task, 8));
        assert!(!caret_in_list_marker(&doc[2], 0), "headings are not lists");
        assert!(caret_in_list_marker(&doc[3], 2));
        assert!(!caret_in_list_marker(&doc[3], 3));
        assert!(!caret_in_list_marker(&doc[4], 0));
    }

    #[test]
    fn images_keep_their_aspect_and_fit_the_column() {
        // A 2× screenshot shows at its point size when it fits.
        assert_eq!(
            fit_image((400, 200), 2., px(348.), px(330.)),
            size(px(200.), px(100.))
        );
        // Wide images shrink to the text width.
        assert_eq!(
            fit_image((1392, 696), 2., px(348.), px(330.)),
            size(px(348.), px(174.))
        );
        // Tall images are capped in height.
        assert_eq!(
            fit_image((200, 1320), 1., px(348.), px(330.)),
            size(px(50.), px(330.))
        );
        // Degenerate headers never divide by zero.
        let tiny = fit_image((0, 0), 2., px(348.), px(330.));
        assert!(tiny.width > px(0.) && tiny.height > px(0.));
    }

    #[test]
    fn a_chosen_width_keeps_the_aspect() {
        assert_eq!(
            image_at_width((400, 100), px(200.), px(348.)),
            size(px(200.), px(50.))
        );
        // Capped at the column, still in ratio.
        assert_eq!(
            image_at_width((400, 100), px(1000.), px(348.)),
            size(px(348.), px(87.))
        );
        let tiny = image_at_width((0, 0), px(10.), px(348.));
        assert!(tiny.width > px(0.) && tiny.height > px(0.));
    }

    /// A JPEG start with an EXIF orientation tag (`MM` or `II` order).
    fn jpeg_with_orientation(orientation: u16, big_endian: bool) -> Vec<u8> {
        let u16b = |v: u16| {
            if big_endian {
                v.to_be_bytes()
            } else {
                v.to_le_bytes()
            }
        };
        let u32b = |v: u32| {
            if big_endian {
                v.to_be_bytes()
            } else {
                v.to_le_bytes()
            }
        };
        let mut tiff = if big_endian {
            b"MM".to_vec()
        } else {
            b"II".to_vec()
        };
        tiff.extend(u16b(42));
        tiff.extend(u32b(8));
        tiff.extend(u16b(2));
        // An unrelated tag first, then Orientation (SHORT, count 1).
        for (tag, value) in [(0x010F_u16, 1_u16), (0x0112, orientation)] {
            tiff.extend(u16b(tag));
            tiff.extend(u16b(3));
            tiff.extend(u32b(1));
            tiff.extend(u16b(value));
            tiff.extend([0, 0]);
        }
        let mut app1 = b"Exif\0\0".to_vec();
        app1.extend(tiff);
        let mut out = vec![0xFF, 0xD8, 0xFF, 0xE0, 0x00, 0x04, 0x00, 0x00];
        out.extend([0xFF, 0xE1]);
        out.extend(((app1.len() + 2) as u16).to_be_bytes());
        out.extend(app1);
        out.extend([0xFF, 0xDA, 0x00, 0x02]);
        out
    }

    #[test]
    fn exif_quarter_turns_swap_the_header_axes() {
        for big_endian in [true, false] {
            for orientation in 1..=8 {
                assert_eq!(
                    exif_swaps_axes(&jpeg_with_orientation(orientation, big_endian)),
                    orientation >= 5,
                    "orientation {orientation}"
                );
            }
        }
        assert!(!exif_swaps_axes(b"\x89PNG\r\n"));
        assert!(!exif_swaps_axes(&[0xFF, 0xD8, 0xFF]), "truncated");
        let mut cut = jpeg_with_orientation(6, true);
        cut.truncate(30);
        assert!(!exif_swaps_axes(&cut));
    }

    #[test]
    fn format_state_reflects_the_caret_line_and_span() {
        let doc =
            margin_markdown::parse_document("## Title\nsome **bold** and `code`\n> q\n- [ ] t");
        assert_eq!(format_state(&doc[0], 4).heading, Some(2));
        let bold = format_state(&doc[1], 8);
        assert!(bold.bold && !bold.code && bold.heading.is_none());
        assert!(format_state(&doc[1], 21).code);
        assert_eq!(format_state(&doc[1], 1), FormatState::default());
        assert!(format_state(&doc[2], 2).quote);
        assert_eq!(format_state(&doc[3], 7).list, Some(ListStyle::Task));
    }
}
