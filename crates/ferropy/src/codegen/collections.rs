use anyhow::{Result, bail};
use proc_macro2::TokenStream;
use quote::quote;
use ruff_python_ast::{Expr, ExprDict, ExprSlice, ExprSubscript};
use ruff_text_size::Ranged;

use super::Emitter;
use crate::rust_type::RustType::{self, Dict, List, Tuple};

impl Emitter<'_, '_> {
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

    // Evaluate the bounds left to right into a runtime slice.
    pub(super) fn slice(&mut self, slice: &ExprSlice) -> Result<TokenStream> {
        let mut bounds = Vec::new();
        for bound in [&slice.lower, &slice.upper, &slice.step] {
            bounds.push(if let Some(bound) = bound {
                self.expected(bound, RustType::Int.optional())?
            } else {
                quote!(None)
            });
        }
        Ok(quote!(rt::Slice::new(#(#bounds),*)?))
    }

    // Evaluate the container, then the bounds, and copy what they select.
    pub(super) fn sliced(&mut self, sub: &ExprSubscript, slice: &ExprSlice) -> Result<TokenStream> {
        let (container, ty) = self.borrowed(&sub.value)?;
        let slice = self.slice(slice)?;
        Ok(match ty {
            RustType::String => quote!(rt::strings::slice(&#container, #slice)),
            List | Tuple => quote!(#container.slice(#slice)),
            _ => bail!(
                "{}: unsupported slice of {}",
                self.location(sub.start()),
                ty
            ),
        })
    }

    // Python evaluates each key before its value.
    pub(super) fn dict(&mut self, dict: &ExprDict) -> Result<TokenStream> {
        if dict.items.is_empty() {
            return Ok(quote!(PyDict::new(PYTHON)));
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
        Ok(quote!(PyDict::from_pairs(vec![#(#pairs),*], PYTHON)?))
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
