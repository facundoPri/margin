//! Everything the Android editor paints for a text: line kinds, markers,
//! inline spans, code blocks and the results in the margin.

use std::ops::Range;

use margin_calc::{Calculator, InputKind, LineInput};
use margin_markdown::{InlineStyle, LineInfo, LineKind};
use serde_json::{Value, json};

/// UTF-16 offsets in the whole text for byte offsets in one line.
struct Offsets<'a> {
    line: &'a str,
    start: usize,
    ascii: bool,
}

impl Offsets<'_> {
    fn at(&self, byte: usize) -> usize {
        let byte = byte.min(self.line.len());
        self.start
            + if self.ascii {
                byte
            } else {
                self.line[..self.line.floor_char_boundary(byte)]
                    .encode_utf16()
                    .count()
            }
    }

    fn range(&self, range: &Range<usize>) -> Value {
        json!([self.at(range.start), self.at(range.end)])
    }
}

pub fn analyze(text: &str, calc: &Calculator) -> Value {
    let infos = margin_markdown::parse_document(text);
    let levels = margin_markdown::list_levels(&infos);
    let inputs: Vec<LineInput<'_>> = text
        .split('\n')
        .zip(&infos)
        .map(|(line, info)| calc_input(line, info))
        .collect();
    let results = calc.evaluate(&inputs);

    let mut start = 0;
    let mut lines = Vec::with_capacity(infos.len());
    for (i, (line, info)) in text.split('\n').zip(&infos).enumerate() {
        let offsets = Offsets {
            line,
            start,
            ascii: line.is_ascii(),
        };
        let end = offsets.at(line.len());
        let (kind, value) = kind_code(info.kind);
        let spans: Vec<Value> = info
            .spans
            .iter()
            .map(|span| {
                let markers: Vec<Value> = span.markers.iter().map(|m| offsets.range(m)).collect();
                json!({ "s": style_code(span.style), "r": offsets.range(&span.range), "m": markers })
            })
            .collect();
        let mut entry = json!({
            "k": kind,
            "n": value,
            "l": levels.get(i).copied().unwrap_or(0),
            "r": [start, end],
            "m": offsets.range(&info.marker),
            "c": offsets.range(&info.content),
            "s": spans,
        });
        if let Some(Some(result)) = results.get(i) {
            let dim: Vec<Value> = calc_dim_ranges(line, info.content.clone())
                .iter()
                .map(|range| offsets.range(range))
                .collect();
            entry["d"] = json!(result.display);
            entry["y"] = json!(result.copy);
            entry["q"] = json!(dim);
        }
        if !matches!(info.kind, LineKind::Code | LineKind::Fence)
            && let Some(path) = margin_markdown::image_ref(line)
        {
            entry["i"] = json!(line[path]);
            entry["w"] = json!(margin_markdown::image_width(line));
        }
        if info.kind == LineKind::Fence {
            entry["g"] = json!(margin_markdown::fence_language(line));
        }
        lines.push(entry);
        start = end + 1;
    }
    let code: Vec<Value> = margin_markdown::code_blocks(&infos)
        .iter()
        .map(|block| json!([block.open, block.close]))
        .collect();
    json!({ "lines": lines, "code": code, "words": word_count(text) })
}

fn kind_code(kind: LineKind) -> (&'static str, u64) {
    match kind {
        LineKind::Blank => ("blank", 0),
        LineKind::Paragraph => ("text", 0),
        LineKind::Heading(level) => ("heading", level.into()),
        LineKind::Bullet => ("bullet", 0),
        LineKind::Ordered(n) => ("ordered", n),
        LineKind::Task { checked } => ("task", checked.into()),
        LineKind::Quote => ("quote", 0),
        LineKind::Separator => ("rule", 0),
        LineKind::Fence => ("fence", 0),
        LineKind::Code => ("code", 0),
    }
}

fn style_code(style: InlineStyle) -> &'static str {
    match style {
        InlineStyle::Bold => "b",
        InlineStyle::Italic => "i",
        InlineStyle::BoldItalic => "bi",
        InlineStyle::Strike => "s",
        InlineStyle::Code => "c",
        InlineStyle::Link => "l",
    }
}

fn word_count(text: &str) -> usize {
    text.split_whitespace()
        .filter(|word| word.contains(char::is_alphanumeric))
        .count()
}

/// The calculator input for a line (the desktop editor's `calc_input`).
fn calc_input<'a>(line: &'a str, info: &LineInfo) -> LineInput<'a> {
    let content = line.get(info.content.clone()).unwrap_or(line);
    let (text, kind) = match info.kind {
        LineKind::Code | LineKind::Fence | LineKind::Separator => ("", InputKind::Ignore),
        LineKind::Heading(_) => (content, InputKind::Heading),
        LineKind::Blank => ("", InputKind::Math),
        _ => (content, InputKind::Math),
    };
    LineInput { text, kind }
}

/// Byte ranges the calculator ignores on a line with a result: a `Label:`
/// prefix, `"quoted"` comments and a trailing `// comment`. Keep in step with
/// `calc_dim_ranges` in the desktop app's `editor/layout.rs`.
fn calc_dim_ranges(text: &str, content: Range<usize>) -> Vec<Range<usize>> {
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
    // Quoted text reads as a space; blank it byte for byte, so offsets in
    // `stripped` match `body`.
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
        let label = &stripped[lead..];
        if label.starts_with(char::is_alphabetic)
            && let Some(colon) = label.find(':')
            && !label[..colon].contains('=')
            && label[colon + 1..]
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

#[cfg(test)]
mod tests {
    use super::*;
    use margin_calc::Rates;

    fn lines(text: &str) -> Vec<Value> {
        analyze(text, &Calculator::new(Rates::fallback()))["lines"]
            .as_array()
            .unwrap()
            .clone()
    }

    #[test]
    fn results_labels_and_kinds() {
        let lines = lines("# Budget\nFlights: 2 * 180 EUR\n- [x] 20% of 50\nbuy 2 eggs");
        assert_eq!(lines[0]["k"], "heading");
        assert_eq!(lines[1]["d"], "€360.00");
        assert_eq!(lines[1]["q"], json!([[9, 17]]), "the label is dimmed");
        assert_eq!(lines[2]["k"], "task");
        assert_eq!(lines[2]["n"], 1);
        assert_eq!(lines[2]["d"], "10");
        assert!(lines[3].get("d").is_none(), "prose shows nothing");
    }

    #[test]
    fn offsets_are_utf16_in_the_whole_text() {
        // é is 2 bytes and 1 unit; 🧮 is 4 bytes and 2 units.
        let lines = lines("é🧮\n**ñ** x");
        assert_eq!(lines[0]["r"], json!([0, 3]));
        assert_eq!(lines[1]["r"], json!([4, 11]));
        assert_eq!(lines[1]["s"][0]["r"], json!([4, 9]));
        assert_eq!(lines[1]["s"][0]["m"], json!([[4, 6], [7, 9]]));
    }

    #[test]
    fn code_is_not_evaluated_and_images_are_found() {
        let text = "```rust\n1 + 1\n```\n![](a.assets/b.png){width=200}";
        let all = analyze(text, &Calculator::new(Rates::fallback()));
        assert_eq!(all["code"], json!([[0, 2]]));
        assert_eq!(all["lines"][0]["g"], "rust");
        assert!(all["lines"][1].get("d").is_none());
        assert_eq!(all["lines"][3]["i"], "a.assets/b.png");
        assert_eq!(all["lines"][3]["w"], 200);
    }
}
