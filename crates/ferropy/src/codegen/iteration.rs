//! The iteration protocol, which every construct that iterates goes through.
//!
//! `iterated` evaluates an iterable, and its `Kind` says how a pass over the
//! value starts. Python calls `iter` only after it has evaluated the other
//! operands, so the code between the two can evaluate them. `pass` gives the
//! pass as a Rust iterator that the generated code runs in place. `source` gives
//! the runtime a value that starts its own pass, because it reads some
//! containers in another way than item by item.

use anyhow::Result;
use proc_macro2::{Ident, TokenStream};
use quote::quote;
use ruff_python_ast::Expr;
use ruff_text_size::{Ranged, TextRange};
use ty_python_semantic::types::{KnownClass, Type};

use super::expr::{self, Typed};
use super::functions::boundary;
use super::{Emitter, Unsupported, ordering, stmt};
use crate::analysis::{
    self,
    aliases::InferredType,
    enums::Enumeration,
    iterables::{self, Form},
};
use crate::rust_type::RustType;

// How an evaluated iterable starts a pass.
#[derive(Clone, Copy)]
pub(super) enum Kind<'e> {
    Range,
    // The view that a method of a dict makes, where the value is the dict.
    View(&'e str),
    // The items of a generator expression that its consumer iterates.
    Items,
    Typed(RustType, TextRange),
}

// An iterable that is evaluated, and whose pass has not started.
pub(super) struct Iterated<'e> {
    pub(super) value: TokenStream,
    pub(super) kind: Kind<'e>,
}

// A pass over an iterable, as code for a Rust iterator.
pub(super) struct Pass {
    pub(super) items: TokenStream,
    // The representation of each item.
    pub(super) item: RustType,
    // Whether each step gives a `rt::Result`.
    pub(super) fallible: bool,
}

impl Kind<'_> {
    // The iterable in the variable `name`, for a pass that a call starts. A
    // pass releases an object once `__iter__` has run, but a call keeps its
    // arguments, so the pass takes a handle of its own.
    pub(super) fn handle(self, name: &Ident) -> TokenStream {
        if let Kind::Typed(
            RustType::Object(_) | RustType::Union(_) | RustType::Value | RustType::Iterable,
            _,
        ) = self
        {
            quote!(#name.clone())
        } else {
            quote!(#name)
        }
    }
}

impl Iterated<'_> {
    // The value for a variable to hold until the pass starts.
    pub(super) fn held(&self) -> TokenStream {
        let value = &self.value;
        match self.kind {
            Kind::View(_) => quote!(&#value),
            _ => value.clone(),
        }
    }
}

impl Pass {
    fn new(items: TokenStream, item: RustType, fallible: bool) -> Self {
        Self {
            items,
            item,
            fallible,
        }
    }

    // The items as tagged values, one `rt::Result` for each step.
    pub(super) fn values(&self) -> TokenStream {
        let items = &self.items;
        if self.fallible {
            return items.clone();
        }
        if self.item == RustType::Value {
            return quote!(#items.into_iter().map(Ok));
        }
        let item = expr::boxed((quote!(item), self.item));
        quote!(#items.map(|item| Ok(#item)))
    }
}

impl<'db> Emitter<'_, 'db> {
    pub(super) fn form<'e>(&self, iterable: &'e Expr) -> Form<'e> {
        iterables::form(
            &self.model,
            iterable,
            |value| self.ty(value).is_ok_and(|ty| ty == RustType::Dict),
            |value| self.enumeration(value).is_some(),
        )
    }

    // Evaluate an iterable for a pass.
    pub(super) fn iterated<'e>(&mut self, iterable: &'e Expr) -> Result<Iterated<'e>> {
        let (value, kind) = match self.form(iterable) {
            Form::Range(call) => (self.range(call)?, Kind::Range),
            Form::Generator(generator) => (self.generator_items(generator)?, Kind::Items),
            Form::View(dict, method) => (self.borrowed(dict)?.0, Kind::View(method)),
            Form::Members(class) => {
                let kind = Kind::Typed(RustType::Tuple, iterable.range());
                (self.enum_members(class)?, kind)
            }
            Form::Value if self.ty(iterable)? == RustType::Dict => {
                (self.borrowed(iterable)?.0, Kind::View("keys"))
            }
            Form::Value => {
                let (value, ty) = self.expr(iterable)?;
                (value, Kind::Typed(ty, iterable.range()))
            }
        };
        Ok(Iterated { value, kind })
    }

    // Start a pass over the iterable at `place`, or return `None` for a type
    // that does not iterate.
    pub(super) fn pass(&mut self, kind: Kind, place: TokenStream) -> Result<Option<Pass>> {
        let (ty, range) = match kind {
            Kind::Range => return Ok(Some(Pass::new(place, RustType::Int, false))),
            Kind::View(method) => {
                let view = view(method);
                let items = quote!(#place.view(#view));
                return Ok(Some(Pass::new(items, RustType::Value, true)));
            }
            Kind::Items => return Ok(Some(Pass::new(place, RustType::Value, true))),
            Kind::Typed(ty, range) => (ty, range),
        };
        let (items, item, fallible) = match ty {
            RustType::List | RustType::Tuple => (place, RustType::Value, false),
            RustType::Set | RustType::FrozenSet => (place, RustType::Value, true),
            RustType::Dict => (quote!(#place.view(rt::View::Keys)), RustType::Value, true),
            RustType::String => {
                let place = stmt::ungroup(place);
                let items = quote!(rt::strings::characters(#place));
                (items, RustType::String, false)
            }
            RustType::Bytes => (quote!(#place.integers()), RustType::Int, false),
            RustType::Range => (quote!(#place.iter()), RustType::Int, false),
            RustType::DictView => (quote!(#place.iter()), RustType::Value, true),
            RustType::Iterable => (quote!(#place.start()?), RustType::Value, true),
            RustType::Generator => {
                let (items, _) = expr::started((place, ty), self.shared.next_method);
                (items, RustType::Value, true)
            }
            RustType::Object(_) | RustType::Union(_) => (
                self.object_items(range, (place, ty))?,
                RustType::Value,
                true,
            ),
            RustType::Value => (quote!(rt::object::iterate(#place)?), RustType::Value, true),
            _ => return Ok(None),
        };
        Ok(Some(Pass::new(items, item, fallible)))
    }

    // The source of a pass over the iterable at `place`, whose Python type is
    // `python` when known. It calls the `__iter__` of an object once the runtime
    // reads it, so a call can make the sources of all its arguments first.
    pub(super) fn source(
        &mut self,
        kind: Kind,
        place: TokenStream,
        python: Option<String>,
    ) -> Result<TokenStream> {
        let place = stmt::ungroup(place);
        let range = match kind {
            Kind::Typed(ty, range) => match ty {
                RustType::Generator if self.shared.next_method => {
                    return Ok(quote!(Source::from(rt::Iterable::from(#place))));
                }
                RustType::Set
                | RustType::FrozenSet
                | RustType::Dict
                | RustType::List
                | RustType::Tuple
                | RustType::Range
                | RustType::DictView
                | RustType::Iterable
                | RustType::Generator => return Ok(quote!(Source::from(#place))),
                RustType::Value => return Ok(quote!(Source::from_value(#place)?)),
                RustType::Object(_) | RustType::Union(_) => {
                    let value = expr::boxed((place, ty));
                    return Ok(quote!(Source::from(rt::Iterable::object(#value))));
                }
                _ => range,
            },
            _ => TextRange::default(),
        };
        let Some(pass) = self.pass(kind, place)? else {
            return Err(Unsupported::operation(
                &range,
                python.map_or_else(
                    || "iterating over a value whose type is not proven".to_owned(),
                    |python| format!("iterating over a value of type `{python}`"),
                ),
            ));
        };
        let values = pass.values();
        Ok(quote!(Source::fallible(#values)))
    }

    // The source of an evaluated value.
    pub(super) fn source_of(
        &mut self,
        (value, ty): Typed,
        range: TextRange,
        python: Option<String>,
    ) -> Result<TokenStream> {
        self.source(Kind::Typed(ty, range), value, python)
    }

    // Evaluate an iterable for a source, which can outlive the variables that a
    // pass would borrow. A generator expression is a chain of its items, unless
    // `stored` says that it outlives the call.
    fn owned<'e>(&mut self, iterable: &'e Expr, stored: bool) -> Result<Iterated<'e>> {
        let (value, kind) = match self.form(iterable) {
            Form::Generator(generator) if !stored => {
                (self.generator_items(generator)?, Kind::Items)
            }
            _ => {
                let (value, ty) = self.iterable(iterable)?;
                (value, Kind::Typed(ty, iterable.range()))
            }
        };
        Ok(Iterated { value, kind })
    }

    // The source of an iterable that nothing else is evaluated after.
    pub(super) fn direct_source(&mut self, iterable: &Expr) -> Result<TokenStream> {
        let Iterated { value, kind } = self.owned(iterable, false)?;
        self.source(kind, value, Some(self.python_type(iterable)))
    }

    // The value of an iterable, and the source that reads it from the variable
    // `name`, which the caller binds to the value.
    pub(super) fn iterable_source(
        &mut self,
        iterable: &Expr,
        name: &Ident,
        stored: bool,
    ) -> Result<(TokenStream, TokenStream)> {
        let Iterated { value, kind } = self.owned(iterable, stored)?;
        let place = if stored {
            kind.handle(name)
        } else {
            quote!(#name)
        };
        let source = self.source(kind, place, Some(self.python_type(iterable)))?;
        Ok((value, source))
    }

    // Evaluate a value for an `Iterable` parameter or return. A `range` and
    // a dict view have no representation of their own, so they become
    // iterables where the code passes or returns them. The class of an
    // enumeration becomes a tuple of its members.
    pub(super) fn iterable(&mut self, iterable: &Expr) -> Result<Typed> {
        let code = match self.form(iterable) {
            Form::Range(call) => {
                let range = self.range(call)?;
                quote!(rt::Iterable::from(#range))
            }
            Form::View(dict, method) => {
                let (dict, _) = self.borrowed(dict)?;
                let view = view(method);
                quote!(rt::Iterable::view(#dict.clone(), #view))
            }
            Form::Members(class) => return Ok((self.enum_members(class)?, RustType::Tuple)),
            Form::Generator(_) | Form::Value => return self.expr(iterable),
        };
        Ok((code, RustType::Iterable))
    }

    // The representation that holds every item of a pass over `iterable`.
    pub(super) fn item_type(&self, iterable: &Expr) -> RustType {
        let pairs = match iterable {
            Expr::Call(call) => ["enumerate", "zip"]
                .iter()
                .any(|name| analysis::builtin(&self.model, &call.func, name)),
            _ => false,
        };
        if pairs || matches!(self.form(iterable), Form::View(_, "items")) {
            return RustType::Tuple;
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
        match self.form(iterable) {
            Form::Range(_) => {
                return Some(vec![KnownClass::Int.to_instance(db, &environment)]);
            }
            Form::Generator(generator) => {
                return generator.elt.inferred_type(&self.model).map(|ty| vec![ty]);
            }
            Form::Members(class) => return self.enumeration(class).map(Enumeration::types),
            Form::View(_, "items") => return None,
            Form::View(dict, method) => {
                let dict = dict.inferred_type(&self.model)?;
                let index = usize::from(method == "values");
                return ordering::arguments(db, &environment, dict, &[KnownClass::Dict], index);
            }
            Form::Value => {}
        }
        if let Expr::Call(call) = iterable {
            let builtin = |name| analysis::builtin(&self.model, &call.func, name);
            match call.arguments.args.as_ref() {
                [iterable] if builtin("reversed") => return self.item_types(iterable),
                [_, iterable] if builtin("filter") => return self.item_types(iterable),
                [function, _, ..] if builtin("map") => {
                    return self.mapped_types(function);
                }
                _ => {}
            }
        }
        self.held_types(iterable.inferred_type(&self.model)?)
    }

    // The types of what a function that `map` calls returns.
    fn mapped_types(&self, function: &Expr) -> Option<Vec<Type<'db>>> {
        if let Expr::Lambda(lambda) = function {
            return lambda.body.inferred_type(&self.model).map(|ty| vec![ty]);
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
                let environment = self.model.program_environment();
                Some(vec![class.to_instance(self.model.db(), &environment)])
            }
            None => self.returned_types(function),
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
}

// The runtime's name for the view that a dict method makes.
pub(super) fn view(method: &str) -> TokenStream {
    match method {
        "keys" => quote!(rt::View::Keys),
        "values" => quote!(rt::View::Values),
        _ => quote!(rt::View::Items),
    }
}
