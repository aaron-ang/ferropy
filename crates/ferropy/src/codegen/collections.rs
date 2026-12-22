use anyhow::{Result, bail};
use proc_macro2::TokenStream;
use quote::quote;
use ruff_python_ast::{Expr, ExprDict, ExprSubscript};
use ruff_text_size::Ranged;
use ty_python_semantic::{HasType, types::KnownClass};

use super::{Emitter, Unsupported, expr::Typed};
use crate::analysis::ownership::Operations;
use crate::rust_type;
use crate::rust_type::RustType::{self, Dict, List, Tuple};

fn projection_storage(ty: RustType) -> RustType {
    match ty {
        RustType::Optional(inner) => projection_storage(*inner).optional(),
        ty if ty.is_numeric() => RustType::Number,
        ty => ty,
    }
}

fn fits_projection(inferred: RustType, available: RustType) -> bool {
    let inferred = projection_storage(inferred);
    inferred.join(projection_storage(available)) == inferred
}

pub(super) fn checked_projection(
    node: &impl Ranged,
    inferred: RustType,
    available: RustType,
) -> Result<RustType> {
    if fits_projection(inferred, available) {
        return Ok(inferred);
    }
    Err(Unsupported::error(
        node,
        "unsupported-operation",
        "narrowing a mutable container item without proving its current kind",
        false,
    ))
}

impl Emitter<'_, '_> {
    pub(super) fn mutable_item_type(&self, receiver: &Expr, container: RustType) -> RustType {
        let (class, position) = match container {
            List => (KnownClass::List, 0),
            Dict => (KnownClass::Dict, 1),
            _ => unreachable!("only mutable builtin containers have item projections"),
        };
        let db = self.model.db();
        let env = self.model.program_environment();
        receiver
            .inferred_type(&self.model)
            .and_then(|ty| ty.known_specialization(db, &env, class))
            .and_then(|specialization| specialization.types(db).get(position))
            .and_then(|&ty| rust_type::to_rust_type(db, &env, ty).ok())
            .unwrap_or(RustType::Value)
    }

    pub(super) fn observed_item(&mut self, expr: &Expr) -> Result<Option<Typed>> {
        let Expr::Subscript(sub) = expr else {
            return Ok(None);
        };
        let container = self.ty(sub.value.as_ref())?;
        if !matches!(container, List | Dict)
            || fits_projection(self.ty(sub)?, self.mutable_item_type(&sub.value, container))
        {
            return Ok(None);
        }
        let (container, _, key) = self.subscript(sub)?;
        let value = Operations::owned(quote!(#container.get(#key)?));
        Ok(Some((value, RustType::Value)))
    }

    // An index borrows an int local instead of cloning it.
    pub(super) fn index(&mut self, expr: &Expr) -> Result<TokenStream> {
        if let Expr::Name(name) = expr {
            let (value, ty) = self.read(name, false)?;
            if ty == RustType::Int {
                return Ok(quote!(&#value));
            }
        }
        let value = self.expected(expr, RustType::Int)?;
        Ok(quote!(&#value))
    }

    // Evaluate the container, then the key, as Python does.
    pub(super) fn subscript(
        &mut self,
        sub: &ExprSubscript,
    ) -> Result<(TokenStream, RustType, TokenStream)> {
        if matches!(*sub.slice, Expr::Slice(_)) {
            bail!("{}: slicing is unsupported", self.location(sub.start()));
        }
        let (container, ty) = self.borrowed(&sub.value)?;
        let key = match ty {
            RustType::String | List | Tuple => self.index(&sub.slice)?,
            Dict => self.boxed(&sub.slice)?,
            _ => bail!(
                "{}: unsupported subscript of {}",
                self.location(sub.start()),
                ty
            ),
        };
        Ok((container, ty, key))
    }

    // Python evaluates each key before its value.
    pub(super) fn dict(&mut self, dict: &ExprDict) -> Result<TokenStream> {
        if dict.items.is_empty() {
            return Ok(quote!(PyDict::new()));
        }
        let mut pairs = Vec::new();
        for item in &dict.items {
            let Some(key) = &item.key else {
                bail!(
                    "{}: dict unpacking is unsupported",
                    self.location(dict.start())
                )
            };
            let key = self.boxed(key)?;
            let value = self.boxed(&item.value)?;
            pairs.push(quote!((#key, #value)));
        }
        Ok(quote!(PyDict::from_pairs(vec![#(#pairs),*])?))
    }

    pub(super) fn elements(&mut self, elements: &[Expr]) -> Result<Vec<TokenStream>> {
        let mut values = Vec::new();
        for element in elements {
            if element.is_starred_expr() {
                bail!(
                    "{}: unpacking is unsupported",
                    self.location(element.start())
                );
            }
            values.push(self.boxed(element)?);
        }
        Ok(values)
    }
}
