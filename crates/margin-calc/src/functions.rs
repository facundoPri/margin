//! Built-in functions.

use crate::units::ANGLE_DIM;
use crate::value::{Quantity, Value, convert, factorial, finite};

/// Whether `lower` (a lower-cased word) names a built-in function.
pub(crate) fn is_function(lower: &str) -> bool {
    matches!(
        lower,
        "sqrt"
            | "cbrt"
            | "abs"
            | "round"
            | "ceil"
            | "floor"
            | "log"
            | "log2"
            | "log10"
            | "ln"
            | "exp"
            | "sin"
            | "cos"
            | "tan"
            | "asin"
            | "arcsin"
            | "acos"
            | "arccos"
            | "atan"
            | "arctan"
            | "sinh"
            | "cosh"
            | "tanh"
            | "fact"
            | "factorial"
            | "min"
            | "max"
            | "root"
    )
}

/// Functions whose name is also a unit (`min`): they need parentheses.
pub(crate) fn needs_parens(lower: &str) -> bool {
    matches!(lower, "min" | "max")
}

pub(crate) fn call(name: &str, args: &[Value]) -> Option<Value> {
    match (name, args) {
        ("min" | "max", [first, ..]) => return extreme(name == "max", first, args),
        ("round", [x, digits]) => {
            let Value::Qty(q) = x else { return None };
            let n = digits.plain()?;
            if n.fract() != 0.0 || n.abs() > 15.0 {
                return None;
            }
            let scale = 10f64.powi(n as i32);
            return keep(q, (q.v * scale).round() / scale);
        }
        ("log", [base, x]) => return finite(Value::num(x.plain()?.ln() / base.plain()?.ln())),
        ("root", [n, x]) => return root(n.plain()?, x),
        _ => {}
    }
    let [Value::Qty(q)] = args else {
        return None;
    };
    match name {
        "abs" => keep(q, q.v.abs()),
        "round" => keep(q, q.v.round()),
        "ceil" => keep(q, q.v.ceil()),
        "floor" => keep(q, q.v.floor()),
        "sqrt" => finite(Value::qty(q.v.sqrt(), q.unit.root(2)?)),
        "cbrt" => finite(Value::qty(q.v.cbrt(), q.unit.root(3)?)),
        "sin" | "cos" | "tan" => {
            let r = radians(q)?;
            let v = match name {
                "sin" => r.sin(),
                "cos" => r.cos(),
                _ => r.tan(),
            };
            // Float noise at the zeros (`sin(pi)` ≈ 1.2e-16) reads as 0.
            finite(Value::num(if v.abs() < 1e-15 { 0.0 } else { v }))
        }
        "fact" | "factorial" => factorial(Value::Qty(q.clone())),
        _ => {
            if !q.unit.is_none() {
                return None;
            }
            let x = q.v;
            let v = match name {
                "ln" => x.ln(),
                "log" | "log10" => x.log10(),
                "log2" => x.log2(),
                "exp" => x.exp(),
                "asin" | "arcsin" => x.asin(),
                "acos" | "arccos" => x.acos(),
                "atan" | "arctan" => x.atan(),
                "sinh" => x.sinh(),
                "cosh" => x.cosh(),
                "tanh" => x.tanh(),
                _ => return None,
            };
            finite(Value::num(v))
        }
    }
}

/// `root(n, x)`: the `n`th root. Odd integer roots of negatives are real
/// (`root(3, -8)` is `-2`); units need exponents divisible by `n`.
fn root(n: f64, x: &Value) -> Option<Value> {
    let Value::Qty(q) = x else { return None };
    if n == 0.0 {
        return None;
    }
    let unit = if q.unit.is_none() {
        q.unit.clone()
    } else if n.fract() == 0.0 && (1.0..=9.0).contains(&n) {
        q.unit.root(n as i8)?
    } else {
        return None;
    };
    let odd = n.fract() == 0.0 && n % 2.0 != 0.0;
    let v = if q.v < 0.0 && odd {
        -(-q.v).powf(n.recip())
    } else {
        q.v.powf(n.recip())
    };
    finite(Value::qty(v, unit))
}

fn keep(q: &Quantity, v: f64) -> Option<Value> {
    finite(Value::qty(v, q.unit.clone()))
}

/// A plain number is already radians; an angle converts to radians.
fn radians(q: &Quantity) -> Option<f64> {
    if q.unit.is_none() {
        return Some(q.v);
    }
    (q.unit.dim() == ANGLE_DIM).then(|| q.v * q.unit.factor())
}

/// `min`/`max`: every argument is compared in the first argument's unit.
fn extreme(max: bool, first: &Value, args: &[Value]) -> Option<Value> {
    match first {
        Value::Pct(_) => {
            let mut best = f64::NAN;
            for a in args {
                let Value::Pct(p) = a else { return None };
                best = if max { best.max(*p) } else { best.min(*p) };
            }
            finite(Value::Pct(best))
        }
        Value::Qty(f) => {
            let mut best = f.v;
            for a in args {
                let Value::Qty(q) = a else { return None };
                let v = if q.unit.is_none() {
                    q.v
                } else {
                    convert(q, &f.unit)?.v
                };
                best = if max { best.max(v) } else { best.min(v) };
            }
            keep(f, best)
        }
    }
}
