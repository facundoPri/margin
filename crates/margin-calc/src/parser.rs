//! Recursive-descent parser that evaluates as it parses.
//!
//! Grammar, loosest binding first:
//!
//! ```text
//! line      := expr  |  expr ('in'|'to'|'as'|'into') target  |  expr 'of what is' expr
//! target    := unit-expr | 'hex' | 'bin' | 'oct' | 'sci' | 'dec' | ['a'] '%' ['of' expr]
//! expr      := percent (('+'|'-'|'plus'|'minus') percent)*
//! percent   := product (('of'|'on'|'off') product)*
//! product   := implicit (('*'|'/'|'mod'|'%'|'times'|'multiplied by'|'divided by'|'per') implicit)*
//! implicit  := unary (power | implicit)*  -- juxtaposition: 2(3), 2pi, 5 km; a number after
//!                                         -- a measured number is a mixed part (5 ft 3 in);
//!                                         -- a last `in` after a unit is left unparsed
//! unary     := ('-'|'+') unary | power
//! power     := postfix ['^' unary]
//! postfix   := primary ('!' | '%' | '°' | '°C' | '²' | '³')*
//! primary   := number [scale] | '(' expr ')' | currency [power] | 'root' unary unary | word
//! ```

use crate::Rates;
use crate::currency;
use crate::format::Format;
use crate::functions;
use crate::lexer::{Tok, Token, lower};
use crate::line::is_operator_word;
use crate::units::{self, Atom, LENGTH_DIM, Unit};
use crate::value::{
    PercentOp, Value, add, apply_percent, convert, div, factorial, finite, mul, neg, percent, pow,
    rem,
};

pub(crate) struct Variable {
    /// Lower-case words of the name.
    pub words: Vec<String>,
    pub value: Value,
}

/// Document state visible to a line.
pub(crate) struct Ctx<'a> {
    pub rates: &'a Rates,
    pub vars: &'a [Variable],
    /// Non-percent results of the current block, for `sum`/`avg`/`count`.
    pub block: &'a [Value],
    pub prev: Option<&'a Value>,
}

pub(crate) struct Outcome {
    pub value: Value,
    pub format: Format,
    /// The line used `sum`/`avg`/`count`; such lines stay out of the block.
    pub aggregate: bool,
}

#[derive(Clone, Copy, Default)]
struct Flags {
    /// Saw a number, constant, variable, function or aggregate. Lines made
    /// only of unit words (`Minutes`, `in`) are prose.
    has_value: bool,
    aggregate: bool,
}

impl Flags {
    fn merge(self, other: Flags) -> Flags {
        Flags {
            has_value: self.has_value || other.has_value,
            aggregate: self.aggregate || other.aggregate,
        }
    }
}

enum Target {
    Unit(Unit),
    Format(Format),
    /// `as %` (no base) or `as % of base`.
    Percent(Option<Value>),
}

/// Evaluates one line's tokens.
pub(crate) fn evaluate(src: &str, toks: &[Token], ctx: &Ctx<'_>) -> Option<Outcome> {
    // `p% of what is x`
    let mut depth = 0;
    for i in 0..toks.len().saturating_sub(2) {
        if at_depth(&toks[i], &mut depth) == 0
            && word_is(src, toks, i, "of")
            && word_is(src, toks, i + 1, "what")
            && word_is(src, toks, i + 2, "is")
        {
            let (p, f1) = full(src, &toks[..i], ctx)?;
            let (x, f2) = full(src, &toks[i + 3..], ctx)?;
            let (Value::Pct(p), Value::Qty(x)) = (p, x) else {
                return None;
            };
            if p == 0.0 {
                return None;
            }
            let value = finite(Value::qty(x.v / p, x.unit))?;
            return outcome(value, Format::Normal, f1.merge(f2));
        }
    }

    // `expr in target`: the first keyword whose right side is a whole target.
    let mut depth = 0;
    for i in 0..toks.len() {
        if at_depth(&toks[i], &mut depth) != 0
            || i == 0
            || !["in", "to", "as", "into"]
                .iter()
                .any(|w| word_is(src, toks, i, w))
        {
            continue;
        }
        let Some((target, tflags)) = parse_target(src, &toks[i + 1..], ctx) else {
            continue;
        };
        let Some((v, flags)) = full(src, &toks[..i], ctx) else {
            continue;
        };
        let flags = flags.merge(tflags);
        return match target {
            Target::Unit(unit) => {
                let Value::Qty(mut q) = v else { return None };
                // `5 in cm`: a bare number before `in` and a length after it
                // reads as inches, not as "5 converted to cm".
                if q.unit.is_none() && unit.dim() == LENGTH_DIM && word_is(src, toks, i, "in") {
                    q.unit = Unit::single(Atom::Def(&units::INCH), 1);
                }
                outcome(
                    finite(Value::Qty(convert(&q, &unit)?))?,
                    Format::Normal,
                    flags,
                )
            }
            Target::Format(format) => outcome(v, format, flags),
            Target::Percent(None) => outcome(
                match v {
                    Value::Pct(p) => Value::Pct(p),
                    v => Value::Pct(v.plain()?),
                },
                Format::Normal,
                flags,
            ),
            Target::Percent(Some(base)) => {
                let ratio = match (v, base) {
                    (Value::Qty(a), Value::Qty(b)) => {
                        let b = if a.unit.is_none() && b.unit.is_none() {
                            b.v
                        } else {
                            convert(&b, &a.unit)?.v
                        };
                        if b == 0.0 {
                            return None;
                        }
                        a.v / b
                    }
                    (Value::Pct(a), Value::Pct(b)) if b != 0.0 => a / b,
                    _ => return None,
                };
                outcome(finite(Value::Pct(ratio))?, Format::Normal, flags)
            }
        };
    }

    let (value, flags) = full(src, toks, ctx)?;
    outcome(value, Format::Normal, flags)
}

fn outcome(value: Value, format: Format, flags: Flags) -> Option<Outcome> {
    flags.has_value.then_some(Outcome {
        value,
        format,
        aggregate: flags.aggregate,
    })
}

/// How many parentheses `t` is in, given the `depth` before it, which it updates.
fn at_depth(t: &Token, depth: &mut i32) -> i32 {
    let before = *depth;
    match t.tok {
        Tok::LParen => *depth += 1,
        Tok::RParen => *depth -= 1,
        _ => {}
    }
    before.min(*depth)
}

fn word_is(src: &str, toks: &[Token], i: usize, w: &str) -> bool {
    toks.get(i)
        .is_some_and(|t| t.tok == Tok::Word && t.text(src).eq_ignore_ascii_case(w))
}

/// Parses all of `toks` as one expression.
fn full(src: &str, toks: &[Token], ctx: &Ctx<'_>) -> Option<(Value, Flags)> {
    let mut p = Parser::new(src, toks, ctx);
    let v = p.expr()?;
    p.at_end().then_some((v, p.flags))
}

fn parse_target(src: &str, toks: &[Token], ctx: &Ctx<'_>) -> Option<(Target, Flags)> {
    let first = toks.first()?;
    if toks.len() == 1
        && first.tok == Tok::Word
        && let Some(f) = Format::from_word(&lower(first.text(src)))
    {
        return Some((Target::Format(f), Flags::default()));
    }
    let i = usize::from(toks.len() > 1 && word_is(src, toks, 0, "a"));
    if toks[i].tok == Tok::Percent || word_is(src, toks, i, "percent") {
        if i + 1 == toks.len() {
            return Some((Target::Percent(None), Flags::default()));
        }
        if !word_is(src, toks, i + 1, "of") {
            return None;
        }
        let (base, flags) = full(src, &toks[i + 2..], ctx)?;
        return Some((Target::Percent(Some(base)), flags));
    }
    let mut p = Parser::new(src, toks, ctx);
    let unit = p.unit_expr()?;
    p.at_end().then_some((Target::Unit(unit), Flags::default()))
}

struct Parser<'s, 'c> {
    src: &'s str,
    toks: &'s [Token],
    pos: usize,
    ctx: &'c Ctx<'c>,
    flags: Flags,
}

impl<'s, 'c> Parser<'s, 'c> {
    fn new(src: &'s str, toks: &'s [Token], ctx: &'c Ctx<'c>) -> Self {
        Self {
            src,
            toks,
            pos: 0,
            ctx,
            flags: Flags::default(),
        }
    }

    fn at_end(&self) -> bool {
        self.pos == self.toks.len()
    }

    fn peek(&self) -> Option<Tok> {
        self.toks.get(self.pos).map(|t| t.tok)
    }

    fn word_at(&self, i: usize) -> Option<&'s str> {
        let t = self.toks.get(i)?;
        (t.tok == Tok::Word).then(|| t.text(self.src))
    }

    fn eat(&mut self, tok: Tok) -> bool {
        let hit = self.peek() == Some(tok);
        self.pos += usize::from(hit);
        hit
    }

    fn eat_word(&mut self, w: &str) -> bool {
        let hit = self
            .word_at(self.pos)
            .is_some_and(|x| x.eq_ignore_ascii_case(w));
        self.pos += usize::from(hit);
        hit
    }

    fn eat_words(&mut self, a: &str, b: &str) -> bool {
        let hit = self
            .word_at(self.pos)
            .is_some_and(|x| x.eq_ignore_ascii_case(a))
            && self
                .word_at(self.pos + 1)
                .is_some_and(|x| x.eq_ignore_ascii_case(b));
        self.pos += 2 * usize::from(hit);
        hit
    }

    /// Whether `toks[i]` can begin an operand (used for `%` and juxtaposition).
    fn operand_start(&self, i: usize) -> bool {
        match self.toks.get(i).map(|t| t.tok) {
            Some(Tok::Num(_) | Tok::LParen | Tok::Currency(_)) => true,
            Some(Tok::Word) => !is_operator_word(&lower(self.toks[i].text(self.src))),
            _ => false,
        }
    }

    fn expr(&mut self) -> Option<Value> {
        let mut lhs = self.percent_expr()?;
        loop {
            let subtract = if self.eat(Tok::Plus) || self.eat_word("plus") {
                false
            } else if self.eat(Tok::Minus) || self.eat_word("minus") {
                true
            } else {
                return Some(lhs);
            };
            let rhs = self.percent_expr()?;
            lhs = add(lhs, rhs, subtract)?;
        }
    }

    fn percent_expr(&mut self) -> Option<Value> {
        let mut lhs = self.product()?;
        loop {
            let op = if self.eat_word("of") {
                PercentOp::Of
            } else if self.eat_word("on") {
                PercentOp::On
            } else if self.eat_word("off") {
                PercentOp::Off
            } else {
                return Some(lhs);
            };
            let rhs = self.product()?;
            lhs = apply_percent(lhs, op, rhs)?;
        }
    }

    fn product(&mut self) -> Option<Value> {
        let mut lhs = self.implicit()?;
        loop {
            if self.eat(Tok::Star) || self.eat_word("times") || self.eat_words("multiplied", "by") {
                let rhs = self.implicit()?;
                lhs = mul(lhs, rhs)?;
            } else if self.eat(Tok::Slash)
                || self.eat_words("divided", "by")
                || self.eat_words("divide", "by")
                || self.eat_word("per")
            {
                let rhs = self.implicit()?;
                lhs = div(lhs, rhs)?;
            } else if self.eat_word("mod")
                || (self.peek() == Some(Tok::Percent)
                    && self.operand_start(self.pos + 1)
                    && self.eat(Tok::Percent))
            {
                let rhs = self.implicit()?;
                lhs = rem(lhs, rhs)?;
            } else {
                return Some(lhs);
            }
        }
    }

    /// Juxtaposition binds tighter than `*` and `/`, so `100 km / 2 h` is
    /// `(100 km) / (2 h)`. The right side never starts with a number, so
    /// `2 3` and `Day 2` are not products; a number after a measured number
    /// is a mixed quantity instead (`5 ft 3 in`). A trailing `in` after a
    /// value with a unit is a conversion still being typed, not inches.
    fn implicit(&mut self) -> Option<Value> {
        let numeric = self.toks[self.pos..]
            .iter()
            .find(|t| !matches!(t.tok, Tok::Minus | Tok::Plus))
            .is_some_and(|t| matches!(t.tok, Tok::Num(_)));
        let mut lhs = self.unary()?;
        loop {
            if matches!(self.peek(), Some(Tok::Num(_))) {
                match numeric.then(|| self.mixed(&lhs)).flatten() {
                    Some(v) => lhs = v,
                    None => return Some(lhs),
                }
            } else if self.operand_start(self.pos) && !self.dangling_in(&lhs) {
                let rhs = self.power()?;
                lhs = mul(lhs, rhs)?;
            } else {
                return Some(lhs);
            }
        }
    }

    /// The smaller part of a mixed quantity at `pos` (`3 in` after `5 ft`),
    /// added to `lhs` in `lhs`'s unit. Rewinds and gives `None` otherwise.
    fn mixed(&mut self, lhs: &Value) -> Option<Value> {
        let Value::Qty(a) = lhs else { return None };
        let (pos, flags) = (self.pos, self.flags);
        let sum = self.implicit().and_then(|rhs| match &rhs {
            Value::Qty(b) if b.v >= 0.0 && a.unit.takes_part(&b.unit) => {
                add(lhs.clone(), rhs, a.v < 0.0)
            }
            _ => None,
        });
        if sum.is_none() {
            (self.pos, self.flags) = (pos, flags);
        }
        sum
    }

    /// `in` as the last token right after a value that already has a unit
    /// (`5 kg in`): an unfinished conversion, so it must not read as inches.
    fn dangling_in(&self, lhs: &Value) -> bool {
        self.pos + 1 == self.toks.len()
            && lhs.plain().is_none()
            && self
                .word_at(self.pos)
                .is_some_and(|w| w.eq_ignore_ascii_case("in"))
    }

    /// Whether `pos` begins an operand rather than continuing one, so a
    /// currency there may prefix its amount (`USD 100`, `2 * $3`) while
    /// `5 USD 100` stays prose.
    fn prefix_position(&self) -> bool {
        let Some(prev) = self.pos.checked_sub(1).map(|i| &self.toks[i]) else {
            return true;
        };
        match prev.tok {
            Tok::Plus | Tok::Minus | Tok::Star | Tok::Slash | Tok::Caret => true,
            Tok::LParen | Tok::Comma => true,
            Tok::Word => {
                let lower = lower(prev.text(self.src));
                is_operator_word(&lower) || functions::is_function(&lower)
            }
            _ => false,
        }
    }

    /// A currency's amount when it is written before the number (`$5`,
    /// `USD 100`, `eur 1k`); otherwise one unit of it.
    fn currency(&mut self, unit: Unit, prefix: bool) -> Option<Value> {
        if prefix && matches!(self.peek(), Some(Tok::Num(_) | Tok::LParen)) {
            let amount = self.power()?;
            mul(amount, Value::qty(1.0, unit))
        } else {
            Some(Value::qty(1.0, unit))
        }
    }

    fn unary(&mut self) -> Option<Value> {
        if self.eat(Tok::Minus) {
            return Some(neg(self.unary()?));
        }
        if self.eat(Tok::Plus) {
            return self.unary();
        }
        self.power()
    }

    fn power(&mut self) -> Option<Value> {
        let base = self.postfix()?;
        if self.eat(Tok::Caret) {
            let exp = self.unary()?;
            return pow(base, exp);
        }
        Some(base)
    }

    fn postfix(&mut self) -> Option<Value> {
        let mut v = self.primary()?;
        loop {
            match self.peek() {
                Some(Tok::Bang) => {
                    self.pos += 1;
                    v = factorial(v)?;
                }
                Some(Tok::Percent) if !self.operand_start(self.pos + 1) => {
                    self.pos += 1;
                    v = percent(v)?;
                }
                Some(Tok::Degree) => {
                    let (unit, n) = units::phrase(self.src, self.toks, self.pos)?;
                    self.pos += n;
                    v = mul(v, Value::qty(1.0, unit))?;
                }
                Some(Tok::Sup(n)) => {
                    self.pos += 1;
                    v = pow(v, Value::num(n.into()))?;
                }
                _ => return Some(v),
            }
        }
    }

    fn primary(&mut self) -> Option<Value> {
        match self.peek()? {
            Tok::Num(n) => {
                self.pos += 1;
                self.flags.has_value = true;
                let scale = self.word_at(self.pos).and_then(scale);
                self.pos += usize::from(scale.is_some());
                Some(Value::num(n * scale.unwrap_or(1.0)))
            }
            Tok::LParen => {
                self.pos += 1;
                let v = self.expr()?;
                self.eat(Tok::RParen).then_some(v)
            }
            Tok::Currency(code) => {
                let prefix = self.prefix_position();
                self.pos += 1;
                let unit = Unit::single(currency::atom(code, self.ctx.rates)?, 1);
                self.currency(unit, prefix)
            }
            Tok::Word => self.word(),
            _ => None,
        }
    }

    fn word(&mut self) -> Option<Value> {
        if let Some(v) = self.variable() {
            self.flags.has_value = true;
            return Some(v);
        }
        let w = self.word_at(self.pos)?;
        let lower = lower(w);
        if lower == "root" && self.peek_at(self.pos + 1) != Some(Tok::LParen) {
            // `root 3 27`: the degree, then the radicand.
            self.pos += 1;
            self.flags.has_value = true;
            let n = self.unary()?;
            let x = self.unary()?;
            return functions::call(&lower, &[n, x]);
        }
        if functions::is_function(&lower) {
            if self.peek_at(self.pos + 1) == Some(Tok::LParen) {
                self.pos += 2;
                self.flags.has_value = true;
                let mut args = vec![self.expr()?];
                while self.eat(Tok::Comma) {
                    args.push(self.expr()?);
                }
                if !self.eat(Tok::RParen) {
                    return None;
                }
                return functions::call(&lower, &args);
            }
            if !functions::needs_parens(&lower) {
                self.pos += 1;
                self.flags.has_value = true;
                let arg = self.unary()?;
                return functions::call(&lower, &[arg]);
            }
        }
        let constant = match &*lower {
            "pi" | "π" => Some(std::f64::consts::PI),
            "tau" | "τ" => Some(std::f64::consts::TAU),
            _ if w == "e" => Some(std::f64::consts::E),
            _ => None,
        };
        if let Some(c) = constant {
            self.pos += 1;
            self.flags.has_value = true;
            return Some(Value::num(c));
        }
        let aggregate = match &*lower {
            "prev" | "ans" => {
                self.pos += 1;
                self.flags.has_value = true;
                return self.ctx.prev.cloned();
            }
            "sum" | "total" => Some(block_sum(self.ctx.block)?),
            "avg" | "average" | "mean" => {
                let count = self.ctx.block.len();
                if count == 0 {
                    return None;
                }
                Some(div(block_sum(self.ctx.block)?, Value::num(count as f64))?)
            }
            "count" => Some(Value::num(self.ctx.block.len() as f64)),
            _ => None,
        };
        if let Some(v) = aggregate {
            self.pos += 1;
            self.flags.has_value = true;
            self.flags.aggregate = true;
            return Some(v);
        }
        let prefix = self.prefix_position();
        let unit = self.unit_atom()?;
        if unit.currency().is_some() {
            return self.currency(unit, prefix);
        }
        Some(Value::qty(1.0, unit))
    }

    fn peek_at(&self, i: usize) -> Option<Tok> {
        self.toks.get(i).map(|t| t.tok)
    }

    /// The longest user variable whose words match the tokens at `pos`.
    fn variable(&mut self) -> Option<Value> {
        let mut best: Option<&Variable> = None;
        for var in self.ctx.vars {
            let n = var.words.len();
            if best.is_some_and(|b| b.words.len() >= n) || self.pos + n > self.toks.len() {
                continue;
            }
            let matches = var.words.iter().enumerate().all(|(k, word)| {
                let t = &self.toks[self.pos + k];
                matches!(t.tok, Tok::Word | Tok::Num(_))
                    && t.text(self.src)
                        .chars()
                        .flat_map(char::to_lowercase)
                        .eq(word.chars())
            });
            if matches {
                best = Some(var);
            }
        }
        let var = best?;
        self.pos += var.words.len();
        Some(var.value.clone())
    }

    /// A unit phrase, a currency code or name, or a currency symbol.
    fn unit_atom(&mut self) -> Option<Unit> {
        if let Some(Tok::Currency(code)) = self.peek() {
            self.pos += 1;
            return Some(Unit::single(currency::atom(code, self.ctx.rates)?, 1));
        }
        if let Some((unit, n)) = units::phrase(self.src, self.toks, self.pos) {
            self.pos += n;
            return Some(unit);
        }
        let atom = currency::word(self.word_at(self.pos)?, self.ctx.rates)?;
        self.pos += 1;
        Some(Unit::single(atom, 1))
    }

    /// A conversion target unit: `km`, `m/s`, `km per h`, `m^2`, `USD/h`.
    fn unit_expr(&mut self) -> Option<Unit> {
        let mut unit = self.unit_term()?;
        loop {
            let sign = if self.eat(Tok::Slash) || self.eat_word("per") {
                -1
            } else if self.eat(Tok::Star) {
                1
            } else {
                return Some(unit);
            };
            let term = self.unit_term()?;
            unit = unit.combine(&term, sign)?;
        }
    }

    fn unit_term(&mut self) -> Option<Unit> {
        let unit = self.unit_atom()?;
        if self.eat(Tok::Caret) {
            let Some(Tok::Num(n)) = self.peek() else {
                return None;
            };
            self.pos += 1;
            if n.fract() != 0.0 || !(1.0..=9.0).contains(&n) {
                return None;
            }
            return unit.powi(n as i8);
        }
        if let Some(Tok::Sup(n)) = self.peek() {
            self.pos += 1;
            return unit.powi(n);
        }
        Some(unit)
    }
}

/// Scale words after a number: `5k`, `2 thousand`, `1.5M`, `3 billion`.
/// `K` is kelvin and `m` is metres, so only `k` and `M` are symbols.
fn scale(word: &str) -> Option<f64> {
    match word {
        "k" => return Some(1e3),
        "M" => return Some(1e6),
        _ => {}
    }
    Some(match &*lower(word) {
        "thousand" => 1e3,
        "million" | "mn" => 1e6,
        "billion" | "bn" => 1e9,
        "trillion" => 1e12,
        _ => return None,
    })
}

/// Sum of the block, converting to the first entry's unit; `None` when units
/// are incompatible.
fn block_sum(block: &[Value]) -> Option<Value> {
    let mut iter = block.iter().cloned();
    let Some(first) = iter.next() else {
        return Some(Value::num(0.0));
    };
    iter.try_fold(first, |acc, v| add(acc, v, false))
}
