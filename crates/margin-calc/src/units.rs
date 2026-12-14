//! Physical units: definitions, name lookup and compound units.

use crate::lexer::{Tok, Token};

/// Exponents of the base dimensions, indexed by the `*_DIM` constants.
pub(crate) type Dim = [i8; 7];

const LENGTH: usize = 0;
const MASS: usize = 1;
const TIME: usize = 2;
const TEMPERATURE: usize = 3;
const DATA: usize = 4;
const ANGLE: usize = 5;
const CURRENCY: usize = 6;

const fn dim(index: usize, pow: i8) -> Dim {
    let mut d = [0; 7];
    d[index] = pow;
    d
}

pub(crate) const DIMENSIONLESS: Dim = [0; 7];
pub(crate) const LENGTH_DIM: Dim = dim(LENGTH, 1);
const AREA_DIM: Dim = dim(LENGTH, 2);
const VOLUME_DIM: Dim = dim(LENGTH, 3);
const MASS_DIM: Dim = dim(MASS, 1);
const TIME_DIM: Dim = dim(TIME, 1);
const TEMPERATURE_DIM: Dim = dim(TEMPERATURE, 1);
const DATA_DIM: Dim = dim(DATA, 1);
pub(crate) const ANGLE_DIM: Dim = dim(ANGLE, 1);
pub(crate) const CURRENCY_DIM: Dim = dim(CURRENCY, 1);
const SPEED_DIM: Dim = {
    let mut d = dim(LENGTH, 1);
    d[TIME] = -1;
    d
};

/// A named unit. `si = value * factor + offset` (base units: m, kg, s, K,
/// bit, rad).
#[derive(Debug)]
pub(crate) struct UnitDef {
    pub symbol: &'static str,
    /// Display form for values other than 1 (`days`), when it differs.
    pub plural: Option<&'static str>,
    pub dim: Dim,
    pub factor: f64,
    pub offset: f64,
}

macro_rules! units {
    ($($name:ident = $sym:literal $(/ $plural:literal)?, $dim:expr, $factor:expr $(, $offset:expr)?;)*) => {
        $(
            pub(crate) static $name: UnitDef = UnitDef {
                symbol: $sym,
                plural: units!(@plural $($plural)?),
                dim: $dim,
                factor: $factor,
                offset: units!(@offset $($offset)?),
            };
        )*
    };
    (@plural) => { None };
    (@plural $p:literal) => { Some($p) };
    (@offset) => { 0.0 };
    (@offset $o:expr) => { $o };
}

units! {
    // Length (m)
    METER = "m", LENGTH_DIM, 1.0;
    KILOMETER = "km", LENGTH_DIM, 1e3;
    CENTIMETER = "cm", LENGTH_DIM, 1e-2;
    MILLIMETER = "mm", LENGTH_DIM, 1e-3;
    MICROMETER = "µm", LENGTH_DIM, 1e-6;
    NANOMETER = "nm", LENGTH_DIM, 1e-9;
    INCH = "in", LENGTH_DIM, 0.0254;
    FOOT = "ft", LENGTH_DIM, 0.3048;
    YARD = "yd", LENGTH_DIM, 0.9144;
    MILE = "mi", LENGTH_DIM, 1609.344;
    NAUTICAL_MILE = "nmi", LENGTH_DIM, 1852.0;
    // Area (m²)
    HECTARE = "ha", AREA_DIM, 1e4;
    ACRE = "acre" / "acres", AREA_DIM, 4046.8564224;
    // Volume (m³)
    LITER = "L", VOLUME_DIM, 1e-3;
    MILLILITER = "ml", VOLUME_DIM, 1e-6;
    CENTILITER = "cl", VOLUME_DIM, 1e-5;
    DECILITER = "dl", VOLUME_DIM, 1e-4;
    GALLON = "gal", VOLUME_DIM, 3.785411784e-3;
    QUART = "qt", VOLUME_DIM, 9.46352946e-4;
    PINT = "pint" / "pints", VOLUME_DIM, 4.73176473e-4;
    CUP = "cup" / "cups", VOLUME_DIM, 2.365882365e-4;
    FLUID_OUNCE = "fl oz", VOLUME_DIM, 2.95735295625e-5;
    TABLESPOON = "tbsp", VOLUME_DIM, 1.478676478125e-5;
    TEASPOON = "tsp", VOLUME_DIM, 4.92892159375e-6;
    // Mass (kg)
    KILOGRAM = "kg", MASS_DIM, 1.0;
    GRAM = "g", MASS_DIM, 1e-3;
    MILLIGRAM = "mg", MASS_DIM, 1e-6;
    TONNE = "t", MASS_DIM, 1e3;
    POUND = "lb", MASS_DIM, 0.45359237;
    OUNCE = "oz", MASS_DIM, 0.028349523125;
    STONE = "stone", MASS_DIM, 6.35029318;
    // Temperature (K)
    CELSIUS = "°C", TEMPERATURE_DIM, 1.0, 273.15;
    FAHRENHEIT = "°F", TEMPERATURE_DIM, 5.0 / 9.0, 273.15 - 32.0 * 5.0 / 9.0;
    KELVIN = "K", TEMPERATURE_DIM, 1.0;
    // Time (s)
    MILLISECOND = "ms", TIME_DIM, 1e-3;
    SECOND = "s", TIME_DIM, 1.0;
    MINUTE = "min", TIME_DIM, 60.0;
    HOUR = "h", TIME_DIM, 3600.0;
    DAY = "day" / "days", TIME_DIM, 86400.0;
    WEEK = "week" / "weeks", TIME_DIM, 604800.0;
    MONTH = "month" / "months", TIME_DIM, 31557600.0 / 12.0;
    YEAR = "year" / "years", TIME_DIM, 31557600.0;
    // Data (bit)
    BIT = "bit" / "bits", DATA_DIM, 1.0;
    KILOBIT = "kb", DATA_DIM, 1e3;
    MEGABIT = "Mb", DATA_DIM, 1e6;
    GIGABIT = "Gb", DATA_DIM, 1e9;
    TERABIT = "Tb", DATA_DIM, 1e12;
    BYTE = "B", DATA_DIM, 8.0;
    KILOBYTE = "kB", DATA_DIM, 8e3;
    MEGABYTE = "MB", DATA_DIM, 8e6;
    GIGABYTE = "GB", DATA_DIM, 8e9;
    TERABYTE = "TB", DATA_DIM, 8e12;
    PETABYTE = "PB", DATA_DIM, 8e15;
    KIBIBYTE = "KiB", DATA_DIM, 8.0 * 1024.0;
    MEBIBYTE = "MiB", DATA_DIM, 8.0 * 1048576.0;
    GIBIBYTE = "GiB", DATA_DIM, 8.0 * 1073741824.0;
    TEBIBYTE = "TiB", DATA_DIM, 8.0 * 1099511627776.0;
    // Speed (m/s)
    KMH = "km/h", SPEED_DIM, 1.0 / 3.6;
    MPH = "mph", SPEED_DIM, 0.44704;
    KNOT = "kn", SPEED_DIM, 1852.0 / 3600.0;
    // Angle (rad)
    RADIAN = "rad", ANGLE_DIM, 1.0;
    DEGREE = "°", ANGLE_DIM, std::f64::consts::PI / 180.0;
}

/// Case-sensitive symbols (`m` vs `M`, `b` vs `B`, `K`).
fn lookup_symbol(word: &str) -> Option<(&'static UnitDef, i8)> {
    Some(match word {
        "m" => (&METER, 1),
        "km" => (&KILOMETER, 1),
        "cm" => (&CENTIMETER, 1),
        "mm" => (&MILLIMETER, 1),
        "µm" | "μm" | "um" => (&MICROMETER, 1),
        "nm" => (&NANOMETER, 1),
        "in" => (&INCH, 1),
        "ft" => (&FOOT, 1),
        "yd" => (&YARD, 1),
        "mi" => (&MILE, 1),
        "nmi" => (&NAUTICAL_MILE, 1),
        "m2" | "m²" | "sqm" => (&METER, 2),
        "km2" | "km²" => (&KILOMETER, 2),
        "cm2" | "cm²" => (&CENTIMETER, 2),
        "mm2" | "mm²" => (&MILLIMETER, 2),
        "ft2" | "ft²" | "sqft" => (&FOOT, 2),
        "in2" | "in²" => (&INCH, 2),
        "yd2" | "yd²" => (&YARD, 2),
        "mi2" | "mi²" => (&MILE, 2),
        "m3" | "m³" => (&METER, 3),
        "cm3" | "cm³" | "cc" => (&CENTIMETER, 3),
        "ft3" | "ft³" => (&FOOT, 3),
        "in3" | "in³" => (&INCH, 3),
        "ha" => (&HECTARE, 1),
        "l" | "L" => (&LITER, 1),
        "ml" | "mL" => (&MILLILITER, 1),
        "cl" | "cL" => (&CENTILITER, 1),
        "dl" | "dL" => (&DECILITER, 1),
        "gal" => (&GALLON, 1),
        "qt" => (&QUART, 1),
        "floz" => (&FLUID_OUNCE, 1),
        "tbsp" => (&TABLESPOON, 1),
        "tsp" => (&TEASPOON, 1),
        "kg" => (&KILOGRAM, 1),
        "g" => (&GRAM, 1),
        "mg" => (&MILLIGRAM, 1),
        "t" => (&TONNE, 1),
        "lb" | "lbs" => (&POUND, 1),
        "oz" => (&OUNCE, 1),
        "C" | "degC" => (&CELSIUS, 1),
        "F" | "degF" => (&FAHRENHEIT, 1),
        "K" => (&KELVIN, 1),
        "ms" => (&MILLISECOND, 1),
        "s" => (&SECOND, 1),
        "min" | "mins" => (&MINUTE, 1),
        "h" | "hr" | "hrs" => (&HOUR, 1),
        "yr" | "yrs" => (&YEAR, 1),
        "b" => (&BIT, 1),
        "kb" | "Kb" => (&KILOBIT, 1),
        "Mb" => (&MEGABIT, 1),
        "Gb" => (&GIGABIT, 1),
        "Tb" => (&TERABIT, 1),
        "B" => (&BYTE, 1),
        "kB" | "KB" => (&KILOBYTE, 1),
        "MB" | "mb" => (&MEGABYTE, 1),
        "GB" | "gb" => (&GIGABYTE, 1),
        "TB" | "tb" => (&TERABYTE, 1),
        "PB" => (&PETABYTE, 1),
        "KiB" => (&KIBIBYTE, 1),
        "MiB" => (&MEBIBYTE, 1),
        "GiB" => (&GIBIBYTE, 1),
        "TiB" => (&TEBIBYTE, 1),
        "kmh" | "kph" => (&KMH, 1),
        "mph" => (&MPH, 1),
        "kn" => (&KNOT, 1),
        "deg" => (&DEGREE, 1),
        "rad" => (&RADIAN, 1),
        _ => return None,
    })
}

/// Case-insensitive long names; `lower` is already lowercase.
fn lookup_name(lower: &str) -> Option<&'static UnitDef> {
    Some(match lower {
        "meter" | "meters" | "metre" | "metres" => &METER,
        "kilometer" | "kilometers" | "kilometre" | "kilometres" => &KILOMETER,
        "centimeter" | "centimeters" | "centimetre" | "centimetres" => &CENTIMETER,
        "millimeter" | "millimeters" | "millimetre" | "millimetres" => &MILLIMETER,
        "micrometer" | "micrometers" | "micrometre" | "micrometres" | "micron" | "microns" => {
            &MICROMETER
        }
        "nanometer" | "nanometers" | "nanometre" | "nanometres" => &NANOMETER,
        "inch" | "inches" => &INCH,
        "foot" | "feet" => &FOOT,
        "yard" | "yards" => &YARD,
        "mile" | "miles" => &MILE,
        "hectare" | "hectares" => &HECTARE,
        "acre" | "acres" => &ACRE,
        "liter" | "liters" | "litre" | "litres" => &LITER,
        "milliliter" | "milliliters" | "millilitre" | "millilitres" => &MILLILITER,
        "centiliter" | "centiliters" | "centilitre" | "centilitres" => &CENTILITER,
        "deciliter" | "deciliters" | "decilitre" | "decilitres" => &DECILITER,
        "gallon" | "gallons" => &GALLON,
        "quart" | "quarts" => &QUART,
        "pint" | "pints" => &PINT,
        "cup" | "cups" => &CUP,
        "tablespoon" | "tablespoons" => &TABLESPOON,
        "teaspoon" | "teaspoons" => &TEASPOON,
        "kilogram" | "kilograms" | "kilo" | "kilos" => &KILOGRAM,
        "gram" | "grams" | "gramme" | "grammes" => &GRAM,
        "milligram" | "milligrams" => &MILLIGRAM,
        "tonne" | "tonnes" | "ton" | "tons" => &TONNE,
        "pound" | "pounds" => &POUND,
        "ounce" | "ounces" => &OUNCE,
        "stone" | "stones" => &STONE,
        "celsius" => &CELSIUS,
        "fahrenheit" => &FAHRENHEIT,
        "kelvin" | "kelvins" => &KELVIN,
        "millisecond" | "milliseconds" => &MILLISECOND,
        "sec" | "secs" | "second" | "seconds" => &SECOND,
        "minute" | "minutes" => &MINUTE,
        "hour" | "hours" => &HOUR,
        "day" | "days" => &DAY,
        "week" | "weeks" => &WEEK,
        "month" | "months" => &MONTH,
        "year" | "years" => &YEAR,
        "bit" | "bits" => &BIT,
        "kilobit" | "kilobits" => &KILOBIT,
        "megabit" | "megabits" => &MEGABIT,
        "gigabit" | "gigabits" => &GIGABIT,
        "byte" | "bytes" => &BYTE,
        "kilobyte" | "kilobytes" => &KILOBYTE,
        "megabyte" | "megabytes" => &MEGABYTE,
        "gigabyte" | "gigabytes" => &GIGABYTE,
        "terabyte" | "terabytes" => &TERABYTE,
        "kibibyte" | "kibibytes" => &KIBIBYTE,
        "mebibyte" | "mebibytes" => &MEBIBYTE,
        "gibibyte" | "gibibytes" => &GIBIBYTE,
        "knot" | "knots" => &KNOT,
        "degree" | "degrees" => &DEGREE,
        "radian" | "radians" => &RADIAN,
        _ => return None,
    })
}

fn lookup_word(word: &str) -> Option<(&'static UnitDef, i8)> {
    lookup_symbol(word).or_else(|| lookup_name(&word.to_lowercase()).map(|d| (d, 1)))
}

/// Matches a unit phrase (`km`, `°C`, `sq ft`, `fl oz`, `nautical miles`)
/// at `toks[i]`. Returns the unit and the number of tokens consumed.
pub(crate) fn phrase(src: &str, toks: &[Token], i: usize) -> Option<(Unit, usize)> {
    let word = |k: usize| {
        toks.get(i + k)
            .filter(|t| t.tok == Tok::Word)
            .map(|t| t.text(src))
    };
    let def = |d: &'static UnitDef, pow: i8, n: usize| Some((Unit::single(Atom::Def(d), pow), n));
    match toks.get(i)?.tok {
        Tok::Degree => match word(1) {
            Some("C") => def(&CELSIUS, 1, 2),
            Some("F") => def(&FAHRENHEIT, 1, 2),
            _ => def(&DEGREE, 1, 1),
        },
        Tok::Word => {
            let w = word(0)?;
            if let Some(next) = word(1) {
                let lower = w.to_lowercase();
                let next_lower = next.to_lowercase();
                match (lower.as_str(), next_lower.as_str()) {
                    ("fl" | "fluid", "oz" | "ounce" | "ounces") => return def(&FLUID_OUNCE, 1, 2),
                    ("nautical", "mile" | "miles") => return def(&NAUTICAL_MILE, 1, 2),
                    ("sq" | "square" | "cubic" | "cu", _) => {
                        if let Some((d, 1)) = lookup_word(next)
                            && d.dim == LENGTH_DIM
                        {
                            let pow = if matches!(lower.as_str(), "sq" | "square") {
                                2
                            } else {
                                3
                            };
                            return def(d, pow, 2);
                        }
                    }
                    _ => {}
                }
            }
            let (d, pow) = lookup_word(w)?;
            def(d, pow, 1)
        }
        _ => None,
    }
}

/// One factor of a compound unit.
#[derive(Clone, Copy, Debug)]
pub(crate) enum Atom {
    Def(&'static UnitDef),
    /// `factor` is base-currency units per 1 of `code`.
    Currency {
        code: [u8; 3],
        factor: f64,
    },
}

impl PartialEq for Atom {
    fn eq(&self, other: &Self) -> bool {
        match (self, other) {
            (Atom::Def(a), Atom::Def(b)) => std::ptr::eq(*a, *b),
            (Atom::Currency { code: a, .. }, Atom::Currency { code: b, .. }) => a == b,
            _ => false,
        }
    }
}

impl Atom {
    fn factor(&self) -> f64 {
        match self {
            Atom::Def(d) => d.factor,
            Atom::Currency { factor, .. } => *factor,
        }
    }

    fn dim(&self) -> Dim {
        match self {
            Atom::Def(d) => d.dim,
            Atom::Currency { .. } => CURRENCY_DIM,
        }
    }

    fn symbol(&self) -> &str {
        match self {
            Atom::Def(d) => d.symbol,
            Atom::Currency { code, .. } => std::str::from_utf8(code).unwrap_or("?"),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Term {
    pub atom: Atom,
    pub pow: i8,
}

/// A product of unit powers; empty means a plain number.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Unit {
    pub terms: Vec<Term>,
}

/// Largest unit exponent kept; beyond this a result is treated as nonsense.
const MAX_POW: i8 = 9;

impl Unit {
    pub fn none() -> Self {
        Self::default()
    }

    pub fn single(atom: Atom, pow: i8) -> Self {
        Self {
            terms: vec![Term { atom, pow }],
        }
    }

    pub fn is_none(&self) -> bool {
        self.terms.is_empty()
    }

    pub fn dim(&self) -> Dim {
        let mut d = DIMENSIONLESS;
        for t in &self.terms {
            for (acc, x) in d.iter_mut().zip(t.atom.dim()) {
                *acc += x * t.pow;
            }
        }
        d
    }

    pub fn factor(&self) -> f64 {
        self.terms
            .iter()
            .map(|t| t.atom.factor().powi(t.pow.into()))
            .product()
    }

    /// Affine offset; only a lone temperature unit has one.
    pub fn offset(&self) -> f64 {
        match self.terms.as_slice() {
            [
                Term {
                    atom: Atom::Def(d),
                    pow: 1,
                },
            ] => d.offset,
            _ => 0.0,
        }
    }

    /// The currency code when this unit is exactly one currency.
    pub fn currency(&self) -> Option<&str> {
        match self.terms.as_slice() {
            [
                t @ Term {
                    atom: Atom::Currency { .. },
                    pow: 1,
                },
            ] => Some(t.atom.symbol()),
            _ => None,
        }
    }

    /// `self * other^sign`, merging equal atoms.
    pub fn combine(&self, other: &Unit, sign: i8) -> Option<Unit> {
        let mut terms = self.terms.clone();
        for t in &other.terms {
            let pow = t.pow.checked_mul(sign)?;
            match terms.iter_mut().find(|x| x.atom == t.atom) {
                Some(x) => x.pow = x.pow.checked_add(pow)?,
                None => terms.push(Term { atom: t.atom, pow }),
            }
        }
        terms.retain(|t| t.pow != 0);
        terms
            .iter()
            .all(|t| t.pow.abs() <= MAX_POW)
            .then_some(Unit { terms })
    }

    pub fn powi(&self, n: i8) -> Option<Unit> {
        let mut terms = Vec::with_capacity(self.terms.len());
        for t in &self.terms {
            let pow = t.pow.checked_mul(n)?;
            if pow.abs() > MAX_POW {
                return None;
            }
            if pow != 0 {
                terms.push(Term { atom: t.atom, pow });
            }
        }
        Some(Unit { terms })
    }

    /// Whether `part` can follow `self` in a mixed quantity (`5 ft 3 in`,
    /// `1 h 30 min`): both one plain unit of the same kind, `part` strictly
    /// smaller, and neither a currency nor a temperature.
    pub fn takes_part(&self, part: &Unit) -> bool {
        let ([a], [b]) = (self.terms.as_slice(), part.terms.as_slice()) else {
            return false;
        };
        let dim = a.atom.dim();
        a.pow == 1
            && b.pow == 1
            && dim == b.atom.dim()
            && dim != TEMPERATURE_DIM
            && dim != CURRENCY_DIM
            && b.atom.factor() < a.atom.factor()
    }

    /// The `n`th root, when every exponent divides evenly.
    pub fn root(&self, n: i8) -> Option<Unit> {
        let terms = self
            .terms
            .iter()
            .map(|t| {
                (t.pow % n == 0).then_some(Term {
                    atom: t.atom,
                    pow: t.pow / n,
                })
            })
            .collect::<Option<Vec<_>>>()?;
        Some(Unit { terms })
    }

    /// Display form: `km`, `m²`, `km/h`, `kg·m/s²`, `days`.
    pub fn render(&self, plural: bool) -> String {
        if let [Term { atom, pow: 1 }] = self.terms.as_slice() {
            if let (
                true,
                Atom::Def(UnitDef {
                    plural: Some(p), ..
                }),
            ) = (plural, atom)
            {
                return (*p).to_string();
            }
            return atom.symbol().to_string();
        }
        let mut out = String::new();
        let numerator: Vec<&Term> = self.terms.iter().filter(|t| t.pow > 0).collect();
        let denominator: Vec<&Term> = self.terms.iter().filter(|t| t.pow < 0).collect();
        if numerator.is_empty() {
            for (i, t) in denominator.iter().enumerate() {
                if i > 0 {
                    out.push('·');
                }
                push_term(&mut out, t.atom.symbol(), t.pow);
            }
            return out;
        }
        for (i, t) in numerator.iter().enumerate() {
            if i > 0 {
                out.push('·');
            }
            push_term(&mut out, t.atom.symbol(), t.pow);
        }
        for (i, t) in denominator.iter().enumerate() {
            out.push(if i == 0 { '/' } else { '·' });
            push_term(&mut out, t.atom.symbol(), -t.pow);
        }
        out
    }
}

fn push_term(out: &mut String, symbol: &str, pow: i8) {
    out.push_str(symbol);
    if pow == 1 {
        return;
    }
    if pow < 0 {
        out.push('⁻');
    }
    for digit in pow.unsigned_abs().to_string().chars() {
        out.push(match digit {
            '0' => '⁰',
            '1' => '¹',
            '2' => '²',
            '3' => '³',
            '4' => '⁴',
            '5' => '⁵',
            '6' => '⁶',
            '7' => '⁷',
            '8' => '⁸',
            _ => '⁹',
        });
    }
}

/// Linear conversion factor from one atom to another of the same dimension.
pub(crate) fn same_dim_ratio(from: &Term, to: &Term) -> Option<f64> {
    (from.atom != to.atom && from.pow == 1 && to.pow == 1 && from.atom.dim() == to.atom.dim())
        .then(|| from.atom.factor() / to.atom.factor())
}
