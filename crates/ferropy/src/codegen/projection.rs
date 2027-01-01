use anyhow::{Result, anyhow};
use proc_macro2::TokenStream;
use ruff_python_ast::{Expr, ExprAttribute, ExprSubscript};
use ruff_text_size::Ranged;

use super::{
    Emitter, Unsupported,
    expr::{self, Typed},
};
use crate::hir::resolve::projection::{self, ContainerKind, ProjectionError};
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
        node: &impl Ranged,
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
    fn projection_error(&self, error: ProjectionError) -> anyhow::Error {
        match error {
            ProjectionError::MissingType(at) => anyhow!("{}: missing type", self.location(at)),
            ProjectionError::Unsupported { range, construct } => {
                Unsupported::operation(&range, construct)
            }
        }
    }

    // Reject a read of `attr` at a type that only a test or an assignment before
    // it gave, since other code can change the attribute.
    pub(super) fn check_attribute(&self, attr: &ExprAttribute) -> Result<()> {
        projection::check_attribute(&self.resolve(), attr)
            .map_err(|error| self.projection_error(error))
    }

    // Reject the same reads where the code takes a value of any type from `expr`,
    // but ty gives another expression a type that depends on it, as for `type(expr)`.
    pub(super) fn check_origin(&self, expr: &Expr) -> Result<()> {
        projection::check_origin(&self.resolve(), expr)
            .map_err(|error| self.projection_error(error))
    }

    pub(super) fn mutable_item_type(
        &self,
        receiver: &Expr,
        container: RustType,
    ) -> Result<RustType> {
        projection::mutable_item_type(&self.resolve(), receiver, container)
            .map_err(|error| self.projection_error(error))
    }

    // The type of the items that the members of `container` can give, or
    // `inferred` where ty does not tell.
    pub(super) fn union_item_type(
        &self,
        container: &Expr,
        item: Option<(&ExprSubscript, Consumption)>,
        inferred: RustType,
    ) -> Result<RustType> {
        let item = item.map(|(sub, consumption)| (sub, matches!(consumption, Consumption::Typed)));
        projection::union_item_type(&self.resolve(), container, item, inferred)
            .map_err(|error| self.projection_error(error))
    }

    // Reject a read of `item` at a type that only a test or an assignment before
    // it gave.
    pub(super) fn check_item(&self, item: &ExprSubscript) -> Result<()> {
        projection::check_item(&self.resolve(), item).map_err(|error| self.projection_error(error))
    }

    pub(super) fn dict_key_type(&self, receiver: &Expr) -> Result<RustType> {
        projection::dict_key_type(&self.resolve(), receiver)
            .map_err(|error| self.projection_error(error))
    }

    pub(super) fn type_argument(
        &self,
        receiver: &Expr,
        container: ContainerKind,
        position: usize,
    ) -> Result<RustType> {
        projection::type_argument(&self.resolve(), receiver, container, position)
            .map_err(|error| self.projection_error(error))
    }
}
