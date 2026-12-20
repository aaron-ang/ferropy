use anyhow::Result;
use proc_macro2::{Literal, TokenStream};
use quote::{ToTokens as _, format_ident, quote};
use ruff_db::source;
use ruff_python_ast::{BoolOp, Expr, ExprBinOp, Number, Operator, UnaryOp};
use ruff_text_size::{Ranged as _, TextRange};

use super::function::{Emitter, local_ident};
use super::global_ident;
use super::numbers::{self, binds_in};
use super::sites::{self, Check, ConstantUse};
use super::values::{self, Repr, Reshare, Shape, Value};

/// Builtins that read or change the calling frame, which a native body
/// does not have: they would act on the frame of its Python caller.
pub(super) const FRAME_BUILTINS: &[&str] = &[
    "breakpoint",
    "dir",
    "eval",
    "exec",
    "globals",
    "locals",
    "super",
    "vars",
];

impl Emitter<'_, '_> {
    /// Emit `expr` as a condition: a Rust `bool` expression.
    ///
    /// As in `CPython`'s jumps, `and`, `or` and `not` test each operand's
    /// truth once and keep no operand's value.
    pub(super) fn condition(&mut self, expr: &Expr) -> Result<TokenStream> {
        match expr {
            Expr::Compare(compare) => {
                if let Some(code) = self.compare_condition(compare)? {
                    return Ok(code);
                }
            }
            Expr::BoolOp(bool_op) => {
                let mut codes = Vec::new();
                for value in &bool_op.values {
                    codes.push(self.condition(value)?);
                }
                return Ok(match bool_op.op {
                    BoolOp::And => quote!(#((#codes))&&*),
                    BoolOp::Or => quote!(#((#codes))||*),
                });
            }
            Expr::UnaryOp(unary) if unary.op == UnaryOp::Not => {
                let code = self.condition(&unary.operand)?;
                return Ok(quote!(!(#code)));
            }
            _ => {}
        }
        let site = self.truth_site(expr.range(), 0);
        Ok(self.expr(expr)?.truth(site))
    }

    pub(super) fn expr(&mut self, expr: &Expr) -> Result<Value> {
        let value = match expr {
            Expr::NoneLiteral(_) => Value::object(quote!(py.None().into_bound(py))),
            Expr::BooleanLiteral(literal) => {
                let value = literal.value;
                Value::new(quote!(#value), Repr::Bool)
            }
            Expr::EllipsisLiteral(_) => Value::object(quote!(py.Ellipsis().into_bound(py))),
            Expr::NumberLiteral(number) => self.number(expr, &number.value)?,
            Expr::StringLiteral(literal) => {
                let text = literal.value.to_str();
                self.check_text(expr.range(), text)?;
                Value::object(quote!(PyString::new(py, #text).into_any()))
            }
            Expr::BytesLiteral(literal) => {
                let bytes: Vec<u8> = literal.value.bytes().collect();
                let bytes = Literal::byte_string(&bytes);
                Value::object(quote!(PyBytes::new(py, #bytes).into_any()))
            }
            Expr::FString(fstring) => self.fstring(fstring)?,
            Expr::Name(name) => {
                // Called later, a builtin that reads the frame would read
                // its caller's.
                if !self.storage.contains_key(name.id.as_str())
                    && FRAME_BUILTINS.contains(&name.id.as_str())
                {
                    return Err(Self::block(
                        name.range,
                        "a builtin that reads the calling frame",
                    ));
                }
                self.name(name.id.as_str(), name.range)
            }
            Expr::BinOp(binop) => self.binop(binop)?,
            Expr::UnaryOp(unary) => {
                let family = if unary.op == UnaryOp::Not {
                    sites::NOT
                } else {
                    sites::UNARY
                };
                let site = self.site(unary.range, family);
                Self::unary(unary.op, self.expr(&unary.operand)?, site)
            }
            Expr::BoolOp(boolop) => {
                let values = boolop
                    .values
                    .iter()
                    .map(|value| self.expr(value))
                    .collect::<Result<Vec<_>>>()?;
                // Each operand but the last tests its truth, at the
                // operation's positions.
                let tests = (0..values.len() - 1)
                    .map(|nth| self.truth_site(boolop.range, nth))
                    .collect();
                Self::bool_op(boolop.op, values, tests)
            }
            Expr::Compare(compare) => self.compare(compare)?,
            Expr::If(ternary) => {
                let test = self.condition(&ternary.test)?;
                let body = self.expr(&ternary.body)?;
                let orelse = self.expr(&ternary.orelse)?;
                let repr = if body.repr == orelse.repr && !matches!(body.repr, Repr::List(_)) {
                    body.repr
                } else {
                    Repr::Obj
                };
                // A variable's number is shared, so the choice's value is
                // the same object as the variable's.
                let (body, orelse) = (body.into_binding(repr), orelse.into_binding(repr));
                Value::new(quote!(if #test { #body } else { #orelse }), repr)
            }
            Expr::Call(call) => self.call(call)?,
            Expr::Attribute(attribute) => {
                if let Some(value) = self.super_attribute(attribute)? {
                    return Ok(value);
                }
                let object = self.expr(&attribute.value)?.into_object();
                let name = attribute.attr.as_str();
                let site = self.attribute_site(attribute.range, attribute, sites::LOAD_ATTR);
                Value::object(site.on(&quote!((#object).getattr(intern!(py, #name)))))
            }
            Expr::Subscript(subscript) => self.subscript(subscript)?,
            Expr::Slice(slice) => {
                let lower = self.slice_part(slice.lower.as_deref())?;
                let upper = self.slice_part(slice.upper.as_deref())?;
                let step = self.slice_part(slice.step.as_deref())?;
                let site = self.site(slice.range, sites::SLICE);
                Value::object(site.on(&quote!(object::slice(py, #lower, #upper, #step))))
            }
            Expr::List(list) => self.display(list.range, &list.elts, &quote!(PyList))?,
            Expr::Tuple(tuple) => self.display(tuple.range, &tuple.elts, &quote!(PyTuple))?,
            Expr::Set(set) => self.display(set.range, &set.elts, &quote!(PySet))?,
            Expr::Dict(dict) => self.dict(dict)?,
            _ => return Err(Self::block(expr.range(), "this expression")),
        };
        Ok(self.constant(expr, value))
    }

    fn constant(&mut self, expr: &Expr, value: Value) -> Value {
        // A variable's value, or an item of a list one holds, is never a
        // constant, and rebuilding it would lose the object it shares.
        if value.repr == Repr::Bool || value.is_held() {
            return value;
        }
        let usage = match expr {
            Expr::List(_) => ConstantUse::List,
            Expr::Set(_) => ConstantUse::Set,
            Expr::NumberLiteral(_)
            | Expr::StringLiteral(_)
            | Expr::BytesLiteral(_)
            | Expr::UnaryOp(_)
            | Expr::BinOp(_)
            | Expr::Subscript(_)
            | Expr::Tuple(_)
            | Expr::FString(_) => ConstantUse::Value,
            _ => return value,
        };
        let site = self.constant_site(expr.range(), usage.clone());
        let index = site.index();
        let cached = match usage {
            ConstantUse::List => site.on(&quote!(object::copy_list(&value))),
            ConstantUse::Set => site.on(&quote!(object::copy_set(&value))),
            ConstantUse::Value => Value::object(quote!(value)).into_repr(value.repr),
            ConstantUse::DictKeys(_) | ConstantUse::Text(_) => {
                unreachable!("helper constants are handled by their construction")
            }
        };
        let code = value.code;
        Value::new(
            quote!({
                match frame.constant(#index)? {
                    Some(value) => #cached,
                    None => #code,
                }
            }),
            value.repr,
        )
    }

    // A binary operation evaluates both operands before it runs.
    fn binop(&mut self, binop: &ExprBinOp) -> Result<Value> {
        let shapes = (self.shape(&*binop.left)?, self.shape(&*binop.right)?);
        let object = !Self::native_binary(shapes, binop.op);
        let left = self.expr(&binop.left)?;
        let a = self.fresh("a");
        let pended = self.pend(&left, &a, object);
        let right = self.expr(&binop.right)?;
        let shared = self.unpend(pended);
        let left = left.rebinding(|local| binds_in(&binop.right, local));
        let b = self.fresh("b");
        let site = self.site(binop.range, sites::BINARY);
        let (left, left_value) = left.into_temporary(&a, object, shared);
        let (right, right_value) = right.into_temporary(&b, object, false);
        let result = Self::binary(left_value, right_value, shapes, binop.op, false, site);
        let code = result.code;
        Ok(Value::new(quote!({ #left #right #code }), result.repr))
    }

    fn number(&mut self, expr: &Expr, number: &Number) -> Result<Value> {
        Ok(match number {
            Number::Int(int) => {
                if let Some(value) = int.as_i64() {
                    Value::new(quote!(Int::from(#value)), Repr::Int)
                } else {
                    // The literal as written: `int` converts a power-of-two
                    // base without the limit on decimal digits.
                    let text = source::source_text(self.model.db(), self.model.file());
                    let literal = &text[expr.range()];
                    let int = self
                        .site(expr.range(), sites::CONSTANT)
                        .on(&quote!(object::int(py, #literal)));
                    Value::new(quote!(Int::from(#int)), Repr::Int)
                }
            }
            Number::Float(value) => {
                let bits = value.to_bits();
                Value::new(quote!(Float::F(f64::from_bits(#bits))), Repr::Float)
            }
            Number::Complex { .. } => {
                return Err(Self::block(expr.range(), "a complex literal"));
            }
        })
    }

    fn unary(op: UnaryOp, operand: Value, site: Check) -> Value {
        match (op, operand.repr) {
            (UnaryOp::Not, _) => {
                let truth = operand.truth(site);
                Value::new(quote!(!(#truth)), Repr::Bool)
            }
            (UnaryOp::USub, Repr::Int | Repr::Float) | (UnaryOp::Invert, Repr::Int) => {
                let (code, repr) = (operand.code, operand.repr);
                let method = if op == UnaryOp::USub {
                    quote!(neg)
                } else {
                    quote!(invert)
                };
                Value::new(site.on(&quote!((#code).#method(py))), repr)
            }
            (UnaryOp::USub, _) => {
                let code = operand.into_object();
                Value::object(site.on(&quote!((#code).neg())))
            }
            (UnaryOp::UAdd, _) => {
                let code = operand.into_object();
                Value::object(site.on(&quote!((#code).pos())))
            }
            (UnaryOp::Invert, _) => {
                let code = operand.into_object();
                Value::object(site.on(&quote!((#code).bitnot())))
            }
        }
    }

    // Rust's operators when every operand is a Rust `bool`. Otherwise each
    // operand but the last decides by its truth whether it is the result.
    fn bool_op(op: BoolOp, values: Vec<Value>, tests: Vec<Check>) -> Value {
        if values.iter().all(|value| value.repr == Repr::Bool) {
            let mut codes = values.into_iter().map(|value| value.code);
            let first = codes.next().expect("a bool op has values");
            let code = codes.fold(quote!((#first)), |code, next| match op {
                BoolOp::And => quote!(#code && (#next)),
                BoolOp::Or => quote!(#code || (#next)),
            });
            return Value::new(code, Repr::Bool);
        }
        let mut values = values.into_iter().rev();
        let mut code = values.next().expect("a bool op has values").into_object();
        for (value, test) in values.zip(tests.into_iter().rev()) {
            let value = value.into_object();
            let truth = test.on(&quote!(v.is_truthy()));
            code = match op {
                BoolOp::And => quote!({ let v = #value; if #truth { #code } else { v } }),
                BoolOp::Or => quote!({ let v = #value; if #truth { v } else { #code } }),
            };
        }
        Value::object(code)
    }

    pub(super) fn name(&mut self, name: &str, range: TextRange) -> Value {
        if self.method && name == "__class__" {
            // A method never binds `__class__`, and its only free variable
            // is the class's cell, as nested scopes and generic classes
            // run from source.
            let site = self.site(range, sites::DEREF);
            return Value::object(site.on(&quote!(frame.free(0, "__class__"))));
        }
        if let Some(&repr) = self.storage.get(name) {
            let local = local_ident(name);
            let site = self.site(range, sites::LOCAL);
            let unbound = quote!(ok_or_else(|| errors::unbound_local(py, #name)));
            // A native list is read in place, never copied.
            let read = if matches!(repr, Repr::List(_)) {
                quote!(as_ref())
            } else {
                quote!(clone())
            };
            let escapes = self.escapes(name);
            let mut share = site.on(&quote!(#local.as_mut().map(|value| value.share(py)).#unbound));
            // Using a native list as an object may give it to Python code.
            if matches!(repr, Repr::List(_)) {
                let copies = self.share_copies(name);
                share = quote!({ #copies #share });
            }
            let value = Value::held(site.on(&quote!(#local.#read.#unbound)), repr, share.clone())
                .escaping(escapes);
            // A loop target's copy shares the item it was copied from.
            if let Some(list) = self.copied_from(name) {
                let list = local_ident(list).into_token_stream();
                let slot = numbers::slot_ident(name).into_token_stream();
                let holder = local.into_token_stream();
                return value.resharing(Reshare::slot(name, list, slot, Some(holder)));
            }
            if matches!(repr, Repr::Int | Repr::Float) {
                return value.resharing(Reshare::local(name, local.into_token_stream()));
            }
            return value;
        }
        self.globals.insert(name.to_owned());
        let global = global_ident(name);
        let site = self.site(range, sites::GLOBAL);
        Value::object(site.on(&quote!(#global.load(&frame.globals, &frame.builtins))))
    }

    // The methods of `Int` for `op` and its in-place form.
    fn int_method(op: Operator) -> Option<(&'static str, &'static str)> {
        use Operator::{
            Add, BitAnd, BitOr, BitXor, Div, FloorDiv, LShift, MatMult, Mod, Mult, Pow, RShift, Sub,
        };
        match op {
            Add => Some(("add", "iadd")),
            Sub => Some(("sub", "isub")),
            Mult => Some(("mul", "imul")),
            FloorDiv => Some(("floor_div", "ifloor_div")),
            Mod => Some(("rem", "irem")),
            Pow => Some(("pow", "ipow")),
            LShift => Some(("lshift", "ilshift")),
            RShift => Some(("rshift", "irshift")),
            BitAnd => Some(("bitand", "ibitand")),
            BitOr => Some(("bitor", "ibitor")),
            BitXor => Some(("bitxor", "ibitxor")),
            Div | MatMult => None,
        }
    }

    // The methods of `Float` for `op` and its in-place form.
    fn float_method(op: Operator) -> Option<(&'static str, &'static str)> {
        use Operator::{Add, Div, FloorDiv, Mod, Mult, Sub};
        match op {
            Add => Some(("add", "iadd")),
            Sub => Some(("sub", "isub")),
            Mult => Some(("mul", "imul")),
            Div => Some(("true_div", "itrue_div")),
            FloorDiv => Some(("floor_div", "ifloor_div")),
            Mod => Some(("rem", "irem")),
            _ => None,
        }
    }

    /// Whether [`Emitter::binary`] runs `op` on operands of `shapes` as
    /// numbers, which never takes an operand as an object unless its
    /// holding is.
    pub(super) fn native_binary((left, right): (Shape, Shape), op: Operator) -> bool {
        let numeric = |shape: Shape| matches!(shape, Shape::Int | Shape::Float);
        (left.integral()
            && right.integral()
            && (Self::int_method(op).is_some() || op == Operator::Div))
            || ((left == Shape::Float || right == Shape::Float)
                && numeric(left)
                && numeric(right)
                && Self::float_method(op).is_some())
    }

    /// `left op right`, or `left op= right` if `inplace`, on operands that
    /// are already evaluated, given their shapes.
    pub(super) fn binary(
        left: Value,
        right: Value,
        shapes: (Shape, Shape),
        op: Operator,
        inplace: bool,
        site: Check,
    ) -> Value {
        let (int_method, float_method) = (Self::int_method(op), Self::float_method(op));
        let pick = |(name, inplace_name): (&str, &str)| {
            format_ident!("{}", if inplace { inplace_name } else { name })
        };
        let (left_shape, right_shape) = shapes;
        if left_shape.integral() && right_shape.integral() {
            if let Some(method) = int_method {
                let fast = format_ident!("fast_{}", method.0);
                let method = pick(method);
                let code = values::native_op(
                    left,
                    right,
                    (Repr::Int, Repr::Int),
                    |a, b| quote!((#a).#fast(&#b)),
                    |a, b| site.on(&quote!((#a).#method(py, &#b))),
                );
                return Value::new(code, Repr::Int);
            }
            // `int / int` makes a float in place too, since `int` has no
            // `__itruediv__`, though a subclass may.
            if op == Operator::Div {
                let method = pick(("true_div", "itrue_div"));
                let code = values::native_op(
                    left,
                    right,
                    (Repr::Int, Repr::Int),
                    |a, b| quote!((#a).fast_true_div(&#b)),
                    |a, b| site.on(&quote!((#a).#method(py, &#b))),
                );
                return Value::new(code, Repr::Float);
            }
        }
        let numeric = |shape: Shape| matches!(shape, Shape::Int | Shape::Float);
        if (left_shape == Shape::Float || right_shape == Shape::Float)
            && numeric(left_shape)
            && numeric(right_shape)
            && let Some(method) = float_method
        {
            // An operand held as `Int` stays an `int`: only a `float`
            // makes it a double, and the other operand may hold an `int`.
            let repr = |value: &Value| match value.repr {
                Repr::Int => Repr::Int,
                _ => Repr::Float,
            };
            let reprs = (repr(&left), repr(&right));
            if reprs.0 == Repr::Int || reprs.1 == Repr::Int {
                let (name, inplace_name) = method;
                let fast = format_ident!("fast_{name}_mixed");
                let method = format_ident!("{}_mixed", if inplace { inplace_name } else { name });
                let code = values::native_op(
                    left,
                    right,
                    reprs,
                    |a, b| quote!(Float::#fast(&#a, &#b)),
                    |a, b| site.on(&quote!(Float::#method(py, &#a, &#b))),
                );
                return Value::new(code, Repr::Float);
            }
            let fast = format_ident!("fast_{}", method.0);
            let method = pick(method);
            let code = values::native_op(
                left,
                right,
                reprs,
                |a, b| quote!((#a).#fast(&#b)),
                |a, b| site.on(&quote!((#a).#method(py, &#b))),
            );
            return Value::new(code, Repr::Float);
        }
        Self::generic_binary(&left.into_object(), &right.into_object(), op, inplace, site)
    }

    // `a op b` on objects, as `BINARY_OP` runs it.
    fn generic_binary(
        a: &TokenStream,
        b: &TokenStream,
        op: Operator,
        inplace: bool,
        site: Check,
    ) -> Value {
        use Operator::{
            Add, BitAnd, BitOr, BitXor, Div, FloorDiv, LShift, MatMult, Mod, Mult, Pow, RShift, Sub,
        };
        let code = match (op, inplace) {
            (Pow, false) => quote!(object::pow(&#a, &#b)),
            (MatMult, false) => quote!(object::matmul(&#a, &#b)),
            (_, false) => {
                let method = format_ident!(
                    "{}",
                    match op {
                        Add => "add",
                        Sub => "sub",
                        Mult => "mul",
                        Div => "div",
                        FloorDiv => "floor_div",
                        Mod => "rem",
                        LShift => "lshift",
                        RShift => "rshift",
                        BitAnd => "bitand",
                        BitOr => "bitor",
                        BitXor => "bitxor",
                        Pow | MatMult => unreachable!(),
                    }
                );
                quote!((#a).#method(&#b))
            }
            (_, true) => {
                let function = format_ident!(
                    "inplace_{}",
                    match op {
                        Add => "add",
                        Sub => "sub",
                        Mult => "mul",
                        Div => "true_div",
                        FloorDiv => "floor_div",
                        Mod => "rem",
                        Pow => "pow",
                        LShift => "lshift",
                        RShift => "rshift",
                        BitAnd => "and",
                        BitOr => "or",
                        BitXor => "xor",
                        MatMult => "matmul",
                    }
                );
                quote!(object::#function(&#a, &#b))
            }
        };
        Value::object(site.on(&code))
    }
}
