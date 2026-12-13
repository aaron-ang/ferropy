use anyhow::{Result, bail};
use ruff_python_ast::{
    BoolOp, CmpOp, Expr, ExprAttribute, ExprCall, ExprCompare, ExprDict, ExprSubscript, Int,
    Number, Operator, UnaryOp,
};
use ruff_text_size::Ranged;

use super::{Emitter, stmt};
use crate::analysis;
use crate::rust_type::RustType::{self, Bool, Complex, Dict, F64, List, Tuple};

type Value = (String, RustType);

fn number((code, ty): Value) -> String {
    if ty == RustType::Number {
        code
    } else {
        format!("PyNumber::from({})", stmt::ungroup(&code))
    }
}

// Box a typed value for storage in a container.
pub(super) fn boxed((code, ty): Value) -> String {
    if ty == RustType::None && code == "()" {
        "Value::None".into()
    } else {
        format!("Value::from({})", stmt::ungroup(&code))
    }
}

// Unbox a container element to the type ty reports for the expression that
// reads it. ty keeps a narrowed item type even after a call or an alias
// mutates the container, so every number, including a `bool`, stays tagged.
pub(super) fn unbox(code: &str, ty: RustType) -> Value {
    let ty = if ty.is_numeric() {
        RustType::Number
    } else {
        ty
    };
    let method = match ty {
        RustType::Number => "number",
        RustType::String => "string",
        List => "list",
        Dict => "dict",
        Tuple => "tuple",
        RustType::None => "unit",
        Bool | RustType::Int | F64 | Complex => unreachable!("numbers stay tagged"),
    };
    (format!("{code}.{method}()?"), ty)
}

// Report whether `CPython` folds `expr` into a constant at compile time.
fn folds(expr: &Expr) -> bool {
    match expr {
        Expr::NumberLiteral(_) | Expr::BooleanLiteral(_) => true,
        Expr::UnaryOp(unary) => {
            matches!(unary.op, UnaryOp::UAdd | UnaryOp::USub) && folds(&unary.operand)
        }
        Expr::BinOp(binary) => folds(&binary.left) && folds(&binary.right),
        _ => false,
    }
}

// Report whether a folded expression can produce NaN, which only float
// arithmetic does. A NaN constant needs its own identity.
fn may_be_nan(expr: &Expr) -> bool {
    fn inexact(expr: &Expr) -> bool {
        match expr {
            Expr::NumberLiteral(n) => !matches!(n.value, Number::Int(_)),
            Expr::UnaryOp(unary) => inexact(&unary.operand),
            Expr::BinOp(binary) => inexact(&binary.left) || inexact(&binary.right),
            _ => false,
        }
    }
    match expr {
        Expr::UnaryOp(unary) => may_be_nan(&unary.operand),
        Expr::BinOp(_) => inexact(expr),
        _ => false,
    }
}

fn literal(number: &Number) -> Value {
    match number {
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
        if analysis::unreachable(&self.model, expr.range()) {
            return Ok("unreachable!()".into());
        }
        let (value, ty) = self.expr(expr)?;
        match (ty, target) {
            _ if ty == target => Ok(value),
            (_, RustType::Number) if ty.is_numeric() => Ok(number((value, ty))),
            (Bool | RustType::Number, RustType::Int) => {
                Ok(format!("{}.integer()?", number((value, ty))))
            }
            // A tagged number in a condition follows Python truthiness.
            (RustType::Number, Bool) => Ok(format!("{value}.truth()")),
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

    pub(super) fn boxed(&mut self, expr: &Expr) -> Result<String> {
        Ok(boxed(self.expr(expr)?))
    }

    // An index borrows an int local instead of cloning it.
    fn index(&mut self, expr: &Expr) -> Result<String> {
        if let Expr::Name(name) = expr {
            let (value, ty) = self.read_local(name)?;
            if ty == RustType::Int {
                return Ok(format!("&{value}"));
            }
        }
        Ok(format!("&{}", self.expected(expr, RustType::Int)?))
    }

    // Evaluate the container, then the key, as Python does.
    pub(super) fn subscript(&mut self, sub: &ExprSubscript) -> Result<(String, RustType, String)> {
        if matches!(*sub.slice, Expr::Slice(_)) {
            bail!("{}: slicing is unsupported", self.location(sub.start()));
        }
        let (container, ty) = self.borrowed(&sub.value)?;
        let key = match ty {
            RustType::String | List | Tuple => self.index(&sub.slice)?,
            Dict => self.boxed(&sub.slice)?,
            _ => bail!(
                "{}: unsupported subscript of {}",
                self.location(sub.start()),
                ty.as_rust()
            ),
        };
        Ok((container, ty, key))
    }

    pub(super) fn expr(&mut self, expr: &Expr) -> Result<Value> {
        if !self.folding && matches!(expr, Expr::UnaryOp(_) | Expr::BinOp(_)) && folds(expr) {
            return self.constant(expr);
        }
        let inferred = self.ty(expr)?;
        let code = match expr {
            Expr::NumberLiteral(n) => return Ok(literal(&n.value)),
            Expr::BooleanLiteral(b) => b.value.to_string(),
            Expr::StringLiteral(s) => format!("String::from({:?})", s.value.to_str()),
            Expr::NoneLiteral(_) => "()".into(),
            Expr::List(list) => format!("PyList::new(vec![{}])", self.elements(&list.elts)?),
            Expr::Tuple(tuple) => format!("PyTuple::new(vec![{}])", self.elements(&tuple.elts)?),
            Expr::Dict(dict) => self.dict(dict)?,
            Expr::Name(name) => {
                let (value, ty) = self.read_local(name)?;
                // Cloning a list or dict handle aliases it, as Python binding does.
                let code = match ty {
                    Bool | F64 | Complex | RustType::None => value,
                    _ => format!("{value}.clone()"),
                };
                return Ok((code, ty));
            }
            Expr::Call(call) => return self.call(call, inferred),
            Expr::Attribute(attr) if matches!(attr.attr.as_str(), "real" | "imag") => {
                let value = self.numeric(&attr.value)?;
                return Ok((format!("{value}.{}()", attr.attr), RustType::Number));
            }
            Expr::Subscript(sub) => {
                let (container, ty, key) = self.subscript(sub)?;
                return Ok(if ty == RustType::String {
                    (
                        format!("rt::strings::index(&{container}, {key})?"),
                        RustType::String,
                    )
                } else {
                    unbox(&format!("{container}.get({key})?"), inferred)
                });
            }
            Expr::UnaryOp(unary) => {
                if let Some(value) = signed_literal(expr) {
                    return Ok((format!("PyInt::from({value}i64)"), RustType::Int));
                }
                let (value, ty) = self.expr(&unary.operand)?;
                return Ok(match (unary.op, ty) {
                    (UnaryOp::Not, Bool) => (format!("(!{value})"), Bool),
                    (UnaryOp::Not, RustType::Number) => (format!("(!{value}.truth())"), Bool),
                    (UnaryOp::UAdd, RustType::Int | F64 | Complex) => (value, ty),
                    (UnaryOp::USub, RustType::Int) => (format!("(-{value})"), ty),
                    (UnaryOp::USub, F64 | Complex) => (self.fresh(&format!("-{value}")), ty),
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
            // Python returns an operand, so only `bool` operands keep its value.
            Expr::BoolOp(boolean) if inferred == Bool => {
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

    // `CPython` evaluates a folded expression once at compile time, so every
    // evaluation of its site yields the same object.
    fn constant(&mut self, expr: &Expr) -> Result<Value> {
        self.folding = true;
        let result = self.expr(expr);
        self.folding = false;
        let (code, ty) = result?;
        Ok(if may_be_nan(expr) {
            let site = expr.start().to_u32();
            (
                format!("rt::constant({}, {site})", stmt::ungroup(&code)),
                ty,
            )
        } else {
            (code, ty)
        })
    }

    // Python evaluates each key before its value.
    fn dict(&mut self, dict: &ExprDict) -> Result<String> {
        if dict.items.is_empty() {
            return Ok("PyDict::new()".into());
        }
        let mut pairs = Vec::new();
        for item in &dict.items {
            let Some(key) = &item.key else {
                bail!(
                    "{}: dict unpacking is unsupported",
                    self.location(dict.start())
                )
            };
            let key = self.boxed(key)?;
            pairs.push(format!("({key}, {})", self.boxed(&item.value)?));
        }
        Ok(format!("PyDict::from_pairs(vec![{}])?", pairs.join(", ")))
    }

    fn elements(&mut self, elements: &[Expr]) -> Result<String> {
        let mut values = Vec::new();
        for element in elements {
            if element.is_starred_expr() {
                bail!(
                    "{}: unpacking is unsupported",
                    self.location(element.start())
                );
            }
            values.push(self.boxed(element)?);
        }
        Ok(values.join(", "))
    }

    fn comparison(&mut self, cmp: &ExprCompare) -> Result<String> {
        let ([op], [left, right]) = (cmp.ops.as_ref(), cmp.operands.as_ref()) else {
            bail!(
                "{}: chained comparisons are unsupported",
                self.location(cmp.start())
            )
        };
        if matches!(op, CmpOp::In | CmpOp::NotIn) {
            let test = self.membership(cmp, left, right)?;
            return Ok(if *op == CmpOp::In {
                test
            } else {
                format!("(!{test})")
            });
        }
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
        let ordering = !matches!(op, CmpOp::Eq | CmpOp::NotEq);
        let (a, l) = self.borrowed(left)?;
        let (b, r) = self.borrowed(right)?;
        if l == r && !ordering && matches!(l, List | Dict | Tuple) {
            let test = format!("{a}.equals(&{b})?");
            return Ok(if *op == CmpOp::Eq {
                test
            } else {
                format!("(!{test})")
            });
        }
        let op = op.as_str();
        if l == r && !(ordering && matches!(l, List | Dict | Tuple | RustType::None)) {
            return Ok(format!("({a} {op} {b})"));
        }
        if !l.is_numeric() || !r.is_numeric() {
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

    // Python evaluates the needle before the container.
    fn membership(&mut self, cmp: &ExprCompare, left: &Expr, right: &Expr) -> Result<String> {
        let haystack = self.ty(right)?;
        if haystack == RustType::String {
            let needle = self.string(left)?;
            let haystack = self.string(right)?;
            return Ok(format!("rt::strings::contains(&{needle}, &{haystack})"));
        }
        if !matches!(haystack, List | Dict | Tuple) {
            bail!(
                "{}: unsupported membership test",
                self.location(cmp.start())
            );
        }
        let needle = self.boxed(left)?;
        // Reading a local has no side effects, so it can follow the needle directly.
        if let Expr::Name(name) = right {
            let (haystack, _) = self.read_local(name)?;
            return Ok(format!("{haystack}.contains(&{needle})?"));
        }
        let (haystack, _) = self.expr(right)?;
        Ok(format!(
            "({{ let needle = {needle}; {haystack}.contains(&needle)? }})"
        ))
    }

    fn call(&mut self, call: &ExprCall, inferred: RustType) -> Result<Value> {
        if !call.arguments.keywords.is_empty() {
            bail!("{}: keyword arguments", self.location(call.start()))
        }
        let args = call.arguments.args.as_ref();
        if let Expr::Attribute(attr) = call.func.as_ref() {
            return self.method(attr, args, inferred);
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

    fn method(&mut self, attr: &ExprAttribute, args: &[Expr], inferred: RustType) -> Result<Value> {
        let receiver = self.ty(&attr.value)?;
        let name = attr.attr.as_str();
        if receiver.is_numeric() && name == "conjugate" && args.is_empty() {
            let value = self.numeric(&attr.value)?;
            return Ok((format!("{value}.conjugate()"), RustType::Number));
        }
        // Methods borrow the receiver, so a local is used without cloning.
        let (value, _) = self.borrowed(&attr.value)?;
        let code = match (receiver, name, args) {
            (List, "append", [item]) => {
                let item = self.boxed(item)?;
                return Ok((format!("{value}.append({item})"), RustType::None));
            }
            (List, "pop", []) => format!("{value}.pop(None)?"),
            (List, "pop", [index]) => format!("{value}.pop(Some({}))?", self.index(index)?),
            (Dict, "get", [key, default]) => {
                let key = self.boxed(key)?;
                format!("{value}.get_or({key}, {})?", self.boxed(default)?)
            }
            (RustType::String, "split", []) => {
                return Ok((format!("rt::strings::split(&{value}, None)?"), List));
            }
            (RustType::String, "split", [separator]) => {
                let separator = self.string(separator)?;
                return Ok((
                    format!("rt::strings::split(&{value}, Some(&{separator}))?"),
                    List,
                ));
            }
            _ => bail!("{}: unsupported method {name}", self.location(attr.start())),
        };
        Ok(unbox(&code, inferred))
    }

    fn builtin(&mut self, call: &ExprCall, name: &str, args: &[Expr]) -> Result<Value> {
        let result = match (name, args) {
            ("len", [arg]) => {
                let (value, ty) = self.borrowed(arg)?;
                let code = match ty {
                    RustType::String => format!("rt::strings::length(&{value})"),
                    List | Dict | Tuple => format!("{value}.length()"),
                    _ => bail!("{}: unsupported len argument", self.location(arg.start())),
                };
                (code, RustType::Int)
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

    // Mark a native float or complex result as a new object, as `CPython`
    // allocates one, unless the expression is a folded constant.
    fn fresh(&self, code: &str) -> String {
        if self.folding {
            format!("({code})")
        } else {
            format!("rt::fresh({code})")
        }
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
            let code = format!("{a} {} {b}", op.as_str());
            return Ok(if l == RustType::Int {
                (format!("({code})"), l)
            } else {
                (self.fresh(&code), l)
            });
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
