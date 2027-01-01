use crate::hir::span::Spanned;
use anyhow::{Result, anyhow};
use proc_macro2::TokenStream;

use super::{
    Emitter, Unsupported,
    expr::{self, Typed},
};
use crate::hir::resolve::projection::{self, ProjectionError};
use crate::rust_type::RustType;

#[derive(Clone, Copy)]
pub(super) enum Consumption {
    Typed,
    Tagged,
}

impl Consumption {
    // The type to read an item as where ty gives it the type `inferred` and it
    // can hold a value of type `available`.
    pub(super) fn held(
        self,
        node: &impl Spanned,
        inferred: RustType,
        available: RustType,
    ) -> Result<RustType> {
        if projection::covers(inferred, available) {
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

    fn unproven(node: &impl Spanned) -> anyhow::Error {
        Unsupported::operation(
            node,
            "narrowing a mutable container item without proving its current kind",
        )
    }

    pub(super) fn project(
        self,
        node: &impl Spanned,
        code: TokenStream,
        inferred: RustType,
        available: RustType,
    ) -> Result<Typed> {
        expr::unbox(code, self.held(node, inferred, available)?)
    }
}

impl Emitter<'_, '_> {
    pub(super) fn projection_error(&self, error: ProjectionError) -> anyhow::Error {
        match error {
            ProjectionError::MissingType(at) => anyhow!("{}: missing type", self.location(at)),
            ProjectionError::Unsupported { range, construct } => {
                Unsupported::operation(&range, construct)
            }
        }
    }
}
