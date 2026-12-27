use anyhow::{Result, bail};
use proc_macro2::TokenStream;
use quote::quote;
use ruff_python_ast::{Expr, ExprDict, ExprSlice, ExprStarred, ExprSubscript};
use ruff_text_size::Ranged;

use super::{Emitter, Unsupported, expr};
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
            RustType::String | RustType::Bytes | List | Tuple => self.index(&sub.slice)?,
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
            RustType::Bytes | List | Tuple => quote!(#container.slice(#slice)),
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
            return Ok(quote!(PyDict::new()));
        }
        // CPython adds each run of items between mappings once it has
        // evaluated the run.
        let mut runs = Vec::new();
        for run in dict.items.split_inclusive(|item| item.key.is_none()) {
            let mut pairs = Vec::new();
            let mut unpacked = None;
            for item in run {
                if let Some(key) = &item.key {
                    let key = self.boxed(key)?;
                    let value = self.boxed(&item.value)?;
                    pairs.push(quote!((#key, #value)));
                } else {
                    unpacked = Some(self.unpacked_dict(&item.value)?);
                }
            }
            runs.push((pairs, unpacked));
        }
        if let [(pairs, None)] = runs.as_slice() {
            return Ok(quote!(PyDict::from_pairs(vec![#(#pairs),*])?));
        }
        let steps = runs.into_iter().map(|(pairs, unpacked)| {
            let pairs = (!pairs.is_empty()).then(|| quote!(dict.extend(vec![#(#pairs),*])?;));
            let unpacked = unpacked.map(|unpacked| quote!(dict.update(&#unpacked)?;));
            quote!(#pairs #unpacked)
        });
        Ok(quote!({
            let dict = PyDict::new();
            #(#steps)*
            dict
        }))
    }

    // Borrow the mapping that a dict display unpacks.
    fn unpacked_dict(&mut self, mapping: &Expr) -> Result<TokenStream> {
        let (code, ty) = self.borrowed(mapping)?;
        if ty == Dict {
            return Ok(code);
        }
        Err(Unsupported::error(
            mapping,
            "unsupported-operation",
            format!(
                "`**` unpacking a value of type `{}`",
                self.python_type(mapping)
            ),
            false,
        ))
    }

    // Python extends the display with a starred element's items before it
    // evaluates the next element.
    pub(super) fn elements(&mut self, elements: &[Expr]) -> Result<TokenStream> {
        if !elements.iter().any(Expr::is_starred_expr) {
            let values = elements
                .iter()
                .map(|element| self.boxed(element))
                .collect::<Result<Vec<_>>>()?;
            return Ok(quote!(vec![#(#values),*]));
        }
        let mut steps = Vec::new();
        for element in elements {
            if let Expr::Starred(starred) = element {
                let iterable = self.starred(starred)?;
                steps.push(quote!(values.extend(#iterable.starred()?);));
            } else {
                let value = self.boxed(element)?;
                steps.push(quote!(values.push(#value);));
            }
        }
        Ok(quote!({
            let mut values = Vec::new();
            #(#steps)*
            values
        }))
    }

    // Box the iterable a starred element unpacks.
    pub(super) fn starred(&mut self, starred: &ExprStarred) -> Result<TokenStream> {
        let (code, ty) = self.expr(&starred.value)?;
        if !matches!(
            ty,
            RustType::String
                | RustType::Bytes
                | List
                | Tuple
                | Dict
                | RustType::Set
                | RustType::FrozenSet
                | RustType::Value
        ) {
            return Err(Unsupported::error(
                starred.value.as_ref(),
                "unsupported-operation",
                format!(
                    "unpacking a value of type `{}`",
                    self.python_type(&starred.value)
                ),
                false,
            ));
        }
        Ok(expr::boxed((code, ty)))
    }
}
