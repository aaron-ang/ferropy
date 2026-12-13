use super::{Emitter, RustType};
use RustType::{Bool, F64, I64};
use anyhow::{Result, bail};
use ruff_python_ast::{CmpOp, Expr, ExprCall, ExprCompare, Number, Operator, UnaryOp};
use ruff_text_size::Ranged;

impl Emitter<'_> {
    pub(super) fn expected(&mut self, expr: &Expr, target: RustType) -> Result<String> {
        let (value, ty) = self.expr(expr)?;
        match (ty, target) {
            (I64, F64) => Ok(format!("({value} as f64)")),
            _ if ty == target => Ok(value),
            _ => bail!(
                "{}: expected {}, got {}",
                self.location(expr.start()),
                target.as_rust(),
                ty.as_rust()
            ),
        }
    }

    pub(super) fn expr(&mut self, expr: &Expr) -> Result<(String, RustType)> {
        let inferred = self.ty(expr)?;
        let code = match expr {
            Expr::NumberLiteral(n) => match &n.value {
                Number::Int(i) if let Some(v) = i.as_i64() => format!("{v}i64"),
                Number::Float(f) if f.is_finite() => format!("{f:?}f64"),
                _ => bail!(
                    "{}: unsupported number or integer outside i64",
                    self.location(expr.start())
                ),
            },
            Expr::BooleanLiteral(b) => b.value.to_string(),
            Expr::StringLiteral(s) => format!("String::from({:?})", s.value.to_str()),
            Expr::Name(n) => {
                if !self.bound.contains(n.id.as_str()) {
                    bail!(
                        "{}: possibly unbound local or unsupported global {}",
                        self.location(n.start()),
                        n.id
                    );
                }
                let local = &self.locals[n.id.as_str()];
                let id = format!("v{}", local.slot);
                let code = if local.ty == RustType::String {
                    format!("{id}.clone()")
                } else {
                    id
                };
                return Ok((code, local.ty));
            }
            Expr::Call(call) => return self.call(call),
            Expr::UnaryOp(unary) => {
                if let Some(value) = signed_literal(expr) {
                    return Ok((format!("({value}i64)"), I64));
                }
                let (value, ty) = self.expr(&unary.operand)?;
                let code = match (unary.op, ty) {
                    (UnaryOp::Not, Bool) => format!("(!{value})"),
                    (UnaryOp::UAdd, I64 | F64) => value,
                    (UnaryOp::USub, I64) => {
                        format!(r#"{value}.checked_neg().expect("integer overflow")"#)
                    }
                    (UnaryOp::USub, F64) => format!("(-{value})"),
                    _ => bail!(
                        "{}: unsupported unary {}",
                        self.location(expr.start()),
                        unary.op
                    ),
                };
                return Ok((code, ty));
            }
            Expr::BinOp(binary) => {
                let left = self.expr(&binary.left)?;
                let right = self.expr(&binary.right)?;
                return self.binary(expr, left, binary.op, right);
            }
            Expr::BoolOp(boolean) => {
                let join = match boolean.op {
                    ruff_python_ast::BoolOp::And => " && ",
                    ruff_python_ast::BoolOp::Or => " || ",
                };
                let values = boolean
                    .values
                    .iter()
                    .map(|v| self.expected(v, Bool))
                    .collect::<Result<Vec<_>>>()?;
                format!("({})", values.join(join))
            }
            Expr::Compare(cmp) => self.comparison(cmp)?,
            _ => bail!("{}: unsupported expression", self.location(expr.start())),
        };
        Ok((code, inferred))
    }

    fn comparison(&mut self, cmp: &ExprCompare) -> Result<String> {
        let ([op], [left, right]) = (cmp.ops.as_ref(), cmp.operands.as_ref()) else {
            bail!(
                "{}: chained comparisons are unsupported",
                self.location(cmp.start())
            )
        };
        if !matches!(
            op,
            CmpOp::Eq | CmpOp::NotEq | CmpOp::Lt | CmpOp::LtE | CmpOp::Gt | CmpOp::GtE
        ) {
            bail!(
                "{}: unsupported comparison {}",
                self.location(cmp.start()),
                op.as_str()
            );
        }
        let (a, l) = self.expr(left)?;
        let (b, r) = self.expr(right)?;
        let code = if l == r {
            format!("({a} {} {b})", op.as_str())
        } else if matches!((l, r), (I64, F64) | (F64, I64)) {
            self.helpers.compare = true;
            let ordering = if l == I64 {
                format!("compare({a}, {b})")
            } else {
                format!(
                    "{{ let (x, y) = ({a}, {b}); compare(y, x).map(std::cmp::Ordering::reverse) }}"
                )
            };
            let check = match op {
                CmpOp::Eq => "is_some_and(|o| o.is_eq())",
                CmpOp::NotEq => "is_none_or(|o| !o.is_eq())",
                CmpOp::Lt => "is_some_and(|o| o.is_lt())",
                CmpOp::LtE => "is_some_and(|o| o.is_le())",
                CmpOp::Gt => "is_some_and(|o| o.is_gt())",
                CmpOp::GtE => "is_some_and(|o| o.is_ge())",
                _ => unreachable!(),
            };
            format!("({ordering}.{check})")
        } else {
            bail!(
                "{}: unsupported comparison operands",
                self.location(cmp.start())
            )
        };
        Ok(code)
    }

    fn call(&mut self, call: &ExprCall) -> Result<(String, RustType)> {
        if !call.arguments.keywords.is_empty() {
            bail!("{}: keyword arguments", self.location(call.start()))
        }
        let Expr::Name(name) = call.func.as_ref() else {
            bail!("{}: expected direct call", self.location(call.start()))
        };
        let Some(sig) = self.functions.get(name.id.as_str()).cloned() else {
            bail!(
                "{}: unsupported call {}",
                self.location(call.start()),
                name.id
            )
        };
        if call.arguments.args.len() != sig.params.len()
            || self.locals.contains_key(name.id.as_str())
        {
            bail!(
                "{}: invalid call to {}",
                self.location(call.start()),
                name.id
            );
        }
        let args = call
            .arguments
            .args
            .iter()
            .zip(&sig.params)
            .map(|(arg, ty)| self.expected(arg, *ty))
            .collect::<Result<Vec<_>>>()?;
        Ok((format!("{}({})", sig.id, args.join(", ")), sig.returns))
    }

    pub(super) fn binary(
        &mut self,
        expr: &Expr,
        (a, l): (String, RustType),
        op: Operator,
        (b, r): (String, RustType),
    ) -> Result<(String, RustType)> {
        use Operator::{Add, Div, Mult, Sub};
        if (l, r, op) == (RustType::String, RustType::String, Add) {
            return Ok((format!("({a} + &{b})"), RustType::String));
        }
        if !matches!(l, I64 | F64)
            || !matches!(r, I64 | F64)
            || !matches!(op, Add | Sub | Mult | Div)
        {
            bail!(
                "{}: unsupported operands or operator {}",
                self.location(expr.start()),
                op.as_str()
            );
        }
        if l == I64 && r == I64 {
            if op == Div {
                self.helpers.division = true;
                return Ok((format!("int_div({a}, {b})"), F64));
            }
            let method = match op {
                Add => "checked_add",
                Sub => "checked_sub",
                Mult => "checked_mul",
                _ => unreachable!(),
            };
            return Ok((
                format!(r#"{a}.{method}({b}).expect("integer overflow")"#),
                I64,
            ));
        }
        let a = if l == I64 { format!("({a} as f64)") } else { a };
        let b = if r == I64 { format!("({b} as f64)") } else { b };
        let code = if op == Div {
            format!(r#"{{ let (x,y) = ({a},{b}); assert!(y != 0.0, "division by zero"); x / y }}"#)
        } else {
            format!("({a} {} {b})", op.as_str())
        };
        Ok((code, F64))
    }
}

// The AST stores the minus sign separately, so the magnitude of i64::MIN
// is the one supported positive operand that does not itself fit in i64.
pub(super) fn signed_literal(expr: &Expr) -> Option<i64> {
    let (literal, negative) = match expr {
        Expr::UnaryOp(u) if matches!(u.op, UnaryOp::USub | UnaryOp::UAdd) => {
            (u.operand.as_ref(), u.op == UnaryOp::USub)
        }
        _ => (expr, false),
    };
    let Expr::NumberLiteral(n) = literal else {
        return None;
    };
    let Number::Int(i) = &n.value else {
        return None;
    };
    if negative && *i == ruff_python_ast::Int::from(i64::MIN.unsigned_abs()) {
        return Some(i64::MIN);
    }
    i.as_i64()
        .map(|value| if negative { -value } else { value })
}
