use anyhow::{Result, anyhow};
use proc_macro2::TokenStream;
use ruff_python_ast::Expr;
use ruff_text_size::Ranged;
use ty_python_semantic::types::KnownClass;

use super::{
    Emitter, Unsupported,
    expr::{self, Typed},
};
use crate::analysis::aliases::InferredType;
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
    pub(super) fn project(
        self,
        node: &impl Ranged,
        code: TokenStream,
        inferred: RustType,
        available: RustType,
    ) -> Result<Typed> {
        let inferred_storage = storage(inferred);
        // Every value that ty lets an item hold is one an iterable takes.
        if inferred == RustType::Iterable
            || inferred_storage.join(storage(available)) == inferred_storage
        {
            return expr::unbox(code, inferred);
        }
        match self {
            Self::Tagged => Ok((code, RustType::Value)),
            Self::Typed => Err(Unsupported::operation(
                node,
                "narrowing a mutable container item without proving its current kind",
            )),
        }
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
            return Ok(self.union_item_type(receiver)?.unwrap_or(item));
        }
        Ok(item)
    }

    // The type of the items that the lists and dicts among the members of a
    // union hold, or `None` without such a member. An assignment can change such
    // an item after ty narrows it.
    pub(super) fn union_item_type(&self, container: &Expr) -> Result<Option<RustType>> {
        let db = self.model.db();
        let env = self.model.program_environment();
        let ty = container
            .inferred_type(&self.model)
            .ok_or_else(|| anyhow!("{}: missing type", self.location(container.start())))?;
        let mut items: Option<RustType> = None;
        for member in rust_type::elements(db, ty) {
            for (class, position) in [(KnownClass::List, 0), (KnownClass::Dict, 1)] {
                let Some(found) = rust_type::specialization(db, &env, member, class) else {
                    continue;
                };
                let item = self.rust_type(found.types(db)[position]);
                let item = storage(item.unwrap_or(RustType::Value));
                items = Some(items.map_or(item, |items| items.join(item)));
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
