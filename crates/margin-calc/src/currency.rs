//! Exchange rates and currency names, codes and symbols.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::lexer::lower;
use crate::units::Atom;

/// Exchange rates relative to `base` (units of currency per 1 base).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Rates {
    pub base: String,
    pub date: String,
    pub rates: BTreeMap<String, f64>,
}

impl Rates {
    /// Embedded snapshot used when there is no cache and no network.
    pub fn fallback() -> Self {
        Self::from_frankfurter_json(include_str!("../data/rates-fallback.json"))
            .expect("embedded rates snapshot is valid")
    }

    /// Parses `https://api.frankfurter.dev/v1/latest?base=EUR` responses.
    ///
    /// Codes are upper-cased; non-positive or non-finite rates are dropped.
    /// Returns `None` for anything that is not a usable rates document.
    pub fn from_frankfurter_json(json: &str) -> Option<Self> {
        #[derive(Deserialize)]
        struct Response {
            base: String,
            date: String,
            rates: BTreeMap<String, f64>,
        }
        let response: Response = serde_json::from_str(json).ok()?;
        let base = response.base.trim().to_ascii_uppercase();
        if !is_code(&base) {
            return None;
        }
        let rates: BTreeMap<String, f64> = response
            .rates
            .into_iter()
            .filter(|(code, rate)| is_code(code) && rate.is_finite() && *rate > 0.0)
            .map(|(code, rate)| (code.to_ascii_uppercase(), rate))
            .collect();
        (!rates.is_empty()).then_some(Self {
            base,
            date: response.date,
            rates,
        })
    }

    pub fn to_json(&self) -> String {
        serde_json::to_string(self).expect("rates serialize")
    }

    pub fn from_cache_json(json: &str) -> Option<Self> {
        serde_json::from_str(json).ok()
    }

    /// Base-currency units per one unit of `code` (upper-case ISO code).
    pub(crate) fn factor(&self, code: &str) -> Option<f64> {
        if self.base.eq_ignore_ascii_case(code) {
            return Some(1.0);
        }
        let rate = *self.rates.get(code)?;
        (rate.is_finite() && rate > 0.0).then_some(1.0 / rate)
    }
}

fn is_code(code: &str) -> bool {
    code.len() == 3 && code.bytes().all(|b| b.is_ascii_alphabetic())
}

/// ISO codes that are also English words: only recognized in upper case.
const WORD_CODES: &[&str] = &[
    "ALL", "BAM", "BOB", "CUP", "GEL", "MAD", "MOP", "PEN", "SOS", "TOP", "TRY",
];

/// The currency atom for an upper-case ISO `code`, if `rates` knows it.
pub(crate) fn atom(code: &str, rates: &Rates) -> Option<Atom> {
    let factor = rates.factor(code)?;
    let b = code.as_bytes();
    Some(Atom::Currency {
        code: [b[0], b[1], b[2]],
        factor,
    })
}

/// A currency written as a word: an ISO code (`usd`, `EUR`) or a name
/// (`dollars`, `euros`, `yen`).
pub(crate) fn word(word: &str, rates: &Rates) -> Option<Atom> {
    match &*lower(word) {
        "dollar" | "dollars" => return atom("USD", rates),
        "euro" | "euros" => return atom("EUR", rates),
        "yen" => return atom("JPY", rates),
        _ => {}
    }
    if !is_code(word) {
        return None;
    }
    let code = word.to_ascii_uppercase();
    if WORD_CODES.contains(&code.as_str()) && word != code {
        return None;
    }
    atom(&code, rates)
}

/// The ISO code for a currency symbol character.
pub(crate) fn symbol_code(c: char) -> Option<&'static str> {
    Some(match c {
        '$' => "USD",
        '€' => "EUR",
        '£' => "GBP",
        '¥' => "JPY",
        '₹' => "INR",
        '₩' => "KRW",
        '₺' => "TRY",
        '₪' => "ILS",
        '₱' => "PHP",
        '฿' => "THB",
        '₽' => "RUB",
        _ => return None,
    })
}

/// The prefix symbol used when displaying `code`, if it has a common one.
pub(crate) fn display_symbol(code: &str) -> Option<&'static str> {
    Some(match code {
        "USD" => "$",
        "EUR" => "€",
        "GBP" => "£",
        "JPY" => "¥",
        "INR" => "₹",
        "KRW" => "₩",
        _ => return None,
    })
}
