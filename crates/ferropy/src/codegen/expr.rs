use std::collections::HashSet;

use anyhow::{Result, bail};
use proc_macro2::{Delimiter, Literal, TokenStream, TokenTree};
use quote::{format_ident, quote};
use ruff_python_ast::{
    BoolOp, CmpOp, Expr, ExprAttribute, ExprBoolOp, ExprIf, ExprUnaryOp, Int, Number, UnaryOp,
};
use ruff_text_size::{Ranged, TextRange, TextSize};
use ty_python_semantic::types::Type;

use super::sequence::Sequence;
use super::{
    Emitter, Mismatch, Unsupported, classes, functions, imports, operands::Operand,
    projection::Consumption, scope::Access, stdlib, stmt,
};
use crate::analysis::{
    self, aliases::InferredType, dunder::Dunder, exceptions, ownership::Operations,
};
use crate::library;
use crate::rust_type::{
    self,
    RustType::{self, Bool, Complex, Dict, F64, List, Tuple},
};

pub(super) type Typed = (TokenStream, RustType);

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

impl Emitter<'_, '_> {
    // What `annotation` admits, or `None` if unboxing the value checks its
    // class.
    pub(super) fn admitted(&self, annotation: &Expr) -> Option<Admitted> {
        self.admitted_type(annotation.inferred_type(&self.model)?)
    }

    pub(super) fn admitted_type(&self, ty: Type) -> Option<Admitted> {
        let parts = rust_type::elements(self.model.db(), ty);
        let mut kinds = HashSet::new();
        let mut classes = Vec::new();
        let mut narrow = false;
        for part in parts {
            let kind = self.rust_type(part).ok()?;
            let class = match kind {
                Bool => quote!(rt::Class::Bool),
                RustType::Int => quote!(rt::Class::Int),
                F64 => quote!(rt::Class::Float),
                Complex => quote!(rt::Class::Complex),
                RustType::String => quote!(rt::Class::Str),
                RustType::Bytes => quote!(rt::Class::Bytes),
                List => quote!(rt::Class::List),
                Dict => quote!(rt::Class::Dict),
                Tuple => quote!(rt::Class::Tuple),
                RustType::Set => quote!(rt::Class::Set),
                RustType::FrozenSet => quote!(rt::Class::FrozenSet),
                RustType::Slice => quote!(rt::Class::Slice),
                RustType::Range => quote!(rt::Class::Range),
                RustType::DictView => {
                    quote!(
                        rt::Class::DictKeys,
                        rt::Class::DictValues,
                        rt::Class::DictItems
                    )
                }
                RustType::None => quote!(rt::Class::NoneType),
                RustType::Function | RustType::Callable(_) => {
                    // A class, and an object of a class with `__call__`, are callable too.
                    let callable = (0..self.classes.entries.len())
                        .filter(|&class| self.classes.defined(class, Dunder::Call).is_some())
                        .map(classes::description);
                    quote!(
                        rt::Class::Function, rt::Class::BuiltinFunction, rt::Class::Method,
                        rt::Class::Type #(, rt::Class::Program(&#callable))*
                    )
                }
                RustType::Class => quote!(rt::Class::Type),
                RustType::Coroutine => quote!(rt::Class::Coroutine),
                RustType::AsyncGenerator => quote!(rt::Class::AsyncGenerator),
                RustType::Future => {
                    let environment = self.model.program_environment();
                    if rust_type::future(self.model.db(), &environment, part) == Some("Task") {
                        narrow = true;
                        quote!(rt::Class::Program(&rt::asyncio::TASK))
                    } else {
                        quote!(rt::Class::Program(&rt::asyncio::FUTURE))
                    }
                }
                RustType::WeakRef => quote!(rt::Class::WeakRef),
                RustType::Object(class) => {
                    let description = classes::description(class.index);
                    quote!(rt::Class::Program(&#description))
                }
                RustType::Union(union) => {
                    narrow = true;
                    let members = union.members.iter();
                    let members = members.map(|class| classes::description(class.index));
                    quote!(#(rt::Class::Program(&#members)),*)
                }
                RustType::Exception => {
                    let name = exceptions::nearest(&self.model, part)?;
                    narrow |= name != "BaseException";
                    // No value has a class that the runtime lacks.
                    if exceptions::missing(name).is_some() {
                        kinds.insert(kind);
                        continue;
                    }
                    let name = format_ident!("{name}");
                    quote!(rt::Class::Program(rt::ExceptionKind::#name.class()))
                }
                // Any value, or one of a type variable.
                RustType::Value
                | RustType::Number
                | RustType::Optional(_)
                | RustType::Generator
                | RustType::Iterable => return None,
            };
            if kind != RustType::None {
                kinds.insert(kind);
            }
            classes.push(class);
        }
        if kinds.iter().all(|kind| kind.is_numeric()) && kinds.contains(&F64) {
            return (!kinds.contains(&Complex)).then_some(Admitted::Real);
        }
        (narrow || kinds.len() > 1).then(|| Admitted::Classes(quote!(#(#classes),*)))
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
pub(super) fn supports_comparison(op: CmpOp, left: RustType, right: RustType) -> bool {
    let union = |ty| matches!(ty, RustType::Optional(_)) || ty.is_tagged();
    let numeric = left.is_numeric() && right.is_numeric();
    if matches!(op, CmpOp::Eq | CmpOp::NotEq) {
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

pub(super) fn comparator(op: CmpOp) -> TokenStream {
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
        at: TextSize,
    ) -> Result<TokenStream> {
        let found = value.1;
        if target.is_tagged() && found == RustType::Iterable {
            return Err(Unsupported::operation(
                &TextRange::empty(at),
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
                    &TextRange::empty(at),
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
    pub(super) fn truth(&mut self, expr: &Expr) -> Result<TokenStream> {
        if analysis::unreachable(&self.model, expr.range()) {
            return Ok(mismatch());
        }
        if let Expr::BoolOp(boolean) = expr {
            return self.boolean(expr, boolean, BooleanContext::Condition);
        }
        if let Expr::UnaryOp(unary) = expr
            && unary.op == UnaryOp::Not
        {
            let test = self.truth(&unary.operand)?;
            return Ok(quote!((!#test)));
        }
        if let Some(test) = self.iterable_truth(expr)? {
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
    pub(super) fn value_truth(&mut self, expr: &Expr) -> Result<TokenStream> {
        if analysis::unreachable(&self.model, expr.range()) {
            return Ok(mismatch());
        }
        match expr {
            Expr::UnaryOp(unary) if unary.op == UnaryOp::Not => {
                let test = self.value_truth(&unary.operand)?;
                Ok(quote!((!#test)))
            }
            Expr::BoolOp(boolean) if self.runs_truth(self.ty(expr)?) => {
                self.repeated_truth(expr, boolean)
            }
            _ => self.truth(expr),
        }
    }

    // Test the operand that decides an `and` or `or` again, without converting
    // the operands to the type of the result.
    fn repeated_truth(&mut self, expr: &Expr, boolean: &ExprBoolOp) -> Result<TokenStream> {
        let before = self.bound.clone();
        let or = boolean.op == BoolOp::Or;
        let mut operands = Vec::new();
        for (index, value) in boolean.values.iter().enumerate() {
            let reached = self.bound.clone();
            let last = index + 1 == boolean.values.len();
            let repeats = !last
                && !value.is_bool_op_expr()
                && !analysis::unreachable(&self.model, value.range())
                && self.runs_truth(self.ty(value)?);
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
    pub(super) fn tagged(&mut self, expr: &Expr) -> Result<TokenStream> {
        if let Expr::Name(name) = expr
            && let Some((place, stored)) = self.stored(name)
            && stored.is_tagged()
        {
            return Ok(place);
        }
        if self.ty(expr)?.is_tagged() {
            Ok(self.borrowed(expr)?.0)
        } else {
            Ok(boxed(self.observed(expr)?))
        }
    }

    pub(super) fn numeric(&mut self, expr: &Expr) -> Result<TokenStream> {
        self.expected(expr, RustType::Number)
    }

    // Formatting and string helpers borrow their inputs, so local names can
    // be used directly even for non-Copy values.
    pub(super) fn borrowed(&mut self, expr: &Expr) -> Result<Typed> {
        if let Expr::Name(name) = expr
            && !matches!(self.dynamic.get(&expr.range()), Some(Some(_)))
        {
            match self.function_value(expr)? {
                Some(function) => Ok(function),
                None => self.read(name, false),
            }
        } else {
            self.expr(expr)
        }
    }

    pub(super) fn string(&mut self, expr: &Expr) -> Result<TokenStream> {
        self.string_operand(&Operand::Expr(expr))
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

    pub(super) fn expr(&mut self, expr: &Expr) -> Result<Typed> {
        self.expression(expr, Consumption::Typed)
    }

    pub(super) fn observed(&mut self, expr: &Expr) -> Result<Typed> {
        self.expression(expr, Consumption::Tagged)
    }

    // Convert a value of type `Any` to the type that the code around `expr` takes.
    fn checked_use(&self, expr: &Expr, value: Typed) -> Result<Typed> {
        let Some(&Some(target)) = self.dynamic.get(&expr.range()) else {
            return Ok(value);
        };
        let admitted = self.admitted_type(target);
        conforming(boxed(value), self.rust_type(target)?, admitted.as_ref())
    }

    fn expression(&mut self, expr: &Expr, consumption: Consumption) -> Result<Typed> {
        let (value, ty) = match self.function_value(expr)? {
            Some(function) => function,
            None => self.emit_expr(expr, consumption)?,
        };
        let (value, ty) = self.checked_use(expr, (value, ty))?;
        let value = if matches!(
            expr,
            Expr::NumberLiteral(_)
                | Expr::BooleanLiteral(_)
                | Expr::StringLiteral(_)
                | Expr::BytesLiteral(_)
                | Expr::NoneLiteral(_)
        ) {
            value
        } else if matches!(expr, Expr::List(_) | Expr::Dict(_) | Expr::Tuple(_)) {
            Operations::allocate(value)
        } else {
            Operations::owned(value)
        };
        Ok((value, ty))
    }

    fn emit_expr(&mut self, expr: &Expr, consumption: Consumption) -> Result<Typed> {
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
            Expr::BytesLiteral(b) => {
                let value = b.value.bytes().collect::<Vec<_>>();
                let value = Literal::byte_string(&value);
                quote!(PyBytes::new(#value))
            }
            Expr::NoneLiteral(_) => quote!(()),
            Expr::List(list) => {
                let elements = self.elements(&list.elts)?;
                quote!(PyList::new(#elements))
            }
            Expr::Tuple(tuple) => {
                let elements = self.elements(&tuple.elts)?;
                quote!(PyTuple::new(#elements))
            }
            Expr::Slice(slice) => {
                let mut bound = |expr: &Option<Box<Expr>>| -> Result<TokenStream> {
                    expr.as_deref()
                        .map_or_else(|| Ok(quote!(Value::None)), |expr| self.boxed(expr))
                };
                let lower = bound(&slice.lower)?;
                let upper = bound(&slice.upper)?;
                let step = bound(&slice.step)?;
                return Ok((quote!(PySlice::new(#lower, #upper, #step)), RustType::Slice));
            }
            Expr::Dict(dict) => self.dict(dict)?,
            Expr::ListComp(comprehension) => self.list_comprehension(comprehension)?,
            Expr::DictComp(comprehension) => self.dict_comprehension(comprehension)?,
            Expr::SetComp(comprehension) => self.set_comprehension(comprehension)?,
            Expr::Generator(generator) => self.stored_generator(generator)?,
            Expr::Set(set) => self.set_display(set)?,
            // Cloning a list or dict handle aliases it, as Python binding does.
            Expr::Name(name) => return self.read(name, true),
            Expr::Call(call) => return self.call(call, inferred, consumption),
            Expr::Await(awaited) => return self.awaited(awaited, inferred, consumption),
            Expr::Attribute(attr) => return self.attribute(attr, inferred, consumption),
            Expr::Named(named) => return self.named(named),
            Expr::Subscript(sub) => return self.item(sub, inferred, consumption),
            Expr::UnaryOp(unary) if unary.op == UnaryOp::Not => {
                let test = self.value_truth(&unary.operand)?;
                quote!((!#test))
            }
            Expr::UnaryOp(unary) => return self.unary(expr, unary, inferred),
            Expr::BinOp(binary) => return self.binary(binary, inferred),
            Expr::BoolOp(boolean) if inferred == Bool => {
                self.boolean(expr, boolean, BooleanContext::Value)?
            }
            Expr::BoolOp(boolean) => return self.chosen(expr, boolean, inferred),
            Expr::Compare(cmp) => self.comparison(cmp)?,
            Expr::If(choice) => return self.choice(expr, choice, inferred),
            Expr::FString(fstring) => self.fstring(fstring)?,
            Expr::Yield(item) => return self.sent(item, inferred),
            Expr::YieldFrom(delegation) => return self.delegated(delegation, inferred),
            _ => bail!("{}: unsupported expression", self.location(expr.start())),
        };
        Ok((code, inferred))
    }

    // Emit a conditional expression as the type that `widest` gives.
    fn choice(&mut self, expr: &Expr, choice: &ExprIf, inferred: RustType) -> Result<Typed> {
        let before = self.bound.clone();
        let test = self.truth(&choice.test)?;
        self.bind_named(&before, &choice.test, Some(true));
        let body = self.operand(&choice.body, inferred)?;
        self.bind_named(&before, &choice.test, Some(false));
        let orelse = self.operand(&choice.orelse, inferred)?;
        self.bind_named(&before, expr, None);

        let ty = widest(inferred, [&body, &orelse]);
        let convert = |operand: Option<Typed>, at: &Expr| {
            operand.map_or(Ok(mismatch()), |value| {
                self.converted(value, ty, at.start())
            })
        };
        let body = convert(body, &choice.body)?;
        let orelse = convert(orelse, &choice.orelse)?;
        Ok((quote!((if #test { #body } else { #orelse })), ty))
    }

    // Emit an expression that `target` holds, unless it never runs.
    fn operand(&mut self, expr: &Expr, target: RustType) -> Result<Option<Typed>> {
        if analysis::unreachable(&self.model, expr.range()) {
            return Ok(None);
        }
        let value = if target == RustType::Iterable {
            self.iterable(expr)?
        } else {
            self.expr(expr)?
        };
        Ok(Some(value))
    }

    // Emit an `and` or `or` whose value is one of its operands: the first one
    // whose truth decides the result, or the last.
    fn chosen(&mut self, expr: &Expr, boolean: &ExprBoolOp, inferred: RustType) -> Result<Typed> {
        let before = self.bound.clone();
        let or = boolean.op == BoolOp::Or;
        let mut operands = Vec::new();
        for (index, value) in boolean.values.iter().enumerate() {
            let reached = self.bound.clone();
            let mut sequence = Sequence::default();
            let mut test = TokenStream::new();
            let mut release = TokenStream::new();
            let mut operand = self.operand(value, inferred)?;
            if let Some((code, ty)) = &mut operand
                && index + 1 < boolean.values.len()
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
                        expr,
                        format!(
                            "`{}` with a result of type `{}` that leaves out an operand",
                            if or { "or" } else { "and" },
                            self.python_type(expr)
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
        expr: &Expr,
        boolean: &ExprBoolOp,
        context: BooleanContext,
    ) -> Result<TokenStream> {
        let join = match boolean.op {
            BoolOp::And => quote!(&&),
            BoolOp::Or => quote!(||),
        };
        let before = self.bound.clone();
        let mut tests = Vec::new();
        for (index, value) in boolean.values.iter().enumerate() {
            let reached = self.bound.clone();
            let test = match context {
                BooleanContext::Condition => self.truth(value)?,
                BooleanContext::Value => self.expected(value, Bool)?,
            };
            self.bind_named(&reached, value, Some(boolean.op == BoolOp::And));
            tests.push(if index == 0 {
                test
            } else {
                quote!(#join #test)
            });
        }
        self.bind_named(&before, expr, None);
        Ok(quote!((#(#tests)*)))
    }

    fn unary(&mut self, expr: &Expr, unary: &ExprUnaryOp, inferred: RustType) -> Result<Typed> {
        if let Some(value) = signed_literal(expr) {
            return Ok((quote!(PyInt::from(#value)), RustType::Int));
        }
        let (value, ty) = self.expr(&unary.operand)?;
        if ty.receivers().is_some()
            && let Some(dunder) = analysis::operators::unary_method(unary.op)
        {
            let label = format!("unary {}", unary.op);
            return self.object_unary(expr.range(), dunder, &label, (value, ty), inferred);
        }
        Ok(match (unary.op, ty) {
            (UnaryOp::UAdd, RustType::Int | F64 | Complex) => (value, ty),
            (UnaryOp::USub, RustType::Int) => (quote!((-#value)), ty),
            // A negated literal is never NaN, so it needs no identity.
            (UnaryOp::USub, F64 | Complex) if matches!(*unary.operand, Expr::NumberLiteral(_)) => {
                (quote!((-#value)), ty)
            }
            (UnaryOp::USub, F64 | Complex) => (fresh(&quote!(-#value)), ty),
            (UnaryOp::UAdd | UnaryOp::USub, Bool | RustType::Number) => {
                let number = number((value, ty));
                let code = if unary.op == UnaryOp::UAdd {
                    quote!(#number.positive())
                } else {
                    quote!(#number.negative())
                };
                (code, RustType::Number)
            }
            (UnaryOp::Invert, RustType::Int | RustType::Number) => {
                let value = convert((value, ty), RustType::Int).expect("a count converts to int");
                (quote!((!#value)), RustType::Int)
            }
            (UnaryOp::Invert, _) => {
                return Err(Unsupported::operation(
                    expr,
                    format!("`~` on `{}`", self.python_type(&unary.operand)),
                ));
            }
            _ => bail!(
                "{}: unsupported unary {}",
                self.location(expr.start()),
                unary.op
            ),
        })
    }

    fn attribute(
        &mut self,
        attr: &ExprAttribute,
        inferred: RustType,
        consumption: Consumption,
    ) -> Result<Typed> {
        if inferred == RustType::Class
            && let Some(value) = self.class_expr_value(&Expr::Attribute(attr.clone()))?
        {
            return Ok(value);
        }
        if attr.attr.as_str() == "__name__" && self.ty(attr.value.as_ref())? == RustType::Class {
            self.only_inspects([attr.value.as_ref()]);
            let class = self.expected(&attr.value, RustType::Class)?;
            return Ok((quote!(#class.name().to_owned()), RustType::String));
        }
        if attr.attr.as_str() == "__callback__"
            && self.ty(attr.value.as_ref())? == RustType::WeakRef
        {
            self.only_inspects([attr.value.as_ref()]);
            let (weak, _) = self.borrowed(&attr.value)?;
            return self.widened(
                (quote!(#weak.callback()), RustType::Function.optional()),
                inferred,
                attr.start(),
            );
        }
        if let Some(module) = self.program.module_of(self.module, &attr.value) {
            let guard = self.guard_module(&attr.value)?;
            let name = attr.attr.as_str();
            let read = self.read_global(module, name, inferred, Access::Attribute)?;
            return Ok(imports::guarded(guard, read));
        }
        if let Some(library::Item::Constant { ty, path, call }) =
            library::module_of(&self.model, &attr.value)
                .and_then(|module| library::item(&module, &attr.attr))
        {
            let guard = self.guard_module(&attr.value)?;
            return Ok(imports::guarded(guard, stdlib::constant(*ty, path, *call)));
        }
        if let Some(read) = self.member(attr, inferred, consumption)? {
            return self.widened(read, inferred, attr.start());
        }
        if matches!(attr.attr.as_str(), "start" | "stop" | "step") {
            match self.ty(attr.value.as_ref())? {
                RustType::Slice => {
                    let (value, _) = self.borrowed(&attr.value)?;
                    let part = format_ident!("{}", attr.attr.as_str());
                    return unbox(quote!(#value.#part()), inferred);
                }
                RustType::Range => {
                    let (value, _) = self.borrowed(&attr.value)?;
                    let field = format_ident!("{}", attr.attr.as_str());
                    return Ok((quote!(#value.#field()), RustType::Int));
                }
                _ => {}
            }
        }
        if !matches!(attr.attr.as_str(), "real" | "imag") {
            bail!("{}: unsupported expression", self.location(attr.start()));
        }
        let value = self.numeric(&attr.value)?;
        let part = format_ident!("{}", attr.attr.as_str());
        Ok((quote!(#value.#part()), RustType::Number))
    }
}

// Mark a native float or complex result as a new object, as `CPython`
// allocates one.
pub(super) fn fresh(code: &TokenStream) -> TokenStream {
    quote!(rt::fresh(#code))
}

// The AST stores the minus sign separately, so the magnitude of i64::MIN
// is the one supported positive operand that does not itself fit in i64.
pub(crate) fn signed_literal(expr: &Expr) -> Option<i64> {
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
