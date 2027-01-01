//! Semantic queries for ordering builtins (`min`, `max`, `sorted`, `list.sort`)
//! and sequence comparisons.

use ruff_python_ast::{Expr, ExprCall};
use ruff_text_size::Ranged;
use ty_python_core::definition::{Definition, DefinitionKind};
use ty_python_semantic::types::{KnownClass, ProgramEnvironment, Type, UnionType};
use ty_python_semantic::{Db, ImportAliasResolution};

use super::Context;
use super::iteration::{self, IterKind};
use crate::analysis::{
    self, Model,
    aliases::{self, InferredType},
    classes::{Classes, Lookup},
    operators,
};
use crate::hir::ops::HirCmpOp;
use crate::hir::span::Span;
use crate::program::{Module, Program};
use crate::rust_type::{self, RustType};

const CALL: &str = "__call__";

/// A strict-gate rejection discovered while resolving ordering semantics.
pub(crate) enum OrderRejection {
    Operation { range: Span, construct: String },
    Planned { range: Span, construct: String },
}

/// Resolved element types for an ordering call, opaque to `codegen/`.
#[derive(Clone)]
pub(crate) struct OrderItems<'db>(Option<Vec<Type<'db>>>);

impl<'db> OrderItems<'db> {
    pub(crate) fn from_exprs(ctx: &Context<'_, 'db>, exprs: &[Expr]) -> Self {
        Self(
            exprs
                .iter()
                .map(|arg| arg.inferred_type(ctx.model))
                .collect(),
        )
    }

    pub(crate) fn from_list_expr(ctx: &Context<'_, 'db>, list: &Expr) -> Self {
        let db = ctx.model.db();
        let environment = ctx.model.program_environment();
        Self(
            list.inferred_type(ctx.model)
                .and_then(|ty| arguments(db, &environment, ty, &[KnownClass::List], 0)),
        )
    }

    pub(crate) fn from_call_result(ctx: &Context<'_, 'db>, call: &ExprCall) -> Self {
        Self(call.inferred_type(ctx.model).map(|ty| vec![ty]))
    }

    pub(crate) fn from_iterables(ctx: &Context<'_, 'db>, iterables: &[Expr]) -> Self {
        Self(
            iterables
                .iter()
                .map(|iterable| iteration::item_types(ctx, iterable))
                .collect::<Option<Vec<_>>>()
                .map(|types| types.concat()),
        )
    }

    /// The types of the values that a pass over `iterable` compares.
    pub(crate) fn from_iterable(
        ctx: &Context<'_, 'db>,
        call: &ExprCall,
        iterable: &Expr,
        name: &str,
        keyed: bool,
        kind: IterKind<'_>,
    ) -> Self {
        let db = ctx.model.db();
        let environment = ctx.model.program_environment();
        // ty solves the `Iterable` protocol of an object only in a call, and
        // keeps the type arguments of the builtin iterators private, so the
        // call's type gives the items: the list of `sorted`, or the result of
        // `min` and `max`, which can also be a default of `None`.
        let from_call = || {
            let ty = call.inferred_type(ctx.model)?;
            if name == "sorted" {
                return arguments(db, &environment, ty, &[KnownClass::List], 0);
            }
            let default = call.arguments.find_keyword("default");
            let mut types = rust_type::elements(db, ty);
            if !keyed && default.is_some_and(|default| default.value.is_none_literal_expr()) {
                types.retain(|&ty| ctx.rust_type(ty) != Ok(RustType::None));
            }
            Some(types)
        };
        let types = match kind {
            // Dict keys are distinct, so ordering items never compares their
            // values: distinct keys order apart, or hold a NaN without an
            // identity, where the comparison stops.
            IterKind::View("items") => iterable
                .as_call_expr()
                .and_then(|call| call.func.as_attribute_expr())
                .and_then(|view| view.value.inferred_type(ctx.model))
                .and_then(|ty| iteration::held_types(ctx, ty)),
            IterKind::Typed(RustType::Object(_) | RustType::Union(_), _) => from_call(),
            IterKind::Typed(RustType::Generator, _) => {
                iteration::item_types(ctx, iterable).or_else(from_call)
            }
            _ => iteration::item_types(ctx, iterable),
        };
        Self(types)
    }

    /// A key receives each item of a dict whole, as a tuple, so drop the
    /// key-only types for `dict.items()`.
    pub(crate) fn without_dict_items(self, kind: IterKind<'_>) -> Self {
        Self(self.0.filter(|_| !matches!(kind, IterKind::View("items"))))
    }

    /// The joined `RustType` representing the items, or `RustType::Value` when
    /// unknown.
    pub(crate) fn joined_rust_type(&self, ctx: &Context<'_, 'db>) -> RustType {
        // ty can type the values by what the key accepts, such as `Sized`
        // for `len`, which only a tagged value represents.
        let mut item = None;
        for &ty in self.0.iter().flatten() {
            let ty = ctx.rust_type(ty).unwrap_or(RustType::Value);
            item = Some(item.map_or(ty, |item: RustType| item.join(ty)));
        }
        item.unwrap_or(RustType::Value)
    }

    /// Report values that are not orderable, or an iterable, such as an
    /// instance of a list subclass, whose element types ty does not expose.
    // TODO: Delete the case without types once ty exposes them.
    pub(crate) fn check_ordered(
        &self,
        ctx: &Context<'_, 'db>,
        call: &ExprCall,
        name: &str,
        iterable: &Expr,
    ) -> Result<(), OrderRejection> {
        let db = ctx.model.db();
        let environment = ctx.model.program_environment();
        let Some(types) = &self.0 else {
            return Err(OrderRejection::Planned {
                range: Span::from_text_range(iterable.range()),
                construct: format!("`{name}` over `{}`", ctx.python_type(iterable)),
            });
        };
        // `max` asks `>`, which checks the same two methods as `<`.
        let op = HirCmpOp::Lt;
        let Some(&ty) = types.iter().find(|&&ty| !orderable(ctx, op, ty)) else {
            return Ok(());
        };
        Err(OrderRejection::Operation {
            range: Span::from_text_range(call.range()),
            construct: format!(
                "ordering `{}` values with `{name}`",
                ty.display(db, &environment)
            ),
        })
    }

    /// Report whether `<` orders the keys that the builtin `key` returns for
    /// values of these item types, which `returns` represents.
    pub(crate) fn orders_builtin_keys(
        &self,
        ctx: &Context<'_, 'db>,
        key: &Expr,
        returns: RustType,
    ) -> bool {
        let builtin = |name| analysis::builtin(ctx.model, key, name);
        let copies = builtin("list") || builtin("tuple") || copies_list(ctx.model, key);
        // The key of `sum`, `list` or `tuple` is made of what each value holds.
        let parts = if copies || builtin("sum") {
            self.0.as_ref().and_then(|items| held_by_all(ctx, items))
        } else {
            self.0.clone()
        };
        match returns {
            RustType::Bool | RustType::Int | RustType::F64 | RustType::String | RustType::Bytes => {
                true
            }
            RustType::Number => parts.is_some_and(|parts| {
                let db = ctx.model.db();
                let environment = ctx.model.program_environment();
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
            _ => copies && parts.is_some_and(|parts| unordered(ctx, &parts).is_none()),
        }
    }

    /// Validate calling `min`, `max` or `sorted` as a function value on these
    /// argument types.
    pub(crate) fn check_ordering_value(
        &self,
        ctx: &Context<'_, 'db>,
        function: &Expr,
        name: &str,
        single: bool,
    ) -> Result<(), OrderRejection> {
        let types = if single {
            self.0.as_ref().and_then(|types| held_by_all(ctx, types))
        } else {
            self.0.clone()
        };
        let Some(types) = types else {
            return Err(OrderRejection::Planned {
                range: Span::from_text_range(function.range()),
                construct: format!("`{name}` as a function of values whose types are not known"),
            });
        };
        if let Some(ty) = unordered(ctx, &types) {
            let db = ctx.model.db();
            let ty = ty.display(db, &ctx.model.program_environment()).to_string();
            return Err(OrderRejection::Operation {
                range: Span::from_text_range(function.range()),
                construct: format!("ordering `{ty}` values with `{name}`"),
            });
        }
        Ok(())
    }
}

/// Report a comparison of two lists or tuples that hold objects whose
/// methods may not accept each other.
pub(crate) fn check_ordered_pair(
    ctx: &Context<'_, '_>,
    op: HirCmpOp,
    left: &Expr,
    right: &Expr,
) -> Result<(), OrderRejection> {
    // Displays of one length compare their elements by position.
    if let (Expr::Tuple(a), Expr::Tuple(b)) = (left, right)
        && a.len() == b.len()
        && !a.iter().chain(b).any(Expr::is_starred_expr)
    {
        return a
            .iter()
            .zip(b)
            .try_for_each(|(a, b)| check_ordered_pair(ctx, op, a, b));
    }
    // An empty list has no element to order with those of another list.
    let list = |expr: &Expr| ctx.ty(expr).is_ok_and(|ty| ty == RustType::List);
    let empty = |expr: &Expr| matches!(expr, Expr::List(list) if list.is_empty());
    if (empty(left) || empty(right)) && list(left) && list(right) {
        return Ok(());
    }
    let (Some(a), Some(b)) = (
        left.inferred_type(ctx.model),
        right.inferred_type(ctx.model),
    ) else {
        return Ok(());
    };
    let environment = ctx.model.program_environment();
    let both = UnionType::from_two_elements(ctx.model.db(), &environment, a, b);
    check_ordered_items(ctx, op, left, both)
}

/// Report the field that `annotation` declares if it holds objects whose
/// methods may not accept each other.
pub(crate) fn check_ordered_field(
    ctx: &Context<'_, '_>,
    op: HirCmpOp,
    annotation: &Expr,
) -> Result<(), OrderRejection> {
    let ty = annotation.inferred_type(ctx.model);
    ty.map_or(Ok(()), |ty| check_ordered_items(ctx, op, annotation, ty))
}

/// Check that a non-builtin `key` function returns orderable keys.
pub(crate) fn check_key_return(
    ctx: &Context<'_, '_>,
    call: &ExprCall,
    key: &Expr,
    name: &str,
) -> Result<(), OrderRejection> {
    let db = ctx.model.db();
    let environment = ctx.model.program_environment();
    let types = match key {
        Expr::Lambda(lambda) => key_types(ctx.model, &lambda.body),
        _ => returned_types(ctx, key),
    }
    .ok_or_else(|| OrderRejection::Planned {
        range: Span::from_text_range(key.range()),
        construct: "a `key` function whose return type is not known".to_owned(),
    })?;
    if let Some(ty) = types
        .into_iter()
        .find(|&ty| !orderable(ctx, HirCmpOp::Lt, ty))
    {
        return Err(OrderRejection::Operation {
            range: Span::from_text_range(call.range()),
            construct: format!(
                "ordering by `{}` keys with `{name}`",
                ty.display(db, &environment)
            ),
        });
    }
    Ok(())
}

/// The name of `function` if it is a builtin that orders its arguments.
pub(crate) fn ordering_function(ctx: &Context<'_, '_>, function: &Expr) -> Option<&'static str> {
    ["min", "max", "sorted"]
        .into_iter()
        .find(|name| analysis::builtin(ctx.model, function, name))
}

/// The type argument at `index` of each member of a union of instances of
/// `classes`, as the element types of a union of lists.
pub(crate) fn arguments<'db>(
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

/// The type that the annotations of `function` say it returns.
pub(crate) fn returned_types<'db>(
    ctx: &Context<'_, 'db>,
    function: &Expr,
) -> Option<Vec<Type<'db>>> {
    let returns = Returns {
        program: ctx.program,
        classes: ctx.classes,
    };
    returns.of(ctx.module, function, &mut Vec::new())
}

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
fn orderable<'db>(ctx: &Context<'_, 'db>, op: HirCmpOp, ty: Type<'db>) -> bool {
    orderable_within(ctx, op, ty, &mut Vec::new())
}

fn orderable_within<'db>(
    ctx: &Context<'_, 'db>,
    op: HirCmpOp,
    ty: Type<'db>,
    enclosing: &mut Vec<Type<'db>>,
) -> bool {
    let db = ctx.model.db();
    let environment = ctx.model.program_environment();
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
    let members = rust_type::elements(ctx.model.db(), ty);
    let mut objects = Vec::new();
    let mut items = Vec::new();
    for &member in &members {
        if let Ok(RustType::Object(class)) = ctx.rust_type(member) {
            objects.extend(ctx.program.classes.family(class.index));
        } else if !scalar(member) {
            let Some(types) = sequence_items(ctx, member) else {
                return false;
            };
            items.extend(types);
        }
    }
    if !accept(ctx, op, objects.into_iter(), &members) {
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
    let orderable = orderable_within(ctx, op, items, enclosing);
    enclosing.pop();
    orderable
}

// Report whether the methods that `op` can call on an object of one of
// `classes` accept a value of each type in `others`.
fn accept<'db>(
    ctx: &Context<'_, 'db>,
    op: HirCmpOp,
    mut classes: impl Iterator<Item = usize>,
    others: &[Type<'db>],
) -> bool {
    let db = ctx.model.db();
    let environment = ctx.model.program_environment();
    let program = ctx.program;
    let Some((forward, swapped)) = operators::ordering_methods(op) else {
        return false;
    };
    let accepts = |owner: usize, annotation: &Expr| {
        let model = &program.modules[ctx.classes.entries[owner].module].model;
        let Some(parameter) = annotation.inferred_type(model) else {
            return false;
        };
        let scope = program.classes.scope(Some(owner));
        let represented = rust_type::to_rust_type(db, &environment, scope, parameter);
        others.iter().all(|&other| {
            // `Self` is a type variable, which only its class represents.
            other.is_assignable_to(db, &environment, parameter)
                || matches!(
                    (&represented, ctx.rust_type(other)),
                    (Ok(RustType::Object(base)), Ok(RustType::Object(class))) if base.holds(class)
                )
        })
    };
    classes.all(|concrete| {
        [forward, swapped].into_iter().all(|name| {
            ctx.classes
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

// Collect the types of the values that ordering a value of `ty` can reach:
// `ty` itself, or the elements of lists and tuples at any depth. A list or
// tuple in a union counts too, since the other members can meet it.
fn leaves<'db>(
    ctx: &Context<'_, 'db>,
    ty: Type<'db>,
    enclosing: &mut Vec<Type<'db>>,
    found: &mut Vec<Type<'db>>,
) {
    let ty = aliases::expand(ctx.model.db(), ty);
    if enclosing.contains(&ty) {
        return;
    }
    enclosing.push(ty);
    let members = rust_type::elements(ctx.model.db(), ty);
    for &member in &members {
        let items = sequence_items(ctx, member);
        if items.is_none() || members.len() > 1 {
            found.push(member);
        }
        for item in items.into_iter().flatten() {
            leaves(ctx, item, enclosing, found);
        }
    }
    enclosing.pop();
}

// The element types of a list, tuple or slice, or of each one in a union of them.
fn sequence_items<'db>(ctx: &Context<'_, 'db>, ty: Type<'db>) -> Option<Vec<Type<'db>>> {
    let db = ctx.model.db();
    let environment = ctx.model.program_environment();
    if let Some(slice) = rust_type::specialization(db, &environment, ty, KnownClass::Slice) {
        return Some(slice.types(db).to_vec());
    }
    let classes = [KnownClass::List, KnownClass::Tuple];
    arguments(db, &environment, ty, &classes, 0)
}

// Check the values that ordering two values of the type `both` with `op`
// compares.
fn check_ordered_items<'db>(
    ctx: &Context<'_, 'db>,
    op: HirCmpOp,
    node: &Expr,
    both: Type<'db>,
) -> Result<(), OrderRejection> {
    let db = ctx.model.db();
    let environment = ctx.model.program_environment();
    let mut found = Vec::new();
    leaves(ctx, both, &mut Vec::new(), &mut found);
    let proven = found.iter().all(|&leaf| match ctx.rust_type(leaf) {
        Ok(RustType::Object(_)) => orderable(ctx, op, both),
        // A value of these types can be an object of any class, which can
        // meet any other value of the type.
        Ok(RustType::Value | RustType::Union(_) | RustType::Exception) => {
            accept(ctx, op, 0..ctx.classes.entries.len(), &found)
        }
        _ => true,
    });
    if proven {
        return Ok(());
    }
    Err(OrderRejection::Operation {
        range: Span::from_text_range(node.range()),
        construct: format!(
            "ordering `{}` values with `{op}`",
            both.display(db, &environment)
        ),
    })
}

// Report whether `key` is `list.copy`, which returns a list of the items
// of the value it copies.
fn copies_list(model: &Model, key: &Expr) -> bool {
    matches!(key, Expr::Attribute(attr)
        if attr.attr.as_str() == "copy"
            && analysis::builtin_class(model, &attr.value) == Some("List"))
}

// The types of the items of every value of `types`.
fn held_by_all<'db>(ctx: &Context<'_, 'db>, types: &[Type<'db>]) -> Option<Vec<Type<'db>>> {
    let held = types.iter().map(|&ty| iteration::held_types(ctx, ty));
    Some(held.collect::<Option<Vec<_>>>()?.concat())
}

// The type that holds values of all of `types`, unless `<` orders them.
fn unordered<'db>(ctx: &Context<'_, 'db>, types: &[Type<'db>]) -> Option<Type<'db>> {
    let db = ctx.model.db();
    let environment = ctx.model.program_environment();
    types
        .iter()
        .copied()
        .reduce(|a, b| UnionType::from_two_elements(db, &environment, a, b))
        .filter(|&ty| !orderable(ctx, HirCmpOp::Lt, ty))
}

// The types of the keys a `key` function's body returns, element by element
// for a tuple display, whose elements are compared in turn.
fn key_types<'db>(model: &Model<'db>, body: &Expr) -> Option<Vec<Type<'db>>> {
    match body {
        Expr::Tuple(tuple) => tuple.elts.iter().try_fold(Vec::new(), |mut types, elt| {
            types.extend(key_types(model, elt)?);
            Some(types)
        }),
        _ => body.inferred_type(model).map(|ty| vec![ty]),
    }
}

// Finds the types that calling a function returns.
struct Returns<'a, 'p, 'db> {
    program: &'a Program<'db>,
    classes: &'a Classes<'p, 'db>,
}

impl<'db> Returns<'_, '_, 'db> {
    // The types that calling `function`, in the module at `module`, returns:
    // what the annotations of its `def` say, or those of the variable or
    // attribute that holds it. `seen` are the definitions that lead to it,
    // which can form a cycle.
    fn of(
        &self,
        module: usize,
        function: &Expr,
        seen: &mut Vec<Definition<'db>>,
    ) -> Option<Vec<Type<'db>>> {
        let model = &self.program.modules[module].model;
        if let Some(types) = self.of_type(model, function.inferred_type(model)?) {
            return Some(types);
        }
        // Each function that the expression can give returns its own types.
        let choices: Option<Vec<&Expr>> = match function {
            Expr::If(choice) => Some(vec![&choice.body, &choice.orelse]),
            Expr::BoolOp(choice) => Some(choice.values.iter().collect()),
            _ => None,
        };
        if let Some(choices) = choices {
            let mut types = Vec::new();
            for choice in choices {
                types.extend(self.of(module, choice, seen)?);
            }
            return Some(types);
        }
        let definitions = match function {
            Expr::Name(name) => model.definitions_for_name(
                &name.id,
                name.into(),
                ImportAliasResolution::ResolveAliases,
            ),
            Expr::Attribute(attr) => model.definitions_for_attribute(attr),
            _ => return None,
        };
        let mut returned = definitions
            .iter()
            .map(|definition| self.of_definition(definition.definition()?, seen));
        let first = returned.next()??;
        returned
            .all(|other| other.as_ref() == Some(&first))
            .then_some(first)
    }

    // What the annotation of the `def` at `definition` says.
    fn of_def(&self, definition: Definition<'db>) -> Option<Vec<Type<'db>>> {
        let db = self.program.modules[0].model.db();
        let DefinitionKind::Function(def) = definition.kind(db) else {
            return None;
        };
        let index = self.program.module_index(definition.file(db))?;
        let module = &self.program.modules[index];
        let returns = def.node(&module.parsed).returns.as_deref()?;
        returns.inferred_type(&module.model).map(|ty| vec![ty])
    }

    // What a function of type `ty`, or the `__call__` of an object of that type,
    // returns. The members of a union can return different types.
    fn of_type(&self, model: &Model<'db>, ty: Type<'db>) -> Option<Vec<Type<'db>>> {
        if let Type::FunctionLiteral(_) | Type::BoundMethod(_) = ty {
            let definition = ty.definition(model.db(), &model.program_environment())?;
            return self.of_def(definition.definition()?);
        }
        if let Some((class, false)) = self.classes.exact(model, ty, None) {
            let Lookup::Function {
                owner,
                def: Some(def),
                ..
            } = self.classes.lookup(class, CALL)
            else {
                return None;
            };
            let model = &self.program.modules[self.classes.entries[owner].module].model;
            let returns = def.returns.as_deref()?;
            return returns.inferred_type(model).map(|ty| vec![ty]);
        }
        let Type::Union(union) = ty else {
            return None;
        };
        let mut types = Vec::new();
        for &item in union.elements(model.db()) {
            types.extend(self.of_type(model, item)?);
        }
        Some(types)
    }

    // The types that calling what `definition` binds returns.
    fn of_definition(
        &self,
        definition: Definition<'db>,
        seen: &mut Vec<Definition<'db>>,
    ) -> Option<Vec<Type<'db>>> {
        if seen.contains(&definition) {
            return None;
        }
        seen.push(definition);
        let db = self.program.modules[0].model.db();
        let index = self.program.module_index(definition.file(db))?;
        let Module { model, parsed, .. } = &self.program.modules[index];
        let annotation = match definition.kind(db) {
            DefinitionKind::Parameter(parameter) => parameter.annotation(parsed)?,
            DefinitionKind::AnnotatedAssignment(assignment) => assignment.annotation(parsed),
            // A property, as code reads a function by the name of its `def` above.
            DefinitionKind::Function(getter) => getter.node(parsed).returns.as_deref()?,
            DefinitionKind::Assignment(assignment) if assignment.unpack().is_none() => {
                return self.of(index, assignment.value(parsed), seen);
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
        callable.returns.inferred_type(model).map(|ty| vec![ty])
    }
}
