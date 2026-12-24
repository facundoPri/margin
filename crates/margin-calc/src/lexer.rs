//! Tokenizer: numbers, words and symbols with byte spans into the line.

use std::borrow::Cow;

use crate::currency;

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Tok {
    Num(f64),
    /// Letter-initial run of letters, digits and `_` (`km`, `m²`, `x1`).
    Word,
    Plus,
    Minus,
    Star,
    Slash,
    Caret,
    LParen,
    RParen,
    Comma,
    Percent,
    Bang,
    Degree,
    /// A standalone superscript power (`5²`).
    Sup(i8),
    /// A currency symbol, resolved to its ISO code.
    Currency(&'static str),
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct Token {
    pub tok: Tok,
    pub start: usize,
    pub end: usize,
}

/// `text` in lower case, copied only when that differs.
pub(crate) fn lower(text: &str) -> Cow<'_, str> {
    if text
        .bytes()
        .all(|b| b.is_ascii() && !b.is_ascii_uppercase())
    {
        Cow::Borrowed(text)
    } else {
        Cow::Owned(text.to_lowercase())
    }
}

impl Token {
    pub fn text<'s>(&self, src: &'s str) -> &'s str {
        &src[self.start..self.end]
    }
}

/// Splits `src` into tokens; `None` on any character that cannot appear in a
/// calculation (`:`, `'`, `?`, …), which makes the whole line prose.
pub(crate) fn lex(src: &str) -> Option<Vec<Token>> {
    let mut out = Vec::new();
    let mut chars = src.char_indices().peekable();
    while let Some(&(start, c)) = chars.peek() {
        if c.is_whitespace() {
            chars.next();
            continue;
        }
        let (tok, end) = if c.is_ascii_digit()
            || (c == '.' && src[start + 1..].starts_with(|d: char| d.is_ascii_digit()))
        {
            let (value, number_end) = number(src, start)?;
            while chars.next_if(|&(j, _)| j < number_end).is_some() {}
            (Tok::Num(value), number_end)
        } else if c.is_alphabetic() || c == '_' {
            let mut word_end = start;
            while let Some((j, d)) = chars.next_if(|&(_, d)| d.is_alphanumeric() || d == '_') {
                word_end = j + d.len_utf8();
            }
            (Tok::Word, word_end)
        } else {
            chars.next();
            let mut symbol_end = start + c.len_utf8();
            let tok = match c {
                '+' => Tok::Plus,
                '-' | '−' | '–' => Tok::Minus,
                '*' if src[symbol_end..].starts_with('*') => {
                    chars.next();
                    symbol_end += 1;
                    Tok::Caret
                }
                '*' | '×' | '·' => Tok::Star,
                '/' | '÷' => Tok::Slash,
                '^' => Tok::Caret,
                '(' => Tok::LParen,
                ')' => Tok::RParen,
                ',' => Tok::Comma,
                '%' => Tok::Percent,
                '!' => Tok::Bang,
                '°' => Tok::Degree,
                '²' => Tok::Sup(2),
                '³' => Tok::Sup(3),
                _ => Tok::Currency(currency::symbol_code(c)?),
            };
            (tok, symbol_end)
        };
        out.push(Token { tok, start, end });
    }
    Some(out)
}

/// Parses a numeric literal at `start`: `42`, `1,000,000`, `1_000`, `.5`,
/// `1.5e3`, `0x1F`, `0b101`, `0o17`. Returns the value and the end offset.
fn number(src: &str, start: usize) -> Option<(f64, usize)> {
    let b = src.as_bytes();
    if b[start] == b'0' {
        let radix = match b.get(start + 1) {
            Some(b'x' | b'X') => 16,
            Some(b'b' | b'B') => 2,
            Some(b'o' | b'O') => 8,
            _ => 0,
        };
        if radix != 0
            && b.get(start + 2)
                .is_some_and(|c| (*c as char).is_digit(radix))
        {
            let mut digits = String::new();
            let mut i = start + 2;
            while let Some(&c) = b.get(i) {
                if (c as char).is_digit(radix) {
                    digits.push(c as char);
                } else if c != b'_' {
                    break;
                }
                i += 1;
            }
            return Some((u64::from_str_radix(&digits, radix).ok()? as f64, i));
        }
    }

    let digit = |i: usize| b.get(i).is_some_and(u8::is_ascii_digit);
    let mut separated = false;
    let mut i = start;
    let mut group = 0;
    let mut grouped = false;
    while let Some(&c) = b.get(i) {
        if c.is_ascii_digit() {
            group += 1;
        } else if c == b'_' && i > start && digit(i - 1) && digit(i + 1) {
            separated = true;
        } else if c == b','
            && (if grouped {
                group == 3
            } else {
                (1..=3).contains(&group)
            })
            && digit(i + 1)
            && digit(i + 2)
            && digit(i + 3)
            && !digit(i + 4)
            && b.get(i + 4) != Some(&b'_')
        {
            separated = true;
            grouped = true;
            group = 0;
        } else {
            break;
        }
        i += 1;
    }
    if b.get(i) == Some(&b'.') && digit(i + 1) {
        i += 1;
        while let Some(&c) = b.get(i) {
            if c == b'_' && digit(i - 1) && digit(i + 1) {
                separated = true;
            } else if !c.is_ascii_digit() {
                break;
            }
            i += 1;
        }
    }
    if matches!(b.get(i), Some(b'e' | b'E')) {
        let sign = usize::from(matches!(b.get(i + 1), Some(b'+' | b'-')));
        if digit(i + 1 + sign) {
            i += 1 + sign;
            while digit(i) {
                i += 1;
            }
        }
    }
    let text = &src[start..i];
    let value = if separated {
        text.replace([',', '_'], "").parse()
    } else {
        text.parse()
    };
    Some((value.ok()?, i))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn nums(src: &str) -> Option<Vec<f64>> {
        lex(src).map(|toks| {
            toks.iter()
                .filter_map(|t| match t.tok {
                    Tok::Num(v) => Some(v),
                    _ => None,
                })
                .collect()
        })
    }

    #[test]
    fn number_literals() {
        let cases: &[(&str, &[f64])] = &[
            ("42", &[42.0]),
            ("1,000,000", &[1e6]),
            ("1,234.5", &[1234.5]),
            ("1_000", &[1000.0]),
            (".5", &[0.5]),
            ("1e3", &[1000.0]),
            ("2.5E-2", &[0.025]),
            ("0x1F", &[31.0]),
            ("0b101", &[5.0]),
            ("0o17", &[15.0]),
            ("0xff_ff", &[65535.0]),
            ("1,2", &[1.0, 2.0]),
            ("1, 200", &[1.0, 200.0]),
            ("1,0000", &[1.0, 0.0]),
            ("1234,567", &[1234.0, 567.0]),
            ("2e", &[2.0]),
            ("5km", &[5.0]),
        ];
        for (src, want) in cases {
            assert_eq!(nums(src).as_deref(), Some(*want), "{src}");
        }
    }

    #[test]
    fn rejects_unknown_characters() {
        for src in ["10:30", "don't", "a?b", "x & y", "5."] {
            assert!(lex(src).is_none(), "{src}");
        }
    }

    #[test]
    fn words_keep_superscripts_and_unicode() {
        let src = "5 m² µm";
        let toks = lex(src).unwrap();
        let words: Vec<&str> = toks
            .iter()
            .filter(|t| t.tok == Tok::Word)
            .map(|t| t.text(src))
            .collect();
        assert_eq!(words, ["m²", "µm"]);
    }
}
