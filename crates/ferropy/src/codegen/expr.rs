use anyhow::{Result, anyhow, bail};
use proc_macro2::{Delimiter, Literal, TokenStream, TokenTree};
use quote::{format_ident, quote};
use ruff_python_ast::{
    BoolOp, CmpOp, Expr, ExprAttribute, ExprCall, ExprCompare, ExprDict, ExprSubscript,
    ExprUnaryOp, Int, Number, Operator, UnaryOp,
};
use ruff_text_size::{Ranged, TextSize};

use super::{Emitter, Signature, Unsupported, imports, scope::Access, stmt};
use crate::program::Binding;
use crate::rust_type::RustType::{self, Bool, Complex, Dict, F64, List, Tuple};
use crate::{analysis, syntax};

// Emitted code for a value and the representation it has.
pub(super) type Typed = (TokenStream, RustType);

fn number((code, ty): Typed) -> TokenStream {
    if ty == RustType::Number {
        code
    } else {
        let code = stmt::ungroup(code);
        quote!(PyNumber::from(#code))
    }
}

// Box a typed value for storage in a container.
pub(super) fn boxed((code, ty): Typed) -> TokenStream {
    match ty {
        RustType::Value => code,
        RustType::None if is_unit(&code) => quote!(Value::None),
        _ => {
            let code = stmt::ungroup(code);
            quote!(Value::from(#code))
        }
    }
}

// Convert a value to something that displays as Python's `str` does. Only
// a `str` stays borrowed: every other kind is converted or copied, so the
// text cannot change after this expression runs. Python limits integer text
// to 4300 digits, also inside containers.
pub(super) fn displayed((value, ty): Typed) -> TokenStream {
    match ty {
        Bool | F64 | Complex => {
            let value = stmt::ungroup(value);
            quote!(PyNumber::from(#value))
        }
        RustType::Int | RustType::Number => quote!(#value.to_str()?),
        List | Dict | Tuple | RustType::Value => quote!(#value.to_str(PYTHON)?),
        RustType::None | RustType::Optional(_) => {
            let value = boxed((value, ty));
            quote!(#value.to_str(PYTHON)?)
        }
        RustType::String => value,
    }
}

// Report whether `code` is the unit value `()`, which has no effects.
fn is_unit(code: &TokenStream) -> bool {
    let mut trees = code.clone().into_iter();
    matches!(
        (trees.next(), trees.next()),
        (Some(TokenTree::Group(group)), None)
            if group.delimiter() == Delimiter::Parenthesis && group.stream().is_empty()
    )
}

// Unbox a tagged value to the type ty reports for the expression that reads
// it. ty keeps a narrowed item type even after a call or an alias mutates the
// container, so the accessors check it, and every number, including a
// `bool`, stays tagged.
pub(super) fn unbox(code: TokenStream, ty: RustType) -> Typed {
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
        RustType::Value => (code, ty),
        RustType::Optional(inner) => {
            let (method, inner) = accessor(*inner);
            let method = format_ident!("{method}");
            (quote!(#code.optional(Value::#method)?), inner.optional())
        }
        _ => {
            let (method, ty) = accessor(ty);
            let method = format_ident!("{method}");
            (quote!(#code.#method()?), ty)
        }
    }
}

// Convert a value to a representation that holds it, or return `None` when
// the emitter has no conversion.
pub(super) fn convert((code, ty): Typed, target: RustType) -> Option<TokenStream> {
    Some(match (ty, target) {
        _ if ty == target => code,
        (_, RustType::Number) if ty.is_numeric() => number((code, ty)),
        (Bool | RustType::Number, RustType::Int) => {
            let number = number((code, ty));
            quote!(#number.integer()?)
        }
        // A tagged number that ty proves is a `bool`.
        (RustType::Number, Bool) => quote!(#code.truth()),
        (_, RustType::Value) => boxed((code, ty)),
        (RustType::Value, _) => {
            let unboxed = unbox(code, target);
            convert(unboxed, target)?
        }
        (RustType::None, RustType::Optional(_)) => discard(&code, quote!(None)),
        (RustType::Optional(inner), RustType::Optional(RustType::Number)) if inner.is_numeric() => {
            quote!(#code.map(PyNumber::from))
        }
        // An unboxed optional `bool` stays tagged until ty's type needs it.
        (RustType::Optional(RustType::Number), RustType::Optional(Bool)) => {
            quote!(#code.map(|v| v.truth()))
        }
        (RustType::Optional(_), _) => return None,
        (_, RustType::Optional(inner)) => {
            let value = stmt::ungroup(convert((code, ty), *inner)?);
            quote!(Some(#value))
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
pub(super) fn discard(code: &TokenStream, value: TokenStream) -> TokenStream {
    if is_unit(code) {
        value
    } else {
        quote!({ #code; #value })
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
                || {
                    let digits = i.to_string();
                    quote!(#digits.parse::<PyInt>()?)
                },
                |v| quote!(PyInt::from(#v)),
            ),
            RustType::Int,
        ),
        Number::Float(f) => (float(*f), F64),
        Number::Complex { real, imag } => {
            let (real, imag) = (float(*real), float(*imag));
            (quote!(Complex64::new(#real, #imag)), Complex)
        }
    }
}

// Python float literals are never negative or NaN.
pub(super) fn float(n: f64) -> TokenStream {
    if n.is_infinite() {
        quote!(f64::INFINITY)
    } else {
        let literal = format!("{n:?}f64")
            .parse::<Literal>()
            .expect("a finite float's debug text is a Rust literal");
        quote!(#literal)
    }
}

// Spell an arithmetic operator that Rust shares with Python.
fn operator(op: Operator) -> TokenStream {
    match op {
        Operator::Add => quote!(+),
        Operator::Sub => quote!(-),
        Operator::Mult => quote!(*),
        _ => unreachable!("only `+`, `-` and `*` map to Rust operators"),
    }
}

// Spell an equality or ordering comparison.
fn comparator(op: CmpOp) -> TokenStream {
    match op {
        CmpOp::Eq => quote!(==),
        CmpOp::NotEq => quote!(!=),
        CmpOp::Lt => quote!(<),
        CmpOp::LtE => quote!(<=),
        CmpOp::Gt => quote!(>),
        CmpOp::GtE => quote!(>=),
        _ => unreachable!("only equality and ordering map to Rust operators"),
    }
}

impl Emitter<'_, '_> {
    pub(super) fn expected(&mut self, expr: &Expr, target: RustType) -> Result<TokenStream> {
        if analysis::unreachable(&self.model, expr.range()) {
            return Ok(quote!(unreachable!()));
        }
        let value = self.expr(expr)?;
        self.converted(value, target, expr.start())
    }

    // Convert a value that ty proves fits `target`, reporting a mismatch at
    // `at`.
    pub(super) fn converted(
        &self,
        value: Typed,
        target: RustType,
        at: TextSize,
    ) -> Result<TokenStream> {
        let found = value.1;
        convert(value, target)
            .ok_or_else(|| anyhow!("{}: expected {target}, got {found}", self.location(at)))
    }

    // Test a value with Python truthiness.
    pub(super) fn truth(&mut self, expr: &Expr) -> Result<TokenStream> {
        if analysis::unreachable(&self.model, expr.range()) {
            return Ok(quote!(unreachable!()));
        }
        if self.ty(expr)? == RustType::Value {
            let value = self.borrowed(expr)?.0;
            return Ok(quote!(#value.truth()));
        }
        let (code, ty) = self.expr(expr)?;
        Ok(match ty {
            Bool => code,
            _ if ty.is_numeric() => {
                let number = number((code, ty));
                quote!(#number.truth())
            }
            _ => {
                let value = boxed((code, ty));
                quote!(#value.truth())
            }
        })
    }

    // Produce a tagged value for a runtime test, borrowing a tagged local.
    fn tagged(&mut self, expr: &Expr) -> Result<TokenStream> {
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

    fn numeric(&mut self, expr: &Expr) -> Result<TokenStream> {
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

    fn string(&mut self, expr: &Expr) -> Result<TokenStream> {
        let (value, ty) = self.borrowed(expr)?;
        if ty != RustType::String {
            bail!("{}: expected a string", self.location(expr.start()));
        }
        Ok(value)
    }

    // Produce a `&str` for a `str` operand. A literal needs no `String`.
    pub(super) fn text(&mut self, expr: &Expr) -> Result<TokenStream> {
        if let Expr::StringLiteral(literal) = expr {
            let value = literal.value.to_str();
            return Ok(quote!(#value));
        }
        let value = self.string(expr)?;
        Ok(quote!(&#value))
    }

    pub(super) fn boxed(&mut self, expr: &Expr) -> Result<TokenStream> {
        Ok(boxed(self.expr(expr)?))
    }

    // An index borrows an int local instead of cloning it.
    fn index(&mut self, expr: &Expr) -> Result<TokenStream> {
        if let Expr::Name(name) = expr {
            let (value, ty) = self.read(name, false)?;
            if ty == RustType::Int {
                return Ok(quote!(&#value));
            }
        }
        let value = self.expected(expr, RustType::Int)?;
        Ok(quote!(&#value))
    }

    // Evaluate the container, then the key, as Python does.
    pub(super) fn subscript(
        &mut self,
        sub: &ExprSubscript,
    ) -> Result<(TokenStream, RustType, TokenStream)> {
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
            Expr::BooleanLiteral(b) => {
                let value = b.value;
                quote!(#value)
            }
            Expr::StringLiteral(s) => {
                let value = s.value.to_str();
                quote!(String::from(#value))
            }
            Expr::NoneLiteral(_) => quote!(()),
            Expr::List(list) => {
                let elements = self.elements(&list.elts)?;
                quote!(PyList::new(vec![#(#elements),*]))
            }
            Expr::Tuple(tuple) => {
                let elements = self.elements(&tuple.elts)?;
                quote!(PyTuple::new(vec![#(#elements),*]))
            }
            Expr::Dict(dict) => self.dict(dict)?,
            // Cloning a list or dict handle aliases it, as Python binding does.
            Expr::Name(name) => return self.read(name, true),
            Expr::Call(call) => return self.call(call, inferred),
            Expr::Attribute(attr) => return self.attribute(attr, inferred),
            Expr::Subscript(sub) => {
                let (container, ty, key) = self.subscript(sub)?;
                return Ok(if ty == RustType::String {
                    (
                        quote!(rt::strings::index(&#container, #key)?),
                        RustType::String,
                    )
                } else {
                    unbox(quote!(#container.get(#key)?), inferred)
                });
            }
            Expr::UnaryOp(unary) if unary.op == UnaryOp::Not => {
                let test = self.truth(&unary.operand)?;
                quote!((!#test))
            }
            Expr::UnaryOp(unary) => return self.unary(expr, unary),
            Expr::BinOp(binary) => {
                let left = self.expr(&binary.left)?;
                let right = self.expr(&binary.right)?;
                return self.binary([&binary.left, &binary.right], left, binary.op, right);
            }
            // Python returns an operand, so only `bool` operands keep its value.
            Expr::BoolOp(boolean) if inferred == Bool => {
                let join = match boolean.op {
                    BoolOp::And => quote!(&&),
                    BoolOp::Or => quote!(||),
                };
                let mut tests = Vec::new();
                for (i, value) in boolean.values.iter().enumerate() {
                    let test = self.truth(value)?;
                    tests.push(if i == 0 { test } else { quote!(#join #test) });
                }
                quote!((#(#tests)*))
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
            Expr::FString(fstring) => self.fstring(fstring)?,
            _ => bail!("{}: unsupported expression", self.location(expr.start())),
        };
        Ok((code, inferred))
    }

    // Apply `+` or `-` to a number.
    fn unary(&mut self, expr: &Expr, unary: &ExprUnaryOp) -> Result<Typed> {
        if let Some(value) = signed_literal(expr) {
            return Ok((quote!(PyInt::from(#value)), RustType::Int));
        }
        let (value, ty) = self.expr(&unary.operand)?;
        Ok(match (unary.op, ty) {
            (UnaryOp::UAdd, RustType::Int | F64 | Complex) => (value, ty),
            (UnaryOp::USub, RustType::Int) => (quote!((-#value)), ty),
            (UnaryOp::USub, F64 | Complex) => (self.fresh(&quote!(-#value)), ty),
            (UnaryOp::UAdd | UnaryOp::USub, Bool | RustType::Number) => {
                let number = number((value, ty));
                let code = if unary.op == UnaryOp::UAdd {
                    quote!(#number.positive())
                } else {
                    quote!(#number.negative())
                };
                (code, RustType::Number)
            }
            _ => bail!(
                "{}: unsupported unary {}",
                self.location(expr.start()),
                unary.op
            ),
        })
    }

    // Read a first-party module's attribute, or a number's `real` or `imag`.
    fn attribute(&mut self, attr: &ExprAttribute, inferred: RustType) -> Result<Typed> {
        if let Some(module) = self.program.module_of(self.module, &attr.value) {
            let guard = self.guard_module(&attr.value)?;
            let name = attr.attr.as_str();
            let read = self.read_global(module, name, inferred, Access::Attribute);
            return Ok(imports::guarded(guard, read));
        }
        if !matches!(attr.attr.as_str(), "real" | "imag") {
            bail!("{}: unsupported expression", self.location(attr.start()));
        }
        let value = self.numeric(&attr.value)?;
        let part = format_ident!("{}", attr.attr.as_str());
        Ok((quote!(#value.#part()), RustType::Number))
    }

    // `CPython` evaluates a folded expression once at compile time, so every
    // evaluation of its site yields the same object.
    fn constant(&mut self, expr: &Expr) -> Result<Typed> {
        self.folding = true;
        let result = self.expr(expr);
        self.folding = false;
        let (code, ty) = result?;
        Ok(if may_be_nan(expr) {
            let site = Literal::u32_unsuffixed(self.site + expr.start().to_u32());
            let code = stmt::ungroup(code);
            (quote!(rt::constant(#code, #site)), ty)
        } else {
            (code, ty)
        })
    }

    // Python evaluates each key before its value.
    fn dict(&mut self, dict: &ExprDict) -> Result<TokenStream> {
        if dict.items.is_empty() {
            return Ok(quote!(PyDict::new()));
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
            let value = self.boxed(&item.value)?;
            pairs.push(quote!((#key, #value)));
        }
        Ok(quote!(PyDict::from_pairs(vec![#(#pairs),*])?))
    }

    fn elements(&mut self, elements: &[Expr]) -> Result<Vec<TokenStream>> {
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
        Ok(values)
    }

    fn comparison(&mut self, cmp: &ExprCompare) -> Result<TokenStream> {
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
                quote!((!#test))
            });
        }
        if matches!(op, CmpOp::In | CmpOp::NotIn) {
            let test = self.membership(cmp, left, right)?;
            return Ok(if *op == CmpOp::In {
                test
            } else {
                quote!((!#test))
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
            let test = quote!(#a.equals(&#b)?);
            return Ok(if *op == CmpOp::Eq {
                test
            } else {
                quote!((!#test))
            });
        }
        let (a, l) = self.borrowed(left)?;
        let (b, r) = self.borrowed(right)?;
        if l == r && !ordering && matches!(l, List | Dict | Tuple) {
            let test = quote!(#a.equals(&#b)?);
            return Ok(if *op == CmpOp::Eq {
                test
            } else {
                quote!((!#test))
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
        let op = comparator(*op);
        if l == r && !(ordering && matches!(l, List | Dict | Tuple | RustType::None)) {
            return Ok(quote!((#a #op #b)));
        }
        // Mixed comparisons convert owned temporaries without moving a local.
        let owned = |expr: &Expr, code: TokenStream, ty| {
            if matches!(expr, Expr::Name(_)) && ty == RustType::Int {
                quote!(#code.clone())
            } else {
                code
            }
        };
        let a = number((owned(left, a, l), l));
        let b = number((owned(right, b, r), r));
        Ok(quote!((#a #op #b)))
    }

    // Identity between objects other than `None` waits for classes.
    fn is_none(&mut self, cmp: &ExprCompare, left: &Expr, right: &Expr) -> Result<TokenStream> {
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
            return Ok(quote!(#place.is_none()));
        }
        let (code, ty) = self.borrowed(operand)?;
        Ok(match ty {
            RustType::Optional(_) | RustType::Value => quote!(#code.is_none()),
            RustType::None => discard(&code, quote!(true)),
            // Reading a local has no effect; a global read can raise.
            _ if matches!(operand, Expr::Name(name) if self.stored(name).is_some()) => {
                quote!(false)
            }
            _ => quote!({ #code; false }),
        })
    }

    // Python evaluates the needle before the container.
    fn membership(&mut self, cmp: &ExprCompare, left: &Expr, right: &Expr) -> Result<TokenStream> {
        let haystack = self.ty(right)?;
        if haystack == RustType::String {
            let needle = self.string(left)?;
            let haystack = self.string(right)?;
            return Ok(quote!(rt::strings::contains(&#needle, &#haystack)));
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
                .is_some_and(|(place, _)| place.to_string() == haystack.to_string())
            {
                return Ok(quote!(#haystack.contains(&#needle)?));
            }
        }
        let (haystack, _) = self.expr(right)?;
        Ok(quote!(({ let needle = #needle; #haystack.contains(&needle)? })))
    }

    fn call(&mut self, call: &ExprCall, inferred: RustType) -> Result<Typed> {
        if !call.arguments.keywords.is_empty() {
            bail!("{}: keyword arguments", self.location(call.start()))
        }
        let args = call.arguments.args.as_ref();
        if let Expr::Attribute(attr) = call.func.as_ref() {
            if let Some(module) = self.program.module_of(self.module, &attr.value) {
                let binding = self.program.binding(module, &attr.attr);
                let found = match binding {
                    Binding::Function(source, def) => self.shared.signatures[source]
                        .get(def.name.as_str())
                        .cloned(),
                    _ => None,
                };
                let Some(sig) = found else {
                    let construct = match binding {
                        Binding::Function(..) => {
                            bail!("{}: undeclared function", self.location(call.start()))
                        }
                        Binding::Block(owner) => format!(
                            "calling `{}`, which `{}` binds in a block",
                            attr.attr, self.program.modules[owner].name
                        ),
                        _ => format!("calling `{}`, which is not a function", attr.attr),
                    };
                    return Err(Unsupported::error(
                        call,
                        "unsupported-operation",
                        construct,
                        false,
                    ));
                };
                let mut guard = self.guard_module(&attr.value)?;
                if self.program.modules[module].cyclic {
                    let (check, _) = self.read_global(
                        module,
                        attr.attr.as_str(),
                        RustType::None,
                        Access::Attribute,
                    );
                    guard = Some(quote! { #guard #check; });
                }
                return Ok(imports::guarded(
                    guard,
                    self.invoke(call, &sig, &attr.attr)?,
                ));
            }
            return self.method(attr, args, inferred);
        }
        let Expr::Name(name) = call.func.as_ref() else {
            bail!("{}: expected direct call", self.location(call.start()))
        };
        if analysis::builtin(&self.model, &call.func, name.id.as_str()) {
            return self.builtin(call, name.id.as_str(), args);
        }
        // A rejected statement bound this name, so the program is already
        // rejected. Go on with ty's type, as reads of such names do.
        if self.poisoned.contains(name.id.as_str()) {
            return Ok((quote!(unreachable!()), inferred));
        }
        let (sig, guard) = if let Some(found) = self.imported_function(call, name)? {
            found
        } else {
            let Some(sig) = self.functions.get(name.id.as_str()).cloned() else {
                if self.module_level(name)
                    && let Binding::Function(..) = self.program.binding(self.module, &name.id)
                {
                    bail!("{}: undeclared function", self.location(call.start()));
                }
                return Err(Unsupported::error(
                    call,
                    "unsupported-operation",
                    format!("calling `{}`, which this module does not define", name.id),
                    false,
                ));
            };
            // A callback during initialization can precede a later def.
            let guard = if self.program.modules[self.module].cyclic {
                self.guard(name)?
            } else {
                if self.returns.is_some() && self.module_level(name) {
                    self.check_builtin_fallback(name)?;
                    // A caller cannot run before its own def. A forward
                    // call is safe too if nothing between the two defs can
                    // invoke the caller, even indirectly.
                    if name.start() < sig.last_effect {
                        return Err(Unsupported::error(
                            name,
                            "possibly-unbound",
                            format!("calling `{}` where its `def` may not have run", name.id),
                            false,
                        ));
                    }
                }
                None
            };
            (sig, guard)
        };
        if self.locals.contains_key(name.id.as_str()) {
            return Err(Unsupported::error(
                call,
                "unsupported-operation",
                format!("calling `{}` where a local variable shadows it", name.id),
                false,
            ));
        }
        Ok(imports::guarded(guard, self.invoke(call, &sig, &name.id)?))
    }

    // Call a first-party function, filling in defaults for missing arguments.
    fn invoke(&mut self, call: &ExprCall, sig: &Signature, name: &str) -> Result<Typed> {
        let args = call.arguments.args.as_ref();
        let given = args.len();
        if given > sig.params.len() || sig.defaults[given..].iter().any(Option::is_none) {
            bail!("{}: invalid call to {name}", self.location(call.start()));
        }
        let mut values = Vec::new();
        for (index, arg) in args.iter().enumerate() {
            values.push(self.argument(sig, index, arg)?);
        }
        for (default, &ty) in sig.defaults[given..].iter().zip(&sig.params[given..]) {
            let default = default
                .clone()
                .expect("every missing argument has a default");
            values.push(convert(default, ty).expect("a default converts to its parameter's type"));
        }
        let id = sig.path(self.module);
        Ok((quote!(#id(#(#values),*)?), sig.returns))
    }

    fn method(&mut self, attr: &ExprAttribute, args: &[Expr], inferred: RustType) -> Result<Typed> {
        let receiver = self.ty(attr.value.as_ref())?;
        let name = attr.attr.as_str();
        if receiver.is_numeric() && name == "conjugate" && args.is_empty() {
            let value = self.numeric(&attr.value)?;
            return Ok((quote!(#value.conjugate()), RustType::Number));
        }
        // Methods borrow the receiver, so a local is used without cloning.
        let (value, _) = self.borrowed(&attr.value)?;
        let code = match (receiver, name, args) {
            (List, "append", [item]) => {
                let item = self.boxed(item)?;
                return Ok((quote!(#value.append(#item)), RustType::None));
            }
            (List, "pop", []) => quote!(#value.pop(None)?),
            (List, "pop", [index]) => {
                let index = self.index(index)?;
                quote!(#value.pop(Some(#index))?)
            }
            (Dict, "get", [key]) => {
                let key = self.boxed(key)?;
                quote!(#value.get_or(#key, Value::None)?)
            }
            (Dict, "get", [key, default]) => {
                let key = self.boxed(key)?;
                let default = self.boxed(default)?;
                quote!(#value.get_or(#key, #default)?)
            }
            (RustType::String, "split", []) => {
                return Ok((quote!(rt::strings::split(&#value, None)?), List));
            }
            (RustType::String, "split", [separator]) => {
                let separator = self.string(separator)?;
                return Ok((
                    quote!(rt::strings::split(&#value, Some(&#separator))?),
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
        Ok(unbox(code, inferred))
    }

    fn builtin(&mut self, call: &ExprCall, name: &str, args: &[Expr]) -> Result<Typed> {
        let result = match (name, args) {
            ("len", [arg]) => {
                let (value, ty) = self.borrowed(arg)?;
                let code = match ty {
                    RustType::String => quote!(rt::strings::length(&#value)),
                    List | Dict | Tuple => quote!(#value.length()),
                    _ => bail!("{}: unsupported len argument", self.location(arg.start())),
                };
                (code, RustType::Int)
            }
            ("isinstance", [value, classes]) => {
                let value = self.tagged(value)?;
                let classes = self.classes(classes)?;
                (quote!(#value.is_instance(&[#(#classes),*])), Bool)
            }
            ("repr", [arg]) => {
                let value = self.tagged(arg)?;
                (quote!(#value.repr(PYTHON)?), RustType::String)
            }
            ("str", [arg]) => {
                let value = self.tagged(arg)?;
                (quote!(#value.to_str(PYTHON)?), RustType::String)
            }
            ("complex", []) => (quote!(Complex64::default()), Complex),
            ("complex", [arg]) => {
                let value = self.numeric(arg)?;
                (quote!(#value.complex()?), Complex)
            }
            ("complex", [a, b]) => {
                let (a, b) = (self.numeric(a)?, self.numeric(b)?);
                (quote!(#a.pair(&#b)?), Complex)
            }
            ("abs", [arg]) => {
                let value = self.numeric(arg)?;
                (quote!(#value.absolute()?), RustType::Number)
            }
            ("round", [arg] | [arg, _]) => {
                let n = self.numeric(arg)?;
                let digits = if let Some(d) = args.get(1) {
                    let digits = self.expected(d, RustType::Int)?;
                    quote!(Some(#digits))
                } else {
                    quote!(None)
                };
                (quote!(#n.round(#digits)?), RustType::Number)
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
    fn classes(&self, expr: &Expr) -> Result<Vec<TokenStream>> {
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
            let class = format_ident!("{class}");
            classes.push(quote!(rt::Class::#class));
        }
        Ok(classes)
    }

    // Mark a native float or complex result as a new object, as `CPython`
    // allocates one, unless the expression is a folded constant.
    fn fresh(&self, code: &TokenStream) -> TokenStream {
        if self.folding {
            quote!((#code))
        } else {
            quote!(rt::fresh(#code))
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
            return Ok((quote!((#a + &#b)), RustType::String));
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
            return Ok((quote!(rt::complex::multiply(#a, #b, PYTHON)), Complex));
        }
        if l == r && matches!(l, RustType::Int | F64 | Complex) && matches!(op, Add | Sub | Mult) {
            let op = operator(op);
            let code = quote!(#a #op #b);
            return Ok(if l == RustType::Int {
                (quote!((#code)), l)
            } else {
                (self.fresh(&code), l)
            });
        }
        if l == RustType::Int && r == l {
            return Ok(match op {
                Div => (quote!(#a.true_div(#b)?), F64),
                FloorDiv => (quote!(#a.divmod(#b, PYTHON)?.0), l),
                Mod => (quote!(#a.modulo(#b, PYTHON)?), l),
                _ => unreachable!(),
            });
        }
        let operation = match op {
            Add => quote!(Add),
            Sub => quote!(Sub),
            Mult => quote!(Mul),
            Div => quote!(Div),
            FloorDiv => quote!(FloorDiv),
            Mod => quote!(Mod),
            _ => unreachable!(),
        };
        let (a, b) = (number((a, l)), number((b, r)));
        Ok((
            quote!(#a.binary(Op::#operation, #b, PYTHON)?),
            RustType::Number,
        ))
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
