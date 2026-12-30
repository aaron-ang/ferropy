use anyhow::{Result, anyhow};
use proc_macro2::TokenStream;
use ruff_python_ast::{Expr, ExprSubscript};
use ruff_text_size::Ranged;
use ty_python_semantic::types::{KnownClass, UnionType};

use super::{
    Emitter, Unsupported,
    expr::{self, Typed},
};
use crate::analysis::{aliases::InferredType, narrowing};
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

impl Consumption {
    // The type to read an item as where ty gives it the type `inferred` and it
    // can hold a value of type `available`.
    pub(super) fn held(
        self,
        node: &impl Ranged,
        inferred: RustType,
        available: RustType,
    ) -> Result<RustType> {
        let inferred_storage = storage(inferred);
        // Every value that ty lets an item hold is one an iterable takes.
        if inferred == RustType::Iterable
            || inferred_storage.join(storage(available)) == inferred_storage
        {
            return Ok(inferred);
        }
        // ty narrows an item typed `Callable` to the class stored last, and the
        // function that the item gives calls the class that it holds now.
        if (inferred, available) == (RustType::Class, RustType::Function) {
            return Ok(available);
        }
        match self {
            Self::Tagged => Ok(RustType::Value),
            Self::Typed => Err(Unsupported::operation(
                node,
                "narrowing a mutable container item without proving its current kind",
            )),
        }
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

    // The type of the items that the members of `container` can give: what a list
    // or a dict holds, or what an object's `__getitem__` declares. An assignment,
    // or another call, can change the item after ty narrows it to `inferred`. A
    // type variable stands for a type that only the reads of `item` tell.
    pub(super) fn union_item_type(
        &self,
        container: &Expr,
        item: Option<(&ExprSubscript, Consumption)>,
        inferred: RustType,
    ) -> Result<RustType> {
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
        if items.is_empty() {
            return Ok(inferred);
        }
        let item = UnionType::from_elements(db, &env, items);
        Ok(storage(self.rust_type(item).unwrap_or(RustType::Value)))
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
