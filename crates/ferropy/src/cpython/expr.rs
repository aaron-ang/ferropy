//! Emit expressions.

use anyhow::Result;
use proc_macro2::{Literal, TokenStream};
use quote::{format_ident, quote};
use ruff_db::source;
use ruff_python_ast::{
    BoolOp, CmpOp, ConversionFlag, Expr, ExprAttribute, ExprBinOp, ExprCall, ExprCompare, ExprDict,
    ExprFString, FStringPartRef, InterpolatedStringElement, InterpolatedStringElements, Number,
    Operator, UnaryOp,
};
use ruff_text_size::{Ranged as _, TextRange};

use super::function::{Emitter, local_ident};
use super::global_ident;
use super::sites::{self, Check};
use super::values::{Repr, Shape, Value};
use crate::analysis;

/// Builtins that read or change the calling frame, which a native body
/// does not have: they would act on the frame of its Python caller.
const FRAME_BUILTINS: &[&str] = &[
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
        Ok(match expr {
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
                Value::object(quote!(intern!(py, #text).clone().into_any()))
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
                let repr = if body.repr == orelse.repr {
                    body.repr
                } else {
                    Repr::Obj
                };
                let (body, orelse) = (body.into_repr(repr), orelse.into_repr(repr));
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
            Expr::Subscript(subscript) => {
                let object = self.expr(&subscript.value)?.into_object();
                let key = self.expr(&subscript.slice)?.into_object();
                let get = self
                    .site(subscript.range, sites::SUBSCRIPT)
                    .on(&quote!(o.get_item(#key)));
                Value::object(quote!({ let o = #object; #get }))
            }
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
        })
    }

    // A binary operation evaluates both operands before it runs.
    fn binop(&mut self, binop: &ExprBinOp) -> Result<Value> {
        let shapes = (self.shape(&*binop.left)?, self.shape(&*binop.right)?);
        let left = self.expr(&binop.left)?;
        let right = self.expr(&binop.right)?;
        let (a, b) = (self.fresh("a"), self.fresh("b"));
        let site = self.site(binop.range, sites::BINARY);
        let result = Self::binary(
            Value::new(quote!(#a), left.repr),
            Value::new(quote!(#b), right.repr),
            shapes,
            binop.op,
            false,
            site,
        );
        let (left, right, code) = (left.code, right.code, result.code);
        Ok(Value::new(
            quote!({ let #a = #left; let #b = #right; #code }),
            result.repr,
        ))
    }

    fn number(&mut self, expr: &Expr, number: &Number) -> Result<Value> {
        Ok(match number {
            Number::Int(int) => {
                if let Some(value) = int.as_i64() {
                    Value::new(quote!(Int::Small(#value)), Repr::Int)
                } else {
                    // The literal as written: `int` converts a power-of-two
                    // base without the limit on decimal digits.
                    let text = source::source_text(self.model.db(), self.model.file());
                    let literal = &text[expr.range()];
                    let int = self
                        .site(expr.range(), sites::CONSTANT)
                        .on(&quote!(object::int(py, #literal)));
                    Value::new(quote!(Int::Obj(#int)), Repr::Int)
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

    fn slice_part(&mut self, part: Option<&Expr>) -> Result<TokenStream> {
        let Some(part) = part else {
            return Ok(quote!(None));
        };
        let code = self.expr(part)?.into_object();
        Ok(quote!(Some(&#code)))
    }

    // A list, tuple or set display at `range`, built as the `kind` of its
    // items.
    fn display(&mut self, range: TextRange, items: &[Expr], kind: &TokenStream) -> Result<Value> {
        let items = self.items(items)?;
        let count = items.len();
        let build = self
            .site(range, sites::DISPLAY)
            .on(&quote!(#kind::new(py, items)));
        Ok(Value::object(quote!({
            let items: [Bound<'py, PyAny>; #count] = [#(#items),*];
            #build.into_any()
        })))
    }

    fn dict(&mut self, dict: &ExprDict) -> Result<Value> {
        let mut entries = Vec::new();
        for item in &dict.items {
            let Some(key) = &item.key else {
                return Err(Self::block(item.value.range(), "a `**` entry"));
            };
            let key = self.expr(key)?.into_object();
            let value = self.expr(&item.value)?.into_object();
            entries.push((key, value));
        }
        let (keys, values): (Vec<_>, Vec<_>) = entries.into_iter().unzip();
        let key_names: Vec<_> = (0..keys.len())
            .map(|index| format_ident!("k{index}"))
            .collect();
        let value_names: Vec<_> = (0..keys.len())
            .map(|index| format_ident!("v{index}"))
            .collect();
        let site = self.site(dict.range, sites::DICT);
        let inserts = key_names
            .iter()
            .zip(&value_names)
            .map(|(key, value)| site.on(&quote!(d.set_item(#key, #value))));
        // `BUILD_MAP` evaluates every entry before it inserts any.
        Ok(Value::object(quote!({
            #(let #key_names = #keys; let #value_names = #values;)*
            let d = PyDict::new(py);
            #(#inserts;)*
            d.into_any()
        })))
    }

    fn items(&mut self, items: &[Expr]) -> Result<Vec<TokenStream>> {
        items
            .iter()
            .map(|item| {
                if let Expr::Starred(_) = item {
                    return Err(Self::block(item.range(), "a starred item"));
                }
                Ok(self.expr(item)?.into_object())
            })
            .collect()
    }

    fn name(&mut self, name: &str, range: TextRange) -> Value {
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
            return Value::new(
                site.on(&quote!(#local.clone().ok_or_else(|| errors::unbound_local(py, #name)))),
                repr,
            );
        }
        self.globals.insert(name.to_owned());
        let global = global_ident(name);
        let site = self.site(range, sites::GLOBAL);
        Value::object(site.on(&quote!(#global.load(&frame.globals, &frame.builtins))))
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
        use Operator::{
            Add, BitAnd, BitOr, BitXor, Div, FloorDiv, LShift, MatMult, Mod, Mult, Pow, RShift, Sub,
        };
        let int_method = match op {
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
        };
        let float_method = match op {
            Add => Some(("add", "iadd")),
            Sub => Some(("sub", "isub")),
            Mult => Some(("mul", "imul")),
            Div => Some(("true_div", "itrue_div")),
            FloorDiv => Some(("floor_div", "ifloor_div")),
            Mod => Some(("rem", "irem")),
            _ => None,
        };
        let pick = |(name, inplace_name): (&str, &str)| {
            format_ident!("{}", if inplace { inplace_name } else { name })
        };
        let (left_shape, right_shape) = shapes;
        if left_shape.integral() && right_shape.integral() {
            if let Some(method) = int_method {
                let method = pick(method);
                let (a, b) = (left.into_repr(Repr::Int), right.into_repr(Repr::Int));
                return Value::new(site.on(&quote!((#a).#method(py, &#b))), Repr::Int);
            }
            // `int / int` makes a float in place too, since `int` has no
            // `__itruediv__`, though a subclass may.
            if op == Div {
                let method = pick(("true_div", "itrue_div"));
                let (a, b) = (left.into_repr(Repr::Int), right.into_repr(Repr::Int));
                return Value::new(site.on(&quote!((#a).#method(py, &#b))), Repr::Float);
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
            let operand = |value: Value| match value.repr {
                Repr::Int => (value.code, true),
                _ => (value.into_repr(Repr::Float), false),
            };
            let ((a, a_int), (b, b_int)) = (operand(left), operand(right));
            if a_int || b_int {
                let (name, inplace_name) = method;
                let method = format_ident!("{}_mixed", if inplace { inplace_name } else { name });
                return Value::new(site.on(&quote!(Float::#method(py, &#a, &#b))), Repr::Float);
            }
            let method = pick(method);
            return Value::new(site.on(&quote!((#a).#method(py, &#b))), Repr::Float);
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

    // A comparison as a condition, where its parts allow a Rust `bool`.
    fn compare_condition(&mut self, compare: &ExprCompare) -> Result<Option<TokenStream>> {
        if compare.ops.len() != 1 {
            return Ok(None);
        }
        let [left, right] = compare.operands.as_ref() else {
            return Ok(None);
        };
        let shapes = (self.shape(left)?, self.shape(right)?);
        let (left, right) = (self.expr(left)?, self.expr(right)?);
        // Bind both operands in source order first, since the test of
        // `a in b` names `b` before `a`.
        let (a, b) = (self.fresh("c"), self.fresh("c"));
        let (left_code, right_code) = (left.code, right.code);
        // From 3.13 the comparison tests its result's truth itself.
        let site = self.site(compare.range, sites::COMPARE);
        let truth = Self::pair(
            Value::new(quote!(#a), left.repr),
            Value::new(quote!(#b), right.repr),
            shapes,
            compare.ops[0],
            true,
            compare,
            site,
        )?
        .truth(site);
        Ok(Some(
            quote!({ let #a = #left_code; let #b = #right_code; #truth }),
        ))
    }

    fn compare(&mut self, compare: &ExprCompare) -> Result<Value> {
        let mut operands = Vec::new();
        for operand in &compare.operands {
            operands.push((operand, self.expr(operand)?));
        }
        let shapes = operands
            .iter()
            .map(|(expr, _)| self.shape(*expr))
            .collect::<Result<Vec<_>>>()?;
        let names: Vec<_> = (0..operands.len()).map(|_| self.fresh("c")).collect();
        let mut results = Vec::new();
        for (index, op) in compare.ops.iter().enumerate() {
            let (a, b) = (&names[index], &names[index + 1]);
            let left = Value::new(quote!(#a.clone()), operands[index].1.repr);
            let right = Value::new(quote!(#b.clone()), operands[index + 1].1.repr);
            let shapes = (shapes[index], shapes[index + 1]);
            // `is` and `is not` run as `IS_OP`, which cannot fail.
            let nth = compare.ops[..index]
                .iter()
                .filter(|op| !matches!(op, CmpOp::Is | CmpOp::IsNot))
                .count();
            let site = self.site_nth(compare.range, sites::COMPARE, nth);
            results.push(Self::pair(left, right, shapes, *op, false, compare, site)?);
        }
        // Each comparison but the last tests its result's truth, at the
        // chain's positions.
        let tests: Vec<_> = (0..compare.ops.len() - 1)
            .map(|nth| self.truth_site(compare.range, nth))
            .collect();
        // A chain evaluates each operand once, and stops at the first false
        // comparison, whose result it returns.
        let all_bool = results.iter().all(|result| result.repr == Repr::Bool);
        let repr = if all_bool { Repr::Bool } else { Repr::Obj };
        let mut results = results.into_iter().rev();
        let last = results.next().expect("a comparison compares");
        let mut code = last.into_repr(repr);
        let count = results.len();
        let operand_codes: Vec<_> = operands.into_iter().map(|(_, value)| value.code).collect();
        for (index, result) in results.enumerate() {
            let position = count - index;
            let next = &names[position + 1];
            let next_code = &operand_codes[position + 1];
            let result = result.into_repr(repr);
            code = if all_bool {
                quote!({ let r = #result; if !r { r } else { let #next = #next_code; #code } })
            } else {
                let truth = tests[position - 1].on(&quote!(r.is_truthy()));
                quote!({ let r = #result; if !#truth { r } else { let #next = #next_code; #code } })
            };
        }
        let (first, second) = (&names[0], &names[1]);
        let (first_code, second_code) = (&operand_codes[0], &operand_codes[1]);
        Ok(Value::new(
            quote!({ let #first = #first_code; let #second = #second_code; #code }),
            repr,
        ))
    }

    // One comparison of evaluated operands. As a condition, a comparison
    // without a native arm takes its result's truth; as a value it keeps
    // the result.
    fn pair(
        left: Value,
        right: Value,
        shapes: (Shape, Shape),
        op: CmpOp,
        condition: bool,
        compare: &ExprCompare,
        site: Check,
    ) -> Result<Value> {
        let method = match op {
            CmpOp::Lt => "lt",
            CmpOp::LtE => "le",
            CmpOp::Gt => "gt",
            CmpOp::GtE => "ge",
            CmpOp::Eq => "eq",
            CmpOp::NotEq => "ne",
            CmpOp::In | CmpOp::NotIn => {
                let (a, b) = (left.into_object(), right.into_object());
                let not = (op == CmpOp::NotIn).then(|| quote!(!));
                let contains = site.on(&quote!((#b).contains(&#a)));
                return Ok(Value::new(quote!(#not #contains), Repr::Bool));
            }
            CmpOp::Is | CmpOp::IsNot => {
                // A native number has no identity of its own.
                if [&left, &right]
                    .iter()
                    .any(|value| matches!(value.repr, Repr::Int | Repr::Float))
                {
                    return Err(Self::block(compare.range, "an identity test of a number"));
                }
                let (a, b) = (left.into_object(), right.into_object());
                let not = (op == CmpOp::IsNot).then(|| quote!(!));
                return Ok(Value::new(quote!(#not (#a).is(&#b)), Repr::Bool));
            }
        };
        let method = format_ident!("{method}");
        let fast = match shapes {
            (Shape::Int, Shape::Int) => Some(Repr::Int),
            (Shape::Float, Shape::Float) => Some(Repr::Float),
            _ => None,
        };
        if let Some(repr) = fast {
            let (a, b) = (left.into_repr(repr), right.into_repr(repr));
            if condition {
                return Ok(Value::new(
                    site.on(&quote!((#a).#method(py, &#b))),
                    Repr::Bool,
                ));
            }
            // A subclass's rich comparison may return any object.
            let method = format_ident!("{method}_value");
            return Ok(Value::object(site.on(&quote!((#a).#method(py, &#b)))));
        }
        let (a, b) = (left.into_object(), right.into_object());
        if condition {
            return Ok(Value::new(site.on(&quote!((#a).#method(&#b))), Repr::Bool));
        }
        let op = format_ident!(
            "{}",
            match op {
                CmpOp::Lt => "Lt",
                CmpOp::LtE => "Le",
                CmpOp::Gt => "Gt",
                CmpOp::GtE => "Ge",
                CmpOp::Eq => "Eq",
                _ => "Ne",
            }
        );
        Ok(Value::object(site.on(&quote!(
            (#a).rich_compare(&#b, pyo3::basic::CompareOp::#op)
        ))))
    }

    /// `super().attr` in a method, or `super(class, instance).attr`, which
    /// `CPython` compiles to `LOAD_SUPER_ATTR`, or `None` for another
    /// attribute. `super()` alone reads the calling frame, so only this
    /// form of it runs natively.
    fn super_attribute(&mut self, attribute: &ExprAttribute) -> Result<Option<Value>> {
        let Expr::Call(call) = &*attribute.value else {
            return Ok(None);
        };
        // As `can_optimize_super_call` decides.
        if !self.super_attr
            || attribute.attr.as_str() == "__class__"
            || !call.arguments.keywords.is_empty()
            || !analysis::builtin(self.model, &call.func, "super")
        {
            return Ok(None);
        }
        let (object, site) = match &*call.arguments.args {
            [] => {
                let Some(first) = self.first.clone() else {
                    return Ok(None);
                };
                let global = self.name("super", call.func.range()).into_object();
                let deref = self.site(call.range(), sites::DEREF).index();
                let first = self.name(&first, call.range()).into_object();
                let site = self.attribute_site(attribute.range, attribute, sites::SUPER_ATTR);
                let index = site.index();
                (
                    quote!({
                        let s = #global;
                        let o = #first;
                        supers::without_args(frame, &s, &o, #deref, #index)?
                    }),
                    site,
                )
            }
            [class, instance] if !class.is_starred_expr() && !instance.is_starred_expr() => {
                let global = self.name("super", call.func.range()).into_object();
                let class = self.expr(class)?.into_object();
                let instance = self.expr(instance)?.into_object();
                let site = self.attribute_site(attribute.range, attribute, sites::SUPER_ATTR);
                let call = site.on(&quote!(s.call1((c, o))));
                (
                    quote!({ let s = #global; let c = #class; let o = #instance; #call }),
                    site,
                )
            }
            _ => return Ok(None),
        };
        let name = attribute.attr.as_str();
        let get = site.on(&quote!(o.getattr(intern!(py, #name))));
        Ok(Some(Value::object(quote!({ let o = #object; #get }))))
    }

    fn call(&mut self, call: &ExprCall) -> Result<Value> {
        // `super` reads the frame only without arguments.
        if let Expr::Name(name) = &*call.func
            && !self.storage.contains_key(name.id.as_str())
            && FRAME_BUILTINS.contains(&name.id.as_str())
            && (name.id != "super" || call.arguments.args.is_empty())
        {
            return Err(Self::block(
                call.range(),
                "a builtin that reads the calling frame",
            ));
        }
        // Of the builtins that read the frame, only `super` reaches here,
        // called with arguments, which keep it from reading the frame.
        let callee = match &*call.func {
            Expr::Name(name) => self.name(name.id.as_str(), name.range),
            func => self.expr(func)?,
        }
        .into_object();
        let mut args = Vec::new();
        for arg in &call.arguments.args {
            if let Expr::Starred(_) = arg {
                return Err(Self::block(arg.range(), "a starred argument"));
            }
            args.push(self.expr(arg)?.into_object());
        }
        let mut keywords = Vec::new();
        for keyword in &call.arguments.keywords {
            let Some(name) = &keyword.arg else {
                return Err(Self::block(keyword.range, "a `**` argument"));
            };
            let name = name.as_str();
            let value = self.expr(&keyword.value)?.into_object();
            keywords.push((name, value));
        }
        let site = match &*call.func {
            Expr::Attribute(attribute) => self.attribute_site(call.range(), attribute, sites::CALL),
            _ => self.site(call.range(), sites::CALL),
        };
        let keywords = keywords.into_iter().map(|(name, value)| {
            let set = site.on(&quote!(kw.set_item(intern!(py, #name), #value)));
            quote!(#set;)
        });
        let names: Vec<_> = (0..args.len()).map(|_| self.fresh("x")).collect();
        let args_tuple = if args.is_empty() {
            quote!(PyTuple::empty(py))
        } else {
            site.on(&quote!(PyTuple::new(py, [#(#names),*])))
        };
        // The callee, then each argument, then the keywords' values, as
        // `CPython` evaluates them.
        let code = if call.arguments.keywords.is_empty() {
            if args.is_empty() {
                let call = site.on(&quote!(f.call0()));
                quote!({ let f = #callee; #call })
            } else {
                let call = site.on(&quote!(f.call1(#args_tuple)));
                quote!({ let f = #callee; #(let #names = #args;)* #call })
            }
        } else {
            let call = site.on(&quote!(f.call(#args_tuple, Some(&kw))));
            quote!({
                let f = #callee;
                #(let #names = #args;)*
                let kw = PyDict::new(py);
                #(#keywords)*
                #call
            })
        };
        Ok(Value::object(code))
    }

    // The parser turns an escape of a lone surrogate, which a Rust string
    // cannot hold, into U+FFFD. Leave a literal with more U+FFFD than its
    // source spells to the source, which keeps the surrogate.
    fn check_text(&self, range: TextRange, text: &str) -> Result<()> {
        let source = source::source_text(self.model.db(), self.model.file());
        let replacements = |text: &str| text.matches('\u{FFFD}').count();
        if replacements(text) > replacements(&source[range]) {
            return Err(Self::block(
                range,
                "a string that escapes a surrogate or U+FFFD",
            ));
        }
        Ok(())
    }

    fn fstring(&mut self, fstring: &ExprFString) -> Result<Value> {
        let mut parts = Vec::new();
        for part in &fstring.value {
            match part {
                FStringPartRef::Literal(literal) => {
                    let text = literal.value.as_ref();
                    self.check_text(literal.range, text)?;
                    parts.push(quote!(intern!(py, #text).clone().into_any()));
                }
                FStringPartRef::FString(fstring) => {
                    self.elements(&fstring.elements, &mut parts)?;
                }
            }
        }
        let join = self.site(fstring.range, sites::JOIN);
        Ok(Value::object(
            join.on(&quote!(object::join(py, vec![#(#parts),*]))),
        ))
    }

    // Each field formats before the next one evaluates.
    fn elements(
        &mut self,
        elements: &InterpolatedStringElements,
        parts: &mut Vec<TokenStream>,
    ) -> Result<()> {
        for element in elements {
            match element {
                InterpolatedStringElement::Literal(literal) => {
                    let text = literal.value.as_ref();
                    self.check_text(literal.range, text)?;
                    parts.push(quote!(intern!(py, #text).clone().into_any()));
                }
                InterpolatedStringElement::Interpolation(field) => {
                    if field.debug_text.is_some() {
                        return Err(Self::block(field.range, "a `=` replacement field"));
                    }
                    let value = self.expr(&field.expression)?.into_object();
                    let convert = self.site(field.range, sites::CONVERT);
                    let value = match field.conversion {
                        ConversionFlag::None => value,
                        ConversionFlag::Str => {
                            let value = convert.on(&quote!((#value).str()));
                            quote!(#value.into_any())
                        }
                        ConversionFlag::Repr => {
                            let value = convert.on(&quote!((#value).repr()));
                            quote!(#value.into_any())
                        }
                        ConversionFlag::Ascii => convert.on(&quote!(object::ascii(&#value))),
                    };
                    let spec = if let Some(spec) = &field.format_spec {
                        let mut spec_parts = Vec::new();
                        self.elements(&spec.elements, &mut spec_parts)?;
                        let join = self.site(spec.range, sites::JOIN);
                        let joined = join.on(&quote!(object::join(py, vec![#(#spec_parts),*])));
                        quote!(Some(&#joined))
                    } else {
                        quote!(None)
                    };
                    let format = self.site(field.range, sites::FORMAT);
                    let formatted = format.on(&quote!(object::format(&v, #spec)));
                    parts.push(quote!({ let v = #value; #formatted }));
                }
            }
        }
        Ok(())
    }
}
