//! Margin's math engine: Numi-style line-by-line evaluation.
//!
//! Pure: no UI, no I/O. The app passes rates in; fetching lives in the app.
//!
//! # Evaluation model
//!
//! [`Calculator::evaluate`] runs the lines of a note top to bottom with one
//! shared scope and returns one `Option<LineResult>` per line. A line gets a
//! result only when **all** of it parses as a calculation; prose, comments,
//! empty lines and errors (unknown words, division by zero, unit mismatch)
//! give `None`, so the margin stays quiet. A line also needs an actual value
//! (a number, constant, variable, function or `sum`/`prev`): `Minutes` or
//! `km in m` alone stay prose.
//!
//! # Syntax
//!
//! | Feature | Examples |
//! |---|---|
//! | Numbers | `42`, `3.14`, `.5`, `1,000,000`, `1_000`, `1e3`, `0x1F`, `0b101`, `0o17` |
//! | Scales | `5k`, `2 thousand`, `1.5M`, `3 million`, `2 billion`/`2bn`, `1 trillion` (`K` is kelvin, `m` is metres) |
//! | Operators | `+ - * / ^` (also `**`, `×`, `÷`), `mod`, unary `-`, `5!`, parentheses |
//! | Word operators | `plus`, `minus`, `times`, `multiplied by`, `divided by`, `divide by`, `per` |
//! | Implicit multiplication | `2(3)`, `2pi`, `3 sqrt(4)`; binds tighter than `*` and `/`, so `100 km / 2 h` is `50 km/h` |
//! | Functions | `sqrt cbrt abs round ceil floor ln exp log log2 log10 sin cos tan asin acos atan sinh cosh tanh fact min max root`; `arcsin`… aliases; `round(x, n)`; `log(b, x)` is log base `b`; `root(n, x)` or `root n x` is the `n`th root (`root 3 27` = `3`); parentheses optional for one argument (`sqrt 16`) |
//! | Constants | `pi`/`π`, `e`, `tau`/`τ` |
//! | Trigonometry | radians by default; `sin(45°)`, `cos(60 deg)` |
//! | Variables | `rent = 1200`, `house rent = 1200` then `house rent * 12`; case-insensitive, longest name wins, shadows units and currencies |
//! | Previous result | `prev`, `ans` |
//! | Block aggregates | `sum`/`total`, `avg`/`average`/`mean`, `count` |
//! | Percentages | `20% of 50`, `50 + 10%`, `50 - 10%`, `10% on 50`, `10% off 50`, `50 * 10%`, `10 as % of 50`, `10 as a % of 50`, `5% of what is 6`, `0.25 as %` |
//! | Conversions | `in`, `to`, `as`, `into`: `5 km in mi`, `20 C to F`, `100 USD in EUR`, `90 min as h`; an unfinished one (`5 kg in`, `5 km to`) gives `None` |
//! | Mixed quantities | `5 ft 3 in` = `5.25 ft`, `1 h 30 min` = `1.5 h`, `1 meter 20 cm` = `1.2 m`: same kind, each part smaller than the one before, result in the first unit |
//! | Output formats | `255 in hex`, `5 in bin`/`binary`, `8 in oct`/`octal`, `1500 in sci`/`scientific`, `0xFF in dec` |
//! | Labels | `Rent: 1200` (letter-initial text, colon then a space or end) |
//! | Comments | `// whole line`, `5 + 5 // trailing`, `5 "inline" + 3` |
//!
//! `%` is a percent sign unless an operand follows it: `10 % 3` is modulo,
//! `10%` and `10% of 50` are percents. `mod` keeps the sign of the left side.
//! A `,` between digits is a thousands separator only when exactly three
//! digits follow (`1,000`), so write `max(100, 200)` with a space.
//!
//! # Units
//!
//! Quantities carry units through arithmetic. Adding or comparing compatible
//! units converts to the left operand's unit (`5 km + 300 m` = `5.3 km`);
//! a plain number adopts the other side's unit (`$10 + 5` = `$15.00`);
//! incompatible units give `None`. Multiplying and dividing build compound
//! units (`2 m * 3 m` = `6 m²`, `100 km / 2 h` = `50 km/h`).
//!
//! Short symbols are case-sensitive (`m` metre vs `M` million, `b` bit vs
//! `B` byte, `K` kelvin); long names are case-insensitive and may be plural.
//!
//! | Kind | Units |
//! |---|---|
//! | Length | `mm cm m km um/µm nm in/inch ft/foot/feet yd mi/mile nmi/nautical mile` |
//! | Area | `m2/m²/sqm`, `km2`, `cm2`, `ft2/sqft`, `sq m`, `square feet`, `ha/hectare`, `acre` |
//! | Volume | `ml cl dl l/L/liter`, `m3/m³`, `cm3/cc`, `cubic m`, `gal qt pint cup tbsp tsp`, `fl oz` (US measures) |
//! | Mass | `mg g kg t/tonne lb/lbs/pound oz/ounce stone` |
//! | Temperature | `C/°C/celsius`, `F/°F/fahrenheit`, `K/kelvin` (conversions are affine) |
//! | Time | `ms s/sec/second min/minute h/hr/hour day week month year/yr` (a year is 365.25 days, a month 1/12 year) |
//! | Data | `b/bit`, `B/byte`, decimal `kb Mb Gb Tb` bits and `kB/KB MB GB TB PB` bytes, binary `KiB MiB GiB TiB`; lower-case `mb gb tb` mean bytes |
//! | Speed | `m/s`, `km/h`/`kmh`/`kph`, `mph`, `kn`/`knot` |
//! | Angle | `deg`/`degree`/`°`, `rad`/`radian` |
//!
//! `in` is a conversion only when a unit, currency or format follows it:
//! `5 in` is five inches, and `5 in cm` and `5 in in cm` are both `12.7 cm`
//! (a bare number converted to a length is in inches). A trailing `in` after
//! a value that already has a unit is an unfinished conversion: `5 kg in` is
//! `None`, not `5 kg·in`.
//!
//! # Currencies
//!
//! ISO codes are case-insensitive (`100 usd in eur`), except codes that are
//! English words (`ALL`, `TRY`, `PEN`, `CUP`, …), which must be upper case.
//! Symbols work as prefix or suffix: `$`, `€`, `£`, `¥`, `₹`, `₩`, … (`$` is
//! USD, `¥` is JPY), and so do codes (`100 USD`, `USD 100`, `eur 1k`); a
//! prefix starts an operand, so `5 USD 100` stays prose. `dollars`, `euros`
//! and `yen` are names. Mixed currency
//! arithmetic converts to the left currency (`100 USD + 20 EUR`). A currency
//! missing from [`Rates`] is unknown. Units win over currency codes.
//!
//! # Blocks
//!
//! A block ends at an empty line or a [`InputKind::Heading`]. `sum`, `avg`
//! and `count` cover the results above in the current block, including
//! assignment lines but excluding percentages and other aggregate lines.
//! `prev` is the last result, across blocks.
//!
//! # Formatting
//!
//! Results are rounded to 10 significant digits, shown with up to 6
//! decimals and `,` grouping (`1,234.5`), in e-notation from `1e15` and
//! below `1e-4`. Units follow with a space (`3.106856 mi`, `45°`), currencies
//! use two decimals with a symbol prefix (`$12.50`, `€92.40`) or an ISO suffix
//! (`1,234.00 CHF`), percentages end in `%`. [`LineResult::copy`] is the
//! display text without grouping separators.

mod currency;
mod eval;
mod format;
mod functions;
mod lexer;
mod line;
mod parser;
mod units;
mod value;

pub use currency::Rates;

/// How the app wants a line treated (decided by the markdown classifier).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InputKind {
    /// Evaluate `text` as a possible calculation.
    Math,
    /// A heading: never evaluated, ends the current `sum` block.
    Heading,
    /// Never evaluated (code blocks, separators); does not end a block.
    Ignore,
}

#[derive(Clone, Copy, Debug)]
pub struct LineInput<'a> {
    /// Text to evaluate (markdown list/quote/task markers already stripped).
    pub text: &'a str,
    pub kind: InputKind,
}

#[derive(Clone, Debug, PartialEq)]
pub struct LineResult {
    /// Formatted for the margin, e.g. `1,234.5`, `3.11 mi`, `€92.40`.
    pub display: String,
    /// Copied to the clipboard on click: no grouping separators.
    pub copy: String,
}

pub struct Calculator {
    rates: Rates,
}

impl Calculator {
    pub fn new(rates: Rates) -> Self {
        Self { rates }
    }

    pub fn rates(&self) -> &Rates {
        &self.rates
    }

    /// Evaluates a document top to bottom; output has one entry per input line.
    pub fn evaluate(&self, lines: &[LineInput<'_>]) -> Vec<Option<LineResult>> {
        eval::evaluate(&self.rates, lines)
    }

    /// Convenience for plain text: `#` lines are headings, others are math.
    pub fn evaluate_text(&self, text: &str) -> Vec<Option<LineResult>> {
        let lines: Vec<LineInput<'_>> = text
            .split('\n')
            .map(|text| LineInput {
                text,
                kind: if text.trim_start().starts_with('#') {
                    InputKind::Heading
                } else {
                    InputKind::Math
                },
            })
            .collect();
        self.evaluate(&lines)
    }
}
