//! Line classifier and inline-span parser for Margin's live markdown styling.
//!
//! All ranges are byte offsets into the line they describe.

use std::ops::Range;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LineKind {
    Blank,
    Paragraph,
    /// `#`..`######`, level 1-6.
    Heading(u8),
    /// `- `, `* `, `+ `.
    Bullet,
    /// `1. ` / `1) `; carries the written number.
    Ordered(u64),
    /// `- [ ] ` / `- [x] ` (also `*`/`+`).
    Task {
        checked: bool,
    },
    /// `> `.
    Quote,
    /// `---`, `***`, `___` (3+).
    Separator,
    /// A ``` fence line (opening or closing).
    Fence,
    /// A line inside a fenced block.
    Code,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InlineStyle {
    Bold,
    Italic,
    BoldItalic,
    Strike,
    Code,
    Link,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InlineSpan {
    /// Whole span including its markers.
    pub range: Range<usize>,
    pub style: InlineStyle,
    /// Syntax characters inside `range` to render dimmed (`**`, `` ` ``, `[`, `](url)`).
    pub markers: Vec<Range<usize>>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LineInfo {
    pub kind: LineKind,
    /// Leading whitespace width in columns (tab = 4), for nested lists.
    pub indent: usize,
    /// Block syntax prefix (`## `, `- [ ] `, `> `, `1. `); empty range when none.
    pub marker: Range<usize>,
    /// Text after the marker (what the calculator evaluates).
    pub content: Range<usize>,
    /// Inline spans inside `content`, sorted, non-overlapping at top level.
    pub spans: Vec<InlineSpan>,
}

impl LineInfo {
    /// `content` of `line` with inline markers (`**`, `` ` ``, `[`, `](url)`) removed.
    ///
    /// `line` must be the line this info was parsed from.
    pub fn plain_text(&self, line: &str) -> String {
        let mut out = String::with_capacity(self.content.len());
        let mut pos = self.content.start;
        for span in &self.spans {
            for marker in &span.markers {
                out.push_str(&line[pos..marker.start]);
                pos = marker.end;
            }
        }
        out.push_str(&line[pos..self.content.end]);
        out
    }
}

/// What pressing Enter at the end of a line should do.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Continuation {
    /// Not a list line: plain newline.
    None,
    /// Insert newline followed by this prefix (e.g. `"  - [ ] "`, `"3. "`).
    Continue(String),
    /// Empty list item: remove the marker instead of continuing.
    EndList,
}

/// Classifies every `\n`-separated line, tracking fenced code blocks.
///
/// A trailing `\r` is excluded from `content`. An unterminated fence turns the
/// rest of the document into code.
pub fn parse_document(text: &str) -> Vec<LineInfo> {
    parse_lines(text).collect()
}

/// Lazy form of [`parse_document`]: one [`LineInfo`] per `\n`-separated line.
pub fn parse_lines(text: &str) -> impl Iterator<Item = LineInfo> + '_ {
    // Backtick count of the open fence, if inside a fenced block.
    let mut open_fence: Option<usize> = None;
    text.split('\n').map(move |raw| {
        let line = raw.strip_suffix('\r').unwrap_or(raw);
        match open_fence {
            Some(open) => match fence(line) {
                Some(f) if f.ticks >= open && line[f.marker.end..].trim().is_empty() => {
                    open_fence = None;
                    f.info(line)
                }
                _ => code_line(line),
            },
            None => match fence(line) {
                Some(f) if !line[f.marker.end..].contains('`') => {
                    open_fence = Some(f.ticks);
                    f.info(line)
                }
                _ => classify(line),
            },
        }
    })
}

/// `- [ ] x` <-> `- [x] x`; `None` when the line is not a task.
pub fn toggle_task(line: &str) -> Option<String> {
    let info = classify(line.strip_suffix('\r').unwrap_or(line));
    let LineKind::Task { checked } = info.kind else {
        return None;
    };
    // The marker is `- [?] `: the check character sits 3 bytes in.
    let check = info.marker.start + 3;
    let mut out = String::with_capacity(line.len());
    out.push_str(&line[..check]);
    out.push(if checked { ' ' } else { 'x' });
    out.push_str(&line[check + 1..]);
    Some(out)
}

/// What Enter does at the end of `line`.
pub fn continuation(line: &str) -> Continuation {
    let line = line.strip_suffix('\r').unwrap_or(line);
    let info = classify(line);
    let lead = &line[..info.marker.start];
    let empty = line[info.content.clone()].trim().is_empty();
    let prefix = match info.kind {
        LineKind::Bullet | LineKind::Task { .. } | LineKind::Ordered(_) if empty => {
            return Continuation::EndList;
        }
        LineKind::Bullet => format!("{lead}{} ", &line[info.marker.start..][..1]),
        LineKind::Task { .. } => format!("{lead}{} [ ] ", &line[info.marker.start..][..1]),
        LineKind::Ordered(n) => {
            let delim = &line[info.marker.end - 2..][..1];
            format!("{lead}{}{delim} ", n.saturating_add(1))
        }
        LineKind::Quote => {
            // Repeat the whole `> > ` nesting.
            let rest = &line[info.marker.start..];
            let depth_end = rest
                .find(|c: char| c != '>' && c != ' ' && c != '\t')
                .unwrap_or(rest.len());
            if depth_end == rest.len() {
                return Continuation::EndList;
            }
            let quotes = rest[..depth_end].trim_end();
            let quotes: String = quotes.split_whitespace().collect::<Vec<_>>().join(" ");
            // `>>` stays `>>`; `> >` stays `> >`.
            format!("{lead}{quotes} ")
        }
        _ => return Continuation::None,
    };
    Continuation::Continue(prefix)
}

/// Nesting depth (0 = top level) of every list line (`Bullet`, `Ordered`,
/// `Task`); 0 for other lines. A deeper indent than the enclosing item opens a
/// level; returning to an earlier indent closes the levels opened after it.
/// Blank lines keep the list open, any other line ends it.
pub fn list_levels(infos: &[LineInfo]) -> Vec<usize> {
    let mut stack: Vec<usize> = Vec::new();
    infos
        .iter()
        .map(|info| match info.kind {
            LineKind::Bullet | LineKind::Ordered(_) | LineKind::Task { .. } => {
                while stack.last().is_some_and(|&top| top > info.indent) {
                    stack.pop();
                }
                if stack.last() != Some(&info.indent) {
                    stack.push(info.indent);
                }
                stack.len() - 1
            }
            LineKind::Blank => 0,
            _ => {
                stack.clear();
                0
            }
        })
        .collect()
}

/// The path of a line that is only an image reference, `![alt](path)`
/// (surrounding whitespace allowed), optionally followed by a display width,
/// `![alt](path){width=320}`: the path's byte range in `line`. `None` for any
/// other line, including an empty path.
pub fn image_ref(line: &str) -> Option<Range<usize>> {
    let trimmed = image_without_width(line).0;
    let start = line.len() - line.trim_start().len();
    let rest = trimmed.get(start..)?.strip_prefix("![")?;
    let close = rest.find("](")?;
    if rest[..close].contains(['[', ']']) {
        return None;
    }
    let path_start = start + 2 + close + 2;
    let path = trimmed[path_start..].strip_suffix(')')?;
    let path = path.trim();
    if path.is_empty() || path.contains([')', '(']) || path.contains(char::is_whitespace) {
        return None;
    }
    let offset = trimmed[path_start..].find(path)? + path_start;
    Some(offset..offset + path.len())
}

/// The display width (points) stored on an image line, `{width=320}` after
/// the reference; `None` for a plain reference or any other line.
pub fn image_width(line: &str) -> Option<u32> {
    image_ref(line)?;
    image_without_width(line).1
}

/// `line` (an image reference) with its display width set to `width`
/// points, replacing any previous width; `None` when `line` is not an image
/// reference. Whitespace before the reference is kept.
pub fn set_image_width(line: &str, width: u32) -> Option<String> {
    let path = image_ref(line)?;
    // The reference ends at the `)` after the path.
    let close = path.end + line[path.end..].find(')')? + 1;
    Some(format!("{}{{width={width}}}", &line[..close]))
}

/// `line` without trailing whitespace and a trailing `{width=N}`, and that
/// width (only when the suffix parses).
fn image_without_width(line: &str) -> (&str, Option<u32>) {
    let trimmed = line.trim_end();
    let Some(head) = trimmed.strip_suffix('}') else {
        return (trimmed, None);
    };
    let Some(open) = head.rfind("{width=") else {
        return (trimmed, None);
    };
    match head[open + 7..].parse::<u32>() {
        Ok(width) if width > 0 && head[open + 7..].bytes().all(|b| b.is_ascii_digit()) => {
            (&head[..open], Some(width))
        }
        _ => (trimmed, None),
    }
}

/// A fenced code block: its opening fence line and its closing fence line
/// (`None` when the fence is never closed and the block runs to the end).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CodeBlock {
    pub open: usize,
    pub close: Option<usize>,
}

impl CodeBlock {
    /// Every line of the block, fences included, for a document of
    /// `line_count` lines.
    pub fn lines(&self, line_count: usize) -> Range<usize> {
        self.open..self.close.map_or(line_count, |close| close + 1)
    }

    /// The lines between the fences.
    pub fn body(&self, line_count: usize) -> Range<usize> {
        self.open + 1..self.close.unwrap_or(line_count).max(self.open + 1)
    }
}

/// The fenced code blocks of a parsed document, in order.
pub fn code_blocks(infos: &[LineInfo]) -> Vec<CodeBlock> {
    let mut blocks = Vec::new();
    let mut open: Option<usize> = None;
    for (i, info) in infos.iter().enumerate() {
        if info.kind != LineKind::Fence {
            continue;
        }
        match open.take() {
            Some(start) => blocks.push(CodeBlock {
                open: start,
                close: Some(i),
            }),
            None => open = Some(i),
        }
    }
    if let Some(start) = open {
        blocks.push(CodeBlock {
            open: start,
            close: None,
        });
    }
    blocks
}

/// The language named on an opening fence (```` ```rust ```` -> `"rust"`):
/// its first word; `None` when the fence names none.
pub fn fence_language(line: &str) -> Option<&str> {
    let f = fence(line.strip_suffix('\r').unwrap_or(line))?;
    line[f.marker.end..].split_whitespace().next()
}

/// The text of `line` after its block marker, trimmed (`"## Plan"` -> `"Plan"`).
/// Inline markers are kept; see [`LineInfo::plain_text`] to drop them.
pub fn strip_markers(line: &str) -> &str {
    let line = line.strip_suffix('\r').unwrap_or(line);
    line[classify(line).content].trim()
}

// ---- block classification --------------------------------------------------

/// Byte length and column width (tab = 4) of the leading spaces/tabs.
fn leading_whitespace(line: &str) -> (usize, usize) {
    let mut bytes = 0;
    let mut cols = 0;
    for b in line.bytes() {
        match b {
            b' ' => cols += 1,
            b'\t' => cols += 4,
            _ => break,
        }
        bytes += 1;
    }
    (bytes, cols)
}

fn is_space(b: Option<&u8>) -> bool {
    matches!(b, Some(b' ' | b'\t'))
}

struct FenceLine {
    indent: usize,
    ticks: usize,
    marker: Range<usize>,
}

impl FenceLine {
    fn info(self, line: &str) -> LineInfo {
        LineInfo {
            kind: LineKind::Fence,
            indent: self.indent,
            content: self.marker.end..line.len(),
            marker: self.marker,
            spans: Vec::new(),
        }
    }
}

fn fence(line: &str) -> Option<FenceLine> {
    let (ws, indent) = leading_whitespace(line);
    let ticks = line.as_bytes()[ws..]
        .iter()
        .take_while(|&&b| b == b'`')
        .count();
    (ticks >= 3).then(|| FenceLine {
        indent,
        ticks,
        marker: ws..ws + ticks,
    })
}

fn code_line(line: &str) -> LineInfo {
    LineInfo {
        kind: LineKind::Code,
        indent: leading_whitespace(line).1,
        marker: 0..0,
        content: 0..line.len(),
        spans: Vec::new(),
    }
}

/// Classifies one line outside a fenced block. `line` has no trailing `\r`.
fn classify(line: &str) -> LineInfo {
    let (ws, indent) = leading_whitespace(line);
    let bytes = line.as_bytes();
    let rest = &bytes[ws..];
    let end = line.len();
    let block = |kind, marker_len: usize| {
        let content = ws + marker_len..end;
        LineInfo {
            kind,
            indent,
            marker: ws..ws + marker_len,
            spans: inline_spans(line, content.clone()),
            content,
        }
    };

    if line[ws..].trim().is_empty() {
        return LineInfo {
            kind: LineKind::Blank,
            indent,
            marker: ws..ws,
            content: ws..end,
            spans: Vec::new(),
        };
    }
    if is_separator(rest) {
        return LineInfo {
            kind: LineKind::Separator,
            indent,
            marker: ws..line.trim_end().len(),
            content: end..end,
            spans: Vec::new(),
        };
    }

    match rest[0] {
        b'#' => {
            let level = rest.iter().take_while(|&&b| b == b'#').count();
            if level <= 6 && is_space(rest.get(level)) {
                return block(LineKind::Heading(level as u8), level + 1);
            }
        }
        b'-' | b'*' | b'+' if is_space(rest.get(1)) => {
            let check = match rest.get(2..5) {
                Some(b"[ ]") => Some(false),
                Some(b"[x]" | b"[X]") => Some(true),
                _ => None,
            };
            if let Some(checked) = check {
                match rest.get(5) {
                    None => return block(LineKind::Task { checked }, 5),
                    Some(b' ' | b'\t') => return block(LineKind::Task { checked }, 6),
                    _ => {}
                }
            }
            return block(LineKind::Bullet, 2);
        }
        b'0'..=b'9' => {
            let digits = rest.iter().take_while(|b| b.is_ascii_digit()).count();
            if digits <= 9
                && matches!(rest.get(digits), Some(b'.' | b')'))
                && is_space(rest.get(digits + 1))
            {
                let n = line[ws..ws + digits].parse().unwrap_or(0);
                return block(LineKind::Ordered(n), digits + 2);
            }
        }
        b'>' => {
            let len = if is_space(rest.get(1)) { 2 } else { 1 };
            return block(LineKind::Quote, len);
        }
        _ => {}
    }
    block(LineKind::Paragraph, 0)
}

/// 3+ of the same `-`, `*` or `_`, optionally separated by spaces/tabs.
fn is_separator(rest: &[u8]) -> bool {
    let c = rest[0];
    if !matches!(c, b'-' | b'*' | b'_') {
        return false;
    }
    let mut count = 0;
    for &b in rest {
        if b == c {
            count += 1;
        } else if b != b' ' && b != b'\t' {
            return false;
        }
    }
    count >= 3
}

// ---- inline spans ------------------------------------------------------------

/// Parses inline spans of `line[content]`; ranges are relative to `line`.
///
/// Spans do not nest: the outermost construct wins and its inside is not
/// styled further. `*`/`_` emphasis must not start or end inside a word, so
/// `2*3*4` and `snake_case_name` stay plain.
fn inline_spans(line: &str, content: Range<usize>) -> Vec<InlineSpan> {
    let mut spans = Vec::new();
    if !line[content.clone()].bytes().any(|b| b"*_~`[".contains(&b)) {
        return spans;
    }
    let p = Inline {
        text: &line[content.clone()],
        base: content.start,
    };
    let b = p.text.as_bytes();
    let mut i = 0;
    while i < b.len() {
        match b[i] {
            b'\\' => i += p.escape_len(i),
            b'`' => {
                let n = run_len(b, i);
                match p.code_close(i + n, n) {
                    Some(close) => {
                        spans.push(p.span(i, close + n, InlineStyle::Code, n));
                        i = close + n;
                    }
                    None => i += n,
                }
            }
            b'[' => match p.link(i) {
                Some(span) => {
                    i = span.range.end - p.base;
                    spans.push(span);
                }
                None => i += 1,
            },
            b'*' | b'_' | b'~' => {
                let n = run_len(b, i);
                match p.delimited_close(i, n) {
                    Some((close, style)) => {
                        spans.push(p.span(i, close + n, style, n));
                        i = close + n;
                    }
                    None => i += n,
                }
            }
            _ => i += 1,
        }
    }
    spans
}

struct Inline<'a> {
    text: &'a str,
    base: usize,
}

fn run_len(b: &[u8], i: usize) -> usize {
    b[i..].iter().take_while(|&&x| x == b[i]).count()
}

impl Inline<'_> {
    /// Span `start..end` (content-relative) with `n`-byte markers at both ends.
    fn span(&self, start: usize, end: usize, style: InlineStyle, n: usize) -> InlineSpan {
        let (s, e) = (self.base + start, self.base + end);
        InlineSpan {
            range: s..e,
            style,
            markers: vec![s..s + n, e - n..e],
        }
    }

    fn escape_len(&self, i: usize) -> usize {
        match self.text.as_bytes().get(i + 1) {
            Some(b) if b.is_ascii_punctuation() => 2,
            _ => 1,
        }
    }

    fn char_before(&self, i: usize) -> Option<char> {
        self.text[..i].chars().next_back()
    }

    fn char_at(&self, i: usize) -> Option<char> {
        self.text.get(i..).and_then(|s| s.chars().next())
    }

    /// Start of the first backtick run of exactly `n` at or after `from`.
    fn code_close(&self, from: usize, n: usize) -> Option<usize> {
        let b = self.text.as_bytes();
        let mut j = from;
        while j < b.len() {
            if b[j] == b'`' {
                let m = run_len(b, j);
                if m == n {
                    return Some(j);
                }
                j += m;
            } else {
                j += 1;
            }
        }
        None
    }

    /// `[text](url)` starting at `i`.
    fn link(&self, i: usize) -> Option<InlineSpan> {
        let b = self.text.as_bytes();
        let mut depth = 0usize;
        let mut j = i + 1;
        let close_bracket = loop {
            match b.get(j)? {
                b'\\' => j += self.escape_len(j),
                b'`' => {
                    let n = run_len(b, j);
                    j = self.code_close(j + n, n).map_or(j + n, |c| c + n);
                }
                b'[' => {
                    depth += 1;
                    j += 1;
                }
                b']' if depth == 0 => break j,
                b']' => {
                    depth -= 1;
                    j += 1;
                }
                _ => j += 1,
            }
        };
        if b.get(close_bracket + 1) != Some(&b'(') {
            return None;
        }
        let mut depth = 0usize;
        let mut j = close_bracket + 2;
        let close_paren = loop {
            match b.get(j)? {
                b'\\' => j += self.escape_len(j),
                b'(' => {
                    depth += 1;
                    j += 1;
                }
                b')' if depth == 0 => break j,
                b')' => {
                    depth -= 1;
                    j += 1;
                }
                _ => j += 1,
            }
        };
        let (s, e) = (self.base + i, self.base + close_paren + 1);
        Some(InlineSpan {
            range: s..e,
            style: InlineStyle::Link,
            markers: vec![s..s + 1, self.base + close_bracket..e],
        })
    }

    /// Closing run for an emphasis/strike opener of `n` delimiters at `i`.
    fn delimited_close(&self, i: usize, n: usize) -> Option<(usize, InlineStyle)> {
        let b = self.text.as_bytes();
        let c = b[i];
        let style = match (c, n) {
            (b'~', 2) => InlineStyle::Strike,
            (b'~', _) => return None,
            (_, 1) => InlineStyle::Italic,
            (_, 2) => InlineStyle::Bold,
            (_, 3) => InlineStyle::BoldItalic,
            _ => return None,
        };
        let intraword = |ch: Option<char>| c != b'~' && ch.is_some_and(char::is_alphanumeric);
        // Left-flanking opener, not inside a word.
        if self.char_at(i + n).is_none_or(char::is_whitespace) || intraword(self.char_before(i)) {
            return None;
        }
        let mut j = i + n;
        while j < b.len() {
            match b[j] {
                b'\\' => j += self.escape_len(j),
                b'`' => {
                    let m = run_len(b, j);
                    j = self.code_close(j + m, m).map_or(j + m, |close| close + m);
                }
                b'[' => j = self.link(j).map_or(j + 1, |l| l.range.end - self.base),
                x if x == c => {
                    let m = run_len(b, j);
                    let closes = m == n
                        && !self.char_before(j).is_some_and(char::is_whitespace)
                        && !intraword(self.char_at(j + m));
                    if closes {
                        return Some((j, style));
                    }
                    j += m;
                }
                _ => j += 1,
            }
        }
        None
    }
}

#[cfg(test)]
mod tests;
