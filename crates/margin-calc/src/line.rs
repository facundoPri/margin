//! Line structure around the expression: comments, labels, assignments.

use std::borrow::Cow;

use crate::lexer::lower;

/// Words that can never be part of a variable name.
pub(crate) fn is_reserved(lower: &str) -> bool {
    lower == "in" || is_operator_word(lower)
}

/// Words that act as operators or keywords, so they never start an operand.
/// (`in` is excluded: on its own it is the inch.)
pub(crate) fn is_operator_word(lower: &str) -> bool {
    matches!(
        lower,
        "to" | "as"
            | "into"
            | "of"
            | "on"
            | "off"
            | "what"
            | "is"
            | "plus"
            | "minus"
            | "times"
            | "multiplied"
            | "divided"
            | "divide"
            | "by"
            | "mod"
            | "per"
    )
}

/// Removes `// comments` (at the start or after whitespace, so URLs stay
/// intact) and `"quoted"` inline comments.
pub(crate) fn strip_comments(text: &str) -> Cow<'_, str> {
    let mut text = Cow::Borrowed(text);
    if let Some(i) = text
        .match_indices("//")
        .map(|(i, _)| i)
        .find(|&i| i == 0 || text[..i].ends_with(char::is_whitespace))
    {
        text = match text {
            Cow::Borrowed(s) => Cow::Borrowed(&s[..i]),
            Cow::Owned(s) => Cow::Owned(s[..i].to_string()),
        };
    }
    if !text.contains(['"', '“', '”']) {
        return text;
    }
    let mut out = String::with_capacity(text.len());
    let mut quoted = false;
    for c in text.chars() {
        match c {
            '"' | '“' | '”' => {
                quoted = !quoted;
                out.push(' ');
            }
            _ if !quoted => out.push(c),
            _ => {}
        }
    }
    Cow::Owned(out)
}

/// Drops a `Label:` prefix: letter-initial, colon followed by a space or the
/// end. `10:30` and `https://…` are not labels.
pub(crate) fn strip_label(text: &str) -> &str {
    let t = text.trim_start();
    if !t.starts_with(char::is_alphabetic) {
        return text;
    }
    let Some(colon) = t.find(':') else {
        return text;
    };
    if t[..colon].contains('=') {
        return text;
    }
    let rest = &t[colon + 1..];
    if rest.is_empty() || rest.starts_with(char::is_whitespace) {
        rest
    } else {
        text
    }
}

pub(crate) enum Body<'s> {
    Expr(&'s str),
    /// `name = expr`; the name as lower-case words.
    Assign(Vec<String>, &'s str),
}

/// Splits off an assignment. `None` when the line has an `=` but no valid
/// variable name before it.
pub(crate) fn body(text: &str) -> Option<Body<'_>> {
    let Some(eq) = text.find('=') else {
        return Some(Body::Expr(text));
    };
    let words = name(&text[..eq])?;
    Some(Body::Assign(words, &text[eq + 1..]))
}

/// A variable name: letter-initial words of letters, digits and `_`, or
/// all-digit words after the first (`iPhone 15`), none of them reserved.
fn name(text: &str) -> Option<Vec<String>> {
    let mut words = Vec::new();
    for (i, w) in text.split_whitespace().enumerate() {
        let wordlike = w.starts_with(|c: char| c.is_alphabetic() || c == '_')
            && w.chars().all(|c| c.is_alphanumeric() || c == '_');
        let digits = i > 0 && w.bytes().all(|b| b.is_ascii_digit());
        if !(wordlike || digits) {
            return None;
        }
        let lower = lower(w);
        if is_reserved(&lower) {
            return None;
        }
        words.push(lower.into_owned());
    }
    (!words.is_empty()).then_some(words)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn comments() {
        let cases = [
            ("5 + 5 // note", "5 + 5"),
            ("// all comment", ""),
            ("https://example.com", "https://example.com"),
            ("5 \"apples\" + 3", "5 + 3"),
            ("5 “apples” + 3", "5 + 3"),
            ("5 \"open", "5"),
        ];
        for (src, want) in cases {
            let got = strip_comments(src);
            assert_eq!(
                got.split_whitespace().collect::<Vec<_>>().join(" "),
                want,
                "{src}"
            );
        }
    }

    #[test]
    fn labels() {
        let cases = [
            ("Rent: 1200", " 1200"),
            ("Rent:", ""),
            ("10:30", "10:30"),
            ("http://x.y", "http://x.y"),
            ("a = b: 3", "a = b: 3"),
            ("plain 5", "plain 5"),
        ];
        for (src, want) in cases {
            assert_eq!(strip_label(src), want, "{src}");
        }
    }

    #[test]
    fn names() {
        assert_eq!(
            name("House Rent "),
            Some(vec!["house".into(), "rent".into()])
        );
        assert_eq!(name("iPhone 15"), Some(vec!["iphone".into(), "15".into()]));
        assert_eq!(name("15 x"), None);
        assert_eq!(name("rent in paris"), None);
        assert_eq!(name("a-b"), None);
        assert_eq!(name("  "), None);
    }
}
