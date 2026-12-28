//! The builtins and methods that order values, which the runtime's `order`
//! module runs.

use anyhow::{Result, bail};
use proc_macro2::TokenStream;
use quote::{format_ident, quote};
use ruff_python_ast::{CmpOp, Expr, ExprAttribute, ExprCall};
use ruff_text_size::Ranged;
use ty_python_core::definition::{Definition, DefinitionKind};
use ty_python_semantic::types::{KnownClass, ProgramEnvironment, Type, UnionType, ide_support};
use ty_python_semantic::{Db, ImportAliasResolution, SemanticModel};

use super::expr::{self, Typed};
use super::{Emitter, Unsupported};
use crate::analysis::{
    self,
    aliases::{self, InferredType},
    operators,
};
use crate::program::{Module, Program};
use crate::rust_type::{self, RustType};

// Report whether the runtime orders the values of a type as `<` does:
// numbers other than `complex`, strings, and lists and tuples of such
// values, where `<` raises `CPython`'s type error for values of two kinds.
// `Never` has no values to compare, as in an empty tuple. A tuple's type
// argument joins its element types, which is enough, since the runtime
// orders any mix of orderable values as `<` does. A recursive type is
// rejected, since its values may contain themselves.
//
// An object is orderable when its methods accept every value that it can meet.
// ty does not check this, since the protocol of `sorted` takes any parameter
// and lists compare without regard to their elements. A union holds at most
// one class, and the elements of a tuple count as a union.
// TODO: Check a tuple's elements by position once ty exposes their types.
impl<'db> Emitter<'_, 'db> {
    fn orderable(&self, op: CmpOp, ty: Type<'db>) -> bool {
        self.orderable_within(op, ty, &mut Vec::new())
    }

    // Collect the types of the values that ordering a value of `ty` can reach:
    // `ty` itself, or the elements of lists and tuples at any depth. A list or
    // tuple in a union counts too, since the other members can meet it.
    fn leaves(&self, ty: Type<'db>, enclosing: &mut Vec<Type<'db>>, leaves: &mut Vec<Type<'db>>) {
        let ty = aliases::expand(self.model.db(), ty);
        if enclosing.contains(&ty) {
            return;
        }
        enclosing.push(ty);
        let members = rust_type::elements(self.model.db(), ty);
        for &member in &members {
            let items = self.sequence_items(member);
            if items.is_none() || members.len() > 1 {
                leaves.push(member);
            }
            for item in items.into_iter().flatten() {
                self.leaves(item, enclosing, leaves);
            }
        }
        enclosing.pop();
    }

    // The element types of a list or tuple, or of each one in a union of them.
    fn sequence_items(&self, ty: Type<'db>) -> Option<Vec<Type<'db>>> {
        let environment = self.model.program_environment();
        let classes = [KnownClass::List, KnownClass::Tuple];
        arguments(self.model.db(), &environment, ty, &classes, 0)
    }

    // Report a comparison of two lists or tuples that hold objects whose
    // methods may not accept each other.
    pub(super) fn check_ordered_pair(&self, op: CmpOp, left: &Expr, right: &Expr) -> Result<()> {
        // Displays of one length compare their elements by position.
        if let (Expr::Tuple(a), Expr::Tuple(b)) = (left, right)
            && a.len() == b.len()
            && !a.iter().chain(b).any(Expr::is_starred_expr)
        {
            return a
                .iter()
                .zip(b)
                .try_for_each(|(a, b)| self.check_ordered_pair(op, a, b));
        }
        // An empty list has no element to order with those of another list.
        let list = |expr: &Expr| self.ty(expr).is_ok_and(|ty| ty == RustType::List);
        let empty = |expr: &Expr| matches!(expr, Expr::List(list) if list.is_empty());
        if (empty(left) || empty(right)) && list(left) && list(right) {
            return Ok(());
        }
        let (Some(a), Some(b)) = (
            left.inferred_type(&self.model),
            right.inferred_type(&self.model),
        ) else {
            return Ok(());
        };
        let db = self.model.db();
        let environment = self.model.program_environment();
        let both = UnionType::from_two_elements(db, &environment, a, b);
        let mut leaves = Vec::new();
        self.leaves(both, &mut Vec::new(), &mut leaves);
        let proven = leaves.iter().all(|&leaf| match self.rust_type(leaf) {
            Ok(RustType::Object(_)) => self.orderable(op, both),
            // A value of these types can be an object of any class, which can
            // meet any other value of the type.
            Ok(RustType::Value | RustType::Union(_) | RustType::Exception) => {
                self.accept(op, 0..self.classes.entries.len(), &leaves)
            }
            _ => true,
        });
        if proven {
            return Ok(());
        }
        Err(Unsupported::error(
            left,
            "unsupported-operation",
            format!(
                "ordering `{}` values with `{op}`",
                both.display(db, &environment)
            ),
            false,
        ))
    }

    fn orderable_within(&self, op: CmpOp, ty: Type<'db>, enclosing: &mut Vec<Type<'db>>) -> bool {
        let db = self.model.db();
        let environment = self.model.program_environment();
        let ty = aliases::expand(db, ty);
        if rust_type::contains_dynamic(db, ty) || enclosing.contains(&ty) {
            return false;
        }
        let scalar = |ty: Type<'db>| {
            [
                KnownClass::Int,
                KnownClass::Float,
                KnownClass::Str,
                KnownClass::Bytes,
            ]
            .into_iter()
            .any(|class| ty.is_assignable_to(db, &environment, class.to_instance(db, &environment)))
        };
        let members = rust_type::elements(self.model.db(), ty);
        let mut object = None;
        let mut items = Vec::new();
        for &member in &members {
            if let Ok(RustType::Object(class)) = self.rust_type(member) {
                if object.replace(class.index).is_some() {
                    return false;
                }
            } else if !scalar(member) {
                let Some(types) = self.sequence_items(member) else {
                    return false;
                };
                items.extend(types);
            }
        }
        if object
            .is_some_and(|class| !self.accept(op, self.program.classes.family(class), &members))
        {
            return false;
        }
        // Two sequences of a union can meet, and then so do their elements.
        let Some(items) = items
            .into_iter()
            .reduce(|a, b| UnionType::from_two_elements(db, &environment, a, b))
        else {
            return true;
        };
        enclosing.push(ty);
        let orderable = self.orderable_within(op, items, enclosing);
        enclosing.pop();
        orderable
    }

    // Report whether the methods that `op` can call on an object of one of
    // `classes` accept a value of each type in `others`.
    fn accept(
        &self,
        op: CmpOp,
        mut classes: impl Iterator<Item = usize>,
        others: &[Type<'db>],
    ) -> bool {
        let db = self.model.db();
        let environment = self.model.program_environment();
        let program = self.program;
        let Some((forward, swapped)) = operators::ordering_methods(op) else {
            return false;
        };
        let accepts = |owner: usize, annotation: &Expr| {
            let model = &program.modules[self.classes.entries[owner].module].model;
            let Some(parameter) = annotation.inferred_type(model) else {
                return false;
            };
            let scope = program.classes.scope(Some(owner));
            let represented = rust_type::to_rust_type(db, &environment, scope, parameter);
            others.iter().all(|&other| {
                // `Self` is a type variable, which only its class represents.
                other.is_assignable_to(db, &environment, parameter)
                    || matches!(
                        (&represented, self.rust_type(other)),
                        (Ok(RustType::Object(base)), Ok(RustType::Object(class))) if base.holds(class)
                    )
            })
        };
        classes.all(|concrete| {
            [forward, swapped].into_iter().all(|name| {
                self.classes
                    .defined(concrete, name)
                    .is_none_or(|(owner, def)| {
                        def.parameters
                            .iter_non_variadic_params()
                            .nth(1)
                            .and_then(|parameter| parameter.annotation())
                            .is_none_or(|annotation| accepts(owner, annotation))
                    })
            })
        })
    }
}

// The type argument at `index` of each member of a union of instances of
// `classes`, as the element types of a union of lists.
pub(super) fn arguments<'db>(
    db: &'db dyn Db,
    environment: &ProgramEnvironment<'db>,
    ty: Type<'db>,
    classes: &[KnownClass],
    index: usize,
) -> Option<Vec<Type<'db>>> {
    let argument = |ty: Type<'db>| {
        classes
            .iter()
            .find_map(|&class| rust_type::specialization(db, environment, ty, class))
            .and_then(|specialization| specialization.types(db).get(index).copied())
    };
    match ty {
        Type::Union(union) => union.elements(db).iter().map(|&ty| argument(ty)).collect(),
        _ => argument(ty).map(|ty| vec![ty]),
    }
}

// The types of the keys a `key` function's body returns, element by element
// for a tuple display, whose elements are compared in turn.
fn key_types<'db>(model: &SemanticModel<'db>, body: &Expr) -> Option<Vec<Type<'db>>> {
    match body {
        Expr::Tuple(tuple) => tuple.elts.iter().try_fold(Vec::new(), |mut types, elt| {
            types.extend(key_types(model, elt)?);
            Some(types)
        }),
        _ => body.inferred_type(model).map(|ty| vec![ty]),
    }
}

// The keyword arguments of an ordering call. A `key` of `None` is no key.
#[derive(Default)]
struct Keywords<'a> {
    default: Option<&'a Expr>,
    reverse: Option<&'a Expr>,
    key: Option<&'a Expr>,
    // Whether `key` comes before the other keyword, which Python evaluates
    // in that order.
    key_first: bool,
}

impl Keywords<'_> {
    // Order `other`, which evaluates the other keyword, and the statements
    // that run where the key is, as they appear in the call.
    fn ordered(&self, setup: &TokenStream, other: &TokenStream) -> TokenStream {
        if self.key_first {
            quote!(#setup #other)
        } else {
            quote!(#other #setup)
        }
    }
}

// Where `min`, `max` and `sorted` read their values from, once the iterable
// itself is evaluated.
enum Source {
    Values,
    Boxed,
    Range,
    Characters,
    Bytes,
    Set,
    View(&'static str),
    Generator,
}

impl Source {
    // Iterate the evaluated iterable.
    fn iterate(&self, iterable: &TokenStream) -> TokenStream {
        match self {
            Self::Values => iterable.clone(),
            Self::Boxed => quote!(#iterable.sequence_iter()?),
            Self::Range => quote!(#iterable.map(Value::from)),
            Self::Characters => quote!(rt::strings::characters(#iterable).map(Value::from)),
            Self::Bytes => quote!(#iterable.integers().map(Value::from)),
            Self::Set => quote!(#iterable.into_iter().collect::<rt::Result<Vec<Value>>>()?),
            Self::View(view) => {
                let view = format_ident!("{view}");
                quote!(#iterable.view(rt::View::#view).collect::<rt::Result<Vec<Value>>>()?)
            }
            Self::Generator => quote!(#iterable.collect::<rt::Result<Vec<Value>>>()?),
        }
    }

    // Iterate the evaluated iterable one fallible value at a time, as a
    // comparison that raises or a `key` function that changes the iterable
    // observes.
    fn items(&self, iterable: &TokenStream) -> TokenStream {
        match self {
            Self::Values => quote!(#iterable.into_iter().map(Ok)),
            Self::Boxed => quote!(#iterable.sequence_iter()?.map(Ok)),
            Self::Range => quote!(#iterable.map(|value| Ok(Value::from(value)))),
            Self::Characters => {
                quote!(rt::strings::characters(#iterable).map(|value| Ok(Value::from(value))))
            }
            Self::Bytes => quote!(#iterable.integers().map(|byte| Ok(Value::from(byte)))),
            Self::Set => quote!(#iterable.into_iter()),
            Self::View(view) => {
                let view = format_ident!("{view}");
                quote!(#iterable.view(rt::View::#view))
            }
            Self::Generator => iterable.clone(),
        }
    }
}

impl<'db> Emitter<'_, 'db> {
    // Emit `min` or `max` over one iterable, with an optional default, or
    // over two or more arguments.
    pub(super) fn extreme(
        &mut self,
        call: &ExprCall,
        name: &str,
        inferred: RustType,
    ) -> Result<Typed> {
        let keywords = self.keywords(call, &["default", "key"])?;
        let suffix = if keywords.key.is_some() { "_by" } else { "" };
        let function = format_ident!("{name}{suffix}");
        let code = match call.arguments.args.as_ref() {
            [iterable] => {
                let keyed = keywords.key.is_some();
                let (iterable, source, items) =
                    self.ordered_iterable(call, iterable, name, keyed)?;
                let (setup, key) = self.key(call, keywords.key, name, items)?;
                let values = source.items(&quote!(values));
                let arguments = key.into_iter().collect::<Vec<_>>();
                // CPython evaluates the default before it iterates.
                if let Some(default) = keywords.default {
                    let default = self.boxed(default)?;
                    let function = format_ident!("{name}{suffix}_or");
                    let statements = keywords.ordered(&setup, &quote!(let default = #default;));
                    quote!({
                        let values = #iterable;
                        #statements
                        rt::order::#function(#values, #(#arguments,)* default)?
                    })
                } else {
                    quote!({
                        let values = #iterable;
                        #setup
                        rt::order::#function(#values, #(#arguments),*)?
                    })
                }
            }
            [_, _, ..] if keywords.default.is_none() => {
                let items = call
                    .arguments
                    .args
                    .iter()
                    .map(|arg| arg.inferred_type(&self.model))
                    .collect();
                let (setup, key) = self.key(call, keywords.key, name, items)?;
                if key.is_none() {
                    let result = call.inferred_type(&self.model).map(|ty| vec![ty]);
                    self.check_ordered(call, result, name, &call.arguments.args[0])?;
                }
                let mut values = Vec::new();
                for arg in &call.arguments.args {
                    values.push(self.boxed(arg)?);
                }
                let values = quote!([#(#values),*].map(Ok));
                let arguments = key.into_iter().collect::<Vec<_>>();
                if setup.is_empty() {
                    quote!(rt::order::#function(#values, #(#arguments),*)?)
                } else {
                    quote!({
                        let values = #values;
                        #setup
                        rt::order::#function(values, #(#arguments),*)?
                    })
                }
            }
            _ => bail!("{}: invalid `{name}` call", self.location(call.start())),
        };
        expr::unbox(code, inferred)
    }

    // Emit `sorted` over one iterable.
    pub(super) fn sorted(&mut self, call: &ExprCall) -> Result<Typed> {
        let [iterable] = call.arguments.args.as_ref() else {
            bail!("{}: invalid `sorted` call", self.location(call.start()))
        };
        let keywords = self.keywords(call, &["reverse", "key"])?;
        let keyed = keywords.key.is_some();
        let (iterable, source, items) = self.ordered_iterable(call, iterable, "sorted", keyed)?;
        let (setup, key) = self.key(call, keywords.key, "sorted", items)?;
        let values = source.iterate(&quote!(values));
        let reverse = self.reverse(keywords.reverse)?;
        let statements = keywords.ordered(&setup, &quote!(let reverse = #reverse;));
        let sorted = if let Some(key) = key {
            quote!(rt::order::sorted_by(#values, reverse, #key)?)
        } else {
            quote!(rt::order::sorted(#values, reverse)?)
        };
        Ok((
            quote!({
                let values = #iterable;
                #statements
                #sorted
            }),
            RustType::List,
        ))
    }

    // Emit `list.sort` on the list that `attr` names.
    pub(super) fn sort(&mut self, call: &ExprCall, attr: &ExprAttribute) -> Result<Typed> {
        if !call.arguments.args.is_empty() {
            bail!("{}: invalid `list.sort` call", self.location(call.start()));
        }
        let keywords = self.keywords(call, &["reverse", "key"])?;
        let db = self.model.db();
        let environment = self.model.program_environment();
        let items = attr
            .value
            .inferred_type(&self.model)
            .and_then(|ty| arguments(db, &environment, ty, &[KnownClass::List], 0));
        let (setup, key) = self.key(call, keywords.key, "list.sort", items.clone())?;
        if key.is_none() {
            self.check_ordered(call, items, "list.sort", &attr.value)?;
        }
        let (list, _) = self.borrowed(&attr.value)?;
        let reverse = self.reverse(keywords.reverse)?;
        let sort = match key {
            Some(key) if !setup.is_empty() => {
                let statements = keywords.ordered(&setup, &quote!(let reverse = #reverse;));
                quote!({
                    let list = &#list;
                    #statements
                    list.sort_by(reverse, #key)?
                })
            }
            Some(key) => quote!(#list.sort_by(#reverse, #key)?),
            None => quote!(#list.sort(#reverse)?),
        };
        Ok((sort, RustType::None))
    }

    // Emit an iterable of orderable values: a list, a tuple, a string, a
    // set, a `range`, a dict or one of its views, or a generator expression.
    // Return the types of its values too, where ty exposes them.
    fn ordered_iterable(
        &mut self,
        call: &ExprCall,
        iterable: &Expr,
        name: &str,
        keyed: bool,
    ) -> Result<(TokenStream, Source, Option<Vec<Type<'db>>>)> {
        let db = self.model.db();
        let environment = self.model.program_environment();
        if let Expr::Call(range) = iterable
            && analysis::builtin(&self.model, &range.func, "range")
        {
            let int = KnownClass::Int.to_instance(db, &environment);
            return Ok((self.range(range)?, Source::Range, Some(vec![int])));
        }
        if let Expr::Generator(generator) = iterable {
            let types = generator.elt.inferred_type(&self.model).map(|ty| vec![ty]);
            if !keyed {
                self.check_ordered(call, types.clone(), name, iterable)?;
            }
            let items = self.generator_items(generator)?;
            return Ok((items, Source::Generator, types));
        }
        if let Some((dict, code, view)) = self.dict_view(iterable)? {
            // Dict keys are distinct, so ordering items never compares their
            // values: distinct keys order apart, or hold a NaN without an
            // identity, where the comparison stops.
            let index = usize::from(view == "Values");
            let types = dict
                .inferred_type(&self.model)
                .and_then(|ty| arguments(db, &environment, ty, &[KnownClass::Dict], index));
            if !keyed {
                self.check_ordered(call, types.clone(), name, iterable)?;
            }
            // A key receives each item whole, as a tuple.
            let items = if view == "Items" { None } else { types };
            return Ok((quote!(&#code), Source::View(view), items));
        }
        let (values, ty) = self.expr(iterable)?;
        let (mut values, ty) = if let RustType::Object(_) = ty {
            (self.object_items(iterable.range(), (values, ty))?, ty)
        } else {
            expr::started((values, ty), self.shared.next_method)
        };
        let classes: &[KnownClass] = match ty {
            RustType::Set | RustType::FrozenSet => &[KnownClass::Set, KnownClass::FrozenSet],
            RustType::Iterable => &[KnownClass::Iterable],
            _ => &[KnownClass::List, KnownClass::Tuple],
        };
        // ty solves the `Iterable` protocol of an object only in a call, and
        // keeps the type arguments of the builtin iterators private, so the
        // call's type gives the items: the list of `sorted`, or the result of
        // `min` and `max`, which can also be a default of `None`.
        let from_call = || {
            let ty = call.inferred_type(&self.model)?;
            if name == "sorted" {
                return arguments(db, &environment, ty, &[KnownClass::List], 0);
            }
            let default = call.arguments.find_keyword("default");
            let mut types = rust_type::elements(db, ty);
            if !keyed && default.is_some_and(|default| default.value.is_none_literal_expr()) {
                types.retain(|&ty| self.rust_type(ty) != Ok(RustType::None));
            }
            Some(types)
        };
        let types = match ty {
            RustType::String => Some(vec![KnownClass::Str.to_instance(db, &environment)]),
            RustType::Bytes => Some(vec![KnownClass::Int.to_instance(db, &environment)]),
            RustType::Object(_) => from_call(),
            RustType::Generator => self.item_types(iterable).or_else(from_call),
            _ => iterable
                .inferred_type(&self.model)
                .and_then(|ty| arguments(db, &environment, ty, classes, 0)),
        };
        // A union of lists and tuples is boxed; `types` is only present when
        // every member is one of them.
        let source = match ty {
            RustType::List | RustType::Tuple => Source::Values,
            RustType::String => Source::Characters,
            RustType::Bytes => Source::Bytes,
            RustType::Set | RustType::FrozenSet => Source::Set,
            RustType::Generator | RustType::Object(_) => Source::Generator,
            RustType::Iterable => {
                values = quote!(#values.iter());
                Source::Generator
            }
            RustType::Value | RustType::Union(_) if types.is_some() => Source::Boxed,
            _ => {
                return Err(Unsupported::error(
                    iterable,
                    "unsupported-operation",
                    format!("`{name}` over `{}`", self.python_type(iterable)),
                    true,
                ));
            }
        };
        if !keyed {
            self.check_ordered(call, types.clone(), name, iterable)?;
        }
        Ok((values, source, types))
    }

    // Report values that are not orderable, or an iterable, such as an
    // instance of a list subclass, whose element types ty does not expose.
    // TODO: Delete the case without types once ty exposes them.
    fn check_ordered(
        &self,
        call: &ExprCall,
        types: Option<Vec<Type<'_>>>,
        name: &str,
        iterable: &Expr,
    ) -> Result<()> {
        let db = self.model.db();
        let environment = self.model.program_environment();
        let Some(types) = types else {
            return Err(Unsupported::error(
                iterable,
                "unsupported-operation",
                format!("`{name}` over `{}`", self.python_type(iterable)),
                true,
            ));
        };
        // `max` asks `>`, which checks the same two methods as `<`.
        let op = CmpOp::Lt;
        let Some(ty) = types.into_iter().find(|&ty| !self.orderable(op, ty)) else {
            return Ok(());
        };
        Err(Unsupported::error(
            call,
            "unsupported-operation",
            format!(
                "ordering `{}` values with `{name}`",
                ty.display(db, &environment)
            ),
            false,
        ))
    }

    // Emit the `reverse` keyword argument, which defaults to `False`.
    fn reverse(&mut self, reverse: Option<&Expr>) -> Result<TokenStream> {
        reverse.map_or_else(
            || Ok(quote!(false)),
            |reverse| self.expected(reverse, RustType::Bool),
        )
    }

    // Read the keyword arguments of an ordering call, which the gate limits
    // to `accepted`.
    fn keywords<'c>(&self, call: &'c ExprCall, accepted: &[&str]) -> Result<Keywords<'c>> {
        let mut keywords = Keywords::default();
        for keyword in &call.arguments.keywords {
            let name = keyword
                .arg
                .as_deref()
                .filter(|name| accepted.contains(name));
            match (name, &keyword.value) {
                (Some("default"), value) => keywords.default = Some(value),
                (Some("reverse"), value) => keywords.reverse = Some(value),
                (Some("key"), Expr::NoneLiteral(_)) => {}
                (Some("key"), value) => {
                    keywords.key = Some(value);
                    keywords.key_first = keywords.default.is_none() && keywords.reverse.is_none();
                }
                _ => bail!("{}: keyword arguments", self.location(keyword.start())),
            }
        }
        Ok(keywords)
    }

    // Emit a `key` function as a closure from a value to its key, which
    // must be orderable, after the statements that run where the key
    // is. `items` are the types of the values, where ty exposes them.
    fn key(
        &mut self,
        call: &ExprCall,
        key: Option<&Expr>,
        name: &str,
        items: Option<Vec<Type<'db>>>,
    ) -> Result<(TokenStream, Option<TokenStream>)> {
        let Some(key) = key else {
            return Ok((TokenStream::new(), None));
        };
        let db = self.model.db();
        let environment = self.model.program_environment();
        // ty can type the values by what the key accepts, such as `Sized`
        // for `len`, which only a tagged value represents.
        let mut item = None;
        for &ty in items.iter().flatten() {
            let ty = self.rust_type(ty).unwrap_or(RustType::Value);
            item = Some(item.map_or(ty, |item: RustType| item.join(ty)));
        }
        if let Some(function) = self.ordering_function(key) {
            let value = &[quote!(item.clone())];
            let value = expr::boxed(self.ordering_value(key, function, value, items)?);
            let closure = quote!(|item: &Value| -> rt::Result<Value> { Ok(#value) });
            return Ok((TokenStream::new(), Some(closure)));
        }
        let (setup, closure, returns) = self.key_function(key, item.unwrap_or(RustType::Value))?;
        if self.builtin_function(key) {
            if !self.orders_builtin_keys(key, returns, items) {
                let function = match key {
                    Expr::Attribute(attr) => match attr.value.as_ref() {
                        Expr::Name(class) => format!("{}.{}", class.id, attr.attr),
                        _ => attr.attr.to_string(),
                    },
                    Expr::Name(name) => name.id.to_string(),
                    _ => bail!("{}: expected a builtin", self.location(key.start())),
                };
                return Err(Unsupported::error(
                    call,
                    "unsupported-operation",
                    format!("ordering by the keys that `{function}` returns with `{name}`"),
                    false,
                ));
            }
            return Ok((setup, Some(closure)));
        }
        let types = match key {
            Expr::Lambda(lambda) => key_types(&self.model, &lambda.body),
            _ => self.returned_type(key).map(|ty| vec![ty]),
        }
        .ok_or_else(|| {
            Unsupported::error(
                key,
                "unsupported-operation",
                "a `key` function whose return type is not known",
                true,
            )
        })?;
        if let Some(ty) = types.into_iter().find(|&ty| !self.orderable(CmpOp::Lt, ty)) {
            return Err(Unsupported::error(
                call,
                "unsupported-operation",
                format!(
                    "ordering by `{}` keys with `{name}`",
                    ty.display(db, &environment)
                ),
                false,
            ));
        }
        Ok((setup, Some(closure)))
    }

    // Report whether `<` orders the keys that the builtin `key` returns for
    // values of the types `items`, which `returns` represents. Numbers are
    // ordered when ty proves every value real, as `abs` keeps.
    fn orders_builtin_keys(
        &self,
        key: &Expr,
        returns: RustType,
        items: Option<Vec<Type<'db>>>,
    ) -> bool {
        let builtin = |name| analysis::builtin(&self.model, key, name);
        let copies = builtin("list") || builtin("tuple") || self.copies_list(key);
        // The key of `sum`, `list` or `tuple` is made of what each value holds.
        let parts = if copies || builtin("sum") {
            items.and_then(|items| self.held_by_all(items))
        } else {
            items
        };
        match returns {
            RustType::Bool | RustType::Int | RustType::F64 | RustType::String | RustType::Bytes => {
                true
            }
            RustType::Number => parts.is_some_and(|parts| {
                let db = self.model.db();
                let environment = self.model.program_environment();
                let real = UnionType::from_two_elements(
                    db,
                    &environment,
                    KnownClass::Int.to_instance(db, &environment),
                    KnownClass::Float.to_instance(db, &environment),
                );
                parts
                    .into_iter()
                    .all(|ty| ty.is_assignable_to(db, &environment, real))
            }),
            _ => copies && parts.is_some_and(|parts| self.unordered(&parts).is_none()),
        }
    }

    // Report whether `key` is `list.copy`, which returns a list of the items
    // of the value it copies.
    fn copies_list(&self, key: &Expr) -> bool {
        matches!(key, Expr::Attribute(attr)
            if attr.attr.as_str() == "copy"
                && analysis::builtin_class(&self.model, &attr.value) == Some("List"))
    }

    // The types of the items of every value of `types`.
    fn held_by_all(&self, types: Vec<Type<'db>>) -> Option<Vec<Type<'db>>> {
        let held = types.into_iter().map(|ty| self.held_types(ty));
        Some(held.collect::<Option<Vec<_>>>()?.concat())
    }

    // The type that holds values of all of `types`, unless `<` orders them.
    fn unordered(&self, types: &[Type<'db>]) -> Option<Type<'db>> {
        let db = self.model.db();
        let environment = self.model.program_environment();
        types
            .iter()
            .copied()
            .reduce(|a, b| UnionType::from_two_elements(db, &environment, a, b))
            .filter(|&ty| !self.orderable(CmpOp::Lt, ty))
    }

    // The name of `function` if it is a builtin that orders its arguments.
    pub(super) fn ordering_function(&self, function: &Expr) -> Option<&'static str> {
        ["min", "max", "sorted"]
            .into_iter()
            .find(|name| analysis::builtin(&self.model, function, name))
    }

    // Call `min`, `max` or `sorted` as a function value with `args`, which are
    // tagged values of `types`. One argument is an iterable of the values.
    pub(super) fn ordering_value(
        &self,
        function: &Expr,
        name: &str,
        args: &[TokenStream],
        types: Option<Vec<Type<'db>>>,
    ) -> Result<Typed> {
        let single = args.len() == 1;
        let types = if single {
            types.and_then(|types| self.held_by_all(types))
        } else {
            types
        };
        let Some(types) = types else {
            return Err(Unsupported::error(
                function,
                "unsupported-operation",
                format!("`{name}` as a function of values whose types are not known"),
                true,
            ));
        };
        if let Some(ty) = self.unordered(&types) {
            let db = self.model.db();
            let ty = ty
                .display(db, &self.model.program_environment())
                .to_string();
            return Err(Unsupported::error(
                function,
                "unsupported-operation",
                format!("ordering `{ty}` values with `{name}`"),
                false,
            ));
        }
        if name == "sorted" {
            let values = quote!(rt::Source::from_value(#(#args)*)?.start()?);
            let values = quote!(#values.collect::<rt::Result<Vec<Value>>>()?);
            return Ok((quote!(rt::order::sorted(#values, false)?), RustType::List));
        }
        let values = if single {
            quote!(rt::Source::from_value(#(#args)*)?.start()?)
        } else {
            quote!([#(#args),*].map(Ok))
        };
        let order = format_ident!("{name}");
        Ok((quote!(rt::order::#order(#values)?), RustType::Value))
    }

    // The type that the annotations of `function` say it returns.
    pub(super) fn returned_type(&self, function: &Expr) -> Option<Type<'db>> {
        returned_type(self.program, self.module, function, &mut Vec::new())
    }
}

// The type that calling `function`, in the module at `module`, returns: what
// the annotations of its `def` say, or those of the variable or attribute that
// holds it. `seen` are the definitions that lead to it, which can form a
// cycle.
fn returned_type<'db>(
    program: &Program<'db>,
    module: usize,
    function: &Expr,
    seen: &mut Vec<Definition<'db>>,
) -> Option<Type<'db>> {
    let model = &program.modules[module].model;
    let db = model.db();
    let ty = function.inferred_type(model)?;
    if matches!(ty, Type::FunctionLiteral(_)) {
        let definition = ty.definition(db, &model.program_environment())?;
        let definition = definition.definition()?;
        let DefinitionKind::Function(def) = definition.kind(db) else {
            return None;
        };
        let module = &program.modules[program.module_index(definition.file(db))?];
        let returns = def.node(&module.parsed).returns.as_deref()?;
        return returns.inferred_type(&module.model);
    }
    let definitions = match function {
        Expr::Name(name) => ide_support::definitions_for_name(
            model,
            &name.id,
            name.into(),
            ImportAliasResolution::ResolveAliases,
        ),
        Expr::Attribute(attr) => ide_support::definitions_for_attribute(model, attr),
        _ => return None,
    };
    let mut returned = definitions
        .iter()
        .map(|definition| held_returns(program, definition.definition()?, seen));
    let first = returned.next()??;
    returned.all(|other| other == Some(first)).then_some(first)
}

// The type that calling what `definition` binds returns.
fn held_returns<'db>(
    program: &Program<'db>,
    definition: Definition<'db>,
    seen: &mut Vec<Definition<'db>>,
) -> Option<Type<'db>> {
    if seen.contains(&definition) {
        return None;
    }
    seen.push(definition);
    let db = program.modules[0].model.db();
    let index = program.module_index(definition.file(db))?;
    let Module { model, parsed, .. } = &program.modules[index];
    let annotation = match definition.kind(db) {
        DefinitionKind::Parameter(parameter) => parameter.annotation(parsed)?,
        DefinitionKind::AnnotatedAssignment(assignment) => assignment.annotation(parsed),
        // A property, as code reads a function by the name of its `def` above.
        DefinitionKind::Function(getter) => getter.node(parsed).returns.as_deref()?,
        DefinitionKind::Assignment(assignment) if assignment.unpack().is_none() => {
            return returned_type(program, index, assignment.value(parsed), seen);
        }
        _ => return None,
    };
    let callable = match annotation {
        // Code passes an optional function as a key once it is not `None`.
        Expr::BinOp(union) if union.right.is_none_literal_expr() => &union.left,
        Expr::BinOp(union) if union.left.is_none_literal_expr() => &union.right,
        _ => annotation,
    };
    let callable = analysis::callable_annotation(model, callable)?;
    callable.returns.inferred_type(model)
}
