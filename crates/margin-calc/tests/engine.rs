//! Table-driven tests of the public engine API.

use std::collections::BTreeMap;

use margin_calc::{Calculator, InputKind, LineInput, Rates};

/// EUR base with round numbers: 1 EUR = 2 USD = 0.5 GBP = 100 JPY.
fn test_rates() -> Rates {
    let rates: BTreeMap<String, f64> = [
        ("USD", 2.0),
        ("GBP", 0.5),
        ("JPY", 100.0),
        ("CHF", 1.25),
        ("TRY", 40.0),
        ("INR", 80.0),
    ]
    .into_iter()
    .map(|(c, r)| (c.to_string(), r))
    .collect();
    Rates {
        base: "EUR".into(),
        date: "2026-01-01".into(),
        rates,
    }
}

fn display(calc: &Calculator, text: &str) -> Vec<Option<String>> {
    calc.evaluate_text(text)
        .into_iter()
        .map(|r| r.map(|r| r.display))
        .collect()
}

/// Each case is one line evaluated on its own.
#[track_caller]
fn lines_with(calc: &Calculator, cases: &[(&str, Option<&str>)]) {
    let failures: Vec<String> = cases
        .iter()
        .filter_map(|(input, want)| {
            let got = display(calc, input).remove(0);
            (got.as_deref() != *want).then(|| format!("{input:?}: want {want:?}, got {got:?}"))
        })
        .collect();
    assert!(
        failures.is_empty(),
        "{} of {} cases failed:\n{}",
        failures.len(),
        cases.len(),
        failures.join("\n")
    );
}

#[track_caller]
fn lines(cases: &[(&str, Option<&str>)]) {
    lines_with(&Calculator::new(test_rates()), cases);
}

/// Each case is a whole document; results are compared line by line.
#[track_caller]
fn docs(cases: &[(&str, &[Option<&str>])]) {
    let calc = Calculator::new(test_rates());
    let failures: Vec<String> = cases
        .iter()
        .filter_map(|(text, want)| {
            let got = display(&calc, text);
            let want: Vec<Option<String>> = want.iter().map(|w| w.map(String::from)).collect();
            (got != want).then(|| format!("{text:?}:\n  want {want:?}\n  got  {got:?}"))
        })
        .collect();
    assert!(
        failures.is_empty(),
        "{} of {} documents failed:\n{}",
        failures.len(),
        cases.len(),
        failures.join("\n")
    );
}

#[test]
fn numbers() {
    lines(&[
        ("42", Some("42")),
        ("1200", Some("1,200")),
        ("3.14", Some("3.14")),
        (".5", Some("0.5")),
        ("0.5", Some("0.5")),
        ("-0.5", Some("-0.5")),
        ("-7", Some("-7")),
        ("+7", Some("7")),
        ("007", Some("7")),
        ("1,000,000", Some("1,000,000")),
        ("1,234.56", Some("1,234.56")),
        ("1_000", Some("1,000")),
        ("1_000_000", Some("1,000,000")),
        ("1e3", Some("1,000")),
        ("1E6", Some("1,000,000")),
        ("2.5e-3", Some("0.0025")),
        ("0x1F", Some("31")),
        ("0xff", Some("255")),
        ("0b101", Some("5")),
        ("0o17", Some("15")),
        ("1234.5678", Some("1,234.5678")),
        ("0.1 + 0.2", Some("0.3")),
        ("1.1 * 3", Some("3.3")),
        ("1/3", Some("0.333333")),
        ("2/3", Some("0.666667")),
        ("123456789012", Some("123,456,789,012")),
        ("123456789.123456", Some("123,456,789.1")),
        ("1e15", Some("1e15")),
        ("1e20", Some("1e20")),
        ("0.0001", Some("0.0001")),
        ("0.00001", Some("1e-5")),
        ("1,00", None),
        ("1.2.3", None),
        ("5.", None),
        ("0x", None),
    ]);
}

#[test]
fn scales() {
    lines(&[
        ("5k", Some("5,000")),
        ("5 k", Some("5,000")),
        ("2.5k", Some("2,500")),
        ("1.5M", Some("1,500,000")),
        ("5 M", Some("5,000,000")),
        ("3 million", Some("3,000,000")),
        ("5 Million", Some("5,000,000")),
        ("2 thousand", Some("2,000")),
        ("2 billion", Some("2,000,000,000")),
        ("2bn", Some("2,000,000,000")),
        ("1 trillion", Some("1,000,000,000,000")),
        ("5k + 500", Some("5,500")),
        ("k", None),
        ("thousand", None),
    ]);
}

#[test]
fn operators() {
    lines(&[
        ("1 + 2", Some("3")),
        ("5 - 8", Some("-3")),
        ("2 * 3", Some("6")),
        ("7 / 2", Some("3.5")),
        ("2 ^ 10", Some("1,024")),
        ("2**3", Some("8")),
        ("2 ^ 3 ^ 2", Some("512")),
        ("-2^2", Some("-4")),
        ("(-2)^2", Some("4")),
        ("2^-1", Some("0.5")),
        ("2 + 3 * 4", Some("14")),
        ("(2 + 3) * 4", Some("20")),
        ("1 + 2 * 3 ^ 2", Some("19")),
        ("10 - 2 - 3", Some("5")),
        ("100 / 10 / 2", Some("5")),
        ("10 mod 3", Some("1")),
        ("10 % 3", Some("1")),
        ("10 %3", Some("1")),
        ("-7 mod 3", Some("-1")),
        ("7.5 mod 2", Some("1.5")),
        ("2(3)", Some("6")),
        ("6 (3)", Some("18")),
        ("2 (3 + 4)", Some("14")),
        ("(1 + 2)(3 + 4)", Some("21")),
        ("2pi", Some("6.283185")),
        ("3 sqrt(4)", Some("6")),
        ("1/2pi", Some("0.159155")),
        ("6 ÷ 3", Some("2")),
        ("6 × 3", Some("18")),
        ("6 − 3", Some("3")),
        ("5!", Some("120")),
        ("0!", Some("1")),
        ("3! + 1", Some("7")),
        ("5²", Some("25")),
        ("2³", Some("8")),
        ("--5", Some("5")),
        ("- -5", Some("5")),
        ("5 plus 3", Some("8")),
        ("5 minus 3", Some("2")),
        ("5 times 3", Some("15")),
        ("6 multiplied by 3", Some("18")),
        ("6 divided by 3", Some("2")),
        ("6 divide by 3", Some("2")),
        ("6 PLUS 3", Some("9")),
        ("2 3", None),
        ("2 +", None),
        ("* 2", None),
        ("(2 + 3", None),
        ("2 + 3)", None),
        ("()", None),
        ("2 x 3", None),
        ("2 and 3", None),
        ("2 with 3", None),
        ("6 divided 3", None),
        ("5 = 5", None),
    ]);
}

#[test]
fn functions() {
    lines(&[
        ("sqrt(16)", Some("4")),
        ("sqrt 16", Some("4")),
        ("sqrt 16 + 1", Some("5")),
        ("SQRT(16)", Some("4")),
        ("sqrt(2)", Some("1.414214")),
        ("cbrt(27)", Some("3")),
        ("abs(-5)", Some("5")),
        ("abs -5", Some("5")),
        ("round(2.5)", Some("3")),
        ("round(-2.5)", Some("-3")),
        ("round(3.14159, 2)", Some("3.14")),
        ("round(1234, -2)", Some("1,200")),
        ("ceil(1.2)", Some("2")),
        ("floor(1.8)", Some("1")),
        ("log(100)", Some("2")),
        ("log10(1000)", Some("3")),
        ("log(2, 8)", Some("3")),
        ("log2(8)", Some("3")),
        ("ln(e)", Some("1")),
        ("exp(0)", Some("1")),
        ("exp(1)", Some("2.718282")),
        ("sin(0)", Some("0")),
        ("sin(pi)", Some("0")),
        ("sin(pi/2)", Some("1")),
        ("cos(0)", Some("1")),
        ("cos(pi)", Some("-1")),
        ("tan(pi/4)", Some("1")),
        ("sin(45°)", Some("0.707107")),
        ("sin(30 deg)", Some("0.5")),
        ("cos(60 degrees)", Some("0.5")),
        ("sin 90°", Some("1")),
        ("asin(1)", Some("1.570796")),
        ("arcsin(1)", Some("1.570796")),
        ("acos(1)", Some("0")),
        ("arccos(0)", Some("1.570796")),
        ("atan(1)", Some("0.785398")),
        ("arctan(1)", Some("0.785398")),
        ("sinh(0)", Some("0")),
        ("cosh(0)", Some("1")),
        ("tanh(0)", Some("0")),
        ("fact(5)", Some("120")),
        ("factorial(6)", Some("720")),
        ("min(3, 1, 2)", Some("1")),
        ("max(3, 1, 2)", Some("3")),
        ("max(1)", Some("1")),
        ("max(10%, 20%)", Some("20%")),
        ("sqrt(16 m2)", Some("4 m")),
        ("abs(-5 km)", Some("5 km")),
        ("round(2.567 km, 1)", Some("2.6 km")),
        ("max(1 km, 500 m)", Some("1 km")),
        ("min(1 km, 500 m)", Some("0.5 km")),
        ("sqrt(-1)", None),
        ("log(0)", None),
        ("ln(-1)", None),
        ("fact(-1)", None),
        ("fact(2.5)", None),
        ("171!", None),
        ("asin(2)", None),
        ("sqrt()", None),
        ("sqrt(1, 2)", None),
        ("foo(2)", None),
        ("sin(5 kg)", None),
        ("ln(5 km)", None),
        ("sqrt(5 m)", None),
        ("min(1 km, 5 kg)", None),
        ("min", None),
        ("log", None),
    ]);
}

#[test]
fn constants() {
    lines(&[
        ("pi", Some("3.141593")),
        ("π", Some("3.141593")),
        ("PI", Some("3.141593")),
        ("e", Some("2.718282")),
        ("tau", Some("6.283185")),
        ("2e", Some("5.436564")),
        ("pi * 2", Some("6.283185")),
        ("e^2", Some("7.389056")),
        ("E", None),
    ]);
}

#[test]
fn percentages() {
    lines(&[
        ("20% of 50", Some("10")),
        ("50 + 10%", Some("55")),
        ("50 - 10%", Some("45")),
        ("10% on 50", Some("55")),
        ("10% off 50", Some("45")),
        ("5% on 30", Some("31.5")),
        ("6% off 40", Some("37.6")),
        ("10 as % of 50", Some("20%")),
        ("10 as a % of 50", Some("20%")),
        ("10 as percent of 50", Some("20%")),
        ("5% of what is 6", Some("120")),
        ("50 * 10%", Some("5")),
        ("10% * 50", Some("5")),
        ("5%", Some("5%")),
        ("12.5%", Some("12.5%")),
        ("-10%", Some("-10%")),
        ("0.25 as %", Some("25%")),
        ("1 as %", Some("100%")),
        ("1/3 as %", Some("33.333333%")),
        ("10% + 5%", Some("15%")),
        ("100 / 50%", Some("200")),
        ("10% of 50%", Some("5%")),
        ("20% of 50 + 10", Some("20")),
        ("10% of 50 * 2", Some("10")),
        ("50 + -10%", Some("45")),
        ("$100 + 10%", Some("$110.00")),
        ("100 USD - 25%", Some("$75.00")),
        ("10% of $200", Some("$20.00")),
        ("750 m as % of 3 km", Some("25%")),
        ("10% + 5", None),
        ("10 as % of 0", None),
        ("5 kg as % of 3 m", None),
        ("0% of what is 5", None),
        ("5 of what is 6", None),
        ("%", None),
        ("10%%", None),
        ("5 km%", None),
        ("100 / 0%", None),
    ]);
}

#[test]
fn length() {
    lines(&[
        ("5 km in m", Some("5,000 m")),
        ("5 km in mi", Some("3.11 mi")),
        ("1 mi in km", Some("1.61 km")),
        ("1 mile in kilometers", Some("1.61 km")),
        ("1 ft in cm", Some("30.48 cm")),
        ("12 in in ft", Some("1 ft")),
        ("5 in", Some("5 in")),
        ("5 in cm", Some("12.7 cm")),
        ("5 in mm", Some("127 mm")),
        ("2 + 3 in cm", Some("12.7 cm")),
        ("5 in in cm", Some("12.7 cm")),
        ("5 inches in cm", Some("12.7 cm")),
        ("1 yd in ft", Some("3 ft")),
        ("1 nmi in km", Some("1.85 km")),
        ("1 nautical mile in m", Some("1,852 m")),
        ("1000 mm to m", Some("1 m")),
        ("1 m into cm", Some("100 cm")),
        ("1 m as cm", Some("100 cm")),
        ("1 m in um", Some("1,000,000 µm")),
        ("3 meters in feet", Some("9.84 ft")),
        ("2 kilometres in metres", Some("2,000 m")),
        ("6 feet in m", Some("1.83 m")),
        ("1 foot in inches", Some("12 in")),
        ("5 km + 300 m", Some("5.3 km")),
        ("300 m + 5 km", Some("5,300 m")),
        ("5 km - 500 m", Some("4.5 km")),
        ("5 km + 3", Some("8 km")),
        ("2 * 3 km", Some("6 km")),
        ("10 km / 4", Some("2.5 km")),
        ("2 m * 3 m", Some("6 m²")),
        ("2 m * 3 m * 4 m", Some("24 m³")),
        ("10 m2 / 2 m", Some("5 m")),
        ("5 km / 1 m", Some("5,000")),
        ("5 km / 5 km", Some("1")),
        ("(5 km + 5 km) in m", Some("10,000 m")),
        ("5 km + 300 m in m", Some("5,300 m")),
        ("1 km in kg", None),
        ("5 km + 3 kg", None),
        ("km in m", None),
    ]);
}

#[test]
fn area_and_volume() {
    lines(&[
        ("1 ha in m2", Some("10,000 m²")),
        ("1 km2 in ha", Some("100 ha")),
        ("1 acre in m2", Some("4,046.86 m²")),
        ("2 hectares in acres", Some("4.94 acres")),
        ("100 sq ft in m2", Some("9.29 m²")),
        ("1 sq m in sq ft", Some("10.76 ft²")),
        ("1 square meter in square feet", Some("10.76 ft²")),
        ("1 sqm in sqft", Some("10.76 ft²")),
        ("1 m^2 in cm^2", Some("10,000 cm²")),
        ("3 m²", Some("3 m²")),
        ("1 l in ml", Some("1,000 ml")),
        ("1 L in ml", Some("1,000 ml")),
        ("1 gal in l", Some("3.79 L")),
        ("1 gallon in quarts", Some("4 qt")),
        ("2 cups in ml", Some("473.18 ml")),
        ("1 m3 in l", Some("1,000 L")),
        ("1 cubic m in L", Some("1,000 L")),
        ("1 L in m3", Some("0.001 m³")),
        ("1 pint in ml", Some("473.18 ml")),
        ("1 qt in pints", Some("2 pints")),
        ("1 tbsp in tsp", Some("3 tsp")),
        ("1 cup in tbsp", Some("16 tbsp")),
        ("1 fl oz in ml", Some("29.57 ml")),
        ("1 cl in ml", Some("10 ml")),
        ("1 dl in cl", Some("10 cl")),
        ("1000 cc in L", Some("1 L")),
        ("2 liters + 500 ml", Some("2.5 L")),
        ("1 cup", Some("1 cup")),
        ("3 cups", Some("3 cups")),
        ("1 ha in L", None),
    ]);
}

#[test]
fn mass_and_temperature() {
    lines(&[
        ("1 kg in g", Some("1,000 g")),
        ("1 lb in kg", Some("0.4536 kg")),
        ("1 kg in lb", Some("2.2 lb")),
        ("5 lbs in kg", Some("2.27 kg")),
        ("16 oz in lb", Some("1 lb")),
        ("2 pounds in ounces", Some("32 oz")),
        ("1 stone in lb", Some("14 lb")),
        ("1 t in kg", Some("1,000 kg")),
        ("1 tonne in kg", Some("1,000 kg")),
        ("500 mg in g", Some("0.5 g")),
        ("10 kg * 2", Some("20 kg")),
        ("1 kg + 500 g", Some("1.5 kg")),
        ("20 C in F", Some("68 °F")),
        ("20 °C in F", Some("68 °F")),
        ("20°C to °F", Some("68 °F")),
        ("100 F in C", Some("37.78 °C")),
        ("98.6 °F in °C", Some("37 °C")),
        ("0 K in C", Some("-273.15 °C")),
        ("20 C in K", Some("293.15 K")),
        ("32 fahrenheit in celsius", Some("0 °C")),
        ("300 kelvin in celsius", Some("26.85 °C")),
        ("-40 C in F", Some("-40 °F")),
        ("20 C + 5 C", Some("25 °C")),
        ("20 c in F", None),
        ("5 C in kg", None),
    ]);
}

#[test]
fn time_data_speed_angle() {
    lines(&[
        ("90 min in h", Some("1.5 h")),
        ("2 hours in minutes", Some("120 min")),
        ("1 day in hours", Some("24 h")),
        ("1 week in days", Some("7 days")),
        ("1 year in days", Some("365.25 days")),
        ("1 month in days", Some("30.44 days")),
        ("1 yr in months", Some("12 months")),
        ("1 h in s", Some("3,600 s")),
        ("1 hr in min", Some("60 min")),
        ("30 sec in min", Some("0.5 min")),
        ("1500 ms in s", Some("1.5 s")),
        ("3 days", Some("3 days")),
        ("1 day", Some("1 day")),
        ("2 weeks + 3 days", Some("2.43 weeks")),
        ("1 GB in MB", Some("1,000 MB")),
        ("1 GiB in MiB", Some("1,024 MiB")),
        ("1 B in b", Some("8 bits")),
        ("1 byte in bits", Some("8 bits")),
        ("8 b in B", Some("1 B")),
        ("1 kB in B", Some("1,000 B")),
        ("1 KB in B", Some("1,000 B")),
        ("1 KiB in B", Some("1,024 B")),
        ("1 GB in GiB", Some("0.9313 GiB")),
        ("100 Mb in MB", Some("12.5 MB")),
        ("1 TB in GB", Some("1,000 GB")),
        ("1 mb in kB", Some("1,000 kB")),
        ("1 gigabyte in megabytes", Some("1,000 MB")),
        ("100 km/h in m/s", Some("27.78 m/s")),
        ("60 mph in km/h", Some("96.56 km/h")),
        ("10 knots in km/h", Some("18.52 km/h")),
        ("100 kmh in mph", Some("62.14 mph")),
        ("100 km / 2 h", Some("50 km/h")),
        ("100 km / 2 h in mph", Some("31.07 mph")),
        ("120 km / 1.5 h", Some("80 km/h")),
        ("10 m / 2 s", Some("5 m/s")),
        ("60 km/h", Some("60 km/h")),
        ("60 km per h", Some("60 km/h")),
        ("1 m/s in km/h", Some("3.6 km/h")),
        ("50 km/h * 2 h", Some("100 km")),
        ("180 deg in rad", Some("3.14 rad")),
        ("pi rad in deg", Some("180°")),
        ("45°", Some("45°")),
        ("45 deg", Some("45°")),
        ("90 degrees in radians", Some("1.57 rad")),
        ("1 rad in deg", Some("57.3°")),
        ("1 h in m", None),
        ("1 GB in km/h", None),
    ]);
}

#[test]
fn case_sensitivity() {
    lines(&[
        ("5 m", Some("5 m")),
        ("5m", Some("5 m")),
        ("5 b", Some("5 bits")),
        ("5 B", Some("5 B")),
        ("5 K", Some("5 K")),
        ("5K", Some("5 K")),
        ("5 Mb in MB", Some("0.625 MB")),
        ("5 Meters", Some("5 m")),
        ("5 MILES", Some("5 mi")),
        ("5 KM", None),
        ("5 Km", None),
        ("10 Usd in EUR", Some("€5.00")),
    ]);
}

#[test]
fn currencies() {
    lines(&[
        ("100 USD in EUR", Some("€50.00")),
        ("100 usd in eur", Some("€50.00")),
        ("100 USD IN EUR", Some("€50.00")),
        ("€50 to usd", Some("$100.00")),
        ("50€ in USD", Some("$100.00")),
        ("50 € in USD", Some("$100.00")),
        ("$10", Some("$10.00")),
        ("$1,200", Some("$1,200.00")),
        ("$5k", Some("$5,000.00")),
        ("€92.4", Some("€92.40")),
        ("£10 in EUR", Some("€20.00")),
        ("¥1000 in EUR", Some("€10.00")),
        ("₹800 in EUR", Some("€10.00")),
        ("100 EUR in INR", Some("₹8,000.00")),
        ("1 EUR in USD", Some("$2.00")),
        ("100 EUR in EUR", Some("€100.00")),
        ("100 gbp to usd", Some("$400.00")),
        ("100 USD + 20 EUR", Some("$140.00")),
        ("20 EUR + 100 USD", Some("€70.00")),
        ("$10 * 3", Some("$30.00")),
        ("$30 / 3", Some("$10.00")),
        ("$10 / $5", Some("2")),
        ("$10 + 5", Some("$15.00")),
        ("-$5", Some("-$5.00")),
        ("$25/h * 40 h", Some("$1,000.00")),
        ("10 CHF", Some("10.00 CHF")),
        ("1234.5 chf", Some("1,234.50 CHF")),
        ("100 EUR in CHF", Some("125.00 CHF")),
        ("10 TRY in EUR", Some("€0.25")),
        ("5 USD to TRY", Some("100.00 TRY")),
        ("100 dollars in euros", Some("€50.00")),
        ("100 yen in USD", Some("$2.00")),
        ("$100 in sci", Some("1e2 USD")),
        ("10 try in EUR", None),
        ("100 XYZ in EUR", None),
        ("100 USD in XYZ", None),
        ("100 USD in RUB", None),
        ("₽100", None),
        ("$", None),
        ("USD", None),
        ("USD in EUR", None),
        ("5 kg in USD", None),
        ("$5 + 3 kg", None),
        ("$5 / 0", None),
    ]);
}

#[test]
fn currency_with_fallback_rates() {
    let calc = Calculator::new(Rates::fallback());
    lines_with(
        &calc,
        &[
            ("1 EUR in USD", Some("$1.08")),
            ("100 EUR in JPY", Some("¥17,442.00")),
            ("10 EUR in GBP", Some("£8.35")),
            ("100 CHF in CHF", Some("100.00 CHF")),
            ("10 TRY in EUR", Some("€0.18")),
            ("100 XYZ in EUR", None),
        ],
    );
}

#[test]
fn currency_offline_without_rates() {
    let calc = Calculator::new(Rates {
        base: "EUR".into(),
        date: String::new(),
        rates: Default::default(),
    });
    lines_with(
        &calc,
        &[
            ("€5", Some("€5.00")),
            ("5 EUR + 2", Some("€7.00")),
            ("100 USD in EUR", None),
            ("$5", None),
            ("5 km in m", Some("5,000 m")),
        ],
    );
}

#[test]
fn output_formats() {
    lines(&[
        ("255 in hex", Some("0xFF")),
        ("255 to hex", Some("0xFF")),
        ("255 in hexadecimal", Some("0xFF")),
        ("5 in bin", Some("0b101")),
        ("5 in binary", Some("0b101")),
        ("8 in oct", Some("0o10")),
        ("8 in octal", Some("0o10")),
        ("1500 in sci", Some("1.5e3")),
        ("1500 in scientific", Some("1.5e3")),
        ("0.00015 in sci", Some("1.5e-4")),
        ("0xFF in dec", Some("255")),
        ("-255 in hex", Some("-0xFF")),
        ("0 in hex", Some("0x0")),
        ("0b1111 + 1 in hex", Some("0x10")),
        ("2^53 in hex", Some("0x20000000000000")),
        ("1500 m in sci", Some("1.5e3 m")),
        ("1.5 in hex", None),
        ("5 km in hex", None),
        ("10% in hex", None),
    ]);
}

#[test]
fn dangling_conversion_keywords() {
    lines(&[
        ("5 kg in", None),
        ("5 km in", None),
        ("5 KG IN", None),
        ("$5 in", None),
        ("5% in", None),
        ("5 kg in in", None),
        ("5 km to", None),
        ("5 km as", None),
        ("5 km into", None),
        ("5 km in 30 min", None),
        ("USD 100 in", None),
        ("5 in", Some("5 in")),
        ("5 in cm", Some("12.7 cm")),
        ("5 kg", Some("5 kg")),
    ]);
    docs(&[(
        "price = 100 EUR\nprice in\nprice in USD",
        &[Some("€100.00"), None, Some("$200.00")],
    )]);
}

#[test]
fn currency_code_prefix() {
    lines(&[
        ("USD 100", Some("$100.00")),
        ("usd 100", Some("$100.00")),
        ("usd 1k", Some("$1,000.00")),
        ("EUR 20.5", Some("€20.50")),
        ("EUR 20.5 in USD", Some("$41.00")),
        ("USD 100 in eur", Some("€50.00")),
        ("GBP 10 to USD", Some("$40.00")),
        ("JPY 1,000 in EUR", Some("€10.00")),
        ("CHF 10", Some("10.00 CHF")),
        ("USD (100)", Some("$100.00")),
        ("USD 100 + EUR 20", Some("$140.00")),
        ("2 * USD 3", Some("$6.00")),
        ("Flight: EUR 350", Some("€350.00")),
        ("-USD 5", Some("-$5.00")),
        ("TRY 10 in EUR", Some("€0.25")),
        ("try 10", None),
        ("XYZ 100", None),
        ("USD", None),
        ("5 USD 100", None),
        ("5 $100", None),
        ("USD 100 200", None),
    ]);
}

#[test]
fn mixed_quantities() {
    lines(&[
        ("5 ft 3 in", Some("5.25 ft")),
        ("5 ft 11 in in cm", Some("180.34 cm")),
        ("-5 ft 3 in", Some("-5.25 ft")),
        ("1 h 30 min", Some("1.5 h")),
        ("2 h 45 min in min", Some("165 min")),
        ("1 h 30 min 30 s in s", Some("5,430 s")),
        ("1 h 30 min / 2", Some("0.75 h")),
        ("1 meter 20 cm", Some("1.2 m")),
        ("5 km 300 m", Some("5.3 km")),
        ("1 kg 250 g", Some("1.25 kg")),
        ("1 GB 500 MB", Some("1.5 GB")),
        ("5 m 3 m", None),
        ("3 in 5 ft", None),
        ("5 km 30 min", None),
        ("20 C 5 F", None),
        ("5 USD 3 USD", None),
        ("5 kg 3", None),
        ("Day 2 hours", None),
        ("1 h 30 min meeting", None),
        ("5 ft 3 in cm", None),
    ]);
}

#[test]
fn root() {
    lines(&[
        ("root 3 27", Some("3")),
        ("root(3, 27)", Some("3")),
        ("root 3 (27)", Some("3")),
        ("root 4 16", Some("2")),
        ("root 2 2", Some("1.414214")),
        ("root 3 27 + 1", Some("4")),
        ("root(3, -8)", Some("-2")),
        ("root 3 -27", Some("-3")),
        ("root(2, 16 m2)", Some("4 m")),
        ("root(0.5, 3)", Some("9")),
        ("root 2 -4", None),
        ("root 0 5", None),
        ("root(2, 5 m)", None),
        ("root(27)", None),
        ("root 3", None),
        ("root", None),
        ("root cause", None),
    ]);
}

#[test]
fn realistic_notepad() {
    docs(&[
        (
            "Rent: 1,200 USD\nGroceries: 340 USD\nCoffee: $4.50\nSubtotal: sum",
            &[
                Some("$1,200.00"),
                Some("$340.00"),
                Some("$4.50"),
                Some("$1,544.50"),
            ],
        ),
        (
            "tip = 15%\ndinner = 80 USD\ndinner + tip\nvat = 21%\nprice = 100 EUR\n\
             price + vat\nprice in USD\nprev * 2\nans + 1",
            &[
                Some("15%"),
                Some("$80.00"),
                Some("$92.00"),
                Some("21%"),
                Some("€100.00"),
                Some("€121.00"),
                Some("$200.00"),
                Some("$400.00"),
                Some("$401.00"),
            ],
        ),
        (
            "savings: 20% of 3,000\n1.5 hours in minutes\n3 days in hours\n1 TB in GB\n\
             90 km/h in mph\n100 sqm in sq ft\n2 cups in ml\n30 C in F",
            &[
                Some("600"),
                Some("90 min"),
                Some("72 h"),
                Some("1,000 GB"),
                Some("55.92 mph"),
                Some("1,076.39 ft²"),
                Some("473.18 ml"),
                Some("86 °F"),
            ],
        ),
        (
            "Budget = EUR 2k\nBudget - 15%\nFlight: EUR 350\nHeight: 5 ft 11 in\nTotal: sum",
            &[
                Some("€2,000.00"),
                Some("€1,700.00"),
                Some("€350.00"),
                Some("5.92 ft"),
                None,
            ],
        ),
        (
            "Meeting at 10:30 with Ana\nCall mom\nVersion 2 notes\nBuy 3 apples\n\
             Run 5 km in 30 min\nMeeting in 5 min\nCall mom at 5\nRoom 12\n\
             Todo: buy 2 kg rice\nHotel: 2 nights * 120 EUR",
            &[None, None, None, None, None, None, None, None, None, None],
        ),
    ]);
}

#[test]
fn labels_comments_and_prose() {
    lines(&[
        ("Rent: 1200", Some("1,200")),
        ("Rent: $1,200", Some("$1,200.00")),
        ("Groceries week 1: 50 + 25", Some("75")),
        ("a1: 5", Some("5")),
        ("Total: 5 // comment", Some("5")),
        ("Note: call John at 3", None),
        ("Rent:", None),
        ("Rent:1200", None),
        ("Time: 10:30", None),
        ("10:30", None),
        ("https://example.com", None),
        ("http://x.com 5", None),
        ("// 5 + 5", None),
        ("5 + 5 // ten", Some("10")),
        ("5 + 5 //ten", Some("10")),
        ("5 // 3", Some("5")),
        ("5 \"apples\" + 3 \"pears\"", Some("8")),
        ("\"just a quote\"", None),
        ("call John at 3", None),
        ("buy 2 eggs", None),
        ("hello world", None),
        ("Minutes", None),
        ("in", None),
        ("Day 2", None),
        ("Week 3", None),
        ("2 apples", None),
        ("I have 5 apples", None),
        ("The meeting is in 5 min", None),
        ("1st place", None),
        ("Total cost", None),
        ("e.g. something", None),
        ("x", None),
        ("a b c", None),
        ("don't", None),
        ("5 + five", None),
        ("what is 2 + 2", None),
        ("10 to 20", None),
        ("", None),
        ("   ", None),
    ]);
}

#[test]
fn errors() {
    lines(&[
        ("1/0", None),
        ("0/0", None),
        ("5 mod 0", None),
        ("5 % 0", None),
        ("10 km / 0", None),
        ("2^1024", None),
        ("1e308 * 10", None),
        ("unknown + 1", None),
        ("2 * foo", None),
        ("5 km * 3 kg in m", None),
    ]);
}

#[test]
fn copy_has_no_grouping() {
    let calc = Calculator::new(test_rates());
    let cases = [
        ("1234567.5", "1,234,567.5", "1234567.5"),
        ("$1,200", "$1,200.00", "$1200.00"),
        ("1,000 km", "1,000 km", "1000 km"),
        ("1e20", "1e20", "1e20"),
        ("20%", "20%", "20%"),
        ("255 in hex", "0xFF", "0xFF"),
    ];
    for (input, display, copy) in cases {
        let r = calc.evaluate_text(input).remove(0).expect(input);
        assert_eq!(
            (r.display.as_str(), r.copy.as_str()),
            (display, copy),
            "{input}"
        );
    }
}

#[test]
fn variables() {
    docs(&[
        ("x = 5\nx * 2", &[Some("5"), Some("10")]),
        (
            "x = 5\nx * 2\nx = 7\nx * 2",
            &[Some("5"), Some("10"), Some("7"), Some("14")],
        ),
        (
            "house rent = 1200\nhouse rent * 12",
            &[Some("1,200"), Some("14,400")],
        ),
        ("Rent = 100\nRENT + rent", &[Some("100"), Some("200")]),
        (
            "rent = 100\nrent tax = 5\nrent tax * 2\nrent * 2",
            &[Some("100"), Some("5"), Some("10"), Some("200")],
        ),
        (
            "iPhone 15 = 998\nairpods pro = 249\niphone 15 + airpods pro",
            &[Some("998"), Some("249"), Some("1,247")],
        ),
        ("m = 3\n5 m", &[Some("3"), Some("15")]),
        ("e = 3\ne * 2", &[Some("3"), Some("6")]),
        (
            "distance = 5 km\ndistance in m",
            &[Some("5 km"), Some("5,000 m")],
        ),
        ("price = $20\nprice * 3", &[Some("$20.00"), Some("$60.00")]),
        ("y * 2\ny = 3\ny * 2", &[None, Some("3"), Some("6")]),
        ("rent in paris = 5", &[None]),
        ("to = 5", &[None]),
        ("of = 3", &[None]),
        ("5 = 5", &[None]),
        ("= 5", &[None]),
        ("x =", &[None]),
        ("x = foo\nx", &[None, None]),
        ("x = 5\nx = foo\nx", &[Some("5"), None, Some("5")]),
        ("r = 2\npi * r^2", &[Some("2"), Some("12.566371")]),
        ("rate2 = 3\nrate2 * 2", &[Some("3"), Some("6")]),
        ("x = 5 // comment\nx", &[Some("5"), Some("5")]),
        (
            "Total cost = 5 + 5\ntotal cost * 2",
            &[Some("10"), Some("20")],
        ),
        ("a = 2\nb = a * 3\nb", &[Some("2"), Some("6"), Some("6")]),
        ("x = 10\n2x", &[Some("10"), Some("20")]),
        ("tax = 20%\n100 + tax", &[Some("20%"), Some("120")]),
        ("x = 255 in hex\nx + 1", &[Some("0xFF"), Some("256")]),
        ("My var: x = 4\nx", &[Some("4"), Some("4")]),
    ]);
}

#[test]
fn prev_and_ans() {
    docs(&[
        ("5\nprev * 2", &[Some("5"), Some("10")]),
        ("5\nans + 1", &[Some("5"), Some("6")]),
        ("prev", &[None]),
        ("10\n\nprev", &[Some("10"), None, Some("10")]),
        ("10\nhello\nprev", &[Some("10"), None, Some("10")]),
        ("10\n# Head\nprev", &[Some("10"), None, Some("10")]),
        ("10%\nprev", &[Some("10%"), Some("10%")]),
        ("3 km\nprev in m", &[Some("3 km"), Some("3,000 m")]),
        (
            "2\nprev * prev\nprev * prev",
            &[Some("2"), Some("4"), Some("16")],
        ),
    ]);
}

#[test]
fn block_aggregates() {
    docs(&[
        (
            "10\n20\n30\nsum",
            &[Some("10"), Some("20"), Some("30"), Some("60")],
        ),
        ("10\n20\ntotal", &[Some("10"), Some("20"), Some("30")]),
        ("10\n20\nTotal", &[Some("10"), Some("20"), Some("30")]),
        ("10\n20\navg", &[Some("10"), Some("20"), Some("15")]),
        ("10\n20\naverage", &[Some("10"), Some("20"), Some("15")]),
        ("10\n20\nmean", &[Some("10"), Some("20"), Some("15")]),
        ("10\n20\ncount", &[Some("10"), Some("20"), Some("2")]),
        ("10\n\n20\nsum", &[Some("10"), None, Some("20"), Some("20")]),
        (
            "10\n   \n20\nsum",
            &[Some("10"), None, Some("20"), Some("20")],
        ),
        (
            "10\n# Heading\n20\nsum",
            &[Some("10"), None, Some("20"), Some("20")],
        ),
        ("sum", &[Some("0")]),
        ("avg", &[None]),
        ("count", &[Some("0")]),
        (
            "10\n5%\n20\nsum",
            &[Some("10"), Some("5%"), Some("20"), Some("30")],
        ),
        ("a = 10\nb = 20\nsum", &[Some("10"), Some("20"), Some("30")]),
        ("5 km\n3 kg\nsum", &[Some("5 km"), Some("3 kg"), None]),
        (
            "1 km\n500 m\nsum",
            &[Some("1 km"), Some("500 m"), Some("1.5 km")],
        ),
        (
            "1 km\n3 km\navg",
            &[Some("1 km"), Some("3 km"), Some("2 km")],
        ),
        (
            "$10\n€5\nsum",
            &[Some("$10.00"), Some("€5.00"), Some("$20.00")],
        ),
        ("10\n5 km\nsum", &[Some("10"), Some("5 km"), Some("15 km")]),
        (
            "10\nsome text\n20\nsum",
            &[Some("10"), None, Some("20"), Some("30")],
        ),
        (
            "10\n// note\n20\nsum",
            &[Some("10"), None, Some("20"), Some("30")],
        ),
        (
            "10\n20\nsum\nsum",
            &[Some("10"), Some("20"), Some("30"), Some("30")],
        ),
        ("10\n20\nsum * 2", &[Some("10"), Some("20"), Some("60")]),
        (
            "Rent: 1000\nFood: 500\nTotal: sum",
            &[Some("1,000"), Some("500"), Some("1,500")],
        ),
        (
            "1\n2\n\n3\n4\nsum\n\nsum",
            &[
                Some("1"),
                Some("2"),
                None,
                Some("3"),
                Some("4"),
                Some("7"),
                None,
                Some("0"),
            ],
        ),
    ]);
}

#[test]
fn evaluate_honors_input_kinds() {
    let calc = Calculator::new(test_rates());
    let input = |text, kind| LineInput { text, kind };
    let lines = [
        input("10", InputKind::Math),
        input("5 + 5", InputKind::Ignore),
        input("20", InputKind::Math),
        input("sum", InputKind::Math),
        input("1 + 1", InputKind::Heading),
        input("sum", InputKind::Math),
        input("", InputKind::Ignore),
        input("7", InputKind::Math),
        input("", InputKind::Math),
        input("sum", InputKind::Math),
    ];
    let got: Vec<Option<String>> = calc
        .evaluate(&lines)
        .into_iter()
        .map(|r| r.map(|r| r.display))
        .collect();
    let want = [
        Some("10"),
        None,
        Some("20"),
        Some("30"),
        None,
        Some("0"),
        None,
        Some("7"),
        None,
        Some("0"),
    ];
    assert_eq!(got, want.map(|w| w.map(String::from)));
    assert!(calc.evaluate(&[]).is_empty());
}

#[test]
fn evaluate_text_has_one_result_per_line() {
    let calc = Calculator::new(test_rates());
    let text = "# Budget\nRent: 1200\n\nfood = 300\n\n";
    assert_eq!(calc.evaluate_text(text).len(), text.split('\n').count());
}

#[test]
fn rates_parsing() {
    let json = r#"{"amount":1.0,"base":"EUR","date":"2026-12-11","rates":{"USD":1.08,"gbp":0.85,"BAD":-1,"TOOLONG":2}}"#;
    let rates = Rates::from_frankfurter_json(json).expect("valid");
    assert_eq!(rates.base, "EUR");
    assert_eq!(rates.date, "2026-12-11");
    assert_eq!(rates.rates.get("USD"), Some(&1.08));
    assert_eq!(rates.rates.get("GBP"), Some(&0.85));
    assert!(!rates.rates.contains_key("BAD"));
    assert!(!rates.rates.contains_key("TOOLONG"));

    for bad in [
        "",
        "not json",
        r#"{"message":"not found"}"#,
        r#"{"amount":1.0,"base":"EUR","date":"x","rates":{}}"#,
        r#"{"amount":1.0,"base":"EURO","date":"x","rates":{"USD":1.0}}"#,
    ] {
        assert_eq!(Rates::from_frankfurter_json(bad), None, "{bad}");
    }

    let back = Rates::from_cache_json(&rates.to_json()).expect("roundtrip");
    assert_eq!(back, rates);
    assert_eq!(Rates::from_cache_json("{}"), None);
}

#[test]
fn fallback_rates_are_a_real_ecb_snapshot() {
    let rates = Rates::fallback();
    assert_eq!(rates.base, "EUR");
    assert!(!rates.date.is_empty());
    assert!(rates.rates.len() >= 25, "{}", rates.rates.len());
    for code in ["USD", "GBP", "JPY", "CHF", "CAD", "AUD"] {
        let rate = rates.rates.get(code).copied().unwrap_or_default();
        assert!(rate > 0.0, "{code}");
    }
}

#[test]
fn margin_shows_compact_units_but_copy_keeps_precision() {
    let calc = margin_calc::Calculator::new(margin_calc::Rates::fallback());
    let r = calc.evaluate_text("5 km in miles\n1 inch in m\n1234.5678 m")[..].to_vec();
    let pairs: Vec<_> = r
        .iter()
        .map(|r| r.as_ref().map(|r| (r.display.as_str(), r.copy.as_str())))
        .collect();
    assert_eq!(
        pairs,
        vec![
            Some(("3.11 mi", "3.106856 mi")),
            Some(("0.0254 m", "0.0254 m")),
            Some(("1,234.57 m", "1234.5678 m")),
        ]
    );
}
