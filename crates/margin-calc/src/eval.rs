//! Document evaluation: shared variables, `prev`, and `sum` blocks.

use crate::format;
use crate::lexer;
use crate::line::{self, Body};
use crate::parser::{self, Ctx, Variable};
use crate::value::Value;
use crate::{InputKind, LineInput, LineResult, Rates};

#[derive(Default)]
struct Document {
    vars: Vec<Variable>,
    /// Non-percent, non-aggregate results since the last blank line or heading.
    block: Vec<Value>,
    prev: Option<Value>,
}

pub(crate) fn evaluate(rates: &Rates, lines: &[LineInput<'_>]) -> Vec<Option<LineResult>> {
    let mut doc = Document::default();
    lines
        .iter()
        .map(|line| match line.kind {
            InputKind::Heading => {
                doc.block.clear();
                None
            }
            InputKind::Ignore => None,
            InputKind::Math if line.text.trim().is_empty() => {
                doc.block.clear();
                None
            }
            InputKind::Math => doc.line(rates, line.text),
        })
        .collect()
}

impl Document {
    fn line(&mut self, rates: &Rates, text: &str) -> Option<LineResult> {
        let text = line::strip_comments(text);
        let (name, expr) = match line::body(line::strip_label(&text))? {
            Body::Expr(expr) => (None, expr),
            Body::Assign(name, expr) => (Some(name), expr),
        };
        let toks = lexer::lex(expr)?;
        let ctx = Ctx {
            rates,
            vars: &self.vars,
            block: &self.block,
            prev: self.prev.as_ref(),
        };
        let out = parser::evaluate(expr, &toks, &ctx)?;
        let result = format::result(&out.value, out.format)?;

        if !out.aggregate && matches!(out.value, Value::Qty(_)) {
            self.block.push(out.value.clone());
        }
        if let Some(words) = name {
            match self.vars.iter_mut().find(|v| v.words == words) {
                Some(var) => var.value = out.value.clone(),
                None => self.vars.push(Variable {
                    words,
                    value: out.value.clone(),
                }),
            }
        }
        self.prev = Some(out.value);
        Some(result)
    }
}
