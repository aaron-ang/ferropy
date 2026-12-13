use anyhow::{Result, bail};
use ruff_python_ast::{BoolOp, CmpOp, Expr, ExprCall, ExprCompare, Int, Number, Operator, UnaryOp};
use ruff_text_size::Ranged;

use super::{Emitter, stmt};
use crate::analysis;
use crate::rust_type::RustType::{self, Bool, Complex, F64};

type Value = (String, RustType);

fn number((code, ty): Value) -> String {
    if ty == RustType::Number {
        code
    } else {
        format!("PyNumber::from({})", stmt::ungroup(&code))
    }
}

fn float(n: f64) -> String {
    if n.is_infinite() {
        "f64::INFINITY".into()
    } else {
        format!("{n:?}f64")
    }
}

impl Emitter<'_> {
    pub(super) fn expected(&mut self, expr: &Expr, target: RustType) -> Result<String> {
        let (value, ty) = self.expr(expr)?;
        match (ty, target) {
            _ if ty == target => Ok(value),
            (_, RustType::Number) if ty != RustType::String => Ok(number((value, ty))),
            (Bool | RustType::Number, RustType::Int) => {
                Ok(format!("{}.integer()?", number((value, ty))))
            }
            _ => bail!(
                "{}: expected {}, got {}",
                self.location(expr.start()),
                target.as_rust(),
                ty.as_rust()
            ),
        }
    }

    fn numeric(&mut self, expr: &Expr) -> Result<String> {
        self.expected(expr, RustType::Number)
    }

    // Formatting and string helpers borrow their inputs, so local names can
    // be used directly even for non-Copy values.
    pub(super) fn borrowed(&mut self, expr: &Expr) -> Result<Value> {
        if let Expr::Name(name) = expr {
            self.read_local(name)
        } else {
            self.expr(expr)
        }
    }

    fn string(&mut self, expr: &Expr) -> Result<String> {
        let (value, ty) = self.borrowed(expr)?;
        if ty != RustType::String {
            bail!("{}: expected a string", self.location(expr.start()));
        }
        Ok(value)
    }

    pub(super) fn expr(&mut self, expr: &Expr) -> Result<Value> {
        let inferred = self.ty(expr)?;
        let code = match expr {
            Expr::NumberLiteral(n) => {
                return Ok(match &n.value {
                    Number::Int(i) => (
                        i.as_i64().map_or_else(
                            || format!(r#""{i}".parse::<PyInt>()?"#),
                            |v| format!("PyInt::from({v}i64)"),
                        ),
                        RustType::Int,
                    ),
                    Number::Float(f) => (float(*f), F64),
                    Number::Complex { real, imag } => (
                        format!("Complex64::new({}, {})", float(*real), float(*imag)),
                        Complex,
                    ),
                });
            }
            Expr::BooleanLiteral(b) => b.value.to_string(),
            Expr::StringLiteral(s) => format!("String::from({:?})", s.value.to_str()),
            Expr::Name(name) => {
                let (value, ty) = self.read_local(name)?;
                let code = match ty {
                    RustType::String | RustType::Int | RustType::Number => {
                        format!("{value}.clone()")
                    }
                    _ => value,
                };
                return Ok((code, ty));
            }
            Expr::Call(call) => return self.call(call),
            Expr::Attribute(attr) if matches!(attr.attr.as_str(), "real" | "imag") => {
                let value = self.numeric(&attr.value)?;
                return Ok((format!("{value}.{}()", attr.attr), RustType::Number));
            }
            Expr::Subscript(sub) if !matches!(*sub.slice, Expr::Slice(_)) => {
                let value = self.string(&sub.value)?;
                let index = self.expected(&sub.slice, RustType::Int)?;
                return Ok((
                    format!("rt::strings::index(&{value}, &{index})?"),
                    RustType::String,
                ));
            }
            Expr::UnaryOp(unary) => {
                if let Some(value) = signed_literal(expr) {
                    return Ok((format!("PyInt::from({value}i64)"), RustType::Int));
                }
                let (value, ty) = self.expr(&unary.operand)?;
                return Ok(match (unary.op, ty) {
                    (UnaryOp::Not, Bool) => (format!("(!{value})"), Bool),
                    (UnaryOp::UAdd, RustType::Int | F64 | Complex) => (value, ty),
                    (UnaryOp::USub, RustType::Int | F64 | Complex) => (format!("(-{value})"), ty),
                    (UnaryOp::UAdd | UnaryOp::USub, Bool | RustType::Number) => {
                        let method = if unary.op == UnaryOp::UAdd {
                            "positive"
                        } else {
                            "negative"
                        };
                        (
                            format!("{}.{method}()", number((value, ty))),
                            RustType::Number,
                        )
                    }
                    _ => bail!(
                        "{}: unsupported unary {}",
                        self.location(expr.start()),
                        unary.op
                    ),
                });
            }
            Expr::BinOp(binary) => {
                let left = self.expr(&binary.left)?;
                let right = self.expr(&binary.right)?;
                return self.binary(expr, left, binary.op, right);
            }
            Expr::BoolOp(boolean) => {
                let join = match boolean.op {
                    BoolOp::And => " && ",
                    BoolOp::Or => " || ",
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
        let (a, l) = self.borrowed(left)?;
        let (b, r) = self.borrowed(right)?;
        let op = op.as_str();
        if l == r {
            return Ok(format!("({a} {op} {b})"));
        }
        if l == RustType::String || r == RustType::String {
            bail!(
                "{}: unsupported comparison operands",
                self.location(cmp.start())
            );
        }
        // Mixed comparisons convert owned temporaries without moving a local.
        let owned = |expr: &Expr, code: String, ty| {
            if matches!(expr, Expr::Name(_)) && ty == RustType::Int {
                format!("{code}.clone()")
            } else {
                code
            }
        };
        Ok(format!(
            "({} {op} {})",
            number((owned(left, a, l), l)),
            number((owned(right, b, r), r))
        ))
    }

    fn call(&mut self, call: &ExprCall) -> Result<Value> {
        if !call.arguments.keywords.is_empty() {
            bail!("{}: keyword arguments", self.location(call.start()))
        }
        let args = call.arguments.args.as_ref();
        if let Expr::Attribute(attr) = call.func.as_ref()
            && attr.attr.as_str() == "conjugate"
            && args.is_empty()
        {
            let value = self.numeric(&attr.value)?;
            return Ok((format!("{value}.conjugate()"), RustType::Number));
        }
        let Expr::Name(name) = call.func.as_ref() else {
            bail!("{}: expected direct call", self.location(call.start()))
        };
        if analysis::builtin(&self.model, call, name.id.as_str()) {
            return self.builtin(call, name.id.as_str(), args);
        }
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
        Ok((format!("{}({})?", sig.id, args.join(", ")), sig.returns))
    }

    fn builtin(&mut self, call: &ExprCall, name: &str, args: &[Expr]) -> Result<Value> {
        let result = match (name, args) {
            ("len", [arg]) => {
                let s = self.string(arg)?;
                (format!("rt::strings::length(&{s})"), RustType::Int)
            }
            ("complex", []) => ("Complex64::default()".into(), Complex),
            ("complex", [arg]) => (format!("{}.complex()?", self.numeric(arg)?), Complex),
            ("complex", [a, b]) => (
                format!("{}.pair(&{})?", self.numeric(a)?, self.numeric(b)?),
                Complex,
            ),
            ("abs", [arg]) => (
                format!("{}.absolute()?", self.numeric(arg)?),
                RustType::Number,
            ),
            ("round", [arg] | [arg, _]) => {
                let n = self.numeric(arg)?;
                let digits = if let Some(d) = args.get(1) {
                    format!("Some({})", self.expected(d, RustType::Int)?)
                } else {
                    "None".into()
                };
                (format!("{n}.round({digits})?"), RustType::Number)
            }
            _ => bail!("{}: unsupported call {name}", self.location(call.start())),
        };
        Ok(result)
    }

    pub(super) fn binary(
        &self,
        expr: &Expr,
        (a, l): Value,
        op: Operator,
        (b, r): Value,
    ) -> Result<Value> {
        use Operator::{Add, Div, FloorDiv, Mod, Mult, Sub};
        if (l, r, op) == (RustType::String, RustType::String, Add) {
            return Ok((format!("({a} + &{b})"), RustType::String));
        }
        if l == RustType::String
            || r == RustType::String
            || !matches!(op, Add | Sub | Mult | Div | FloorDiv | Mod)
        {
            bail!(
                "{}: unsupported operands or operator {}",
                self.location(expr.start()),
                op.as_str()
            );
        }
        if (l, r, op) == (Complex, Complex, Mult) {
            return Ok((format!("rt::complex::multiply({a}, {b}, PYTHON)"), Complex));
        }
        if l == r && matches!(l, RustType::Int | F64 | Complex) && matches!(op, Add | Sub | Mult) {
            return Ok((format!("({a} {} {b})", op.as_str()), l));
        }
        if l == RustType::Int && r == l {
            return Ok(match op {
                Div => (format!("{a}.true_div({b})?"), F64),
                FloorDiv => (format!("{a}.divmod({b})?.0"), l),
                Mod => (format!("{a}.divmod({b})?.1"), l),
                _ => unreachable!(),
            });
        }
        let operation = match op {
            Add => "Add",
            Sub => "Sub",
            Mult => "Mul",
            Div => "Div",
            FloorDiv => "FloorDiv",
            Mod => "Mod",
            _ => unreachable!(),
        };
        let code = format!(
            "{}.binary(Op::{operation}, {}, PYTHON)?",
            number((a, l)),
            number((b, r))
        );
        Ok((code, RustType::Number))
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
    if negative && *i == Int::from(i64::MIN.unsigned_abs()) {
        return Some(i64::MIN);
    }
    i.as_i64()
        .map(|value| if negative { -value } else { value })
}
