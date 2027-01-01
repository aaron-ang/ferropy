use anyhow::{Result, anyhow};
use proc_macro2::TokenStream;
use ruff_python_ast::{Expr, ExprAttribute, ExprSubscript};
use ruff_text_size::Ranged;
use ty_python_semantic::types::{KnownClass, Type, TypeDetail, TypeDisplayDetails, UnionType};

use super::{
    Emitter, Unsupported,
    expr::{self, Typed},
};
use crate::analysis::{self, aliases::InferredType, narrowing};
use crate::rust_type::{self, RustType};

#[derive(Clone, Copy)]
pub(super) enum Consumption {
    Typed,
    Tagged,
}

fn storage(ty: RustType) -> RustType {
    match ty {
        RustType::Optional(inner) => storage(*inner).optional(),
        ty if ty.is_numeric() => RustType::Number,
        ty => ty,
    }
}

// Report whether a read as `inferred` takes every value of type `available`.
fn covers(inferred: RustType, available: RustType) -> bool {
    let inferred_storage = storage(inferred);
    // Every value that ty lets an item hold is one an iterable takes.
    inferred == RustType::Iterable || inferred_storage.join(storage(available)) == inferred_storage
}

// What a function returns whose type ty shows as `shown`: the text of that type and the types
// that the text names, which tell classes of the same name apart. ty exposes the
// return type only in its text, such as `(int) -> str` or `def f(x: int) -> str`.
fn returned<'db>(shown: &TypeDisplayDetails<'db>) -> Option<(String, Vec<Type<'db>>)> {
    let mut depth = 0_u32;
    for (index, character) in shown.label.char_indices() {
        match character {
            '(' | '[' | '{' => depth += 1,
            ')' | ']' | '}' => depth = depth.checked_sub(1)?,
            // The text of a literal can hold brackets.
            '"' | '\'' => return None,
            _ if depth == 0 => {
                let Some(returns) = shown.label[index..].strip_prefix(" -> ") else {
                    continue;
                };
                // The arguments decide a type variable, and ty shortens long unions.
                if returns.contains('@') || returns.contains("...") {
                    return None;
                }
                let named = shown.targets.iter().zip(&shown.details);
                let named = named.filter_map(|(range, detail)| match detail {
                    TypeDetail::Type(ty) if range.start().to_usize() >= index => Some(*ty),
                    _ => None,
                });
                return Some((returns.to_owned(), named.collect()));
            }
            _ => {}
        }
    }
    None
}

// The expressions whose value `expr` can give, or put in a tuple.
fn origins(expr: &Expr) -> Vec<&Expr> {
    let parts: Vec<&Expr> = match expr {
        Expr::If(choice) => vec![&choice.body, &choice.orelse],
        Expr::BoolOp(operation) => operation.values.iter().collect(),
        Expr::Named(named) => vec![&named.value],
        Expr::Starred(starred) => vec![&starred.value],
        Expr::Tuple(tuple) => tuple.elts.iter().collect(),
        _ => return vec![expr],
    };
    parts.into_iter().flat_map(origins).collect()
}

impl Consumption {
    // The type to read an item as where ty gives it the type `inferred` and it
    // can hold a value of type `available`.
    pub(super) fn held(
        self,
        node: &impl Ranged,
        inferred: RustType,
        available: RustType,
    ) -> Result<RustType> {
        if covers(inferred, available) {
            return Ok(inferred);
        }
        // ty narrows an item typed `Callable` to the class stored last, and the
        // function that the item gives calls the class that it holds now.
        if (inferred, available) == (RustType::Class, RustType::Function) {
            return Ok(available);
        }
        match self {
            Self::Tagged => Ok(RustType::Value),
            Self::Typed => Err(Self::unproven(node)),
        }
    }

    fn unproven(node: &impl Ranged) -> anyhow::Error {
        Unsupported::operation(
            node,
            "narrowing a mutable container item without proving its current kind",
        )
    }

    pub(super) fn project(
        self,
        node: &impl Ranged,
        code: TokenStream,
        inferred: RustType,
        available: RustType,
    ) -> Result<Typed> {
        expr::unbox(code, self.held(node, inferred, available)?)
    }
}

impl Emitter<'_, '_> {
    // Reject a read of `attr` at a type that only a test or an assignment before
    // it gave, since other code can change the attribute.
    pub(super) fn check_attribute(&self, attr: &ExprAttribute) -> Result<()> {
        let held = analysis::attribute_types(&self.model, attr);
        // `super()` has no members, and ty narrows no attribute of what a call gives.
        if held.is_empty() || self.takes(attr, &held) {
            return Ok(());
        }
        Err(Unsupported::operation(
            attr,
            format!(
                "narrowing the attribute `{}`, which other code can change, without first \
                 storing it in a local variable",
                attr.attr
            ),
        ))
    }

    // Reject the same reads where the code takes a value of any type from `expr`,
    // but ty gives another expression a type that depends on it, as for `type(expr)`.
    pub(super) fn check_origin(&self, expr: &Expr) -> Result<()> {
        origins(expr).into_iter().try_for_each(|place| match place {
            Expr::Attribute(attr) => self.check_attribute(attr),
            // A slice gives a new container.
            Expr::Subscript(item) if !self.is_builtin_slice(item) => self.check_item(item),
            _ => Ok(()),
        })
    }

    fn is_builtin_slice(&self, item: &ExprSubscript) -> bool {
        item.slice.is_slice_expr()
            || (matches!(
                self.ty(item.value.as_ref()),
                Ok(RustType::String | RustType::Bytes | RustType::List | RustType::Tuple)
            ) && self.ty(item.slice.as_ref()).ok() == Some(RustType::Slice))
    }

    // Report whether a read of `place` as the type that ty gives it takes every
    // value of the types `held`. The Rust type of a container or an object leaves
    // out its type arguments, so those types must agree too.
    fn takes(&self, place: &impl InferredType, held: &[Type]) -> bool {
        let db = self.model.db();
        let env = self.model.program_environment();
        let Some(read) = place.inferred_type(&self.model) else {
            return true;
        };
        let native = |ty: Type| self.rust_type(ty).unwrap_or(RustType::Value);
        // ty also tells which tests of its truth the value passed.
        let read: Vec<_> = rust_type::elements(db, read)
            .into_iter()
            .flat_map(|ty| match ty {
                Type::Intersection(both) => both.iter_positive(db).collect(),
                ty => vec![ty],
            })
            .collect();
        // A declared union can have aliases as elements, which a new union expands.
        let held = held.iter().flat_map(|&ty| rust_type::elements(db, ty));
        let held = UnionType::from_elements(db, &env, held);
        let held = rust_type::elements(db, held);
        held.iter().all(|&value| {
            read.iter().any(|&read| {
                value.is_assignable_to(db, &env, read)
                    || covers(native(read), native(value))
                        && match native(read) {
                            RustType::Value
                            | RustType::Union(_)
                            | RustType::Tuple
                            | RustType::FrozenSet
                            | RustType::Class
                            | RustType::Callable(_) => false,
                            // A call converts the arguments as the function that it
                            // reads takes them, but trusts the type of the result.
                            RustType::Function => {
                                let [read, value] = [read, value]
                                    .map(|ty| returned(&ty.display(db, &env).to_string_parts()));
                                read.is_some() && read == value
                            }
                            // These take values of one item type only.
                            ty @ (RustType::List | RustType::Dict | RustType::Set) => held
                                .iter()
                                .all(|&other| other == value || native(other) != ty),
                            // The object of `Self` has the class around the code.
                            RustType::Object(_) => matches!(read, Type::TypeVar(_)),
                            _ => true,
                        }
            })
        })
    }

    pub(super) fn mutable_item_type(
        &self,
        receiver: &Expr,
        container: RustType,
    ) -> Result<RustType> {
        let item = match container {
            RustType::List => self.type_argument(receiver, KnownClass::List, 0)?,
            RustType::Dict => self.type_argument(receiver, KnownClass::Dict, 1)?,
            _ => unreachable!("only mutable builtin containers have item projections"),
        };
        // A union of lists, or of dicts, has no type argument of its own.
        if item == RustType::Value {
            return self.union_item_type(receiver, None, item);
        }
        Ok(item)
    }

    // The type of the items that the members of `container` can give, or
    // `inferred` where ty does not tell.
    pub(super) fn union_item_type(
        &self,
        container: &Expr,
        item: Option<(&ExprSubscript, Consumption)>,
        inferred: RustType,
    ) -> Result<RustType> {
        let items = self.held_items(container, item)?;
        if items.is_empty() {
            return Ok(inferred);
        }
        let env = self.model.program_environment();
        let item = UnionType::from_elements(self.model.db(), &env, items);
        Ok(storage(self.rust_type(item).unwrap_or(RustType::Value)))
    }

    // Reject a read of `item` at a type that only a test or an assignment before
    // it gave.
    pub(super) fn check_item(&self, item: &ExprSubscript) -> Result<()> {
        let held = self.held_items(&item.value, Some((item, Consumption::Typed)))?;
        if held.is_empty() || self.takes(item, &held) {
            return Ok(());
        }
        Err(Consumption::unproven(item))
    }

    // The types that the items of the members of `container` have: what a list
    // or a dict holds, or what an object's `__getitem__` declares. An assignment,
    // or another call, can change the item after ty narrows it. A type variable
    // stands for a type that only the reads of `item` tell.
    fn held_items(
        &self,
        container: &Expr,
        item: Option<(&ExprSubscript, Consumption)>,
    ) -> Result<Vec<Type<'_>>> {
        let db = self.model.db();
        let env = self.model.program_environment();
        let ty = container
            .inferred_type(&self.model)
            .ok_or_else(|| anyhow!("{}: missing type", self.location(container.start())))?;
        let mut items = Vec::new();
        for member in rust_type::elements(db, ty) {
            let returned = self
                .classes
                .item_type(self.program, &self.model, member, self.defining);
            if let Some((declared, generic)) = returned {
                match item {
                    Some((item, Consumption::Typed)) if generic => {
                        let suite = self.program.modules[self.module].parsed.suite();
                        items.extend(narrowing::item_types(&self.model, suite, item));
                    }
                    _ => items.push(declared),
                }
                continue;
            }
            for (class, position) in [(KnownClass::List, 0), (KnownClass::Dict, 1)] {
                let found = rust_type::specialization(db, &env, member, class);
                items.extend(found.map(|found| found.types(db)[position]));
            }
        }
        Ok(items)
    }

    pub(super) fn dict_key_type(&self, receiver: &Expr) -> Result<RustType> {
        self.type_argument(receiver, KnownClass::Dict, 0)
    }

    pub(super) fn type_argument(
        &self,
        receiver: &Expr,
        class: KnownClass,
        position: usize,
    ) -> Result<RustType> {
        let db = self.model.db();
        let env = self.model.program_environment();
        let ty = receiver
            .inferred_type(&self.model)
            .ok_or_else(|| anyhow!("{}: missing type", self.location(receiver.start())))?;
        // `P.kwargs` has the bound `dict[str, Any]`, but its values are tagged.
        if position == 1 && rust_type::is_param_spec_attribute(db, ty) {
            return Ok(RustType::Value);
        }
        let Some(specialization) = rust_type::specialization(db, &env, ty, class) else {
            return Ok(RustType::Value);
        };
        let item = specialization.types(db)[position];
        self.rust_type(item).map_err(|error| {
            Unsupported::operation(
                receiver,
                format!("reading a mutable container item with {error}"),
            )
        })
    }
}
