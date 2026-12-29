//! The builtins that read every item of an iterable: `list`, `tuple`, `any`,
//! `all` and `sum`.

use anyhow::{Result, bail};
use proc_macro2::{Ident, TokenStream};
use quote::{format_ident, quote};
use ruff_python_ast::{Expr, ExprCall, Operator};
use ruff_text_size::Ranged;
use ty_python_semantic::types::{KnownClass, Type};

use super::expr::{self, Typed};
use super::functions::boundary;
use super::operands::Operand;
use super::operators::{self, Operation};
use super::{Emitter, Unsupported, ordering, sets};
use crate::{
    analysis::{self, aliases::InferredType, dunder::Dunder},
    rust_type::{self, Class, RustType},
};

impl<'db> Emitter<'_, 'db> {
    // Emit a call of `list`, `tuple`, `any` or `all`.
    pub(super) fn iterable_builtin(
        &mut self,
        node: &impl Ranged,
        name: &str,
        args: &[Operand],
    ) -> Result<Typed> {
        Ok(match (name, args) {
            ("list", []) => (quote!(PyList::new(Vec::new())), RustType::List),
            ("list", [arg]) => {
                let source = self.source_operand(arg)?;
                (quote!(PyList::from_source(#source)?), RustType::List)
            }
            ("tuple", []) => (quote!(PyTuple::new(Vec::new())), RustType::Tuple),
            ("any" | "all", [arg]) => {
                let source = self.source_operand(arg)?;
                let method = format_ident!("{name}");
                (quote!(#source.#method()?), RustType::Bool)
            }
            ("tuple", [arg]) => {
                let source = self.source_operand(arg)?;
                (quote!(PyTuple::from_source(#source)?), RustType::Tuple)
            }
            ("sum", [arg, start @ ..]) => self.sum_value(arg, start.first())?,
            _ => bail!("{}: unsupported {name} call", self.location(node.start())),
        })
    }

    // Emit a call of `sum` as a function value, whose items have no known
    // type. Without `__radd__`, the total keeps the kind of the start.
    fn sum_value(&mut self, iterable: &Operand, start: Option<&Operand>) -> Result<Typed> {
        let start = match start {
            Some(start) => self.value_operand(start)?,
            None => (quote!(PyInt::from(0)), RustType::Int),
        };
        let total = match start.1 {
            ty if ty.is_numeric() => RustType::Number,
            ty @ (RustType::List | RustType::Tuple | RustType::String | RustType::Bytes) => ty,
            _ => {
                return Err(Unsupported::error(
                    &iterable.range(),
                    "unsupported-operation",
                    "`sum` as a function value with a start that is not a number, a list or a tuple",
                    false,
                ));
            }
        };
        if self.defines(Dunder::RAdd) {
            return Err(Unsupported::error(
                &iterable.range(),
                "unsupported-operation",
                "`sum` as a function value in a program that defines `__radd__`",
                false,
            ));
        }
        let source = self.source_operand(iterable)?;
        let start = expr::boxed(start);
        sum_result(quote!(#source.sum(#start, PYTHON)?), total)
    }

    // Emit a call of `sum`. Python evaluates the iterable, then the start,
    // and then calls `iter` on the iterable, so the source is made last.
    pub(super) fn sum(&mut self, call: &ExprCall) -> Result<Typed> {
        let (iterable, start) = match (
            call.arguments.args.as_ref(),
            call.arguments.keywords.as_ref(),
        ) {
            ([iterable], []) => (iterable, None),
            ([iterable], [keyword]) if keyword.arg.as_deref() == Some("start") => {
                (iterable, Some(&keyword.value))
            }
            ([iterable, start], []) => (iterable, Some(start)),
            _ => bail!("{}: unsupported sum call", self.location(call.start())),
        };
        let unsupported = || {
            Unsupported::error(
                &call.range(),
                "unsupported-operation",
                format!("`sum` of `{}` values", self.python_type(call)),
                false,
            )
        };
        let Some(kinds) = self.sum_kinds(call) else {
            return Err(unsupported());
        };
        if kinds.iter().any(|ty| ty.receivers().is_some()) {
            // ty adds the default start to the result, for an empty iterable.
            let mut rest = kinds;
            if start.is_none()
                && let Some(index) = rest.iter().position(|ty| *ty == RustType::Int)
            {
                rest.remove(index);
            }
            let classes = rest
                .into_iter()
                .map(|ty| match ty {
                    RustType::Object(class) => Some(class),
                    _ => None,
                })
                .collect::<Option<Vec<_>>>()
                .ok_or_else(unsupported)?;
            return self.sum_objects(call, iterable, start, classes);
        }
        let start_type = match start {
            Some(start) => self.ty(start)?,
            None => RustType::Int,
        };
        let target = match kinds.as_slice() {
            [RustType::Int] if start_type == RustType::Int => RustType::Int,
            [RustType::F64] if start_type == RustType::F64 => RustType::F64,
            [RustType::Complex] if start_type == RustType::Complex => RustType::Complex,
            // A `str` or `bytes` start raises an error.
            &[ty @ (RustType::List | RustType::Tuple | RustType::String | RustType::Bytes)] => ty,
            _ if kinds.iter().all(|ty| {
                matches!(
                    ty,
                    RustType::Bool
                        | RustType::Int
                        | RustType::F64
                        | RustType::Complex
                        | RustType::Number
                )
            }) =>
            {
                RustType::Number
            }
            _ => return Err(unsupported()),
        };
        let (start_code, start_ty) = self.sum_start(start)?;
        let (value, source) = self.iterable_source(iterable, &format_ident!("iterable"), false)?;
        let start_value = expr::boxed((quote!(start), start_ty));
        let (result, ty) = sum_result(quote!(total), target)?;
        Ok((
            quote!({
                let iterable = #value;
                let start = #start_code;
                let total = #source.sum(#start_value, PYTHON)?;
                #result
            }),
            ty,
        ))
    }

    // Emit a `sum` whose items and totals are objects of
    // one of `classes`. The first item adds to
    // the start with the operator's methods, and each later item adds to the
    // total. An empty source gives the start.
    fn sum_objects(
        &mut self,
        call: &ExprCall,
        iterable: &Expr,
        start: Option<&Expr>,
        classes: Vec<&'static Class>,
    ) -> Result<Typed> {
        let names: Vec<_> = classes.iter().map(|class| class.name.as_str()).collect();
        let name = names.join(" | ");
        let object = rust_type::of_classes(classes);
        let (mut start_code, mut start_ty) = self.sum_start(start)?;
        if start_ty.receivers().is_some()
            && let Some(converted) = expr::convert((start_code.clone(), start_ty), object)
        {
            (start_code, start_ty) = (converted, object);
        }
        let start_name = start.map_or_else(|| "int".to_owned(), |start| self.python_type(start));
        let (value, source) = self.iterable_source(iterable, &format_ident!("iterable"), false)?;
        let operation = Operation {
            range: call.range(),
            kind: analysis::operators::Operation::Binary(Operator::Add),
        };
        let item = |code: TokenStream| -> Result<operators::Operand> {
            let (code, ty) = expr::unbox(code, object)?;
            Ok(operators::Operand {
                code,
                ty,
                name: name.clone(),
            })
        };
        let start_operand = operators::Operand {
            code: quote!(start),
            ty: start_ty,
            name: start_name,
        };
        let (first, _) =
            self.object_binary(operation, start_operand, item(quote!(first))?, object)?;
        let total_operand = operators::Operand {
            code: quote!(total),
            ty: object,
            name: name.clone(),
        };
        let (step, _) =
            self.object_binary(operation, total_operand, item(quote!(item))?, object)?;
        let (empty, total, result) = if start_ty == object {
            (quote!(start), quote!(total), object)
        } else {
            (
                expr::boxed((quote!(start), start_ty)),
                expr::boxed((quote!(total), object)),
                RustType::Value,
            )
        };
        Ok((
            quote!({
                let iterable = #value;
                let start = #start_code;
                let mut items = #source.start()?;
                match items.next() {
                    None => #empty,
                    Some(first) => {
                        let first = first?;
                        let mut total = #first;
                        for item in items {
                            let item = item?;
                            total = #step;
                        }
                        #total
                    }
                }
            }),
            result,
        ))
    }

    // The start of a `sum`, which is `0` unless the call gives one.
    fn sum_start(&mut self, start: Option<&Expr>) -> Result<Typed> {
        match start {
            Some(start) => self.expr(start),
            None => Ok((quote!(PyInt::from(0)), RustType::Int)),
        }
    }

    // The value of an iterable, and the source that starts its pass from the
    // variable `name`, which the caller binds to the value. Python evaluates
    // every argument before it calls `iter` on any of them, so the caller
    // makes the source after that. A generator expression is a chain of its
    // items, unless `stored` says that it outlives the call.
    pub(super) fn iterable_source(
        &mut self,
        iterable: &Expr,
        name: &Ident,
        stored: bool,
    ) -> Result<(TokenStream, TokenStream)> {
        if let Expr::Generator(generator) = iterable
            && !stored
        {
            let items = self.generator_items(generator)?;
            return Ok((items, quote!(Source::fallible(#name))));
        }
        let (value, ty) = self.iterable_value(iterable)?;
        let started = expr::started((quote!(#name), ty), self.shared.next_method);
        let python = Some(self.python_type(iterable));
        let source = sets::typed_source(started, iterable.range(), python)?;
        Ok((value, source))
    }

    // The representation that holds every item of a pass over `iterable`.
    pub(super) fn item_type(&self, iterable: &Expr) -> RustType {
        if let Expr::Call(call) = iterable {
            let builtin = |name| analysis::builtin(&self.model, &call.func, name);
            if builtin("enumerate") || builtin("zip") || self.view_of(call) == Some("items") {
                return RustType::Tuple;
            }
        }
        self.item_types(iterable)
            .into_iter()
            .flatten()
            .map(|ty| self.rust_type(ty).map_or(RustType::Value, boundary))
            .reduce(RustType::join)
            .unwrap_or(RustType::Value)
    }

    // The types of the items of a pass over `iterable`, where ty exposes them.
    // `filter` and `reversed` give items of the iterable that they read, and
    // `map` gives what its function returns.
    pub(super) fn item_types(&self, iterable: &Expr) -> Option<Vec<Type<'db>>> {
        let db = self.model.db();
        let environment = self.model.program_environment();
        match iterable {
            Expr::Generator(generator) => {
                return generator.elt.inferred_type(&self.model).map(|ty| vec![ty]);
            }
            Expr::Call(call) => {
                let builtin = |name| analysis::builtin(&self.model, &call.func, name);
                match call.arguments.args.as_ref() {
                    [iterable] if builtin("reversed") => return self.item_types(iterable),
                    [_, iterable] if builtin("filter") => return self.item_types(iterable),
                    [function, _, ..] if builtin("map") => {
                        return self.mapped_type(function).map(|ty| vec![ty]);
                    }
                    _ if builtin("range") => {
                        return Some(vec![KnownClass::Int.to_instance(db, &environment)]);
                    }
                    _ => {}
                }
                if let Some(view) = self.view_of(call)
                    && let Expr::Attribute(attr) = call.func.as_ref()
                {
                    let index = match view {
                        "keys" => 0,
                        "values" => 1,
                        _ => return None,
                    };
                    let dict = attr.value.inferred_type(&self.model)?;
                    return ordering::arguments(db, &environment, dict, &[KnownClass::Dict], index);
                }
            }
            _ => {}
        }
        self.held_types(iterable.inferred_type(&self.model)?)
    }

    // The type of what a function that `map` calls returns.
    fn mapped_type(&self, function: &Expr) -> Option<Type<'db>> {
        if let Expr::Lambda(lambda) = function {
            return lambda.body.inferred_type(&self.model);
        }
        // ty does not expose what calling a builtin returns.
        let returns = [
            ("str", KnownClass::Str),
            ("repr", KnownClass::Str),
            ("int", KnownClass::Int),
            ("len", KnownClass::Int),
            ("float", KnownClass::Float),
        ];
        let class = returns
            .into_iter()
            .find(|(name, _)| analysis::builtin(&self.model, function, name));
        match class {
            Some((_, class)) => {
                Some(class.to_instance(self.model.db(), &self.model.program_environment()))
            }
            None => self.returned_type(function),
        }
    }

    // The types of the items that a pass over a value of `ty` gives.
    pub(super) fn held_types(&self, ty: Type<'db>) -> Option<Vec<Type<'db>>> {
        let db = self.model.db();
        let environment = self.model.program_environment();
        match self.rust_type(ty) {
            Ok(RustType::String) => Some(vec![KnownClass::Str.to_instance(db, &environment)]),
            Ok(RustType::Bytes) => Some(vec![KnownClass::Int.to_instance(db, &environment)]),
            _ => {
                let classes = [
                    KnownClass::List,
                    KnownClass::Tuple,
                    KnownClass::Set,
                    KnownClass::FrozenSet,
                    KnownClass::Dict,
                    KnownClass::GeneratorType,
                    KnownClass::Generator,
                    KnownClass::Iterator,
                    KnownClass::Iterable,
                ];
                ordering::arguments(db, &environment, ty, &classes, 0)
            }
        }
    }

    // The method that `call` calls when it makes a view of a dict.
    fn view_of<'c>(&self, call: &'c ExprCall) -> Option<&'c str> {
        let Expr::Attribute(attr) = call.func.as_ref() else {
            return None;
        };
        let name = attr.attr.as_str();
        (matches!(name, "keys" | "values" | "items")
            && call.arguments.is_empty()
            && self
                .ty(attr.value.as_ref())
                .is_ok_and(|ty| ty == RustType::Dict))
        .then_some(name)
    }

    // The representations of the types of a `sum`'s result, or `None` when
    // one has none.
    fn sum_kinds(&self, call: &ExprCall) -> Option<Vec<RustType>> {
        let elements = match call.inferred_type(&self.model)? {
            Type::Union(union) => union.elements(self.model.db()).to_vec(),
            ty => vec![ty],
        };
        let mut kinds = Vec::new();
        for element in elements {
            let kind = self.rust_type(element).ok()?;
            if !kinds.contains(&kind) {
                kinds.push(kind);
            }
        }
        Some(kinds)
    }
}

// The value of a `sum`, converted to the representation of its type.
fn sum_result(total: TokenStream, target: RustType) -> Result<Typed> {
    let number = quote!(#total.number()?);
    Ok(match target {
        RustType::Int => (quote!(#number.integer()?), RustType::Int),
        RustType::F64 => (quote!(#number.float()?), RustType::F64),
        RustType::Complex => (quote!(#number.complex()?), RustType::Complex),
        _ => expr::unbox(total, target)?,
    })
}
