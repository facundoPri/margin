//! Values and their arithmetic: plain numbers, quantities and percents.

use crate::units::{DIMENSIONLESS, Unit, same_dim_ratio};

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Quantity {
    /// Magnitude in `unit` (not in base units).
    pub v: f64,
    pub unit: Unit,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Value {
    Qty(Quantity),
    /// A percentage as a fraction: `20%` is `Pct(0.2)`.
    Pct(f64),
}

impl Value {
    pub fn num(v: f64) -> Self {
        Value::Qty(Quantity {
            v,
            unit: Unit::none(),
        })
    }

    pub fn qty(v: f64, unit: Unit) -> Self {
        Value::Qty(Quantity { v, unit })
    }

    /// The magnitude of a unitless quantity.
    pub fn plain(&self) -> Option<f64> {
        match self {
            Value::Qty(q) if q.unit.is_none() => Some(q.v),
            _ => None,
        }
    }
}

/// `None` unless every magnitude is finite (NaN/∞ are errors).
pub(crate) fn finite(v: Value) -> Option<Value> {
    let x = match &v {
        Value::Qty(q) => q.v,
        Value::Pct(p) => *p,
    };
    x.is_finite().then_some(v)
}

/// Expresses `q` in `to`. A plain number simply takes the unit.
pub(crate) fn convert(q: &Quantity, to: &Unit) -> Option<Quantity> {
    if q.unit.is_none() {
        return Some(Quantity {
            v: q.v,
            unit: to.clone(),
        });
    }
    if q.unit.dim() != to.dim() {
        return None;
    }
    let base = q.v * q.unit.factor() + q.unit.offset();
    Some(Quantity {
        v: (base - to.offset()) / to.factor(),
        unit: to.clone(),
    })
}

/// `a + b` (or `a - b`). Units convert to the left operand's unit; a plain
/// number adopts the other side's unit; `x ± p%` scales `x`.
pub(crate) fn add(a: Value, b: Value, subtract: bool) -> Option<Value> {
    let s = if subtract { -1.0 } else { 1.0 };
    let out = match (a, b) {
        (Value::Qty(a), Value::Qty(b)) => {
            if b.unit.is_none() {
                Value::qty(a.v + s * b.v, a.unit)
            } else if a.unit.is_none() {
                Value::qty(a.v + s * b.v, b.unit)
            } else {
                let bv = convert(&b, &a.unit)?.v;
                Value::qty(a.v + s * bv, a.unit)
            }
        }
        (Value::Qty(a), Value::Pct(p)) => Value::qty(a.v * (1.0 + s * p), a.unit),
        (Value::Pct(p), Value::Pct(q)) => Value::Pct(p + s * q),
        (Value::Pct(_), Value::Qty(_)) => return None,
    };
    finite(out)
}

fn product(a: Quantity, b: Quantity, divide: bool) -> Option<Quantity> {
    let (mut bv, mut bu) = (b.v, b.unit);
    if let ([ta], [tb]) = (a.unit.terms.as_slice(), bu.terms.as_slice())
        && let Some(ratio) = same_dim_ratio(tb, ta)
    {
        bv *= ratio;
        bu = a.unit.clone();
    }
    if divide && bv == 0.0 {
        return None;
    }
    let unit = a.unit.combine(&bu, if divide { -1 } else { 1 })?;
    let v = if divide { a.v / bv } else { a.v * bv };
    if !unit.is_none() && unit.dim() == DIMENSIONLESS {
        return Some(Quantity {
            v: v * unit.factor(),
            unit: Unit::none(),
        });
    }
    Some(Quantity { v, unit })
}

pub(crate) fn mul(a: Value, b: Value) -> Option<Value> {
    let out = match (a, b) {
        (Value::Qty(a), Value::Qty(b)) => Value::Qty(product(a, b, false)?),
        (Value::Qty(a), Value::Pct(p)) | (Value::Pct(p), Value::Qty(a)) => {
            Value::qty(a.v * p, a.unit)
        }
        (Value::Pct(p), Value::Pct(q)) => Value::Pct(p * q),
    };
    finite(out)
}

pub(crate) fn div(a: Value, b: Value) -> Option<Value> {
    let out = match (a, b) {
        (Value::Qty(a), Value::Qty(b)) => Value::Qty(product(a, b, true)?),
        (Value::Qty(a), Value::Pct(p)) if p != 0.0 => Value::qty(a.v / p, a.unit),
        (Value::Pct(p), b @ Value::Qty(_)) => {
            let d = b.plain()?;
            if d == 0.0 {
                return None;
            }
            Value::Pct(p / d)
        }
        (Value::Pct(p), Value::Pct(q)) if q != 0.0 => Value::num(p / q),
        _ => return None,
    };
    finite(out)
}

/// `a mod b`: the remainder keeps the sign of `a`.
pub(crate) fn rem(a: Value, b: Value) -> Option<Value> {
    let (Value::Qty(a), Value::Qty(b)) = (a, b) else {
        return None;
    };
    let d = if b.unit.is_none() {
        b.v
    } else if a.unit.is_none() {
        return None;
    } else {
        convert(&b, &a.unit)?.v
    };
    if d == 0.0 {
        return None;
    }
    finite(Value::qty(a.v % d, a.unit))
}

pub(crate) fn pow(base: Value, exp: Value) -> Option<Value> {
    let e = exp.plain()?;
    let Value::Qty(b) = base else {
        return None;
    };
    let out = if b.unit.is_none() {
        Value::num(b.v.powf(e))
    } else {
        if e.fract() != 0.0 || e.abs() > 9.0 {
            return None;
        }
        let n = e as i8;
        Value::qty(b.v.powi(n.into()), b.unit.powi(n)?)
    };
    finite(out)
}

/// `n!` for whole numbers up to 170 (beyond that `f64` overflows).
pub(crate) fn factorial(v: Value) -> Option<Value> {
    let n = v.plain()?;
    if n < 0.0 || n.fract() != 0.0 || n > 170.0 {
        return None;
    }
    Some(Value::num((2..=n as u32).map(f64::from).product()))
}

pub(crate) fn neg(v: Value) -> Value {
    match v {
        Value::Qty(q) => Value::qty(-q.v, q.unit),
        Value::Pct(p) => Value::Pct(-p),
    }
}

/// `5%` → `Pct(0.05)`; only plain numbers can be percents.
pub(crate) fn percent(v: Value) -> Option<Value> {
    Some(Value::Pct(v.plain()? / 100.0))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PercentOp {
    /// `p% of x` = x·p
    Of,
    /// `p% on x` = x·(1 + p)
    On,
    /// `p% off x` = x·(1 − p)
    Off,
}

pub(crate) fn apply_percent(p: Value, op: PercentOp, x: Value) -> Option<Value> {
    let Value::Pct(p) = p else {
        return None;
    };
    let scale = match op {
        PercentOp::Of => p,
        PercentOp::On => 1.0 + p,
        PercentOp::Off => 1.0 - p,
    };
    let out = match x {
        Value::Qty(q) => Value::qty(q.v * scale, q.unit),
        Value::Pct(q) if op == PercentOp::Of => Value::Pct(q * p),
        Value::Pct(_) => return None,
    };
    finite(out)
}
