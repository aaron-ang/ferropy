//! The methods that change or copy a list or a dict, and the `dict` constructor.

use anyhow::Result;
use proc_macro2::TokenStream;
use quote::quote;

use super::Emitter;
use super::expr::Typed;
use super::operands::Operand;
use crate::rust_type::RustType::{self, List};

impl Emitter<'_, '_> {
    // Emit a method that changes or copies a list, whose receiver `value` has
    // the type `ty`. Return `None` for any other method. A method that returns
    // nothing has the type `None`, and a copy has the type of its receiver.
    pub(super) fn container_method(
        &mut self,
        value: &TokenStream,
        ty: RustType,
        name: &str,
        args: &[Operand],
    ) -> Result<Option<Typed>> {
        Ok(Some(match (ty, name, args) {
            (List, "clear", []) => (quote!(#value.clear()), RustType::None),
            (List, "copy", []) => (quote!(#value.copy()), List),
            (List, "reverse", []) => (quote!(#value.reverse()), RustType::None),
            (List, "extend", [iterable]) => {
                let source = self.source_operand(iterable)?;
                (quote!(#value.extend(#source)?), RustType::None)
            }
            (List, "insert", [index, item]) => {
                let index_ty = self.operand_type(index)?;
                // Python evaluates the index and the item before `__index__`
                // converts the index.
                let (index_code, convert) = if self.has_index(index_ty) {
                    let (object, _) = self.value_operand(index)?;
                    let convert = self.object_index(index.range(), (quote!(index), index_ty))?;
                    (object, convert)
                } else {
                    (self.expected_operand(index, RustType::Int)?, quote!(index))
                };
                let item = self.boxed_operand(item)?;
                let code = quote!({
                    let receiver = &#value;
                    let index = #index_code;
                    let item = #item;
                    let index = #convert;
                    receiver.insert(&index, item)?;
                });
                (code, RustType::None)
            }
            _ => return Ok(None),
        }))
    }
}
