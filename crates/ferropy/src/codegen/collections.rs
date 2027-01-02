use anyhow::Result;
use proc_macro2::TokenStream;
use quote::quote;

use super::{
    Emitter, Unsupported,
    expr::{self, ExprContext, Typed},
    operands::Operand,
    sequence::Sequence,
};
use crate::hir::expr::{ExprId, HirExpr};
use crate::rust_type::RustType::{self, Dict, List, Tuple};

impl Emitter<'_, '_> {
    // An index borrows an int local instead of cloning it.
    pub(super) fn index(&mut self, operand: &Operand) -> Result<TokenStream> {
        if let Some(value) = self.read_int_name_operand(operand)? {
            return Ok(quote!(&#value));
        }
        if self.converts_index(self.operand_type(operand)?) {
            let object = self.value_operand(operand)?;
            let index = self.object_index(operand.range(), object)?;
            return Ok(quote!(&{ #index }));
        }
        let value = self.expected_operand(operand, RustType::Int)?;
        Ok(quote!(&#value))
    }

    // Evaluate the operands of a range or a slice left to right, as CPython
    // does, then convert each object among them with `__index__`, in the
    // order that `conversions` lists their positions. An absent operand is
    // `None` and needs `optional`. Returns the statements that the values need,
    // which are empty unless an operand can be an object.
    pub(super) fn integer_operands(
        &mut self,
        operands: &[Option<Operand<'_>>],
        optional: bool,
        conversions: &[usize],
    ) -> Result<(Sequence, Vec<TokenStream>)> {
        if !self.any_converts_index(operands)? {
            let target = integer(optional);
            let mut values = Vec::new();
            for operand in operands {
                values.push(if let Some(operand) = operand {
                    self.expected_operand(operand, target)?
                } else {
                    quote!(None)
                });
            }
            return Ok((Sequence::default(), values));
        }
        let (mut sequence, held) = self.held_operands(operands, optional)?;
        self.convert_operands(&mut sequence, operands, &held, optional, conversions)?;
        Ok((sequence, held.into_iter().map(|(code, _)| code).collect()))
    }

    // Report whether an operand can be an object, which converts with
    // `__index__`.
    fn any_converts_index(&self, operands: &[Option<Operand<'_>>]) -> Result<bool> {
        for operand in operands.iter().flatten() {
            if self.converts_index(self.operand_type(operand)?) {
                return Ok(true);
            }
        }
        Ok(false)
    }

    // Evaluate the operands of `integer_operands` left to right.
    fn held_operands(
        &mut self,
        operands: &[Option<Operand<'_>>],
        optional: bool,
    ) -> Result<(Sequence, Vec<Typed>)> {
        let target = integer(optional);
        let mut sequence = Sequence::default();
        let mut held = Vec::new();
        for (index, operand) in operands.iter().enumerate() {
            let (value, ty) = match operand {
                None => (quote!(None::<PyInt>), target),
                // The code can have a narrower class than ty gives.
                Some(operand) if self.converts_index(self.operand_type(operand)?) => {
                    self.value_operand(operand)?
                }
                Some(operand) => (self.expected_operand(operand, target)?, target),
            };
            held.push((sequence.bind(&operand_name(index), value), ty));
        }
        Ok((sequence, held))
    }

    // Convert the objects among the operands that `held_operands` evaluates,
    // under the same names.
    fn convert_operands(
        &mut self,
        sequence: &mut Sequence,
        operands: &[Option<Operand<'_>>],
        held: &[Typed],
        optional: bool,
        conversions: &[usize],
    ) -> Result<()> {
        for &index in conversions {
            let Some(operand) = &operands[index] else {
                continue;
            };
            let (value, ty) = &held[index];
            if self.converts_index(*ty) {
                let object = (value.clone(), *ty);
                let converted = if optional {
                    self.optional_index(operand.range(), object)?
                } else {
                    self.object_index(operand.range(), object)?
                };
                sequence.bind(&operand_name(index), converted);
            }
            // A step of zero raises before the bounds convert.
            if optional && index == 2 {
                sequence.run(quote!(rt::Slice::step(#value.as_ref())?;));
            }
        }
        Ok(())
    }

    // Evaluate the bounds of a slice that an augmented assignment reads and then
    // stores to, and return the code of the slice. CPython converts the bounds
    // for the read and again for the store.
    pub(super) fn augmented_slice(
        &mut self,
        sequence: &mut Sequence,
        bounds: &[Option<Operand<'_>>; 3],
    ) -> Result<TokenStream> {
        if !self.any_converts_index(bounds)? {
            let slice = self.slice(bounds)?;
            return Ok(sequence.bind("slice", slice));
        }
        let (evaluated, held) = self.held_operands(bounds, true)?;
        sequence.append(evaluated);
        let mut conversion = Sequence::default();
        for (index, (value, _)) in held.iter().enumerate() {
            conversion.bind(&operand_name(index), quote!(#value.clone()));
        }
        self.convert_operands(&mut conversion, bounds, &held, true, &[2, 0, 1])?;
        let values = held.iter().map(|(value, _)| value);
        Ok(conversion.block(quote!(rt::Slice::new(#(#values),*)?)))
    }

    // Evaluate the bounds left to right, then convert the step, the lower
    // bound and the upper bound with `__index__`, in that order, as CPython
    // does. Then build a runtime slice.
    pub(super) fn slice(&mut self, bounds: &[Option<Operand<'_>>; 3]) -> Result<TokenStream> {
        let (sequence, values) = self.integer_operands(bounds, true, &[2, 0, 1])?;
        Ok(sequence.block(quote!(rt::Slice::new(#(#values),*)?)))
    }

    // Python evaluates each key before its value.
    pub(super) fn dict(
        &mut self,
        ctx: ExprContext,
        items: &[(Option<ExprId>, ExprId)],
    ) -> Result<TokenStream> {
        if items.is_empty() {
            return Ok(quote!(PyDict::new()));
        }
        // CPython adds each run of items between mappings once it has
        // evaluated the run.
        let mut runs = Vec::new();
        for run in items.split_inclusive(|(key, _)| key.is_none()) {
            let mut pairs = Vec::new();
            let mut unpacked = None;
            for &(key, value) in run {
                if let Some(key) = key {
                    let key = self.boxed_in(ctx, key)?;
                    let value = self.boxed_in(ctx, value)?;
                    pairs.push(quote!((#key, #value)));
                } else {
                    unpacked = Some(self.unpacked_dict(ctx, value)?);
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
    fn unpacked_dict(&mut self, ctx: ExprContext, mapping: ExprId) -> Result<TokenStream> {
        let (code, ty) = self.borrowed_in(ctx, mapping)?;
        if ty == Dict {
            return Ok(code);
        }
        let ast = ctx.expr_node(mapping).as_ast();
        Err(Unsupported::operation(
            ast,
            format!("`**` unpacking a value of type `{}`", self.python_type(ast)),
        ))
    }

    // Python extends the display with a starred element's items before it
    // evaluates the next element.
    pub(super) fn elements_in(
        &mut self,
        ctx: ExprContext,
        elements: &[ExprId],
    ) -> Result<TokenStream> {
        let has_starred = elements.iter().any(|&id| match ctx {
            ExprContext::Body(..) => matches!(ctx.node(id).kind, HirExpr::Starred { .. }),
            ExprContext::Shallow(..) => ctx.expr_node(id).is_starred(),
        });
        if !has_starred {
            let values = elements
                .iter()
                .map(|&id| self.boxed_in(ctx, id))
                .collect::<Result<Vec<_>>>()?;
            return Ok(quote!(vec![#(#values),*]));
        }
        let mut steps = Vec::new();
        for &id in elements {
            let starred = match ctx {
                ExprContext::Body(..) => match &ctx.node(id).kind {
                    HirExpr::Starred { value, .. } => Some(self.starred_in(ctx, *value)?),
                    _ => None,
                },
                ExprContext::Shallow(..) => Operand::from_node(ctx.expr_node(id))
                    .starred_inner()
                    .map(|inner| self.starred(&inner))
                    .transpose()?,
            };
            if let Some(iterable) = starred {
                steps.push(quote!(values.extend(#iterable.starred()?);));
            } else {
                let value = self.boxed_in(ctx, id)?;
                steps.push(quote!(values.push(#value);));
            }
        }
        Ok(quote!({
            let mut values = Vec::new();
            #(#steps)*
            values
        }))
    }

    // Python extends the display with a starred element's items before it
    // evaluates the next element.
    pub(super) fn elements(&mut self, elements: &[Operand]) -> Result<TokenStream> {
        self.operand_elements(elements)
    }

    fn starred_in(&mut self, ctx: ExprContext, value: ExprId) -> Result<TokenStream> {
        let typed = self.expr_in(ctx, value)?;
        self.starred_value(typed, &Operand::from_node(ctx.expr_node(value)))
    }

    // Box the iterable a starred element unpacks.
    pub(super) fn starred(&mut self, value: &Operand) -> Result<TokenStream> {
        let typed = self.value_operand(value)?;
        self.starred_value(typed, value)
    }

    fn starred_value(&self, (code, ty): Typed, value: &Operand) -> Result<TokenStream> {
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
                | RustType::Class
                | RustType::Generator
                | RustType::Value
                | RustType::Union(_)
        ) {
            let python = self
                .operand_python_type(value)
                .unwrap_or_else(|| "object".to_owned());
            return Err(Unsupported::operation(
                &value.range(),
                format!("unpacking a value of type `{python}`"),
            ));
        }
        Ok(expr::boxed((code, ty)))
    }
}

// The temporary that holds the operand at `index`.
fn operand_name(index: usize) -> String {
    format!("operand{index}")
}

// The type of an integer operand, which `None` can stand for if `optional`.
fn integer(optional: bool) -> RustType {
    if optional {
        RustType::Int.optional()
    } else {
        RustType::Int
    }
}
