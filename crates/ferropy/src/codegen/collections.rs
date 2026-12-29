use anyhow::{Result, bail};
use proc_macro2::TokenStream;
use quote::quote;
use ruff_python_ast::{Expr, ExprDict, ExprSlice, ExprStarred, ExprSubscript};
use ruff_text_size::Ranged;

use super::{Emitter, Unsupported, expr, sequence::Sequence};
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
        if self.converts_index(self.ty(expr)?) {
            let object = self.expr(expr)?;
            let index = self.object_index(expr.range(), object)?;
            return Ok(quote!(&{ #index }));
        }
        let value = self.expected(expr, RustType::Int)?;
        Ok(quote!(&#value))
    }

    // Evaluate the operands of a range or a slice left to right, as CPython
    // does, then convert each object among them with `__index__`, in the
    // order that `conversions` lists their positions. An absent operand is
    // `None` and needs `optional`. Returns the statements that the values need,
    // which are empty unless an operand can be an object.
    pub(super) fn integer_operands(
        &mut self,
        operands: &[Option<&Expr>],
        optional: bool,
        conversions: &[usize],
    ) -> Result<(Sequence, Vec<TokenStream>)> {
        let mut types = Vec::new();
        for operand in operands.iter().copied() {
            types.push(match operand {
                Some(operand) => Some(self.ty(operand)?),
                None => None,
            });
        }
        let objects = types
            .iter()
            .any(|ty| matches!(ty, Some(ty) if self.converts_index(*ty)));
        let target = if optional {
            RustType::Int.optional()
        } else {
            RustType::Int
        };
        if !objects {
            let mut values = Vec::new();
            for operand in operands.iter().copied() {
                values.push(if let Some(operand) = operand {
                    self.expected(operand, target)?
                } else {
                    quote!(None)
                });
            }
            return Ok((Sequence::default(), values));
        }
        let mut sequence = Sequence::default();
        let mut values = Vec::new();
        for (index, operand) in operands.iter().copied().enumerate() {
            let value = match (operand, types[index]) {
                (None, _) => quote!(None),
                (Some(operand), Some(ty)) if self.converts_index(ty) => {
                    // The code can have a narrower class than ty gives.
                    let (object, ty) = self.expr(operand)?;
                    types[index] = Some(ty);
                    object
                }
                (Some(operand), _) => self.expected(operand, target)?,
            };
            values.push(sequence.bind(&format!("operand{index}"), value));
        }
        for &index in conversions {
            let Some(operand) = operands[index] else {
                continue;
            };
            let value = &values[index];
            if let Some(ty) = types[index]
                && self.converts_index(ty)
            {
                let object = (value.clone(), ty);
                let converted = if optional {
                    self.optional_index(operand.range(), object)?
                } else {
                    self.object_index(operand.range(), object)?
                };
                sequence.bind(&format!("operand{index}"), converted);
            }
            // A step of zero raises before the bounds convert.
            if optional && index == 2 {
                sequence.run(quote!(rt::Slice::step(#value.as_ref())?;));
            }
        }
        Ok((sequence, values))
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

    // Evaluate the bounds left to right, then convert the step, the lower
    // bound and the upper bound with `__index__`, in that order, as CPython
    // does. Then build a runtime slice.
    pub(super) fn slice(&mut self, slice: &ExprSlice) -> Result<TokenStream> {
        let bounds = [&slice.lower, &slice.upper, &slice.step].map(|bound| bound.as_deref());
        let (sequence, values) = self.integer_operands(&bounds, true, &[2, 0, 1])?;
        Ok(sequence.block(quote!(rt::Slice::new(#(#values),*)?)))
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
        Err(Unsupported::operation(
            mapping,
            format!(
                "`**` unpacking a value of type `{}`",
                self.python_type(mapping)
            ),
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
                | RustType::Object(_)
                | RustType::Value
                | RustType::Union(_)
        ) {
            return Err(Unsupported::operation(
                starred.value.as_ref(),
                format!(
                    "unpacking a value of type `{}`",
                    self.python_type(&starred.value)
                ),
            ));
        }
        Ok(expr::boxed((code, ty)))
    }
}
