use anyhow::{Result, bail};
use la_arena::Arena;
use proc_macro2::{Delimiter, Literal, TokenStream, TokenTree};
use quote::{format_ident, quote};

use super::sequence::Sequence;
use super::{
    Emitter, Mismatch, Unsupported, classes, functions, imports,
    operands::{Operand, SubscriptSite},
    projection::Consumption,
    scope::Access,
    stdlib, stmt,
};
use crate::analysis::ownership::Operations;
use crate::hir::arena::NodeArena;
use crate::hir::span::{Offset, Span, SpanExt, Spanned};
use crate::hir::{
    body::{ExprId, HirBody},
    expr::{self as hir_expr, HirExpr, HirExprNode},
    nodes::{
        AttrNode, BoolOpNode, CallNode, DictCompNode, ExprNode, GeneratorNode, HirNumber,
        ListCompNode, NameNode, NamedExprNode, SetCompNode, SubscriptNode,
    },
    ops::{HirBoolOp, HirCmpOp, HirUnaryOp},
    resolve::{
        builtins,
        types::{self as resolve_types, AdmittedClass},
    },
};
use crate::library;
use crate::rust_type::RustType::{self, Bool, Complex, Dict, F64, List, Tuple};

pub(super) type Typed = (TokenStream, RustType);

/// Arena backing an [`ExprId`] during expression emission: either the full
/// recursively lowered [`HirBody`] or a single-level shallow arena for callers
/// that only hold an [`ExprNode`].
#[derive(Clone, Copy)]
pub(super) enum ExprContext<'b, 'a> {
    Body(&'b HirBody, &'b NodeArena<'a>),
    Shallow(&'b Arena<HirExprNode>, &'b NodeArena<'a>),
}

impl<'b, 'a> ExprContext<'b, 'a> {
    pub(super) fn node(self, id: ExprId) -> &'b HirExprNode {
        match self {
            Self::Body(body, _) => body.expr(id),
            Self::Shallow(arena, _) => &arena[id],
        }
    }

    pub(super) fn arena(self) -> &'b NodeArena<'a> {
        match self {
            Self::Body(_, nodes) | Self::Shallow(_, nodes) => nodes,
        }
    }

    pub(super) fn expr_node(self, id: ExprId) -> ExprNode<'a> {
        ExprNode::from_ast(self.arena().expr(self.node(id).ast))
    }

    pub(super) fn range(self, id: ExprId) -> Span {
        self.node(id).range
    }
}

#[derive(Clone, Copy)]
enum BooleanContext {
    Condition,
    Value,
}

pub(super) fn number((code, ty): Typed) -> TokenStream {
    if ty == RustType::Number {
        code
    } else {
        let code = stmt::ungroup(code);
        quote!(PyNumber::from(#code))
    }
}

pub(super) fn boxed((code, ty): Typed) -> TokenStream {
    match ty {
        RustType::Value | RustType::Union(_) => code,
        RustType::None if is_unit(&code) => quote!(Value::None),
        _ => {
            let code = stmt::ungroup(code);
            quote!(Value::from(#code))
        }
    }
}

// Borrow strings; render or copy other values now so later effects cannot
// change their text. Container rendering also enforces the integer digit limit.
// The gate rejects displaying an iterable, but the emitter
// still visits the statements it rejects.
pub(super) fn displayed((value, ty): Typed) -> Result<TokenStream> {
    Ok(match ty {
        Bool | F64 | Complex => {
            let value = stmt::ungroup(value);
            quote!(PyNumber::from(#value))
        }
        RustType::Int
        | RustType::Number
        | RustType::Slice
        | RustType::DictView
        | List
        | Dict
        | Tuple
        | RustType::Set
        | RustType::FrozenSet
        | RustType::Value
        | RustType::Union(_) => {
            quote!(#value.to_str()?)
        }
        // A function that stands for an object has the object's text.
        RustType::Object(_)
        | RustType::Exception
        | RustType::Function
        | RustType::Coroutine
        | RustType::Generator
        | RustType::AsyncGenerator
        | RustType::Future
        | RustType::WeakRef => {
            quote!(Value::from(#value.clone()).to_str()?)
        }
        RustType::None | RustType::Optional(_) => {
            let value = boxed((value, ty));
            quote!(#value.to_str()?)
        }
        RustType::Bytes => quote!(#value.to_str()),
        RustType::Range => quote!(#value.repr()?),
        RustType::Class => quote!(Value::from(#value).to_str()?),
        RustType::String => value,
        RustType::Callable(_) => bail!("a borrowed function has no text"),
        RustType::Iterable => bail!("an iterable has no text"),
    })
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

// Aliases can invalidate ty's narrowed container item types. Check them
// when unboxing, and retain numeric tags, including bool. No value holds a
// `Callable`, but the emitter still visits the statements the
// gate rejects.
pub(super) fn unbox(code: TokenStream, ty: RustType) -> Result<Typed> {
    let accessor = |ty: RustType| -> Result<(TokenStream, RustType)> {
        let (name, ty) = match ty {
            Bool | RustType::Int | F64 | Complex | RustType::Number => ("number", RustType::Number),
            RustType::String => ("string", ty),
            RustType::Bytes => ("bytes", ty),
            List => ("list", ty),
            Dict => ("dict", ty),
            Tuple => ("tuple", ty),
            RustType::Set => ("set", ty),
            RustType::FrozenSet => ("frozenset", ty),
            RustType::Slice => ("slice", ty),
            RustType::Range => ("range", ty),
            RustType::DictView => ("dict_view", ty),
            RustType::Function => ("function", ty),
            RustType::Class => ("class", ty),
            RustType::None => ("unit", ty),
            RustType::Optional(_) | RustType::Value | RustType::Union(_) => {
                unreachable!("unions have no accessor")
            }
            RustType::Callable(_) => bail!("no value holds a function as a `Callable`"),
            RustType::Generator => ("generator", ty),
            RustType::Coroutine => ("coroutine", ty),
            RustType::AsyncGenerator => ("async_generator", ty),
            RustType::Future => ("future", ty),
            RustType::WeakRef => ("weakref", ty),
            RustType::Iterable => ("iterable", ty),
            RustType::Exception => ("exception", ty),
            RustType::Object(_) => return Ok((quote!(object::<#ty>), ty)),
        };
        let name = format_ident!("{name}");
        Ok((quote!(#name), ty))
    };
    Ok(match ty {
        RustType::Value | RustType::Union(_) => (code, ty),
        RustType::Optional(inner) => {
            let (method, inner) = accessor(*inner)?;
            (quote!(#code.optional(Value::#method)?), inner.optional())
        }
        _ => {
            let (method, ty) = accessor(ty)?;
            (quote!(#code.#method()?), ty)
        }
    })
}

// Report whether an object stored as `storage` needs a cast to be read as
// `narrowed`, which a test proved to be a class that inherits from it.
pub(super) fn casts(storage: RustType, narrowed: RustType) -> bool {
    match (storage, narrowed) {
        (RustType::Optional(storage), RustType::Optional(narrowed)) => casts(*storage, *narrowed),
        (RustType::Optional(storage), narrowed) => casts(*storage, narrowed),
        (storage, RustType::Optional(narrowed)) => casts(storage, *narrowed),
        (RustType::Object(storage), RustType::Object(narrowed)) => !narrowed.holds(storage),
        (RustType::Exception, RustType::Object(_) | RustType::Union(_)) => true,
        _ => false,
    }
}

pub(super) fn cast(value: Typed, narrowed: RustType) -> Result<Typed> {
    if casts(value.1, narrowed) {
        unbox(boxed(value), narrowed)
    } else {
        Ok(value)
    }
}

// Unbox a value that crosses the boundary of a stored function, where no
// earlier code proves that a `bool` is one.
pub(super) fn checked(code: TokenStream, ty: RustType) -> Result<Typed> {
    Ok(match ty {
        Bool => (quote!(#code.boolean()?), ty),
        RustType::Optional(Bool) => (quote!(#code.optional(Value::boolean)?), ty),
        RustType::Int => (quote!(#code.integral()?), RustType::Number),
        RustType::Optional(RustType::Int) => (
            quote!(#code.optional(Value::integral)?),
            RustType::Number.optional(),
        ),
        _ => unbox(code, ty)?,
    })
}

// What an annotation admits, where its native type holds other values too.
#[derive(Clone)]
pub(super) enum Admitted {
    // A `float`, or a number that stands for one.
    Real,
    // The instances of these classes.
    Classes(TokenStream),
}

// Unbox a value whose type ty does not know for an annotation of type `ty`.
pub(super) fn conforming(
    code: TokenStream,
    ty: RustType,
    admitted: Option<&Admitted>,
) -> Result<Typed> {
    Ok(match (admitted, ty) {
        (Some(Admitted::Real), RustType::Optional(_)) => (
            quote!(#code.optional(Value::real)?),
            RustType::Number.optional(),
        ),
        (Some(Admitted::Real), _) => (quote!(#code.real()?), RustType::Number),
        (Some(Admitted::Classes(classes)), _) => checked(quote!(#code.admitted(&[#classes])?), ty)?,
        (None, _) => checked(code, ty)?,
    })
}

pub(super) fn render_admitted(admitted: resolve_types::Admitted) -> Admitted {
    match admitted {
        resolve_types::Admitted::Real => Admitted::Real,
        resolve_types::Admitted::Classes(classes) => {
            let classes = classes.into_iter().map(|entry| match entry {
                AdmittedClass::Builtin(name) => {
                    let name = format_ident!("{name}");
                    quote!(rt::Class::#name)
                }
                AdmittedClass::DictViews => quote!(
                    rt::Class::DictKeys,
                    rt::Class::DictValues,
                    rt::Class::DictItems
                ),
                AdmittedClass::Callable(callable) => {
                    let callable = callable.into_iter().map(classes::description);
                    quote!(
                        rt::Class::Function, rt::Class::BuiltinFunction, rt::Class::Method,
                        rt::Class::Type #(, rt::Class::Program(&#callable))*
                    )
                }
                AdmittedClass::Future { task: true } => {
                    quote!(rt::Class::Program(&rt::asyncio::TASK))
                }
                AdmittedClass::Future { task: false } => {
                    quote!(rt::Class::Program(&rt::asyncio::FUTURE))
                }
                AdmittedClass::Program(index) => {
                    let description = classes::description(index);
                    quote!(rt::Class::Program(&#description))
                }
                AdmittedClass::Exception(name) => {
                    let name = format_ident!("{name}");
                    quote!(rt::Class::Program(rt::ExceptionKind::#name.class()))
                }
            });
            Admitted::Classes(quote!(#(#classes),*))
        }
    }
}

impl Emitter<'_, '_> {
    // What `annotation` admits, or `None` if unboxing the value checks its
    // class.
    pub(super) fn admitted<'e>(&self, annotation: impl Into<ExprNode<'e>>) -> Option<Admitted> {
        resolve_types::admitted(&self.resolve(), annotation.into().as_ast()).map(render_admitted)
    }
}

// Convert an argument to the parameter type `target` of an override, where the
// overridden method takes `general`, or a result to the type of its call. A type
// variable can stand for another type in each subclass, and an object never has
// a class whose type does not fit.
pub(super) fn specialized(value: Typed, general: RustType, target: RustType) -> Typed {
    let (code, ty) = &value;
    let fits = target != Bool && convert(value.clone(), target).is_some();
    if general != RustType::Value || fits || *ty == RustType::Iterable {
        return value;
    }
    checked(boxed((quote!(#code.clone()), *ty)), target).unwrap_or(value)
}

// Leave code that ty proves unreachable. A value that does not match its
// annotation can lead there, since `Callable[..., R]` lets a call pass one.
pub(super) fn mismatch() -> TokenStream {
    quote!({ return Err(rt::Exception::MISMATCH) })
}

// Raise `exception` in place of a value of type `ty`. Unlike `return`, the
// code is an operand, which the code around it can call or read through.
pub(super) fn raised(exception: &TokenStream, ty: RustType) -> TokenStream {
    quote!(Err::<#ty, rt::Exception>(#exception)?)
}

// Start a pass over a generator. A generator that steps an iterator object
// calls the object's `__iter__` again, which only a program with a `__next__`
// can observe, so other programs keep the generator as it is.
pub(super) fn started((code, ty): Typed, next_method: bool) -> Typed {
    if ty == RustType::Generator && next_method {
        (quote!(#code.restart()?), ty)
    } else {
        (code, ty)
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
        (_, RustType::Value | RustType::Union(_)) => boxed((code, ty)),
        (RustType::Value | RustType::Union(_), RustType::Iterable) => {
            quote!(rt::Iterable::object(#code))
        }
        (RustType::Value | RustType::Union(_), _) => {
            let unboxed = unbox(code, target).ok()?;
            convert(unboxed, target)?
        }
        (
            List
            | Tuple
            | Dict
            | RustType::String
            | RustType::Bytes
            | RustType::Set
            | RustType::FrozenSet
            | RustType::Range
            | RustType::DictView
            | RustType::Generator,
            RustType::Iterable,
        ) => {
            let code = stmt::ungroup(code);
            quote!(rt::Iterable::from(#code))
        }
        (RustType::Iterable, RustType::Generator) => quote!(#code.iter()),
        (RustType::Object(_), RustType::Generator) => {
            let value = boxed((code, ty));
            quote!(rt::object::stepping(#value))
        }
        (RustType::Object(_), RustType::Iterable) => {
            let value = boxed((code, ty));
            quote!(rt::Iterable::object(#value))
        }
        (RustType::None, RustType::Optional(_)) => discard(&code, quote!(None)),
        (RustType::Optional(inner), RustType::Optional(RustType::Number)) if inner.is_numeric() => {
            quote!(#code.map(PyNumber::from))
        }
        (RustType::Optional(RustType::Number), RustType::Optional(RustType::Int)) => {
            quote!(#code.map(PyNumber::integer).transpose()?)
        }
        (RustType::Object(class), RustType::Object(base)) if base.holds(class) => {
            let code = stmt::ungroup(code);
            quote!(#target::from(#code))
        }
        (
            RustType::Optional(RustType::Object(class)),
            RustType::Optional(RustType::Object(base)),
        ) if base.holds(class) => {
            let base = RustType::Object(base);
            quote!(#code.map(#base::from))
        }
        (RustType::Object(class), RustType::Exception) if class.exception => {
            let code = stmt::ungroup(code);
            quote!(rt::Exception::from(#code))
        }
        (RustType::Optional(RustType::Object(class)), RustType::Optional(RustType::Exception))
            if class.exception =>
        {
            quote!(#code.map(rt::Exception::from))
        }
        (RustType::Object(_), RustType::Function) => {
            let value = boxed((code, ty));
            quote!(#value.function()?)
        }
        (RustType::Optional(RustType::Object(_)), RustType::Optional(RustType::Function)) => {
            let value = boxed((code, ty));
            quote!(#value.optional(Value::function)?)
        }
        (RustType::Class, RustType::Function) => quote!(rt::Function::from(#code)),
        (RustType::Optional(RustType::Class), RustType::Optional(RustType::Function)) => {
            quote!(#code.map(rt::Function::from))
        }
        (RustType::Optional(_), _) => return None,
        (_, RustType::Optional(inner)) => {
            let value = stmt::ungroup(convert((code, ty), *inner)?);
            quote!(Some(#value))
        }
        _ => return None,
    })
}

// `inferred`, or the wider type that keeps the kind of a `bool` that one of
// `operands` holds as an `int`.
fn widest<'t>(
    inferred: RustType,
    operands: impl IntoIterator<Item = &'t Option<Typed>>,
) -> RustType {
    let wide = functions::boundary(inferred);
    let widens = operands
        .into_iter()
        .flatten()
        .any(|&(_, ty)| inferred.join(ty) != inferred && wide.join(ty) == wide);
    if widens { wide } else { inferred }
}

// Report whether the emitter translates an equality or ordering comparison
// between operands of these types. Unions only test equality.
pub(super) fn supports_comparison(op: HirCmpOp, left: RustType, right: RustType) -> bool {
    let union = |ty| matches!(ty, RustType::Optional(_)) || ty.is_tagged();
    let numeric = left.is_numeric() && right.is_numeric();
    if matches!(op, HirCmpOp::Eq | HirCmpOp::NotEq) {
        return union(left) || union(right) || left == right || numeric;
    }
    let ordered = !matches!(
        left,
        List | Dict | Tuple | RustType::Range | RustType::DictView | RustType::None
    ) && !union(left);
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

fn literal(number: &HirNumber) -> Typed {
    match number {
        HirNumber::Int { value, text } => (
            value.map_or_else(
                || quote!(#text.parse::<PyInt>()?),
                |v| quote!(PyInt::from(#v)),
            ),
            RustType::Int,
        ),
        HirNumber::Float(f) => (float(*f), F64),
        HirNumber::Complex { real, imag } => {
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

pub(super) fn comparator(op: HirCmpOp) -> TokenStream {
    match op {
        HirCmpOp::Eq => quote!(==),
        HirCmpOp::NotEq => quote!(!=),
        HirCmpOp::Lt => quote!(<),
        HirCmpOp::LtE => quote!(<=),
        HirCmpOp::Gt => quote!(>),
        HirCmpOp::GtE => quote!(>=),
        _ => unreachable!("only equality and ordering map to Rust operators"),
    }
}

impl Emitter<'_, '_> {
    pub(super) fn expected<'e>(
        &mut self,
        expr: impl Into<ExprNode<'e>>,
        target: RustType,
    ) -> Result<TokenStream> {
        let expr = expr.into();
        match self.operand(expr, target)? {
            Some(value) => self.converted(value, target, expr.start()),
            None => Ok(mismatch()),
        }
    }

    // Convert a value that ty proves fits `target`, reporting a mismatch at
    // `at`.
    pub(super) fn converted(
        &self,
        value: Typed,
        target: RustType,
        at: Offset,
    ) -> Result<TokenStream> {
        let found = value.1;
        if target.is_tagged() && found == RustType::Iterable {
            return Err(Unsupported::operation(
                &Span::empty(at),
                "type variable or `object` that stands for an `Iterable`",
            ));
        }
        convert(value, target).ok_or_else(|| {
            if target == Bool || target == Bool.optional() {
                let target = if target == Bool {
                    "bool"
                } else {
                    "bool | None"
                };
                Unsupported::operation(
                    &Span::empty(at),
                    format!(
                        "implicitly converting a value with an unproven runtime kind to `{target}`"
                    ),
                )
            } else {
                Mismatch::error(format!(
                    "{}: expected {target}, got {found}",
                    self.location(at)
                ))
            }
        })
    }

    // Emit the truth of an expression that decides a branch, where Python tests
    // each operand of `and` and `or` once.
    pub(super) fn truth<'e>(&mut self, expr: impl Into<ExprNode<'e>>) -> Result<TokenStream> {
        let expr = expr.into();
        if self.resolve().is_unreachable(expr.range()) {
            return Ok(mismatch());
        }
        if let Some(boolean) = expr.as_boolop() {
            return self.boolean(expr, boolean, BooleanContext::Condition);
        }
        if let Some(operand) = expr.as_unary_not() {
            let test = self.truth(operand)?;
            return Ok(quote!((!#test)));
        }
        if let Some(test) = self.iterable_truth(&Operand::from_node(expr))? {
            return Ok(test);
        }
        let (code, ty) = self.borrowed(expr)?;
        if ty == Bool {
            return Ok(code);
        }
        self.truth_of(expr.range(), &code, ty)
    }

    // Emit the truth of the value of an expression. Python tests the operand
    // that `and` or `or` gives a second time, which only an object can observe.
    pub(super) fn value_truth<'e>(&mut self, expr: impl Into<ExprNode<'e>>) -> Result<TokenStream> {
        let expr = expr.into();
        if self.resolve().is_unreachable(expr.range()) {
            return Ok(mismatch());
        }
        if let Some(operand) = expr.as_unary_not() {
            let test = self.value_truth(operand)?;
            return Ok(quote!((!#test)));
        }
        if let Some(boolean) = expr.as_boolop()
            && self.runs_truth(self.ty(&expr)?)
        {
            return self.repeated_truth(expr, boolean);
        }
        self.truth(expr)
    }

    // Test the operand that decides an `and` or `or` again, without converting
    // the operands to the type of the result.
    fn repeated_truth(
        &mut self,
        expr: ExprNode<'_>,
        boolean: BoolOpNode<'_>,
    ) -> Result<TokenStream> {
        let before = self.bound.clone();
        let or = boolean.op() == HirBoolOp::Or;
        let values = boolean.values();
        let mut operands = Vec::new();
        for (index, &value) in values.iter().enumerate() {
            let reached = self.bound.clone();
            let last = index + 1 == values.len();
            let repeats = !last
                && !value.is_boolop()
                && !self.resolve().is_unreachable(value.range())
                && self.runs_truth(self.ty(&value)?);
            operands.push(if repeats {
                let mut sequence = Sequence::default();
                let (code, ty) = self.expr(value)?;
                let held = sequence.bind(&format!("operand{index}"), code);
                let test = self.truth_of(value.range(), &held, ty)?;
                (test, Some((sequence, held)))
            } else {
                (self.value_truth(value)?, None)
            });
            self.bind_named(&reached, value, Some(!or));
        }
        self.bind_named(&before, expr, None);

        let (mut truth, _) = operands.pop().expect("a boolean operation has operands");
        for (test, held) in operands.into_iter().rev() {
            truth = match held {
                Some((sequence, held)) if or => sequence.value(quote! {
                    if #test { #test } else { drop(#held); #truth }
                }),
                Some((sequence, held)) => sequence.value(quote! {
                    if #test { drop(#held); #truth } else { #test }
                }),
                None if or => quote!((#test || #truth)),
                None => quote!((#test && #truth)),
            };
        }
        Ok(truth)
    }

    // Produce a tagged value for a runtime test, borrowing a tagged local.
    pub(super) fn tagged<'e>(&mut self, expr: impl Into<ExprNode<'e>>) -> Result<TokenStream> {
        let expr = expr.into();
        if let Some(name) = expr.as_name()
            && let Some((place, stored)) = self.stored(name)
            && stored.is_tagged()
        {
            return Ok(place);
        }
        if self.ty(&expr)?.is_tagged() {
            Ok(self.borrowed(expr)?.0)
        } else {
            Ok(boxed(self.observed(expr)?))
        }
    }

    // Formatting and string helpers borrow their inputs, so local names can
    // be used directly even for non-Copy values.
    pub(super) fn borrowed<'e>(&mut self, expr: impl Into<ExprNode<'e>>) -> Result<Typed> {
        let expr = expr.into();
        if let Some(name) = expr.as_name()
            && !matches!(
                self.dynamic.get(&expr.range().into_text_range()),
                Some(Some(_))
            )
        {
            match self.function_value(expr)? {
                Some(function) => Ok(function),
                None => self.read(name, false),
            }
        } else {
            self.expr(expr)
        }
    }

    pub(super) fn string<'e>(&mut self, expr: impl Into<ExprNode<'e>>) -> Result<TokenStream> {
        self.string_operand(&Operand::from_node(expr.into()))
    }

    // Produce a `&str` for a `str` operand. A literal needs no `String`.
    pub(super) fn text<'e>(&mut self, expr: impl Into<ExprNode<'e>>) -> Result<TokenStream> {
        let expr = expr.into();
        if let Some(value) = expr.string_literal() {
            return Ok(quote!(#value));
        }
        let value = self.string(expr)?;
        Ok(quote!(&#value))
    }

    pub(super) fn boxed<'e>(&mut self, expr: impl Into<ExprNode<'e>>) -> Result<TokenStream> {
        Ok(boxed(self.expr(expr)?))
    }

    pub(super) fn expr<'e>(&mut self, expr: impl Into<ExprNode<'e>>) -> Result<Typed> {
        self.expression(expr.into(), Consumption::Typed)
    }

    pub(super) fn expr_id(&mut self, hir_body: &HirBody, id: ExprId) -> Result<Typed> {
        self.hir_expression(hir_body, id, Consumption::Typed)
    }

    pub(super) fn expr_in(&mut self, ctx: ExprContext, id: ExprId) -> Result<Typed> {
        match ctx {
            ExprContext::Body(body, _) => self.expr_id(body, id),
            ExprContext::Shallow(arena, nodes) => {
                self.expr(ExprNode::from_ast(nodes.expr(arena[id].ast)))
            }
        }
    }

    pub(super) fn borrowed_id(&mut self, hir_body: &HirBody, id: ExprId) -> Result<Typed> {
        let node = hir_body.expr(id);
        if let HirExpr::Name { raw, .. } = &node.kind
            && !matches!(
                self.dynamic.get(&node.range.into_text_range()),
                Some(Some(_))
            )
        {
            match self.function_value(ExprNode::from_ast(self.arena.expr(node.ast)))? {
                Some(function) => Ok(function),
                None => self.read(NameNode::from_ast(self.arena.name(*raw)), false),
            }
        } else {
            self.expr_id(hir_body, id)
        }
    }

    pub(super) fn borrowed_in(&mut self, ctx: ExprContext, id: ExprId) -> Result<Typed> {
        match ctx {
            ExprContext::Body(body, _) => self.borrowed_id(body, id),
            ExprContext::Shallow(arena, nodes) => {
                self.borrowed(ExprNode::from_ast(nodes.expr(arena[id].ast)))
            }
        }
    }

    pub(super) fn boxed_in(&mut self, ctx: ExprContext, id: ExprId) -> Result<TokenStream> {
        Ok(boxed(self.expr_in(ctx, id)?))
    }

    pub(super) fn ty_in(&self, ctx: ExprContext, id: ExprId) -> Result<RustType> {
        if let Some(ty) = ctx.node(id).ty {
            return Ok(ty);
        }
        self.ty(&ctx.expr_node(id))
    }

    pub(super) fn numeric_in(&mut self, ctx: ExprContext, id: ExprId) -> Result<TokenStream> {
        self.expected_in(ctx, id, RustType::Number)
    }

    pub(super) fn expected_in(
        &mut self,
        ctx: ExprContext,
        id: ExprId,
        target: RustType,
    ) -> Result<TokenStream> {
        match self.operand_in(ctx, id, target)? {
            Some(value) => self.converted(value, target, ctx.range(id).start()),
            None => Ok(mismatch()),
        }
    }

    // Report whether `id` is a class or a scalar, or a display of those.
    pub(super) fn holds_no_object_in(&self, ctx: ExprContext, id: ExprId) -> bool {
        if let ExprContext::Body(..) = ctx {
            match &ctx.node(id).kind {
                HirExpr::Tuple { elts, .. }
                | HirExpr::List { elts, .. }
                | HirExpr::Set { elts, .. } => {
                    return elts.iter().all(|&item| self.holds_no_object_in(ctx, item));
                }
                _ => return scalar_holds_no_object(&self.ty_in(ctx, id)),
            }
        }
        self.holds_no_object_ast(ctx.expr_node(id))
    }

    fn holds_no_object_ast(&self, expr: ExprNode<'_>) -> bool {
        let Some(items) = expr.collection_elts() else {
            return scalar_holds_no_object(&self.ty(&expr));
        };
        items.into_iter().all(|item| self.holds_no_object_ast(item))
    }

    pub(super) fn observed<'e>(&mut self, expr: impl Into<ExprNode<'e>>) -> Result<Typed> {
        self.expression(expr.into(), Consumption::Tagged)
    }

    // Convert a value of type `Any` to the type that the code around `expr` takes.
    fn checked_use(&self, expr: ExprNode<'_>, value: Typed) -> Result<Typed> {
        let Some((target, admitted)) =
            resolve_types::dynamic_target(&self.resolve(), &self.dynamic, expr.range())?
        else {
            return Ok(value);
        };
        let admitted = admitted.map(render_admitted);
        conforming(boxed(value), target, admitted.as_ref())
    }

    fn hir_expression(
        &mut self,
        hir_body: &HirBody,
        id: ExprId,
        consumption: Consumption,
    ) -> Result<Typed> {
        let node = hir_body.expr(id);
        self.wrap_expression(node, ExprContext::Body(hir_body, self.arena), consumption)
    }

    fn expression(&mut self, expr: ExprNode<'_>, consumption: Consumption) -> Result<Typed> {
        let mut nodes_arena = NodeArena::default();
        let mut arena = Arena::new();
        let id = hir_expr::lower_shallow(&mut nodes_arena, &mut arena, expr.as_ast());
        self.wrap_expression(
            &arena[id],
            ExprContext::Shallow(&arena, &nodes_arena),
            consumption,
        )
    }

    fn wrap_expression(
        &mut self,
        node: &HirExprNode,
        ctx: ExprContext,
        consumption: Consumption,
    ) -> Result<Typed> {
        let expr_node = ExprNode::from_ast(ctx.arena().expr(node.ast));
        let (value, ty) = match self.function_value(expr_node)? {
            Some(function) => function,
            None => self.emit_hir_expr(node, ctx, consumption)?,
        };
        let (value, ty) = self.checked_use(expr_node, (value, ty))?;
        let value = if node.kind.is_literal() {
            value
        } else if node.kind.is_allocation() {
            Operations::allocate(value)
        } else {
            Operations::owned(value)
        };
        Ok((value, ty))
    }

    #[allow(clippy::too_many_lines)]
    fn emit_hir_expr(
        &mut self,
        node: &HirExprNode,
        ctx: ExprContext,
        consumption: Consumption,
    ) -> Result<Typed> {
        let nodes = ctx.arena();
        let ast_expr = nodes.expr(node.ast);
        let inferred = match node.ty {
            Some(ty) => ty,
            None => self.ty(ast_expr)?,
        };
        let code = match &node.kind {
            HirExpr::Number(n) => return Ok(literal(n)),
            HirExpr::Bool(value) => quote!(#value),
            HirExpr::String(s) => {
                let value = nodes.string(*s).value.to_str();
                quote!(String::from(#value))
            }
            HirExpr::Bytes(b) => {
                let value = nodes.bytes(*b).value.bytes().collect::<Vec<_>>();
                let value = Literal::byte_string(&value);
                quote!(PyBytes::new(#value))
            }
            HirExpr::None => quote!(()),
            HirExpr::List { elts, .. } => {
                let elements = self.elements_in(ctx, elts)?;
                quote!(PyList::new(#elements))
            }
            HirExpr::Tuple { elts, .. } => {
                let elements = self.elements_in(ctx, elts)?;
                quote!(PyTuple::new(#elements))
            }
            HirExpr::Slice { lower, upper, step } => {
                return self.emit_slice(ctx, *lower, *upper, *step);
            }
            HirExpr::Dict { items, .. } => self.dict(ctx, items)?,
            HirExpr::ListComp { raw, .. } => {
                self.list_comprehension(ListCompNode::from_ast(nodes.list_comp(*raw)))?
            }
            HirExpr::DictComp { raw, .. } => {
                self.dict_comprehension(DictCompNode::from_ast(nodes.dict_comp(*raw)))?
            }
            HirExpr::SetComp { raw, .. } => {
                self.set_comprehension(SetCompNode::from_ast(nodes.set_comp(*raw)))?
            }
            HirExpr::GeneratorExp { raw, .. } => {
                self.stored_generator(GeneratorNode::from_ast(nodes.generator(*raw)))?
            }
            HirExpr::Set { elts, .. } => self.set_display(ctx, elts)?,
            // Cloning a list or dict handle aliases it, as Python binding does.
            HirExpr::Name { raw, .. } => {
                return self.read(NameNode::from_ast(nodes.name(*raw)), true);
            }
            HirExpr::Call { raw, .. } => {
                return self.call(CallNode::from_ast(nodes.call(*raw)), inferred, consumption);
            }
            HirExpr::Await { raw, .. } => {
                let awaited = nodes.r#await(*raw);
                return self.awaited(
                    awaited,
                    &Operand::Expr(ExprNode::from_ast(&awaited.value)),
                    inferred,
                    consumption,
                );
            }
            HirExpr::Attribute { value, attr, raw } => {
                return self.attribute(
                    ctx,
                    ExprNode::from_ast(ast_expr),
                    *value,
                    attr,
                    AttrNode::from_ast(nodes.attr(*raw)),
                    inferred,
                    consumption,
                );
            }
            HirExpr::Named { raw, .. } => {
                return self.named(NamedExprNode::from_ast(nodes.named_expr(*raw)));
            }
            HirExpr::Subscript { raw, .. } => {
                return self.item(
                    SubscriptSite(SubscriptNode::from_ast(nodes.subscript(*raw))),
                    inferred,
                    consumption,
                );
            }
            HirExpr::UnaryOp {
                op: HirUnaryOp::Not,
                operand,
                ..
            } => {
                let test = self.value_truth(ctx.expr_node(*operand))?;
                quote!((!#test))
            }
            HirExpr::UnaryOp { op, operand, .. } => {
                return self.unary(ctx, ExprNode::from_ast(ast_expr), *op, *operand, inferred);
            }
            HirExpr::BinOp {
                left, op, right, ..
            } => return self.binary(ctx, node.range, *op, *left, *right, inferred),
            HirExpr::BoolOp { raw, .. } if inferred == Bool => self.boolean(
                ExprNode::from_ast(ast_expr),
                BoolOpNode::from_ast(nodes.bool_op(*raw)),
                BooleanContext::Value,
            )?,
            HirExpr::BoolOp { raw, .. } => {
                return self.chosen(
                    ExprNode::from_ast(ast_expr),
                    BoolOpNode::from_ast(nodes.bool_op(*raw)),
                    inferred,
                );
            }
            HirExpr::Compare { ops, operands, .. } => {
                self.comparison(ctx, node.range, ops, operands)?
            }
            HirExpr::IfExp {
                test, body, orelse, ..
            } => {
                return self.choice(
                    ctx,
                    ExprNode::from_ast(ast_expr),
                    *test,
                    *body,
                    *orelse,
                    inferred,
                );
            }
            HirExpr::FString { parts } => self.fstring(ctx, parts)?,
            HirExpr::Yield { raw, .. } => {
                let item = nodes.r#yield(*raw);
                return self.sent(
                    item,
                    item.value
                        .as_deref()
                        .map(|expr| Operand::Expr(ExprNode::from_ast(expr)))
                        .as_ref(),
                    inferred,
                );
            }
            HirExpr::YieldFrom { raw, .. } => {
                let delegation = nodes.yield_from(*raw);
                return self.delegated(
                    delegation,
                    &Operand::Expr(ExprNode::from_ast(&delegation.value)),
                    inferred,
                );
            }
            _ => bail!(
                "{}: unsupported expression",
                self.location(node.range.start())
            ),
        };
        Ok((code, inferred))
    }

    fn emit_slice(
        &mut self,
        ctx: ExprContext,
        lower: Option<ExprId>,
        upper: Option<ExprId>,
        step: Option<ExprId>,
    ) -> Result<Typed> {
        let mut bound = |id: Option<ExprId>| -> Result<TokenStream> {
            id.map_or_else(|| Ok(quote!(Value::None)), |id| self.boxed_in(ctx, id))
        };
        let (lower, upper, step) = (bound(lower)?, bound(upper)?, bound(step)?);
        Ok((quote!(PySlice::new(#lower, #upper, #step)), RustType::Slice))
    }

    // Emit a conditional expression as the type that `widest` gives.
    fn choice(
        &mut self,
        ctx: ExprContext,
        expr: ExprNode<'_>,
        test: ExprId,
        body: ExprId,
        orelse: ExprId,
        inferred: RustType,
    ) -> Result<Typed> {
        let before = self.bound.clone();
        let test_node = ctx.expr_node(test);
        let test = self.truth(test_node)?;
        self.bind_named(&before, test_node, Some(true));
        let body_val = self.operand_in(ctx, body, inferred)?;
        self.bind_named(&before, test_node, Some(false));
        let orelse_val = self.operand_in(ctx, orelse, inferred)?;
        self.bind_named(&before, expr, None);

        let ty = widest(inferred, [&body_val, &orelse_val]);
        let convert = |operand: Option<Typed>, at: Offset| {
            operand.map_or(Ok(mismatch()), |value| self.converted(value, ty, at))
        };
        let body = convert(body_val, ctx.range(body).start())?;
        let orelse = convert(orelse_val, ctx.range(orelse).start())?;
        Ok((quote!((if #test { #body } else { #orelse })), ty))
    }

    fn operand_in(
        &mut self,
        ctx: ExprContext,
        id: ExprId,
        target: RustType,
    ) -> Result<Option<Typed>> {
        if self.resolve().is_unreachable(ctx.range(id)) {
            return Ok(None);
        }
        let value = if target == RustType::Iterable {
            self.iterable(&Operand::from_node(ctx.expr_node(id)))?
        } else {
            self.expr_in(ctx, id)?
        };
        Ok(Some(value))
    }

    // Emit an expression that `target` holds, unless it never runs.
    fn operand(&mut self, expr: ExprNode<'_>, target: RustType) -> Result<Option<Typed>> {
        if self.resolve().is_unreachable(expr.range()) {
            return Ok(None);
        }
        let value = if target == RustType::Iterable {
            self.iterable(&Operand::from_node(expr))?
        } else {
            self.expr(expr)?
        };
        Ok(Some(value))
    }

    // Emit an `and` or `or` whose value is one of its operands: the first one
    // whose truth decides the result, or the last.
    fn chosen(
        &mut self,
        expr: ExprNode<'_>,
        boolean: BoolOpNode<'_>,
        inferred: RustType,
    ) -> Result<Typed> {
        let before = self.bound.clone();
        let or = boolean.op() == HirBoolOp::Or;
        let values = boolean.values();
        let mut operands = Vec::new();
        for (index, &value) in values.iter().enumerate() {
            let reached = self.bound.clone();
            let mut sequence = Sequence::default();
            let mut test = TokenStream::new();
            let mut release = TokenStream::new();
            let mut operand = self.operand(value, inferred)?;
            if let Some((code, ty)) = &mut operand
                && index + 1 < values.len()
            {
                let held = sequence.bind(&format!("operand{index}"), code.clone());
                test = self.truth_of(value.range(), &held, *ty)?;
                // Python releases an operand that does not decide the result
                // before it evaluates the next one.
                if !ty.is_copy() {
                    release = quote!(drop(#held););
                }
                *code = held;
                // `or` gives an operand only when it is true, so not `None`.
                if let RustType::Optional(inner) = *ty
                    && or
                    && !matches!(inferred, RustType::Optional(_))
                {
                    (*code, *ty) = (quote!(#code.unwrap()), *inner);
                }
            }
            self.bind_named(&reached, value, Some(!or));
            operands.push((sequence, test, release, operand, value.start()));
        }
        self.bind_named(&before, expr, None);

        let ty = widest(
            inferred,
            operands.iter().map(|(_, _, _, operand, _)| operand),
        );
        let mut chosen = None;
        for (sequence, test, release, operand, at) in operands.into_iter().rev() {
            let Some(operand) = operand else {
                chosen = Some(mismatch());
                continue;
            };
            // ty leaves out an operand that its literal type rules out as the
            // result, so the operand may not convert.
            let value = match self.converted(operand, ty, at) {
                Err(error) if error.is::<Mismatch>() => {
                    return Err(Unsupported::operation(
                        &expr,
                        format!(
                            "`{}` with a result of type `{}` that leaves out an operand",
                            if or { "or" } else { "and" },
                            self.python_type(expr.as_ast())
                        ),
                    ));
                }
                value => value?,
            };
            chosen = Some(match chosen {
                None => value,
                Some(rest) if or => {
                    sequence.value(quote!(if #test { #value } else { #release #rest }))
                }
                Some(rest) => sequence.value(quote!(if #test { #release #rest } else { #value })),
            });
        }
        Ok((chosen.expect("a boolean operation has operands"), ty))
    }

    fn boolean(
        &mut self,
        expr: ExprNode<'_>,
        boolean: BoolOpNode<'_>,
        context: BooleanContext,
    ) -> Result<TokenStream> {
        let join = match boolean.op() {
            HirBoolOp::And => quote!(&&),
            HirBoolOp::Or => quote!(||),
        };
        let before = self.bound.clone();
        let mut tests = Vec::new();
        for (index, value) in boolean.values().into_iter().enumerate() {
            let reached = self.bound.clone();
            let test = match context {
                BooleanContext::Condition => self.truth(value)?,
                BooleanContext::Value => self.expected(value, Bool)?,
            };
            self.bind_named(&reached, value, Some(boolean.op() == HirBoolOp::And));
            tests.push(if index == 0 {
                test
            } else {
                quote!(#join #test)
            });
        }
        self.bind_named(&before, expr, None);
        Ok(quote!((#(#tests)*)))
    }

    fn unary(
        &mut self,
        ctx: ExprContext,
        expr: ExprNode<'_>,
        op: HirUnaryOp,
        operand: ExprId,
        inferred: RustType,
    ) -> Result<Typed> {
        if let Some(value) = builtins::signed_literal(expr.as_ast()) {
            return Ok((quote!(PyInt::from(#value)), RustType::Int));
        }
        let (value, ty) = self.expr_in(ctx, operand)?;
        if ty.receivers().is_some()
            && let Some(dunder) = op.dunder()
        {
            let label = format!("unary {op}");
            return self.object_unary(expr.range(), dunder, &label, (value, ty), inferred);
        }
        let operand_node = ctx.expr_node(operand);
        Ok(match (op, ty) {
            (HirUnaryOp::UAdd, RustType::Int | F64 | Complex) => (value, ty),
            (HirUnaryOp::USub, RustType::Int) => (quote!((-#value)), ty),
            // A negated literal is never NaN, so it needs no identity.
            (HirUnaryOp::USub, F64 | Complex) if operand_node.is_number_literal() => {
                (quote!((-#value)), ty)
            }
            (HirUnaryOp::USub, F64 | Complex) => (fresh(&quote!(-#value)), ty),
            (HirUnaryOp::UAdd | HirUnaryOp::USub, Bool | RustType::Number) => {
                let number = number((value, ty));
                let code = if op == HirUnaryOp::UAdd {
                    quote!(#number.positive())
                } else {
                    quote!(#number.negative())
                };
                (code, RustType::Number)
            }
            (HirUnaryOp::Invert, RustType::Int | RustType::Number) => {
                let value = convert((value, ty), RustType::Int).expect("a count converts to int");
                (quote!((!#value)), RustType::Int)
            }
            (HirUnaryOp::Invert, _) => {
                return Err(Unsupported::operation(
                    &expr,
                    format!("`~` on `{}`", self.python_type(operand_node.as_ast())),
                ));
            }
            _ => bail!("{}: unsupported unary {op}", self.location(expr.start())),
        })
    }

    #[allow(clippy::too_many_arguments)]
    fn attribute(
        &mut self,
        ctx: ExprContext,
        expr: ExprNode<'_>,
        value: ExprId,
        name: &str,
        attr: AttrNode<'_>,
        inferred: RustType,
        consumption: Consumption,
    ) -> Result<Typed> {
        if inferred == RustType::Class
            && let Some(value) = self.class_expr_value(&Operand::from_node(expr))?
        {
            return Ok(value);
        }
        let value_node = ctx.expr_node(value);
        let value_ast = value_node.as_ast();
        if name == "__name__" && self.ty_in(ctx, value)? == RustType::Class {
            self.only_inspects([value_node]);
            let class = self.expected_in(ctx, value, RustType::Class)?;
            return Ok((quote!(#class.name().to_owned()), RustType::String));
        }
        if name == "__callback__" && self.ty_in(ctx, value)? == RustType::WeakRef {
            self.only_inspects([value_node]);
            let (weak, _) = self.borrowed_in(ctx, value)?;
            return self.widened(
                (quote!(#weak.callback()), RustType::Function.optional()),
                inferred,
                attr.start(),
            );
        }
        if let Some(module) = self.resolve().module_of(value_node) {
            let guard = self.guard_module(value_node)?;
            let read = self.read_global(module, name, inferred, Access::Attribute)?;
            return Ok(imports::guarded(guard, read));
        }
        if let Some(library::Item::Constant { ty, path, call }) =
            library::module_of(&self.model, value_ast)
                .and_then(|module| library::item(&module, name))
        {
            let guard = self.guard_module(value_node)?;
            return Ok(imports::guarded(guard, stdlib::constant(*ty, path, *call)));
        }
        if let Some(read) = self.member(attr, inferred, consumption)? {
            return self.widened(read, inferred, attr.start());
        }
        if matches!(name, "start" | "stop" | "step") {
            match self.ty_in(ctx, value)? {
                RustType::Slice => {
                    let (value, _) = self.borrowed_in(ctx, value)?;
                    let part = format_ident!("{name}");
                    return unbox(quote!(#value.#part()), inferred);
                }
                RustType::Range => {
                    let (value, _) = self.borrowed_in(ctx, value)?;
                    let field = format_ident!("{name}");
                    return Ok((quote!(#value.#field()), RustType::Int));
                }
                _ => {}
            }
        }
        if !matches!(name, "real" | "imag") {
            bail!("{}: unsupported expression", self.location(attr.start()));
        }
        let value = self.numeric_in(ctx, value)?;
        let part = format_ident!("{name}");
        Ok((quote!(#value.#part()), RustType::Number))
    }
}

fn scalar_holds_no_object(ty: &Result<RustType>) -> bool {
    matches!(
        ty,
        Ok(RustType::Class
            | RustType::Coroutine
            | RustType::AsyncGenerator
            | RustType::Future
            | RustType::None
            | Bool
            | RustType::Int
            | F64
            | Complex
            | RustType::String
            | RustType::Bytes
            | RustType::Range)
    )
}

// Mark a native float or complex result as a new object, as `CPython`
// allocates one.
pub(super) fn fresh(code: &TokenStream) -> TokenStream {
    quote!(rt::fresh(#code))
}
