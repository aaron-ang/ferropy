use anyhow::{Result, anyhow, bail};
use ruff_python_ast::{
    BoolOp, CmpOp, Expr, ExprAttribute, ExprCall, ExprCompare, ExprDict, ExprSubscript, Int,
    Number, Operator, UnaryOp,
};
use ruff_text_size::Ranged;

use super::{Emitter, Signature, Unsupported, scope::Access, stmt};
use crate::rust_type::RustType::{self, Bool, Complex, Dict, F64, List, Tuple};
use crate::{analysis, syntax};

type Typed = (String, RustType);

fn number((code, ty): Typed) -> String {
    if ty == RustType::Number {
        code
    } else {
        format!("PyNumber::from({})", stmt::ungroup(&code))
    }
}

// Box a typed value for storage in a container.
pub(super) fn boxed((code, ty): Typed) -> String {
    match ty {
        RustType::Value => code,
        RustType::None if code == "()" => "Value::None".into(),
        _ => format!("Value::from({})", stmt::ungroup(&code)),
    }
}

// Unbox a tagged value to the type ty reports for the expression that reads
// it. ty keeps a narrowed item type even after a call or an alias mutates the
// container, so the accessors check it, and every number, including a
// `bool`, stays tagged.
pub(super) fn unbox(code: &str, ty: RustType) -> Typed {
    // Name the accessor for one representation.
    let accessor = |ty: RustType| match ty {
        Bool | RustType::Int | F64 | Complex | RustType::Number => ("number", RustType::Number),
        RustType::String => ("string", ty),
        List => ("list", ty),
        Dict => ("dict", ty),
        Tuple => ("tuple", ty),
        RustType::None => ("unit", ty),
        RustType::Optional(_) | RustType::Value => unreachable!("unions have no accessor"),
    };
    match ty {
        RustType::Value => (code.to_owned(), ty),
        RustType::Optional(inner) => {
            let (method, inner) = accessor(*inner);
            (
                format!("{code}.optional(Value::{method})?"),
                inner.optional(),
            )
        }
        _ => {
            let (method, ty) = accessor(ty);
            (format!("{code}.{method}()?"), ty)
        }
    }
}

// Convert a value to a representation that holds it, or return `None` when
// the emitter has no conversion.
pub(super) fn convert((code, ty): Typed, target: RustType) -> Option<String> {
    Some(match (ty, target) {
        _ if ty == target => code,
        (_, RustType::Number) if ty.is_numeric() => number((code, ty)),
        (Bool | RustType::Number, RustType::Int) => {
            format!("{}.integer()?", number((code, ty)))
        }
        // A tagged number that ty proves is a `bool`.
        (RustType::Number, Bool) => format!("{code}.truth()"),
        (_, RustType::Value) => boxed((code, ty)),
        (RustType::Value, _) => {
            let unboxed = unbox(&code, target);
            convert(unboxed, target)?
        }
        (RustType::None, RustType::Optional(_)) => discard(&code, "None"),
        (RustType::Optional(inner), RustType::Optional(RustType::Number)) if inner.is_numeric() => {
            format!("{code}.map(PyNumber::from)")
        }
        // An unboxed optional `bool` stays tagged until ty's type needs it.
        (RustType::Optional(RustType::Number), RustType::Optional(Bool)) => {
            format!("{code}.map(|v| v.truth())")
        }
        (RustType::Optional(_), _) => return None,
        (_, RustType::Optional(inner)) => {
            format!("Some({})", stmt::ungroup(&convert((code, ty), *inner)?))
        }
        _ => return None,
    })
}

// Report whether the emitter translates `left op right` for these operand
// types. Strings only concatenate, and other operations need numbers.
fn supports_binary(left: RustType, op: Operator, right: RustType) -> bool {
    if left == RustType::String && right == RustType::String {
        return op == Operator::Add;
    }
    syntax::arithmetic(op) && left.is_numeric() && right.is_numeric()
}

// Report whether the emitter translates an equality or ordering comparison
// between operands of these types. Unions only test equality.
fn supports_comparison(op: CmpOp, left: RustType, right: RustType) -> bool {
    let union = |ty| matches!(ty, RustType::Optional(_) | RustType::Value);
    let numeric = left.is_numeric() && right.is_numeric();
    if matches!(op, CmpOp::Eq | CmpOp::NotEq) {
        return union(left) || union(right) || left == right || numeric;
    }
    let ordered = !matches!(left, List | Dict | Tuple | RustType::None) && !union(left);
    (left == right && ordered) || numeric
}

// Evaluate `code` for its side effects, then produce `value`.
pub(super) fn discard(code: &str, value: &str) -> String {
    if code == "()" {
        value.to_owned()
    } else {
        format!("{{ {code}; {value} }}")
    }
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

fn literal(number: &Number) -> Typed {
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

impl Emitter<'_, '_> {
    pub(super) fn expected(&mut self, expr: &Expr, target: RustType) -> Result<String> {
        if analysis::unreachable(&self.model, expr.range()) {
            return Ok("unreachable!()".into());
        }
        let (value, ty) = self.expr(expr)?;
        convert((value, ty), target).ok_or_else(|| {
            anyhow!(
                "{}: expected {target}, got {ty}",
                self.location(expr.start())
            )
        })
    }

    // Test a value with Python truthiness.
    pub(super) fn truth(&mut self, expr: &Expr) -> Result<String> {
        if analysis::unreachable(&self.model, expr.range()) {
            return Ok("unreachable!()".into());
        }
        if self.ty(expr)? == RustType::Value {
            return Ok(format!("{}.truth()", self.borrowed(expr)?.0));
        }
        let (code, ty) = self.expr(expr)?;
        Ok(match ty {
            Bool => code,
            _ if ty.is_numeric() => format!("{}.truth()", number((code, ty))),
            _ => format!("{}.truth()", boxed((code, ty))),
        })
    }

    // Produce a tagged value for a runtime test, borrowing a tagged local.
    fn tagged(&mut self, expr: &Expr) -> Result<String> {
        if let Expr::Name(name) = expr
            && let Some((place, RustType::Value)) = self.stored(name)
        {
            return Ok(place);
        }
        if self.ty(expr)? == RustType::Value {
            Ok(self.borrowed(expr)?.0)
        } else {
            self.boxed(expr)
        }
    }

    fn numeric(&mut self, expr: &Expr) -> Result<String> {
        self.expected(expr, RustType::Number)
    }

    // Formatting and string helpers borrow their inputs, so local names can
    // be used directly even for non-Copy values.
    pub(super) fn borrowed(&mut self, expr: &Expr) -> Result<Typed> {
        if let Expr::Name(name) = expr {
            self.read(name, false)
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
            let (value, ty) = self.read(name, false)?;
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
                ty
            ),
        };
        Ok((container, ty, key))
    }

    pub(super) fn expr(&mut self, expr: &Expr) -> Result<Typed> {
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
            // Cloning a list or dict handle aliases it, as Python binding does.
            Expr::Name(name) => return self.read(name, true),
            Expr::Call(call) => return self.call(call, inferred),
            Expr::Attribute(attr) => return self.attribute(attr, inferred),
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
            Expr::UnaryOp(unary) if unary.op == UnaryOp::Not => {
                format!("(!{})", self.truth(&unary.operand)?)
            }
            Expr::UnaryOp(unary) => {
                if let Some(value) = signed_literal(expr) {
                    return Ok((format!("PyInt::from({value}i64)"), RustType::Int));
                }
                let (value, ty) = self.expr(&unary.operand)?;
                return Ok(match (unary.op, ty) {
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
                return self.binary([&binary.left, &binary.right], left, binary.op, right);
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
                    .map(|v| self.truth(v))
                    .collect::<Result<Vec<_>>>()?;
                format!("({})", values.join(join))
            }
            Expr::BoolOp(boolean) => {
                let op = match boolean.op {
                    BoolOp::And => "and",
                    BoolOp::Or => "or",
                };
                return Err(Unsupported::error(
                    expr,
                    "unsupported-operation",
                    format!(
                        "`{op}` with a result of type `{}` instead of `bool`",
                        self.python_type(expr)
                    ),
                    false,
                ));
            }
            Expr::Compare(cmp) => self.comparison(cmp)?,
            _ => bail!("{}: unsupported expression", self.location(expr.start())),
        };
        Ok((code, inferred))
    }

    // Read a first-party module's attribute, or a number's `real` or `imag`.
    fn attribute(&mut self, attr: &ExprAttribute, inferred: RustType) -> Result<Typed> {
        if let Some(module) = self.program.module_of(self.module, &attr.value) {
            let name = attr.attr.as_str();
            return Ok(self.read_global(module, name, inferred, Access::Attribute));
        }
        if !matches!(attr.attr.as_str(), "real" | "imag") {
            bail!("{}: unsupported expression", self.location(attr.start()));
        }
        let value = self.numeric(&attr.value)?;
        Ok((format!("{value}.{}()", attr.attr), RustType::Number))
    }

    // `CPython` evaluates a folded expression once at compile time, so every
    // evaluation of its site yields the same object.
    fn constant(&mut self, expr: &Expr) -> Result<Typed> {
        self.folding = true;
        let result = self.expr(expr);
        self.folding = false;
        let (code, ty) = result?;
        Ok(if may_be_nan(expr) {
            let site = self.site + expr.start().to_u32();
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
        if matches!(op, CmpOp::Is | CmpOp::IsNot) {
            let test = self.is_none(cmp, left, right)?;
            return Ok(if *op == CmpOp::Is {
                test
            } else {
                format!("(!{test})")
            });
        }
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
        let union = |ty| matches!(ty, RustType::Optional(_) | RustType::Value);
        if !ordering && (union(self.ty(left)?) || union(self.ty(right)?)) {
            let a = self.tagged(left)?;
            let b = self.tagged(right)?;
            let test = format!("{a}.equals(&{b})?");
            return Ok(if *op == CmpOp::Eq {
                test
            } else {
                format!("(!{test})")
            });
        }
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
        if !supports_comparison(*op, l, r) {
            // Ordering containers is planned.
            let planned = ordering && [l, r].iter().any(|ty| matches!(ty, List | Dict | Tuple));
            return Err(Unsupported::error(
                cmp,
                "unsupported-operation",
                format!(
                    "comparing `{}` with `{}` using `{}`",
                    self.python_type(left),
                    self.python_type(right),
                    op.as_str()
                ),
                planned,
            ));
        }
        let op = op.as_str();
        if l == r && !(ordering && matches!(l, List | Dict | Tuple | RustType::None)) {
            return Ok(format!("({a} {op} {b})"));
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

    // Identity between objects other than `None` waits for classes.
    fn is_none(&mut self, cmp: &ExprCompare, left: &Expr, right: &Expr) -> Result<String> {
        let ((operand, Expr::NoneLiteral(_)) | (Expr::NoneLiteral(_), operand)) = (left, right)
        else {
            bail!(
                "{}: identity is only supported with None",
                self.location(cmp.start())
            )
        };
        if let Expr::Name(name) = operand
            && let Some((place, RustType::Optional(_) | RustType::Value)) = self.stored(name)
        {
            return Ok(format!("{place}.is_none()"));
        }
        let (code, ty) = self.borrowed(operand)?;
        Ok(match ty {
            RustType::Optional(_) | RustType::Value => format!("{code}.is_none()"),
            RustType::None => discard(&code, "true"),
            // Reading a local has no effect; a global read can raise.
            _ if matches!(operand, Expr::Name(name) if self.stored(name).is_some()) => {
                "false".into()
            }
            _ => format!("{{ {code}; false }}"),
        })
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
        // Reading a local in place has no side effects, so it can follow the
        // needle directly. Unwrapping or unboxing it can fail, so it cannot.
        if let Expr::Name(name) = right {
            let (haystack, _) = self.read(name, false)?;
            if self
                .stored(name)
                .is_some_and(|(place, _)| place == haystack)
            {
                return Ok(format!("{haystack}.contains(&{needle})?"));
            }
        }
        let (haystack, _) = self.expr(right)?;
        Ok(format!(
            "({{ let needle = {needle}; {haystack}.contains(&needle)? }})"
        ))
    }

    fn call(&mut self, call: &ExprCall, inferred: RustType) -> Result<Typed> {
        if !call.arguments.keywords.is_empty() {
            bail!("{}: keyword arguments", self.location(call.start()))
        }
        let args = call.arguments.args.as_ref();
        if let Expr::Attribute(attr) = call.func.as_ref() {
            if let Some(module) = self.program.module_of(self.module, &attr.value) {
                let found = self
                    .program
                    .function(module, &attr.attr)
                    .and_then(|(source, def)| {
                        let sig = self.shared.signatures[source].get(def.name.as_str())?;
                        Some((source, sig.clone()))
                    });
                let Some((source, mut sig)) = found else {
                    return Err(Unsupported::error(
                        call,
                        "unsupported-operation",
                        format!("calling `{}`, which is not a function", attr.attr),
                        false,
                    ));
                };
                if source != self.module {
                    sig.id = format!("crate::m{source}::{}", sig.id);
                }
                return self.invoke(call, &sig, &attr.attr);
            }
            return self.method(attr, args, inferred);
        }
        let Expr::Name(name) = call.func.as_ref() else {
            bail!("{}: expected direct call", self.location(call.start()))
        };
        if analysis::builtin(&self.model, &call.func, name.id.as_str()) {
            return self.builtin(call, name.id.as_str(), args);
        }
        let Some(sig) = self.functions.get(name.id.as_str()).cloned() else {
            return Err(Unsupported::error(
                call,
                "unsupported-operation",
                format!("calling `{}`, which this module does not define", name.id),
                false,
            ));
        };
        if self.locals.contains_key(name.id.as_str()) {
            return Err(Unsupported::error(
                call,
                "unsupported-operation",
                format!("calling `{}` where a local variable shadows it", name.id),
                false,
            ));
        }
        self.invoke(call, &sig, &name.id)
    }

    // Call a first-party function, filling in defaults for missing arguments.
    fn invoke(&mut self, call: &ExprCall, sig: &Signature, name: &str) -> Result<Typed> {
        let args = call.arguments.args.as_ref();
        let given = args.len();
        if given > sig.params.len() || sig.defaults[given..].iter().any(Option::is_none) {
            bail!("{}: invalid call to {name}", self.location(call.start()));
        }
        let mut args = args
            .iter()
            .zip(&sig.params)
            .map(|(arg, ty)| self.expected(arg, *ty))
            .collect::<Result<Vec<_>>>()?;
        args.extend(sig.defaults[given..].iter().flatten().cloned());
        Ok((format!("{}({})?", sig.id, args.join(", ")), sig.returns))
    }

    fn method(&mut self, attr: &ExprAttribute, args: &[Expr], inferred: RustType) -> Result<Typed> {
        let receiver = self.ty(attr.value.as_ref())?;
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
            (Dict, "get", [key]) => format!("{value}.get_or({}, Value::None)?", self.boxed(key)?),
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
            (Dict, "keys" | "values" | "items", []) => {
                return Err(Unsupported::error(
                    attr,
                    "unsupported-operation",
                    format!("`dict.{name}()` outside a `for` loop iterable"),
                    false,
                ));
            }
            _ => {
                return Err(Unsupported::error(
                    attr,
                    "unsupported-operation",
                    format!("method `{name}` of `{}`", self.python_type(&attr.value)),
                    false,
                ));
            }
        };
        Ok(unbox(&code, inferred))
    }

    fn builtin(&mut self, call: &ExprCall, name: &str, args: &[Expr]) -> Result<Typed> {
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
            ("isinstance", [value, classes]) => {
                let value = self.tagged(value)?;
                let classes = self.classes(classes)?;
                (format!("{value}.is_instance(&[{classes}])"), Bool)
            }
            ("repr", [arg]) => (format!("{}.repr()?", self.tagged(arg)?), RustType::String),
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
            ("print", _) => {
                return Err(Unsupported::error(
                    call,
                    "unsupported-operation",
                    "`print` as a value",
                    false,
                ));
            }
            _ => {
                return Err(Unsupported::error(
                    call,
                    "unsupported-operation",
                    format!("builtin `{name}`"),
                    true,
                ));
            }
        };
        Ok(result)
    }

    // Resolve the builtin classes an `isinstance` call tests.
    fn classes(&self, expr: &Expr) -> Result<String> {
        let names = match expr {
            Expr::Tuple(tuple) => tuple.elts.iter().collect(),
            _ => vec![expr],
        };
        let mut classes = Vec::new();
        for name in names {
            let Some(class) = analysis::builtin_class(&self.model, name) else {
                bail!(
                    "{}: isinstance needs builtin classes",
                    self.location(name.start())
                );
            };
            classes.push(format!("rt::Class::{class}"));
        }
        Ok(classes.join(", "))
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

    // Apply an arithmetic operator to typed operands, which `operands` read.
    pub(super) fn binary(
        &self,
        operands: [&Expr; 2],
        (a, l): Typed,
        op: Operator,
        (b, r): Typed,
    ) -> Result<Typed> {
        use Operator::{Add, Div, FloorDiv, Mod, Mult, Sub};
        if (l, r, op) == (RustType::String, RustType::String, Add) {
            return Ok((format!("({a} + &{b})"), RustType::String));
        }
        if !syntax::arithmetic(op) {
            bail!(
                "{}: unsupported operator {}",
                self.location(operands[0].start()),
                op.as_str()
            );
        }
        if !supports_binary(l, op, r) {
            // Repeating a list is planned.
            let planned = op == Mult && (l == List || r == List);
            let range = operands[0].range().cover(operands[1].range());
            return Err(Unsupported::error(
                &range,
                "unsupported-operation",
                format!(
                    "`{}` between `{}` and `{}`",
                    op.as_str(),
                    self.python_type(operands[0]),
                    self.python_type(operands[1])
                ),
                planned,
            ));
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
