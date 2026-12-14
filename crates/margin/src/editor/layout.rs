//! Line styling, shaping and soft wrapping, plus the cache that keeps typing
//! in long notes cheap: a line is re-shaped only when its text, kind, width,
//! font size or IME marking changed.
//!
//! List and heading markers are not laid out while the caret is off them:
//! only `text[body_start..]` is shaped, every visual row starts at `indent`
//! (a hanging indent), and the checkbox, dot or number is drawn in the
//! marker column. With the caret inside the marker the whole line is shaped
//! raw, markers dimmed, so they stay editable.

use std::collections::HashMap;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::ops::Range;
use std::rc::Rc;

use gpui_kit::{
    Bounds, Font, FontFeatures, FontStyle, FontWeight, Hsla, Pixels, Point, ShapedLine,
    SharedString, StrikethroughStyle, TextRun, UnderlineStyle, Window, WrappedLine, font, point,
    px, size,
};
use margin_markdown::{InlineStyle, LineInfo, LineKind};

use crate::theme;

pub(crate) const BODY_FONT: &str = ".SystemUIFont";
pub(crate) use crate::theme::MONO_FONT;
/// Gap between wrapped text and a result in the margin.
pub(crate) const RESULT_GAP: f32 = 16.;
/// Narrowest wrap width, so a huge result never squeezes text to nothing.
const MIN_WRAP_WIDTH: f32 = 48.;

// Fenced code blocks: one rounded, bordered block, its text inset.
/// Code text size relative to the body size (15 pt body → 13.5 pt Menlo).
pub(crate) const CODE_FONT_SCALE: f32 = 0.9;
/// Line pitch of code as a multiple of its font size.
pub(crate) const CODE_LINE_HEIGHT: f32 = 1.5;
/// Space between the block's sides and its text.
pub(crate) const CODE_PAD_X: f32 = 12.;
/// Space between the block's top/bottom edges and its first/last row.
pub(crate) const CODE_PAD_Y: f32 = 10.;
/// Space kept between a block and the lines around it.
pub(crate) const CODE_MARGIN: f32 = 4.;
pub(crate) const CODE_RADIUS: f32 = 8.;
/// Inline code pills.
pub(crate) const INLINE_CODE_RADIUS: f32 = 4.;

/// Something drawn around a line's text, in line-local coordinates
/// (origin = left edge of the text column, top of the line).
#[derive(Clone, Debug)]
pub(crate) enum Decoration {
    /// The pill behind inline code.
    InlineCode { bounds: Bounds<Pixels> },
    /// Left bar of a block quote.
    QuoteBar { height: Pixels },
    /// Horizontal rule of a separator line.
    Rule { y: Pixels, width: Pixels },
    /// Task checkbox in the marker column.
    Checkbox {
        bounds: Bounds<Pixels>,
        checked: bool,
    },
    /// Round dot drawn in place of a bullet's `-`/`*`/`+`.
    Bullet {
        center: Point<Pixels>,
        radius: Pixels,
    },
    /// The number of an ordered item, drawn in the marker column.
    Number {
        origin: Point<Pixels>,
        line: Rc<ShapedLine>,
    },
}

/// Per-line state, besides text and kind, that changes how a line looks.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub(crate) struct LineFlags {
    /// The line shows a margin result: its label and comments are dimmed.
    pub result: bool,
    /// The caret is inside the list marker (or on a heading line): lay the
    /// markers out as typed, dimmed, instead of hiding them.
    pub raw_marker: bool,
    /// The whole line is dimmed (an image reference whose file is missing).
    pub dimmed: bool,
    /// List nesting depth.
    pub level: u8,
    /// Index (in the line's spans) of the inline code span holding the
    /// caret: its backticks show. Every other code span hides them.
    pub open_code_span: Option<u16>,
}

/// A shaped, wrapped line with its decorations; shared through the cache.
pub(crate) struct ShapedText {
    /// `text[body_start..]`, shaped and wrapped at `wrap width - indent`.
    pub wrapped: WrappedLine,
    /// Bytes of the line before the shaped text (hidden markers).
    pub body_start: usize,
    /// x where every visual row starts, line-local.
    pub indent: Pixels,
    /// Left edge of the list marker column, line-local.
    pub marker_x: Pixels,
    /// A list line whose marker is drawn (checkbox, dot or number), not typed.
    pub marker_hidden: bool,
    /// Byte index (in the line) where each visual row starts; the first is
    /// `body_start`.
    pub row_starts: Vec<usize>,
    pub decorations: Vec<Decoration>,
    text: String,
    sig: LineSig,
}

impl ShapedText {
    /// Length of the whole line in bytes, hidden markers included.
    pub fn len(&self) -> usize {
        self.text.len()
    }

    pub fn rows(&self) -> usize {
        self.row_starts.len()
    }

    /// Byte range of visual row `row` (the last row ends at the line end).
    pub fn row_range(&self, row: usize) -> Range<usize> {
        let start = self.row_starts[row];
        let end = self.row_starts.get(row + 1).copied().unwrap_or(self.len());
        start..end
    }

    /// Visual row showing the caret at `index`: a wrap boundary belongs to
    /// the row it starts.
    pub fn row_of(&self, index: usize) -> usize {
        self.row_starts
            .partition_point(|&start| start <= index)
            .saturating_sub(1)
    }

    /// Index into the shaped text for a line index (hidden markers map to 0).
    fn local(&self, index: usize) -> usize {
        index
            .saturating_sub(self.body_start)
            .min(self.wrapped.len())
    }

    /// x of `index` (line-local, `indent` included) on visual row `row`.
    pub fn x_in_row(&self, index: usize, row: usize) -> Pixels {
        let layout = &self.wrapped.unwrapped_layout;
        self.indent + layout.x_for_index(self.local(index))
            - layout.x_for_index(self.local(self.row_starts[row]))
    }

    /// Closest caret index to line-local `x` on visual row `row`. On rows
    /// that wrap, the index stays before the boundary so the caret stays on
    /// that row. Hidden markers are never hit.
    pub fn index_at(&self, row: usize, x: Pixels) -> usize {
        let range = self.row_range(row);
        let layout = &self.wrapped.unwrapped_layout;
        let local = layout
            .closest_index_for_x(x - self.indent + layout.x_for_index(self.local(range.start)));
        let index = self.body_start + local;
        let last_row = row + 1 == self.rows();
        let max = if last_row {
            range.end
        } else {
            let text = &self.text[range.clone()];
            range.end - text.chars().next_back().map_or(0, char::len_utf8)
        };
        index.clamp(range.start, max.max(range.start))
    }

    /// Rectangles (line-local) covering `range`, one per visual row it touches.
    pub fn range_rects(&self, range: Range<usize>, row_height: Pixels) -> Vec<Bounds<Pixels>> {
        let mut rects = Vec::new();
        for row in 0..self.rows() {
            let row_range = self.row_range(row);
            let start = range.start.max(row_range.start);
            let end = range.end.min(row_range.end);
            if start >= end {
                continue;
            }
            let x0 = self.x_in_row(start, row);
            let x1 = self.x_in_row(end, row);
            rects.push(Bounds::new(
                point(x0, row_height * row as f32),
                size(x1 - x0, row_height),
            ));
        }
        rects
    }
}

/// Everything that decides how a line is shaped, besides its text.
#[derive(Clone, Debug, PartialEq, Hash)]
struct LineSig {
    kind: (u8, u64),
    wrap_width: u32,
    full_width: u32,
    font_size: u32,
    marked: Option<(usize, usize)>,
    flags: LineFlags,
    /// Colors are baked into the runs: a theme change reshapes.
    theme: u64,
}

fn kind_tag(kind: LineKind) -> (u8, u64) {
    match kind {
        LineKind::Blank => (0, 0),
        LineKind::Paragraph => (1, 0),
        LineKind::Heading(level) => (2, level as u64),
        LineKind::Bullet => (3, 0),
        LineKind::Ordered(n) => (4, n),
        LineKind::Task { checked } => (5, checked as u64),
        LineKind::Quote => (6, 0),
        LineKind::Separator => (7, 0),
        LineKind::Fence => (8, 0),
        LineKind::Code => (9, 0),
    }
}

fn is_list(kind: LineKind) -> bool {
    matches!(
        kind,
        LineKind::Bullet | LineKind::Ordered(_) | LineKind::Task { .. }
    )
}

/// Font size of a line of `kind`.
pub(crate) fn line_font_size(kind: LineKind, base: Pixels) -> Pixels {
    match kind {
        LineKind::Heading(level) => base * theme::heading_scale(level),
        LineKind::Code | LineKind::Fence => base * CODE_FONT_SCALE,
        _ => base,
    }
}

fn is_code(kind: LineKind) -> bool {
    matches!(kind, LineKind::Code | LineKind::Fence)
}

/// Lengths in the theme are for the default body size; zoom scales them.
pub(crate) fn scaled(points: f32, base: Pixels) -> Pixels {
    base * (points / theme::BODY_FONT_SIZE)
}

/// Height of one visual row of text at `font_size` (fractional, never rounded).
pub(crate) fn row_height(font_size: Pixels) -> Pixels {
    font_size * theme::LINE_HEIGHT
}

/// Row height of a line of `kind`. An empty line between blocks is a short
/// paragraph break; the last line keeps a full row so the caret and the
/// placeholder sit on a normal line.
pub(crate) fn line_row_height(kind: LineKind, base: Pixels, last: bool) -> Pixels {
    match kind {
        LineKind::Blank if !last => scaled(theme::BLANK_LINE_HEIGHT, base),
        LineKind::Heading(_) => line_font_size(kind, base) * theme::HEADING_LINE_HEIGHT,
        LineKind::Code | LineKind::Fence => line_font_size(kind, base) * CODE_LINE_HEIGHT,
        _ => row_height(line_font_size(kind, base)),
    }
}

/// Vertical space between two consecutive lines. List items keep
/// [`theme::LIST_ITEM_GAP`] above and below (8 pt between two items); a
/// heading's space below absorbs the next line's space above; an empty line
/// is the whole break by itself.
pub(crate) fn gap_between(prev: LineKind, next: LineKind, base: Pixels) -> Pixels {
    if prev == LineKind::Blank || next == LineKind::Blank {
        return px(0.);
    }
    let before = if is_list(next) {
        theme::LIST_ITEM_GAP
    } else {
        0.
    };
    let points = match prev {
        LineKind::Heading(_) => theme::HEADING_GAP.max(before),
        kind if is_list(kind) => theme::LIST_ITEM_GAP + before,
        _ => before,
    };
    scaled(points, base)
}

/// Start of the marker column of a list line at `level`, line-local.
pub(crate) fn marker_x(level: u8, base: Pixels) -> Pixels {
    scaled(theme::LIST_INDENT * level as f32, base)
}

/// Where the text of a list item starts when its marker is hidden.
pub(crate) fn list_text_x(level: u8, base: Pixels) -> Pixels {
    marker_x(level, base) + scaled(theme::CHECKBOX_SIZE + theme::LIST_MARKER_GAP, base)
}

/// Shaped lines from the previous layout pass, keyed by a hash of text and
/// signature (collisions are checked against the stored text and signature).
#[derive(Default)]
pub(crate) struct LineCache {
    entries: HashMap<u64, Rc<ShapedText>>,
}

/// Inputs for shaping one line.
pub(crate) struct LineRequest<'a> {
    pub text: &'a str,
    pub info: &'a LineInfo,
    pub base_size: Pixels,
    pub wrap_width: Pixels,
    pub full_width: Pixels,
    pub marked: Option<Range<usize>>,
    pub flags: LineFlags,
}

impl LineCache {
    /// Starts a layout pass: lines requested through the returned pass are
    /// kept, everything else is dropped when the pass finishes.
    pub fn pass(&mut self) -> CachePass<'_> {
        CachePass {
            old: std::mem::take(&mut self.entries),
            cache: self,
        }
    }
}

pub(crate) struct CachePass<'a> {
    cache: &'a mut LineCache,
    old: HashMap<u64, Rc<ShapedText>>,
}

impl CachePass<'_> {
    pub fn get(&mut self, request: LineRequest<'_>, window: &Window) -> Rc<ShapedText> {
        let font_size = line_font_size(request.info.kind, request.base_size);
        let sig = LineSig {
            kind: kind_tag(request.info.kind),
            wrap_width: f32::from(request.wrap_width).to_bits(),
            full_width: f32::from(request.full_width).to_bits(),
            font_size: f32::from(request.base_size).to_bits(),
            marked: request.marked.as_ref().map(|r| (r.start, r.end)),
            flags: request.flags,
            theme: theme::generation(),
        };
        let mut hasher = DefaultHasher::new();
        request.text.hash(&mut hasher);
        sig.hash(&mut hasher);
        let key = hasher.finish();
        let matches = |entry: &Rc<ShapedText>| entry.sig == sig && entry.text == request.text;
        if let Some(entry) = self.cache.entries.get(&key).filter(|e| matches(e)) {
            return entry.clone();
        }
        let entry = match self.old.get(&key).filter(|e| matches(e)) {
            Some(entry) => entry.clone(),
            None => Rc::new(shape(&request, font_size, sig, window)),
        };
        self.cache.entries.insert(key, entry.clone());
        entry
    }
}

/// Bytes hidden before the shaped text, and the x every row starts at.
/// Ordered items need their number's width (`number_width`) to fit it.
pub(crate) fn body_geometry(
    info: &LineInfo,
    text_len: usize,
    flags: LineFlags,
    base: Pixels,
    number_width: Pixels,
) -> (usize, Pixels) {
    let content = info.content.start.min(text_len);
    let marker = info.marker.start.min(text_len);
    match info.kind {
        kind if is_list(kind) && flags.raw_marker => (marker, marker_x(flags.level, base)),
        LineKind::Ordered(_) => {
            let min = scaled(theme::CHECKBOX_SIZE + theme::LIST_MARKER_GAP, base);
            let fit = number_width + scaled(6., base);
            (content, marker_x(flags.level, base) + min.max(fit))
        }
        kind if is_list(kind) => (content, list_text_x(flags.level, base)),
        LineKind::Heading(_) if !flags.raw_marker => (content, px(0.)),
        kind if is_code(kind) => (0, scaled(CODE_PAD_X, base)),
        _ => (0, px(0.)),
    }
}

fn shape(
    request: &LineRequest<'_>,
    font_size: Pixels,
    sig: LineSig,
    window: &Window,
) -> ShapedText {
    let text = request.text;
    let base = request.base_size;
    let number = match request.info.kind {
        LineKind::Ordered(_) if !request.flags.raw_marker => {
            let marker = clamp_range(request.info.marker.clone(), text.len());
            let label = text[marker].trim();
            Some(shape_plain(
                label,
                font(BODY_FONT),
                theme::text_dim().into(),
                font_size,
                window,
            ))
        }
        _ => None,
    };
    let number_width = number.as_ref().map_or(px(0.), |line| line.width);
    let (body_start, indent) =
        body_geometry(request.info, text.len(), request.flags, base, number_width);
    let runs = skip_runs(
        line_runs(text, request.info, request.marked.clone(), request.flags),
        body_start,
    );
    // Code keeps the block's padding on the right too.
    let right = if is_code(request.info.kind) {
        scaled(CODE_PAD_X, base)
    } else {
        px(0.)
    };
    let wrap_width = (request.wrap_width - indent - right).max(px(MIN_WRAP_WIDTH));
    let wrapped = window
        .text_system()
        .shape_text(
            SharedString::from(text[body_start..].to_owned()),
            font_size,
            &runs,
            Some(wrap_width),
            None,
        )
        .ok()
        .and_then(|lines| lines.into_iter().next())
        .unwrap_or_default();
    let mut row_starts = vec![body_start];
    row_starts.extend(wrapped.wrap_boundaries.iter().map(|boundary| {
        body_start + wrapped.unwrapped_layout.runs[boundary.run_ix].glyphs[boundary.glyph_ix].index
    }));
    let mut shaped = ShapedText {
        wrapped,
        body_start,
        indent,
        marker_x: marker_x(request.flags.level, base),
        marker_hidden: is_list(request.info.kind) && !request.flags.raw_marker,
        row_starts,
        decorations: Vec::new(),
        text: text.to_owned(),
        sig,
    };
    let metrics = {
        let system = window.text_system();
        let id = system.resolve_font(&font(BODY_FONT));
        let layout = &shaped.wrapped.unwrapped_layout;
        // An empty body shapes no glyph runs, so its layout has zero ascent
        // and descent; use the body font's, which the first typed character
        // will have, so markers do not jump.
        let (ascent, descent) = if layout.runs.is_empty() {
            (system.ascent(id, font_size), -system.descent(id, font_size))
        } else {
            (layout.ascent, layout.descent)
        };
        FontMetrics {
            ascent,
            descent,
            cap_height: system.cap_height(id, font_size),
        }
    };
    shaped.decorations = decorations(&shaped, request, font_size, metrics, number);
    shaped
}

/// Vertical metrics of a line's first row, as `WrappedLine::paint` uses them.
#[derive(Clone, Copy)]
struct FontMetrics {
    ascent: Pixels,
    descent: Pixels,
    cap_height: Pixels,
}

/// Drops the first `skip` bytes from `runs`.
fn skip_runs(runs: Vec<TextRun>, mut skip: usize) -> Vec<TextRun> {
    let mut out = Vec::with_capacity(runs.len());
    for mut run in runs {
        if skip >= run.len && skip > 0 {
            skip -= run.len;
            continue;
        }
        run.len -= skip;
        skip = 0;
        out.push(run);
    }
    if out.is_empty() {
        out.push(TextRun {
            len: 0,
            font: font(BODY_FONT),
            color: theme::text().into(),
            background_color: None,
            underline: None,
            strikethrough: None,
        });
    }
    out
}

fn decorations(
    shaped: &ShapedText,
    request: &LineRequest<'_>,
    font_size: Pixels,
    metrics: FontMetrics,
    number: Option<ShapedLine>,
) -> Vec<Decoration> {
    let LineRequest {
        text,
        info,
        full_width,
        flags,
        base_size,
        ..
    } = *request;
    let line_height = line_row_height(info.kind, base_size, false);
    let height = line_height * shaped.rows() as f32;
    let FontMetrics {
        ascent,
        descent,
        cap_height,
    } = metrics;
    // Top of the glyph box and the baseline, as `WrappedLine::paint` places them.
    let text_top = (line_height - ascent - descent) / 2.;
    let baseline = text_top + ascent;
    let column = marker_x(flags.level, base_size);
    let mut out = Vec::new();
    match info.kind {
        LineKind::Quote => out.push(Decoration::QuoteBar { height }),
        LineKind::Separator => out.push(Decoration::Rule {
            y: (line_height / 2.).round(),
            width: full_width,
        }),
        _ if flags.raw_marker => {}
        LineKind::Bullet => {
            let side = scaled(theme::CHECKBOX_SIZE, base_size);
            out.push(Decoration::Bullet {
                // In the middle of the marker column, at half the x-height.
                center: point(column + side / 2., baseline - font_size * 0.27),
                radius: scaled(2.5, base_size),
            });
        }
        LineKind::Task { checked } => {
            let side = scaled(theme::CHECKBOX_SIZE, base_size);
            // Centered on the capitals of the first row.
            let center_y = baseline - cap_height / 2.;
            out.push(Decoration::Checkbox {
                bounds: Bounds::new(point(column, center_y - side / 2.), size(side, side)),
                checked,
            });
        }
        LineKind::Ordered(_) => {
            if let Some(line) = number {
                let x = shaped.indent - scaled(theme::LIST_MARKER_GAP, base_size) - line.width;
                out.push(Decoration::Number {
                    origin: point(x.max(column), px(0.)),
                    line: Rc::new(line),
                });
            }
        }
        _ => {}
    }
    if !is_code(info.kind) {
        // The pill spans exactly the backticked range: the backticks' own
        // advance (hidden, in the body font, unless the caret is in the
        // span) pads the code, and the pill never reaches a neighbour.
        let top = (text_top - px(1.)).max(px(0.)).round();
        let chip_height = (ascent + descent + px(2.)).min(line_height).round();
        for span in info
            .spans
            .iter()
            .filter(|span| span.style == InlineStyle::Code)
        {
            let range = clamp_range(span.range.clone(), text.len());
            for rect in shaped.range_rects(range, line_height) {
                out.push(Decoration::InlineCode {
                    bounds: Bounds::new(
                        point(rect.origin.x, rect.origin.y + top),
                        size(rect.size.width, chip_height),
                    ),
                });
            }
        }
    }
    out
}

/// Byte ranges the calculator ignores on a line with a result: a `Label:`
/// prefix, `"quoted"` comments and a trailing `// comment`. Mirrors the
/// margin-calc line rules (`strip_comments`, then `strip_label`).
pub(crate) fn calc_dim_ranges(text: &str, content: Range<usize>) -> Vec<Range<usize>> {
    let content = clamp_range(content, text.len());
    let Some(body) = text.get(content.clone()) else {
        return Vec::new();
    };
    let base = content.start;
    let comment = body
        .match_indices("//")
        .map(|(i, _)| i)
        .find(|&i| i == 0 || body[..i].ends_with(char::is_whitespace))
        .unwrap_or(body.len());
    let mut out = Vec::new();
    // The calculator reads quoted text as a space; blank it the same way,
    // byte for byte, so offsets in `stripped` match `body`.
    let mut stripped = body.as_bytes()[..comment].to_vec();
    let mut open = None;
    for (i, c) in body[..comment].char_indices() {
        if !matches!(c, '"' | '“' | '”') {
            continue;
        }
        match open.take() {
            None => open = Some(i),
            Some(start) => {
                let end = i + c.len_utf8();
                stripped[start..end].fill(b' ');
                out.push(base + start..base + end);
            }
        }
    }
    if let Some(start) = open {
        stripped[start..].fill(b' ');
        out.push(base + start..base + comment);
    }
    if let Ok(stripped) = std::str::from_utf8(&stripped) {
        let lead = stripped.len() - stripped.trim_start().len();
        let t = &stripped[lead..];
        if t.starts_with(char::is_alphabetic)
            && let Some(colon) = t.find(':')
            && !t[..colon].contains('=')
            && t[colon + 1..]
                .chars()
                .next()
                .is_none_or(char::is_whitespace)
        {
            out.push(base + lead..base + lead + colon + 1);
        }
    }
    if comment < body.len() {
        out.push(base + comment..base + body.len());
    }
    out.sort_by_key(|range| range.start);
    out
}

fn clamp_range(range: Range<usize>, len: usize) -> Range<usize> {
    range.start.min(len)..range.end.min(len)
}

/// The resolved look of a run of text.
#[derive(Clone, Copy, Debug, PartialEq)]
struct RunStyle {
    color: Hsla,
    bold: bool,
    /// Headings: semibold, like Raycast's.
    semibold: bool,
    italic: bool,
    mono: bool,
    strike: bool,
    underline: bool,
}

/// Style layers applied in order over byte ranges of the line.
type Layer = (Range<usize>, fn(&mut RunStyle));

fn dim(style: &mut RunStyle) {
    style.color = theme::text_dim().into();
}
fn marker_color(style: &mut RunStyle) {
    style.color = theme::marker().into();
    style.underline = false;
    style.strike = false;
}
fn accent(style: &mut RunStyle) {
    style.color = theme::accent().into();
}
fn bold(style: &mut RunStyle) {
    style.bold = true;
}
fn italic(style: &mut RunStyle) {
    style.italic = true;
}
fn bold_italic(style: &mut RunStyle) {
    style.bold = true;
    style.italic = true;
}
fn strike(style: &mut RunStyle) {
    style.strike = true;
}
fn mono(style: &mut RunStyle) {
    style.mono = true;
    style.color = theme::code_text().into();
}
/// Backticks of a code span without the caret: invisible, in the body font
/// (narrow), so they only pad the pill.
fn hidden_code_marker(style: &mut RunStyle) {
    style.mono = false;
    style.color = gpui_kit::transparent_black();
}
/// Backticks of the code span holding the caret: shown, as wide as hidden.
fn code_marker(style: &mut RunStyle) {
    marker_color(style);
    style.mono = false;
}
fn link(style: &mut RunStyle) {
    style.color = theme::accent().into();
    style.underline = true;
}
fn marked_text(style: &mut RunStyle) {
    style.underline = true;
}

/// Text runs for the whole line: block style, inline spans, dimmed markers
/// and the IME underline. A checked task is drawn at
/// [`theme::CHECKED_OPACITY`], without strikethrough, so checking it changes
/// no glyph's position. Hidden markers are cut off later (`skip_runs`).
pub(crate) fn line_runs(
    text: &str,
    info: &LineInfo,
    marked: Option<Range<usize>>,
    flags: LineFlags,
) -> Vec<TextRun> {
    let len = text.len();
    let mut base = RunStyle {
        color: theme::text().into(),
        bold: false,
        semibold: false,
        italic: false,
        mono: false,
        strike: false,
        underline: false,
    };
    let mut layers: Vec<Layer> = Vec::new();
    let marker = clamp_range(info.marker.clone(), len);
    let content = clamp_range(info.content.clone(), len);
    match info.kind {
        LineKind::Heading(_) => base.semibold = true,
        LineKind::Quote => dim(&mut base),
        LineKind::Code => mono(&mut base),
        LineKind::Fence => {
            base.mono = true;
            marker_color(&mut base);
        }
        LineKind::Separator => marker_color(&mut base),
        _ => {}
    }
    if flags.dimmed {
        dim(&mut base);
    }
    match info.kind {
        LineKind::Ordered(_) => layers.push((marker.clone(), accent)),
        LineKind::Code | LineKind::Fence | LineKind::Separator => {}
        _ => layers.push((marker.clone(), marker_color)),
    }
    if flags.result {
        for range in calc_dim_ranges(text, content.clone()) {
            layers.push((range, dim));
        }
    }
    if !is_code(info.kind) {
        for (index, span) in info.spans.iter().enumerate() {
            let range = clamp_range(span.range.clone(), len);
            let apply: fn(&mut RunStyle) = match span.style {
                InlineStyle::Bold => bold,
                InlineStyle::Italic => italic,
                InlineStyle::BoldItalic => bold_italic,
                InlineStyle::Strike => strike,
                InlineStyle::Code => mono,
                InlineStyle::Link => link,
            };
            layers.push((range, apply));
            let hidden = span.style == InlineStyle::Code
                && flags.open_code_span != Some(index.min(u16::MAX as usize) as u16);
            let marker_style: fn(&mut RunStyle) = match span.style {
                InlineStyle::Code if hidden => hidden_code_marker,
                InlineStyle::Code => code_marker,
                _ => marker_color,
            };
            for marker in &span.markers {
                layers.push((clamp_range(marker.clone(), len), marker_style));
            }
        }
    }
    if let Some(marked) = marked {
        layers.push((clamp_range(marked, len), marked_text));
    }

    let mut cuts: Vec<usize> = vec![0, len];
    for (range, _) in &layers {
        cuts.push(range.start);
        cuts.push(range.end);
    }
    cuts.retain(|&cut| text.is_char_boundary(cut));
    cuts.sort_unstable();
    cuts.dedup();

    let opacity = match info.kind {
        LineKind::Task { checked: true } => theme::CHECKED_OPACITY,
        _ => 1.,
    };
    let body = font(BODY_FONT);
    let code = font(MONO_FONT);
    let mut runs: Vec<TextRun> = Vec::new();
    let mut last: Option<RunStyle> = None;
    for window in cuts.windows(2) {
        let (start, end) = (window[0], window[1]);
        let mut style = base;
        for (range, apply) in &layers {
            if range.start <= start && end <= range.end && range.start < range.end {
                apply(&mut style);
            }
        }
        if last == Some(style)
            && let Some(run) = runs.last_mut()
        {
            run.len += end - start;
            continue;
        }
        last = Some(style);
        let family = if style.mono { &code } else { &body };
        let color = style.color.opacity(opacity);
        runs.push(TextRun {
            len: end - start,
            font: Font {
                weight: if style.bold {
                    FontWeight::BOLD
                } else if style.semibold {
                    FontWeight::SEMIBOLD
                } else {
                    FontWeight::NORMAL
                },
                style: if style.italic {
                    FontStyle::Italic
                } else {
                    FontStyle::Normal
                },
                ..family.clone()
            },
            color,
            background_color: None,
            underline: style.underline.then_some(UnderlineStyle {
                thickness: px(1.),
                color: Some(color),
                wavy: false,
            }),
            strikethrough: style.strike.then_some(StrikethroughStyle {
                thickness: px(1.),
                color: Some(color),
            }),
        });
    }
    if runs.is_empty() {
        runs.push(TextRun {
            len: 0,
            font: body,
            color: base.color,
            background_color: None,
            underline: None,
            strikethrough: None,
        });
    }
    runs
}

/// Font for margin results: the body font with tabular figures.
pub(crate) fn result_font() -> Font {
    Font {
        features: FontFeatures(std::sync::Arc::new(vec![("tnum".into(), 1)])),
        ..font(BODY_FONT)
    }
}

/// Shapes a single-line string in one color (results, placeholder).
pub(crate) fn shape_plain(
    text: &str,
    font: Font,
    color: Hsla,
    font_size: Pixels,
    window: &Window,
) -> ShapedLine {
    let runs = [TextRun {
        len: text.len(),
        font,
        color,
        background_color: None,
        underline: None,
        strikethrough: None,
    }];
    window
        .text_system()
        .shape_line(SharedString::from(text.to_owned()), font_size, &runs, None)
}

#[cfg(test)]
mod tests {
    use margin_markdown::InlineSpan;

    use super::*;

    fn info(kind: LineKind, marker: Range<usize>, content: Range<usize>) -> LineInfo {
        LineInfo {
            kind,
            indent: 0,
            marker,
            content,
            spans: Vec::new(),
        }
    }

    fn lens(runs: &[TextRun]) -> Vec<usize> {
        runs.iter().map(|run| run.len).collect()
    }

    #[test]
    fn plain_paragraph_is_one_run() {
        let runs = line_runs(
            "hello",
            &info(LineKind::Paragraph, 0..0, 0..5),
            None,
            LineFlags::default(),
        );
        assert_eq!(lens(&runs), vec![5]);
        assert_eq!(runs[0].color, Hsla::from(theme::text()));
    }

    #[test]
    fn runs_cover_the_whole_line() {
        let mut line = info(LineKind::Bullet, 0..2, 2..14);
        line.spans.push(InlineSpan {
            range: 4..12,
            style: InlineStyle::Bold,
            markers: vec![4..6, 10..12],
        });
        let runs = line_runs("- a **bold** b", &line, None, LineFlags::default());
        assert_eq!(runs.iter().map(|r| r.len).sum::<usize>(), 14);
        // marker, text, `**`, bold, `**`, text
        assert_eq!(lens(&runs), vec![2, 2, 2, 4, 2, 2]);
        assert_eq!(runs[0].color, Hsla::from(theme::marker()));
        assert_eq!(runs[3].font.weight, FontWeight::BOLD);
        assert_eq!(runs[2].color, Hsla::from(theme::marker()));
    }

    #[test]
    fn skip_runs_cuts_the_hidden_marker() {
        let task = info(LineKind::Task { checked: false }, 0..6, 6..7);
        let runs = skip_runs(line_runs("- [ ] a", &task, None, LineFlags::default()), 6);
        assert_eq!(lens(&runs), vec![1]);
        assert_eq!(runs[0].color, Hsla::from(theme::text()));
        // Cutting through a run keeps its tail; cutting everything leaves an empty run.
        let plain = info(LineKind::Paragraph, 0..0, 0..5);
        let runs = line_runs("hello", &plain, None, LineFlags::default());
        assert_eq!(lens(&skip_runs(runs.clone(), 2)), vec![3]);
        assert_eq!(lens(&skip_runs(runs, 5)), vec![0]);
    }

    #[test]
    fn hidden_markers_give_a_hanging_indent_per_level() {
        let base = px(theme::BODY_FONT_SIZE);
        let task = margin_markdown::parse_document("  - [ ] nested")[0].clone();
        let flags = |level, raw_marker| LineFlags {
            level,
            raw_marker,
            ..LineFlags::default()
        };
        // Text column: box (14) + gap (8.5), plus 22 per level.
        let (start, indent) = body_geometry(&task, 14, flags(1, false), base, px(0.));
        assert_eq!(start, 8);
        assert_eq!(indent, px(22. + 22.5));
        let (start, indent) = body_geometry(&task, 14, flags(0, false), base, px(0.));
        assert_eq!((start, indent), (8, px(22.5)));
        // Raw: the marker is laid out from the level's column.
        let (start, indent) = body_geometry(&task, 14, flags(1, true), base, px(0.));
        assert_eq!((start, indent), (2, px(22.)));
        // A wide number pushes the text right; narrow ones use the box column.
        let ordered = margin_markdown::parse_document("100. x")[0].clone();
        let (_, narrow) = body_geometry(&ordered, 6, flags(0, false), base, px(10.));
        assert_eq!(narrow, px(22.5));
        let (_, wide) = body_geometry(&ordered, 6, flags(0, false), base, px(30.));
        assert_eq!(wide, px(36.));
        // Headings hide `## ` unless raw; paragraphs never hide anything.
        let heading = margin_markdown::parse_document("## Title")[0].clone();
        assert_eq!(
            body_geometry(&heading, 8, flags(0, false), base, px(0.)),
            (3, px(0.))
        );
        assert_eq!(
            body_geometry(&heading, 8, flags(0, true), base, px(0.)),
            (0, px(0.))
        );
        // Zoom scales the geometry.
        let (_, zoomed) = body_geometry(&task, 14, flags(1, false), base * 2., px(0.));
        assert_eq!(zoomed, px(89.));
    }

    #[test]
    fn line_pitch_matches_raycast() {
        let base = px(15.);
        assert_eq!(line_row_height(LineKind::Paragraph, base, false), px(20.25));
        assert_eq!(
            line_row_height(LineKind::Task { checked: true }, base, false),
            px(20.25)
        );
        assert!(
            (f32::from(line_row_height(LineKind::Heading(2), base, false)) - 26.6).abs() < 1e-4
        );
        // A paragraph break is short, except on the last line.
        assert_eq!(line_row_height(LineKind::Blank, base, false), px(16.5));
        assert_eq!(line_row_height(LineKind::Blank, base, true), px(20.25));
        let task = LineKind::Task { checked: false };
        // 20.25 + 8 = 28.25 per item.
        assert_eq!(gap_between(task, LineKind::Bullet, base), px(8.));
        assert_eq!(
            gap_between(LineKind::Paragraph, LineKind::Paragraph, base),
            px(0.)
        );
        assert_eq!(gap_between(LineKind::Paragraph, task, base), px(4.));
        assert_eq!(gap_between(task, LineKind::Paragraph, base), px(4.));
        // A heading's space below absorbs an item's space above.
        assert_eq!(gap_between(LineKind::Heading(2), task, base), px(6.));
        assert_eq!(
            gap_between(LineKind::Heading(2), LineKind::Paragraph, base),
            px(6.)
        );
        // An empty line is the whole break.
        assert_eq!(gap_between(task, LineKind::Blank, base), px(0.));
        assert_eq!(
            gap_between(LineKind::Blank, LineKind::Heading(2), base),
            px(0.)
        );
    }

    #[test]
    fn raw_markers_are_dimmed_not_hidden() {
        let raw = LineFlags {
            raw_marker: true,
            ..LineFlags::default()
        };
        let task = info(LineKind::Task { checked: false }, 0..6, 6..7);
        let runs = line_runs("- [ ] a", &task, None, raw);
        assert_eq!(lens(&runs), vec![6, 1]);
        assert_eq!(runs[0].color, Hsla::from(theme::marker()));
    }

    #[test]
    fn missing_image_lines_are_dimmed() {
        let line = info(LineKind::Paragraph, 0..0, 0..9);
        let flags = LineFlags {
            dimmed: true,
            ..LineFlags::default()
        };
        let runs = line_runs("![](x.png", &line, None, flags);
        assert!(runs.iter().all(|r| r.color != Hsla::from(theme::text())));
    }

    #[test]
    fn result_lines_dim_label_and_comments() {
        let text = "Rent: 1200 * 12 // yearly";
        let line = info(LineKind::Paragraph, 0..0, 0..text.len());
        let flags = LineFlags {
            result: true,
            ..LineFlags::default()
        };
        let runs = line_runs(text, &line, None, flags);
        // `Rent:`, ` 1200 * 12 `, `// yearly`
        assert_eq!(lens(&runs), vec![5, 11, 9]);
        let dim = Hsla::from(theme::text_dim());
        assert_eq!(runs[0].color, dim);
        assert_eq!(runs[1].color, Hsla::from(theme::text()));
        assert_eq!(runs[2].color, dim);
        // Without a result the same line is plain prose.
        let plain = line_runs(text, &line, None, LineFlags::default());
        assert_eq!(lens(&plain), vec![text.len()]);
    }

    #[test]
    fn calc_dim_ranges_follow_the_calculator_rules() {
        let ranges = |text: &str| calc_dim_ranges(text, 0..text.len());
        assert_eq!(ranges("Hotel: 4 * 95 EUR"), vec![0..6]);
        assert_eq!(ranges("Total in USD: total in USD"), vec![0..13]);
        assert_eq!(ranges("Rent:"), vec![0..5]);
        // Times, URLs and assignments are not labels.
        assert!(ranges("10:30 + 5").is_empty());
        assert!(ranges("https://x.y").is_empty());
        assert!(ranges("a = b: 3").is_empty());
        assert_eq!(ranges("5 \"apples\" + 3"), vec![2..10]);
        assert_eq!(ranges("5 + 5 // note"), vec![6..13]);
        assert_eq!(ranges("5 \"open"), vec![2..7]);
        // Offsets are relative to the line, after a list marker.
        assert_eq!(calc_dim_ranges("- [ ] Eggs: 12", 6..14), vec![6..11]);
    }

    #[test]
    fn heading_is_semibold_with_dim_marker() {
        let runs = line_runs(
            "## Title",
            &info(LineKind::Heading(2), 0..3, 3..8),
            None,
            LineFlags::default(),
        );
        assert_eq!(lens(&runs), vec![3, 5]);
        assert!(runs.iter().all(|r| r.font.weight == FontWeight::SEMIBOLD));
        assert_eq!(runs[0].color, Hsla::from(theme::marker()));
    }

    #[test]
    fn checked_task_is_translucent_without_strikethrough() {
        let checked = line_runs(
            "- [x] done",
            &info(LineKind::Task { checked: true }, 0..6, 6..10),
            None,
            LineFlags::default(),
        );
        let open = line_runs(
            "- [ ] done",
            &info(LineKind::Task { checked: false }, 0..6, 6..10),
            None,
            LineFlags::default(),
        );
        assert_eq!(lens(&checked), lens(&open));
        let content = checked.last().unwrap();
        assert!(checked.iter().all(|r| r.strikethrough.is_none()));
        assert_eq!(
            content.color,
            Hsla::from(theme::text()).opacity(theme::CHECKED_OPACITY)
        );
        assert_eq!(content.font, open.last().unwrap().font);
        assert_eq!(open.last().unwrap().color, Hsla::from(theme::text()));
    }

    #[test]
    fn ordered_marker_uses_accent() {
        let runs = line_runs(
            "12. x",
            &info(LineKind::Ordered(12), 0..4, 4..5),
            None,
            LineFlags::default(),
        );
        assert_eq!(runs[0].color, Hsla::from(theme::accent()));
        assert_eq!(runs[0].len, 4);
    }

    #[test]
    fn marked_text_is_underlined() {
        let runs = line_runs(
            "abcd",
            &info(LineKind::Paragraph, 0..0, 0..4),
            Some(1..3),
            LineFlags::default(),
        );
        assert_eq!(lens(&runs), vec![1, 2, 1]);
        assert!(runs[1].underline.is_some());
        assert!(runs[0].underline.is_none());
    }

    #[test]
    fn code_lines_ignore_spans_and_use_mono() {
        let mut line = info(LineKind::Code, 0..0, 0..6);
        line.spans.push(InlineSpan {
            range: 0..6,
            style: InlineStyle::Bold,
            markers: vec![],
        });
        let runs = line_runs("**x**y", &line, None, LineFlags::default());
        assert_eq!(lens(&runs), vec![6]);
        assert_eq!(runs[0].font.family.as_ref(), MONO_FONT);
        assert_eq!(runs[0].color, Hsla::from(theme::code_text()));
    }

    #[test]
    fn code_is_smaller_with_a_looser_pitch_and_inset() {
        let base = px(15.);
        assert_eq!(line_font_size(LineKind::Code, base), px(13.5));
        assert_eq!(
            line_row_height(LineKind::Fence, base, false),
            px(13.5 * 1.5)
        );
        let code = info(LineKind::Code, 0..0, 0..3);
        assert_eq!(
            body_geometry(&code, 3, LineFlags::default(), base, px(0.)),
            (0, px(CODE_PAD_X))
        );
    }

    #[test]
    fn inline_code_hides_its_backticks_unless_the_caret_is_inside() {
        let line = margin_markdown::parse_document("a `b` c")[0].clone();
        let closed = line_runs("a `b` c", &line, None, LineFlags::default());
        // `a `, backtick, `b`, backtick, ` c`
        assert_eq!(lens(&closed), vec![2, 1, 1, 1, 2]);
        assert_eq!(closed[1].color, gpui_kit::transparent_black());
        assert_eq!(closed[1].font.family.as_ref(), BODY_FONT);
        assert_eq!(closed[2].font.family.as_ref(), MONO_FONT);
        assert_eq!(closed[2].color, Hsla::from(theme::code_text()));
        let open = LineFlags {
            open_code_span: Some(0),
            ..LineFlags::default()
        };
        let runs = line_runs("a `b` c", &line, None, open);
        assert_eq!(runs[1].color, Hsla::from(theme::marker()));
        assert_eq!(lens(&runs), lens(&closed), "nothing moves");
        assert_eq!(runs[1].font, closed[1].font);
    }

    #[test]
    fn out_of_range_and_non_boundary_spans_are_clamped() {
        let mut line = info(LineKind::Paragraph, 0..0, 0..2);
        line.spans.push(InlineSpan {
            range: 1..40,
            style: InlineStyle::Italic,
            markers: vec![],
        });
        let runs = line_runs("é", &line, None, LineFlags::default());
        assert_eq!(runs.iter().map(|r| r.len).sum::<usize>(), 2);
    }

    #[test]
    fn empty_line_has_a_zero_length_run() {
        let runs = line_runs(
            "",
            &info(LineKind::Blank, 0..0, 0..0),
            None,
            LineFlags::default(),
        );
        assert_eq!(lens(&runs), vec![0]);
    }

    #[test]
    fn line_font_size_scales_headings() {
        assert!((f32::from(line_font_size(LineKind::Heading(2), px(15.))) - 19.).abs() < 1e-4);
        assert!((f32::from(line_font_size(LineKind::Heading(1), px(15.))) - 22.).abs() < 1e-4);
        assert_eq!(line_font_size(LineKind::Paragraph, px(15.)), px(15.));
    }
}
