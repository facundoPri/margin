//! Turning values into margin text.

use crate::LineResult;
use crate::currency::display_symbol;
use crate::units::Unit;
use crate::value::Value;

/// Output form requested with `in hex`, `in sci`, …
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Format {
    Normal,
    Hex,
    Bin,
    Oct,
    Sci,
}

impl Format {
    pub fn from_word(lower: &str) -> Option<Self> {
        Some(match lower {
            "hex" | "hexadecimal" => Format::Hex,
            "bin" | "binary" => Format::Bin,
            "oct" | "octal" => Format::Oct,
            "sci" | "scientific" => Format::Sci,
            "dec" | "decimal" => Format::Normal,
            _ => return None,
        })
    }
}

/// Values at or beyond these magnitudes use e-notation.
const LARGE: f64 = 1e15;
const SMALL: f64 = 1e-4;

pub(crate) fn result(value: &Value, format: Format) -> Option<LineResult> {
    let shown = display(value, format, true)?;
    // Only a measure is shown shorter than it is copied.
    let shortened = format == Format::Normal
        && matches!(value, Value::Qty(q) if !q.unit.is_none() && q.unit.currency().is_none());
    let mut copy = if shortened {
        display(value, format, false)?
    } else {
        shown.clone()
    };
    if copy.contains(',') {
        copy.retain(|c| c != ',');
    }
    Some(LineResult {
        display: shown,
        copy,
    })
}

/// `compact` shortens unit quantities for the margin (`3.11 mi`); the copied
/// value keeps full precision.
fn display(value: &Value, format: Format, compact: bool) -> Option<String> {
    match value {
        Value::Pct(p) => match format {
            Format::Normal => Some(format!("{}%", number(p * 100.0))),
            Format::Sci => Some(format!("{}%", sci(p * 100.0))),
            _ => None,
        },
        Value::Qty(q) => match format {
            Format::Hex | Format::Bin | Format::Oct => {
                q.unit.is_none().then_some(())?;
                radix(q.v, format)
            }
            Format::Sci => Some(with_unit(sci(q.v), &q.unit)),
            Format::Normal => Some(match q.unit.currency() {
                Some(code) => money(q.v, code),
                None if compact && !q.unit.is_none() => with_unit(compact_number(q.v), &q.unit),
                None => with_unit(number(q.v), &q.unit),
            }),
        },
    }
}

fn with_unit(mut text: String, unit: &Unit) -> String {
    if unit.is_none() {
        return text;
    }
    let plural = text != "1" && text != "-1";
    let symbol = unit.render(plural);
    if symbol != "°" {
        text.push(' ');
    }
    text.push_str(&symbol);
    text
}

/// Rounds to 10 significant digits, which removes binary float noise
/// (`0.1 + 0.2` → `0.3`), but never drops integer digits a double can hold
/// (`123456789012` stays exact).
fn round_sig(v: f64) -> f64 {
    round_keeping(v, 0)
}

/// Like [`round_sig`], also keeping `decimals` digits after the point.
fn round_keeping(v: f64, decimals: i32) -> f64 {
    // Every digit of a whole number below `LARGE` is kept anyway.
    if v.fract() == 0.0 && v.abs() < LARGE || !v.is_finite() {
        return v;
    }
    let int_digits = v.abs().log10().floor() as i32 + 1;
    let digits = (int_digits + decimals).clamp(10, 15) as usize;
    format!("{v:.*e}", digits - 1).parse().unwrap_or(v)
}

fn trim_zeros(s: &str) -> &str {
    if s.contains('.') {
        s.trim_end_matches('0').trim_end_matches('.')
    } else {
        s
    }
}

/// `1,234.5`: up to 6 decimals, thousands grouping, e-notation for very
/// large or very small magnitudes.
pub(crate) fn number(v: f64) -> String {
    let r = round_sig(v);
    if r == 0.0 {
        return "0".into();
    }
    if r.abs() >= LARGE || r.abs() < SMALL {
        return sci(r);
    }
    let fixed = format!("{r:.6}");
    group(trim_zeros(&fixed))
}

/// Unit quantities in the margin: 2 decimals from 1 up (`3.11 mi`), 4
/// significant digits below 1 (`0.0254 m`), otherwise like [`number`].
fn compact_number(v: f64) -> String {
    let r = round_sig(v);
    if r == 0.0 || r.abs() >= LARGE || r.abs() < SMALL {
        return number(r);
    }
    if r.abs() >= 1.0 {
        let fixed = format!("{r:.2}");
        return group(trim_zeros(&fixed));
    }
    let decimals = (3 - r.abs().log10().floor() as i32).clamp(0, 10) as usize;
    let fixed = format!("{r:.decimals$}");
    group(trim_zeros(&fixed))
}

/// `1.5e3`: mantissa with up to 6 decimals.
fn sci(v: f64) -> String {
    let r = round_sig(v);
    if r == 0.0 {
        return "0".into();
    }
    let s = format!("{r:.6e}");
    let (mantissa, exp) = s.split_once('e').unwrap_or((&s, "0"));
    format!("{}e{exp}", trim_zeros(mantissa))
}

/// Inserts `,` every three integer digits.
fn group(s: &str) -> String {
    let (sign, rest) = s.strip_prefix('-').map_or(("", s), |r| ("-", r));
    let (int, frac) = rest
        .split_once('.')
        .map_or((rest, None), |(i, f)| (i, Some(f)));
    let mut out = String::with_capacity(s.len() + int.len() / 3);
    out.push_str(sign);
    let head = (int.len() + 2) % 3 + 1;
    out.push_str(&int[..head.min(int.len())]);
    for i in (head..int.len()).step_by(3) {
        out.push(',');
        out.push_str(&int[i..i + 3]);
    }
    if let Some(frac) = frac {
        out.push('.');
        out.push_str(frac);
    }
    out
}

/// `$12.50`, `-€3.00`, `1,234.00 CHF`.
fn money(v: f64, code: &str) -> String {
    let r = round_keeping(v, 2);
    let symbol = display_symbol(code);
    if r.abs() >= LARGE {
        let s = sci(r);
        return match symbol {
            Some(sym) => match s.strip_prefix('-') {
                Some(abs) => format!("-{sym}{abs}"),
                None => format!("{sym}{s}"),
            },
            None => format!("{s} {code}"),
        };
    }
    let fixed = format!("{:.2}", r.abs());
    let sign = if r < 0.0 && fixed != "0.00" { "-" } else { "" };
    let amount = group(&fixed);
    match symbol {
        Some(sym) => format!("{sign}{sym}{amount}"),
        None => format!("{sign}{amount} {code}"),
    }
}

/// `0xFF`, `0b101`, `0o17`: whole numbers only.
fn radix(v: f64, format: Format) -> Option<String> {
    let r = if v.fract() == 0.0 { v } else { round_sig(v) };
    if r.fract() != 0.0 || r.abs() > 9_007_199_254_740_992.0 {
        return None;
    }
    let sign = if r < 0.0 { "-" } else { "" };
    let n = r.abs() as u64;
    Some(match format {
        Format::Hex => format!("{sign}0x{n:X}"),
        Format::Bin => format!("{sign}0b{n:b}"),
        _ => format!("{sign}0o{n:o}"),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers() {
        let cases = [
            (0.0, "0"),
            (-0.0, "0"),
            (1.0, "1"),
            (1234.5, "1,234.5"),
            (-1234567.25, "-1,234,567.25"),
            (0.1 + 0.2, "0.3"),
            (1.0 / 3.0, "0.333333"),
            (2.0 / 3.0, "0.666667"),
            (100.0, "100"),
            (999999.0, "999,999"),
            (1e14, "100,000,000,000,000"),
            (1e15, "1e15"),
            (1.5e20, "1.5e20"),
            (0.0001, "0.0001"),
            (0.00001, "1e-5"),
            (-2.5e-7, "-2.5e-7"),
            (123456789.123456, "123,456,789.1"),
            (123456789012.0, "123,456,789,012"),
            (999999999999999.0, "999,999,999,999,999"),
        ];
        for (v, want) in cases {
            assert_eq!(number(v), want, "{v}");
        }
    }

    #[test]
    fn money_forms() {
        assert_eq!(money(12.5, "USD"), "$12.50");
        assert_eq!(money(-3.0, "EUR"), "-€3.00");
        assert_eq!(money(1234.0, "CHF"), "1,234.00 CHF");
        assert_eq!(money(-0.001, "GBP"), "£0.00");
        assert_eq!(money(1234567890.12, "USD"), "$1,234,567,890.12");
    }

    #[test]
    fn radix_forms() {
        assert_eq!(radix(255.0, Format::Hex).as_deref(), Some("0xFF"));
        assert_eq!(radix(-5.0, Format::Bin).as_deref(), Some("-0b101"));
        assert_eq!(radix(8.0, Format::Oct).as_deref(), Some("0o10"));
        assert_eq!(radix(1.5, Format::Hex), None);
    }
}
